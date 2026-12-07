use views::chart;
use views::common::{COUNTRIES, COUNTRY};
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::{Format, NumberFormat};
use widget_data::model::Valid;
use widget_models::time_chart::{Role, TimeChartModel};

use crate::command_power::{ABSENT, CEILING_PART, COMMAND_POWER, POINTS, VALUE_PART};

pub const MAXIMUM: OptionSpec = OptionSpec { name: "ceiling", label: "Maximum", kind: OptionKind::Toggle { default: true } };
pub const AREA: OptionSpec = OptionSpec { name: "area", label: "Area Fill", kind: OptionKind::Toggle { default: true } };
pub const DECIMALS: OptionSpec = OptionSpec { name: "decimals", label: "Decimals", kind: OptionKind::Count { min: 0, max: 5, default: Some(0) } };
const OPTIONS: &[OptionSpec] = &[COUNTRIES, COUNTRY, chart::follow(false), chart::days(365), MAXIMUM, AREA, chart::END_LABELS, DECIMALS, chart::FROM, chart::TO, chart::LOG, chart::LINES_LEGEND, chart::HIDDEN];

const BOTH_AREA: Parts = Parts { area: true, drawn: &[(VALUE_PART, Role::Primary), (CEILING_PART, Role::Ceiling)], ..Parts::lines(Names::Columns(&COMMAND_POWER)) };
const BOTH_LINE: Parts = Parts { area: false, drawn: &[(VALUE_PART, Role::Primary), (CEILING_PART, Role::Ceiling)], ..Parts::lines(Names::Columns(&COMMAND_POWER)) };
const VALUE_AREA: Parts = Parts { area: true, drawn: &[(VALUE_PART, Role::Primary)], ..Parts::lines(Names::Columns(&COMMAND_POWER)) };
const VALUE_LINE: Parts = Parts { area: false, drawn: &[(VALUE_PART, Role::Primary)], ..Parts::lines(Names::Columns(&COMMAND_POWER)) };

fn look(options: &Options) -> Look {
    let decimals = options.count(DECIMALS.name).and_then(|d| u8::try_from(d).ok()).unwrap_or(0);
    Look { measure: "Command Power", format: Format::Number(NumberFormat::new(decimals)), decimals: POINTS.decimals, step: true, absent: ABSENT }
}

fn parts(options: &Options) -> &'static Parts {
    let area = options.toggle(AREA.name) && options.countries(COUNTRIES.name).len() < 2;
    match (options.toggle(MAXIMUM.name), area) {
        (true, true) => &BOTH_AREA,
        (true, false) => &BOTH_LINE,
        (false, true) => &VALUE_AREA,
        (false, false) => &VALUE_LINE,
    }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    if series::single_country_tag(options).is_some() {
        widget_data::missing::met(game_model::chart_markers::POWER_SPEND_MARKERS, None, None);
    }
    series::chart(&look(options), &Lines::each(options, beside, parts(options)), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&look(options), &Lines::each(options, beside, parts(options)), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "command-power",
    view: "default",
    title: "Command Power",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &COMMAND_POWER, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its command power." }),
    program: Program::TimeChart(Stepping { project, step, trailing: chart::trailing }),
};
