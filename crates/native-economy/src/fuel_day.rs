use std::collections::BTreeMap;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, label, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Reason, Value};

use crate::fuel::FUEL_SCALE_BITS;
use crate::fuel_consumers::DECIMALS as GAIN_DECIMALS;

pub const QUANTITY: i128 = 1 << FUEL_SCALE_BITS;
pub const GAIN: i128 = 100_000;
const _: () = assert!(GAIN == 10_i128.pow(GAIN_DECIMALS as u32));

const KEPT: i64 = 0;
const OVERLAPS: i64 = 1;
const NOT_UPDATED: i64 = 2;
const OWNERSHIP_NOT_RECORDED: i64 = 3;

pub const READ_HOUR: &str = "read-hour";
pub const GAINED: &str = "gained";
pub const BURNED: &str = "burned";
pub const NET: &str = "net";
pub const GAINS: [&str; 4] = ["gain-base", "gain-states", "gain-oil", "gain-other"];
pub const UNIDENTIFIED: &str = "gain-unidentified";
pub const INCOMING: &str = "incoming";
pub const RECEIVED: [&str; 3] = ["received-army", "received-air", "received-navy"];
pub const OUTGOING: &str = "outgoing";
pub const REST: &str = "burned-other";

pub const NO_DAY: &str = "No fuel day read yet";
pub const DAY_UNREAD: &str = "Fuel day not recorded";
pub const AWARDS_UNREAD: &str = "Sources not recorded";
pub const NAMED: &str = "Every source is named";
const COUNTED_ELSEWHERE: &str = "Counted in another day";
const NO_STATES: &str = "No states owned";
const OWNERSHIP_UNREAD: &str = "Ownership not recorded";
const OUT_OF_RANGE: &str = "The recorded fuel figure is out of range";
const UNHELD: &str = "Some fuel days are left out because their country is not known at this hour";

const fn value(key: &'static str, label: &'static str, about: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, about).label(label).unit("Fuel")
}

