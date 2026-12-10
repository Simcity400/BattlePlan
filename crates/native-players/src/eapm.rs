use std::sync::Arc;

use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, LABELS, Lines, Look};
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Gain, Options, Population, Program, Read, Slice, Stepping, View};
use widget_data::model::Valid;
use widget_data::{Direction, Format};
use widget_models::table::TableModel;
use widget_models::time_chart::TimeChartModel;

use crate::apm::{ABSENT, APM, EAPM, ORDERS, PAUSED, PLAYED, SERIES_DECIMALS};

const READS: &[Read] = &[Read { dataset: &APM, params: &[] }, LABELS];
const GRAPH_READS: &[Read] = &[Read { dataset: &APM, params: &[] }, HOLDERS];

static LOOK: Look = Look { measure: "eAPM", format: Format::Integer, decimals: SERIES_DECIMALS, step: false, absent: ABSENT };

const HOURLY: &str = "Actions Per Minute Within Each Hour";

fn hourly(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::of(options, beside).unit(HOURLY)
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &hourly(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &hourly(options, beside), slice, model, gains, hour)
}

pub static GRAPH: View = View {
    kind: "eapm",
    view: "graph",
    title: "eAPM",
    group: "Overview",
    label: "Graph",
    family: Family::TimeChart,
    reads: GRAPH_READS,
    options: series::OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Figure(EAPM.key), Shown::Figure(ORDERS.key), Shown::Figure(PAUSED.key), Shown::Figure(PLAYED.key)],
    sort: Some((EAPM.key, Direction::Descending)),
    ranked: false,
    absent: "No player of this country was observed since the stretch's first hour.",
    missing: "The dataset holds no eAPM",
    empty: "No Player Commands",
    noun: None,
};

fn rates(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let named = series::label_state(&Arc::new(state.clone()), beside);
    table(&TABLE_LOOK, options, &named, population, beside, hour)
}

pub static TABLE: View = View {
    kind: "eapm",
    view: "table",
    title: "eAPM",
    group: "Overview",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[TOP, FOLLOW, COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(rates)),
};
