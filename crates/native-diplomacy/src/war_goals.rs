use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::definitions::Definitions;
use dataset::keyed::{Keyed, NameKey, Named};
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

const TAG_KEY: u8 = 0;
const WHY_KEY: u8 = 1;

fn why_key(why: &str) -> NameKey {
    NameKey::List(vec![NameKey::Code(WHY_KEY), NameKey::Recorded(Arc::from(why))])
}

fn goal_kind(names: &Names, literal: &str, parties: impl FnOnce() -> (TextValue, TextValue)) -> TextValue {
    match names.get(literal) {
        Ok(Some(text)) if text.contains('$') => {
            let (actor, target) = parties();
            let (Some(actor_name), Some(target_name)) = (actor.text(), target.text()) else {
                return partial(literal, if actor.text().is_some() { TARGET_UNNAMED } else { ACTOR_UNHELD });
            };
            let filled = names.text_with(literal, &[("ACTOR", Arg::Text(actor_name.as_str())), ("TARGET", Arg::Text(target_name.as_str()))]);
            let unsure = |name: &TextValue| match name {
                TextValue::Partial { reason, .. } => Some(reason.clone()),
                TextValue::Known(_) | TextValue::NotRecorded(_) | TextValue::NotApplicable(_) | TextValue::Pending(_) => None,
            };
            match (filled, unsure(&actor).or_else(|| unsure(&target))) {
                (TextValue::Known(text), Some(why)) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
                (filled, _) => filled,
            }
        }
        _ => names.text(literal),
    }
}

fn party_name(identities: &dataset::Identities, key: &NameKey) -> TextValue {
    match key.list() {
        [NameKey::Code(TAG_KEY), NameKey::Recorded(tag), NameKey::Hour(hour)] => match identities.at(tag, *hour).cells() {
            [Cell::Text(name), ..] => name,
            _ => TextValue::NotRecorded(reason(TARGET_UNHELD)),
        },
        [NameKey::Code(WHY_KEY), NameKey::Recorded(why)] => TextValue::NotRecorded(reason(why)),
        _ => TextValue::NotRecorded(reason(ROW_NOT_RECORDED)),
    }
}

fn removal_cells(names: &Names, definitions: &Definitions, identities: &dataset::Identities, key: &NameKey) -> Option<[Cell; 2]> {
    let [kind, actor, target, place] = key.list() else { return None };
    let kind = match kind {
        NameKey::Spelling(literal) => goal_kind(names, literal, || (party_name(identities, actor), party_name(identities, target))),
        other => party_name(identities, other),
    };
    let place = match place.list() {
        [NameKey::List(states), NameKey::List(liberate), NameKey::List(puppet)] => {
            let mut parts: Vec<TextValue> = states.iter().map(|state| crate::places::state_text(definitions, names, state).unwrap_or_else(|| TextValue::NotRecorded(reason(ROW_NOT_RECORDED)))).collect();
            for (verb, listed) in [("Liberate", liberate), ("Puppet", puppet)] {
                parts.extend(listed.iter().map(|party| match party_name(identities, party) {
                    TextValue::Known(text) => TextValue::from_option(Some(&format!("{verb} {}", text.as_str())), reason(TARGET_UNHELD)),
                    TextValue::Partial { text, reason, bound } => Text::new(format!("{verb} {}", text.as_str())).map_or(TextValue::NotRecorded(reason.clone()), |text| TextValue::Partial { text, reason, bound }),
                    other => other,
                }));
            }
            joined(parts)
        }
        _ => Cell::Text(party_name(identities, place)),
    };
    Some([Cell::Text(kind), place])
}

pub fn named(facts: &dataset::Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [kind, place] = removal_cells(&facts.names, &facts.definitions, &facts.identities, key?)?;
    Some(Named::Cells(vec![kind, place]))
}

