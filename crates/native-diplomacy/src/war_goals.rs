use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::definitions::Definitions;
use dataset::{Arg, Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::wargoals::justification_paused;
use replay_data::rows::{CountryWargoalRow, TableId, WargoalJustificationRow};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, Reason, Text, TextValue, Value};

use crate::places::{STATE_COLUMNS, partial, state_name};

pub const HELD: &str = "held";
pub const NAME: &str = "name";
pub const TARGET: &str = "target";
pub const TARGET_ART: &str = "target-art";
pub const PLACE: &str = "place";
pub const EXPIRES: &str = "expires";
pub const AVAILABLE: &str = "available";
pub const AT_WAR: &str = "at-war";
pub const PROGRESS: &str = "progress";
pub const COST: &str = "cost";
pub const COMPLETION: &str = "completion";
pub const PAUSED: &str = "paused";

const POINTS: u8 = 5;

pub static WAR_GOALS: Descriptor = Descriptor {
    name: "diplomacy.war-goals",
    version: 2,
    title: "War goals",
    shape: Shape::Table,
    key: "The owning country's TAG#slot, then justify/ordinal for a war goal it is justifying or goal/ordinal for one it holds, the ordinal as the recording lists it",
    columns: &[
        ColumnSpec::new(HELD, CellKind::Value, "1 for a war goal the country holds, 0 for one it is justifying").label("Held"),
        ColumnSpec::new(NAME, CellKind::Text, "The war goal's kind, localised through the recording's names, with the actor's and target's names filled in where the name takes them; partial with the kind's key where the names hold none or a country the name takes is not held at the hour; not recorded naming why").label("Kind"),
        ColumnSpec::new(TARGET, CellKind::Text, "The target country's name from who holds each tag; not recorded where no slot holds the target at the hour").label("Target"),
        ColumnSpec::new(TARGET_ART, CellKind::Art, "The target country's recorded flag chain; empty where no slot holds the target"),
        ColumnSpec::new(PLACE, CellKind::Text, "The states the goal claims, then the countries it would liberate or puppet, joined with a dot; a state by its recorded custom or owner name, else by its name in the recording's own content or that name's key where the localisation has no entry for it, else State and its id, partial; empty where the goal lists none").label("Targets"),
        ColumnSpec::new(EXPIRES, CellKind::Value, "A held goal's expiry as a game hour; not applicable, never expiring, where the goal has no expiry date, as the game expires only a goal with one; empty for a justification").label("Expires"),
        ColumnSpec::new(AVAILABLE, CellKind::Value, "1 where the held goal is listed among the country's unused war goals, else 0; empty for a justification").label("Unused"),
        ColumnSpec::new(AT_WAR, CellKind::Value, "1 where the goal's actor owns a live war relation with its target, else 0; not recorded where either country is unknown or WarOwnedRelations is incomplete; empty for a justification").label("At War"),
        ColumnSpec::new(PROGRESS, CellKind::Value, "A justification's progress in political power points as recorded; empty for a held goal").label("Progress").unit("Points").decimals(5),
        ColumnSpec::new(COST, CellKind::Value, "A justification's total cost in political power points as recorded; empty for a held goal").label("Cost").unit("Points").decimals(5),
        ColumnSpec::new(COMPLETION, CellKind::Value, "A justification's completion as a game hour: its end date, or where the game holds none (its end of time) the hour its remaining cost at its daily cost would complete; not applicable where it holds neither; empty for a held goal").label("Completes"),
        ColumnSpec::new(PAUSED, CellKind::Value, "1 where a justification paying daily lacks the political power to pay, 0 where it pays or pays upfront; not recorded where the country's political power is not; empty for a held goal").label("Paused"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, CountryWargoals, WargoalJustifications or WargoalTargets is not complete; a goal whose owning country no slot holds is counted as not placed; at war is not recorded while WarOwnedRelations is not complete, paused while Countries is not, kinds while LexicalTokens is not, and a state's custom name while States is not",
};

const GOALS: usize = 2;
const JUSTIFICATIONS: usize = 3;
const TARGETS: usize = 4;
const WARS: usize = 5;
const COUNTRIES: usize = 6;
const TOKENS: usize = 7;
const STATES: usize = 8;
const LINKS: usize = 9;

const GOAL_FIELDS: [&str; 5] = ["handle", "actor", "recipient", "goal_type", "expires"];
const JUSTIFICATION_FIELDS: [&str; 9] = ["actor", "recipient", "goal_type", "total_cost_raw", "daily_cost_raw", "progress_raw", "start", "end", "pay_upfront"];

pub static DATASET: Dataset = Dataset {
    descriptor: &WAR_GOALS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryWargoals, columns: &GOAL_FIELDS, keyed: false },
        Input { table: TableId::WargoalJustifications, columns: &JUSTIFICATION_FIELDS, keyed: false },
        Input { table: TableId::WargoalTargets, columns: &["value"], keyed: false },
        Input { table: TableId::WarOwnedRelations, columns: &["first_country", "second_country", "retired"], keyed: false },
        Input { table: TableId::Countries, columns: &["political_power_raw"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::States, columns: &["custom_name", "owner_name"], keyed: true },
        fold::LINKS,
    ],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(WarGoals::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some war goals are not shown because their country is not known at this hour";
pub const TARGET_UNHELD: &str = "The target country is not known at this hour";
pub const KIND_NOT_RECORDED: &str = "The war goal's kind was not recorded at this hour";
pub const KIND_UNSPELLED: &str = "This war goal's kind was not recorded";
pub const ACTOR_UNHELD: &str = "This war goal's name needs its owner's name, which is not known at this hour, so its game name is shown";
pub const TARGET_UNNAMED: &str = "This war goal's name needs its target's name, which is not known at this hour, so its game name is shown";
pub const TARGETS_INCOMPLETE: &str = "The war goal's target list is incomplete at this hour";
pub const NO_EXPIRY: &str = "The war goal's expiry was not recorded";
pub const NEVER_EXPIRES: &str = "Never expires: the game expires only a war goal with an expiry date, and this one has none";
pub const NO_COMPLETION: &str = "The game holds neither an end date nor a daily cost for this justification, so it sets no completion";
pub const POWER_NOT_RECORDED: &str = "The country's political power is not recorded at this hour";
pub const ROW_NOT_RECORDED: &str = "This war goal was not recorded in full at this hour";

pub fn table_columns() -> Vec<Column> {
    WAR_GOALS
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value if c.decimals > 0 => Column::new(c.key, c.label).format(Format::Decimal1),
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

type Key = (u32, u8, u32);

#[derive(Clone, Copy)]
struct Fields {
    goal: [usize; 5],
    justification: [usize; 9],
    value: usize,
    war: [usize; 3],
    power: usize,
    literal: usize,
    state: [usize; 2],
}

impl Fields {
    fn new() -> Self {
        let of = |table: TableId, names: &[&str]| -> Vec<usize> { names.iter().map(|name| fold::column(table, name)).collect() };
        let goal = of(TableId::CountryWargoals, &GOAL_FIELDS);
        let justification = of(TableId::WargoalJustifications, &JUSTIFICATION_FIELDS);
        let war = of(TableId::WarOwnedRelations, &["first_country", "second_country", "retired"]);
        let state = of(TableId::States, &STATE_COLUMNS);
        Self {
            goal: [goal[0], goal[1], goal[2], goal[3], goal[4]],
            justification: std::array::from_fn(|i| justification[i]),
            value: fold::column(TableId::WargoalTargets, "value"),
            war: [war[0], war[1], war[2]],
            power: fold::column(TableId::Countries, "political_power_raw"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            state: [state[0], state[1]],
        }
    }
}

struct Goal {
    country: u32,
    ordinal: u32,
    handle: i64,
    actor: u32,
    recipient: u32,
    goal_type: Option<i64>,
    expires: i32,
}

struct Justification {
    country: u32,
    ordinal: u32,
    goal_type: Option<i64>,
    row: WargoalJustificationRow,
}

pub struct WarGoals {
    shown: Shown<Key>,
    fields: Fields,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    keys: BTreeSet<Key>,
    refused: Option<String>,
    seen: u64,
    unended: bool,
}

fn id(raw: Option<i64>) -> Option<u32> {
    raw.and_then(|raw| u32::try_from(raw).ok())
}

fn points(raw: i64) -> Cell {
    Fixed::new(i128::from(raw), POINTS).map_or_else(|_| Cell::Value(Value::NotRecorded(reason(ROW_NOT_RECORDED))), |fixed| Cell::Value(Value::known(fixed)))
}

fn flag(answer: bool) -> Cell {
    count(Some(i64::from(answer)), None, None)
}

fn joined(parts: Vec<TextValue>) -> Cell {
    if parts.is_empty() {
        return Cell::Empty;
    }
    let mut text = String::new();
    let mut why: Option<Reason> = None;
    for part in parts {
        if !text.is_empty() {
            text.push_str(" · ");
        }
        match part {
            TextValue::Known(shown) => text.push_str(shown.as_str()),
            TextValue::Partial { text: shown, reason, .. } => {
                text.push_str(shown.as_str());
                why.get_or_insert(reason);
            }
            TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => {
                text.push_str("not recorded");
                why.get_or_insert(reason);
            }
        }
    }
    let shown = match (why, Text::new(text.as_str())) {
        (None, Ok(known)) => TextValue::Known(known),
        (Some(why), Ok(text)) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
        (why, Err(_)) => TextValue::NotRecorded(why.unwrap_or_else(|| reason(ROW_NOT_RECORDED))),
    };
    Cell::Text(shown)
}

struct Hourly<'a> {
    holders: &'a Holders,
    names: &'a Names,
    definitions: &'a Definitions,
    targets: BTreeMap<(u32, u8, u32), Vec<(u32, i64)>>,
    wars: Result<HashSet<(u32, u32, u32)>, widget_data::missing::Missing>,
    countries: In<'a>,
    tokens: In<'a>,
    states: In<'a>,
    links: In<'a>,
}

impl Hourly<'_> {
    fn slots(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.holders.holding().slots_of_id(id).filter(|&slot| self.holders.country(slot).is_some())
    }

    fn slot(&self, id: u32) -> Option<u32> {
        self.holders.country_of(&self.links, id)
    }

    fn country_name(&self, id: u32) -> TextValue {
        match self.slot(id).and_then(|slot| self.holders.country(slot)) {
            Some(country) => match &country.cells[0] {
                Cell::Text(name) => name.clone(),
                _ => TextValue::NotRecorded(reason(TARGET_UNHELD)),
            },
            None => TextValue::NotRecorded(reason(TARGET_UNHELD)),
        }
    }

    fn target(&self, id: u32) -> (Cell, Cell) {
        match self.slot(id).and_then(|slot| self.holders.country(slot)) {
            Some(country) => (country.cells[0].clone(), country.cells[2].clone()),
            None => (Cell::Text(TextValue::NotRecorded(reason(TARGET_UNHELD))), Cell::Empty),
        }
    }

    fn values(&self, country: u32, kind: u8, goal: u32) -> Option<Vec<i64>> {
        let Some(listed) = self.targets.get(&(country, kind, goal)) else { return Some(Vec::new()) };
        listed.iter().enumerate().all(|(at, &(ordinal, _))| u32::try_from(at).is_ok_and(|at| at == ordinal)).then(|| listed.iter().map(|&(_, value)| value).collect())
    }

    fn place(&self, fields: &Fields, country: u32, states: u8, goal: u32, countries: &[(u8, &str)]) -> Cell {
        let Some(claimed) = self.values(country, states, goal) else { return Cell::Text(TextValue::NotRecorded(reason(TARGETS_INCOMPLETE))) };
        let mut parts: Vec<TextValue> = claimed.into_iter().map(|state| state_name(&self.states, fields.state, self.definitions, self.names, u32::try_from(state).unwrap_or(u32::MAX))).collect();
        for &(kind, verb) in countries {
            let Some(listed) = self.values(country, kind, goal) else { return Cell::Text(TextValue::NotRecorded(reason(TARGETS_INCOMPLETE))) };
            for raw in listed {
                let name = self.country_name(u32::try_from(raw).unwrap_or(u32::MAX));
                parts.push(match name {
                    TextValue::Known(text) => TextValue::from_option(Some(&format!("{verb} {}", text.as_str())), reason(TARGET_UNHELD)),
                    TextValue::Partial { text, reason, bound } => Text::new(format!("{verb} {}", text.as_str())).map_or(TextValue::NotRecorded(reason.clone()), |text| TextValue::Partial { text, reason, bound }),
                    other => other,
                });
            }
        }
        joined(parts)
    }

    fn kind(&self, fields: &Fields, token: Option<i64>, actor: u32, target: u32) -> TextValue {
        if !self.tokens.complete() {
            return TextValue::NotRecorded(reason(&self.tokens.refused("The war goal's kind is")));
        }
        let Some(token) = token.and_then(|token| u32::try_from(token).ok()) else { return TextValue::NotRecorded(reason(KIND_NOT_RECORDED)) };
        let Some(literal) = self.tokens.find(u128::from(token)).and_then(|at| self.tokens.text(fields.literal, at)).and_then(|literal| std::str::from_utf8(literal).ok()).filter(|literal| !literal.is_empty()) else {
            return TextValue::NotRecorded(reason(KIND_UNSPELLED));
        };
        match self.names.get(literal) {
            Ok(Some(text)) if text.contains('$') => {
                let (actor, target) = (self.country_name(actor), self.country_name(target));
                let (Some(actor_name), Some(target_name)) = (actor.text(), target.text()) else {
                    return partial(literal, if actor.text().is_some() { TARGET_UNNAMED } else { ACTOR_UNHELD });
                };
                let filled = self.names.text_with(literal, &[("ACTOR", Arg::Text(actor_name.as_str())), ("TARGET", Arg::Text(target_name.as_str()))]);
                let unsure = |name: &TextValue| match name {
                    TextValue::Partial { reason, .. } => Some(reason.clone()),
                    TextValue::Known(_) | TextValue::NotRecorded(_) | TextValue::NotApplicable(_) | TextValue::Pending(_) => None,
                };
                match (filled, unsure(&actor).or_else(|| unsure(&target))) {
                    (TextValue::Known(text), Some(why)) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
                    (filled, _) => filled,
                }
            }
            _ => self.names.text(literal),
        }
    }

    fn at_war(&self, actor: u32, recipient: u32) -> Cell {
        let live = match &self.wars {
            Ok(live) => live,
            Err(why) => return Cell::Value(Value::NotRecorded(reason(why))),
        };
        let Some(actor) = self.slot(actor) else { return Cell::Value(Value::NotRecorded(reason("The war goal's actor is not known at this hour"))) };
        let Some(recipient) = self.slot(recipient) else { return Cell::Value(Value::NotRecorded(reason(TARGET_UNHELD))) };
        flag(live.contains(&(actor, actor, recipient)) || live.contains(&(actor, recipient, actor)))
    }

    fn power(&self, fields: &Fields, country: u32) -> Result<Option<i64>, widget_data::missing::Missing> {
        if !self.countries.complete() {
            return Err(self.countries.refusal());
        }
        Ok(self.countries.find(u128::from(country)).and_then(|at| self.countries.number(fields.power, at)))
    }
}

impl WarGoals {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self { shown: Shown::new(table_columns()), fields: Fields::new(), names, definitions, keys: BTreeSet::new(), refused: None, seen: u64::MAX, unended: false }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_string());
    }

    fn goals(&self, rows: &In<'_>) -> Option<Vec<Goal>> {
        let [handle, actor, recipient, goal_type, expires] = self.fields.goal;
        rows.rows()
            .into_iter()
            .map(|(at, key)| {
                Some(Goal {
                    country: (key >> 32) as u32,
                    ordinal: key as u32,
                    handle: rows.number(handle, at)?,
                    actor: id(rows.number(actor, at))?,
                    recipient: id(rows.number(recipient, at))?,
                    goal_type: rows.number(goal_type, at),
                    expires: i32::try_from(rows.number(expires, at)?).ok()?,
                })
            })
            .collect()
    }

    fn justifications(&self, rows: &In<'_>) -> Option<Vec<Justification>> {
        let [actor, recipient, goal_type, total, daily, progress, start, end, upfront] = self.fields.justification;
        rows.rows()
            .into_iter()
            .map(|(at, key)| {
                let number = |column| rows.number(column, at);
                let hour = |column| number(column).and_then(|raw| i32::try_from(raw).ok());
                Some(Justification {
                    country: (key >> 32) as u32,
                    ordinal: key as u32,
                    goal_type: number(goal_type),
                    row: WargoalJustificationRow {
                        country: (key >> 32) as u32,
                        ordinal: key as u32,
                        actor: id(number(actor))?,
                        recipient: id(number(recipient))?,
                        goal_type: 0,
                        total_cost_raw: number(total)?,
                        daily_cost_raw: number(daily)?,
                        progress_raw: number(progress)?,
                        start: hour(start)?,
                        end: hour(end)?,
                        pay_upfront: u8::try_from(number(upfront)?).ok()?,
                        threat_raw: 0,
                    },
                })
            })
            .collect()
    }

    fn wars(&self, rows: &In<'_>, holders: &Holders, links: &In<'_>) -> Result<HashSet<(u32, u32, u32)>, widget_data::missing::Missing> {
        if !rows.complete() {
            return Err(rows.refused("Whether the two countries are at war is"));
        }
        let [first, second, retired] = self.fields.war;
        let slot = |raw: Option<i64>| id(raw).and_then(|id| holders.country_of(links, id));
        let mut live = HashSet::new();
        for (at, key) in rows.rows() {
            if rows.number(retired, at) != Some(0) {
                continue;
            }
            if let (Some(owner), Some(a), Some(b)) = (slot(Some((key >> 32) as i64)), slot(rows.number(first, at)), slot(rows.number(second, at))) {
                live.insert((owner, a, b));
            }
        }
        Ok(live)
    }

    fn targets(&self, rows: &In<'_>) -> BTreeMap<(u32, u8, u32), Vec<(u32, i64)>> {
        let mut out: BTreeMap<(u32, u8, u32), Vec<(u32, i64)>> = BTreeMap::new();
        for (at, key) in rows.rows() {
            let Some(value) = rows.number(self.fields.value, at) else { continue };
            out.entry(((key >> 72) as u32, (key >> 64) as u8, (key >> 32) as u32)).or_default().push((key as u32, value));
        }
        for listed in out.values_mut() {
            listed.sort_unstable();
        }
        out
    }
}

impl Fold for WarGoals {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let holding = holders.holding();
        let inputs: Vec<In<'_>> = (GOALS..=LINKS).map(|i| at.input(i)).collect();
        if let Some(why) = holding.refused() {
            self.refuse(why.to_owned());
            return;
        }
        for i in [GOALS, JUSTIFICATIONS, TARGETS] {
            let rows = &inputs[i - GOALS];
            if !rows.complete() {
                self.refuse(rows.refused("War goals are"));
                return;
            }
        }
        let changed = self.refused.is_some() || self.unended || holding.version() != self.seen || holders.whole() || holders.renamed() || inputs.iter().any(|rows| !rows.quiet() || rows.moved);
        self.seen = holding.version();
        if !changed {
            return;
        }
        let (Some(goals), Some(justifications)) = (self.goals(&inputs[0]), self.justifications(&inputs[1])) else {
            self.refuse(ROW_NOT_RECORDED.to_owned());
            return;
        };
        if self.refused.take().is_some() {
            self.shown.refuse(None);
        }
        let hourly = Hourly {
            holders,
            names: &self.names,
            definitions: &self.definitions,
            targets: self.targets(&inputs[TARGETS - GOALS]),
            wars: self.wars(&inputs[WARS - GOALS], holders, &inputs[LINKS - GOALS]),
            countries: inputs[COUNTRIES - GOALS],
            tokens: inputs[TOKENS - GOALS],
            states: inputs[STATES - GOALS],
            links: inputs[LINKS - GOALS],
        };
        let fields = self.fields;
        let mut next: BTreeSet<Key> = BTreeSet::new();
        let mut unplaced: u32 = 0;
        for goal in &goals {
            let owners: Vec<u32> = hourly.slots(goal.country).collect();
            if owners.is_empty() {
                unplaced = unplaced.saturating_add(1);
                continue;
            }
            let unused = hourly.values(goal.country, 3, 0).unwrap_or_default();
            let (target, art) = hourly.target(goal.recipient);
            let expires = CountryWargoalRow { expires: goal.expires, ..CountryWargoalRow::default() }.serialized_expiry();
            let cells = vec![
                count(Some(1), None, None),
                Cell::Text(hourly.kind(&fields, goal.goal_type, goal.actor, goal.recipient)),
                target,
                art,
                hourly.place(&fields, goal.country, 0, goal.ordinal, &[(1, "Liberate"), (2, "Puppet")]),
                match expires {
                    Some(hour) => count(Some(i64::from(hour)), None, None),
                    None => Cell::Value(Value::NotApplicable(reason(NEVER_EXPIRES))),
                },
                flag(unused.contains(&goal.handle)),
                hourly.at_war(goal.actor, goal.recipient),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
            ];
            for owner in owners {
                let Some(country) = holders.country(owner) else { continue };
                let key = (owner, 1, goal.ordinal);
                next.insert(key);
                self.shown.set(key, RowKey::new(format!("{}/goal/{}", country.key.as_str(), goal.ordinal)), cells.clone());
            }
        }
        for justification in &justifications {
            let owners: Vec<u32> = hourly.slots(justification.country).collect();
            if owners.is_empty() {
                unplaced = unplaced.saturating_add(1);
                continue;
            }
            let row = &justification.row;
            let (target, art) = hourly.target(row.recipient);
            let paused = match hourly.power(&fields, justification.country) {
                Ok(power) => count(justification_paused(row.pay_upfront != 0, row.daily_cost_raw, power).map(i64::from), Some(POWER_NOT_RECORDED), None),
                Err(_) => match justification_paused(row.pay_upfront != 0, row.daily_cost_raw, None) {
                    Some(answer) => flag(answer),
                    None => Cell::Value(Value::NotRecorded(reason(POWER_NOT_RECORDED))),
                },
            };
            let cells = vec![
                count(Some(0), None, None),
                Cell::Text(hourly.kind(&fields, justification.goal_type, row.actor, row.recipient)),
                target,
                art,
                hourly.place(&fields, justification.country, 4, justification.ordinal, &[]),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                points(row.progress_raw),
                points(row.total_cost_raw),
                match row.completion_hour(at.hour) {
                    Some(hour) => count(Some(i64::from(hour)), None, None),
                    None => Cell::Value(Value::NotApplicable(reason(NO_COMPLETION))),
                },
                paused,
            ];
            for owner in owners {
                let Some(country) = holders.country(owner) else { continue };
                let key = (owner, 0, justification.ordinal);
                next.insert(key);
                self.shown.set(key, RowKey::new(format!("{}/justify/{}", country.key.as_str(), justification.ordinal)), cells.clone());
            }
        }
        self.unended = justifications.iter().any(|j| j.row.dated_end().is_none());
        for &old in self.keys.difference(&next) {
            self.shown.remove(old);
        }
        self.keys = next;
        let refused = holding.unresolved().map(|why| reason(&why)).or_else(|| (unplaced > 0).then(|| reason(UNPLACED)));
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
        self.unended = false;
        self.refused = None;
        self.refuse(why.to_owned());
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
}
