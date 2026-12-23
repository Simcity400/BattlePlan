use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_data::model::Valid;
use widget_data::{Format, NumberFormat};
use widget_models::time_chart::TimeChartModel;

use crate::resource_names::RESOURCE_NAMES;
use crate::resource_series::{ABSENT, NET, RESOURCE_SERIES};

pub const PROMPT: &str = "Choose a country to see its resources over time";

fn look() -> Look {
    Look { measure: NET.label, format: Format::Number(NumberFormat::new(0).signed()), decimals: NET.decimals, step: true, absent: ABSENT }
}

const PARTS: Parts = Parts::lines(Names::Labels(&RESOURCE_NAMES));

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&look(), &Lines::parts(options, beside, &PARTS).balance(), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&look(), &Lines::parts(options, beside, &PARTS).balance(), slice, model, gains, hour)
}

pub(crate) static TIME_VIEW: View = View {
    kind: "resource-balance",
    view: "time",
    title: "Resource Balance",
    label: "Over Time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &RESOURCE_SERIES, params: &[] }, HOLDERS, Read { dataset: &RESOURCE_NAMES, params: &[] }],
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
