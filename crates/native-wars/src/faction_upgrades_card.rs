use dataset::rows::reason;
use dataset::{NAME, State};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::card::{CardBuilder, CardModel, ItemLook};
use widget_data::date::format_day;
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::{Bound, Format, Text, TextValue, Value};

use crate::faction_goals_table::FACTION_OPTION;
use crate::faction_pooled_strength::pick_faction;
use crate::faction_rules::{FACTION_RULES, HELD_BEFORE, RULE_SECTION, RULES_STATUS_KEY, SECTION, SINCE, SUBTITLE, UPGRADE_SECTION, UPGRADES_STATUS_KEY};
use crate::factions::{FACTION, FACTIONS};

pub const CHOOSE: &str = "Choose a country to see its faction's rules";
const NO_NAME: &str = "The recording holds no name for this entry";
const NO_SINCE: &str = "When this rule or upgrade began was not recorded";
pub const LEAD: &str = "__faction";
const UNNAMED_RULE: &str = "Unnamed Rule";
const UNNAMED_UPGRADE: &str = "Unnamed Upgrade";
const UNNAMED_PROJECT: &str = "Unnamed Project";
const BETWEEN: &str = " \u{00b7} ";
const READS: &[Read] = &[Read { dataset: &FACTION_RULES, params: &[] }, Read { dataset: &FACTIONS, params: &[] }, views::series::HOLDERS];
const OPTIONS: &[OptionSpec] = &[COUNTRY, FACTION_OPTION];

fn text_cell(cell: &Cell, fallback: &str) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(fallback)),
    }
}

fn named_or(cell: &Cell, unnamed: &str) -> TextValue {
    match text_cell(cell, NO_NAME) {
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) => TextValue::Partial { text: Text::new(unnamed).expect("a fixed name"), reason: why, bound: Bound::Partial },
        other => other,
    }
}

fn since_hour(cell: &Cell) -> Option<i32> {
    match cell {
        Cell::Value(value) => value.exact().and_then(|f| i32::try_from(f.trunc()).ok()),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Began {
    since: usize,
    held_before: usize,
}

impl Began {
    fn held_before(self, cells: &[Cell]) -> bool {
        since_hour(&cells[self.held_before]) == Some(1)
    }

    fn said(self, cells: &[Cell]) -> Option<TextValue> {
        (!(self.held_before(cells) && since_hour(&cells[self.since]).is_some())).then(|| since_text(&cells[self.since]))
    }
}

struct Upgrade {
    key: String,
    title: TextValue,
    sub: Option<TextValue>,
    since: Option<TextValue>,
}

fn known_parts(cell: &Cell) -> Option<Vec<&str>> {
    cell.list()?.iter().map(|part| match part {
        TextValue::Known(t) => Some(t.as_str()),
        _ => None,
    }).collect()
}

fn subtitle(cell: &Cell) -> Option<TextValue> {
    let parts = cell.list()?;
    if let Some(why) = parts.iter().find_map(|part| match part {
        TextValue::Pending(why) => Some(why),
        _ => None,
    }) {
        return Some(TextValue::Pending(why.clone()));
    }
    let said: Vec<&str> = parts.iter().filter_map(|part| part.text().map(Text::as_str)).collect();
    let why = parts.iter().find_map(|part| match part {
        TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) => Some(reason.clone()),
        TextValue::Known(_) | TextValue::Pending(_) => None,
    });
    match (Text::new(said.join(BETWEEN)), why) {
        (Ok(text), None) => Some(TextValue::Known(text)),
        (Ok(text), Some(reason)) => Some(TextValue::Partial { text, reason, bound: Bound::Partial }),
        (Err(_), Some(why)) => Some(TextValue::NotRecorded(why)),
        (Err(_), None) => None,
    }
}

fn upgrades_of(rows: &[(&str, &[Cell])], name_col: usize, sub_col: usize, began: Began) -> Vec<Upgrade> {
    let mut entries: Vec<(Option<(String, String)>, Vec<usize>)> = Vec::new();
    for (at, (key, cells)) in rows.iter().enumerate() {
        let group = key.split_once("/member#").and_then(|(_, fields)| fields.rsplit('#').next());
        let same = match (group, known_str(&cells[name_col]), known_parts(&cells[sub_col]).as_deref()) {
            (Some(group), Some(name), Some([_, _])) => Some((name.to_owned(), group.to_owned())),
            _ => None,
        };
        match entries.iter_mut().find(|(seen, _)| same.is_some() && *seen == same) {
            Some((_, members)) => members.push(at),
            None => entries.push((same, vec![at])),
        }
    }
    entries
        .into_iter()
        .map(|(same, members)| {
            let (key, cells) = rows[members[0]];
            let unnamed = if key.contains("/programme#") { UNNAMED_PROJECT } else { UNNAMED_UPGRADE };
            let title = named_or(&cells[name_col], unnamed);
            let Some((name, _)) = same else {
                return Upgrade { key: key.to_owned(), title, sub: subtitle(&cells[sub_col]), since: began.said(cells) };
            };
            let split: Vec<(&str, &str)> = members.iter().filter_map(|&at| match known_parts(&rows[at].1[sub_col])?.as_slice() {
                [member, group] => Some((*member, *group)),
                _ => None,
            }).collect();
            let group = split.first().map(|(_, group)| *group).filter(|group| split.iter().all(|(_, g)| g == group));
            let mut words = split.iter().map(|(member, _)| *member).collect::<Vec<_>>().join(", ");
            if let Some(group) = group.filter(|group| *group != name) {
                words = format!("{words}{BETWEEN}{group}");
            }
            let earliest = members.iter().filter_map(|&at| Some((since_hour(&rows[at].1[began.since])?, rows[at].1))).min_by_key(|(hour, _)| *hour);
            let since = match (members.len(), earliest) {
                (1, _) | (_, None) => began.said(cells),
                (_, Some((_, first))) if began.held_before(first) => None,
                (_, Some((hour, _))) => Some(widget_models::card::named(&format_day(hour))),
            };
            Upgrade { key: key.to_owned(), title, sub: Some(widget_models::card::named(&words)), since }
        })
        .collect()
}

fn since_text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Value(value) => match value {
            Value::Pending(why) => TextValue::Pending(why.clone()),
            Value::NotApplicable(why) => TextValue::NotApplicable(why.clone()),
            Value::NotRecorded(why) => TextValue::NotRecorded(why.clone()),
            Value::Known(_) | Value::Zero | Value::Partial { .. } => match value.exact().and_then(|f| i32::try_from(f.trunc()).ok()) {
                Some(hour) => widget_models::card::named(&format_day(hour)),
                None => TextValue::NotRecorded(value.reason().cloned().unwrap_or_else(|| reason(NO_SINCE))),
            },
        },
        _ => TextValue::NotRecorded(reason(NO_SINCE)),
    }
}

