use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use dataset::art::{EquipmentIcon, equipment, equipment_type};
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::level::RECORDED;
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown};
use replay_data::rows::TableId;
use views::series::part_key;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, NumberFormat, TextValue, Value};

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
    version: 13,
    title: "Equipment stockpile",
    shape: Shape::Countries(dataset::Unplaced::OfNoCountry),
    key: "Owner tag, holder slot and equipment type token (TAG#slot/t#token) for a type row, and that key with /v#variant for each design of the type the country stores or makes, named as the game names it (its own name, else its equipment localised for its origin country, else for its creator's original tag, with its variant name appended where the design asks), and listed while the designs' stock adds up to the type's (a convoy type's pool is kept apart from any design); the companion series is keyed by (slot << 32) | part, where the part is the token for units stored in hundred-thousandths, and the token with bit 31 set (SHARE) for the surplus or shortage as a share of the need: Balance over Need in hundredths of a percent, rounded half away from zero; bit 31 alone, the share of the row without a type, says so while the country stores or makes something whose type could not be read: a type without a line is then not recorded for that country, not absent",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag is not known or none of StockByVariant, ProductionLines and LogisticsEquipment is complete. Missing StockByVariant marks Stored not recorded and the companion series dark; missing ProductionLines or CountryLinks marks Produced not recorded; missing LogisticsEquipment marks Need and Balance not recorded, and the share with them. AI countries have no LogisticsEquipment rows: the game computes no need for them, so Need and Balance are not applicable, saying so, as they are for a type the country's logistics lists for none of its needs; the share is then missing with the same words. A type whose need is zero or below has no share, saying so. Untyped designs with stock or production mark resolved types' Stored and Produced not recorded with that reason, and the name of the row without a type as known in part, saying so. A convoy type's Stored is not recorded, naming why, while Countries is not complete or the country's convoy pool total was not read at the hour, and when the recorded content names several convoy types, since the pool is one total across them. While the recording cannot tell which equipment types are convoys (its unit category names or equipment definitions are unavailable), every type's Stored is not recorded, naming why, for a country whose convoy pool holds convoys or was not read; while it reads no type as a convoy, so does each type whose own equipment definition it cannot read. Equipment type names come from LexicalTokens and the recording's localisation",
};

pub const SHARE: u32 = 1 << 31;

pub(crate) const fn share_part(token: u32) -> Option<u32> {
    if token & SHARE == 0 { Some(token | SHARE) } else { None }
}

pub const SHARE_DECIMALS: u8 = 2;
pub(crate) const NO_NEED: &str = "This type has no need at this hour, so a surplus has no share of it.";

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const ARCHETYPES: usize = FIRST + designs::INPUTS.len();
const STOCK: usize = ARCHETYPES + 1;
const PROD_LINES: usize = ARCHETYPES + 2;
const LOGISTICS: usize = ARCHETYPES + 3;
const COUNTRIES: usize = ARCHETYPES + 4;
const SERIES_INPUTS: [usize; 9] = [0, 1, LEXICAL, LINKS, ARCHETYPES, STOCK, PROD_LINES, LOGISTICS, COUNTRIES];

const COUNTED: [usize; 4] = [STOCK, PROD_LINES, LOGISTICS, COUNTRIES];
const STOCKS: usize = 0;
const LINES: usize = 1;
const NEEDS: usize = 2;
const POOLS: usize = 3;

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
    stored: Stored::Nothing,
    seed: Seed::Hour,
    series: true,
    open: |instance, facts| fold::lent(Stockpile::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), instance.rows().map(str::to_owned)), facts, DATASET.inputs),
};

