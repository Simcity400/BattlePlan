use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, LABELS, Lines, Look};
use views::{Beside, Choices, Family, Gain, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, Slice, Stepping, Unset, View, choices};
use widget_bars::{BarsModel, Bind};
use widget_core::model::{Cell, Row, RowKey, Table, Valid};
use widget_core::{Format, TextValue, Value};
use widget_time_chart::TimeChartModel;

use crate::produced::{ABSENT, AMOUNT, COUNT as COUNT_PARAM, MEASURE as MEASURE_PARAM, PRODUCED, REFITS as REFITS_PARAM, WHOLE};
use crate::produced_types::{self, TYPES};

pub const DETAIL: &str = "production:produced";
pub const COUNT: OptionSpec = OptionSpec { name: "count", label: "Count", kind: OptionKind::Choice { choices: &[("units", "Units"), ("ic", "Factory IC")], default: "units" } };
pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: "Measure",
    kind: OptionKind::Choice { choices: &[("day", "Per Day"), ("week", "Per Week"), ("month", "Per Month"), ("total", "Since Recording Start")], default: "day" },
};
pub const REFITS: OptionSpec = OptionSpec { name: "refits", label: "Count Refitted Ships", kind: OptionKind::Toggle { default: false } };

pub static TYPE_CHOICES: Choices = Choices {
    dataset: &TYPES,
    key: produced_types::TOKEN.key,
    label: dataset::NAME.key,
    art: Some(dataset::ART.key),
    group: None,
    choose: "Choose Equipment",
    find: "Find An Equipment Type",
    every: None,
    unset: Unset::Every,
};

pub const EQUIPMENT: OptionSpec = OptionSpec { name: "equipment", label: "Equipment", kind: OptionKind::Rows(&TYPE_CHOICES) };

const OPTIONS: &[OptionSpec] = &[COUNT, MEASURE, EQUIPMENT, REFITS, TOP, FOLLOW, COUNTRIES];

const REFITS_TOGGLE: Param = Param::Toggle { option: REFITS.name, on: "with", off: "without" };
const PARAMS: &[(&str, Param)] = &[(COUNT_PARAM.name, Param::Option(COUNT.name)), (REFITS_PARAM.name, REFITS_TOGGLE), (MEASURE_PARAM.name, Param::Option(MEASURE.name))];
const TYPES_READ: Read = Read { dataset: &TYPES, params: &[(REFITS_PARAM.name, REFITS_TOGGLE)] };

pub const ONE_TYPE: &str = "Lines show one equipment type at a time: choose one, or none.";
const NOTHING_DELIVERED: &str = "No units at this date.";
const REDEFAULTED: &str = "The most delivered equipment type changes at this hour, so the chart is projected again";
const UNITS: &str = "units";
const IC: &str = "IC";

#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub tokens: Vec<u32>,
    pub unit: Arc<str>,
    pub followed: bool,
}

fn units(options: &Options) -> bool {
    options.choice(COUNT.name) != "ic"
}

fn label_text(name: &TextValue) -> Option<Arc<str>> {
    name.text().map(|text| Arc::from(text.as_str()))
}

fn types_state<'s>(beside: &Beside<'s>) -> Result<&'s State, String> {
    match beside.of(&TYPES) {
        Some(Side::Read(state)) => state.missing.as_ref().map_or(Ok(state.as_ref()), |why| Err(why.to_string())),
        Some(Side::Without(why)) => Err(why.to_string()),
        None => Err(format!("This view takes its equipment from {}, and it was not read", TYPES.name)),
    }
}

fn most_delivered(state: &State) -> Option<(u32, Arc<str>)> {
    let t = &state.table;
    let (token, name, delivered) = (t.column(produced_types::TOKEN.key)?, t.column(dataset::NAME.key)?, t.column(produced_types::UNITS.key)?);
    let mut best: Option<(widget_core::Fixed, u32, Arc<str>)> = None;
    for row in t.rows() {
        let Some(units) = row.cells[delivered].value().and_then(Value::measured).filter(|units| *units > widget_core::Fixed::ZERO) else { continue };
        let Some(key) = row.cells[token].text().and_then(TextValue::text).and_then(|text| text.as_str().parse::<u32>().ok()) else { continue };
        let label = match &row.cells[name] {
            Cell::Text(text) => label_text(text),
            _ => None,
        }
        .unwrap_or_else(|| Arc::from(key.to_string()));
        if best.as_ref().is_none_or(|(most, _, _)| units > *most) {
            best = Some((units, key, label));
        }
    }
    best.map(|(_, key, label)| (key, label))
}

