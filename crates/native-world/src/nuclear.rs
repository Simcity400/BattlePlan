use std::sync::Arc;

use dataset::catalogue::PART;
use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::{HOLDER_TABLES, Input};
use dataset::rows::reason;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, State};
use replay_data::rows::TableId;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::bars::{BarsModel, Bind, Parts};
use widget_data::Value;
use widget_data::body::Empty;
use widget_data::model::{Cell, Table, Valid};

use crate::nuclear_types::NUCLEAR_TYPES;

pub const ABSENT: &str = "Nuclear weapons were not recorded for this country at this hour";

pub const NUKES: ColumnSpec = ColumnSpec::new("nukes", CellKind::Value, "Nuclear weapons the country holds").label("Nuclear Weapons").unit("Nukes");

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

pub const SHOW_TYPES: OptionSpec = OptionSpec { name: "split", label: "Show Weapon Types", kind: OptionKind::Toggle { default: true } };
const RACE_OPTIONS: &[OptionSpec] = &[SHOW_TYPES, TOP, FOLLOW, COUNTRIES, views::chart::legend_with(SHOW_TYPES.name), views::chart::HIDDEN];
const NO_TYPES: &str = "The weapon types of this stockpile were not recorded at this hour";

fn with_types(totals: &Table, types: &State) -> Table {
    let parts: Vec<usize> = (0..types.table.columns().len()).filter(|&c| types.table.columns()[c].key.starts_with(PART)).collect();
    let mut columns = totals.columns().to_vec();
    columns.extend(parts.iter().map(|&c| types.table.columns()[c].clone()));
    let mut joined = Table::new(columns);
    let unread = Cell::Value(Value::NotRecorded(reason(types.missing.as_deref().unwrap_or(NO_TYPES))));
    for row in totals.rows() {
        let typed = types.table.position(&row.key).filter(|_| types.missing.is_none());
        let mut cells = row.cells.to_vec();
        cells.extend(parts.iter().map(|&c| typed.map_or_else(|| unread.clone(), |at| types.table.cell(at, c).clone())));
        let _ = joined.push(row.key.clone(), cells);
    }
    joined
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let types = match beside.of(&NUCLEAR_TYPES) {
        Some(Side::Read(types)) => Some(Arc::clone(types)),
        _ => None,
    };
    let split = types.is_some() && options.toggle(SHOW_TYPES.name);
    let base = if split { Bind::race_with_parts(NUKES.key, Parts::Prefix(Arc::from(PART))) } else { Bind::race(NUKES.key) };
    let held = state.table.column(NUKES.key).is_some_and(|at| (0..state.table.len()).any(|row| state.table.cell(row, at).value().and_then(Value::measured).is_none_or(|n| !n.is_zero())));
    let nothing = (options.countries(COUNTRIES.name).is_empty() && !held).then(|| Empty::because(&views::series::nothing_of(NUKES.label), &views::series::scope_on(options, &views::series::Labels::of(beside), hour)));
    let mut bind = Bind { ranks: true, summed: true, unit: NUKES.unit.map(Arc::from), nothing, ..views::common::countries(base, options) };
    let table = types.map_or_else(|| state.table.clone(), |types| with_types(&state.table, &types));
    if !split {
        bind.facts = table.columns().iter().filter(|c| c.key.starts_with(PART)).map(|c| Arc::clone(&c.key)).collect();
    }
    let Population { refused, unplaced, breakdown } = population.clone();
    widget_models::bars::project_population(&views::common::followed(bind, options, beside), &table, &widget_models::bars::Population { refused, unplaced, breakdown }, hour).map_err(views::not_built)
}

pub static RACE: View = View {
    kind: "nuclear-arsenal",
    view: "race",
    title: "Nuclear Arsenal",
    group: "Research",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &NUCLEAR, params: &[] }, views::series::LABELS, Read { dataset: &NUCLEAR_TYPES, params: &[] }],
    options: RACE_OPTIONS,
    choose: None,
    program: Program::BarsAt(race),
};
