use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;
use views::series::part_key;

pub const ABSENT: &str = "The country occupies no state with active resistance at this hour";
pub const UNRECORDED: &str = "The average resistance was not recorded at this hour";
pub const SATURATED: &str = "The average resistance cannot be given: the recorded sum of resistance is saturated";
pub const COMPLIANCE_UNRECORDED: &str = "The average compliance was not recorded at this hour";
pub const COMPLIANCE_SATURATED: &str = "The average compliance cannot be given: the recorded sum of compliance is saturated";

pub const RESISTANCE: ColumnSpec = ColumnSpec::new("resistance", CellKind::Value, "The average resistance over the states the country occupies with active resistance, in percent: the recorded sum of their resistance divided by their number, truncated toward zero as the game does; the recording holds hundred-thousandths of a percent")
    .label("Average resistance")
    .unit("%")
    .decimals(5);

pub const COMPLIANCE: ColumnSpec = ColumnSpec::new("compliance", CellKind::Value, "The average compliance over the same states, in percent: the recorded sum of their compliance divided by their number, truncated toward zero; the recording holds hundred-thousandths of a percent")
    .label("Average compliance")
    .unit("%")
    .decimals(5);

pub const RESISTED: u32 = 0;
pub const COMPLIED: u32 = 1;

pub static OCCUPIERS: Descriptor = Descriptor {
    name: "wars.occupiers",
    version: 2,
    title: "Average resistance and compliance by occupier",
    shape: Shape::Series,
    key: "(slot << 32) | part: the occupier's holder slot (the slot of world.countries' TAG#slot rows, which give its name, colour and flag) and the part, which is the index of its column (0 resistance, 1 compliance)",
    columns: &[RESISTANCE, COMPLIANCE],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An average the recording does not hold (a sum or count not recorded) is not recorded; a country that occupies no state with active resistance is absent from the hour, never zero; the hour is dark while OccupierTotals is not complete",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &OCCUPIERS,
    inputs: &[Input { table: TableId::OccupierTotals, columns: &["resistance_sum", "compliance_sum", "states"], keyed: false }],
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(Occupiers::new()),
};

pub fn reading(sum: Option<i64>, states: Option<i64>, unrecorded: &str, saturated: &str) -> Option<Reading> {
    match (sum, states) {
        (Some(_), Some(states)) if states <= 0 => None,
        (Some(sum), Some(states)) => Some(match game_model::occupation::mean(sum, states) {
            Some(mean) => Reading::Value(mean),
            None => Reading::Missing(Arc::from(saturated)),
        }),
        _ => Some(Reading::Missing(Arc::from(unrecorded))),
    }
}

fn slot(key: u128) -> u64 {
    u64::from((key >> 32) as u32)
}

fn parts(slot: u64) -> [u64; 2] {
    [part_key(slot, RESISTED), part_key(slot, COMPLIED)]
}

pub struct Occupiers {
    out: SeriesOut,
    sum: usize,
    compliance: usize,
    states: usize,
}

impl Default for Occupiers {
    fn default() -> Self {
        Self::new()
    }
}

impl Occupiers {
    pub fn new() -> Self {
        Self { out: SeriesOut::new(ABSENT), sum: fold::column(TableId::OccupierTotals, "resistance_sum"), compliance: fold::column(TableId::OccupierTotals, "compliance_sum"), states: fold::column(TableId::OccupierTotals, "states") }
    }

    fn set(&mut self, rows: &In<'_>, row: u32, key: u128) {
        let states = rows.number(self.states, row);
        let [resisted, complied] = parts(slot(key));
        for (part, read) in [(resisted, reading(rows.number(self.sum, row), states, UNRECORDED, SATURATED)), (complied, reading(rows.number(self.compliance, row), states, COMPLIANCE_UNRECORDED, COMPLIANCE_SATURATED))] {
            match read {
                Some(reading) => self.out.set(part, reading),
                None => self.out.gone(part),
            }
        }
    }

    fn gone(&mut self, slot: u64) {
        for part in parts(slot) {
            self.out.gone(part);
        }
    }
}

impl Stream for Occupiers {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rows = at.input(0);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(rows.refusal(TableId::OccupierTotals))));
            return;
        }
        if self.out.lit() || rows.whole {
            let listed = rows.rows();
            let present: BTreeSet<u64> = listed.iter().flat_map(|&(_, key)| parts(slot(key))).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.out.gone(key);
            }
            for (row, key) in listed {
                self.set(&rows, row, key);
            }
            return;
        }
        for &(_, key) in rows.deleted() {
            self.gone(slot(key));
        }
        for (row, key) in rows.touched() {
            self.set(&rows, row, key);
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
