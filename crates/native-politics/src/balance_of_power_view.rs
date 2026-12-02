use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::model::Valid;
use widget_core::{Format, NumberFormat};
use widget_time_chart::TimeChartModel;

use crate::power_balance::{ABSENT, POWER_BALANCE};

const PARTS: Parts = Parts::lines(Names::Labels(&POWER_BALANCE));

const READS: &[Read] = &[
    Read { dataset: &POWER_BALANCE, params: &[] },
    HOLDERS,
    Read { dataset: &POWER_BALANCE, params: &[] },
];

fn look() -> Look {
    Look {
        measure: "Balance of power",
        format: Format::Number(NumberFormat::new(2).signed()),
        decimals: 5,
        step: true,
        absent: ABSENT,
    }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&look(), &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&look(), &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "balance-of-power",
    view: "default",
    title: "Balance of power",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its balance of power." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
