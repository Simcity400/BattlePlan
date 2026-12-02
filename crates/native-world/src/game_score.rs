use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, Lines, Look};
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Gain, Options, Population, Program, Read, Slice, Stepping, View};
use widget_core::model::Valid;
use widget_core::{Direction, Format};
use widget_bars::Bind;
use widget_table::TableModel;
use widget_time_chart::TimeChartModel;

use crate::score::{ABSENT, SCORE, TOTAL};

pub const LOOK: Look = Look { measure: "Game score", format: Format::Decimal1, decimals: TOTAL.decimals, step: true, absent: ABSENT };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::of(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "game-score",
    view: "lines",
    title: "Game score",
    group: "World",
    label: "Lines over time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &SCORE, params: &[] }, views::series::HOLDERS],
    options: views::series::OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

pub static RACE: View = View {
    kind: "game-score",
    view: "race",
    title: "Game score",
    group: "World",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &SCORE, params: &[] }, views::series::LABELS],
    options: views::series::OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..views::common::countries(Bind::race(TOTAL.key), o) }),
};

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Figure("total"), Shown::Figure("army"), Shown::Figure("navy"), Shown::Figure("air"), Shown::Figure("industry"), Shown::Figure("land")],
    sort: Some(("total", Direction::Descending)),
    ranked: true,
    absent: "The recording holds no score for this country at this hour.",
    missing: "The dataset holds no game scores",
};

fn scores(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    table(&TABLE_LOOK, options, state, population, hour)
}

pub static TABLE: View = View {
    kind: "game-score",
    view: "table",
    title: "Game score",
    group: "World",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &crate::game_scores::GAME_SCORES, params: &[] }],
    options: &[TOP, FOLLOW, COUNTRIES],
    choose: None,
    program: Program::Table(scores),
};
