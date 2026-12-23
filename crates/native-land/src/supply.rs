use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;

pub(crate) const NO_SUPPLY_PART: u32 = 0;
pub(crate) const STRAINED_PART: u32 = 1;
pub(crate) const IN_SUPPLY_PART: u32 = 2;

pub const ABSENT: &str = "Supply was not recorded for this country at this hour";
const NEGATIVE_COUNT: &str = "Recorded supply division count is negative at this hour";

pub(crate) const NO_SUPPLY_COL: ColumnSpec = ColumnSpec::new(
    "no-supply",
    CellKind::Value,
    "Divisions without supply counted for the country at this hour",
)
.label("No Supply")
.unit("Divisions");

pub(crate) const STRAINED_COL: ColumnSpec = ColumnSpec::new(
    "strained",
    CellKind::Value,
    "Divisions with strained supply counted for the country at this hour",
)
.label("Strained")
.unit("Divisions");

pub(crate) const IN_SUPPLY_COL: ColumnSpec = ColumnSpec::new(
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

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open(), |_| SERIES);

fn count(value: i64) -> Result<i64, &'static str> {
    if value < 0 { Err(NEGATIVE_COUNT) } else { Ok(value) }
}
