use dataset::State;
use views::common::COUNTRY;
use views::table::{Shown, TableLook, tipped};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::{Table, Valid};
use widget_models::table::{TableBuilder, TableModel};

use crate::agencies::AGENCIES;
use crate::operatives::OPERATIVES;

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &OPERATIVES, params: &[] }, views::series::HOLDERS, Read { dataset: &AGENCIES, params: &[] }];
const TIPS: &[&str] = &["experience", "target", "days-left", "captor", "captured-on"];

const TABLE_LOOK: TableLook = TableLook {
    who: "Operative",
    countries: false,
    shown: &[
        Shown::Plain("skill"),
        Shown::Text("mission"),
        Shown::Who { name: "target", art: "target-art" },
        Shown::Track("progress"),
        Shown::Text("state"),
        Shown::Text("traits"),
    ],
    sort: Some(("skill", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no reading for this operative at this hour.",
    missing: "The dataset holds no operative readings",
    empty: "No Operatives",
    hints: &[],
    noun: Some(("Operative", "Operatives")),
    words: &[("progress", "Max")],
    why: None,
};

const NO_AGENCY: &str = "No Agency";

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
    let roster = roster_of(state, tag).map_err(views::not_recorded)?;
    if roster.table.len() == 0 && roster.missing.is_none() {
        return empty(tag, beside, hour);
    }
    tipped(&TABLE_LOOK, TIPS, options, &roster, &Population::default(), beside, hour)
}

fn empty(tag: &str, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let name = views::series::Labels::of(beside).tag_name(tag).unwrap_or_else(|| tag.to_owned());
    let scope = if agency_created(tag, beside) == Some(false) { NO_AGENCY.to_owned() } else { widget_data::date::format_day(hour) };
    let mut b = TableBuilder::new(hour);
    b.who("item", TABLE_LOOK.who).pinned();
    b.noun("Operative", "Operatives").empty(TABLE_LOOK.empty, Some(&format!("{name} \u{b7} {scope}")));
    b.build().map_err(views::not_built)
}

fn agency_created(tag: &str, beside: &Beside<'_>) -> Option<bool> {
    let Some(views::Side::Read(state)) = beside.of(&AGENCIES) else { return None };
    let t = &state.table;
    let status = t.column("status")?;
    let row = dataset::rows::holders(t, tag).next().and_then(|key| t.position(key))?;
    Some(matches!(t.cell(row, status), widget_data::model::Cell::Empty))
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
