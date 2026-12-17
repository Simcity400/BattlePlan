use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, handover};
use replay_data::rows::TableId;
use views::series::part_key;

pub const ABSENT: &str = "The country occupies no state with active resistance at this hour";
pub const UNRECORDED: &str = "The average resistance was not recorded at this hour";
pub const SATURATED: &str = "The average resistance cannot be given: the recorded sum of resistance is saturated";
pub const COMPLIANCE_UNRECORDED: &str = "The average compliance was not recorded at this hour";
pub const COMPLIANCE_SATURATED: &str = "The average compliance cannot be given: the recorded sum of compliance is saturated";
pub const STATES_UNRECORDED: &str = "The number of states behind the averages was not recorded at this hour";

pub const RESISTANCE: ColumnSpec = ColumnSpec::new("resistance", CellKind::Value, "The average resistance over the states the country occupies with active resistance, in percent: the recorded sum of their resistance divided by their number, truncated toward zero as the game does; the recording holds hundred-thousandths of a percent")
    .label("Average Resistance")
    .unit("%")
    .decimals(5);

pub const COMPLIANCE: ColumnSpec = ColumnSpec::new("compliance", CellKind::Value, "The average compliance over the same states, in percent: the recorded sum of their compliance divided by their number, truncated toward zero; the recording holds hundred-thousandths of a percent")
    .label("Average Compliance")
    .unit("%")
    .decimals(5);

pub const STATES: ColumnSpec = ColumnSpec::new("states", CellKind::Value, "The number of states the averages are taken over: the states the country occupies with active resistance, as recorded").label("States");

pub const RESISTED: u32 = 0;
pub const COMPLIED: u32 = 1;
pub const HELD: u32 = 2;

pub static OCCUPIERS: Descriptor = Descriptor {
    name: "wars.occupiers",
    version: 2,
    title: "Average resistance and compliance by occupier",
    shape: Shape::Series,
    key: "(slot << 32) | part: the occupier's holder slot (the slot of world.countries' TAG#slot rows, which give its name, colour and flag) and the part, which is the index of its column (0 resistance, 1 compliance, 2 states)",
    columns: &[RESISTANCE, COMPLIANCE, STATES],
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
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::Local, dataset::form::Served::Windows)),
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

fn parts(slot: u64) -> [u64; 3] {
    [part_key(slot, RESISTED), part_key(slot, COMPLIED), part_key(slot, HELD)]
}

fn counted(states: Option<i64>) -> Option<Reading> {
    match states {
        Some(n) if n <= 0 => None,
        Some(n) => Some(Reading::Value(n)),
        None => Some(Reading::Missing(Arc::from(STATES_UNRECORDED))),
    }
}

type Cells = (Option<i64>, Option<i64>, Option<i64>);

pub struct Occupiers {
    out: SeriesOut,
    sum: usize,
    compliance: usize,
    states: usize,
    held: BTreeMap<u128, Cells>,
}

impl Default for Occupiers {
    fn default() -> Self {
        Self::new()
    }
}

impl Occupiers {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            sum: fold::column(TableId::OccupierTotals, "resistance_sum"),
            compliance: fold::column(TableId::OccupierTotals, "compliance_sum"),
            states: fold::column(TableId::OccupierTotals, "states"),
            held: BTreeMap::new(),
        }
    }

    fn cells(&self, rows: &In<'_>, row: u32) -> Cells {
        (rows.number(self.sum, row), rows.number(self.compliance, row), rows.number(self.states, row))
    }

    fn publish(&mut self, slot: u64) {
        let from = u128::from(slot) << 32;
        let Some(&(sum, compliance, states)) = self.held.range(from..from + (1 << 32)).next().map(|(_, cells)| cells) else {
            for part in parts(slot) {
                self.out.gone(part);
            }
            return;
        };
        let [resisted, complied, held] = parts(slot);
        for (part, read) in [(resisted, reading(sum, states, UNRECORDED, SATURATED)), (complied, reading(compliance, states, COMPLIANCE_UNRECORDED, COMPLIANCE_SATURATED)), (held, counted(states))] {
            match read {
                Some(reading) => self.out.set(part, reading),
                None => self.out.gone(part),
            }
        }
    }
}

impl Stream for Occupiers {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rows = at.input(0);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(rows.refusal())));
            return;
        }
        let mut slots = Vec::new();
        if self.out.lit() || (rows.whole && !rows.resumed) {
            let listed = rows.rows();
            slots.extend(listed.iter().map(|&(_, key)| slot(key)));
            self.held = listed.into_iter().map(|(row, key)| (key, self.cells(&rows, row))).collect();
            let present: BTreeSet<u64> = slots.iter().flat_map(|&slot| parts(slot)).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.out.gone(key);
            }
        } else {
            if rows.resumed {
                self.held = rows.rows().into_iter().map(|(row, key)| (key, self.cells(&rows, row))).collect();
            }
            for &(_, key) in rows.deleted() {
                self.held.remove(&key);
                for part in parts(slot(key)) {
                    self.out.gone(part);
                }
                slots.push(slot(key));
            }
            for (row, key) in rows.touched() {
                let cells = self.cells(&rows, row);
                self.held.insert(key, cells);
                slots.push(slot(key));
            }
        }
        let mut published = BTreeSet::new();
        let mut last: Vec<u64> = slots.into_iter().rev().filter(|&slot| published.insert(slot)).collect();
        last.reverse();
        for slot in last {
            self.publish(slot);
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::SERIES, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES])?;
        self.out.import(handover::SERIES, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::SERIES, out)
    }
}
