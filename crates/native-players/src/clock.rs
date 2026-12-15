use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

use dataset::commands::{ClockChangeHour, ClockControl, ClockReading, Commands};
use dataset::handover;
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Dataset, Descriptor, Facts, Fold, Hour, Instance, NAME, Seed, Shape, Shown, State, Stored};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

pub const OVERLAP_REASON: &str = "Overlapping recordings prevent a unique campaign clock total.";
pub const INCOMPLETE_WARNING: &str = "Some time was not recorded, so totals count only the time recorded.";
pub const PAUSE_UNKNOWN_REASON: &str = "Whether the game was paused is not known for some of this time, so playing and paused totals are not known.";
pub const NO_COMMANDS_REASON: &str = "Player commands were not recorded in this recording.";
pub const SPEED_UNRECORDED_REASON: &str = "This history was recorded before the recorder kept game speed";
pub const SPEED_IN_PART_REASON: &str = "Part of this history was recorded before the recorder kept game speed, so speed changes then are not counted";
pub const NO_CLOCK_YET_REASON: &str = "No campaign time was recorded in this history yet.";
const OVERFLOW_REASON: &str = "The exact campaign clock total exceeds the supported range.";

pub const RECORDED: ColumnSpec = ColumnSpec::new("recorded", CellKind::Value, "Wall-clock time elapsed across recorded intervals since this history's first hour").label("Recorded").unit("Seconds");
pub const PLAYING: ColumnSpec = ColumnSpec::new("playing", CellKind::Value, "Unpaused wall-clock time elapsed since this history's first hour").label("Playing").unit("Seconds");
pub const PAUSED: ColumnSpec = ColumnSpec::new("paused", CellKind::Value, "Paused wall-clock time elapsed since this history's first hour").label("Paused").unit("Seconds");
pub const PAUSES: ColumnSpec = ColumnSpec::new("pauses", CellKind::Value, "Times the game was paused since this history's first hour, by a player or by the game").label("Pauses");
pub const SPEED_CHANGES: ColumnSpec = ColumnSpec::new("speed-changes", CellKind::Value, "Times the game speed changed since this history's first hour").label("Speed Changes");
pub const COVERAGE: ColumnSpec = ColumnSpec::new("coverage", CellKind::Text, "Whether every recorded hour of the stretch has continuous, classified campaign clock coverage").label("Coverage");

pub static CLOCK: Descriptor = Descriptor {
    name: "players.clock",
    version: 4,
    title: "Campaign clock",
    shape: Shape::Table,
    key: "The stretch's first recorded hour; one row holding the running totals since that hour",
    columns: &[NAME, RECORDED, PLAYING, PAUSED, PAUSES, SPEED_CHANGES, COVERAGE],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Withheld when commands were not recorded, when no clock interval has been seen in the stretch, or when overlapping sessions prevent a unique total; playing and paused are not recorded when any recorded interval has unknown pause state; gaps or unclassified spans mark coverage incomplete, never zero, and leave the pause and speed change counts partial; speed changes are not recorded for a stretch any part of which predates game speed in the recording",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &CLOCK,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(ClockFold::new(Arc::clone(&facts.commands)))
}

#[derive(Clone, Copy, Debug)]
struct TimelineRegion {
    session: u64,
    first_hour: i32,
    last_hour: i32,
    from_qpc: u64,
    to_qpc: u64,
    complete: bool,
}

struct Stretch {
    first_hour: i32,
    key: RowKey,
    label: Text,
    regions: BTreeMap<u32, TimelineRegion>,
    clocks: BTreeMap<u64, (u128, Option<u128>)>,
    pauses: u64,
    speed_changes: u64,
    speedless: bool,
    speedful: bool,
}

