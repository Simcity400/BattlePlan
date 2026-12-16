use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Arg, Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::air_statistics::{CHANNEL_COUNT, PAIRS, decimals, localisation_key, statistic_name};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};

use crate::missions::region_name;

pub const COL_VIEWER: &str = "viewer";
pub const COL_REGION: &str = "region";
pub const COL_NAME: &str = "name";

pub const CHANNEL_COLS: [&str; CHANNEL_COUNT] = [
    "c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9", "c10", "c11",
    "c12", "c13", "c14", "c15", "c16", "c17", "c18", "c19", "c20", "c21", "c22", "c23",
];

const CHANNEL_FIELDS: [&str; CHANNEL_COUNT] = [
    "channels[0]", "channels[1]", "channels[2]", "channels[3]", "channels[4]", "channels[5]",
    "channels[6]", "channels[7]", "channels[8]", "channels[9]", "channels[10]", "channels[11]",
    "channels[12]", "channels[13]", "channels[14]", "channels[15]", "channels[16]", "channels[17]",
    "channels[18]", "channels[19]", "channels[20]", "channels[21]", "channels[22]", "channels[23]",
];

pub const STAT_MISSING: &str = "The air statistics value was not recorded at this hour";
pub const SHARED_SLOT: &str = "This country has more than one air statistics reading in this region at this hour, so which is its own is not known";
pub const UNSCALED: &str = "This air statistic is too large to show";
const UNPLACED_WHY: &str = "Some air statistics could not be placed on a country at this hour";

const COLUMNS: [ColumnSpec; 3 + CHANNEL_COUNT] = [
    ColumnSpec::new(COL_VIEWER, CellKind::Value, "The country's canonical holder slot (matching #slot in world.countries)").label("Country"),
    ColumnSpec::new(COL_REGION, CellKind::Value, "The strategic region's recorded id").label("Region ID"),
    ColumnSpec::new(COL_NAME, CellKind::Text, "The strategic region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Region"),
    ColumnSpec::new("c0", CellKind::Value, "Recorded air statistics channel 0 (ours)").label("Channel 1 (Ours)").decimals(3),
    ColumnSpec::new("c1", CellKind::Value, "Recorded air statistics channel 1 (ours)").label("Channel 2 (Ours)").decimals(5),
    ColumnSpec::new("c2", CellKind::Value, "Recorded air statistics channel 2 (ours)").label("Channel 3 (Ours)").decimals(5),
    ColumnSpec::new("c3", CellKind::Value, "Recorded air statistics channel 3 (ours)").label("Channel 4 (Ours)").decimals(5),
    ColumnSpec::new("c4", CellKind::Value, "Recorded air statistics channel 4 (ours)").label("Channel 5 (Ours)").decimals(5),
    ColumnSpec::new("c5", CellKind::Value, "Recorded air statistics channel 5 (ours)").label("Channel 6 (Ours)").decimals(5),
    ColumnSpec::new("c6", CellKind::Value, "Recorded air statistics channel 6 (ours)").label("Channel 7 (Ours)").decimals(5),
    ColumnSpec::new("c7", CellKind::Value, "Recorded air statistics channel 7 (ours)").label("Channel 8 (Ours)").decimals(5),
    ColumnSpec::new("c8", CellKind::Value, "Recorded air statistics channel 8 (ours)").label("Channel 9 (Ours)").decimals(5),
    ColumnSpec::new("c9", CellKind::Value, "Recorded air statistics channel 9 (ours)").label("Channel 10 (Ours)").decimals(5),
    ColumnSpec::new("c10", CellKind::Value, "Recorded air statistics channel 10 (ours)").label("Channel 11 (Ours)").decimals(5),
    ColumnSpec::new("c11", CellKind::Value, "Recorded air statistics channel 11 (ours)").label("Channel 12 (Ours)").decimals(5),
    ColumnSpec::new("c12", CellKind::Value, "Recorded air statistics channel 12 (enemy)").label("Channel 1 (Enemy)").decimals(3),
    ColumnSpec::new("c13", CellKind::Value, "Recorded air statistics channel 13 (enemy)").label("Channel 2 (Enemy)").decimals(5),
    ColumnSpec::new("c14", CellKind::Value, "Recorded air statistics channel 14 (enemy)").label("Channel 3 (Enemy)").decimals(5),
    ColumnSpec::new("c15", CellKind::Value, "Recorded air statistics channel 15 (enemy)").label("Channel 4 (Enemy)").decimals(5),
    ColumnSpec::new("c16", CellKind::Value, "Recorded air statistics channel 16 (enemy)").label("Channel 5 (Enemy)").decimals(5),
    ColumnSpec::new("c17", CellKind::Value, "Recorded air statistics channel 17 (enemy)").label("Channel 6 (Enemy)").decimals(5),
    ColumnSpec::new("c18", CellKind::Value, "Recorded air statistics channel 18 (enemy)").label("Channel 7 (Enemy)").decimals(5),
    ColumnSpec::new("c19", CellKind::Value, "Recorded air statistics channel 19 (enemy)").label("Channel 8 (Enemy)").decimals(5),
    ColumnSpec::new("c20", CellKind::Value, "Recorded air statistics channel 20 (enemy)").label("Channel 9 (Enemy)").decimals(5),
    ColumnSpec::new("c21", CellKind::Value, "Recorded air statistics channel 21 (enemy)").label("Channel 10 (Enemy)").decimals(5),
    ColumnSpec::new("c22", CellKind::Value, "Recorded air statistics channel 22 (enemy)").label("Channel 11 (Enemy)").decimals(5),
    ColumnSpec::new("c23", CellKind::Value, "Recorded air statistics channel 23 (enemy)").label("Channel 12 (Enemy)").decimals(5),
];

