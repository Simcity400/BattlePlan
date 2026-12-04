use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_core::model::{Cell, Valid};
use widget_core::{Art, Format, TextValue, Value};
use widget_table::{Figure, Status, StatusMark, TableBuilder, TableModel, Tone, Who};

use crate::feed_logs::{self, CHOICES, DECISIONS, choice, decision};

pub const NO_DECISIONS: &str = "No decisions match these settings.";
pub const NO_CHOICES: &str = "No events match these settings.";
pub const EVENT_DETAIL: &str = "politics:event";
pub const DECISION_DETAIL: &str = "politics:decision";
pub const VIEW: &str = "View";
const NOT_A_READING: &str = "The log holds no reading here";

const DECISION_READS: &[Read] = &[Read { dataset: &DECISIONS, params: &[] }, LABELS];
const CHOICE_READS: &[Read] = &[Read { dataset: &CHOICES, params: &[] }, LABELS];

fn decision_filter(options: &Options) -> Option<Filter> {
    views::log::country(&DECISIONS, "country", options, CHOSEN.name)
}

fn choice_filter(options: &Options) -> Option<Filter> {
    views::log::country(&CHOICES, "country", options, CHOSEN.name)
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        Cell::Value(Value::NotRecorded(why)) => TextValue::NotRecorded(why.clone()),
        _ => TextValue::NotRecorded(reason(NOT_A_READING)),
    }
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(value) => value.clone(),
        _ => Value::NotRecorded(reason(NOT_A_READING)),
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

fn hour_of(cell: &Cell, born: i32) -> i32 {
    match cell {
        Cell::Int(at) => i32::try_from(*at).unwrap_or(born),
        _ => born,
    }
}

fn status(cell: &Cell) -> Status {
    let word = text(cell);
    let (mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(feed_logs::ACTIVE) => (StatusMark::Dot, Tone::Positive),
        Some(feed_logs::AVAILABLE_WORD) => (StatusMark::Dot, Tone::Plain),
        Some(feed_logs::TAKEN | feed_logs::DONE | feed_logs::CHOSEN) => (StatusMark::Fill, Tone::Plain),
        Some(feed_logs::FAILED_WORD) => (StatusMark::Outline, Tone::Negative),
        Some(feed_logs::ABORTED_WORD | feed_logs::CANCELLED_WORD | feed_logs::TIMED_OUT_WORD | feed_logs::REMOVED_WORD | feed_logs::REENABLE_COOLDOWN_WORD) => (StatusMark::Outline, Tone::Grey),
        _ => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

pub fn subject(row: &dataset::log_read::Row) -> String {
    format!("{}-{}@{}", row.occurrence.born, row.occurrence.id, row.position)
}

pub fn parse_subject(subject: &str) -> Option<(i32, u64, u64)> {
    let (occurrence, position) = subject.split_once('@')?;
    let (born, id) = occurrence.rsplit_once('-')?;
    Some((born.parse().ok()?, id.parse().ok()?, position.parse().ok()?))
}

pub fn days_left(row: &[Cell], hour: i32) -> Value {
    let active = text(&row[decision::STATUS]).text().is_some_and(|t| t.as_str() == feed_logs::ACTIVE);
    let timer = match &row[decision::TIMER] {
        Cell::Value(value) => value.exact().and_then(|days| i64::try_from(days.trunc()).ok()),
        _ => None,
    };
    match (active, timer, &row[decision::TIMER_FROM]) {
        (true, Some(days), Cell::Int(from)) => {
            let left = (from.saturating_add(days.saturating_mul(24)).saturating_sub(i64::from(hour)) + 23).div_euclid(24);
            if left > 0 { Value::known(widget_core::Fixed::from(left)) } else { Value::NotApplicable(reason("The timer has run out")) }
        }
        (true, None, _) => Value::NotApplicable(reason("The decision has no timer")),
        _ => Value::NotApplicable(reason("The decision is not active")),
    }
}

fn end_note(page: &Page, noun: &str) -> String {
    format!("{} {noun}", page.total)
}

pub fn decisions_table(_: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let name = t.who("decision", "Decision").id();
    let category = t.text("category", "Category").id();
    let countries = t.flags("countries", "Countries").id();
    let state = t.status("status", "Status").id();
    let left = t.figure("left", "Days left", Format::Integer).id();
    let pp = t.figure("pp-cost", "PP cost", Format::Amount).id();
    let cp = t.figure("cp-cost", "CP cost", Format::Amount).id();
    let view = t.action("view", VIEW).id();
    t.title(DECISIONS.title);
    for gap in &page.gaps {
        t.gap(gap.first, gap.last, reason(gap.dark.reason()));
    }
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = hour_of(&cells[decision::DATE], o.born);
        let mut parties = Vec::new();
        parties.extend(who(&labels, &cells[decision::ACTOR]));
        parties.extend(who(&labels, &cells[decision::TARGET]));
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .who(name, who_item(text(&cells[decision::NAME]), art_of(&cells[decision::ART])))
            .text(category, text(&cells[decision::CATEGORY]))
            .flags(countries, parties)
            .status(state, status(&cells[decision::STATUS]))
            .figure(left, Figure::of(days_left(cells, hour)))
            .figure(pp, Figure::of(value(&cells[decision::PP_COST])))
            .figure(cp, Figure::of(value(&cells[decision::CP_COST])))
            .action(view, VIEW)
            .detail(DECISION_DETAIL, &subject(row));
        if !o.children.is_empty() {
            r.branch();
        }
        for (n, child) in o.children.iter().enumerate() {
            t.row(&format!("{key}/{n}"))
                .parent(&key)
                .hour(child.hour)
                .at(date, child.hour)
                .who(name, Who::new(text(&child.cells[decision::NAME])))
                .text(category, text(&child.cells[decision::CATEGORY]))
                .flags(countries, Vec::new())
                .status(state, status(&child.cells[decision::STATUS]))
                .figure(left, Figure::of(Value::NotApplicable(reason(feed_logs::NOT_AN_OCCURRENCE))))
                .figure(pp, Figure::of(value(&child.cells[decision::PP_COST])))
                .figure(cp, Figure::of(value(&child.cells[decision::CP_COST])));
        }
    }
    t.end_note(&end_note(page, "decisions"));
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty(NO_DECISIONS, None);
    }
    t.build().map_err(|e| e.to_string())
}

