use std::sync::Arc;

use dataset::commands::{ActorCountry, ClockChangeHour, ClockControl, Commands};
use dataset::{Cadence, CellKind, ColumnSpec, Dataset, Descriptor, Facts, Fold, Hour, Instance, Seed, Shape, Shown, Stored, handover};
use dataset::rows::{Population, reason};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey};
use widget_data::{Fixed, Format, Text, TextValue, Value};

use crate::clock::{NO_COMMANDS_REASON, Stretch, put_stretch, take_stretch};

pub(crate) const NO_PLAYER: &str = "No player's pause or speed command was seen making this change: the game made it, or the recording could not tell whose command did.";
pub const OBSERVER: &str = "The player was observing, with no country.";
pub const EARLIER: &str = "This part of the recording was made before pause and speed commands were recorded, so the player who made this change is not known.";
pub(crate) const SPEED_UNRECORDED: &str = "The recorder did not yet keep game speed";
pub(crate) const UNROSTERED_PLAYER: &str = "The player who made this change was not on the recorded player roster.";
pub(crate) const UNROSTERED: &str = "The player who made this change was not on the recorded player roster, so their country is not known.";

#[derive(Clone, Copy, Default)]
struct Hours {
    first: i32,
    last: i32,
    count: u64,
}

impl Hours {
    fn include(&mut self, hour: i32) {
        if self.count == 0 {
            self.first = hour;
        } else if self.last == hour {
            return;
        }
        self.last = hour;
        self.count += 1;
    }

    fn span(self) -> Option<String> {
        use widget_data::date::{format_date_time, format_hour_span};
        let Self { first, last, count } = self;
        match count {
            0 => None,
            1 => Some(format!("at {}", format_date_time(first))),
            _ if u64::from(last.abs_diff(first)) + 1 == count => Some(format!("from {}", format_hour_span(first, last))),
            _ => Some(format!("in some hours from {}", format_hour_span(first, last))),
        }
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let first = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        let last = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        Ok(Self { first, last, count: r.u64()? })
    }
}

pub const DATE: ColumnSpec = ColumnSpec::new("date", CellKind::Value, "The game hour of the change").label("Date");
pub const TIME: ColumnSpec = ColumnSpec::new("time", CellKind::Value, "Recorded time on the campaign clock at the change, across loads in the selected history, cut to millionths of a second").label("Real Time").unit("Seconds");
pub const CHANGE: ColumnSpec = ColumnSpec::new("change", CellKind::Text, "The state the change left the game in: Paused, Unpaused, or Speed 1 to Speed 5 as the game numbers them").label("Change");
pub const PLAYER: ColumnSpec = ColumnSpec::new("player", CellKind::Text, "The in-game name of the player whose pause or speed command made the change; not recorded where no player's command was seen making it").label("Player");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "The holder slot of that player's country at the hour, named by the view through world.holders; not applicable for an observer").label("Country");

pub(crate) static CLOCK_CHANGES: Descriptor = Descriptor {
    name: "players.clock-changes",
    version: 6,
    title: "Pause and speed changes",
    shape: Shape::Table,
    key: "One row for every recorded pause, unpause and game speed change from the start of the selected history through the requested hour, newest first, keyed by session, real time and control",
    columns: &[DATE, TIME, CHANGE, PLAYER, SLOT],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Withheld when player commands were not recorded or the command index is unreadable. The table keeps known changes and identifies hours with missing or incomplete coverage. It names a player only when the recording ties a command to the change. Recordings that predate game speed show pauses without player names and omit speed changes.",
};

pub static DATASET: Dataset = Dataset { descriptor: &CLOCK_CHANGES, inputs: &[], stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::None, dataset::form::Served::Hours).walked("Pause and speed changes are read from the recording's command packets when asked: the recorder keeps each packet as it arrives, often after the hour it describes was written, so it writes no form of them")), seed: Seed::BranchStart, series: false, open };

fn open(_: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(ChangesFold::new(Arc::clone(&facts.commands)))
}

fn not_recorded(why: &str) -> Cell {
    Cell::Text(TextValue::NotRecorded(reason(why)))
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

fn cells(hour: i32, at: &ClockChangeHour<'_>, time: Cell) -> Vec<Cell> {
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
    vec![Cell::Value(Value::known(Fixed::integer(i128::from(hour)))), time, Cell::Text(TextValue::Known(word)), player, slot(at)]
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
    clock: Option<Stretch>,
    shown: Shown<u64>,
    seen: u64,
    missed: Hours,
    incomplete: Hours,
    speedless: Hours,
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
        Self { commands, clock: None, shown: Shown::new(columns), seen: 0, missed: Hours::default(), incomplete: Hours::default(), speedless: Hours::default(), pending_population: false }
    }

    fn restart(&mut self) {
        self.clock = None;
        self.seen = 0;
        self.missed = Hours::default();
        self.incomplete = Hours::default();
        self.speedless = Hours::default();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.pending_population = false;
    }

    fn withhold(&mut self, why: &str) {
        self.restart();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }
}

impl Fold for ChangesFold {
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
        let clock = self.clock.get_or_insert_with(|| Stretch::new(at.hour));
        let mut covered = false;
        self.commands.for_each_clock(at.hour, |reading| {
            covered = true;
            if !clock.absorb_one(at.hour, &reading) {
                self.incomplete.include(at.hour);
                self.pending_population = true;
            }
            if !reading.controls {
                self.speedless.include(at.hour);
                self.pending_population = true;
            }
        });
        if !covered {
            self.missed.include(at.hour);
            self.pending_population = true;
        }
        self.commands.for_each_clock_change(at.hour, |change| {
            self.seen += 1;
            let id = u64::MAX - self.seen;
            let time = clock.time_at_change(&self.commands, &change);
            self.shown.set(id, row_key(&change), cells(at.hour, &change, time));
        });
    }

    fn finish_steps(&mut self) {
        if !std::mem::take(&mut self.pending_population) {
            return;
        }
        let mut warnings = Vec::new();
        if let Some(span) = self.missed.span() {
            warnings.push(format!("Pause and speed were not recorded {span}, so changes then are not listed"));
        }
        if let Some(span) = self.incomplete.span() {
            warnings.push(format!("The recording is incomplete {span}, so pause or speed changes may be missing"));
        }
        if let Some(span) = self.speedless.span() {
            warnings.push(format!("{SPEED_UNRECORDED} {span}, so speed changes then are not listed"));
        }
        let refused = (!warnings.is_empty()).then(|| reason(&warnings.join(". ")));
        self.shown.populate(Population { refused, unplaced: 0, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.withhold(why);
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        dataset::ShownView::full(Fold::shown(self))
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) {
            return false;
        }
        out(handover::key(handover::OWN, 0), &handover::bytes(|w| {
            w.u64(self.seen);
            w.opt(&self.clock, put_stretch);
            for hours in [self.missed, self.incomplete, self.speedless] {
                w.i64(i64::from(hours.first));
                w.i64(i64::from(hours.last));
                w.u64(hours.count);
            }
        }));
        true
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::OWN])?;
        self.shown.import(handover::SHOWN, records)?;
        let (_, own) = handover::of(records, handover::OWN).next().ok_or_else(|| "the handed-over pause and speed changes hold no count".to_owned())?;
        (self.seen, self.clock, self.missed, self.incomplete, self.speedless) = handover::read("pause and speed changes", own, |r| {
            Ok((r.u64()?, r.opt(take_stretch)?, Hours::read(r)?, Hours::read(r)?, Hours::read(r)?))
        })?;
        self.pending_population = false;
        Ok(())
    }
}
