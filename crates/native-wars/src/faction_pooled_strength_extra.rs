use dataset::rows::reason;
use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Followed, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{AxisChoice, BarsBuilder, BarsModel, Who};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Format, NumberFormat, Text, TextValue, Value};

use crate::faction_goals_table::FACTION_OPTION;
use crate::faction_pooled_strength::{NO_COUNTRY, no_pool, pick_faction, status_refusal};
use crate::faction_pools::{AMOUNT, DOCTRINE_POOL, DOCTRINE_STATUS_KEY, FACTION_POOLS, NO_RESEARCH_ROW, POOL, RESEARCH_POOL, RESEARCH_STATUS_KEY, UNLOCKS_STATUS_KEY, research_key};
use crate::factions::{FACTION, FACTIONS};

pub const NO_RESEARCH_POOL: &str = "The faction's research sharing pool was not recorded at this hour, nor whether it was unlocked";
pub const NO_DOCTRINES: &str = "No Shared Doctrines";
const DOCTRINES_LABEL: &str = "Shared doctrines";
const NO_NAME: &str = "The recording holds no name for this entry.";
const SHARING_NO_VALUE: &str = "Research sharing membership has no numeric bar value";
const DOCTRINE_NO_VALUE: &str = "Shared doctrines have no numeric bar value";
const READS: &[Read] = &[Read { dataset: &FACTION_POOLS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }, views::series::HOLDERS];
const OPTIONS: &[OptionSpec] = &[COUNTRY, FACTION_OPTION];

fn known_str(state: &State, row: usize, col: Option<usize>) -> Option<&str> {
    match col.map(|c| state.table.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(t))) => Some(t.as_str()),
        _ => None,
    }
}

fn known_text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("fixed label"))
}

fn who(state: &State, row: usize) -> Who {
    let t = &state.table;
    let cell = |k: &str| t.column(k).map(|c| t.cell(row, c));
    let name = match cell(dataset::NAME.key) {
        Some(Cell::Text(name)) => name.clone(),
        _ => TextValue::NotRecorded(reason(NO_NAME)),
    };
    let who = match cell(dataset::PAINT.key) {
        Some(Cell::Paint(paint)) if !matches!(paint, Paint::Role(_)) => Who::new(name, *paint),
        _ => Who::unpainted(name),
    };
    match cell(dataset::ART.key) {
        Some(Cell::Art(art)) => who.art(art.clone()),
        _ => who,
    }
}

fn research(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        Followed::Row(faction) => faction,
        Followed::Absent(_) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION)),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let (owner, kind, at) = (t.column(FACTION.key), t.column(POOL.key), t.column(AMOUNT.key));
    if let Some(why) = status_refusal(state, RESEARCH_STATUS_KEY, at) {
        return Err(views::not_recorded(why));
    }
    let header_key = research_key(&faction.key);
    let mut header_val: Option<Value> = None;
    let mut members: Vec<(&str, Who)> = Vec::new();
    for row in 0..t.len() {
        if known_str(state, row, owner) != Some(faction.key.as_str()) || known_str(state, row, kind) != Some(RESEARCH_POOL) {
            continue;
        }
        let key = t.rows()[row].key.as_str();
        if key == header_key {
            header_val = match at.map(|c| t.cell(row, c)) {
                Some(Cell::Value(v)) => Some(v.clone()),
                _ => Some(Value::NotRecorded(reason(NO_RESEARCH_ROW))),
            };
            continue;
        }
        members.push((key, who(state, row)));
    }
    let base_val = match header_val {
        None => {
            if let Some(why) = status_refusal(state, UNLOCKS_STATUS_KEY, at) {
                return Err(views::not_recorded(why));
            }
            return Err(views::not_recorded(NO_RESEARCH_POOL));
        }
        Some(Value::NotApplicable(_)) => return no_pool(hour, "Scientist Base", "Research Pool Locked", None),
        Some(Value::NotRecorded(why)) if members.is_empty() && why.as_str() == NO_RESEARCH_ROW => return Err(views::not_recorded(why.as_str().to_owned())),
        Some(v) => v,
    };
    let mut b = BarsBuilder::race(hour, "Scientist Base", Format::Number(NumberFormat::new(2)));
    b.axis(AxisChoice::Off);
    let summary = format!("{} sharing", members.len());
    b.caption(faction.name, Some(&summary));
    b.section("sec:base", "Research Pool");
    b.row(&header_key, Who::unpainted(known_text("Scientist Base")), base_val);
    if !members.is_empty() {
        b.section("sec:members", "Sharing Members");
        for (key, member_who) in members {
            b.row(key, member_who, Value::NotApplicable(reason(SHARING_NO_VALUE)));
        }
    }
    b.build().map_err(views::not_built)
}

fn doctrine(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        Followed::Row(faction) => faction,
        Followed::Absent(_) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION)),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let (owner, kind, at) = (t.column(FACTION.key), t.column(POOL.key), t.column(AMOUNT.key));
    if let Some(why) = status_refusal(state, DOCTRINE_STATUS_KEY, at) {
        return Err(views::not_recorded(why));
    }
    let mut doctrines: Vec<(&str, Who)> = Vec::new();
    for row in 0..t.len() {
        if known_str(state, row, owner) != Some(faction.key.as_str()) || known_str(state, row, kind) != Some(DOCTRINE_POOL) {
            continue;
        }
        doctrines.push((t.rows()[row].key.as_str(), who(state, row)));
    }
    if doctrines.is_empty() {
        let why = faction.name.text().map(|name| format!("No member shares a doctrine with {}", name.as_str()));
        return no_pool(hour, DOCTRINES_LABEL, NO_DOCTRINES, why.as_deref());
    }
    let mut b = BarsBuilder::race(hour, DOCTRINES_LABEL, Format::Integer);
    b.axis(AxisChoice::Off);
    let summary = widget_data::format::counted(doctrines.len(), "doctrine", "doctrines");
    b.caption(faction.name, Some(&summary));
    for (key, doc_who) in doctrines {
        b.row(key, doc_who, Value::NotApplicable(reason(DOCTRINE_NO_VALUE)));
    }
    b.build().map_err(views::not_built)
}

pub static RESEARCH_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "research",
    title: "Faction Pooled Strength",
    group: "Diplomacy",
    label: "Research",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    program: Program::Stamped(views::Stamped::Bars(research)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};

pub static DOCTRINE_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "doctrine",
    title: "Faction Pooled Strength",
    group: "Diplomacy",
    label: "Doctrine",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    program: Program::Stamped(views::Stamped::Bars(doctrine)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};
