use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State};
use replay_data::rows::TableId;
use views::series::part_key;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Text, TextValue};

pub const UNNAMED_PART: u32 = 0;
const FALLBACK_PART_BIT: u32 = 0x8000_0000;

pub fn part_of(token: &[u8]) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    for &byte in token {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    if hash == UNNAMED_PART { 1 } else { hash }
}

pub fn ordered_part(order: u32) -> Option<u32> {
    order.checked_add(1).filter(|&part| part < FALLBACK_PART_BIT)
}

pub fn fallback_part(token: &[u8]) -> u32 {
    FALLBACK_PART_BIT | (part_of(token) & !FALLBACK_PART_BIT)
}

pub fn party_part(definitions: &Definitions, token: &str) -> u32 {
    match definitions.ideology(token) {
        Ok(Some(def)) => ordered_part(def.order).unwrap_or_else(|| fallback_part(token.as_bytes())),
        Ok(None) | Err(_) => fallback_part(token.as_bytes()),
    }
}

pub const ABSENT: &str = "PoliticalParties holds no row for this country and party at this hour";
const POPULARITY_NOT_RECORDED: &str = "Party popularity was not recorded at this hour";
const TOKEN_NOT_RECORDED: &str = "Political party token was not recorded at this hour";
const TOKEN_INVALID_UTF8: &str = "Political party token is not valid UTF-8";

pub const TOKEN: ColumnSpec = ColumnSpec::new("token", CellKind::Text, "The recorded ideology group token").label("Token");

