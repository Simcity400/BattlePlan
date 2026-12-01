use dataset::State;
use views::common::COUNTRIES;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_core::model::{Cell, Valid};
use widget_core::{Direction, Format, Reason, TextValue, Value};
use widget_table::{TableBuilder, TableModel, Who};

use crate::decorated::DECORATED;

const ABSENT: &str = "The dataset holds no value here for this division at this hour.";
const MISSING: &str = "The dataset holds no decorated divisions";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn withheld(population: &Population) -> Option<String> {
    let why = population.refused.as_ref().map(|r| r.as_str().to_owned());
    match (why, population.unplaced) {
        (_, 0) => None,
        (Some(why), 1) => Some(format!("{why} (1 division).")),
        (Some(why), n) => Some(format!("{why} ({n} divisions).")),
        (None, n) => Some(format!("{n} divisions are not ranked.")),
    }
}

pub fn decorated(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, String> {
    let t = &state.table;
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (name, counter, country, flag) = (at("name")?, at("counter")?, at("country")?, at("flag")?);
    let absent = reason(ABSENT);
    let text = |row: usize, column: usize| match t.cell(row, column) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(absent.clone()),
    };
    let mut b = TableBuilder::new(hour);
    let who = b.who("division", "Division").pinned().id();
    let flags = b.flags("country", "Country").id();
    let mut figures = Vec::new();
    for key in ["medals", "enemy-killed", "casualties"] {
        let c = at(key)?;
        let spec = &t.columns()[c];
        figures.push((c, b.figure(&spec.key, &spec.label, Format::Integer).absent(absent.clone()).id()));
    }
    b.sort(figures[0].1, Direction::Descending);
    if let Some(why) = withheld(population) {
        b.warn(&why);
    }
    let chosen = options.countries(COUNTRIES.name);
    for row in 0..t.len() {
        let tag = text(row, country);
        let owner = tag.text().map(|t| t.as_str().split_once('#').map_or(t.as_str(), |(tag, _)| tag).to_owned());
        if !chosen.is_empty() && !owner.as_deref().is_some_and(|owner| chosen.iter().any(|c| &**c == owner)) {
            continue;
        }
        let mut division = Who::new(text(row, name));
        if let Cell::Art(a) = t.cell(row, counter) {
            division = division.art(a.clone());
        }
        let mut flagged = Who::new(tag);
        if let Cell::Art(a) = t.cell(row, flag) {
            flagged = flagged.art(a.clone());
        }
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, division).flags(flags, vec![flagged]);
        for &(c, id) in &figures {
            r = r.value(id, t.cell(row, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())));
        }
        if let Some(owner) = owner {
            r.country(&owner);
        }
    }
    b.build().map_err(|e| e.to_string())
}

fn program(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    decorated(options, state, population, hour)
}

pub static TABLE: View = View {
    kind: "most-decorated-divisions",
    view: "default",
    title: "Most decorated divisions",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &DECORATED, params: &[] }],
    options: &[COUNTRIES],
    choose: None,
    program: Program::Table(program),
};
