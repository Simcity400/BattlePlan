use dataset::rows::reason;
use dataset::{ART, NAME, PAINT, State, TAG};
use views::common::COUNTRIES;
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Table, Valid};
use widget_data::date::format_day;
use widget_data::{Direction, Fixed, Format, Text, TextValue, Value};
use widget_models::table::{Figure, Kind, TableBuilder, TableModel, TipLine, Who};

use crate::exiles::EXILES;

const OPTIONS: &[OptionSpec] = &[COUNTRIES];
const READS: &[Read] = &[Read { dataset: &EXILES, params: &[] }, views::series::HOLDERS];
const ABSENT: &str = "The recording holds no exile reading for this country at this hour.";
const MISSING: &str = "Governments in exile were not recorded";
const EMPTY: &str = "No Governments In Exile";
const NO_NAME: &str = "The recording holds no name for this country.";

fn text(t: &Table, row: usize, column: Option<usize>) -> Option<TextValue> {
    match column.map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn who(t: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>) -> Who {
    let mut who = Who::new(text(t, row, name).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME))));
    if let Some(Cell::Paint(p)) = paint.map(|c| t.cell(row, c)) {
        who = who.paint(*p);
    }
    if let Some(Cell::Art(a)) = art.map(|c| t.cell(row, c)) {
        who = who.art(a.clone());
    }
    who
}

fn withheld(population: &Population) -> Option<String> {
    match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, 1) => Some("The ranking is incomplete: 1 contender is not placed.".to_owned()),
        (None, n) => Some(format!("The ranking is incomplete: {n} contenders are not placed.")),
    }
}

fn share_of_whole(legitimacy: &Value) -> Option<Value> {
    let percent = legitimacy.measured()?;
    Fixed::new(percent.units(), percent.scale().checked_add(2)?).ok().map(Value::known)
}

fn last_read(read: &Value, hour: i32) -> Vec<TipLine> {
    let Some(at) = read.measured().and_then(|at| i32::try_from(at.trunc()).ok()).filter(|&at| at < hour) else { return Vec::new() };
    Text::new(format_day(at)).map(|day| vec![TipLine::text("Resources last read", TextValue::Known(day))]).unwrap_or_default()
}

fn exiles_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (host, host_art, host_tag) = (column("host").map_err(views::not_recorded)?, t.column("host-art"), t.column("host-tag"));
    let (legitimacy, manpower, cap, air, leaders) = (column("legitimacy").map_err(views::not_recorded)?, column("manpower").map_err(views::not_recorded)?, column("manpower-cap").map_err(views::not_recorded)?, column("air-crews").map_err(views::not_recorded)?, column("leaders").map_err(views::not_recorded)?);
    let (name, paint, art, tag) = (t.column(NAME.key), t.column(PAINT.key), t.column(ART.key), t.column(TAG.key));
    let read_hour = t.column("read-hour");
    let label = |c: usize| t.columns()[c].label.to_string();
    let absent = reason(ABSENT);
    let read = |row: usize, c: usize| t.cell(row, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));

    let mut b = TableBuilder::new(hour);
    let country_col = b.who("country", "Country").pinned().id();
    let host_col = b.who("host", &label(host)).id();
    let legitimacy_col = b.figure_as("legitimacy", &label(legitimacy), t.columns()[legitimacy].format.clone(), Kind::Track).absent(absent.clone()).id();
    let manpower_col = b.figure_as("manpower", &label(manpower), Format::Integer, Kind::OutOf).bars().absent(absent.clone()).id();
    let air_col = b.figure("air-crews", &label(air), Format::Integer).absent(absent.clone()).id();
    let leaders_col = b.figure("leaders", &label(leaders), Format::Integer).absent(absent.clone()).id();
    b.sort(manpower_col, Direction::Descending);
    if let Some(why) = withheld(population) {
        b.warn(&why);
    }

    let chosen = options.countries(COUNTRIES.name);
    let held_by = |row: usize, at: Option<usize>| text(t, row, at).and_then(|v| v.text().map(|t| t.as_str().to_owned()));
    let mut shown = 0;
    for i in 0..t.len() {
        if !chosen.is_empty() && ![held_by(i, tag), held_by(i, host_tag)].iter().flatten().any(|tag| chosen.iter().any(|c| **c == **tag)) {
            continue;
        }
        let key = t.rows()[i].key.as_str();
        let legitimacy_value = read(i, legitimacy);
        let legitimacy_figure = Figure { bar: share_of_whole(&legitimacy_value), ..Figure::of(legitimacy_value) };
        b.row(key)
            .who(country_col, who(t, i, name, paint, art))
            .who(host_col, who(t, i, Some(host), None, host_art))
            .figure(legitimacy_col, legitimacy_figure)
            .figure(manpower_col, Figure { of: Some(read(i, cap)), ..Figure::of(read(i, manpower)) })
            .value(air_col, read(i, air))
            .value(leaders_col, read(i, leaders))
            .country(key.split_once('#').map_or(key, |(tag, _)| tag))
            .tips(read_hour.map(|c| last_read(&read(i, c), hour)).unwrap_or_default());
        shown += 1;
    }
    if shown == 0 {
        let why = match chosen {
            [] => Some("No country has a government in exile at this date".to_owned()),
            tags => views::series::Labels::of(beside).names_of(tags).map(|names| format!("No government in exile belongs to or is hosted by {names} at this date")),
        }
        .filter(|_| withheld(population).is_none());
        b.empty(EMPTY, why.as_deref());
    }
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "governments-in-exile",
    view: "default",
    title: "Governments In Exile",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Table(exiles_table),
};
