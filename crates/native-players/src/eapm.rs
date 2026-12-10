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

use crate::apm::{ABSENT, APM, EAPM, ORDERS, PAUSED, PLAYED, PLAYER, PLAYER_APM, SERIES_DECIMALS};

const READS: &[Read] = &[Read { dataset: &APM, params: &[] }, LABELS];
const GRAPH_READS: &[Read] = &[Read { dataset: &APM, params: &[] }, HOLDERS];
const PLAYER_READS: &[Read] = &[Read { dataset: &PLAYER_APM, params: &[] }, LABELS];

static LOOK: Look = Look { measure: "eAPM", format: Format::Integer, decimals: SERIES_DECIMALS, step: false, absent: ABSENT };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::of(options, beside), slice, model, gains, hour)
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
    hints: COUNTRY_HINTS,
    noun: None,
};

macro_rules! counted {
    () => {
        "Orders are the gameplay commands players give the game, such as moving units, starting production or picking a focus; clicks, selection and camera moves are not orders."
    };
}

macro_rules! paused {
    () => {
        "Orders given while paused and time spent paused are left out. Time is real time while the game runs unpaused."
    };
}

macro_rules! unattributed {
    () => {
        "When some orders cannot be confirmed as player gameplay orders, they are left out and the figure is shown as at least its value."
    };
}

const COUNTRY_HINTS: &[(&str, &str)] = &[
    (EAPM.key, concat!(
        "Effective actions per minute: the country's orders divided by the minutes it was played since the stretch began. ",
        counted!(), " ", paused!(),
        " Co-op players on one country are added together; their time counts once. The graph shows each moment's rate over the last minute of unpaused play, so it reads the same at every game speed. ",
        unattributed!()
    )),
    (ORDERS.key, concat!("Orders the country's players gave while unpaused since the stretch began. ", counted!(), " ", unattributed!())),
    (PAUSED.key, "Orders the country's players gave while the game was paused. They do not count toward eAPM."),
    (PLAYED.key, "Real time the game ran unpaused while a player of this country was present, since the stretch began. Co-op players count once."),
];

const PLAYER_HINTS: &[(&str, &str)] = &[
    (PLAYER.key, "The player's in-game name. Co-op players on one country each have their own row."),
    (EAPM.key, concat!(
        "Effective actions per minute: this player's orders divided by the minutes they played since the stretch began. ",
        counted!(), " ", paused!(), " ", unattributed!()
    )),
    (ORDERS.key, concat!("Orders this player gave while unpaused since the stretch began. ", counted!(), " ", unattributed!())),
    (PAUSED.key, "Orders this player gave while the game was paused. They do not count toward eAPM."),
    (PLAYED.key, "Real time the game ran unpaused while this player was present for the country, since the stretch began."),
];

fn rates(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let named = series::label_state(&Arc::new(state.clone()), beside);
    table(&TABLE_LOOK, options, &named, population, hour)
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

const PLAYER_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Text(PLAYER.key), Shown::Figure(EAPM.key), Shown::Figure(ORDERS.key), Shown::Figure(PAUSED.key), Shown::Figure(PLAYED.key)],
    sort: Some((EAPM.key, Direction::Descending)),
    ranked: false,
    absent: "This player was not observed since the stretch's first hour.",
    missing: "The dataset holds no eAPM by player",
    empty: "No Player Commands",
    hints: PLAYER_HINTS,
    noun: None,
};

fn players(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let named = series::label_state(&Arc::new(state.clone()), beside);
    table(&PLAYER_LOOK, options, &named, population, hour)
}

pub static PLAYERS: View = View {
    kind: "eapm",
    view: "players",
    title: "eAPM",
    group: "Overview",
    label: "Players",
    family: Family::Table,
    reads: PLAYER_READS,
    options: &[TOP],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(players)),
};
