use dataset::State;
use views::common::{COUNTRIES, COUNTRY, MULTIPLE, ONE_COUNTRY, SINGLE};
use views::table::{Shown, TableLook, tipped};
use views::{Beside, CountryScope, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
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

const OPTIONS: &[OptionSpec] = &[ONE_COUNTRY, SINGLE, MULTIPLE, ROLE];

fn chosen(options: &Options, state: &State) -> Result<State, views::Blocked> {
    let scope = if options.toggle(ONE_COUNTRY.name) {
        CountryScope::One(options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?)
    } else {
        let only = options.countries(COUNTRIES.name);
        if only.is_empty() {
            return Ok(state.clone());
        }
        CountryScope::Among(only)
    };
    let t = &state.table;
    let role = if options.choice(ROLE.name) == "occupied" { "occupied-key" } else { "occupier-key" };
    let column = t.column(role).ok_or_else(|| views::not_recorded(LOOK.missing.to_owned()))?;
    let mut kept = Table::new(t.columns().to_vec());
    for (at, row) in t.rows().iter().enumerate() {
        let held = t.cell(at, column).text().and_then(TextValue::text).is_some_and(|key| scope.holds(key.as_str()));
        if held {
            kept.push(row.key.clone(), row.cells.clone()).map_err(|e| views::not_recorded(format!("{e:?}")))?;
        }
    }
    Ok(State { table: kept, missing: state.missing.clone(), population: state.population.clone() })
}

fn states(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    tipped(&LOOK, TIPS, options, &chosen(options, state)?, population, beside, hour)
}

pub static TABLE: View = View {
    kind: "occupied-states",
    view: "default",
    title: "Occupied States",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &OCCUPIED_STATES, params: &[] }],
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(states)),
};
