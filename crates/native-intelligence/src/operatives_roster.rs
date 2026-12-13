use dataset::State;
use views::common::COUNTRY;
use views::table::{Shown, TableLook, tipped};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::{Table, Valid};
use widget_models::table::TableModel;

use crate::operatives::OPERATIVES;

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &OPERATIVES, params: &[] }, views::series::HOLDERS];
const TIPS: &[&str] = &["experience", "target", "days-left", "captor", "captured-on"];

const TABLE_LOOK: TableLook = TableLook {
    who: "Operative",
    countries: false,
    shown: &[
        Shown::Figure("skill"),
        Shown::Track("progress"),
        Shown::Text("traits"),
        Shown::Text("mission"),
        Shown::Who { name: "target", art: "target-art" },
        Shown::Text("state"),
    ],
    sort: Some(("skill", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no reading for this operative at this hour.",
    missing: "The dataset holds no operative readings",
    empty: "No Operatives",
    hints: &[],
    noun: Some(("Operative", "Operatives")),
    words: &[("progress", "Max")],
    why: Some("{country} has no operatives at this hour"),
};

pub fn roster_of(state: &State, tag: &str) -> Result<State, String> {
    let t = &state.table;
    let mut kept = Table::new(t.columns().to_vec());
    for key in dataset::rows::holders(t, tag) {
        let Some(at) = t.position(key) else { continue };
        kept.push(key.clone(), t.rows()[at].cells.clone()).map_err(|e| format!("{e:?}"))?;
    }
    Ok(State { table: kept, missing: state.missing.clone(), population: state.population.clone() })
}

fn roster(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    tipped(&TABLE_LOOK, TIPS, options, &roster_of(state, tag).map_err(views::not_recorded)?, &Population::default(), beside, hour)
}

pub static DEFAULT: View = View {
    kind: "operatives-roster",
    view: "default",
    title: "Operatives Roster",
    group: "Intelligence",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: "country", prompt: "Choose a country to see its operatives." }),
    program: Program::Stamped(views::Stamped::Table(roster)),
};
