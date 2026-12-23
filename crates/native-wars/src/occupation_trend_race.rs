use std::collections::HashMap;
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{LABELS, PART};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{Bind, BarsModel};
use widget_data::model::{Cell, Column, RowKey, Table, Valid};
use widget_data::{Format, Value};

use crate::occupation_trend::MEASURE;
use crate::occupiers::{ABSENT, COMPLIED, HELD, OCCUPIERS, RESISTANCE, RESISTED, STATES};

const READS: &[Read] = &[Read { dataset: &OCCUPIERS, params: &[] }, LABELS];

pub const RANK: OptionSpec = OptionSpec { name: "rank", label: "Rank Both Measures By", kind: OptionKind::Choice { choices: &[("resistance", "Resistance"), ("compliance", "Compliance")], default: "resistance" } };
pub(crate) const DIGITS: OptionSpec = OptionSpec { name: "digits", label: "Decimals In Chart Labels", kind: OptionKind::decimals(1) };
const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MEASURE, RANK, DIGITS, views::chart::legend_when(views::When::equal(MEASURE.name, "both")), views::chart::HIDDEN];
const OTHER: &str = "other";
const HELD_STATES: &str = "held";

pub fn format(options: &Options) -> Format {
    Format::RecordedPercent(options.count(DIGITS.name).and_then(|digits| u8::try_from(digits).ok()).unwrap_or(widget_data::format::DEFAULT_PERCENT_DECIMALS))
}

pub fn measures(options: &Options) -> (u32, Option<u32>) {
    let ranked = if options.choice(RANK.name) == "compliance" { (COMPLIED, RESISTED) } else { (RESISTED, COMPLIED) };
    match options.choice(MEASURE.name) {
        "compliance" => (COMPLIED, None),
        "both" => (ranked.0, Some(ranked.1)),
        _ => (RESISTED, None),
    }
}

fn label(part: u32) -> &'static str {
    if part == COMPLIED { crate::occupation_trend::AVERAGE_COMPLIANCE } else { crate::occupation_trend::AVERAGE_RESISTANCE }
}

fn measure_id(part: u32) -> &'static str {
    if part == COMPLIED { "compliance" } else { "resistance" }
}

fn base(key: &RowKey) -> &str {
    key.as_str().split_once(':').map_or(key.as_str(), |(base, _)| base)
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    views::recorded(state)?;
    let (first, second) = measures(options);
    let legend = second.map(|other| [first, other].map(|part| (measure_id(part), label(part))));
    let hidden = options.rows(views::chart::HIDDEN.name);
    let visible = |part| legend.is_none() || !widget_data::legend_toggle::is_hidden(hidden, measure_id(part));
    let mut parts = std::iter::once(first).chain(second).filter(|&part| visible(part));
    let first = parts.next().unwrap_or(first);
    let second = parts.next();
    let table = &state.table;
    let value = table.column(RESISTANCE.key).ok_or_else(|| format!("the dataset holds no column {:?}", RESISTANCE.key)).map_err(views::not_recorded)?;
    let part_of = |at: usize| table.column(PART).map_or(Some(i64::from(RESISTED)), |col| table.rows()[at].cells[col].int());
    let mut columns = table.columns().to_vec();
    columns[value].label = Arc::from(label(first));
    columns.extend(second.map(|part| Column::new(OTHER, label(part))));
    columns.push(Column::new(HELD_STATES, STATES.label).format(Format::Integer));
    let of_part = |part: u32| -> HashMap<&str, &Cell> { (0..table.len()).filter(|&at| part_of(at) == Some(i64::from(part))).map(|at| (base(&table.rows()[at].key), &table.rows()[at].cells[value])).collect() };
    let others: HashMap<&str, &Cell> = second.map_or_else(HashMap::new, of_part);
    let held = of_part(HELD);
    let mut filtered = Table::new(columns);
    for (at, row) in table.rows().iter().enumerate() {
        if !visible(first) || part_of(at) != Some(i64::from(first)) {
            continue;
        }
        let mut cells = row.cells.to_vec();
        if second.is_some() {
            cells.push(others.get(base(&row.key)).map_or_else(|| Cell::Value(Value::NotRecorded(reason(ABSENT))), |&cell| cell.clone()));
        }
        cells.push(held.get(base(&row.key)).map_or(Cell::Empty, |&cell| cell.clone()));
        let _ = filtered.push(RowKey::from(base(&row.key)), cells);
    }
    let measure = if second.is_some() { Bind::stacked_pair(RESISTANCE.key, OTHER) } else { Bind::race(RESISTANCE.key) };
    let mut bind = Bind {
        ranks: true,
        format: Some(format(options)),
        label: Some(Arc::from(label(first))),
        facts: vec![Arc::from(HELD_STATES)],
        sample: Some(&crate::occupation_trend::STATE_COUNT),
        ..views::common::countries(measure, options)
    };
    if !visible(first) {
        bind.only = None;
        bind.followed = None;
    }
    let mut model = widget_models::bars::project_population(&views::common::followed(bind, options, beside), &filtered, population, hour).map_err(views::not_built)?.into_model();
    model.spec.0.pair_legend = legend;
    Valid::new(model).map_err(views::not_built)
}

pub static RACE: View = View {
    kind: "occupation-trend",
    view: "race",
    title: "Occupation Trend",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race)),
};
