use std::sync::Arc;

use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::log_sift::{Keep, Sift, Vacant, Word};
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::{LogProgram, REVERSED, SEARCH, Sort};
use views::table::kinds;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::date::{format_date_time, format_day};
use widget_data::format::format_shown;
use widget_data::model::{Cell, Valid};
use widget_data::{Art, Fixed, Format, Text, TextValue, Value};
use widget_models::table::{Figure, Kind, Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::feed_logs::{self, CHOICES, DECISIONS, choice, decision};
use crate::feed_view::{COUNTRY_EVENT, EventShown, NEWS_EVENT, picture_of, shown_text};

pub const NO_DECISIONS: &str = "No Matching Decisions";
pub const NO_DECISIONS_UNFILTERED: &str = "No Decisions";
pub const NO_CHOICES: &str = "No Matching Events";
pub const NO_CHOICES_UNFILTERED: &str = "No Events";
pub const EVENT_DETAIL: &str = crate::feed_view::DETAIL;
pub const VIEW: &str = "View";
pub const SINCE_FIRED: &str = "Since Fired";
pub const EXPIRES: &str = "Expires";
pub const CHOSEN_AFTER: &str = "Chosen";
pub const EXPIRED_AFTER: &str = "Expired";
const THE_DAY_IT_FIRED: &str = "The day it fired";
const UNDER_A_DAY: &str = "Under a day";
const NOT_A_READING: &str = "The log holds no reading here";
const HOURS_PER_DAY: i64 = 24;

pub const ARTWORK: OptionSpec = OptionSpec { name: "art", label: "Game Artwork", kind: OptionKind::Toggle { default: true } };

const fn shown_on(name: &'static str, label: &'static str) -> OptionSpec {
    OptionSpec { name, label, kind: OptionKind::Toggle { default: true } }
}

pub const STATUSES: [(OptionSpec, &[&str]); 7] = [
    (shown_on(kinds::ACTIVE, "Active"), &[feed_logs::ACTIVE]),
    (shown_on(kinds::AVAILABLE, "Available"), &[feed_logs::AVAILABLE_WORD]),
    (shown_on(kinds::COMPLETED, "Completed"), &[feed_logs::TAKEN, feed_logs::DONE]),
    (shown_on(kinds::FAILED, "Failed"), &[feed_logs::FAILED_WORD]),
    (shown_on(kinds::CANCELLED, "Cancelled"), &[feed_logs::CANCELLED_WORD, feed_logs::ABORTED_WORD]),
    (shown_on(kinds::TIMED_OUT, "Timed Out"), &[feed_logs::TIMED_OUT_WORD]),
    (shown_on(kinds::REMOVED, "Removed"), &[feed_logs::REMOVED_WORD]),
];

pub const EVENT_KINDS: [(OptionSpec, &str); 2] = [(shown_on(kinds::COUNTRY_EVENTS, "Country Events"), COUNTRY_EVENT), (shown_on(kinds::WORLD_NEWS, "News Events"), NEWS_EVENT)];

pub const AWAITING_ONLY: OptionSpec = OptionSpec { name: "awaiting", label: "Awaiting Choice Only", kind: OptionKind::Toggle { default: false } };

pub const DECISION_ORDER: OptionSpec = OptionSpec {
    name: views::log::ORDER,
    label: "Sort By",
    kind: OptionKind::Choice { choices: &[(views::log::DATE, "Date"), ("country", "Country"), ("decision", "Decision"), ("cost", "Cost"), ("status", "Status")], default: views::log::DATE },
};

pub const CHOICE_ORDER: OptionSpec = OptionSpec {
    name: views::log::ORDER,
    label: "Sort By",
    kind: OptionKind::Choice { choices: &[(views::log::DATE, "Date"), ("country", "Country"), ("event", "Event"), ("choice", "Choice")], default: views::log::DATE },
};

const DECISION_SORTS: &[Sort] = &[
    Sort { choice: views::log::DATE, shown: "date", stored: decision::DATE, descending: true, countries: false },
    Sort { choice: "country", shown: "countries", stored: decision::ACTOR, descending: false, countries: true },
    Sort { choice: "decision", shown: "decision", stored: decision::NAME, descending: false, countries: false },
    Sort { choice: "cost", shown: "cost", stored: decision::PP_COST, descending: true, countries: false },
    Sort { choice: "status", shown: "status", stored: decision::STATUS, descending: false, countries: false },
];

const CHOICE_SORTS: &[Sort] = &[
    Sort { choice: views::log::DATE, shown: "date", stored: choice::DATE, descending: true, countries: false },
    Sort { choice: "country", shown: "country", stored: choice::RECEIVER, descending: false, countries: true },
    Sort { choice: "event", shown: "event", stored: choice::NAME, descending: false, countries: false },
    Sort { choice: "choice", shown: "choice", stored: choice::OPTION, descending: false, countries: false },
];

const DECISION_OPTIONS: &[OptionSpec] = &[
    SEARCH,
    CHOSEN,
    STATUSES[0].0,
    STATUSES[1].0,
    STATUSES[2].0,
    STATUSES[3].0,
    STATUSES[4].0,
    STATUSES[5].0,
    STATUSES[6].0,
    DECISION_ORDER,
    REVERSED,
    ARTWORK,
];

const CHOICE_OPTIONS: &[OptionSpec] = &[SEARCH, CHOSEN, EVENT_KINDS[0].0, EVENT_KINDS[1].0, AWAITING_ONLY, CHOICE_ORDER, REVERSED, ARTWORK];

fn kept<'a>(options: &Options, column: usize, offered: impl ExactSizeIterator<Item = (&'a OptionSpec, &'a [&'a str])>, unknown: Option<&str>) -> Option<Keep> {
    let total = offered.len();
    let on: Vec<(&str, &[&str])> = offered.filter(|(spec, _)| options.toggle(spec.name)).map(|(spec, words)| (spec.name, words)).collect();
    let column = u8::try_from(column).ok()?;
    let not_recorded = unknown.is_some_and(|name| on.iter().any(|(held, _)| *held == name));
    let words = on.iter().flat_map(|(_, words)| words.iter()).map(|word| Word::Text(Arc::from(*word))).chain(not_recorded.then_some(Word::NotRecorded));
    (on.len() < total).then(|| Keep::new(column, words))
}

