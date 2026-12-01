use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, RowKey};
use widget_core::model::Column;
use widget_core::{Fixed, Format, NumberFormat, Percent, TextValue, Value};

use crate::factions::{FACTION, key, text};

pub const GOAL: ColumnSpec = ColumnSpec::new(dataset::NAME.key, CellKind::Text, "The goal's name: the recording's localised name for the goal's token; a token the recording does not localise is shown, marked as not named").label("Goal");
pub const PROGRESS: ColumnSpec = ColumnSpec::new("progress", CellKind::Value, "How far the held goal has come, in percent; the recording holds thousandths of a percent. A goal in the faction's completed or cancelled lists, or one with no progress measure, has none").label("Progress").unit("%").decimals(3);
pub const STATE: ColumnSpec = ColumnSpec::new("state", CellKind::Text, "The goal's state: in progress, completing, cancelling, completed or cancelled").label("State");

pub static FACTION_GOALS: Descriptor = Descriptor {
    name: "wars.faction-goals",
    version: 1,
    title: "Faction goals",
    shape: Shape::Table,
    key: "faction#id/held#n for the faction's n-th held goal, faction#id/completed#n and faction#id/cancelled#n for the n-th goal of its completed and cancelled lists; one set of rows for every faction the recording holds goals for at the hour",
    columns: &[FACTION, GOAL, PROGRESS, STATE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A goal whose token the recording does not spell is not named, with why; a goal state this app does not know is not recorded, naming it; the hour is refused, naming why, while FactionGoalEntries is not complete",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTION_GOALS,
    inputs: &[
        Input { table: TableId::FactionGoalEntries, columns: &["token", "status", "progress_raw"], keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(FactionGoals::new(facts)),
};

pub const UNMEASURED: i64 = 92_233_720_124_192;
pub const NO_MEASURE: &str = "This goal has no progress measure";
pub const DONE: &str = "A completed goal holds no progress";
pub const DROPPED: &str = "A cancelled goal holds no progress";
const NO_TOKEN: &str = "The recording names no definition for this goal";
const NO_SPELLING: &str = "The goal's token has no recorded spelling";
const UNSCALED: &str = "The recorded progress does not fit a number the table can show";

pub fn state(kind: u8, status: Option<i64>) -> Result<&'static str, String> {
    match (kind, status) {
        (1, _) => Ok("Completed"),
        (2, _) => Ok("Cancelled"),
        (_, Some(0)) => Ok("In progress"),
        (_, Some(1)) => Ok("Completed"),
        (_, Some(2)) => Ok("Cancelled"),
        (_, Some(3)) => Ok("Completing"),
        (_, Some(4)) => Ok("Cancelling"),
        (_, Some(other)) => Err(format!("State {other} is not one this app knows")),
        (_, None) => Err("The goal's state was not recorded at this hour".to_owned()),
    }
}

pub fn progress(kind: u8, raw: Option<i64>) -> Value {
    match (kind, raw) {
        (1, _) => Value::NotApplicable(reason(DONE)),
        (2, _) => Value::NotApplicable(reason(DROPPED)),
        (_, Some(UNMEASURED)) => Value::NotApplicable(reason(NO_MEASURE)),
        (_, Some(raw)) => Fixed::new(i128::from(raw), PROGRESS.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        (_, None) => Value::NotRecorded(reason("The goal's progress was not recorded at this hour")),
    }
}

const LISTS: [&str; 3] = ["held", "completed", "cancelled"];

pub struct FactionGoals {
    shown: Shown<u128>,
    names: Arc<Names>,
    token: usize,
    status: usize,
    progress: usize,
    literal: usize,
    refused: bool,
}

impl FactionGoals {
    pub fn new(facts: &Facts) -> Self {
        let goals = TableId::FactionGoalEntries;
        Self {
            shown: Shown::new(FACTION_GOALS.columns.iter().map(|c| if c.kind == CellKind::Value { Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(1).percent(Percent::Points))) } else { Column::new(c.key, c.label) }).collect()),
            names: Arc::clone(&facts.names),
            token: fold::column(goals, "token"),
            status: fold::column(goals, "status"),
            progress: fold::column(goals, "progress_raw"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
        }
    }

    fn name(&self, tokens: &In<'_>, token: Option<i64>) -> TextValue {
        let Some(token) = token.and_then(|token| u32::try_from(token).ok()) else {
            return TextValue::NotRecorded(reason(NO_TOKEN));
        };
        if !tokens.complete() {
            return TextValue::NotRecorded(reason(&tokens.refusal(TableId::LexicalTokens)));
        }
        match tokens.find(u128::from(token)).and_then(|at| tokens.text(self.literal, at)).and_then(|spelled| std::str::from_utf8(spelled).ok()) {
            Some(spelling) => self.names.text(spelling),
            None => TextValue::NotRecorded(reason(NO_SPELLING)),
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for FactionGoals {
    fn hour(&mut self, at: &Hour<'_>) {
        let (goals, tokens) = (at.input(0), at.input(1));
        if !goals.complete() {
            if !self.refused || goals.moved {
                self.refuse(&format!("Faction goals are not known at this hour: {}", goals.refusal(TableId::FactionGoalEntries)));
            }
            return;
        }
        if goals.quiet() && !goals.moved && tokens.quiet() && !tokens.moved && !self.refused {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut rows: BTreeMap<u128, (RowKey, Vec<Cell>)> = BTreeMap::new();
        for (row, entry) in goals.rows() {
            let (faction, kind, ordinal) = ((entry >> 40) as u64, (entry >> 32) as u8, entry as u32);
            let Some(list) = LISTS.get(usize::from(kind)) else { continue };
            let faction_key = key(faction);
            let state = match state(kind, goals.number(self.status, row)) {
                Ok(state) => text(state),
                Err(why) => Cell::Text(TextValue::NotRecorded(reason(&why))),
            };
            let cells = vec![text(&faction_key), Cell::Text(self.name(&tokens, goals.number(self.token, row))), Cell::Value(progress(kind, goals.number(self.progress, row))), state];
            rows.insert(entry, (RowKey::new(format!("{faction_key}/{list}#{ordinal}")), cells));
        }
        let gone: Vec<u128> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}
