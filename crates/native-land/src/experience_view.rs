use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_data::model::{Paint, Valid};
use widget_data::{Format, NumberFormat, Percent};
use widget_models::time_chart::TimeChartModel;

use crate::experience::{ABSENT, ARMY_COL, EXPERIENCE};

const FORMAT: Format = Format::Number(NumberFormat { decimals: 2, fixed: false, signed: false, percent: Percent::No, unit: None });

const LOOK: Look = Look { measure: "Experience", format: FORMAT, decimals: ARMY_COL.decimals, step: false, absent: ABSENT };

const PARTS: Parts = Parts::lines(Names::Arted(&EXPERIENCE, &[
    ("GFX_army_experience", Paint::Series(8)),
    ("GFX_navy_experience", Paint::Series(0)),
    ("GFX_air_experience", Paint::Series(4)),
]));

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&LOOK, &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "experience",
    view: "default",
    title: "Experience",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &EXPERIENCE, params: &[] }, HOLDERS],
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its experience." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
