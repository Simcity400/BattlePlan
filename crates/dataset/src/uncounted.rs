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
