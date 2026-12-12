use std::sync::Arc;

use dataset::State;
use dataset::catalogue::PART;
use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, ParamSpec, Shape};
use replay_data::rows::TableId;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, View};
use widget_models::bars::{BarsModel, Bind, Parts};
use widget_data::model::{Cell, Table, Valid};

pub const DETAIL: &str = "naval:management";
pub const ABSENT: &str = "Navy figures were not recorded for this country at this hour";
pub const DECIMALS: u8 = 5;

pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "The chosen navy measure, ships or current hull strength (HP), counted for the chosen country: the one holding the fleet, or the one the fleet is assigned to; held in hundred-thousandths, so a ship count is whole").label("Ships").unit("Ships").decimals(DECIMALS);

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
    kind: OptionKind::Choice { choices: &[("ships", "Number Of Ships"), ("strength", "Current Hull Strength (HP)")], default: "ships" },
};

pub const OWNERSHIP: OptionSpec = OptionSpec {
    name: "ownership",
    label: "Count Fleets For",
    kind: OptionKind::Choice { choices: &[("roster", "Country Holding The Fleet"), ("logical", "Assigned Country")], default: "roster" },
};

pub static NAVY: Descriptor = Descriptor {
    name: "naval.navy-size",
    version: 1,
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
const SHIP: i64 = 100_000;

static PARTS: [[Part; 1]; 4] = [
    [Part::new("roster_ships", "The ship count was not recorded").scaled(SHIP, TOO_MANY)],
    [Part::new("roster_strength_raw", "The hull strength was not recorded")],
    [Part::new("logical_ships", "The ship count for the assigned country was not recorded").scaled(SHIP, TOO_MANY)],
    [Part::new("logical_strength_raw", "The hull strength for the assigned country was not recorded")],
];

fn chosen(measure: &str, ownership: &str) -> usize {
    usize::from(measure == "strength") + 2 * usize::from(ownership == "logical")
}

pub fn series_for(instance: &Instance) -> CountrySeries {
    let at = chosen(instance.params.get(MEASURE_PARAM.name).unwrap_or(MEASURE_PARAM.default), instance.params.get(OWNERSHIP_PARAM.name).unwrap_or(OWNERSHIP_PARAM.default));
    CountrySeries { parts: &PARTS[at], ..SERIES }
}

pub const SERIES: CountrySeries = CountrySeries { descriptor: &NAVY, inputs: INPUTS, key: Key::Slot, parts: &[Part::new("roster_ships", "The ship count was not recorded").scaled(SHIP, TOO_MANY)], holders_first: false, absent: ABSENT, skip: &[] };

pub static DATASET: StreamDataset = SERIES.dataset(|instance, _| series_for(instance).open());

pub const OPTIONS: &[OptionSpec] = &[MEASURE, OWNERSHIP, crate::navy_classes::GROUPING, TOP, FOLLOW, COUNTRIES, views::chart::LEGEND, views::chart::HIDDEN];
pub const PARAMS: &[(&str, Param)] = &[(MEASURE_PARAM.name, Param::Option(MEASURE.name)), (OWNERSHIP_PARAM.name, Param::Option(OWNERSHIP.name))];

pub struct Measured {
    pub label: &'static str,
    pub unit: &'static str,
}

pub fn measured(options: &Options) -> Measured {
    match options.choice(MEASURE.name) {
        "strength" => Measured { label: "Current Hull Strength (HP)", unit: "HP" },
        _ => Measured { label: "Number Of Ships", unit: "Ships" },
    }
}

fn race_bind(o: &Options) -> Bind {
    let m = measured(o);
    Bind { ranks: true, summed: true, detail: Some(Arc::from(DETAIL)), label: Some(Arc::from(m.label)), unit: Some(Arc::from(m.unit)), ..views::common::countries(Bind::race_with_parts(SHIPS.key, Parts::Prefix(PART.into())), o) }
}

fn with_classes(table: &Table, beside: &Beside<'_>) -> Table {
    let Some(Side::Read(classes)) = beside.of(&crate::navy_classes::NAVY_CLASSES) else { return table.clone() };
    if classes.missing.is_some() {
        return table.clone();
    }
    let parts: Vec<usize> = classes.table.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(PART) && c.key.len() > PART.len()).map(|(i, _)| i).collect();
    let mut columns = table.columns().to_vec();
    columns.extend(parts.iter().map(|&i| classes.table.columns()[i].clone()));
    let mut merged = Table::new(columns);
    for row in table.rows() {
        let theirs = classes.table.row(&row.key);
        let mut cells = row.cells.to_vec();
        cells.extend(parts.iter().map(|&i| theirs.map_or(Cell::Empty, |r| r.cells[i].clone())));
        if merged.push(row.key.clone(), cells).is_err() {
            return table.clone();
        }
    }
    merged
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let population = widget_models::bars::Population { refused: population.refused.clone(), unplaced: population.unplaced, breakdown: population.breakdown.clone() };
    widget_models::bars::project_population(&views::common::followed(race_bind(options), options, beside), &with_classes(&state.table, beside), &population, hour).map_err(views::not_built)
}

const RACE_PARAMS: &[(&str, Param)] = &[PARAMS[0], PARAMS[1], (crate::navy_classes::GROUPING_PARAM.name, Param::Option(crate::navy_classes::GROUPING.name))];

pub static RACE: View = View {
    kind: "navy-size",
    view: "race",
    title: "Navy Size",
    group: "Naval",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &NAVY, params: PARAMS }, views::series::LABELS, Read { dataset: &crate::navy_classes::NAVY_CLASSES, params: RACE_PARAMS }],
    options: OPTIONS,
    choose: None,
    program: Program::BarsAt(race),
};
