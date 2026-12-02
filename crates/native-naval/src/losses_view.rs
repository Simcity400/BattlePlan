use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::losses::{ABSENT, BOTH, LOSSES, LOST, SUNK_BY, part};
use game_model::naval_losses::{CONVOYS, SHIPS};

pub const KIND: OptionSpec = OptionSpec {
    name: "kind",
    label: "Count",
    kind: OptionKind::Choice { choices: &[("ships", "Ships"), ("convoys", "Convoys"), ("both", "Ships and convoys")], default: "both" },
};

pub const ATTRIBUTION: OptionSpec = OptionSpec {
    name: "attribution",
    label: "Count for",
    kind: OptionKind::Choice { choices: &[("lost", "Lost"), ("sunkBy", "Sunk by")], default: "lost" },
};

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, KIND, ATTRIBUTION];
const READS: &[Read] = &[Read { dataset: &LOSSES, params: &[] }, HOLDERS];

const fn look(measure: &'static str) -> Look {
    Look { measure, format: Format::Integer, decimals: 0, step: true, absent: ABSENT }
}

static LOOKS: [[Look; 3]; 2] = [
    [look("Ships lost"), look("Convoys lost"), look("Ships and convoys lost")],
    [look("Ships sunk by"), look("Convoys sunk by"), look("Ships and convoys sunk by")],
];

pub fn selected(options: &Options) -> (&'static Look, u32) {
    let attribution = if options.choice(ATTRIBUTION.name) == "sunkBy" { SUNK_BY } else { LOST };
    let kind = match options.choice(KIND.name) {
        "ships" => SHIPS,
        "convoys" => CONVOYS,
        _ => BOTH,
    };
    (&LOOKS[usize::from(attribution)][usize::from(kind)], part(attribution, kind))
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
    kind: "naval-losses",
    view: "lines",
    title: "Naval losses",
    group: "Navy",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
