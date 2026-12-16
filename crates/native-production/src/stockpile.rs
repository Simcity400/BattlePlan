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

pub const ORIGIN: ColumnSpec = ColumnSpec::new("origin", CellKind::Value, "On a design row, the holder slot of the country whose design it is: VariantDefinitions.origin_link, else creator_link, through CountryLinks; empty on a type row or where neither links to a held slot").label("Design Origin");

const COLUMNS: [ColumnSpec; 7] = [NAME, ART, STORED, PRODUCED, NEED, BALANCE, ORIGIN];

pub static STOCKPILE: Descriptor = Descriptor {
    name: "production.stockpile",
    version: 12,
    title: "Equipment stockpile",
    shape: Shape::Table,
    key: "Owner tag, holder slot and equipment type token (TAG#slot/t#token) for a type row, and that key with /v#variant for each design of the type the country stores or makes, named as the game names it (its own name, else its equipment localised for its origin country, else for its creator's original tag, with its variant name appended where the design asks), and listed while the designs' stock adds up to the type's (a convoy type's pool is kept apart from any design); the companion series is keyed by (slot << 32) | part, where the part is the token for units stored in hundred-thousandths, and the token with bit 31 set (SHARE) for the surplus or shortage as a share of the need: Balance over Need in hundredths of a percent, rounded half away from zero",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag is not known or none of StockByVariant, ProductionLines and LogisticsEquipment is complete. Missing StockByVariant marks Stored not recorded and the companion series dark; missing ProductionLines or CountryLinks marks Produced not recorded; missing LogisticsEquipment marks Need and Balance not recorded, and the share with them. AI countries have no LogisticsEquipment rows: the game computes no need for them, so Need and Balance are not applicable, saying so, as they are for a type the country's logistics lists for none of its needs; the share is then missing with the same words. A type whose need is zero or below has no share, saying so. Untyped designs with stock or production mark resolved types' Stored and Produced not recorded with that reason. A convoy type's Stored is not recorded, naming why, while Countries is not complete or the country's convoy pool total was not read at the hour, and when the recorded content names several convoy types, since the pool is one total across them. While the recording cannot tell which equipment types are convoys (its unit category names or equipment definitions are unavailable), every type's Stored is not recorded, naming why, for a country whose convoy pool holds convoys or was not read; while it reads no type as a convoy, so does each type whose own equipment definition it cannot read. Equipment type names come from LexicalTokens and the recording's localisation",
};

pub const SHARE: u32 = 1 << 31;

pub const fn share_part(token: u32) -> Option<u32> {
    if token & SHARE == 0 { Some(token | SHARE) } else { None }
}

pub const SHARE_DECIMALS: u8 = 2;
pub const NO_NEED: &str = "This type has no need at this hour, so a surplus has no share of it.";

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const ARCHETYPES: usize = FIRST + designs::INPUTS.len();
const STOCK: usize = ARCHETYPES + 1;
const PROD_LINES: usize = ARCHETYPES + 2;
const LOGISTICS: usize = ARCHETYPES + 3;
const COUNTRIES: usize = ARCHETYPES + 4;

const ARCHETYPE_FIELDS: [&str; 3] = ["archetype_token", "origin_link", "creator_link"];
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
const POOL_UNCLASSIFIED: &str = "The game keeps a country's convoys in their own pool, and which equipment types are convoys is not known";

type Logistics = Result<(Result<i128, String>, i128), Value>;

fn share_reading(logistics: &Logistics) -> Reading {
    let missing = |why: &str| Reading::Missing(Arc::from(why));
    match logistics {
        Err(value) => missing(value.reason().map_or(NEED_UNAVAILABLE, |why| why.as_str())),
        Ok((Err(why), _)) => missing(why),
        Ok((Ok(need), _)) if *need <= 0 => missing(NO_NEED),
        Ok((Ok(need), balance)) => {
            let scaled = balance.saturating_mul(100 * 10_i128.pow(u32::from(SHARE_DECIMALS)));
            let (quotient, remainder) = (scaled / need, scaled % need);
            let rounded = if remainder.unsigned_abs() * 2 >= need.unsigned_abs() { quotient + scaled.signum() } else { quotient };
            i64::try_from(rounded).map_or_else(|_| missing(TOO_LARGE), Reading::Value)
        }
    }
}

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
    stock_missing: Option<Arc<str>>,
    has_stock: bool,
    daily_sum: i128,
    daily_missing: Option<&'static str>,
    has_daily: bool,
    logistics: Vec<(i64, i64, Option<i64>)>,
    first_variant: Option<u64>,
    variants: BTreeMap<u64, VariantAcc>,
}

