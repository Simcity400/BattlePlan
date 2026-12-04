use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use game_model::calendar::month_index;
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

use crate::losses_months::{AIR_COL, GROUND_COL, NAVY_COL};

pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "The holder's slot (the slot of world.countries' TAG#slot rows)").label("Slot");
pub const MONTH: ColumnSpec = ColumnSpec::new("month", CellKind::Value, "The calendar month of the combat log rows, counted as year × 12 + month − 1 on the game's calendar").label("Month");
pub const PART: ColumnSpec = ColumnSpec::new("part", CellKind::Text, "The stack part: ground, air or navy by source; g<handle> for an army group, independent or unresolved by army group").label("Part");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The part's name: the source, or the army group's name through the recording's localisation").label("Name");
pub const AMOUNT: ColumnSpec = ColumnSpec::new(
    "amount",
    CellKind::Value,
    "Manpower the part lost in the month across the country's surviving armies, as the game's combat log holds it at the hour (32-bit wrapping sum as the game computes it)",
)
.label("Manpower lost")
.unit("men");

pub const COLUMNS: [ColumnSpec; 5] = [SLOT, MONTH, PART, NAME, AMOUNT];

pub const STACK: ParamSpec = ParamSpec {
    name: "stack",
    choices: &["source", "army-group"],
    default: "source",
    meaning: "Whether a month's losses are split by source (ground, air, navy) or by the army group each army belongs to at the hour",
};

