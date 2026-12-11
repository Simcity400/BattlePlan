use views::chart;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View};
use widget_data::{Format, NumberFormat};
use widget_data::model::Valid;
use widget_models::time_chart::{TimeChartDelta, TimeChartModel};

macro_rules! lines {
    ($view:ident, $look:ident, $project:ident, $step:ident, $kind:literal, $name:literal, $title:literal, $group:literal, $label:literal, $dataset:path, $options:expr) => {
        fn $project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
            series::chart(&$look, &Lines::of(options, beside), slice, hour)
        }

        fn $step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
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
            options: $options,
            choose: None,
            program: Program::TimeChart(Stepping { project: $project, step: $step, trailing: chart::trailing }),
        };
    };
}

const GROWING: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, chart::WINDOW, chart::END_LABELS, chart::FROM, chart::TO, chart::LOG, chart::LINES_LEGEND, chart::HIDDEN];

pub const AIR_FORCE: Look = Look { measure: "Aircraft", format: Format::Integer, decimals: 0, step: true, absent: crate::air_force::ABSENT };
pub const AIR_TOTAL: u32 = 0;
pub const AIR_SPLIT: OptionSpec = chart::split_when("Split By Aircraft Type", crate::air_force::HAS_PARTS);
const AIR_FORCE_OPTIONS: &[OptionSpec] = &[crate::air_force::MEASURE, crate::air_force::OWNERSHIP, AIR_SPLIT, TOP, FOLLOW, COUNTRIES, chart::WINDOW, chart::SPLIT_END_LABELS, chart::SPLIT_LOG, chart::AXIS, chart::AXIS_FROM, chart::AXIS_TO, chart::LINES_LEGEND, chart::HIDDEN];

fn air_force_lines(options: &Options, beside: &Beside<'_>) -> (Look, Lines) {
    let counted = crate::air_force::counted_by(options);
    let measure = options.choice(crate::air_force::MEASURE.name);
    let decimals = if measure == "equipment" { crate::air_force_parts::VALUE_DECIMALS } else { AIR_FORCE.decimals };
    let lines = if crate::air_force::WITH_PARTS.contains(&measure) { Lines::split(options, beside, AIR_TOTAL, &crate::air_force_parts::AIR_FORCE_PARTS) } else { Lines::part(options, beside, AIR_TOTAL) };
    (Look { measure: counted.label, decimals, ..AIR_FORCE }, lines.unit(counted.unit))
}

fn air_force(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let (look, lines) = air_force_lines(options, beside);
    series::chart(&look, &lines, slice, hour)
}

fn air_force_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let (look, lines) = air_force_lines(options, beside);
    series::step(&look, &lines, slice, model, gains, hour)
}

pub static AIR_FORCE_LINES: View = View {
    kind: "air-force-size",
    view: "lines",
    title: "Air Force Size",
    group: "Air",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[
        Read { dataset: &crate::air_force_parts::AIR_FORCE_PARTS, params: crate::air_force::PARAMS },
        HOLDERS,
        Read { dataset: &crate::air_force_parts::AIR_FORCE_PARTS, params: crate::air_force::PARAMS },
    ],
    options: AIR_FORCE_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: air_force, step: air_force_step, trailing: chart::trailing }),
};

pub const NAVY: Look = Look { measure: "Number Of Ships", format: Format::Integer, decimals: crate::navy::DECIMALS, step: true, absent: crate::navy::ABSENT };
pub const NAVY_STRENGTH: Look = Look { measure: "Current Hull Strength (HP)", format: Format::Integer, decimals: crate::navy::DECIMALS, step: true, absent: crate::navy::ABSENT };
const NAVY_OPTIONS: &[OptionSpec] = &[crate::navy::MEASURE, crate::navy::OWNERSHIP, TOP, FOLLOW, COUNTRIES, chart::WINDOW, chart::END_LABELS, chart::FROM, chart::TO, chart::LOG, chart::LINES_LEGEND, chart::HIDDEN];

fn navy_look(options: &Options) -> &'static Look {
    if options.choice(crate::navy::MEASURE.name) == "strength" { &NAVY_STRENGTH } else { &NAVY }
}

fn navy(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(navy_look(options), &Lines::of(options, beside), slice, hour)
}

