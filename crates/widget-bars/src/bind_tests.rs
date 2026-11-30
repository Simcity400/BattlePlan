use std::sync::Arc;

use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue, Value, ValueKind};

use crate::bind::{Bind, BindError, Parts, project};
use crate::model::{Form, col};

fn known(v: i64) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::from(v))))
}

fn not_recorded(why: &str) -> Cell {
    Cell::Value(Value::NotRecorded(Reason::new(why).unwrap()))
}

fn name(n: &str) -> Cell {
    Cell::Text(TextValue::from_option(Some(n), Reason::new("no name").unwrap()))
}

fn army() -> Table {
    let mut t = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("battalions", "Battalions"),
        Column::new("part:infantry", "Infantry").paint(Paint::Series(0)),
        Column::new("part:armor", "Armor").paint(Paint::Series(1)),
    ]);
    let rows = [
        ("GER", "German Reich", known(200), known(150), known(50)),
        ("SOV", "Soviet Union", known(180), not_recorded("Part breakdown unavailable"), not_recorded("Part breakdown unavailable")),
        ("ITA", "Italy", not_recorded("Battalions not recorded at this hour"), not_recorded("x"), not_recorded("x")),
        ("FRA", "France", known(180), known(100), known(80)),
    ];
    for (key, n, total, a, b) in rows {
        t.push(RowKey::from(key), vec![name(n), Cell::Paint(Paint::Series(2)), Cell::Empty, total, a, b]).unwrap();
    }
    t
}

fn keys(model: &crate::model::BarsModel) -> Vec<&str> {
    model.rows.rows().iter().map(|r| r.key.as_str()).collect()
}

fn kind(model: &crate::model::BarsModel, key: &str, column: &str) -> ValueKind {
    let row = model.rows.position(&RowKey::from(key)).unwrap();
    model.rows.cell(row, model.rows.column(column).unwrap()).value().unwrap().kind()
}

#[test]
fn a_race_orders_by_value_then_name_and_keeps_missing_rows_last_as_missing() {
    let mut bind = Bind::race("battalions");
    bind.ranks = true;
    let model = project(&bind, &army(), 300).unwrap();
    assert_eq!(model.hour, 300);
    assert_eq!(model.spec.0.form, Form::Race);
    assert_eq!(keys(&model), ["GER", "FRA", "SOV", "ITA"]);
    assert_eq!(kind(&model, "ITA", col::VALUE), ValueKind::NotRecorded);
    let rank = model.rows.column(col::RANK).unwrap();
    let ranks: Vec<_> = (0..model.rows.len()).map(|i| model.rows.cell(i, rank).int()).collect();
    assert_eq!(ranks, [Some(1), Some(2), Some(2), None]);
    let label = &model.rows.columns()[model.rows.column(col::VALUE).unwrap()].label;
    assert_eq!(&**label, "Battalions");
}

#[test]
fn top_keeps_the_leaders_and_a_followed_country_beyond_them() {
    let mut bind = Bind::race("battalions");
    bind.top = Some(2);
    assert_eq!(keys(&project(&bind, &army(), 0).unwrap()), ["GER", "FRA"]);
    bind.followed = Some(RowKey::from("ITA"));
    let model = project(&bind, &army(), 0).unwrap();
    assert_eq!(keys(&model), ["GER", "FRA", "ITA"]);
    assert_eq!(model.spec.0.top, Some(2));
    assert_eq!(model.spec.0.followed, Some(RowKey::from("ITA")));
    bind.followed = Some(RowKey::from("SOV"));
    bind.ranks = true;
    let model = project(&bind, &army(), 0).unwrap();
    assert_eq!(keys(&model), ["GER", "FRA", "SOV"]);
    let rank = model.rows.column(col::RANK).unwrap();
    assert_eq!(model.rows.cell(2, rank).int(), Some(2), "a followed row beyond the top keeps its true rank");
}

#[test]
fn chosen_countries_filter_the_rows_at_read_time() {
    let mut bind = Bind::race("battalions");
    bind.only = Some(vec![RowKey::from("SOV"), RowKey::from("ITA"), RowKey::from("JAP")]);
    assert_eq!(keys(&project(&bind, &army(), 0).unwrap()), ["SOV", "ITA"]);
}

#[test]
fn a_mix_splits_the_whole_into_its_recorded_parts_and_withholds_unsplit_rows() {
    let bind = Bind::shares("battalions", Parts::Prefix(Arc::from("part:")));
    let model = project(&bind, &army(), 300).unwrap();
    assert_eq!(model.spec.0.form, Form::Shares);
    assert_eq!(keys(&model), ["GER", "FRA", "SOV", "ITA"]);
    let parts: Vec<&str> = model.rows.columns().iter().filter(|c| c.key.starts_with(col::PART)).map(|c| &*c.label).collect();
    assert_eq!(parts, ["Infantry", "Armor"]);
    let ger = model.rows.position(&RowKey::from("GER")).unwrap();
    let infantry = model.rows.columns().iter().position(|c| c.key.starts_with(col::PART) && &*c.label == "Infantry").unwrap();
    assert_eq!(model.rows.cell(ger, infantry).value().and_then(Value::measured), Some(Fixed::integer(150)));
    let sov = model.rows.position(&RowKey::from("SOV")).unwrap();
    assert_eq!(model.rows.cell(sov, infantry).value().unwrap().kind(), ValueKind::NotRecorded);
    assert_eq!(kind(&model, "ITA", col::WHOLE), ValueKind::NotRecorded);
}

#[test]
fn a_missing_column_is_refused_by_name() {
    assert_eq!(project(&Bind::race("manpower"), &army(), 0).unwrap_err(), BindError::Column(Arc::from("manpower")));
}
