use dataset::fold::{self, Dataset, Input, Seed, Stored};
use dataset::rows::{label, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};
use replay_data::rows::{MarketPool, SharedMarketPool, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, TextValue, Value};

use crate::market::{self, BASE, Built, Cx, FIXED5, Market, Rows};

pub static LEND_LEASE: Descriptor = Descriptor {
    name: "economy.lend-lease",
    version: 4,
    title: "Lend-lease agreements",
    shape: Shape::Table,
    key: "The agreement's recorded key (giver id and handle packed as one number) and what it sends: key:variant for a design, key:fuel for fuel, key:terms for an agreement that lists neither; one row for every design and fuel of every lend-lease agreement at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new("receiver", CellKind::Text, "The receiving country at the hour; its recorded id with the reason when it has no country").label("Receiver"),
        ColumnSpec::new("receiver-art", CellKind::Art, "The receiver's recorded flag chain at the hour").label("Receiver Flag"),
        ColumnSpec::new("equipment", CellKind::Text, "The design sent, from the recording's own design definitions and localisation, or Fuel").label("Equipment"),
        ColumnSpec::new("equipment-art", CellKind::Art, "The design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools over the creator's recorded ruling party, culture, faction and capital continent; a named placeholder when no picture matches or a fact is not recorded; empty for fuel").label("Equipment Icon"),
        ColumnSpec::new("monthly", CellKind::Value, "Units sent a month (recorded in hundred-thousandths); not applicable, naming the schedule, when the design is sent as a production share or once, and for fuel").label("Per Month").decimals(5),
        ColumnSpec::new("delivered", CellKind::Value, "Units delivered so far (recorded in hundred-thousandths; fuel in 32,768ths)").label("Delivered").decimals(15),
        ColumnSpec::new("lost", CellKind::Value, "Units lost on the way (recorded in hundred-thousandths; fuel in 32,768ths)").label("Lost On The Way").decimals(15),
        ColumnSpec::new("last", CellKind::Value, "The game hour of the agreement's last delivery; not recorded when deliveries were made but the date was not, not applicable before any delivery").label("Last"),
        ColumnSpec::new("since", CellKind::Value, "The game hour the agreement became active").label("Since"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or LendLeaseAgreements is not complete; a giver or receiver without a country keeps its recorded id with the reason; an agreement that does not read is left out and counted in the population refusal; fuel sent or lost that is not recorded is not recorded with the reason",
};

const FIELDS: [&str; 13] = ["receiver", "active_since", "last_delivery", "monthly", "percentage", "once", "delivered", "sunk", "fuel_daily_raw", "fuel_percentage_raw", "fuel_sent_raw", "fuel_sunk_raw", "last_fuel_delivered_raw"];

const INPUTS: [Input; 15] = [BASE[0], BASE[1], BASE[2], BASE[3], BASE[4], BASE[5], BASE[6], BASE[7], BASE[8], BASE[9], BASE[10], BASE[11], BASE[12], BASE[13], Input { table: TableId::LendLeaseAgreements, columns: &FIELDS, keyed: true }];

pub static DATASET: Dataset = Dataset {
    descriptor: &LEND_LEASE,
    inputs: &INPUTS,
    stored: Stored::Nothing,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Market::new(LendLease::new(), facts.names.clone(), facts.definitions.clone()), facts, DATASET.inputs),
};

pub const SHARE_SCALE: u8 = 3;
const ONE_DELIVERY: &str = "One Delivery";

fn grouped(value: Option<Fixed>, raw: i64, scale: u8) -> String {
    value.and_then(|v| widget_data::format::format_shown(v, &widget_data::Format::Number(widget_data::NumberFormat::new(3))).ok()).unwrap_or_else(|| market::decimal(raw, scale))
}
pub const LAST_UNKNOWN: &str = "The last delivery date was not recorded, though deliveries were";
pub const NO_DELIVERY: &str = "No delivery yet";
pub const NO_TERMS: &str = "Its terms list no equipment or fuel";
pub const FUEL_SENT_NOT_RECORDED: &str = "Fuel sent was not recorded at this hour";
pub const FUEL_LOST_NOT_RECORDED: &str = "Fuel lost on the way was not recorded at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fuel {
    pub last_delivered_raw: i64,
    pub sent: Option<i64>,
    pub sunk: Option<i64>,
}

