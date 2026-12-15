use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::series::{self, HOLDERS, LABELS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_models::bars::{AxisChoice, BarsBuilder, BarsModel, Readout, Who};
use widget_data::model::{Paint, Valid};
use widget_data::drill::{Into, Sibling};
use widget_data::{Drillable, Format, NumberFormat, Text, TextValue, Value};
use widget_models::time_chart::TimeChartModel;

use crate::fuel_branches::{ABSENT, FUEL_BRANCHES, SHARE};
use crate::fuel_consumers::{FUEL_CONSUMERS, PRIORITY, RECEIVED, REQUESTED, consumer_key};
use views::common::chosen_slot;

pub const PROMPT: &str = "Choose a country to see its fuel by branch.";
pub const NONE_REQUESTED: &str = "No fuel requested";
pub const NO_FUEL_REQUESTED: &str = "No Fuel Requested";
const EVERY_BRANCH: &str = "Every Branch";
pub const NEED: &str = "Need";
const PRIORITY_LABEL: &str = "Priority";
const NO_NAME: &str = "Branch name not recorded";
const NOT_A_VALUE: &str = "economy.fuel-consumers holds no figure here";
pub const FUEL_DECIMALS: OptionSpec = OptionSpec { name: "fuelDecimals", label: "Fuel Decimals", kind: OptionKind::decimals(0) };

fn fuel_format(options: &Options) -> Format {
    match options.count(FUEL_DECIMALS.name).and_then(|d| u8::try_from(d).ok()).unwrap_or(0) {
        0 => Format::Integer,
        d => Format::Number(NumberFormat::new(d)),
    }
}

fn figure(state: &State, row: usize, column: usize) -> Value {
    state.table.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_A_VALUE)))
}

fn branch_bars(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let (slot, country) = chosen_slot(options, beside)?;
    let t = &state.table;
    let col = |key: &str| t.column(key).ok_or_else(|| format!("economy.fuel-consumers holds no {key} column"));
    let (name, paint, requested, received) = (col(dataset::NAME.key).map_err(views::not_recorded)?, col(dataset::PAINT.key).map_err(views::not_recorded)?, col(REQUESTED).map_err(views::not_recorded)?, col(RECEIVED).map_err(views::not_recorded)?);
    let priority = t.column(PRIORITY);
    let format = fuel_format(options);
    let mut b = BarsBuilder::race(hour, "Received", format.clone());
    b.unit("Fuel Per Day").axis(AxisChoice::Off).tracks();
    if let Some(why) = &population.refused {
        b.warn(why.as_str());
    }
    let mut over_time = Vec::new();
    let mut branches = Vec::new();
    for (at, row) in t.rows().iter().enumerate() {
        let Some(index) = row.key.as_str().strip_prefix("branch#").and_then(|index| index.parse::<u32>().ok()) else { continue };
        let Some(consumer) = t.position(&consumer_key(slot, index)) else { continue };
        let named = t.cell(at, name).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)));
        if let Some(tag) = options.country(COUNTRY.name) {
            let key = consumer_key(slot, index).0;
            let every: Arc<str> = Arc::from(TIME_VIEW.label);
            over_time.push((Arc::clone(&key), Into { ids: vec![key], name: Arc::clone(&every), title: every, view: Some(Sibling::new(TIME_VIEW.view, &[(COUNTRY.name, tag)])) }));
        }
        let who = Who::new(named, t.cell(at, paint).paint().unwrap_or(Paint::Series(u8::try_from(index % 256).unwrap_or(0))));
        let ranked = priority.and_then(|at| t.cell(consumer, at).value()).filter(|value| value.measured().is_some()).cloned();
        branches.push((consumer_key(slot, index), who, figure(state, consumer, requested), figure(state, consumer, received), ranked));
    }
    let zero = |v: &Value| v.exact().is_some_and(|n| n.is_zero());
    if !branches.is_empty() && branches.iter().all(|(_, _, need, used, _)| zero(need) && zero(used)) {
        let scope = country.text().map_or_else(|| EVERY_BRANCH.to_owned(), |name| format!("{} \u{b7} {EVERY_BRANCH}", name.as_str()));
        b.empty_because(NO_FUEL_REQUESTED, &scope);
        branches.clear();
        over_time.clear();
    }
    let shown = branches.len();
    for (key, who, need, used, ranked) in branches {
        let readout = Readout { note: Some(need_words(&need, &format)), ..Readout::of(words(&used, &format)) };
        let mut bar = b.row(key.as_str(), who, used).readout(readout);
        if let Some(value) = ranked {
            bar = bar.fact_value(PRIORITY_LABEL, value, Format::Integer);
        }
        if need.measured().is_none_or(|need| !need.is_zero()) {
            bar.target(need);
        }
    }
    b.caption(country, (shown == 0).then_some(NONE_REQUESTED));
    let mut model = b.finish().map_err(|e| e.to_string()).map_err(views::not_recorded)?;
    model.spec.0.drill = Some(Drillable { parts: over_time, ..Drillable::default() });
    Valid::new(model).map_err(|e| e.to_string()).map_err(views::not_recorded)
}

fn words(value: &Value, format: &Format) -> TextValue {
    match value {
        Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => TextValue::NotRecorded(why.clone()),
        _ => Text::new(widget_data::fact::printed(value, format).drawn).map_or_else(|_| TextValue::NotRecorded(reason(NOT_A_VALUE)), TextValue::Known),
    }
}

fn need_words(need: &Value, format: &Format) -> TextValue {
    match words(need, format) {
        TextValue::Known(figure) => Text::new(format!("{NEED} {}", figure.as_str())).map_or(TextValue::Known(figure), TextValue::Known),
        other => other,
    }
}

pub static BARS_VIEW: View = View {
    kind: "fuel-branches",
    view: "bars",
    title: "Fuel By Branch",
    group: "Economy",
    label: "Bars",
    family: Family::Bars,
    reads: &[Read { dataset: &FUEL_CONSUMERS, params: &[] }, LABELS],
    options: &[COUNTRY, FUEL_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::Stamped(views::Stamped::Bars(branch_bars)),
};

fn look() -> Look {
    Look { measure: "Received Share", format: Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS), decimals: SHARE.decimals, step: true, absent: ABSENT }
}

const PARTS: Parts = Parts::lines(Names::Labels(&FUEL_CONSUMERS));

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&look(), &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&look(), &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static TIME_VIEW: View = View {
    kind: "fuel-branches",
    view: "time",
    title: "Fuel By Branch",
    group: "Economy",
    label: "Over Time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &FUEL_BRANCHES, params: &[] }, HOLDERS, Read { dataset: &FUEL_CONSUMERS, params: &[] }],
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
