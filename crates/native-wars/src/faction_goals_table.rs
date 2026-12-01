use dataset::State;
use views::common::COUNTRY;
use views::table::{Shown, TableLook, table};
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_core::Direction;
use widget_core::model::{Table, Valid};
use widget_table::TableModel;

use crate::faction_goals::{FACTION_GOALS, PROGRESS, STATE};
use crate::faction_pooled_strength::membership;
use crate::factions::FACTIONS;

pub const NO_COUNTRY: &str = "Choose a country to see its faction's goals";

const LOOK: TableLook = TableLook {
    who: "Goal",
    countries: false,
    shown: &[Shown::Figure(PROGRESS.key), Shown::Text(STATE.key)],
    sort: Some((PROGRESS.key, Direction::Descending)),
    ranked: false,
    absent: "The recording holds no figure for this goal at this hour.",
    missing: "The dataset holds no faction goals",
};

fn goals(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let faction = membership(options, beside).map_err(|why| if why == crate::faction_pooled_strength::NO_COUNTRY { NO_COUNTRY.to_owned() } else { why })?;
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let owner = t.column(crate::factions::FACTION.key).ok_or(LOOK.missing)?;
    let mut held = Table::new(t.columns().to_vec());
    for (at, row) in t.rows().iter().enumerate() {
        if matches!(t.cell(at, owner), widget_core::model::Cell::Text(widget_core::TextValue::Known(k)) if k.as_str() == faction.faction) {
            held.push(row.key.clone(), row.cells.clone()).map_err(|e| format!("{e:?}"))?;
        }
    }
    if held.is_empty() {
        return Err("This faction holds no goals at this hour".to_owned());
    }
    table(&LOOK, options, &State::new(held), population, hour)
}

pub static TABLE: View = View {
    kind: "faction-goals",
    view: "default",
    title: "Faction goals",
    group: "Diplomacy",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &FACTION_GOALS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }],
    options: &[COUNTRY],
    program: Program::Table(goals),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};
