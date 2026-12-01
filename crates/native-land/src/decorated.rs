use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{DivisionHistoryRow, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Art, Fixed, Format, TextValue, Value};

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The name of the division's template, from the recording; its localisation key with the reason when the recording holds no name").label("Division");
pub const COUNTER: ColumnSpec = ColumnSpec::new("counter", CellKind::Art, "The division's counter: its template's custom icon, or else its priority unit's icon, drawn from the installed game; empty when the recording names neither");
pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country that owns the division (its expeditionary owner when lent), as world.countries shows it").label("Country");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "The flag of the country that owns the division").label("Flag");
pub const MEDALS: ColumnSpec = ColumnSpec::new("medals", CellKind::Value, "The medals the division holds, the recorded total of its history").label("Medals").unit("medals");
pub const KILLED: ColumnSpec = ColumnSpec::new("enemy-killed", CellKind::Value, "Enemy men the division killed in the battles the recording holds, rounded to whole men").label("Enemy killed").unit("men");
pub const CASUALTIES: ColumnSpec = ColumnSpec::new("casualties", CellKind::Value, "The game's count of the men the division has lost, as its panel shows Casualties taken").label("Casualties taken").unit("men");

pub const COLUMNS: [ColumnSpec; 7] = [NAME, COUNTER, COUNTRY, FLAG, MEDALS, KILLED, CASUALTIES];

pub static DECORATED: Descriptor = Descriptor {
    name: "land.decorated-divisions",
    version: 1,
    title: "Decorated divisions",
    shape: Shape::Table,
    key: "The division's recorded id; one row for every division shown on the map whose recorded history holds at least one medal and whose country a slot holds",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A figure the recording does not hold is not recorded with its reason, never zero; a division whose history the game refused to give, or whose country no slot holds, is counted as not placed; the hour is refused, naming why, while Divisions or DivisionHistory is not complete or who holds each tag is not known",
};

const DIVISION_FIELDS: [&str; 4] = ["roster_owner", "expeditionary_owner", "template", "reveal_skip"];
const HISTORY_FIELDS: [&str; 3] = ["available", "reason", "amount"];
const KILL_FIELDS: [&str; 2] = ["killed_raw", "incomplete_from"];
const ICON_FIELDS: [&str; 3] = ["priority_unit", "priority_unit_name", "custom_icon"];

