use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::date::{format_date_time, format_day};
use widget_data::format::format_shown;
use widget_data::model::{Cell, Valid};
use widget_data::{Art, Fixed, Format, Text, TextValue, Value};
use widget_models::table::{Figure, Icon, Kind, Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::feed_logs::{self, CHOICES, DECISIONS, choice, decision};

pub const NO_DECISIONS: &str = "No Matching Decisions";
pub const NO_CHOICES: &str = "No Matching Events";
pub const EVENT_DETAIL: &str = "politics:event";
pub const DECISION_DETAIL: &str = "politics:decision";
pub const VIEW: &str = "View";
pub const SINCE_FIRED: &str = "Since Fired";
pub const EXPIRES: &str = "Expires";
const UNDER_A_DAY: &str = "Under a day";
const NOT_A_READING: &str = "The log holds no reading here";
const HOURS_PER_DAY: i64 = 24;

pub const ARTWORK: OptionSpec = OptionSpec { name: "art", label: "Game Artwork", kind: OptionKind::Toggle { default: true } };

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

pub fn subject(row: &dataset::log_read::Row, read: Option<&Filter>) -> String {
    let at = format!("{}-{}@{}", row.occurrence.born, row.occurrence.id, row.position);
    match read {
        Some(filter) => format!("{at}~{}:{}", filter.column, filter.values().iter().map(u64::to_string).collect::<Vec<_>>().join(",")),
        None => at,
    }
}

pub fn parse_subject(subject: &str) -> Option<(i32, u64, u64)> {
    let at = subject.split_once('~').map_or(subject, |(at, _)| at);
    let (occurrence, position) = at.split_once('@')?;
    let (born, id) = occurrence.rsplit_once('-')?;
    Some((born.parse().ok()?, id.parse().ok()?, position.parse().ok()?))
}

pub fn subject_filter(subject: &str) -> Option<Option<Filter>> {
    let Some((_, read)) = subject.split_once('~') else { return Some(None) };
    let (column, values) = read.split_once(':')?;
    let values = values.split(',').map(str::parse).collect::<Result<Vec<u64>, _>>().ok()?;
    Some(Some(Filter::new(column.parse().ok()?, values)))
}

fn timer_share(row: &[Cell], hour: i32) -> Option<Value> {
    let days = match &row[decision::TIMER] {
        Cell::Value(value) => value.exact().and_then(|days| i64::try_from(days.trunc()).ok()).filter(|&d| d > 0)?,
        _ => return None,
    };
    let Cell::Int(from) = row[decision::TIMER_FROM] else { return None };
    let total = days.saturating_mul(HOURS_PER_DAY);
    let elapsed = i64::from(hour).saturating_sub(from).clamp(0, total);
    Fixed::new(i128::from(elapsed) * 10_000 / i128::from(total), 4).ok().map(Value::known)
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
            if left > 0 { Value::known(widget_data::Fixed::from(left)) } else { Value::NotApplicable(reason("The timer has run out")) }
        }
        (true, None, _) => Value::NotApplicable(reason("The decision has no timer")),
        _ => Value::NotApplicable(reason("The decision is not active")),
    }
}

fn day_of(hour: i32) -> i64 {
    i64::from(hour).div_euclid(HOURS_PER_DAY)
}

fn days_text(days: i64) -> String {
    if days == 1 { "1 day".to_owned() } else { format!("{days} days") }
}

fn since(from: i32, hour: i32) -> String {
    match (i64::from(hour) - i64::from(from)).div_euclid(HOURS_PER_DAY) {
        days if days < 1 => UNDER_A_DAY.to_owned(),
        days => days_text(days),
    }
}

fn known(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason(NOT_A_READING)), TextValue::Known)
}

fn icon_of(name: &TextValue, art: &Art) -> Option<Icon> {
    let name = name.text().cloned().or_else(|| Text::new(art.short.as_ref()).ok())?;
    Some(Icon { art: art.clone(), name, count: None })
}

