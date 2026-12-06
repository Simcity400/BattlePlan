use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::production_detail::{
    CountryProducedSnapshot, DesignRow, ProducedDesignSnapshot, ProductionCoverage, RocketRow, decode_design_rows, decode_rocket_row, encode_design_rows, encode_rocket_row,
};
use replay_data::rows::{ProductionCoverageRow, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

use crate::spending::{DEFINITIONS_INPUT, stirred};

pub const TYPE_NAME: ColumnSpec = ColumnSpec::new("type-name", CellKind::Text, "Recorded equipment type name for a produced model row").label("Type");
pub const FLAGS: ColumnSpec = ColumnSpec::new("flags", CellKind::Value, "Packed boolean flags (country: recorded|world_rockets; model: type_recorded|rocket)").label("Flags");
pub const PAYLOAD: ColumnSpec = ColumnSpec::new("payload", CellKind::Text, "Encoded production totals or coverage payload for this country or model").label("Payload");

const COLUMNS: [ColumnSpec; 4] = [NAME, TYPE_NAME, FLAGS, PAYLOAD];

pub static PRODUCED_MODELS: Descriptor = Descriptor {
    name: "production.produced-models",
    version: 1,
    title: "Equipment produced by model",
    shape: Shape::Table,
    key: "Country summary row C/TAG#slot and model rows M/TAG#slot/d:variant or M/TAG#slot/r:variant for every held country with recorded production at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks, or both ProductionTotals and ProductionCountryTotals are not complete. Missing RocketProductionOutput marks world rockets unavailable while keeping factory-produced designs. Missing design or equipment type names are marked not recorded with their reason without hiding recorded units or IC",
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
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(ProducedModels::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, QUERY.inputs),
};

const UNPLACED: &str = "Some produced models could not be placed on a country because no tag holds their country at this hour";
const TYPE_UNRECORDED: &str = "Equipment type was not recorded for this design";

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

#[derive(Default)]
struct SlotBucket {
    recorded: bool,
    rocket_own: Option<ProductionCoverage>,
    designs: BTreeMap<u64, (Vec<DesignRow>, u32)>,
    rockets: BTreeMap<u64, RocketRow>,
}

pub struct ProducedModels {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    fields: Fields,
    shown: Shown<(u8, u32, u8, u64)>,
    refused: bool,
}

impl ProducedModels {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            fields: Fields::new(),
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

    fn type_text(&self, definitions: &In<'_>, lexical: &In<'_>, recorded: u32, variant: u64) -> (TextValue, bool) {
        let token = if recorded > 0 {
            recorded
        } else if definitions.complete() {
            definitions
                .find(u128::from(variant))
                .and_then(|slot| definitions.number(self.fields.def_archetype, slot))
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0)
        } else {
            0
        };
        if token == 0 {
            return (TextValue::NotRecorded(reason(TYPE_UNRECORDED)), false);
        }
        if !lexical.complete() {
            return (TextValue::NotRecorded(reason(&lexical.refusal(TableId::LexicalTokens))), false);
        }
        let Some(bytes) = lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.fields.literal, slot)).filter(|b| !b.is_empty()) else {
            return (TextValue::NotRecorded(reason(&format!("Lexical tokens lack equipment type token {token}"))), false);
        };
        let Ok(spelling) = std::str::from_utf8(bytes) else {
            return (TextValue::NotRecorded(reason("The equipment type token is not UTF-8")), false);
        };
        let key = match self.definitions.equipment_archetype(spelling) {
            Ok(Some(arch)) => arch,
            _ => spelling.to_owned(),
        };
        (self.names.text(&key), true)
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (totals, countries, coverage, rockets, definitions, lexical) = (
            at.input(TOTALS),
            at.input(COUNTRIES),
            at.input(COVERAGE),
            at.input(ROCKETS),
            at.input(DEFINITIONS),
            at.input(LEXICAL),
        );
        let run = u128::from(ProductionCoverageRow::RUN);
        let lines_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::LINES));
        let rocket_run_cov = self.read_cov(&coverage, run << 8 | u128::from(ProductionCoverageRow::ROCKET));
        let world_rockets = rockets.complete() && rockets.find(0).is_some();

        let mut by_slot: BTreeMap<u32, SlotBucket> = BTreeMap::new();
        let mut unplaced: BTreeSet<u32> = BTreeSet::new();

        if countries.complete() {
            for (_, key) in countries.rows() {
                let id = key as u32;
                let mut placed = false;
                for slot in holders.holding().slots_of_id(id) {
                    if holders.country(slot).is_some() {
                        let bucket = by_slot.entry(slot).or_default();
                        bucket.recorded = true;
                        if bucket.rocket_own.is_none() {
                            bucket.rocket_own = self.read_cov(&coverage, u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET));
                        }
                        placed = true;
                    }
                }
                if !placed {
                    unplaced.insert(id);
                }
            }
        }

        if totals.complete() {
            for (row_slot, key) in totals.rows() {
                let id = (key >> 72) as u32;
                let variant = (key >> 8) as u64;
                let purpose = key as u8;
                let units_opt = totals.number(self.fields.units, row_slot);
                let inexact = totals.number(self.fields.inexact_rows, row_slot).unwrap_or(1) + i64::from(units_opt.is_none());
                let row = DesignRow {
                    purpose,
                    units: units_opt.unwrap_or(0),
                    inexact_rows: inexact,
                    spent: totals.number(self.fields.spent, row_slot),
                    spent_reason: totals.number(self.fields.spent_reason, row_slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0),
                };
                let arch = totals.number(self.fields.archetype, row_slot).filter(|&t| t > 0).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
                let mut placed = false;
                for slot in holders.holding().slots_of_id(id) {
                    if holders.country(slot).is_some() {
                        let bucket = by_slot.entry(slot).or_default();
                        if bucket.rocket_own.is_none() {
                            bucket.rocket_own = self.read_cov(&coverage, u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET));
                        }
                        let entry = bucket.designs.entry(variant).or_insert_with(|| (Vec::new(), 0));
                        entry.0.push(row);
                        entry.1 = entry.1.max(arch);
                        placed = true;
                    }
                }
                if !placed {
                    unplaced.insert(id);
                }
            }
        }

        if world_rockets {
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
                let mut placed = false;
                for slot in holders.holding().slots_of_id(id) {
                    if holders.country(slot).is_some() {
                        let bucket = by_slot.entry(slot).or_default();
                        let entry = bucket.rockets.entry(variant).or_insert(RocketRow { units: 0, units_exact: true, spent: 0 });
                        entry.units = entry.units.saturating_add(rocket.units);
                        entry.units_exact &= rocket.units_exact;
                        entry.spent = entry.spent.saturating_add(rocket.spent);
                        placed = true;
                    }
                }
                if !placed {
                    unplaced.insert(id);
                }
            }
        }

        self.shown.clear();
        for (slot, bucket) in by_slot {
            let Some(country) = holders.country(slot) else { continue };
            let c_flags = i64::from(bucket.recorded) | (i64::from(world_rockets) << 1);
            let cov_payload = encode_coverages(lines_cov, bucket.rocket_own, rocket_run_cov);
            let cov_cell = Text::new(cov_payload.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
            let c_key = RowKey::new(format!("C/{}", country.key.as_str()));
            self.shown.set(
                (0, slot, 0, 0),
                c_key,
                vec![country.cells[0].clone(), Cell::Empty, Cell::Value(Value::known(Fixed::from(c_flags))), cov_cell],
            );

            for (variant, (rows, arch)) in bucket.designs {
                let design = self.designs.design(at, holders, variant);
                let (type_text, type_recorded) = self.type_text(&definitions, &lexical, arch, variant);
                let m_flags = i64::from(type_recorded);
                let encoded = encode_design_rows(&rows);
                let payload = Text::new(encoded.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                let m_key = RowKey::new(format!("M/{}/d:{variant}", country.key.as_str()));
                self.shown.set((1, slot, 0, variant), m_key, vec![design.name_cell(), Cell::Text(type_text), Cell::Value(Value::known(Fixed::from(m_flags))), payload]);
            }

            for (variant, rocket) in bucket.rockets {
                let design = self.designs.design(at, holders, variant);
                let (type_text, type_recorded) = self.type_text(&definitions, &lexical, 0, variant);
                let m_flags = i64::from(type_recorded) | 2;
                let encoded = encode_rocket_row(rocket);
                let payload = Text::new(encoded.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                let m_key = RowKey::new(format!("M/{}/r:{variant}", country.key.as_str()));
                self.shown.set((1, slot, 1, variant), m_key, vec![design.name_cell(), Cell::Text(type_text), Cell::Value(Value::known(Fixed::from(m_flags))), payload]);
            }
        }

        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for ProducedModels {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        let links = at.input(LINKS);
        if !links.complete() {
            let why = links.refusal(TableId::CountryLinks);
            return self.refuse(&why);
        }
        let (totals, countries) = (at.input(TOTALS), at.input(COUNTRIES));
        if !totals.complete() && !countries.complete() {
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
        self.shown.take(out)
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
    Ok(Some(CountryProducedSnapshot { hour, country_name, country_recorded, world_rockets, lines_coverage, rocket_coverage, models }))
}
