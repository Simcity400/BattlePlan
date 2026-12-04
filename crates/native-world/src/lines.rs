use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look, OPTIONS};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View};
use widget_core::{Format, NumberFormat};
use widget_core::model::Valid;
use widget_time_chart::{TimeChartDelta, TimeChartModel};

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

lines!(AIR_FORCE_LINES, AIR_FORCE, air_force, air_force_step, "air-force-size", "lines", "Air force size", "Air", "Lines", crate::air_force::AIR_FORCE);

pub const NAVY: Look = Look { measure: "Ships", format: Format::Integer, decimals: 0, step: true, absent: crate::navy::ABSENT };

lines!(NAVY_LINES, NAVY, navy, navy_step, "navy-size", "lines", "Navy size", "Naval", "Lines", crate::navy::NAVY);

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

pub const AREA: OptionSpec = OptionSpec { name: "area", label: "Area fill", kind: OptionKind::Toggle { default: true } };
pub const POWER_DECIMALS: OptionSpec = OptionSpec { name: "decimals", label: "Decimals", kind: OptionKind::Count { min: 0, max: 5, default: Some(0) } };
const POLITICAL_POWER_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, AREA, POWER_DECIMALS];

pub fn power_format(options: &Options) -> Format {
    Format::Number(NumberFormat::new(options.count(POWER_DECIMALS.name).and_then(|d| u8::try_from(d).ok()).unwrap_or(0)))
}

fn political_power_look(options: &Options) -> Look {
    Look { format: power_format(options), ..POLITICAL_POWER }
}

fn political_power(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let mut model = series::chart(&political_power_look(options), &Lines::of(options, beside), slice, hour)?;
    if options.toggle(AREA.name) && options.countries(COUNTRIES.name).len() == 1 {
        let mut spec = model.spec().clone();
        spec.area = true;
        model.apply(&TimeChartDelta { spec: Some(spec), ..TimeChartDelta::default() }).map_err(|e| e.to_string())?;
    }
    Ok(model)
}

fn political_power_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&political_power_look(options), &Lines::of(options, beside), slice, model, gains, hour)
}

pub static POLITICAL_POWER_LINES: View = View {
    kind: "political-power",
    view: "default",
    title: "Political power",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &crate::political_power::POLITICAL_POWER, params: &[] }, HOLDERS],
    options: POLITICAL_POWER_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: political_power, step: political_power_step, trailing: |_| None }),
};