fn token_tip(cell: &Cell) -> Option<TipLine> {
    match cell {
        Cell::Text(token @ TextValue::Known(_)) => Some(TipLine::text("Content Identity", token.clone())),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChoiceState {
    Chosen { at: i32 },
    Awaiting { due: Option<i32> },
    Expired { at: i32 },
    Offers(TextValue),
}

fn int_hour(cell: Option<&Cell>) -> Option<i32> {
    match cell {
        Some(Cell::Int(at)) => i32::try_from(*at).ok(),
        _ => None,
    }
}

pub fn choice_state(cells: &[Cell], hour: i32) -> ChoiceState {
    let resolved = int_hour(cells.get(choice::RESOLVED));
    match (text(&cells[choice::OPTION]), resolved) {
        (TextValue::NotApplicable(why), _) if why.as_str() == feed_logs::AWAITING => match int_hour(cells.get(choice::EXPIRES)) {
            Some(due) if feed_logs::past_due(i64::from(due), i64::from(hour)) => ChoiceState::Offers(TextValue::NotRecorded(reason(feed_logs::UNSEEN_END))),
            due => ChoiceState::Awaiting { due },
        },
        (TextValue::NotApplicable(why), Some(at)) if why.as_str() == feed_logs::EXPIRED => ChoiceState::Expired { at },
        (TextValue::Known(_) | TextValue::Partial { .. }, Some(at)) => ChoiceState::Chosen { at },
        (TextValue::NotRecorded(why), Some(at)) if why.as_str() == feed_logs::NO_OPTION => ChoiceState::Chosen { at },
        (other, _) => ChoiceState::Offers(other),
    }
}

pub fn choice_words(state: &ChoiceState, option: TextValue) -> TextValue {
    match state {
        ChoiceState::Awaiting { .. } => known(feed_logs::AWAITING),
        ChoiceState::Expired { .. } => known(feed_logs::EXPIRED),
        ChoiceState::Offers(value) => value.clone(),
        ChoiceState::Chosen { .. } => option,
    }
}

pub fn expiry(due: i32, hour: i32) -> String {
    let left = day_of(due) - day_of(hour);
    let when = match left {
        left if left < 0 => "at the next daily check".to_owned(),
        0 => "today".to_owned(),
        left => format!("in {}", days_text(left)),
    };
    format!("{} \u{b7} {when}", format_day(due))
}

fn lettered(letter: &Cell, option: TextValue) -> TextValue {
    let Cell::Text(TextValue::Known(letter)) = letter else { return option };
    let joined = |text: &Text| Text::new(format!("{} \u{b7} {}", letter.as_str(), text.as_str())).unwrap_or_else(|_| text.clone());
    match option {
        TextValue::Known(text) => TextValue::Known(joined(&text)),
        TextValue::Partial { text, reason: why, bound } => TextValue::Partial { text: joined(&text), reason: why, bound },
        TextValue::NotRecorded(why) => TextValue::Partial { text: letter.clone(), reason: why, bound: widget_data::Bound::Partial },
        other => other,
    }
}

fn cost(pp: &Cell, cp: &Cell) -> TextValue {
    let mut shown = Vec::new();
    let mut lacking = Vec::new();
    let mut none = None;
    for (cell, unit) in [(pp, "PP"), (cp, "CP")] {
        let (amount, why) = match value(cell) {
            Value::Known(_) | Value::Zero => (value(cell).exact(), None),
            Value::Partial { value: amount, reason: why, .. } => (Some(amount), Some(why)),
            Value::NotApplicable(why) => {
                none.get_or_insert(why);
                continue;
            }
            Value::NotRecorded(why) | Value::Pending(why) => (None, Some(why)),
        };
        if let Some(amount) = amount.and_then(|amount| format_shown(amount, &Format::Amount).ok()) {
            shown.push(format!("{amount} {unit}"));
        }
        lacking.extend(why.map(|why| why.as_str().to_owned()));
    }
    let lacking = (!lacking.is_empty()).then(|| reason(&lacking.join("; ")));
    match (Text::new(shown.join(", ")).ok(), lacking) {
        (Some(text), None) => TextValue::Known(text),
        (Some(text), Some(why)) => TextValue::Partial { text, reason: why, bound: widget_data::Bound::Partial },
        (None, Some(why)) => TextValue::NotRecorded(why),
        (None, None) => TextValue::NotApplicable(none.unwrap_or_else(|| reason(feed_logs::NOT_AN_OCCURRENCE))),
    }
}

fn word_of(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str()),
        _ => None,
    }
}

