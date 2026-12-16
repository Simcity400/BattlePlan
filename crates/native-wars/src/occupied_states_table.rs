use dataset::State;
use views::common::COUNTRIES;
use views::table::{Shown, TableLook, tipped};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Table, Valid};
use widget_data::{Direction, TextValue};
use widget_models::table::{TableModel, Tone};

use crate::occupied_states::OCCUPIED_STATES;

const RESISTANCE_GAME_DECIMALS: u8 = 0;
const COMPLIANCE_GAME_DECIMALS: u8 = 2;

const LOOK: TableLook = TableLook {
    who: "State",
    countries: false,
    shown: &[
        Shown::Who { name: "owner", art: "owner-art" },
        Shown::Identity(&Shown::Who { name: "occupier", art: "occupier-art" }),
        Shown::Percent { key: "resistance", decimals: RESISTANCE_GAME_DECIMALS },
        Shown::Percent { key: "compliance", decimals: COMPLIANCE_GAME_DECIMALS },
        Shown::Text("law"),
        Shown::Plain("garrison"),
    ],
    sort: Some(("resistance", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no figure for this state at this hour.",
    missing: "The dataset holds no occupied states",
    empty: "No Occupied States",
    noun: Some(("State", "States")),
    words: &[],
    tones: &[("resistance", Tone::Warning), ("compliance", Tone::Accent)],
    every_bar: true,
};

const TIPS: &[&str] = &["resistance-speed", "compliance-speed", "required-manpower", "assigned-manpower", "garrison-strength", "occupied"];

pub const ROLE: OptionSpec = OptionSpec {
    name: "role",
    label: "Filter By",
    kind: OptionKind::Choice { choices: &[("occupier", "Occupier"), ("occupied", "Occupied Country")], default: "occupier" },
};

const OPTIONS: &[OptionSpec] = &[COUNTRIES, ROLE];

fn matches(key: &TextValue, chosen: &str) -> bool {
    key.text().is_some_and(|key| {
        let key = key.as_str();
        key == chosen || key.strip_prefix(chosen).is_some_and(|rest| rest.starts_with('#'))
    })
}

pub fn chosen(options: &Options, state: &State) -> Result<State, String> {
    let only = options.countries(COUNTRIES.name);
    if only.is_empty() {
        return Ok(state.clone());
    }
    let t = &state.table;
    let role = if options.choice(ROLE.name) == "occupied" { "occupied-key" } else { "occupier-key" };
    let column = t.column(role).ok_or_else(|| LOOK.missing.to_owned())?;
    let mut kept = Table::new(t.columns().to_vec());
    for (at, row) in t.rows().iter().enumerate() {
        let held = t.cell(at, column).text().is_some_and(|key| only.iter().any(|tag| matches(key, tag)));
        if held {
            kept.push(row.key.clone(), row.cells.clone()).map_err(|e| format!("{e:?}"))?;
        }
    }
    Ok(State { table: kept, missing: state.missing.clone(), population: state.population.clone() })
}

fn states(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    tipped(&LOOK, TIPS, options, &chosen(options, state).map_err(views::not_recorded)?, population, beside, hour)
}

pub static TABLE: View = View {
    kind: "occupied-states",
    view: "default",
    title: "Occupied States",
    group: "Occupation",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &OCCUPIED_STATES, params: &[] }],
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(states)),
};
