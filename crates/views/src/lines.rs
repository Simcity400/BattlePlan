use std::sync::LazyLock;

use dataset::catalogue::FACTORY_GROUPS;
use dataset::factories::FACTORY_TYPES;
use widget_data::model::Valid;
use widget_data::Format;
use widget_models::time_chart::{Role, TimeChartModel};

use crate::army_size::{COUNT_FOR, HAS_PARTS, MEASURE, has_parts, measured};
use crate::chart::{AXIS, AXIS_FROM, AXIS_TO, SPLIT_END_LABELS, SPLIT_LOG, WINDOW};
use crate::common::{COUNTRIES, FOLLOW, TOP};
use crate::factories::{MODE, TYPES};
use crate::series::{self, Drawn, HOLDERS, Lines, Look};
use crate::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};

pub const FACTORY_SPLIT: OptionSpec = crate::chart::split("Split By Type");
pub const ARMY_SPLIT: OptionSpec = crate::chart::split_when("Split Into Parts", HAS_PARTS);

const FACTORY_OPTIONS: &[OptionSpec] = &[MODE, TYPES, FACTORY_SPLIT, TOP, FOLLOW, COUNTRIES, WINDOW, SPLIT_END_LABELS, SPLIT_LOG, AXIS, AXIS_FROM, AXIS_TO, crate::chart::LINES_LEGEND, crate::chart::HIDDEN];
const ARMY_OPTIONS: &[OptionSpec] = &[MEASURE, COUNT_FOR, ARMY_SPLIT, TOP, FOLLOW, COUNTRIES, WINDOW, SPLIT_END_LABELS, SPLIT_LOG, AXIS, AXIS_FROM, AXIS_TO, crate::chart::LINES_LEGEND, crate::chart::HIDDEN];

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
        for mode in [dataset::factories::PART_BUILT, dataset::factories::PART_AVAILABLE] {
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
        None => Lines::part(options, beside, dataset::factories::series_part(types, mode).unwrap_or_default()),
    };
    match options.countries(COUNTRIES.name) {
        [one] => lines.opens(widget_data::drill::Sibling::new(crate::factories::COUNTRY_VIEW.view, &[(crate::common::COUNTRY.name, one)])),
        _ => lines,
    }
    .unit(FACTORIES_UNIT)
}

fn army_measure(options: &Options, beside: &Beside<'_>) -> (Look, Lines) {
    let measured = measured(options);
    let lines = if has_parts(options) { Lines::split(options, beside, measured.part, &dataset::catalogue::ARMY) } else { Lines::part(options, beside, measured.part) };
    (Look { measure: measured.label, format: measured.format, decimals: measured.decimals, step: true, absent: dataset::army::ABSENT }, lines.unit(measured.unit))
}

fn factories(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    series::chart(&factory_look(options), &factory_lines(options, beside), slice, hour)
}

fn factories_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), crate::Blocked> {
    series::step(&factory_look(options), &factory_lines(options, beside), slice, model, gains, hour)
}

fn army(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    let (look, lines) = army_measure(options, beside);
    series::chart(&look, &lines, slice, hour)
}

fn army_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), crate::Blocked> {
    let (look, lines) = army_measure(options, beside);
    series::step(&look, &lines, slice, model, gains, hour)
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
    title: "Army Size",
    group: "Army",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[crate::army_size::READ, HOLDERS, crate::army_size::READ],
    options: ARMY_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: army, step: army_step, trailing: crate::chart::trailing }),
};
