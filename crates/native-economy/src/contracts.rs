use dataset::fold::{self, Dataset, Input, Seed, Stored};
use dataset::rows::reason;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};
use replay_data::rows::{SharedMarketPool, TableId};
use widget_core::Value;
use widget_core::model::{Cell, Column};

use crate::market::{self, BASE, Built, Cx, FIXED5, Market, Rows};
use crate::requests::{kind_of, seller_of};

pub static CONTRACTS: Descriptor = Descriptor {
    name: "economy.market-contracts",
    version: 1,
    title: "Market contracts",
    shape: Shape::Table,
    key: "The contract's recorded terms key (seller id, handle and kind packed as one number); one row for every contract on the international market at the hour, and where its terms list several designs one row for each, keyed <terms key>/<variant>",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new("buyer", CellKind::Text, "The buying country at the hour; its recorded id with the reason when it has no country").label("Buyer"),
        ColumnSpec::new("buyer-art", CellKind::Art, "The buyer's recorded flag chain at the hour").label("Buyer Flag"),
        ColumnSpec::new("equipment", CellKind::Text, "The design sold, from the recording's own design definitions and localisation; one row for each design when the terms list several").label("Equipment"),
        ColumnSpec::new("equipment-art", CellKind::Art, "The design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools over the creator's recorded ruling party, culture, faction and capital continent; a named placeholder when no picture matches or a fact is not recorded").label("Equipment Icon"),
        ColumnSpec::new("price", CellKind::Value, "The agreed price for the design in civilian industry (recorded in hundred-thousandths); not recorded when the terms hold none for it").label("Price").unit("CIC").decimals(5),
        ColumnSpec::new("convoys", CellKind::Value, "Convoys assigned to the contract's purchase").label("Convoys Used"),
        ColumnSpec::new("convoys-needed", CellKind::Value, "Convoys the contract's purchase needs").label("Convoys Needed"),
        ColumnSpec::new("collected", CellKind::Value, "Payment collected by the purchase in civilian industry (recorded in hundred-thousandths)").label("Collected").unit("CIC").decimals(5),
        ColumnSpec::new("deliveries", CellKind::Value, "Deliveries the purchase has completed").label("Deliveries"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or MarketContractTerms is not complete; while PurchaseContracts is not complete, or holds no purchase between the contract's own seller and buyer, the purchase figures are not recorded with the reason; the buyer and seller without a country keep their recorded ids with the reason; terms that do not read are left out and counted in the population refusal",
};

const TERMS_FIELDS: [&str; 3] = ["buyer", "equipment", "prices"];
const PURCHASE_FIELDS: [&str; 6] = ["seller", "buyer", "convoys_assigned", "convoys_total", "collected_raw", "completed_deliveries"];

const INPUTS: [Input; 16] = [
    BASE[0],
    BASE[1],
    BASE[2],
    BASE[3],
    BASE[4],
    BASE[5],
    BASE[6],
    BASE[7],
    BASE[8],
    BASE[9],
    BASE[10],
    BASE[11],
    BASE[12],
    BASE[13],
    Input { table: TableId::MarketContractTerms, columns: &TERMS_FIELDS, keyed: true },
    Input { table: TableId::PurchaseContracts, columns: &PURCHASE_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &CONTRACTS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Market::new(Contracts::new(), facts.names.clone(), facts.definitions.clone()), facts, DATASET.inputs),
};

pub const CONTRACT: u8 = 1;
pub const NO_PRICE: &str = "Agreed price not recorded";
pub const PRICES_NOT_RECORDED: &str = "The contract's agreed prices were not recorded at this hour";
pub const NO_PURCHASE: &str = "No purchase between this contract's seller and buyer stands at this hour";

pub fn handle_of(key: u128) -> u64 {
    (key >> 8) as u64
}

pub struct Contracts {
    buyer: usize,
    equipment: usize,
    prices: usize,
    purchase: [usize; 6],
}

impl Default for Contracts {
    fn default() -> Self {
        Self::new()
    }
}

impl Contracts {
    pub fn new() -> Self {
        let column = |name| fold::column(TableId::MarketContractTerms, name);
        Self { buyer: column(TERMS_FIELDS[0]), equipment: column(TERMS_FIELDS[1]), prices: column(TERMS_FIELDS[2]), purchase: PURCHASE_FIELDS.map(|name| fold::column(TableId::PurchaseContracts, name)) }
    }

    fn progress(&self, cx: &Cx<'_, '_>, key: u128, seller: u32, buyer: u32) -> [Value; 4] {
        let Some(purchases) = cx.extra else { return [(); 4].map(|()| Value::NotRecorded(reason(NO_PURCHASE))) };
        if !purchases.complete() {
            let why = format!("Purchase progress is not known at this hour: {}", purchases.refusal(TableId::PurchaseContracts));
            return [(); 4].map(|()| Value::NotRecorded(reason(&why)));
        }
        let read = |field: usize, slot: u32| purchases.number(self.purchase[field], slot);
        let Some(slot) = purchases.find(u128::from(handle_of(key))).filter(|&slot| read(0, slot) == Some(i64::from(seller)) && read(1, slot) == Some(i64::from(buyer))) else {
            return [(); 4].map(|()| Value::NotRecorded(reason(NO_PURCHASE)));
        };
        [
            market::count(read(2, slot), "The convoys assigned to the purchase were not recorded at this hour"),
            market::count(read(3, slot), "The convoys the purchase needs were not recorded at this hour"),
            read(4, slot).map_or_else(|| Value::NotRecorded(reason("The payment collected by the purchase was not recorded at this hour")), |raw| market::fixed(raw, FIXED5)),
            market::count(read(5, slot), "The purchase's completed deliveries were not recorded at this hour"),
        ]
    }
}

impl Rows for Contracts {
    type Id = (u128, u64);
    const TABLE: TableId = TableId::MarketContractTerms;
    const WHAT: &'static str = "Market requests and contracts";
    const EXTRA: Option<TableId> = Some(TableId::PurchaseContracts);

    fn columns() -> Vec<Column> {
        market::columns(&CONTRACTS, &["price", "collected"], &["convoys", "convoys-needed", "deliveries"])
    }

    fn extra_key(owner: u128) -> Option<u128> {
        Some(u128::from(handle_of(owner)))
    }

    fn build(&self, cx: &mut Cx<'_, '_>, slot: u32, key: u128, out: &mut Built<Self::Id>, variants: &mut Vec<u64>) -> Result<(), String> {
        if kind_of(key) != CONTRACT {
            return Ok(());
        }
        let seller = seller_of(key);
        let buyer = cx.main.number(self.buyer, slot).and_then(|buyer| u32::try_from(buyer).ok()).ok_or_else(|| format!("the buyer of contract {key} is not recorded"))?;
        let pool = match cx.main.opaque::<SharedMarketPool>(self.equipment, slot) {
            Some(Ok(pool)) => pool,
            Some(Err(error)) => return Err(format!("the equipment of contract {key} does not decode: {error}")),
            None => return Err(format!("the equipment of contract {key} is not recorded")),
        };
        let prices = cx.main.opaque::<SharedMarketPool>(self.prices, slot);
        let progress = self.progress(cx, key, seller, buyer);
        let (seller, buyer) = (cx.party(seller), cx.party(buyer));
        for term in market::terms(cx, key, &pool, variants) {
            let price = term.figure(|variant, _| match &prices {
                Some(Ok(prices)) => prices.items.iter().find(|item| item.variant == variant).map_or_else(|| Value::NotRecorded(reason(NO_PRICE)), |item| market::fixed(item.amount_raw, FIXED5)),
                Some(Err(error)) => Value::NotRecorded(reason(&format!("The contract's agreed prices do not decode: {error}"))),
                None => Value::NotRecorded(reason(PRICES_NOT_RECORDED)),
            });
            let mut cells = Vec::with_capacity(CONTRACTS.columns.len());
            cells.extend(seller.clone().cells());
            cells.extend([buyer.name.clone(), buyer.art.clone(), term.name, term.art, Cell::Value(price)]);
            cells.extend(progress.clone().map(Cell::Value));
            out.push(((key, term.id), term.key, cells));
        }
        Ok(())
    }
}
