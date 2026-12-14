use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRIES as CHOSEN;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Bound, Fixed, Format, NumberFormat, TextValue, Value};
use widget_models::table::{Figure, Status, StatusMark, TableBuilder, TableModel, Tone, Who};

use crate::ledger::{self, LEDGER};
use crate::market::FIXED5;

const READS: &[Read] = &[Read { dataset: &LEDGER, params: &[] }, LABELS];

pub const EMPTY: &str = "No Matching Market Contracts";
pub const EMPTY_UNFILTERED: &str = "No Market Contracts";
const NOT_A_FIGURE: &str = "Not recorded at this hour";


fn filter(options: &Options) -> Option<Filter> {
    views::log::countries(&LEDGER, "country", options, CHOSEN.name)
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(value) => value.clone(),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        _ => Value::NotApplicable(reason(NOT_A_FIGURE)),
    }
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        _ => TextValue::NotRecorded(reason(NOT_A_FIGURE)),
    }
}

fn who(labels: &Labels, cell: &Cell) -> Option<Who> {
    match cell {
        Cell::Int(slot) => {
            let (name, paint, art) = labels.who(u64::try_from(*slot).ok()?);
            let who = Who::new(name);
            let who = match paint {
                Some(paint) => who.paint(paint),
                None => who,
            };
            Some(match art {
                Some(art) => who.art(art),
                None => who,
            })
        }
        Cell::Text(text) => Some(Who::new(text.clone())),
        _ => None,
    }
}

fn status(cell: &Cell) -> Status {
    let word = text(cell);
    let (mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(ledger::CONTRACT_STARTED) => (StatusMark::Half, Tone::Positive),
        Some(ledger::REQUEST_POSTED) => (StatusMark::Outline, Tone::Accent),
        Some(ledger::DELIVERY | ledger::PAYMENT) => (StatusMark::Fill, Tone::Plain),
        Some(ledger::CONTRACT_ENDED | ledger::REQUEST_ENDED) => (StatusMark::Dash, Tone::Grey),
        _ => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

fn signed(paid: Value, buyer: bool) -> Value {
    if !buyer {
        return paid;
    }
    match paid {
        Value::Known(n) => Fixed::ZERO.checked_sub(n.get()).map_or(Value::Known(n), Value::known),
        Value::Partial { value, reason, bound } => match Fixed::ZERO.checked_sub(value).ok() {
            Some(negated) => Value::Partial { value: negated, reason, bound: if bound == Bound::AtLeast { Bound::Partial } else { bound } },
            None => Value::Partial { value, reason, bound },
        },
        other => other,
    }
}

pub(crate) fn equipment_who(cells: &[Cell]) -> Who {
    let name = match text(&cells[ledger::EQUIPMENT]) {
        TextValue::NotRecorded(why) => TextValue::Partial { text: widget_data::Text::new(widget_data::missing::NAME_NOT_RECORDED).expect("a fixed name"), reason: why, bound: Bound::Partial },
        other => other,
    };
    match &cells[ledger::ART] {
        Cell::Art(art) => Who::new(name).art(art.clone()),
        _ => Who::new(name),
    }
}

pub fn ledger_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let chosen = filter(options);
    let amount = Format::Number(NumberFormat::new(FIXED5));
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").keep().id();
    let equipment = t.who("equipment", "Equipment").keep().id();
    let parties = t.flags("parties", "Seller And Buyer").led().id();
    let delivered = t.figure("delivered", "Delivered", amount.clone()).id();
    let paid = t.figure("paid", "Paid", amount).unit("CIC").id();
    let state = t.status("status", "Status").keep().id();
    t.title(LEDGER.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = |cell: &Cell| match cell {
            Cell::Int(at) => i32::try_from(*at).unwrap_or(o.born),
            _ => o.born,
        };
        let buyer_chosen = chosen.as_ref().is_some_and(|f| matches!(cells[ledger::BUYER], Cell::Int(at) if u64::try_from(at).ok().is_some_and(|slot| f.contains(slot))));
        let seller_chosen = chosen.as_ref().is_some_and(|f| matches!(cells[ledger::SELLER], Cell::Int(at) if u64::try_from(at).ok().is_some_and(|slot| f.contains(slot))));
        let bought = buyer_chosen && !seller_chosen;
        let mut party = vec![];
        party.extend(who(&labels, &cells[ledger::SELLER]));
        party.extend(who(&labels, &cells[ledger::BUYER]));
        let item = equipment_who(cells);
        let r = t
            .row(&key)
            .hour(when(&cells[ledger::DATE]))
            .at(date, when(&cells[ledger::DATE]))
            .who(equipment, item)
            .flags(parties, party)
            .figure(delivered, Figure::of(value(&cells[ledger::DELIVERED])).out_of(value(&cells[ledger::CONTRACTED])))
            .figure(paid, Figure::of(signed(value(&cells[ledger::PAID]), bought)))
            .status(state, status(&cells[ledger::STATUS]));
        if !o.children.is_empty() {
            r.branch();
        }
        for (n, child) in o.children.iter().enumerate() {
            let cells = &child.cells;
            let item = equipment_who(cells);
            t.row(&format!("{key}/{n}"))
                .parent(&key)
                .hour(child.hour)
                .at(date, child.hour)
                .who(equipment, item)
                .flags(parties, Vec::new())
                .figure(delivered, Figure::of(value(&cells[ledger::DELIVERED])))
                .figure(paid, Figure::of(signed(value(&cells[ledger::PAID]), bought)))
                .status(state, status(&cells[ledger::STATUS]));
        }
    }
    t.counted(page.total, "Contract", "Contracts");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none_among(options, CHOSEN.name, beside, page, |names| format!("No market contracts involve {names}"), "No market contracts have been made");
        t.empty_matching(EMPTY, EMPTY_UNFILTERED, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static LEDGER_VIEW: View = View {
    kind: "market-ledger",
    view: "default",
    title: "Market Ledger",
    group: "Economy",
    label: "Ledger",
    family: Family::Table,
    reads: READS,
    options: &[CHOSEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: ledger_table, filter })),
};
