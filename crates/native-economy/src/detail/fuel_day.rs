use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::Arg;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

use crate::fuel::FUEL_SCALE_BITS;
use crate::fuel_consumers::DECIMALS as GAIN_DECIMALS;

pub const QUANTITY: i128 = 1 << FUEL_SCALE_BITS;
pub const GAIN: i128 = 100_000;
const _: () = assert!(GAIN == 10_i128.pow(GAIN_DECIMALS as u32));

pub const KEPT: i64 = 0;
pub const OVERLAPS: i64 = 1;
pub const NOT_UPDATED: i64 = 2;
pub const OWNERSHIP_NOT_RECORDED: i64 = 3;
pub const DAY_NOT_RECORDED: i64 = 4;
pub const NO_DAY: i64 = 5;

pub const KIND: &str = "kind";
pub const READ_HOUR: &str = "read-hour";
pub const LEFT_OUT: &str = "left-out";
pub const FUEL: &str = "fuel";
pub const CAPACITY: &str = "capacity";
pub const GAINED: &str = "gained";
pub const BURNED: &str = "burned";
pub const NET: &str = "net";
pub const GAINS: [&str; 4] = ["gain-base", "gain-states", "gain-oil", "gain-other"];
pub const UNIDENTIFIED: &str = "gain-unidentified";
pub const INCOMING: &str = "incoming";
pub const RECEIVED: [&str; 3] = ["received-0", "received-1", "received-2"];
pub const OUTGOING: &str = "outgoing";
pub const FLAT: &str = "flat";
pub const OTHER: &str = "other";
pub const CONVERSION: &str = "conversion";
pub const DEMAND: [[&str; 3]; 3] = [["native-0", "native-1", "native-2"], ["known-0", "known-1", "known-2"], ["positive-0", "positive-1", "positive-2"]];
pub const AMOUNT: &str = "amount";
pub const LABELS: [(&str, &str); 10] = [
    ("label-gain-base", "FUEL_DAILY_GAIN_BASE"),
    ("label-gain-states", "FUEL_DAILY_GAIN_FROM_STATES"),
    ("label-gain-oil", "FUEL_DAILY_GAIN_FROM_OIL"),
    ("label-gain-other", "FUEL_DAILY_GAIN_FROM_OTHER"),
    ("label-incoming", "FUEL_DAILY_GAIN_FROM_LEND_LEASE"),
    ("label-outgoing", "FUEL_DAILY_REQUIRED_FROM_LEND_LEASE"),
    ("label-flat", "FUEL_DAILY_REQUIRED_FROM_OTHER"),
    ("label-army", "TOPBAR_ARMY"),
    ("label-air", "TOPBAR_AIR"),
    ("label-navy", "TOPBAR_NAVY"),
];
pub const UNREAD_FIGURE: &str = "—";

pub const COUNTRY_ROW: i64 = 0;
pub const RECIPIENT_ROW: i64 = 1;

pub const ABSENT: &str = "FuelDays holds no day for this country at this hour";
pub const DAY_UNREAD: &str = "The day's own gain, burn, receipts or other cost were not recorded";
pub const AWARDS_UNREAD: &str = "The applied updates of this day are not known";
pub const DEMAND_UNREAD: &str = "FuelDemandTotals holds no demand for this country at this hour";
pub const NAME_UNREAD: &str = "The recipient's name was not recorded";
const OUT_OF_RANGE: &str = "The recorded fuel figure is out of range";
const UNHELD: &str = "Some fuel rows belong to a country that holds no tag at this hour; they are left out";

const fn value(key: &'static str, label: &'static str, about: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, about).label(label).unit("fuel")
}

const fn label(at: usize) -> ColumnSpec {
    ColumnSpec::new(LABELS[at].0, CellKind::Text, "The recording's localisation of this line's key with the day's amount, or the key itself where the recording holds no entry; empty on a recipient row").label(LABELS[at].1)
}