impl Stretch {
    fn new(first_hour: i32) -> Self {
        let label = match widget_data::date::clock(first_hour) {
            Some(_) => widget_data::date::format_date_time(first_hour),
            None => format!("Hour {first_hour}"),
        };
        Self {
            first_hour,
            key: RowKey::new(first_hour.to_string()),
            label: Text::new(label).expect("non-empty stretch label"),
            regions: BTreeMap::new(),
            clocks: BTreeMap::new(),
            pauses: 0,
            speed_changes: 0,
            speedless: false,
            speedful: false,
        }
    }

    fn count_one(&mut self, at: &ClockChangeHour<'_>) {
        match at.change.control {
            ClockControl::Pause if at.change.paused => self.pauses += 1,
            ClockControl::Pause => {}
            ClockControl::Speed => self.speed_changes += 1,
        }
    }

    fn absorb_one(&mut self, hour: i32, reading: &ClockReading) {
        self.speedless |= !reading.controls;
        self.speedful |= reading.controls;
        match self.regions.get_mut(&reading.timeline) {
            Some(region) => {
                let continuous = reading.from_qpc == region.to_qpc
                    && i64::from(hour) <= i64::from(region.last_hour) + 1;
                region.last_hour = region.last_hour.max(hour);
                region.from_qpc = region.from_qpc.min(reading.from_qpc);
                region.to_qpc = region.to_qpc.max(reading.to_qpc);
                region.complete &= reading.complete && continuous;
            }
            None => {
                self.regions.insert(
                    reading.timeline,
                    TimelineRegion {
                        session: reading.session,
                        first_hour: hour,
                        last_hour: hour,
                        from_qpc: reading.from_qpc,
                        to_qpc: reading.to_qpc,
                        complete: reading.complete,
                    },
                );
            }
        }
        let (recorded, playing) = self.clocks.entry(reading.frequency).or_insert((0, Some(0)));
        *recorded = recorded.saturating_add(reading.recorded_ticks);
        *playing = playing.zip(reading.playing_ticks).map(|(a, b)| a.saturating_add(b));
    }

    fn check_continuity(&self, at_hour: i32) -> Result<bool, &'static str> {
        if self.regions.len() == 1 {
            let region = self.regions.values().next().expect("single region");
            return Ok(region.complete && region.first_hour <= self.first_hour && region.last_hour >= at_hour);
        }
        let mut regions: Vec<TimelineRegion> = self.regions.values().copied().collect();
        regions.sort_unstable_by_key(|r| (r.session, r.from_qpc));
        let mut continuous = true;
        for pair in regions.windows(2) {
            if pair[0].session == pair[1].session {
                if pair[0].to_qpc > pair[1].from_qpc {
                    return Err(OVERLAP_REASON);
                }
                continuous &= pair[0].to_qpc == pair[1].from_qpc;
            } else {
                continuous = false;
            }
        }
        regions.sort_unstable_by_key(|r| (r.first_hour, r.last_hour));
        let mut active = BTreeMap::<u64, usize>::new();
        let mut ends = BinaryHeap::<Reverse<(i32, u64)>>::new();
        let mut last_hour: Option<i32> = None;
        for region in &regions {
            while let Some(&Reverse((end, session))) = ends.peek() {
                if end >= region.first_hour {
                    break;
                }
                ends.pop();
                if let Some(count) = active.get_mut(&session) {
                    *count -= 1;
                    if *count == 0 {
                        active.remove(&session);
                    }
                }
            }
            if active.len() > 1 || active.keys().next().is_some_and(|&id| id != region.session) {
                return Err(OVERLAP_REASON);
            }
            *active.entry(region.session).or_default() += 1;
            ends.push(Reverse((region.last_hour, region.session)));
            continuous &= region.complete
                && last_hour.is_none_or(|last| i64::from(region.first_hour) <= i64::from(last) + 1);
            last_hour = Some(last_hour.map_or(region.last_hour, |last| last.max(region.last_hour)));
        }
        Ok(continuous
            && regions[0].first_hour <= self.first_hour
            && last_hour.is_some_and(|last| last >= at_hour))
    }
}

