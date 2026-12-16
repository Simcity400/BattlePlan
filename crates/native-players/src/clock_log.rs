use std::collections::VecDeque;
use std::sync::Arc;

use dataset::commands::{ActorCountry, ClockChangeHour, ClockControl, Commands};
use dataset::handover;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Dataset, Descriptor, Facts, Fold, Hour, Instance, Seed, Shape, Shown, State, Stored};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, Text, TextValue, Value};

use crate::clock::NO_COMMANDS_REASON;

pub const WINDOW: i32 = 7 * 24;
pub const NO_PLAYER: &str = "No player's pause or speed command was seen making this change: the game made it, or the recording could not tell whose command did.";
pub const OBSERVER: &str = "The player was observing, with no country.";
pub const EARLIER: &str = "This part of the recording was made before pause and speed commands were recorded, so the player who made this change is not known.";
pub const SPEED_UNRECORDED: &str = "The recorder did not yet keep game speed";
pub const UNROSTERED_PLAYER: &str = "The player who made this change was not on the recorded player roster.";
pub const UNROSTERED: &str = "The player who made this change was not on the recorded player roster, so their country is not known.";
const MISSED: u8 = 0;
const SPEEDLESS: u8 = 1;
const PART: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missed,
    Speedless,
    Part,
}

impl Trouble {
    fn of(code: u8) -> Trouble {
        match code {
            MISSED => Trouble::Missed,
            SPEEDLESS => Trouble::Speedless,
            _ => Trouble::Part,
        }
    }
}

pub fn coverage(trouble: Trouble, hours: impl Iterator<Item = i32>) -> String {
    let (mut first, mut last, mut count) = (i32::MAX, i32::MIN, 0i64);
    for hour in hours {
        (first, last, count) = (first.min(hour), last.max(hour), count + 1);
    }
    let span = match count {
        0 => "in these seven days".to_owned(),
        1 => format!("at {}", widget_data::date::format_date_time(first)),
        _ if i64::from(last) - i64::from(first) + 1 == count => format!("from {}", widget_data::date::format_hour_span(first, last)),
        _ => format!("in some hours from {}", widget_data::date::format_hour_span(first, last)),
    };
    match trouble {
        Trouble::Missed => format!("Pause and speed were not recorded {span}, so changes then are not listed"),
        Trouble::Speedless => format!("{SPEED_UNRECORDED} {span}, so speed changes then are not listed"),
        Trouble::Part => format!("The recording is incomplete {span}, so pause or speed changes may be missing"),
    }
}
const TOO_LONG: &str = "The real time of this change exceeds the supported range.";
const MICROS: u128 = 1_000_000;

pub const DATE: ColumnSpec = ColumnSpec::new("date", CellKind::Value, "The game hour of the change").label("Date");
pub const TIME: ColumnSpec = ColumnSpec::new("time", CellKind::Value, "Real time from the first recorded moment of the play the change belongs to (a session, restarted by a load) to the change, cut to millionths of a second").label("Real Time").unit("Seconds");
pub const CHANGE: ColumnSpec = ColumnSpec::new("change", CellKind::Text, "The state the change left the game in: Paused, Unpaused, or Speed 1 to Speed 5 as the game numbers them").label("Change");
pub const PLAYER: ColumnSpec = ColumnSpec::new("player", CellKind::Text, "The in-game name of the player whose pause or speed command made the change; not recorded where no player's command was seen making it").label("Player");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "The holder slot of that player's country at the hour, named by the view through world.holders; not applicable for an observer").label("Country");

