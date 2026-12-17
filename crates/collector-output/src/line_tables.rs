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
            .publication(&tables[TableId::ProductionLines.index()])
        {
            Ok(Ok(rows)) => TableView::Complete(TableRows::RocketProductionOutput(rows)),
            Ok(Err(reason)) => unavailable(reason),
            Err(_) => return,
        };
        tables[TableId::RocketProductionOutput.index()] = TableInput::Sampled(rockets);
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
        let census = match lines {
            TableInput::Sampled(TableView::Complete(TableRows::ProductionLines(rows))) => rows,
            TableInput::SharedComplete(rows) => match &**rows {
                TableRows::ProductionLines(rows) => rows,
                _ => return both("ProductionLines holds another table"),
            },
            TableInput::Sampled(TableView::Unavailable { reason })
                if reason == replay_data::cadence::SKIPPED_REASON =>
            {
                return both(replay_data::cadence::SKIPPED_REASON);
            }
            _ => return both("ProductionLines is incomplete at this hour"),
        };
        if !self.shared.complete {
            return both("production ticks before this hour's sample are still in the log");
        }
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
        census: &[ProductionLineRow],
    ) -> io::Result<(Vec<ProductionLineOutputRow>, Vec<ProductionLineConversionRow>)> {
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
            line.ended = if live(handle) {
                None
            } else {
                line.ended.or(Some(publication))
            };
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
        self.shared.published(publication);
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
