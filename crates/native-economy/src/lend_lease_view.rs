use dataset::State;
use views::table::{row_who, withheld};
use views::common::COUNTRIES;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::value::Wording;
use widget_data::{Direction, Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_models::table::{Figure, TableBuilder, TableModel, TipLine, TipTone, Tone};

use crate::lend_lease::LEND_LEASE;
use crate::parties::{Party, kept};
use crate::lend_lease_balance_view::AMOUNT_DECIMALS;

const READS: &[Read] = &[Read { dataset: &LEND_LEASE, params: &[] }, views::series::LABELS];

pub const BOTH: &str = "both";
pub(crate) const SENT: &str = "sent";
pub const RECEIVED: &str = "received";

pub const DIRECTION: OptionSpec = OptionSpec { name: "direction", label: "Direction", kind: OptionKind::Choice { choices: &[(BOTH, "Sent And Received"), (SENT, "Sent"), (RECEIVED, "Received")], default: BOTH } };

pub(crate) fn empty_title(direction: &str) -> &'static str {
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

const PER_MONTH: &str = "/mo";
const UNSAID: &str = "The schedule could not be written";

fn schedule(cell: &Cell, completed_equipment: bool) -> TextValue {
    match cell.value() {
        Some(Value::NotApplicable(why)) if why.wording() == Wording::Explanation => {
            if completed_equipment { crate::market::text("Once") } else { TextValue::NotApplicable(why.clone()) }
        }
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

fn delivery(delivered: Value, lost: &Value, once: Option<&Value>, format: &Format) -> Figure {
    let Some(amount) = once.and_then(Value::exact).filter(|n| *n > Fixed::ZERO) else {
        return Figure::of(delivered);
    };
    if delivered.is_zero() && lost.is_zero() {
        let received = TipLine::value("Received", delivered, format.clone()).tone(TipTone::Muted);
        return Figure { tip_label: Some("Agreed".into()), tips: [received].into(), ..Figure::of(Value::known(amount)) };
    }
    let agreed = TipLine::value("Agreed", Value::known(amount), format.clone());
    Figure { tips: [agreed].into(), ..Figure::of(delivered) }
}

fn lend_lease_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let direction = options.choice(DIRECTION.name);
    let shown = kept(state, options, beside, parties(direction));
    let t = &shown.table;
    let column = |key: &str| t.column(key).ok_or_else(|| views::not_recorded(format!("The agreement has no {key} column")));
    let monthly = column("monthly")?;
    let delivered = column("delivered")?;
    let lost = column("lost")?;
    let once = t.column("once");
    let last = column("last")?;
    let since = column("since")?;
    let format = Format::Number(NumberFormat::new(AMOUNT_DECIMALS).fixed());
    let mut b = TableBuilder::new(hour);
    let from = b.who("item", "From").pinned().id();
    let to = b.who("receiver", "To").keep().id();
    let equipment = b.who("equipment", "Equipment").keep().id();
    let terms = b.text("schedule", "Schedule").id();
    let amount = b.figure("delivered", "Delivered", format.clone()).bars().id();
    let losses = b.figure("lost", "Lost On The Way", format.clone()).bars().id();
    let latest = b.date("last", "Last").id();
    let start = b.date("since", "Since").id();
    b.sort(amount, Direction::Descending);
    b.noun("Agreement", "Agreements");
    if t.is_empty() {
        b.empty(empty_title(direction));
    }
    if let Some(warning) = withheld(population) {
        b.warn(&warning);
    }

    let (name, paint, art) = (t.column(dataset::NAME.key), t.column(dataset::PAINT.key), t.column(dataset::ART.key));
    let receiver = column("receiver")?;
    let design = column("equipment")?;
    let receiver_art = t.column("receiver-art");
    let design_art = t.column("equipment-art");
    for (i, row) in t.rows().iter().enumerate() {
        let value = |at: usize| row.cells[at].value().cloned().unwrap_or_else(|| Value::NotRecorded(dataset::rows::reason("This agreement value was not recorded")));
        let sent = value(delivered);
        let sunk = value(lost);
        let is_design = row.key.as_str().split_once(':').is_some_and(|(_, variant)| variant.parse::<u64>().is_ok());
        let shipped = [&sent, &sunk].iter().any(|v| v.measured().is_some_and(|n| !n.is_zero()));
        let frequency = schedule(&row.cells[monthly], is_design && shipped);
        let quantity = delivery(sent, &sunk, once.and_then(|at| row.cells[at].value()), &format);
        b.row(row.key.as_str())
            .who(from, row_who(t, i, name, paint, art, None))
            .who(to, row_who(t, i, Some(receiver), None, receiver_art, None))
            .who(equipment, row_who(t, i, Some(design), None, design_art, None))
            .text(terms, frequency)
            .figure(amount, quantity)
            .figure(losses, Figure::of(sunk).marked(Tone::Negative))
            .date(latest, value(last))
            .date(start, value(since));
    }
    b.build().map_err(views::not_built)
}

pub(crate) static LEND_LEASE_VIEW: View = View {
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
