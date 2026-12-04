use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look, OPTIONS};
use views::{Beside, Family, Gain, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

macro_rules! lines {
    ($view:ident, $look:ident, $project:ident, $step:ident, $kind:literal, $name:literal, $title:literal, $group:literal, $label:literal, $dataset:path) => {
        fn $project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
            series::chart(&$look, &Lines::of(options, beside), slice, hour)
        }

        fn $step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
            series::step(&$look, &Lines::of(options, beside), slice, model, gains, hour)
        }

        pub static $view: View = View {
            kind: $kind,
            view: $name,
            title: $title,
            group: $group,
            label: $label,
            family: Family::TimeChart,
            reads: &[Read { dataset: &$dataset, params: &[] }, HOLDERS],
            options: OPTIONS,
            choose: None,
            program: Program::TimeChart(Stepping { project: $project, step: $step, trailing: |_| None }),
        };
    };
}

pub const AIR_FORCE: Look = Look { measure: "Aircraft", format: Format::Integer, decimals: 0, step: true, absent: crate::air_force::ABSENT };
const AIR_WINGS: Look = Look { measure: "Air wings", ..AIR_FORCE };

fn air_force_look(options: &Options) -> &'static Look {
    if options.choice(crate::air_force::MEASURE.name) == "wings" { &AIR_WINGS } else { &AIR_FORCE }
}

fn air_force(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(air_force_look(options), &Lines::of(options, beside), slice, hour)
}

fn air_force_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(air_force_look(options), &Lines::of(options, beside), slice, model, gains, hour)
}

pub static AIR_FORCE_LINES: View = View {
    kind: "air-force-size",
    view: "lines",
    title: "Air force size",
    group: "Air",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &crate::air_force::AIR_FORCE, params: crate::air_force::PARAMS }, HOLDERS],
    options: crate::air_force::OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: air_force, step: air_force_step, trailing: |_| None }),
};

pub const NAVY: Look = Look { measure: "Number of ships", format: Format::Integer, decimals: crate::navy::DECIMALS, step: true, absent: crate::navy::ABSENT };
pub const NAVY_STRENGTH: Look = Look { measure: "Current hull strength (HP)", format: Format::Integer, decimals: crate::navy::DECIMALS, step: true, absent: crate::navy::ABSENT };

fn navy_look(options: &Options) -> &'static Look {
    if options.choice(crate::navy::MEASURE.name) == "strength" { &NAVY_STRENGTH } else { &NAVY }
}

fn navy(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(navy_look(options), &Lines::of(options, beside), slice, hour)
}

fn navy_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(navy_look(options), &Lines::of(options, beside), slice, model, gains, hour)
}

pub static NAVY_LINES: View = View {
    kind: "navy-size",
    view: "lines",
    title: "Navy size",
    group: "Naval",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &crate::navy::NAVY, params: crate::navy::PARAMS }, HOLDERS],
    options: crate::navy::OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: navy, step: navy_step, trailing: |_| None }),
};

pub const NUCLEAR: Look = Look { measure: "Nuclear weapons", format: Format::Integer, decimals: 0, step: true, absent: crate::nuclear::ABSENT };

lines!(NUCLEAR_LINES, NUCLEAR, nuclear, nuclear_step, "nuclear-arsenal", "lines", "Nuclear arsenal", "World", "Lines", crate::nuclear::NUCLEAR);

pub const TERRITORY: Look = Look { measure: "States controlled", format: Format::Integer, decimals: 0, step: true, absent: crate::territory::ABSENT };

const TERRITORY_OPTIONS: &[OptionSpec] = &[crate::territory::MEASURE, crate::territory::RULE, TOP, FOLLOW, COUNTRIES];

fn territory_look(options: &Options) -> Look {
    let meta = crate::territory::info(options.choice(crate::territory::MEASURE.name), options.choice(crate::territory::RULE.name));
    Look { measure: meta.label, format: Format::Integer, decimals: 0, step: true, absent: crate::territory::ABSENT }
}

fn territory(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&territory_look(options), &Lines::of(options, beside), slice, hour)
}

fn territory_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&territory_look(options), &Lines::of(options, beside), slice, model, gains, hour)
}

pub static TERRITORY_LINES: View = View {
    kind: "territory",
    view: "lines",
    title: "Territory",
    group: "World",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[
        Read {
            dataset: &crate::territory::TERRITORY,
            params: &[("measure", Param::Option("measure")), ("rule", Param::Option("rule"))],
        },
        HOLDERS,
    ],
    options: TERRITORY_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: territory, step: territory_step, trailing: |_| None }),
};

pub const POLITICAL_POWER: Look = Look { measure: "Political power", format: Format::Decimal1, decimals: crate::political_power::POINTS.decimals, step: true, absent: crate::political_power::ABSENT };

lines!(POLITICAL_POWER_LINES, POLITICAL_POWER, political_power, political_power_step, "political-power", "default", "Political power", "Politics", "Lines", crate::political_power::POLITICAL_POWER);