fn put_stretch(w: &mut Writer, stretch: &Stretch) {
    w.i64(i64::from(stretch.first_hour));
    w.list(&stretch.regions.iter().collect::<Vec<_>>(), |w, (timeline, region)| {
        w.u64(u64::from(**timeline));
        w.u64(region.session);
        w.i64(i64::from(region.first_hour));
        w.i64(i64::from(region.last_hour));
        w.u64(region.from_qpc);
        w.u64(region.to_qpc);
        w.bool(region.complete);
    });
    w.list(&stretch.clocks.iter().collect::<Vec<_>>(), |w, (frequency, (recorded, playing))| {
        w.u64(**frequency);
        w.uv(*recorded);
        w.opt(playing, |w, playing| w.uv(*playing));
    });
    w.u64(stretch.pauses);
    w.u64(stretch.speed_changes);
    w.bool(stretch.speedless);
    w.bool(stretch.speedful);
}

fn take_stretch(r: &mut Reader<'_>) -> Result<Stretch, CodecError> {
    let hour = |r: &mut Reader<'_>| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber);
    let mut stretch = Stretch::new(hour(r)?);
    stretch.regions = r
        .list(|r| {
            let timeline = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
            Ok((timeline, TimelineRegion { session: r.u64()?, first_hour: hour(r)?, last_hour: hour(r)?, from_qpc: r.u64()?, to_qpc: r.u64()?, complete: r.bool()? }))
        })?
        .into_iter()
        .collect();
    stretch.clocks = r.list(|r| Ok((r.u64()?, (r.uv()?, r.opt(Reader::uv)?))))?.into_iter().collect();
    stretch.pauses = r.u64()?;
    stretch.speed_changes = r.u64()?;
    stretch.speedless = r.bool()?;
    stretch.speedful = r.bool()?;
    Ok(stretch)
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

fn sum_seconds(terms: impl Iterator<Item = (u64, u128)>) -> Result<Fixed, &'static str> {
    const MICRO: u128 = 1_000_000;
    let mut whole: u128 = 0;
    let mut frac_num: u128 = 0;
    let mut frac_den: u128 = 1;
    for (frequency, ticks) in terms {
        if ticks == 0 || frequency == 0 {
            continue;
        }
        let freq = u128::from(frequency);
        whole = whole.checked_add(ticks / freq).ok_or(OVERFLOW_REASON)?;
        let rem = ticks % freq;
        if rem == 0 {
            continue;
        }
        let g = gcd(rem, freq);
        let (rn, rd) = (rem / g, freq / g);
        let d = gcd(frac_den, rd);
        let left = frac_num.checked_mul(rd / d).ok_or(OVERFLOW_REASON)?;
        let right = rn.checked_mul(frac_den / d).ok_or(OVERFLOW_REASON)?;
        let sum = left.checked_add(right).ok_or(OVERFLOW_REASON)?;
        let den = (frac_den / d).checked_mul(rd).ok_or(OVERFLOW_REASON)?;
        whole = whole.checked_add(sum / den).ok_or(OVERFLOW_REASON)?;
        let next_num = sum % den;
        let red = gcd(next_num, den);
        frac_num = next_num / red;
        frac_den = den / red;
    }
    let whole_micros = whole.checked_mul(MICRO).ok_or(OVERFLOW_REASON)?;
    let frac_micros = frac_num.checked_mul(MICRO).ok_or(OVERFLOW_REASON)? / frac_den;
    let total = whole_micros.checked_add(frac_micros).ok_or(OVERFLOW_REASON)?;
    let units = i128::try_from(total).map_err(|_| OVERFLOW_REASON)?;
    Fixed::new(units, 6).map_err(|_| OVERFLOW_REASON)
}

fn tally(count: u64, complete: bool) -> Cell {
    match i128::from(count).try_into().ok().and_then(|units: i128| Fixed::new(units, 0).ok()) {
        Some(value) => figure(value, complete),
        None => Cell::Value(Value::NotRecorded(reason(OVERFLOW_REASON))),
    }
}

