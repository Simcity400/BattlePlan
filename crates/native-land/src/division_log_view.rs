use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_core::model::{Cell, Valid};
use widget_core::{TextValue, Value};
use widget_table::{Status, StatusMark, TableBuilder, TableModel, Tone, Who};

use crate::division_log::{self, DIVISION_LOG};

const READS: &[Read] = &[Read { dataset: &DIVISION_LOG, params: &[] }, HOLDERS];

pub const EMPTY: &str = "No recorded division events match these settings.";
const MISSING_CELL: &str = "The division log holds no reading here";

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&DIVISION_LOG, "country", options, CHOSEN.name)
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        _ => TextValue::NotRecorded(reason(MISSING_CELL)),
    }
}

fn who_at(labels: &Labels, cell: &Cell, hour: i32) -> Option<Who> {
    match cell {
        Cell::Int(slot) => {
            let slot = u64::try_from(*slot).ok()?;
            let (name, paint, art) = labels.who_at(slot, hour);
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
        Some(division_log::CREATED_LABEL) => (StatusMark::Dot, Tone::Positive),
        Some("Destroyed" | "Overrun" | "Lost") => (StatusMark::Fill, Tone::Negative),
        Some("Returned" | "Merged" | "HQ transferred" | "Volunteer transferred" | "Exile transferred") => (StatusMark::Outline, Tone::Plain),
        Some(_) => (StatusMark::Outline, Tone::Grey),
        None => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

pub fn division_log_table(_options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let division = t.who("division", "Division").id();
    let country = t.flags("country", "Country").id();
    let place = t.text("place", "Place").id();
    let event = t.status("event", "Event").id();
    let killer = t.flags("killer", "Removal").id();
    t.title(DIVISION_LOG.title);
    for gap in &page.gaps {
        t.gap(gap.first, gap.last, reason(gap.dark.reason()));
    }
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = match cells[division_log::DATE] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
            _ => o.born,
        };
        let mut who = Who::new(text(&cells[division_log::DIVISION]));
        if let Cell::Art(art) = &cells[division_log::COUNTER] {
            who = who.art(art.clone());
        }
        if let Some(tpl) = text(&cells[division_log::TEMPLATE]).text() {
            who = who.note(tpl.as_str());
        }
        let owner_flags: Vec<Who> = who_at(&labels, &cells[division_log::COUNTRY], o.born).into_iter().collect();
        let killer_flags: Vec<Who> = who_at(&labels, &cells[division_log::KILLER], o.born).into_iter().collect();
        t.row(&key)
            .hour(when)
            .at(date, when)
            .who(division, who)
            .flags(country, owner_flags)
            .text(place, text(&cells[division_log::PLACE]))
            .status(event, status(&cells[division_log::EVENT]))
            .flags(killer, killer_flags);
    }
    let shown = if page.bounded {
        format!("At least {} division events: some hours were not recorded", page.total)
    } else {
        format!("{} division events", page.total)
    };
    t.end_note(&shown);
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty(EMPTY, None);
    }
    t.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "division-log",
    view: "default",
    title: "Division log",
    group: "Army",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: &[CHOSEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: division_log_table, filter })),
};