fn lifecycle(o: &dataset::log::Occurrence, hour: i32) -> String {
    let start = o.children.iter().find(|child| matches!(word_of(&child.cells[decision::NAME]), Some("Selected" | "Activated")));
    let ends = [feed_logs::DONE, feed_logs::CANCELLED_WORD, feed_logs::TIMED_OUT_WORD, feed_logs::REMOVED_WORD];
    let end = o.children.iter().rev().find(|child| word_of(&child.cells[decision::NAME]).is_some_and(|word| ends.contains(&word)));
    let started = start.map(|start| format!("{} {}", word_of(&start.cells[decision::NAME]).unwrap_or_default(), format_day(start.hour)));
    let after = |verb: &str, end: &dataset::log::Child| match start {
        None => format!("{verb} {}", format_day(end.hour)),
        Some(start) => match day_of(end.hour) - day_of(start.hour) {
            0 => format!("{verb} the same day"),
            days => format!("{verb} after {}", days_text(days)),
        },
    };
    let failed = o.children.iter().find(|child| word_of(&child.cells[decision::STATUS]) == Some(feed_logs::FAILED_WORD));
    let end_word = end.and_then(|end| word_of(&end.cells[decision::NAME]));
    match &o.cells[decision::STATUS] {
        Cell::Text(TextValue::NotRecorded(_)) => format!("{} \u{b7} status not recorded", started.as_deref().unwrap_or("Running")),
        status => match word_of(status).unwrap_or_default() {
            feed_logs::ACTIVE => match (&o.cells[decision::TIMER], days_left(&o.cells, hour).measured()) {
                (Cell::Value(timer), left) if timer.exact().is_some() => {
                    let days = timer.exact().and_then(|days| i64::try_from(days.trunc()).ok()).unwrap_or_default();
                    let left = left.and_then(|left| i64::try_from(left.trunc()).ok()).map(|left| format!(" \u{b7} {} left", days_text(left))).unwrap_or_default();
                    format!("{days}-day timer{left}")
                }
                _ => started.unwrap_or_else(|| "Running".to_owned()),
            },
            feed_logs::TAKEN => started.unwrap_or_else(|| feed_logs::TAKEN.to_owned()),
            feed_logs::DONE => match (started, end) {
                (Some(started), Some(end)) => format!("{started} \u{2192} completed {}", format_day(end.hour)),
                (None, Some(end)) => format!("Completed {}", format_day(end.hour)),
                (Some(started), None) => format!("{started} \u{2192} completed"),
                (None, None) => feed_logs::DONE.to_owned(),
            },
            feed_logs::FAILED_WORD => match (end, end_word, failed) {
                (Some(end), Some(feed_logs::TIMED_OUT_WORD | feed_logs::CANCELLED_WORD), _) => format!("Failed \u{b7} {}", after(end_word.unwrap_or_default(), end)),
                (_, _, Some(failed)) => match started {
                    Some(started) => format!("{started} \u{2192} failed {}", format_day(failed.hour)),
                    None => format!("Failed {}", format_day(failed.hour)),
                },
                _ => started.map_or_else(|| feed_logs::FAILED_WORD.to_owned(), |started| format!("{started} \u{2192} failed")),
            },
            feed_logs::ABORTED_WORD | feed_logs::CANCELLED_WORD => match end {
                Some(end) => after("Cancelled", end),
                None => started.map_or_else(|| feed_logs::ABORTED_WORD.to_owned(), |started| format!("{started} \u{2192} aborted")),
            },
            feed_logs::TIMED_OUT_WORD => end.map_or_else(|| feed_logs::TIMED_OUT_WORD.to_owned(), |end| after(feed_logs::TIMED_OUT_WORD, end)),
            feed_logs::REMOVED_WORD => "Removed by the game".to_owned(),
            other => other.to_owned(),
        },
    }
}