pub static LOSSES_MONTH_TOTALS: Descriptor = Descriptor {
    name: "land.losses-month-totals",
    version: 1,
    title: "Army manpower losses of each month the combat log holds",
    shape: Shape::Table,
    key: "s<slot>/m<month>/<part>: one row per holder slot, calendar month its armies' combat logs hold at the hour, and stack part",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[STACK],
    missing: "The hour is refused while TagHolders, CountryLinks, OrdersGroups, CombatLogGroups or CombatLogManpower is not complete; a loss count not recorded makes its part's month not recorded with its reason; a combat log row with no recorded date makes every month of its country not recorded, and its current month is listed so; armies absent from OrdersGroups, army groups, and countries with no recorded link are left out as the game's combat log leaves them out; months the game no longer keeps are not listed",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES_MONTH_TOTALS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
        Input { table: TableId::OrdersGroups, columns: &["is_army_group", "parent", "name"], keyed: false },
        Input { table: TableId::CombatLogGroups, columns: &[], keyed: false },
        Input { table: TableId::CombatLogManpower, columns: &["date", "losses_0", "losses_1", "losses_2"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| fold::lent(MonthTotals::new(facts, instance.params.get(STACK.name) == Some("army-group")), facts, DATASET.inputs),
};

const DATE_NOT_RECORDED: &str = "A combat log manpower row had no recorded date at this hour";
const SOURCE_NOT_RECORDED: [&str; 3] = [
    "Ground manpower losses were not recorded at this hour",
    "Air manpower losses were not recorded at this hour",
    "Navy manpower losses were not recorded at this hour",
];
const GROUP_NOT_READ: &str = "The army's army group was not read at this hour";
const GROUP_UNNAMED: &str = "The army group's name was not read at this hour";
const INDEPENDENT_LABEL: &str = "Independent armies";
pub const INDEPENDENT: u64 = 0;
pub const UNRESOLVED: u64 = u64::MAX;

#[derive(Clone, Debug)]
struct Order {
    group: bool,
    parent: u64,
    name: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ManpowerRow {
    date: Option<i32>,
    losses: [Option<i32>; 3],
}

type Id = (u32, i32, u64);

pub struct MonthTotals {
    names: Arc<Names>,
    by_group: bool,
    shown: Shown<Id>,
    links: HashMap<u32, u32>,
    orders: HashMap<u64, Order>,
    groups: BTreeSet<(u32, u64)>,
    manpower: BTreeMap<(u32, u32, u32), ManpowerRow>,
    stale: bool,
    refused: bool,
    link_col: usize,
    order_cols: [usize; 3],
    mp_cols: [usize; 4],
}

fn whole_value(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn text_cell(text: &str) -> Cell {
    match Text::new(text) {
        Ok(text) => Cell::Text(TextValue::Known(text)),
        Err(_) => Cell::Empty,
    }
}

fn clean_text(bytes: &[u8]) -> Option<String> {
    let raw = std::str::from_utf8(bytes.split(|&b| b == 0).next().unwrap_or_default()).ok()?;
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

impl MonthTotals {
    pub fn new(facts: &Facts, by_group: bool) -> Self {
        Self {
            names: Arc::clone(&facts.names),
            by_group,
            shown: Shown::new(COLUMNS.iter().map(|c| Column::new(c.key, c.label)).collect()),
            links: HashMap::new(),
            orders: HashMap::new(),
            groups: BTreeSet::new(),
            manpower: BTreeMap::new(),
            stale: true,
            refused: false,
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            order_cols: ["is_army_group", "parent", "name"].map(|c| fold::column(TableId::OrdersGroups, c)),
            mp_cols: ["date", "losses_0", "losses_1", "losses_2"].map(|c| fold::column(TableId::CombatLogManpower, c)),
        }
    }

    fn refuse(&mut self, why: &str) {
        self.links.clear();
        self.orders.clear();
        self.groups.clear();
        self.manpower.clear();
        self.stale = true;
        self.refused = true;
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn order(&self, rows: &In<'_>, row: u32) -> Option<Order> {
        let [group, parent, name] = self.order_cols;
        Some(Order {
            group: rows.number(group, row)? != 0,
            parent: rows.number(parent, row).and_then(|v| u64::try_from(v).ok()).unwrap_or(0),
            name: rows.opaque::<Option<Vec<u8>>>(name, row).and_then(Result::ok).flatten().as_deref().and_then(clean_text).map(|raw| match self.names.get(&raw) {
                Ok(Some(localised)) => Arc::from(clean_text(localised.as_bytes()).unwrap_or(raw)),
                _ => Arc::from(raw),
            }),
        })
    }

    fn manpower_row(&self, rows: &In<'_>, row: u32) -> ManpowerRow {
        let number = |col: usize| rows.number(col, row).and_then(|v| i32::try_from(v).ok());
        ManpowerRow { date: number(self.mp_cols[0]), losses: [number(self.mp_cols[1]), number(self.mp_cols[2]), number(self.mp_cols[3])] }
    }

    fn part_of(&self, handle: u64) -> u64 {
        match self.orders.get(&handle).map(|order| order.parent) {
            Some(0) => INDEPENDENT,
            Some(parent) if self.orders.contains_key(&parent) => parent,
            _ => UNRESOLVED,
        }
    }

    fn part_text(&self, part: u64) -> String {
        match (self.by_group, part) {
            (false, 0) => "ground".to_owned(),
            (false, 1) => "air".to_owned(),
            (false, _) => "navy".to_owned(),
            (true, INDEPENDENT) => "independent".to_owned(),
            (true, UNRESOLVED) => "unresolved".to_owned(),
            (true, handle) => format!("g{handle}"),
        }
    }

    fn part_name(&self, part: u64) -> Cell {
        match (self.by_group, part) {
            (false, part) => text_cell([GROUND_COL.label, AIR_COL.label, NAVY_COL.label][usize::try_from(part).unwrap_or(2).min(2)]),
            (true, INDEPENDENT) => text_cell(INDEPENDENT_LABEL),
            (true, UNRESOLVED) => Cell::Text(TextValue::NotRecorded(reason(GROUP_NOT_READ))),
            (true, handle) => match self.orders.get(&handle).and_then(|order| order.name.as_deref()) {
                Some(name) => text_cell(name),
                None => Cell::Text(TextValue::NotRecorded(reason(GROUP_UNNAMED))),
            },
        }
    }

    fn rebuild(&mut self, held: &dataset::fold::Holding, hour: i32) {
        let mut active: HashMap<(u32, u32), (u32, u64)> = HashMap::new();
        for &(country, handle) in &self.groups {
            if self.orders.get(&handle).is_none_or(|order| order.group) {
                continue;
            }
            if let Some(&slot) = self.links.get(&country).filter(|&&slot| held.held(slot)) {
                active.insert((country, (handle >> 32) as u32), (slot, handle));
            }
        }
        let mut sums: BTreeMap<Id, Result<i32, &'static str>> = BTreeMap::new();
        let mut undated: BTreeSet<u32> = BTreeSet::new();
        let current = month_index(hour);
        for (&(country, group, _), row) in &self.manpower {
            let Some(&(slot, handle)) = active.get(&(country, group)) else { continue };
            let month = match row.date {
                Some(date) => month_index(date),
                None => {
                    undated.insert(slot);
                    current
                }
            };
            let parts: Vec<(u64, Result<i32, &'static str>)> = if self.by_group {
                let total = row.losses.iter().zip(SOURCE_NOT_RECORDED).try_fold(0i32, |sum, (value, why)| value.map(|v| sum.wrapping_add(v)).ok_or(why));
                vec![(self.part_of(handle), total)]
            } else {
                row.losses.iter().zip(SOURCE_NOT_RECORDED).enumerate().map(|(part, (value, why))| (part as u64, value.ok_or(why))).collect()
            };
            for (part, value) in parts {
                let acc = sums.entry((slot, month, part)).or_insert(Ok(0));
                *acc = match (*acc, value) {
                    (Ok(sum), Ok(v)) => Ok(sum.wrapping_add(v)),
                    (Err(why), _) | (Ok(_), Err(why)) => Err(why),
                };
            }
        }
        for (&(slot, _, _), value) in sums.iter_mut() {
            if undated.contains(&slot) {
                *value = Err(DATE_NOT_RECORDED);
            }
        }
        let gone: Vec<Id> = self.shown.ids().filter(|id| !sums.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for ((slot, month, part), value) in sums {
            let part_text = self.part_text(part);
            let amount = match value {
                Ok(v) => whole_value(i64::from(v)),
                Err(why) => Value::NotRecorded(reason(why)),
            };
            let cells = vec![
                Cell::Value(whole_value(i64::from(slot))),
                Cell::Value(whole_value(i64::from(month))),
                text_cell(&part_text),
                self.part_name(part),
                Cell::Value(amount),
            ];
            self.shown.set((slot, month, part), RowKey::new(format!("s{slot}/m{month}/{part_text}")), cells);
        }
    }
}

impl Fold for MonthTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (links, orders, groups, manpower) = (at.input(2), at.input(3), at.input(4), at.input(5));
        for (input, table) in [(&links, TableId::CountryLinks), (&orders, TableId::OrdersGroups), (&groups, TableId::CombatLogGroups), (&manpower, TableId::CombatLogManpower)] {
            if !input.complete() {
                if !self.refused || input.moved {
                    self.refuse(&input.refusal(table));
                }
                return;
            }
        }
        let mut dirty = self.stale || held.whole() || !held.changed().is_empty();

        if links.whole || self.stale {
            self.links = links.rows().into_iter().filter_map(|(row, key)| Some((key as u32, u32::try_from(links.number(self.link_col, row)?).ok()?))).collect();
            dirty = true;
        } else {
            for &(_, key) in links.deleted() {
                self.links.remove(&(key as u32));
                dirty = true;
            }
            for (row, key) in links.touched() {
                match links.number(self.link_col, row).and_then(|v| u32::try_from(v).ok()) {
                    Some(slot) => self.links.insert(key as u32, slot),
                    None => self.links.remove(&(key as u32)),
                };
                dirty = true;
            }
        }

        if orders.whole || self.stale {
            self.orders = orders.rows().into_iter().filter_map(|(row, key)| Some((key as u64, self.order(&orders, row)?))).collect();
            dirty = true;
        } else {
            for &(_, key) in orders.deleted() {
                self.orders.remove(&(key as u64));
                dirty = true;
            }
            for (row, key) in orders.touched() {
                match self.order(&orders, row) {
                    Some(order) => self.orders.insert(key as u64, order),
                    None => self.orders.remove(&(key as u64)),
                };
                dirty = true;
            }
        }

        let group_key = |key: u128| ((key >> 64) as u32, key as u64);
        if groups.whole || self.stale {
            self.groups = groups.rows().into_iter().map(|(_, key)| group_key(key)).collect();
            dirty = true;
        } else {
            for &(_, key) in groups.deleted() {
                self.groups.remove(&group_key(key));
                dirty = true;
            }
            for (_, key) in groups.touched() {
                self.groups.insert(group_key(key));
                dirty = true;
            }
        }

        let mp_key = |key: u128| ((key >> 64) as u32, (key >> 32) as u32, key as u32);
        if manpower.whole || self.stale {
            self.manpower = manpower.rows().into_iter().map(|(row, key)| (mp_key(key), self.manpower_row(&manpower, row))).collect();
            dirty = true;
        } else {
            for &(_, key) in manpower.deleted() {
                self.manpower.remove(&mp_key(key));
                dirty = true;
            }
            for (row, key) in manpower.touched() {
                let read = self.manpower_row(&manpower, row);
                self.manpower.insert(mp_key(key), read);
                dirty = true;
            }
        }
        self.stale = false;

        if let Some(why) = held.holding().refused() {
            let why = why.to_owned();
            self.refuse(&why);
            return;
        }
        if self.refused {
            self.refused = false;
            self.shown.refuse(None);
            dirty = true;
        }
        let undated_now = self.manpower.values().any(|row| row.date.is_none());
        if dirty || undated_now {
            self.rebuild(held.holding(), at.hour);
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