fn speed_changes(count: u64, (speedless, speedful): (bool, bool), complete: bool) -> Cell {
    match (speedless, speedful) {
        (false, _) => tally(count, complete),
        (true, false) => Cell::Value(Value::NotRecorded(reason(SPEED_UNRECORDED_REASON))),
        (true, true) => match tally(count, true) {
            Cell::Value(Value::Known(n)) => Cell::Value(Value::partial(n.get(), reason(SPEED_IN_PART_REASON), Bound::AtLeast)),
            Cell::Value(Value::Zero) => Cell::Value(Value::partial(Fixed::ZERO, reason(SPEED_IN_PART_REASON), Bound::AtLeast)),
            other => other,
        },
    }
}

fn figure(value: Fixed, complete: bool) -> Cell {
    Cell::Value(if complete {
        Value::known(value)
    } else {
        Value::partial(value, reason(INCOMPLETE_WARNING), Bound::Partial)
    })
}

struct ClockFold {
    commands: Arc<Commands>,
    stretch: Option<Stretch>,
    shown: Shown<i32>,
    complete_text: Text,
    incomplete_text: Text,
    pending_hour: Option<i32>,
}

impl ClockFold {
    fn new(commands: Arc<Commands>) -> Self {
        let columns = vec![
            Column::new(NAME.key, "Stretch"),
            Column::new(RECORDED.key, RECORDED.label).format(Format::ClockSeconds),
            Column::new(PLAYING.key, PLAYING.label).format(Format::ClockSeconds),
            Column::new(PAUSED.key, PAUSED.label).format(Format::ClockSeconds),
            Column::new(PAUSES.key, PAUSES.label).format(Format::Integer),
            Column::new(SPEED_CHANGES.key, SPEED_CHANGES.label).format(Format::Integer),
            Column::new(COVERAGE.key, COVERAGE.label),
        ];
        Self {
            commands,
            stretch: None,
            shown: Shown::new(columns),
            complete_text: Text::new("Complete").expect("non-empty coverage text"),
            incomplete_text: Text::new("Incomplete").expect("non-empty coverage text"),
            pending_hour: None,
        }
    }

    fn withhold(&mut self, why: &str) {
        self.pending_hour = None;
        self.shown.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }
}

