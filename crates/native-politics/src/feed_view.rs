use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_core::model::{Cell, Valid};
use widget_core::{Art, Fixed, Format, TextValue, Value};
use widget_table::{Figure, TableBuilder, TableModel, Who};

use crate::feed::{FEED_LOG, column};

pub const NO_EVENTS: &str = "No events match these settings.";
const NOT_A_READING: &str = "The log holds no reading here";

const READS: &[Read] = &[Read { dataset: &FEED_LOG, params: &[] }, LABELS];

fn filter(options: &Options) -> Option<Filter> {
    views::log::countries(&FEED_LOG, "country", options, COUNTRIES.name)
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        Cell::Value(Value::NotRecorded(why)) => TextValue::NotRecorded(why.clone()),
        _ => TextValue::NotRecorded(reason(NOT_A_READING)),
    }
}

fn art_of(cell: &Cell) -> Option<Art> {
    match cell {
        Cell::Art(art) => Some(art.clone()),
        _ => None,
    }
}

fn who_item(name: TextValue, art: Option<Art>) -> Who {
    let item = Who::new(name);
    match art {
        Some(art) => item.art(art),
        None => item,
    }
}

fn amount(cell: &Cell) -> Value {
    match cell {
        Cell::Value(value) => value.clone(),
        Cell::Int(n) => Value::known(Fixed::from(*n)),
        Cell::Text(TextValue::NotApplicable(why)) => Value::NotApplicable(why.clone()),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        _ => Value::NotRecorded(reason(NOT_A_READING)),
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
        Cell::Text(text @ TextValue::NotRecorded(_)) => Some(Who::new(text.clone())),
        _ => None,
    }
}

fn hour_of(cell: &Cell, born: i32) -> i32 {
    match cell {
        Cell::Int(at) => i32::try_from(*at).unwrap_or(born),
        _ => born,
    }
}

fn end_note(page: &Page) -> String {
    if page.bounded { format!("At least {} events: some hours' events were not recorded", page.total) } else { format!("{} events", page.total) }
}

pub fn feed_table(_: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let kind = t.text("kind", "Kind").id();
    let countries = t.flags("countries", "Countries").id();
    let event = t.who("event", "Event").id();
    let figure = t.figure("amount", "Amount", Format::Amount).id();
    let category = t.text("category", "Category").id();
    t.title(FEED_LOG.title);
    for gap in &page.gaps {
        t.gap(gap.first, gap.last, reason(gap.dark.reason()));
    }
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = hour_of(&cells[column::DATE], o.born);
        let mut parties = Vec::new();
        parties.extend(who(&labels, &cells[column::ACTOR]));
        parties.extend(who(&labels, &cells[column::TARGET]));
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .text(kind, text(&cells[column::KIND]))
            .flags(countries, parties)
            .who(event, who_item(text(&cells[column::EVENT]), art_of(&cells[column::ART])))
            .figure(figure, Figure::of(amount(&cells[column::AMOUNT])))
            .text(category, text(&cells[column::CATEGORY]));
        if !o.children.is_empty() {
            r.branch();
        }
        for (n, child) in o.children.iter().enumerate() {
            let named = who(&labels, &child.cells[column::ACTOR]).into_iter().collect();
            t.row(&format!("{key}/{n}"))
                .parent(&key)
                .hour(child.hour)
                .at(date, child.hour)
                .text(kind, text(&child.cells[column::KIND]))
                .flags(countries, named)
                .who(event, Who::new(text(&child.cells[column::EVENT])))
                .figure(figure, Figure::of(amount(&child.cells[column::AMOUNT])))
                .text(category, text(&child.cells[column::CATEGORY]));
        }
    }
    t.end_note(&end_note(page));
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty(NO_EVENTS, None);
    }
    t.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "event-feed",
    view: "default",
    title: "Event feed",
    group: "Overview",
    label: "Event feed table",
    family: Family::Table,
    reads: READS,
    options: &[COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: feed_table, filter })),
};