pub static FUEL_DAY: Descriptor = Descriptor {
    name: "economy.fuel-day",
    version: 3,
    title: "A country's fuel day: what it gained and what it burned",
    shape: Shape::Table,
    key: "<slot>: one row for every held country with a CountryFuel row",
    columns: &[
        ColumnSpec::new(READ_HOUR, CellKind::Value, "The hour the day was read: its 24 hourly updates end there").label("Day Read"),
        value(GAINED, "Gained", "Own fuel gain of the day: FuelDays.gained over 100,000"),
        value(BURNED, "Burned", "Everything the day took out: FuelDays.burned over 32,768"),
        value(NET, "Net", "The day's change: own gain and lend-lease received, as the game's Daily Gain counts them, less everything burned, lend-lease sent included: (own gain quantity + incoming - burned) over 32,768 where the applied updates are known; not recorded, naming why, where they are not, since the lend-lease received is then unknown"),
        value(GAINS[0], "Base", "Base gain over 100,000"),
        value(GAINS[1], "States", "Gain from states over 100,000"),
        value(GAINS[2], "Oil", "Gain from oil over 100,000"),
        value(GAINS[3], "Other", "Gain from other sources (negative cost) over 100,000"),
        value(UNIDENTIFIED, "Own Gain", "The whole own gain when the applied updates are not known"),
        value(INCOMING, "Lend-Lease", "Lend-lease fuel received over 32,768, apart from the own gain"),
        value(RECEIVED[0], "Army", "Fuel the army received over 100,000"),
        value(RECEIVED[1], "Air", "Fuel the air force received over 100,000"),
        value(RECEIVED[2], "Navy", "Fuel the navy received over 100,000"),
        value(OUTGOING, "Lend-Lease", "Lend-lease fuel sent over 32,768"),
        value(REST, "Other", "Burned less what the three branches received and, where the applied updates are known, the lend-lease sent: flat cost, other cost and what the hourly conversion between the two scales leaves"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryFuel is not complete; a country without a day, a day left out or a figure not recorded keeps its reason in every figure; rows of a country no tag holds are left out and counted",
};

const FUEL_IN: usize = HOLDER_TABLES.len();
const DAYS_IN: usize = FUEL_IN + 1;
const DAY_FIELDS: [&str; 17] = [
    "read_hour", "gained", "burned", "received_army", "received_air", "received_navy", "other", "gain_base", "gain_states", "gain_oil", "gain_negative_cost", "own_gain_quantity", "incoming", "outgoing", "flat", "left_out", "awards_reason",
];

const INPUTS: [Input; 4] = [HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryFuel, columns: &["current_raw"], keyed: false }, Input { table: TableId::FuelDays, columns: &DAY_FIELDS, keyed: false }];

pub static DATASET: Dataset = Dataset {
    descriptor: &FUEL_DAY,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(FuelDay::new(), facts, DATASET.inputs),
};

pub fn country_key(slot: u32) -> RowKey {
    RowKey::new(slot.to_string())
}

pub fn exact(raw: i128, scale: i128) -> Value {
    Fixed::from_ratio(raw, scale).map_or_else(|| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known)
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
    pub rest: Value,
}

pub fn accounting(day: &[Option<i64>; 15], awards_reason: &str) -> Result<Accounting, &'static str> {
    let [_, gained, burned, army, air, navy, _, base, states, oil, negative, quantity, incoming, outgoing, _] = *day;
    let (Some(gained), Some(burned), Some(army), Some(air), Some(navy)) = (gained, burned, army, air, navy) else { return Err(DAY_UNREAD) };
    let wide = |raw: i64| i128::from(raw);
    let awards = quantity.and_then(|quantity| Some((quantity, [base?, states?, oil?, negative?], incoming?, outgoing?)));
    let unknown = || Value::NotRecorded(if awards_reason.is_empty() { label(AWARDS_UNREAD) } else { reason(awards_reason) });
    let received = [army, air, navy];
    let parts = GAIN * QUANTITY;
    let total = wide(burned) * GAIN;
    let receipts: i128 = received.iter().map(|raw| wide(*raw) * QUANTITY).sum();
    let received = received.map(|raw| exact(wide(raw), GAIN));
    Ok(match awards {
        Some((quantity, gains, incoming, outgoing)) => Accounting {
            gained: exact(wide(gained), GAIN),
            burned: exact(wide(burned), QUANTITY),
            net: exact(wide(quantity) + wide(incoming) - wide(burned), QUANTITY),
            gains: gains.map(|raw| exact(wide(raw), GAIN)),
            unidentified: Value::NotApplicable(reason(NAMED)),
            incoming: exact(wide(incoming), QUANTITY),
            received,
            outgoing: exact(wide(outgoing), QUANTITY),
            rest: exact(total - receipts - wide(outgoing) * GAIN, parts),
        },
        None => Accounting {
            gained: exact(wide(gained), GAIN),
            burned: exact(wide(burned), QUANTITY),
            net: unknown(),
            gains: [unknown(), unknown(), unknown(), unknown()],
            unidentified: exact(wide(gained), GAIN),
            incoming: unknown(),
            received,
            outgoing: unknown(),
            rest: exact(total - receipts, parts),
        },
    })
}

pub struct FuelDay {
    shown: Shown<u32>,
    day: [usize; 17],
    refused: Option<String>,
}

fn at(key: &str) -> usize {
    FUEL_DAY.columns.iter().position(|spec| spec.key == key).unwrap_or(0)
}

impl FuelDay {
    fn new() -> Self {
        Self { shown: Shown::new(FUEL_DAY.columns.iter().map(|spec| Column::new(spec.key, spec.label)).collect()), day: DAY_FIELDS.map(|f| fold::column(TableId::FuelDays, f)), refused: None }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }

    fn cells(&self, days: &In<'_>, id: u32) -> Vec<Cell> {
        let without = |why: Reason| {
            let mut cells = vec![Cell::Value(Value::NotRecorded(why)); FUEL_DAY.columns.len()];
            cells[at(READ_HOUR)] = Cell::Empty;
            cells
        };
        if !days.complete() {
            return without(reason(&days.refusal()));
        }
        let Some(day) = days.find(u128::from(id)) else { return without(reason(NO_DAY)) };
        let read = days.number(self.day[0], day).map_or(Cell::Empty, |hour| Cell::Value(Value::known(Fixed::integer(i128::from(hour)))));
        let left = days.number(self.day[15], day).map_or(KEPT, |code| code.clamp(KEPT, OWNERSHIP_NOT_RECORDED));
        let raw: [Option<i64>; 15] = std::array::from_fn(|i| days.number(self.day[i], day));
        let why = days.text(self.day[16], day).map(|bytes| String::from_utf8_lossy(bytes).into_owned()).unwrap_or_default();
        let mut cells = match (left, accounting(&raw, &why)) {
            (OVERLAPS, _) => without(reason(COUNTED_ELSEWHERE)),
            (NOT_UPDATED, _) => without(label(NO_STATES)),
            (OWNERSHIP_NOT_RECORDED, _) => without(label(OWNERSHIP_UNREAD)),
            (_, Err(why)) => without(reason(why)),
            (_, Ok(day)) => {
                let mut cells = vec![Cell::Empty; FUEL_DAY.columns.len()];
                let figures = [(GAINED, day.gained), (BURNED, day.burned), (NET, day.net), (UNIDENTIFIED, day.unidentified), (INCOMING, day.incoming), (OUTGOING, day.outgoing), (REST, day.rest)];
                for (key, value) in figures.into_iter().chain(GAINS.into_iter().zip(day.gains)).chain(RECEIVED.into_iter().zip(day.received)) {
                    cells[at(key)] = Cell::Value(value);
                }
                cells
            }
        };
        cells[at(READ_HOUR)] = read;
        cells
    }
}

