use std::fmt::Write as _;

use widget_data::date::format_day;
use widget_data::format::grouped;
use widget_data::model::{CodecError, Reader, Writer};

use crate::fold::Seam;
use crate::handover::Kept;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    Paused,
    Load,
    NotRecorded,
    InPart,
}

impl Cause {
    fn code(self) -> u8 {
        match self {
            Cause::Load => 0,
            Cause::NotRecorded => 1,
            Cause::InPart => 2,
            Cause::Paused => 3,
        }
    }

    fn of(code: u8) -> Result<Cause, CodecError> {
        match code {
            0 => Ok(Cause::Load),
            1 => Ok(Cause::NotRecorded),
            2 => Ok(Cause::InPart),
            3 => Ok(Cause::Paused),
            other => Err(CodecError::BadTag(other)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hole {
    Said(String),
    From(i32),
}

impl Hole {
    pub fn of(why: &str, from: Option<i32>) -> Hole {
        match from {
            Some(hour) => Hole::From(hour),
            None => Hole::Said(why.to_owned()),
        }
    }

    pub fn text(&self, uncounted: &Uncounted, fallback: &str) -> String {
        match self {
            Hole::Said(why) => why.clone(),
            Hole::From(hour) => uncounted.since(*hour).unwrap_or_else(|| fallback.to_owned()),
        }
    }

    pub fn put(&self, w: &mut Writer) {
        match self {
            Hole::Said(why) => {
                w.u8(0);
                w.str(why);
            }
            Hole::From(hour) => {
                w.u8(1);
                w.i64(i64::from(*hour));
            }
        }
    }

    pub fn take(r: &mut Reader<'_>) -> Result<Hole, CodecError> {
        match r.u8()? {
            0 => Ok(Hole::Said(r.str()?.to_string())),
            1 => Ok(Hole::From(i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?)),
            other => Err(CodecError::BadTag(other)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    cause: Cause,
    hours: u32,
}

fn put_run(run: &Run, w: &mut Writer) {
    w.u8(run.cause.code());
    w.u64(u64::from(run.hours));
}

fn take_run(r: &mut Reader<'_>) -> Result<Run, CodecError> {
    Ok(Run { cause: Cause::of(r.u8()?)?, hours: u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)? })
}

fn put_seam(seam: &(i32, i32, i32), w: &mut Writer) {
    w.i64(i64::from(seam.0));
    w.i64(i64::from(seam.1));
    w.i64(i64::from(seam.2));
}

fn take_seam(r: &mut Reader<'_>) -> Result<(i32, i32, i32), CodecError> {
    let hour = |r: &mut Reader<'_>| r.i64().and_then(|hour| i32::try_from(hour).map_err(|_| CodecError::BadNumber));
    Ok((hour(r)?, hour(r)?, hour(r)?))
}

#[derive(Default)]
pub struct Uncounted {
    runs: Kept<i32, Run>,
    seam: Kept<u8, (i32, i32, i32)>,
}

impl Uncounted {
    pub const PARTS: u8 = 2;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn joined(&mut self, seam: Seam) {
        self.seam.insert(0, (seam.last, seam.first, seam.handed));
    }

    pub fn restarted(&mut self, seam: Seam, stale: bool) -> bool {
        self.joined(seam);
        if stale {
            self.read_in_part(seam.last);
        }
        for hour in seam.last.saturating_add(1)..seam.first {
            self.gap(hour);
        }
        let lost = !seam.load_hour_taken_up();
        if lost {
            self.missed(seam.first);
        }
        lost || stale
    }

    pub fn paused_at_a_taken_up_load(&self, hour: i32) -> bool {
        self.seam.get(&0).is_some_and(|&(last, first, handed)| first == hour && Seam { last, first, handed }.load_hour_taken_up())
    }

    pub fn missed(&mut self, hour: i32) -> bool {
        let cause = match self.seam.get(&0).map(|&(last, first, handed)| Seam { last, first, handed }) {
            Some(seam) if seam.first == hour && seam.load_hour_taken_up() => Cause::Paused,
            Some(seam) if seam.first == hour && seam.same_hour() => Cause::Load,
            _ => Cause::InPart,
        };
        self.note(hour, cause)
    }

    pub fn read_in_part(&mut self, hour: i32) -> bool {
        self.note(hour, Cause::InPart)
    }

    pub fn gap(&mut self, hour: i32) -> bool {
        self.note(hour, Cause::NotRecorded)
    }

    fn note(&mut self, hour: i32, cause: Cause) -> bool {
        let before = self.runs.range(..=hour).next_back().map(|(&start, &run)| (start, run));
        if let Some((start, run)) = before {
            let end = start.saturating_add(i32::try_from(run.hours).unwrap_or(i32::MAX));
            if hour < end {
                return false;
            }
            if hour == end && run.cause == cause && !matches!(cause, Cause::Load | Cause::Paused) {
                self.runs.insert(start, Run { hours: run.hours.saturating_add(1), ..run });
                return true;
            }
        }
        self.runs.insert(hour, Run { cause, hours: 1 });
        true
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    pub fn reason(&self) -> Option<String> {
        self.since(i32::MIN)
    }

    pub fn since(&self, from: i32) -> Option<String> {
        self.within(from, i32::MAX)
    }

    pub fn within(&self, from: i32, to: i32) -> Option<String> {
        let mut said: Vec<(Cause, u32, i32, i32)> = Vec::new();
        for (&start, run) in self.runs.range(..=to) {
            let end = start.saturating_add(i32::try_from(run.hours).unwrap_or(i32::MAX)).saturating_sub(1).min(to);
            if end < from {
                continue;
            }
            let first = start.max(from);
            let count = if matches!(run.cause, Cause::Load | Cause::Paused) { 1 } else { u32::try_from(i64::from(end) - i64::from(first) + 1).unwrap_or(u32::MAX) };
            match said.iter_mut().find(|(cause, ..)| *cause == run.cause) {
                Some((_, held, low, high)) => {
                    *held = held.saturating_add(count);
                    *low = (*low).min(first);
                    *high = (*high).max(end);
                }
                None => said.push((run.cause, count, first, end)),
            }
        }
        said.sort_by_key(|&(cause, ..)| cause);
        let mut out = String::new();
        for (cause, count, first, last) in said {
            if !out.is_empty() {
                out.push_str(". ");
            }
            sentence(&mut out, cause, count, first, last);
        }
        (!out.is_empty()).then_some(out)
    }

    pub fn settle(&mut self) {
        self.runs.settle();
        self.seam.settle();
    }

    pub fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.runs.export(first, out, put_run) && self.seam.export(first + 1, out, put_seam)
    }

    pub fn import(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.runs.import(first, records, take_run)?;
        self.seam.import(first + 1, records, take_seam)
    }

    pub fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let runs = self.runs.changed(first, out, put_run);
        let seam = self.seam.changed(first + 1, out, put_seam);
        runs && seam
    }

    pub fn export_packed(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.runs.export_packed(first, out, put_run) && self.seam.export_packed(first + 1, out, put_seam)
    }

    pub fn import_packed(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.runs.import_packed(first, records, take_run)?;
        self.seam.import_packed(first + 1, records, take_seam)
    }

    pub fn changed_packed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let runs = self.runs.changed_packed(first, out, put_run);
        let seam = self.seam.changed_packed(first + 1, out, put_seam);
        runs && seam
    }
}

fn sentence(out: &mut String, cause: Cause, count: u32, first: i32, last: i32) {
    let (from, to) = (format_day(first), format_day(last));
    let count_text = grouped(count);
    let when = if from == to { format!("on {from}") } else { format!("between {from} and {to}") };
    let _ = match (cause, count) {
        (Cause::Paused, 1) => write!(out, "Anything done while the game was paused at the load on {from} was not recorded"),
        (Cause::Paused, _) => write!(out, "Anything done while the game was paused at {count_text} loads {when} was not recorded"),
        (Cause::Load, 1) => write!(out, "Anything in the hour of the load on {from}, or done while the game was paused there, was not recorded"),
        (Cause::Load, _) => write!(out, "Anything in the hours of {count_text} loads {when}, or done while the game was paused at them, was not recorded"),
        (Cause::NotRecorded, 1) => write!(out, "An hour on {from} was not recorded, so anything in it is not counted"),
        (Cause::NotRecorded, _) => write!(out, "{count_text} hours {when} were not recorded, so anything in them is not counted"),
        (Cause::InPart, 1) => write!(out, "An hour on {from} was only partly recorded, so anything in it may not be counted"),
        (Cause::InPart, _) => write!(out, "{count_text} hours {when} were only partly recorded, so anything in them may not be counted"),
    };
}

#[cfg(test)]
mod tests {
    use super::Uncounted;
    use crate::fold::Seam;
    use widget_data::date::engine_hour;
    use widget_data::date::GameDate;

    fn at(year: i32, month: u8, day: u8, hour: u8) -> i32 {
        engine_hour(GameDate { year, month, day, hour }).unwrap()
    }

    #[test]
    fn a_load_at_the_parents_last_hour_is_said_as_that_hour_and_the_pause_there_with_its_date() {
        let mut uncounted = Uncounted::new();
        let load = at(1939, 4, 14, 4);
        uncounted.joined(Seam { last: load, first: load, handed: load - 1 });
        assert!(uncounted.missed(load));
        assert!(!uncounted.missed(load), "an hour already held is noted once");
        assert_eq!(uncounted.reason().as_deref(), Some("Anything in the hour of the load on 14 Apr 1939, or done while the game was paused there, was not recorded"));
        let later = at(1942, 12, 1, 1);
        uncounted.joined(Seam { last: later, first: later, handed: later - 1 });
        assert!(uncounted.missed(later));
        assert_eq!(uncounted.reason().as_deref(), Some("Anything in the hours of 2 loads between 14 Apr 1939 and 1 Dec 1942, or done while the game was paused at them, was not recorded"));
        assert_eq!(uncounted.since(load + 1).as_deref(), Some("Anything in the hour of the load on 1 Dec 1942, or done while the game was paused there, was not recorded"), "a bound that began after the first load names only what it may miss");
    }

    #[test]
    fn a_load_whose_hour_the_run_took_up_from_its_parent_is_said_as_the_pause_there_alone() {
        let mut uncounted = Uncounted::new();
        let load = at(1939, 4, 14, 4);
        uncounted.joined(Seam { last: load, first: load, handed: load });
        assert!(uncounted.missed(load));
        assert_eq!(uncounted.reason().as_deref(), Some("Anything done while the game was paused at the load on 14 Apr 1939 was not recorded"));
        let later = at(1940, 10, 16, 6);
        uncounted.joined(Seam { last: later, first: later, handed: later - 1 });
        assert!(uncounted.missed(later));
        assert_eq!(
            uncounted.reason().as_deref(),
            Some("Anything done while the game was paused at the load on 14 Apr 1939 was not recorded. Anything in the hour of the load on 16 Oct 1940, or done while the game was paused there, was not recorded"),
            "a load whose hour could not be taken up still names the hour"
        );
    }

    #[test]
    fn a_run_that_starts_an_hour_late_or_a_later_hour_read_in_part_is_not_said_as_a_load() {
        let mut uncounted = Uncounted::new();
        let load = at(1940, 1, 3, 3);
        uncounted.joined(Seam { last: load - 1, first: load, handed: load - 1 });
        assert!(uncounted.missed(load));
        assert!(uncounted.missed(load + 1));
        assert_eq!(uncounted.reason().as_deref(), Some("2 hours on 3 Jan 1940 were only partly recorded, so anything in them may not be counted"));
        let mut gaps = Uncounted::new();
        for hour in load..load + 30 {
            gaps.gap(hour);
        }
        assert_eq!(gaps.reason().as_deref(), Some("30 hours between 3 Jan 1940 and 4 Jan 1940 were not recorded, so anything in them is not counted"));
    }

    #[test]
    fn a_run_that_counts_again_from_its_first_read_misses_its_first_hour_unless_it_was_handed_the_parents_reading_of_it() {
        let load = at(1940, 1, 3, 3);
        let mut taken = Uncounted::new();
        assert!(!taken.restarted(Seam { last: load, first: load, handed: load }, false));
        assert_eq!(taken.reason(), None, "handed the parent's reading of the hour of the load, the run misses nothing");
        assert!(taken.paused_at_a_taken_up_load(load) && !taken.paused_at_a_taken_up_load(load + 1), "only the hour of a taken-up load is the pause, in which the game runs no hour");
        let mut fallback = Uncounted::new();
        assert!(fallback.restarted(Seam { last: load, first: load, handed: load - 1 }, false));
        assert!(!fallback.paused_at_a_taken_up_load(load), "a load not handed its own hour is not only a pause");
        assert_eq!(fallback.reason().as_deref(), Some("Anything in the hour of the load on 3 Jan 1940, or done while the game was paused there, was not recorded"), "handed the hour before, the run misses the hour of the load");
        let mut late = Uncounted::new();
        assert!(late.restarted(Seam { last: load - 3, first: load, handed: load - 1 }, false));
        assert_eq!(
            late.reason().as_deref(),
            Some("2 hours on 3 Jan 1940 were not recorded, so anything in them is not counted. An hour on 3 Jan 1940 was only partly recorded, so anything in it may not be counted"),
            "a run that starts after hours no session read misses those and the update its first read follows"
        );
        let mut stale = Uncounted::new();
        assert!(stale.restarted(Seam { last: load, first: load, handed: load }, true));
        assert_eq!(stale.reason().as_deref(), Some("An hour on 3 Jan 1940 was only partly recorded, so anything in it may not be counted"), "a parent whose last read was not whole leaves that hour uncounted");
    }

    #[test]
    fn uncounted_hours_are_handed_over_whole_and_packed() {
        let mut uncounted = Uncounted::new();
        let load = at(1939, 7, 13, 5);
        uncounted.joined(Seam { last: load, first: load, handed: load - 1 });
        uncounted.missed(load);
        uncounted.gap(load + 10);
        uncounted.settle();
        let mut whole = Vec::new();
        assert!(uncounted.export(9, &mut |key, bytes| whole.push((key, bytes.to_vec()))));
        let mut back = Uncounted::new();
        back.import(9, &whole).unwrap();
        assert_eq!(back.reason(), uncounted.reason());
        let mut packed = Vec::new();
        assert!(uncounted.export_packed(9, &mut |key, bytes| packed.push((key, bytes.to_vec()))));
        let mut back = Uncounted::new();
        back.import_packed(9, &packed).unwrap();
        assert_eq!(back.reason(), uncounted.reason());
        assert!(!back.missed(load), "the seam is handed over with the hours");
    }
}
