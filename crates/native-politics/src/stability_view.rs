use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::stability::{ABSENT, STABILITY, STABILITY_COL};

const LOOK: Look = Look { measure: "Stability & War support", format: Format::RecordedPercent, decimals: STABILITY_COL.decimals, step: true, absent: ABSENT };

const PARTS: Parts = Parts::lines(Names::Columns(&STABILITY));

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "stability",
    view: "default",
    title: "Stability & War support",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &STABILITY, params: &[] }, HOLDERS],
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its stability and war support." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
