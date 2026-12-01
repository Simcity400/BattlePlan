use dataset::country_series::{CountrySeries, Key, Reasons};
use dataset::fold::{HOLDER_TABLES, Input};
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::{CountryGameScoreRow, TableId};

pub const ABSENT: &str = "CountryGameScores holds no row for this country at this hour";

pub const TOTAL: ColumnSpec = ColumnSpec::new("total", CellKind::Value, "The country's total game score in points; the recording holds hundred-thousandths of a point").label("Total score").decimals(5);

pub static SCORE: Descriptor = Descriptor {
    name: "world.score",
    version: 3,
    title: "Game score by country",
    shape: Shape::Series,
    key: "The slot holding the country's id (the slot of world.countries' TAG#slot rows, which give its name, colour and flag); a score whose id no slot holds is not shown",
    columns: &[TOTAL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A score the recording does not hold is not recorded with the recording's reason; a country without a row is absent from the hour, never zero; the hour is dark while who holds each tag is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &SCORE,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryGameScores, columns: &["total", "total_reason"], keyed: false }],
    key: Key::Object,
    value: "total",
    reasons: Some(Reasons { column: "total_reason", texts: &CountryGameScoreRow::REASONS }),
    missing: "The total score was not recorded",
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open());
