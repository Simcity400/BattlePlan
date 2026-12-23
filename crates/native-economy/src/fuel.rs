use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Scale, Shape};
use replay_data::rows::TableId;
use views::series::part_key;

pub(crate) const FUEL_PART: u32 = 0;
pub(crate) const CAPACITY_PART: u32 = 1;
pub(crate) const FUEL_SCALE_BITS: u8 = 15;
pub(crate) const FUEL_SCALE: Scale = Scale::Binary(FUEL_SCALE_BITS);

const _: () = assert!(1_i64 << FUEL_SCALE_BITS == 32_768);

pub const ABSENT: &str = "Fuel was not recorded for this country at this hour";

pub(crate) const FUEL_COL: ColumnSpec = ColumnSpec::new(
    "fuel",
    CellKind::Value,
    "The country's fuel stockpile in fuel units; the recording holds 1/32,768ths of a fuel unit",
)
.label("Fuel")
.unit("Fuel")
.binary(FUEL_SCALE_BITS);

pub(crate) const CAPACITY_COL: ColumnSpec = ColumnSpec::new(
    "capacity",
    CellKind::Value,
    "The country's fuel storage capacity in fuel units; the recording holds 1/32,768ths of a fuel unit",
)
.label("Capacity")
.unit("Fuel")
.binary(FUEL_SCALE_BITS);

pub static FUEL: Descriptor = Descriptor {
    name: "economy.fuel",
    version: 1,
    title: "Fuel stockpile and capacity by country",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.holders' rows) and the part (0 fuel, 1 capacity)",
    columns: &[FUEL_COL, CAPACITY_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Fuel or capacity the recording does not hold is not recorded with its reason; a country without a CountryFuel row is absent from the hour, never zero; the hour is dark while who holds each tag or CountryFuel is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &FUEL,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryFuel, columns: &["current_raw", "maximum_raw"], keyed: false },
    ],
    key: Key::Object,
    parts: &[Part::new("current_raw", "Fuel stockpile was not recorded"), Part::new("maximum_raw", "Fuel capacity was not recorded")],
    holders_first: true,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &FUEL,
    inputs: SERIES.inputs,
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(Fuel::new()),
    stored: dataset::Stored::Rows(|_| SERIES),
};

pub struct Fuel {
    out: SeriesOut,
    holding: Holding,
    rows: HashMap<u32, (Reading, Reading)>,
    stale: bool,
    fuel_col: usize,
    capacity_col: usize,
}

impl Default for Fuel {
    fn default() -> Self {
        Self::new()
    }
}

impl Fuel {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            rows: HashMap::new(),
            stale: false,
            fuel_col: fold::column(TableId::CountryFuel, "current_raw"),
            capacity_col: fold::column(TableId::CountryFuel, "maximum_raw"),
        }
    }

    fn read_row(&self, rows: &In<'_>, row: u32) -> (Reading, Reading) {
        let [fuel, capacity] = SERIES.parts else { unreachable!("fuel charts two parts") };
        (fuel.reading(rows.number(self.fuel_col, row), || None), capacity.reading(rows.number(self.capacity_col, row), || None))
    }

    fn held_row(&self, slot: u32) -> Option<(Reading, Reading)> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.rows.get(&id).cloned())
    }

    fn emit_slot(&mut self, slot: u32) {
        let fuel_key = part_key(u64::from(slot), FUEL_PART);
        let capacity_key = part_key(u64::from(slot), CAPACITY_PART);
        match self.held_row(slot) {
            Some((fuel, capacity)) => {
                self.out.set(fuel_key, fuel);
                self.out.set(capacity_key, capacity);
            }
            None => {
                self.out.gone(fuel_key);
                self.out.gone(capacity_key);
            }
        }
    }
}

impl Stream for Fuel {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let fuel = at.input(2);
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let mut rebuilt = false;

        if !fuel.complete() {
            self.rows.clear();
            self.stale = true;
        } else if fuel.whole || self.stale {
            self.rows = fuel.rows().into_iter().map(|(row, key)| (key as u32, self.read_row(&fuel, row))).collect();
            self.stale = false;
            rebuilt = true;
        } else {
            for &(_, key) in fuel.deleted() {
                self.rows.remove(&(key as u32));
                ids.insert(key as u32);
            }
            for (row, key) in fuel.touched() {
                self.rows.insert(key as u32, self.read_row(&fuel, row));
                ids.insert(key as u32);
            }
        }

        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if !fuel.complete() {
            self.out.dark(Dark::Blind(Arc::from(fuel.refusal())));
            return;
        }

        let lit = self.out.lit();
        if lit || rebuilt {
            let live: BTreeSet<u32> = self.rows.keys().flat_map(|&id| self.holding.slots_of_id(id)).filter(|&slot| self.holding.held(slot)).collect();
            let gone: Vec<u64> = self
                .out
                .keys()
                .filter(|&key| {
                    let (slot, _) = views::series::split(key);
                    u32::try_from(slot).is_ok_and(|s| !live.contains(&s))
                })
                .collect();
            for key in gone {
                self.out.gone(key);
            }
            for slot in live {
                self.emit_slot(slot);
            }
            return;
        }

        let slots: BTreeSet<u32> = ids.iter().flat_map(|&id| self.holding.slots_of_id(id)).chain(rekeyed).collect();
        for slot in slots {
            self.emit_slot(slot);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.rows.clear();
        self.stale = false;
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
