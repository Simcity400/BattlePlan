use dataset::State;
use views::common::COUNTRIES;
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Direction, Reason, Text, TextValue, Value};
use widget_models::table::{TableBuilder, TableModel, TipLine, Who};

use crate::aces::{ACES, AIRCRAFT, CALLSIGN, COUNTRY, COUNTRY_TAG, FLAG, KILLED_AT, KILLER, SINCE, STATUS, WING};

const OPTIONS: &[OptionSpec] = &[COUNTRIES];
const READS: &[Read] = &[Read { dataset: &ACES, params: &[] }, views::series::HOLDERS];
const ABSENT: &str = "Not recorded for this ace at this hour";
const MISSING: &str = "Aces were not recorded";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn withheld(population: &Population) -> Option<String> {
    let why = population.refused.as_ref().map(|r| r.as_str().to_owned());
    match (why, population.unplaced) {
        (_, 0) => None,
        (Some(why), n) => Some(format!("{why} ({}).", widget_data::format::counted(n, "ace", "aces"))),
        (None, n) => Some(format!("{} not placed.", widget_data::format::counted(n, "ace is", "aces are"))),
    }
}

pub const AIRCRAFT_LISTED: usize = 3;
pub const EVERY_COUNTRY: &str = "Every Country";
const AIRCRAFT_SPLIT: &str = " \u{b7} ";
const NO_AIRCRAFT: &str = "None";
const AIRCRAFT_UNRECORDED: &str = "Aircraft not recorded";

pub fn aircraft_list(planes: &[TextValue]) -> TextValue {
    if planes.is_empty() {
        return known(NO_AIRCRAFT);
    }
    let mut kinds: Vec<(&str, usize)> = Vec::new();
    let (mut partial, mut missing): (Option<&Reason>, Option<&Reason>) = (None, None);
    for plane in planes {
        let name = match plane {
            TextValue::Known(text) => text.as_str(),
            TextValue::Partial { text, reason, .. } => {
                partial.get_or_insert(reason);
                text.as_str()
            }
            TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => {
                missing.get_or_insert(reason);
                continue;
            }
        };
        match kinds.iter_mut().find(|(seen, _)| *seen == name) {
            Some((_, n)) => *n += 1,
            None => kinds.push((name, 1)),
        }
    }
    if kinds.is_empty() {
        return TextValue::NotRecorded(missing.cloned().unwrap_or_else(|| dataset::rows::label(AIRCRAFT_UNRECORDED)));
    }
    let mut said: Vec<String> = kinds.iter().take(AIRCRAFT_LISTED).map(|&(name, n)| if n > 1 { format!("{name} \u{d7}{n}") } else { name.to_owned() }).collect();
    if kinds.len() > AIRCRAFT_LISTED {
        said.push(format!("+{} More", kinds.len() - AIRCRAFT_LISTED));
    }
    let Ok(listed) = Text::new(said.join(AIRCRAFT_SPLIT)) else { return TextValue::NotRecorded(dataset::rows::label(AIRCRAFT_UNRECORDED)) };
    match missing.or(partial) {
        Some(why) => TextValue::Partial { text: listed, reason: why.clone(), bound: widget_data::Bound::Partial },
        None => TextValue::Known(listed),
    }
}

fn known(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason(ABSENT)), TextValue::Known)
}

fn text_cell(t: &Table, row: usize, column: usize) -> TextValue {
    match t.cell(row, column) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(ABSENT)),
    }
}

fn tag_of(t: &Table, row: usize, column: usize) -> Option<&str> {
    match t.cell(row, column) {
        Cell::Text(text) => text.text().map(|t| t.as_str().split_once('#').map_or(t.as_str(), |(tag, _)| tag)),
        _ => None,
    }
}

