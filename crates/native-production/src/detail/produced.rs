use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::categories;
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs, design_of_key_cached};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::production_detail::{
    CountryProducedSnapshot, DesignRow, ProducedDesignSnapshot, ProductionCoverage, RocketRow, decode_design_rows, decode_rocket_row, encode_design_rows, encode_rocket_row,
};
use replay_data::rows::{ProductionCoverageRow, TableId};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::organisations::spell_token;
use crate::spending::DEFINITIONS_INPUT;

pub const TYPE_NAME: ColumnSpec = ColumnSpec::new("type-name", CellKind::Text, "Recorded equipment type name for a produced model row").label("Type");
pub const REWORKS: ColumnSpec = ColumnSpec::new(
    "reworks",
    CellKind::Value,
    "Whether this type can receive a conversion or ship refit according to the recorded equipment and design definitions",
)
.label("Converts Or Refits");
pub const TYPE_KEY: ColumnSpec = ColumnSpec::new("type-key", CellKind::Text, "The game's key of the design's equipment type (its archetype), for grouping in any language; not recorded when the type's token has no spelling").label("Type Key");
pub const FLAGS: ColumnSpec = ColumnSpec::new(
    "flags",
    CellKind::Value,
    "Packed boolean flags (country: recorded|world_rockets|missed_at_load, the last set when a load missed hours or the run's first hour so every total is at least its amount; model: type_recorded|rocket)",
)
.label("Flags");
pub const PAYLOAD: ColumnSpec = ColumnSpec::new("payload", CellKind::Text, "Encoded production totals or coverage payload for this country or model; a model's totals run from the branch's start, across loads").label("Payload");

const COLUMNS: [ColumnSpec; 11] = [NAME, TYPE_NAME, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, TYPE_KEY, REWORKS, dataset::ART, FLAGS, PAYLOAD];

const NAMED: usize = 9;
const UNNAMED: [Cell; NAMED] = [Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty];

pub static PRODUCED_MODELS: Descriptor = Descriptor {
    name: "production.produced-models",
    version: 6,
    title: "Equipment produced by model",
    shape: Shape::Table,
    key: "Country summary row C/TAG#slot and model rows M/TAG#slot/d:variant or M/TAG#slot/r:variant for every held country with recorded production in the branch",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks, or both ProductionTotals and ProductionCountryTotals are not complete. Missing RocketProductionOutput marks world rockets unavailable while keeping factory-produced designs. Missing design or equipment type names are marked not recorded with their reason without hiding recorded units or IC. The recorder counts ProductionTotals and RocketProductionOutput from zero at each run; a carried join hands this fold the branch's totals so far, with what the run's coverage left unknown, and they are added to the new run's; when the join missed hours or the run's first hour the country row names them and every total is at least its amount. Designs and types are named from their kept keys when the file is read, so a design only an earlier run produced keeps its names",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const DEFINITIONS: usize = FIRST + designs::INPUTS.len();
const TOTALS: usize = DEFINITIONS + 1;
const COUNTRIES: usize = DEFINITIONS + 2;
const COVERAGE: usize = DEFINITIONS + 3;
const ROCKETS: usize = DEFINITIONS + 4;

const TOTAL_FIELDS: [&str; 5] = ["units", "inexact_rows", "spent", "spent_reason", "archetype"];
const COUNTRY_FIELDS: [&str; 1] = ["units"];
const COVERAGE_FIELDS: [&str; 4] = ["observation_since", "units_unknown_from", "spending_unknown_from", "spending_reason"];
const ROCKET_FIELDS: [&str; 3] = ["units", "units_exact", "spent_raw"];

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
    DEFINITIONS_INPUT,
    Input { table: TableId::ProductionTotals, columns: &TOTAL_FIELDS, keyed: false },
    Input { table: TableId::ProductionCountryTotals, columns: &COUNTRY_FIELDS, keyed: true },
    Input { table: TableId::ProductionCoverage, columns: &COVERAGE_FIELDS, keyed: true },
    Input { table: TableId::RocketProductionOutput, columns: &ROCKET_FIELDS, keyed: true },
];

pub static QUERY: Dataset = Dataset {
    descriptor: &PRODUCED_MODELS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(ProducedModels::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, QUERY.inputs),
};

const UNPLACED: &str = "Some produced models could not be placed on a country because no tag holds their country at this hour";
const TYPE_UNRECORDED: &str = "Equipment type was not recorded for this design";

pub const MISSED_AT_LOAD: i64 = 4;
const COUNTRY_ROW: u8 = 0;
const NO_TYPE: u8 = 1;

fn table_columns() -> Vec<Column> {
    COLUMNS.iter().map(|spec| Column::new(spec.key, spec.label)).collect()
}

fn encode_cov(cov: Option<ProductionCoverage>) -> String {
    match cov {
        None => String::new(),
        Some(c) => {
            let opt = |v: Option<i32>| v.map_or_else(String::new, |h| h.to_string());
            format!("{},{},{},{}", opt(c.observation), opt(c.units_unknown_from), opt(c.spending_unknown_from), c.reason)
        }
    }
}

fn decode_cov(text: &str) -> Result<Option<ProductionCoverage>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = text.split(',').collect();
    if parts.len() != 4 {
        return Err("Malformed production coverage entry".to_owned());
    }
    let opt = |s: &str| -> Result<Option<i32>, String> {
        if s.is_empty() { Ok(None) } else { s.parse::<i32>().map(Some).map_err(|_| "Malformed coverage hour".to_owned()) }
    };
    Ok(Some(ProductionCoverage {
        observation: opt(parts[0])?,
        units_unknown_from: opt(parts[1])?,
        spending_unknown_from: opt(parts[2])?,
        reason: parts[3].parse::<u8>().map_err(|_| "Malformed coverage reason".to_owned())?,
    }))
}

fn encode_coverages(lines: Option<ProductionCoverage>, own: Option<ProductionCoverage>, run: Option<ProductionCoverage>) -> String {
    format!("{};{};{}", encode_cov(lines), encode_cov(own), encode_cov(run))
}

pub(crate) fn decode_coverages(text: &str) -> Result<(Option<ProductionCoverage>, [Option<ProductionCoverage>; 2]), String> {
    let parts: Vec<&str> = text.split(';').collect();
    if parts.len() != 3 {
        return Err("Malformed coverage bundle".to_owned());
    }
    Ok((decode_cov(parts[0])?, [decode_cov(parts[1])?, decode_cov(parts[2])?]))
}

fn type_key(token: u32, lexical: &In<'_>, literal: usize) -> NameKey {
    if token == 0 {
        return NameKey::Code(NO_TYPE);
    }
    let found = spell_token(lexical, literal, token);
    let found = found.as_ref().map(Option::as_deref).map_err(Clone::clone);
    Spelled::of(&found, token).key()
}

