use dataset::country_series::{CountrySeries, Key};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::{TableId, TerritoryTotalRow};
use views::{Family, Program, Read, View};
use widget_bars::Bind;

pub const ABSENT: &str = "TerritoryTotals holds no row for this country at this hour";

pub const STATES: ColumnSpec = ColumnSpec::new("states", CellKind::Value, "States the country controls").label("States controlled").unit("states");

pub static TERRITORY: Descriptor = Descriptor {
    name: "world.territory",
    version: 1,
    title: "Territory by country",
    shape: Shape::Series,
    key: "The country's holder slot, as the recording keys its territory totals (the slot of world.countries' TAG#slot rows, which give its name, colour and flag); the recording's whole-world row is not a country and is never shown",
    columns: &[STATES],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A count the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while TerritoryTotals is not complete",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &TERRITORY,
    inputs: &[Input { table: TableId::TerritoryTotals, columns: &["controlled_states"], keyed: false }],
    key: Key::Slot,
    value: "controlled_states",
    reasons: None,
    missing: "The count of states controlled was not recorded",
    absent: ABSENT,
    skip: &[TerritoryTotalRow::WORLD as u64],
};

pub static DATASET: StreamDataset = SERIES.dataset(|_, _| SERIES.open());

pub static RACE: View = View {
    kind: "territory",
    view: "race",
    title: "Territory",
    group: "World",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &TERRITORY, params: &[] }, views::series::LABELS],
    options: views::series::OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..views::common::countries(Bind::race(STATES.key), o) }),
};