pub fn drawn(options: &Options, beside: &Beside<'_>) -> Result<Drawn, String> {
    let counting_units = units(options);
    if options.rows(EQUIPMENT.name).is_empty() {
        if !counting_units {
            return Ok(Drawn { tokens: vec![WHOLE], unit: Arc::from(IC), followed: false });
        }
        let (token, name) = most_delivered(types_state(beside)?).ok_or_else(|| NOTHING_DELIVERED.to_owned())?;
        return Ok(Drawn { tokens: vec![token], unit: name, followed: true });
    }
    let picks = choices::any(options, beside, &EQUIPMENT)?;
    let tokens: Vec<u32> = picks.keys.iter().filter_map(|key| key.parse().ok()).collect();
    let unit = match (counting_units, picks.rows.as_slice()) {
        (false, _) => Arc::from(IC),
        (true, [row]) => label_text(&choices::Picked { key: String::new(), state: picks.state, row: *row, followed: false }.label(&TYPE_CHOICES)).unwrap_or_else(|| Arc::from(UNITS)),
        (true, _) => Arc::from(UNITS),
    };
    Ok(Drawn { tokens, unit, followed: false })
}

fn look(options: &Options) -> Look {
    match units(options) {
        true => Look { measure: "Units", format: Format::Integer, decimals: AMOUNT.decimals, step: true, absent: ABSENT },
        false => Look { measure: "Factory IC", format: Format::Decimal1, decimals: AMOUNT.decimals, step: true, absent: ABSENT },
    }
}

fn lines_of(options: &Options, beside: &Beside<'_>) -> Result<(Lines, Drawn), String> {
    let drawn = drawn(options, beside)?;
    let [token] = drawn.tokens.as_slice() else { return Err(ONE_TYPE.to_owned()) };
    Ok((Lines::part(options, beside, *token), drawn))
}

fn with_unit(model: Valid<TimeChartModel>, unit: &Arc<str>) -> Result<Valid<TimeChartModel>, String> {
    let mut model = model.into_model();
    model.spec.0.unit = Some(Arc::clone(unit));
    Valid::new(model).map_err(|why| why.to_string())
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (lines, drawn) = lines_of(options, beside)?;
    with_unit(series::chart(&look(options), &lines, slice, hour)?, &drawn.unit)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (lines, drawn) = lines_of(options, beside)?;
    if model.spec.0.unit.as_ref() != Some(&drawn.unit) {
        return Err(REDEFAULTED.to_owned());
    }
    series::step(&look(options), &lines, slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "equipment-produced",
    view: "lines",
    title: "Equipment Produced",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &PRODUCED, params: PARAMS }, HOLDERS, TYPES_READ],
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

fn country_of(key: &RowKey) -> &str {
    key.as_str().rsplit_once(':').map_or(key.as_str(), |(country, _)| country)
}

pub fn race_table(state: &State, tokens: &[u32]) -> Table {
    let t = &state.table;
    let mut table = Table::new(t.columns().to_vec());
    let (Some(part), Some(value)) = (t.column(series::PART), t.column(AMOUNT.key)) else { return table };
    let mut countries: BTreeMap<&str, (&Row, Vec<Value>)> = BTreeMap::new();
    for row in t.rows() {
        let Some(token) = row.cells[part].int().and_then(|p| u32::try_from(p).ok()) else { continue };
        if !tokens.contains(&token) {
            continue;
        }
        let Some(amount) = row.cells[value].value() else { continue };
        countries.entry(country_of(&row.key)).or_insert_with(|| (row, Vec::new())).1.push(amount.clone());
    }
    for (country, (first, amounts)) in countries {
        let mut cells = first.cells.clone();
        cells[value] = Cell::Value(Value::sum(amounts.iter()).unwrap_or_else(|_| Value::NotRecorded(dataset::rows::reason(ABSENT))));
        cells[part] = Cell::Empty;
        let _ = table.push(RowKey::new(country), cells);
    }
    table
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let drawn = drawn(options, beside)?;
    let table = race_table(state, &drawn.tokens);
    let format = if units(options) { Format::Integer } else { Format::Decimal1 };
    let bind = Bind { ranks: true, unit: Some(Arc::clone(&drawn.unit)), format: Some(format), detail: Some(Arc::from(DETAIL)), ..views::common::countries(Bind::race(AMOUNT.key), options) };
    let Population { refused, unplaced, breakdown } = population.clone();
    widget_bars::project_population(&views::common::followed(bind, options, beside), &table, &widget_bars::Population { refused, unplaced, breakdown }, hour).map_err(|e| e.to_string())
}

pub static RACE: View = View {
    kind: "equipment-produced",
    view: "race",
    title: "Equipment Produced",
    group: "Economy",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &PRODUCED, params: PARAMS }, LABELS, TYPES_READ],
    options: OPTIONS,
    choose: None,
    program: Program::BarsAt(race),
};
