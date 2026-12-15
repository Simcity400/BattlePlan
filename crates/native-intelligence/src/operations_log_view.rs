use std::sync::Arc;

use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::{label, reason};
use game_model::calendar::{HOUR_EPOCH, HOURS_PER_DAY};
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::operations_log::{
    ART, DATE, DURATION_DAYS, OPERATIONS_LOG, OPERATION, OUTCOME, OWNER, PHASE, PHASES, PREPARATION, START_HOUR, STATUS, STATUS_COMPLETED, STATUS_ENDED, STATUS_PREPARING, STATUS_RUNNING, TARGET,
};

const READS: &[Read] = &[Read { dataset: &OPERATIONS_LOG, params: &[] }, LABELS];

pub const EMPTY: &str = "No Matching Espionage Operations";
pub const EMPTY_UNFILTERED: &str = "No Espionage Operations";
pub const ARTWORK: OptionSpec = OptionSpec { name: "art", label: "Game Artwork", kind: OptionKind::Toggle { default: true } };
pub const ROLE: OptionSpec = OptionSpec {
    name: "role",
    label: "Country Role",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("target", "Target"), ("either", "Either")], default: "owner" },
};
const NOT_TEXT: &str = "Not recorded";

fn filter(options: &Options) -> Option<Filter> {
    let column = match options.choice(ROLE.name) {
        "target" => "target",
        "either" => "country",
        _ => "owner",
    };
    views::log::country(&OPERATIONS_LOG, column, options, CHOSEN.name)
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
        Some(STATUS_RUNNING) => (StatusMark::Half, Tone::Positive),
        Some(STATUS_PREPARING) => (StatusMark::Outline, Tone::Accent),
        Some(STATUS_COMPLETED) => (StatusMark::Fill, Tone::Positive),
        Some(STATUS_ENDED) => (StatusMark::Dash, Tone::Grey),
        _ => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

fn dates(cells: &[Cell], when: i32) -> Vec<TipLine> {
    let day = |label: &str, hour: i32| Text::new(widget_data::date::format_day(hour).as_str()).ok().map(|day| TipLine::text(Arc::from(label), TextValue::Known(day)));
    let mut lines = Vec::new();
    if let Cell::Int(start) = cells[START_HOUR]
        && let Ok(start) = i32::try_from(start)
    {
        lines.extend(day("Started", start));
    }
    match text_of(&cells[STATUS]).text().map(|t| t.as_str()) {
        Some(STATUS_COMPLETED) => lines.extend(day("Completed", when)),
        Some(STATUS_ENDED) => lines.extend(day("Ended", when)),
        _ => {}
    }
    let count = |at: usize| match cells.get(at) {
        Some(Cell::Int(n)) => Some(*n),
        _ => None,
    };
    let phases = match (count(PHASE), count(PHASES)) {
        (Some(phase), Some(of)) => Some(format!("Phase {phase} of {of}")),
        (None, Some(of)) => Some(format!("{of} phases")),
        _ => None,
    };
    lines.extend(phases.and_then(|said| Text::new(said).ok()).map(|said| TipLine::text(Arc::from("Phases"), TextValue::Known(said))));
    lines
}

fn game_day(hour: i32) -> i32 {
    hour.wrapping_sub(HOUR_EPOCH).div_euclid(HOURS_PER_DAY)
}

fn progress_text(cells: &[Cell], hour: i32) -> TextValue {
    let status = text_of(&cells[STATUS]);
    let start = match cells[START_HOUR] {
        Cell::Int(h) => i32::try_from(h).ok(),
        _ => None,
    };
    let duration = match cells[DURATION_DAYS] {
        Cell::Int(d) => i32::try_from(d).ok().filter(|&d| d > 0),
        _ => None,
    };
    match status.text().map(|t| t.as_str()) {
        Some(STATUS_RUNNING) => match (start, duration) {
            (Some(s), Some(days)) => {
                let elapsed = (game_day(hour) - game_day(s)).max(0);
                let remaining = (days - elapsed).max(0);
                Text::new(widget_data::format::counted(remaining, "day left", "days left")).map_or_else(|_| TextValue::NotRecorded(reason("Execution progress could not be formatted")), TextValue::Known)
            }
            _ => TextValue::NotRecorded(reason("Execution progress was not recorded")),
        },
        Some(STATUS_PREPARING) => match &cells[PREPARATION] {
            Cell::Value(Value::Pending(why)) => TextValue::Pending(why.clone()),
            Cell::Value(v) => match v.measured() {
                Some(pct) => Text::new(format!("{} prepared", widget_data::format::percent_text(pct.trunc()))).map_or_else(|_| TextValue::NotRecorded(reason("Preparation could not be formatted")), TextValue::Known),
                None => TextValue::NotRecorded(v.reason().cloned().unwrap_or_else(|| reason("Preparation was not recorded"))),
            },
            _ => TextValue::NotRecorded(reason("Preparation was not recorded")),
        },
        Some(STATUS_COMPLETED | STATUS_ENDED) => match duration {
            Some(days) => {
                Text::new(widget_data::format::counted(days, "day", "days")).map_or_else(|_| TextValue::NotRecorded(reason("Operation length could not be formatted")), TextValue::Known)
            }
            None if status.text().map(|t| t.as_str()) == Some(STATUS_ENDED) && start.is_none() => TextValue::NotApplicable(reason("Ended before starting execution")),
            None => TextValue::NotRecorded(reason("Operation length was not recorded")),
        },
        _ => TextValue::NotRecorded(reason("Operation progress was not recorded")),
    }
}

const SINCE: &str = "Since";
const SINCE_HINT: &str = "The day the operation reached its status: first seen preparing, began running, completed or ended";

pub fn operations_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let artwork = options.toggle(ARTWORK.name);
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", SINCE).hint(SINCE_HINT).id();
    let parties = t.flags("parties", "Owner And Target").led().keep().id();
    let operation = t.who("operation", "Operation").id();
    let progress = t.text("progress", "Duration").id();
    let state = t.status("status", "Status").keep().id();
    let outcome = t.text("outcome", "Outcome").id();
    t.title(OPERATIONS_LOG.title);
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
        party.extend(who_of(&labels, &cells[OWNER]));
        party.extend(who_of(&labels, &cells[TARGET]));
        let item = match &cells[ART] {
            Cell::Art(art) if artwork => Who::new(text_of(&cells[OPERATION])).art(art.clone()),
            _ => Who::new(text_of(&cells[OPERATION])),
        };
        t.row(&key)
            .hour(when)
            .at(date, when)
            .flags(parties, party)
            .who(operation, item)
            .text(progress, progress_text(cells, hour))
            .status(state, status_of(&cells[STATUS]))
            .text(outcome, text_of(&cells[OUTCOME]))
            .tips(dates(cells, when));
    }
    t.counted(page.total, "Operation", "Operations");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = match options.choice(ROLE.name) {
            "target" => views::log::none(options, CHOSEN.name, beside, page, |name| format!("No espionage operations have targeted {name}"), "No espionage operations have been run"),
            "either" => views::log::none(options, CHOSEN.name, beside, page, |name| format!("No espionage operations involve {name}"), "No espionage operations have been run"),
            _ => views::log::none(options, CHOSEN.name, beside, page, |name| format!("{name} has run no espionage operations"), "No espionage operations have been run"),
        };
        t.empty_matching(EMPTY, EMPTY_UNFILTERED, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "espionage-log",
    view: "default",
    title: "Espionage Operations",
    group: "Intelligence",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, CHOSEN, ROLE, ARTWORK],
    choose: None,
    program: Program::Log(LogProgram { project: operations_table, filter, sift: views::log::searched }),
};
