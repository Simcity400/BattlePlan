use views::Population;
use views::common::COUNTRY;
use views::Options;
use widget_core::model::{Cell, Table};
use widget_core::{Reason, TextValue, Value};

pub const ABSENT: &str = "The dataset holds no value here at this hour.";

pub fn absent() -> Reason {
    dataset::rows::reason(ABSENT)
}

pub fn tag<'o>(options: &'o Options, choose: &str) -> Result<&'o str, String> {
    options.country(COUNTRY.name).ok_or_else(|| choose.to_owned())
}

fn owner(t: &Table, row: usize, column: usize) -> Option<&str> {
    match t.cell(row, column) {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

pub fn rows(t: &Table, country: usize, tag: &str) -> Result<Vec<usize>, String> {
    let rows: Vec<usize> = (0..t.len()).filter(|&row| owner(t, row, country).is_some_and(|o| o.split_once('#').map_or(o, |(tag, _)| tag) == tag)).collect();
    let mut owners: Vec<&str> = rows.iter().filter_map(|&row| owner(t, row, country)).collect();
    owners.sort_unstable();
    owners.dedup();
    match owners.as_slice() {
        [_, _, ..] => Err(format!("{tag} is held by {} at this hour; choose one of them", owners.join(" and "))),
        _ => Ok(rows),
    }
}

pub fn text(t: &Table, row: usize, column: usize) -> TextValue {
    match t.cell(row, column) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(absent()),
    }
}

pub fn value(t: &Table, row: usize, column: usize) -> Value {
    t.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent()))
}

pub fn number(t: &Table, row: usize, column: usize) -> Option<i128> {
    match t.cell(row, column).value() {
        Some(Value::Known(v)) => Some(v.get().trunc()),
        Some(Value::Zero) => Some(0),
        _ => None,
    }
}

pub fn withheld(population: &Population, what: &str) -> Option<String> {
    let why = population.refused.as_ref().map(|r| r.as_str().to_owned());
    match (why, population.unplaced) {
        (_, 0) => None,
        (Some(why), 1) => Some(format!("{why} (1 {what}).")),
        (Some(why), n) => Some(format!("{why} ({n} {what}s).")),
        (None, n) => Some(format!("{n} {what}s are not listed.")),
    }
}