const NEED_BOUND_RAW: i64 = 0x53e2_d620_fb40;
const AI_NEED: &str = "The game doesn't compute surplus or shortage for AI-controlled countries.";
const NO_LOGISTICS: &str = "The game's logistics lists this type for none of the country's needs at this hour.";
const NEED_UNAVAILABLE: &str = "Need unavailable.";
const UNTYPED_HOLDS: &str = "Designs with no recorded type hold or make some of this; its total may miss them.";
const TYPES_UNREAD: &str = "The type of some of this country's equipment couldn't be read at this hour.";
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
    fn miss_stock(&mut self, why: &str) {
        self.has_stock = true;
        self.stock_missing.get_or_insert_with(|| Arc::from(why));
    }

    fn has_activity(&self) -> bool {
        let stock_active = self.has_stock && (self.stock_sum != 0 || self.stock_missing.is_some());
        let daily_active = self.has_daily && (self.daily_sum != 0 || self.daily_missing.is_some());
        let log_active = self.logistics.iter().any(|&(b, s, a)| b != 0 || s != 0 || a.is_some_and(|v| v != 0));
        stock_active || daily_active || log_active
    }
}

#[derive(Clone, Copy)]
enum Adds {
    Stock(Option<i64>),
    Daily(Option<i128>),
    Need(i64, i64, Option<i64>),
    Pool(Option<i64>),
}

#[derive(Clone, Copy)]
struct Counted {
    country: u32,
    token: u32,
    variant: Option<u64>,
    adds: Adds,
}

#[derive(Default)]
struct TypeSum {
    stocks: i64,
    stock: i128,
    unread: i64,
    lines: i64,
    daily: i128,
    unmade: i64,
    needs: BTreeMap<u32, (i64, i64, Option<i64>)>,
}

#[derive(Clone, PartialEq)]
struct SharedByLines {
    player: bool,
    untyped_blocks: bool,
    pools: Vec<Option<i64>>,
}

#[derive(Default)]
struct CountrySum {
    types: BTreeMap<u32, TypeSum>,
    pools: BTreeMap<u32, Option<i64>>,
    shared: Option<SharedByLines>,
}

struct Told<'a, 'b> {
    lexical: &'a dataset::fold::In<'b>,
    convoys: &'a Convoys,
    logistics_refusal: Option<widget_data::missing::Missing>,
    pools_read: bool,
}

#[derive(Default)]
struct Sums {
    rows: [Vec<Option<Counted>>; COUNTED.len()],
    countries: BTreeMap<u32, CountrySum>,
    touched: Vec<(u32, u32)>,
    due: BTreeSet<u32>,
    complete: Vec<bool>,
    convoys: Option<Convoys>,
}

impl TypeSum {
    fn is_empty(&self) -> bool {
        self.stocks == 0 && self.lines == 0 && self.needs.is_empty()
    }

    fn acc(&self) -> TypeAcc {
        TypeAcc {
            stock_sum: self.stock,
            stock_missing: (self.unread > 0).then(|| Arc::from(STOCK_UNRECORDED)),
            has_stock: self.stocks > 0,
            daily_sum: self.daily,
            daily_missing: (self.unmade > 0).then_some(NON_POSITIVE_COST),
            has_daily: self.lines > 0,
            logistics: self.needs.values().copied().collect(),
            variants: BTreeMap::new(),
        }
    }
}

impl Sums {
    fn put(&mut self, table: usize, at: u32, row: Option<Counted>) {
        let rows = &mut self.rows[table];
        if rows.len() <= at as usize {
            rows.resize(at as usize + 1, None);
        }
        let was = std::mem::replace(&mut rows[at as usize], row);
        if let Some(was) = was {
            self.count(at, was, -1);
        }
        if let Some(row) = row {
            self.count(at, row, 1);
        }
    }

