use std::collections::HashMap;

use dataset::fold::{self, Dataset, Input, Seed, Stored};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};
use replay_data::rows::{SharedMarketPool, SharedMarketPriceLevels, TableId};
use widget_core::model::{Cell, Column, RowKey};

use crate::market::{self, BASE, Built, Cx, FIXED5, Market, Rows};

pub static INVENTORY: Descriptor = Descriptor {
    name: "economy.market-inventory",
    version: 1,
    title: "Market inventory",
    shape: Shape::Table,
    key: "The seller's recorded country id and the listed design's id (country:variant), with #n after a design listed a further n times by one seller; one row for every item a country lists on the international market at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new("equipment", CellKind::Text, "The listed design's name, from the recording's own design definitions and localisation; not recorded with the reason when the recording does not name it").label("Equipment"),
        ColumnSpec::new("equipment-art", CellKind::Art, "The listed design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools over the creator's recorded ruling party, culture, faction and capital continent; a named placeholder when no picture matches or a fact is not recorded").label("Equipment icon"),
        ColumnSpec::new("amount", CellKind::Value, "Units listed on the market (recorded in hundred-thousandths)").label("On market").decimals(5),
        ColumnSpec::new("level", CellKind::Text, "The seller's price level for this design: Low, Normal or High; not recorded when the seller lists no level for it or a level this app does not know").label("Price level"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryMarket is not complete; a seller without a country keeps its recorded id with the reason; a seller whose inventory does not read is left out and counted in the population refusal; a design or price level the recording does not hold is not recorded with its reason",
};

const MARKET_FIELDS: [&str; 2] = ["inventory", "prices"];

const INPUTS: [Input; 15] = [BASE[0], BASE[1], BASE[2], BASE[3], BASE[4], BASE[5], BASE[6], BASE[7], BASE[8], BASE[9], BASE[10], BASE[11], BASE[12], BASE[13], Input { table: TableId::CountryMarket, columns: &MARKET_FIELDS, keyed: true }];

pub static DATASET: Dataset = Dataset {
    descriptor: &INVENTORY,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Market::new(Inventory::new(), facts.names.clone(), facts.definitions.clone()), facts, DATASET.inputs),
};

pub const NO_LEVEL: &str = "The seller lists no price level for this design at this hour";
pub const LEVELS_NOT_RECORDED: &str = "The seller's price levels were not recorded at this hour";

pub struct Inventory {
    inventory: usize,
    prices: usize,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    pub fn new() -> Self {
        Self { inventory: fold::column(TableId::CountryMarket, MARKET_FIELDS[0]), prices: fold::column(TableId::CountryMarket, MARKET_FIELDS[1]) }
    }
}

impl Rows for Inventory {
    type Id = (u32, u64, u32);
    const TABLE: TableId = TableId::CountryMarket;
    const WHAT: &'static str = "Market inventories";

    fn columns() -> Vec<Column> {
        market::columns(&INVENTORY, &["amount"], &[])
    }

    fn build(&self, cx: &mut Cx<'_, '_>, slot: u32, key: u128, out: &mut Built<Self::Id>, variants: &mut Vec<u64>) -> Result<(), String> {
        let country = key as u32;
        let pool = match cx.main.opaque::<SharedMarketPool>(self.inventory, slot) {
            Some(Ok(pool)) => pool,
            Some(Err(error)) => return Err(format!("the inventory of country {country} does not decode: {error}")),
            None => return Err(format!("the inventory of country {country} is not recorded")),
        };
        let levels = cx.main.opaque::<SharedMarketPriceLevels>(self.prices, slot);
        let seller = cx.party(country).cells();
        let mut repeats: HashMap<u64, u32> = HashMap::new();
        for item in &pool.items {
            let repeat = repeats.entry(item.variant).or_default();
            let id = (country, item.variant, *repeat);
            *repeat += 1;
            variants.push(item.variant);
            let design = cx.design(item.variant);
            let level = match &levels {
                Some(Ok(levels)) => levels.iter().find(|level| level.variant == item.variant).map_or_else(|| market::not_recorded(NO_LEVEL), |level| market::price_level(level.level)),
                Some(Err(error)) => market::not_recorded(&format!("The seller's price levels do not decode: {error}")),
                None => market::not_recorded(LEVELS_NOT_RECORDED),
            };
            let row = match id.2 {
                0 => format!("{country}:{}", item.variant),
                n => format!("{country}:{}#{n}", item.variant),
            };
            let mut cells = Vec::with_capacity(INVENTORY.columns.len());
            cells.extend(seller.iter().cloned());
            cells.extend([design.name_cell(), design.art_cell(), Cell::Value(market::fixed(item.amount_raw, FIXED5)), Cell::Text(level)]);
            out.push((id, RowKey::new(row), cells));
        }
        Ok(())
    }
}
