use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Scripted, Shape, Shown, State};
use replay_data::rows::{Recorded, TableId, VariantDesignState};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::format::{NumberFormat, Percent};
use widget_data::{Art, Fixed, Format, Reason, TextValue, Value};

use crate::organisations::{OrgColumns, known_text, lookup_organisation, spell_token, stirred};

pub const DESIGN_NAME: ColumnSpec = ColumnSpec::new(NAME.key, CellKind::Text, "The design's name at the hour, from the recording's own design definitions and localisation, or not recorded naming why");
pub const DESIGN_ART: ColumnSpec = ColumnSpec::new(ART.key, CellKind::Art, "The design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools; a named placeholder when no picture matches");
pub const EQUIPMENT: ColumnSpec = ColumnSpec::new("equipment", CellKind::Text, "The design's underlying equipment type name from LexicalTokens and recorded localisation").label("Equipment");
pub const CURRENT: &str = "Current";
pub const STATE: ColumnSpec = ColumnSpec::new("state", CellKind::Text, "Whether the design is Current or Obsolete at this hour (VariantDefinitions.obsolete)").label("State");
pub const CUSTOMISABLE: ColumnSpec = ColumnSpec::new("customisable", CellKind::Value, "One when the game lets the design be customised: the recording holds module (VariantModules) or upgrade (VariantUpgrades) rows for it; zero when it holds neither").label("Customisable");
pub const COST: ColumnSpec = ColumnSpec::new("cost", CellKind::Value, "The design's production cost in IC with its design company's bonuses, as the game caches it (VariantStats build cost)").label("Cost").unit("IC").decimals(2);
pub const RELIABILITY: ColumnSpec = ColumnSpec::new("reliability", CellKind::Value, "The design's reliability as the game caches it (VariantStats reliability), a fraction").label("Reliability");
pub const MIO: ColumnSpec = ColumnSpec::new("mio", CellKind::Text, "The design company that built the design (VariantStats.organisation), named as production.organisations names it; not applicable when no design company built it, not recorded with the reason when the design's stats or the organisation are not recorded").label("Design Company");
pub const MIO_ART: ColumnSpec = ColumnSpec::new("mio-art", CellKind::Art, "The design company's icon as production.organisations draws it; empty when no design company built the design or its icon is not known");
pub const SPEED: ColumnSpec = ColumnSpec::new("speed", CellKind::Value, "The design's maximum speed as the game caches it: km/h for land and air equipment (VariantStats maximum speed), knots for a ship (its naval speed in the design's own stat cache, as the production screen's design tooltip gives it); not recorded naming why when the recording was made before every design's stat cache was recorded").label("Speed");

pub const UNLISTED: &str = "The game's production tooltip does not list this stat for the design: its value is zero";

pub fn as_listed(value: Value) -> Value {
    match value {
        Value::Zero => Value::NotApplicable(reason(UNLISTED)),
        other => other,
    }
}

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country that created the design, as world.countries shows it").label("Country");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "The flag of the country that created the design, as world.countries draws it");

const COLUMNS: [ColumnSpec; 16] = [DESIGN_NAME, DESIGN_ART, EQUIPMENT, dataset::categories::FACTORY, dataset::categories::CATEGORY, dataset::categories::CATEGORY_ART, dataset::categories::CATEGORY_KEY, STATE, CUSTOMISABLE, COST, RELIABILITY, SPEED, MIO, MIO_ART, COUNTRY, FLAG];

pub static DESIGNS: Descriptor = Descriptor {
    name: "production.designs",
    version: 3,
    title: "Equipment designs",
    shape: Shape::Table,
    key: "Creator country tag, holder slot and variant id (TAG#slot/variant); one row for every country-created equipment design at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, VariantDefinitions or CountryLinks is not complete. A design whose creator has no recorded link or held tag is left out and counted in the population refusal; generic template definitions with no creator are omitted. Design and equipment type names come from dataset::designs, LexicalTokens and the recording's localisation; each icon is the design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools over the creator's recorded ruling party, culture, faction and capital continent; a named placeholder when no picture matches or a fact is not recorded",
};

const FIRST: usize = HOLDER_TABLES.len();
const DEFINITIONS: usize = FIRST;
const LEXICAL: usize = FIRST + 1;
const EXTRA: usize = FIRST + designs::INPUTS.len();

const EXTRA_FIELDS: [&str; 2] = ["obsolete", "design"];
const STATS: usize = EXTRA + 1;
const MODULES: usize = EXTRA + 2;
const UPGRADES: usize = EXTRA + 3;
const ORGS: usize = EXTRA + 4;
const LINKS: usize = FIRST + 3;
const STAT_FIELDS: [&str; 4] = ["values[9]", "values[5]", "values[4]", "organisation"];
const ORG_FIELDS: [&str; 4] = ["owner", "token", "name", "icon"];
const NO_MIO: &str = "No design company built this design";
const NO_STATS_ROW: &str = "This design's stats and design company were not recorded at this hour";
const NOT_CACHED: &str = "The game held no value of this stat for this design at this hour";
const SHIP_SPEED: &str = "naval_speed";
const SHIP_SPEEDS: &str = "ship speeds";
const SPEED_LANE: usize = 2;

const INPUTS: [Input; 19] = [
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
    Input { table: TableId::VariantDefinitions, columns: &EXTRA_FIELDS, keyed: true },
    Input { table: TableId::VariantStats, columns: &STAT_FIELDS, keyed: true },
    Input { table: TableId::VariantModules, columns: &[], keyed: true },
    Input { table: TableId::VariantUpgrades, columns: &[], keyed: true },
    Input { table: TableId::IndustrialOrganisations, columns: &ORG_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &DESIGNS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(EquipmentDesigns::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.scripted)), facts, DATASET.inputs),
};

const COUNTRY_FLAG: usize = 2;
const COUNTRY_TAG: usize = 3;
const TYPE_MISSING: &str = "Equipment type not recorded";
const UNPLACED: &str = "Some equipment designs could not be placed on a country at this hour";

pub(crate) fn equipment_type(names: &Names, lexical: &In<'_>, literal_col: usize, token_id: u32) -> TextValue {
    if token_id == 0 {
        return TextValue::NotRecorded(reason(TYPE_MISSING));
    }
    match spell_token(lexical, literal_col, token_id) {
        Ok(Some(spelled)) => names.text(&spelled),
        Ok(None) => TextValue::NotRecorded(reason("This equipment type's name was not recorded")),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    }
}