pub static STATISTICS: Descriptor = Descriptor {
    name: "air.statistics",
    version: 1,
    title: "Air statistics by region",
    shape: Shape::Table,
    key: "The country's canonical holder slot and the strategic region's recorded id (slot>region), one row per recorded region holding the 24 annual air statistics channels",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while AirStatistics or CountryLinks is not complete; a region where more than one link id of one country holds statistics marks all channels not recorded by name; statistics of a country id with no CountryLinks row are counted as unplaced; channel labels come from the recording's names via AIRVIEW_DETAILS_CHANNEL_* and fall back to numbered labels when absent; region names fall back to Region <id> as partial with why",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &STATISTICS,
    inputs: &[
        Input { table: TableId::AirStatistics, columns: &CHANNEL_FIELDS, keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(AirStatistics::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

const STATS_AT: usize = 0;
const LINKS_AT: usize = 1;

pub const fn row_id(slot: u32, region: u32) -> u64 {
    ((slot as u64) << 32) | (region as u64)
}

pub(crate) fn channel_label(names: &Names, channel: usize, fallback: &str) -> String {
    let pair = channel % PAIRS;
    let enemy = channel >= PAIRS;
    let Some(key) = localisation_key(pair, enemy) else {
        return fallback.to_owned();
    };
    if names.is_withheld(&key) {
        return dataset::WITHHELD_LABEL.to_owned();
    }
    let resolved = names
        .format(&key, &[("VAL", Arg::Text(""))])
        .ok()
        .flatten()
        .or_else(|| names.get(&key).ok().flatten());
    match resolved {
        Some(text) => {
            let cleaned = statistic_name(&text);
            if cleaned.is_empty() { fallback.to_owned() } else { cleaned.to_owned() }
        }
        None => fallback.to_owned(),
    }
}

pub fn table_columns(names: &Names) -> Vec<Column> {
    let mut cols = Vec::with_capacity(COLUMNS.len());
    cols.push(Column::new(COL_VIEWER, "Country").format(Format::Integer));
    cols.push(Column::new(COL_REGION, "Region ID").format(Format::Integer));
    cols.push(Column::new(COL_NAME, "Region"));
    for (channel, spec) in COLUMNS[3..].iter().enumerate() {
        let label = channel_label(names, channel, spec.label);
        cols.push(Column::new(spec.key, label).format(Format::Number(NumberFormat::new(2))));
    }
    cols
}

type Reading = [Option<i64>; CHANNEL_COUNT];

fn stat_cell(value: Option<i64>, channel: usize) -> Cell {
    Cell::Value(match value {
        Some(raw) => Fixed::from_i64(raw, decimals(channel)).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        None => Value::NotRecorded(reason(STAT_MISSING)),
    })
}

pub struct AirStatistics {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<u64>,
    fields: [usize; CHANNEL_COUNT],
    link_slot: usize,
    rows: BTreeMap<(u32, u32), Reading>,
    links: HashMap<u32, u32>,
    groups: BTreeMap<u64, BTreeSet<u32>>,
    unlinked: BTreeSet<(u32, u32)>,
    stale: bool,
    refused: bool,
}

impl AirStatistics {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let shown = Shown::new(table_columns(&names));
        Self {
            names,
            definitions,
            region_names: HashMap::new(),
            shown,
            fields: CHANNEL_FIELDS.map(|name| fold::column(TableId::AirStatistics, name)),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            rows: BTreeMap::new(),
            links: HashMap::new(),
            groups: BTreeMap::new(),
            unlinked: BTreeSet::new(),
            stale: true,
            refused: false,
        }
    }

    fn region_name_for(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = region_name(region, &self.names, &self.definitions);
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn read(&self, input: &In<'_>, slot: u32) -> Reading {
        std::array::from_fn(|i| input.number(self.fields[i], slot))
    }

    fn place(&mut self, key: (u32, u32)) -> Option<u64> {
        match self.links.get(&key.0) {
            Some(&slot) => {
                let id = row_id(slot, key.1);
                self.groups.entry(id).or_default().insert(key.0);
                Some(id)
            }
            None => {
                self.unlinked.insert(key);
                None
            }
        }
    }

    fn unplace(&mut self, key: (u32, u32)) -> Option<u64> {
        if self.unlinked.remove(&key) {
            return None;
        }
        let id = row_id(*self.links.get(&key.0)?, key.1);
        if let Some(raws) = self.groups.get_mut(&id) {
            raws.remove(&key.0);
            if raws.is_empty() {
                self.groups.remove(&id);
            }
        }
        Some(id)
    }

    fn regroup(&mut self) {
        self.groups.clear();
        self.unlinked.clear();
        let keys: Vec<(u32, u32)> = self.rows.keys().copied().collect();
        for key in keys {
            self.place(key);
        }
    }

    fn read_links(&self, input: &In<'_>) -> HashMap<u32, u32> {
        let mut links = HashMap::with_capacity(self.links.len());
        for (slot, key) in input.rows() {
            if let Some(canonical) = input.number(self.link_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                links.insert(key as u32, canonical);
            }
        }
        links
    }

    fn update_links(&mut self, input: &In<'_>) -> bool {
        if self.stale || input.whole || input.moved {
            let next = self.read_links(input);
            let changed = next != self.links;
            self.links = next;
            return changed;
        }
        let mut changed = false;
        for &(_, key) in input.deleted() {
            changed |= self.links.remove(&(key as u32)).is_some();
        }
        for (slot, key) in input.touched() {
            let id = key as u32;
            match input.number(self.link_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(canonical) => changed |= self.links.insert(id, canonical) != Some(canonical),
                None => changed |= self.links.remove(&id).is_some(),
            }
        }
        changed
    }

    fn emit(&mut self, id: u64) {
        let (slot, region) = ((id >> 32) as u32, id as u32);
        let readings: Vec<Reading> = self
            .groups
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|&raw| self.rows.get(&(raw, region)).copied())
            .collect();
        let mut cells = Vec::with_capacity(3 + CHANNEL_COUNT);
        match readings.as_slice() {
            [] => {
                self.shown.remove(id);
                return;
            }
            [one] => {
                cells.push(count(Some(i64::from(slot)), None, None));
                cells.push(count(Some(i64::from(region)), None, None));
                cells.push(Cell::Text(self.region_name_for(region)));
                for (channel, &value) in one.iter().enumerate() {
                    cells.push(stat_cell(value, channel));
                }
            }
            _ => {
                cells.push(count(Some(i64::from(slot)), None, None));
                cells.push(count(Some(i64::from(region)), None, None));
                cells.push(Cell::Text(self.region_name_for(region)));
                let shared = Cell::Value(Value::NotRecorded(reason(SHARED_SLOT)));
                cells.resize(3 + CHANNEL_COUNT, shared);
            }
        }
        self.shown.set(id, RowKey::new(format!("{slot}>{region}")), cells);
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused && self.shown.missing() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for AirStatistics {
    fn hour(&mut self, at: &Hour<'_>) {
        let stats = at.input(STATS_AT);
        let links = at.input(LINKS_AT);

        let why = if !stats.complete() {
            Some(stats.refused("Air statistics are"))
        } else if !links.complete() {
            Some(widget_data::missing::Missing::from("Air statistics cannot be placed on countries at this hour"))
        } else {
            None
        };
        if let Some(why) = why {
            self.rows.clear();
            self.links.clear();
            self.groups.clear();
            self.unlinked.clear();
            self.stale = true;
            self.refuse(why);
            return;
        }

        let links_changed = self.update_links(&links);
        let mut all = self.stale || self.refused || stats.whole || stats.moved || links_changed;
        let mut touched: BTreeSet<u64> = BTreeSet::new();
        let mut unlinked_moved = false;
        if self.stale || stats.whole || stats.moved {
            self.rows = stats.rows().into_iter().map(|(slot, key)| (((key >> 32) as u32, key as u32), self.read(&stats, slot))).collect();
            self.regroup();
        } else {
            if links_changed {
                self.regroup();
            }
            for &(_, key) in stats.deleted() {
                let key = ((key >> 32) as u32, key as u32);
                if self.rows.remove(&key).is_some() {
                    match self.unplace(key) {
                        Some(id) => {
                            touched.insert(id);
                        }
                        None => unlinked_moved = true,
                    }
                }
            }
            for (slot, key) in stats.touched() {
                let key = ((key >> 32) as u32, key as u32);
                let next = self.read(&stats, slot);
                let placed = match self.rows.insert(key, next) {
                    Some(previous) if previous == next => continue,
                    Some(_) => self.links.get(&key.0).map(|&canonical| row_id(canonical, key.1)),
                    None => self.place(key),
                };
                match placed {
                    Some(id) => {
                        touched.insert(id);
                    }
                    None => unlinked_moved = true,
                }
            }
        }
        self.stale = false;

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
        }

        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.groups.keys().copied());
        } else if touched.is_empty() && !unlinked_moved {
            return;
        }
        for id in touched {
            self.emit(id);
        }
        let unplaced = u32::try_from(self.unlinked.len()).unwrap_or(u32::MAX);
        self.shown.populate(Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        let names = Arc::clone(&self.names);
        let definitions = Arc::clone(&self.definitions);
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Self::new(names, definitions);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.shown = shown;
        self.refused = true;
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

#[cfg(test)]
mod withheld_tests {
    #[test]
    fn a_withheld_channel_label_is_named_never_a_raw_key_or_a_number() {
        let key = super::localisation_key(4 % super::PAIRS, 4 >= super::PAIRS).expect("channel 4 has a key");
        let names = dataset::testing::withholding_names(&[], &[(key.as_str(), "the text is withheld: mod Utility defines it")]);
        assert_eq!(super::channel_label(&names, 4, "Channel 4"), dataset::WITHHELD_LABEL);
    }
}