pub fn aces_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let t = &state.table;
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let [name, art, callsign, country, country_tag, flag, wing, aircraft, since, status, killed, killer] = [
        dataset::NAME.key,
        dataset::ART.key,
        CALLSIGN.key,
        COUNTRY.key,
        COUNTRY_TAG.key,
        FLAG.key,
        WING.key,
        AIRCRAFT.key,
        SINCE.key,
        STATUS.key,
        KILLED_AT.key,
        KILLER.key,
    ]
    .map(at);
    let (name, art, callsign, country, country_tag, flag, wing, aircraft, since, status, killed, killer) =
        (name.map_err(views::not_recorded)?, art.map_err(views::not_recorded)?, callsign.map_err(views::not_recorded)?, country.map_err(views::not_recorded)?, country_tag.map_err(views::not_recorded)?, flag.map_err(views::not_recorded)?, wing.map_err(views::not_recorded)?, aircraft.map_err(views::not_recorded)?, since.map_err(views::not_recorded)?, status.map_err(views::not_recorded)?, killed.map_err(views::not_recorded)?, killer.map_err(views::not_recorded)?);

    let mut b = TableBuilder::new(hour);
    b.noun("Ace", "Aces").media_rows();
    let ace_col = b.who("ace", "Ace").pinned().id();
    let country_col = b.flags("country", "Country").id();
    let wing_col = b.who("wing", "Air Wing").id();
    let since_col = b.date("since", "Ace Since").id();
    b.sort(since_col, Direction::Descending);

    if let Some(why) = withheld(population) {
        b.warn(&why);
    }

    let chosen = options.countries(COUNTRIES.name);
    for row in 0..t.len() {
        let owner = tag_of(t, row, country_tag);
        if !chosen.is_empty() && !owner.is_some_and(|owner| chosen.iter().any(|c| &**c == owner)) {
            continue;
        }
        let key = t.rows()[row].key.as_str();
        let mut ace_who = Who::new(text_cell(t, row, name));
        if let Cell::Art(art) = t.cell(row, art) {
            ace_who = ace_who.art(art.clone());
        }
        let nickname = match t.cell(row, callsign) {
            Cell::Text(call) => call.text().map(|call| format!("“{}”", call.as_str())),
            _ => None,
        };
        if let Some(nickname) = &nickname {
            ace_who = ace_who.note(nickname);
        }
        let mut flagged = Who::new(text_cell(t, row, country));
        if let Cell::Art(art) = t.cell(row, flag) {
            flagged = flagged.art(art.clone());
        }
        let planes = t.cell(row, aircraft).list().map_or_else(|| TextValue::NotRecorded(reason(ABSENT)), aircraft_list);
        let wing_who = Who::new(text_cell(t, row, wing));
        let since_val = t.cell(row, since).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(ABSENT)));

        let mut tips = Vec::with_capacity(5);
        if let Some(nickname) = nickname {
            tips.push(TipLine::text("Nickname", known(&nickname)).of_note("ace"));
        }
        tips.push(TipLine::text("Aircraft", planes));
        let day = |value: Option<&Value>| match value.and_then(Value::measured).and_then(|hour| i32::try_from(hour.trunc()).ok()) {
            Some(hour) => known(&format_day(hour)),
            None => TextValue::NotRecorded(value.and_then(Value::reason).cloned().unwrap_or_else(|| reason(ABSENT))),
        };
        tips.push(TipLine::text("Status", text_cell(t, row, status)).divider());
        if let Cell::Value(died) = t.cell(row, killed) {
            tips.push(TipLine::text("Killed", day(Some(died))));
        }
        if let Cell::Text(killer) = t.cell(row, killer) {
            tips.push(TipLine::text("Killed By", killer.clone()));
        }

        let r = b
            .row(key)
            .who(ace_col, ace_who)
            .flags(country_col, vec![flagged])
            .who(wing_col, wing_who)
            .date(since_col, since_val)
            .tips(tips);
        if let Some(owner) = owner {
            r.country(owner);
        }
    }
    let why = match chosen {
        [] => Some(EVERY_COUNTRY.to_owned()),
        tags => views::series::Labels::of(beside).names_of(tags),
    }
    .filter(|_| withheld(population).is_none());
    b.empty("No Air Aces", why.as_deref());
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "aces",
    view: "default",
    title: "Aces",
    group: "Air",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(aces_table)),
};