fn table_columns() -> Vec<Column> {
    let percent = Format::Number(NumberFormat::new(1).percent(Percent::Fraction));
    COLUMNS
        .iter()
        .map(|spec| match spec.key {
            "cost" => Column::new(spec.key, spec.label).format(Format::Amount),
            "reliability" => Column::new(spec.key, spec.label).format(percent.clone()),
            "speed" => Column::new(spec.key, spec.label).format(Format::Decimal1),
            "customisable" => Column::new(spec.key, spec.label).format(Format::Integer),
            _ => Column::new(spec.key, spec.label),
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
struct KeyHasher(u64);

impl std::hash::Hasher for KeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_u128(&mut self, i: u128) {
        self.write_u64(i as u64);
        self.write_u64((i >> 64) as u64);
    }
}

#[derive(Clone, Copy, Default)]
struct KeyHash;

impl std::hash::BuildHasher for KeyHash {
    type Hasher = KeyHasher;
    #[inline]
    fn build_hasher(&self) -> KeyHasher {
        KeyHasher(0)
    }
}

#[derive(Default)]
struct CustomisableKeys {
    keys: HashSet<u128, KeyHash>,
    counts: HashMap<u64, u32, KeyHash>,
}

impl CustomisableKeys {
    fn from_input(input: &In<'_>, variants_only: bool) -> Self {
        let rows = input.rows();
        if variants_only {
            let mut counts: HashMap<u64, u32, KeyHash> =
                HashMap::with_capacity_and_hasher(rows.len() / 4, KeyHash);
            let mut last_v = u64::MAX;
            for (_, key) in rows {
                let v = (key >> 32) as u64;
                if v != last_v {
                    last_v = v;
                    counts.insert(v, 1);
                }
            }
            return Self { keys: HashSet::with_hasher(KeyHash), counts };
        }
        let mut keys: HashSet<u128, KeyHash> =
            HashSet::with_capacity_and_hasher(rows.len(), KeyHash);
        let mut counts: HashMap<u64, u32, KeyHash> =
            HashMap::with_capacity_and_hasher(rows.len() / 4, KeyHash);
        for (_, key) in rows {
            if keys.insert(key) {
                *counts.entry((key >> 32) as u64).or_insert(0) += 1;
            }
        }
        Self { keys, counts }
    }

    fn contains_variant(&self, variant: u64) -> bool {
        self.counts.contains_key(&variant)
    }

    fn clear(&mut self) {
        self.keys.clear();
        self.counts.clear();
    }

    fn apply_keys(
        &mut self,
        deleted: impl IntoIterator<Item = u128>,
        touched: impl IntoIterator<Item = u128>,
        dirty: &mut BTreeSet<u64>,
    ) {
        for key in deleted {
            if self.keys.remove(&key) {
                let variant = (key >> 32) as u64;
                if let Some(count) = self.counts.get_mut(&variant) {
                    *count -= 1;
                    if *count == 0 {
                        self.counts.remove(&variant);
                        dirty.insert(variant);
                    }
                }
            }
        }
        for key in touched {
            if self.keys.insert(key) {
                let variant = (key >> 32) as u64;
                let count = self.counts.entry(variant).or_insert(0);
                if *count == 0 {
                    dirty.insert(variant);
                }
                *count += 1;
            }
        }
    }

    fn apply_deltas(&mut self, input: &In<'_>, dirty: &mut BTreeSet<u64>) {
        if input.quiet() {
            return;
        }
        self.apply_keys(
            input.deleted().iter().map(|&(_, key)| key),
            input.touched().into_iter().map(|(_, key)| key),
            dirty,
        );
    }

    fn memory_bytes(&self) -> usize {
        self.keys.capacity().saturating_mul(std::mem::size_of::<u128>() + 1)
            .saturating_add(self.counts.capacity().saturating_mul(std::mem::size_of::<u64>() + std::mem::size_of::<u32>() + 1))
    }
}

fn ship_speed_at(extra: &In<'_>, design_col: usize, slot: Option<u32>, index: &Result<u32, String>) -> Value {
    let index = match index {
        Ok(index) => *index,
        Err(why) => return Value::NotRecorded(reason(why)),
    };
    match slot.and_then(|slot| extra.opaque::<Recorded<VariantDesignState>>(design_col, slot)) {
        Some(Ok(Recorded::Value(state))) if state.stat_cache.is_empty() => Value::NotRecorded(reason(&widget_data::missing::made_before(SHIP_SPEEDS))),
        Some(Ok(Recorded::Value(state))) => match state.stat_cache.iter().find(|entry| entry.index == index) {
            Some(entry) => Fixed::from_i64(entry.value, 5).map_or_else(|_| Value::NotRecorded(reason(NOT_CACHED)), Value::known),
            None => Value::NotRecorded(reason(NOT_CACHED)),
        },
        Some(Err(_)) => Value::NotRecorded(reason("This design could not be read from the recording")),
        Some(Ok(Recorded::NotRecorded)) | None => Value::NotRecorded(reason("This design's speed was not recorded at this hour")),
    }
}

fn ship_speed(extra: &In<'_>, design_col: usize, key: u128, index: &Result<u32, String>) -> Value {
    ship_speed_at(extra, design_col, extra.find(key), index)
}

fn stat_value_at(stats: &In<'_>, column: usize, slot: Option<u32>, refusal: Option<&Reason>) -> Value {
    if let Some(why) = refusal {
        return Value::NotRecorded(why.clone());
    }
    match slot.and_then(|slot| stats.number(column, slot)) {
        Some(raw) => Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason(NOT_CACHED)), Value::known),
        None => Value::NotRecorded(reason(NOT_CACHED)),
    }
}

fn stat_value(stats: &In<'_>, column: usize, variant: u64) -> Value {
    if !stats.complete() {
        return Value::NotRecorded(reason(&stats.refusal()));
    }
    stat_value_at(stats, column, stats.find(u128::from(variant)), None)
}

fn hash_mix(h1: &mut u64, h2: &mut u64, v: u64) {
    *h1 = h1.rotate_left(5).wrapping_add(v).wrapping_mul(0x517cc1b727220a95);
    *h2 = h2.wrapping_mul(0x9e3779b97f4a7c15) ^ v.rotate_right(13);
}

fn hash_bytes_128(h1: &mut u64, h2: &mut u64, bytes: &[u8]) {
    hash_mix(h1, h2, bytes.len() as u64);
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        hash_mix(h1, h2, u64::from_le_bytes(chunk.try_into().unwrap()));
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut tail = [0u8; 8];
        tail[..rem.len()].copy_from_slice(rem);
        hash_mix(h1, h2, u64::from_le_bytes(tail));
    }
}

fn hash_opt_i64(h1: &mut u64, h2: &mut u64, v: Option<i64>) {
    match v {
        Some(n) => {
            hash_mix(h1, h2, 1);
            hash_mix(h1, h2, n as u64);
        }
        None => hash_mix(h1, h2, 0xdead_beef_cafe_babe),
    }
}

fn hash_cell(h1: &mut u64, h2: &mut u64, cell: &Cell) {
    match cell {
        Cell::Empty => hash_mix(h1, h2, 0),
        Cell::Text(TextValue::Known(t)) => {
            hash_mix(h1, h2, 1);
            hash_bytes_128(h1, h2, t.as_str().as_bytes());
        }
        Cell::Text(TextValue::NotRecorded(r)) => {
            hash_mix(h1, h2, 2);
            hash_bytes_128(h1, h2, r.as_str().as_bytes());
        }
        Cell::Text(TextValue::NotApplicable(r)) => {
            hash_mix(h1, h2, 3);
            hash_bytes_128(h1, h2, r.as_str().as_bytes());
        }
        Cell::Text(other) => {
            hash_mix(h1, h2, 9);
            let s = format!("{other:?}");
            hash_bytes_128(h1, h2, s.as_bytes());
        }
        Cell::Art(art) => {
            hash_mix(h1, h2, 4);
            let s = format!("{art:?}");
            hash_bytes_128(h1, h2, s.as_bytes());
        }
        Cell::Value(v) => {
            hash_mix(h1, h2, 5);
            let s = format!("{v:?}");
            hash_bytes_128(h1, h2, s.as_bytes());
        }
        Cell::Key(k) => {
            hash_mix(h1, h2, 6);
            hash_bytes_128(h1, h2, k.as_str().as_bytes());
        }
        Cell::Paint(p) => {
            hash_mix(h1, h2, 7);
            let s = format!("{p:?}");
            hash_bytes_128(h1, h2, s.as_bytes());
        }
        Cell::Int(n) => {
            hash_mix(h1, h2, 8);
            hash_mix(h1, h2, *n as u64);
        }
        Cell::List(items) => {
            hash_mix(h1, h2, 9);
            hash_mix(h1, h2, items.len() as u64);
            for item in items.iter() {
                let s = format!("{item:?}");
                hash_bytes_128(h1, h2, s.as_bytes());
            }
        }
    }
}

pub struct EquipmentDesigns {
    names: Arc<Names>,
    designs: Designs,
    creator_col: usize,
    equipment_col: usize,
    obsolete_col: usize,
    design_col: usize,
    ship_speed: Option<Result<u32, String>>,
    literal_col: usize,
    stat_cols: [usize; 3],
    organisation_col: usize,
    link_col: usize,
    org_cols: OrgColumns,
    definitions: Arc<dataset::definitions::Definitions>,
    scripted: Arc<Scripted>,
    variant_owner: HashMap<u64, u32>,
    row_sigs: HashMap<u64, (u32, u128), KeyHash>,
    last_org_cache: HashMap<u64, (TextValue, Option<Art>, bool), KeyHash>,
    last_stats_complete: bool,
    last_customised_err: Option<String>,
    unplaced: BTreeSet<u64>,
    scripted_variants: BTreeSet<u64>,
    last_hour: Option<i32>,
    module_keys: CustomisableKeys,
    upgrade_keys: CustomisableKeys,
    customised_err: Option<String>,
    shown: Shown<(u32, u64)>,
    refused: bool,
}

