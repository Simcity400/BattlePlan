use std::collections::HashMap;
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{LABELS, PART};
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{BarsModel, Bind, Parts};
use widget_data::model::{Cell, Column, RowKey, Table, Valid};
use widget_data::fact::printed;
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

use crate::raid_tally::COUNT;
use crate::raids::{LAUNCHED, RAIDS, SUCCEEDED};

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, COUNT, views::chart::legend_when(views::When::equal(COUNT.name, "both")), views::chart::HIDDEN];
const READS: &[Read] = &[Read { dataset: &RAIDS, params: &[] }, LABELS];

pub const SUCCEEDED_PART: &str = "succeeded-part";
pub const OTHER: &str = "other-launched";
pub const READOUT: &str = "readout";
const OTHER_LABEL: &str = "Other Launched";
pub const READOUT_KEY: &str = "Launched \u{b7} Succeeded";
const UNSUBTRACTED: &str = "The launched and succeeded counts cannot be subtracted here";

fn base(key: &RowKey) -> &str {
    key.as_str().split_once(':').map_or(key.as_str(), |(base, _)| base)
}

fn counted(cell: Option<&Cell>) -> Value {
    match cell.and_then(Cell::value) {
        Some(value) => value.clone(),
        None => Value::known(Fixed::ZERO),
    }
}

fn other_launched(launched: &Value, succeeded: &Value) -> Value {
    let (Some(l), Some(s)) = (launched.measured(), succeeded.measured()) else {
        return launched.reason().or(succeeded.reason()).map_or_else(|| Value::NotRecorded(reason(UNSUBTRACTED)), |why| Value::NotRecorded(why.clone()));
    };
    let Ok(rest) = l.checked_sub(s).map(|rest| rest.max(Fixed::ZERO)) else {
        return Value::NotRecorded(reason(UNSUBTRACTED));
    };
    match launched.reason().or(succeeded.reason()) {
        Some(why) => Value::partial(rest, why.clone(), Bound::Partial),
        None => Value::known(rest),
    }
}

fn readout(launched: &Value, succeeded: &Value) -> Cell {
    let said = |v: &Value| v.measured().map(|f| printed(&Value::known(f), &Format::Integer).drawn);
    match (said(launched), said(succeeded)) {
        (Some(l), Some(s)) => Text::new(format!("{l} · {s}")).map_or(Cell::Empty, |text| Cell::Text(TextValue::Known(text))),
        _ => Cell::Empty,
    }
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let table = &state.table;
    let value = table.column(RAIDS.columns[0].key).ok_or_else(|| format!("the dataset holds no column {:?}", RAIDS.columns[0].key)).map_err(views::not_recorded)?;
    let part_of = |at: usize| table.column(PART).and_then(|col| table.rows()[at].cells[col].int());
    let of_part = |part: u32| -> HashMap<&str, usize> { (0..table.len()).filter(|&at| part_of(at) == Some(i64::from(part))).map(|at| (base(&table.rows()[at].key), at)).collect() };
    let (launches, successes) = (of_part(LAUNCHED), of_part(SUCCEEDED));
    let shown = options.choice(COUNT.name);
    let first = if shown == "succeeded" { &successes } else { &launches };
    let mut columns = table.columns().to_vec();
    columns[value].label = Arc::from(RAIDS.columns[if shown == "succeeded" { 1 } else { 0 }].label);
    columns.extend([Column::new(SUCCEEDED_PART, RAIDS.columns[1].label), Column::new(OTHER, OTHER_LABEL), Column::new(READOUT, "Readout")]);
    let mut filtered = Table::new(columns);
    for (at, row) in table.rows().iter().enumerate() {
        let key = base(&row.key);
        if first.get(key) != Some(&at) {
            continue;
        }
        let launched = counted(launches.get(key).map(|&at| &table.rows()[at].cells[value]));
        let succeeded = counted(successes.get(key).map(|&at| &table.rows()[at].cells[value]));
        let mut cells = row.cells.to_vec();
        cells.extend([Cell::Value(succeeded.clone()), Cell::Value(other_launched(&launched, &succeeded)), readout(&launched, &succeeded)]);
        let _ = filtered.push(RowKey::from(key), cells);
    }
    let measure = match shown {
        "launched" | "succeeded" => Bind::race(RAIDS.columns[0].key),
        _ => Bind::race_with_parts(RAIDS.columns[0].key, Parts::Columns(vec![Arc::from(SUCCEEDED_PART), Arc::from(OTHER)])),
    };
    let both = !matches!(shown, "launched" | "succeeded");
    let bind = Bind { ranks: true, readout: both.then(|| Arc::from(READOUT)), readout_header: both.then(|| Arc::from(READOUT_KEY)), ..views::common::countries(measure, options) };
    let pop = widget_models::bars::Population { refused: population.refused.clone(), unplaced: population.unplaced, breakdown: population.breakdown.clone() };
    widget_models::bars::project_population(&views::common::followed(bind, options, beside), &filtered, &pop, hour).map_err(views::not_built)
}

pub static RACE: View = View {
    kind: "raid-tally",
    view: "race",
    title: "Raid Tally",
    group: "Intelligence",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race)),
};
