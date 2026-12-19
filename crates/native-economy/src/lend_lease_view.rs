use dataset::State;
use views::table::{Shown, TableLook, table};
use views::common::COUNTRIES;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Column, Table, Valid};
use widget_data::value::Wording;
use widget_data::{Direction, Format, NumberFormat, Text, TextValue, Value};
use widget_models::table::TableModel;

use crate::lend_lease::LEND_LEASE;
use crate::parties::{Party, kept};
use crate::lend_lease_balance_view::AMOUNT_DECIMALS;

const READS: &[Read] = &[Read { dataset: &LEND_LEASE, params: &[] }, views::series::LABELS];

pub const BOTH: &str = "both";
pub const SENT: &str = "sent";
pub const RECEIVED: &str = "received";

pub const DIRECTION: OptionSpec = OptionSpec { name: "direction", label: "Direction", kind: OptionKind::Choice { choices: &[(BOTH, "Sent And Received"), (SENT, "Sent"), (RECEIVED, "Received")], default: BOTH } };

pub fn empty_title(direction: &str) -> &'static str {
    match direction {
        SENT => "No Lend-Lease Sent",
        RECEIVED => "No Lend-Lease Received",
        _ => "No Active Lend-Lease Agreements",
    }
}

const RECEIVER: Party = Party::Partner { name: "receiver", art: "receiver-art" };

fn parties(direction: &str) -> &'static [Party] {
    match direction {
        SENT => &[Party::Own],
        RECEIVED => &[RECEIVER],
        _ => &[Party::Own, RECEIVER],
    }
}

const LOOK: TableLook = TableLook {
    who: "From",
    countries: false,
    shown: &[
        Shown::Identity(&Shown::Who { name: "receiver", art: "receiver-art" }),
        Shown::Identity(&Shown::Who { name: "equipment", art: "equipment-art" }),
        Shown::Text(SCHEDULE),
        Shown::Fixed { key: "delivered", decimals: AMOUNT_DECIMALS },
        Shown::Fixed { key: "lost", decimals: AMOUNT_DECIMALS },
        Shown::Date("last"),
        Shown::Date("since"),
    ],
    sort: Some(("delivered", Direction::Descending)),
    ranked: false,
    absent: "This lend-lease agreement was not recorded at this hour",
    missing: "The dataset holds no lend-lease agreements",
    empty: "No Active Lend-Lease Agreements",
    noun: Some(("Agreement", "Agreements")),
    words: &[],
    tones: &[],
    every_bar: false,
};

const SCHEDULE: &str = "schedule";
const SCHEDULE_LABEL: &str = "Schedule";
const PER_MONTH: &str = "/mo";
const UNSAID: &str = "The schedule could not be written";

fn schedule(cell: &Cell) -> TextValue {
    match cell.value() {
        Some(Value::NotApplicable(why)) if why.wording() == Wording::Explanation => TextValue::NotApplicable(why.clone()),
        Some(Value::NotApplicable(why)) => Text::new(why.as_str()).map_or_else(|_| TextValue::NotRecorded(dataset::rows::reason(UNSAID)), TextValue::Known),
        Some(Value::NotRecorded(why)) => TextValue::NotRecorded(why.clone()),
        Some(Value::Pending(why)) => TextValue::Pending(why.clone()),
        Some(value) => value
            .measured()
            .and_then(|n| widget_data::format::format_shown(n, &Format::Number(NumberFormat::new(3))).ok())
            .and_then(|n| Text::new(format!("{n}{PER_MONTH}")).ok())
            .map_or_else(|| TextValue::NotRecorded(dataset::rows::reason(UNSAID)), TextValue::Known),
        None => TextValue::NotRecorded(dataset::rows::reason(UNSAID)),
    }
}

fn scheduled(state: &State) -> Result<State, String> {
    let t = &state.table;
    let Some(monthly) = t.column("monthly") else { return Ok(state.clone()) };
    let mut columns = t.columns().to_vec();
    if let Some(to) = t.column("receiver") {
        columns[to].label = "To".into();
    }
    columns.push(Column::new(SCHEDULE, SCHEDULE_LABEL));
    let mut out = Table::new(columns);
    for row in t.rows() {
        let mut cells = row.cells.to_vec();
        cells.push(Cell::Text(schedule(&row.cells[monthly])));
        out.push(row.key.clone(), cells).map_err(|e| format!("{e:?}"))?;
    }
    Ok(State { table: out, missing: state.missing.clone(), population: state.population.clone() })
}

fn lend_lease_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let direction = options.choice(DIRECTION.name);
    let shown = kept(state, options, beside, parties(direction));
    let look = TableLook { empty: empty_title(direction), ..LOOK };
    table(&look, options, &scheduled(&shown).map_err(views::not_recorded)?, population, beside, hour)
}

pub static LEND_LEASE_VIEW: View = View {
    kind: "lend-lease-agreements",
    view: "default",
    title: "Lend-Lease Agreements",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[COUNTRIES, DIRECTION],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(lend_lease_table)),
};
