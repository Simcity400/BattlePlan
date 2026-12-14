use std::sync::Arc;

use dataset::State;
use game_model::air_missions::MISSIONS as MISSION_COUNT;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::frame::Total;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Direction, Format, Reason, TextValue, Value};
use widget_models::table::{Col, TableBuilder, TableModel, Who, kind};

use crate::missions::{MISSIONS, WINGS};

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &MISSIONS, params: &[] }, views::series::HOLDERS];
const CHOOSE: &str = "Choose a country to see its air missions.";
const MISSING: &str = "Air missions were not recorded";
const ABSENT: &str = "Not recorded for this region at this hour";
const UNSUMMED: &str = "The wings in all regions do not fit one figure";
pub const WINGS_UNIT: &str = "Wings";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn owner_of(key: &str) -> &str {
    key.split_once('/').map_or(key, |(owner, _)| owner)
}

fn tag_of(owner: &str) -> &str {
    owner.split_once('#').map_or(owner, |(tag, _)| tag)
}

fn region_text(t: &Table, row: usize, column: usize) -> TextValue {
    match t.cell(row, column) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(ABSENT)),
    }
}

pub fn missions_table(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let t = &state.table;
    let name_col = t.column(dataset::NAME.key).ok_or_else(|| MISSING.to_owned()).map_err(views::not_recorded)?;
    let wings_col = t.column(WINGS.key).ok_or_else(|| MISSING.to_owned()).map_err(views::not_recorded)?;

    let rows: Vec<usize> = (0..t.len())
        .filter(|&row| tag_of(owner_of(t.rows()[row].key.as_str())) == tag)
        .collect();
    let mut owners: Vec<&str> = rows.iter().map(|&row| owner_of(t.rows()[row].key.as_str())).collect();
    owners.sort_unstable();
    owners.dedup();
    if owners.len() > 1 {
        return Err(views::common::shared_tag());
    }

    let mission_indices: Vec<usize> = (0..MISSION_COUNT)
        .filter_map(|bit| t.column(&format!("m{bit}")))
        .filter(|&col| rows.iter().any(|&row| !matches!(t.cell(row, col), Cell::Empty | Cell::Value(Value::Zero))))
        .collect();

    let absent = reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    b.noun("Region", "Regions");
    let region_id = b.who("region", "Region").pinned().id();
    let mission_cols: Vec<(usize, Col<kind::Figure>)> = mission_indices
        .into_iter()
        .map(|col| {
            let spec = &t.columns()[col];
            (col, b.figure(&spec.key, &spec.label, Format::Integer).unit("Aircraft").absent(absent.clone()).id())
        })
        .collect();
    let wings_id = b.figure("wings", "Wings", Format::Integer).absent(absent.clone()).id();
    b.sort(wings_id, Direction::Descending);

    let mut wings = Vec::with_capacity(rows.len());
    for &row in &rows {
        let key = t.rows()[row].key.as_str();
        let mut r = b.row(key).who(region_id, Who::new(region_text(t, row, name_col)));
        for &(col, id) in &mission_cols {
            let value = match t.cell(row, col) {
                Cell::Value(value) => value.clone(),
                Cell::Empty => Value::Zero,
                _ => Value::NotRecorded(absent.clone()),
            };
            r = r.value(id, value);
        }
        let wings_val = t.cell(row, wings_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));
        wings.push(wings_val.clone());
        r.value(wings_id, wings_val);
    }
    let why = views::series::Labels::of(beside).tag_name(tag);
    b.empty("No Active Air Missions", why.as_deref());
    let model = b.build().map_err(views::not_built)?;
    if rows.is_empty() {
        return Ok(model);
    }
    let value = Value::sum(wings.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(UNSUMMED)));
    Valid::new(model.into_model().totalled(Total { value, format: Format::Integer, unit: Some(Arc::from(WINGS_UNIT)), out: None })).map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "air-missions",
    view: "default",
    title: "Air Missions",
    group: "Air",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(missions_table)),
};
