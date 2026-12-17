use super::output_continuity::OutputMap;
use super::output_continuity::{self, Progress, Reasons, State};
pub use super::output_continuity::{Receipt, holds_publication};
use crate::construction_ic::{Drained, Entry};
use crate::table_conversion::unavailable;
use engine_allocation::{collect_vec, mul, owned_vec, reserve_map};
use engine_production::construction_ic_sites::Identity;
use replay_data::{
    BranchId, rows::BuildingConstructionRow, rows::ConstructionCompletion,
    rows::ConstructionLineOutputRow, rows::RailwayConstructionRow, rows::Recorded, rows::TableId,
    rows::TableRows,
};
use replay_frame::{frame::TableInput, frame::TableView};
use std::{
    io,
    sync::atomic::{AtomicU64, Ordering},
};

static IDENTITY_CONFLICTS: AtomicU64 = AtomicU64::new(0);

pub fn identity_conflicts() -> u64 {
    IDENTITY_CONFLICTS.load(Ordering::Relaxed)
}

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::ConstructionLineOutput];

pub const ASSEMBLED_BY_SPOOL: &str =
    "assembled by the spool from the construction output the hooks observed";

pub use super::output_continuity::Capacities;
pub struct Observation;
impl output_continuity::Observation for Observation {
    type Entry = Entry;
    const ASSEMBLED_BY_SPOOL: &'static str = ASSEMBLED_BY_SPOOL;
    /// # Safety
    /// Only the admitted hour's sole observer boundary (or an isolated test holding
    /// `construction_ic::test_lock()`) may drain the live construction-IC interval once while its
    /// storage remains live.
    unsafe fn drain(entries: &mut Vec<Entry>) -> Result<Drained, &'static str> {
        crate::construction_ic::drain(entries)
    }
}
pub type Captured = output_continuity::Captured<Observation>;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Line {
    first_hour: i32,
    railway: bool,
    identity: Option<Identity>,
    identity_conflicted: bool,
    construction: i64,
    bank: i64,
    carry: i64,
    repair: i64,
    instant: i64,
    instant_seen: bool,
    ticks: i32,
    repair_ticks: i32,
    linked: bool,
    unknown_share: bool,
    ended: Option<u64>,
    completion: Option<ConstructionCompletion>,
    count_reset: i64,
    built: i64,
    repaired: i64,
    levels_unknown: bool,
}

impl Line {
    fn observe_identity(&mut self, identity: Identity) {
        if self.identity_conflicted {
            return;
        }
        if self
            .identity
            .is_some_and(|held| held.country != identity.country)
        {
            self.identity = None;
            self.identity_conflicted = true;
            IDENTITY_CONFLICTS.fetch_add(1, Ordering::Relaxed);
        } else {
            self.identity = Some(identity);
        }
    }

    fn census_identity(&mut self, identity: Identity) {
        if !self.identity_conflicted {
            self.identity.get_or_insert(identity);
        }
    }
}

#[derive(Debug, Default)]
pub struct Totals {
    shared: output_continuity::Totals<Line>,
}

