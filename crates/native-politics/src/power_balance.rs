use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, PowerBalanceRange};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Scope, Scripted, Shape, Shown, State};
use replay_data::rows::TableId;
use views::series::part_key;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

pub use crate::parties::{UNNAMED_PART, part_of};

pub const ABSENT: &str = "PowerBalanceMembers holds no active balance of power for this country at this hour";
const VALUE_NOT_RECORDED: &str = "Power balance value was not recorded at this hour";
const TOKEN_NOT_RECORDED: &str = "Power balance token was not recorded at this hour";
const TOKEN_INVALID_UTF8: &str = "Power balance token is not valid UTF-8";
const DEFAULT_MIN_RAW: i64 = -100_000;
const DEFAULT_MAX_RAW: i64 = 100_000;

pub const TOKEN: ColumnSpec = ColumnSpec::new("token", CellKind::Text, "The recorded power balance token").label("Token");
pub const LEFT: ColumnSpec = ColumnSpec::new("left", CellKind::Text, "The balance's left side name from the recording's content definitions and localisation").label("Left Side");
pub const RIGHT: ColumnSpec = ColumnSpec::new("right", CellKind::Text, "The balance's right side name from the recording's content definitions and localisation").label("Right Side");
pub const MIN: ColumnSpec = ColumnSpec::new("min", CellKind::Value, "The balance axis lower bound in hundred-thousandths, at most -100,000").label("Axis Min").decimals(5);
pub const MAX: ColumnSpec = ColumnSpec::new("max", CellKind::Value, "The balance axis upper bound in hundred-thousandths, at least 100,000").label("Axis Max").decimals(5);
pub const RANGES: ColumnSpec = ColumnSpec::new("ranges", CellKind::Text, "Authored range bounds and names in authored order (min..max=name per line)").label("Ranges");

pub static POWER_BALANCE: Descriptor = Descriptor {
    name: "politics.power-balance",
    version: 1,
    title: "Balance of power by country",
    shape: Shape::Table,
    key: "Table rows are keyed by #<part> (one row per active power balance token with its localised name, side names, axis bounds and authored ranges from the recording's content); the series is keyed by (slot << 32) | part where slot is the holder slot and part is the balance token's deterministic hash (0 for unnamed/invalid or unresolved records)",
    columns: &[NAME, PAINT, ART, TOKEN, LEFT, RIGHT, MIN, MAX, RANGES],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused (and the series dark) while TagHolders, PowerBalances or PowerBalanceMembers is not complete; a membership whose PowerBalances record is absent or carries an empty/invalid UTF-8 token or missing value is not recorded with its reason; countries with no balance of power are absent, never zero; unlocalised balance tokens show as partial text with the token and reason; side names, axis bounds and ranges are not recorded with why when the recording's balance definitions are absent or unavailable",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &POWER_BALANCE,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::PowerBalances, columns: &["value_raw", "balance"], keyed: false },
        Input { table: TableId::PowerBalanceMembers, columns: &["country"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| fold::lent(PowerBalance::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.scripted)), facts, DATASET.inputs),
};

pub fn axis_bounds(ranges: &[PowerBalanceRange]) -> (i64, i64) {
    let mut min = DEFAULT_MIN_RAW;
    let mut max = DEFAULT_MAX_RAW;
    for range in ranges {
        min = min.min(range.min);
        max = max.max(range.max);
    }
    (min, max)
}

pub fn format_ranges(names: &Names, ranges: &[PowerBalanceRange]) -> Option<String> {
    if ranges.is_empty() {
        return None;
    }
    let lines: Vec<String> = ranges
        .iter()
        .map(|range| {
            let label = if range.id.is_empty() {
                "Unnamed range".to_owned()
            } else {
                names
                    .text(&range.id)
                    .text()
                    .map_or_else(|| range.id.clone(), |text| text.as_str().replace('\n', " "))
            };
            format!("{}..{}={label}", range.min, range.max)
        })
        .collect();
    Some(lines.join("\n"))
}

