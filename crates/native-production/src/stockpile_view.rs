use dataset::State;
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Direction, Format, Reason, TextValue, Value};
use widget_models::table::{Kind, TableBuilder, TableModel, TipLine, Who};
use widget_models::time_chart::TimeChartModel;

use crate::organisations::filter_country_rows;
use crate::stockpile::{ABSENT, BALANCE, NEED, PRODUCED, STOCKPILE, STORED};
use crate::type_names::TYPE_NAMES;

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const TABLE_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[] }];
const TIME_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[] }, HOLDERS, Read { dataset: &STOCKPILE, params: &[] }, Read { dataset: &TYPE_NAMES, params: &[] }];
const CHOOSE: &str = "Choose a country to see its equipment stockpile.";
const MISSING: &str = "Equipment stockpiles were not recorded";
const EMPTY: &str = "No Equipment In Stockpile";
const NO_NAME: &str = "The recording holds no name for this equipment type.";

fn stockpile_table(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let filtered = filter_country_rows(state, tag)?;
    let t: &Table = &filtered.table;
    let column = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (stored, produced, need, balance) = (column(STORED.key).map_err(views::not_recorded)?, column(PRODUCED.key).map_err(views::not_recorded)?, column(NEED.key).map_err(views::not_recorded)?, column(BALANCE.key).map_err(views::not_recorded)?);
    let (name, art) = (t.column(dataset::NAME.key), t.column(dataset::ART.key));
    let format = |at: usize| t.columns()[at].format.clone();
    let absent = dataset::rows::reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    b.noun("Equipment Type", "Equipment Types");
    let first = b.who("item", "Equipment").pinned().id();
    let made = b.figure(PRODUCED.key, PRODUCED.label, format(produced)).unit("Units").priority(3).absent(absent.clone()).id();
    let needed = b.figure(NEED.key, NEED.label, format(need)).unit("Units").priority(2).absent(absent.clone()).id();
    let left = b.figure_as(BALANCE.key, BALANCE.label, format(balance), Kind::TwoWay).unit("Units").priority(1).keep().absent(absent.clone()).id();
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
        b.row(t.rows()[row].key.as_str())
            .who(first, who)
            .value(made, read(row, produced))
            .value(needed, read(row, need))
            .value(left, read(row, balance))
            .tips(vec![TipLine::value(t.columns()[stored].label.clone(), read(row, stored), format(stored))]);
    }
    if t.is_empty() {
        b.empty(EMPTY, None);
    }
    b.build().map_err(views::not_built)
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
const PARTS: Parts = Parts::lines(Names::LabelsOr(&STOCKPILE, &TYPE_NAMES));

fn project_time(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&TIME_LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step_time(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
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
