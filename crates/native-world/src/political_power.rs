use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::{HOLDER_TABLES, Input};
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;

pub const ABSENT: &str = "This country was not recorded at this hour";

pub const POINTS: ColumnSpec = ColumnSpec::new("points", CellKind::Value, "The country's political power in points; the recording holds hundred-thousandths of a point").label("Political Power").unit("Points").decimals(5);

pub static POLITICAL_POWER: Descriptor = Descriptor {
    name: "politics.political-power",
    version: 1,
    title: "Political power by country",
    shape: Shape::Series,
    key: "The slot holding the country's id (the slot of world.countries' TAG#slot rows, which give its name, colour and flag); a reading whose id no slot holds is not shown",
    columns: &[POINTS],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Political power the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while Countries is not complete or who holds each tag is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &POLITICAL_POWER,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::Countries, columns: &["political_power_raw"], keyed: false }],
    key: Key::Object,
    parts: &[Part::new("political_power_raw", "Political power was not recorded")],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open(), |_| SERIES);
