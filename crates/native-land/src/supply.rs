use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;
use views::series::part_key;

pub const NO_SUPPLY_PART: u32 = 0;
pub const STRAINED_PART: u32 = 1;
pub const IN_SUPPLY_PART: u32 = 2;

pub const ABSENT: &str = "SupplyHealth holds no row for this country at this hour";
const NEGATIVE_COUNT: &str = "Recorded supply division count is negative at this hour";

pub const NO_SUPPLY_COL: ColumnSpec = ColumnSpec::new(
    "no-supply",
    CellKind::Value,
    "Divisions without supply counted for the country at this hour",
)
.label("No Supply")
.unit("Divisions");

pub const STRAINED_COL: ColumnSpec = ColumnSpec::new(
    "strained",
    CellKind::Value,
    "Divisions with strained supply counted for the country at this hour",
)
.label("Strained")
.unit("Divisions");

pub const IN_SUPPLY_COL: ColumnSpec = ColumnSpec::new(
    "in-supply",
    CellKind::Value,
    "Divisions in supply counted for the country at this hour",
)
.label("In Supply")
.unit("Divisions");

pub static SUPPLY: Descriptor = Descriptor {
    name: "land.supply",
    version: 1,
    title: "Division supply health by country",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the supply band (0 no supply, 1 strained, 2 in supply)",
    columns: &[NO_SUPPLY_COL, STRAINED_COL, IN_SUPPLY_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A supply-band count the recording does not hold or that is negative is not recorded with its reason; a country without a SupplyHealth row is absent from the hour, never zero; the hour is dark while SupplyHealth is not complete",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &SUPPLY,
    inputs: &[Input { table: TableId::SupplyHealth, columns: &["no_supply", "strained", "in_supply"], keyed: false }],
    key: Key::Slot,
    parts: &[
        Part::new("no_supply", "Divisions without supply were not recorded").map(count),
        Part::new("strained", "Strained divisions were not recorded").map(count),
        Part::new("in_supply", "In-supply divisions were not recorded").map(count),
    ],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &SUPPLY,
    inputs: SERIES.inputs,
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(Supply::new()),
};

fn parts(slot: u64) -> [u64; 3] {
    [
        part_key(slot, NO_SUPPLY_PART),
        part_key(slot, STRAINED_PART),
        part_key(slot, IN_SUPPLY_PART),
    ]
}

fn count(value: i64) -> Result<i64, &'static str> {
    if value < 0 { Err(NEGATIVE_COUNT) } else { Ok(value) }
}

pub struct Supply {
    out: SeriesOut,
    no_supply: usize,
    strained: usize,
    in_supply: usize,
}

impl Default for Supply {
    fn default() -> Self {
        Self::new()
    }
}

impl Supply {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            no_supply: fold::column(TableId::SupplyHealth, "no_supply"),
            strained: fold::column(TableId::SupplyHealth, "strained"),
            in_supply: fold::column(TableId::SupplyHealth, "in_supply"),
        }
    }

    fn set_row(&mut self, rows: &In<'_>, row: u32, key: u128) {
        let [no_supply_k, strained_k, in_supply_k] = parts(u64::from(key as u32));
        let [no_supply, strained, in_supply] = SERIES.parts else { unreachable!("supply charts three parts") };
        self.out.set(no_supply_k, no_supply.reading(rows.number(self.no_supply, row), || None));
        self.out.set(strained_k, strained.reading(rows.number(self.strained, row), || None));
        self.out.set(in_supply_k, in_supply.reading(rows.number(self.in_supply, row), || None));
    }

    fn gone_slot(&mut self, slot: u64) {
        for key in parts(slot) {
            self.out.gone(key);
        }
    }
}

impl Stream for Supply {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rows = at.input(0);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(rows.refusal(TableId::SupplyHealth))));
            return;
        }
        if self.out.lit() || rows.whole {
            let listed = rows.rows();
            let present: BTreeSet<u64> = listed.iter().flat_map(|&(_, key)| parts(u64::from(key as u32))).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.out.gone(key);
            }
            for (row, key) in listed {
                self.set_row(&rows, row, key);
            }
            return;
        }
        for &(_, key) in rows.deleted() {
            self.gone_slot(u64::from(key as u32));
        }
        for (row, key) in rows.touched() {
            self.set_row(&rows, row, key);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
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