#[derive(Default)]
struct VariantAcc {
    stock: Option<i128>,
    stock_missing: bool,
    daily: Option<i128>,
    daily_missing: bool,
}

impl VariantAcc {
    fn active(&self) -> bool {
        self.stock_missing || self.daily_missing || self.stock.is_some_and(|n| n != 0) || self.daily.is_some_and(|n| n != 0)
    }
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
    origin: usize,
    creator: usize,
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
            origin: c(TableId::VariantDefinitions, "origin_link"),
            creator: c(TableId::VariantDefinitions, "creator_link"),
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
    shown: Shown<(u32, u32, Option<u64>)>,
    series: SeriesOut,
    refused: bool,
    series_dark: bool,
    classified: Option<Convoys>,
}

#[derive(Clone)]
enum Classified {
    NoConvoyCategory,
    Known { convoys: Vec<u32> },
    Read { convoys: Vec<u32>, read: Vec<u32> },
}

impl Classified {
    fn convoys(&self) -> &[u32] {
        match self {
            Classified::NoConvoyCategory => &[],
            Classified::Known { convoys } | Classified::Read { convoys, .. } => convoys,
        }
    }

    fn unresolved(&self, token: u32) -> bool {
        match self {
            Classified::NoConvoyCategory => false,
            Classified::Known { .. } => token != 0,
            Classified::Read { read, .. } => token != 0 && read.binary_search(&token).is_err(),
        }
    }
}

