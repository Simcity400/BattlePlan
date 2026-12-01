use views::series::{self, LABELS, Lines, Look, OPTIONS};
use views::{Beside, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::occupiers::{ABSENT, OCCUPIERS, RESISTANCE};

pub const LOOK: Look = Look { measure: "Average resistance", format: Format::Percent2, decimals: RESISTANCE.decimals, step: true, absent: ABSENT };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::of(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "occupation-trend",
    view: "lines",
    title: "Occupation trend",
    group: "Occupation",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &OCCUPIERS, params: &[] }, LABELS],
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