pub static DATASET: Dataset = Dataset {
    descriptor: &DECORATED,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::Divisions, columns: &DIVISION_FIELDS, keyed: true },
        Input { table: TableId::DivisionHistory, columns: &HISTORY_FIELDS, keyed: false },
        Input { table: TableId::DivisionStatus, columns: &["career_counter"], keyed: true },
        Input { table: TableId::DivisionKills, columns: &KILL_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplates, columns: &["name", "name_key"], keyed: true },
        Input { table: TableId::DivisionTemplateIcons, columns: &ICON_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Decorated::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some divisions are not ranked: the game refused their history, or no slot holds their country, at this hour";
pub const KILLS_UNKNOWN: &str = "A battle exit's losses or pending damage was not recorded, so this division's kills are not known from then on";
const CASUALTIES_MISSING: &str = "The division's casualties taken were not recorded at this hour";
const NO_TEMPLATE: &str = "The division's template is not recorded at this hour";
const UNNAMED: &str = "The recording holds no name for this division's template";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Medals {
    Held(i64),
    Refused(Arc<str>),
}

pub fn summary(division_and_list: u128) -> Option<u64> {
    let list = ((division_and_list >> 32) & 3) as u8;
    (list == DivisionHistoryRow::SUMMARY).then_some((division_and_list >> 34) as u64)
}

pub fn men(raw: i64) -> i64 {
    raw.saturating_add(50_000) / 100_000
}

pub fn killed(row: Option<(Option<i64>, Option<i64>)>) -> Value {
    match row {
        None => Value::known(Fixed::integer(0)),
        Some((_, Some(_))) => Value::NotRecorded(reason(KILLS_UNKNOWN)),
        Some((raw, None)) => Value::known(Fixed::integer(i128::from(men(raw.unwrap_or(0))))),
    }
}

pub fn counter(priority_unit: i64, unit: &[u8], custom: i64) -> Option<Art> {
    if priority_unit == 0 {
        return None;
    }
    let unit = std::str::from_utf8(unit).ok().filter(|u| !u.is_empty());
    if custom >= 0 {
        return Some(dataset::art::sprite(&format!("GFX_div_templ_{custom}_large"), unit.unwrap_or("custom")));
    }
    unit.map(|unit| dataset::art::unit(unit, unit))
}

pub fn template_name(names: &Names, name: Option<&[u8]>, key: Option<&[u8]>) -> TextValue {
    let text = |bytes: &[u8]| std::str::from_utf8(bytes).ok().filter(|t| !t.is_empty()).map(str::to_owned);
    match (name.and_then(text), key.and_then(text)) {
        (Some(name), _) => TextValue::from_option(Some(&name), reason(UNNAMED)),
        (None, Some(key)) => names.text(&key),
        (None, None) => TextValue::NotRecorded(reason(UNNAMED)),
    }
}

pub struct Decorated {
    names: Arc<Names>,
    shown: Shown<u64>,
    medals: HashMap<u64, Medals>,
    templates: HashMap<u64, u64>,
    by_template: HashMap<u64, BTreeSet<u64>>,
    unplaced: BTreeSet<u64>,
    division: [usize; 4],
    history: [usize; 3],
    casualties: usize,
    kills: [usize; 2],
    template: [usize; 2],
    icon: [usize; 3],
    refused: bool,
    seen: u64,
}

impl Decorated {
    pub fn new(names: Arc<Names>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            names,
            shown: Shown::new(columns.collect()),
            medals: HashMap::new(),
            templates: HashMap::new(),
            by_template: HashMap::new(),
            unplaced: BTreeSet::new(),
            division: DIVISION_FIELDS.map(|f| fold::column(TableId::Divisions, f)),
            history: HISTORY_FIELDS.map(|f| fold::column(TableId::DivisionHistory, f)),
            casualties: fold::column(TableId::DivisionStatus, "career_counter"),
            kills: KILL_FIELDS.map(|f| fold::column(TableId::DivisionKills, f)),
            template: ["name", "name_key"].map(|f| fold::column(TableId::DivisionTemplates, f)),
            icon: ICON_FIELDS.map(|f| fold::column(TableId::DivisionTemplateIcons, f)),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn read(&self, table: &In<'_>, slot: u32) -> Option<Medals> {
        if table.number(self.history[0], slot).unwrap_or(0) == 0 {
            let why = table.text(self.history[1], slot).map(String::from_utf8_lossy).filter(|w| !w.is_empty()).map_or_else(|| "The game gave no history for this division".to_owned(), |w| w.into_owned());
            return Some(Medals::Refused(Arc::from(why)));
        }
        let amount = table.number(self.history[2], slot).unwrap_or(0);
        (amount > 0).then_some(Medals::Held(amount))
    }

    fn set(&mut self, division: u64, medals: Option<Medals>) -> bool {
        match medals {
            Some(medals) => self.medals.insert(division, medals.clone()) != Some(medals),
            None => self.medals.remove(&division).is_some(),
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
        let divisions = at.input(2);
        let found = divisions.find(u128::from(division)).filter(|&slot| divisions.number(self.division[3], slot).unwrap_or(0) == 0);
        let medals = found.and_then(|_| self.medals.get(&division).cloned());
        let Some((slot, medals)) = found.zip(medals) else {
            self.unplaced.remove(&division);
            self.index(division, None);
            return self.shown.remove(division);
        };
        let Medals::Held(medals) = medals else {
            self.unplaced.insert(division);
            self.index(division, None);
            return self.shown.remove(division);
        };
        let number = |at: usize| divisions.number(self.division[at], slot).unwrap_or(0);
        let expeditionary = number(1);
        let owner = u32::try_from(if i32::try_from(expeditionary).unwrap_or(0) > 0 { expeditionary } else { number(0) }).unwrap_or(0);
        let holding = held.holding();
        let Some(country) = holding.slots_of_id(owner).filter(|&slot| holding.held(slot)).find_map(|slot| held.country(slot)) else {
            self.unplaced.insert(division);
            self.index(division, None);
            return self.shown.remove(division);
        };
        self.unplaced.remove(&division);
        let template = u64::try_from(number(2)).unwrap_or(0);
        self.index(division, Some(template));
        let (templates, icons, status, kills) = (at.input(6), at.input(7), at.input(4), at.input(5));
        let name = match templates.find(u128::from(template)) {
            Some(slot) => template_name(&self.names, templates.text(self.template[0], slot), templates.text(self.template[1], slot)),
            None if templates.complete() => TextValue::NotRecorded(reason(NO_TEMPLATE)),
            None => TextValue::NotRecorded(reason(&format!("The division's template is not known at this hour: {}", templates.refusal(TableId::DivisionTemplates)))),
        };
        let art = icons.find(u128::from(template)).and_then(|slot| counter(icons.number(self.icon[0], slot).unwrap_or(0), icons.text(self.icon[1], slot).unwrap_or_default(), icons.number(self.icon[2], slot).unwrap_or(-1)));
        let casualties = match status.find(u128::from(division)) {
            Some(slot) if status.witnessed(slot) => status.number(self.casualties, slot).map_or_else(|| Value::NotRecorded(reason(CASUALTIES_MISSING)), |n| Value::known(Fixed::integer(i128::from(n)))),
            _ if status.complete() => Value::NotRecorded(reason(CASUALTIES_MISSING)),
            _ => Value::NotRecorded(reason(&format!("The division's casualties are not known at this hour: {}", status.refusal(TableId::DivisionStatus)))),
        };
        let enemy = if kills.complete() {
            killed(kills.find(u128::from(division)).map(|slot| (kills.number(self.kills[0], slot), kills.number(self.kills[1], slot))))
        } else {
            Value::NotRecorded(reason(&format!("Enemy killed is not known at this hour: {}", kills.refusal(TableId::DivisionKills))))
        };
        let [_, _, flag, tag] = country.cells.clone();
        let cells = vec![Cell::Text(name), art.map_or(Cell::Empty, Cell::Art), tag, flag, Cell::Value(Value::known(Fixed::integer(i128::from(medals)))), Cell::Value(enemy), Cell::Value(casualties)];
        self.shown.set(division, RowKey::new(division.to_string()), cells);
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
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
        let (holders, divisions, history) = (at.input(0), at.input(2), at.input(3));
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        if history.whole {
            let read: BTreeMap<u64, Medals> = history.rows().into_iter().filter_map(|(slot, key)| Some((summary(key)?, self.read(&history, slot)?))).collect();
            self.medals = read.into_iter().collect();
        } else {
            for &(_, key) in history.deleted() {
                if let Some(division) = summary(key)
                    && self.set(division, None)
                {
                    dirty.insert(division);
                }
            }
            for (slot, key) in history.touched() {
                if let Some(division) = summary(key)
                    && self.set(division, self.read(&history, slot))
                {
                    dirty.insert(division);
                }
            }
        }
        let tracked = |key: u128, medals: &HashMap<u64, Medals>| medals.contains_key(&(key as u64));
        for input in [2, 4, 5] {
            let table = at.input(input);
            dirty.extend(table.touched().into_iter().chain(table.deleted().iter().copied()).map(|(_, key)| key).filter(|&key| tracked(key, &self.medals)).map(|key| key as u64));
        }
        for input in [6, 7] {
            let table = at.input(input);
            for (_, key) in table.touched().into_iter().chain(table.deleted().iter().copied()) {
                dirty.extend(self.by_template.get(&(key as u64)).into_iter().flatten().copied());
            }
        }
        let why = holding.refused().map(str::to_owned).or_else(|| {
            [(divisions, TableId::Divisions), (history, TableId::DivisionHistory)].into_iter().find(|(table, _)| !table.complete()).map(|(table, id)| format!("Decorated divisions are not known at this hour: {}", table.refusal(id)))
        });
        if let Some(why) = why {
            if !self.refused || divisions.moved || history.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let moved = (2..8).any(|input| {
            let table = at.input(input);
            table.whole || table.moved
        });
        let all = self.refused || moved || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(self.medals.keys().copied());
            dirty.extend(self.shown.ids());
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
        self.seen = u64::MAX;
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
