use dataset::rows::reason;
use dataset::{ART, NAME, PAINT, State, TAG};
use views::common::COUNTRIES;
use views::table::{Shown, TableLook, tipped};
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Column, Table, Valid};
use widget_data::{Direction, Fixed, Format, Text, TextValue, Value};
use widget_models::table::TableModel;

use crate::elections::ELECTIONS;

const HOURS_PER_DAY: i128 = 24;
const OPTIONS: &[OptionSpec] = &[COUNTRIES];
const READS: &[Read] = &[Read { dataset: &ELECTIONS, params: &[] }, views::series::LABELS];
const MISSING: &str = "Election dates were not recorded";
const ABSENT: &str = "The recording holds no election schedule for this country at this hour.";
const NON_POSITIVE_SPAN: &str = "The next election is not after the last election.";

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[Shown::Figure("term"), Shown::Figure("days"), Shown::Identity(&Shown::Date("next"))],
    sort: Some(("days", Direction::Ascending)),
    ranked: false,
    absent: ABSENT,
    missing: MISSING,
    empty: "No Upcoming Elections",
    hints: &[("days", "Days until the next election.")],
    noun: None,
    words: &[],
    why: None,
};

fn value_at(table: &Table, row: usize, column: usize) -> Value {
    table.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(ABSENT)))
}

fn cell_or_empty(table: &Table, row: usize, column: Option<usize>) -> Cell {
    column.map_or(Cell::Empty, |c| table.cell(row, c).clone())
}

fn derive_row(last: &Value, next: &Value, hour: i32) -> (Value, Value) {
    let Some(next_fixed) = next.measured() else {
        let missing = match next {
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => Value::NotRecorded(why.clone()),
            _ => Value::NotRecorded(reason(ABSENT)),
        };
        return (missing.clone(), missing);
    };
    let next_hour = next_fixed.trunc();
    let days = (next_hour.div_euclid(HOURS_PER_DAY) - i128::from(hour).div_euclid(HOURS_PER_DAY)).max(0);
    let days_value = Value::known(Fixed::integer(days));
    let term_value = match last.measured() {
        None => match last {
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => Value::NotRecorded(why.clone()),
            _ => Value::NotRecorded(reason(ABSENT)),
        },
        Some(last_fixed) => {
            let last_hour = last_fixed.trunc();
            if next_hour <= last_hour {
                Value::NotRecorded(reason(NON_POSITIVE_SPAN))
            } else {
                let span = next_hour - last_hour;
                let day_start = i128::from(hour).div_euclid(HOURS_PER_DAY) * HOURS_PER_DAY;
                let elapsed = (day_start - last_hour).clamp(0, span);
                let hundredths = elapsed.saturating_mul(10_000) / span;
                Value::known(Fixed::new(hundredths, 2).expect("scale 2 is within range"))
            }
        }
    };
    (term_value, days_value)
}

fn every(interval: &Value) -> TextValue {
    match interval.exact().and_then(|months| i64::try_from(months.trunc()).ok()) {
        Some(1) => Text::new("Every 1 month").map_or_else(|_| TextValue::NotRecorded(reason(ABSENT)), TextValue::Known),
        Some(months) => Text::new(format!("Every {months} months")).map_or_else(|_| TextValue::NotRecorded(reason(ABSENT)), TextValue::Known),
        None => TextValue::NotRecorded(interval.reason().cloned().unwrap_or_else(|| reason(ABSENT))),
    }
}

fn elections_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let source = &state.table;
    let last_col = source.column("last").ok_or_else(|| MISSING.to_owned()).map_err(views::not_recorded)?;
    let next_col = source.column("next").ok_or_else(|| MISSING.to_owned()).map_err(views::not_recorded)?;
    let (name_col, paint_col, art_col, tag_col, interval_col) = (source.column(NAME.key), source.column(PAINT.key), source.column(ART.key), source.column(TAG.key), source.column("interval"));
    let mut derived = Table::new(vec![
        Column::new(NAME.key, NAME.label),
        Column::new(PAINT.key, PAINT.label),
        Column::new(ART.key, ART.label),
        Column::new(TAG.key, TAG.label),
        Column::new("term", "Term Served").format(Format::Progress),
        Column::new("days", "Days").format(Format::Integer),
        Column::new("next", "Election"),
        Column::new("interval", "Election Interval"),
    ]);
    for i in 0..source.len() {
        let last = value_at(source, i, last_col);
        let next = value_at(source, i, next_col);
        let (term, days) = derive_row(&last, &next, hour);
        let cells = vec![
            cell_or_empty(source, i, name_col),
            cell_or_empty(source, i, paint_col),
            cell_or_empty(source, i, art_col),
            cell_or_empty(source, i, tag_col),
            Cell::Value(term),
            Cell::Value(days),
            Cell::Value(next),
            Cell::Text(every(&interval_col.map_or_else(|| Value::NotRecorded(reason(MISSING)), |c| value_at(source, i, c)))),
        ];
        derived.push(source.rows()[i].key.clone(), cells).map_err(|e| format!("{e:?}")).map_err(views::not_recorded)?;
    }
    let state = State { table: derived, missing: state.missing.clone(), population: state.population.clone() };
    tipped(&TABLE_LOOK, &["interval"], options, &state, population, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "next-elections",
    view: "default",
    title: "Next Elections",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Table(elections_table),
};