impl Fold for ClockFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.step_into(at);
        self.finish_steps();
    }

    fn step_into(&mut self, at: &Hour<'_>) {
        if let Some(why) = self.commands.unavailable_reason().map(Arc::from) {
            self.pending_hour = None;
            self.stretch = None;
            self.shown.clear();
            self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
            return;
        }
        if !self.commands.recorded() {
            self.stretch = None;
            self.withhold(NO_COMMANDS_REASON);
            return;
        }
        if at.fresh || self.stretch.is_none() {
            self.shown.clear();
            self.stretch = Some(Stretch::new(at.hour));
        }
        let stretch = self.stretch.as_mut().expect("stretch initialised");
        self.commands.for_each_clock(at.hour, |reading| stretch.absorb_one(at.hour, &reading));
        self.commands.for_each_clock_change(at.hour, |change| stretch.count_one(&change));
        self.pending_hour = Some(at.hour);
    }

    fn finish_steps(&mut self) {
        let Some(at_hour) = self.pending_hour.take() else { return };
        let Some(stretch) = self.stretch.as_ref() else { return };
        if stretch.regions.is_empty() {
            self.withhold(NO_CLOCK_YET_REASON);
            return;
        }
        let complete = match stretch.check_continuity(at_hour) {
            Ok(complete) => complete,
            Err(why) => {
                self.withhold(why);
                return;
            }
        };
        let recorded = match sum_seconds(stretch.clocks.iter().map(|(&f, &(r, _))| (f, r))) {
            Ok(v) => v,
            Err(why) => {
                self.withhold(why);
                return;
            }
        };
        let all_playing = stretch.clocks.values().all(|(_, p)| p.is_some());
        let (playing_cell, paused_cell) = if all_playing {
            let playing = match sum_seconds(stretch.clocks.iter().map(|(&f, &(_, p))| (f, p.unwrap_or(0)))) {
                Ok(v) => v,
                Err(why) => {
                    self.withhold(why);
                    return;
                }
            };
            let paused = match sum_seconds(stretch.clocks.iter().map(|(&f, &(r, p))| (f, r.saturating_sub(p.unwrap_or(0))))) {
                Ok(v) => v,
                Err(why) => {
                    self.withhold(why);
                    return;
                }
            };
            (figure(playing, complete), figure(paused, complete))
        } else {
            let not_recorded = Cell::Value(Value::NotRecorded(reason(PAUSE_UNKNOWN_REASON)));
            (not_recorded.clone(), not_recorded)
        };
        let coverage = Cell::Text(if complete {
            TextValue::Known(self.complete_text.clone())
        } else {
            TextValue::Partial {
                text: self.incomplete_text.clone(),
                reason: reason(INCOMPLETE_WARNING),
                bound: Bound::Partial,
            }
        });
        let stretch_first = stretch.first_hour;
        let (stretch_pauses, stretch_speed_changes) = (stretch.pauses, stretch.speed_changes);
        let speeds = speed_changes(stretch_speed_changes, (stretch.speedless, stretch.speedful), complete);
        let row_key = stretch.key.clone();
        let label = Cell::Text(TextValue::Known(stretch.label.clone()));
        self.shown.refuse(None);
        self.shown.set(
            stretch_first,
            row_key,
            vec![label, figure(recorded, complete), playing_cell, paused_cell, tally(stretch_pauses, complete), speeds, coverage],
        );
    }

    fn gap(&mut self, reason: &str) {
        self.stretch = None;
        self.withhold(reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) {
            return false;
        }
        out(handover::key(handover::OWN, 0), &handover::bytes(|w| w.opt(&self.stretch, put_stretch)));
        true
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::OWN])?;
        self.shown.import(handover::SHOWN, records)?;
        let (_, own) = handover::of(records, handover::OWN).next().ok_or_else(|| "the handed-over campaign clock holds no stretch".to_owned())?;
        self.stretch = handover::read("campaign clock", own, |r| r.opt(take_stretch))?;
        self.pending_hour = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_changes_are_a_lower_bound_where_part_of_the_stretch_went_without_game_speed() {
        let known = |n: i64| Cell::Value(Value::known(Fixed::integer(i128::from(n))));
        assert_eq!(speed_changes(3, (false, true), true), known(3), "a stretch with game speed throughout counts its changes exactly");
        assert_eq!(speed_changes(3, (true, true), true), Cell::Value(Value::partial(Fixed::integer(3), reason(SPEED_IN_PART_REASON), Bound::AtLeast)), "where part of it went without game speed, the changes counted are a lower bound");
        assert_eq!(speed_changes(0, (true, true), true), Cell::Value(Value::partial(Fixed::ZERO, reason(SPEED_IN_PART_REASON), Bound::AtLeast)), "even at zero, never a known zero");
        assert_eq!(speed_changes(0, (true, false), true), Cell::Value(Value::NotRecorded(reason(SPEED_UNRECORDED_REASON))), "with no hour of game speed there is no count");
    }

    #[test]
    fn a_stretch_is_named_in_the_apps_date_and_hour_form() {
        let hour = widget_data::date::HOUR_EPOCH + 24 * (365 * 1940 + 288) + 6;
        assert_eq!(super::Stretch::new(hour).label.as_str(), widget_data::date::format_date_time(hour));
        assert!(!super::Stretch::new(hour).label.as_str().contains('-'), "never the ISO form");
    }
}
