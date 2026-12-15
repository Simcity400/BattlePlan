use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::art::{EquipmentIcon, equipment, equipment_type};
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::level::RECORDED;
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use views::series::part_key;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};

use crate::organisations::{holder_tag, known_text, spell_token, stirred};

pub const ABSENT: &str = "No stockpile reading for this equipment type at this hour";

pub const STORED: ColumnSpec = ColumnSpec::new("stored", CellKind::Value, "Total units stored for this equipment type: the sum of StockByVariant.amount and, for a convoy type, the country's convoy pool (Countries.convoys_raw), where the game keeps its convoys apart from the equipment stockpile; five decimals")
    .label("Stored")
    .decimals(5);
pub const PRODUCED: ColumnSpec = ColumnSpec::new("produced", CellKind::Value, "Daily units the production lines making this equipment type complete, the military, naval, refit and railway-gun lines alike as the lines table counts them (sum of speed_raw * 100,000 / cost_raw, five decimals); ships and railway guns are deployed rather than stored, and a refit remakes a unit it already holds")
    .label("Output Per Day At Line Speed")
    .decimals(5);
pub const NEED: ColumnSpec = ColumnSpec::new("need", CellKind::Value, "The game's logistics need for this equipment type (LOGISTICS_NEEDS_LABEL): the amount its deployments, reinforcements, garrisons, air requirements and outgoing lend-lease call for. LogisticsEquipment available_raw minus balance_raw, five decimals. Only ordinary types can substitute stock_raw.max(0) for missing availability. Convoys, supply trucks and trains require the recorded available amount.")
    .label("Need")
    .decimals(5);
pub const BALANCE: ColumnSpec = ColumnSpec::new("balance", CellKind::Value, "The game's logistics balance for this equipment type (LOGISTICS_BALANCE_LABEL): the equipment available once the need is met, negative for a shortage, an amount the game records once a day rather than a rate (LogisticsEquipment.balance_raw, five decimals)")
    .label("Balance")
    .decimals(5);

const COLUMNS: [ColumnSpec; 6] = [NAME, ART, STORED, PRODUCED, NEED, BALANCE];

