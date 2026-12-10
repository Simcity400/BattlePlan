use std::sync::Arc;

use dataset::fold::{HOLDER_TABLES, Hour, In, Input, Seed};
use dataset::stream::{Kind, Reading, Stream, StreamDataset};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;

use crate::sub_series::SubSeries;

pub const SHARE_DECIMALS: u8 = 4;
pub const ABSENT: &str = "The branch has no share of fuel received at this hour: it requested none, or CountryFuelConsumers holds no row of it for this country";
pub const NOT_RECORDED: &str = "The fuel this branch requested or received was not recorded at this hour";
pub const NO_REQUEST: &str = "This branch requested no fuel at this hour, so it has no share received";
const OUT_OF_RANGE: &str = "The recorded fuel share is out of range";

pub const SHARE: ColumnSpec = ColumnSpec::new("received-share", CellKind::Value, "The share of the fuel the branch requested that it received, in percent: received times a million over requested, rounded toward zero, as four decimals of a percent")
    .label("Received Share")
    .unit("%")
    .decimals(SHARE_DECIMALS);

pub static FUEL_BRANCHES: Descriptor = Descriptor {
    name: "economy.fuel-branches",
    version: 2,
    title: "Fuel received by branch over time",
    shape: Shape::Series,
    key: "(slot << 32) | branch: the holder's slot (the slot of world.holders' rows) and the branch's consumer index (the branch#index row of economy.fuel-consumers)",
    columns: &[SHARE],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A branch whose request or receipt is not recorded is not recorded with its reason; a branch that requested no fuel has no share to receive, and like a branch without a row it is absent, never zero; the hour is dark while who holds each tag or CountryFuelConsumers is not known",
};

pub const CONSUMERS: Input = Input { table: TableId::CountryFuelConsumers, columns: &["requested_raw", "received_raw"], keyed: false };

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &FUEL_BRANCHES,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], CONSUMERS],
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(FuelBranches(SubSeries::new(ABSENT, &CONSUMERS, "Fuel consumers", share))),
};

pub fn received_share(requested: i64, received: i64) -> Result<i64, &'static str> {
    if requested <= 0 {
        return Err(NO_REQUEST);
    }
    i64::try_from(i128::from(received) * 1_000_000 / i128::from(requested)).map_err(|_| OUT_OF_RANGE)
}

fn share(rows: &In<'_>, row: u32, columns: &[usize]) -> Option<Reading> {
    let (Some(requested), Some(received)) = (rows.number(columns[0], row), rows.number(columns[1], row)) else { return Some(Reading::Missing(Arc::from(NOT_RECORDED))) };
    match received_share(requested, received) {
        Ok(share) => Some(Reading::Value(share)),
        Err(NO_REQUEST) => None,
        Err(why) => Some(Reading::Missing(Arc::from(why))),
    }
}

pub struct FuelBranches(SubSeries);

impl Stream for FuelBranches {
    fn hour(&mut self, at: &Hour<'_>) {
        self.0.hour(at);
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.0.gap(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.0.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.0.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.0.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.0.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.0.changed(out)
    }
}
