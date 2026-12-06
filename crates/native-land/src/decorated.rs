use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::division_career::{HISTORY_AWARDS, HISTORY_SUMMARY, enemy_killed_men, history_division, history_list, history_ordinal, manpower_sum};
use replay_data::rows::{DivisionManpowerContributor, NameOperands, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Format, TextValue, Value};

use crate::division_name;
use crate::template::{self, NO_TEMPLATE};

pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a division's row; on a medal award row, the division's key");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "On a division's row, the division's own recorded or generated name from its name group (template name marked partial with the reason when unavailable); on an award row, the medal's localised name").label("Division");
pub const TEMPLATE: ColumnSpec = ColumnSpec::new("template", CellKind::Text, "On a division's row, its template's name from the recording and localisation; empty on an award row").label("Template");
pub const COUNTER: ColumnSpec = ColumnSpec::new("counter", CellKind::Art, "On a division's row, its template counter; on an award row, the medal's sprite and frame from the recording's medal definitions");
pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country that owns the division (its expeditionary owner when lent), as world.countries shows it").label("Country");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "The flag of the country that owns the division").label("Flag");
pub const MEDALS: ColumnSpec = ColumnSpec::new("medals", CellKind::Value, "On a division's row, the recorded medal total of its history; on an award row, how many times that medal was awarded").label("Medals").unit("Medals");
pub const EXPERIENCE: ColumnSpec = ColumnSpec::new("experience", CellKind::Value, "Manpower-normalised division experience, fixed-point with five decimals").label("Experience").decimals(5);
pub const LEVEL_NAME: ColumnSpec = ColumnSpec::new("level-name", CellKind::Text, "The division's in-game experience level name from NMilitary.UNIT_EXP_LEVELS and localisation").label("Level");
pub const KILLED: ColumnSpec = ColumnSpec::new("enemy-killed", CellKind::Value, "Enemy men the division killed in the battles the recording holds, rounded to whole men").label("Enemy Killed").unit("Casualties");
pub const CASUALTIES: ColumnSpec = ColumnSpec::new("casualties", CellKind::Value, "The game's count of the men the division has lost, as its panel shows Casualties taken").label("Casualties Taken").unit("Casualties");

pub const COLUMNS: [ColumnSpec; 11] = [PARENT, NAME, TEMPLATE, COUNTER, COUNTRY, FLAG, MEDALS, EXPERIENCE, LEVEL_NAME, KILLED, CASUALTIES];

pub static DECORATED: Descriptor = Descriptor {
    name: "land.decorated-divisions",
    version: 2,
    title: "Decorated divisions",
    shape: Shape::Table,
    key: "The division's recorded id (and <id>/m/<ordinal> for each distinct medal held); one division row for every division shown on the map whose recorded history holds at least one medal and whose country a slot holds",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A figure the recording does not hold is not recorded with its reason, never zero; a division whose history the game refused to give, or whose country no slot holds, is counted as not placed; the hour is refused, naming why, while Divisions or DivisionHistory is not complete or who holds each tag is not known",
};

const DIVISIONS: usize = 2;
const HISTORY: usize = 3;
const STATUS: usize = 4;
const KILLS: usize = 5;
const TEMPLATES: usize = 6;
const ICONS: usize = 7;
const LAND_INPUTS: usize = 8;
const LEXICAL: usize = 9;

const DIVISION_FIELDS: [&str; 4] = ["roster_owner", "expeditionary_owner", "template", "reveal_skip"];
const HISTORY_FIELDS: [&str; 6] = ["available", "reason", "amount", "medal_token", "medal_definition", "medal_enabled"];
const STATUS_FIELDS: [&str; 4] = ["career_counter", "name", "naming", "experience"];
const KILL_FIELDS: [&str; 2] = ["killed_raw", "incomplete_from"];
const ICON_FIELDS: [&str; 3] = ["priority_unit", "priority_unit_name", "custom_icon"];