impl Fold for FuelDay {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (fuel, days) = (at.input(FUEL_IN), at.input(DAYS_IN));
        let why = holding.refused().cloned().or_else(|| (!fuel.complete()).then(|| fuel.refusal()));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        self.refused = None;
        self.shown.refuse(None);
        let mut rows: BTreeMap<u32, Vec<Cell>> = BTreeMap::new();
        let mut unheld = 0_u32;
        for (_, key) in fuel.rows() {
            let id = key as u32;
            let slots: Vec<u32> = holding.slots_of_id(id).filter(|&slot| holding.held(slot)).collect();
            if slots.is_empty() {
                unheld += 1;
                continue;
            }
            let cells = self.cells(&days, id);
            for slot in slots {
                rows.insert(slot, cells.clone());
            }
        }
        let gone: Vec<u32> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (slot, cells) in rows {
            self.shown.set(slot, country_key(slot), cells);
        }
        let refused = (unheld > 0).then(|| reason(UNHELD)).or_else(|| (!days.complete()).then(|| reason(&days.refusal()))).or_else(|| holding.unresolved().map(|why| reason(&why)));
        self.shown.populate(Population { refused, unplaced: unheld, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(why.to_owned());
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(quantity: Option<i64>) -> [Option<i64>; 15] {
        [Some(30), Some(200_000), Some(98_304), Some(150_000), Some(50_000), Some(0), Some(16_384), Some(100_000), Some(60_000), Some(40_000), Some(0), quantity, Some(8_192), Some(4_096), Some(4_096)]
    }

    #[test]
    fn a_fuel_day_is_accounted_exactly_with_and_without_its_applied_updates() {
        let known = accounting(&day(Some(65_536)), "").unwrap();
        assert_eq!(known.net, exact(65_536 + 8_192 - 98_304, QUANTITY), "the day's change: own gain and lend-lease received less everything burned, lend-lease sent included, all on the 32,768 scale the stock moves in");
        assert_eq!(known.gains[0], exact(100_000, GAIN));
        assert_eq!((known.received[0].clone(), known.outgoing.clone()), (exact(150_000, GAIN), exact(4_096, QUANTITY)), "each figure keeps its own recorded scale");
        assert_eq!(known.rest, exact(98_304 * GAIN - 200_000 * QUANTITY - 4_096 * GAIN, GAIN * QUANTITY), "what was burned beyond the branches and lend-lease, to the last recorded fraction");
        assert!(matches!(known.unidentified, Value::NotApplicable(_)));

        let unknown = accounting(&day(None), "the day crossed a load").unwrap();
        assert!(matches!(&unknown.net, Value::NotRecorded(why) if why.as_str() == "the day crossed a load"), "without the applied updates the lend-lease received is not known, so the day's change is not recorded, never a partial sum: {:?}", unknown.net);
        assert_eq!(unknown.unidentified, exact(200_000, GAIN), "the whole own gain is one part");
        assert_eq!(unknown.rest, exact(98_304 * GAIN - 200_000 * QUANTITY, GAIN * QUANTITY), "lend-lease sent stays inside the rest when it is not known");
        assert!(unknown.gains.iter().chain([&unknown.incoming, &unknown.outgoing]).all(|value| matches!(value, Value::NotRecorded(why) if why.as_str() == "the day crossed a load")), "each unknown source keeps the recorded reason");

        let mut core = day(Some(65_536));
        core[2] = None;
        assert_eq!(accounting(&core, "").err(), Some(DAY_UNREAD), "a day without its burn is not accounted");
    }
}
