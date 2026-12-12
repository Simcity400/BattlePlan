use views::common::{COUNTRIES, COUNTRY};
use views::series::{self, Axis, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::{Format, NumberFormat};
use widget_data::model::Valid;
use widget_models::time_chart::{Role, TimeChartModel};

use crate::fuel::{ABSENT, CAPACITY_PART, FUEL, FUEL_PART, FUEL_SCALE};

pub const PROMPT: &str = "Choose a country to see its fuel.";
pub const DETAIL: &str = "economy:fuel";

pub const CAPACITY: OptionSpec = OptionSpec { name: "capacity", label: "Capacity", kind: OptionKind::Toggle { default: true } };
pub const AREA: OptionSpec = OptionSpec { name: "area", label: "Area Fill", kind: OptionKind::Toggle { default: true } };
pub const DECIMALS: OptionSpec = OptionSpec { name: "decimals", label: "Fuel Decimals", kind: OptionKind::Count { min: 0, max: 5, default: Some(0) } };
pub const OPTIONS: &[OptionSpec] = &[COUNTRIES, COUNTRY, CAPACITY, AREA, DECIMALS];

const PARTS_BOTH_AREA: Parts = Parts { area: true, drawn: &[(FUEL_PART, Role::Primary), (CAPACITY_PART, Role::Ceiling)], ..Parts::lines(Names::Columns(&FUEL)) };
const PARTS_BOTH_LINE: Parts = Parts { area: false, drawn: &[(FUEL_PART, Role::Primary), (CAPACITY_PART, Role::Ceiling)], ..Parts::lines(Names::Columns(&FUEL)) };
const PARTS_FUEL_AREA: Parts = Parts { area: true, drawn: &[(FUEL_PART, Role::Primary)], ..Parts::lines(Names::Columns(&FUEL)) };
const PARTS_FUEL_LINE: Parts = Parts { area: false, drawn: &[(FUEL_PART, Role::Primary)], ..Parts::lines(Names::Columns(&FUEL)) };

fn look(options: &Options) -> Look {
    let format = match options.count(DECIMALS.name).and_then(|d| u8::try_from(d).ok()).unwrap_or(0) {
        0 => Format::Integer,
        d => Format::Number(NumberFormat::new(d).fixed()),
    };
    Look { measure: "Fuel", format, decimals: FUEL_SCALE.decimals(), step: false, absent: ABSENT }
}

fn parts(options: &Options) -> &'static Parts {
    match (options.toggle(CAPACITY.name), options.toggle(AREA.name)) {
        (true, true) => &PARTS_BOTH_AREA,
        (true, false) => &PARTS_BOTH_LINE,
        (false, true) => &PARTS_FUEL_AREA,
        (false, false) => &PARTS_FUEL_LINE,
    }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let model = series::chart_scaled(&look(options), FUEL_SCALE, Axis::FromZero, &Lines::each(options, beside, parts(options)), slice, hour)?;
    let chosen = options.countries(COUNTRIES.name);
    let one = if chosen.len() < 2 { chosen.first().map(|tag| &**tag).or(options.country(COUNTRY.name)) } else { None };
    widget_models::time_chart::linked(model, DETAIL, one).map_err(views::not_built)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step_scaled(&look(options), FUEL_SCALE, &Lines::each(options, beside, parts(options)), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "fuel",
    view: "default",
    title: "Fuel",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &FUEL, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