    fn count(&mut self, at: u32, row: Counted, by: i64) {
        let country = self.countries.entry(row.country).or_default();
        if let Adds::Pool(pool) = row.adds {
            self.touched.push((row.country, 0));
            if by > 0 {
                country.pools.insert(at, pool);
            } else {
                country.pools.remove(&at);
            }
        } else {
            self.touched.push((row.country, row.token));
            let sum = country.types.entry(row.token).or_default();
            match row.adds {
                Adds::Stock(amount) => {
                    sum.stocks += by;
                    sum.stock += i128::from(by) * i128::from(amount.unwrap_or(0));
                    sum.unread += if amount.is_none() { by } else { 0 };
                }
                Adds::Daily(daily) => {
                    sum.lines += by;
                    sum.daily += i128::from(by) * daily.unwrap_or(0);
                    sum.unmade += if daily.is_none() { by } else { 0 };
                }
                Adds::Need(balance, stock, available) if by > 0 => {
                    sum.needs.insert(at, (balance, stock, available));
                }
                Adds::Need(..) => {
                    sum.needs.remove(&at);
                }
                Adds::Pool(_) => {}
            }
            if sum.is_empty() {
                country.types.remove(&row.token);
            }
        }
        if country.types.is_empty() && country.pools.is_empty() {
            self.countries.remove(&row.country);
        }
    }

}

fn untyped_blocks(types: &BTreeMap<u32, TypeAcc>) -> bool {
    types.get(&0).is_some_and(|acc| {
        (acc.has_stock && (acc.stock_sum != 0 || acc.stock_missing.is_some()))
            || (acc.has_daily && (acc.daily_sum != 0 || acc.daily_missing.is_some()))
    })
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
    only: Option<String>,
    series_only: bool,
    sums: Sums,
}

