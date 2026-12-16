use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::definitions::{self, Definitions, FactionGoalDetails, Lexicon};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Scope, Scripted, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, RowKey};
use widget_data::model::Column;
use widget_data::{Fixed, Format, NumberFormat, Percent, Text, TextValue, Value};

use crate::factions::{FACTION, key, text};

pub const GOAL: ColumnSpec = ColumnSpec::new(dataset::NAME.key, CellKind::Text, "The goal's name, as its definition in the recording's content gives it; a goal the content does not define, or whose name its definition cannot give, is not named, with why, and never shown by its token").label("Goal");
pub const PROGRESS: ColumnSpec = ColumnSpec::new("progress", CellKind::Value, "How far the held goal has come, in percent; the recording holds thousandths of a percent. A goal in the faction's completed or cancelled lists, or one with no progress measure, has none").label("Progress").unit("%").decimals(3);
pub const STATE: ColumnSpec = ColumnSpec::new("state", CellKind::Text, "The goal's state: in progress, completing, cancelling, completed or cancelled").label("State");
pub const TERM: ColumnSpec = ColumnSpec::new("term", CellKind::Text, "The goal's term category (short, medium or long term), localised when the recording's content names it").label("Term");
pub const DESCRIPTION: ColumnSpec = ColumnSpec::new("description", CellKind::Text, "The goal's description from the recording's content, or why it is unavailable").label("Description");

