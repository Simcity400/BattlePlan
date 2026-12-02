use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::losses::{ABSENT, DEALT_PART, LOSSES, TAKEN_PART};

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: "Measure",
    kind: OptionKind::Choice { choices: &[("taken", "Own losses"), ("dealt", "Enemy losses")], default: "taken" },
};

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MEASURE];
const READS: &[Read] = &[Read { dataset: &LOSSES, params: &[] }, HOLDERS];

static TAKEN_LOOK: Look = Look { measure: "Own losses", format: Format::Integer, decimals: 5, step: true, absent: ABSENT };
static DEALT_LOOK: Look = Look { measure: "Enemy losses", format: Format::Integer, decimals: 5, step: true, absent: ABSENT };

fn selected(options: &Options) -> (&'static Look, u32) {
    if options.choice(MEASURE.name) == "dealt" { (&DEALT_LOOK, DEALT_PART) } else { (&TAKEN_LOOK, TAKEN_PART) }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, part) = selected(options);
    series::chart(look, &Lines::part(options, beside, part), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, part) = selected(options);
    series::step(look, &Lines::part(options, beside, part), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "air-kills-losses",
    view: "lines",
    title: "Air kills & losses",
    group: "Air",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
