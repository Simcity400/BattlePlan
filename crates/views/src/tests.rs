use std::sync::Arc;

use dataset::State;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue, Value};

use crate::{OptionValue, Program, ViewError, all, find};

#[test]
fn registration_enumerates_every_declared_view_and_each_reads_a_registered_dataset() {
    let ids: Vec<String> = all().map(|v| v.id()).collect();
    assert_eq!(ids, ["army-size/mix", "army-size/race", "factories/country", "factories/mix", "factories/race"]);
    for view in all() {
        let options = view.options(Vec::new()).unwrap();
        let sources = view.sources(&options).unwrap();
        assert_eq!(sources.len(), 1, "{}", view.id());
        assert!(std::ptr::eq(find(view.kind, view.view).unwrap(), view));
    }
}

#[test]
fn an_option_feeds_the_dataset_key_and_bad_values_are_refused_by_name() {
    let race = find("army-size", "race").unwrap();
    let host = race.options([("countFor".to_owned(), OptionValue::Choice(Arc::from("host")))]).unwrap();
    assert_eq!(race.sources(&host).unwrap()[0].to_string(), "land.army?count=host");
    let owner = race.options(Vec::new()).unwrap();
    assert_eq!(race.sources(&owner).unwrap()[0].to_string(), "land.army?count=owner");
    assert!(matches!(race.options([("countFor".to_owned(), OptionValue::Choice(Arc::from("both")))]), Err(ViewError::Option(_))));
    assert!(matches!(race.options([("top".to_owned(), OptionValue::Count(Some(0)))]), Err(ViewError::Option(_))));
    assert!(matches!(race.options([("colour".to_owned(), OptionValue::Toggle(true))]), Err(ViewError::Option(_))));
}

fn factories() -> State {
    let mut columns = vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art")];
    for g in ["military", "naval", "civilian", "all"] {
        for m in ["built", "available", "top-bar"] {
            columns.push(Column::new(format!("{g}.{m}"), g));
        }
    }
    let mut t = Table::new(columns);
    let n = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
    for (tag, base) in [("AAA", 10), ("BBB", 30), ("CCC", 20)] {
        let mut cells = vec![Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap())), Cell::Paint(Paint::Series(0)), Cell::Empty];
        for g in 1..=4 {
            for m in 1..=3 {
                cells.push(n(base * g + m));
            }
        }
        t.push(RowKey::from(tag), cells).unwrap();
    }
    State::new(t)
}

#[test]
fn a_bars_view_is_its_dataset_bound_by_options_with_no_per_hour_code() {
    let race = find("factories", "race").unwrap();
    let Program::Bars(program) = race.program else { panic!("race is a plain binding") };
    let options = race.options([("top".to_owned(), OptionValue::Count(Some(2))), ("mode".to_owned(), OptionValue::Choice(Arc::from("built")))]).unwrap();
    let model = widget_bars::project(&program(&options), &factories().table, 5).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["BBB", "CCC"]);
    let value = model.rows.column(widget_bars::col::VALUE).unwrap();
    assert_eq!(model.rows.cell(0, value).value().and_then(Value::measured), Some(Fixed::integer(121)));
}

#[test]
fn the_one_country_view_transposes_the_chosen_row_and_names_what_is_missing() {
    let view = find("factories", "country").unwrap();
    let Program::BarsAt(program) = view.program else { panic!("the one-country view is per hour") };
    let none = view.options(Vec::new()).unwrap();
    assert!(program(&none, &factories(), 0).unwrap_err().contains("Choose a country"));
    let ccc = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("CCC"))))]).unwrap();
    let model = program(&ccc, &factories(), 7).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["civilian", "naval", "military"]);
    let gone = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert!(program(&gone, &factories(), 0).unwrap_err().contains("ZZZ"));
}