fn read_goals(fields: &Fields, rows: &In<'_>) -> Option<Vec<Goal>> {
    let [handle, actor, recipient, goal_type, expires] = fields.goal;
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
        goal_kind(self.names, literal, || (self.country_name(actor), self.country_name(target)))
    }

    fn literal(&self, fields: &Fields, token: Option<i64>) -> NameKey {
        if !self.tokens.complete() {
            return why_key(self.tokens.refused("The war goal's kind is").as_str());
        }
        let Some(token) = token.and_then(|token| u32::try_from(token).ok()) else { return why_key(KIND_NOT_RECORDED) };
        match self.tokens.find(u128::from(token)).and_then(|at| self.tokens.text(fields.literal, at)).and_then(|literal| std::str::from_utf8(literal).ok()).filter(|literal| !literal.is_empty()) {
            Some(literal) => NameKey::Spelling(Arc::from(literal)),
            None => why_key(KIND_UNSPELLED),
        }
    }

    fn party(&self, id: u32, hour: i32) -> NameKey {
        match self.slot(id).and_then(|slot| self.holders.country(slot)).and_then(|country| country.key.as_str().split_once('#').map(|(tag, _)| tag.to_owned())).filter(|tag| !tag.is_empty()) {
            Some(tag) => NameKey::List(vec![NameKey::Code(TAG_KEY), NameKey::Recorded(Arc::from(tag)), NameKey::Hour(hour)]),
            None => why_key(TARGET_UNHELD),
        }
    }

    fn removal_key(&self, fields: &Fields, goal: &Goal, hour: i32) -> NameKey {
        let listed = |kind: u8| self.values(goal.country, kind, goal.ordinal);
        let place = match (listed(0), listed(1), listed(2)) {
            (Some(states), Some(liberate), Some(puppet)) => {
                let parties = |raw: Vec<i64>| NameKey::List(raw.into_iter().map(|id| self.party(u32::try_from(id).unwrap_or(u32::MAX), hour)).collect());
                NameKey::List(vec![
                    NameKey::List(states.into_iter().map(|state| crate::places::state_key(&self.states, fields.state, u32::try_from(state).unwrap_or(u32::MAX))).collect()),
                    parties(liberate),
                    parties(puppet),
                ])
            }
            _ => why_key(TARGETS_INCOMPLETE),
        };
        NameKey::List(vec![self.literal(fields, goal.goal_type), self.party(goal.actor, hour), self.party(goal.recipient, hour), place])
    }

    fn named(&self, fields: &Fields, goal: &Goal) -> [Cell; 4] {
        let (target, art) = self.target(goal.recipient);
        [Cell::Text(self.kind(fields, goal.goal_type, goal.actor, goal.recipient)), target, art, self.place(fields, goal.country, 0, goal.ordinal, &[(1, "Liberate"), (2, "Puppet")])]
    }

    fn target_slot(&self, goal: &Goal) -> Cell {
        self.slot(goal.recipient).map_or_else(|| Cell::Value(Value::NotRecorded(reason(TARGET_UNHELD))), |slot| count(Some(i64::from(slot)), None, None))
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
        read_goals(&self.fields, rows)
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
        Self::targets_of(&self.fields, rows)
    }

    fn targets_of(fields: &Fields, rows: &In<'_>) -> BTreeMap<(u32, u8, u32), Vec<(u32, i64)>> {
        let mut out: BTreeMap<(u32, u8, u32), Vec<(u32, i64)>> = BTreeMap::new();
        for (at, key) in rows.rows() {
            let Some(value) = rows.number(fields.value, at) else { continue };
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
            let [kind, target, art, place] = hourly.named(&fields, goal);
            let expires = CountryWargoalRow { expires: goal.expires, ..CountryWargoalRow::default() }.serialized_expiry();
            let cells = vec![
                count(Some(1), None, None),
                kind,
                target,
                art,
                place,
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

pub static WAR_GOAL_REMOVALS: Descriptor = Descriptor {
    name: "diplomacy.war-goal-removals",
    version: 1,
    title: "Removed war goals",
    shape: Shape::Log,
    key: "One occurrence for each war goal (CountryWargoals, by its handle) a country held at one hour and no longer holds at the next, both hours recorded in full, and one for each holder slot that held the country, born at the hour the goal is first no longer held",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the country first no longer held the war goal").label("Removed"),
        ColumnSpec::new("country", CellKind::Value, "The holder slot that held the goal's country the hour before: the column a view filters on").label("Country").indexed(),
        ColumnSpec::new("kind", CellKind::Text, "The war goal's kind, named as diplomacy.war-goals named it the last hour it was held").label("Kind"),
        ColumnSpec::new(TARGET, CellKind::Value, "The holder slot that held the target country the last hour the goal was held; not recorded where no slot held it").label("Target"),
        ColumnSpec::new(PLACE, CellKind::Text, "The states the goal claimed and the countries it would liberate or puppet, as diplomacy.war-goals listed them the last hour it was held; empty where it listed none").label("Targets"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose holders, CountryWargoals, WargoalJustifications or WargoalTargets are not complete, or whose goals cannot all be read, is dark and placed as a gap, and a goal removed across a dark hour or a hour no session recorded is not shown, since the hour it was removed is not known; the game records no reason a goal was removed",
};

pub const REMOVED_DATE: usize = 0;
pub const REMOVED_COUNTRY: usize = 1;
pub const REMOVED_KIND: usize = 2;
pub const REMOVED_TARGET: usize = 3;
pub const REMOVED_PLACE: usize = 4;

pub static REMOVALS_DATASET: dataset::stream::StreamDataset =
    dataset::stream::StreamDataset { descriptor: &WAR_GOAL_REMOVALS, inputs: DATASET.inputs, kind: dataset::stream::Kind::Log, seed: Seed::HourBefore, open: open_removals };

fn open_removals(_: &dataset::Instance, facts: &dataset::Facts) -> Box<dyn dataset::stream::Stream> {
    Box::new(WarGoalRemovals {
        out: dataset::log::LogOut::new(&WAR_GOAL_REMOVALS),
        fields: Fields::new(),
        names: Arc::clone(&facts.names),
        definitions: Arc::clone(&facts.definitions),
        identities: Arc::clone(&facts.identities),
        keyed: Keyed::default(),
        held: dataset::handover::Kept::new(),
        primed: false,
        told: dataset::handover::Scalars::default(),
        seen: u64::MAX,
    })
}

const PRIMED: u8 = dataset::handover::OWN;
const HELD_GOALS: u8 = dataset::handover::OWN + 1;

#[derive(Clone, Debug, PartialEq)]
struct HeldGoal {
    owners: Vec<u32>,
    target: Cell,
    key: NameKey,
}

fn held_key(country: u32, handle: i64) -> u128 {
    (u128::from(country) << 64) | u128::from(handle as u64)
}

fn put_held(held: &HeldGoal, w: &mut widget_data::model::Writer) {
    use widget_data::model::Codec;
    w.list(&held.owners, |w, &owner| w.u64(u64::from(owner)));
    held.target.encode(w);
    held.key.put(w);
}

fn take_held(r: &mut widget_data::model::Reader<'_>) -> Result<HeldGoal, widget_data::model::CodecError> {
    use widget_data::model::Codec;
    let owners = r.list(|r| r.u64().and_then(|owner| u32::try_from(owner).map_err(|_| widget_data::model::CodecError::BadNumber)))?;
    let target = Cell::decode(r)?;
    let key = NameKey::take(r)?;
    Ok(HeldGoal { owners, target, key })
}

pub struct WarGoalRemovals {
    out: dataset::log::LogOut,
    fields: Fields,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    identities: Arc<dataset::Identities>,
    keyed: Keyed,
    held: dataset::handover::Kept<u128, HeldGoal>,
    primed: bool,
    told: dataset::handover::Scalars,
    seen: u64,
}

impl WarGoalRemovals {
    fn dark(&mut self, dark: dataset::stream::Dark) {
        self.held.clear();
        self.primed = false;
        self.out.dark(dark);
    }

    fn scalars(&self) -> Vec<u8> {
        dataset::handover::bytes(|w| w.bool(self.primed))
    }
}

impl dataset::stream::Stream for WarGoalRemovals {
    fn hour(&mut self, at: &Hour<'_>) {
        use dataset::stream::Dark;
        self.out.begin(at.hour);
        self.keyed.clear();
        let holders = at.holders();
        let holding = holders.holding();
        let inputs: Vec<In<'_>> = (GOALS..=LINKS).map(|i| at.input(i)).collect();
        if let Some(why) = holding.refused() {
            self.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        for i in [GOALS, JUSTIFICATIONS, TARGETS] {
            let rows = &inputs[i - GOALS];
            if !rows.complete() {
                self.dark(Dark::Blind(Arc::from(rows.refused("War goals are"))));
                return;
            }
        }
        self.out.lit();
        let changed = !self.primed || holding.version() != self.seen || holders.whole() || holders.renamed() || inputs.iter().any(|rows| !rows.quiet() || rows.moved);
        self.seen = holding.version();
        if !changed {
            return;
        }
        let Some(goals) = read_goals(&self.fields, &inputs[0]) else {
            self.dark(Dark::Blind(Arc::from(ROW_NOT_RECORDED)));
            return;
        };
        let hourly = Hourly {
            holders,
            names: &self.names,
            definitions: &self.definitions,
            targets: WarGoals::targets_of(&self.fields, &inputs[TARGETS - GOALS]),
            wars: Err(widget_data::missing::Missing::from(WAR_UNNEEDED)),
            countries: inputs[COUNTRIES - GOALS],
            tokens: inputs[TOKENS - GOALS],
            states: inputs[STATES - GOALS],
            links: inputs[LINKS - GOALS],
        };
        let next: BTreeMap<u128, HeldGoal> = goals.iter().map(|goal| (held_key(goal.country, goal.handle), HeldGoal { owners: hourly.slots(goal.country).collect(), target: hourly.target_slot(goal), key: hourly.removal_key(&self.fields, goal, at.hour) })).collect();
        let gone: Vec<u128> = self.held.keys().copied().filter(|key| !next.contains_key(key)).collect();
        let mut id = 0_u64;
        for key in gone {
            let Some(HeldGoal { owners, target, key: named }) = self.held.remove(&key) else { continue };
            if !self.primed {
                continue;
            }
            let [kind, place] = removal_cells(&self.names, &self.definitions, &self.identities, &named).unwrap_or_else(|| [Cell::Text(TextValue::NotRecorded(reason(ROW_NOT_RECORDED))), Cell::Empty]);
            for owner in owners {
                let cells = vec![Cell::Int(i64::from(at.hour)), count(Some(i64::from(owner)), None, None), kind.clone(), target.clone(), place.clone()];
                let birth = dataset::log::Birth { id, index: vec![(REMOVED_COUNTRY as u8, u64::from(owner))], cells, children: Vec::new() };
                self.keyed.set(&RowKey::new(id.to_string()), named.clone());
                id += 1;
                self.out.born_closed(birth);
            }
        }
        for (key, held) in next {
            if self.held.get(&key) != Some(&held) {
                self.held.insert(key, held);
            }
        }
        self.primed = true;
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.dark(dataset::stream::Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.held.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(dataset::handover::key(PRIMED, 0), self.scalars().as_slice());
        self.out.export(dataset::handover::LOG, out) && self.held.export(HELD_GOALS, out, put_held)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        dataset::handover::claimed(records, &[PRIMED, dataset::handover::LOG, HELD_GOALS])?;
        let mut scalars = dataset::handover::of(records, PRIMED);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the removed war goals log's loose fields are not one record".to_owned());
        };
        self.primed = dataset::handover::read("removed war goals log's fields", bytes, |r| r.bool())?;
        self.told.import();
        self.out.import(dataset::handover::LOG, records)?;
        self.held.import(HELD_GOALS, records, take_held)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(dataset::handover::key(PRIMED, 0), self.scalars(), out);
        let log = self.out.changed(dataset::handover::LOG, out);
        let held = self.held.changed(HELD_GOALS, out, put_held);
        scalars && log && held
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

const WAR_UNNEEDED: &str = "A removed war goal's log names no war";

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::make_campaign;
    use crate::test_support::capture_states;
    use dataset::testing::{holder, snapshot};
    use dataset::{Facts, Identities, Identity};
    use replay_data::rows::{CountryLinkRow, CountryRow, LexicalTokenRow, StateRow, TagNameRow, WarOwnedRelationRow, WargoalTargetRow};

    pub const EXPIRY: i32 = 43_830_000;

    fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
        let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key:?} in {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
        state.table.cell(row, state.table.column(column).unwrap_or_else(|| panic!("missing column {column:?}")))
    }

    fn number(state: &State, key: &str, column: &str) -> Option<i128> {
        cell(state, key, column).value().and_then(Value::exact).map(Fixed::trunc)
    }

    fn shown(state: &State, key: &str, column: &str) -> Option<String> {
        cell(state, key, column).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
    }

    fn why(state: &State, key: &str, column: &str) -> String {
        let found = cell(state, key, column);
        match found {
            Cell::Value(value) => value.reason().map(|r| r.as_str().to_owned()),
            Cell::Text(TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason)) => Some(reason.as_str().to_owned()),
            _ => None,
        }
        .unwrap_or_else(|| panic!("{key} {column} has no reason: {found:?}"))
    }

    pub(crate) fn campaign() -> dataset::testing::Campaign {
        let names = crate::test_content::names(&[("syn_claim", "Claim Land"), ("syn_bind", "$ACTOR$ binds $TARGET$"), ("SYN_STATE_12", "Lowfen")]);
        let definitions = crate::test_content::states(&[(12, "SYN_STATE_12")]);
        let mut identities = Identities::default();
        identities.known(0, 1_000);
        for (tag, name, index) in [("KQA", "Qarn Union", 0), ("KQB", "Bexmark", 1), ("KQC", "Zedland", 2), ("KQD", "Dovrin Isles", 3)] {
            identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: widget_data::model::Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
        }
        make_campaign!(Facts { names, definitions, identities: Arc::new(identities), ..Facts::default() }, 7, vec![(0, 0, 4), (0, 6, 6)], |s, h| {
            let tags = ["KQA", "KQB", "KQC", "KQD"];
            snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
            let held: Vec<_> = tags.iter().zip(0u32..).filter(|&(_, slot)| h != 6 || slot != 2).map(|(t, slot)| holder(t, slot + 1, slot, 100 + slot)).collect();
            snapshot(s, TableId::TagHolders, &held);
            snapshot(s, TableId::LexicalTokens, &[7u32, 8, 9].iter().zip(["syn_claim", "syn_bind", "syn_unnamed"]).map(|(&token, l)| LexicalTokenRow { token, literal: l.as_bytes().to_vec() }).collect::<Vec<_>>());
            snapshot(s, TableId::States, &[StateRow { id: 11, custom_name: b"Upper Varn".to_vec(), ..StateRow::default() }, StateRow { id: 12, ..StateRow::default() }]);
            if h != 2 {
                let goals = [
                    CountryWargoalRow { country: 100, ordinal: 0, handle: 900, actor: 100, recipient: 101, goal_type: 7, name_token: 0, expires: EXPIRY },
                    CountryWargoalRow { country: 100, ordinal: 1, handle: 901, actor: 100, recipient: 102, goal_type: 8, name_token: 0, expires: 0 },
                    CountryWargoalRow { country: 555, ordinal: 0, handle: 902, actor: 555, recipient: 100, goal_type: 7, name_token: 0, expires: 0 },
                    CountryWargoalRow { country: 100, ordinal: 2, handle: 903, actor: 100, recipient: 345, goal_type: 7, name_token: 0, expires: 0 },
                ];
                snapshot(s, TableId::CountryWargoals, &goals);
            }
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 345, canonical_slot: 3 }]);
            let target = |kind, goal, ordinal, value| WargoalTargetRow { country: 100, kind, goal, ordinal, value };
            snapshot(s, TableId::WargoalTargets, &[target(0, 0, 0, 11), target(0, 0, 1, 12), target(0, 0, 2, 13), target(1, 1, 0, 103), target(3, 0, 0, 900)]);
            let justification = WargoalJustificationRow {
                country: 101,
                ordinal: 0,
                actor: 101,
                recipient: 100,
                goal_type: 9,
                total_cost_raw: 5_000_000,
                daily_cost_raw: 100_000,
                progress_raw: 1_000_000,
                start: 0,
                end: if h < 3 { WargoalJustificationRow::END_OF_TIME } else { 40 * 24 },
                pay_upfront: 0,
                threat_raw: 0,
            };
            snapshot(s, TableId::WargoalJustifications, &[justification]);
            let power = if h == 0 { 50_000 } else { 200_000 };
            snapshot(s, TableId::Countries, &[CountryRow { id: 101, canonical_slot: 1, tag: b"KQB".to_vec(), political_power_raw: Some(power), ..CountryRow::default() }]);
            if h != 4 {
                snapshot(s, TableId::WarOwnedRelations, &[
                    WarOwnedRelationRow { owner: 100, ordinal: 0, first_country: 100, second_country: 102, retired: 0, ..WarOwnedRelationRow::default() },
                    WarOwnedRelationRow { owner: 100, ordinal: 1, first_country: 345, second_country: 100, retired: u8::from(h == 0), ..WarOwnedRelationRow::default() },
                ]);
            }
        })
    }

    pub(crate) fn removals_campaign() -> dataset::testing::Campaign {
        let names = crate::test_content::names(&[("syn_claim", "Claim Land"), ("syn_bind", "$ACTOR$ binds $TARGET$")]);
        let mut identities = Identities::default();
        identities.known(0, 1_000);
        for (tag, name, index) in [("KQA", "Qarn Union", 0), ("KQB", "Bexmark", 1), ("KQC", "Zedland", 2)] {
            identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: widget_data::model::Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
        }
        make_campaign!(Facts { names, identities: Arc::new(identities), ..Facts::default() }, 6, vec![(0, 0, 5)], |s, h| {
            let tags = ["KQA", "KQB", "KQC"];
            snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
            snapshot(s, TableId::TagHolders, &tags.iter().zip(0u32..).map(|(t, slot)| holder(t, slot + 1, slot, 100 + slot)).collect::<Vec<_>>());
            snapshot(s, TableId::LexicalTokens, &[7u32, 8].iter().zip(["syn_claim", "syn_bind"]).map(|(&token, l)| LexicalTokenRow { token, literal: l.as_bytes().to_vec() }).collect::<Vec<_>>());
            let claim = CountryWargoalRow { country: 100, ordinal: 0, handle: 900, actor: 100, recipient: 101, goal_type: 7, name_token: 0, expires: 0 };
            let bind = CountryWargoalRow { country: 100, ordinal: 1, handle: 901, actor: 100, recipient: 102, goal_type: 8, name_token: 0, expires: 0 };
            match h {
                0 | 1 => snapshot(s, TableId::CountryWargoals, &[claim.clone(), bind]),
                2 => snapshot(s, TableId::CountryWargoals, &[claim]),
                3 => {}
                _ => snapshot(s, TableId::CountryWargoals, &Vec::<CountryWargoalRow>::new()),
            }
            snapshot(s, TableId::WargoalTargets, &Vec::<WargoalTargetRow>::new());
            snapshot(s, TableId::WargoalJustifications, &Vec::<WargoalJustificationRow>::new());
        })
    }

    #[test]
    fn a_war_goal_no_longer_held_is_logged_at_the_hour_it_went_with_its_last_names_and_one_removed_unseen_is_not() {
        let campaign = removals_campaign();
        let mut baked = dataset_fixtures::log(&campaign, dataset::Registration::Stream(&REMOVALS_DATASET), &WAR_GOAL_REMOVALS.instance(WAR_GOAL_REMOVALS.defaults()));
        let page = baked.page(5, dataset::log_read::Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
        let text = |cell: &Cell| cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let rows: Vec<(i32, Cell, Option<String>, Option<i64>)> = page.rows.iter().map(|row| (row.occurrence.born, row.occurrence.cells[REMOVED_DATE].clone(), text(&row.occurrence.cells[REMOVED_KIND]), views::series::int_cell(&row.occurrence.cells[REMOVED_TARGET]))).collect();
        assert_eq!(rows, [(2, Cell::Int(2), Some("Qarn Union binds Zedland".to_owned()), Some(2))], "the goal gone at hour 2 is logged once with the names it last had; the one gone across the unread hour 3 is not");
        assert_eq!(page.rows[0].occurrence.index, [(REMOVED_COUNTRY as u8, 0)], "indexed by the holder slot that held it");
        assert_eq!(page.gaps.iter().map(|g| (g.first, g.last)).collect::<Vec<_>>(), [(3, 3)], "the hour war goals were not read is placed as a gap");
    }

    #[test]
    fn war_goals_record_kinds_targets_states_war_justification_progress_refusals_and_gaps() {
        let campaign = campaign();
        let instance = WAR_GOALS.instance(WAR_GOALS.defaults());
        let states = capture_states(&campaign, &DATASET, &instance);

        let first = &states[0];
        assert_eq!(first.missing, None);
        assert_eq!(number(first, "KQA#0/goal/0", HELD), Some(1));
        assert_eq!(shown(first, "KQA#0/goal/0", NAME).as_deref(), Some("Claim Land"));
        assert!(matches!(cell(first, "KQA#0/goal/0", TARGET_ART), Cell::Art(_)), "a held target has its flag");
        assert_eq!(shown(first, "KQA#0/goal/0", PLACE).as_deref(), Some("Upper Varn · Lowfen · State 13"), "a state by its custom name, else by its name in the recording's content, else by its id");
        assert_eq!(why(first, "KQA#0/goal/0", PLACE), "This state is not in the recording's game content", "a state the content does not name is partial");
        assert_eq!(number(first, "KQA#0/goal/0", EXPIRES), Some(i128::from(EXPIRY)));
        assert_eq!(number(first, "KQA#0/goal/0", AVAILABLE), Some(1), "a goal listed as unused is available");
        assert_eq!(number(first, "KQA#0/goal/0", AT_WAR), Some(0));
        assert_eq!(shown(first, "KQA#0/goal/1", NAME).as_deref(), Some("Qarn Union binds Zedland"), "a kind whose name takes the actor and target is filled with both");
        assert_eq!(shown(first, "KQA#0/goal/0", TARGET).as_deref(), Some("Bexmark"));
        assert_eq!(shown(first, "KQA#0/goal/2", TARGET).as_deref(), Some("Dovrin Isles"), "a target named by an earlier object of a country the game re-created is the country its link resolves to");
        assert_eq!(shown(first, "KQA#0/goal/1", PLACE).as_deref(), Some("Liberate Dovrin Isles"), "liberated countries are named");
        assert_eq!(number(first, "KQA#0/goal/1", AT_WAR), Some(1), "a live war relation owned by the actor against the target");
        assert_eq!(number(first, "KQA#0/goal/1", AVAILABLE), Some(0));
        assert!(matches!(cell(first, "KQA#0/goal/1", EXPIRES), Cell::Value(Value::NotApplicable(why)) if why.as_str() == NEVER_EXPIRES), "a goal with no expiry date never expires, as the game's daily pass removes only a goal whose expiry is set: {:?}", cell(first, "KQA#0/goal/1", EXPIRES));
        assert_eq!(number(first, "KQB#1/justify/0", HELD), Some(0));
        assert_eq!(shown(first, "KQB#1/justify/0", NAME).as_deref(), Some("syn_unnamed"), "a goal the recording does not localise is shown as its key, as the game shows it");
        assert_eq!(number(first, "KQB#1/justify/0", PROGRESS), Some(10));
        assert_eq!(number(first, "KQB#1/justify/0", COST), Some(50));
        assert_eq!(number(first, "KQB#1/justify/0", COMPLETION), Some(40 * 24), "an end at the game's end of time is no end date: the remaining cost at the daily cost");
        assert_eq!(number(first, "KQB#1/justify/0", PAUSED), Some(1), "too little political power to pay the daily cost");
        assert_eq!(first.population.unplaced, 1, "a goal whose owner no slot holds is counted");
        assert_eq!(first.population.refused.as_ref().map(Reason::as_str), Some(UNPLACED));

        assert_eq!(number(&states[1], "KQA#0/goal/2", AT_WAR), Some(1), "the live relation resolves that same earlier country object");
        assert_eq!(number(&states[1], "KQB#1/justify/0", PAUSED), Some(0));
        assert_eq!(number(&states[1], "KQB#1/justify/0", COMPLETION), Some(1 + 40 * 24), "a completion without a recorded end follows the hour");
        assert!(states[2].missing.as_deref().is_some_and(|m| m.starts_with("War goals are")), "got {:?}", states[2].missing);
        assert_eq!(states[3].missing, None);
        assert_eq!(number(&states[3], "KQA#0/goal/1", AT_WAR), Some(1));
        assert!(why(&states[4], "KQA#0/goal/1", AT_WAR).starts_with("Whether the two countries are at war is"), "war relations not recorded");
        assert!(states[5].missing.is_some(), "a gap hour is refused");
        assert_eq!(states[6].missing, None);
        assert_eq!(why(&states[6], "KQA#0/goal/1", TARGET), TARGET_UNHELD);
        assert_eq!(why(&states[6], "KQA#0/goal/1", AT_WAR), TARGET_UNHELD);
        assert_eq!((shown(&states[6], "KQA#0/goal/1", NAME).as_deref(), why(&states[6], "KQA#0/goal/1", NAME)), (Some("syn_bind"), TARGET_UNNAMED.to_owned()), "a kind that takes a target no slot holds is shown by its key, naming why");
        assert_eq!(cell(&states[6], "KQA#0/goal/1", TARGET_ART), &Cell::Empty);

    }
}
