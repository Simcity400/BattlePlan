use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::TimeChartModel;

use crate::raids::{self, ABSENT, RAIDS};

pub const COUNT: OptionSpec = OptionSpec { name: "count", label: "Count", kind: OptionKind::Choice { choices: &[("both", "Both"), ("launched", "Launched"), ("succeeded", "Succeeded")], default: "both" } };

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, COUNT, views::chart::follow(false), views::chart::days(365), views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG, views::chart::LINES_LEGEND, views::chart::HIDDEN];
const READS: &[Read] = &[Read { dataset: &RAIDS, params: &[] }, HOLDERS];

const LAUNCHED: Look = Look { measure: "Raids Launched", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };
const SUCCEEDED: Look = Look { measure: "Raids Succeeded", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };
const BOTH: Look = Look { measure: "Raids Launched and Succeeded", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

fn drawn(options: &Options, beside: &Beside<'_>) -> (&'static Look, Lines) {
    match options.choice(COUNT.name) {
        "launched" => (&LAUNCHED, Lines::part(options, beside, raids::LAUNCHED)),
        "succeeded" => (&SUCCEEDED, Lines::part(options, beside, raids::SUCCEEDED)),
        _ => (&BOTH, Lines::paired(options, beside, raids::LAUNCHED, raids::SUCCEEDED, &RAIDS)),
    }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, lines) = drawn(options, beside);
    series::chart(look, &lines, slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, lines) = drawn(options, beside);
    series::step(look, &lines, slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "raid-tally",
    view: "lines",
    title: "Raid Tally",
    group: "Intelligence",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};
