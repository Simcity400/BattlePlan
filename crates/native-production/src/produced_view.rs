use std::sync::Arc;

use views::series::{self, HOLDERS, LABELS, Lines, Look, OPTIONS};
use views::{Beside, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_bars::Bind;
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::produced::{ABSENT, IC, PRODUCED};

pub const LOOK: Look = Look { measure: "Factory IC", format: Format::Decimal1, decimals: IC.decimals, step: true, absent: ABSENT };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::of(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "equipment-produced",
    view: "lines",
    title: "Equipment produced",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &PRODUCED, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

pub static RACE: View = View {
    kind: "equipment-produced",
    view: "race",
    title: "Equipment produced",
    group: "Economy",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &PRODUCED, params: &[] }, LABELS],
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, unit: Some(Arc::from("IC")), ..views::common::countries(Bind::race(IC.key), o) }),
};
