use std::sync::Arc;

use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::{label, reason};
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::raid_log::{
    DATE, OUTCOME_NOT_RECORDED, PLACE, PREPARATION, RAID_LOG, RAID_TYPE, RAIDER, STATUS, STATUS_ASSEMBLING, STATUS_CANCELLED, STATUS_CRITICAL_SUCCESS, STATUS_FAILED, STATUS_IN_PROGRESS, STATUS_LIMITED_SUCCESS,
    STATUS_PREPARED, STATUS_PREPARING, STATUS_SUCCEEDED, VICTIM,
};

const READS: &[Read] = &[Read { dataset: &RAID_LOG, params: &[] }, LABELS];

pub const EMPTY: &str = "No Matching Raids";
pub const EMPTY_UNFILTERED: &str = "No Raids";
const NOT_TEXT: &str = "Not recorded";

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&RAID_LOG, "country", options, CHOSEN.name)
}

fn text_of(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(t) => t.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        Cell::Value(Value::NotRecorded(why)) => TextValue::NotRecorded(why.clone()),
        Cell::Value(Value::Pending(why)) => TextValue::Pending(why.clone()),
        _ => TextValue::NotRecorded(label(NOT_TEXT)),
    }
}

fn who_of(labels: &Labels, cell: &Cell) -> Option<Who> {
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

fn status_of(cell: &Cell) -> Status {
    let word = text_of(cell);
    let (mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(STATUS_ASSEMBLING | STATUS_PREPARING) => (StatusMark::Outline, Tone::Accent),
        Some(STATUS_PREPARED | STATUS_IN_PROGRESS) => (StatusMark::Half, Tone::Positive),
        Some(STATUS_SUCCEEDED | STATUS_CRITICAL_SUCCESS) => (StatusMark::Fill, Tone::Positive),
        Some(STATUS_LIMITED_SUCCESS) => (StatusMark::Fill, Tone::Plain),
        Some(STATUS_FAILED | STATUS_CANCELLED) => (StatusMark::Cross, Tone::Grey),
        _ => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

fn preparation_text(cells: &[Cell]) -> TextValue {
    let status = text_of(&cells[STATUS]);
    let suffix = if status.text().map(|t| t.as_str()) == Some(STATUS_PREPARED) { "prepared" } else { "preparing" };
    match &cells[PREPARATION] {
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        Cell::Value(Value::NotRecorded(why)) => TextValue::NotRecorded(why.clone()),
        Cell::Value(Value::Pending(why)) => TextValue::Pending(why.clone()),
        Cell::Value(v) => match v.measured() {
            Some(hours) => {
                let h = hours.trunc();
                let formatted = if h >= 24 {
                    let days = h / 24;
                    format!("{} {suffix}", widget_data::format::counted(days, "day", "days"))
                } else {
                    format!("{} {suffix}", widget_data::format::counted(h, "hour", "hours"))
                };
                Text::new(formatted).map_or_else(|_| TextValue::NotRecorded(reason("Preparation could not be formatted")), TextValue::Known)
            }
            None => TextValue::NotRecorded(v.reason().cloned().unwrap_or_else(|| reason("Preparation hours were not recorded"))),
        },
        _ => TextValue::NotRecorded(reason("Preparation hours were not recorded")),
    }
}

fn no_longer_seen(cells: &[Cell], when: i32) -> Vec<TipLine> {
    let unseen = matches!(&cells[STATUS], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == OUTCOME_NOT_RECORDED);
    let day = Text::new(widget_data::date::format_day(when).as_str()).ok().filter(|_| unseen);
    day.map(|day| TipLine::text(Arc::from("No longer seen"), TextValue::Known(day))).into_iter().collect()
}

const SINCE: &str = "Since";
const SINCE_HINT: &str = "The day the raid reached its status: first seen, ended or no longer seen";

pub fn raid_log_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", SINCE).hint(SINCE_HINT).id();
    let parties = t.flags("parties", "Raider And Target").led().keep().id();
    let raid = t.text("raid", "Raid").id();
    let state = t.status("status", "Status").keep().id();
    let place = t.text("place", "Place").id();
    let preparation = t.text("preparation", "Preparation").id();
    t.title(RAID_LOG.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = match cells[DATE] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
            _ => o.born,
        };
        let mut party = Vec::new();
        party.extend(who_of(&labels, &cells[RAIDER]));
        party.extend(who_of(&labels, &cells[VICTIM]));
        t.row(&key)
            .hour(when)
            .at(date, when)
            .flags(parties, party)
            .text(raid, text_of(&cells[RAID_TYPE]))
            .status(state, status_of(&cells[STATUS]))
            .text(place, text_of(&cells[PLACE]))
            .text(preparation, preparation_text(cells))
            .tips(no_longer_seen(cells, when));
    }
    t.counted(page.total, "Raid", "Raids");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("No raid involves {name}"), "No raid has been launched");
        t.empty_matching(EMPTY, EMPTY_UNFILTERED, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "raid-log",
    view: "default",
    title: "Raid Log",
    group: "Intelligence",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, CHOSEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: raid_log_table, filter, sift: views::log::searched })),
};
