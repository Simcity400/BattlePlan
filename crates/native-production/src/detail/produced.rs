use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::categories;
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs, design_of_key};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::production_detail::{
    CountryProducedSnapshot, DesignRow, ProducedDesignSnapshot, ProductionCoverage, RocketRow, decode_design_rows, decode_rocket_row, encode_design_rows, encode_rocket_row,
};
use replay_data::rows::{ProductionCoverageRow, TableId};
use widget_core::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_core::{Fixed, Text, TextValue, Value};

use crate::organisations::spell_token;
use crate::spending::{DEFINITIONS_INPUT, stirred};

pub const TYPE_NAME: ColumnSpec = ColumnSpec::new("type-name", CellKind::Text, "Recorded equipment type name for a produced model row").label("Type");
pub const REWORKS: ColumnSpec = ColumnSpec::new(
    "reworks",
    CellKind::Value,
    "1 when the recorded equipment definitions let the design's type be made by converting or refitting other equipment (it or a variant of it has module slots or converts from another type), 0 when they do not",
)
.label("Converts Or Refits");
pub const TYPE_KEY: ColumnSpec = ColumnSpec::new("type-key", CellKind::Text, "The game's key of the design's equipment type (its archetype), for grouping in any language; not recorded when the type's token has no spelling").label("Type Key");
pub const FLAGS: ColumnSpec = ColumnSpec::new(
    "flags",
    CellKind::Value,
    "Packed boolean flags (country: recorded|world_rockets|missed_at_load, the last set when a load missed hours so every total is at least its amount; model: type_recorded|rocket)",
)
.label("Flags");
pub const PAYLOAD: ColumnSpec = ColumnSpec::new("payload", CellKind::Text, "Encoded production totals or coverage payload for this country or model; a model's totals run from the branch's start, across loads").label("Payload");

const COLUMNS: [ColumnSpec; 10] = [NAME, TYPE_NAME, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, TYPE_KEY, REWORKS, FLAGS, PAYLOAD];

const NAMED: usize = 8;
const UNNAMED: [Cell; NAMED] = [Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty];

pub static PRODUCED_MODELS: Descriptor = Descriptor {
    name: "production.produced-models",
    version: 2,
    title: "Equipment produced by model",
    shape: Shape::Table,
    key: "Country summary row C/TAG#slot and model rows M/TAG#slot/d:variant or M/TAG#slot/r:variant for every held country with recorded production in the branch",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks, or both ProductionTotals and ProductionCountryTotals are not complete. Missing RocketProductionOutput marks world rockets unavailable while keeping factory-produced designs. Missing design or equipment type names are marked not recorded with their reason without hiding recorded units or IC. The recorder counts ProductionTotals and RocketProductionOutput from zero at each run; a carried join hands this fold the branch's totals so far, with what the run's coverage left unknown, and they are added to the new run's; when the join missed hours the country row says so and every total is at least its amount. Designs and types are named from their kept keys when the file is read, so a design only an earlier run produced keeps its names",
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

fn decode_coverages(text: &str) -> Result<(Option<ProductionCoverage>, [Option<ProductionCoverage>; 2]), String> {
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
        Some(Spelled::Unspelled(token)) => {
            let why = TextValue::NotRecorded(reason(&format!("Lexical tokens lack equipment type token {token}")));
            (why.clone(), why)
        }
        Some(Spelled::Unread(why)) => (TextValue::NotRecorded(reason(why)), TextValue::NotRecorded(reason(why))),
        None => (TextValue::NotRecorded(reason(TYPE_UNRECORDED)), TextValue::NotRecorded(reason(TYPE_UNRECORDED))),
    }
}

