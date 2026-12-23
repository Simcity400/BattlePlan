use dataset::country_series::{CountrySeries, Key, Part, Reasons};
use dataset::fold::{HOLDER_TABLES, Input};
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::{CountryGameScoreRow, TableId};

pub const ABSENT: &str = "Game scores were not recorded for this country at this hour";

pub(crate) const PART_TOTAL: u32 = 0;
pub(crate) const PART_ARMY: u32 = 1;
pub(crate) const PART_NAVY: u32 = 2;
pub(crate) const PART_AIR: u32 = 3;
pub(crate) const PART_INDUSTRY: u32 = 4;
pub(crate) const PART_LAND: u32 = 5;

const fn part_col(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).unit("Points").decimals(5)
}

pub const PARTS: [ColumnSpec; 6] = [
    part_col("total", "Total Score", "The country's total game score in points; the recording holds hundred-thousandths of a point"),
    part_col("army", "Army", "The country's army game score in points; the recording holds hundred-thousandths of a point"),
    part_col("navy", "Navy", "The country's navy game score in points; the recording holds hundred-thousandths of a point"),
    part_col("air", "Air", "The country's air game score in points; the recording holds hundred-thousandths of a point"),
    part_col("industry", "Industry", "The country's industry game score in points; the recording holds hundred-thousandths of a point"),
    part_col("land", "Land", "The country's land game score in points; the recording holds hundred-thousandths of a point"),
];

pub const TOTAL: ColumnSpec = PARTS[0];

const FIELDS: [&str; 12] = ["total", "army", "navy", "air", "industry", "land", "total_reason", "army_reason", "navy_reason", "air_reason", "industry_reason", "land_reason"];
const fn part(value: &'static str, reason: &'static str, missing: &'static str) -> Part {
    Part::new(value, missing).reasons(Reasons { column: reason, texts: &CountryGameScoreRow::REASONS })
}

pub static SCORE: Descriptor = Descriptor {
    name: "world.score",
    version: 1,
    title: "Game score by country",
    shape: Shape::Series,
    key: "Composite (slot << 32) | part where slot holds the country's id (matching world.countries' TAG#slot rows) and part is 0 total, 1 army, 2 navy, 3 air, 4 industry, 5 land; a score whose id no slot holds is not shown",
    columns: &PARTS,
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A score the recording does not hold is not recorded with the recording's reason; a country without a row is absent from the hour, never zero; the hour is dark while CountryGameScores is incomplete or who holds each tag is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &SCORE,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryGameScores, columns: &FIELDS, keyed: false }],
    key: Key::Object,
    parts: &[
        part("total", "total_reason", "The total score was not recorded"),
        part("army", "army_reason", "The army score was not recorded"),
        part("navy", "navy_reason", "The navy score was not recorded"),
        part("air", "air_reason", "The air score was not recorded"),
        part("industry", "industry_reason", "The industry score was not recorded"),
        part("land", "land_reason", "The land score was not recorded"),
    ],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open(), |_| SERIES);