fn navy_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(navy_look(options), &Lines::of(options, beside), slice, model, gains, hour)
}

pub static NAVY_LINES: View = View {
    kind: "navy-size",
    view: "lines",
    title: "Navy Size",
    group: "Naval",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &crate::navy::NAVY, params: crate::navy::PARAMS }, HOLDERS],
    options: NAVY_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: navy, step: navy_step, trailing: chart::trailing }),
};

pub const NUCLEAR: Look = Look { measure: "Nuclear Weapons", format: Format::Integer, decimals: 0, step: true, absent: crate::nuclear::ABSENT };

lines!(NUCLEAR_LINES, NUCLEAR, nuclear, nuclear_step, "nuclear-arsenal", "lines", "Nuclear Arsenal", "World", "Lines", crate::nuclear::NUCLEAR, GROWING);

pub const TERRITORY: Look = Look { measure: "States Controlled", format: Format::Integer, decimals: 0, step: true, absent: crate::territory::ABSENT };

const TERRITORY_OPTIONS: &[OptionSpec] = &[crate::territory::MEASURE, crate::territory::RULE, TOP, FOLLOW, COUNTRIES, chart::WINDOW, chart::END_LABELS, chart::LOG, chart::AXIS, chart::AXIS_FROM, chart::AXIS_TO, chart::LINES_LEGEND, chart::HIDDEN];

fn territory_look(options: &Options) -> (Look, &'static str) {
    let meta = crate::territory::info(options.choice(crate::territory::MEASURE.name), options.choice(crate::territory::RULE.name));
    (Look { measure: meta.label, format: Format::Integer, decimals: 0, step: true, absent: crate::territory::ABSENT }, meta.unit)
}

fn territory(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let (look, unit) = territory_look(options);
    series::chart(&look, &Lines::of(options, beside).unit(unit), slice, hour)
}

fn territory_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let (look, unit) = territory_look(options);
    series::step(&look, &Lines::of(options, beside).unit(unit), slice, model, gains, hour)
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
    program: Program::TimeChart(Stepping { project: territory, step: territory_step, trailing: chart::trailing }),
};

pub const POLITICAL_POWER: Look = Look { measure: "Political Power", format: Format::Decimal1, decimals: crate::political_power::POINTS.decimals, step: true, absent: crate::political_power::ABSENT };

pub const AREA: OptionSpec = OptionSpec { name: "area", label: "Area Fill", kind: OptionKind::Toggle { default: true } };
pub const POWER_DECIMALS: OptionSpec = OptionSpec { name: "decimals", label: "Decimals", kind: OptionKind::Count { min: 0, max: 5, default: Some(0) } };
const POLITICAL_POWER_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, chart::WINDOW, AREA, chart::END_LABELS, POWER_DECIMALS, chart::FROM, chart::TO, chart::LOG, chart::LINES_LEGEND, chart::HIDDEN];

pub fn power_format(options: &Options) -> Format {
    Format::Number(NumberFormat::new(options.count(POWER_DECIMALS.name).and_then(|d| u8::try_from(d).ok()).unwrap_or(0)))
}

fn political_power_look(options: &Options) -> Look {
    Look { format: power_format(options), ..POLITICAL_POWER }
}

fn political_power(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    if series::single_country_tag(options).is_some() {
        widget_data::missing::met(game_model::chart_markers::POWER_SPEND_MARKERS, None, None);
    }
    let mut model = series::chart(&political_power_look(options), &Lines::of(options, beside), slice, hour)?;
    if options.toggle(AREA.name) && options.countries(COUNTRIES.name).len() == 1 {
        let mut spec = model.spec().clone();
        spec.area = true;
        model.apply(&TimeChartDelta { spec: Some(spec), ..TimeChartDelta::default() }).map_err(|e| e.to_string()).map_err(views::not_recorded)?;
    }
    Ok(model)
}

fn political_power_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&political_power_look(options), &Lines::of(options, beside), slice, model, gains, hour)
}

pub static POLITICAL_POWER_LINES: View = View {
    kind: "political-power",
    view: "default",
    title: "Political Power",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &crate::political_power::POLITICAL_POWER, params: &[] }, HOLDERS],
    options: POLITICAL_POWER_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: political_power, step: political_power_step, trailing: chart::trailing }),
};
