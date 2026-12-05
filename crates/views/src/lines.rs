use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::army_size::{COUNT_FOR, MEASURE, measured};
use crate::common::{COUNTRIES, FOLLOW, TOP};
use crate::factories::{MODE, TYPES};
use crate::series::{self, HOLDERS, Lines, Look};
use crate::{Beside, Family, Gain, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View};

const FACTORIES_AVAILABLE: Look = Look { measure: "Factories (available)", format: Format::Integer, decimals: 0, step: true, absent: dataset::factories::ABSENT };
const FACTORIES_BUILT: Look = Look { measure: "Factories (built)", format: Format::Integer, decimals: 0, step: true, absent: dataset::factories::ABSENT };
const FACTORIES_TOP_BAR: Look = Look { measure: "Factories (top bar)", format: Format::Integer, decimals: 0, step: true, absent: dataset::factories::ABSENT };

const FACTORY_OPTIONS: &[OptionSpec] = &[MODE, TYPES, TOP, FOLLOW, COUNTRIES, crate::chart::follow(true), crate::chart::days(14), crate::chart::END_LABELS, crate::chart::FROM, crate::chart::TO, crate::chart::LOG];
const ARMY_OPTIONS: &[OptionSpec] = &[MEASURE, COUNT_FOR, TOP, FOLLOW, COUNTRIES, crate::chart::follow(true), crate::chart::days(14), crate::chart::END_LABELS, crate::chart::FROM, crate::chart::TO, crate::chart::LOG];

fn factory_measure(options: &Options) -> (&'static Look, u32) {
    let (look, part) = match options.choice(MODE.name) {
        "built" => (&FACTORIES_BUILT, dataset::factories::PART_BUILT),
        "top-bar" => (&FACTORIES_TOP_BAR, dataset::factories::PART_TOP_BAR),
        _ => (&FACTORIES_AVAILABLE, dataset::factories::PART_AVAILABLE),
    };
    (look, dataset::factories::series_part(options.choice(TYPES.name), part).unwrap_or(part))
}

fn army_measure(options: &Options) -> (Look, u32) {
    let measured = measured(options);
    (Look { measure: measured.label, format: measured.format, decimals: measured.decimals, step: true, absent: dataset::army::ABSENT }, measured.part)
}

fn factories(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, part) = factory_measure(options);
    series::chart(look, &Lines::part(options, beside, part), slice, hour)
}

fn factories_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, part) = factory_measure(options);
    series::step(look, &Lines::part(options, beside, part), slice, model, gains, hour)
}

fn army(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, part) = army_measure(options);
    series::chart(&look, &Lines::part(options, beside, part), slice, hour)
}

fn army_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, part) = army_measure(options);
    series::step(&look, &Lines::part(options, beside, part), slice, model, gains, hour)
}

pub static FACTORY_LINES: View = View {
    kind: "factories",
    view: "lines",
    title: "Factories",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &dataset::catalogue::FACTORIES, params: &[] }, HOLDERS],
    options: FACTORY_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: factories, step: factories_step, trailing: crate::chart::trailing }),
};

pub static ARMY_LINES: View = View {
    kind: "army-size",
    view: "lines",
    title: "Army size",
    group: "Army",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &dataset::catalogue::ARMY, params: &[("count", Param::Option("countFor"))] }, HOLDERS],
    options: ARMY_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: army, step: army_step, trailing: crate::chart::trailing }),
};
