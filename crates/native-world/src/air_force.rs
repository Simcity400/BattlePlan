use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;
use views::{Family, Program, Read, View};
use widget_bars::Bind;

pub const ABSENT: &str = "AirForceTotals holds no row for this country at this hour";

pub const PLANES: ColumnSpec = ColumnSpec::new("planes", CellKind::Value, "Aircraft on the country's air roster, counted for the country that owns them").label("Aircraft").unit("aircraft");

pub static AIR_FORCE: Descriptor = Descriptor {
    name: "air.force-size",
    version: 1,
    title: "Air force size by country",
    shape: Shape::Series,
    key: "The country's holder slot, as the recording keys its air force totals (the slot of world.countries' TAG#slot rows, which give its name, colour and flag)",
    columns: &[PLANES],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A count the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while AirForceTotals is not complete",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &AIR_FORCE,
    inputs: &[Input { table: TableId::AirForceTotals, columns: &["roster_planes"], keyed: false }],
    key: Key::Slot,
    parts: &[Part::new("roster_planes", "The aircraft count was not recorded")],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open());

pub static RACE: View = View {
    kind: "air-force-size",
    view: "race",
    title: "Air force size",
    group: "Air",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &AIR_FORCE, params: &[] }, views::series::LABELS],
    options: views::series::OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..views::common::countries(Bind::race(PLANES.key), o) }),
};
