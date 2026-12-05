use std::sync::LazyLock;

use dataset::catalogue::FACTORY_GROUPS;
use dataset::factories::FACTORY_TYPES;
use widget_core::model::Valid;
use widget_core::{Format, NumberFormat};
use widget_time_chart::{Role, TimeChartModel};

use crate::army_size::{COUNT_FOR, MEASURE};
use crate::chart::{AXIS, AXIS_FROM, AXIS_TO, END_LABELS, LOG, WINDOW};
use crate::common::{COUNTRIES, FOLLOW, TOP};
use crate::factories::{MODE, TYPES};
use crate::series::{self, Drawn, HOLDERS, Lines, Look};
use crate::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View, When};

pub const FACTORY_SPLIT: OptionSpec = crate::chart::split("Split By Type");
const SPLIT_END_LABELS: OptionSpec = OptionSpec { kind: END_LABELS.kind.shown_when(When::off(FACTORY_SPLIT.name)), ..END_LABELS };
const SPLIT_LOG: OptionSpec = OptionSpec { kind: LOG.kind.shown_when(When::off(FACTORY_SPLIT.name)), ..LOG };

const FACTORY_OPTIONS: &[OptionSpec] = &[MODE, TYPES, FACTORY_SPLIT, TOP, FOLLOW, COUNTRIES, WINDOW, SPLIT_END_LABELS, SPLIT_LOG, AXIS, AXIS_FROM, AXIS_TO];
const ARMY_OPTIONS: &[OptionSpec] = &[MEASURE, COUNT_FOR, TOP, FOLLOW, COUNTRIES, WINDOW, END_LABELS, LOG, AXIS, AXIS_FROM, AXIS_TO];

pub const UNSERIED: &str = "This measure is not recorded over time, so it has no line.";
const GROUP_LABELS: [&str; 3] = ["Military", "Naval", "Civilian"];
pub const FACTORIES_UNIT: &str = "Factories";

fn choice_label(spec: &OptionSpec, options: &Options) -> &'static str {
    match spec.kind.plain() {
        OptionKind::Choice { choices, default } => {
            let chosen = options.choice(spec.name);
            choices.iter().find(|(key, _)| *key == chosen).or_else(|| choices.iter().find(|(key, _)| *key == default)).map_or("", |(_, label)| label)
        }
        _ => "",
    }
}

static FACTORY_PARTS: LazyLock<Vec<(&'static str, u32, Vec<Drawn>)>> = LazyLock::new(|| {
    let mut out = Vec::new();
    for (types, groups) in FACTORY_TYPES {
        for mode in [dataset::factories::PART_BUILT, dataset::factories::PART_AVAILABLE, dataset::factories::PART_TOP_BAR] {
            let Some(total) = dataset::factories::series_part(types, mode) else { continue };
            let mut drawn: Vec<Drawn> = vec![(total, Role::Primary, "")];
            for &g in groups.iter() {
                if let Some(part) = dataset::factories::series_part(FACTORY_GROUPS[g], mode) {
                    drawn.push((part, Role::Part, GROUP_LABELS[g]));
                }
            }
            out.push((types, mode, drawn));
        }
    }
    out
});

fn factory_mode(options: &Options) -> u32 {
    match options.choice(MODE.name) {
        "built" => dataset::factories::PART_BUILT,
        "top-bar" => dataset::factories::PART_TOP_BAR,
        _ => dataset::factories::PART_AVAILABLE,
    }
}

fn factory_look(options: &Options) -> Look {
    Look { measure: choice_label(&MODE, options), format: Format::Integer, decimals: 0, step: true, absent: dataset::factories::ABSENT }
}

fn factory_lines(options: &Options, beside: &Beside<'_>) -> Lines {
    let mode = factory_mode(options);
    let types = options.choice(TYPES.name);
    let found = FACTORY_PARTS.iter().find(|(t, m, _)| *t == types && *m == mode);
    let lines = match found {
        Some((_, _, drawn)) => Lines::ranked(options, beside, drawn.as_slice(), drawn[0].0),
        None => Lines::part(options, beside, dataset::factories::series_part(types, mode).unwrap_or(mode)),
    };
    lines.unit(FACTORIES_UNIT)
}

fn army_measure(options: &Options) -> Result<(Look, u32), String> {
    let key = options.choice(MEASURE.name);
    let part = match key {
        "divisions" => dataset::army::PART_DIVISIONS,
        "manpower" => dataset::army::PART_MANPOWER,
        "strength" => dataset::army::PART_STRENGTH,
        "battalions" => dataset::army::PART_BATTALIONS,
        _ => return Err(UNSERIED.to_owned()),
    };
    let (format, decimals) = if key == "strength" { (Format::Number(NumberFormat::new(2)), 5) } else { (Format::Integer, 0) };
    Ok((Look { measure: choice_label(&MEASURE, options), format, decimals, step: true, absent: dataset::army::ABSENT }, part))
}

fn factories(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&factory_look(options), &factory_lines(options, beside), slice, hour)
}

fn factories_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&factory_look(options), &factory_lines(options, beside), slice, model, gains, hour)
}

fn army(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, part) = army_measure(options)?;
    series::chart(&look, &Lines::part(options, beside, part).unit(crate::army_size::unit_of(options.choice(MEASURE.name))), slice, hour)
}

fn army_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, part) = army_measure(options)?;
    series::step(&look, &Lines::part(options, beside, part).unit(crate::army_size::unit_of(options.choice(MEASURE.name))), slice, model, gains, hour)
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