fn known_str(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(t)) => Some(t.as_str()),
        _ => None,
    }
}

fn status_reason(state: &State, key: &str, name_col: usize) -> Option<TextValue> {
    let pos = state.table.position(&RowKey::from(key))?;
    match state.table.cell(pos, name_col) {
        Cell::Text(tv) => Some(tv.clone()),
        _ => None,
    }
}

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        views::Followed::Row(faction) => faction,
        views::Followed::Absent(_) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION)),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let at = |k: &str| t.column(k).ok_or_else(|| format!("wars.faction-rules holds no {k} column"));
    let (fac_col, sec_col, name_col, sub_col) = (at(FACTION.key).map_err(views::not_recorded)?, at(SECTION.key).map_err(views::not_recorded)?, at(NAME.key).map_err(views::not_recorded)?, at(SUBTITLE.key).map_err(views::not_recorded)?);
    let began = Began { since: at(SINCE.key).map_err(views::not_recorded)?, held_before: at(HELD_BEFORE.key).map_err(views::not_recorded)? };

    let rules_unread = status_reason(state, RULES_STATUS_KEY, name_col);
    let upgrades_unread = status_reason(state, UPGRADES_STATUS_KEY, name_col);

    let mut rules: Vec<(&str, &[Cell])> = Vec::new();
    let mut upgrades: Vec<(&str, &[Cell])> = Vec::new();
    for row in t.rows() {
        if known_str(&row.cells[fac_col]) != Some(faction.key.as_str()) {
            continue;
        }
        match known_str(&row.cells[sec_col]) {
            Some(RULE_SECTION) => rules.push((row.key.as_str(), &row.cells)),
            Some(UPGRADE_SECTION) => upgrades.push((row.key.as_str(), &row.cells)),
            _ => {}
        }
    }

    let mut b = CardBuilder::new(hour, "Since", Format::Integer);
    let members: Vec<(String, TextValue, Option<widget_data::Art>)> = match beside.of(&FACTIONS) {
        Some(Side::Read(m)) if m.missing.is_none() => {
            let t = &m.table;
            let (fc, nc, ac) = (t.column(FACTION.key), t.column(NAME.key), t.column(dataset::ART.key));
            (0..t.len())
                .filter(|&r| fc.and_then(|c| known_str(t.cell(r, c))) == Some(faction.key.as_str()))
                .map(|r| (t.rows()[r].key.as_str().to_owned(), nc.map_or_else(|| TextValue::NotRecorded(reason(NO_NAME)), |c| text_cell(t.cell(r, c), NO_NAME)), ac.and_then(|c| t.cell(r, c).art().cloned())))
                .collect()
        }
        _ => Vec::new(),
    };
    let count = widget_data::format::counted(members.len(), "Member", "Members");
    let _ = b.item(LEAD, faction.name).look(ItemLook::Lead).sub(widget_models::card::named(&count));
    for (tag, name, art) in members {
        let mut item = b.item(&format!("member:{tag}"), name).look(ItemLook::Mark);
        if let Some(art) = art {
            item = item.flag(art);
        }
        let _ = item;
    }

    if let Some(why) = rules_unread {
        b.section("__rules", widget_models::card::named("Rules"));
        b.list("__rules-unread", None, Vec::new(), why);
    } else {
        b.section("__rules", widget_models::card::named("Rules")).tally(widget_models::card::named(&rules.len().to_string()));
        for (key, cells) in rules {
            let item = b.item(key, named_or(&cells[name_col], UNNAMED_RULE));
            if let Some(since) = began.said(cells) {
                item.figure_led("Since", since);
            }
        }
    }

    let upgrades = upgrades_of(&upgrades, name_col, sub_col, began);
    if upgrades_unread.is_some() {
        b.section("__upgrades", widget_models::card::named("Upgrades"));
    } else {
        b.section("__upgrades", widget_models::card::named("Upgrades")).tally(widget_models::card::named(&upgrades.len().to_string()));
    }
    for upgrade in upgrades {
        let mut item = b.item(&upgrade.key, upgrade.title);
        if let Some(since) = upgrade.since {
            item = item.figure_led("Since", since);
        }
        if let Some(sub) = upgrade.sub {
            item = item.sub(sub);
        }
        let _ = item;
    }
    if let Some(why) = upgrades_unread {
        b.list("__upgrades-unread", None, Vec::new(), why);
    }

    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "faction-upgrades",
    view: "default",
    title: "Faction Upgrades & Rules",
    group: "Diplomacy",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Card(card)),
};
