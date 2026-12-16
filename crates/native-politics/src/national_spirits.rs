use dataset::State;
use dataset::rows::{holders, reason};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::card::{ArtShape, CardBuilder, CardModel};
use widget_data::date::format_day;
use widget_data::model::{Cell, Valid};
use widget_data::{Format, NumberFormat, TextValue};

use crate::ideas::{ACTIVE, ACTIVE_ART_AT, ACTIVE_DESCRIPTION_AT, HELD_BEFORE_AT, KIND_AT, NAME_AT, SINCE_AT, is_spirit};

pub const CHOOSE: &str = "Choose a country to see its national spirits.";
pub const NONE: &str = "No National Spirits";
const NO_NAME: &str = "This recording does not hold this idea's name";
const NO_SINCE: &str = "When this was taken was not recorded";
pub const SECTION: &str = "spirits";
const ACTIVE_SECTION: &str = "Active";

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &ACTIVE, params: &[] }, LABELS];

fn text(cell: &Cell, why: &str) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(why)),
    }
}

fn whole(cell: &Cell) -> Option<i64> {
    match cell {
        Cell::Value(value) => value.exact().and_then(|fixed| i64::try_from(fixed.trunc()).ok()),
        _ => None,
    }
}

fn since(row: &[Cell]) -> Option<TextValue> {
    match (whole(&row[SINCE_AT]).and_then(|hour| i32::try_from(hour).ok()), whole(&row[HELD_BEFORE_AT])) {
        (Some(_), Some(1)) => None,
        (Some(hour), Some(_)) => Some(widget_models::card::named(&format_day(hour))),
        _ => Some(TextValue::NotRecorded(reason(NO_SINCE))),
    }
}

fn sort_name(value: &TextValue) -> String {
    value.text().map(|text| text.as_str().to_owned()).unwrap_or_default()
}

fn unclassified(row: &[Cell]) -> Option<TextValue> {
    let kind = text(&row[KIND_AT], NO_NAME);
    (!matches!(kind, TextValue::Known(_))).then_some(kind)
}

fn description(row: &[Cell]) -> Option<TextValue> {
    match row.get(ACTIVE_DESCRIPTION_AT) {
        Some(Cell::Text(desc)) => Some(desc.clone()),
        _ => None,
    }
}

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    if let Some(Side::Read(labels)) = beside.of(LABELS.dataset)
        && labels.missing.is_none()
        && holders(&labels.table, tag).next().is_none()
    {
        return Err(views::common::country_absent());
    }
    let table = &state.table;
    let mut spirits: Vec<(i64, String, &str, &[Cell])> = holders(table, tag)
        .filter_map(|key| table.position(key))
        .map(|at| (table.rows()[at].key.as_str(), table.rows()[at].cells.as_slice()))
        .filter(|(_, row)| is_spirit(&text(&row[KIND_AT], NO_NAME)))
        .map(|(key, row)| (whole(&row[SINCE_AT]).unwrap_or(i64::MAX), sort_name(&text(&row[NAME_AT], NO_NAME)), key, row))
        .collect();
    spirits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(b.2)));
    let mut builder = CardBuilder::new(hour, "Held", Format::Number(NumberFormat::new(0)));
    builder.art_shape(ArtShape::Square);
    if !spirits.is_empty() {
        builder.section(SECTION, widget_models::card::named(ACTIVE_SECTION)).tally(widget_models::card::named(&spirits.len().to_string()));
    }
    for (_, _, key, row) in &spirits {
        let mut item = builder.item(key, text(&row[NAME_AT], NO_NAME));
        if let Some(since) = since(row) {
            item = item.figure_led("Since", since);
        }
        if let Some(kind) = unclassified(row) {
            item = item.sub(kind);
        }
        if let Some(desc) = description(row) {
            item = item.tip(desc);
        }
        if let Some(Cell::Art(art)) = row.get(ACTIVE_ART_AT) {
            item = item.art(art.clone());
        }
        let _ = item;
    }
    if spirits.is_empty() {
        builder.list("none", None, Vec::new(), widget_models::card::named(NONE));
    }
    builder.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "national-spirits",
    view: "default",
    title: "National Spirits",
    group: "Politics",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: "country", prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Card(card)),
};
