use std::sync::Arc;

use dataset::fold::{HOLDER_TABLES, In, Input, Seed};
use dataset::stream::{Kind, Reading, StreamDataset};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use game_model::resources::{ResourceRow, screen};
use replay_data::rows::TableId;

use crate::sub_series::SubSeries;

pub const ABSENT: &str = "This resource was not recorded for this country at this hour";
pub const NOT_RECORDED: &str = "The resource's figures after special projects or its production demand were not recorded at this hour";

pub const NET: ColumnSpec = ColumnSpec::new("net", CellKind::Value, "Signed whole units a day the game shows as the resource's balance: special_total plus production_demand, rounded half away from zero")
    .label("Net")
    .unit("Units Per Day");

pub static RESOURCE_SERIES: Descriptor = Descriptor {
    name: "economy.resource-series",
    version: 2,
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
    open: |_, _| Box::new(SubSeries::new(ABSENT, &RESOURCES, "Resources", net)),
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::Local, dataset::form::Served::Windows)),
};

fn net(rows: &In<'_>, row: u32, columns: &[usize]) -> Option<Reading> {
    let (Some(special_total), Some(production_demand)) = (rows.number(columns[0], row), rows.number(columns[1], row)) else { return Some(Reading::Missing(Arc::from(NOT_RECORDED))) };
    Some(Reading::Value(screen(ResourceRow { produced: 0, adjustment: 0, imported: 0, used: 0, special_total, production_demand, to_export: 0 }, 0).net))
}