pub static CLOCK_CHANGES: Descriptor = Descriptor {
    name: "players.clock-changes",
    version: 4,
    title: "Pause and speed changes",
    shape: Shape::Table,
    key: "One row for every pause, unpause and game speed change the recording saw in the seven game days up to the hour (within the stretch), newest first, keyed by its session, real time and control",
    columns: &[DATE, TIME, CHANGE, PLAYER, SLOT],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Withheld when player commands were not recorded or the command index is unreadable; seven days holding hours pause and speed were not recorded for, or with incomplete coverage, keep their rows and name what was not recorded and for which hours; a change made in unrecorded time is not listed; a change no player's command was seen making names no player, never a guessed one; where a recording predates game speed, its speed changes are not listed and its pauses name no player",
};

pub static DATASET: Dataset = Dataset { descriptor: &CLOCK_CHANGES, inputs: &[], stored: Stored::Chain, seed: Seed::RunStart, series: false, open };

fn open(_: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(ChangesFold::new(Arc::clone(&facts.commands)))
}

fn not_recorded(why: &str) -> Cell {
    Cell::Text(TextValue::NotRecorded(reason(why)))
}

fn seconds(ticks: u128, frequency: u64) -> Cell {
    let units = ticks.saturating_mul(MICROS) / u128::from(frequency.max(1));
    Cell::Value(match i128::try_from(units).ok().and_then(|units| Fixed::new(units, 6).ok()) {
        Some(value) => Value::known(value),
        None => Value::NotRecorded(reason(TOO_LONG)),
    })
}

fn slot(at: &ClockChangeHour<'_>) -> Cell {
    Cell::Value(match at.country.clone() {
        None if at.change.by.is_some() => Value::NotRecorded(reason(UNROSTERED)),
        None if !at.controls => Value::NotRecorded(reason(EARLIER)),
        None => Value::NotRecorded(reason(NO_PLAYER)),
        Some(ActorCountry::Observer) => Value::NotApplicable(reason(OBSERVER)),
        Some(ActorCountry::Unplaced { reason: why, .. }) => Value::NotRecorded(reason(why)),
        Some(ActorCountry::Placed { slot, .. }) => Value::known(Fixed::integer(i128::from(slot))),
    })
}

fn cells(hour: i32, at: &ClockChangeHour<'_>) -> Vec<Cell> {
    let change = at.change;
    let player = match &change.by {
        None if !at.controls => not_recorded(EARLIER),
        None => not_recorded(NO_PLAYER),
        Some(by) => match &by.name {
            Some(name) => Cell::Text(TextValue::Known(Text::new(name.label(by.key)).expect("a player label is never empty"))),
            None => not_recorded(UNROSTERED_PLAYER),
        },
    };
    let word = Text::new(change.word()).expect("a change is named");
    vec![Cell::Value(Value::known(Fixed::integer(i128::from(hour)))), seconds(at.into_session.ticks, at.into_session.frequency), Cell::Text(TextValue::Known(word)), player, slot(at)]
}

fn row_key(at: &ClockChangeHour<'_>) -> RowKey {
    let control = match at.change.control {
        ClockControl::Pause => "pause",
        ClockControl::Speed => "speed",
    };
    RowKey::new(format!("{}-{}-{control}", at.session, at.change.qpc))
}

struct ChangesFold {
    commands: Arc<Commands>,
    shown: Shown<u64>,
    seen: u64,
    rows: VecDeque<(i32, u64)>,
    troubled: VecDeque<(i32, u8)>,
    pending_population: bool,
}

impl ChangesFold {
    fn new(commands: Arc<Commands>) -> Self {
        let columns = vec![
            Column::new(DATE.key, DATE.label).format(Format::Integer),
            Column::new(TIME.key, TIME.label).format(Format::ClockSeconds),
            Column::new(CHANGE.key, CHANGE.label),
            Column::new(PLAYER.key, PLAYER.label),
            Column::new(SLOT.key, SLOT.label).format(Format::Integer),
        ];
        Self { commands, shown: Shown::new(columns), seen: 0, rows: VecDeque::new(), troubled: VecDeque::new(), pending_population: false }
    }

    fn restart(&mut self) {
        self.seen = 0;
        self.rows.clear();
        self.troubled.clear();
        self.shown.clear();
        self.pending_population = false;
    }