type Convoys = Result<Classified, Arc<str>>;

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
            classified: None,
        }
    }

    fn convoys(&mut self, lexical: &dataset::fold::In<'_>) -> Convoys {
        let mask = match self.definitions.unit_category_mask("convoy") {
            Ok(Some(mask)) => mask,
            Ok(None) => return Ok(Classified::NoConvoyCategory),
            Err(why) => return Err(Arc::from(format!("{POOL_UNCLASSIFIED}: {why}"))),
        };
        if !lexical.complete() {
            self.classified = None;
            return Err(Arc::from(format!("{POOL_UNCLASSIFIED}: {}", lexical.refusal())));
        }
        match &self.classified {
            Some(classified) if !stirred(lexical) => classified.clone(),
            _ => {
                let classified = self.classify(lexical, mask);
                self.classified = Some(classified.clone());
                classified
            }
        }
    }

    fn classify(&self, lexical: &dataset::fold::In<'_>, mask: u64) -> Convoys {
        match self.definitions.equipment_archetypes_in_category("convoy") {
            Err(why) => return Err(Arc::from(format!("{POOL_UNCLASSIFIED}: {why}"))),
            Ok(Some(names)) => {
                let mut convoys = Vec::new();
                if !names.is_empty() {
                    for (row, token) in lexical.rows() {
                        let Ok(token) = u32::try_from(token) else { continue };
                        let Some(literal) = lexical.text(self.fields.literal, row) else { continue };
                        if names.iter().any(|name| name.as_bytes() == literal) {
                            convoys.push(token);
                        }
                    }
                }
                return Ok(Classified::Known { convoys });
            }
            Ok(None) => {}
        }
        let mut convoys = Vec::new();
        let mut read = Vec::new();
        let mut unread = None;
        for (row, token) in lexical.rows() {
            let Ok(token) = u32::try_from(token) else { continue };
            let Some(literal) = lexical.text(self.fields.literal, row).and_then(|text| std::str::from_utf8(text).ok()) else { continue };
            match self.definitions.equipment_logistics(literal) {
                Ok(equipment) => {
                    read.push(token);
                    if equipment.category & mask != 0 {
                        convoys.push(token);
                    }
                }
                Err(why) => {
                    unread.get_or_insert(why);
                }
            }
        }
        match unread {
            Some(why) if read.is_empty() => Err(Arc::from(format!("{POOL_UNCLASSIFIED}: {why}"))),
            _ => {
                read.sort_unstable();
                Ok(Classified::Read { convoys, read })
            }
        }
    }

    fn unclassified(&self, lexical: &dataset::fold::In<'_>, token: u32) -> Option<Arc<str>> {
        let why = match spell_token(lexical, self.fields.literal, token) {
            Ok(Some(archetype)) => self.definitions.equipment_logistics(&archetype).err()?,
            Ok(None) => format!("The recording has no spelling for equipment type {token}"),
            Err(why) => why,
        };
        Some(Arc::from(format!("{POOL_UNCLASSIFIED}: {why}")))
    }

    fn add_convoy_pools(&self, at: &Hour<'_>, convoys: &Convoys, by_country: &mut BTreeMap<u32, BTreeMap<u32, TypeAcc>>) {
        let (countries, lexical) = (at.input(COUNTRIES), at.input(LEXICAL));
        let missing = |acc: &mut TypeAcc, why: &str| {
            acc.has_stock = true;
            acc.stock_missing.get_or_insert_with(|| Arc::from(why));
        };
        let mut reasons: BTreeMap<u32, Option<Arc<str>>> = BTreeMap::new();
        let mut unaccounted = |types: &mut BTreeMap<u32, TypeAcc>| match convoys {
            Ok(classified) if classified.convoys().is_empty() => {
                for (&token, acc) in types.iter_mut().filter(|&(&token, _)| classified.unresolved(token)) {
                    if let Some(why) = reasons.entry(token).or_insert_with(|| self.unclassified(&lexical, token)).as_deref() {
                        missing(acc, why);
                    }
                }
            }
            Ok(classified) => {
                for token in classified.convoys() {
                    if let Some(acc) = types.get_mut(token) {
                        missing(acc, POOL_UNREAD);
                    }
                }
            }
            Err(why) => types.values_mut().for_each(|acc| missing(acc, why)),
        };
        if !countries.complete() {
            by_country.values_mut().for_each(unaccounted);
            return;
        }
        let holders = at.holders();
        let tokens = convoys.as_ref().map_or(&[][..], Classified::convoys);
        for (row, key) in countries.rows() {
            let Ok(slot) = self.designs.slot(at, key as u32) else { continue };
            if holders.country(slot).is_none() {
                continue;
            }
            let types = by_country.entry(slot).or_default();
            let pool = countries.number(self.fields.convoys, row);
            match (tokens, pool) {
                ([token], Some(pool)) if pool != 0 || types.contains_key(token) => {
                    let acc = types.entry(*token).or_default();
                    acc.has_stock = true;
                    acc.stock_sum += i128::from(pool);
                }
                (_, Some(0)) => {}
                ([], _) | (_, None) => unaccounted(types),
                (_, Some(_)) => {
                    for token in tokens {
                        missing(types.entry(*token).or_default(), POOL_SHARED);
                    }
                }
            }
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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

    fn origin_of(&self, at: &Hour<'_>, archetypes: &dataset::fold::In<'_>, variant: u64) -> Option<u32> {
        if !archetypes.complete() {
            return None;
        }
        let row = archetypes.find(u128::from(variant))?;
        let link = |column| archetypes.number(column, row).and_then(|raw| i32::try_from(raw).ok()).filter(|&raw| raw >= 1).and_then(|raw| u32::try_from(raw).ok());
        let raw = link(self.fields.origin).or_else(|| link(self.fields.creator))?;
        self.designs.slot(at, raw).ok().filter(|&slot| at.holders().country(slot).is_some())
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
                let design = entry.variants.entry(variant).or_default();
                match stock.number(self.fields.stock_amount, slot_row) {
                    Some(amount) => {
                        entry.stock_sum += i128::from(amount);
                        *design.stock.get_or_insert(0) += i128::from(amount);
                    }
                    None => {
                        entry.stock_missing.get_or_insert_with(|| Arc::from(STOCK_UNRECORDED));
                        design.stock_missing = true;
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
                let design = entry.variants.entry(variant).or_default();
                match (lines.number(self.fields.line_speed, slot_row), lines.number(self.fields.line_cost, slot_row)) {
                    (Some(speed), Some(cost)) if cost > 0 => {
                        let daily = i128::from(speed) * 100_000 / i128::from(cost);
                        entry.daily_sum += daily;
                        *design.daily.get_or_insert(0) += daily;
                    }
                    (Some(_), Some(_)) => {
                        entry.daily_missing.get_or_insert(NON_POSITIVE_COST);
                        design.daily_missing = true;
                    }
                    _ => {
                        entry.daily_missing.get_or_insert("A line's speed or cost was not recorded at this hour.");
                        design.daily_missing = true;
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
        let convoys = self.convoys(&lexical);
        self.add_convoy_pools(at, &convoys, &mut by_country);
        let t2 = prof.then(std::time::Instant::now);

        self.shown.clear();
        let mut live_series: BTreeMap<u64, Reading> = BTreeMap::new();
        let bound = NEED_BOUND_RAW.unsigned_abs();

        let mut batch_variants: Vec<u64> = Vec::new();
        for (&country_slot, types) in &by_country {
            if holders.country(country_slot).is_none() {
                continue;
            }
            for (&token, acc) in types {
                if acc.has_activity() {
                    if let Some(v) = acc.first_variant {
                        batch_variants.push(v);
                    }
                    if token != 0 {
                        for (&variant, design) in &acc.variants {
                            if design.active() {
                                batch_variants.push(variant);
                            }
                        }
                    }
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
        let mut shown_rows: Vec<((u32, u32, Option<u64>), RowKey, Vec<Cell>)> = Vec::with_capacity(by_country.values().map(BTreeMap::len).sum());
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
                } else if let Some(why) = &acc.stock_missing {
                    (Value::NotRecorded(reason(why)), Reading::Missing(Arc::clone(why)))
                } else {
                    let val = Fixed::new(acc.stock_sum, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known);
                    let reading = i64::try_from(acc.stock_sum).map_or_else(|_| Reading::Missing(Arc::from(TOO_LARGE)), Reading::Value);
                    (val, reading)
                };

                let sk = part_key(u64::from(country_slot), token);
                if sk != RECORDED {
                    live_series.insert(sk, series_reading);
                }
                let logistics = if let Some(why) = logistics_refusal.as_deref() {
                    Err(Value::NotRecorded(reason(why)))
                } else if !is_player {
                    Err(Value::NotApplicable(reason(AI_NEED)))
                } else if acc.logistics.is_empty() {
                    Err(Value::NotApplicable(reason(NO_LOGISTICS)))
                } else {
                    let balance: i128 = acc.logistics.iter().map(|&(balance, _, _)| i128::from(balance)).sum();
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
                    Ok((need, balance))
                };
                if let Some(part) = share_part(token) {
                    live_series.insert(part_key(u64::from(country_slot), part), share_reading(&logistics));
                }
                if !active {
                    continue;
                }

                let produced_val = if blocked {
                    Value::NotRecorded(reason(UNTYPED_HOLDS))
                } else if let Some(why) = lines_refusal.as_deref() {
                    Value::NotRecorded(reason(why))
                } else if let Some(why) = acc.daily_missing {
                    Value::NotRecorded(reason(why))
                } else {
                    Fixed::new(acc.daily_sum, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
                };

                let (need_val, balance_val) = match logistics {
                    Err(why) => (why.clone(), why),
                    Ok((need, balance)) => {
                        let figure = |raw| Fixed::new(raw, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known);
                        (need.map_or_else(|why| Value::NotRecorded(reason(&why)), figure), figure(balance))
                    }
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
                let type_key = format!("{}/t#{token}", country.key.as_str());
                shown_rows.push((
                    (country_slot, token, None),
                    RowKey::new(type_key.clone()),
                    vec![Cell::Text(name), art, Cell::Value(stored_val), Cell::Value(produced_val), Cell::Value(need_val), Cell::Value(balance_val), Cell::Empty],
                ));
                if token == 0 {
                    continue;
                }
                let whole = stock_refusal.is_none() && !blocked && acc.stock_missing.is_none() && acc.variants.values().all(|design| !design.stock_missing) && acc.variants.values().filter_map(|design| design.stock).sum::<i128>() == acc.stock_sum;
                for (&variant, design) in acc.variants.iter().filter(|(_, design)| whole && design.active()) {
                    let figure = |sum: Option<i128>, missing: bool| match sum.filter(|_| !missing).and_then(|raw| Fixed::new(raw, 5).ok()) {
                        Some(value) => Cell::Value(Value::known(value)),
                        None => Cell::Empty,
                    };
                    let stored = figure(design.stock.or(Some(0)), design.stock_missing);
                    let produced = if lines_refusal.is_some() { Cell::Empty } else { figure(design.daily.or(Some(0)), design.daily_missing) };
                    let origin = self.origin_of(at, &archetypes, variant).map_or(Cell::Empty, |slot| Cell::Value(Value::known(Fixed::integer(i128::from(slot)))));
                    let shown = self.designs.design(at, holders, variant);
                    shown_rows.push(((country_slot, token, Some(variant)), RowKey::new(format!("{type_key}/v#{variant}")), vec![shown.name_cell(), shown.art_cell(), stored, produced, Cell::Empty, Cell::Empty, origin]));
                }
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