fn type_look(names: &Names, definitions: &Definitions, key: &NameKey) -> (TextValue, TextValue) {
    match key.spelled() {
        Some(Spelled::Spelling(spelling)) => {
            let archetype = match definitions.equipment_archetype(spelling) {
                Ok(Some(archetype)) => archetype,
                _ => spelling.to_owned(),
            };
            (names.text(&archetype), Text::new(archetype.as_str()).map_or_else(|_| TextValue::NotRecorded(reason(TYPE_UNRECORDED)), TextValue::Known))
        }
        Some(Spelled::Unspelled(_)) => {
            let why = TextValue::NotRecorded(reason("This equipment type's name was not recorded"));
            (why.clone(), why)
        }
        Some(Spelled::Unread(why)) => (TextValue::NotRecorded(reason(why)), TextValue::NotRecorded(reason(why))),
        None => (TextValue::NotRecorded(reason(TYPE_UNRECORDED)), TextValue::NotRecorded(reason(TYPE_UNRECORDED))),
    }
}

fn model_cells(names: &Arc<Names>, definitions: &Definitions, key: &NameKey) -> Option<[Cell; NAMED]> {
    match key.list() {
        [design, kind, targets @ ..] => {
            let design = design_of_key_cached(names, definitions, design)?;
            let [factory, category, art, token] = design.category_cells(names);
            let (type_name, type_key) = type_look(names, definitions, kind);
            let reworks = match type_key.text() {
                Some(key) => crate::rework::reading(definitions, key.as_str(), targets.first()),
                None => Value::NotRecorded(reason(TYPE_UNRECORDED)),
            };
            Some([design.name_cell(), Cell::Text(type_name), factory, category, art, token, Cell::Text(type_key), Cell::Value(reworks), design.art_cell()])
        }
        _ => None,
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    match key? {
        NameKey::Code(COUNTRY_ROW) => Some(Named::Cells(UNNAMED.to_vec())),
        key => model_cells(&facts.names, &facts.definitions, key).map(|cells| Named::Cells(cells.into())),
    }
}

struct Fields {
    units: usize,
    inexact_rows: usize,
    spent: usize,
    spent_reason: usize,
    archetype: usize,
    cov_obs: usize,
    cov_units: usize,
    cov_spend: usize,
    cov_reason: usize,
    rocket_units: usize,
    rocket_exact: usize,
    rocket_spent: usize,
    def_archetype: usize,
    literal: usize,
}

impl Fields {
    fn new() -> Self {
        let c = fold::column;
        Self {
            units: c(TableId::ProductionTotals, "units"),
            inexact_rows: c(TableId::ProductionTotals, "inexact_rows"),
            spent: c(TableId::ProductionTotals, "spent"),
            spent_reason: c(TableId::ProductionTotals, "spent_reason"),
            archetype: c(TableId::ProductionTotals, "archetype"),
            cov_obs: c(TableId::ProductionCoverage, "observation_since"),
            cov_units: c(TableId::ProductionCoverage, "units_unknown_from"),
            cov_spend: c(TableId::ProductionCoverage, "spending_unknown_from"),
            cov_reason: c(TableId::ProductionCoverage, "spending_reason"),
            rocket_units: c(TableId::RocketProductionOutput, "units"),
            rocket_exact: c(TableId::RocketProductionOutput, "units_exact"),
            rocket_spent: c(TableId::RocketProductionOutput, "spent_raw"),
            def_archetype: c(TableId::VariantDefinitions, "archetype_token"),
            literal: c(TableId::LexicalTokens, "literal"),
        }
    }
}

type DesignKey = (u32, u64, u8);
type RocketKey = (u32, u64);
type LookKey = (u32, u8, u64);

const DESIGN: u8 = 0;
const ROCKET: u8 = 1;

const SCALARS: u8 = handover::OWN;
const REASONS: u8 = handover::OWN + 1;
const HELD_REASONS: u8 = handover::OWN + 2;
const LOOKS: u8 = handover::OWN + 3;
const DESIGNS_BANK: u8 = handover::OWN + 4;
const ROCKETS_BANK: u8 = DESIGNS_BANK + Banked::<DesignKey, 4>::PARTS;
const UNCOUNTED: u8 = ROCKETS_BANK + Banked::<RocketKey, 3>::PARTS;

fn put_reason(reason: &u8, w: &mut Writer) {
    w.u8(*reason);
}

fn reason_of(r: &mut Reader<'_>) -> Result<u8, CodecError> {
    r.u8()
}

fn put_look(key: &NameKey, w: &mut Writer) {
    key.put(w);
}

fn look_of(r: &mut Reader<'_>) -> Result<NameKey, CodecError> {
    NameKey::take(r)
}

pub struct ProducedModels {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    targets: crate::rework::Targets,
    fields: Fields,
    shown: Shown<(u8, u32, u8, u64)>,
    keyed: Keyed,
    designs_bank: Banked<DesignKey, 4>,
    rockets_bank: Banked<RocketKey, 3>,
    uncounted: dataset::uncounted::Uncounted,
    reasons: Kept<DesignKey, u8>,
    held_reasons: Kept<DesignKey, u8>,
    looks: Kept<LookKey, NameKey>,
    told: handover::Scalars,
    refused: bool,
    kept_held_reasons: bool,
    recorded_countries: HashSet<u32>,
    now_designs: BTreeMap<DesignKey, (DesignRow, u32)>,
    now_rockets: BTreeMap<RocketKey, RocketRow>,
    emitted: HashMap<u32, HashMap<(u8, u32, u8, u64), RowKey>>,
    unplaced: BTreeSet<u32>,
    last_lines_unknown: (bool, bool, u8),
    last_rocket_unknown: (bool, bool),
    last_world_rockets: bool,
    last_lines_cov: Option<ProductionCoverage>,
    last_rocket_run_cov: Option<ProductionCoverage>,
    last_hour: Option<i32>,
    arch_tokens: HashSet<u32>,
    aux_complete: [bool; 3],
}

fn merged(banked: Option<&[i64; 4]>, reason: u8, now: Option<DesignRow>, purpose: u8) -> DesignRow {
    let Some(&[units, inexact, spent, unknown]) = banked else {
        return now.unwrap_or(DesignRow { purpose, ..DesignRow::default() });
    };
    let before = DesignRow { purpose, units, inexact_rows: inexact, spent: (unknown == 0).then_some(spent), spent_reason: reason };
    let Some(now) = now else { return before };
    DesignRow {
        purpose,
        units: before.units.saturating_add(now.units),
        inexact_rows: before.inexact_rows.saturating_add(now.inexact_rows),
        spent: before.spent.zip(now.spent).map(|(a, b)| a.saturating_add(b)),
        spent_reason: if now.spent.is_none() { now.spent_reason } else { before.spent_reason },
    }
}

impl ProducedModels {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            targets: crate::rework::Targets::default(),
            names,
            definitions,
            fields: Fields::new(),
            shown: Shown::compact(table_columns()),
            keyed: Keyed::default(),
            designs_bank: Banked::default(),
            uncounted: dataset::uncounted::Uncounted::new(),
            rockets_bank: Banked::default(),
            reasons: Kept::new(),
            held_reasons: Kept::new(),
            looks: Kept::new(),
            told: handover::Scalars::default(),
            refused: true,
            kept_held_reasons: false,
            recorded_countries: HashSet::new(),
            now_designs: BTreeMap::new(),
            now_rockets: BTreeMap::new(),
            emitted: HashMap::new(),
            unplaced: BTreeSet::new(),
            last_lines_unknown: (false, false, 0),
            last_rocket_unknown: (false, false),
            last_world_rockets: false,
            last_lines_cov: None,
            last_rocket_run_cov: None,
            last_hour: None,
            arch_tokens: HashSet::new(),
            aux_complete: [false; 3],
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.keyed.clear();
        self.emitted.clear();
        self.arch_tokens.clear();
        self.unplaced.clear();
        self.recorded_countries.clear();
        self.now_designs.clear();
        self.now_rockets.clear();
        self.designs.forget();
        self.refused = true;
    }

    fn unread(&mut self) {
        self.designs_bank.unread();
        self.rockets_bank.unread();
    }

    fn read_cov(&self, coverage: &In<'_>, key: u128) -> Option<ProductionCoverage> {
        if !coverage.complete() {
            return None;
        }
        let slot = coverage.find(key)?;
        let hour = |col| coverage.number(col, slot).and_then(|v| i32::try_from(v).ok());
        Some(ProductionCoverage {
            observation: hour(self.fields.cov_obs),
            units_unknown_from: hour(self.fields.cov_units),
            spending_unknown_from: hour(self.fields.cov_spend),
            reason: coverage.number(self.fields.cov_reason, slot).and_then(|v| u8::try_from(v).ok()).unwrap_or(0),
        })
    }

    fn archetype_of(&self, definitions: &In<'_>, recorded: u32, variant: u64) -> u32 {
        if recorded > 0 {
            return recorded;
        }
        if !definitions.complete() {
            return 0;
        }
        definitions.find(u128::from(variant)).and_then(|slot| definitions.number(self.fields.def_archetype, slot)).and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
    }

    fn look(&mut self, at: &Hour<'_>, (id, kind, variant): LookKey, fresh: Option<u32>) -> (NameKey, [Cell; NAMED], bool) {
        let (design, equipment) = match (fresh, self.looks.get(&(id, kind, variant)).map(NameKey::list)) {
            (None, Some([design, equipment, ..])) => (design.clone(), equipment.clone()),
            (token, _) => {
                let holders = at.holders();
                let (_, design) = self.designs.design_keyed(at, holders, variant);
                let token = token.unwrap_or_else(|| self.archetype_of(&at.input(DEFINITIONS), 0, variant));
                if token != 0 {
                    self.arch_tokens.insert(token);
                }
                (design, type_key(token, &at.input(LEXICAL), self.fields.literal))
            }
        };
        let targets = self.targets.key(&equipment);
        let key = NameKey::List(vec![design, equipment, targets]);
        if self.looks.get(&(id, kind, variant)) != Some(&key) {
            self.looks.insert((id, kind, variant), key.clone());
        }
        let cells = model_cells(&self.names, &self.definitions, &key).unwrap_or(UNNAMED);
        let recorded = matches!(key.list().get(1).and_then(NameKey::spelled), Some(Spelled::Spelling(_)));
        (key, cells, recorded)
    }

    fn active_ids(&self) -> BTreeSet<u32> {
        let mut ids: BTreeSet<u32> = self.recorded_countries.iter().copied().collect();
        ids.extend(self.now_designs.keys().map(|&(id, ..)| id));
        ids.extend(self.designs_bank.banked_keys().map(|&(id, ..)| id));
        ids.extend(self.now_rockets.keys().map(|&(id, _)| id));
        ids.extend(self.rockets_bank.banked_keys().map(|&(id, _)| id));
        ids
    }

    fn id_active(&self, id: u32) -> bool {
        self.recorded_countries.contains(&id)
            || self.now_designs.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some()
            || self.designs_bank.banked_range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some()
            || self.now_rockets.range((id, 0)..=(id, u64::MAX)).next().is_some()
            || self.rockets_bank.banked_range((id, 0)..=(id, u64::MAX)).next().is_some()
    }

    fn emit_slot(&mut self, at: &Hour<'_>, slot: u32, lines_cov: Option<ProductionCoverage>, rocket_run_cov: Option<ProductionCoverage>, world_rockets: bool) {
        let holders = at.holders();
        let (coverage, definitions) = (at.input(COVERAGE), at.input(DEFINITIONS));
        let old = self.emitted.remove(&slot);
        let Some(country) = holders.country(slot) else {
            if let Some(old) = old {
                for (id, key) in old {
                    self.shown.remove(id);
                    self.keyed.forget(&key);
                }
            }
            return;
        };
        let ids: Vec<u32> = holders.holding().ids_of_slot(slot).filter(|&id| self.id_active(id)).collect();
        if ids.is_empty() {
            if let Some(old) = old {
                for (id, key) in old {
                    self.shown.remove(id);
                    self.keyed.forget(&key);
                }
            }
            return;
        }
        let recorded = ids.iter().any(|id| self.recorded_countries.contains(id));
        let rocket_own = ids.iter().find_map(|&id| self.read_cov(&coverage, u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET)));
        let missed = self.designs_bank.missed() || self.rockets_bank.missed();
        let c_flags = i64::from(recorded) | (i64::from(world_rockets) << 1) | if missed { MISSED_AT_LOAD } else { 0 };
        let cov_payload = encode_coverages(lines_cov, rocket_own, rocket_run_cov);
        let cov_cell = Text::new(cov_payload.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
        let c_key = RowKey::new(format!("C/{}", country.key.as_str()));
        let mut c_cells = vec![country.cells[0].clone()];
        c_cells.extend(UNNAMED.into_iter().skip(1));
        let flags = match missed {
            true => Value::partial(Fixed::from(c_flags), reason(&self.uncounted.reason().unwrap_or_else(|| crate::produced::MISSED_AT_LOAD.to_owned())), widget_data::Bound::AtLeast),
            false => Value::known(Fixed::from(c_flags)),
        };
        c_cells.extend([Cell::Value(flags), cov_cell]);

        let mut new_emitted: HashMap<(u8, u32, u8, u64), RowKey> = HashMap::new();
        let c_id = (0, slot, 0, 0);
        self.keyed.set(&c_key, NameKey::Code(COUNTRY_ROW));
        self.shown.set(c_id, c_key.clone(), c_cells);
        new_emitted.insert(c_id, c_key);

        let mut models: Vec<(u8, u64, u32, String, i64, Option<u32>)> = Vec::new();
        for &id in &ids {
            let mut dkeys: BTreeSet<DesignKey> = self.now_designs.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).map(|(&k, _)| k).collect();
            dkeys.extend(self.designs_bank.banked_range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).map(|(&k, _)| k));
            let mut by_variant: BTreeMap<u64, (Vec<DesignRow>, Option<u32>)> = BTreeMap::new();
            for key in dkeys {
                let reason = self.reasons.get(&key).copied().unwrap_or(0);
                let now = self.now_designs.get(&key).copied();
                let row = merged(self.designs_bank.banked(&key), reason, now.map(|(r, _)| r), key.2);
                let entry = by_variant.entry(key.1).or_insert_with(|| (Vec::new(), None));
                entry.0.push(row);
                if let Some((_, arch)) = now {
                    entry.1 = Some(entry.1.unwrap_or(0).max(arch));
                }
            }
            for (variant, (rows, arch)) in by_variant {
                let fresh = arch.map(|a| self.archetype_of(&definitions, a, variant));
                models.push((DESIGN, variant, id, encode_design_rows(&rows), 0, fresh));
            }

            let mut rkeys: BTreeSet<RocketKey> = self.now_rockets.range((id, 0)..=(id, u64::MAX)).map(|(&k, _)| k).collect();
            rkeys.extend(self.rockets_bank.banked_range((id, 0)..=(id, u64::MAX)).map(|(&k, _)| k));
            for key in rkeys {
                let now = self.now_rockets.get(&key).copied();
                let row = match (self.rockets_bank.banked(&key), now) {
                    (None, Some(now)) => now,
                    (Some(&[units, inexact, spent]), now) => {
                        let now = now.unwrap_or(RocketRow { units: 0, units_exact: true, spent: 0 });
                        RocketRow { units: units.saturating_add(now.units), units_exact: inexact == 0 && now.units_exact, spent: spent.saturating_add(now.spent) }
                    }
                    (None, None) => continue,
                };
                let fresh = now.map(|_| self.archetype_of(&definitions, 0, key.1));
                models.push((ROCKET, key.1, id, encode_rocket_row(row), 2, fresh));
            }
        }

        let country_key = country.key.as_str().to_owned();
        for (kind, variant, id, payload, flag, fresh) in models {
            let (name_key, named, recorded) = self.look(at, (id, kind, variant), fresh);
            let payload = Text::new(payload.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
            let letter = if kind == DESIGN { 'd' } else { 'r' };
            let m_key = RowKey::new(format!("M/{country_key}/{letter}:{variant}"));
            let mut cells = named.to_vec();
            cells.extend([Cell::Value(Value::known(Fixed::from(i64::from(recorded) | flag))), payload]);
            let m_id = (1, slot, kind, variant);
            self.keyed.set(&m_key, name_key);
            self.shown.set(m_id, m_key.clone(), cells);
            new_emitted.insert(m_id, m_key);
        }

        if let Some(old) = old {
            let keep_keys: HashSet<&RowKey> = new_emitted.values().collect();
            for (id, key) in old {
                if !new_emitted.contains_key(&id) {
                    self.shown.remove(id);
                }
                if !keep_keys.contains(&key) {
                    self.keyed.forget(&key);
                }
            }
        }
        self.emitted.insert(slot, new_emitted);
    }

    fn emit_model(&mut self, at: &Hour<'_>, slot: u32, id: u32, kind: u8, variant: u64) {
        let Some(country_key) = at.holders().country(slot).map(|c| c.key.as_str().to_owned()) else {
            return;
        };
        let definitions = at.input(DEFINITIONS);
        let m_id = (1, slot, kind, variant);
        let built: Option<(String, i64, Option<u32>)> = if kind == DESIGN {
            let mut purposes: BTreeSet<u8> = self.now_designs.range((id, variant, 0)..=(id, variant, u8::MAX)).map(|(&(_, _, p), _)| p).collect();
            purposes.extend(self.designs_bank.banked_range((id, variant, 0)..=(id, variant, u8::MAX)).map(|(&(_, _, p), _)| p));
            if purposes.is_empty() {
                None
            } else {
                let mut rows = Vec::with_capacity(purposes.len());
                let mut arch: Option<u32> = None;
                for purpose in purposes {
                    let key = (id, variant, purpose);
                    let reason = self.reasons.get(&key).copied().unwrap_or(0);
                    let now = self.now_designs.get(&key).copied();
                    rows.push(merged(self.designs_bank.banked(&key), reason, now.map(|(r, _)| r), purpose));
                    if let Some((_, a)) = now {
                        arch = Some(arch.unwrap_or(0).max(a));
                    }
                }
                let fresh = arch.map(|a| self.archetype_of(&definitions, a, variant));
                Some((encode_design_rows(&rows), 0, fresh))
            }
        } else {
            let key = (id, variant);
            let now = self.now_rockets.get(&key).copied();
            match (self.rockets_bank.banked(&key), now) {
                (None, Some(now)) => {
                    let fresh = Some(self.archetype_of(&definitions, 0, variant));
                    Some((encode_rocket_row(now), 2, fresh))
                }
                (Some(&[units, inexact, spent]), now) => {
                    let now_row = now.unwrap_or(RocketRow { units: 0, units_exact: true, spent: 0 });
                    let row = RocketRow { units: units.saturating_add(now_row.units), units_exact: inexact == 0 && now_row.units_exact, spent: spent.saturating_add(now_row.spent) };
                    let fresh = now.map(|_| self.archetype_of(&definitions, 0, variant));
                    Some((encode_rocket_row(row), 2, fresh))
                }
                (None, None) => None,
            }
        };

        if let Some((payload, flag, fresh)) = built {
            let (name_key, named, recorded) = self.look(at, (id, kind, variant), fresh);
            let payload = Text::new(payload.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
            let letter = if kind == DESIGN { 'd' } else { 'r' };
            let m_key = RowKey::new(format!("M/{country_key}/{letter}:{variant}"));
            let mut cells = named.to_vec();
            cells.extend([Cell::Value(Value::known(Fixed::from(i64::from(recorded) | flag))), payload]);
            self.keyed.set(&m_key, name_key);
            self.shown.set(m_id, m_key.clone(), cells);
            if let Some(slot_map) = self.emitted.get_mut(&slot)
                && let Some(prev_key) = slot_map.insert(m_id, m_key.clone())
                && prev_key != m_key
            {
                self.keyed.forget(&prev_key);
            }
        } else {
            self.shown.remove(m_id);
            if let Some(slot_map) = self.emitted.get_mut(&slot)
                && let Some(prev_key) = slot_map.remove(&m_id)
            {
                self.keyed.forget(&prev_key);
            }
        }
    }

    fn populate_unplaced(&mut self, at: &Hour<'_>) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&at.holders().holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (totals, countries, coverage, rockets) = (at.input(TOTALS), at.input(COUNTRIES), at.input(COVERAGE), at.input(ROCKETS));
        let run = u128::from(ProductionCoverageRow::RUN);
        let lines_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::LINES));
        let rocket_run_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::ROCKET));
        let world_rockets = rockets.complete() && rockets.find(0).is_some();
        let unknown = |cov: Option<ProductionCoverage>| cov.map_or((false, false, 0), |cov| (cov.units_unknown_from.is_some_and(|from| from <= at.hour), cov.spending_unknown_from.is_some_and(|from| from <= at.hour), cov.reason));
        let (lines_units, lines_spending, lines_reason) = unknown(lines_cov);
        let (run_units, run_spending, _) = unknown(rocket_run_cov);
        self.last_lines_unknown = (lines_units, lines_spending, lines_reason);
        self.last_rocket_unknown = (run_units, run_spending);
        self.last_world_rockets = world_rockets;
        self.last_lines_cov = lines_cov;
        self.last_rocket_run_cov = rocket_run_cov;
        self.aux_complete = [at.input(DEFINITIONS).complete(), coverage.complete(), at.input(LEXICAL).complete()];

        self.recorded_countries.clear();
        if countries.complete() {
            for (_, key) in countries.rows() {
                self.recorded_countries.insert(key as u32);
            }
        }

        self.now_designs.clear();
        let mut held_designs: Vec<(DesignKey, [i64; 4])> = Vec::new();
        let mut held_reasons: BTreeMap<DesignKey, u8> = BTreeMap::new();
        if totals.complete() {
            self.designs_bank.fresh();
            for (row_slot, key) in totals.rows() {
                let id = (key >> 72) as u32;
                let variant = (key >> 8) as u64;
                let purpose = key as u8;
                let units_opt = totals.number(self.fields.units, row_slot);
                let inexact = totals.number(self.fields.inexact_rows, row_slot).unwrap_or(1) + i64::from(units_opt.is_none());
                let spent = totals.number(self.fields.spent, row_slot);
                let spent_reason = totals.number(self.fields.spent_reason, row_slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0);
                let row = DesignRow { purpose, units: units_opt.unwrap_or(0), inexact_rows: inexact, spent, spent_reason };
                let arch = totals.number(self.fields.archetype, row_slot).filter(|&t| t > 0).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
                let spent_unknown = spent.is_none() || lines_spending;
                held_designs.push(((id, variant, purpose), [row.units, inexact + i64::from(lines_units), spent.unwrap_or(0), i64::from(spent_unknown)]));
                if spent_unknown {
                    held_reasons.insert((id, variant, purpose), if spent.is_none() { spent_reason } else { lines_reason });
                }
                self.now_designs.insert((id, variant, purpose), (row, arch));
            }
            self.designs_bank.hold_all(held_designs);
            self.held_reasons.retain(|key, _| held_reasons.contains_key(key));
            for (key, reason) in held_reasons {
                if self.held_reasons.get(&key) != Some(&reason) {
                    self.held_reasons.insert(key, reason);
                }
            }
        } else {
            self.designs_bank.stale();
        }

        self.now_rockets.clear();
        if world_rockets {
            self.rockets_bank.fresh();
            let mut held_rockets: Vec<(RocketKey, [i64; 3])> = Vec::new();
            for (row_slot, key) in rockets.rows() {
                if key == 0 {
                    continue;
                }
                let id = (key >> 64) as u32;
                let variant = key as u64;
                let units_opt = rockets.number(self.fields.rocket_units, row_slot);
                let rocket = RocketRow {
                    units: units_opt.unwrap_or(0),
                    units_exact: units_opt.is_some() && rockets.number(self.fields.rocket_exact, row_slot) == Some(1),
                    spent: rockets.number(self.fields.rocket_spent, row_slot).unwrap_or(0),
                };
                let own_cov = self.read_cov(&coverage, u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET));
                let (own_units, own_spending, _) = unknown(own_cov);
                let inexact = !rocket.units_exact || run_units || own_units || run_spending || own_spending;
                held_rockets.push(((id, variant), [rocket.units, i64::from(inexact), rocket.spent]));
                let entry = self.now_rockets.entry((id, variant)).or_insert(RocketRow { units: 0, units_exact: true, spent: 0 });
                entry.units = entry.units.saturating_add(rocket.units);
                entry.units_exact &= rocket.units_exact;
                entry.spent = entry.spent.saturating_add(rocket.spent);
            }
            self.rockets_bank.hold_all(held_rockets);
        } else {
            self.rockets_bank.stale();
        }

        let all_ids = self.active_ids();
        self.emitted.clear();
        self.arch_tokens.clear();
        self.unplaced.clear();
        let before: Vec<(u8, u32, u8, u64)> = self.shown.ids().collect();
        let mut slots: BTreeSet<u32> = BTreeSet::new();
        for id in all_ids {
            let mut placed = false;
            for slot in holders.holding().slots_of_id(id) {
                if holders.country(slot).is_some() {
                    slots.insert(slot);
                    placed = true;
                }
            }
            if !placed {
                self.unplaced.insert(id);
            }
        }
        for slot in slots {
            self.emit_slot(at, slot, lines_cov, rocket_run_cov, world_rockets);
        }
        let shown_ids: HashSet<(u8, u32, u8, u64)> = self.emitted.values().flat_map(|m| m.keys().copied()).collect();
        for id in before.into_iter().filter(|id| !shown_ids.contains(id)) {
            self.shown.remove(id);
        }
        let shown_keys: HashSet<String> = self.emitted.values().flat_map(|m| m.values()).map(|k| k.as_str().to_owned()).collect();
        self.keyed.retain(|row| shown_keys.contains(row));
        self.populate_unplaced(at);
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn settle_all(&mut self) {
        self.designs_bank.settle();
        self.rockets_bank.settle();
        self.uncounted.settle();
        self.reasons.settle();
        self.held_reasons.settle();
        self.looks.settle();
        self.keyed.settle();
    }
}

