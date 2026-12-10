use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::{Recorded, TableId, VariantDesignState, VariantStatsRow};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, TextValue, Value};

use crate::designs::{as_listed, equipment_type};
use crate::organisations::{known_text, stirred};

pub const DESIGN: ColumnSpec = ColumnSpec::new(NAME.key, CellKind::Text, "The design's name at the hour, from the recording's own design definitions and localisation, or not recorded naming why").label("Design");
pub const EQUIPMENT: ColumnSpec = ColumnSpec::new("equipment", CellKind::Text, "The design's underlying equipment type name from LexicalTokens and recorded localisation").label("Equipment");
pub const STAT: ColumnSpec = ColumnSpec::new("stat", CellKind::Text, "The stat's name as the game labels it, through the recording's executable stat table and localisation; the stat's keyword where the localisation has no entry").label("Stat");
pub const KEYWORD: ColumnSpec = ColumnSpec::new("keyword", CellKind::Text, "The stat's script keyword, as the recording's executable stat table names it").label("Keyword");
pub const VALUE: ColumnSpec = ColumnSpec::new("value", CellKind::Value, "The design's value of the stat as the game holds it in the design's own stat cache, five decimals: the equipment's stats with its modules, upgrades and design company, as the production screen's design tooltip shows them: that tooltip lists only the stats whose value is not zero, with the build cost always on its own line, so a zero stat other than the build cost is not applicable. The tank designer shows speed, HP, supply use, suppression, breakthrough and, for role designs, attacks, defence and piercing for a battalion of the design instead, which this is not").label("Value").decimals(5);

const COLUMNS: [ColumnSpec; 5] = [DESIGN, EQUIPMENT, STAT, KEYWORD, VALUE];

pub static DESIGN_STATS: Descriptor = Descriptor {
    name: "production.design-stats",
    version: 1,
    title: "Equipment design stats",
    shape: Shape::Table,
    key: "Creator country tag, holder slot, variant id and stat keyword (TAG#slot/variant/keyword); one row for every stat of every country-created equipment design at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, VariantDefinitions or CountryLinks is not complete. A design whose creator has no recorded link or held tag is left out and counted in the population refusal. A value is not recorded, with its reason, when the capture withheld its VariantStats lane, VariantStats is not complete at the hour, or the recording holds no stat cache for the design; stat names come from the recording's executable stat table, and every stat is refused by name while that table is withheld",
};

const FIRST: usize = HOLDER_TABLES.len();
const DEFINITIONS: usize = FIRST;
const LEXICAL: usize = FIRST + 1;
const EXTRA: usize = FIRST + designs::INPUTS.len();
const STATS: usize = EXTRA + 1;

const STAT_COUNT: u32 = (VariantStatsRow::LANE_STATS.len() + VariantStatsRow::CACHE_STAT_COUNT) as u32;
const BUILD_COST: u32 = VariantStatsRow::LANE_STATS[VariantStatsRow::BUILD_COST_IC];
const DESIGN_FIELDS: [&str; 1] = ["design"];
const LANE_FIELDS: [&str; 10] = ["values[0]", "values[1]", "values[2]", "values[3]", "values[4]", "values[5]", "values[6]", "values[7]", "values[8]", "values[9]"];

const INPUTS: [Input; 16] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    designs::INPUTS[0],
    designs::INPUTS[1],
    designs::INPUTS[2],
    designs::INPUTS[3],
    designs::INPUTS[4],
    designs::INPUTS[5],
    designs::INPUTS[6],
    designs::INPUTS[7],
    designs::INPUTS[8],
    designs::INPUTS[9],
    designs::INPUTS[10],
    designs::INPUTS[11],
    Input { table: TableId::VariantDefinitions, columns: &DESIGN_FIELDS, keyed: true },
    Input { table: TableId::VariantStats, columns: &LANE_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &DESIGN_STATS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(DesignStats::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const UNPLACED: &str = "Some equipment designs' stats could not be placed on a country because no tag holds their creator at this hour";
const NO_CACHE: &str = "The recording holds no stat cache for this design";
const WITHHELD: &str = "The capture withheld this design's value of the stat: it could not verify it against the game's own stat rebuild";
const NO_STATS_ROW: &str = "The recording holds no VariantStats row for this design at this hour";

struct StatName {
    label: TextValue,
    keyword: TextValue,
}

fn stat_names(names: &Names, definitions: &Definitions) -> Vec<StatName> {
    (0..STAT_COUNT)
        .map(|index| match definitions.equipment_stat(index) {
            Ok(Some(stat)) => {
                let label = match names.get(&stat.label_key) {
                    Ok(Some(text)) => known_text(&text),
                    Ok(None) => known_text(&stat.keyword),
                    Err(why) => TextValue::NotRecorded(reason(&why)),
                };
                StatName { label, keyword: known_text(&stat.keyword) }
            }
            Ok(None) => {
                let why = reason(&format!("The recording's executable stat table has no stat {index}"));
                StatName { label: TextValue::NotRecorded(why.clone()), keyword: TextValue::NotRecorded(why) }
            }
            Err(why) => {
                let why = reason(&why);
                StatName { label: TextValue::NotRecorded(why.clone()), keyword: TextValue::NotRecorded(why) }
            }
        })
        .collect()
}

fn fixed(raw: i64) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason("The value is too large to show")), Value::known)
}

fn table_columns() -> Vec<Column> {
    COLUMNS.iter().map(|spec| Column::new(spec.key, spec.label)).collect()
}

