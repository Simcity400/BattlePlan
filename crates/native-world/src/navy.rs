use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, ParamSpec, Shape};
use replay_data::rows::TableId;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View};
use widget_bars::Bind;

pub const ABSENT: &str = "NavyTotals holds no row for this country at this hour";
pub const DECIMALS: u8 = 5;

pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "The chosen navy measure, ships or current hull strength (HP), counted for the chosen country: the one holding the fleet, or the one the fleet is assigned to; held in hundred-thousandths, so a ship count is whole").label("Ships").unit("ships").decimals(DECIMALS);

pub const MEASURE_PARAM: ParamSpec = ParamSpec {
    name: "measure",
    choices: &["ships", "strength"],
    default: "ships",
    meaning: "Which navy measure to read: the number of ships or their current hull strength (HP)",
};

pub const OWNERSHIP_PARAM: ParamSpec = ParamSpec {
    name: "ownership",
    choices: &["roster", "logical"],
    default: "roster",
    meaning: "Which country a fleet counts for: the country holding it or the country it is assigned to",
};

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: "Measure",
    kind: OptionKind::Choice { choices: &[("ships", "Number of ships"), ("strength", "Current hull strength (HP)")], default: "ships" },
};

pub const OWNERSHIP: OptionSpec = OptionSpec {
    name: "ownership",
    label: "Count fleets for",
    kind: OptionKind::Choice { choices: &[("roster", "Country holding the fleet"), ("logical", "Assigned country")], default: "roster" },
};

pub static NAVY: Descriptor = Descriptor {
    name: "naval.navy-size",
    version: 2,
    title: "Navy size by country",
    shape: Shape::Series,
    key: "The country's holder slot, as the recording keys its navy totals (the slot of world.countries' TAG#slot rows, which give its name, colour and flag)",
    columns: &[SHIPS],
    cadence: Cadence::Hourly,
    content: false,
    params: &[MEASURE_PARAM, OWNERSHIP_PARAM],
    missing: "A count the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while NavyTotals is not complete",
};

const COLUMNS: [&str; 4] = ["roster_ships", "roster_strength_raw", "logical_ships", "logical_strength_raw"];
const INPUTS: &[Input] = &[Input { table: TableId::NavyTotals, columns: &COLUMNS, keyed: false }];
const TOO_MANY: &str = "The ship count is too large to show";

fn scaled(ships: i64) -> Result<i64, &'static str> {
    ships.checked_mul(100_000).ok_or(TOO_MANY)
}

static PARTS: [[Part; 1]; 4] = [
    [Part::new("roster_ships", "The ship count was not recorded").map(scaled)],
    [Part::new("roster_strength_raw", "The hull strength was not recorded")],
    [Part::new("logical_ships", "The ship count for the assigned country was not recorded").map(scaled)],
    [Part::new("logical_strength_raw", "The hull strength for the assigned country was not recorded")],
];

fn chosen(measure: &str, ownership: &str) -> usize {
    usize::from(measure == "strength") + 2 * usize::from(ownership == "logical")
}

pub fn series_for(instance: &Instance) -> CountrySeries {
    let at = chosen(instance.params.get(MEASURE_PARAM.name).unwrap_or(MEASURE_PARAM.default), instance.params.get(OWNERSHIP_PARAM.name).unwrap_or(OWNERSHIP_PARAM.default));
    CountrySeries { parts: &PARTS[at], ..SERIES }
}

pub const SERIES: CountrySeries = CountrySeries { descriptor: &NAVY, inputs: INPUTS, key: Key::Slot, parts: &[Part::new("roster_ships", "The ship count was not recorded").map(scaled)], holders_first: false, absent: ABSENT, skip: &[] };

pub static DATASET: StreamDataset = SERIES.dataset(|instance, _| series_for(instance).open());

pub const OPTIONS: &[OptionSpec] = &[MEASURE, OWNERSHIP, TOP, FOLLOW, COUNTRIES];
pub const PARAMS: &[(&str, Param)] = &[(MEASURE_PARAM.name, Param::Option(MEASURE.name)), (OWNERSHIP_PARAM.name, Param::Option(OWNERSHIP.name))];

pub struct Measured {
    pub label: &'static str,
    pub unit: &'static str,
}

pub fn measured(options: &Options) -> Measured {
    match options.choice(MEASURE.name) {
        "strength" => Measured { label: "Current hull strength (HP)", unit: "HP" },
        _ => Measured { label: "Number of ships", unit: "ships" },
    }
}

fn race(o: &Options) -> Bind {
    let m = measured(o);
    Bind { ranks: true, label: Some(Arc::from(m.label)), unit: Some(Arc::from(m.unit)), ..views::common::countries(Bind::race(SHIPS.key), o) }
}

pub static RACE: View = View {
    kind: "navy-size",
    view: "race",
    title: "Navy size",
    group: "Naval",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &NAVY, params: PARAMS }, views::series::LABELS],
    options: OPTIONS,
    choose: None,
    program: Program::Bars(race),
};