pub fn parse_ranges(encoded: &str) -> Vec<(i64, i64, String)> {
    encoded
        .lines()
        .filter_map(|line| {
            let (bounds, name) = line.split_once('=')?;
            let (lo, hi) = bounds.split_once("..")?;
            Some((lo.parse().ok()?, hi.parse().ok()?, name.to_owned()))
        })
        .collect()
}

fn table_columns() -> Vec<Column> {
    POWER_BALANCE.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

fn decode_member_key(key: u128) -> (u32, u32) {
    ((key >> 32) as u32, key as u32)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BalanceEntry {
    value_raw: Option<i64>,
    balance: Result<String, &'static str>,
}

fn read_balance(rows: &In<'_>, value_col: usize, balance_col: usize, row: u32) -> BalanceEntry {
    let value_raw = rows.number(value_col, row);
    let balance = match rows.text(balance_col, row) {
        None | Some([]) => Err(TOKEN_NOT_RECORDED),
        Some(raw) => match std::str::from_utf8(raw) {
            Ok(text) if text.is_empty() => Err(TOKEN_NOT_RECORDED),
            Ok(text) => Ok(text.to_owned()),
            Err(_) => Err(TOKEN_INVALID_UTF8),
        },
    };
    BalanceEntry { value_raw, balance }
}

fn token_cell(token: &str) -> Cell {
    match Text::new(token) {
        Ok(text) => Cell::Text(TextValue::Known(text)),
        Err(_) => Cell::Empty,
    }
}

fn bump_ref(map: &mut HashMap<u32, BTreeMap<u32, u32>>, outer: u32, inner: u32, up: bool) {
    if up {
        *map.entry(outer).or_default().entry(inner).or_default() += 1;
    } else if let Some(entry) = map.get_mut(&outer) {
        if let Some(count) = entry.get_mut(&inner) {
            *count -= 1;
            if *count == 0 {
                entry.remove(&inner);
            }
        }
        if entry.is_empty() {
            map.remove(&outer);
        }
    }
}

pub struct PowerBalance {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    scripted: Arc<Scripted>,
    hour: i32,
    scripted_parts: BTreeSet<u32>,
    shown: Shown<u32>,
    series: SeriesOut,
    balances: HashMap<u32, BalanceEntry>,
    members: HashMap<(u32, u32), Option<u32>>,
    by_country: HashMap<u32, BTreeMap<u32, u32>>,
    by_record: HashMap<u32, BTreeMap<u32, u32>>,
    emitted_slot_parts: HashMap<u32, BTreeMap<u32, Option<String>>>,
    label_counts: BTreeMap<u32, BTreeMap<Option<String>, u32>>,
    value_col: usize,
    balance_col: usize,
    country_col: usize,
    balances_stale: bool,
    members_stale: bool,
    refused: Option<String>,
}

impl PowerBalance {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>, scripted: Arc<Scripted>) -> Self {
        Self {
            names,
            definitions,
            scripted,
            hour: 0,
            scripted_parts: BTreeSet::new(),
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            balances: HashMap::new(),
            members: HashMap::new(),
            by_country: HashMap::new(),
            by_record: HashMap::new(),
            emitted_slot_parts: HashMap::new(),
            label_counts: BTreeMap::new(),
            value_col: fold::column(TableId::PowerBalances, "value_raw"),
            balance_col: fold::column(TableId::PowerBalances, "balance"),
            country_col: fold::column(TableId::PowerBalanceMembers, "country"),
            balances_stale: true,
            members_stale: true,
            refused: None,
        }
    }

    fn insert_member(&mut self, key: (u32, u32), country: Option<u32>, changed_countries: &mut BTreeSet<u32>) {
        let record = key.0;
        let prev = self.members.insert(key, country).flatten();
        if prev == country {
            return;
        }
        if let Some(old) = prev {
            bump_ref(&mut self.by_country, old, record, false);
            bump_ref(&mut self.by_record, record, old, false);
            changed_countries.insert(old);
        }
        if let Some(new) = country {
            bump_ref(&mut self.by_country, new, record, true);
            bump_ref(&mut self.by_record, record, new, true);
            changed_countries.insert(new);
        }
    }

    fn remove_member(&mut self, key: (u32, u32), changed_countries: &mut BTreeSet<u32>) {
        let record = key.0;
        if let Some(Some(old)) = self.members.remove(&key) {
            bump_ref(&mut self.by_country, old, record, false);
            bump_ref(&mut self.by_record, record, old, false);
            changed_countries.insert(old);
        }
    }

    fn resolve_slot(&self, holders: &Holders, slot: u32) -> BTreeMap<u32, (Reading, Option<String>)> {
        let holding = holders.holding();
        if !holding.held(slot) {
            return BTreeMap::new();
        }
        let mut records: BTreeSet<u32> = BTreeSet::new();
        for id in holding.ids_of_slot(slot) {
            if let Some(rec_map) = self.by_country.get(&id) {
                records.extend(rec_map.keys().copied());
            }
        }
        let mut out: BTreeMap<u32, (Reading, Option<String>)> = BTreeMap::new();
        for record in records {
            let Some(entry) = self.balances.get(&record) else {
                out.entry(UNNAMED_PART).or_insert_with(|| (Reading::Missing(Arc::from(format!("PowerBalances holds no row for balance record {record} at this hour"))), None));
                continue;
            };
            match &entry.balance {
                Err(why) => {
                    out.entry(UNNAMED_PART).or_insert_with(|| (Reading::Missing(Arc::from(*why)), None));
                }
                Ok(token) => {
                    let part = part_of(token.as_bytes());
                    let reading = match entry.value_raw {
                        Some(v) => Reading::Value(v),
                        None => Reading::Missing(Arc::from(VALUE_NOT_RECORDED)),
                    };
                    match out.entry(part) {
                        std::collections::btree_map::Entry::Vacant(slot_entry) => {
                            slot_entry.insert((reading, Some(token.clone())));
                        }
                        std::collections::btree_map::Entry::Occupied(mut slot_entry) => {
                            if slot_entry.get().1.as_deref() != Some(token.as_str()) {
                                slot_entry.insert((Reading::Missing(Arc::from(format!("Two power balance tokens collide on part id {part}"))), None));
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn bump_label(&mut self, part: u32, label: Option<String>, up: bool, dirty_parts: &mut BTreeSet<u32>) {
        if up {
            let entry = self.label_counts.entry(part).or_default();
            let count = entry.entry(label).or_default();
            if *count == 0 {
                dirty_parts.insert(part);
            }
            *count += 1;
        } else if let Some(entry) = self.label_counts.get_mut(&part) {
            if let Some(count) = entry.get_mut(&label) {
                *count -= 1;
                if *count == 0 {
                    entry.remove(&label);
                    dirty_parts.insert(part);
                }
            }
            if entry.is_empty() {
                self.label_counts.remove(&part);
                dirty_parts.insert(part);
            }
        }
    }

    fn update_slot(&mut self, holders: &Holders, slot: u32, dirty_parts: &mut BTreeSet<u32>) {
        let next = self.resolve_slot(holders, slot);
        let prev = self.emitted_slot_parts.remove(&slot).unwrap_or_default();
        for (part, label) in prev {
            if !next.contains_key(&part) {
                self.series.gone(part_key(u64::from(slot), part));
            }
            self.bump_label(part, label, false, dirty_parts);
        }
        if !next.is_empty() {
            let mut kept: BTreeMap<u32, Option<String>> = BTreeMap::new();
            for (part, (reading, label)) in next {
                self.series.set(part_key(u64::from(slot), part), reading);
                self.bump_label(part, label.clone(), true, dirty_parts);
                kept.insert(part, label);
            }
            self.emitted_slot_parts.insert(slot, kept);
        }
    }

    fn definition_cells(&mut self, token: &str, part: u32, holder: Option<&str>) -> [Cell; 5] {
        let missing = |why: &str| {
            let r = reason(why);
            [
                Cell::Text(TextValue::NotRecorded(r.clone())),
                Cell::Text(TextValue::NotRecorded(r.clone())),
                Cell::Value(Value::NotRecorded(r.clone())),
                Cell::Value(Value::NotRecorded(r.clone())),
                Cell::Text(TextValue::NotRecorded(r)),
            ]
        };
        let def = match self.definitions.power_balance(token) {
            Ok(Some(def)) => def,
            Ok(None) => return missing(&format!("Power balance {token} is not defined in the recording's content")),
            Err(why) => return missing(&why),
        };
        let scripted = [def.left.as_deref(), def.right.as_deref()].into_iter().flatten().any(|key| self.names.is_scripted(key));
        if scripted {
            self.scripted_parts.insert(part);
        } else {
            self.scripted_parts.remove(&part);
        }
        let side = |key: Option<&str>, which: &str| match (key, holder) {
            (Some(key), Some(tag)) => Cell::Text(self.names.text_in(key, &self.scripted, Scope::Tag(tag), self.hour)),
            (Some(key), None) => Cell::Text(self.names.text(key)),
            (None, _) => Cell::Text(TextValue::NotRecorded(reason(&format!("Power balance {token} defines no {which} side")))),
        };
        let (lo, hi) = axis_bounds(&def.ranges);
        let bound = |raw: i64| {
            Fixed::from_i64(raw, 5).map_or_else(
                |_| Cell::Value(Value::NotRecorded(reason("The balance axis bound does not fit a fixed-point number"))),
                |fixed| Cell::Value(Value::known(fixed)),
            )
        };
        let ranges = match format_ranges(&self.names, &def.ranges).and_then(|text| Text::new(text.as_str()).ok()) {
            Some(text) => Cell::Text(TextValue::Known(text)),
            None => Cell::Text(TextValue::NotRecorded(reason(&format!("Power balance {token} defines no ranges")))),
        };
        [side(def.left.as_deref(), "left"), side(def.right.as_deref(), "right"), bound(lo), bound(hi), ranges]
    }

    fn sync_label(&mut self, part: u32, held: &Holders) {
        let Some(entries) = self.label_counts.get(&part) else {
            self.scripted_parts.remove(&part);
            self.shown.remove(part);
            return;
        };
        let holder = self.emitted_slot_parts.iter().filter(|(_, parts)| parts.contains_key(&part)).map(|(&slot, _)| slot).min();
        let holder = holder.and_then(|slot| held.country(slot)).and_then(|country| country.key.as_str().split('#').next().filter(|tag| !tag.is_empty()).map(str::to_owned));
        let tokens: Vec<String> = entries.keys().filter_map(Option::clone).collect();
        let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
        let (name, tok, extra) = match tokens.as_slice() {
            [] => (
                TextValue::NotRecorded(reason(TOKEN_NOT_RECORDED)),
                Cell::Empty,
                [Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty],
            ),
            [only] => (self.names.text(only), token_cell(only), self.definition_cells(only, part, holder.as_deref())),
            many => (
                TextValue::NotRecorded(reason(&format!("Power balance tokens ({}) collide on part id {part}", many.join(", ")))),
                Cell::Empty,
                [Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty],
            ),
        };
        let [left, right, min, max, ranges] = extra;
        self.shown.set(part, RowKey::new(format!("#{part}")), vec![Cell::Text(name), Cell::Empty, Cell::Empty, tok, left, right, min, max, ranges]);
    }
}

impl Fold for PowerBalance {
    fn hour(&mut self, at: &Hour<'_>) {
        self.hour = at.hour;
        self.series.begin(at.hour);
        let held = at.holders();
        let holding = held.holding();
        let balances = at.input(2);
        let members = at.input(3);

        let mut changed_countries: BTreeSet<u32> = BTreeSet::new();
        let mut changed_records: BTreeSet<u32> = BTreeSet::new();
        let mut rebuilt = false;

        if !balances.complete() {
            self.balances.clear();
            self.balances_stale = true;
        } else if balances.whole || self.balances_stale {
            self.balances = balances
                .rows()
                .into_iter()
                .map(|(row, key)| (key as u32, read_balance(&balances, self.value_col, self.balance_col, row)))
                .collect();
            self.balances_stale = false;
            rebuilt = true;
        } else {
            for &(_, key) in balances.deleted() {
                let record = key as u32;
                if self.balances.remove(&record).is_some() {
                    changed_records.insert(record);
                }
            }
            for (row, key) in balances.touched() {
                let record = key as u32;
                let entry = read_balance(&balances, self.value_col, self.balance_col, row);
                if self.balances.insert(record, entry.clone()) != Some(entry) {
                    changed_records.insert(record);
                }
            }
        }

        if !members.complete() {
            self.members.clear();
            self.by_country.clear();
            self.by_record.clear();
            self.members_stale = true;
        } else if members.whole || self.members_stale {
            self.members.clear();
            self.by_country.clear();
            self.by_record.clear();
            for (row, raw_key) in members.rows() {
                let key = decode_member_key(raw_key);
                let country = members.number(self.country_col, row).and_then(|v| u32::try_from(v).ok());
                self.insert_member(key, country, &mut changed_countries);
            }
            self.members_stale = false;
            rebuilt = true;
        } else {
            for &(_, raw_key) in members.deleted() {
                self.remove_member(decode_member_key(raw_key), &mut changed_countries);
            }
            for (row, raw_key) in members.touched() {
                let key = decode_member_key(raw_key);
                let country = members.number(self.country_col, row).and_then(|v| u32::try_from(v).ok());
                self.insert_member(key, country, &mut changed_countries);
            }
        }

        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!balances.complete()).then(|| balances.refusal(TableId::PowerBalances)))
            .or_else(|| (!members.complete()).then(|| members.refusal(TableId::PowerBalanceMembers)));
        if let Some(why) = why {
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            self.emitted_slot_parts.clear();
            self.label_counts.clear();
            if self.refused.as_deref() != Some(why.as_str()) {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why.as_str())));
                self.refused = Some(why);
            }
            return;
        }

        let mut all = rebuilt || held.whole();
        if self.refused.take().is_some() {
            self.shown.refuse(None);
            all = true;
        }

        let lit = self.series.lit();
        let mut dirty_parts: BTreeSet<u32> = BTreeSet::new();

        if lit || all {
            let mut slots: BTreeSet<u32> = self.emitted_slot_parts.keys().copied().collect();
            slots.extend(self.by_country.keys().flat_map(|&id| holding.slots_of_id(id)).filter(|&slot| holding.held(slot)));
            let gone: Vec<u64> = self
                .series
                .keys()
                .filter(|&key| {
                    let (slot, _) = views::series::split(key);
                    u32::try_from(slot).is_ok_and(|s| !slots.contains(&s))
                })
                .collect();
            for key in gone {
                self.series.gone(key);
            }
            for slot in slots {
                self.update_slot(held, slot, &mut dirty_parts);
            }
            dirty_parts.extend(self.shown.ids());
            dirty_parts.extend(self.label_counts.keys().copied());
        } else {
            for record in changed_records {
                if let Some(countries) = self.by_record.get(&record) {
                    changed_countries.extend(countries.keys().copied());
                }
            }
            let slots: BTreeSet<u32> = changed_countries
                .iter()
                .flat_map(|&id| holding.slots_of_id(id))
                .chain(held.changed().iter().copied())
                .collect();
            for slot in slots {
                self.update_slot(held, slot, &mut dirty_parts);
            }
        }

        dirty_parts.extend(self.scripted_parts.iter().copied());
        for part in dirty_parts {
            self.sync_label(part, held);
        }
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn gap(&mut self, why: &str) {
        self.balances.clear();
        self.members.clear();
        self.by_country.clear();
        self.by_record.clear();
        self.emitted_slot_parts.clear();
        self.label_counts.clear();
        self.balances_stale = true;
        self.members_stale = true;
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = Some(why.to_owned());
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