pub static FUEL_DAY: Descriptor = Descriptor {
    name: "economy.fuel-day",
    version: 1,
    title: "A country's fuel day: tank, accounting, demand and recipients",
    shape: Shape::Table,
    key: "<slot> for a held country's fuel row; <slot>/r/<kind>/<reference>/<occurrence> for one recipient of its consumer <kind> that day",
    columns: &[
        ColumnSpec::new(NAME.key, CellKind::Text, "A recipient's recorded name, through the recording's localisation (its own text where no entry exists); empty on a country row").label("Name"),
        ColumnSpec::new(KIND, CellKind::Value, "0 on a country row; 1 on a recipient row").label("Row"),
        ColumnSpec::new(READ_HOUR, CellKind::Value, "The hour the day was read: its 24 hourly updates end there").label("Day read"),
        ColumnSpec::new(LEFT_OUT, CellKind::Value, "0 kept; 1 counted in another day; 2 not updated while no states were owned; 3 ownership not recorded; 4 the day's figures not recorded; 5 no day").label("Left out"),
        value(FUEL, "Fuel", "The tank at the hour: CountryFuel.current_raw over 32,768"),
        value(CAPACITY, "Capacity", "The tank's capacity: CountryFuel.maximum_raw over 32,768"),
        value(GAINED, "Gained", "Own fuel gain of the day: FuelDays.gained over 100,000"),
        value(BURNED, "Burned", "Everything the day took out: FuelDays.burned over 32,768"),
        value(NET, "Net", "Own gain less burn: (own gain quantity - burned) over 32,768 where the applied updates are known, else gained over 100,000 less burned over 32,768"),
        value(GAINS[0], "FUEL_DAILY_GAIN_BASE", "Base gain over 100,000"),
        value(GAINS[1], "FUEL_DAILY_GAIN_FROM_STATES", "Gain from states over 100,000"),
        value(GAINS[2], "FUEL_DAILY_GAIN_FROM_OIL", "Gain from oil over 100,000"),
        value(GAINS[3], "FUEL_DAILY_GAIN_FROM_OTHER", "Gain from other sources (negative cost) over 100,000"),
        value(UNIDENTIFIED, "Other", "The whole own gain when the applied updates are not known"),
        value(INCOMING, "FUEL_DAILY_GAIN_FROM_LEND_LEASE", "Lend-lease fuel received over 32,768, apart from the own gain"),
        value(RECEIVED[0], "TOPBAR_ARMY", "Fuel the army received over 100,000"),
        value(RECEIVED[1], "TOPBAR_AIR", "Fuel the air force received over 100,000"),
        value(RECEIVED[2], "TOPBAR_NAVY", "Fuel the navy received over 100,000"),
        value(OUTGOING, "FUEL_DAILY_REQUIRED_FROM_LEND_LEASE", "Lend-lease fuel sent over 32,768"),
        value(FLAT, "FUEL_DAILY_REQUIRED_FROM_OTHER", "Flat cost over 32,768"),
        value(OTHER, "Other", "Other cost over 32,768: the whole other cost when the applied updates are not known, else what is left after lend-lease sent and flat cost"),
        value(CONVERSION, "Hourly conversion difference", "Burned less the receipts and other cost: what the hourly conversion between the two scales leaves"),
        value(DEMAND[0][0], "Army demand per day", "FuelDemandTotals.native_army over 100,000"),
        value(DEMAND[0][1], "Air demand per day", "FuelDemandTotals.native_air over 100,000"),
        value(DEMAND[0][2], "Navy demand per day", "FuelDemandTotals.native_navy over 100,000"),
        value(DEMAND[1][0], "Army known demand", "FuelDemandTotals.known_army over 100,000"),
        value(DEMAND[1][1], "Air known demand", "FuelDemandTotals.known_air over 100,000"),
        value(DEMAND[1][2], "Navy known demand", "FuelDemandTotals.known_navy over 100,000"),
        value(DEMAND[2][0], "Army positive demand", "FuelDemandTotals.positive_army over 100,000"),
        value(DEMAND[2][1], "Air positive demand", "FuelDemandTotals.positive_air over 100,000"),
        value(DEMAND[2][2], "Navy positive demand", "FuelDemandTotals.positive_navy over 100,000"),
        value(AMOUNT, "Received", "A recipient's fuel that day over 100,000"),
        label(0),
        label(1),
        label(2),
        label(3),
        label(4),
        label(5),
        label(6),
        label(7),
        label(8),
        label(9),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryFuel is not complete; a country without a day, a day left out or a figure not recorded keeps its reason; demand or recipients not recorded keep theirs; rows of a country no tag holds are left out and counted",
};

const FUEL_IN: usize = HOLDER_TABLES.len();
const DAYS_IN: usize = FUEL_IN + 1;
const DEMAND_IN: usize = FUEL_IN + 2;
const RECIPIENTS_IN: usize = FUEL_IN + 3;
const DAY_FIELDS: [&str; 17] = [
    "read_hour", "gained", "burned", "received_army", "received_air", "received_navy", "other", "gain_base", "gain_states", "gain_oil", "gain_negative_cost", "own_gain_quantity", "incoming", "outgoing", "flat", "left_out", "awards_reason",
];
const DEMAND_FIELDS: [&str; 12] = ["native_army", "native_air", "native_navy", "known_army", "known_air", "known_navy", "positive_army", "positive_air", "positive_navy", "army_reason", "air_reason", "navy_reason"];
const RECIPIENT_FIELDS: [&str; 4] = ["name_present", "name", "name_reason", "amount_raw"];

const INPUTS: [Input; 6] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryFuel, columns: &["current_raw", "maximum_raw"], keyed: false },
    Input { table: TableId::FuelDays, columns: &DAY_FIELDS, keyed: false },
    Input { table: TableId::FuelDemandTotals, columns: &DEMAND_FIELDS, keyed: false },
    Input { table: TableId::FuelAwardRecipients, columns: &RECIPIENT_FIELDS, keyed: false },
];

