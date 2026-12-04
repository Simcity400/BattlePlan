use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Form, TimeChartModel};

use crate::losses_months::{ABSENT, LOSSES_MONTHS};

const LOOK: Look = Look { measure: "Manpower lost", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

const PARTS: Parts = Parts { names: Names::Columns(&LOSSES_MONTHS), form: Form::Stacked, area: true, drawn: &[] };

pub const DETAIL: &str = "army:losses-month";

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let chart = series::chart(&LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)?;
    match options.country(COUNTRY.name) {
        Some(tag) => widget_time_chart::linked(chart, DETAIL, Some(tag)).map_err(|refusal| refusal.to_string()),
        None => Ok(chart),
    }
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "army-losses-by-month",
    view: "default",
    title: "Army losses by month",
    group: "Army",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &LOSSES_MONTHS, params: &[] }, HOLDERS],
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its army losses." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
