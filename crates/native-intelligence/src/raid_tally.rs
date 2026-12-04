use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::raids::{ABSENT, RAIDS};

pub const COUNT: OptionSpec = OptionSpec { name: "count", label: "Count", kind: OptionKind::Choice { choices: &[("launched", "Launched"), ("succeeded", "Succeeded")], default: "launched" } };

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, COUNT, views::chart::follow(false), views::chart::days(365), views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG];
const READS: &[Read] = &[Read { dataset: &RAIDS, params: &[("count", Param::Option("count"))] }, HOLDERS];

const LAUNCHED: Look = Look { measure: "Raids launched", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };
const SUCCEEDED: Look = Look { measure: "Raids succeeded", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

fn look(options: &Options) -> &'static Look {
    if options.choice(COUNT.name) == "succeeded" { &SUCCEEDED } else { &LAUNCHED }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(look(options), &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(look(options), &Lines::of(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "raid-tally",
    view: "lines",
    title: "Raid tally",
    group: "Intelligence",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};
