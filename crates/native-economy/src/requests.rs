use dataset::fold::{self, Dataset, Input, Seed, Stored};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};
use replay_data::rows::{SharedMarketPool, SharedMarketPriceLevels, TableId};
use widget_core::model::{Cell, Column};

use crate::market::{self, BASE, Built, Cx, FIXED5, Market, Rows};

pub static REQUESTS: Descriptor = Descriptor {
    name: "economy.market-requests",
    version: 1,
    title: "Market requests",
    shape: Shape::Table,
    key: "The request's recorded terms key (seller id, handle and kind packed as one number); one row for every open request on the international market at the hour, and where its terms list several designs one row for each, keyed <terms key>/<variant>",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new("seller", CellKind::Text, "The country asked to sell, at the hour; its recorded id with the reason when it has no country").label("Seller"),
        ColumnSpec::new("seller-art", CellKind::Art, "The seller's recorded flag chain at the hour").label("Seller Flag"),
        ColumnSpec::new("equipment", CellKind::Text, "The wanted design's name, from the recording's own design definitions and localisation; one row for each design when the terms list several").label("Wants"),
        ColumnSpec::new("equipment-art", CellKind::Art, "The wanted design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools over the creator's recorded ruling party, culture, faction and capital continent; a named placeholder when no picture matches or a fact is not recorded").label("Equipment Icon"),
        ColumnSpec::new("amount", CellKind::Value, "Units of the design wanted (recorded in hundred-thousandths); not applicable when the terms list no design").label("Amount").decimals(5),
        ColumnSpec::new("level", CellKind::Text, "The price level offered for the design: Low, Normal or High; not recorded when the terms hold none for it or one this app does not know").label("Price Offered"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or MarketContractTerms is not complete; the buyer and seller without a country keep their recorded ids with the reason; terms that do not read are left out and counted in the population refusal; a design or price level the recording does not hold is not recorded with its reason",
};

const TERMS_FIELDS: [&str; 3] = ["buyer", "equipment", "price_levels"];

const INPUTS: [Input; 15] = [BASE[0], BASE[1], BASE[2], BASE[3], BASE[4], BASE[5], BASE[6], BASE[7], BASE[8], BASE[9], BASE[10], BASE[11], BASE[12], BASE[13], Input { table: TableId::MarketContractTerms, columns: &TERMS_FIELDS, keyed: true }];

pub static DATASET: Dataset = Dataset {
    descriptor: &REQUESTS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Market::new(Requests::new(), facts.names.clone(), facts.definitions.clone()), facts, DATASET.inputs),
};

pub const REQUEST: u8 = 0;
pub const NO_LEVEL: &str = "The request holds no price level for this design";
pub const LEVELS_NOT_RECORDED: &str = "The request's price levels were not recorded at this hour";

pub fn seller_of(key: u128) -> u32 {
    (key >> 72) as u32
}

pub fn kind_of(key: u128) -> u8 {
    key as u8
}

pub struct Requests {
    buyer: usize,
    equipment: usize,
    levels: usize,
}

impl Default for Requests {
    fn default() -> Self {
        Self::new()
    }
}

impl Requests {
    pub fn new() -> Self {
        let column = |name| fold::column(TableId::MarketContractTerms, name);
        Self { buyer: column(TERMS_FIELDS[0]), equipment: column(TERMS_FIELDS[1]), levels: column(TERMS_FIELDS[2]) }
    }
}

impl Rows for Requests {
    type Id = (u128, u64);
    const TABLE: TableId = TableId::MarketContractTerms;
    const WHAT: &'static str = "Market requests and contracts";

    fn columns() -> Vec<Column> {
        market::columns(&REQUESTS, &["amount"], &[])
    }

    fn build(&self, cx: &mut Cx<'_, '_>, slot: u32, key: u128, out: &mut Built<Self::Id>, variants: &mut Vec<u64>) -> Result<(), String> {
        if kind_of(key) != REQUEST {
            return Ok(());
        }
        let buyer = cx.main.number(self.buyer, slot).and_then(|buyer| u32::try_from(buyer).ok()).ok_or_else(|| format!("the buyer of request {key} is not recorded"))?;
        let pool = match cx.main.opaque::<SharedMarketPool>(self.equipment, slot) {
            Some(Ok(pool)) => pool,
            Some(Err(error)) => return Err(format!("the equipment of request {key} does not decode: {error}")),
            None => return Err(format!("the equipment of request {key} is not recorded")),
        };
        let levels = cx.main.opaque::<SharedMarketPriceLevels>(self.levels, slot);
        let (buyer, seller) = (cx.party(buyer), cx.party(seller_of(key)));
        for term in market::terms(cx, key, &pool, variants) {
            let level = term.text(|variant| match &levels {
                Some(Ok(levels)) => levels.iter().find(|level| level.variant == variant).map_or_else(|| market::not_recorded(NO_LEVEL), |level| market::price_level(level.level)),
                Some(Err(error)) => market::not_recorded(&format!("The request's price levels do not decode: {error}")),
                None => market::not_recorded(LEVELS_NOT_RECORDED),
            });
            let amount = term.figure(|_, amount_raw| market::fixed(amount_raw, FIXED5));
            let mut cells = Vec::with_capacity(REQUESTS.columns.len());
            cells.extend(buyer.clone().cells());
            cells.extend([seller.name.clone(), seller.art.clone(), term.name, term.art, Cell::Value(amount), Cell::Text(level)]);
            out.push(((key, term.id), term.key, cells));
        }
        Ok(())
    }
}
