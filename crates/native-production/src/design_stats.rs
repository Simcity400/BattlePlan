use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::{Recorded, TableId, VariantDesignState, VariantStatsRow};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, TextValue, Value};

use crate::designs::{UNLISTED, equipment_type};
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

const STAT_COUNT: usize = VariantStatsRow::LANE_STATS.len() + VariantStatsRow::CACHE_STAT_COUNT;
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
    (0..STAT_COUNT as u32)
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

fn fixed_with(raw: i64, too_large: &Value) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| too_large.clone(), Value::known)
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

    fn fill_values(
        &self,
        extra: &In<'_>,
        stats: &In<'_>,
        variant: u64,
        cache_stats: &[u32],
        shared: (&Value, &Value, &Value, &Value, &Value),
        out: &mut [Value; STAT_COUNT],
    ) {
        let (withheld, no_stats_row, no_cache, no_design_state, too_large) = shared;
        let key = u128::from(variant);
        let lanes = if stats.complete() { Ok(stats.find(key)) } else { Err(stats.refusal(TableId::VariantStats)) };
        match lanes {
            Ok(Some(slot)) => {
                for (lane, &stat) in VariantStatsRow::LANE_STATS.iter().enumerate() {
                    out[stat as usize] = stats.number(self.lane_cols[lane], slot).map_or_else(|| withheld.clone(), |raw| fixed_with(raw, too_large));
                }
            }
            Ok(None) => {
                for &stat in &VariantStatsRow::LANE_STATS {
                    out[stat as usize] = no_stats_row.clone();
                }
            }
            Err(why) => {
                let missing = Value::NotRecorded(reason(&why));
                for &stat in &VariantStatsRow::LANE_STATS {
                    out[stat as usize] = missing.clone();
                }
            }
        }
        let design = extra.find(key).and_then(|slot| extra.opaque::<Recorded<VariantDesignState>>(self.design_col, slot));
        match design {
            Some(Ok(Recorded::Value(state))) if !state.stat_cache.is_empty() => {
                for &stat in cache_stats {
                    out[stat as usize] = no_cache.clone();
                }
                for entry in &state.stat_cache {
                    let idx = entry.index as usize;
                    if idx < STAT_COUNT && !VariantStatsRow::LANE_STATS.contains(&entry.index) {
                        out[idx] = fixed_with(entry.value, too_large);
                    }
                }
            }
            Some(Ok(Recorded::Value(_))) => {
                for &stat in cache_stats {
                    out[stat as usize] = no_cache.clone();
                }
            }
            Some(Err(why)) => {
                let missing = Value::NotRecorded(reason(&format!("The design's recorded state could not be read: {why}")));
                for &stat in cache_stats {
                    out[stat as usize] = missing.clone();
                }
            }
            Some(Ok(Recorded::NotRecorded)) | None => {
                for &stat in cache_stats {
                    out[stat as usize] = no_design_state.clone();
                }
            }
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let stats = at.input(STATS);
        let lexical = at.input(LEXICAL);
        let stat_names = self.stat_names.get_or_insert_with(|| stat_names(&self.names, &self.definitions));
        let stat_cells: Vec<(Cell, Cell, String)> = stat_names
            .iter()
            .enumerate()
            .map(|(idx, name)| {
                let spelled = match &name.keyword {
                    TextValue::Known(text) => text.as_str().to_owned(),
                    _ => idx.to_string(),
                };
                (Cell::Text(name.label.clone()), Cell::Text(name.keyword.clone()), spelled)
            })
            .collect();
        let cache_stats: Vec<u32> = VariantStatsRow::cache_stats().collect();
        let withheld = Value::NotRecorded(reason(WITHHELD));
        let no_stats_row = Value::NotRecorded(reason(NO_STATS_ROW));
        let no_cache = Value::NotRecorded(reason(NO_CACHE));
        let no_design_state = Value::NotRecorded(reason(&format!("{NO_CACHE}: its design state was not recorded at this hour")));
        let too_large = Value::NotRecorded(reason("The value is too large to show"));
        let unlisted = Value::NotApplicable(reason(UNLISTED));
        let shared = (&withheld, &no_stats_row, &no_cache, &no_design_state, &too_large);
        let mut equip_cache: HashMap<u32, Cell> = HashMap::new();
        let mut ordered: Vec<(u32, u64, u32)> = Vec::new();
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
            if holders.country(country_slot).is_none() {
                unplaced.insert(variant);
                continue;
            }
            ordered.push((country_slot, variant, slot_row));
        }
        ordered.sort_unstable_by_key(|&(country_slot, variant, _)| (country_slot, variant));
        let mut vals: [Value; STAT_COUNT] = std::array::from_fn(|_| Value::Zero);
        self.shown.clear();
        let mut rows: Vec<((u32, u64, u32), RowKey, Vec<Cell>)> = Vec::with_capacity(ordered.len() * STAT_COUNT);
        for (country_slot, variant, slot_row) in ordered {
            let Some(country) = holders.country(country_slot) else { continue };
            let design_name = Cell::Text(self.designs.design_name(at, holders, variant));
            let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
            let equipment = equip_cache
                .entry(token_id)
                .or_insert_with(|| Cell::Text(equipment_type(&self.names, &lexical, self.literal_col, token_id)))
                .clone();
            let prefix = format!("{}/{variant}/", country.key.as_str());
            self.fill_values(&extra, &stats, variant, &cache_stats, shared, &mut vals);
            for (stat_idx, val) in vals.iter_mut().enumerate() {
                let stat = stat_idx as u32;
                let raw = std::mem::replace(val, Value::Zero);
                let value = match raw {
                    Value::Zero if stat != BUILD_COST => unlisted.clone(),
                    other => other,
                };
                if let Some((label, keyword, spelled)) = stat_cells.get(stat_idx) {
                    let mut key_buf = String::with_capacity(prefix.len() + spelled.len());
                    key_buf.push_str(&prefix);
                    key_buf.push_str(spelled);
                    let cells = vec![design_name.clone(), equipment.clone(), label.clone(), keyword.clone(), Cell::Value(value)];
                    rows.push(((country_slot, variant, stat), RowKey::new(key_buf), cells));
                } else {
                    let why = reason(&format!("The recording's executable stat table has no stat {stat}"));
                    let row_key = RowKey::new(format!("{prefix}{stat}"));
                    let cells = vec![design_name.clone(), equipment.clone(), Cell::Text(TextValue::NotRecorded(why.clone())), Cell::Text(TextValue::NotRecorded(why)), Cell::Value(value)];
                    rows.push(((country_slot, variant, stat), row_key, cells));
                }
            }
        }
        self.shown.set_sorted(rows);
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