impl Fold for ProducedModels {
    fn hour(&mut self, at: &Hour<'_>) {
        self.last_hour = Some(at.hour);
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            self.unread();
            return self.refuse(&why);
        }
        let links = at.input(LINKS);
        if !links.complete() {
            let why = links.refusal();
            self.unread();
            return self.refuse(&why);
        }
        let (totals, countries, coverage, rockets) = (at.input(TOTALS), at.input(COUNTRIES), at.input(COVERAGE), at.input(ROCKETS));
        if !totals.complete() && !countries.complete() {
            self.designs_bank.stale();
            let why = totals.refusal();
            return self.refuse(&why);
        }
        let targets_changed = self.targets.refresh(&at.input(DEFINITIONS), &at.input(LEXICAL), at.fresh || self.refused);
        let run = u128::from(ProductionCoverageRow::RUN);
        let lines_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::LINES));
        let rocket_run_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::ROCKET));
        let world_rockets = rockets.complete() && rockets.find(0).is_some();
        let unknown = |cov: Option<ProductionCoverage>| cov.map_or((false, false, 0), |cov| (cov.units_unknown_from.is_some_and(|from| from <= at.hour), cov.spending_unknown_from.is_some_and(|from| from <= at.hour), cov.reason));
        let lines_unknown = unknown(lines_cov);
        let (run_units, run_spending, _) = unknown(rocket_run_cov);
        let rocket_unknown = (run_units, run_spending);

        let definitions = at.input(DEFINITIONS);
        let lexical = at.input(LEXICAL);
        let aux_now = [definitions.complete(), coverage.complete(), lexical.complete()];
        let lex_hit = !lexical.quiet()
            && (lexical.deleted().iter().any(|&(_, key)| self.arch_tokens.contains(&(key as u32)))
                || lexical.touched().iter().any(|&(_, key)| self.arch_tokens.contains(&(key as u32))));

        let rebuild_all = self.refused
            || at.fresh
            || holders.whole()
            || holders.renamed()
            || changed.all
            || targets_changed
            || !totals.complete()
            || !countries.complete()
            || totals.whole
            || totals.moved
            || countries.whole
            || countries.moved
            || rockets.whole
            || rockets.moved
            || world_rockets != self.last_world_rockets
            || lines_unknown != self.last_lines_unknown
            || rocket_unknown != self.last_rocket_unknown
            || lines_cov != self.last_lines_cov
            || rocket_run_cov != self.last_rocket_run_cov
            || aux_now != self.aux_complete
            || definitions.whole
            || definitions.moved
            || coverage.whole
            || coverage.moved
            || lexical.whole
            || lexical.moved
            || lex_hit;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if rebuild_all {
            self.rebuild(at);
            return;
        }
        let (lines_units, lines_spending, lines_reason) = lines_unknown;
        let mut dirty_models: BTreeSet<(u32, u8, u64)> = BTreeSet::new();
        let mut dirty_ids: BTreeSet<u32> = BTreeSet::new();
        let mut dirty_slots: BTreeSet<u32> = BTreeSet::new();
        let mut country_row_dirty_ids: BTreeSet<u32> = BTreeSet::new();
        if !countries.quiet() {
            for &(_, key) in countries.deleted() {
                let id = key as u32;
                if self.recorded_countries.remove(&id) {
                    country_row_dirty_ids.insert(id);
                    dirty_ids.insert(id);
                }
            }
            for (_, key) in countries.touched() {
                let id = key as u32;
                if self.recorded_countries.insert(id) {
                    country_row_dirty_ids.insert(id);
                    dirty_ids.insert(id);
                }
            }
        }
        if !totals.quiet() {
            for &(_, key) in totals.deleted() {
                let dkey = ((key >> 72) as u32, (key >> 8) as u64, key as u8);
                if self.now_designs.remove(&dkey).is_some() {
                    self.designs_bank.release(&dkey);
                    self.held_reasons.remove(&dkey);
                    dirty_models.insert((dkey.0, DESIGN, dkey.1));
                    dirty_ids.insert(dkey.0);
                }
            }
            for (row_slot, key) in totals.touched() {
                let id = (key >> 72) as u32;
                let variant = (key >> 8) as u64;
                let purpose = key as u8;
                let units_opt = totals.number(self.fields.units, row_slot);
                let inexact = totals.number(self.fields.inexact_rows, row_slot).unwrap_or(1) + i64::from(units_opt.is_none());
                let spent = totals.number(self.fields.spent, row_slot);
                let spent_reason = totals.number(self.fields.spent_reason, row_slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0);
                let row = DesignRow { purpose, units: units_opt.unwrap_or(0), inexact_rows: inexact, spent, spent_reason };
                let arch = totals.number(self.fields.archetype, row_slot).filter(|&t| t > 0).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
                let dkey = (id, variant, purpose);
                let spent_unknown = spent.is_none() || lines_spending;
                self.designs_bank.hold(dkey, [row.units, inexact + i64::from(lines_units), spent.unwrap_or(0), i64::from(spent_unknown)]);
                if spent_unknown {
                    let r = if spent.is_none() { spent_reason } else { lines_reason };
                    if self.held_reasons.get(&dkey) != Some(&r) {
                        self.held_reasons.insert(dkey, r);
                    }
                } else {
                    self.held_reasons.remove(&dkey);
                }
                if self.now_designs.insert(dkey, (row, arch)) != Some((row, arch)) {
                    dirty_models.insert((id, DESIGN, variant));
                    dirty_ids.insert(id);
                }
            }
        }
        if world_rockets && !rockets.quiet() {
            for &(_, key) in rockets.deleted() {
                if key == 0 {
                    continue;
                }
                let rkey = ((key >> 64) as u32, key as u64);
                if self.now_rockets.remove(&rkey).is_some() {
                    self.rockets_bank.release(&rkey);
                    dirty_models.insert((rkey.0, ROCKET, rkey.1));
                    dirty_ids.insert(rkey.0);
                }
            }
            for (row_slot, key) in rockets.touched() {
                if key == 0 {
                    continue;
                }
                let id = (key >> 64) as u32;
                let variant = key as u64;
                let units_opt = rockets.number(self.fields.rocket_units, row_slot);
                let rocket = RocketRow {
                    units: units_opt.unwrap_or(0),
                    units_exact: units_opt.is_some() && rockets.number(self.fields.rocket_exact, row_slot) == Some(1),
                    spent: rockets.number(self.fields.rocket_spent, row_slot).unwrap_or(0),
                };
                let own_cov = self.read_cov(&coverage, u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET));
                let (own_units, own_spending, _) = unknown(own_cov);
                let inexact = !rocket.units_exact || run_units || own_units || run_spending || own_spending;
                self.rockets_bank.hold((id, variant), [rocket.units, i64::from(inexact), rocket.spent]);
                if self.now_rockets.insert((id, variant), rocket) != Some(rocket) {
                    dirty_models.insert((id, ROCKET, variant));
                    dirty_ids.insert(id);
                }
            }
        }
        let mut dirty_variants: HashSet<u64> = changed.variants.iter().copied().collect();
        if !definitions.quiet() {
            for &(_, key) in definitions.deleted() {
                dirty_variants.insert(key as u64);
            }
            for (_, key) in definitions.touched() {
                dirty_variants.insert(key as u64);
            }
        }
        if !coverage.quiet() {
            for (_, key) in coverage.deleted().iter().copied().chain(coverage.touched()) {
                let id = (key >> 8) as u32;
                if id != ProductionCoverageRow::RUN {
                    country_row_dirty_ids.insert(id);
                    dirty_ids.insert(id);
                    if world_rockets {
                        for (&(rid, variant), &rocket) in self.now_rockets.range((id, 0)..=(id, u64::MAX)) {
                            let own_cov = self.read_cov(&coverage, u128::from(rid) << 8 | u128::from(ProductionCoverageRow::ROCKET));
                            let (own_units, own_spending, _) = unknown(own_cov);
                            let inexact = !rocket.units_exact || run_units || own_units || run_spending || own_spending;
                            self.rockets_bank.hold((rid, variant), [rocket.units, i64::from(inexact), rocket.spent]);
                            dirty_models.insert((rid, ROCKET, variant));
                        }
                    }
                }
            }
        }
        if !dirty_variants.is_empty() {
            for &(id, variant, _) in self.now_designs.keys().chain(self.designs_bank.banked_keys()) {
                if dirty_variants.contains(&variant) {
                    dirty_models.insert((id, DESIGN, variant));
                    dirty_ids.insert(id);
                }
            }
            for &(id, variant) in self.now_rockets.keys().chain(self.rockets_bank.banked_keys()) {
                if dirty_variants.contains(&variant) {
                    dirty_models.insert((id, ROCKET, variant));
                    dirty_ids.insert(id);
                }
            }
        }
        for &slot in holders.changed() {
            dirty_slots.insert(slot);
            for id in holders.holding().ids_of_slot(slot) {
                dirty_ids.insert(id);
            }
        }
        if !holders.changed().is_empty() {
            dirty_ids.extend(self.unplaced.iter().copied());
            dirty_ids.extend(self.active_ids().into_iter().filter(|&id| !holders.holding().slots_of_id(id).any(|slot| holders.country(slot).is_some())));
        }
        if dirty_ids.is_empty() && dirty_slots.is_empty() {
            return;
        }
        let mut incremental: Vec<(u32, u32, u8, u64)> = Vec::new();
        for id in dirty_ids {
            let active = self.id_active(id);
            let mut placed = false;
            for slot in holders.holding().slots_of_id(id) {
                if holders.country(slot).is_some() {
                    placed = true;
                    let can_incremental = active
                        && !country_row_dirty_ids.contains(&id)
                        && !dirty_slots.contains(&slot)
                        && self.emitted.contains_key(&slot)
                        && holders.holding().ids_of_slot(slot).filter(|&other| self.id_active(other)).count() == 1;
                    if can_incremental {
                        for &(_, kind, variant) in dirty_models.range((id, 0, 0)..=(id, u8::MAX, u64::MAX)) {
                            incremental.push((slot, id, kind, variant));
                        }
                    } else {
                        dirty_slots.insert(slot);
                    }
                }
            }
            if active && !placed {
                self.unplaced.insert(id);
            } else {
                self.unplaced.remove(&id);
            }
        }
        for slot in &dirty_slots {
            self.emit_slot(at, *slot, lines_cov, rocket_run_cov, world_rockets);
        }
        for (slot, id, kind, variant) in incremental {
            if !dirty_slots.contains(&slot) {
                self.emit_model(at, slot, id, kind, variant);
            }
        }
        self.populate_unplaced(at);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_all();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_all();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.settle_all();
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

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        let held: Vec<(DesignKey, u8)> = self.held_reasons.iter().map(|(&key, &reason)| (key, reason)).collect();
        for (key, reason) in held {
            if self.reasons.get(&key).is_none() {
                self.reasons.insert(key, reason);
            }
        }
        self.held_reasons.clear();
        let lost = self.uncounted.restarted(seam, self.designs_bank.is_stale() || self.rockets_bank.is_stale());
        self.designs_bank.joined(lost);
        self.rockets_bank.joined(lost);
        self.refused = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.keyed.export(out)
            && self.reasons.export(REASONS, out, put_reason)
            && self.held_reasons.export(HELD_REASONS, out, put_reason)
            && self.looks.export(LOOKS, out, put_look)
            && self.designs_bank.export(DESIGNS_BANK, out)
            && self.rockets_bank.export(ROCKETS_BANK, out)
            && self.uncounted.export(UNCOUNTED, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let parts: Vec<u8> = [SCALARS, handover::SHOWN, handover::KEYS, REASONS, HELD_REASONS, LOOKS].into_iter().chain(DESIGNS_BANK..UNCOUNTED + dataset::uncounted::Uncounted::PARTS).collect();
        handover::claimed(records, &parts)?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the produced models' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("produced models' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.keyed.import(records)?;
        self.reasons.import(REASONS, records, reason_of)?;
        self.held_reasons.import(HELD_REASONS, records, reason_of)?;
        self.looks.import(LOOKS, records, look_of)?;
        self.designs_bank.import(DESIGNS_BANK, records)?;
        self.rockets_bank.import(ROCKETS_BANK, records)?;
        self.kept_held_reasons = self.designs_bank.holds_unread();
        self.uncounted.import(UNCOUNTED, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let keyed = self.keyed.changed(out);
        let reasons = self.reasons.changed(REASONS, out, put_reason);
        let held_reasons = self.held_reasons.changed(HELD_REASONS, out, put_reason);
        let looks = self.looks.changed(LOOKS, out, put_look);
        let designs = self.designs_bank.changed(DESIGNS_BANK, out);
        let rockets = self.rockets_bank.changed(ROCKETS_BANK, out);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        scalars && shown && keyed && reasons && held_reasons && looks && designs && rockets && uncounted
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.reasons.export_packed(REASONS, out, put_reason)
            && (!self.designs_bank.holds_unread() || self.held_reasons.export_packed(HELD_REASONS, out, put_reason))
            && self.looks.export_by_key(LOOKS, out, put_look)
            && self.designs_bank.export_kept(DESIGNS_BANK, out)
            && self.rockets_bank.export_kept(ROCKETS_BANK, out)
            && self.uncounted.export_packed(UNCOUNTED, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let parts: Vec<u8> = [REASONS, HELD_REASONS, LOOKS].into_iter().chain(DESIGNS_BANK..UNCOUNTED + dataset::uncounted::Uncounted::PARTS).collect();
        handover::claimed(records, &parts)?;
        self.reasons.import_packed(REASONS, records, reason_of)?;
        self.held_reasons.import_packed(HELD_REASONS, records, reason_of)?;
        self.looks.import_by_key(LOOKS, records, look_of)?;
        self.designs_bank.import_kept(DESIGNS_BANK, records)?;
        self.rockets_bank.import_kept(ROCKETS_BANK, records)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.kept_held_reasons = self.designs_bank.holds_unread();
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let reasons = self.reasons.changed_packed(REASONS, out, put_reason);
        let looks = self.looks.changed_by_key(LOOKS, out, put_look);
        let designs = self.designs_bank.changed_kept(DESIGNS_BANK, out);
        let rockets = self.rockets_bank.changed_kept(ROCKETS_BANK, out);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        let unread = self.designs_bank.holds_unread();
        let was = std::mem::replace(&mut self.kept_held_reasons, unread);
        if !(reasons && looks && designs && rockets && uncounted) {
            return false;
        }
        if unread {
            let mut blob = None;
            if !self.held_reasons.export_packed(HELD_REASONS, &mut |_, b| blob = Some(b.to_vec()), put_reason) {
                return false;
            }
            out(handover::key(HELD_REASONS, 0), blob.as_deref());
        } else if was {
            out(handover::key(HELD_REASONS, 0), None);
        }
        true
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn shed(&mut self) {
        self.shown.shrink_excess();
        for map in self.emitted.values_mut() {
            map.shrink_to_fit();
        }
        self.emitted.shrink_to_fit();
        self.recorded_countries.shrink_to_fit();
        self.arch_tokens.shrink_to_fit();
    }

    fn next_wake(&self) -> Option<i32> {
        let Some(hour) = self.last_hour else {
            return Some(i32::MIN);
        };
        if self.refused {
            return Some(i32::MIN);
        }
        let mut wake: Option<i32> = None;
        for cov in [self.last_lines_cov, self.last_rocket_run_cov].into_iter().flatten() {
            for from in [cov.units_unknown_from, cov.spending_unknown_from].into_iter().flatten() {
                if from > hour {
                    wake = Some(wake.map_or(from, |w| w.min(from)));
                }
            }
        }
        wake
    }
}

fn split_text_value(cell: &Cell) -> (Option<String>, Option<String>) {
    match cell {
        Cell::Text(TextValue::Known(t)) => (Some(t.as_str().to_owned()), None),
        Cell::Text(TextValue::Partial { text, reason, .. }) => (Some(text.as_str().to_owned()), Some(reason.as_str().to_owned())),
        Cell::Text(TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason)) => (None, Some(reason.as_str().to_owned())),
        _ => (None, None),
    }
}

pub fn read_country_snapshot(state: &State, subject: &str, hour: i32, allow_tag_fallback: bool) -> Result<Option<CountryProducedSnapshot>, String> {
    if let Some(why) = state.missing.as_deref() {
        return Err(why.to_owned());
    }
    let table = &state.table;
    let (Some(c_name), Some(c_type), Some(c_flags), Some(c_payload)) =
        (table.column(NAME.key), table.column(TYPE_NAME.key), table.column(FLAGS.key), table.column(PAYLOAD.key))
    else {
        return Err("Produced models were not read".to_owned());
    };
    let exact = RowKey::new(format!("C/{subject}"));
    let holder_row = if let Some(pos) = table.position(&exact) {
        Some((pos, subject.to_owned()))
    } else if allow_tag_fallback {
        let tag = subject.split_once('#').map_or(subject, |(t, _)| t);
        let prefix = format!("C/{tag}#");
        let matches: Vec<(usize, String)> = table
            .rows()
            .iter()
            .enumerate()
            .filter_map(|(idx, row)| row.key.as_str().strip_prefix(&prefix).map(|slot| (idx, format!("{tag}#{slot}"))))
            .collect();
        if matches.len() == 1 { matches.into_iter().next() } else { None }
    } else {
        None
    };
    let Some((c_idx, holder_key)) = holder_row else {
        return Ok(None);
    };
    let (country_name, _) = split_text_value(table.cell(c_idx, c_name));
    let flags = table.cell(c_idx, c_flags).value().and_then(Value::measured).map_or(0, Fixed::units);
    let country_recorded = flags & 1 != 0;
    let world_rockets = flags & 2 != 0;
    let cov_text = table.cell(c_idx, c_payload).text().and_then(TextValue::text).map_or("", Text::as_str);
    let (lines_coverage, rocket_coverage) = decode_coverages(cov_text)?;

    let model_prefix = format!("M/{holder_key}/");
    let mut models = BTreeMap::new();
    for (idx, row) in table.rows().iter().enumerate() {
        let Some(rest) = row.key.as_str().strip_prefix(&model_prefix) else { continue };
        let Some((kind_str, var_str)) = rest.split_once(':') else { continue };
        let Ok(variant) = var_str.parse::<u64>() else { continue };
        let rocket = kind_str == "r";
        let (name, name_reason) = split_text_value(table.cell(idx, c_name));
        let (type_name, type_reason) = split_text_value(table.cell(idx, c_type));
        let m_flags = table.cell(idx, c_flags).value().and_then(Value::measured).map_or(0, Fixed::units);
        let type_recorded = m_flags & 1 != 0;
        let payload = table.cell(idx, c_payload).text().and_then(TextValue::text).map_or("", Text::as_str);
        let (design_rows, rocket_row) = if rocket {
            (Vec::new(), Some(decode_rocket_row(payload)?))
        } else {
            (decode_design_rows(payload)?, None)
        };
        models.insert(
            (rocket, variant),
            ProducedDesignSnapshot { variant, rocket, name, name_reason, type_name, type_reason, type_recorded, design_rows, rocket_row },
        );
    }
    let missed_at_load = flags & i128::from(MISSED_AT_LOAD) != 0;
    Ok(Some(CountryProducedSnapshot { hour, country_name, country_recorded, world_rockets, lines_coverage, rocket_coverage, models, missed_at_load }))
}
