use views::common::COUNTRIES;
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::TimeChartModel;

use crate::autonomy_series::{ABSENT, AUTONOMY, PROGRESS};

pub const LOOK: Look = Look { measure: "Within Level", format: Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS), decimals: PROGRESS.decimals, step: true, absent: ABSENT };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&LOOK, &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&LOOK, &Lines::of(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "autonomy",
    view: "lines",
    title: "Autonomy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &AUTONOMY, params: &[] }, HOLDERS],
    options: &[COUNTRIES, views::chart::LEGEND, views::chart::HIDDEN],
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
