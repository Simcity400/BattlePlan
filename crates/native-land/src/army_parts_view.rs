use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Form, TimeChartModel};

use crate::army_parts::{ABSENT, ARMY_PARTS};

const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary forces count for",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("host", "Host")], default: "owner" },
};

const OPTIONS: &[OptionSpec] = &[COUNTRY, COUNT_FOR, views::chart::FROM, views::chart::TO];

const READS: &[Read] = &[
    Read { dataset: &ARMY_PARTS, params: &[("count", Param::Option("countFor"))] },
    HOLDERS,
    Read { dataset: &ARMY_PARTS, params: &[("count", Param::Option("countFor"))] },
];

const LOOK: Look = Look { measure: "Battalions", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

const PARTS: Parts = Parts { names: Names::Labels(&ARMY_PARTS), form: Form::Stacked, area: true, drawn: &[] };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static BREAKDOWN: View = View {
    kind: "army-size",
    view: "breakdown",
    title: "Army size",
    group: "Army",
    label: "Army breakdown",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its army breakdown." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
