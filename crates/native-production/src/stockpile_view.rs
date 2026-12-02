use dataset::State;
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::table::{Shown, TableLook, table};
use views::{Beside, Choose, Family, Gain, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_core::{Direction, Format};
use widget_core::model::Valid;
use widget_table::TableModel;
use widget_time_chart::TimeChartModel;

use crate::organisations::filter_country_rows;
use crate::stockpile::{ABSENT, BALANCE, NEED, PRODUCED, STOCKPILE, STORED};

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const TABLE_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[] }];
const TIME_READS: &[Read] = &[Read { dataset: &STOCKPILE, params: &[] }, HOLDERS, Read { dataset: &STOCKPILE, params: &[] }];
const CHOOSE: &str = "Choose a country to see its equipment stockpile.";

const TABLE_LOOK: TableLook = TableLook {
    who: "Equipment",
    countries: false,
    shown: &[
        Shown::Figure(STORED.key),
        Shown::Figure(PRODUCED.key),
        Shown::Figure(NEED.key),
        Shown::Figure(BALANCE.key),
    ],
    sort: Some((BALANCE.key, Direction::Ascending)),
    ranked: false,
    absent: ABSENT,
    missing: "The dataset holds no equipment stockpile readings",
    empty: "No equipment in stockpile at this date.",
};

fn stockpile_table(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let filtered = filter_country_rows(state, tag)?;
    table(&TABLE_LOOK, options, &filtered, &Population::default(), hour)
}

pub static BARS: View = View {
    kind: "equipment-stockpile",
    view: "bars",
    title: "Equipment stockpile",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: TABLE_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(stockpile_table)),
};

const TIME_LOOK: Look = Look { measure: "In stock", format: Format::Integer, decimals: STORED.decimals, step: true, absent: ABSENT };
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
    title: "Equipment stockpile",
    group: "Economy",
    label: "Over time",
    family: Family::TimeChart,
    reads: TIME_READS,
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::TimeChart(Stepping { project: project_time, step: step_time, trailing: |_| None }),
};