pub static FACTION_GOALS: Descriptor = Descriptor {
    name: "wars.faction-goals",
    version: 1,
    title: "Faction goals",
    shape: Shape::Table,
    key: "faction#id/held#n for the faction's n-th held goal, faction#id/completed#n and faction#id/cancelled#n for the n-th goal of its completed and cancelled lists, and faction#id/manifest for the goal the faction holds as its manifest (not applicable where it holds none); one set of rows for every faction the recording holds goals or a goal status for at the hour",
    columns: &[FACTION, GOAL, PROGRESS, STATE, ART, TERM, DESCRIPTION],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A goal whose token the recording does not spell is not named, with why; a goal state this app does not know is not recorded, naming it; the hour is refused, naming why, while FactionGoalEntries is not complete; while FactionGoalStatus is not complete, or a faction's manifest is not recorded, its manifest row is not recorded, naming why",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTION_GOALS,
    inputs: &[
        Input { table: TableId::FactionGoalEntries, columns: &["token", "status", "progress_raw"], keyed: false },
        definitions::LEXICON,
        Input { table: TableId::FactionGoalStatus, columns: &["manifest"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| Box::new(FactionGoals::new(facts)),
};

pub const UNMEASURED: i64 = 92_233_720_124_192;
pub const NO_MEASURE: &str = "This goal has no progress measure";
pub const DONE: &str = "A completed goal holds no progress";
pub const DROPPED: &str = "A cancelled goal holds no progress";
const NO_TOKEN: &str = "The recording names no definition for this goal";
const NO_SPELLING: &str = "This goal's name was not recorded";
const NO_NAME: &str = "The goal's definition in the recording's content gives it no name";
const UNSCALED: &str = "This progress is too large to show";
pub const NO_MANIFEST: &str = "The faction holds no manifest";
const MANIFEST_UNRECORDED: &str = "The faction's manifest was not recorded at this hour";
const MANIFEST: u128 = 3;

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

#[derive(Clone)]
struct GoalCells {
    name: TextValue,
    art: Cell,
    term: Cell,
    description: Description,
}

#[derive(Clone)]
enum Description {
    Shown(Cell),
    Scripted { goal: String, text: String },
}

impl GoalCells {
    fn missing(name: TextValue) -> Self {
        Self { name, art: Cell::Empty, term: Cell::Empty, description: Description::Shown(Cell::Empty) }
    }
}

pub struct FactionGoals {
    shown: Shown<u128>,
    definitions: Arc<Definitions>,
    scripted: Arc<Scripted>,
    lexicon: Lexicon,
    named: HashMap<u32, GoalCells>,
    token: usize,
    status: usize,
    progress: usize,
    manifest: usize,
    refused: bool,
    has_scripted: bool,
    last_hour: Option<i32>,
}

impl FactionGoals {
    pub fn new(facts: &Facts) -> Self {
        let goals = TableId::FactionGoalEntries;
        Self {
            shown: Shown::new(FACTION_GOALS.columns.iter().map(|c| if c.kind == CellKind::Value { Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(1).percent(Percent::Points))) } else { Column::new(c.key, c.label) }).collect()),
            definitions: Arc::clone(&facts.definitions),
            scripted: Arc::clone(&facts.scripted),
            lexicon: Lexicon::default(),
            named: HashMap::new(),
            token: fold::column(goals, "token"),
            status: fold::column(goals, "status"),
            progress: fold::column(goals, "progress_raw"),
            manifest: fold::column(TableId::FactionGoalStatus, "manifest"),
            refused: false,
            has_scripted: false,
            last_hour: None,
        }
    }

    fn details(&mut self, tokens: &In<'_>, token: Option<i64>) -> GoalCells {
        let Some(token) = token.and_then(|token| u32::try_from(token).ok()) else {
            return GoalCells::missing(TextValue::NotRecorded(reason(NO_TOKEN)));
        };
        if let Some(entry) = self.named.get(&token) {
            return entry.clone();
        }
        let spelling = match self.lexicon.spelling(tokens, token) {
            Ok(Some(spelling)) => spelling,
            Ok(None) => return GoalCells::missing(TextValue::NotRecorded(reason(NO_SPELLING))),
            Err(why) => return GoalCells::missing(TextValue::NotRecorded(reason(&why))),
        };
        let unnamed = |why: &str| TextValue::NotRecorded(reason(why));
        let (name, term, description) = match self.definitions.faction_goal_details(spelling, &mut self.lexicon, tokens) {
            Ok(Some(FactionGoalDetails { name, description, description_scripted, term, term_name })) => {
                let name = match name {
                    Ok(name) => Text::new(name).map_or_else(|_| unnamed(NO_NAME), TextValue::Known),
                    Err(why) => unnamed(&why),
                };
                let term = match term_name.filter(|s| !s.is_empty()) {
                    Some(s) => text(&s),
                    None if term.as_deref().is_some_and(|s| !s.is_empty()) => Cell::Text(TextValue::NotRecorded(reason("This goal's term name is not in this recording."))),
                    None => Cell::Empty,
                };
                let description = match description {
                    Ok(Some(desc)) if description_scripted => Description::Scripted { goal: spelling.to_owned(), text: desc },
                    Ok(Some(desc)) => Description::Shown(Text::new(desc).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)))),
                    Ok(None) => Description::Shown(Cell::Empty),
                    Err(why) => Description::Shown(Cell::Text(TextValue::NotRecorded(reason(&why)))),
                };
                (name, term, description)
            }
            Ok(None) => (unnamed("This faction goal is not in the recording's game content"), Cell::Empty, Description::Shown(Cell::Empty)),
            Err(why) => (unnamed(&why), Cell::Empty, Description::Shown(Cell::Empty)),
        };
        let art = match self.definitions.faction_goal_icon(spelling) {
            Ok(Some(sprite)) => {
                let short: String = name.text().map_or(spelling, Text::as_str).to_owned();
                Cell::Art(dataset::art::sprite(&sprite, short))
            }
            Ok(None) | Err(_) => Cell::Empty,
        };
        let entry = GoalCells { name, art, term, description };
        self.named.insert(token, entry.clone());
        entry
    }

    fn described(&self, description: Description, faction: u64, hour: i32) -> Cell {
        match description {
            Description::Shown(cell) => cell,
            Description::Scripted { goal, text } => match self.scripted.expand(Scope::Faction(faction), hour, &goal, &text) {
                Ok(shown) => Text::new(shown.trim()).map_or(Cell::Empty, |shown| Cell::Text(TextValue::Known(shown))),
                Err(_) => Cell::Text(TextValue::NotRecorded(reason("This faction goal's description is not known"))),
            },
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
        self.has_scripted = false;
        self.last_hour = None;
    }
}