pub static DATASET: Dataset = Dataset {
    descriptor: &DECORATED,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::Divisions, columns: &DIVISION_FIELDS, keyed: true },
        Input { table: TableId::DivisionHistory, columns: &HISTORY_FIELDS, keyed: false },
        Input { table: TableId::DivisionStatus, columns: &STATUS_FIELDS, keyed: true },
        Input { table: TableId::DivisionKills, columns: &KILL_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplates, columns: &["name", "name_key"], keyed: true },
        Input { table: TableId::DivisionTemplateIcons, columns: &ICON_FIELDS, keyed: true },
        Input { table: TableId::DivisionLandInputs, columns: &["manpower"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Decorated::with_definitions(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some divisions are not ranked: the game refused their history, or no slot holds their country, at this hour";
pub const KILLS_UNKNOWN: &str = game_model::division_career::KILLS_UNKNOWN;
const CASUALTIES_MISSING: &str = "The division's casualties taken were not recorded at this hour";
const EXPERIENCE_MISSING: &str = "The division's experience was not recorded at this hour";
const MANPOWER_MISSING: &str = "The division's manpower was not recorded at this hour";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Medals {
    Held(i64),
    Refused(Arc<str>),
}

pub fn summary(division_and_list: u128) -> Option<u64> {
    (history_list(division_and_list) == HISTORY_SUMMARY).then_some(history_division(division_and_list))
}

pub fn men(raw: i64) -> i64 {
    enemy_killed_men(raw)
}

pub fn killed(row: Option<(Option<i64>, Option<i64>)>) -> Value {
    match row {
        None => Value::known(Fixed::integer(0)),
        Some((_, Some(_))) => Value::NotRecorded(reason(KILLS_UNKNOWN)),
        Some((raw, None)) => Value::known(Fixed::integer(i128::from(men(raw.unwrap_or(0))))),
    }
}

type AwardEntry = (Option<i32>, Option<i32>);
type RowId = (u64, u32);

pub struct Decorated {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<RowId>,
    medals: HashMap<u64, Medals>,
    awards: HashMap<u64, BTreeMap<u32, AwardEntry>>,
    child_counts: HashMap<u64, u32>,
    templates: HashMap<u64, u64>,
    by_template: HashMap<u64, BTreeSet<u64>>,
    unplaced: BTreeSet<u64>,
    division: [usize; 4],
    history: [usize; 6],
    status: [usize; 4],
    kills: [usize; 2],
    template: [usize; 2],
    icon: [usize; 3],
    manpower: usize,
    literal: usize,
    refused: bool,
    seen: u64,
}

impl Decorated {
    pub fn new(names: Arc<Names>) -> Self {
        Self::with_definitions(names, Arc::new(Definitions::default()))
    }

    pub fn with_definitions(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.key {
            "experience" => Column::new(c.key, c.label).format(Format::Amount),
            _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            names,
            definitions,
            shown: Shown::new(columns.collect()),
            medals: HashMap::new(),
            awards: HashMap::new(),
            child_counts: HashMap::new(),
            templates: HashMap::new(),
            by_template: HashMap::new(),
            unplaced: BTreeSet::new(),
            division: DIVISION_FIELDS.map(|f| fold::column(TableId::Divisions, f)),
            history: HISTORY_FIELDS.map(|f| fold::column(TableId::DivisionHistory, f)),
            status: STATUS_FIELDS.map(|f| fold::column(TableId::DivisionStatus, f)),
            kills: KILL_FIELDS.map(|f| fold::column(TableId::DivisionKills, f)),
            template: ["name", "name_key"].map(|f| fold::column(TableId::DivisionTemplates, f)),
            icon: ICON_FIELDS.map(|f| fold::column(TableId::DivisionTemplateIcons, f)),
            manpower: fold::column(TableId::DivisionLandInputs, "manpower"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn read(&self, table: &In<'_>, slot: u32) -> Option<Medals> {
        if table.number(self.history[0], slot).unwrap_or(0) == 0 {
            let why = table
                .text(self.history[1], slot)
                .map(String::from_utf8_lossy)
                .filter(|w| !w.is_empty())
                .map_or_else(|| "The game gave no history for this division".to_owned(), |w| w.into_owned());
            return Some(Medals::Refused(Arc::from(why)));
        }
        let amount = table.number(self.history[2], slot).unwrap_or(0);
        (amount > 0).then_some(Medals::Held(amount))
    }

    fn read_award(&self, table: &In<'_>, slot: u32) -> Option<AwardEntry> {
        if table.number(self.history[5], slot).unwrap_or(0) == 0 {
            return None;
        }
        let token = table.number(self.history[3], slot).and_then(|v| i32::try_from(v).ok());
        let def = table.number(self.history[4], slot).and_then(|v| i32::try_from(v).ok());
        Some((token, def))
    }

    fn set(&mut self, division: u64, medals: Option<Medals>) -> bool {
        match medals {
            Some(medals) => self.medals.insert(division, medals.clone()) != Some(medals),
            None => self.medals.remove(&division).is_some(),
        }
    }

    fn set_award(&mut self, division: u64, ordinal: u32, award: Option<AwardEntry>) -> bool {
        match award {
            Some(entry) => self.awards.entry(division).or_default().insert(ordinal, entry) != Some(entry),
            None => {
                let Some(map) = self.awards.get_mut(&division) else { return false };
                let removed = map.remove(&ordinal).is_some();
                if map.is_empty() {
                    self.awards.remove(&division);
                }
                removed
            }
        }
    }

    fn clear_children(&mut self, division: u64) {
        if let Some(old) = self.child_counts.remove(&division) {
            for idx in 1..=old {
                self.shown.remove((division, idx));
            }
        }
    }

    fn index(&mut self, division: u64, template: Option<u64>) {
        let old = match template {
            Some(template) => self.templates.insert(division, template),
            None => self.templates.remove(&division),
        };
        if old == template {
            return;
        }
        if let Some(old) = old
            && let Some(set) = self.by_template.get_mut(&old)
        {
            set.remove(&division);
            if set.is_empty() {
                self.by_template.remove(&old);
            }
        }
        if let Some(template) = template {
            self.by_template.entry(template).or_default().insert(division);
        }
    }

    fn row(&mut self, division: u64, held: &Holders, at: &Hour<'_>) {
        let divisions = at.input(DIVISIONS);
        let found = divisions.find(u128::from(division)).filter(|&slot| divisions.number(self.division[3], slot).unwrap_or(0) == 0);
        let medals = found.and_then(|_| self.medals.get(&division).cloned());
        let Some((slot, medals)) = found.zip(medals) else {
            self.unplaced.remove(&division);
            self.index(division, None);
            self.clear_children(division);
            return self.shown.remove((division, 0));
        };
        let Medals::Held(medals) = medals else {
            self.unplaced.insert(division);
            self.index(division, None);
            self.clear_children(division);
            return self.shown.remove((division, 0));
        };
        let number = |at: usize| divisions.number(self.division[at], slot).unwrap_or(0);
        let expeditionary = number(1);
        let owner = u32::try_from(if i32::try_from(expeditionary).unwrap_or(0) > 0 { expeditionary } else { number(0) }).unwrap_or(0);
        let holding = held.holding();
        let Some((owner, country)) = holding.slots_of_id(owner).filter(|&slot| holding.held(slot)).find_map(|slot| Some((slot, held.country(slot)?))) else {
            self.unplaced.insert(division);
            self.index(division, None);
            self.clear_children(division);
            return self.shown.remove((division, 0));
        };
        self.unplaced.remove(&division);
        let template = u64::try_from(number(2)).unwrap_or(0);
        self.index(division, Some(template));
        let (templates, icons, status, kills, land_inputs, lexical) =
            (at.input(TEMPLATES), at.input(ICONS), at.input(STATUS), at.input(KILLS), at.input(LAND_INPUTS), at.input(LEXICAL));
        let template_name = match templates.find(u128::from(template)) {
            Some(slot) => template::name(&self.names, template::tag(held, owner), templates.text(self.template[0], slot), templates.text(self.template[1], slot)),
            None if templates.complete() => TextValue::NotRecorded(reason(NO_TEMPLATE)),
            None => TextValue::NotRecorded(reason(&format!("The division's template is not known at this hour: {}", templates.refusal(TableId::DivisionTemplates)))),
        };
        let status_slot = status.find(u128::from(division)).filter(|&slot| status.witnessed(slot));
        let name = match status_slot {
            Some(slot) => {
                let resolved = division_name::resolve_army_name(
                    division,
                    status.opaque::<Option<Vec<u8>>>(self.status[1], slot),
                    status.opaque::<Option<NameOperands>>(self.status[2], slot),
                    &self.definitions,
                );
                division_name::text_or_partial(resolved, || template_name.text().map(|t| t.as_str().to_owned()))
            }
            None => {
                let why = if status.complete() {
                    "The division's status was not read at this hour".to_owned()
                } else {
                    format!("The division's status is not known at this hour: {}", status.refusal(TableId::DivisionStatus))
                };
                division_name::text_or_partial(Err(why), || template_name.text().map(|t| t.as_str().to_owned()))
            }
        };
        let art = icons.find(u128::from(template)).and_then(|slot| {
            template::counter(icons.number(self.icon[0], slot).unwrap_or(0), icons.text(self.icon[1], slot).unwrap_or_default(), icons.number(self.icon[2], slot).unwrap_or(-1))
        });
        let casualties = match status_slot {
            Some(slot) => status.number(self.status[0], slot).map_or_else(|| Value::NotRecorded(reason(CASUALTIES_MISSING)), |n| Value::known(Fixed::integer(i128::from(n)))),
            None if status.complete() => Value::NotRecorded(reason(CASUALTIES_MISSING)),
            None => Value::NotRecorded(reason(&format!("The division's casualties are not known at this hour: {}", status.refusal(TableId::DivisionStatus)))),
        };
        let experience_raw = match status_slot {
            Some(slot) => status.number(self.status[3], slot).ok_or_else(|| EXPERIENCE_MISSING.to_owned()),
            None if status.complete() => Err(EXPERIENCE_MISSING.to_owned()),
            None => Err(format!("The division's experience is not known at this hour: {}", status.refusal(TableId::DivisionStatus))),
        };
        let manpower_read = match land_inputs.find(u128::from(division)).filter(|&slot| land_inputs.witnessed(slot)) {
            Some(slot) => match land_inputs.opaque::<Vec<DivisionManpowerContributor>>(self.manpower, slot) {
                Some(Ok(parts)) => Ok(manpower_sum(parts.into_iter().map(|part| part.amount))),
                Some(Err(why)) => Err(format!("Division manpower is unreadable: {why}")),
                None => Err(MANPOWER_MISSING.to_owned()),
            },
            None if land_inputs.complete() => Err(MANPOWER_MISSING.to_owned()),
            None => Err(format!("The division's manpower is not known at this hour: {}", land_inputs.refusal(TableId::DivisionLandInputs))),
        };
        let (experience, _, level_name) = division_name::resolve_experience(experience_raw, manpower_read, &self.definitions, &self.names);
        let enemy = if kills.complete() {
            killed(kills.find(u128::from(division)).map(|slot| (kills.number(self.kills[0], slot), kills.number(self.kills[1], slot))))
        } else {
            Value::NotRecorded(reason(&format!("Enemy killed is not known at this hour: {}", kills.refusal(TableId::DivisionKills))))
        };
        let [_, _, flag, tag] = country.cells.clone();
        let parent_key = division.to_string();
        let cells = vec![
            Cell::Empty,
            Cell::Text(name),
            Cell::Text(template_name),
            art.map_or(Cell::Empty, Cell::Art),
            tag,
            flag,
            Cell::Value(Value::known(Fixed::integer(i128::from(medals)))),
            Cell::Value(experience),
            Cell::Text(level_name),
            Cell::Value(enemy),
            Cell::Value(casualties),
        ];
        self.shown.set((division, 0), RowKey::new(parent_key.clone()), cells);

        let mut grouped: BTreeMap<(Option<i32>, i32), (usize, u32)> = BTreeMap::new();
        let mut ordered: Vec<(Option<i32>, i32)> = Vec::new();
        if let Some(entries) = self.awards.get(&division) {
            for &(token, def) in entries.values() {
                let Some(token) = token else { continue };
                let key = (def, token);
                match grouped.get_mut(&key) {
                    Some((_, count)) => *count = count.saturating_add(1),
                    None => {
                        let at = ordered.len();
                        ordered.push(key);
                        grouped.insert(key, (at, 1));
                    }
                }
            }
        }
        let mut emitted = 0u32;
        for (def, token) in ordered {
            let count = grouped[&(def, token)].1;
            let token_u32 = token as u32;
            let spelling = template::literal(&lexical, self.literal, token_u32);
            let (medal_name, medal_art) = match spelling {
                Ok(key) => {
                    let named = self.names.text(&key);
                    let short = named.text().map_or(key.as_str(), |t| t.as_str());
                    let art = division_name::resolve_medal_art(&self.definitions, def, &key, short).ok();
                    (named, art)
                }
                Err(why) => (TextValue::NotRecorded(reason(&why)), None),
            };
            emitted = emitted.saturating_add(1);
            let child_cells = vec![
                Cell::Text(template::known(&parent_key)),
                Cell::Text(medal_name),
                Cell::Empty,
                medal_art.map_or(Cell::Empty, Cell::Art),
                Cell::Empty,
                Cell::Empty,
                Cell::Value(Value::known(Fixed::integer(i128::from(count)))),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
            ];
            self.shown.set((division, emitted), RowKey::new(format!("{parent_key}/m/{emitted}")), child_cells);
        }
        let prev_children = self.child_counts.insert(division, emitted).unwrap_or(0);
        for stale in (emitted + 1)..=prev_children {
            self.shown.remove((division, stale));
        }
        if emitted == 0 {
            self.child_counts.remove(&division);
        }
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.child_counts.clear();
        self.unplaced.clear();
        self.templates.clear();
        self.by_template.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for Decorated {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, divisions, history) = (at.input(0), at.input(DIVISIONS), at.input(HISTORY));
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        if history.whole {
            let mut read_medals: BTreeMap<u64, Medals> = BTreeMap::new();
            let mut read_awards: HashMap<u64, BTreeMap<u32, AwardEntry>> = HashMap::new();
            for (slot, key) in history.rows() {
                match history_list(key) {
                    HISTORY_SUMMARY => {
                        if let Some(m) = self.read(&history, slot) {
                            read_medals.insert(history_division(key), m);
                        }
                    }
                    HISTORY_AWARDS => {
                        if let Some(a) = self.read_award(&history, slot) {
                            read_awards.entry(history_division(key)).or_default().insert(history_ordinal(key), a);
                        }
                    }
                    _ => {}
                }
            }
            self.medals = read_medals.into_iter().collect();
            self.awards = read_awards;
        } else {
            for &(_, key) in history.deleted() {
                let div = history_division(key);
                match history_list(key) {
                    HISTORY_SUMMARY if self.set(div, None) => {
                        dirty.insert(div);
                    }
                    HISTORY_AWARDS if self.set_award(div, history_ordinal(key), None) => {
                        dirty.insert(div);
                    }
                    _ => {}
                }
            }
            for (slot, key) in history.touched() {
                let div = history_division(key);
                match history_list(key) {
                    HISTORY_SUMMARY if self.set(div, self.read(&history, slot)) => {
                        dirty.insert(div);
                    }
                    HISTORY_AWARDS if self.set_award(div, history_ordinal(key), self.read_award(&history, slot)) => {
                        dirty.insert(div);
                    }
                    _ => {}
                }
            }
        }
        let tracked = |key: u128, medals: &HashMap<u64, Medals>| medals.contains_key(&(key as u64));
        for input in [DIVISIONS, STATUS, KILLS, LAND_INPUTS] {
            let table = at.input(input);
            dirty.extend(
                table
                    .touched()
                    .into_iter()
                    .chain(table.deleted().iter().copied())
                    .map(|(_, key)| key)
                    .filter(|&key| tracked(key, &self.medals))
                    .map(|key| key as u64),
            );
        }
        for input in [TEMPLATES, ICONS] {
            let table = at.input(input);
            for (_, key) in table.touched().into_iter().chain(table.deleted().iter().copied()) {
                dirty.extend(self.by_template.get(&(key as u64)).into_iter().flatten().copied());
            }
        }
        let why = holding.refused().map(str::to_owned).or_else(|| {
            [(divisions, TableId::Divisions), (history, TableId::DivisionHistory)]
                .into_iter()
                .find(|(table, _)| !table.complete())
                .map(|(table, id)| format!("Decorated divisions are not known at this hour: {}", table.refusal(id)))
        });
        if let Some(why) = why {
            if !self.refused || divisions.moved || history.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let lexical = at.input(LEXICAL);
        let moved = (DIVISIONS..=LEXICAL).any(|input| {
            let table = at.input(input);
            table.whole || table.moved
        });
        let all = self.refused || moved || !lexical.quiet() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(self.medals.keys().copied());
            dirty.extend(self.shown.ids().map(|(div, _)| div));
            dirty.extend(self.unplaced.iter().copied());
        }
        for division in dirty {
            self.row(division, held, at);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.medals.clear();
        self.awards.clear();
        self.seen = u64::MAX;
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
