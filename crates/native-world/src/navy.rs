use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;
use views::{Family, Program, Read, View};
use widget_bars::Bind;

pub const DETAIL: &str = "naval:management";
pub const ABSENT: &str = "NavyTotals holds no row for this country at this hour";

pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "Ships counted for the country holding the fleet they serve in").label("Ships").unit("ships");

pub static NAVY: Descriptor = Descriptor {
    name: "naval.navy-size",
    version: 1,
    title: "Navy size by country",
    shape: Shape::Series,
    key: "The country's holder slot, as the recording keys its navy totals (the slot of world.countries' TAG#slot rows, which give its name, colour and flag)",
    columns: &[SHIPS],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A count the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while NavyTotals is not complete",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &NAVY,
    inputs: &[Input { table: TableId::NavyTotals, columns: &["roster_ships"], keyed: false }],
    key: Key::Slot,
    parts: &[Part::new("roster_ships", "The ship count was not recorded")],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open());

pub static RACE: View = View {
    kind: "navy-size",
    view: "race",
    title: "Navy size",
    group: "Naval",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &NAVY, params: &[] }, views::series::LABELS],
    options: views::series::OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, detail: Some(std::sync::Arc::from(DETAIL)), ..views::common::countries(Bind::race(SHIPS.key), o) }),
};