impl EquipmentDesigns {
    fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>, scripted: Arc<Scripted>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            definitions,
            scripted,
            organisation_col: fold::column(TableId::VariantStats, "organisation"),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            org_cols: OrgColumns::new(),
            names,
            creator_col: fold::column(TableId::VariantDefinitions, "creator_link"),
            equipment_col: fold::column(TableId::VariantDefinitions, "equipment_token"),
            obsolete_col: fold::column(TableId::VariantDefinitions, "obsolete"),
            design_col: fold::column(TableId::VariantDefinitions, "design"),
            ship_speed: None,
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            stat_cols: [STAT_FIELDS[0], STAT_FIELDS[1], STAT_FIELDS[2]].map(|field| fold::column(TableId::VariantStats, field)),
            variant_owner: HashMap::new(),
            row_sigs: HashMap::with_hasher(KeyHash),
            last_org_cache: HashMap::with_hasher(KeyHash),
            last_stats_complete: false,
            last_customised_err: None,
            unplaced: BTreeSet::new(),
            scripted_variants: BTreeSet::new(),
            last_hour: None,
            module_keys: CustomisableKeys::default(),
            upgrade_keys: CustomisableKeys::default(),
            customised_err: None,
            shown: Shown::full(table_columns()),
            refused: true,
        }
    }

    fn speed_index(&mut self) -> Result<u32, String> {
        let definitions = &self.definitions;
        self.ship_speed
            .get_or_insert_with(|| {
                definitions.equipment_stats().enumerate()
                    .find_map(|(index, stat)| match stat {
                        Ok(Some(stat)) if stat.keyword == SHIP_SPEED => Some(Ok(index as u32)),
                        Ok(_) => None,
                        Err(why) => Some(Err(why)),
                    })
                    .unwrap_or_else(|| Err("This recording's stat table names no ship speed".to_owned()))
            })
            .clone()
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.designs.forget();
        self.variant_owner.clear();
        self.row_sigs.clear();
        self.last_org_cache.clear();
        self.unplaced.clear();
        self.scripted_variants.clear();
        self.last_hour = None;
        self.module_keys.clear();
        self.upgrade_keys.clear();
        self.customised_err = None;
        self.refused = true;
    }

    #[expect(clippy::too_many_arguments, reason = "building one design row needs the hour's inputs, cached lookups and speed index")]
    fn build_row(
        &mut self,
        at: &Hour<'_>,
        definitions: &In<'_>,
        extra: &In<'_>,
        lexical: &In<'_>,
        stats: &In<'_>,
        orgs: &In<'_>,
        links: &In<'_>,
        speed_index: &Result<u32, String>,
        equip_cache: &mut HashMap<u32, TextValue, KeyHash>,
        org_cache: &mut HashMap<u64, (TextValue, Option<Art>, bool), KeyHash>,
        country_slot: u32,
        variant: u64,
        slot_row: u32,
    ) -> Option<(RowKey, Vec<Cell>)> {
        let holders = at.holders();
        let country = holders.country(country_slot)?;
        let key = u128::from(variant);
        let design = self.designs.design(at, holders, variant);
        let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
        let equipment = equip_cache
            .entry(token_id)
            .or_insert_with(|| equipment_type(&self.names, lexical, self.literal_col, token_id))
            .clone();
        let obsolete = extra.find(key).and_then(|s| extra.number(self.obsolete_col, s)).is_some_and(|v| v != 0);
        let state = known_text(if obsolete { "Obsolete" } else { CURRENT });
        let row_key = RowKey::new(format!("{}/{variant}", country.key.as_str()));
        let mut cells = vec![design.name_cell(), design.art_cell(), Cell::Text(equipment)];
        cells.extend(design.category_cells(&self.names));
        cells.push(Cell::Text(state));
        cells.push(Cell::Value(match &self.customised_err {
            None => {
                let has = self.module_keys.contains_variant(variant) || self.upgrade_keys.contains_variant(variant);
                Value::known(Fixed::integer(i128::from(has)))
            }
            Some(why) => Value::NotRecorded(reason(why)),
        }));
        let ship = matches!(design.category, Ok(Some(category)) if category.factory() == dataset::categories::Factory::Dockyards);
        for (lane, column) in self.stat_cols.into_iter().enumerate() {
            cells.push(Cell::Value(if ship && lane == SPEED_LANE { ship_speed(extra, self.design_col, key, speed_index) } else { stat_value(stats, column, variant) }));
        }
        let organisation = if stats.complete() { stats.find(key).map(|slot| stats.number(self.organisation_col, slot).unwrap_or(0) as u64) } else { None };
        let (mio, mio_art, mio_scripted) = match organisation {
            None if !stats.complete() => (TextValue::NotRecorded(reason(&stats.refusal())), None, false),
            None => (TextValue::NotRecorded(reason(NO_STATS_ROW)), None, false),
            Some(0) => (TextValue::NotApplicable(reason(NO_MIO)), None, false),
            Some(id) => org_cache
                .entry(id)
                .or_insert_with(|| {
                    let found = lookup_organisation(&self.names, &self.definitions, (&self.scripted, at.hour), holders, links, self.link_col, lexical, self.literal_col, orgs, &self.org_cols, id);
                    (found.name, found.art, found.scripted)
                })
                .clone(),
        };
        if mio_scripted {
            self.scripted_variants.insert(variant);
        } else {
            self.scripted_variants.remove(&variant);
        }
        cells.push(Cell::Text(mio));
        cells.push(mio_art.map_or(Cell::Empty, Cell::Art));
        cells.push(country.cells[COUNTRY_TAG].clone());
        cells.push(country.cells[COUNTRY_FLAG].clone());
        Some((row_key, cells))
    }

    fn update_population(&mut self, holders: &dataset::fold::Holders) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        self.rebuild_with_dirty_slots(at, None);
    }

    fn rebuild_with_dirty_slots(&mut self, at: &Hour<'_>, dirty_design_slots: Option<std::collections::HashSet<u32>>) {
        let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let lexical = at.input(LEXICAL);
        let stats = at.input(STATS);
        let (orgs, links) = (at.input(ORGS), at.input(LINKS));
        let (modules, upgrades) = (at.input(MODULES), at.input(UPGRADES));
        let mut equip_cache: HashMap<u32, TextValue, KeyHash> = HashMap::with_hasher(KeyHash);
        let mut org_cache: HashMap<u64, (TextValue, Option<Art>, bool), KeyHash> = HashMap::with_hasher(KeyHash);
        let prev_scripted = std::mem::take(&mut self.scripted_variants);
        self.variant_owner.clear();
        self.unplaced.clear();
        let variant_fields = *self.designs.variant_fields();
        let mut creator_slots: HashMap<u32, Result<u32, ()>, KeyHash> = HashMap::with_capacity_and_hasher(128, KeyHash);
        let mut country_sigs: HashMap<u32, u128, KeyHash> = HashMap::with_capacity_and_hasher(128, KeyHash);
        let mut token_sigs: HashMap<u32, u128, KeyHash> = HashMap::with_capacity_and_hasher(128, KeyHash);
        let mut origin_slots_map: HashMap<u32, Option<u32>, KeyHash> = HashMap::with_capacity_and_hasher(128, KeyHash);
        let next_customised_err = match (modules.complete(), upgrades.complete()) {
            (true, true) => None,
            (false, _) => Some(modules.refusal().to_string()),
            (_, false) => Some(upgrades.refusal().to_string()),
        };
        let stats_complete = stats.complete();
        let can_diff = !self.row_sigs.is_empty()
            && dirty_design_slots.is_some()
            && stats_complete == self.last_stats_complete
            && next_customised_err == self.last_customised_err
            && lexical.complete()
            && extra.complete();
        let defer_cust = !can_diff && next_customised_err.is_none();
        let (mod_up, speed_index, mut ordered) = std::thread::scope(|s| {
            let t_cust = (!defer_cust && next_customised_err.is_none()).then(|| {
                s.spawn(|| (CustomisableKeys::from_input(&modules, at.fresh), CustomisableKeys::from_input(&upgrades, at.fresh)))
            });
            let speed_index = self.speed_index();
            let def_rows = definitions.rows();
            let mut ordered: Vec<(u32, u64, u32)> = Vec::with_capacity(def_rows.len());
            for (slot_row, key) in def_rows {
                let variant = key as u64;
                let creator = definitions.number(self.creator_col, slot_row).unwrap_or(0) as u32;
                if creator == 0 {
                    continue;
                }
                let country_slot = match *creator_slots.entry(creator).or_insert_with(|| self.designs.slot(at, creator).map_err(|_| ())) {
                    Ok(slot) => slot,
                    Err(()) => {
                        self.unplaced.insert(variant);
                        continue;
                    }
                };
                if holders.country(country_slot).is_none() {
                    self.unplaced.insert(variant);
                    continue;
                }
                self.variant_owner.insert(variant, country_slot);
                ordered.push((country_slot, variant, slot_row));
                country_sigs.entry(country_slot).or_insert_with(|| {
                    let (mut h1, mut h2) = (0x510e527fade682d1u64, 0x9b05688c2b3e6c1fu64);
                    hash_mix(&mut h1, &mut h2, u64::from(country_slot));
                    if let Some(c) = holders.country(country_slot) {
                        hash_bytes_128(&mut h1, &mut h2, c.key.as_str().as_bytes());
                        hash_cell(&mut h1, &mut h2, &c.cells[COUNTRY_TAG]);
                        hash_cell(&mut h1, &mut h2, &c.cells[COUNTRY_FLAG]);
                    }
                    (u128::from(h1) << 64) | u128::from(h2)
                });
                let tok = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
                token_sigs.entry(tok).or_insert_with(|| {
                    let (mut th1, mut th2) = (0x1f83d9abfb41bd6bu64, 0x5be0cd19137e2179u64);
                    hash_mix(&mut th1, &mut th2, u64::from(tok));
                    if let Some(slot) = lexical.find(u128::from(tok)) {
                        if let Some(b) = lexical.text(self.literal_col, slot) {
                            hash_bytes_128(&mut th1, &mut th2, b);
                        }
                    }
                    (u128::from(th1) << 64) | u128::from(th2)
                });
                let origin_raw = definitions.number(variant_fields[2], slot_row).unwrap_or(0) as u32;
                if origin_raw != 0 {
                    origin_slots_map.entry(origin_raw).or_insert_with(|| {
                        (*creator_slots.entry(origin_raw).or_insert_with(|| self.designs.slot(at, origin_raw).map_err(|_| ()))).ok()
                    });
                }
            }
            (t_cust.map(|h| h.join().expect("customisable keys worker")), speed_index, ordered)
        });
        if !defer_cust {
            match (next_customised_err, mod_up) {
                (None, Some((mk, uk))) => {
                    self.module_keys = mk;
                    self.upgrade_keys = uk;
                    self.customised_err = None;
                }
                (Some(err), _) => {
                    self.module_keys.clear();
                    self.upgrade_keys.clear();
                    self.customised_err = Some(err);
                }
                _ => unreachable!(),
            }
        } else {
            self.customised_err = None;
        }
        let compute_sig = |country_slot: u32,
                           variant: u64,
                           slot_row: u32,
                           origin_slot: Option<u32>,
                           country_sigs: &HashMap<u32, u128, KeyHash>,
                           token_sigs: &HashMap<u32, u128, KeyHash>,
                           module_keys: &CustomisableKeys,
                           upgrade_keys: &CustomisableKeys,
                           stat_cols: &[usize; 3],
                           organisation_col: usize,
                           obsolete_col: usize,
                           design_col: usize,
                           equipment_col: usize|
         -> (u128, u64) {
            let csig = country_sigs.get(&country_slot).copied().unwrap_or(0);
            let (mut h1, mut h2) = ((csig >> 64) as u64, csig as u64);
            hash_mix(&mut h1, &mut h2, origin_slot.map_or(u64::MAX, u64::from));
            for &col in &variant_fields {
                if let Some(n) = definitions.number(col, slot_row) {
                    hash_mix(&mut h1, &mut h2, 11);
                    hash_mix(&mut h1, &mut h2, n as u64);
                } else if let Some(b) = definitions.text(col, slot_row) {
                    hash_mix(&mut h1, &mut h2, 12);
                    hash_bytes_128(&mut h1, &mut h2, b);
                } else {
                    hash_mix(&mut h1, &mut h2, 13);
                }
            }
            let tok = definitions.number(equipment_col, slot_row).unwrap_or(0) as u32;
            let tsig = token_sigs.get(&tok).copied().unwrap_or(0);
            hash_mix(&mut h1, &mut h2, (tsig >> 64) as u64);
            hash_mix(&mut h1, &mut h2, tsig as u64);
            let key = u128::from(variant);
            if let Some(es) = extra.find(key) {
                hash_opt_i64(&mut h1, &mut h2, extra.number(obsolete_col, es));
                match extra.text(design_col, es) {
                    Some(b) => {
                        hash_mix(&mut h1, &mut h2, 21);
                        hash_bytes_128(&mut h1, &mut h2, b);
                    }
                    None => hash_mix(&mut h1, &mut h2, 22),
                }
            } else {
                hash_mix(&mut h1, &mut h2, 23);
            }
            let custom = module_keys.contains_variant(variant) || upgrade_keys.contains_variant(variant);
            hash_mix(&mut h1, &mut h2, u64::from(custom));
            let mut org_id = 0u64;
            if stats_complete {
                if let Some(ss) = stats.find(key) {
                    hash_mix(&mut h1, &mut h2, 31);
                    for &col in stat_cols {
                        hash_opt_i64(&mut h1, &mut h2, stats.number(col, ss));
                    }
                    org_id = stats.number(organisation_col, ss).unwrap_or(0) as u64;
                    hash_mix(&mut h1, &mut h2, org_id);
                } else {
                    hash_mix(&mut h1, &mut h2, 32);
                }
            } else {
                hash_mix(&mut h1, &mut h2, 33);
            }
            ((u128::from(h1) << 64) | u128::from(h2), org_id)
        };

        let mut sigs_populated = false;
        if can_diff {
            let dirty_slots_set = dirty_design_slots.as_ref().expect("checked above");
            let unique_orgs: Vec<u64> = if stats_complete {
                let mut ids: Vec<u64> = Vec::new();
                for (slot, _) in stats.rows() {
                    let id = stats.number(self.organisation_col, slot).unwrap_or(0) as u64;
                    if id != 0 {
                        ids.push(id);
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            } else {
                Vec::new()
            };
            let mut dirty_orgs: HashSet<u64, KeyHash> = HashSet::with_hasher(KeyHash);
            let org_entries: Vec<(u64, (TextValue, Option<Art>, bool))> = if unique_orgs.len() >= 64 {
                let names_ref = &self.names;
                let definitions_ref = &self.definitions;
                let scripted_ref = &self.scripted;
                let links_ref = &links;
                let link_col = self.link_col;
                let lexical_ref = &lexical;
                let literal_col = self.literal_col;
                let orgs_ref = &orgs;
                let org_cols = &self.org_cols;
                let hour = at.hour;
                let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4).min(unique_orgs.len());
                let chunk = unique_orgs.len().div_ceil(threads);
                std::thread::scope(|scope| {
                    let handles: Vec<_> = unique_orgs
                        .chunks(chunk)
                        .map(|slice| {
                            scope.spawn(move || {
                                slice
                                    .iter()
                                    .map(|&id| {
                                        let found = lookup_organisation(names_ref, definitions_ref, (scripted_ref, hour), holders, links_ref, link_col, lexical_ref, literal_col, orgs_ref, org_cols, id);
                                        (id, (found.name, found.art, found.scripted))
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .collect();
                    let mut all = Vec::with_capacity(unique_orgs.len());
                    for h in handles {
                        all.extend(h.join().unwrap_or_default());
                    }
                    all
                })
            } else {
                unique_orgs
                    .iter()
                    .map(|&id| {
                        let found = lookup_organisation(
                            &self.names,
                            &self.definitions,
                            (&self.scripted, at.hour),
                            holders,
                            &links,
                            self.link_col,
                            &lexical,
                            self.literal_col,
                            &orgs,
                            &self.org_cols,
                            id,
                        );
                        (id, (found.name, found.art, found.scripted))
                    })
                    .collect()
            };
            for (id, entry) in org_entries {
                if self.last_org_cache.get(&id) != Some(&entry) {
                    dirty_orgs.insert(id);
                }
                org_cache.insert(id, entry);
            }
            let hour_changed = self.last_hour != Some(at.hour);
            let mut old_sigs = std::mem::take(&mut self.row_sigs);
            let mut new_sigs: HashMap<u64, (u32, u128), KeyHash> = HashMap::with_capacity_and_hasher(ordered.len(), KeyHash);
            let mut dirty_items: Vec<(Option<u32>, u32, u64, u32)> = Vec::new();
            let sig_entries: Vec<(u32, u64, u32, u128, u64, Option<u32>)> = if ordered.len() >= 16_384 {
                let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(ordered.len());
                let chunk = ordered.len().div_ceil(threads);
                let country_sigs_ref = &country_sigs;
                let token_sigs_ref = &token_sigs;
                let origin_slots_ref = &origin_slots_map;
                let module_keys = &self.module_keys;
                let upgrade_keys = &self.upgrade_keys;
                let stat_cols = self.stat_cols;
                let organisation_col = self.organisation_col;
                let obsolete_col = self.obsolete_col;
                let design_col = self.design_col;
                let equipment_col = self.equipment_col;
                let definitions_ref = &definitions;
                let compute_sig_ref = &compute_sig;
                std::thread::scope(|scope| {
                    let handles: Vec<_> = ordered
                        .chunks(chunk)
                        .map(|slice| {
                            scope.spawn(move || {
                                let mut out = Vec::with_capacity(slice.len());
                                for &(country_slot, variant, slot_row) in slice {
                                    let origin_raw = definitions_ref.number(variant_fields[2], slot_row).unwrap_or(0) as u32;
                                    let origin_slot = if origin_raw == 0 {
                                        None
                                    } else {
                                        origin_slots_ref.get(&origin_raw).copied().flatten()
                                    };
                                    let (sig, org_id) = compute_sig_ref(
                                        country_slot,
                                        variant,
                                        slot_row,
                                        origin_slot,
                                        country_sigs_ref,
                                        token_sigs_ref,
                                        module_keys,
                                        upgrade_keys,
                                        &stat_cols,
                                        organisation_col,
                                        obsolete_col,
                                        design_col,
                                        equipment_col,
                                    );
                                    out.push((country_slot, variant, slot_row, sig, org_id, origin_slot));
                                }
                                out
                            })
                        })
                        .collect();
                    let mut all = Vec::with_capacity(ordered.len());
                    for h in handles {
                        all.extend(h.join().expect("designs sig worker panicked"));
                    }
                    all
                })
            } else {
                ordered
                    .iter()
                    .map(|&(country_slot, variant, slot_row)| {
                        let origin_raw = definitions.number(variant_fields[2], slot_row).unwrap_or(0) as u32;
                        let origin_slot = if origin_raw == 0 {
                            None
                        } else {
                            origin_slots_map.get(&origin_raw).copied().flatten()
                        };
                        let (sig, org_id) = compute_sig(
                            country_slot,
                            variant,
                            slot_row,
                            origin_slot,
                            &country_sigs,
                            &token_sigs,
                            &self.module_keys,
                            &self.upgrade_keys,
                            &self.stat_cols,
                            self.organisation_col,
                            self.obsolete_col,
                            self.design_col,
                            self.equipment_col,
                        );
                        (country_slot, variant, slot_row, sig, org_id, origin_slot)
                    })
                    .collect()
            };
            for (country_slot, variant, slot_row, sig, org_id, origin_slot) in sig_entries {
                new_sigs.insert(variant, (country_slot, sig));
                let slot_dirty = dirty_slots_set.contains(&country_slot)
                    || origin_slot.is_some_and(|s| dirty_slots_set.contains(&s));
                let org_dirty = org_id != 0 && dirty_orgs.contains(&org_id);
                let scripted_dirty = hour_changed && prev_scripted.contains(&variant);
                let is_scripted = org_id != 0 && org_cache.get(&org_id).is_some_and(|e| e.2);
                if is_scripted {
                    self.scripted_variants.insert(variant);
                }
                match old_sigs.remove(&variant) {
                    Some((old_slot, old_sig)) if old_slot == country_slot && old_sig == sig && !slot_dirty && !org_dirty && !scripted_dirty => {}
                    Some((old_slot, _)) => dirty_items.push((Some(old_slot), country_slot, variant, slot_row)),
                    None => dirty_items.push((None, country_slot, variant, slot_row)),
                }
            }
            if let Some(t0) = prof_t0 {
                eprintln!(
                    "[PROF designs-diff] can_diff=true dirty_slots={} dirty_orgs={} dirty_items={}/{} ms={:.1} h={}",
                    dirty_slots_set.len(),
                    dirty_orgs.len(),
                    dirty_items.len(),
                    ordered.len(),
                    t0.elapsed().as_secs_f64() * 1000.0,
                    at.hour,
                );
            }
            if dirty_items.len().saturating_mul(2) < ordered.len().max(64) {
                for (gone_variant, (old_slot, _)) in old_sigs {
                    self.shown.remove((old_slot, gone_variant));
                }
                if !dirty_items.is_empty() {
                    for &(_, _, _, slot_row) in &dirty_items {
                        let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
                        equip_cache.entry(token_id).or_insert_with(|| equipment_type(&self.names, &lexical, self.literal_col, token_id));
                    }
                    let variant_slots: Vec<(u64, u32)> = dirty_items.iter().map(|&(_, _, v, s)| (v, s)).collect();
                    let resolved_designs = self.designs.design_batch_held_with_slots(at, holders, &variant_slots);
                    let stats_refusal = (!stats_complete).then(|| reason(&stats.refusal()));
                    let stats_refusal_ref = stats_refusal.as_ref();
                    let current_text = known_text(CURRENT);
                    let obsolete_text = known_text("Obsolete");
                    let no_stats_text = TextValue::NotRecorded(reason(NO_STATS_ROW));
                    let no_mio_text = TextValue::NotApplicable(reason(NO_MIO));
                    let customised_err_val = self.customised_err.as_deref().map(|why| Value::NotRecorded(reason(why)));
                    if dirty_items.len() >= 64 {
                        let mut cat_cells_cache: HashMap<dataset::categories::Category, [Cell; 4]> = HashMap::new();
                        for design in &resolved_designs {
                            if let Ok(Some(cat)) = design.category {
                                cat_cells_cache.entry(cat).or_insert_with(|| dataset::categories::cells(&self.names, &Ok(Some(cat))));
                            }
                        }
                        let cat_none_cells = dataset::categories::cells(&self.names, &Ok(None));
                        let names_ref = &self.names;
                        let equip_col = self.equipment_col;
                        let obsolete_col = self.obsolete_col;
                        let design_col = self.design_col;
                        let stat_cols = self.stat_cols;
                        let organisation_col = self.organisation_col;
                        let module_keys = &self.module_keys;
                        let upgrade_keys = &self.upgrade_keys;
                        let equip_cache_ref = &equip_cache;
                        let org_cache_ref = &org_cache;
                        let speed_ref = &speed_index;
                        let definitions_ref = &definitions;
                        let extra_ref = &extra;
                        let stats_ref = &stats;
                        let cat_cells_ref = &cat_cells_cache;
                        let cat_none_ref = &cat_none_cells;
                        let current_text_ref = &current_text;
                        let obsolete_text_ref = &obsolete_text;
                        let no_stats_text_ref = &no_stats_text;
                        let no_mio_text_ref = &no_mio_text;
                        let customised_err_val_ref = &customised_err_val;
                        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(dirty_items.len());
                        let chunk = dirty_items.len().div_ceil(threads);
                        let built_rows: Vec<(Option<u32>, u32, u64, RowKey, Vec<Cell>)> = std::thread::scope(|scope| {
                            let handles: Vec<_> = dirty_items
                                .chunks(chunk)
                                .zip(resolved_designs.chunks(chunk))
                                .map(|(items_slice, des_slice)| {
                                    scope.spawn(move || {
                                        use std::fmt::Write as _;
                                        let mut out = Vec::with_capacity(items_slice.len());
                                        let mut key_buf = String::with_capacity(32);
                                        for (&(old_slot, country_slot, variant, slot_row), design) in items_slice.iter().zip(des_slice) {
                                            let Some(country) = holders.country(country_slot) else { continue };
                                            let key = u128::from(variant);
                                            let token_id = definitions_ref.number(equip_col, slot_row).unwrap_or(0) as u32;
                                            let equipment = equip_cache_ref[&token_id].clone();
                                            let extra_slot = extra_ref.find(key);
                                            let obsolete = extra_slot.and_then(|s| extra_ref.number(obsolete_col, s)).is_some_and(|v| v != 0);
                                            let state = if obsolete { obsolete_text_ref.clone() } else { current_text_ref.clone() };
                                            key_buf.clear();
                                            let _ = write!(&mut key_buf, "{}/{variant}", country.key.as_str());
                                            let row_key = RowKey::new(key_buf.as_str());
                                            let mut cells = Vec::with_capacity(16);
                                            cells.push(design.name_cell());
                                            cells.push(design.art_cell());
                                            cells.push(Cell::Text(equipment));
                                            match &design.category {
                                                Ok(Some(cat)) => cells.extend(cat_cells_ref[cat].iter().cloned()),
                                                Ok(None) => cells.extend(cat_none_ref.iter().cloned()),
                                                Err(_) => cells.extend(design.category_cells(names_ref)),
                                            }
                                            cells.push(Cell::Text(state));
                                            cells.push(Cell::Value(match customised_err_val_ref {
                                                None => {
                                                    let has = module_keys.contains_variant(variant) || upgrade_keys.contains_variant(variant);
                                                    Value::known(Fixed::integer(i128::from(has)))
                                                }
                                                Some(val) => val.clone(),
                                            }));
                                            let ship = matches!(design.category, Ok(Some(category)) if category.factory() == dataset::categories::Factory::Dockyards);
                                            let stats_slot = stats_complete.then(|| stats_ref.find(key)).flatten();
                                            for (lane, column) in stat_cols.into_iter().enumerate() {
                                                cells.push(Cell::Value(if ship && lane == SPEED_LANE {
                                                    ship_speed_at(extra_ref, design_col, extra_slot, speed_ref)
                                                } else {
                                                    stat_value_at(stats_ref, column, stats_slot, stats_refusal_ref)
                                                }));
                                            }
                                            let organisation = stats_slot.map(|slot| stats_ref.number(organisation_col, slot).unwrap_or(0) as u64);
                                            let (mio, mio_art, _) = match organisation {
                                                None if !stats_complete => (TextValue::NotRecorded(stats_refusal_ref.cloned().unwrap_or_else(|| reason(&stats_ref.refusal()))), None, false),
                                                None => (no_stats_text_ref.clone(), None, false),
                                                Some(0) => (no_mio_text_ref.clone(), None, false),
                                                Some(id) => org_cache_ref[&id].clone(),
                                            };
                                            cells.push(Cell::Text(mio));
                                            cells.push(mio_art.map_or(Cell::Empty, Cell::Art));
                                            cells.push(country.cells[COUNTRY_TAG].clone());
                                            cells.push(country.cells[COUNTRY_FLAG].clone());
                                            out.push((old_slot, country_slot, variant, row_key, cells));
                                        }
                                        out
                                    })
                                })
                                .collect();
                            let mut all = Vec::with_capacity(dirty_items.len());
                            for h in handles {
                                all.extend(h.join().expect("designs diff worker panicked"));
                            }
                            all
                        });
                        for (old_slot, country_slot, variant, row_key, cells) in built_rows {
                            if let Some(old_slot) = old_slot
                                && old_slot != country_slot
                            {
                                self.shown.remove((old_slot, variant));
                            }
                            self.shown.set((country_slot, variant), row_key, cells);
                        }
                    } else {
                        let mut key_buf = String::with_capacity(32);
                        for ((old_slot, country_slot, variant, slot_row), design) in dirty_items.into_iter().zip(resolved_designs) {
                            use std::fmt::Write as _;
                            if let Some(old_slot) = old_slot
                                && old_slot != country_slot
                            {
                                self.shown.remove((old_slot, variant));
                            }
                            let Some(country) = holders.country(country_slot) else { continue };
                            let key = u128::from(variant);
                            let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
                            let equipment = equip_cache[&token_id].clone();
                            let extra_slot = extra.find(key);
                            let obsolete = extra_slot.and_then(|s| extra.number(self.obsolete_col, s)).is_some_and(|v| v != 0);
                            let state = if obsolete { obsolete_text.clone() } else { current_text.clone() };
                            key_buf.clear();
                            let _ = write!(&mut key_buf, "{}/{variant}", country.key.as_str());
                            let row_key = RowKey::new(key_buf.as_str());
                            let mut cells = Vec::with_capacity(16);
                            cells.push(design.name_cell());
                            cells.push(design.art_cell());
                            cells.push(Cell::Text(equipment));
                            cells.extend(design.category_cells(&self.names));
                            cells.push(Cell::Text(state));
                            cells.push(Cell::Value(match &customised_err_val {
                                None => {
                                    let has = self.module_keys.contains_variant(variant) || self.upgrade_keys.contains_variant(variant);
                                    Value::known(Fixed::integer(i128::from(has)))
                                }
                                Some(val) => val.clone(),
                            }));
                            let ship = matches!(design.category, Ok(Some(category)) if category.factory() == dataset::categories::Factory::Dockyards);
                            let stats_slot = stats_complete.then(|| stats.find(key)).flatten();
                            for (lane, column) in self.stat_cols.into_iter().enumerate() {
                                cells.push(Cell::Value(if ship && lane == SPEED_LANE {
                                    ship_speed_at(&extra, self.design_col, extra_slot, &speed_index)
                                } else {
                                    stat_value_at(&stats, column, stats_slot, stats_refusal_ref)
                                }));
                            }
                            let organisation = stats_slot.map(|slot| stats.number(self.organisation_col, slot).unwrap_or(0) as u64);
                            let (mio, mio_art, _) = match organisation {
                                None if !stats_complete => (TextValue::NotRecorded(stats_refusal_ref.cloned().unwrap_or_else(|| reason(&stats.refusal()))), None, false),
                                None => (no_stats_text.clone(), None, false),
                                Some(0) => (no_mio_text.clone(), None, false),
                                Some(id) => org_cache[&id].clone(),
                            };
                            cells.push(Cell::Text(mio));
                            cells.push(mio_art.map_or(Cell::Empty, Cell::Art));
                            cells.push(country.cells[COUNTRY_TAG].clone());
                            cells.push(country.cells[COUNTRY_FLAG].clone());
                            self.shown.set((country_slot, variant), row_key, cells);
                        }
                    }
                }
                self.row_sigs = new_sigs;
                self.last_org_cache = org_cache;
                self.last_stats_complete = stats_complete;
                self.last_customised_err = self.customised_err.clone();
                self.update_population(holders);
                self.last_hour = Some(at.hour);
                return;
            }
            self.row_sigs = new_sigs;
            sigs_populated = true;
        } else {
            if prof_t0.is_some() {
                eprintln!(
                    "[PROF designs-diff] can_diff=false row_sigs={} renamed={} dirty_slots={} stats_same={} cust_same={} h={}",
                    self.row_sigs.len(),
                    holders.renamed(),
                    dirty_design_slots.is_some(),
                    stats_complete == self.last_stats_complete,
                    self.customised_err == self.last_customised_err,
                    at.hour,
                );
            }
            self.row_sigs.clear();
        }
        ordered.sort_unstable_by_key(|&(country_slot, variant, _)| (country_slot, variant));
        let prof_t1 = prof_t0.map(|_| std::time::Instant::now());
        let rows: Vec<((u32, u64), RowKey, Vec<Cell>)> = if ordered.len() >= 128 {
            // Overlap equip_cache, unique_orgs (including scripted MIO names), and deferred
            // CustomisableKeys with design_batch_held_with_slots!
            let variant_slots: Vec<(u64, u32)> = ordered.iter().map(|&(_, variant, slot_row)| (variant, slot_row)).collect();
            let names_ref = &self.names;
            let definitions_ref = &self.definitions;
            let scripted_ref = &self.scripted;
            let links_ref = &links;
            let link_col = self.link_col;
            let lexical_ref = &lexical;
            let literal_col = self.literal_col;
            let orgs_ref = &orgs;
            let org_cols = &self.org_cols;
            let equip_col = self.equipment_col;
            let organisation_col = self.organisation_col;
            let definitions_in = &definitions;
            let stats_in = &stats;
            let ordered_ref = &ordered;
            let modules_ref = &modules;
            let upgrades_ref = &upgrades;
            let fresh = at.fresh;
            let hour = at.hour;
            let designs_mut = &mut self.designs;
            let ((built_equip, orgs_out, orgs_ms), deferred_cust, (resolved_designs, batch_ms)) = std::thread::scope(|scope| {
                let cust_handle = defer_cust.then(|| {
                    scope.spawn(|| (CustomisableKeys::from_input(modules_ref, fresh), CustomisableKeys::from_input(upgrades_ref, fresh)))
                });
                let org_handle = scope.spawn(|| {
                    let t_o = prof_t0.map(|_| std::time::Instant::now());
                    let mut local_equip: HashMap<u32, TextValue, KeyHash> = HashMap::with_hasher(KeyHash);
                    for &(_, _, slot_row) in ordered_ref {
                        let token_id = definitions_in.number(equip_col, slot_row).unwrap_or(0) as u32;
                        local_equip.entry(token_id).or_insert_with(|| equipment_type(names_ref, lexical_ref, literal_col, token_id));
                    }
                    let unique_orgs: Vec<u64> = if stats_in.complete() {
                        let mut ids: Vec<u64> = Vec::new();
                        for (slot, _) in stats_in.rows() {
                            let id = stats_in.number(organisation_col, slot).unwrap_or(0) as u64;
                            if id != 0 {
                                ids.push(id);
                            }
                        }
                        ids.sort_unstable();
                        ids.dedup();
                        ids
                    } else {
                        Vec::new()
                    };
                    let out = if unique_orgs.is_empty() {
                        Vec::new()
                    } else if unique_orgs.len() >= 4 {
                        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4).min(unique_orgs.len());
                        let chunk = unique_orgs.len().div_ceil(threads);
                        let parts: Vec<Vec<(u64, (TextValue, Option<Art>, bool))>> = std::thread::scope(|inner| {
                            let handles: Vec<_> = unique_orgs
                                .chunks(chunk)
                                .map(|slice| {
                                    inner.spawn(move || {
                                        let mut out = Vec::with_capacity(slice.len());
                                        for &id in slice {
                                            let found = lookup_organisation(names_ref, definitions_ref, (scripted_ref, hour), holders, links_ref, link_col, lexical_ref, literal_col, orgs_ref, org_cols, id);
                                            out.push((id, (found.name, found.art, found.scripted)));
                                        }
                                        out
                                    })
                                })
                                .collect();
                            handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
                        });
                        let mut flat = Vec::with_capacity(unique_orgs.len());
                        for part in parts {
                            flat.extend(part);
                        }
                        flat
                    } else {
                        unique_orgs
                            .iter()
                            .map(|&id| {
                                let found = lookup_organisation(names_ref, definitions_ref, (scripted_ref, hour), holders, links_ref, link_col, lexical_ref, literal_col, orgs_ref, org_cols, id);
                                (id, (found.name, found.art, found.scripted))
                            })
                            .collect()
                    };
                    (local_equip, out, t_o.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0))
                });
                let t_b = prof_t0.map(|_| std::time::Instant::now());
                let resolved_designs = designs_mut.design_batch_held_with_slots(at, holders, &variant_slots);
                let batch_ms = t_b.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                let orgs_res = org_handle.join().expect("design equip/org worker panicked");
                let cust_res = cust_handle.map(|h| h.join().expect("customisable keys worker"));
                (orgs_res, cust_res, (resolved_designs, batch_ms))
            });
            equip_cache = built_equip;
            if let Some((mk, uk)) = deferred_cust {
                self.module_keys = mk;
                self.upgrade_keys = uk;
            }
            org_cache.reserve(orgs_out.len());
            for (id, entry) in orgs_out {
                org_cache.insert(id, entry);
            }
            let prof_after_batch = prof_t0.map(|_| std::time::Instant::now());
            let names_ref = &self.names;
            let equip_col = self.equipment_col;
            let obsolete_col = self.obsolete_col;
            let design_col = self.design_col;
            let stat_cols = self.stat_cols;
            let organisation_col = self.organisation_col;
            let module_keys = &self.module_keys;
            let upgrade_keys = &self.upgrade_keys;
            let customised_err_val = self.customised_err.as_deref().map(|why| Value::NotRecorded(reason(why)));
            let equip_cache_ref = &equip_cache;
            let org_cache_ref = &org_cache;
            let speed_ref = &speed_index;
            let definitions_ref = &definitions;
            let extra_ref = &extra;
            let stats_ref = &stats;
            let stats_complete = stats_ref.complete();
            let stats_refusal = (!stats_complete).then(|| reason(&stats_ref.refusal()));
            let stats_refusal_ref = stats_refusal.as_ref();
            let current_text = known_text(CURRENT);
            let obsolete_text = known_text("Obsolete");
            let no_stats_text = TextValue::NotRecorded(reason(NO_STATS_ROW));
            let no_mio_text = TextValue::NotApplicable(reason(NO_MIO));
            let mut cat_cells_cache: HashMap<dataset::categories::Category, [Cell; 4]> = HashMap::new();
            for design in &resolved_designs {
                if let Ok(Some(cat)) = design.category {
                    cat_cells_cache.entry(cat).or_insert_with(|| dataset::categories::cells(names_ref, &Ok(Some(cat))));
                }
            }
            let cat_none_cells = dataset::categories::cells(names_ref, &Ok(None));
            let cat_cells_ref = &cat_cells_cache;
            let cat_none_ref = &cat_none_cells;
            let want_sigs = !sigs_populated && lexical.complete() && extra.complete();
            let country_sigs_ref = &country_sigs;
            let token_sigs_ref = &token_sigs;
            let origin_slots_ref = &origin_slots_map;
            let compute_sig_ref = &compute_sig;
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(ordered.len());
            let chunk = ordered.len().div_ceil(threads);
            let parts = dataset::designs::par_map_paired_chunks(
                &ordered,
                &resolved_designs,
                chunk,
                |ord_slice, des_slice| {
                    use std::fmt::Write as _;
                    let mut out_rows = Vec::with_capacity(ord_slice.len());
                    let mut out_scripted = Vec::new();
                    let mut out_sigs = if want_sigs { Vec::with_capacity(ord_slice.len()) } else { Vec::new() };
                    let mut key_buf = String::with_capacity(32);
                    for (&(country_slot, variant, slot_row), design) in ord_slice.iter().zip(des_slice) {
                        if want_sigs {
                            let origin_raw = definitions_ref.number(variant_fields[2], slot_row).unwrap_or(0) as u32;
                            let origin_slot = if origin_raw == 0 {
                                None
                            } else {
                                origin_slots_ref.get(&origin_raw).copied().flatten()
                            };
                            let (sig, _) = compute_sig_ref(
                                country_slot,
                                variant,
                                slot_row,
                                origin_slot,
                                country_sigs_ref,
                                token_sigs_ref,
                                module_keys,
                                upgrade_keys,
                                &stat_cols,
                                organisation_col,
                                obsolete_col,
                                design_col,
                                equip_col,
                            );
                            out_sigs.push((variant, (country_slot, sig)));
                        }
                        let Some(country) = holders.country(country_slot) else { continue };
                        let key = u128::from(variant);
                        let token_id = definitions_ref.number(equip_col, slot_row).unwrap_or(0) as u32;
                        let equipment = equip_cache_ref[&token_id].clone();
                        let extra_slot = extra_ref.find(key);
                        let obsolete = extra_slot.and_then(|s| extra_ref.number(obsolete_col, s)).is_some_and(|v| v != 0);
                        let state = if obsolete { obsolete_text.clone() } else { current_text.clone() };
                        key_buf.clear();
                        let _ = write!(&mut key_buf, "{}/{variant}", country.key.as_str());
                        let row_key = RowKey::new(key_buf.as_str());
                        let mut cells = Vec::with_capacity(16);
                        cells.push(design.name_cell());
                        cells.push(design.art_cell());
                        cells.push(Cell::Text(equipment));
                        match &design.category {
                            Ok(Some(cat)) => cells.extend(cat_cells_ref[cat].iter().cloned()),
                            Ok(None) => cells.extend(cat_none_ref.iter().cloned()),
                            Err(_) => cells.extend(design.category_cells(names_ref)),
                        }
                        cells.push(Cell::Text(state));
                        cells.push(Cell::Value(match &customised_err_val {
                            None => {
                                let has = module_keys.contains_variant(variant) || upgrade_keys.contains_variant(variant);
                                Value::known(Fixed::integer(i128::from(has)))
                            }
                            Some(val) => val.clone(),
                        }));
                        let ship = matches!(design.category, Ok(Some(category)) if category.factory() == dataset::categories::Factory::Dockyards);
                        let stats_slot = stats_complete.then(|| stats_ref.find(key)).flatten();
                        for (lane, column) in stat_cols.into_iter().enumerate() {
                            cells.push(Cell::Value(if ship && lane == SPEED_LANE {
                                ship_speed_at(extra_ref, design_col, extra_slot, speed_ref)
                            } else {
                                stat_value_at(stats_ref, column, stats_slot, stats_refusal_ref)
                            }));
                        }
                        let organisation = stats_slot.map(|slot| stats_ref.number(organisation_col, slot).unwrap_or(0) as u64);
                        let (mio, mio_art, mio_scripted) = match organisation {
                            None if !stats_complete => (TextValue::NotRecorded(stats_refusal_ref.cloned().unwrap_or_else(|| reason(&stats_ref.refusal()))), None, false),
                            None => (no_stats_text.clone(), None, false),
                            Some(0) => (no_mio_text.clone(), None, false),
                            Some(id) => org_cache_ref[&id].clone(),
                        };
                        if mio_scripted {
                            out_scripted.push(variant);
                        }
                        cells.push(Cell::Text(mio));
                        cells.push(mio_art.map_or(Cell::Empty, Cell::Art));
                        cells.push(country.cells[COUNTRY_TAG].clone());
                        cells.push(country.cells[COUNTRY_FLAG].clone());
                        out_rows.push(((country_slot, variant), row_key, cells));
                    }
                    (out_rows, out_scripted, out_sigs)
                },
            );
            let mut row_parts = Vec::with_capacity(parts.len());
            let mut sig_parts = Vec::with_capacity(parts.len());
            for (r, s, sigs) in parts {
                row_parts.push(r);
                self.scripted_variants.extend(s);
                if want_sigs {
                    sig_parts.push(sigs);
                }
            }
            let rows = if want_sigs {
                let row_sigs = &mut self.row_sigs;
                let total_rows = ordered.len();
                std::thread::scope(|scope| {
                    let t_sigs = scope.spawn(move || {
                        row_sigs.reserve(total_rows);
                        for sigs in sig_parts {
                            for (variant, entry) in sigs {
                                row_sigs.insert(variant, entry);
                            }
                        }
                    });
                    let mut rows = Vec::with_capacity(total_rows);
                    for r in row_parts {
                        rows.extend(r);
                    }
                    let _ = t_sigs.join();
                    rows
                })
            } else {
                let mut rows = Vec::with_capacity(ordered.len());
                for r in row_parts {
                    rows.extend(r);
                }
                rows
            };
            if let (Some(t1), Some(t_bat)) = (prof_t1, prof_after_batch) {
                let build_ms = t1.elapsed().as_secs_f64() * 1000.0;
                if build_ms >= 15.0 {
                    eprintln!(
                        "[PROF designs-build] {:.1}ms (orgs={:.1} batch={:.1} rows={:.1}) n={} h={}",
                        build_ms,
                        orgs_ms,
                        batch_ms,
                        t_bat.elapsed().as_secs_f64() * 1000.0,
                        ordered.len(),
                        at.hour,
                    );
                }
            }
            rows
        } else {
            if defer_cust {
                self.module_keys = CustomisableKeys::from_input(&modules, at.fresh);
                self.upgrade_keys = CustomisableKeys::from_input(&upgrades, at.fresh);
            }
            let mut rows: Vec<((u32, u64), RowKey, Vec<Cell>)> = Vec::with_capacity(ordered.len());
            for (country_slot, variant, slot_row) in ordered {
                if let Some((row_key, cells)) = self.build_row(at, &definitions, &extra, &lexical, &stats, &orgs, &links, &speed_index, &mut equip_cache, &mut org_cache, country_slot, variant, slot_row) {
                    rows.push(((country_slot, variant), row_key, cells));
                }
            }
            rows
        };
        let prof_t2 = prof_t0.map(|_| std::time::Instant::now());
        self.last_org_cache = org_cache;
        self.last_stats_complete = stats_complete;
        self.last_customised_err = self.customised_err.clone();
        self.shown.clear();
        self.shown.set_sorted(rows);
        self.update_population(holders);
        self.last_hour = Some(at.hour);
        if let (Some(t0), Some(t1), Some(t2)) = (prof_t0, prof_t1, prof_t2) {
            let total = t0.elapsed().as_secs_f64() * 1000.0;
            if total >= 15.0 {
                eprintln!(
                    "[PROF designs-rebuild] {:.1}ms (prep={:.1} build={:.1} set_sorted={:.1}) n={} h={}",
                    total,
                    t1.duration_since(t0).as_secs_f64() * 1000.0,
                    t2.duration_since(t1).as_secs_f64() * 1000.0,
                    t2.elapsed().as_secs_f64() * 1000.0,
                    self.variant_owner.len(),
                    at.hour,
                );
            }
        }
    }

    fn update_variants(&mut self, at: &Hour<'_>, dirty: &BTreeSet<u64>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let lexical = at.input(LEXICAL);
        let stats = at.input(STATS);
        let (orgs, links) = (at.input(ORGS), at.input(LINKS));
        let speed_index = self.speed_index();
        let mut equip_cache: HashMap<u32, TextValue, KeyHash> = HashMap::default();
        let mut org_cache: HashMap<u64, (TextValue, Option<Art>, bool), KeyHash> = HashMap::default();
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
                        self.shown.remove((old_slot, variant));
                    }
                    self.variant_owner.insert(variant, country_slot);
                    if let Some((row_key, cells)) = self.build_row(at, &definitions, &extra, &lexical, &stats, &orgs, &links, &speed_index, &mut equip_cache, &mut org_cache, country_slot, variant, slot_row) {
                        self.shown.set((country_slot, variant), row_key, cells);
                    }
                }
                None => {
                    self.scripted_variants.remove(&variant);
                    if let Some(old_slot) = self.variant_owner.remove(&variant) {
                        self.shown.remove((old_slot, variant));
                    }
                }
            }
        }
        self.row_sigs.clear();
        self.update_population(holders);
        self.last_hour = Some(at.hour);
    }
}

