use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::fold::{self, Holders, Hour, In, Input, Seam, Seed};
use dataset::handover::{self, Kept, Scalars, StateKey, id_of, put_id};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, Child, IndexAdd, LogOut};
use dataset::rows::{label, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, Stream, StreamDataset};
use replay_data::rows::{SharedMarketPool, TableId};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, TextValue, Value};

use crate::market::{self, BASE, FIXED5};

pub static LEDGER: Descriptor = Descriptor {
    name: "economy.market-ledger",
    version: 10,
    title: "Market ledger",
    shape: Shape::Log,
    key: "One occurrence for every market contract or request the recording saw, from its first event or the first hour it read the contract's terms, whichever came first, and amended across a load too by the game's contract or request id, which the save keeps; its child rows are the contract's dated events, and a Terms row for each design its terms list, born with the terms",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the request was posted or the contract accepted; when neither was seen, the hour its terms were first read or of its first recorded event, whichever came first. On a child row, the hour the event happened").label("Date"),
        ColumnSpec::new("equipment", CellKind::Text, "The first design the contract's terms list, else the first design delivered, from the recording's own design definitions and localisation, followed by +N when the terms and deliveries name N other designs; on a child row the event's design or what the event was").label("Equipment"),
        ColumnSpec::new("equipment-art", CellKind::Art, "The design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools over the creator's recorded ruling party, culture, faction and capital continent; a named placeholder when no picture matches or a fact is not recorded").label("Equipment Icon"),
        ColumnSpec::new("seller", CellKind::Value, "The seller's holder slot when the contract began; not recorded with the reason when the recording names no country").label("Seller"),
        ColumnSpec::new("buyer", CellKind::Value, "The buyer's holder slot, from its terms or the first event naming one; not applicable while a request has no buyer").label("Buyer"),
        ColumnSpec::new("delivered", CellKind::Value, "Units delivered by the hour: each design's latest certified cumulative total plus the deliveries witnessed after it; a lower bound with the reason while a delivery was refused or events were not recorded; on a child row the delivery's own amount").label("Delivered").decimals(5),
        ColumnSpec::new("contracted", CellKind::Value, "Units the terms contract, read at the contract's first event or the first hour its terms were read, else copied from its terms when it ended; not recorded when the terms were not").label("Contracted").decimals(5),
        ColumnSpec::new("paid", CellKind::Value, "Civilian industry paid by the hour, summed from witnessed payments; a lower bound with the reason when a payment's amount or events were not recorded; on a child row the payment's own amount").label("Paid").unit("CIC").decimals(5),
        ColumnSpec::new("status", CellKind::Text, "Request posted, contract started, contract ended or request ended, by the latest event; not recorded with the reason while events were not recorded since the last one").label("Status"),
        ColumnSpec::new("events", CellKind::Value, "The contract's events recorded by the hour, each a child row").label("Events"),
        ColumnSpec::new("country", CellKind::Value, "Every country party to the contract, by holder slot, from the hour each is known: the column a view filters on").indexed(),
        ColumnSpec::new("contract-id", CellKind::Value, "The id the game gives the contract or request, which its save keeps; empty when no event named one").label("Contract ID"),
        ColumnSpec::new("price", CellKind::Value, "On a Terms child row, the price the terms agree for that design in civilian industry (recorded in hundred-thousandths); not recorded when the terms hold none for it; empty on every other row").label("Price").unit("CIC").decimals(5),
        ColumnSpec::new("design", CellKind::Value, "On a Terms or delivery child row, the recorded id of the design it names; empty on every other row").label("Design"),
        ColumnSpec::new("design-delivered", CellKind::Value, "On a delivery child row, the units of its design delivered by then, counted as the contract's Delivered counts them: the design's latest certified cumulative total plus the deliveries witnessed after it, a lower bound with the reason while one was refused or events were not recorded; empty on every other row").label("Design Delivered").decimals(5),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose market events are not complete, or that no session recorded, is dark: the log places it as a gap, and inside a session every open contract's status becomes not recorded until its next event, and its delivered and paid figures become lower bounds naming the hours; events that do not record their own hour, or whether a removal ended a request or a contract, are left out; a contract or request open when a session joins the one before it goes on in its own occurrence when the joining session's first complete read of the contract terms holds the same id, its delivered and paid figures becoming lower bounds when the load's own hour was not read, and its status becomes not recorded, naming the load, when that read does not hold it; a contract open across hours no session recorded keeps the figures and status it last had, beside the placed gap, and the next session begins it again from its terms at its first hour as started before it was read; a request or contract that began and ended between two reads takes its terms from the copy the recorder made as it ended, and holds none in a recording made before that copy was made",
};

pub const DATE: usize = 0;
pub const EQUIPMENT: usize = 1;
pub const ART: usize = 2;
pub const SELLER: usize = 3;
pub const BUYER: usize = 4;
pub const DELIVERED: usize = 5;
pub(crate) const CONTRACTED: usize = 6;
pub(crate) const PAID: usize = 7;
pub const STATUS: usize = 8;
pub const EVENTS: usize = 9;
pub const COUNTRY: usize = 10;
pub const PRICE: usize = 12;
pub const DESIGN: usize = 13;
pub(crate) const DESIGN_DELIVERED: usize = 14;

const EVENT_FIELDS: [&str; 12] = ["occurrence", "hour", "agreement", "country", "receiver", "kind", "mode", "ordinal", "variant", "amount_raw", "total_raw", "flags"];
const TERMS_FIELDS: [&str; 3] = ["buyer", "equipment", "prices"];
const OWN: usize = BASE.len();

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
    Input { table: TableId::MarketEvents, columns: &EVENT_FIELDS, keyed: false },
    Input { table: TableId::MarketContractTerms, columns: &TERMS_FIELDS, keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &LEDGER, inputs: &INPUTS, kind: Kind::Log, seed: Seed::BranchStart, open, stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["equipment"])) };

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(Ledger::new(facts))
}

