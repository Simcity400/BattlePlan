use dataset::State;
use views::common::COUNTRIES;
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Direction, Reason, TextValue, Value};
use widget_table::{TableBuilder, TableModel, Who};

use crate::aces::{ACES, AIRCRAFT, AIRCRAFT_ART, CALLSIGN, COUNTRY, COUNTRY_TAG, FLAG, KILLER, SINCE, STATUS, WING};

const OPTIONS: &[OptionSpec] = &[COUNTRIES];
const READS: &[Read] = &[Read { dataset: &ACES, params: &[] }];
const ABSENT: &str = "The dataset holds no value here for this ace at this hour.";
const MISSING: &str = "The dataset holds no aces";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn withheld(population: &Population) -> Option<String> {
    let why = population.refused.as_ref().map(|r| r.as_str().to_owned());
    match (why, population.unplaced) {
        (_, 0) => None,
        (Some(why), 1) => Some(format!("{why} (1 ace).")),
        (Some(why), n) => Some(format!("{why} ({n} aces).")),
        (None, 1) => Some("1 ace is not placed.".to_owned()),
        (None, n) => Some(format!("{n} aces are not placed.")),
    }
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

pub fn aces_table(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let t = &state.table;
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let [name, art, callsign, country, country_tag, flag, wing, aircraft, aircraft_art, since, status, killer] = [
        dataset::NAME.key,
        dataset::ART.key,
        CALLSIGN.key,
        COUNTRY.key,
        COUNTRY_TAG.key,
        FLAG.key,
        WING.key,
        AIRCRAFT.key,
        AIRCRAFT_ART.key,
        SINCE.key,
        STATUS.key,
        KILLER.key,
    ]
    .map(at);
    let (name, art, callsign, country, country_tag, flag, wing, aircraft, aircraft_art, since, status, killer) =
        (name?, art?, callsign?, country?, country_tag?, flag?, wing?, aircraft?, aircraft_art?, since?, status?, killer?);

    let mut b = TableBuilder::new(hour);
    let ace_col = b.who("ace", "Ace").pinned().id();
    let country_col = b.flags("country", "Country").id();
    let wing_col = b.text("wing", "Air wing").id();
    let aircraft_col = b.who("aircraft", "Aircraft").id();
    let since_col = b.date("since", "Ace since").id();
    let status_col = b.text("status", "Status").id();
    let killer_col = b.text("killer", "Killed by").id();
    b.sort(since_col, Direction::Descending);
    b.density(widget_table::Density::Comfortable);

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
        if let Cell::Text(call) = t.cell(row, callsign)
            && let Some(call) = call.text()
        {
            ace_who = ace_who.note(&format!("“{}”", call.as_str()));
        }
        let mut flagged = Who::new(text_cell(t, row, country));
        if let Cell::Art(art) = t.cell(row, flag) {
            flagged = flagged.art(art.clone());
        }
        let mut plane_who = Who::new(text_cell(t, row, aircraft));
        if let Cell::Art(art) = t.cell(row, aircraft_art) {
            plane_who = plane_who.art(art.clone());
        }
        let since_val = t.cell(row, since).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(ABSENT)));
        let killer_val = match t.cell(row, killer) {
            Cell::Text(text) => text.clone(),
            Cell::Empty => TextValue::NotApplicable(reason("This ace is alive or has no recorded killer")),
            _ => TextValue::NotRecorded(reason(ABSENT)),
        };

        let r = b
            .row(key)
            .who(ace_col, ace_who)
            .flags(country_col, vec![flagged])
            .text(wing_col, text_cell(t, row, wing))
            .who(aircraft_col, plane_who)
            .date(since_col, since_val)
            .text(status_col, text_cell(t, row, status))
            .text(killer_col, killer_val);
        if let Some(owner) = owner {
            r.country(owner);
        }
    }
    b.empty("No air aces at this date.", None);
    b.build().map_err(|e| e.to_string())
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