fn model_cells(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<[Cell; NAMED]> {
    match key.list() {
        [design, kind] => {
            let design = design_of_key(names, definitions, design)?;
            let [factory, category, art, token] = design.category_cells(names);
            let (type_name, type_key) = type_look(names, definitions, kind);
            let reworks = match type_key.text().map(|key| definitions.equipment_reworkable(key.as_str())) {
                Some(Ok(Some(can))) => Cell::Value(Value::known(Fixed::integer(i128::from(can)))),
                Some(Ok(None)) => Cell::Value(Value::NotRecorded(reason("The recording's equipment definitions hold no such equipment type"))),
                Some(Err(why)) => Cell::Value(Value::NotRecorded(reason(&why))),
                None => Cell::Value(Value::NotRecorded(reason(TYPE_UNRECORDED))),
            };
            Some([design.name_cell(), Cell::Text(type_name), factory, category, art, token, Cell::Text(type_key), reworks])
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

#[derive(Default)]
struct SlotBucket {
    recorded: bool,
    rocket_own: Option<ProductionCoverage>,
}

pub struct ProducedModels {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    fields: Fields,
    shown: Shown<(u8, u32, u8, u64)>,
    keyed: Keyed,
    designs_bank: Banked<DesignKey, 4>,
    rockets_bank: Banked<RocketKey, 3>,
    reasons: Kept<DesignKey, u8>,
    held_reasons: Kept<DesignKey, u8>,
    looks: Kept<LookKey, NameKey>,
    told: handover::Scalars,
    refused: bool,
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
            names,
            definitions,
            fields: Fields::new(),
            shown: Shown::new(table_columns()),
            keyed: Keyed::default(),
            designs_bank: Banked::default(),
            rockets_bank: Banked::default(),
            reasons: Kept::new(),
            held_reasons: Kept::new(),
            looks: Kept::new(),
            told: handover::Scalars::default(),
            refused: true,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.keyed.clear();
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
        let key = match (fresh, self.looks.get(&(id, kind, variant))) {
            (None, Some(held)) => held.clone(),
            (token, _) => {
                let holders = at.holders();
                let (_, design) = self.designs.design_keyed(at, holders, variant);
                let token = token.unwrap_or_else(|| self.archetype_of(&at.input(DEFINITIONS), 0, variant));
                let key = NameKey::List(vec![design, type_key(token, &at.input(LEXICAL), self.fields.literal)]);
                if self.looks.get(&(id, kind, variant)) != Some(&key) {
                    self.looks.insert((id, kind, variant), key.clone());
                }
                key
            }
        };
        let cells = model_cells(&self.names, &self.definitions, &key).unwrap_or(UNNAMED);
        let recorded = matches!(key.list().get(1).and_then(NameKey::spelled), Some(Spelled::Spelling(_)));
        (key, cells, recorded)
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (totals, countries, coverage, rockets, definitions) = (at.input(TOTALS), at.input(COUNTRIES), at.input(COVERAGE), at.input(ROCKETS), at.input(DEFINITIONS));
        let run = u128::from(ProductionCoverageRow::RUN);
        let lines_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::LINES));
        let rocket_run_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::ROCKET));
        let world_rockets = rockets.complete() && rockets.find(0).is_some();
        let unknown = |cov: Option<ProductionCoverage>| cov.map_or((false, false, 0), |cov| (cov.units_unknown_from.is_some_and(|from| from <= at.hour), cov.spending_unknown_from.is_some_and(|from| from <= at.hour), cov.reason));
        let (lines_units, lines_spending, lines_reason) = unknown(lines_cov);

        let mut by_slot: BTreeMap<u32, SlotBucket> = BTreeMap::new();
        let mut unplaced: BTreeSet<u32> = BTreeSet::new();
        let placed = |id: u32, by_slot: &mut BTreeMap<u32, SlotBucket>, unplaced: &mut BTreeSet<u32>| -> Vec<u32> {
            let slots: Vec<u32> = holders.holding().slots_of_id(id).filter(|&slot| holders.country(slot).is_some()).collect();
            if slots.is_empty() {
                unplaced.insert(id);
            }
            for &slot in &slots {
                by_slot.entry(slot).or_default();
            }
            slots
        };
        let own_rocket = |this: &Self, id: u32| this.read_cov(&coverage, u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET));

        if countries.complete() {
            for (_, key) in countries.rows() {
                let id = key as u32;
                for slot in placed(id, &mut by_slot, &mut unplaced) {
                    let bucket = by_slot.entry(slot).or_default();
                    bucket.recorded = true;
                    if bucket.rocket_own.is_none() {
                        bucket.rocket_own = own_rocket(self, id);
                    }
                }
            }
        }

        let mut archetypes: BTreeMap<(u32, u64), u32> = BTreeMap::new();
        let mut now_designs: BTreeMap<DesignKey, DesignRow> = BTreeMap::new();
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
                let entry = archetypes.entry((id, variant)).or_default();
                *entry = (*entry).max(arch);
                let spent_unknown = spent.is_none() || lines_spending;
                held_designs.push(((id, variant, purpose), [row.units, inexact + i64::from(lines_units), spent.unwrap_or(0), i64::from(spent_unknown)]));
                if spent_unknown {
                    held_reasons.insert((id, variant, purpose), if spent.is_none() { spent_reason } else { lines_reason });
                }
                now_designs.insert((id, variant, purpose), row);
                placed(id, &mut by_slot, &mut unplaced);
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

        let mut now_rockets: BTreeMap<RocketKey, RocketRow> = BTreeMap::new();
        if world_rockets {
            self.rockets_bank.fresh();
            let (run_units, run_spending, _) = unknown(rocket_run_cov);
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
                let (own_units, own_spending, _) = unknown(own_rocket(self, id));
                let inexact = !rocket.units_exact || run_units || own_units || run_spending || own_spending;
                held_rockets.push(((id, variant), [rocket.units, i64::from(inexact), rocket.spent]));
                let entry = now_rockets.entry((id, variant)).or_insert(RocketRow { units: 0, units_exact: true, spent: 0 });
                entry.units = entry.units.saturating_add(rocket.units);
                entry.units_exact &= rocket.units_exact;
                entry.spent = entry.spent.saturating_add(rocket.spent);
                placed(id, &mut by_slot, &mut unplaced);
            }
            self.rockets_bank.hold_all(held_rockets);
        } else {
            self.rockets_bank.stale();
        }

        let banked_designs: Vec<(DesignKey, [i64; 4])> = self.designs_bank.banked_keys().filter_map(|key| self.designs_bank.banked(key).map(|counts| (*key, *counts))).collect();
        let mut keys: BTreeSet<DesignKey> = now_designs.keys().copied().collect();
        keys.extend(banked_designs.iter().map(|(key, _)| *key));
        let banked_designs: BTreeMap<DesignKey, [i64; 4]> = banked_designs.into_iter().collect();
        let mut design_rows: BTreeMap<(u32, u64), Vec<DesignRow>> = BTreeMap::new();
        for key in keys {
            let reason = self.reasons.get(&key).copied().unwrap_or(0);
            let row = merged(banked_designs.get(&key), reason, now_designs.get(&key).copied(), key.2);
            design_rows.entry((key.0, key.1)).or_default().push(row);
        }
        let mut rocket_keys: BTreeSet<RocketKey> = now_rockets.keys().copied().collect();
        rocket_keys.extend(self.rockets_bank.banked_keys().copied());
        let mut rocket_rows: BTreeMap<RocketKey, RocketRow> = BTreeMap::new();
        for key in rocket_keys {
            let now = now_rockets.get(&key).copied();
            let row = match (self.rockets_bank.banked(&key), now) {
                (None, Some(now)) => now,
                (Some(&[units, inexact, spent]), now) => {
                    let now = now.unwrap_or(RocketRow { units: 0, units_exact: true, spent: 0 });
                    RocketRow { units: units.saturating_add(now.units), units_exact: inexact == 0 && now.units_exact, spent: spent.saturating_add(now.spent) }
                }
                (None, None) => continue,
            };
            rocket_rows.insert(key, row);
        }
        for &(id, _) in design_rows.keys().chain(rocket_rows.keys()) {
            placed(id, &mut by_slot, &mut unplaced);
        }
        for (&slot, bucket) in &mut by_slot {
            if bucket.rocket_own.is_none() {
                bucket.rocket_own = holders.holding().ids_of_slot(slot).find_map(|id| own_rocket(self, id));
            }
        }

        let missed = self.designs_bank.missed() || self.rockets_bank.missed();
        self.shown.clear();
        let mut rows = BTreeSet::new();
        let mut emitted: Vec<((u8, u32, u8, u64), RowKey, NameKey, Vec<Cell>)> = Vec::new();
        for (slot, bucket) in &by_slot {
            let Some(country) = holders.country(*slot) else { continue };
            let c_flags = i64::from(bucket.recorded) | (i64::from(world_rockets) << 1) | if missed { MISSED_AT_LOAD } else { 0 };
            let cov_payload = encode_coverages(lines_cov, bucket.rocket_own, rocket_run_cov);
            let cov_cell = Text::new(cov_payload.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
            let c_key = RowKey::new(format!("C/{}", country.key.as_str()));
            let mut cells = vec![country.cells[0].clone()];
            cells.extend(UNNAMED.into_iter().skip(1));
            cells.extend([Cell::Value(Value::known(Fixed::from(c_flags))), cov_cell]);
            emitted.push(((0, *slot, 0, 0), c_key, NameKey::Code(COUNTRY_ROW), cells));
        }
        let held_slots = |id: u32| -> Vec<u32> { holders.holding().slots_of_id(id).filter(|slot| by_slot.contains_key(slot)).collect() };
        let mut models: Vec<(u32, u8, u64, u32, String, i64)> = Vec::new();
        for ((id, variant), rows) in &design_rows {
            for slot in held_slots(*id) {
                models.push((slot, DESIGN, *variant, *id, encode_design_rows(rows), 0));
            }
        }
        for ((id, variant), rocket) in &rocket_rows {
            for slot in held_slots(*id) {
                models.push((slot, ROCKET, *variant, *id, encode_rocket_row(*rocket), 2));
            }
        }
        for (slot, kind, variant, id, payload, flag) in models {
            let Some(country) = holders.country(slot) else { continue };
            let fresh = match kind {
                DESIGN => archetypes.get(&(id, variant)).map(|&arch| self.archetype_of(&definitions, arch, variant)),
                _ => now_rockets.contains_key(&(id, variant)).then(|| self.archetype_of(&definitions, 0, variant)),
            };
            let (name_key, named, recorded) = self.look(at, (id, kind, variant), fresh);
            let payload = Text::new(payload.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
            let letter = if kind == DESIGN { 'd' } else { 'r' };
            let m_key = RowKey::new(format!("M/{}/{letter}:{variant}", country.key.as_str()));
            let mut cells = named.to_vec();
            cells.extend([Cell::Value(Value::known(Fixed::from(i64::from(recorded) | flag))), payload]);
            emitted.push(((1, slot, kind, variant), m_key, name_key, cells));
        }
        for (id, key, name_key, cells) in emitted {
            rows.insert(key.as_str().to_owned());
            self.keyed.set(&key, name_key);
            self.shown.set(id, key, cells);
        }
        self.keyed.retain(|row| rows.contains(row));

        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn settle_all(&mut self) {
        self.designs_bank.settle();
        self.rockets_bank.settle();
        self.reasons.settle();
        self.held_reasons.settle();
        self.looks.settle();
        self.keyed.settle();
    }
}

impl Fold for ProducedModels {
    fn hour(&mut self, at: &Hour<'_>) {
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
            let why = links.refusal(TableId::CountryLinks);
            self.unread();
            return self.refuse(&why);
        }
        let (totals, countries) = (at.input(TOTALS), at.input(COUNTRIES));
        if !totals.complete() && !countries.complete() {
            self.designs_bank.stale();
            let why = totals.refusal(TableId::ProductionTotals);
            return self.refuse(&why);
        }
        let moved = [DEFINITIONS, TOTALS, COUNTRIES, COVERAGE, ROCKETS, LEXICAL].iter().any(|&i| stirred(&at.input(i)));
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
        self.settle_all();
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {
        self.settle_all();
        self.shown.settle()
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

    fn joined(&mut self, missed: bool) {
        let held: Vec<(DesignKey, u8)> = self.held_reasons.iter().map(|(&key, &reason)| (key, reason)).collect();
        for (key, reason) in held {
            if self.reasons.get(&key).is_none() {
                self.reasons.insert(key, reason);
            }
        }
        self.held_reasons.clear();
        self.designs_bank.joined(missed);
        self.rockets_bank.joined(missed);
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
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let parts: Vec<u8> = [SCALARS, handover::SHOWN, handover::KEYS, REASONS, HELD_REASONS, LOOKS].into_iter().chain(DESIGNS_BANK..ROCKETS_BANK + Banked::<RocketKey, 3>::PARTS).collect();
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
        self.rockets_bank.import(ROCKETS_BANK, records)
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
        scalars && shown && keyed && reasons && held_reasons && looks && designs && rockets
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.keyed.export_by_key(out)
            && self.reasons.export_by_key(REASONS, out, put_reason)
            && (!self.designs_bank.holds_unread() || self.held_reasons.export_by_key(HELD_REASONS, out, put_reason))
            && self.looks.export_by_key(LOOKS, out, put_look)
            && self.designs_bank.export_kept(DESIGNS_BANK, out)
            && self.rockets_bank.export_kept(ROCKETS_BANK, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let parts: Vec<u8> = [handover::KEYS, REASONS, HELD_REASONS, LOOKS].into_iter().chain(DESIGNS_BANK..ROCKETS_BANK + Banked::<RocketKey, 3>::PARTS).collect();
        handover::claimed(records, &parts)?;
        self.keyed.import_by_key(records)?;
        self.reasons.import_by_key(REASONS, records, reason_of)?;
        self.held_reasons.import_by_key(HELD_REASONS, records, reason_of)?;
        self.looks.import_by_key(LOOKS, records, look_of)?;
        self.designs_bank.import_kept(DESIGNS_BANK, records)?;
        self.rockets_bank.import_kept(ROCKETS_BANK, records)
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let keyed = self.keyed.changed_by_key(out);
        let reasons = self.reasons.changed_by_key(REASONS, out, put_reason);
        let held_reasons = self.held_reasons.changed_by_key(HELD_REASONS, &mut |_, _| {}, put_reason);
        let looks = self.looks.changed_by_key(LOOKS, out, put_look);
        let designs = self.designs_bank.changed_kept(DESIGNS_BANK, out);
        let rockets = self.rockets_bank.changed_kept(ROCKETS_BANK, out);
        keyed && reasons && held_reasons && looks && designs && rockets
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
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
        return Err("The produced-models table lacks expected columns".to_owned());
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