enum Census<'a, T> {
    Rows(&'a [T]),
    Skipped,
    Missing(&'static str),
}

fn census<'a, T>(
    input: &'a TableInput,
    rows: impl Fn(&'a TableRows) -> Option<&'a [T]>,
    missing: &'static str,
) -> Census<'a, T> {
    match input {
        TableInput::Sampled(TableView::Complete(table)) => {
            rows(table).map_or(Census::Missing(missing), Census::Rows)
        }
        TableInput::SharedComplete(table) => {
            rows(table).map_or(Census::Missing(missing), Census::Rows)
        }
        TableInput::Sampled(TableView::Unavailable { reason })
            if reason == replay_data::cadence::SKIPPED_REASON =>
        {
            Census::Skipped
        }
        _ => Census::Missing(missing),
    }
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
        let published = self.publish(
            hour,
            &tables[TableId::BuildingConstruction.index()],
            &tables[TableId::RailwayConstruction.index()],
        );
        self.shared.carry(&published, carried);
        tables[TableId::ConstructionLineOutput.index()] = TableInput::Sampled(published);
    }

    pub fn receipt(&self, output: &TableInput) -> Receipt {
        self.shared.receipt(output)
    }
    pub fn written(&mut self, receipt: Receipt) {
        self.shared.written(receipt);
    }

    fn observe(&mut self, branch: BranchId, hour: i32, captured: &Captured) -> io::Result<()> {
        let progress = self.shared.observe(
            branch,
            hour,
            captured.drained,
            &Reasons {
                first: "the branch's first frame drained no output",
                restarted: "the construction line observation restarted",
                lost: "construction output was lost",
                absent: "a frame drained no output",
            },
        );
        match progress {
            Progress::Restart => {}
            Progress::Entries(range) => {
                reserve_map(&mut self.shared.lines, mul(range.len(), 2)?)?;
                for entry in &captured.handed_over()[range] {
                    if let Err(reason) = add(&mut self.shared.lines, entry, hour) {
                        self.shared.state = State::Withheld(reason);
                        break;
                    }
                }
            }
            Progress::None => {}
        }
        Ok(())
    }

    fn publish(&mut self, hour: i32, buildings: &TableInput, railways: &TableInput) -> TableView {
        let since_hour = match &self.shared.state {
            State::Observing { since_hour, .. } => *since_hour,
            State::Withheld(reason) => return unavailable(reason),
        };
        let buildings = census(
            buildings,
            |table| match table {
                TableRows::BuildingConstruction(rows) => Some(rows),
                _ => None,
            },
            "BuildingConstruction is incomplete at this hour",
        );
        let railways = census(
            railways,
            |table| match table {
                TableRows::RailwayConstruction(rows) => Some(rows),
                _ => None,
            },
            "RailwayConstruction is incomplete at this hour",
        );
        let (buildings, railways) = match (buildings, railways) {
            (Census::Rows(buildings), Census::Rows(railways)) => (buildings, railways),
            (Census::Skipped, Census::Skipped) => {
                return unavailable(replay_data::cadence::SKIPPED_REASON);
            }
            (Census::Missing(reason), _) | (_, Census::Missing(reason)) => {
                return unavailable(reason);
            }
            _ => return unavailable("the construction queues were not read together"),
        };
        if !self.shared.complete {
            return unavailable(
                "construction output before this hour's sample is still in the log",
            );
        }
        TableView::Complete(TableRows::ConstructionLineOutput(owned_vec(
            self.rows(hour, since_hour, buildings, railways),
        )))
    }

    fn rows(
        &mut self,
        hour: i32,
        since_hour: i32,
        buildings: &[BuildingConstructionRow],
        railways: &[RailwayConstructionRow],
    ) -> io::Result<Vec<ConstructionLineOutputRow>> {
        let mut live: OutputMap<bool> = OutputMap::default();
        reserve_map(
            &mut live,
            engine_allocation::add(buildings.len(), railways.len())?,
        )?;
        for row in buildings {
            live.insert(row.id, false);
        }
        for row in railways {
            live.insert(row.id, true);
        }
        let publication = self
            .shared
            .prepare_publication(hour, live.keys().copied())?;
        reserve_map(&mut self.shared.lines, live.len())?;
        let baseline = &self.shared.census;
        for (&handle, &railway) in &live {
            self.shared.lines.entry(handle).or_insert_with(|| Line {
                first_hour: hour,
                railway,
                ..Line::default()
            });
        }
        for row in buildings {
            self.shared
                .lines
                .get_mut(&row.id)
                .unwrap()
                .census_identity(Identity {
                    country: row.country,
                    building_type: row.building_type,
                    target_flags: row.target_flags,
                    target_location: row.target_location,
                    target_state: row.target_state,
                    target_country: row.target_country,
                    ..Identity::default()
                });
        }
        for row in railways {
            self.shared
                .lines
                .get_mut(&row.id)
                .unwrap()
                .census_identity(Identity {
                    country: row.country,
                    route_first: row.route.first().copied(),
                    route_last: row.route.last().copied(),
                    ..Identity::default()
                });
        }
        let mut rows = collect_vec(self.shared.lines.iter_mut().map(|(&handle, line)| {
            line.ended = if live.contains_key(&handle) {
                None
            } else {
                line.ended.or(Some(publication))
            };
            let observed_since_creation = baseline.observed_since_creation(handle, line.first_hour);
            ConstructionLineOutputRow {
                line: handle,
                railway: line.railway,
                construction_raw: line.construction,
                bank_raw: line.bank,
                carry_raw: line.carry,
                exact: !line.instant_seen && !line.unknown_share,
                repair_raw: line.repair,
                instant_raw: line.instant,
                ticks: line.ticks,
                repair_ticks: line.repair_ticks,
                since_hour,
                observed_since_creation,
                linked: line.linked,
                ended: line.ended.is_some(),
                completion: Recorded::Value(line.completion),
                count_reset: Recorded::Value(line.count_reset),
                country: Recorded::Value(line.identity.map(|identity| identity.country)),
                building_type: Recorded::Value(
                    line.identity
                        .filter(|_| !line.railway)
                        .map(|identity| identity.building_type),
                ),
                target_flags: Recorded::Value(
                    line.identity
                        .filter(|_| !line.railway)
                        .map(|identity| identity.target_flags),
                ),
                target_location: Recorded::Value(
                    line.identity
                        .filter(|_| !line.railway)
                        .map(|identity| identity.target_location),
                ),
                target_state: Recorded::Value(
                    line.identity
                        .filter(|_| !line.railway)
                        .map(|identity| identity.target_state),
                ),
                target_country: Recorded::Value(
                    line.identity
                        .filter(|_| !line.railway)
                        .map(|identity| identity.target_country),
                ),
                route_first: Recorded::Value(
                    line.identity
                        .filter(|_| line.railway)
                        .and_then(|identity| identity.route_first),
                ),
                route_last: Recorded::Value(
                    line.identity
                        .filter(|_| line.railway)
                        .and_then(|identity| identity.route_last),
                ),
                built_levels: counted(line, line.built),
                repaired_levels: counted(line, line.repaired),
            }
        }))?;
        rows.sort_unstable_by_key(|row| row.line);
        self.shared.published(publication);
        Ok(rows)
    }
}

