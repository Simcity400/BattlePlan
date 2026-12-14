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
    version: 2,
    title: "Equipment design stats",
    shape: Shape::Table,
    key: "Creator country tag, holder slot, variant id and stat keyword (TAG#slot/variant/keyword); one row for every stat of every country-created equipment design at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, VariantDefinitions or CountryLinks is not complete. A design whose creator has no recorded link or held tag is left out and counted in the population refusal. A value is not recorded, with its reason, when the capture withheld its VariantStats lane, VariantStats is not complete at the hour, or the recording was made before every design's stat cache was recorded, which it says; stat names come from the recording's executable stat table, and every stat is refused by name while that table is withheld",
};

const FIRST: usize = HOLDER_TABLES.len();
const DEFINITIONS: usize = FIRST;
const LEXICAL: usize = FIRST + 1;
const EXTRA: usize = FIRST + designs::INPUTS.len();
const STATS: usize = EXTRA + 1;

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
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(DesignStats::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const UNPLACED: &str = "Some equipment designs' stats could not be placed on a country at this hour";
const NO_CACHE: &str = "This design's stats were not recorded";
const EVERY_STAT: &str = "every stat of every design";
const WITHHELD: &str = "This stat was not recorded because it could not be checked against the game's own figure";
const NO_STATS_ROW: &str = "This design's stats were not recorded at this hour";
const UNREADABLE: &str = "This design could not be read from the recording";

struct Missing {
    withheld: Value,
    no_stats_row: Value,
    no_cache: Value,
    made_before: Value,
    unreadable: Value,
    no_design_state: Value,
    too_large: Value,
}

struct StatName {
    label: TextValue,
    keyword: TextValue,
}

fn stat_names(names: &Names, definitions: &Definitions) -> Vec<StatName> {
    definitions.equipment_stats()
        .map(|stat| match stat {
            Ok(Some(stat)) => {
                let label = match names.get(&stat.label_key) {
                    Ok(Some(text)) => known_text(&text),
                    Ok(None) => known_text(&stat.keyword),
                    Err(why) => TextValue::NotRecorded(reason(&why)),
                };
                StatName { label, keyword: known_text(&stat.keyword) }
            }
            Ok(None) => {
                let why = reason("This stat is not one the recording names");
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

struct StatCache {
    cells: Vec<(Cell, Cell, String)>,
    cache_stats: Vec<u32>,
    missing: Missing,
    unlisted: Value,
}

impl StatCache {
    fn build(names: &Names, definitions: &Definitions) -> Self {
        let cells: Vec<(Cell, Cell, String)> = stat_names(names, definitions)
            .into_iter()
            .enumerate()
            .map(|(idx, name)| {
                let spelled = match &name.keyword {
                    TextValue::Known(text) => text.as_str().to_owned(),
                    _ => idx.to_string(),
                };
                (Cell::Text(name.label), Cell::Text(name.keyword), spelled)
            })
            .collect();
        let cache_stats: Vec<u32> = VariantStatsRow::cache_stats_for(cells.len()).collect();
        let missing = Missing {
            withheld: Value::NotRecorded(reason(WITHHELD)),
            no_stats_row: Value::NotRecorded(reason(NO_STATS_ROW)),
            no_cache: Value::NotRecorded(reason(NO_CACHE)),
            made_before: Value::NotRecorded(reason(&widget_data::missing::made_before(EVERY_STAT))),
            unreadable: Value::NotRecorded(reason(UNREADABLE)),
            no_design_state: Value::NotRecorded(reason(&format!("{NO_CACHE}: its design state was not recorded at this hour"))),
            too_large: Value::NotRecorded(reason("The value is too large to show")),
        };
        let unlisted = Value::NotApplicable(reason(UNLISTED));
        Self { cells, cache_stats, missing, unlisted }
    }
}

pub struct DesignStats {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    stats_cache: Option<StatCache>,
    creator_col: usize,
    equipment_col: usize,
    design_col: usize,
    lane_cols: [usize; 10],
    literal_col: usize,
    variant_owner: HashMap<u64, u32>,
    unplaced: BTreeSet<u64>,
    shown: Shown<(u32, u64, u32)>,
    refused: bool,
}

impl DesignStats {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            stats_cache: None,
            creator_col: fold::column(TableId::VariantDefinitions, "creator_link"),
            equipment_col: fold::column(TableId::VariantDefinitions, "equipment_token"),
            design_col: fold::column(TableId::VariantDefinitions, "design"),
            lane_cols: LANE_FIELDS.map(|field| fold::column(TableId::VariantStats, field)),
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            variant_owner: HashMap::new(),
            unplaced: BTreeSet::new(),
            shown: Shown::full(table_columns()),
            refused: true,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.designs.forget();
        self.variant_owner.clear();
        self.unplaced.clear();
        self.refused = true;
    }

    fn fill_values(
        &self,
        extra: &In<'_>,
        stats: &In<'_>,
        variant: u64,
        cache_stats: &[u32],
        missing: &Missing,
        out: &mut [Value],
    ) {
        let key = u128::from(variant);
        let lanes = if stats.complete() { Ok(stats.find(key)) } else { Err(stats.refusal()) };
        match lanes {
            Ok(Some(slot)) => {
                for (lane, &stat) in VariantStatsRow::LANE_STATS.iter().enumerate() {
                    out[stat as usize] = stats.number(self.lane_cols[lane], slot).map_or_else(|| missing.withheld.clone(), |raw| fixed_with(raw, &missing.too_large));
                }
            }
            Ok(None) => {
                for &stat in &VariantStatsRow::LANE_STATS {
                    out[stat as usize] = missing.no_stats_row.clone();
                }
            }
            Err(why) => {
                let refused = Value::NotRecorded(reason(&why));
                for &stat in &VariantStatsRow::LANE_STATS {
                    out[stat as usize] = refused.clone();
                }
            }
        }
        let design = extra.find(key).and_then(|slot| extra.opaque::<Recorded<VariantDesignState>>(self.design_col, slot));
        let (cache, uncached) = match &design {
            Some(Ok(Recorded::Value(state))) if !state.stat_cache.is_empty() => (Some(&state.stat_cache), &missing.no_cache),
            Some(Ok(Recorded::Value(_))) => (None, &missing.made_before),
            Some(Err(_)) => (None, &missing.unreadable),
            Some(Ok(Recorded::NotRecorded)) | None => (None, &missing.no_design_state),
        };
        for &stat in cache_stats {
            out[stat as usize] = uncached.clone();
        }
        for entry in cache.into_iter().flatten() {
            let idx = entry.index as usize;
            if idx < out.len() && !VariantStatsRow::LANE_STATS.contains(&entry.index) {
                out[idx] = fixed_with(entry.value, &missing.too_large);
            }
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let stats = at.input(STATS);
        let lexical = at.input(LEXICAL);
        if self.stats_cache.is_none() {
            self.stats_cache = Some(StatCache::build(&self.names, &self.definitions));
        }
        let stat_count = self.stats_cache.as_ref().map_or(0, |c| c.cells.len());
        let mut equip_cache: HashMap<u32, Cell> = HashMap::new();
        let mut ordered: Vec<(u32, u64, u32)> = Vec::new();
        self.unplaced.clear();
        self.variant_owner.clear();
        for (slot_row, key) in definitions.rows() {
            let variant = key as u64;
            let creator = definitions.number(self.creator_col, slot_row).unwrap_or(0) as u32;
            if creator == 0 {
                continue;
            }
            let Ok(country_slot) = self.designs.slot(at, creator) else {
                self.unplaced.insert(variant);
                continue;
            };
            if holders.country(country_slot).is_none() {
                self.unplaced.insert(variant);
                continue;
            }
            self.variant_owner.insert(variant, country_slot);
            ordered.push((country_slot, variant, slot_row));
        }
        ordered.sort_unstable_by_key(|&(country_slot, variant, _)| (country_slot, variant));
        let mut vals = vec![Value::Zero; stat_count];
        self.shown.clear();
        let mut rows: Vec<((u32, u64, u32), RowKey, Vec<Cell>)> = Vec::with_capacity(ordered.len() * stat_count);
        for (country_slot, variant, slot_row) in ordered {
            let Some(country) = holders.country(country_slot) else { continue };
            let design_name = Cell::Text(self.designs.design_name(at, holders, variant));
            let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
            let equipment = equip_cache
                .entry(token_id)
                .or_insert_with(|| Cell::Text(equipment_type(&self.names, &lexical, self.literal_col, token_id)))
                .clone();
            let prefix = format!("{}/{variant}/", country.key.as_str());
            let sc = self.stats_cache.as_ref().expect("stat cache initialised");
            self.fill_values(&extra, &stats, variant, &sc.cache_stats, &sc.missing, &mut vals);
            for (stat_idx, (val, (label, keyword, spelled))) in vals.iter_mut().zip(&sc.cells).enumerate() {
                let stat = stat_idx as u32;
                let raw = std::mem::replace(val, Value::Zero);
                let value = match raw {
                    Value::Zero if stat != BUILD_COST => sc.unlisted.clone(),
                    other => other,
                };
                let mut key_buf = String::with_capacity(prefix.len() + spelled.len());
                key_buf.push_str(&prefix);
                key_buf.push_str(spelled);
                let cells = vec![design_name.clone(), equipment.clone(), label.clone(), keyword.clone(), Cell::Value(value)];
                rows.push(((country_slot, variant, stat), RowKey::new(key_buf), cells));
            }
        }
        self.shown.set_sorted(rows);
        self.update_population(holders);
    }

    fn update_variants(&mut self, at: &Hour<'_>, dirty: &BTreeSet<u64>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let stats = at.input(STATS);
        let lexical = at.input(LEXICAL);
        if self.stats_cache.is_none() {
            self.stats_cache = Some(StatCache::build(&self.names, &self.definitions));
        }
        let stat_count = self.stats_cache.as_ref().map_or(0, |c| c.cells.len());
        let mut equip_cache: HashMap<u32, Cell> = HashMap::new();
        let mut vals = vec![Value::Zero; stat_count];
        for &variant in dirty {
            self.unplaced.remove(&variant);
            let placed = definitions.find(u128::from(variant)).and_then(|slot_row| {
                let creator = definitions.number(self.creator_col, slot_row).unwrap_or(0) as u32;
                if creator == 0 {
                    return Some(None);
                }
                match self.designs.slot(at, creator) {
                    Ok(country_slot) if holders.country(country_slot).is_some() => Some(Some((country_slot, slot_row))),
                    _ => {
                        self.unplaced.insert(variant);
                        Some(None)
                    }
                }
            });
            match placed.flatten() {
                Some((country_slot, slot_row)) => {
                    if let Some(&old_slot) = self.variant_owner.get(&variant)
                        && old_slot != country_slot
                    {
                        for stat in 0..stat_count as u32 {
                            self.shown.remove((old_slot, variant, stat));
                        }
                    }
                    self.variant_owner.insert(variant, country_slot);
                    let Some(country) = holders.country(country_slot) else { continue };
                    let design_name = Cell::Text(self.designs.design_name(at, holders, variant));
                    let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
                    let equipment = equip_cache
                        .entry(token_id)
                        .or_insert_with(|| Cell::Text(equipment_type(&self.names, &lexical, self.literal_col, token_id)))
                        .clone();
                    let prefix = format!("{}/{variant}/", country.key.as_str());
                    let sc = self.stats_cache.as_ref().expect("stat cache initialised");
                    self.fill_values(&extra, &stats, variant, &sc.cache_stats, &sc.missing, &mut vals);
                    for (stat_idx, (val, (label, keyword, spelled))) in vals.iter_mut().zip(&sc.cells).enumerate() {
                        let stat = stat_idx as u32;
                        let raw = std::mem::replace(val, Value::Zero);
                        let value = match raw {
                            Value::Zero if stat != BUILD_COST => sc.unlisted.clone(),
                            other => other,
                        };
                        let mut key_buf = String::with_capacity(prefix.len() + spelled.len());
                        key_buf.push_str(&prefix);
                        key_buf.push_str(spelled);
                        let cells = vec![design_name.clone(), equipment.clone(), label.clone(), keyword.clone(), Cell::Value(value)];
                        self.shown.set((country_slot, variant, stat), RowKey::new(key_buf), cells);
                    }
                }
                None => {
                    if let Some(old_slot) = self.variant_owner.remove(&variant) {
                        for stat in 0..stat_count as u32 {
                            self.shown.remove((old_slot, variant, stat));
                        }
                    }
                }
            }
        }
        self.update_population(holders);
    }

    fn update_population(&mut self, holders: &dataset::fold::Holders) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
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
        for input in [DEFINITIONS, FIRST + 3] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal();
                return self.refuse(&why);
            }
        }
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let stats = at.input(STATS);
        let lexical = at.input(LEXICAL);
        let full = self.refused
            || at.fresh
            || holders.whole()
            || changed.all
            || definitions.whole
            || definitions.moved
            || extra.whole
            || extra.moved
            || stats.whole
            || stats.moved
            || stirred(&lexical)
            || stirred(&at.input(FIRST + 3));
        if full {
            if self.refused {
                self.shown.refuse(None);
                self.refused = false;
            }
            return self.rebuild(at);
        }
        let mut dirty: BTreeSet<u64> = changed.variants.iter().copied().collect();
        if !holders.changed().is_empty() {
            let changed_slots = holders.changed();
            for (&variant, &owner) in &self.variant_owner {
                if changed_slots.contains(&owner) {
                    dirty.insert(variant);
                }
            }
            dirty.extend(self.unplaced.iter().copied());
        }
        for input in [&definitions, &extra, &stats] {
            if !input.quiet() {
                dirty.extend(input.touched().into_iter().map(|(_, k)| k as u64));
                dirty.extend(input.deleted().iter().map(|&(_, k)| k as u64));
            }
        }
        if dirty.is_empty() {
            return;
        }
        if dirty.len().saturating_mul(8) >= self.variant_owner.len().max(32) {
            return self.rebuild(at);
        }
        self.update_variants(at, &dirty);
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

    fn retained_bytes(&self) -> usize {
        self.shown
            .memory_bytes()
            .saturating_add(self.designs.memory_bytes())
            .saturating_add(self.variant_owner.capacity().saturating_mul(std::mem::size_of::<u64>() + std::mem::size_of::<u32>() + 1))
            .saturating_add(self.unplaced.len().saturating_mul(std::mem::size_of::<u64>()))
    }

    fn pure_snapshot(&self) -> bool {
        true
    }
}