pub static STOCKPILE: Descriptor = Descriptor {
    name: "production.stockpile",
    version: 6,
    title: "Equipment stockpile",
    shape: Shape::Table,
    key: "Owner tag, holder slot and equipment type token (TAG#slot/t#token); the companion series is keyed by (slot << 32) | token and holds units stored in hundred-thousandths",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag is not known or none of StockByVariant, ProductionLines and LogisticsEquipment is complete. Missing StockByVariant marks Stored not recorded and the companion series dark; missing ProductionLines or CountryLinks marks Produced not recorded; missing LogisticsEquipment marks Need and Balance not recorded. AI countries have no LogisticsEquipment rows: the game computes no need for them, so Need and Balance are not applicable, saying so, as they are for a type the country's logistics lists for none of its needs. Untyped designs with stock or production mark resolved types' Stored and Produced not recorded with that reason. A convoy type's Stored is not recorded, naming why, while Countries is not complete or the country's convoy pool total was not read at the hour, and when the recorded content names several convoy types, since the pool is one total across them. Equipment type names come from LexicalTokens and the recording's localisation",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const ARCHETYPES: usize = FIRST + designs::INPUTS.len();
const STOCK: usize = ARCHETYPES + 1;
const PROD_LINES: usize = ARCHETYPES + 2;
const LOGISTICS: usize = ARCHETYPES + 3;
const COUNTRIES: usize = ARCHETYPES + 4;

const ARCHETYPE_FIELDS: [&str; 1] = ["archetype_token"];
const STOCK_FIELDS: [&str; 1] = ["amount"];
const LINE_FIELDS: [&str; 4] = ["country", "variant", "cost_raw", "speed_raw"];
const LOGISTICS_FIELDS: [&str; 4] = ["token", "balance_raw", "stock_raw", "available_raw"];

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
    Input { table: TableId::VariantDefinitions, columns: &ARCHETYPE_FIELDS, keyed: true },
    Input { table: TableId::StockByVariant, columns: &STOCK_FIELDS, keyed: false },
    Input { table: TableId::ProductionLines, columns: &LINE_FIELDS, keyed: false },
    Input { table: TableId::LogisticsEquipment, columns: &LOGISTICS_FIELDS, keyed: false },
    Input { table: TableId::Countries, columns: &["convoys_raw"], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &STOCKPILE,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: true,
    open: |_, facts| fold::lent(Stockpile::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const NEED_BOUND_RAW: i64 = 0x53e2_d620_fb40;
const AI_NEED: &str = "The game doesn't compute surplus or shortage for AI-controlled countries.";
const NO_LOGISTICS: &str = "The game's logistics lists this type for none of the country's needs at this hour.";
const NEED_UNAVAILABLE: &str = "Need unavailable.";
const UNTYPED_HOLDS: &str = "Designs with no recorded type hold or make some of this; its total may miss them.";
const STOCK_UNRECORDED: &str = "A design's stock was not recorded at this hour.";
const NON_POSITIVE_COST: &str = "A line making it has no positive cost, so its output a day is unknown.";
const TYPE_NOT_RECORDED: &str = "Equipment Type Not Recorded";
const TOO_LARGE: &str = "The figure is too large to show";
const UNPLACED: &str = "Some stockpile entries could not be placed on a country because no tag holds their country at this hour";
const POOL_UNREAD: &str = "The game keeps a country's convoys in their own pool, and its total was not read at this hour.";
const POOL_SHARED: &str = "The game keeps one convoy pool across several convoy types, so this type's share of it is not known.";

fn table_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|spec| {
            let col = Column::new(spec.key, spec.label);
            match spec.key {
                "stored" => col.format(Format::Integer),
                "produced" | "need" => col.format(Format::Decimal1),
                "balance" => col.format(Format::Number(NumberFormat::new(1).signed())),
                _ => col,
            }
        })
        .collect()
}

#[derive(Default)]
struct TypeAcc {
    stock_sum: i128,
    stock_missing: Option<&'static str>,
    has_stock: bool,
    daily_sum: i128,
    daily_missing: Option<&'static str>,
    has_daily: bool,
    logistics: Vec<(i64, i64, Option<i64>)>,
    first_variant: Option<u64>,
}

impl TypeAcc {
    fn add_variant(&mut self, variant: u64) {
        self.first_variant = Some(self.first_variant.map_or(variant, |v| v.min(variant)));
    }

    fn has_activity(&self) -> bool {
        let stock_active = self.has_stock && (self.stock_sum != 0 || self.stock_missing.is_some());
        let daily_active = self.has_daily && (self.daily_sum != 0 || self.daily_missing.is_some());
        let log_active = self.logistics.iter().any(|&(b, s, a)| b != 0 || s != 0 || a.is_some_and(|v| v != 0));
        stock_active || daily_active || log_active
    }
}

struct Fields {
    archetype: usize,
    literal: usize,
    stock_amount: usize,
    line_country: usize,
    line_variant: usize,
    line_cost: usize,
    line_speed: usize,
    log_token: usize,
    log_balance: usize,
    log_stock: usize,
    log_available: usize,
    convoys: usize,
}

impl Fields {
    fn new() -> Self {
        let c = fold::column;
        Self {
            archetype: c(TableId::VariantDefinitions, "archetype_token"),
            literal: c(TableId::LexicalTokens, "literal"),
            stock_amount: c(TableId::StockByVariant, "amount"),
            line_country: c(TableId::ProductionLines, "country"),
            line_variant: c(TableId::ProductionLines, "variant"),
            line_cost: c(TableId::ProductionLines, "cost_raw"),
            line_speed: c(TableId::ProductionLines, "speed_raw"),
            log_token: c(TableId::LogisticsEquipment, "token"),
            log_balance: c(TableId::LogisticsEquipment, "balance_raw"),
            log_stock: c(TableId::LogisticsEquipment, "stock_raw"),
            log_available: c(TableId::LogisticsEquipment, "available_raw"),
            convoys: c(TableId::Countries, "convoys_raw"),
        }
    }
}

pub struct Stockpile {
    names: Arc<Names>,
    designs: Designs,
    definitions: Arc<dataset::definitions::Definitions>,
    fields: Fields,
    shown: Shown<(u32, u32)>,
    series: SeriesOut,
    refused: bool,
    series_dark: bool,
    convoy_types: Option<Vec<u32>>,
}

impl Stockpile {
    fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            definitions,
            names,
            fields: Fields::new(),
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            refused: true,
            series_dark: true,
            convoy_types: None,
        }
    }

    fn convoy_types(&self, lexical: &dataset::fold::In<'_>) -> Vec<u32> {
        if let Ok(Some(archetypes)) = self.definitions.equipment_archetypes_in_category("convoy") {
            if archetypes.is_empty() {
                return Vec::new();
            }
            let targets: Vec<&[u8]> = archetypes.iter().map(String::as_bytes).collect();
            let literal_col = self.fields.literal;
            let all_rows = lexical.rows();
            if all_rows.len() >= 4096 {
                let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
                let chunk = all_rows.len().div_ceil(threads);
                let targets_ref = &targets;
                let parts: Vec<Vec<u32>> = std::thread::scope(|scope| {
                    let handles: Vec<_> = all_rows
                        .chunks(chunk)
                        .map(|slice| {
                            scope.spawn(move || {
                                slice
                                    .iter()
                                    .filter_map(|&(row, token)| {
                                        let bytes = lexical.text(literal_col, row)?;
                                        let c_bytes = match bytes.iter().position(|&b| b == 0) {
                                            Some(z) => &bytes[..z],
                                            None => bytes,
                                        };
                                        targets_ref
                                            .iter()
                                            .any(|t| c_bytes.len() == t.len() && c_bytes.eq_ignore_ascii_case(t))
                                            .then(|| u32::try_from(token).ok())
                                            .flatten()
                                    })
                                    .collect()
                            })
                        })
                        .collect();
                    handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
                });
                let mut found: Vec<u32> = parts.into_iter().flatten().collect();
                found.sort_unstable();
                return found;
            }
            return all_rows
                .into_iter()
                .filter_map(|(row, token)| {
                    let bytes = lexical.text(literal_col, row)?;
                    let c_bytes = match bytes.iter().position(|&b| b == 0) {
                        Some(z) => &bytes[..z],
                        None => bytes,
                    };
                    targets
                        .iter()
                        .any(|t| c_bytes.len() == t.len() && c_bytes.eq_ignore_ascii_case(t))
                        .then(|| u32::try_from(token).ok())
                        .flatten()
                })
                .collect();
        }
        let Ok(Some(mask)) = self.definitions.unit_category_mask("convoy") else { return Vec::new() };
        lexical
            .rows()
            .into_iter()
            .filter_map(|(row, token)| {
                let literal = std::str::from_utf8(lexical.text(self.fields.literal, row)?).ok()?;
                let equipment = self.definitions.equipment_logistics(literal).ok()?;
                (equipment.category & mask != 0).then(|| u32::try_from(token).ok()).flatten()
            })
            .collect()
    }

    fn add_convoy_pools(&self, at: &Hour<'_>, tokens: &[u32], by_country: &mut BTreeMap<u32, BTreeMap<u32, TypeAcc>>) {
        let countries = at.input(COUNTRIES);
        let unread = |types: &mut BTreeMap<u32, TypeAcc>| {
            for token in tokens {
                if let Some(acc) = types.get_mut(token) {
                    acc.has_stock = true;
                    acc.stock_missing.get_or_insert(POOL_UNREAD);
                }
            }
        };
        if !countries.complete() {
            by_country.values_mut().for_each(unread);
            return;
        }
        let holders = at.holders();
        for (row, key) in countries.rows() {
            let Ok(slot) = self.designs.slot(at, key as u32) else { continue };
            if holders.country(slot).is_none() {
                continue;
            }
            let types = by_country.entry(slot).or_default();
            match (tokens, countries.number(self.fields.convoys, row)) {
                ([token], Some(pool)) if pool != 0 || types.contains_key(token) => {
                    let acc = types.entry(*token).or_default();
                    acc.has_stock = true;
                    acc.stock_sum += i128::from(pool);
                }
                (_, None) => unread(types),
                ([_, _, ..], Some(pool)) if pool != 0 => {
                    for token in tokens {
                        let acc = types.entry(*token).or_default();
                        acc.has_stock = true;
                        acc.stock_missing.get_or_insert(POOL_SHARED);
                    }
                }
                _ => {}
            }
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.refused = true;
        self.series_dark = true;
    }

    fn type_name(&self, lexical: &dataset::fold::In<'_>, token: u32) -> TextValue {
        if token == 0 {
            return known_text(TYPE_NOT_RECORDED);
        }
        match spell_token(lexical, self.fields.literal, token) {
            Ok(Some(spelled)) => self.names.text(&spelled),
            Ok(None) => TextValue::NotRecorded(reason("This equipment type's name was not recorded")),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        }
    }

    fn type_art(&self, lexical: &dataset::fold::In<'_>, token: u32, name: &TextValue, tag: Option<&str>) -> Cell {
        let short = name.text().map_or("Equipment", |text| text.as_str());
        let art = match spell_token(lexical, self.fields.literal, token) {
            Ok(Some(archetype)) if token != 0 => equipment_type(&self.definitions, &archetype, tag, short),
            Ok(_) => equipment(EquipmentIcon::Unresolved(TYPE_NOT_RECORDED), short),
            Err(why) => equipment(EquipmentIcon::Unresolved(&why), short),
        };
        Cell::Art(art)
    }

    fn stock_available(&self, lexical: &dataset::fold::In<'_>, token: u32, stock: i64) -> Result<i64, String> {
        let archetype = spell_token(lexical, self.fields.literal, token)?
            .ok_or_else(|| format!("The recording has no spelling for logistics equipment type {token}"))?;
        let equipment = self.definitions.equipment_logistics(&archetype)?;
        if equipment.supply_truck {
            return Err("The available supply trucks were not recorded with the logistics balance".to_owned());
        }
        for category in ["convoy", "train"] {
            let mask = self.definitions.unit_category_mask(category)?
                .ok_or_else(|| format!("The recording's equipment categories have no {category} category"))?;
            if equipment.category & mask != 0 {
                return Err(format!("The available {category}s were not recorded with the logistics balance"));
            }
        }
        Ok(stock.max(0))
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let prof = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
        let t0 = prof.then(std::time::Instant::now);
        let holders = at.holders();
        let (archetypes, lexical, links, stock, lines, logistics) =
            (at.input(ARCHETYPES), at.input(LEXICAL), at.input(LINKS), at.input(STOCK), at.input(PROD_LINES), at.input(LOGISTICS));
        let stock_refusal = (!stock.complete()).then(|| stock.refusal());
        let lines_refusal = if !lines.complete() {
            Some(lines.refusal())
        } else if !links.complete() {
            Some(links.refusal())
        } else {
            None
        };
        let logistics_refusal = if !logistics.complete() {
            Some(logistics.refusal())
        } else if !links.complete() {
            Some(links.refusal())
        } else {
            None
        };

        let archetype_of = |variant: u64| -> u32 {
            if !archetypes.complete() {
                return 0;
            }
            archetypes
                .find(u128::from(variant))
                .and_then(|s| archetypes.number(self.fields.archetype, s))
                .and_then(|t| u32::try_from(t).ok())
                .unwrap_or(0)
        };

        let mut by_country: BTreeMap<u32, BTreeMap<u32, TypeAcc>> = BTreeMap::new();
        let mut player_slots: BTreeSet<u32> = BTreeSet::new();
        let mut unplaced: BTreeSet<u32> = BTreeSet::new();

        if stock_refusal.is_none() {
            for (slot_row, key) in stock.rows() {
                let country_slot = (key >> 64) as u32;
                let variant = key as u64;
                if holders.country(country_slot).is_none() {
                    unplaced.insert(country_slot);
                    continue;
                }
                let token = archetype_of(variant);
                let entry = by_country.entry(country_slot).or_default().entry(token).or_default();
                entry.add_variant(variant);
                entry.has_stock = true;
                match stock.number(self.fields.stock_amount, slot_row) {
                    Some(amount) => entry.stock_sum += i128::from(amount),
                    None => {
                        entry.stock_missing.get_or_insert(STOCK_UNRECORDED);
                    }
                }
            }
        }

        if lines_refusal.is_none() {
            for (slot_row, _) in lines.rows() {
                let raw_country = lines.number(self.fields.line_country, slot_row).unwrap_or(0) as u32;
                let Ok(country_slot) = self.designs.slot(at, raw_country) else {
                    unplaced.insert(raw_country);
                    continue;
                };
                if holders.country(country_slot).is_none() {
                    unplaced.insert(country_slot);
                    continue;
                }
                let variant = lines.number(self.fields.line_variant, slot_row).unwrap_or(0) as u64;
                let token = archetype_of(variant);
                let entry = by_country.entry(country_slot).or_default().entry(token).or_default();
                entry.add_variant(variant);
                entry.has_daily = true;
                match (lines.number(self.fields.line_speed, slot_row), lines.number(self.fields.line_cost, slot_row)) {
                    (Some(speed), Some(cost)) if cost > 0 => {
                        entry.daily_sum += i128::from(speed) * 100_000 / i128::from(cost);
                    }
                    (Some(_), Some(_)) => {
                        entry.daily_missing.get_or_insert(NON_POSITIVE_COST);
                    }
                    _ => {
                        entry.daily_missing.get_or_insert("A line's speed or cost was not recorded at this hour.");
                    }
                }
            }
        }

        if logistics_refusal.is_none() {
            for (slot_row, key) in logistics.rows() {
                let raw_country = (key >> 32) as u32;
                let Ok(country_slot) = self.designs.slot(at, raw_country) else {
                    unplaced.insert(raw_country);
                    continue;
                };
                if holders.country(country_slot).is_none() {
                    unplaced.insert(country_slot);
                    continue;
                }
                player_slots.insert(country_slot);
                let token = logistics.number(self.fields.log_token, slot_row).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
                let balance = logistics.number(self.fields.log_balance, slot_row).unwrap_or(0);
                let stock_raw = logistics.number(self.fields.log_stock, slot_row).unwrap_or(0);
                let available = logistics.number(self.fields.log_available, slot_row);
                by_country.entry(country_slot).or_default().entry(token).or_default().logistics.push((balance, stock_raw, available));
            }
        }

        let t1 = prof.then(std::time::Instant::now);
        if lexical.complete() && (self.convoy_types.is_none() || stirred(&lexical)) {
            self.convoy_types = Some(self.convoy_types(&lexical));
        }
        let convoy_types = self.convoy_types.clone().unwrap_or_default();
        self.add_convoy_pools(at, &convoy_types, &mut by_country);
        let t2 = prof.then(std::time::Instant::now);

        self.shown.clear();
        let mut live_series: BTreeMap<u64, Reading> = BTreeMap::new();
        let bound = NEED_BOUND_RAW.unsigned_abs();

        let mut batch_variants: Vec<u64> = Vec::new();
        for (&country_slot, types) in &by_country {
            if holders.country(country_slot).is_none() {
                continue;
            }
            for acc in types.values() {
                if acc.has_activity()
                    && let Some(v) = acc.first_variant
                {
                    batch_variants.push(v);
                }
            }
        }
        let mut batch_art: std::collections::HashMap<u64, Cell> = std::collections::HashMap::new();
        if batch_variants.len() >= 128 {
            batch_variants.sort_unstable();
            batch_variants.dedup();
            let resolved = self.designs.design_batch(at, holders, &batch_variants);
            batch_art.reserve(batch_variants.len());
            for (v, design) in batch_variants.into_iter().zip(resolved) {
                batch_art.insert(v, design.art_cell());
            }
        }
        let t3 = prof.then(std::time::Instant::now);

        let mut type_name_cache: std::collections::HashMap<u32, TextValue> = std::collections::HashMap::new();
        let mut type_art_cache: std::collections::HashMap<(u32, Option<&str>), Cell> = std::collections::HashMap::new();
        let mut shown_rows: Vec<((u32, u32), RowKey, Vec<Cell>)> = Vec::with_capacity(by_country.values().map(BTreeMap::len).sum());
        let ai_need_val = Value::NotApplicable(reason(AI_NEED));
        let no_logistics_val = Value::NotApplicable(reason(NO_LOGISTICS));
        let untyped_holds_val = Value::NotRecorded(reason(UNTYPED_HOLDS));
        let untyped_holds_arc: Arc<str> = Arc::from(UNTYPED_HOLDS);

        for (&country_slot, types) in &by_country {
            let Some(country) = holders.country(country_slot) else { continue };
            let untyped_blocks = types.get(&0).is_some_and(|acc| {
                (acc.has_stock && (acc.stock_sum != 0 || acc.stock_missing.is_some()))
                    || (acc.has_daily && (acc.daily_sum != 0 || acc.daily_missing.is_some()))
            });
            let is_player = player_slots.contains(&country_slot);
            for (&token, acc) in types {
                let active = acc.has_activity();
                if !active && !acc.has_stock {
                    continue;
                }
                let blocked = token != 0 && untyped_blocks;
                let (stored_val, series_reading) = if blocked {
                    (untyped_holds_val.clone(), Reading::Missing(Arc::clone(&untyped_holds_arc)))
                } else if let Some(why) = stock_refusal.as_deref() {
                    (Value::NotRecorded(reason(why)), Reading::Missing(Arc::from(why)))
                } else if let Some(why) = acc.stock_missing {
                    (Value::NotRecorded(reason(why)), Reading::Missing(Arc::from(why)))
                } else {
                    let val = Fixed::new(acc.stock_sum, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known);
                    let reading = i64::try_from(acc.stock_sum).map_or_else(|_| Reading::Missing(Arc::from(TOO_LARGE)), Reading::Value);
                    (val, reading)
                };

                let sk = part_key(u64::from(country_slot), token);
                if sk != RECORDED {
                    live_series.insert(sk, series_reading);
                }
                if !active {
                    continue;
                }

                let produced_val = if blocked {
                    untyped_holds_val.clone()
                } else if let Some(why) = lines_refusal.as_deref() {
                    Value::NotRecorded(reason(why))
                } else if let Some(why) = acc.daily_missing {
                    Value::NotRecorded(reason(why))
                } else {
                    Fixed::new(acc.daily_sum, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
                };

                let (need_val, balance_val) = if let Some(why) = logistics_refusal.as_deref() {
                    let v = Value::NotRecorded(reason(why));
                    (v.clone(), v)
                } else if !is_player {
                    (ai_need_val.clone(), ai_need_val.clone())
                } else if acc.logistics.is_empty() {
                    (no_logistics_val.clone(), no_logistics_val.clone())
                } else {
                    let balance = acc.logistics.iter().map(|&(balance, _, _)| i128::from(balance)).sum();
                    let need = acc.logistics.iter().try_fold(0_i128, |sum, &(balance, stock, available)| {
                        let available = match available {
                            Some(amount) => amount,
                            None => self.stock_available(&lexical, token, stock)?,
                        };
                        let amount = available.wrapping_sub(balance);
                        if amount.unsigned_abs() >= bound {
                            return Err(NEED_UNAVAILABLE.to_owned());
                        }
                        Ok(sum + i128::from(amount))
                    });
                    let figure = |raw| Fixed::new(raw, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known);
                    (need.map_or_else(|why| Value::NotRecorded(reason(&why)), figure), figure(balance))
                };

                let name = type_name_cache.entry(token).or_insert_with(|| self.type_name(&lexical, token)).clone();
                let art = match acc.first_variant {
                    Some(v) => match batch_art.get(&v) {
                        Some(cell) => cell.clone(),
                        None => self.designs.design(at, holders, v).art_cell(),
                    },
                    None => {
                        let tag = holder_tag(holders, country_slot);
                        type_art_cache
                            .entry((token, tag))
                            .or_insert_with(|| self.type_art(&lexical, token, &name, tag))
                            .clone()
                    }
                };
                let row_key = RowKey::new(format!("{}/t#{token}", country.key.as_str()));
                shown_rows.push((
                    (country_slot, token),
                    row_key,
                    vec![Cell::Text(name), art, Cell::Value(stored_val), Cell::Value(produced_val), Cell::Value(need_val), Cell::Value(balance_val)],
                ));
            }
        }
        self.shown.set_sorted(shown_rows);
        let t4 = prof.then(std::time::Instant::now);

        if let Some(why) = stock_refusal {
            self.series.dark(Dark::Blind(Arc::from(why)));
            self.series_dark = true;
        } else {
            self.series.lit();
            self.series_dark = false;
            let stale: Vec<u64> = self.series.keys().filter(|k| !live_series.contains_key(k)).collect();
            for key in stale {
                self.series.gone(key);
            }
            for (key, reading) in live_series {
                self.series.set(key, reading);
            }
        }

        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
        if let (Some(t0), Some(t1), Some(t2), Some(t3), Some(t4)) = (t0, t1, t2, t3, t4) {
            let tot = t0.elapsed().as_secs_f64() * 1000.0;
            if tot >= 10.0 {
                eprintln!(
                    "[PROF stockpile] {:.1}ms (scan={:.1} conv={:.1} batch={:.1} rows={:.1} series={:.1}) h={}",
                    tot,
                    t1.duration_since(t0).as_secs_f64() * 1000.0,
                    t2.duration_since(t1).as_secs_f64() * 1000.0,
                    t3.duration_since(t2).as_secs_f64() * 1000.0,
                    t4.duration_since(t3).as_secs_f64() * 1000.0,
                    t4.elapsed().as_secs_f64() * 1000.0,
                    at.hour,
                );
            }
        }
    }
}

impl Fold for Stockpile {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            return self.refuse(&why);
        }
        let (stock, lines, logistics) = (at.input(STOCK), at.input(PROD_LINES), at.input(LOGISTICS));
        if !stock.complete() && !lines.complete() && !logistics.complete() {
            let why = stock.refusal();
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            return self.refuse(&why);
        }
        let moved = [ARCHETYPES, LEXICAL, LINKS, STOCK, PROD_LINES, LOGISTICS, COUNTRIES].iter().any(|&i| stirred(&at.input(i)));
        let need_series = self.series_dark && stock.complete();
        if !(self.refused || at.fresh || need_series || held || changed.all || !changed.variants.is_empty() || moved) {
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

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.refuse(why);
        self.series.begin(hour);
        self.series.dark(Dark::Gap(Arc::from(why)));
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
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

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