impl Fuel {
    pub fn moved(self) -> bool {
        self.last_delivered_raw != 0 || self.sent.is_some_and(|raw| raw != 0) || self.sunk.is_some_and(|raw| raw != 0)
    }
}

pub fn last_delivery(last_delivery: i32, equipment_moved: bool, fuel: Fuel) -> Value {
    if last_delivery > 0 {
        return Value::known(Fixed::from(i64::from(last_delivery)));
    }
    if equipment_moved || fuel.moved() {
        return Value::NotRecorded(reason(LAST_UNKNOWN));
    }
    if fuel.sent.is_none() || fuel.sunk.is_none() {
        return Value::NotRecorded(reason("The last delivery date is not known because the fuel sent or lost was not recorded at this hour"));
    }
    Value::NotApplicable(label(NO_DELIVERY))
}

fn summed(pool: &MarketPool) -> Vec<(u64, i64)> {
    let mut out: Vec<(u64, i64)> = Vec::with_capacity(pool.items.len());
    for item in &pool.items {
        match out.iter_mut().find(|(variant, _)| *variant == item.variant) {
            Some((_, amount)) => *amount = amount.saturating_add(item.amount_raw),
            None => out.push((item.variant, item.amount_raw)),
        }
    }
    out
}

fn amount(pools: &[(u64, i64)], variant: u64) -> Option<i64> {
    pools.iter().find(|(held, _)| *held == variant).map(|(_, amount)| *amount)
}

fn fuel_value(raw: Option<i64>, why: &str) -> Value {
    raw.map_or_else(|| Value::NotRecorded(reason(why)), market::fuel)
}

pub struct LendLease {
    fields: [usize; 13],
}

impl Default for LendLease {
    fn default() -> Self {
        Self::new()
    }
}

impl LendLease {
    pub fn new() -> Self {
        Self { fields: FIELDS.map(|field| fold::column(TableId::LendLeaseAgreements, field)) }
    }
}

impl Rows for LendLease {
    type Id = (u128, u8, u64);
    const TABLE: TableId = TableId::LendLeaseAgreements;
    const WHAT: &'static str = "Lend-lease agreements";

    fn columns() -> Vec<Column> {
        market::columns(&LEND_LEASE, &["monthly", "delivered", "lost"], &[])
    }