#[derive(Clone, PartialEq)]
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
    fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>, only: Option<String>) -> Self {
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
            only,
            series_only: false,
            sums: Sums::default(),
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
        match &mut self.classified {
            Some(classified) if !stirred(lexical) => classified.clone(),
            Some(Ok(Classified::Known { convoys })) if !lexical.whole && !lexical.moved && lexical.deleted().is_empty() => {
                if let Ok(Some(names)) = self.definitions.equipment_archetypes_in_category("convoy") {
                    for (row, token) in lexical.touched() {
                        let Ok(token) = u32::try_from(token) else { continue };
                        convoys.retain(|&held| held != token);
                        if lexical.text(self.fields.literal, row).is_some_and(|literal| names.iter().any(|name| name.as_bytes() == literal)) {
                            convoys.push(token);
                        }
                    }
                }
                Ok(Classified::Known { convoys: convoys.clone() })
            }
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

    fn pool_unaccounted(&self, lexical: &dataset::fold::In<'_>, convoys: &Convoys, reasons: &mut BTreeMap<u32, Option<Arc<str>>>, types: &mut BTreeMap<u32, TypeAcc>) {
        match convoys {
            Ok(classified) if classified.convoys().is_empty() => {
                for (&token, acc) in types.iter_mut().filter(|&(&token, _)| classified.unresolved(token)) {
                    if let Some(why) = reasons.entry(token).or_insert_with(|| self.unclassified(lexical, token)).as_deref() {
                        acc.miss_stock(why);
                    }
                }
            }
            Ok(classified) => {
                for token in classified.convoys() {
                    if let Some(acc) = types.get_mut(token) {
                        acc.miss_stock(POOL_UNREAD);
                    }
                }
            }
            Err(why) => types.values_mut().for_each(|acc| acc.miss_stock(why)),
        }
    }

    fn add_pool(&self, lexical: &dataset::fold::In<'_>, convoys: &Convoys, reasons: &mut BTreeMap<u32, Option<Arc<str>>>, pool: Option<i64>, types: &mut BTreeMap<u32, TypeAcc>) {
        let tokens = convoys.as_ref().map_or(&[][..], Classified::convoys);
        match (tokens, pool) {
            ([token], Some(pool)) if pool != 0 || types.contains_key(token) => {
                let acc = types.entry(*token).or_default();
                acc.has_stock = true;
                acc.stock_sum += i128::from(pool);
            }
            (_, Some(0)) => {}
            ([], _) | (_, None) => self.pool_unaccounted(lexical, convoys, reasons, types),
            (_, Some(_)) => {
                for token in tokens {
                    types.entry(*token).or_default().miss_stock(POOL_SHARED);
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
        self.classified = None;
        self.sums = Sums::default();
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
        let convoys = self.convoys(&at.input(LEXICAL));
        let holders = at.holders();
        let only = self.only.as_deref();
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
                if !holders.shows(country_slot, only) {
                    continue;
                }
                let token = self.token_of(&archetypes, variant);
                let entry = by_country.entry(country_slot).or_default().entry(token).or_default();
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
                if !holders.shows(country_slot, only) {
                    continue;
                }
                let variant = lines.number(self.fields.line_variant, slot_row).unwrap_or(0) as u64;
                let token = self.token_of(&archetypes, variant);
                let entry = by_country.entry(country_slot).or_default().entry(token).or_default();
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
                if !holders.shows(country_slot, only) {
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

        let countries = at.input(COUNTRIES);
        let mut reasons = BTreeMap::new();
        if countries.complete() {
            for (row, key) in countries.rows() {
                let Ok(slot) = self.designs.slot(at, key as u32) else { continue };
                if holders.country(slot).is_some() && holders.shows(slot, only) {
                    self.add_pool(&lexical, &convoys, &mut reasons, countries.number(self.fields.convoys, row), by_country.entry(slot).or_default());
                }
            }
        } else {
            by_country.values_mut().for_each(|types| self.pool_unaccounted(&lexical, &convoys, &mut reasons, types));
        }

        self.shown.clear();

        let mut batch_variants: Vec<u64> = Vec::new();
        for (&country_slot, types) in &by_country {
            if holders.country(country_slot).is_none() {
                continue;
            }
            for (&token, acc) in types {
                if token != 0 && acc.has_activity() {
                    batch_variants.extend(acc.variants.iter().filter_map(|(&variant, design)| design.active().then_some(variant)));
                }
            }
        }
        if batch_variants.len() >= 128 {
            batch_variants.sort_unstable();
            batch_variants.dedup();
            self.designs.design_batch(at, holders, &batch_variants);
        }

        let mut type_name_cache: std::collections::HashMap<u32, TextValue> = std::collections::HashMap::new();
        let mut type_art_cache: std::collections::HashMap<(u32, Option<&str>), Cell> = std::collections::HashMap::new();
        let mut shown_rows: Vec<((u32, u32, Option<u64>), RowKey, Vec<Cell>)> = Vec::with_capacity(by_country.values().map(BTreeMap::len).sum());
        let untyped_holds_val = Value::NotRecorded(reason(UNTYPED_HOLDS));

        for (&country_slot, types) in &by_country {
            let Some(country) = holders.country(country_slot) else { continue };
            let blocks = untyped_blocks(types);
            let is_player = player_slots.contains(&country_slot);
            for (&token, acc) in types {
                let active = acc.has_activity();
                let blocked = token != 0 && blocks;
                if !active {
                    continue;
                }
                let stored_val = if blocked {
                    untyped_holds_val.clone()
                } else if let Some(why) = stock_refusal.as_deref() {
                    Value::NotRecorded(reason(why))
                } else if let Some(why) = &acc.stock_missing {
                    Value::NotRecorded(reason(why))
                } else {
                    Fixed::new(acc.stock_sum, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
                };
                let logistics = self.logistics_of(&lexical, logistics_refusal.as_deref(), is_player, token, acc);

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
                let tag = holder_tag(holders, country_slot);
                let art = type_art_cache.entry((token, tag)).or_insert_with(|| self.type_art(&lexical, token, &name, tag)).clone();
                let name = match name {
                    TextValue::Known(text) if token == 0 && blocks => TextValue::Partial { text, reason: reason(TYPES_UNREAD), bound: Bound::Partial },
                    name => name,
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

        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn logistics_of(&self, lexical: &dataset::fold::In<'_>, refusal: Option<&str>, is_player: bool, token: u32, acc: &TypeAcc) -> Logistics {
        if let Some(why) = refusal {
            return Err(Value::NotRecorded(reason(why)));
        }
        if !is_player {
            return Err(Value::NotApplicable(reason(AI_NEED)));
        }
        if acc.logistics.is_empty() {
            return Err(Value::NotApplicable(reason(NO_LOGISTICS)));
        }
        let balance: i128 = acc.logistics.iter().map(|&(balance, _, _)| i128::from(balance)).sum();
        let need = acc.logistics.iter().try_fold(0_i128, |sum, &(balance, stock, available)| {
            let available = match available {
                Some(amount) => amount,
                None => self.stock_available(lexical, token, stock)?,
            };
            let amount = available.wrapping_sub(balance);
            if amount.unsigned_abs() >= NEED_BOUND_RAW.unsigned_abs() {
                return Err(NEED_UNAVAILABLE.to_owned());
            }
            Ok(sum + i128::from(amount))
        });
        Ok((need, balance))
    }

    fn token_of(&self, archetypes: &dataset::fold::In<'_>, variant: u64) -> u32 {
        if !archetypes.complete() {
            return 0;
        }
        archetypes.find(u128::from(variant)).and_then(|row| archetypes.number(self.fields.archetype, row)).and_then(|token| u32::try_from(token).ok()).unwrap_or(0)
    }

    fn counted(&self, at: &Hour<'_>, archetypes: &dataset::fold::In<'_>, table: usize, row: u32, key: u128) -> Option<Counted> {
        let (holders, read) = (at.holders(), at.input(COUNTED[table]));
        let number = |column: usize| read.number(column, row);
        let country = match table {
            STOCKS => (key >> 64) as u32,
            LINES => self.designs.slot(at, number(self.fields.line_country).unwrap_or(0) as u32).ok()?,
            NEEDS => self.designs.slot(at, (key >> 32) as u32).ok()?,
            _ => self.designs.slot(at, key as u32).ok()?,
        };
        if holders.country(country).is_none() || !holders.shows(country, self.only.as_deref()) {
            return None;
        }
        let made = |variant: u64, adds: Adds| Counted { country, token: self.token_of(archetypes, variant), variant: Some(variant), adds };
        Some(match table {
            STOCKS => made(key as u64, Adds::Stock(number(self.fields.stock_amount))),
            LINES => {
                let daily = number(self.fields.line_speed).zip(number(self.fields.line_cost)).filter(|&(_, cost)| cost > 0).map(|(speed, cost)| i128::from(speed) * 100_000 / i128::from(cost));
                made(number(self.fields.line_variant).unwrap_or(0) as u64, Adds::Daily(daily))
            }
            NEEDS => {
                let token = number(self.fields.log_token).and_then(|token| u32::try_from(token).ok()).unwrap_or(0);
                let need = Adds::Need(number(self.fields.log_balance).unwrap_or(0), number(self.fields.log_stock).unwrap_or(0), number(self.fields.log_available));
                Counted { country, token, variant: None, adds: need }
            }
            _ => Counted { country, token: 0, variant: None, adds: Adds::Pool(number(self.fields.convoys)) },
        })
    }

    fn sum_up(&self, at: &Hour<'_>, sums: &mut Sums, readable: [bool; COUNTED.len()]) {
        let archetypes = at.input(ARCHETYPES);
        for table in (0..COUNTED.len()).filter(|&table| readable[table]) {
            for (row, key) in at.input(COUNTED[table]).rows() {
                sums.put(table, row, self.counted(at, &archetypes, table, row, key));
            }
        }
    }

    fn sum_moved(&self, at: &Hour<'_>, sums: &mut Sums, readable: [bool; COUNTED.len()]) {
        let archetypes = at.input(ARCHETYPES);
        for table in (0..COUNTED.len()).filter(|&table| readable[table]) {
            let read = at.input(COUNTED[table]);
            for &(row, _) in read.deleted() {
                sums.put(table, row, None);
            }
            for (row, key) in read.touched() {
                sums.put(table, row, self.counted(at, &archetypes, table, row, key));
            }
        }
        let retyped: HashSet<u64> = archetypes.deleted().iter().copied().chain(archetypes.touched()).map(|(_, key)| key as u64).collect();
        if retyped.is_empty() {
            return;
        }
        for table in [STOCKS, LINES] {
            for row in 0..sums.rows[table].len() {
                if let Some(held) = sums.rows[table][row]
                    && let Some(variant) = held.variant.filter(|variant| retyped.contains(variant))
                {
                    sums.put(table, row as u32, Some(Counted { token: self.token_of(&archetypes, variant), ..held }));
                }
            }
        }
    }

    fn follow(&mut self, at: &Hour<'_>, afresh: bool) {
        let (lexical, links) = (at.input(LEXICAL), at.input(LINKS));
        let counted = COUNTED.map(|input| at.input(input));
        let complete: Vec<bool> = [ARCHETYPES, LEXICAL, LINKS, STOCK, PROD_LINES, LOGISTICS, COUNTRIES].iter().map(|&input| at.input(input).complete()).collect();
        let readable = [counted[STOCKS].complete(), counted[LINES].complete() && links.complete(), counted[NEEDS].complete() && links.complete(), counted[POOLS].complete()];
        let logistics_refusal = (!readable[NEEDS]).then(|| if counted[NEEDS].complete() { links.refusal() } else { counted[NEEDS].refusal() });
        let convoys = self.convoys(&lexical);
        let mut sums = std::mem::take(&mut self.sums);
        let afresh = afresh || sums.complete != complete || stirred(&links) || counted.iter().chain([&at.input(ARCHETYPES)]).any(|input| input.whole || input.moved);
        if afresh {
            sums = Sums { complete, ..Sums::default() };
            self.sum_up(at, &mut sums, readable);
            sums.due.extend(sums.countries.keys());
        } else {
            self.sum_moved(at, &mut sums, readable);
            let unspelt = |country: &CountrySum| country.types.values().any(|sum| sum.needs.values().any(|&(_, _, available)| available.is_none()));
            if sums.convoys.as_ref() != Some(&convoys) || (stirred(&lexical) && convoys.as_ref().map_or(true, |classified| classified.convoys().is_empty())) {
                sums.due.extend(sums.countries.keys());
            } else if stirred(&lexical) {
                sums.due.extend(sums.countries.iter().filter(|(_, country)| unspelt(country)).map(|(&slot, _)| slot));
            }
        }
        let (mut touched, due) = (std::mem::take(&mut sums.touched), std::mem::take(&mut sums.due));
        touched.extend(due.iter().map(|&slot| (slot, 0)));
        touched.sort_unstable();
        touched.dedup();
        if counted[STOCKS].complete() {
            self.series.lit();
            self.series_dark = false;
            let gone: Vec<u64> = if afresh { self.series.keys().filter(|key| !sums.countries.contains_key(&((key >> 32) as u32))).collect() } else { Vec::new() };
            for key in gone {
                self.series.gone(key);
            }
            let told = Told { lexical: &lexical, convoys: &convoys, logistics_refusal, pools_read: readable[POOLS] };
            let mut reasons = BTreeMap::new();
            for moved in touched.chunk_by(|a, b| a.0 == b.0) {
                let slot = moved[0].0;
                let empty = CountrySum::default();
                let country = sums.countries.get(&slot).unwrap_or(&empty);
                let shared = self.shared_by_lines(&told, &mut reasons, country);
                if due.contains(&slot) || country.shared.as_ref() != Some(&shared) {
                    let drawn = self.series.keys_range(u64::from(slot) << 32..=u64::from(slot) << 32 | u64::from(u32::MAX)).map(|key| key as u32 & !SHARE);
                    let pooled = convoys.as_ref().map_or(&[][..], Classified::convoys);
                    let tokens: BTreeSet<u32> = country.types.keys().chain(pooled).copied().chain(drawn).collect();
                    for token in tokens {
                        self.draw(&told, &mut reasons, slot, country, &shared, token);
                    }
                    if let Some(country) = sums.countries.get_mut(&slot) {
                        country.shared = Some(shared);
                    }
                } else {
                    for &(_, token) in moved {
                        self.draw(&told, &mut reasons, slot, country, &shared, token);
                    }
                }
            }
        } else {
            self.series.dark(Dark::Blind(Arc::from(counted[STOCKS].refusal().as_str())));
            self.series_dark = true;
        }
        sums.convoys = Some(convoys);
        self.sums = sums;
    }

    fn type_of(&self, told: &Told<'_, '_>, reasons: &mut BTreeMap<u32, Option<Arc<str>>>, country: &CountrySum, token: u32) -> Option<TypeAcc> {
        let sum = country.types.get(&token).map(TypeSum::acc);
        if told.pools_read && told.convoys.as_ref().is_ok_and(|classified| !classified.convoys().is_empty() && !classified.convoys().contains(&token)) {
            return sum;
        }
        let mut types: BTreeMap<u32, TypeAcc> = sum.map(|acc| (token, acc)).into_iter().collect();
        if told.pools_read {
            for &pool in country.pools.values() {
                self.add_pool(told.lexical, told.convoys, reasons, pool, &mut types);
            }
        } else {
            self.pool_unaccounted(told.lexical, told.convoys, reasons, &mut types);
        }
        types.remove(&token)
    }

    fn shared_by_lines(&self, told: &Told<'_, '_>, reasons: &mut BTreeMap<u32, Option<Arc<str>>>, country: &CountrySum) -> SharedByLines {
        let untyped: BTreeMap<u32, TypeAcc> = self.type_of(told, reasons, country, 0).map(|acc| (0, acc)).into_iter().collect();
        SharedByLines {
            player: country.types.values().any(|sum| !sum.needs.is_empty()),
            untyped_blocks: untyped_blocks(&untyped),
            pools: country.pools.values().copied().collect(),
        }
    }

    fn draw(&mut self, told: &Told<'_, '_>, reasons: &mut BTreeMap<u32, Option<Arc<str>>>, slot: u32, country: &CountrySum, shared: &SharedByLines, token: u32) {
        let (stored, share) = (part_key(u64::from(slot), token), share_part(token).map(|part| part_key(u64::from(slot), part)));
        let Some(acc) = self.type_of(told, reasons, country, token).filter(|acc| acc.has_stock || acc.has_activity()) else {
            self.series.gone(stored);
            share.into_iter().for_each(|key| self.series.gone(key));
            return;
        };
        let reading = if token != 0 && shared.untyped_blocks {
            Reading::Missing(Arc::from(UNTYPED_HOLDS))
        } else if let Some(why) = &acc.stock_missing {
            Reading::Missing(Arc::clone(why))
        } else {
            i64::try_from(acc.stock_sum).map_or_else(|_| Reading::Missing(Arc::from(TOO_LARGE)), Reading::Value)
        };
        if stored != RECORDED {
            self.series.set(stored, reading);
        }
        if let Some(key) = share {
            let logistics = self.logistics_of(told.lexical, told.logistics_refusal.as_deref(), shared.player, token, &acc);
            let reading = match share_reading(&logistics) {
                Reading::Missing(_) if token == 0 && shared.untyped_blocks => Reading::Missing(Arc::from(TYPES_UNREAD)),
                reading => reading,
            };
            self.series.set(key, reading);
        }
    }
}

impl Fold for Stockpile {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = if self.series_only { designs::Changed::default() } else { self.designs.changes(at, held) };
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
        let afresh = self.refused || at.fresh || held || (self.series_only && self.series_dark && stock.complete());
        if !(afresh || changed.all || !changed.variants.is_empty() || moved) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if self.series_only { self.follow(at, afresh) } else { self.rebuild(at) }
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

    fn series_only(&mut self) {
        self.series_only = true;
    }

    fn series_inputs(&self) -> Option<&'static [usize]> {
        Some(&SERIES_INPUTS)
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
