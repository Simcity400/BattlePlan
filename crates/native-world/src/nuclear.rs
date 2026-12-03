use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::{HOLDER_TABLES, Input};
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;
use views::{Family, Program, Read, View};
use widget_bars::Bind;

pub const ABSENT: &str = "CountryNukeTotals holds no row for this country at this hour";

pub const NUKES: ColumnSpec = ColumnSpec::new("nukes", CellKind::Value, "Nuclear weapons the country holds").label("Nuclear weapons").unit("nukes");

pub static NUCLEAR: Descriptor = Descriptor {
    name: "world.nuclear-arsenal",
    version: 1,
    title: "Nuclear arsenal by country",
    shape: Shape::Series,
    key: "The slot holding the country's id (the slot of world.countries' TAG#slot rows, which give its name, colour and flag); a count whose id no slot holds is not shown",
    columns: &[NUKES],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A count the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while CountryNukeTotals is not complete or who holds each tag is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &NUCLEAR,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryNukeTotals, columns: &["total"], keyed: false }],
    key: Key::Object,
    parts: &[Part::new("total", "The nuclear weapon count was not recorded")],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open());

pub static RACE: View = View {
    kind: "nuclear-arsenal",
    view: "race",
    title: "Nuclear arsenal",
    group: "Research",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &NUCLEAR, params: &[] }, views::series::LABELS],
    options: views::series::OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..views::common::countries(Bind::race(NUKES.key), o) }),
};