fn decision_sift(options: &Options, beside: &Beside<'_>) -> Sift {
    let mut sift = views::log::searched(options, beside);
    sift.keep.extend(kept(options, decision::STATUS, STATUSES.iter().map(|(spec, words)| (spec, *words)), Some(kinds::ACTIVE)));
    sift.order = views::log::ordered(DECISION_SORTS, options, beside).map(|order| match u8::try_from(decision::PRICE) {
        Ok(price) if order.column == decision::PP_COST as u8 => order.vacant(Vacant::Column(price)),
        _ => order,
    });
    sift
}

fn choice_sift(options: &Options, beside: &Beside<'_>) -> Sift {
    let mut sift = views::log::searched(options, beside);
    sift.keep.extend(kept(options, choice::KIND, EVENT_KINDS.iter().map(|(spec, word)| (spec, std::slice::from_ref(word))), None));
    if options.toggle(AWAITING_ONLY.name) {
        sift.keep.extend(u8::try_from(choice::OPTION).ok().map(|column| Keep::new(column, [Word::NotApplicable(Arc::from(feed_logs::AWAITING))])));
    }
    sift.order = views::log::ordered(CHOICE_SORTS, options, beside);
    sift
}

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

const COOLDOWN: &str = "Cooldown";

fn status(cell: &Cell) -> Status {
    let word = text(cell);
    let (mark, tone) = match word.text().map(|t| t.as_str()) {
        Some(feed_logs::ACTIVE) => (StatusMark::Half, Tone::Positive),
        Some(feed_logs::AVAILABLE_WORD) => (StatusMark::Outline, Tone::Plain),
        Some(feed_logs::TAKEN | feed_logs::DONE | feed_logs::CHOSEN) => (StatusMark::Fill, Tone::Plain),
        Some(feed_logs::FAILED_WORD) => (StatusMark::Cross, Tone::Negative),
        Some(feed_logs::ABORTED_WORD | feed_logs::CANCELLED_WORD | feed_logs::TIMED_OUT_WORD) => (StatusMark::Cross, Tone::Grey),
        Some(feed_logs::REMOVED_WORD) => (StatusMark::Dash, Tone::Grey),
        Some(feed_logs::REENABLE_COOLDOWN_WORD) => return Status { word: known(COOLDOWN), mark: StatusMark::Outline, tone: Tone::Grey },
        _ => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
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
    widget_data::format::counted(days, "day", "days")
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

pub fn choice_state(cells: &[Cell]) -> ChoiceState {
    let resolved = int_hour(cells.get(choice::RESOLVED));
    match (text(&cells[choice::OPTION]), resolved) {
        (TextValue::NotApplicable(why), _) if why.as_str() == feed_logs::AWAITING => ChoiceState::Awaiting { due: int_hour(cells.get(choice::EXPIRES)) },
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

fn priced(paid: TextValue, price: Option<&Cell>) -> TextValue {
    let shown = match (&paid, price) {
        (TextValue::NotApplicable(_), Some(Cell::Value(value))) => value.exact().filter(|amount| !amount.is_zero()).and_then(|amount| format_shown(amount, &Format::Amount).ok()),
        _ => None,
    };
    shown.map_or(paid, |amount| known(&format!("{amount} PP")))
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
    tips
}

pub fn decisions_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let artwork = options.toggle(ARTWORK.name);
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").keep().id();
    let name = t.who("decision", "Decision").keep().id();
    let state = t.status("status", "Status").keep().id();
    let category = t.text("category", "Category").inapplicable("").id();
    let countries = t.flags("countries", "Countries").id();
    let place = t.text("place", "Place").inapplicable("").id();
    let left = t.figure_as("left", "Days Left", Format::Integer, Kind::Track).inapplicable("").id();
    let spent = t.text("cost", "Cost").inapplicable("").id();
    t.title(DECISIONS.title);
    views::log::stored(&mut t, DECISION_SORTS, options);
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
        let pictured = art_of(&cells[decision::ART]).filter(|_| artwork);
        let left_value = days_left(cells, hour);
        let bar = left_value.measured().and_then(|_| timer_share(cells, hour));
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .who(name, who_item(title, pictured))
            .text(category, text(&cells[decision::CATEGORY]))
            .flags(countries, parties)
            .text(place, text(&cells[decision::PLACE]))
            .status(state, status(&cells[decision::STATUS]))
            .figure(left, Figure { bar, ..Figure::of(left_value) })
            .text(spent, priced(cost(&cells[decision::PP_COST], &cells[decision::CP_COST]), cells.get(decision::PRICE)))
            .tips(decision_tips(o, hour));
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
        t.empty_matching(NO_DECISIONS, NO_DECISIONS_UNFILTERED, why.as_deref());
    }
    t.build().map_err(views::not_built)
}


fn event_shown(cells: &[Cell], state: &ChoiceState, labels: &Labels) -> Option<EventShown> {
    let news = match word_of(&cells[choice::KIND])? {
        NEWS_EVENT => true,
        COUNTRY_EVENT => false,
        _ => return None,
    };
    let options = match state {
        ChoiceState::Chosen { .. } => vec![(shown_text(&text(&cells[choice::OPTION])), true)],
        _ => Vec::new(),
    };
    let seen = match &cells[choice::RECEIVER] {
        Cell::Int(slot) if news => u64::try_from(*slot).map(|slot| vec![widget_models::table::name_of(&labels.who(slot).0).drawn]).unwrap_or_default(),
        _ => Vec::new(),
    };
    Some(EventShown {
        news,
        offered: false,
        title: shown_text(&text(&cells[choice::NAME])),
        description: shown_text(&text(&cells[choice::DESCRIPTION])),
        picture: picture_of(art_of(&cells[choice::ART]).as_ref()),
        options,
        options_note: None,
        seen,
    })
}

pub fn choices_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let artwork = options.toggle(ARTWORK.name);
    let labels = Labels::of(beside);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").keep().id();
    let name = t.who("event", "Event").keep().id();
    let kind = t.who("kind", "Kind").id();
    let country = t.flags("country", "Country").id();
    let option = t.text("choice", "Choice").keep().id();
    let resolved = t.date("resolved", "Resolved").inapplicable("").id();
    let view = t.action("view", VIEW).id();
    t.title(CHOICES.title);
    views::log::stored(&mut t, CHOICE_SORTS, options);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = hour_of(&cells[choice::DATE], o.born);
        let mut parties = Vec::new();
        parties.extend(who(&labels, &cells[choice::RECEIVER]));
        parties.extend(who(&labels, &cells[choice::SENDER]));
        let state = choice_state(cells);
        let picked = choice_words(&state, text(&cells[choice::OPTION]));
        let timing = |at: i32, what: &str| {
            let days = day_of(at) - day_of(when);
            let after = if days > 0 { format!("{} after it fired", days_text(days)) } else { THE_DAY_IT_FIRED.to_owned() };
            TipLine::text(what, known(&after))
        };
        let tips = match &state {
            ChoiceState::Chosen { at } => vec![timing(*at, CHOSEN_AFTER)],
            ChoiceState::Expired { at } => vec![timing(*at, EXPIRED_AFTER)],
            ChoiceState::Awaiting { due } => {
                let mut tips = vec![TipLine::text(SINCE_FIRED, known(&since(when, hour)))];
                tips.extend(due.map(|due| TipLine::text(EXPIRES, known(&expiry(due, hour)))));
                tips
            }
            ChoiceState::Offers(TextValue::NotApplicable(_)) => Vec::new(),
            ChoiceState::Offers(_) => vec![TipLine::text(SINCE_FIRED, known(&since(when, hour)))],
        };
        let r = t
            .row(&key)
            .hour(when)
            .at(date, when)
            .who(name, Who::new(text(&cells[choice::NAME])))
            .who(kind, who_item(text(&cells[choice::KIND]), art_of(&cells[choice::ART]).filter(|_| artwork)))
            .flags(country, parties)
            .text(option, lettered(&cells[choice::LETTER], picked))
            .tips(tips);
        let r = match event_shown(cells, &state, &labels) {
            Some(shown) => r.action(view, VIEW).detail(EVENT_DETAIL, "Event", &shown.subject()),
            None => r,
        };
        let r = match &state {
            ChoiceState::Chosen { at } | ChoiceState::Expired { at } => r.date(resolved, Value::known(widget_data::Fixed::integer(i128::from(*at)))),
            _ => r.date(resolved, Value::NotApplicable(reason(feed_logs::NO_CHOICE))),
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
                .date(resolved, Value::NotApplicable(reason(feed_logs::NO_CHOICE)));
        }
    }
    t.counted(page.total, "Event", "Events");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("No event has fired for {name}"), "No event has fired");
        t.empty_matching(NO_CHOICES, NO_CHOICES_UNFILTERED, why.as_deref());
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
    options: DECISION_OPTIONS,
    choose: None,
    program: Program::Log(LogProgram { project: decisions_table, filter: decision_filter, sift: decision_sift }),
};

pub static CHOICES_VIEW: View = View {
    kind: "event-choices",
    view: "default",
    title: "Event Choices",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: CHOICE_READS,
    options: CHOICE_OPTIONS,
    choose: None,
    program: Program::Log(LogProgram { project: choices_table, filter: choice_filter, sift: choice_sift }),
};
