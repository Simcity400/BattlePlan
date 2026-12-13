use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::date::format_date_time;
use widget_data::model::{Cell, Valid};
use widget_data::{Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::division_log::{self, DIVISION_LOG};

const READS: &[Read] = &[Read { dataset: &DIVISION_LOG, params: &[] }, HOLDERS];

pub const EMPTY: &str = "No Matching Division Events";
const MISSING_CELL: &str = "The division log holds no reading here";
const NO_REMOVAL: &str = "Not a removal in combat";

pub const EVENTS: OptionSpec = OptionSpec {
    name: "events",
    label: "Divisions",
    kind: OptionKind::Choice { choices: &[("both", "Created And Lost"), ("created", "Created"), ("lost", "Lost And Transferred")], default: "both" },
};

pub const OBSERVED: &str = "Observed";
pub const AFTER: &str = "First seen after";
pub const KILLER_DIVISION: &str = "Killer division";

fn filter(options: &Options) -> Option<Filter> {
    let kind = match options.choice(EVENTS.name) {
        "created" => Some(division_log::CREATED),
        "lost" => Some(division_log::REMOVED),
        _ => None,
    };
    let country = views::log::country(&DIVISION_LOG, "country", options, CHOSEN.name);
    match (country, kind) {
        (country, None) => country,
        (None, Some(kind)) => Some(Filter::one(division_log::KIND as u8, kind)),
        (Some(country), Some(kind)) => Some(Filter::new(division_log::COUNTRY_KIND as u8, country.values().iter().map(|&slot| division_log::country_kind(slot, kind)))),
    }
}

fn dated(hour: i64) -> TextValue {
    i32::try_from(hour).ok().and_then(|at| Text::new(format_date_time(at)).ok()).map_or_else(|| TextValue::NotRecorded(reason(MISSING_CELL)), TextValue::Known)
}

fn tips(cells: &[Cell], born: i32) -> Vec<TipLine> {
    let mut lines = vec![TipLine::text(OBSERVED, dated(i64::from(born)))];
    if let Cell::Int(after) = cells[division_log::AFTER] {
        lines.push(TipLine::text(AFTER, dated(after)));
    }
    if let Cell::Text(id) = &cells[division_log::KILLER_DIVISION] {
        lines.push(TipLine::text(KILLER_DIVISION, id.clone()));
    }
    lines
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
        Some("Returned" | "Merged" | "HQ Transferred" | "Volunteer Transferred" | "Exile Transferred") => (StatusMark::Outline, Tone::Plain),
        Some(_) => (StatusMark::Outline, Tone::Grey),
        None => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

pub fn division_log_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let division = t.who("division", "Division").id();
    let country = t.flags("country", "Country").named();
    let country = if options.country(CHOSEN.name).is_some() { country.optional() } else { country }.id();
    let place = t.text("place", "Place").id();
    let event = t.status("event", "Event").keep().id();
    let killer = t.flags("killer", "Removal").named().absent_as(Value::NotApplicable(reason(NO_REMOVAL))).id();
    t.title(DIVISION_LOG.title);
    views::log::gaps(&mut t, page);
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
        let killer_flags: Option<Vec<Who>> = match &cells[division_log::KILLER] {
            Cell::Value(Value::NotRecorded(why)) => Some(vec![Who::new(TextValue::NotRecorded(why.clone()))]),
            cell => who_at(&labels, cell, o.born).map(|who| vec![who]),
        };
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .who(division, who)
            .flags(country, owner_flags)
            .text(place, text(&cells[division_log::PLACE]))
            .status(event, status(&cells[division_log::EVENT]))
            .tips(tips(cells, o.born));
        if let Some(flags) = killer_flags {
            r.flags(killer, flags);
        }
    }
    t.counted(page.total, "Division Event", "Division Events");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let (of, all) = match options.choice(EVENTS.name) {
            "created" => (" has raised no division", "No division has been raised"),
            "lost" => (" has lost no division", "No division has been lost"),
            _ => (" has raised and lost no division", "No division has been raised or lost"),
        };
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("{name}{of}"), all);
        t.empty(EMPTY, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "division-log",
    view: "default",
    title: "Division Log",
    group: "Army",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: &[CHOSEN, EVENTS],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: division_log_table, filter })),
};
