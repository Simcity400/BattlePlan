use super::output_continuity::OutputMap;
use super::output_continuity::{self, Progress, Reasons, State};
pub use super::output_continuity::{Receipt, holds_publication};
use crate::line_output::{Drained, Entry, OutputKind};
use crate::table_conversion::unavailable;
use engine_allocation::{owned_vec, reserve, reserve_exact, reserve_map};
use engine_native::cproduction_status::equipment_line::KIND_SHIP_REFIT;
use replay_data::{
    BranchId, rows::ConversionSource, rows::OutputPurpose, rows::ProductionLineConversionRow,
    rows::ProductionLineOutputRow, rows::ProductionLineRow, rows::Recorded, rows::TableId,
    rows::TableRows,
};
use replay_frame::{frame::TableInput, frame::TableView};
use std::io;

pub const N: usize = 3;
pub const TABLES: [TableId; N] = [
    TableId::ProductionLineOutput,
    TableId::RocketProductionOutput,
    TableId::ProductionLineConversions,
];

pub const ASSEMBLED_BY_SPOOL: &str =
    "assembled by the spool from the production ticks the line output hooks observed";

pub use super::output_continuity::Capacities;
pub struct Observation;
impl output_continuity::Observation for Observation {
    type Entry = Entry;
    const ASSEMBLED_BY_SPOOL: &'static str = ASSEMBLED_BY_SPOOL;
    /// # Safety
    /// Only the admitted hour's sole observer boundary (or an isolated test holding
    /// `line_output::test_lock()`) may drain the live line-output interval once while its storage
    /// remains live.
    unsafe fn drain(entries: &mut Vec<Entry>) -> Result<Drained, &'static str> {
        crate::line_output::drain(entries)
    }
}
pub type Captured = output_continuity::Captured<Observation, N>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Output {
    country: u32,
    variant: u64,
    mio: u64,
    purpose: OutputPurpose,
    conversion: Option<(ConversionSource, u64)>,
    latest_hour: i32,
    units: i64,
    spent: Option<i64>,
    exact: bool,
}

#[derive(Debug)]
struct Line {
    first_hour: i32,
    outputs: Vec<Output>,
    ended: Option<u64>,
    pending: usize,
}

#[derive(Debug, Default)]
pub struct Totals {
    shared: output_continuity::Totals<Line>,
    rocket: super::rocket_output::Totals,
    unknown_delivery: bool,
}

impl Totals {
    pub fn assemble(
        &mut self,
        branch: BranchId,
        hour: i32,
        captured: &Captured,
        tables: &mut [TableInput],
    ) {
        self.shared.retire(|line| line.ended);
        let observed = self.observe(branch, hour, captured);
        let carried = self.shared.take_held();
        if observed.is_err() {
            return;
        }
        let (published, conversions) = self.publish(hour, &tables[TableId::ProductionLines.index()]);
        self.shared.carry(&published, carried);
        tables[TableId::ProductionLineOutput.index()] = TableInput::Sampled(published);
        tables[TableId::ProductionLineConversions.index()] = TableInput::Sampled(conversions);
        let rockets = match self
            .rocket
            .publication(&tables[TableId::ProductionLineOutput.index()])
        {
            Ok(Ok(rows)) => TableView::Complete(TableRows::RocketProductionOutput(rows)),
            Ok(Err(reason)) => unavailable(reason),
            Err(_) => return,
        };
        tables[TableId::RocketProductionOutput.index()] = TableInput::Sampled(rockets);
    }

    pub fn current_sample(&self) -> Option<i32> {
        self.shared.current_sample()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rocket_publication(
        &self,
        output: &TableInput,
    ) -> io::Result<Result<Vec<replay_data::rows::RocketProductionOutputRow>, &'static str>> {
        self.rocket.publication(output)
    }
    pub fn receipt(&self, output: &TableInput) -> Receipt {
        self.shared.receipt(output)
    }
    pub fn written(&mut self, receipt: Receipt) {
        self.shared.written(receipt);
    }

