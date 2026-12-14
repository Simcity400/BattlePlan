use recording_format::{Field, OwnedCell, RecordingFile, RunDir, RunStart, scan};
use replay_columnar::store::Store;
use replay_data::rows::{ClockRow, TableId};
use replay_data::{BranchId, Hour};
use replay_frame::branches::{BranchReason, BranchStart};

pub trait Clocks {
    fn at(&mut self, segment: BranchId, hour: Hour) -> Option<Counters>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    Counters,
    Only,
    Process,
    Unrecorded,
    Unconfirmed,
    Chosen,
}

impl Evidence {
    pub fn open(self) -> bool {
        matches!(self, Self::Unconfirmed | Self::Unrecorded | Self::Chosen)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub segment: BranchId,
    pub parent: Option<BranchId>,
    pub evidence: Evidence,
    pub candidates: Vec<BranchId>,
}

pub type Counters = [Option<u32>; 13];

pub fn counters(clock: &ClockRow) -> Counters {
    let signed = |value: Option<i32>| value.map(|value| value as u32);
    [
        clock.debug_current_ref_id,
        signed(clock.unit),
        signed(clock.order_index),
        signed(clock.front_index),
        signed(clock.theatre_index),
        signed(clock.theater_group_index),
        signed(clock.military_deployment_line_index),
        signed(clock.military_deployment_conveyor_index),
        signed(clock.equipment_variant_index),
        signed(clock.country_leader_index),
        signed(clock.navy_id),
        signed(clock.land_combat_id),
        signed(clock.multiplayer_random_count),
    ]
}

fn clock_column(name: &str) -> Option<usize> {
    (0..TableId::Clock.schema().len()).find(|&column| TableId::Clock.field_name(column) == Some(name))
}

const COUNTER_FIELDS: [&str; 13] = [
    "debug_current_ref_id",
    "unit",
    "order_index",
    "front_index",
    "theatre_index",
    "theater_group_index",
    "military_deployment_line_index",
    "military_deployment_conveyor_index",
    "equipment_variant_index",
    "country_leader_index",
    "navy_id",
    "land_combat_id",
    "multiplayer_random_count",
];

pub fn store_counters(store: &Store) -> Option<Counters> {
    let view = store.view(TableId::Clock.index());
    let slot = view.rows().next()?;
    Some(COUNTER_FIELDS.map(|name| view.number(clock_column(name)?, slot).map(|value| value as u32)))
}

pub fn run_counters(file: &RecordingFile, dir: &RunDir, hour: Hour) -> Option<Counters> {
    let clock = recording_format::TableId::from(TableId::Clock);
    let at = dir.tables.iter().position(|held| held.spec.table == clock)?;
    let spec = &dir.tables[at].spec;
    let alive = scan::column_at(file, dir, at, spec.column(Field::Alive)?, hour).ok()??;
    let ordinal = alive.iter().position(|cell| matches!(cell, OwnedCell::Number(_)))?;
    let mut held = [None; COUNTER_FIELDS.len()];
    for (counter, name) in held.iter_mut().zip(COUNTER_FIELDS) {
        let field = Field::Value(u16::try_from(clock_column(name)?).ok()?);
        let Some(column) = spec.column(field) else { continue };
        let cells = scan::column_at(file, dir, at, column, hour).ok()??;
        *counter = match cells.get(ordinal)? {
            &OwnedCell::Number(value) if value != recording_format::cell::OPTIONAL_NONE => Some(value as u32),
            OwnedCell::Bytes(_) => return None,
            _ => None,
        };
    }
    Some(held)
}

pub fn follows(before: &Counters, seen: &Counters) -> bool {
    verdict(before, seen) == Verdict::Allows
}

fn advance(from: u32, to: u32) -> i64 {
    i64::from(to.wrapping_sub(from) as i32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Unknown,
    Contradicts,
    Allows,
}

fn verdict(before: &Counters, seen: &Counters) -> Verdict {
    let mut compared = false;
    for k in 0..before.len() {
        let (Some(from), Some(now)) = (before[k], seen[k]) else {
            continue;
        };
        compared = true;
        if advance(from, now) < 0 {
            return Verdict::Contradicts;
        }
    }
    if compared {
        Verdict::Allows
    } else {
        Verdict::Unknown
    }
}

pub struct Extent {
    pub start: BranchStart,
    pub first: Hour,
    pub last: Hour,
    pub recorded: Vec<(Hour, Hour)>,
}

impl Extent {
    pub fn records(&self, hour: Hour) -> bool {
        let at = self.recorded.partition_point(|(_, last)| *last < hour);
        self.recorded.get(at).is_some_and(|(first, _)| *first <= hour)
    }

    pub fn recorded_before(&self, hour: Hour) -> Option<Hour> {
        let at = self.recorded.partition_point(|(first, _)| *first < hour);
        at.checked_sub(1)
            .map(|at| self.recorded[at].1.min(hour - 1))
    }

    pub fn first_recorded(&self) -> Option<Hour> {
        self.recorded.first().map(|(first, _)| *first)
    }
}

pub struct Rereading {
    pub parent_through: Hour,
    pub join_hour: Hour,
    pub first: Hour,
    pub loaded: Option<Hour>,
}

impl Rereading {
    pub fn of(parent: &RunDir, child: &RunStart, join_hour: Hour) -> Self {
        Self { parent_through: parent.through, join_hour, first: child.first, loaded: child.loaded }
    }

    pub fn possible(&self) -> bool {
        self.first == self.join_hour && self.parent_through == self.first && self.loaded.is_none_or(|hour| hour == self.first)
    }

    pub fn confirmed(&self, parent: Option<&Counters>, child: Option<&Counters>) -> bool {
        self.possible() && parent.zip(child).is_some_and(|(parent, child)| follows(parent, child))
    }
}

pub fn rereads(file: &RecordingFile, parent: &RunDir, child: &RunDir, join_hour: Hour) -> bool {
    let rereading = Rereading::of(parent, &child.start, join_hour);
    rereading.possible() && rereading.confirmed(run_counters(file, parent, join_hour).as_ref(), run_counters(file, child, join_hour).as_ref())
}

pub fn join_hour(start: &BranchStart, first_recorded: Hour) -> Hour {
    start.loaded_hour.filter(|hour| *hour < first_recorded).map_or(first_recorded, |hour| hour + 1)
}

pub fn found_link(
    clocks: &mut dyn Clocks,
    earlier: &[Extent],
    unseen: &[(BranchId, Hour, Hour)],
    starts: &[BranchId],
    extent: &Extent,
) -> Link {
    let id = extent.start.id;
    let none = Link {
        segment: id,
        parent: None,
        evidence: Evidence::Unconfirmed,
        candidates: Vec::new(),
    };
    let Some(seen_hour) = extent.first_recorded() else {
        return none;
    };
    let cut = join_hour(&extent.start, seen_hour);
    let saved = cut.saturating_sub(1);
    let seen = clocks.at(id, seen_hour);

    if extent.start.reason == BranchReason::HourDiscontinuity
        && let Some(before) = earlier.last()
        && before.start.session == extent.start.session
        && before.last < extent.first
        && !starts
            .iter()
            .any(|&held| before.start.id < held && held < id)
    {
        return Link {
            segment: id,
            parent: Some(before.start.id),
            evidence: Evidence::Process,
            candidates: Vec::new(),
        };
    }

    let judge = |clocks: &mut dyn Clocks, held: &Extent, before: Hour| -> Verdict {
        if !held.records(before) {
            return Verdict::Unknown;
        }
        let Some(seen) = seen else {
            return Verdict::Unknown;
        };
        let Some(from) = clocks.at(held.start.id, before) else {
            return Verdict::Unknown;
        };
        verdict(&from, &seen)
    };

    let played: Vec<(&Extent, Verdict)> = earlier
        .iter()
        .filter(|held| held.first <= saved && saved <= held.last)
        .map(|held| (held, judge(clocks, held, saved)))
        .collect();
    if !played.is_empty() {
        let allowed: Vec<BranchId> = played
            .iter()
            .filter(|(_, verdict)| *verdict == Verdict::Allows)
            .map(|(held, _)| held.start.id)
            .collect();
        let open: Vec<BranchId> = played
            .iter()
            .filter(|(_, verdict)| *verdict != Verdict::Contradicts)
            .map(|(held, _)| held.start.id)
            .collect();
        let gapped = unseen
            .iter()
            .any(|&(held, first, last)| held < id && first <= saved && saved <= last);
        if allowed.len() == 1 && open.len() == 1 && !gapped {
            return Link {
                segment: id,
                parent: Some(allowed[0]),
                evidence: if played.len() == 1 {
                    Evidence::Only
                } else {
                    Evidence::Counters
                },
                candidates: Vec::new(),
            };
        }
        let candidates = if open.is_empty() {
            played.iter().map(|(held, _)| held.start.id).collect()
        } else {
            open
        };
        return Link {
            segment: id,
            parent: candidates.last().copied(),
            evidence: Evidence::Unconfirmed,
            candidates,
        };
    }

    let before: Vec<(&Extent, Verdict)> = earlier
        .iter()
        .filter_map(|held| {
            let last = held.recorded_before(cut)?;
            Some((held, judge(clocks, held, last)))
        })
        .collect();
    let allowed: Vec<BranchId> = before
        .iter()
        .filter(|(_, verdict)| *verdict != Verdict::Contradicts)
        .map(|(held, _)| held.start.id)
        .collect();
    let candidates = if allowed.is_empty() {
        before.iter().map(|(held, _)| held.start.id).collect()
    } else {
        allowed
    };
    match candidates.last() {
        Some(parent) => Link {
            segment: id,
            parent: Some(*parent),
            evidence: Evidence::Unrecorded,
            candidates,
        },
        None => none,
    }
}

#[cfg(test)]
mod tests {
    use super::{ClockRow, Counters, Field, RecordingFile, Rereading, TableId, Verdict, clock_column, counters, run_counters, verdict};
    use recording_format::{Cell, Class, ColumnKind, FileWriter, Refresh, RunId, RunStart, StartReason, TableSpec};
    use std::sync::Arc;

    fn clock(count: u32, random: i32) -> Counters {
        let mut held = [Some(count); 13];
        held[12] = Some(random as u32);
        held
    }

    #[test]
    fn counters_only_ever_rule_a_history_out() {
        let before = clock(100, -5);
        assert_eq!(verdict(&before, &clock(110, 61)), Verdict::Allows);
        assert_eq!(verdict(&before, &clock(99, 61)), Verdict::Contradicts);
        assert_eq!(
            verdict(&clock(100, i32::MAX - 3), &clock(101, i32::MIN + 4)),
            Verdict::Allows
        );
        let mut unread = [None; 13];
        assert_eq!(verdict(&unread, &clock(1, 1)), Verdict::Unknown);
        unread[3] = Some(5);
        assert_eq!(verdict(&unread, &clock(4, 1)), Verdict::Contradicts);
    }

    #[test]
    fn a_session_reads_its_parents_hour_again_only_from_a_save_of_the_last_hour_the_parent_read() {
        let at = |parent_through, first, loaded| Rereading { parent_through, join_hour: 10, first, loaded };
        let read = clock(100, 5);
        assert!(at(10, 10, None).confirmed(Some(&read), Some(&clock(104, 9))), "a session begun from the save of the parent's last hour");
        assert!(at(10, 10, Some(10)).possible(), "a load witnessed at that same hour");
        assert!(!at(12, 10, None).possible(), "a parent that read later hours may have saved before its read of the join hour");
        assert!(!at(10, 10, Some(9)).possible(), "a load of the hour before joins the hour after it, which the parent played in another history");
        assert!(!at(10, 11, None).possible(), "a session begun after the join hour read no copy of it");
        assert!(!at(10, 10, None).confirmed(Some(&read), Some(&clock(99, 9))), "a counter behind the parent's reading shows the save came before it");
        assert!(!at(10, 10, None).confirmed(Some(&read), None), "an unread clock confirms nothing");
    }

    #[test]
    fn a_damaged_counter_cannot_turn_a_contradiction_into_a_confirmed_load() {
        let mut writer = FileWriter::create(Vec::new()).unwrap();
        let run = RunId(0);
        let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None };
        let started = writer.begin_run(run, start).unwrap();
        let unit = clock_column("unit").unwrap() as u16;
        let order = clock_column("order_index").unwrap() as u16;
        let fields = vec![(ColumnKind::Number, Class::Hourly); usize::from(order) + 1];
        let index = started.declare(TableSpec::state(TableId::Clock.into(), Refresh::Hourly, false, &fields));
        let clock = started.state(index).unwrap();
        let row = clock.born(0);
        clock.set(row, clock_column("debug_current_ref_id").unwrap() as u16, Cell::number(recording_format::cell::OPTIONAL_NONE));
        clock.set(row, unit, Cell::number(100));
        clock.set(row, order, Cell::number(5));
        writer.end_hour(run, 0).unwrap();
        writer.finish_run(run).unwrap();

        let mut bytes = writer.into_sink();
        let file = RecordingFile::open(Arc::new(bytes.clone())).unwrap();
        let dir = file.run_dir(run).unwrap();
        let before = run_counters(&file, &dir, 0).expect("a missing optional counter and absent trailing columns still allow comparison");
        assert_eq!(before, counters(&ClockRow { unit: Some(100), order_index: Some(5), ..Default::default() }));
        let seen = counters(&ClockRow { unit: Some(90), order_index: Some(6), ..Default::default() });
        assert_eq!(verdict(&before, &seen), Verdict::Contradicts);
        let column = dir.tables[index as usize].spec.column(Field::Value(unit)).unwrap();
        let extent = file.epoch_entry(&dir, index as usize, column, 0).unwrap().unwrap().parts[0].extent;
        bytes[extent.offset as usize] ^= 0x5A;
        let damaged = RecordingFile::open(Arc::new(bytes)).unwrap();
        assert_eq!(run_counters(&damaged, &dir, 0), None, "the advancing order counter alone would wrongly confirm this load");
    }
}
