use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Direction, Fixed, Format, TextValue, Value};
use widget_models::table::{Figure, TableBuilder, TableModel, TipLine, Who};

use crate::chosen;
use crate::equipment::DIVISION_EQUIPMENT;
use crate::template_equipment::TEMPLATE_EQUIPMENT;

const CHOOSE: &str = "Choose a country to see its division equipment.";
const MISSING: &str = "Division equipment was not recorded";
const NONE: &str = "No Divisions";
const UNREAD: &str = "Divisions not recorded";
const STOCKPILE: &str = "In stockpile";
const OTHER_DESIGNS: &str = "Other designs";
const DESIGNS_LISTED: usize = 5;
const OTHER_UNREAD: &str = "Some of these designs' holdings were not recorded";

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

fn unread(unknown: Value) -> Option<TipLine> {
    (!matches!(unknown, Value::Zero)).then(|| TipLine::value(UNREAD, unknown, Format::Integer).divider())
}

fn type_tips(t: &Table, row: usize, c: &[usize], rows: &[usize]) -> Vec<TipLine> {
    let mut tips: Vec<TipLine> = unread(chosen::value(t, row, c[10])).into_iter().collect();
    let key = t.rows()[row].key.as_str();
    let mut designs: Vec<usize> = rows.iter().copied().filter(|&design| chosen::text(t, design, c[1]).text().is_some_and(|parent| parent.as_str() == key)).collect();
    designs.sort_by_key(|&design| std::cmp::Reverse(chosen::value(t, design, c[5]).measured()));
    let rest = designs.split_off(designs.len().min(DESIGNS_LISTED + usize::from(designs.len() == DESIGNS_LISTED + 1)));
    for (at, &design) in designs.iter().enumerate() {
        let label = chosen::text(t, design, c[2]).text().map_or_else(|| widget_data::missing::DASH.to_owned(), |name| name.as_str().to_owned());
        let line = TipLine::value(label, chosen::value(t, design, c[5]), Format::Integer).indent();
        tips.push(if at == 0 { line.divider() } else { line });
    }
    if !rest.is_empty() {
        let held = rest.iter().try_fold(Fixed::ZERO, |sum, &design| chosen::value(t, design, c[5]).measured().and_then(|v| sum.checked_add(v).ok()));
        let held = held.map_or_else(|| Value::NotRecorded(reason(OTHER_UNREAD)), Value::known);
        tips.push(TipLine::value(format!("{OTHER_DESIGNS} ({})", rest.len()), held, Format::Integer).indent());
    }
    let stock = chosen::value(t, row, c[11]);
    if stock.measured().is_some() {
        let label = chosen::number(t, row, c[12]).and_then(|hour| i32::try_from(hour).ok()).map_or_else(|| STOCKPILE.to_owned(), |hour| format!("{STOCKPILE} ({})", format_day(hour)));
        tips.push(TipLine::value(label, stock, Format::Integer).divider());
    }
    tips
}

const GIVES_WAY_FIRST: u16 = 3;
const GIVES_WAY_SECOND: u16 = 2;
const GIVES_WAY_THIRD: u16 = 1;

pub fn by_equipment(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = chosen::tag(options)?;
    let t = &state.table;
    let c = columns(state, &["country", "parent", "name", "art", "designs", "held", "needed", "missing", "fill", "short", "unknown", "stock", "stock-hour"]).map_err(views::not_recorded)?;
    let rows = chosen::rows(t, c[0], tag)?;
    let mut b = TableBuilder::new(hour);
    b.noun("Equipment Type", "Equipment Types");
    let who = b.who("type", "Equipment").pinned().id();
    let missing = b.figure("missing", "Short", Format::Integer).absent(chosen::absent()).id();
    let fill = b.figure("fill", "Fill", Format::Progress).absent(chosen::absent()).bars().id();
    let held = b.figure("held", "In Divisions", Format::Integer).absent(chosen::absent()).priority(GIVES_WAY_SECOND).id();
    let needed = b.figure("needed", "Needed", Format::Integer).absent(chosen::absent()).priority(GIVES_WAY_THIRD).id();
    let short = b.figure("short", "Divisions Short", Format::Integer).absent(chosen::absent()).priority(GIVES_WAY_FIRST).id();
    b.sort(missing, Direction::Descending);
    if let Some(why) = chosen::withheld(population, "country") {
        b.warn(&why);
    }
    if rows.is_empty() {
        b.empty(NONE, None);
    }
    let mut warned = false;
    for &row in &rows {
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
        let mut gap = Figure::of(shortfall.clone());
        if shortage(&shortfall) {
            gap = gap.alert();
        }
        let filled = chosen::value(t, row, c[8]);
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, name).value(held, chosen::value(t, row, c[5])).value(needed, chosen::value(t, row, c[6])).figure(missing, gap).figure(fill, Figure::of(filled.clone()).bar(fraction(&filled))).value(short, chosen::value(t, row, c[9]));
        match chosen::text(t, row, c[1]).text() {
            Some(parent) => r = r.parent(parent.as_str()),
            None => r = r.tips(type_tips(t, row, &c, &rows)),
        }
        r.country(tag);
    }
    b.build().map_err(views::not_built)
}

pub fn by_template(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = chosen::tag(options)?;
    let t = &state.table;
    let c = columns(state, &["country", "name", "counter", "divisions", "manpower", "strength", "fill", "short", "unknown"]).map_err(views::not_recorded)?;
    let rows = chosen::rows(t, c[0], tag)?;
    let mut b = TableBuilder::new(hour);
    b.noun("Template", "Templates");
    let who = b.who("template", "Template").pinned().id();
    let divisions = b.figure("divisions", "Divisions", Format::Integer).absent(chosen::absent()).id();
    let shares = [("manpower", "Manpower"), ("strength", "Strength"), ("fill", "Equipment Fill")].map(|(key, label)| b.figure(key, label, Format::Progress).absent(chosen::absent()).bars().id());
    let short = b.figure("short", "Types Short", Format::Integer).absent(chosen::absent()).id();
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
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, name).value(divisions, chosen::value(t, row, c[3])).tips(unread(chosen::value(t, row, c[8])).into_iter().collect());
        for (at, &col) in shares.iter().enumerate() {
            let share = chosen::value(t, row, c[4 + at]);
            r = r.figure(col, Figure::of(share.clone()).bar(fraction(&share)));
        }
        r.value(short, chosen::value(t, row, c[7])).country(tag);
    }
    b.build().map_err(views::not_built)
}

fn equipment(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    by_equipment(options, state, population, hour)
}

fn templates(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    by_template(options, state, population, hour)
}

pub static EQUIPMENT: View = View {
    kind: "division-equipment",
    view: "equipment",
    title: "Division Equipment",
    group: "Army",
    label: "By Equipment",
    family: Family::Table,
    reads: &[Read { dataset: &DIVISION_EQUIPMENT, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(equipment)),
};

pub static TEMPLATE: View = View {
    kind: "division-equipment",
    view: "template",
    title: "Division Equipment",
    group: "Army",
    label: "By Template",
    family: Family::Table,
    reads: &[Read { dataset: &TEMPLATE_EQUIPMENT, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(templates)),
};