fn decision_tips(o: &dataset::log::Occurrence, hour: i32) -> Vec<TipLine> {
    let mut tips = vec![TipLine::text("Lifecycle", known(&lifecycle(o, hour)))];
    if let Some(failed) = o.children.iter().find(|child| word_of(&child.cells[decision::STATUS]) == Some(feed_logs::FAILED_WORD)) {
        tips.push(TipLine::text("Failure Observed", known(&format_date_time(failed.hour))));
    }
    tips.extend(token_tip(&o.cells[decision::TOKEN]));
    tips
}

pub fn decisions_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let artwork = options.toggle(ARTWORK.name);
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").keep().id();
    let kind = t.icons("kind", "Kind").unsortable().id();
    let name = t.who("decision", "Decision").keep().id();
    let category = t.text("category", "Category").id();
    let countries = t.flags("countries", "Countries").id();
    let place = t.text("place", "Place").id();
    let state = t.status("status", "Status").id();
    let left = t.figure_as("left", "Days Left", Format::Integer, Kind::Track).id();
    let spent = t.text("cost", "Cost").id();
    let view = t.action("view", VIEW).id();
    t.title(DECISIONS.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = hour_of(&cells[decision::DATE], o.born);
        let mut parties = Vec::new();
        parties.extend(who(&labels, &cells[decision::ACTOR]));
        parties.extend(who(&labels, &cells[decision::TARGET]));
        let title = text(&cells[decision::NAME]);
        let icons: Vec<Icon> = art_of(&cells[decision::ART]).filter(|_| artwork).and_then(|art| icon_of(&title, &art)).into_iter().collect();
        let left_value = days_left(cells, hour);
        let bar = left_value.measured().and_then(|_| timer_share(cells, hour));
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .icons(kind, icons)
            .who(name, Who::new(title))
            .text(category, text(&cells[decision::CATEGORY]))
            .flags(countries, parties)
            .text(place, text(&cells[decision::PLACE]))
            .status(state, status(&cells[decision::STATUS]))
            .figure(left, Figure { bar, ..Figure::of(left_value) })
            .text(spent, cost(&cells[decision::PP_COST], &cells[decision::CP_COST]))
            .action(view, VIEW)
            .detail(DECISION_DETAIL, &subject(row, page.ask.filter.as_ref()))
            .tips(decision_tips(o, hour));
        if !o.children.is_empty() {
            r.branch();
        }
        for (n, child) in o.children.iter().enumerate() {
            t.row(&format!("{key}/{n}"))
                .parent(&key)
                .hour(child.hour)
                .at(date, child.hour)
                .icons(kind, Vec::new())
                .who(name, Who::new(text(&child.cells[decision::NAME])))
                .text(category, text(&child.cells[decision::CATEGORY]))
                .flags(countries, Vec::new())
                .text(place, text(&child.cells[decision::PLACE]))
                .status(state, status(&child.cells[decision::STATUS]))
                .figure(left, Figure::of(Value::NotApplicable(reason(feed_logs::NOT_AN_OCCURRENCE))))
                .text(spent, cost(&child.cells[decision::PP_COST], &child.cells[decision::CP_COST]));
        }
    }
    t.counted(page.total, "Decision", "Decisions");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("{name} has taken no decision"), "No decision has been taken");
        t.empty(NO_DECISIONS, why.as_deref());
    }
    t.build().map_err(views::not_built)
}