    fn build(&self, cx: &mut Cx<'_, '_>, slot: u32, key: u128, out: &mut Built<Self::Id>, variants: &mut Vec<u64>) -> Result<(), String> {
        let main = cx.main;
        let number = |field: usize| main.number(self.fields[field], slot);
        let receiver = number(0).and_then(|raw| u32::try_from(raw).ok()).ok_or_else(|| format!("the receiver of agreement {key} is not recorded"))?;
        let mut pools: [Vec<(u64, i64)>; 5] = Default::default();
        for (at, pool) in pools.iter_mut().enumerate() {
            *pool = match main.opaque::<SharedMarketPool>(self.fields[3 + at], slot) {
                Some(Ok(read)) => summed(&read),
                Some(Err(error)) => return Err(format!("the {} pool of agreement {key} does not decode: {error}", FIELDS[3 + at])),
                None => return Err(format!("the {} pool of agreement {key} is not recorded", FIELDS[3 + at])),
            };
        }
        let [monthly, percentage, once, delivered, sunk] = &pools;
        let fuel = Fuel { last_delivered_raw: number(12).unwrap_or(0), sent: number(10), sunk: number(11) };
        let (daily, fuel_share) = (number(8).unwrap_or(0), number(9).unwrap_or(0));
        let moved = delivered.iter().chain(sunk).any(|&(_, amount)| amount != 0);
        let last = Cell::Value(last_delivery(number(2).and_then(|hour| i32::try_from(hour).ok()).unwrap_or(0), moved, fuel));
        let since = Cell::Value(number(1).map_or_else(|| Value::NotRecorded(reason("The agreement's start was not recorded at this hour")), |hour| Value::known(Fixed::from(hour))));
        let giver = cx.party((key >> 64) as u32).cells();
        let receiver = cx.party(receiver);
        let mut row = |id: (u128, u8, u64), name: String, cells: [Cell; 5]| {
            let mut all = Vec::with_capacity(LEND_LEASE.columns.len());
            all.extend(giver.iter().cloned());
            all.extend([receiver.name.clone(), receiver.art.clone()]);
            all.extend(cells);
            all.extend([last.clone(), since.clone()]);
            out.push((id, RowKey::new(name), all));
        };
        let mut sent: Vec<u64> = Vec::new();
        for &(variant, _) in pools.iter().flatten() {
            if !sent.contains(&variant) {
                sent.push(variant);
            }
        }
        for &variant in &sent {
            let design = cx.design(variant);
            let month = match amount(monthly, variant) {
                Some(raw) => market::fixed(raw, FIXED5),
                None => Value::NotApplicable(label(&match (amount(percentage, variant), amount(once, variant)) {
                    (Some(share), _) => format!("{} Of Production", widget_data::format::percent_text(grouped(Fixed::from_i64(share, SHARE_SCALE).ok(), share, SHARE_SCALE))),
                    (None, Some(0)) => ONE_DELIVERY.to_owned(),
                    (None, Some(single)) => format!("{ONE_DELIVERY} Of {}", grouped(Fixed::from_i64(single, FIXED5).ok(), single, FIXED5)),
                    (None, None) => "No Schedule".to_owned(),
                })),
            };
            let delivered = market::fixed(amount(delivered, variant).unwrap_or(0), FIXED5);
            let lost = market::fixed(amount(sunk, variant).unwrap_or(0), FIXED5);
            row((key, 0, variant), format!("{key}:{variant}"), [design.name_cell(), design.art_cell(), Cell::Value(month), Cell::Value(delivered), Cell::Value(lost)]);
        }
        let fuelled = daily != 0 || fuel_share != 0 || fuel.moved();
        if fuelled {
            let mut schedule: Vec<String> = Vec::new();
            if daily != 0 {
                schedule.push(format!("{}/Day", grouped(market::fuel_fixed(daily), daily, market::FUEL_SCALE)));
            }
            if fuel_share != 0 {
                schedule.push(format!("{} Of Production", widget_data::format::percent_text(grouped(Fixed::from_i64(fuel_share, SHARE_SCALE).ok(), fuel_share, SHARE_SCALE))));
            }
            let schedule = if schedule.is_empty() { "No Schedule".to_owned() } else { schedule.join(" \u{b7} ") };
            let cells = [Cell::Text(market::text("Fuel")), Cell::Empty, Cell::Value(Value::NotApplicable(label(&schedule))), Cell::Value(fuel_value(fuel.sent, FUEL_SENT_NOT_RECORDED)), Cell::Value(fuel_value(fuel.sunk, FUEL_LOST_NOT_RECORDED))];
            row((key, 1, 0), format!("{key}:fuel"), cells);
        }
        if sent.is_empty() && !fuelled {
            let nothing = |why: &str| Cell::Value(Value::NotApplicable(reason(why)));
            let unread = |raw: Option<i64>, why: &str| if raw.is_none() { Cell::Value(Value::NotRecorded(reason(why))) } else { nothing("Nothing is listed to deliver") };
            let cells = [Cell::Text(TextValue::NotApplicable(reason(NO_TERMS))), Cell::Empty, Cell::Value(Value::NotApplicable(label("No schedule"))), unread(fuel.sent, FUEL_SENT_NOT_RECORDED), unread(fuel.sunk, FUEL_LOST_NOT_RECORDED)];
            row((key, 2, 0), format!("{key}:terms"), cells);
        }
        variants.extend(sent);
        Ok(())
    }
}
