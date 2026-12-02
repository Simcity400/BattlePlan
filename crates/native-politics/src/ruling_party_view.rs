use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Form, TimeChartModel};

use crate::parties::{ABSENT, PARTIES};

const LOOK: Look = Look { measure: "Party popularity", format: Format::RecordedPercent, decimals: 5, step: true, absent: ABSENT };

const PARTS: Parts = Parts { names: Names::Labels(&PARTIES), form: Form::Share, area: true, drawn: &[] };

const READS: &[Read] = &[
    Read { dataset: &PARTIES, params: &[] },
    HOLDERS,
    Read { dataset: &PARTIES, params: &[] },
];

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "ruling-party",
    view: "default",
    title: "Ruling party",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its ruling party and popularity." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
