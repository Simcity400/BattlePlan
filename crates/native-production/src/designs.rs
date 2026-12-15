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
            for (_, key) in rows {
                counts.insert((key >> 32) as u64, 1);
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

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.variant_owner.clear();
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
        let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let lexical = at.input(LEXICAL);
        let stats = at.input(STATS);
        let (orgs, links) = (at.input(ORGS), at.input(LINKS));
        let (modules, upgrades) = (at.input(MODULES), at.input(UPGRADES));
        match (modules.complete(), upgrades.complete()) {
            (true, true) => {
                self.module_keys = CustomisableKeys::from_input(&modules, at.fresh);
                self.upgrade_keys = CustomisableKeys::from_input(&upgrades, at.fresh);
                self.customised_err = None;
            }
            (false, _) => {
                self.module_keys.clear();
                self.upgrade_keys.clear();
                self.customised_err = Some(modules.refusal());
            }
            (_, false) => {
                self.module_keys.clear();
                self.upgrade_keys.clear();
                self.customised_err = Some(upgrades.refusal());
            }
        }
        let speed_index = self.speed_index();
        let mut equip_cache: HashMap<u32, TextValue, KeyHash> = HashMap::with_hasher(KeyHash);
        let mut org_cache: HashMap<u64, (TextValue, Option<Art>, bool), KeyHash> = HashMap::with_hasher(KeyHash);
        let mut creator_slots: HashMap<u32, Result<u32, ()>, KeyHash> = HashMap::with_capacity_and_hasher(128, KeyHash);
        let def_rows = definitions.rows();
        let mut ordered: Vec<(u32, u64, u32)> = Vec::with_capacity(def_rows.len());
        self.variant_owner.clear();
        self.unplaced.clear();
        self.scripted_variants.clear();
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
        }
        ordered.sort_unstable_by_key(|&(country_slot, variant, _)| (country_slot, variant));
        let prof_t1 = prof_t0.map(|_| std::time::Instant::now());
        let rows: Vec<((u32, u64), RowKey, Vec<Cell>)> = if ordered.len() >= 128 {
            // Pre-populate equip_cache and org_cache once for the small set of unique tokens/MIOs.
            for &(_, _, slot_row) in &ordered {
                let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
                equip_cache.entry(token_id).or_insert_with(|| equipment_type(&self.names, &lexical, self.literal_col, token_id));
            }
            // Overlap unique_orgs (including scripted MIO names) with design_batch_with_slots!
            let unique_orgs: Vec<u64> = if stats.complete() {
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
            let hour = at.hour;
            let designs_mut = &mut self.designs;
            let ((orgs_out, orgs_ms), (resolved_designs, batch_ms)) = std::thread::scope(|scope| {
                let org_handle = scope.spawn(|| {
                    let t_o = prof_t0.map(|_| std::time::Instant::now());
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
                    (out, t_o.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0))
                });
                let t_b = prof_t0.map(|_| std::time::Instant::now());
                let resolved_designs = designs_mut.design_batch_held_with_slots(at, holders, &variant_slots);
                let batch_ms = t_b.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                let orgs_res = org_handle.join().unwrap_or_default();
                (orgs_res, (resolved_designs, batch_ms))
            });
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
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(ordered.len());
            let chunk = ordered.len().div_ceil(threads);
            let (rows, scripted_chunks): (Vec<_>, Vec<_>) = std::thread::scope(|scope| {
                let handles: Vec<_> = ordered
                    .chunks(chunk)
                    .zip(resolved_designs.chunks(chunk))
                    .map(|(ord_slice, des_slice)| {
                        let current_text = &current_text;
                        let obsolete_text = &obsolete_text;
                        let no_stats_text = &no_stats_text;
                        let no_mio_text = &no_mio_text;
                        let customised_err_val = &customised_err_val;
                        scope.spawn(move || {
                            use std::fmt::Write as _;
                            let mut out_rows = Vec::with_capacity(ord_slice.len());
                            let mut out_scripted = Vec::new();
                            let mut key_buf = String::with_capacity(32);
                            for (&(country_slot, variant, slot_row), design) in ord_slice.iter().zip(des_slice) {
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
                                cells.push(Cell::Value(match customised_err_val {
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
                            (out_rows, out_scripted)
                        })
                    })
                    .collect();
                let mut all_rows = Vec::with_capacity(ordered.len());
                let mut all_scripted = Vec::new();
                for handle in handles {
                    let (r, s) = handle.join().expect("designs rebuild worker panicked");
                    all_rows.extend(r);
                    all_scripted.extend(s);
                }
                (all_rows, all_scripted)
            });
            self.scripted_variants.extend(scripted_chunks);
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
            let mut rows: Vec<((u32, u64), RowKey, Vec<Cell>)> = Vec::with_capacity(ordered.len());
            for (country_slot, variant, slot_row) in ordered {
                if let Some((row_key, cells)) = self.build_row(at, &definitions, &extra, &lexical, &stats, &orgs, &links, &speed_index, &mut equip_cache, &mut org_cache, country_slot, variant, slot_row) {
                    rows.push(((country_slot, variant), row_key, cells));
                }
            }
            rows
        };
        let prof_t2 = prof_t0.map(|_| std::time::Instant::now());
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
            || stirred(&lexical)
            || stirred(&orgs)
            || stirred(&links);
        if full_inputs {
            self.designs.reset_for_full(at);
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
            return self.rebuild(at);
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
