use std::sync::Arc;

use dataset::fold::{HOLDER_TABLES, Hour, In, Input, Seed};
use dataset::stream::{Kind, Reading, Stream, StreamDataset};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use game_model::resources::{DECIMALS, ResourceRow, balance};
use replay_data::rows::TableId;

use crate::sub_series::SubSeries;

pub const ABSENT: &str = "CountryResources holds no row of this resource for this country at this hour";
pub const NOT_RECORDED: &str = "The resource's figures after special projects or its production demand were not recorded at this hour";
pub const OUT_OF_RANGE: &str = "The recorded resource balance is out of range";

pub const NET: ColumnSpec = ColumnSpec::new("net", CellKind::Value, "Signed daily net units of the resource after special projects and production lines (recorded in hundred-thousandths)")
    .label("Net A Day")
    .unit("Units Per Day")
    .decimals(DECIMALS);

pub static RESOURCE_SERIES: Descriptor = Descriptor {
    name: "economy.resource-series",
    version: 1,
    title: "Resource balance over time",
    shape: Shape::Series,
    key: "(slot << 32) | resource: the holder's slot (the slot of world.holders' rows) and the resource's recorded id (ResourceDefinitions.id, the #id row of economy.resource-names)",
    columns: &[NET],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A net balance whose recorded operands are absent is not recorded with its reason; a resource without a row for the country is absent, never zero; the hour is dark while who holds each tag or CountryResources is not known",
};

const RESOURCES: Input = Input { table: TableId::CountryResources, columns: &["special_total", "production_demand"], keyed: false };

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &RESOURCE_SERIES,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], RESOURCES],
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(ResourceSeries(SubSeries::new(ABSENT, &RESOURCES, "Resources", net))),
};

fn net(rows: &In<'_>, row: u32, columns: &[usize]) -> Reading {
    let (Some(special_total), Some(production_demand)) = (rows.number(columns[0], row), rows.number(columns[1], row)) else { return Reading::Missing(Arc::from(NOT_RECORDED)) };
    let net = balance(ResourceRow { produced: 0, adjustment: 0, imported: 0, used: 0, special_total, production_demand, to_export: 0 }).net;
    i64::try_from(net).map_or_else(|_| Reading::Missing(Arc::from(OUT_OF_RANGE)), Reading::Value)
}

pub struct ResourceSeries(SubSeries);

impl Stream for ResourceSeries {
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