pub(crate) const REQUEST_POSTED: &str = "Request Posted";
pub(crate) const CONTRACT_STARTED: &str = "Contract Started";
pub(crate) const CONTRACT_ENDED: &str = "Contract Ended";
pub(crate) const REQUEST_ENDED: &str = "Request Ended";
pub const DELIVERY: &str = "Delivered";
pub(crate) const PAYMENT: &str = "Payment";
pub const UNAVAILABLE: &str = "Unavailable";
pub const TERMS: &str = "Terms";
pub(crate) const NO_PRICE: &str = "The recording holds no agreed price for this design in the contract's terms";
pub(crate) const COPIED_TERMS: &str = "The terms copied as the request ended hold no agreed price";
pub const START_UNSEEN: &str = "The contract began before its first recorded event";
pub(crate) const NO_CONTRACT: &str = "The contract of this event was not recorded";
pub const NO_DESIGN: &str = "A delivery's design was not recorded";
pub(crate) const NO_AMOUNT: &str = "A delivery's amount was not recorded";
pub(crate) const NO_PAYMENT_AMOUNT: &str = "A payment's amount was not recorded";
pub(crate) const NO_EQUIPMENT: &str = "The equipment in this contract was not recorded";
pub(crate) const NO_TERMS: &str = "The contract's terms were not recorded at its start";
pub(crate) const NO_DELIVERIES: &str = "No deliveries yet";
pub(crate) const NO_PAYMENTS: &str = "No payments yet";
pub(crate) const NO_BUYER: &str = "The request names no buyer yet";
pub(crate) const NOT_A_CONTRACT: &str = "Not applicable to a contract event";
const CERTIFIED_TOTAL: i64 = 0x80;
const TERMS_ITEM: u8 = 35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Requested,
    Active,
    Ended,
    RequestEnded,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Delivered {
    certified: Option<i64>,
    witnessed: i64,
    refused: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Contract {
    born: i32,
    date: i32,
    request: bool,
    agreement: Option<u64>,
    seller: Cell,
    buyer: Cell,
    buyer_known: bool,
    named: Option<(Cell, Cell, NameKey)>,
    contracted: Option<Vec<(u64, i64)>>,
    designs: BTreeMap<u64, (usize, Delivered)>,
    refused: Option<Arc<str>>,
    paid: i64,
    paid_unknown: bool,
    status: Status,
    unread: Option<String>,
    uncovered: Option<String>,
    events: u64,
    children: Vec<Child>,
    touched: bool,
    born_pending: bool,
    countries: Vec<u64>,
    pending_countries: Vec<u64>,
}

fn int(n: i64) -> Cell {
    Cell::Int(n)
}

fn known(raw: i64) -> Value {
    market::fixed(raw, FIXED5)
}

fn absent(text: &str) -> Cell {
    Cell::Value(Value::NotApplicable(reason(text)))
}

fn words(text: &str) -> Cell {
    Cell::Text(market::text(text))
}

fn lower(raw: i64, why: &str) -> Value {
    match Fixed::from_i64(raw, FIXED5) {
        Ok(value) if raw != 0 => Value::partial(value, reason(why), Bound::AtLeast),
        _ => Value::NotRecorded(reason(why)),
    }
}

impl Contract {
    fn status_cell(&self) -> Cell {
        if let Some(why) = &self.unread {
            return Cell::Text(TextValue::NotRecorded(reason(why)));
        }
        words(match self.status {
            Status::Requested => REQUEST_POSTED,
            Status::Active => CONTRACT_STARTED,
            Status::Ended => CONTRACT_ENDED,
            Status::RequestEnded => REQUEST_ENDED,
        })
    }

    fn delivered(&self) -> Value {
        let mut sum = 0i64;
        let mut why = self.refused.as_deref().map(str::to_owned);
        for (_, held) in self.designs.values() {
            sum = sum.saturating_add(held.certified.unwrap_or(0).saturating_add(held.witnessed));
            why = why.or_else(|| held.refused.as_deref().map(str::to_owned));
        }
        if !self.request && self.status != Status::Ended && self.designs.is_empty() && self.refused.is_none() && self.uncovered.is_none() && self.unread.is_none() && self.contracted.is_none() && self.events <= 1 {
            return Value::NotApplicable(label(NO_DELIVERIES));
        }
        match why.or_else(|| self.uncovered.clone()).or_else(|| self.unread.clone()) {
            Some(why) => lower(sum, &why),
            None if sum == 0 => Value::NotApplicable(label(NO_DELIVERIES)),
            None => known(sum),
        }
    }

    fn paid(&self) -> Value {
        let why = if self.paid_unknown { Some(NO_PAYMENT_AMOUNT.to_owned()) } else { self.uncovered.clone().or_else(|| self.unread.clone()) };
        match why {
            Some(why) => lower(self.paid, &why),
            None if self.paid == 0 => Value::NotApplicable(label(NO_PAYMENTS)),
            None => known(self.paid),
        }
    }

    fn cells(&self) -> Vec<Cell> {
        let (name, art) = equipment_cells(self.named.as_ref().map(|(name, art, _)| (name, art)));
        let name = with_others(name, self.named.as_ref().map_or(0, |(_, _, key)| others(key)));
        let contracted = match &self.contracted {
            Some(items) => Cell::Value(known(items.iter().fold(0i64, |sum, &(_, amount)| sum.saturating_add(amount)))),
            None => Cell::Value(Value::NotRecorded(reason(NO_TERMS))),
        };
        vec![
            int(i64::from(self.date)),
            name,
            art,
            self.seller.clone(),
            self.buyer.clone(),
            Cell::Value(self.delivered()),
            contracted,
            Cell::Value(self.paid()),
            self.status_cell(),
            Cell::Value(Value::known(Fixed::from(i64::try_from(self.events).unwrap_or(i64::MAX)))),
            Cell::Empty,
            self.agreement.and_then(|id| i64::try_from(id).ok()).map_or(Cell::Empty, |id| Cell::Value(Value::known(Fixed::from(id)))),
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
        ]
    }
}

const NO_EQUIPMENT_KEY: u8 = 0;

fn equipment_cells(named: Option<(&Cell, &Cell)>) -> (Cell, Cell) {
    named.map_or_else(|| (Cell::Text(TextValue::NotRecorded(reason(NO_EQUIPMENT))), Cell::Empty), |(name, art)| (name.clone(), art.clone()))
}

const SEVERAL_DESIGNS: u8 = 2;

fn designs_of(key: &NameKey) -> &[NameKey] {
    match key {
        NameKey::List(parts) => match parts.as_slice() {
            [NameKey::Code(SEVERAL_DESIGNS), NameKey::List(keys)] => keys,
            _ => std::slice::from_ref(key),
        },
        single => std::slice::from_ref(single),
    }
}

fn others(key: &NameKey) -> usize {
    designs_of(key).len().saturating_sub(1)
}

fn with_others(name: Cell, others: usize) -> Cell {
    if others == 0 {
        return name;
    }
    let more = |text: &widget_data::Text| widget_data::Text::new(format!("{}, {}", text.as_str(), widget_data::tooltip::more(others)));
    match name {
        Cell::Text(TextValue::Known(text)) => Cell::Text(more(&text).map_or(TextValue::Known(text), TextValue::Known)),
        Cell::Text(TextValue::Partial { text, reason, bound }) => match more(&text) {
            Ok(joined) => Cell::Text(TextValue::Partial { text: joined, reason, bound }),
            Err(_) => Cell::Text(TextValue::Partial { text, reason, bound }),
        },
        other => other,
    }
}

fn unread(named: Option<&(Cell, Cell, NameKey)>) -> bool {
    matches!(named, Some((Cell::Text(TextValue::NotRecorded(why)), _, _)) if why.as_str() != dataset::designs::NOT_NAMED)
}

fn with_design(named: &mut Option<(Cell, Cell, NameKey)>, design: Option<(Cell, Cell, NameKey)>) {
    let Some(design) = design else { return };
    match named {
        None => *named = Some(design),
        Some((_, _, key)) => {
            let mut keys = designs_of(key).to_vec();
            keys.push(design.2);
            *key = NameKey::List(vec![NameKey::Code(SEVERAL_DESIGNS), NameKey::List(keys)]);
        }
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let (name, art) = match key? {
        NameKey::Code(NO_EQUIPMENT_KEY) => equipment_cells(None),
        key => {
            let first = designs_of(key).first()?;
            let design = designs::design_of_key(&facts.names, &facts.definitions, first)?;
            let (name, art) = equipment_cells(Some((&design.name_cell(), &design.art_cell())));
            (with_others(name, others(key)), art)
        }
    };
    Some(Named::Cells(vec![name, art]))
}

pub const CHILD_NAMED: &[&str] = &["equipment", "equipment-art"];

pub fn child_columns(_: &NameKey) -> Option<&'static [&'static str]> {
    Some(CHILD_NAMED)
}

pub fn child_named(facts: &Facts, key: &NameKey) -> Option<Vec<Cell>> {
    let design = designs::design_of_key(&facts.names, &facts.definitions, key)?;
    Some(vec![design.name_cell(), design.art_cell()])
}

fn child(hour: i32, what: Cell, art: Cell, delivered: Cell, paid: Cell, status: &str) -> Child {
    let blank = || absent(NOT_A_CONTRACT);
    Child { hour, cells: vec![int(i64::from(hour)), what, art, blank(), blank(), delivered, blank(), paid, words(status), blank(), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty], named: None }
}

fn variant_cell(variant: u64) -> Cell {
    i64::try_from(variant).map_or(Cell::Empty, |id| Cell::Value(Value::known(Fixed::from(id))))
}

fn terms_child(hour: i32, variant: u64, (name, art, key): (Cell, Cell, NameKey), amount: i64, price: Value) -> Child {
    let mut terms = child(hour, name, art, absent(NOT_A_CONTRACT), absent(NOT_A_CONTRACT), TERMS);
    terms.cells[CONTRACTED] = Cell::Value(known(amount));
    terms.cells[DESIGN] = variant_cell(variant);
    terms.cells[PRICE] = Cell::Value(price);
    Child { named: Some(key), ..terms }
}

type Prices = Result<Vec<(u64, i64)>, &'static str>;

fn price_of(prices: &Prices, variant: u64) -> Value {
    match prices {
        Ok(prices) => prices.iter().find(|&&(held, _)| held == variant).map_or_else(|| Value::NotRecorded(reason(NO_PRICE)), |&(_, raw)| known(raw)),
        Err(why) => Value::NotRecorded(reason(why)),
    }
}

struct Fields {
    event: [usize; 12],
    equipment: usize,
    buyer: usize,
    prices: usize,
}

const HOUR: usize = 1;
const AGREEMENT: usize = 2;
const SELLER_ID: usize = 3;
const RECEIVER: usize = 4;
const KIND: usize = 5;
const MODE: usize = 6;
const ORDINAL: usize = 7;
const VARIANT: usize = 8;
const AMOUNT: usize = 9;
const TOTAL: usize = 10;
const FLAGS: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Opened(Option<i64>, u64, bool);

impl StateKey for Opened {
    fn put(self, w: &mut Writer) {
        let Opened(seller, agreement, request) = self;
        w.opt(&seller, |w, &seller| w.i64(seller));
        w.u64(agreement);
        w.bool(request);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let seller = r.opt(Reader::i64)?;
        Ok(Opened(seller, r.u64()?, r.bool()?))
    }
}

pub struct Ledger {
    out: LogOut,
    fields: Fields,
    designs: Designs,
    seen: u64,
    contracts: Kept<u64, Contract>,
    open: Kept<Opened, u64>,
    ended: HashMap<(Option<i64>, u64), u64>,
    next: u64,
    dark: Option<(i32, Arc<str>)>,
    joined: Option<Seam>,
    told: Scalars,
    keyed: Keyed,
    itemised: HashSet<u64>,
    unnamed: BTreeSet<u64>,
    known: Kept<u128, ()>,
}

const SCALARS: u8 = handover::OWN;
const CONTRACTS: u8 = handover::OWN + 1;
const OPEN: u8 = handover::OWN + 2;
const KNOWN: u8 = handover::OWN + 3;

fn small(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_cells(w: &mut Writer, cells: &[Cell]) {
    w.list(cells, |w, cell| cell.encode(w));
}

fn status_tag(status: Status) -> u8 {
    match status {
        Status::Requested => 0,
        Status::Active => 1,
        Status::Ended => 2,
        Status::RequestEnded => 3,
    }
}

fn status_of(r: &mut Reader<'_>) -> Result<Status, CodecError> {
    Ok(match r.u8()? {
        0 => Status::Requested,
        1 => Status::Active,
        2 => Status::Ended,
        3 => Status::RequestEnded,
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_contract(c: &Contract, w: &mut Writer) {
    w.i64(i64::from(c.born));
    w.i64(i64::from(c.date));
    w.bool(c.request);
    w.opt(&c.agreement, |w, &id| w.u64(id));
    c.seller.encode(w);
    c.buyer.encode(w);
    w.bool(c.buyer_known);
    w.opt(&c.named, |w, (name, art, key)| {
        name.encode(w);
        art.encode(w);
        key.put(w);
    });
    w.opt(&c.contracted, |w, items| {
        w.list(items, |w, &(variant, amount)| {
            w.u64(variant);
            w.i64(amount);
        });
    });
    let designs: Vec<(u64, usize, &Delivered)> = c.designs.iter().map(|(&variant, (order, held))| (variant, *order, held)).collect();
    w.list(&designs, |w, &(variant, order, held)| {
        w.u64(variant);
        w.usize(order);
        w.opt(&held.certified, |w, &total| w.i64(total));
        w.i64(held.witnessed);
        w.opt(&held.refused, |w, why| w.str(why));
    });
    w.opt(&c.refused, |w, why| w.str(why));
    w.i64(c.paid);
    w.bool(c.paid_unknown);
    w.u8(status_tag(c.status));
    w.opt(&c.unread, |w, why| w.str(why));
    w.opt(&c.uncovered, |w, why| w.str(why));
    w.u64(c.events);
    w.list(&c.children, |w, child| {
        w.i64(i64::from(child.hour));
        put_cells(w, &child.cells);
        w.opt(&child.named, |w, key| key.put(w));
    });
    w.bool(c.touched);
    w.bool(c.born_pending);
    w.list(&c.countries, |w, &slot| w.u64(slot));
    w.list(&c.pending_countries, |w, &slot| w.u64(slot));
}

fn contract_of(r: &mut Reader<'_>) -> Result<Contract, CodecError> {
    let born = small(r)?;
    let date = small(r)?;
    let request = r.bool()?;
    let agreement = r.opt(Reader::u64)?;
    let seller = Cell::decode(r)?;
    let buyer = Cell::decode(r)?;
    let buyer_known = r.bool()?;
    let named = r.opt(|r| Ok((Cell::decode(r)?, Cell::decode(r)?, NameKey::take(r)?)))?;
    let contracted = r.opt(|r| r.list(|r| Ok((r.u64()?, r.i64()?))))?;
    let designs: BTreeMap<u64, (usize, Delivered)> = r
        .list(|r| {
            let variant = r.u64()?;
            let order = r.usize()?;
            let certified = r.opt(Reader::i64)?;
            let witnessed = r.i64()?;
            let refused = r.opt(Reader::str)?;
            Ok((variant, (order, Delivered { certified, witnessed, refused })))
        })?
        .into_iter()
        .collect();
    let refused = r.opt(Reader::str)?;
    let paid = r.i64()?;
    let paid_unknown = r.bool()?;
    let status = status_of(r)?;
    let unread = r.opt(|r| Ok(r.str()?.to_string()))?;
    let uncovered = r.opt(|r| Ok(r.str()?.to_string()))?;
    let events = r.u64()?;
    let children = r.list(|r| Ok(Child { hour: small(r)?, cells: r.list(Cell::decode)?, named: r.opt(NameKey::take)? }))?;
    let touched = r.bool()?;
    let born_pending = r.bool()?;
    let countries = r.list(Reader::u64)?;
    let pending_countries = r.list(Reader::u64)?;
    Ok(Contract {
        born,
        date,
        request,
        agreement,
        seller,
        buyer,
        buyer_known,
        named,
        contracted,
        designs,
        refused,
        paid,
        paid_unknown,
        status,
        unread,
        uncovered,
        events,
        children,
        touched,
        born_pending,
        countries,
        pending_countries,
    })
}

struct Event {
    hour: i32,
    agreement: Option<u64>,
    seller: Option<i64>,
    buyer: Option<i64>,
    kind: u8,
    variant: Option<u64>,
    amount: Option<i64>,
    total: Option<i64>,
    flags: Option<i64>,
    ordinal: Option<i64>,
}

fn refusal(ordinal: Option<i64>) -> &'static str {
    match ordinal.and_then(|ordinal| u32::try_from(ordinal).ok()) {
        Some(ordinal) => replay_data::rows::MarketEventRow { kind: 34, ordinal, ..Default::default() }.delivery_unavailable_reason().unwrap_or("Delivery amount unavailable: unsupported refusal reason"),
        None => "Delivery amount unavailable: refusal reason not recorded",
    }
}

impl Ledger {
    pub fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&LEDGER),
            fields: Fields {
                event: EVENT_FIELDS.map(|name| fold::column(TableId::MarketEvents, name)),
                equipment: fold::column(TableId::MarketContractTerms, "equipment"),
                buyer: fold::column(TableId::MarketContractTerms, "buyer"),
                prices: fold::column(TableId::MarketContractTerms, "prices"),
            },
            designs: Designs::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), fold::HOLDER_TABLES.len()),
            seen: u64::MAX,
            contracts: Kept::new(),
            open: Kept::new(),
            ended: HashMap::new(),
            next: 0,
            dark: None,
            joined: None,
            told: Scalars::default(),
            keyed: Keyed::default(),
            itemised: HashSet::new(),
            unnamed: BTreeSet::new(),
            known: Kept::new(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u64(self.next);
            w.opt(&self.dark, |w, (hour, why)| {
                w.i64(i64::from(*hour));
                w.str(why);
            });
            w.opt(&self.joined, |w, seam| {
                w.i64(i64::from(seam.last));
                w.i64(i64::from(seam.first));
                w.i64(i64::from(seam.handed));
            });
            let unnamed: Vec<u64> = self.unnamed.iter().copied().collect();
            w.list(&unnamed, |w, &id| w.u64(id));
        })
    }

    fn reset(&mut self) {
        for (&id, contract) in self.contracts.iter() {
            self.out.close(contract.born, id);
        }
        self.contracts.clear();
        self.open.clear();
        self.known.clear();
        self.ended.clear();
        self.unnamed.clear();
        self.next = 0;
        self.dark = None;
        self.joined = None;
        self.forget_world();
    }

    fn forget_world(&mut self) {
        self.known.clear();
        self.designs.forget();
        self.seen = u64::MAX;
    }

    fn take_up(&mut self, seam: Seam, terms: &In<'_>) {
        let held: HashSet<u128> = terms.rows().into_iter().map(|(_, key)| key).collect();
        let ended = seam.unseen("Ended");
        let missed = seam.same_hour().then(|| seam.unseen("Deliveries and payments may be missed"));
        let open: Vec<(Opened, u64)> = self.open.iter().map(|(&opened, &id)| (opened, id)).collect();
        for (opened, id) in open {
            let Opened(seller, agreement, request) = opened;
            let Some(contract) = self.contracts.get_mut(&id).filter(|contract| contract.born < seam.first || seam.load_hour_taken_up()) else { continue };
            let key = seller.and_then(|seller| u32::try_from(seller).ok()).map(|seller| (u128::from(seller) << 72) | (u128::from(agreement) << 8) | u128::from(u8::from(!request)));
            if key.is_some_and(|key| held.contains(&key)) {
                if let Some(missed) = &missed {
                    contract.uncovered.get_or_insert_with(|| missed.clone());
                    contract.touched = true;
                }
                continue;
            }
            if key.is_some() && contract.unread.is_none() {
                contract.unread = Some(ended.clone());
                contract.touched = true;
            }
            self.open.remove(&opened);
        }
    }

    fn darken(&mut self, hour: i32, dark: Dark) {
        let why = Arc::clone(dark.reason());
        self.out.dark(dark);
        if self.dark.is_some() {
            return;
        }
        self.dark = Some((hour, why));
        let unread = format!("Market events were not recorded from {hour}");
        let ids: Vec<u64> = self.contracts.keys().copied().collect();
        for id in ids {
            if let Some(contract) = self.contracts.get_mut(&id) {
                contract.unread = Some(unread.clone());
                contract.touched = true;
            }
        }
    }

    fn light(&mut self, hour: i32) {
        self.out.lit();
        let Some((first, why)) = self.dark.take() else { return };
        let span = format!("Market events were not recorded from {first} to {}: {why}", hour - 1);
        let ids: Vec<u64> = self.contracts.keys().copied().collect();
        for id in ids {
            if let Some(contract) = self.contracts.get_mut(&id) {
                contract.unread = Some(span.clone());
                contract.uncovered.get_or_insert_with(|| span.clone());
                contract.touched = true;
            }
        }
    }

    fn party(&self, at: &Hour<'_>, raw: Option<i64>, none: &str) -> (Cell, Option<u64>) {
        let Some(raw) = raw.and_then(|raw| u32::try_from(raw).ok()) else { return (Cell::Text(TextValue::NotRecorded(reason("The recording names no country for this party"))), None) };
        if raw == 0 {
            return (absent(none), None);
        }
        match self.designs.slot(at, raw) {
            Ok(slot) => (int(i64::from(slot)), Some(u64::from(slot))),
            Err(why) => (Cell::Text(TextValue::NotRecorded(reason(&why))), None),
        }
    }

    fn rename(&mut self, at: &Hour<'_>, holders: &Holders) {
        for id in std::mem::take(&mut self.unnamed) {
            let Some(variants) = self.contracts.get(&id).and_then(|contract| contract.contracted.clone()) else { continue };
            let mut named = None;
            let mut seen: Vec<u64> = Vec::new();
            for (variant, _) in variants {
                if !seen.contains(&variant) {
                    seen.push(variant);
                    let design = self.design(at, holders, variant);
                    with_design(&mut named, Some(design));
                }
            }
            if unread(named.as_ref()) {
                self.unnamed.insert(id);
            } else if let Some(contract) = self.contracts.get_mut(&id) {
                contract.named = named;
                contract.touched = true;
            }
        }
    }

    fn design(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> (Cell, Cell, NameKey) {
        let (design, key) = self.designs.design_keyed(at, holders, variant);
        (design.name_cell(), design.art_cell(), key)
    }

    fn terms(&self, terms: &In<'_>, seller: Option<i64>, agreement: u64, request: bool) -> Option<(Vec<(u64, i64)>, Prices)> {
        let seller = u32::try_from(seller?).ok()?;
        if !terms.complete() {
            return None;
        }
        let key = (u128::from(seller) << 72) | (u128::from(agreement) << 8) | u128::from(u8::from(!request));
        let slot = terms.find(key)?;
        let pool = terms.opaque::<SharedMarketPool>(self.fields.equipment, slot)?.ok()?;
        let prices = match terms.opaque::<SharedMarketPool>(self.fields.prices, slot) {
            Some(Ok(prices)) => Ok(prices.items.iter().map(|item| (item.variant, item.amount_raw)).collect()),
            Some(Err(_)) | None => Err(NO_PRICE),
        };
        Some((pool.items.iter().filter(|item| item.variant != 0).map(|item| (item.variant, item.amount_raw)).collect(), prices))
    }

    fn begin(&mut self, at: &Hour<'_>, holders: &Holders, terms: &In<'_>, event: &Event, request: bool) -> u64 {
        let (seller, seller_slot) = self.party(at, event.seller, "The recording names no seller");
        let (buyer, buyer_slot) = self.party(at, event.buyer, NO_BUYER);
        let read = event.agreement.and_then(|agreement| self.terms(terms, event.seller, agreement, request));
        let mut named = None;
        let mut seen: Vec<u64> = Vec::new();
        let mut children = Vec::new();
        let (contracted, prices) = read.map_or((None, Err(NO_PRICE)), |(items, prices)| (Some(items), prices));
        for &(variant, amount) in contracted.iter().flatten() {
            let design = self.design(at, holders, variant);
            children.push(terms_child(at.hour, variant, design.clone(), amount, price_of(&prices, variant)));
            if !seen.contains(&variant) {
                seen.push(variant);
                with_design(&mut named, Some(design));
            }
        }
        let id = self.next;
        self.next += 1;
        if unread(named.as_ref()) {
            self.unnamed.insert(id);
        }
        let pending_countries = [seller_slot, buyer_slot].into_iter().flatten().collect();
        let contract = Contract {
            born: at.hour,
            date: event.hour,
            request,
            agreement: event.agreement,
            seller,
            buyer,
            buyer_known: buyer_slot.is_some(),
            named,
            contracted,
            designs: BTreeMap::new(),
            refused: None,
            paid: 0,
            paid_unknown: false,
            status: if request { Status::Requested } else { Status::Active },
            unread: None,
            uncovered: (!request && event.kind != 11).then(|| START_UNSEEN.to_owned()),
            events: 0,
            children,
            touched: true,
            born_pending: true,
            countries: Vec::new(),
            pending_countries,
        };
        self.contracts.insert(id, contract);
        if let Some(agreement) = event.agreement {
            self.open.insert(Opened(event.seller, agreement, request), id);
        }
        id
    }

    fn read_terms(&mut self, at: &Hour<'_>, holders: &Holders, terms: &In<'_>) {
        if !terms.complete() {
            return;
        }
        let rows = terms.rows();
        let present: HashSet<u128> = rows.iter().map(|&(_, key)| key).collect();
        let gone: Vec<u128> = self.known.keys().filter(|key| !present.contains(key)).copied().collect();
        for key in gone {
            self.known.remove(&key);
        }
        for (slot, key) in rows {
            if self.known.contains_key(&key) {
                continue;
            }
            self.known.insert(key, ());
            let (seller, agreement, request) = (i64::from((key >> 72) as u32), (key >> 8) as u64, key as u8 == 0);
            if self.still_open(Opened(Some(seller), agreement, request)).is_some() {
                continue;
            }
            let buyer = terms.number(self.fields.buyer, slot);
            let read = Event { hour: at.hour, agreement: Some(agreement), seller: Some(seller), buyer, kind: if request { 10 } else { 0 }, variant: None, amount: None, total: None, flags: None, ordinal: None };
            self.begin(at, holders, terms, &read, request);
        }
    }

    fn still_open(&self, key: Opened) -> Option<u64> {
        self.open.get(&key).copied().filter(|id| self.contracts.contains_key(id))
    }

    fn read(&self, events: &In<'_>, slot: u32) -> Option<Event> {
        let n = |field: usize| events.number(self.fields.event[field], slot);
        let kind = u8::try_from(n(KIND)?).ok()?;
        if !matches!(kind, 10 | 11 | 12 | 20 | 21 | 34 | TERMS_ITEM) || (kind == 34 && n(MODE) != Some(20)) {
            return None;
        }
        Some(Event {
            hour: i32::try_from(n(HOUR)?).ok()?,
            agreement: n(AGREEMENT).and_then(|a| u64::try_from(a).ok()),
            seller: n(SELLER_ID),
            buyer: n(RECEIVER),
            kind,
            variant: n(VARIANT).and_then(|v| u64::try_from(v).ok()).filter(|&v| v != 0),
            amount: n(AMOUNT),
            total: n(TOTAL),
            flags: n(FLAGS),
            ordinal: n(ORDINAL),
        })
    }

    fn event(&mut self, at: &Hour<'_>, holders: &Holders, terms: &In<'_>, event: &Event) {
        let Some(agreement) = event.agreement else {
            let id = self.begin(at, holders, terms, event, false);
            if let Some(contract) = self.contracts.get_mut(&id) {
                contract.refused = Some(Arc::from(NO_CONTRACT));
                contract.uncovered = Some(NO_CONTRACT.to_owned());
                contract.status = Status::Ended;
            }
            self.delivery(at, holders, id, event);
            return;
        };
        if event.kind == TERMS_ITEM {
            let request = match event.flags {
                Some(0) => true,
                Some(1) => false,
                _ => return,
            };
            if let Some(id) = self.still_open(Opened(event.seller, agreement, request)) {
                self.terms_item(at, holders, id, event);
            }
            return;
        }
        let id = match event.kind {
            10 | 11 => self.begin(at, holders, terms, event, event.kind == 10),
            12 => {
                let request = match event.flags {
                    Some(0) => true,
                    Some(1) => false,
                    _ => return,
                };
                let id = self.still_open(Opened(event.seller, agreement, request)).unwrap_or_else(|| self.begin(at, holders, terms, event, request));
                self.open.remove(&Opened(event.seller, agreement, request));
                if !request {
                    self.ended.insert((event.seller, agreement), id);
                }
                id
            }
            _ => match self.still_open(Opened(event.seller, agreement, false)).or_else(|| self.ended.get(&(event.seller, agreement)).copied()) {
                Some(id) => id,
                None => self.begin(at, holders, terms, event, false),
            },
        };
        match event.kind {
            10..=12 => self.lifecycle(id, event),
            _ => self.delivery(at, holders, id, event),
        }
        let unknown = self.contracts.get(&id).is_some_and(|c| !c.buyer_known);
        if unknown && event.buyer.is_some_and(|raw| raw != 0) {
            let (cell, slot) = self.party(at, event.buyer, NO_BUYER);
            if let Some(contract) = self.contracts.get_mut(&id) {
                contract.buyer = cell;
                contract.buyer_known = slot.is_some();
                if let Some(slot) = slot {
                    contract.pending_countries.push(slot);
                }
                contract.touched = true;
            }
        }
    }

    fn terms_item(&mut self, at: &Hour<'_>, holders: &Holders, id: u64, event: &Event) {
        let (Some(variant), Some(ordinal)) = (event.variant, event.ordinal) else { return };
        let Some(contract) = self.contracts.get(&id) else { return };
        let starts = ordinal == 0 && contract.contracted.is_none();
        if !starts && !self.itemised.contains(&id) {
            return;
        }
        let first = !contract.contracted.iter().flatten().any(|&(held, _)| held == variant) && contract.designs.is_empty();
        let named = (variant != 0).then(|| self.design(at, holders, variant));
        let design = named.clone().filter(|_| first);
        let Some(contract) = self.contracts.get_mut(&id) else { return };
        if starts {
            self.itemised.insert(id);
        }
        let items = contract.contracted.get_or_insert_with(Vec::new);
        if let Some(named) = named {
            let amount = event.amount.unwrap_or(0);
            items.push((variant, amount));
            contract.children.push(terms_child(event.hour, variant, named, amount, Value::NotRecorded(reason(COPIED_TERMS))));
        }
        with_design(&mut contract.named, design);
        contract.touched = true;
    }

    fn lifecycle(&mut self, id: u64, event: &Event) {
        let Some(contract) = self.contracts.get_mut(&id) else { return };
        let (label, status) = match (event.kind, contract.request) {
            (10, _) => (REQUEST_POSTED, Status::Requested),
            (11, _) => (CONTRACT_STARTED, Status::Active),
            (_, true) => (REQUEST_ENDED, Status::RequestEnded),
            (_, false) => (CONTRACT_ENDED, Status::Ended),
        };
        contract.status = status;
        contract.unread = None;
        contract.events += 1;
        contract.touched = true;
        contract.children.push(child(event.hour, words(label), Cell::Empty, absent(NOT_A_CONTRACT), absent(NOT_A_CONTRACT), label));
    }

    fn delivery(&mut self, at: &Hour<'_>, holders: &Holders, id: u64, event: &Event) {
        let named = event.variant.map(|variant| self.design(at, holders, variant));
        let Some(contract) = self.contracts.get_mut(&id) else { return };
        contract.unread = None;
        contract.events += 1;
        contract.touched = true;
        if event.kind == 21 {
            match event.amount {
                Some(amount) => contract.paid = contract.paid.saturating_add(amount),
                None => contract.paid_unknown = true,
            }
            let paid = event.amount.map_or_else(|| Value::NotRecorded(reason(NO_PAYMENT_AMOUNT)), known);
            contract.children.push(child(event.hour, words(PAYMENT), Cell::Empty, absent(NOT_A_CONTRACT), Cell::Value(paid), PAYMENT));
            return;
        }
        let unavailable = (event.kind == 34).then(|| refusal(event.ordinal));
        let (name, art, design) = named.as_ref().map_or_else(|| (Cell::Text(TextValue::NotRecorded(reason(NO_DESIGN))), Cell::Empty, None), |(name, art, key)| (name.clone(), art.clone(), Some(key.clone())));
        let another = event.variant.is_some_and(|variant| !contract.designs.contains_key(&variant) && !contract.contracted.iter().flatten().any(|&(listed, _)| listed == variant));
        if contract.named.is_none() || another {
            with_design(&mut contract.named, named);
        }
        let mut design_delivered = Cell::Empty;
        match event.variant {
            None => contract.refused = Some(Arc::from(unavailable.unwrap_or(NO_DESIGN))),
            Some(variant) => {
                let order = contract.designs.len();
                let (_, held) = contract.designs.entry(variant).or_insert_with(|| (order, Delivered::default()));
                let certified = event.flags.is_some_and(|flags| flags & CERTIFIED_TOTAL != 0);
                match (unavailable, certified, event.total, event.amount) {
                    (None, true, Some(total), _) => {
                        held.certified = Some(total);
                        held.witnessed = 0;
                    }
                    (None, _, _, Some(amount)) => held.witnessed = held.witnessed.saturating_add(amount),
                    (why, ..) => held.refused = Some(Arc::from(why.unwrap_or(NO_AMOUNT))),
                }
                let total = held.certified.unwrap_or(0).saturating_add(held.witnessed);
                let why = held.refused.as_deref().or(contract.refused.as_deref()).map(str::to_owned).or_else(|| contract.uncovered.clone());
                design_delivered = Cell::Value(why.map_or_else(|| known(total), |why| lower(total, &why)));
            }
        }
        let (amount, status) = match unavailable {
            Some(why) => (Value::NotRecorded(reason(why)), UNAVAILABLE),
            None => (event.amount.map_or_else(|| Value::NotRecorded(reason(NO_AMOUNT)), known), DELIVERY),
        };
        let mut delivered = Child { named: design, ..child(event.hour, name, art, Cell::Value(amount), absent(NOT_A_CONTRACT), status) };
        delivered.cells[DESIGN] = event.variant.map_or(Cell::Empty, variant_cell);
        delivered.cells[DESIGN_DELIVERED] = design_delivered;
        contract.children.push(delivered);
    }

    fn settle(&mut self) {
        let mut touched: Vec<u64> = self.contracts.iter().filter(|(_, c)| c.touched).map(|(&id, _)| id).collect();
        touched.sort_unstable();
        for id in touched {
            let Some(contract) = self.contracts.get_mut(&id) else { continue };
            contract.touched = false;
            let cells = contract.cells();
            self.keyed.set(&RowKey::new(id.to_string()), contract.named.as_ref().map_or(NameKey::Code(NO_EQUIPMENT_KEY), |(_, _, key)| key.clone()));
            let children = std::mem::take(&mut contract.children);
            let added = std::mem::take(&mut contract.pending_countries);
            if contract.born_pending {
                contract.born_pending = false;
                contract.countries = added;
                contract.countries.sort_unstable();
                contract.countries.dedup();
                let index = contract.countries.iter().map(|&slot| (COUNTRY as u8, slot)).collect();
                self.out.born(Birth { id, index, cells, children });
            } else {
                let index: Vec<IndexAdd> = IndexAdd::of(COUNTRY as u8, &contract.countries, &added).into_iter().collect();
                if let Some(gain) = index.first() {
                    contract.countries.extend(&gain.added);
                    contract.countries.sort_unstable();
                    contract.countries.dedup();
                }
                self.out.amend(Amendment { born: contract.born, id, index, cells, children });
            }
        }
        let open: HashSet<u64> = self.open.iter().map(|(_, &id)| id).collect();
        let gone: Vec<(u64, i32)> = self.contracts.iter().filter(|(id, _)| !open.contains(*id)).map(|(&id, contract)| (id, contract.born)).collect();
        for (id, born) in gone {
            self.contracts.remove(&id);
            self.out.close(born, id);
        }
    }
}