    fn withhold(&mut self, why: &str) {
        self.restart();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }
}

impl Fold for ChangesFold {
    fn window(&self) -> Option<i32> {
        Some(WINDOW)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.step_into(at);
        self.finish_steps();
    }

    fn step_into(&mut self, at: &Hour<'_>) {
        if let Some(why) = self.commands.unavailable_reason().map(str::to_owned) {
            self.withhold(&why);
            return;
        }
        if !self.commands.recorded() {
            self.withhold(NO_COMMANDS_REASON);
            return;
        }
        if at.fresh {
            self.restart();
        }
        self.shown.refuse(None);
        let start = at.hour.saturating_sub(WINDOW - 1);
        while let Some(&(_, id)) = self.rows.front().filter(|&&(hour, _)| hour < start) {
            self.shown.remove(id);
            self.rows.pop_front();
        }
        while self.troubled.front().is_some_and(|&(hour, _)| hour < start) {
            self.troubled.pop_front();
        }
        if !self.commands.observed(at.hour) {
            self.troubled.push_back((at.hour, MISSED));
        } else {
            let (mut any_incomplete, mut any_speedless) = (false, false);
            self.commands.for_each_clock(at.hour, |reading| {
                any_incomplete |= !reading.complete;
                any_speedless |= !reading.controls;
            });
            if any_incomplete {
                self.troubled.push_back((at.hour, PART));
            }
            if any_speedless {
                self.troubled.push_back((at.hour, SPEEDLESS));
            }
        }
        self.commands.for_each_clock_change(at.hour, |change| {
            self.seen += 1;
            let id = u64::MAX - self.seen;
            self.shown.set(id, row_key(&change), cells(at.hour, &change));
            self.rows.push_back((at.hour, id));
        });
        self.pending_population = true;
    }

    fn finish_steps(&mut self) {
        if !std::mem::take(&mut self.pending_population) {
            return;
        }
        let mut warnings = Vec::new();
        for code in [MISSED, PART, SPEEDLESS] {
            let mut hours = self.troubled.iter().filter_map(|&(hour, trouble)| (trouble == code).then_some(hour)).peekable();
            if hours.peek().is_some() {
                warnings.push(coverage(Trouble::of(code), hours));
            }
        }
        let refused = (!warnings.is_empty()).then(|| reason(&warnings.join(". ")));
        self.shown.populate(Population { refused, unplaced: 0, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.withhold(why);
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) {
            return false;
        }
        out(handover::key(handover::OWN, 0), &handover::bytes(|w| {
            w.u64(self.seen);
            w.list(&self.rows.iter().collect::<Vec<_>>(), |w, (hour, id)| {
                w.i64(i64::from(*hour));
                w.u64(*id);
            });
            w.list(&self.troubled.iter().collect::<Vec<_>>(), |w, (hour, trouble)| {
                w.i64(i64::from(*hour));
                w.u8(*trouble);
            });
        }));
        true
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::OWN])?;
        self.shown.import(handover::SHOWN, records)?;
        let (_, own) = handover::of(records, handover::OWN).next().ok_or_else(|| "the handed-over pause and speed changes hold no count".to_owned())?;
        let hour = |r: &mut widget_data::model::Reader<'_>| i32::try_from(r.i64()?).map_err(|_| widget_data::model::CodecError::BadNumber);
        let (seen, rows, troubled) = handover::read("pause and speed changes", own, |r| {
            let seen = r.u64()?;
            let rows = r.list(|r| Ok((hour(r)?, r.u64()?)))?;
            let troubled = r.list(|r| Ok((hour(r)?, r.u8()?)))?;
            Ok((seen, rows, troubled))
        })?;
        (self.seen, self.rows, self.troubled) = (seen, rows.into(), troubled.into());
        self.pending_population = false;
        Ok(())
    }
}
