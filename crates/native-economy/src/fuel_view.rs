use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, COUNTRY};
use views::series::{self, Axis, HOLDERS, LABELS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_data::model::{Paint, Valid};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};
use widget_models::bars::{AxisChoice, BarsBuilder, BarsModel, Who};
use widget_models::time_chart::{Role, TimeChartModel};

use crate::fuel::{ABSENT, CAPACITY_PART, FUEL, FUEL_COL, FUEL_PART, FUEL_SCALE};
use crate::fuel_day::{self, FUEL_DAY, GAINS, INCOMING, NET, OUTGOING, RECEIVED, REST, UNIDENTIFIED, country_key};
use views::common::chosen_slot;

pub const PROMPT: &str = "Choose a country to see its fuel.";

pub const CAPACITY: OptionSpec = OptionSpec { name: "capacity", label: "Capacity", kind: OptionKind::Toggle { default: true } };
pub const AREA: OptionSpec = OptionSpec { name: "area", label: "Area Fill", kind: OptionKind::Toggle { default: true } };
pub const DECIMALS: OptionSpec = OptionSpec { name: "decimals", label: "Fuel Decimals", kind: OptionKind::decimals(0) };
pub const OPTIONS: &[OptionSpec] = &[COUNTRIES, COUNTRY, CAPACITY, AREA, DECIMALS, views::chart::LEGEND, views::chart::HIDDEN];

const LINES: Parts = Parts::lines(Names::Arted(&FUEL, &[("GFX_fuel", Paint::Series(0))]));
const PARTS_BOTH_LINE: Parts = Parts { drawn: &[(FUEL_PART, Role::Primary), (CAPACITY_PART, Role::Ceiling)], ..LINES };
const PARTS_BOTH_AREA: Parts = Parts { area: true, ..PARTS_BOTH_LINE };
const PARTS_FUEL_LINE: Parts = Parts { drawn: &[(FUEL_PART, Role::Primary)], ..LINES };
const PARTS_FUEL_AREA: Parts = Parts { area: true, ..PARTS_FUEL_LINE };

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

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::each(options, beside, parts(options)).opens_one(options, DAY.view)
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart_scaled(&look(options), FUEL_SCALE, Axis::FromZero, &lines(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step_scaled(&look(options), FUEL_SCALE, &lines(options, beside), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "fuel",
    view: "default",
    title: "Fuel",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &FUEL, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

const GAINED: &str = "Gained";
const BURNED: &str = "Burned";
const PER_DAY: &str = "Fuel Per Day";
const NOTHING: &str = "Total";
const NO_DAY: &str = "No fuel day recorded";
const NOT_A_VALUE: &str = "economy.fuel-day holds no figure here";

fn day(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    views::recorded(state)?;
    let (slot, _) = chosen_slot(options, beside)?;
    let table = &state.table;
    let row = table.position(&country_key(u32::try_from(slot).unwrap_or(u32::MAX))).ok_or(NO_DAY).map_err(views::not_recorded)?;
    let figure = |key: &str| table.column(key).and_then(|at| table.cell(row, at).value().cloned()).unwrap_or_else(|| Value::NotRecorded(reason(NOT_A_VALUE)));
    let daily_gain = figure(fuel_day::GAINED);
    if let Value::NotRecorded(why) = &daily_gain
        && FUEL_DAY.columns.iter().all(|col| col.key == fuel_day::READ_HOUR || figure(col.key) == daily_gain)
    {
        return Err(views::not_recorded(why));
    }
    let label = |key: &str| FUEL_DAY.columns.iter().find(|spec| spec.key == key).map_or("", |spec| spec.label);
    let format = look(options).format;
    let mut b = BarsBuilder::race(hour, FUEL_COL.label, format.clone());
    b.unit(PER_DAY).axis(AxisChoice::Off);
    let gained: Vec<&str> = match figure(UNIDENTIFIED) {
        Value::NotApplicable(_) => GAINS.into_iter().chain([INCOMING]).collect(),
        _ => vec![UNIDENTIFIED, INCOMING],
    };
    let burned: Vec<&str> = RECEIVED.into_iter().chain([OUTGOING, REST]).collect();
    for (side, whole, keys, paint) in [(GAINED, fuel_day::GAINED, gained, Paint::Series(0)), (BURNED, fuel_day::BURNED, burned, Paint::Series(3))] {
        b.section(side, side);
        let used = |key: &str, amount: Fixed| if key == REST { amount.signum() > 0 } else { !amount.is_zero() };
        let held: Vec<&str> = keys.into_iter().filter(|key| figure(key).measured().is_none_or(|amount| used(key, amount))).collect();
        for key in &held {
            b.row(&format!("{side}/{key}"), Who::new(TextValue::from_option(Some(label(key)), reason(NOT_A_VALUE)), paint), figure(key));
        }
        if held.is_empty() {
            b.row(&format!("{side}/{whole}"), Who::new(TextValue::from_option(Some(NOTHING), reason(NOT_A_VALUE)), paint), figure(whole));
        }
    }
    let net = figure(NET);
    let balance = net.measured().map(|_| format!("{} {}", label(NET), widget_data::fact::printed(&net, &format).drawn));
    if let Some(balance) = balance {
        b.caption(TextValue::from_option(Some(balance.as_str()), reason(NOT_A_VALUE)), None);
    }
    b.build().map_err(|e| e.to_string()).map_err(views::not_recorded)
}

pub static DAY: View = View {
    kind: "fuel",
    view: "day",
    title: "Fuel",
    label: "One Day",
    family: Family::Bars,
    reads: &[Read { dataset: &FUEL_DAY, params: &[] }, LABELS],
    options: &[COUNTRY, DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::Stamped(views::Stamped::Bars(day)),
};
