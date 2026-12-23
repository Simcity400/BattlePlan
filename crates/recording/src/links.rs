use recording_format::{Field, OwnedCell, RecordingFile, Refused, RunDir, RunStart, scan};
use replay_columnar::store::Store;
use replay_data::rows::{ClockRow, TableId};
use replay_data::{BranchId, Hour};
use replay_recording::branches::{BranchReason, BranchStart};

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
    read_counters(file, dir, hour).ok().flatten()
}

pub fn read_counters(file: &RecordingFile, dir: &RunDir, hour: Hour) -> Result<Option<Counters>, Refused> {
    let clock = recording_format::TableId::from(TableId::Clock);
    let Some(at) = dir.tables.iter().position(|held| held.spec.table == clock) else { return Ok(None) };
    let spec = &dir.tables[at].spec;
    let Some(alive) = spec.column(Field::Alive) else { return Ok(None) };
    let Some(alive) = scan::column_at(file, dir, at, alive, hour)? else { return Ok(None) };
    let Some(ordinal) = alive.iter().position(|cell| matches!(cell, OwnedCell::Number(_))) else { return Ok(None) };
    let mut held = [None; COUNTER_FIELDS.len()];
    for (counter, name) in held.iter_mut().zip(COUNTER_FIELDS) {
        let Some(column) = clock_column(name).and_then(|column| u16::try_from(column).ok()).and_then(|column| spec.column(Field::Value(column))) else { continue };
        let Some(cells) = scan::column_at(file, dir, at, column, hour)? else { return Ok(None) };
        *counter = match cells.get(ordinal) {
            Some(&OwnedCell::Number(value)) if value != recording_format::cell::OPTIONAL_NONE => Some(value as u32),
            Some(OwnedCell::Bytes(_)) | None => return Ok(None),
            _ => None,
        };
    }
    Ok(Some(held))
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

    pub(crate) fn recorded_before(&self, hour: Hour) -> Option<Hour> {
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
    read_rereads(file, parent, child, join_hour).unwrap_or(false)
}

pub fn read_rereads(file: &RecordingFile, parent: &RunDir, child: &RunDir, join_hour: Hour) -> Result<bool, Refused> {
    let rereading = Rereading::of(parent, &child.start, join_hour);
    Ok(rereading.possible() && rereading.confirmed(read_counters(file, parent, join_hour)?.as_ref(), read_counters(file, child, join_hour)?.as_ref()))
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