pub static QUERY: Dataset = Dataset {
    descriptor: &FUEL_DAY,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(FuelDay::new(Arc::clone(&facts.names)), facts, QUERY.inputs),
};

pub fn country_key(slot: u32) -> RowKey {
    RowKey::new(slot.to_string())
}

pub fn recipient_prefix(slot: u32) -> String {
    format!("{slot}/r/")
}

pub fn recipient_kind(key: &RowKey) -> Option<usize> {
    key.as_str().split('/').nth(2).and_then(|kind| kind.parse().ok())
}

pub fn whole(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::from(n))))
}

pub fn exact(raw: i128, scale: i128) -> Value {
    Fixed::from_ratio(raw, scale).map_or_else(|| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known)
}

fn of(raw: Option<i64>, scale: i128, why: &str) -> Value {
    raw.map_or_else(|| Value::NotRecorded(reason(why)), |raw| exact(i128::from(raw), scale))
}

pub struct Accounting {
    pub gained: Value,
    pub burned: Value,
    pub net: Value,
    pub gains: [Value; 4],
    pub unidentified: Value,
    pub incoming: Value,
    pub received: [Value; 3],
    pub outgoing: Value,
    pub flat: Value,
    pub other: Value,
    pub conversion: Value,
}

pub fn accounting(day: &[Option<i64>; 15], awards_reason: &str) -> Result<Accounting, &'static str> {
    let [_, gained, burned, army, air, navy, other, base, states, oil, negative, quantity, incoming, outgoing, flat] = *day;
    let (Some(gained), Some(burned), Some(army), Some(air), Some(navy), Some(other)) = (gained, burned, army, air, navy, other) else { return Err(DAY_UNREAD) };
    let wide = |raw: i64| i128::from(raw);
    let awards = quantity.and_then(|quantity| Some((quantity, [base?, states?, oil?, negative?], incoming?, outgoing?, flat?)));
    let unknown = || Value::NotRecorded(reason(if awards_reason.is_empty() { AWARDS_UNREAD } else { awards_reason }));
    let received = [army, air, navy];
    let parts = GAIN * QUANTITY;
    let total = wide(burned) * GAIN;
    let receipts: i128 = received.iter().map(|raw| wide(*raw) * QUANTITY).sum();
    let conversion = exact(total - wide(other) * GAIN - receipts, parts);
    let received = received.map(|raw| exact(wide(raw) * QUANTITY, parts));
    Ok(match awards {
        Some((quantity, gains, incoming, outgoing, flat)) => Accounting {
            gained: exact(wide(gained), GAIN),
            burned: exact(wide(burned), QUANTITY),
            net: exact(wide(quantity) - wide(burned), QUANTITY),
            gains: gains.map(|raw| exact(wide(raw), GAIN)),
            unidentified: Value::NotApplicable(reason("the applied updates name every source")),
            incoming: exact(wide(incoming), QUANTITY),
            received,
            outgoing: exact(wide(outgoing), QUANTITY),
            flat: exact(wide(flat), QUANTITY),
            other: exact(wide(other) - wide(outgoing) - wide(flat), QUANTITY),
            conversion,
        },
        None => Accounting {
            gained: exact(wide(gained), GAIN),
            burned: exact(wide(burned), QUANTITY),
            net: exact(wide(gained) * QUANTITY - wide(burned) * GAIN, parts),
            gains: [unknown(), unknown(), unknown(), unknown()],
            unidentified: exact(wide(gained), GAIN),
            incoming: unknown(),
            received,
            outgoing: unknown(),
            flat: unknown(),
            other: exact(wide(other), QUANTITY),
            conversion,
        },
    })
}