pub struct DesignStats {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    stat_names: Option<Vec<StatName>>,
    creator_col: usize,
    equipment_col: usize,
    design_col: usize,
    lane_cols: [usize; 10],
    literal_col: usize,
    shown: Shown<(u32, u64, u32)>,
    refused: bool,
}

impl DesignStats {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            stat_names: None,
            creator_col: fold::column(TableId::VariantDefinitions, "creator_link"),
            equipment_col: fold::column(TableId::VariantDefinitions, "equipment_token"),
            design_col: fold::column(TableId::VariantDefinitions, "design"),
            lane_cols: LANE_FIELDS.map(|field| fold::column(TableId::VariantStats, field)),
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            shown: Shown::new(table_columns()),
            refused: true,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.refused = true;
    }

    fn values(&self, extra: &In<'_>, stats: &In<'_>, variant: u64) -> BTreeMap<u32, Value> {
        let key = u128::from(variant);
        let mut values = BTreeMap::new();
        let lanes = if stats.complete() { Ok(stats.find(key)) } else { Err(stats.refusal(TableId::VariantStats)) };
        match lanes {
            Ok(Some(slot)) => {
                for (lane, &stat) in VariantStatsRow::LANE_STATS.iter().enumerate() {
                    let value = stats.number(self.lane_cols[lane], slot).map_or_else(|| Value::NotRecorded(reason(WITHHELD)), fixed);
                    values.insert(stat, value);
                }
            }
            Ok(None) => {
                for &stat in &VariantStatsRow::LANE_STATS {
                    values.insert(stat, Value::NotRecorded(reason(NO_STATS_ROW)));
                }
            }
            Err(why) => {
                for &stat in &VariantStatsRow::LANE_STATS {
                    values.insert(stat, Value::NotRecorded(reason(&why)));
                }
            }
        }
        let design = extra.find(key).and_then(|slot| extra.opaque::<Recorded<VariantDesignState>>(self.design_col, slot));
        let cache: Result<HashMap<u32, i64>, String> = match design {
            Some(Ok(Recorded::Value(state))) if !state.stat_cache.is_empty() => Ok(state.stat_cache.iter().map(|entry| (entry.index, entry.value)).collect()),
            Some(Ok(Recorded::Value(_))) => Err(NO_CACHE.to_owned()),
            Some(Err(why)) => Err(format!("The design's recorded state could not be read: {why}")),
            Some(Ok(Recorded::NotRecorded)) | None => Err(format!("{NO_CACHE}: its design state was not recorded at this hour")),
        };
        for stat in VariantStatsRow::cache_stats() {
            let value = match &cache {
                Ok(cache) => cache.get(&stat).copied().map_or_else(|| Value::NotRecorded(reason(NO_CACHE)), fixed),
                Err(why) => Value::NotRecorded(reason(why)),
            };
            values.insert(stat, value);
        }
        values
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let stats = at.input(STATS);
        let lexical = at.input(LEXICAL);
        let stat_names = self.stat_names.get_or_insert_with(|| stat_names(&self.names, &self.definitions));
        let stat_names: Vec<(TextValue, TextValue)> = stat_names.iter().map(|name| (name.label.clone(), name.keyword.clone())).collect();
        let mut rows: BTreeMap<(u32, u64, u32), (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut unplaced: BTreeSet<u64> = BTreeSet::new();
        for (slot_row, key) in definitions.rows() {
            let variant = key as u64;
            let creator = definitions.number(self.creator_col, slot_row).unwrap_or(0) as u32;
            if creator == 0 {
                continue;
            }
            let Ok(country_slot) = self.designs.slot(at, creator) else {
                unplaced.insert(variant);
                continue;
            };
            let Some(country) = holders.country(country_slot) else {
                unplaced.insert(variant);
                continue;
            };
            let design = self.designs.design(at, holders, variant);
            let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
            let equipment = equipment_type(&self.names, &lexical, self.literal_col, token_id);
            for (stat, value) in self.values(&extra, &stats, variant) {
                let value = if stat == BUILD_COST { value } else { as_listed(value) };
                let (label, keyword) = stat_names.get(stat as usize).cloned().unwrap_or_else(|| {
                    let why = reason(&format!("The recording's executable stat table has no stat {stat}"));
                    (TextValue::NotRecorded(why.clone()), TextValue::NotRecorded(why))
                });
                let spelled = match &keyword {
                    TextValue::Known(text) => text.as_str().to_owned(),
                    _ => stat.to_string(),
                };
                let row_key = RowKey::new(format!("{}/{variant}/{spelled}", country.key.as_str()));
                let cells = vec![design.name_cell(), Cell::Text(equipment.clone()), Cell::Text(label), Cell::Text(keyword), Cell::Value(value)];
                rows.insert((country_slot, variant, stat), (row_key, cells));
            }
        }
        self.shown.clear();
        for (id, (row_key, cells)) in rows {
            self.shown.set(id, row_key, cells);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for DesignStats {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        for (input, table) in [(DEFINITIONS, TableId::VariantDefinitions), (FIRST + 3, TableId::CountryLinks)] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal(table);
                return self.refuse(&why);
            }
        }
        let moved = stirred(&at.input(EXTRA)) || stirred(&at.input(STATS)) || stirred(&at.input(LEXICAL)) || stirred(&at.input(DEFINITIONS));
        if !(self.refused || at.fresh || held || changed.all || !changed.variants.is_empty() || moved) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(at);
    }

    fn gap(&mut self, why: &str) {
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}