pub static PARTIES: Descriptor = Descriptor {
    name: "politics.parties",
    version: 1,
    title: "Political party popularity by country and ideology",
    shape: Shape::Table,
    key: "Table rows are keyed by #<part> (one row per active ideology group token with its localised name and recorded ideology colour from the recording's content); the series is keyed by (slot << 32) | part where slot is the holder slot and part is 1 + the ideology's authored order when defined, or a high-bit hash fallback for uncatalogued tokens (0 for unnamed/invalid tokens)",
    columns: &[NAME, PAINT, ART, TOKEN],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused (and the series dark) while TagHolders or PoliticalParties is not complete; a party row with an empty or invalid UTF-8 token or missing popularity is not recorded with its reason; duplicate party tokens for one country or hash collisions are refused by name; unlocalised ideology tokens show as partial text with the token and reason; uncatalogued or uncoloured ideologies carry no recorded paint and fall back after authored ideologies",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &PARTIES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::PoliticalParties, columns: &["popularity", "token"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| fold::lent(Parties::with_definitions(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

fn table_columns() -> Vec<Column> {
    PARTIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

fn decode_key(key: u128) -> (u32, u32) {
    ((key >> 32) as u32, key as u32)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PartyEntry {
    popularity: Option<i64>,
    token: Result<String, &'static str>,
}

fn read_entry(rows: &In<'_>, popularity_col: usize, token_col: usize, row: u32) -> PartyEntry {
    let popularity = rows.number(popularity_col, row);
    let token = match rows.text(token_col, row) {
        None | Some([]) => Err(TOKEN_NOT_RECORDED),
        Some(raw) => match std::str::from_utf8(raw) {
            Ok(text) if text.is_empty() => Err(TOKEN_NOT_RECORDED),
            Ok(text) => Ok(text.to_owned()),
            Err(_) => Err(TOKEN_INVALID_UTF8),
        },
    };
    PartyEntry { popularity, token }
}

fn token_cell(token: &str) -> Cell {
    match Text::new(token) {
        Ok(text) => Cell::Text(TextValue::Known(text)),
        Err(_) => Cell::Empty,
    }
}

pub struct Parties {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    series: SeriesOut,
    by_country: HashMap<u32, BTreeMap<u32, PartyEntry>>,
    emitted_slot_parts: HashMap<u32, BTreeMap<u32, Option<String>>>,
    label_counts: BTreeMap<u32, BTreeMap<Option<String>, u32>>,
    popularity_col: usize,
    token_col: usize,
    stale: bool,
    refused: Option<String>,
}

impl Parties {
    pub fn new(names: Arc<Names>) -> Self {
        Self::with_definitions(names, Arc::new(Definitions::default()))
    }

    pub fn with_definitions(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            names,
            definitions,
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            by_country: HashMap::new(),
            emitted_slot_parts: HashMap::new(),
            label_counts: BTreeMap::new(),
            popularity_col: fold::column(TableId::PoliticalParties, "popularity"),
            token_col: fold::column(TableId::PoliticalParties, "token"),
            stale: true,
            refused: None,
        }
    }

    fn part_for(&self, token: &str) -> u32 {
        party_part(&self.definitions, token)
    }

    fn resolve_slot(&self, holders: &Holders, slot: u32) -> BTreeMap<u32, (Reading, Option<String>)> {
        let holding = holders.holding();
        if !holding.held(slot) {
            return BTreeMap::new();
        }
        let Some(entries) = holding.ids_of_slot(slot).find_map(|id| self.by_country.get(&id)) else {
            return BTreeMap::new();
        };
        let mut out: BTreeMap<u32, (Reading, Option<String>)> = BTreeMap::new();
        for entry in entries.values() {
            match &entry.token {
                Err(why) => {
                    out.entry(UNNAMED_PART).or_insert_with(|| (Reading::Missing(Arc::from(*why)), None));
                }
                Ok(token) => {
                    let part = self.part_for(token);
                    let reading = match entry.popularity {
                        Some(v) => Reading::Value(v),
                        None => Reading::Missing(Arc::from(POPULARITY_NOT_RECORDED)),
                    };
                    match out.entry(part) {
                        std::collections::btree_map::Entry::Vacant(slot_entry) => {
                            slot_entry.insert((reading, Some(token.clone())));
                        }
                        std::collections::btree_map::Entry::Occupied(mut slot_entry) => {
                            if slot_entry.get().1.as_deref() == Some(token.as_str()) {
                                slot_entry.get_mut().0 = Reading::Missing(Arc::from(format!("Duplicate political party token {token} at this hour")));
                            } else {
                                slot_entry.insert((Reading::Missing(Arc::from(format!("Two political party tokens collide on part id {part}"))), None));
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

    fn sync_label(&mut self, part: u32) {
        let Some(entries) = self.label_counts.get(&part) else {
            self.shown.remove(part);
            return;
        };
        let tokens: Vec<&str> = entries.keys().filter_map(Option::as_deref).collect();
        let (name, paint, tok) = match tokens.as_slice() {
            [] => (TextValue::NotRecorded(reason(TOKEN_NOT_RECORDED)), Cell::Empty, Cell::Empty),
            [only] => match self.definitions.ideology(only) {
                Ok(Some(def)) => (
                    self.names.text(&def.name_key),
                    def.paint().map_or(Cell::Empty, Cell::Paint),
                    token_cell(only),
                ),
                Ok(None) | Err(_) => (self.names.text(only), Cell::Empty, token_cell(only)),
            },
            many => (
                TextValue::NotRecorded(reason(&format!("Political party tokens ({}) collide on part id {part}", many.join(", ")))),
                Cell::Empty,
                Cell::Empty,
            ),
        };
        self.shown.set(part, RowKey::new(format!("#{part}")), vec![Cell::Text(name), paint, Cell::Empty, tok]);
    }
}

impl Fold for Parties {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let holding = held.holding();
        let table = at.input(2);

        let mut changed_countries: BTreeSet<u32> = BTreeSet::new();
        let mut rebuilt = false;

        if !table.complete() {
            self.by_country.clear();
            self.stale = true;
        } else if table.whole || self.stale {
            self.by_country.clear();
            for (row, raw_key) in table.rows() {
                let (country, party_id) = decode_key(raw_key);
                let entry = read_entry(&table, self.popularity_col, self.token_col, row);
                self.by_country.entry(country).or_default().insert(party_id, entry);
            }
            self.stale = false;
            rebuilt = true;
        } else {
            for &(_, raw_key) in table.deleted() {
                let (country, party_id) = decode_key(raw_key);
                if let Some(entries) = self.by_country.get_mut(&country) {
                    if entries.remove(&party_id).is_some() {
                        changed_countries.insert(country);
                    }
                    if entries.is_empty() {
                        self.by_country.remove(&country);
                    }
                }
            }
            for (row, raw_key) in table.touched() {
                let (country, party_id) = decode_key(raw_key);
                let entry = read_entry(&table, self.popularity_col, self.token_col, row);
                let map = self.by_country.entry(country).or_default();
                if map.insert(party_id, entry.clone()) != Some(entry) {
                    changed_countries.insert(country);
                }
            }
        }

        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!table.complete()).then(|| table.refusal(TableId::PoliticalParties)));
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
            let slots: BTreeSet<u32> = changed_countries
                .iter()
                .flat_map(|&id| holding.slots_of_id(id))
                .chain(held.changed().iter().copied())
                .collect();
            for slot in slots {
                self.update_slot(held, slot, &mut dirty_parts);
            }
        }

        for part in dirty_parts {
            self.sync_label(part);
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
        self.by_country.clear();
        self.emitted_slot_parts.clear();
        self.label_counts.clear();
        self.stale = true;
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
