use recording_format::{Field, OwnedCell, RecordingFile, RunDir, scan};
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

fn clock_row(value: impl Fn(&str) -> Option<i64>) -> ClockRow {
    let signed = |name: &str| value(name).map(|held| held as i32);
    ClockRow {
        debug_current_ref_id: value("debug_current_ref_id").map(|held| held as u32),
        unit: signed("unit"),
        order_index: signed("order_index"),
        front_index: signed("front_index"),
        theatre_index: signed("theatre_index"),
        theater_group_index: signed("theater_group_index"),
        military_deployment_line_index: signed("military_deployment_line_index"),
        military_deployment_conveyor_index: signed("military_deployment_conveyor_index"),
        equipment_variant_index: signed("equipment_variant_index"),
        country_leader_index: signed("country_leader_index"),
        navy_id: signed("navy_id"),
        land_combat_id: signed("land_combat_id"),
        multiplayer_random_count: signed("multiplayer_random_count"),
        ..ClockRow::default()
    }
}

pub fn store_counters(store: &Store) -> Option<Counters> {
    let view = store.view(TableId::Clock.index());
    let slot = view.rows().next()?;
    Some(counters(&clock_row(|name| view.number(clock_column(name)?, slot))))
}

pub fn run_counters(file: &RecordingFile, dir: &RunDir, hour: Hour) -> Option<Counters> {
    let clock = recording_format::TableId::from(TableId::Clock);
    let at = dir.tables.iter().position(|held| held.spec.table == clock)?;
    let spec = &dir.tables[at].spec;
    let alive = scan::column_at(file, dir, at, spec.column(Field::Alive)?, hour).ok()??;
    let ordinal = alive.iter().position(|cell| matches!(cell, OwnedCell::Number(_)))?;
    let value = |name: &str| -> Option<i64> {
        let column = spec.column(Field::Value(u16::try_from(clock_column(name)?).ok()?))?;
        match scan::column_at(file, dir, at, column, hour).ok()??.get(ordinal) {
            Some(&OwnedCell::Number(held)) if held != recording_format::cell::OPTIONAL_NONE => Some(held),
            _ => None,
        }
    };
    Some(counters(&clock_row(value)))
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

pub fn found_link(
    clocks: &mut dyn Clocks,
    earlier: &[Extent],
    unseen: &[(BranchId, Hour, Hour)],
    starts: &[BranchId],
    extent: &Extent,
) -> Link {
    let id = extent.start.id;
    let cut = extent.first;
    let none = Link {
        segment: id,
        parent: None,
        evidence: Evidence::Unconfirmed,
        candidates: Vec::new(),
    };
    let Some(seen_hour) = extent.first_recorded() else {
        return none;
    };
    let saved = extent
        .start
        .loaded_hour
        .filter(|hour| *hour < seen_hour)
        .unwrap_or(seen_hour.saturating_sub(1));
    let seen = clocks.at(id, seen_hour);

    if extent.start.reason == BranchReason::HourDiscontinuity
        && let Some(before) = earlier.last()
        && before.start.session == extent.start.session
        && before.last < cut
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
    use super::{Counters, Verdict, verdict};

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
}
