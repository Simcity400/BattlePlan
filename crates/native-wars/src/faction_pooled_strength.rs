use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, Side, View};
use widget_bars::{BarsBuilder, BarsModel, Who};
use widget_core::model::{Cell, Paint, Valid};
use widget_core::{Direction, Format, NumberFormat, Reason, TextValue, Value};

use crate::faction_pools::{AMOUNT, FACTION_POOLS, MANPOWER, MANPOWER_POOL, POOL, RESOURCE_POOL, total_key};
use crate::factions::{FACTION, FACTIONS, Membership, of_country};

pub const NO_COUNTRY: &str = "Choose a country to see its faction's pools";
const NO_MEMBERS: &str = "This view reads who is in which faction (wars.factions), and it was not read";
const NO_NAME: &str = "The recording holds no name for this entry.";
pub const NO_MANPOWER: &str = "No member contributes manpower yet";
pub const NO_RESOURCES: &str = "This faction pools no resources yet";
pub const NO_POOL: &str = "The recording holds no manpower pool for this faction at this hour: no contribution, and no record of whether the pool was unlocked";
const READS: &[Read] = &[Read { dataset: &FACTION_POOLS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }];

pub fn membership<'s>(options: &Options, beside: &Beside<'s>) -> Result<Membership<'s>, String> {
    let tag = options.country(COUNTRY.name).ok_or(NO_COUNTRY)?;
    let members = match beside.of(&FACTIONS) {
        Some(Side::Read(state)) => state.as_ref(),
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err(NO_MEMBERS.to_owned()),
    };
    of_country(members, tag)?.ok_or_else(|| format!("{tag} is in no faction at this hour"))
}

fn known(state: &State, row: usize, column: Option<usize>) -> Option<&str> {
    match column.map(|c| state.table.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(text))) => Some(text.as_str()),
        _ => None,
    }
}

fn who(state: &State, row: usize) -> Who {
    let t = &state.table;
    let cell = |key: &str| t.column(key).map(|c| t.cell(row, c));
    let name = match cell(dataset::NAME.key) {
        Some(Cell::Text(name)) => name.clone(),
        _ => TextValue::NotRecorded(Reason::new(NO_NAME).expect("fixed reason")),
    };
    let who = match cell(dataset::PAINT.key) {
        Some(Cell::Paint(paint)) => Who::new(name, *paint),
        _ => Who::new(name, Paint::Series(0)),
    };
    match cell(dataset::ART.key) {
        Some(Cell::Art(art)) => who.art(art.clone()),
        _ => who,
    }
}

fn value(state: &State, row: usize, column: Option<usize>) -> Value {
    match column.map(|c| state.table.cell(row, c)) {
        Some(Cell::Value(value)) => value.clone(),
        _ => Value::NotRecorded(Reason::new(NO_NAME).expect("fixed reason")),
    }
}

fn pool(state: &State, faction: &Membership<'_>, wanted: &str, figure: &str, label: &str, format: Format, empty: &str, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let (owner, kind, at) = (t.column(FACTION.key), t.column(POOL.key), t.column(figure));
    let total = total_key(&faction.faction);
    let mut b = BarsBuilder::race(hour, label, format);
    let mut entries = 0usize;
    let mut header = None;
    for row in 0..t.len() {
        if known(state, row, owner) != Some(faction.faction.as_str()) || known(state, row, kind) != Some(wanted) {
            continue;
        }
        let key = t.rows()[row].key.as_str();
        if key == total {
            header = Some(value(state, row, at));
            continue;
        }
        b.row(key, who(state, row), value(state, row, at));
        entries += 1;
    }
    match (wanted, header) {
        (MANPOWER_POOL, Some(Value::NotApplicable(why) | Value::NotRecorded(why))) => return Err(why.as_str().to_owned()),
        (MANPOWER_POOL, None) => return Err(NO_POOL.to_owned()),
        _ => {}
    }
    if entries == 0 {
        return Err(empty.to_owned());
    }
    b.caption(faction.name.clone(), None);
    b.sorted(Direction::Descending);
    b.build().map_err(|e| e.to_string())
}

fn manpower(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let faction = membership(options, beside)?;
    pool(state, &faction, MANPOWER_POOL, MANPOWER.key, MANPOWER.label, Format::Integer, NO_MANPOWER, hour)
}

fn resources(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let faction = membership(options, beside)?;
    pool(state, &faction, RESOURCE_POOL, AMOUNT.key, AMOUNT.label, Format::Number(NumberFormat::new(2)), NO_RESOURCES, hour)
}

pub static MANPOWER_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "manpower",
    title: "Faction pooled strength",
    group: "Diplomacy",
    label: "Manpower",
    family: Family::Bars,
    reads: READS,
    options: &[COUNTRY],
    program: Program::Stamped(views::Stamped::Bars(manpower)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};

pub static RESOURCES_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "resources",
    title: "Faction pooled strength",
    group: "Diplomacy",
    label: "Resources",
    family: Family::Bars,
    reads: READS,
    options: &[COUNTRY],
    program: Program::Stamped(views::Stamped::Bars(resources)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};