pub fn choices_table(_: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let name = t.who("event", "Event").id();
    let kind = t.text("kind", "Kind").id();
    let country = t.flags("country", "Country").id();
    let option = t.text("choice", "Choice").id();
    let resolved = t.date("resolved", "Resolved").absent(reason(feed_logs::AWAITING)).id();
    let description = t.text("description", "Description").id();
    let view = t.action("view", VIEW).id();
    t.title(CHOICES.title);
    for gap in &page.gaps {
        t.gap(gap.first, gap.last, reason(gap.dark.reason()));
    }
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = hour_of(&cells[choice::DATE], o.born);
        let mut parties = Vec::new();
        parties.extend(who(&labels, &cells[choice::RECEIVER]));
        parties.extend(who(&labels, &cells[choice::SENDER]));
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .who(name, who_item(text(&cells[choice::NAME]), art_of(&cells[choice::ART])))
            .text(kind, text(&cells[choice::KIND]))
            .flags(country, parties)
            .text(option, text(&cells[choice::OPTION]))
            .text(description, text(&cells[choice::DESCRIPTION]))
            .action(view, VIEW)
            .detail(EVENT_DETAIL, &subject(row));
        let r = match &cells[choice::RESOLVED] {
            Cell::Int(at) => r.at(resolved, i32::try_from(*at).unwrap_or(when)),
            _ => r,
        };
        if !o.children.is_empty() {
            r.branch();
        }
        for (n, child) in o.children.iter().enumerate() {
            t.row(&format!("{key}/{n}"))
                .parent(&key)
                .hour(child.hour)
                .at(date, child.hour)
                .who(name, Who::new(text(&child.cells[choice::NAME])))
                .text(kind, text(&child.cells[choice::KIND]))
                .flags(country, Vec::new())
                .text(option, text(&child.cells[choice::OPTION]))
                .text(description, text(&child.cells[choice::DESCRIPTION]));
        }
    }
    t.end_note(&end_note(page, "events"));
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty(NO_CHOICES, None);
    }
    t.build().map_err(|e| e.to_string())
}

pub static DECISIONS_VIEW: View = View {
    kind: "decisions",
    view: "default",
    title: "Decisions",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: DECISION_READS,
    options: &[CHOSEN],
    choose: None,
    program: Program::Log(LogProgram { project: decisions_table, filter: decision_filter }),
};

pub static CHOICES_VIEW: View = View {
    kind: "event-choices",
    view: "default",
    title: "Event choices",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: CHOICE_READS,
    options: &[CHOSEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: choices_table, filter: choice_filter })),
};