    fn observe(&mut self, branch: BranchId, hour: i32, captured: &Captured) -> io::Result<()> {
        self.rocket.observe(
            branch,
            hour,
            captured.drained,
            captured.handed_over(),
            Entry::rocket_event,
        )?;
        let progress = self.shared.observe(
            branch,
            hour,
            captured.drained,
            &Reasons {
                first: "the branch's first frame drained no ticks",
                restarted: "the production line observation restarted",
                lost: "production ticks were lost",
                absent: "a frame drained no ticks",
            },
        );
        match progress {
            Progress::Restart => {
                self.unknown_delivery = false;
            }
            Progress::Entries(range) => {
                let entries = &captured.handed_over()[range];
                self.unknown_delivery |= entries
                    .iter()
                    .any(|entry| matches!(entry.kind, OutputKind::UnknownDelivery));
                let equipment = || {
                    entries
                        .iter()
                        .filter(|entry| matches!(entry.kind, OutputKind::Equipment))
                };
                reserve_map(&mut self.shared.lines, equipment().count())?;
                for entry in equipment() {
                    let line = self.shared.lines.entry(entry.line).or_insert_with(|| Line {
                        first_hour: hour,
                        outputs: Vec::new(),
                        ended: None,
                        pending: 0,
                    });
                    line.ended = None;
                    line.pending = line.pending.saturating_add(1);
                }
                for entry in equipment() {
                    let line = self.shared.lines.get_mut(&entry.line).unwrap();
                    if line.pending != 0 {
                        reserve(&mut line.outputs, line.pending)?;
                        line.pending = 0;
                    }
                    add(&mut self.shared.lines, entry, hour);
                }
            }
            Progress::None => {}
        }
        Ok(())
    }

    fn publish(&mut self, hour: i32, lines: &TableInput) -> (TableView, TableView) {
        let both = |reason: &str| (unavailable(reason), unavailable(reason));
        let since_hour = match &self.shared.state {
            State::Observing { since_hour, .. } => *since_hour,
            State::Withheld(reason) => return both(reason),
        };
        if !self.shared.complete {
            return both("production ticks before this hour's sample are still in the log");
        }
        let census = match lines {
            TableInput::Sampled(TableView::Complete(TableRows::ProductionLines(rows))) => Some(rows.as_slice()),
            TableInput::SharedComplete(rows) => match &**rows {
                TableRows::ProductionLines(rows) => Some(rows.as_slice()),
                _ => return both("ProductionLines holds another table"),
            },
            TableInput::Sampled(TableView::Unavailable { reason })
                if reason == replay_data::cadence::SKIPPED_REASON =>
            {
                if !self.shared.needs_publication() {
                    return both(replay_data::cadence::SKIPPED_REASON);
                }
                None
            }
            _ => return both("ProductionLines is incomplete at this hour"),
        };
        let (outputs, conversions) = match self.rows(hour, since_hour, census) {
            Ok(rows) => rows,
            Err(error) => (owned_vec(Err(error)), Vec::new()),
        };
        (
            TableView::Complete(TableRows::ProductionLineOutput(outputs)),
            TableView::Complete(TableRows::ProductionLineConversions(conversions)),
        )
    }

    fn rows(
        &mut self,
        hour: i32,
        since_hour: i32,
        census: Option<&[ProductionLineRow]>,
    ) -> io::Result<(Vec<ProductionLineOutputRow>, Vec<ProductionLineConversionRow>)> {
        // An off-slot tick updates output. Only a census can retire a line.
        let surveyed = census.is_some();
        let census = census.unwrap_or_default();
        let live = |handle: u64| {
            census
                .binary_search_by_key(&handle, |row| row.handle)
                .is_ok()
        };
        let publication = self
            .shared
            .prepare_publication(hour, census.iter().map(|row| row.handle))?;
        reserve_map(&mut self.shared.lines, census.len())?;
        let baseline = &self.shared.census;
        for row in census {
            let line = self.shared.lines.entry(row.handle).or_insert_with(|| Line {
                first_hour: hour,
                outputs: Vec::new(),
                ended: None,
                pending: 0,
            });
            if line.outputs.is_empty() {
                reserve(&mut line.outputs, 1)?;
                line.outputs.push(Output {
                    country: row.country,
                    variant: row.variant,
                    mio: row.mio,
                    purpose: if row.kind == KIND_SHIP_REFIT {
                        OutputPurpose::Refit
                    } else {
                        OutputPurpose::New
                    },
                    conversion: None,
                    latest_hour: hour,
                    units: 0,
                    spent: Some(0),
                    exact: true,
                });
            }
        }
        let count = self.shared.lines.values().try_fold(0usize, |count, line| {
            engine_allocation::add(count, line.outputs.len())
        })?;
        let mut rows = Vec::new();
        reserve_exact(&mut rows, count)?;
        let converting = self.shared.lines.values().try_fold(0usize, |count, line| {
            let converting = line.outputs.iter().filter(|output| output.conversion.is_some()).count();
            engine_allocation::add(count, converting)
        })?;
        let mut conversions = Vec::new();
        reserve_exact(&mut conversions, converting)?;
        let delivery_exact = !self.unknown_delivery;
        for (&handle, line) in &mut self.shared.lines {
            if surveyed {
                line.ended = if live(handle) { None } else { line.ended.or(Some(publication)) };
            }
            let observed_since_creation = baseline.observed_since_creation(handle, line.first_hour);
            conversions.extend(line.outputs.iter().enumerate().filter_map(|(ordinal, output)| {
                let (state, source) = output.conversion?;
                Some(ProductionLineConversionRow {
                    line: handle,
                    ordinal: ordinal as u32,
                    source,
                    state: state.raw(),
                    latest_hour: output.latest_hour,
                })
            }));
            rows.extend(line.outputs.iter().enumerate().map(|(ordinal, output)| {
                ProductionLineOutputRow {
                    line: handle,
                    ordinal: ordinal as u32,
                    country: output.country,
                    variant: output.variant,
                    mio: output.mio,
                    units: output.units,
                    mio_credit: replay_data::rows::RetiredI64::default(),
                    since_hour,
                    observed_since_creation,
                    ended: line.ended.is_some(),
                    exact: output.exact && delivery_exact,
                    spent_raw: Recorded::Value(output.spent),
                    instant_raw: Recorded::Value(replay_data::rows::RetiredOptionalI64::default()),
                    purpose: Recorded::Value(output.purpose.raw()),
                }
            }));
        }
        rows.sort_unstable_by_key(|row| (row.line, row.ordinal));
        conversions.sort_unstable_by_key(|row| (row.line, row.ordinal));
        self.shared.published(publication, hour);
        Ok((rows, conversions))
    }
}

