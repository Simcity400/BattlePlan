use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::series::{self, HOLDERS, Lines, Look, OPTIONS};
use crate::{Beside, Family, Gain, Options, Program, Read, Slice, Stepping, View};

const FACTORIES: Look = Look { measure: "Factories (top bar)", format: Format::Integer, decimals: 0, step: true, absent: dataset::factories::ABSENT };
const ARMY: Look = Look { measure: "Battalions", format: Format::Integer, decimals: 0, step: true, absent: dataset::army::ABSENT };

fn factories(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&FACTORIES, &Lines::of(options, beside), slice, hour)
}

fn factories_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&FACTORIES, &Lines::of(options, beside), slice, model, gains, hour)
}

fn army(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&ARMY, &Lines::of(options, beside), slice, hour)
}

fn army_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&ARMY, &Lines::of(options, beside), slice, model, gains, hour)
}

pub static FACTORY_LINES: View = View {
    kind: "factories",
    view: "lines",
    title: "Factories",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &dataset::catalogue::FACTORIES, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: factories, step: factories_step, trailing: |_| None }),
};

pub static ARMY_LINES: View = View {
    kind: "army-size",
    view: "lines",
    title: "Army size",
    group: "Army",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &dataset::catalogue::ARMY, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: army, step: army_step, trailing: |_| None }),
};