fn counted(line: &Line, count: i64) -> Recorded<Option<i64>> {
    Recorded::Value((!line.railway && !line.levels_unknown).then_some(count))
}

fn add(lines: &mut OutputMap<Line>, entry: &Entry, hour: i32) -> Result<(), &'static str> {
    let line = lines.entry(entry.line).or_insert_with(|| Line {
        first_hour: hour,
        railway: entry.railway,
        ..Line::default()
    });
    if line.railway != entry.railway {
        return Err("construction output line changed kind");
    }
    if let Some(identity) = entry.identity {
        line.observe_identity(identity);
    }
    line.ended = None;
    if let Some(levels) = entry.levels {
        if line.railway {
            return Err("construction level counts named a railway line");
        }
        line.levels_unknown |= levels.unknown;
        let sum = |a: i64, b: u32| a.checked_add(i64::from(b)).ok_or("construction level count overflow");
        line.built = sum(line.built, levels.built)?;
        line.repaired = sum(line.repaired, levels.repaired)?;
        return Ok(());
    }
    if let Some(completion) = entry.completion {
        if completion.hour > hour
            || (completion.cancelled && !entry.railway)
            || line
                .completion
                .is_some_and(|previous| previous != completion)
        {
            return Err("construction completion outcome inconsistent");
        }
        line.completion = Some(completion);
        line.linked |= entry.linked_completion;
        line.unknown_share |= entry.linked_completion;
        return Ok(());
    }
    if line.completion.is_some() {
        return Err("construction output after native completion");
    }
    if let Some(count) = entry.count_reset {
        line.count_reset = line
            .count_reset
            .checked_add(i64::from(count))
            .ok_or("construction count reset total overflow")?;
        return Ok(());
    }
    let sum = |a: i64, b: i64| a.checked_add(b).ok_or("construction output total overflow");
    if entry.instant {
        line.instant = sum(line.instant, entry.amount)?;
        line.instant_seen = true;
    } else if entry.carry {
        line.carry = sum(line.carry, entry.amount)?;
    } else {
        let total = if entry.repair {
            &mut line.repair
        } else {
            &mut line.construction
        };
        *total = sum(*total, entry.amount.wrapping_sub(entry.bank))?;
        line.bank = sum(line.bank, entry.bank)?;
    }
    line.ticks = line
        .ticks
        .checked_add(i32::from(!entry.carry))
        .ok_or("construction output tick overflow")?;
    line.repair_ticks = line
        .repair_ticks
        .checked_add(i32::from(entry.repair && !entry.carry))
        .ok_or("construction output repair tick overflow")?;
    line.linked |= entry.partner.is_some();
    if let Some(partner) = entry.partner {
        let secondary = lines.entry(partner).or_insert_with(|| Line {
            first_hour: hour,
            ..Line::default()
        });
        if secondary.railway {
            return Err("construction output partner is a railway");
        }
        secondary.linked = true;
        secondary.unknown_share = true;
        secondary.ended = None;
    }
    Ok(())
}
