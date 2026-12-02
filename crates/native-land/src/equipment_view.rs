use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_core::model::{Cell, Valid};
use widget_core::{Direction, Fixed, Format, TextValue, Value};
use widget_table::{Figure, TableBuilder, TableModel, Who};

use crate::chosen;
use crate::equipment::DIVISION_EQUIPMENT;
use crate::template_equipment::TEMPLATE_EQUIPMENT;

const CHOOSE: &str = "Choose a country to see its division equipment.";
const MISSING: &str = "The dataset holds no division equipment";
const NONE: &str = "No divisions at this date";

pub fn negated(value: Value) -> Value {
    match value {
        Value::Known(v) => v.get().checked_neg().map_or_else(|_| Value::NotRecorded(reason("The shortfall is too large to show")), Value::known),
        Value::Partial { value, reason: why, bound } => value.checked_neg().map_or_else(|_| Value::NotRecorded(reason("The shortfall is too large to show")), |v| Value::partial(v, why, bound)),
        other => other,
    }
}

pub fn fraction(points: &Value) -> Value {
    let of = |v: Fixed| Fixed::new(v.units(), v.scale().saturating_add(2)).ok();
    match points {
        Value::Known(v) => of(v.get()).map_or(Value::Zero, Value::known),
        Value::Partial { value, reason, bound } => of(*value).map_or(Value::Zero, |v| Value::partial(v, reason.clone(), *bound)),
        other => other.clone(),
    }
}

fn shortage(value: &Value) -> bool {
    value.measured().is_some_and(|v| !v.is_zero() && !v.is_negative())
}

fn columns<'t>(state: &'t State, keys: &[&str]) -> Result<Vec<usize>, String> {
    keys.iter().map(|key| state.table.column(key).ok_or_else(|| MISSING.to_owned())).collect()
}

pub fn by_equipment(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = chosen::tag(options, CHOOSE)?;
    let t = &state.table;
    let c = columns(state, &["country", "parent", "name", "art", "designs", "held", "needed", "missing", "fill", "short"])?;
    let rows = chosen::rows(t, c[0], tag)?;
    let mut b = TableBuilder::new(hour);
    let who = b.who("type", "Equipment").pinned().id();
    let held = b.figure("held", "In divisions", Format::Integer).absent(chosen::absent()).id();
    let needed = b.figure("needed", "Needed", Format::Integer).absent(chosen::absent()).id();
    let missing = b.figure("missing", "Missing", Format::Integer).absent(chosen::absent()).id();
    let fill = b.figure("fill", "Fill", Format::Progress).absent(chosen::absent()).bars().id();
    let short = b.figure("short", "Divisions short", Format::Integer).absent(chosen::absent()).id();
    b.sort(missing, Direction::Descending);
    if let Some(why) = chosen::withheld(population, "country") {
        b.warn(&why);
    }
    if rows.is_empty() {
        b.empty(NONE, None);
    }
    let mut warned = false;
    for row in rows {
        let mut name = Who::new(chosen::text(t, row, c[2]));
        if let Cell::Art(art) = t.cell(row, c[3]) {
            name = name.art(art.clone());
        }
        if let TextValue::NotRecorded(why) = chosen::text(t, row, c[4])
            && !warned
        {
            b.warn(why.as_str());
            warned = true;
        }
        let shortfall = chosen::value(t, row, c[7]);
        let mut gap = Figure::of(negated(shortfall.clone())).sort(shortfall.clone());
        if shortage(&shortfall) {
            gap = gap.alert();
        }
        let filled = chosen::value(t, row, c[8]);
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, name).value(held, chosen::value(t, row, c[5])).value(needed, chosen::value(t, row, c[6])).figure(missing, gap).figure(fill, Figure::of(filled.clone()).bar(fraction(&filled))).value(short, chosen::value(t, row, c[9]));
        if let Some(parent) = chosen::text(t, row, c[1]).text() {
            r = r.parent(parent.as_str());
        }
        r.country(tag);
    }
    b.build().map_err(|e| e.to_string())
}

pub fn by_template(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = chosen::tag(options, CHOOSE)?;
    let t = &state.table;
    let c = columns(state, &["country", "name", "counter", "divisions", "manpower", "strength", "fill", "short"])?;
    let rows = chosen::rows(t, c[0], tag)?;
    let mut b = TableBuilder::new(hour);
    let who = b.who("template", "Template").pinned().id();
    let divisions = b.figure("divisions", "Divisions", Format::Integer).absent(chosen::absent()).id();
    let shares = [("manpower", "Manpower"), ("strength", "Strength"), ("fill", "Equipment fill")].map(|(key, label)| b.figure(key, label, Format::Progress).absent(chosen::absent()).bars().id());
    let short = b.figure("short", "Types short", Format::Integer).absent(chosen::absent()).id();
    b.sort(shares[2], Direction::Ascending);
    if let Some(why) = chosen::withheld(population, "template") {
        b.warn(&why);
    }
    if rows.is_empty() {
        b.empty(NONE, None);
    }
    for row in rows {
        let mut name = Who::new(chosen::text(t, row, c[1]));
        if let Cell::Art(art) = t.cell(row, c[2]) {
            name = name.art(art.clone());
        }
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, name).value(divisions, chosen::value(t, row, c[3]));
        for (at, &col) in shares.iter().enumerate() {
            let share = chosen::value(t, row, c[4 + at]);
            r = r.figure(col, Figure::of(share.clone()).bar(fraction(&share)));
        }
        r.value(short, chosen::value(t, row, c[7])).country(tag);
    }
    b.build().map_err(|e| e.to_string())
}

fn equipment(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    by_equipment(options, state, population, hour)
}

fn templates(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    by_template(options, state, population, hour)
}

pub static EQUIPMENT: View = View {
    kind: "division-equipment",
    view: "equipment",
    title: "Division equipment",
    group: "Army",
    label: "By equipment",
    family: Family::Table,
    reads: &[Read { dataset: &DIVISION_EQUIPMENT, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(equipment)),
};

pub static TEMPLATE: View = View {
    kind: "division-equipment",
    view: "template",
    title: "Division equipment",
    group: "Army",
    label: "By template",
    family: Family::Table,
    reads: &[Read { dataset: &TEMPLATE_EQUIPMENT, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(templates)),
};
