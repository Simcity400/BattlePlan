use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use game_model::calendar::month_index;
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

use crate::losses_months::{AIR_COL, GROUND_COL, NAVY_COL};

pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "The holder's slot (the slot of world.countries' TAG#slot rows)").label("Slot");
pub const MONTH: ColumnSpec = ColumnSpec::new("month", CellKind::Value, "The calendar month of the combat log rows, counted as year × 12 + month − 1 on the game's calendar").label("Month");
pub const PART: ColumnSpec = ColumnSpec::new(
    "part",
    CellKind::Text,
    "The stack part: ground, air or navy by source; t:<equipment type> or unclassified by equipment type; g<handle>, independent or unresolved by army group; empty on a row that only says whether the whole month is recorded",
)
.label("Part");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The part's name: the source, the equipment type or the army group through the recording's localisation, or the key when it has no entry").label("Name");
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

pub const ARMY_INPUTS: [Input; 3] = [
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::OrdersGroups, columns: &["is_army_group", "parent", "name"], keyed: false },
    Input { table: TableId::CombatLogGroups, columns: &[], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES_MONTH_TOTALS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        ARMY_INPUTS[0],
        ARMY_INPUTS[1],
        ARMY_INPUTS[2],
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
pub const WHOLE_MONTH: u64 = u64::MAX - 1;

pub type Id = (u32, i32, u64);

pub fn whole_value(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

pub fn text_cell(text: &str) -> Cell {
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

pub struct Mirror<K, V> {
    pub rows: BTreeMap<K, V>,
}

impl<K: Ord + Copy, V> Default for Mirror<K, V> {
    fn default() -> Self {
        Self { rows: BTreeMap::new() }
    }
}

impl<K: Ord + Copy, V> Mirror<K, V> {
    pub fn update(&mut self, input: &In<'_>, stale: bool, key: impl Fn(u128) -> K, read: impl Fn(&In<'_>, u32) -> Option<V>) -> bool {
        if input.whole || stale {
            self.rows = input.rows().into_iter().filter_map(|(row, k)| Some((key(k), read(input, row)?))).collect();
            return true;
        }
        let mut dirty = false;
        for &(_, k) in input.deleted() {
            self.rows.remove(&key(k));
            dirty = true;
        }
        for (row, k) in input.touched() {
            match read(input, row) {
                Some(value) => self.rows.insert(key(k), value),
                None => self.rows.remove(&key(k)),
            };
            dirty = true;
        }
        dirty
    }
}

#[derive(Clone, Debug)]
pub struct Order {
    group: bool,
    parent: u64,
    name: Option<Arc<str>>,
}

pub struct Armies {
    names: Arc<Names>,
    links: Mirror<u32, u32>,
    orders: Mirror<u64, Order>,
    groups: Mirror<(u32, u64), ()>,
    link_col: usize,
    order_cols: [usize; 3],
}

impl Armies {
    pub fn new(names: Arc<Names>) -> Self {
        Self {
            names,
            links: Mirror::default(),
            orders: Mirror::default(),
            groups: Mirror::default(),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            order_cols: ["is_army_group", "parent", "name"].map(|c| fold::column(TableId::OrdersGroups, c)),
        }
    }

    pub fn clear(&mut self) {
        self.links.rows.clear();
        self.orders.rows.clear();
        self.groups.rows.clear();
    }

    pub fn update(&mut self, links: &In<'_>, orders: &In<'_>, groups: &In<'_>, stale: bool) -> bool {
        let link_col = self.link_col;
        let [group_col, parent_col, name_col] = self.order_cols;
        let names = &self.names;
        let a = self.links.update(links, stale, |k| k as u32, |rows, row| u32::try_from(rows.number(link_col, row)?).ok());
        let b = self.orders.update(orders, stale, |k| k as u64, |rows, row| {
            Some(Order {
                group: rows.number(group_col, row)? != 0,
                parent: rows.number(parent_col, row).and_then(|v| u64::try_from(v).ok()).unwrap_or(0),
                name: rows.opaque::<Option<Vec<u8>>>(name_col, row).and_then(Result::ok).flatten().as_deref().and_then(clean_text).map(|raw| match names.get(&raw) {
                    Ok(Some(localised)) => Arc::from(clean_text(localised.as_bytes()).unwrap_or(raw)),
                    _ => Arc::from(raw),
                }),
            })
        });
        let c = self.groups.update(groups, stale, |k| ((k >> 64) as u32, k as u64), |_, _| Some(()));
        a || b || c
    }

    pub fn active(&self, held: &Holding) -> HashMap<(u32, u32), (u32, u64)> {
        let mut active = HashMap::new();
        for &(country, handle) in self.groups.rows.keys() {
            if self.orders.rows.get(&handle).is_none_or(|order| order.group) {
                continue;
            }
            if let Some(&slot) = self.links.rows.get(&country).filter(|&&slot| held.held(slot)) {
                active.insert((country, (handle >> 32) as u32), (slot, handle));
            }
        }
        active
    }

    pub fn group_of(&self, handle: u64) -> u64 {
        match self.orders.rows.get(&handle).map(|order| order.parent) {
            Some(0) => INDEPENDENT,
            Some(parent) if self.orders.rows.contains_key(&parent) => parent,
            _ => UNRESOLVED,
        }
    }

    pub fn group_text(part: u64) -> String {
        match part {
            INDEPENDENT => "independent".to_owned(),
            UNRESOLVED => "unresolved".to_owned(),
            handle => format!("g{handle}"),
        }
    }

    pub fn group_name(&self, part: u64) -> Cell {
        match part {
            INDEPENDENT => text_cell(INDEPENDENT_LABEL),
            UNRESOLVED => Cell::Text(TextValue::NotRecorded(reason(GROUP_NOT_READ))),
            handle => match self.orders.rows.get(&handle).and_then(|order| order.name.as_deref()) {
                Some(name) => text_cell(name),
                None => Cell::Text(TextValue::NotRecorded(reason(GROUP_UNNAMED))),
            },
        }
    }
}

pub fn publish(shown: &mut Shown<Id>, rows: BTreeMap<Id, (String, Cell, Value)>) {
    let gone: Vec<Id> = shown.ids().filter(|id| !rows.contains_key(id)).collect();
    for id in gone {
        shown.remove(id);
    }
    for ((slot, month, part), (part_text, name, amount)) in rows {
        let cells = vec![Cell::Value(whole_value(i64::from(slot))), Cell::Value(whole_value(i64::from(month))), text_cell(&part_text), name, Cell::Value(amount)];
        shown.set((slot, month, part), RowKey::new(format!("s{slot}/m{month}/{part_text}")), cells);
    }
}

pub fn refuse(shown: &mut Shown<Id>, why: &str) {
    shown.clear();
    shown.populate(Population::default());
    shown.refuse(Some(Arc::from(why)));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ManpowerRow {
    date: Option<i32>,
    losses: [Option<i32>; 3],
}

pub struct MonthTotals {
    by_group: bool,
    shown: Shown<Id>,
    armies: Armies,
    manpower: Mirror<(u32, u32, u32), ManpowerRow>,
    stale: bool,
    refused: bool,
    mp_cols: [usize; 4],
}

impl MonthTotals {
    pub fn new(facts: &Facts, by_group: bool) -> Self {
        Self {
            by_group,
            shown: Shown::new(COLUMNS.iter().map(|c| Column::new(c.key, c.label)).collect()),
            armies: Armies::new(Arc::clone(&facts.names)),
            manpower: Mirror::default(),
            stale: true,
            refused: false,
            mp_cols: ["date", "losses_0", "losses_1", "losses_2"].map(|c| fold::column(TableId::CombatLogManpower, c)),
        }
    }

    fn refuse(&mut self, why: &str) {
        self.armies.clear();
        self.manpower.rows.clear();
        self.stale = true;
        self.refused = true;
        refuse(&mut self.shown, why);
    }

    fn part_text(&self, part: u64) -> String {
        match (self.by_group, part) {
            (false, 0) => "ground".to_owned(),
            (false, 1) => "air".to_owned(),
            (false, _) => "navy".to_owned(),
            (true, part) => Armies::group_text(part),
        }
    }

    fn part_name(&self, part: u64) -> Cell {
        match (self.by_group, part) {
            (false, part) => text_cell([GROUND_COL.label, AIR_COL.label, NAVY_COL.label][usize::try_from(part).unwrap_or(2).min(2)]),
            (true, part) => self.armies.group_name(part),
        }
    }

    fn rebuild(&mut self, held: &Holding, hour: i32) {
        let active = self.armies.active(held);
        let mut sums: BTreeMap<Id, Result<i32, &'static str>> = BTreeMap::new();
        let mut undated: BTreeSet<u32> = BTreeSet::new();
        let current = month_index(hour);
        for (&(country, group, _), row) in &self.manpower.rows {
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
                vec![(self.armies.group_of(handle), total)]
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
        let rows = sums
            .into_iter()
            .map(|(id, value)| {
                let amount = match value {
                    _ if undated.contains(&id.0) => Value::NotRecorded(reason(DATE_NOT_RECORDED)),
                    Ok(v) => whole_value(i64::from(v)),
                    Err(why) => Value::NotRecorded(reason(why)),
                };
                (id, (self.part_text(id.2), self.part_name(id.2), amount))
            })
            .collect();
        publish(&mut self.shown, rows);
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
        let stale = self.stale;
        let mut dirty = stale || held.whole() || !held.changed().is_empty();
        dirty |= self.armies.update(&links, &orders, &groups, stale);
        let cols = self.mp_cols;
        dirty |= self.manpower.update(
            &manpower,
            stale,
            |k| ((k >> 64) as u32, (k >> 32) as u32, k as u32),
            |rows, row| {
                let number = |col: usize| rows.number(col, row).and_then(|v| i32::try_from(v).ok());
                Some(ManpowerRow { date: number(cols[0]), losses: [number(cols[1]), number(cols[2]), number(cols[3])] })
            },
        );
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
        if dirty || self.manpower.rows.values().any(|row| row.date.is_none()) {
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