fn add(lines: &mut OutputMap<Line>, entry: &Entry, hour: i32) {
    let line = lines
        .get_mut(&entry.line)
        .expect("batch admitted every output line");
    let index = match line.outputs.iter().position(|output| {
        output.country == entry.country
            && output.variant == entry.variant
            && output.mio == entry.mio
            && output.purpose == entry.purpose
            && output.conversion == entry.conversion
    }) {
        Some(index) => index,
        None => {
            line.outputs.push(Output {
                country: entry.country,
                variant: entry.variant,
                mio: entry.mio,
                purpose: entry.purpose,
                conversion: entry.conversion,
                latest_hour: hour,
                units: 0,
                spent: Some(0),
                exact: true,
            });
            line.outputs.len() - 1
        }
    };
    let output = &mut line.outputs[index];
    output.latest_hour = hour;
    if let Some(next) = output.units.checked_add(i64::from(entry.units)) {
        output.units = next;
    } else {
        output.exact = false;
    }
    output.exact &= entry.exact;
    let spent = entry.spending.map(|(spent, _instant)| spent);
    let next = output
        .spent
        .zip(spent)
        .and_then(|(total, value)| total.checked_add(value));
    if output.spent.is_some() && spent.is_some() && next.is_none() {
        crate::line_output::refuse_spending("production line spent_raw cumulative overflow");
    }
    output.spent = next;
}

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::rows::TABLE_COUNT;
    use replay_data::{rows::RetiredI64, rows::RetiredOptionalI64};

    fn no_instant() -> Recorded<RetiredOptionalI64> {
        Recorded::Value(RetiredOptionalI64::default())
    }

    const LINE_A: u64 = 0x10_0000_0021;
    const LINE_B: u64 = 0x11_0000_0021;
    const LINE_C: u64 = 0x12_0000_0021;
    const TANK: u64 = 0x5_0000_0046;
    const TANK_2: u64 = 0x6_0000_0046;
    const SHIP: u64 = 0x7_0000_0046;
    const ORG: u64 = 0x3_0000_004f;

    fn census(lines: &[(u64, u64, u64)]) -> TableInput {
        TableInput::Sampled(TableView::Complete(TableRows::ProductionLines(
            lines
                .iter()
                .map(|&(handle, variant, mio)| ProductionLineRow {
                    handle,
                    country: 5001,
                    variant,
                    mio,
                    ..Default::default()
                })
                .collect(),
        )))
    }

    fn skipped() -> TableInput {
        TableInput::Sampled(TableView::Unavailable {
            reason: replay_data::cadence::SKIPPED_REASON.into(),
        })
    }

    fn entry(line: u64, variant: u64, mio: u64, units: i32, credit: i32) -> Entry {
        Entry {
            kind: OutputKind::Equipment,
            country: 5001,
            line,
            variant,
            mio,
            units,
            credit,
            spending: Some((0, 0)),
            exact: true,
            purpose: OutputPurpose::New,
            conversion: None,
        }
    }

    fn frame(epoch: u64, first: u64, entries: &[Entry]) -> Captured {
        let mut captured = Captured::with_capacities(&Capacities::default());
        let end = first + entries.len() as u64;
        captured.set_drained_for_test(
            Ok(Drained {
                epoch,
                first,
                cursor: end,
                copied: entries.len(),
                pending: entries.len(),
            }),
            entries,
        );
        captured
    }

    fn assemble(
        totals: &mut Totals,
        branch: BranchId,
        hour: i32,
        captured: &Captured,
        lines: TableInput,
    ) -> TableInput {
        let output = unwritten(totals, branch, hour, captured, lines);
        totals.written(totals.receipt(&output));
        output
    }

    fn unwritten(
        totals: &mut Totals,
        branch: BranchId,
        hour: i32,
        captured: &Captured,
        lines: TableInput,
    ) -> TableInput {
        let mut tables: Vec<TableInput> = (0..TABLE_COUNT)
            .map(|_| TableInput::Sampled(unavailable("absent")))
            .collect();
        tables[TableId::ProductionLines.index()] = lines;
        totals.assemble(branch, hour, captured, &mut tables);
        tables.swap_remove(TableId::ProductionLineOutput.index())
    }

    fn rows(input: TableInput) -> Vec<ProductionLineOutputRow> {
        match input {
            TableInput::Sampled(TableView::Complete(TableRows::ProductionLineOutput(rows))) => rows,
            other => panic!("not published: {other:?}"),
        }
    }

    fn reason(input: TableInput) -> String {
        match input {
            TableInput::Sampled(TableView::Unavailable { reason }) => reason,
            other => panic!("published: {other:?}"),
        }
    }

    fn row(
        line: u64,
        ordinal: u32,
        (variant, mio): (u64, u64),
        units: i64,
        (observed_since_creation, ended): (bool, bool),
    ) -> ProductionLineOutputRow {
        ProductionLineOutputRow {
            line,
            ordinal,
            country: 5001,
            variant,
            mio,
            units,
            mio_credit: RetiredI64::default(),
            since_hour: 100,
            observed_since_creation,
            ended,
            exact: true,
            spent_raw: Recorded::Value(Some(0)),
            instant_raw: no_instant(),
            purpose: Recorded::Value(OutputPurpose::New.raw()),
        }
    }

    #[test]
    fn purpose_changes_open_their_own_rows_and_seeds_follow_the_line_kind() {
        let mut totals = Totals::default();
        let lines = || {
            let mut lines = census(&[(LINE_A, TANK, ORG), (LINE_B, SHIP, 0)]);
            let TableInput::Sampled(TableView::Complete(TableRows::ProductionLines(census))) =
                &mut lines
            else {
                unreachable!()
            };
            census[1].kind = KIND_SHIP_REFIT;
            lines
        };
        let seeded = rows(assemble(&mut totals, 7, 100, &frame(1, 0, &[]), lines()));
        assert_eq!(
            seeded
                .iter()
                .map(ProductionLineOutputRow::purpose)
                .collect::<Vec<_>>(),
            [OutputPurpose::New, OutputPurpose::Refit]
        );
        let tick = |purpose, spent| Entry {
            purpose,
            spending: Some((spent, 0)),
            ..entry(LINE_A, TANK, ORG, 1, 1)
        };
        let day = frame(
            1,
            0,
            &[
                tick(OutputPurpose::New, 5),
                tick(OutputPurpose::Converted, 7),
                tick(OutputPurpose::New, -2),
                tick(OutputPurpose::Unknown, 11),
            ],
        );
        let published = rows(assemble(&mut totals, 7, 124, &day, lines()));
        assert_eq!(
            published
                .iter()
                .filter(|row| row.line == LINE_A)
                .map(|row| (row.ordinal, row.purpose(), row.units, row.spent_raw))
                .collect::<Vec<_>>(),
            [
                (0, OutputPurpose::New, 2, Recorded::Value(Some(3))),
                (1, OutputPurpose::Converted, 1, Recorded::Value(Some(7))),
                (2, OutputPurpose::Unknown, 1, Recorded::Value(Some(11))),
            ]
        );
    }

    fn conversions(totals: &mut Totals, hour: i32, captured: &Captured, lines: TableInput) -> TableInput {
        let mut tables: Vec<TableInput> = (0..TABLE_COUNT)
            .map(|_| TableInput::Sampled(unavailable("absent")))
            .collect();
        tables[TableId::ProductionLines.index()] = lines;
        totals.assemble(7, hour, captured, &mut tables);
        totals.written(totals.receipt(&tables[TableId::ProductionLineOutput.index()]));
        tables.swap_remove(TableId::ProductionLineConversions.index())
    }

    #[test]
    fn each_design_converted_from_opens_its_own_row_and_names_its_source() {
        let mut totals = Totals::default();
        let lines = || census(&[(LINE_A, TANK_2, 0), (LINE_B, TANK, 0)]);
        let seeded = conversions(&mut totals, 100, &frame(1, 0, &[]), lines());
        assert_eq!(
            seeded,
            TableInput::Sampled(TableView::Complete(TableRows::ProductionLineConversions(Vec::new())))
        );
        let converting = |conversion, spent| Entry {
            purpose: OutputPurpose::Converted,
            conversion: Some(conversion),
            spending: Some((spent, 0)),
            ..entry(LINE_A, TANK_2, 0, 1, 1)
        };
        let day = [
            converting((ConversionSource::Design, TANK), 5),
            converting((ConversionSource::Design, TANK), 6),
            converting((ConversionSource::NoStock, 0), 7),
            converting((ConversionSource::Design, SHIP), 8),
            converting((ConversionSource::Unreadable, 0), 9),
            entry(LINE_B, TANK, 0, 1, 1),
        ];
        let published = conversions(&mut totals, 124, &frame(1, 0, &day), lines());
        let TableInput::Sampled(TableView::Complete(TableRows::ProductionLineConversions(rows))) = published else {
            panic!("not published: {published:?}");
        };
        let row = |ordinal, source, state: ConversionSource| ProductionLineConversionRow { line: LINE_A, ordinal, source, state: state.raw(), latest_hour: 124 };
        assert_eq!(
            rows,
            [
                row(1, TANK, ConversionSource::Design),
                row(2, 0, ConversionSource::NoStock),
                row(3, SHIP, ConversionSource::Design),
                row(4, 0, ConversionSource::Unreadable),
            ]
        );
        let output = rows_at(&mut totals, 148, lines());
        assert_eq!(
            output
                .iter()
                .filter(|row| row.line == LINE_A)
                .map(|row| (row.ordinal, row.purpose(), row.units, row.spent_raw))
                .collect::<Vec<_>>(),
            [
                (0, OutputPurpose::New, 0, Recorded::Value(Some(0))),
                (1, OutputPurpose::Converted, 2, Recorded::Value(Some(11))),
                (2, OutputPurpose::Converted, 1, Recorded::Value(Some(7))),
                (3, OutputPurpose::Converted, 1, Recorded::Value(Some(8))),
                (4, OutputPurpose::Converted, 1, Recorded::Value(Some(9))),
            ]
        );
        assert_eq!(
            reason(conversions(&mut totals, 172, &frame(1, 6, &[]), skipped())),
            replay_data::cadence::SKIPPED_REASON
        );
    }

    fn rows_at(totals: &mut Totals, hour: i32, lines: TableInput) -> Vec<ProductionLineOutputRow> {
        rows(assemble(totals, 7, hour, &frame(1, 6, &[]), lines))
    }

    #[test]
    fn signed_zero_unit_spending_and_field_local_overflow_survive_publication() {
        let mut totals = Totals::default();
        let lines = [(LINE_A, TANK, ORG)];
        assemble(&mut totals, 7, 100, &frame(1, 0, &[]), census(&lines));
        let mut tick = entry(LINE_A, TANK, ORG, 0, 0);
        tick.spending = Some((i64::MAX, -11));
        let first = rows(assemble(
            &mut totals,
            7,
            124,
            &frame(1, 0, &[tick]),
            census(&lines),
        ));
        assert_eq!(first[0].spent_raw, Recorded::Value(Some(i64::MAX)));
        assert_eq!(first[0].instant_raw, no_instant());
        assert!(first[0].exact);
        assert_eq!(
            (first[0].units, first[0].mio_credit),
            (0, RetiredI64::default())
        );
        tick.spending = Some((1, -7));
        tick.units = 2;
        tick.credit = 2;
        let second = rows(assemble(
            &mut totals,
            7,
            148,
            &frame(1, 1, &[tick]),
            census(&lines),
        ));
        assert_eq!(second[0].spent_raw, Recorded::Value(None));
        assert_eq!(second[0].instant_raw, no_instant());
        assert!(second[0].exact);
        assert_eq!(
            (second[0].units, second[0].mio_credit),
            (2, RetiredI64::default())
        );
        tick.spending = Some((-1, 0));
        let last = rows(assemble(
            &mut totals,
            7,
            172,
            &frame(1, 2, &[tick]),
            census(&[]),
        ));
        assert!(last[0].ended && last[0].exact);
        assert_eq!(last[0].spent_raw, Recorded::Value(None));
        assert_eq!(last[0].instant_raw, no_instant());
    }

    #[test]
    fn totals_count_from_the_branch_start_and_publish_ended_lines_once() {
        let mut totals = Totals::default();
        let lines = [(LINE_A, TANK, ORG), (LINE_B, SHIP, 0)];
        let first = frame(1, 10, &[entry(LINE_A, TANK, ORG, 9, 9)]);
        let published = assemble(&mut totals, 7, 100, &first, census(&lines));
        assert_eq!(
            rows(published),
            [
                row(LINE_A, 0, (TANK, ORG), 0, (false, false)),
                row(LINE_B, 0, (SHIP, 0), 0, (false, false)),
            ]
        );
        let day = frame(
            1,
            11,
            &[
                entry(LINE_A, TANK, ORG, 3, 3),
                entry(LINE_B, SHIP, 0, 0, 2),
                entry(LINE_C, TANK, ORG, 1, 1),
            ],
        );
        let between = rows(assemble(&mut totals, 7, 120, &day, skipped()));
        assert_eq!(between.iter().map(|row| row.units).collect::<Vec<_>>(), [3, 0, 1]);
        assert!(between.iter().all(|row| !row.ended));
        assert_eq!(totals.current_sample(), Some(120));
        let next = frame(
            1,
            14,
            &[
                entry(LINE_A, TANK_2, ORG, 2, 2),
                entry(LINE_B, SHIP, 0, 1, 1),
            ],
        );
        let lines = [(LINE_A, TANK_2, ORG), (LINE_C, TANK, ORG)];
        assert_eq!(
            rows(assemble(&mut totals, 7, 124, &next, census(&lines))),
            [
                row(LINE_A, 0, (TANK, ORG), 3, (false, false)),
                row(LINE_A, 1, (TANK_2, ORG), 2, (false, false)),
                row(LINE_B, 0, (SHIP, 0), 1, (false, true)),
                row(LINE_C, 0, (TANK, ORG), 1, (true, false)),
            ]
        );
        let quiet = frame(1, 16, &[]);
        assert_eq!(
            rows(assemble(&mut totals, 7, 148, &quiet, census(&lines)))
                .iter()
                .map(|row| (row.line, row.ordinal))
                .collect::<Vec<_>>(),
            [(LINE_A, 0), (LINE_A, 1), (LINE_C, 0)]
        );
    }

    #[test]
    fn ended_lines_repeat_until_a_written_frame_holds_their_publication() {
        let mut totals = Totals::default();
        let both = [(LINE_A, TANK, ORG), (LINE_B, SHIP, 0)];
        let only_a = [(LINE_A, TANK, ORG)];
        assemble(&mut totals, 7, 100, &frame(1, 10, &[]), census(&both));
        let ended_b = row(LINE_B, 0, (SHIP, 0), 1, (false, true));
        let day = frame(1, 10, &[entry(LINE_B, SHIP, 0, 1, 1)]);
        let lost = rows(unwritten(&mut totals, 7, 124, &day, census(&only_a)));
        assert_eq!(lost[1], ended_b);
        let again = rows(assemble(
            &mut totals,
            7,
            125,
            &frame(1, 11, &[]),
            census(&only_a),
        ));
        assert_eq!(again[1], ended_b);
        let later = assemble(&mut totals, 7, 148, &frame(1, 11, &[]), census(&only_a));
        assert_eq!(rows(later).len(), 1);
        let day = frame(1, 11, &[entry(LINE_A, TANK, ORG, 2, 2)]);
        let lost = rows(unwritten(&mut totals, 7, 172, &day, census(&[])));
        assert!(lost[0].ended);
        assemble(&mut totals, 7, 173, &frame(1, 12, &[]), skipped());
        let last = assemble(&mut totals, 7, 196, &frame(1, 12, &[]), census(&[]));
        assert!(rows(last).is_empty());
    }

    #[test]
    fn unseen_line_without_mio_keeps_its_producer_in_its_final_publication() {
        let mut totals = Totals::default();
        assemble(&mut totals, 7, 100, &frame(1, 10, &[]), census(&[]));
        let mut delivered = entry(LINE_A, TANK, 0, 3, 3);
        delivered.country = 6001;
        assemble(&mut totals, 7, 101, &frame(1, 10, &[delivered]), skipped());
        let ended = rows(assemble(
            &mut totals,
            7,
            124,
            &frame(1, 11, &[]),
            census(&[]),
        ));
        assert_eq!(
            ended,
            [ProductionLineOutputRow {
                country: 6001,
                ..row(LINE_A, 0, (TANK, 0), 3, (true, true))
            }]
        );
        assert!(
            rows(assemble(
                &mut totals,
                7,
                148,
                &frame(1, 11, &[]),
                census(&[])
            ))
            .is_empty()
        );
    }

    #[test]
    fn producer_change_does_not_relabel_earlier_output() {
        let mut totals = Totals::default();
        assemble(&mut totals, 7, 100, &frame(1, 10, &[]), census(&[]));
        let first = entry(LINE_A, TANK, 0, 3, 3);
        let second = Entry {
            country: 6001,
            ..first
        };
        let published = rows(assemble(
            &mut totals,
            7,
            124,
            &frame(1, 10, &[first, second]),
            census(&[]),
        ));
        assert_eq!(
            published
                .iter()
                .map(|row| (row.ordinal, row.country, row.units))
                .collect::<Vec<_>>(),
            [(0, 5001, 3), (1, 6001, 3)]
        );
    }

    #[test]
    fn lost_ticks_withhold_the_table_until_the_next_branch_resets_it() {
        let lines = [(LINE_A, TANK, ORG)];
        for (broken, expected) in [
            (frame(1, 12, &[]), "production ticks were lost"),
            (
                frame(2, 11, &[]),
                "the production line observation restarted",
            ),
        ] {
            let mut totals = Totals::default();
            assemble(&mut totals, 7, 100, &frame(1, 10, &[]), census(&lines));
            assemble(
                &mut totals,
                7,
                101,
                &frame(1, 10, &[entry(LINE_A, TANK, ORG, 4, 4)]),
                skipped(),
            );
            assert_eq!(
                reason(assemble(&mut totals, 7, 102, &broken, skipped())),
                expected
            );
            assert_eq!(totals.current_sample(), None);
            assert_eq!(
                reason(assemble(
                    &mut totals,
                    7,
                    103,
                    &frame(1, 11, &[]),
                    census(&lines)
                )),
                expected
            );
            let reset = assemble(
                &mut totals,
                8,
                200,
                &frame(1, 11, &[entry(LINE_A, TANK, ORG, 5, 5)]),
                census(&lines),
            );
            assert_eq!(rows(reset)[0].units, 0);
            let later = assemble(
                &mut totals,
                8,
                224,
                &frame(1, 12, &[entry(LINE_A, TANK, ORG, 6, 6)]),
                census(&lines),
            );
            let later = rows(later);
            assert_eq!((later[0].units, later[0].since_hour), (6, 200));
        }
        let mut totals = Totals::default();
        let mut unobserved = Captured::with_capacities(&Capacities::default());
        unobserved.set_drained_for_test(Err("production line hooks are not installed"), &[]);
        assert_eq!(
            reason(assemble(&mut totals, 7, 100, &unobserved, census(&lines))),
            "production line hooks are not installed"
        );
    }

    #[test]
    fn deferred_entries_count_once_and_leave_the_hour_unpublished_until_then() {
        let lines = [(LINE_A, TANK, ORG)];
        let mut totals = Totals::default();
        let mut start = Captured::with_capacities(&Capacities::default());
        start.set_drained_for_test(
            Ok(Drained {
                epoch: 1,
                first: 10,
                cursor: 12,
                copied: 0,
                pending: 2,
            }),
            &[],
        );
        assemble(&mut totals, 7, 100, &start, census(&lines));
        let mut short = Captured::with_capacities(&Capacities::default());
        short.set_drained_for_test(
            Ok(Drained {
                epoch: 1,
                first: 10,
                cursor: 14,
                copied: 3,
                pending: 4,
            }),
            &[
                entry(LINE_A, TANK, ORG, 50, 50),
                entry(LINE_A, TANK, ORG, 60, 60),
                entry(LINE_A, TANK, ORG, 1, 1),
            ],
        );
        assert_eq!(
            reason(assemble(&mut totals, 7, 124, &short, skipped())),
            "production ticks before this hour's sample are still in the log"
        );
        assert_eq!(totals.current_sample(), None);
        let rest = frame(1, 13, &[entry(LINE_A, TANK, ORG, 2, 2)]);
        let published = rows(assemble(&mut totals, 7, 125, &rest, skipped()));
        assert_eq!(totals.current_sample(), Some(125));
        assert_eq!(
            (published[0].units, published[0].mio_credit),
            (3, RetiredI64::default())
        );
    }

    #[test]
    fn mixed_common_indices_and_unknown_delivery_preserve_spending_and_refuse_units() {
        use engine_production::line_output_sites::RocketFailure;
        let mut totals = Totals::default();
        let lines = [(LINE_A, TANK, ORG)];
        assemble(&mut totals, 7, 100, &frame(1, 0, &[]), census(&lines));
        let mut first = entry(LINE_A, TANK, ORG, 3, 3);
        first.spending = Some((11, 0));
        let mut second = entry(LINE_A, TANK, ORG, 4, 4);
        second.spending = Some((13, 0));
        let mixed = [
            Entry {
                kind: OutputKind::Spending(RocketFailure::None),
                country: 5001,
                variant: SHIP,
                spending: Some((-7, 0)),
                exact: true,
                ..Entry::default()
            },
            first,
            Entry {
                kind: OutputKind::UnknownDelivery,
                ..Entry::default()
            },
            Entry {
                kind: OutputKind::Delivery { units_known: true },
                country: 5001,
                variant: SHIP,
                units: -2,
                exact: true,
                ..Entry::default()
            },
            second,
        ];
        let equipment = rows(assemble(
            &mut totals,
            7,
            124,
            &frame(1, 0, &mixed),
            census(&lines),
        ));
        assert_eq!(equipment.len(), 1);
        assert_eq!(
            (equipment[0].units, equipment[0].mio_credit),
            (7, RetiredI64::default())
        );
        assert_eq!(equipment[0].spent_raw, Recorded::Value(Some(24)));
        assert!(!equipment[0].exact);
        let rocket = totals.rocket_publication(&census(&lines)).unwrap().unwrap();
        let world = rocket
            .iter()
            .find(|row| (row.country, row.variant) == (0, 0))
            .unwrap();
        assert!(world.exact && !world.units_exact);
        assert_eq!(
            (world.ticks, world.deliveries, world.inexact_deliveries),
            (1, 2, 1)
        );
        let design = rocket.iter().find(|row| row.variant == SHIP).unwrap();
        assert_eq!((design.spent_raw, design.units), (-7, -2));
        assert!(design.exact && design.units_exact);
        let repeated = rows(assemble(
            &mut totals,
            7,
            125,
            &frame(1, 0, &mixed),
            census(&lines),
        ));
        assert_eq!(
            (repeated[0].units, repeated[0].spent_raw),
            (7, Recorded::Value(Some(24)))
        );
        let quiet = rows(assemble(
            &mut totals,
            7,
            148,
            &frame(1, 5, &[]),
            census(&lines),
        ));
        assert!(!quiet[0].exact);
        let world_again = totals.rocket_publication(&census(&lines)).unwrap().unwrap();
        assert_eq!(
            world_again
                .iter()
                .find(|row| row.country == 0)
                .unwrap()
                .deliveries,
            2
        );
        let reset = rows(assemble(
            &mut totals,
            8,
            200,
            &frame(1, 5, &[]),
            census(&lines),
        ));
        assert!(reset[0].exact);
        assert_eq!(reset[0].units, 0);
    }

    fn queue(
        totals: &mut Totals,
        hour: i32,
        lines: &[(u64, u64, u64)],
    ) -> (Vec<ProductionLineOutputRow>, Receipt) {
        let output = unwritten(totals, 7, hour, &frame(1, 10, &[]), census(lines));
        let receipt = totals.receipt(&output);
        (rows(output), receipt)
    }

    fn ended(rows: &[ProductionLineOutputRow]) -> Vec<u64> {
        rows.iter()
            .filter(|row| row.ended)
            .map(|row| row.line)
            .collect()
    }

    #[test]
    fn ticks_after_an_unwritten_end_survive_its_late_write() {
        let mut totals = Totals::default();
        let lines = [(LINE_A, TANK, ORG)];
        assemble(&mut totals, 7, 100, &frame(1, 10, &[]), census(&lines));
        let (ended, receipt) = queue(&mut totals, 124, &[]);
        assert_eq!(ended[0].units, 0);
        let late = rows(unwritten(
            &mut totals,
            7,
            125,
            &frame(1, 10, &[entry(LINE_A, TANK, ORG, 2, 2)]),
            census(&[]),
        ));
        totals.written(receipt);
        let (after, _) = queue(&mut totals, 148, &[]);
        assert_eq!(after, late);
        assert_eq!((after[0].units, after[0].ended), (2, true));
    }

    #[test]
    fn a_late_write_never_retires_a_reused_handle_or_a_new_branch_line() {
        let mut totals = Totals::default();
        let lines = [(LINE_A, TANK, ORG)];
        assemble(&mut totals, 7, 100, &frame(1, 10, &[]), census(&lines));
        let (ended_rows, receipt) = queue(&mut totals, 124, &[]);
        assert!(ended_rows[0].ended);
        let (reused, _) = queue(&mut totals, 148, &lines);
        assert!(!reused[0].ended);
        totals.written(receipt);
        let (live, old) = queue(&mut totals, 172, &lines);
        assert_eq!(
            live.iter()
                .map(|row| (row.line, row.ended))
                .collect::<Vec<_>>(),
            [(LINE_A, false)]
        );
        queue(&mut totals, 196, &[]);
        let (_, gone) = queue(&mut totals, 220, &[]);
        let output = unwritten(&mut totals, 8, 300, &frame(1, 10, &[]), census(&lines));
        assert!(!rows(output)[0].ended);
        let new_branch = unwritten(&mut totals, 8, 324, &frame(1, 10, &[]), census(&[]));
        assert!(rows(new_branch)[0].ended);
        totals.written(old);
        totals.written(gone);
        let output = unwritten(&mut totals, 8, 348, &frame(1, 10, &[]), census(&[]));
        assert_eq!(ended(&rows(output)), [LINE_A]);
    }
}