impl Stream for Ledger {
    fn joined(&mut self, seam: Seam) {
        self.out.joined(seam);
        self.joined = Some(seam);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.itemised.clear();
        self.out.begin(at.hour);
        if at.fresh {
            self.forget_world();
        }
        self.ended.clear();
        let holders = at.holders();
        let version = holders.holding().version();
        let changed = version != self.seen || holders.renamed() || holders.whole() || !holders.changed().is_empty();
        self.seen = version;
        self.designs.changes(at, changed);
        let events = at.input(OWN);
        let terms = at.input(OWN + 1);
        let rereads = self.joined.is_some_and(|seam| seam.rereads(at.hour));
        if !events.complete() && !rereads {
            let why = events.refused("Market events are");
            self.darken(at.hour, Dark::Blind(Arc::from(why)));
            self.settle();
            return;
        }
        self.light(at.hour);
        let mut rows = if rereads { Vec::new() } else if events.whole { events.rows() } else { events.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (slot, _) in rows {
            if let Some(event) = self.read(&events, slot) {
                self.event(at, holders, &terms, &event);
            }
        }
        self.read_terms(at, holders, &terms);
        self.rename(at, holders);
        if terms.complete()
            && let Some(seam) = self.joined.take()
        {
            self.take_up(seam, &terms);
        }
        self.settle();
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.contracts.settle();
        self.open.settle();
        self.known.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out) && self.contracts.export(CONTRACTS, out, put_contract) && self.open.export(OPEN, out, put_id) && self.known.export(KNOWN, out, |_, _| {})
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, CONTRACTS, OPEN, KNOWN])?;
        let bytes = handover::scalars(records, SCALARS, "the market ledger's loose fields are not one record")?;
        let (next, dark, joined, unnamed) = handover::read("market ledger's fields", bytes, |r| {
            Ok((r.u64()?, r.opt(|r| Ok((small(r)?, r.str()?)))?, r.opt(|r| Ok(Seam { last: small(r)?, first: small(r)?, handed: small(r)? }))?, r.list(|r| r.u64())?))
        })?;
        self.unnamed = unnamed.into_iter().collect();
        self.next = next;
        self.dark = dark;
        self.joined = joined;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.contracts.import(CONTRACTS, records, contract_of)?;
        self.open.import(OPEN, records, id_of)?;
        self.known.import(KNOWN, records, |_| Ok(()))
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let contracts = self.contracts.changed(CONTRACTS, out, put_contract);
        let open = self.open.changed(OPEN, out, put_id);
        let known = self.known.changed(KNOWN, out, |_, _| {});
        scalars && log && contracts && open && known
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out)
    }
}