pub fn choices_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let artwork = options.toggle(ARTWORK.name);
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").keep().id();
    let name = t.who("event", "Event").keep().id();
    let kind = t.who("kind", "Kind").id();
    let country = t.flags("country", "Country").id();
    let option = t.text("choice", "Choice").id();
    let resolved = t.date("resolved", "Resolved").absent(reason(feed_logs::NO_CHOICE)).id();
    let description = t.text("description", "Description").id();
    let view = t.action("view", VIEW).id();
    t.title(CHOICES.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = hour_of(&cells[choice::DATE], o.born);
        let mut parties = Vec::new();
        parties.extend(who(&labels, &cells[choice::RECEIVER]));
        parties.extend(who(&labels, &cells[choice::SENDER]));
        let state = choice_state(cells, hour);
        let picked = choice_words(&state, text(&cells[choice::OPTION]));
        let timing = |at: i32, what: &str| {
            let days = day_of(at) - day_of(when);
            let after = if days > 0 { days_text(days) } else { "same day".to_owned() };
            TipLine::text("Timing", known(&format!("{} \u{2192} {what} {} \u{b7} {after}", format_day(when), format_day(at))))
        };
        let mut tips = match &state {
            ChoiceState::Chosen { at } => vec![timing(*at, "chosen")],
            ChoiceState::Expired { at } => vec![timing(*at, "expired")],
            ChoiceState::Awaiting { due } => {
                let mut tips = vec![TipLine::text(SINCE_FIRED, known(&since(when, hour)))];
                tips.extend(due.map(|due| TipLine::text(EXPIRES, known(&expiry(due, hour)))));
                tips
            }
            ChoiceState::Offers(TextValue::NotApplicable(_)) => Vec::new(),
            ChoiceState::Offers(_) => vec![TipLine::text(SINCE_FIRED, known(&since(when, hour)))],
        };
        tips.extend(token_tip(&cells[choice::TOKEN]));
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .who(name, Who::new(text(&cells[choice::NAME])))
            .who(kind, who_item(text(&cells[choice::KIND]), art_of(&cells[choice::ART]).filter(|_| artwork)))
            .flags(country, parties)
            .text(option, lettered(&cells[choice::LETTER], picked))
            .text(description, text(&cells[choice::DESCRIPTION]))
            .action(view, VIEW)
            .detail(EVENT_DETAIL, &subject(row, page.ask.filter.as_ref()))
            .tips(tips);
        let r = match (&state, &cells[choice::RESOLVED]) {
            (ChoiceState::Chosen { at } | ChoiceState::Expired { at }, _) => r.at(resolved, *at),
            (_, Cell::Value(absent)) => r.date(resolved, absent.clone()),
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
                .who(kind, Who::new(text(&child.cells[choice::KIND])))
                .flags(country, Vec::new())
                .text(option, text(&child.cells[choice::OPTION]))
                .text(description, text(&child.cells[choice::DESCRIPTION]));
        }
    }
    t.counted(page.total, "Event", "Events");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("No event has fired for {name}"), "No event has fired");
        t.empty(NO_CHOICES, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static DECISIONS_VIEW: View = View {
    kind: "decisions",
    view: "default",
    title: "Decisions",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: DECISION_READS,
    options: &[CHOSEN, ARTWORK],
    choose: None,
    program: Program::Log(LogProgram { project: decisions_table, filter: decision_filter }),
};

pub static CHOICES_VIEW: View = View {
    kind: "event-choices",
    view: "default",
    title: "Event Choices",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: CHOICE_READS,
    options: &[CHOSEN, ARTWORK],
    choose: None,
    program: Program::Log(LogProgram { project: choices_table, filter: choice_filter }),
};