impl Fold for EquipmentDesigns {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let lexical = at.input(LEXICAL);
        let stats = at.input(STATS);
        let modules = at.input(MODULES);
        let upgrades = at.input(UPGRADES);
        let orgs = at.input(ORGS);
        let links = at.input(LINKS);
        let full_inputs = self.refused
            || at.fresh
            || holders.whole()
            || holders.renamed()
            || definitions.whole
            || definitions.moved
            || extra.whole
            || extra.moved
            || stats.whole
            || stats.moved
            || modules.whole
            || modules.moved
            || upgrades.whole
            || upgrades.moved
            || lexical.whole
            || lexical.moved
            || orgs.whole
            || orgs.moved
            || stirred(&links);
        if full_inputs {
            let dirty_slots = self.designs.reset_for_full_changed(at);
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
            if self.refused {
                self.shown.refuse(None);
                self.refused = false;
            }
            return self.rebuild_with_dirty_slots(at, dirty_slots);
        }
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
        if changed.all {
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
        if self.customised_err.is_none() {
            self.module_keys.apply_deltas(&modules, &mut dirty);
            self.upgrade_keys.apply_deltas(&upgrades, &mut dirty);
        }
        let mut changed_orgs: HashSet<u64, KeyHash> = HashSet::with_hasher(KeyHash);
        if !orgs.quiet() {
            changed_orgs.extend(orgs.touched().into_iter().map(|(_, k)| k as u64));
            changed_orgs.extend(orgs.deleted().iter().map(|&(_, k)| k as u64));
        }
        if !lexical.quiet() {
            let mut changed_tokens: HashSet<u32, KeyHash> = HashSet::with_hasher(KeyHash);
            changed_tokens.extend(lexical.touched().into_iter().map(|(_, k)| k as u32));
            changed_tokens.extend(lexical.deleted().iter().map(|&(_, k)| k as u32));
            if !changed_tokens.is_empty() {
                if orgs.complete() {
                    for (slot, key) in orgs.rows() {
                        let tok = orgs.number(self.org_cols.token, slot).unwrap_or(0) as u32;
                        if changed_tokens.contains(&tok) {
                            changed_orgs.insert(key as u64);
                        }
                    }
                }
                for (slot, key) in definitions.rows() {
                    let tok = definitions.number(self.equipment_col, slot).unwrap_or(0) as u32;
                    if changed_tokens.contains(&tok) {
                        dirty.insert(key as u64);
                    }
                }
            }
        }
        if !changed_orgs.is_empty() && stats.complete() {
            for (slot, key) in stats.rows() {
                let org_id = stats.number(self.organisation_col, slot).unwrap_or(0) as u64;
                if org_id != 0 && changed_orgs.contains(&org_id) {
                    dirty.insert(key as u64);
                }
            }
        }
        if self.last_hour != Some(at.hour) && !self.scripted_variants.is_empty() {
            dirty.extend(self.scripted_variants.iter().copied());
        }
        if dirty.is_empty() {
            self.last_hour = Some(at.hour);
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

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn retained_bytes(&self) -> usize {
        self.shown
            .memory_bytes()
            .saturating_add(self.designs.memory_bytes())
            .saturating_add(self.variant_owner.capacity().saturating_mul(std::mem::size_of::<u64>() + std::mem::size_of::<u32>() + 1))
            .saturating_add(self.unplaced.len().saturating_mul(std::mem::size_of::<u64>()))
            .saturating_add(self.scripted_variants.len().saturating_mul(std::mem::size_of::<u64>()))
            .saturating_add(self.module_keys.memory_bytes())
            .saturating_add(self.upgrade_keys.memory_bytes())
    }

    fn pure_snapshot(&self) -> bool {
        self.scripted_variants.is_empty()
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_last_module_key_in_same_tick_preserves_customisable() {
        let variant = 5001u64;
        let key = (u128::from(variant) << 32) | 1;
        let mut keys = CustomisableKeys {
            keys: [key].into_iter().collect(),
            counts: [(variant, 1)].into_iter().collect(),
        };
        let mut dirty = BTreeSet::new();
        // When a module row moves to a new physical slot, the same key appears in both deleted and touched.
        keys.apply_keys([key], [key], &mut dirty);
        assert!(keys.contains_variant(variant), "deleting before touching keeps the moved module key and Customisable = 1");
        assert!(keys.keys.contains(&key));
    }
}
