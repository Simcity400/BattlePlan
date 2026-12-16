use std::sync::Arc;

use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, LABELS, Lines, Look};
use views::table::{Shown, TableLook};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Slice, Stepping, View};
use widget_data::model::Valid;
use widget_data::{Direction, Format};
use widget_models::table::TableModel;
use widget_models::time_chart::TimeChartModel;

use crate::apm::{ABSENT, APM, AXIS_PARAM, EAPM, ORDERS, PAUSED, PAUSED_PARAM, PLAYED, PLAYER, PLAYER_APM, SERIES_DECIMALS};

pub const TIME: OptionSpec = OptionSpec { name: "time", label: "Time", kind: OptionKind::Choice { choices: &[("real", "Real Time"), ("game", "Game Time")], default: "real" } };
pub const INCLUDE_PAUSED: OptionSpec = OptionSpec { name: "includePaused", label: "Include Paused", kind: OptionKind::Toggle { default: false } };

const COUNTED: Param = Param::Toggle { option: INCLUDE_PAUSED.name, on: "counted", off: "left-out" };
const READS: &[Read] = &[Read { dataset: &APM, params: &[(PAUSED_PARAM.name, COUNTED)] }, LABELS];
const GRAPH_READS: &[Read] = &[Read { dataset: &APM, params: &[(PAUSED_PARAM.name, COUNTED), (AXIS_PARAM.name, Param::Option(TIME.name))] }, HOLDERS];
const PLAYER_READS: &[Read] = &[Read { dataset: &PLAYER_APM, params: &[(PAUSED_PARAM.name, COUNTED)] }, LABELS];

fn included(options: &Options) -> bool {
    options.toggle(INCLUDE_PAUSED.name)
}

static LOOK: Look = Look { measure: "eAPM", format: Format::Integer, decimals: SERIES_DECIMALS, step: false, absent: ABSENT };
static LOOK_PAUSED: Look = Look { measure: "APM", format: Format::Integer, decimals: SERIES_DECIMALS, step: false, absent: ABSENT };

fn look(options: &Options) -> &'static Look {
    if included(options) { &LOOK_PAUSED } else { &LOOK }
}

pub const LAST_MINUTE: &str = "Rate Over The Last Minute Of Play";
pub const EACH_HOUR: &str = "Each Game Hour's Own Rate";
pub const SINCE_START: &str = "Since This History Began";

fn statistic(options: &Options) -> &'static str {
    look(options).measure
}

pub fn graph_basis(options: &Options) -> String {
    let basis = if options.choice(TIME.name) == "game" { EACH_HOUR } else { LAST_MINUTE };
    format!("{} \u{b7} {basis}", statistic(options))
}

pub fn table_basis(options: &Options) -> String {
    format!("{} {SINCE_START}", statistic(options))
}

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::of(options, beside).unit(&graph_basis(options))
}

fn said<'a>(options: &Options, basis: &'a str) -> views::table::Said<'a> {
    const PAUSED_LABELS: &[(&str, &str)] = &[(EAPM.key, "APM")];
    views::table::Said { basis, labels: if included(options) { PAUSED_LABELS } else { &[] } }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(look(options), &lines(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(look(options), &lines(options, beside), slice, model, gains, hour)
}

pub static GRAPH: View = View {
    kind: "eapm",
    view: "graph",
    title: "eAPM",
    group: "Overview",
    label: "Graph",
    family: Family::TimeChart,
    reads: GRAPH_READS,
    options: &[TOP, FOLLOW, COUNTRIES, TIME, INCLUDE_PAUSED],
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Figure(EAPM.key), Shown::Figure(ORDERS.key), Shown::Figure(PAUSED.key), Shown::Figure(PLAYED.key)],
    sort: Some((EAPM.key, Direction::Descending)),
    ranked: false,
    absent: "No player of this country was seen since this history's first hour.",
    missing: "The dataset holds no eAPM",
    empty: "No Player Commands",
    noun: None,
    words: &[],
    tones: &[],
    every_bar: false,
};


fn rates(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let named = series::label_state(&Arc::new(state.clone()), beside);
    let basis = table_basis(options);
    views::table::said(&TABLE_LOOK, said(options, &basis), options, &named, population, beside, hour)
}

pub static TABLE: View = View {
    kind: "eapm",
    view: "table",
    title: "eAPM",
    group: "Overview",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[TOP, FOLLOW, COUNTRIES, INCLUDE_PAUSED],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(rates)),
};

const PLAYER_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Identity(&Shown::Text(PLAYER.key)), Shown::Figure(EAPM.key), Shown::Figure(ORDERS.key), Shown::Figure(PAUSED.key), Shown::Figure(PLAYED.key)],
    sort: Some((EAPM.key, Direction::Descending)),
    ranked: false,
    absent: "This player was not seen since this history's first hour.",
    missing: "The dataset holds no eAPM by player",
    empty: "No Player Commands",
    noun: Some(("Player", "Players")),
    words: &[],
    tones: &[],
    every_bar: false,
};


fn players(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let named = series::label_state(&Arc::new(state.clone()), beside);
    let basis = table_basis(options);
    views::table::said(&PLAYER_LOOK, said(options, &basis), options, &named, population, beside, hour)
}

pub static PLAYERS: View = View {
    kind: "eapm",
    view: "players",
    title: "eAPM",
    group: "Overview",
    label: "Players",
    family: Family::Table,
    reads: PLAYER_READS,
    options: &[TOP, INCLUDE_PAUSED],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(players)),
};
