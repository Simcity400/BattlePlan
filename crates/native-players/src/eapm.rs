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
pub const SINCE_START: &str = "Since The Stretch Began";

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

macro_rules! orders {
    () => {
        "Orders are the gameplay commands players give the game, such as moving units, starting production or picking a focus; clicks, selection and camera moves are not orders."
    };
}

macro_rules! left_out {
    () => {
        "Orders given while paused and time spent paused are left out; time is real time while the game runs unpaused. Turn on Include Paused for plain APM: every order, paused or not, over all real time present."
    };
}

macro_rules! counted_in {
    () => {
        "Orders given while paused count, and time is all real time present, paused or not. Turn off Include Paused for eAPM, which leaves out paused orders and paused time."
    };
}

macro_rules! axis {
    () => {
        "On the graph, Time picks real time, where each point is the rate over the last minute of play so the line reads the same at every game speed, or game time, where each point is one game hour's own rate."
    };
}

macro_rules! bound {
    () => {
        "Orders that cannot be confirmed as player gameplay orders are left out, and the figure is then shown as at least its value."
    };
}

const COUNTRY_HINTS: &[(&str, &str)] = &[
    (EAPM.key, concat!("Effective actions per minute: the country's orders per minute of play since the stretch began. ", orders!(), " ", left_out!(), " Co-op players on one country are added together and their time counts once. ", axis!(), " ", bound!())),
    (ORDERS.key, concat!("Orders the country's players gave while unpaused since the stretch began. ", orders!(), " ", bound!())),
    (PAUSED.key, "Orders the country's players gave while the game was paused. eAPM leaves them out; Include Paused counts them."),
    (PLAYED.key, "Real time the game ran unpaused while a player of this country was present, since the stretch began. Co-op players count once."),
];

const COUNTRY_HINTS_PAUSED: &[(&str, &str)] = &[
    (EAPM.key, concat!("Actions per minute: every order the country's players gave, paused or not, per minute a player was present since the stretch began. ", orders!(), " ", counted_in!(), " Co-op players on one country are added together and their time counts once. ", axis!(), " ", bound!())),
    (ORDERS.key, concat!("Every order the country's players gave since the stretch began, paused or not. ", orders!(), " ", bound!())),
    (PAUSED.key, "The orders among Actions given while the game was paused."),
    (PLAYED.key, "All recorded real time a player of this country was present since the stretch began, paused or not. Co-op players count once."),
];

const PLAYER_HINTS: &[(&str, &str)] = &[
    (PLAYER.key, "The player's in-game name. Co-op players on one country each have their own row."),
    (EAPM.key, concat!("Effective actions per minute: this player's orders per minute they played since the stretch began. ", orders!(), " ", left_out!(), " ", bound!())),
    (ORDERS.key, concat!("Orders this player gave while unpaused since the stretch began. ", orders!(), " ", bound!())),
    (PAUSED.key, "Orders this player gave while the game was paused. eAPM leaves them out; Include Paused counts them."),
    (PLAYED.key, "Real time the game ran unpaused while this player was present for the country, since the stretch began."),
];

const PLAYER_HINTS_PAUSED: &[(&str, &str)] = &[
    (PLAYER.key, "The player's in-game name. Co-op players on one country each have their own row."),
    (EAPM.key, concat!("Actions per minute: every order this player gave, paused or not, per minute they were present since the stretch began. ", orders!(), " ", counted_in!(), " ", bound!())),
    (ORDERS.key, concat!("Every order this player gave since the stretch began, paused or not. ", orders!(), " ", bound!())),
    (PAUSED.key, "The orders among Actions given while the game was paused."),
    (PLAYED.key, "All recorded real time this player was present for the country since the stretch began, paused or not."),
];

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Figure(EAPM.key), Shown::Figure(ORDERS.key), Shown::Figure(PAUSED.key), Shown::Figure(PLAYED.key)],
    sort: Some((EAPM.key, Direction::Descending)),
    ranked: false,
    absent: "No player of this country was observed since the stretch's first hour.",
    missing: "The dataset holds no eAPM",
    empty: "No Player Commands",
    hints: COUNTRY_HINTS,
    noun: None,
    words: &[],
    why: None,
};

const TABLE_LOOK_PAUSED: TableLook = TableLook { hints: COUNTRY_HINTS_PAUSED, ..TABLE_LOOK  };

fn rates(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let named = series::label_state(&Arc::new(state.clone()), beside);
    let basis = table_basis(options);
    views::table::said(if included(options) { &TABLE_LOOK_PAUSED } else { &TABLE_LOOK }, said(options, &basis), options, &named, population, beside, hour)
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
    absent: "This player was not observed since the stretch's first hour.",
    missing: "The dataset holds no eAPM by player",
    empty: "No Player Commands",
    hints: PLAYER_HINTS,
    noun: Some(("Player", "Players")),
    words: &[],
    why: None,
};

const PLAYER_LOOK_PAUSED: TableLook = TableLook { hints: PLAYER_HINTS_PAUSED, ..PLAYER_LOOK  };

fn players(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let named = series::label_state(&Arc::new(state.clone()), beside);
    let basis = table_basis(options);
    views::table::said(if included(options) { &PLAYER_LOOK_PAUSED } else { &PLAYER_LOOK }, said(options, &basis), options, &named, population, beside, hour)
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
