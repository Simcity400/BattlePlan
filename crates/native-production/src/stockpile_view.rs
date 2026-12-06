use dataset::State;
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Direction, Fixed, Format, Reason, TextValue, Value};
use widget_table::{Stock, StockForm, TableBuilder, TableModel, TipLine, Who};
use widget_time_chart::TimeChartModel;

use crate::organisations::filter_country_rows;
use crate::stockpile::{ABSENT, BALANCE, NEED, PRODUCED, STOCKPILE, STORED};

pub const LAYOUT: OptionSpec = OptionSpec {
    name: "layout",
    label: "Layout",
    kind: OptionKind::Choice { choices: &[("sum", "Sum"), ("parts", "Balance And Its Parts")], default: "sum" },
};
const OPTIONS: &[OptionSpec] = &[COUNTRY, LAYOUT];
const TABLE_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[] }];
const TIME_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[] }, HOLDERS, Read { dataset: &STOCKPILE, params: &[] }];
const CHOOSE: &str = "Choose a country to see its equipment stockpile.";
const MISSING: &str = "The dataset holds no equipment stockpile readings";
const EMPTY: &str = "No equipment in stockpile at this date.";
const NO_NAME: &str = "The recording holds no name for this equipment type.";

fn share(balance: &Value, need: &Value) -> Option<Fixed> {
    let (balance, need) = (balance.measured()?, need.measured()?);
    if need.is_zero() || need.is_negative() {
        return None;
    }
    let numerator = balance.units().checked_mul(10i128.checked_pow(u32::from(need.scale()))?)?;
    let denominator = need.units().checked_mul(10i128.checked_pow(u32::from(balance.scale()))?)?;
    Fixed::from_ratio(numerator, denominator)
}

fn stockpile_table(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let filtered = filter_country_rows(state, tag)?;
    let t: &Table = &filtered.table;
    let column = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (stored, produced, need, balance) = (column(STORED.key)?, column(PRODUCED.key)?, column(NEED.key)?, column(BALANCE.key)?);
    let (name, art) = (t.column(dataset::NAME.key), t.column(dataset::ART.key));
    let format = t.columns()[produced].format.clone();
    let absent = dataset::rows::reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    let first = b.who("item", "Equipment").pinned().id();
    let net = b.stock("net", "Short Or Over", t.columns()[balance].format.clone(), StockForm::Net).unsortable().priority(1).id();
    let figures = match options.choice(LAYOUT.name) {
        "parts" => b.stock("sum", "Balance A Day", format, StockForm::Balance),
        _ => b.stock("sum", "Produced \u{2212} Need = Balance", format, StockForm::Sum),
    }
    .unit("Units Per Day")
    .unsortable()
    .keep()
    .id();
    b.sort(first, Direction::Ascending);
    let read = |row: usize, at: usize| t.cell(row, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));
    for row in 0..t.len() {
        let named = match name.map(|c| t.cell(row, c)) {
            Some(Cell::Text(text)) => text.clone(),
            _ => TextValue::NotRecorded(Reason::new(NO_NAME).expect("fixed reason")),
        };
        let who = match art.map(|c| t.cell(row, c)) {
            Some(Cell::Art(a)) => Who::new(named).art(a.clone()),
            _ => Who::new(named),
        };
        let (made, needed, left) = (read(row, produced), read(row, need), read(row, balance));
        let stock = Stock { share: share(&left, &needed), produced: made, need: needed, balance: left, ai: false };
        b.row(t.rows()[row].key.as_str())
            .who(first, who)
            .stock(net, stock.clone())
            .stock(figures, stock)
            .tips(vec![TipLine::value(t.columns()[stored].label.clone(), read(row, stored), t.columns()[stored].format.clone())]);
    }
    if t.is_empty() {
        b.empty(EMPTY, None);
    }
    b.build().map_err(|e| e.to_string())
}

pub static BARS: View = View {
    kind: "equipment-stockpile",
    view: "bars",
    title: "Equipment Stockpile",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: TABLE_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(stockpile_table)),
};

const TIME_LOOK: Look = Look { measure: "In Stock", format: Format::Integer, decimals: STORED.decimals, step: true, absent: ABSENT };
const PARTS: Parts = Parts::lines(Names::Labels(&STOCKPILE));

fn project_time(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&TIME_LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step_time(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&TIME_LOOK, &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static TIME: View = View {
    kind: "equipment-stockpile",
    view: "time",
    title: "Equipment Stockpile",
    group: "Economy",
    label: "Over Time",
    family: Family::TimeChart,
    reads: TIME_READS,
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::TimeChart(Stepping { project: project_time, step: step_time, trailing: |_| None }),
};