struct Fields {
    fuel: [usize; 2],
    day: [usize; 17],
    demand: [usize; 12],
    recipient: [usize; 4],
}

pub struct FuelDay {
    shown: Shown<(u32, u128)>,
    names: Arc<Names>,
    fields: Fields,
    refused: Option<String>,
}

fn label_at(key: &str) -> usize {
    FUEL_DAY.columns.iter().position(|spec| spec.key == key).unwrap_or(0)
}

fn text(bytes: Option<&[u8]>) -> String {
    bytes.map(|bytes| String::from_utf8_lossy(bytes).into_owned()).unwrap_or_default()
}

pub fn named(names: &Names, literal: &str) -> TextValue {
    localised(names, literal, &[])
}

pub fn localised(names: &Names, literal: &str, args: &[(&str, Arg<'_>)]) -> TextValue {
    let shown = match names.format(literal, args) {
        Ok(Some(name)) => name,
        Ok(None) => literal.to_owned(),
        Err(why) => return TextValue::NotRecorded(reason(&why)),
    };
    Text::new(shown).map_or_else(|_| TextValue::NotRecorded(reason(NAME_UNREAD)), TextValue::Known)
}

impl FuelDay {
    fn new(names: Arc<Names>) -> Self {
        let c = fold::column;
        Self {
            shown: Shown::new(FUEL_DAY.columns.iter().map(|spec| Column::new(spec.key, spec.label)).collect()),
            names,
            fields: Fields {
                fuel: ["current_raw", "maximum_raw"].map(|f| c(TableId::CountryFuel, f)),
                day: DAY_FIELDS.map(|f| c(TableId::FuelDays, f)),
                demand: DEMAND_FIELDS.map(|f| c(TableId::FuelDemandTotals, f)),
                recipient: RECIPIENT_FIELDS.map(|f| c(TableId::FuelAwardRecipients, f)),
            },
            refused: None,
        }
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn country_cells(&self, fuel: &In<'_>, row: u32, days: &In<'_>, demand: &In<'_>, id: u32) -> Vec<Cell> {
        let mut cells = vec![Cell::Empty; FUEL_DAY.columns.len()];
        let at = |key: &str| FUEL_DAY.columns.iter().position(|spec| spec.key == key).unwrap_or(0);
        cells[at(KIND)] = whole(COUNTRY_ROW);
        cells[at(FUEL)] = Cell::Value(of(fuel.number(self.fields.fuel[0], row), QUANTITY, OUT_OF_RANGE));
        cells[at(CAPACITY)] = Cell::Value(of(fuel.number(self.fields.fuel[1], row), QUANTITY, OUT_OF_RANGE));
        let day = days.complete().then(|| days.find(u128::from(id))).flatten();
        let left = match day {
            None => NO_DAY,
            Some(day) => days.number(self.fields.day[15], day).map_or(KEPT, |code| code.clamp(KEPT, OWNERSHIP_NOT_RECORDED)),
        };
        let mut left_cell = left;
        if let Some(day) = day.filter(|_| left == KEPT) {
            let raw: [Option<i64>; 15] = std::array::from_fn(|i| days.number(self.fields.day[i], day));
            let why = text(days.text(self.fields.day[16], day));
            cells[at(READ_HOUR)] = raw[0].map_or(Cell::Empty, whole);
            match accounting(&raw, &why) {
                Ok(day) => {
                    for (key, value) in [(GAINED, day.gained), (BURNED, day.burned), (NET, day.net), (UNIDENTIFIED, day.unidentified), (INCOMING, day.incoming), (OUTGOING, day.outgoing), (FLAT, day.flat), (OTHER, day.other), (CONVERSION, day.conversion)] {
                        cells[at(key)] = Cell::Value(value);
                    }
                    for (key, value) in GAINS.into_iter().zip(day.gains).chain(RECEIVED.into_iter().zip(day.received)) {
                        cells[at(key)] = Cell::Value(value);
                    }
                }
                Err(_) => left_cell = DAY_NOT_RECORDED,
            }
            let amount = |at: usize, scale: i128| raw[at].and_then(|raw| Fixed::from_ratio(i128::from(raw), scale)).map(|fixed| fixed.to_string());
            for (at, (key, literal)) in LABELS.iter().enumerate().take(4) {
                let shown = match raw[7 + at] {
                    Some(fixed5) => localised(&self.names, literal, &[("NUM", Arg::Fixed5(fixed5)), ("OIL", Arg::Text(UNREAD_FIGURE))]),
                    None => localised(&self.names, literal, &[("NUM", Arg::Text(UNREAD_FIGURE)), ("OIL", Arg::Text(UNREAD_FIGURE))]),
                };
                cells[label_at(key)] = Cell::Text(shown);
            }
            for (at, (key, literal)) in LABELS.iter().enumerate().skip(4).take(3) {
                let figure = amount(8 + at, QUANTITY).unwrap_or_else(|| UNREAD_FIGURE.to_owned());
                cells[label_at(key)] = Cell::Text(localised(&self.names, literal, &[("NUM", Arg::Text(&figure))]));
            }
        } else if let Some(day) = day {
            cells[at(READ_HOUR)] = days.number(self.fields.day[0], day).map_or(Cell::Empty, whole);
        }
        cells[at(LEFT_OUT)] = whole(left_cell);
        for (key, literal) in LABELS.iter().skip(7) {
            cells[label_at(key)] = Cell::Text(named(&self.names, literal));
        }
        let totals = demand.complete().then(|| demand.find(u128::from(id))).flatten();
        for (measure, keys) in DEMAND.iter().enumerate() {
            for (family, key) in keys.iter().enumerate() {
                cells[at(key)] = Cell::Value(match totals {
                    Some(totals) => {
                        let why = text(demand.text(self.fields.demand[9 + family], totals));
                        of(demand.number(self.fields.demand[measure * 3 + family], totals), GAIN, if why.is_empty() { DEMAND_UNREAD } else { &why })
                    }
                    None => Value::NotRecorded(reason(&if demand.complete() { DEMAND_UNREAD.to_owned() } else { demand.refusal(TableId::FuelDemandTotals) })),
                });
            }
        }
        cells
    }

    fn recipient_cells(&self, rows: &In<'_>, row: u32) -> Vec<Cell> {
        let mut cells = vec![Cell::Empty; FUEL_DAY.columns.len()];
        let at = |key: &str| FUEL_DAY.columns.iter().position(|spec| spec.key == key).unwrap_or(0);
        let why = text(rows.text(self.fields.recipient[2], row));
        let name = if !why.is_empty() {
            TextValue::NotRecorded(reason(&why))
        } else if rows.number(self.fields.recipient[0], row).unwrap_or(0) == 0 {
            TextValue::NotRecorded(reason(NAME_UNREAD))
        } else {
            named(&self.names, &text(rows.text(self.fields.recipient[1], row)))
        };
        cells[0] = Cell::Text(name);
        cells[at(KIND)] = whole(RECIPIENT_ROW);
        cells[at(AMOUNT)] = Cell::Value(of(rows.number(self.fields.recipient[3], row), GAIN, OUT_OF_RANGE));
        cells
    }
}

impl Fold for FuelDay {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (fuel, days, demand, recipients) = (at.input(FUEL_IN), at.input(DAYS_IN), at.input(DEMAND_IN), at.input(RECIPIENTS_IN));
        let why = holding.refused().map(str::to_owned).or_else(|| (!fuel.complete()).then(|| fuel.refusal(TableId::CountryFuel)));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        self.refused = None;
        self.shown.refuse(None);
        let mut rows: BTreeMap<(u32, u128), (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut unheld = 0_u32;
        let held_slots = |id: u32| -> Vec<u32> { holding.slots_of_id(id).filter(|&slot| holding.held(slot)).collect() };
        for (row, key) in fuel.rows() {
            let id = key as u32;
            let slots = held_slots(id);
            if slots.is_empty() {
                unheld += 1;
                continue;
            }
            let cells = self.country_cells(&fuel, row, &days, &demand, id);
            for slot in slots {
                rows.insert((slot, 0), (country_key(slot), cells.clone()));
            }
        }
        if recipients.complete() {
            for (row, key) in recipients.rows() {
                let (id, kind, reference, occurrence) = ((key >> 83) as u32, ((key >> 80) & 7) as u8, (key >> 16) as u64, key as u16);
                let slots = held_slots(id);
                if slots.is_empty() {
                    unheld += 1;
                    continue;
                }
                let cells = self.recipient_cells(&recipients, row);
                for slot in slots {
                    rows.insert((slot, key | 1 << 127), (RowKey::new(format!("{}{kind}/{reference}/{occurrence}", recipient_prefix(slot))), cells.clone()));
                }
            }
        }
        let gone: Vec<(u32, u128)> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
        let refused = (unheld > 0)
            .then(|| reason(UNHELD))
            .or_else(|| (!days.complete()).then(|| reason(&days.refusal(TableId::FuelDays))))
            .or_else(|| (!recipients.complete()).then(|| reason(&recipients.refusal(TableId::FuelAwardRecipients))))
            .or_else(|| holding.unresolved().map(|why| reason(&why)));
        self.shown.populate(Population { refused, unplaced: unheld, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(quantity: Option<i64>) -> [Option<i64>; 15] {
        [Some(30), Some(200_000), Some(98_304), Some(150_000), Some(50_000), Some(0), Some(16_384), Some(100_000), Some(60_000), Some(40_000), Some(0), quantity, Some(8_192), Some(4_096), Some(4_096)]
    }

    #[test]
    fn a_fuel_day_is_accounted_by_the_old_windows_rule_with_and_without_its_applied_updates() {
        let known = accounting(&day(Some(65_536)), "").unwrap();
        assert_eq!(known.net, exact(65_536 - 98_304, QUANTITY), "own gain quantity less burned");
        assert_eq!(known.gains[0], exact(100_000, GAIN));
        assert_eq!(known.other, exact(16_384 - 4_096 - 4_096, QUANTITY), "other cost less lend-lease sent and flat cost");
        assert_eq!(known.conversion, exact(98_304 * GAIN - 16_384 * GAIN - 200_000 * QUANTITY, GAIN * QUANTITY));
        assert!(matches!(known.unidentified, Value::NotApplicable(_)));

        let unknown = accounting(&day(None), "the day crossed a load").unwrap();
        assert_eq!(unknown.net, exact(200_000 * QUANTITY - 98_304 * GAIN, GAIN * QUANTITY), "gained over 100,000 less burned over 32,768");
        assert_eq!(unknown.unidentified, exact(200_000, GAIN), "the whole own gain is one part");
        assert_eq!(unknown.other, exact(16_384, QUANTITY), "the whole other cost");
        assert!(unknown.gains.iter().chain([&unknown.incoming, &unknown.outgoing, &unknown.flat]).all(|value| matches!(value, Value::NotRecorded(why) if why.as_str() == "the day crossed a load")), "each unknown source keeps the recorded reason");

        let mut core = day(Some(65_536));
        core[2] = None;
        assert_eq!(accounting(&core, "").err(), Some(DAY_UNREAD), "a day without its burn is not accounted");
    }
}
