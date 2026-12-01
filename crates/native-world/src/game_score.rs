use views::series::{self, Look};
use views::{Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::score::{ABSENT, SCORE};

pub const POINTS_DECIMALS: u8 = 5;

pub const LOOK: Look = Look { measure: "Game score", format: Format::Decimal1, decimals: POINTS_DECIMALS, step: true, absent: ABSENT, name: |key| format!("#{key}") };

fn project(_: &Options, slice: &Slice, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, slice, hour)
}

fn step(_: &Options, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, model, gains, hour)
}

pub static LINES: View = View {
    kind: "game-score",
    view: "lines",
    title: "Game score",
    group: "World",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &SCORE, params: &[] }],
    options: &[],
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