impl Fold for FactionGoals {
    fn hour(&mut self, at: &Hour<'_>) {
        let (goals, tokens, status) = (at.input(0), at.input(1), at.input(2));
        self.lexicon.hour(&tokens);
        if !tokens.quiet() || tokens.moved {
            self.named.clear();
        }
        if !goals.complete() {
            if !self.refused || goals.moved {
                self.refuse(&goals.refused("Faction goals are"));
            }
            return;
        }
        let scripted_step = self.has_scripted && self.last_hour != Some(at.hour);
        if goals.quiet() && !goals.moved && tokens.quiet() && !tokens.moved && status.quiet() && !status.moved && !self.refused && !scripted_step {
            self.last_hour = Some(at.hour);
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut has_scripted = false;
        let mut rows: BTreeMap<u128, (RowKey, Vec<Cell>)> = BTreeMap::new();
        for (row, entry) in goals.rows() {
            let (faction, kind, ordinal) = ((entry >> 40) as u64, (entry >> 32) as u8, entry as u32);
            let Some(list) = LISTS.get(usize::from(kind)) else { continue };
            let faction_key = key(faction);
            let state = match state(kind, goals.number(self.status, row)) {
                Ok(state) => text(state),
                Err(why) => Cell::Text(TextValue::NotRecorded(reason(&why))),
            };
            let goal = self.details(&tokens, goals.number(self.token, row));
            has_scripted |= matches!(goal.description, Description::Scripted { .. });
            let description = self.described(goal.description, faction, at.hour);
            let cells = vec![
                text(&faction_key),
                Cell::Text(goal.name),
                Cell::Value(progress(kind, goals.number(self.progress, row))),
                state,
                goal.art,
                goal.term,
                description,
            ];
            rows.insert(entry, (RowKey::new(format!("{faction_key}/{list}#{ordinal}")), cells));
        }
        let manifests: Vec<(u64, Result<Option<i64>, String>)> = if status.complete() {
            status.rows().into_iter().map(|(row, faction)| (faction as u64, match status.number(self.manifest, row) {
                Some(token) => Ok(Some(token)),
                None if status.recorded(self.manifest, row) => Ok(None),
                None => Err(MANIFEST_UNRECORDED.to_owned()),
            })).collect()
        } else {
            let why = status.refused("Faction goal statuses are").to_string();
            let mut factions: Vec<u64> = rows.keys().map(|entry| (entry >> 40) as u64).collect();
            factions.dedup();
            factions.into_iter().map(|faction| (faction, Err(why.clone()))).collect()
        };
        for (faction, manifest) in manifests {
            let faction_key = key(faction);
            let (name, art, term, description) = match manifest {
                Ok(Some(token)) => {
                    let goal = self.details(&tokens, Some(token));
                    has_scripted |= matches!(goal.description, Description::Scripted { .. });
                    let description = self.described(goal.description, faction, at.hour);
                    (goal.name, goal.art, goal.term, description)
                }
                Ok(None) => (TextValue::NotApplicable(reason(NO_MANIFEST)), Cell::Empty, Cell::Empty, Cell::Empty),
                Err(why) => (TextValue::NotRecorded(reason(&why)), Cell::Empty, Cell::Empty, Cell::Empty),
            };
            let cells = vec![text(&faction_key), Cell::Text(name), Cell::Empty, Cell::Empty, art, term, description];
            rows.insert(u128::from(faction) << 40 | MANIFEST << 32, (RowKey::new(format!("{faction_key}/manifest")), cells));
        }
        let gone: Vec<u128> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
        self.has_scripted = has_scripted;
        self.last_hour = Some(at.hour);
    }

    fn gap(&mut self, why: &str) {
        self.lexicon.forget();
        self.named.clear();
        self.refuse(why);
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

    fn retained_bytes(&self) -> usize {
        self.shown
            .memory_bytes()
            .saturating_add(self.named.capacity().saturating_mul(std::mem::size_of::<u32>() + std::mem::size_of::<GoalCells>() + 1))
    }

    fn pure_snapshot(&self) -> bool {
        !self.has_scripted
    }
}
