use std::collections::{BTreeMap, HashMap};

use dataset::State;
use dataset::rows::reason;
use game_model::war_overview::{self, Candidate};
use views::common::COUNTRY;
use views::{Beside, Choices, OptionKind, OptionSpec, Options, Read, Side, Unset};
use widget_data::body::{Ask, Pick, PickRow};
use widget_data::date::format_day;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Art, Bound, Fixed, TextValue, Value};

use crate::contributions::{ACTIVE, AS_OF, ATTACKS, CONTRIBUTIONS, MEASURE_COLUMNS, OUTSIDE, PARTICIPANTS, SIDE, SLOT, WAR};
use crate::war_history::{DEFENDER, INSTIGATOR, KIND, LABEL, VIEWPOINT, WAR_LABELS, WAR_ROW};
pub use views::history::data_paint;

pub static WAR_CHOICES: Choices = Choices {
    dataset: &WAR_LABELS,
    key: WAR.key,
    label: LABEL.key,
    art: None,
    group: None,
    choose: "Wars",
    find: "Find A War",
    every: None,
    unset: Unset::Choose,
};

pub const WAR_OPTION: OptionSpec = OptionSpec { name: "war", label: "War", kind: OptionKind::Row(&WAR_CHOICES) };

pub const READS: &[Read] = &[Read { dataset: &CONTRIBUTIONS, params: &[] }, Read { dataset: &WAR_LABELS, params: &[] }, views::series::HOLDERS];

pub const NO_WAR: &str = "The player's country has fought in no war up to this hour, and only its wars are recorded";

pub fn player_name(slot: Option<u32>, labels: &views::series::Labels) -> Option<String> {
    labels.who(u64::from(slot?)).0.text().map(|name| name.as_str().to_owned())
}

pub const NO_SHARE: &str = "No part of this measure was recorded for either side";
pub const UNATTRIBUTED: &str = "Part of these casualties the game attributes to no single enemy";
pub const UNREAD: &str = "This war's contributions were not read at this hour";

pub struct MemberRow {
    pub key: RowKey,
    pub slot: u32,
    pub tag: Option<String>,
    pub name: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
    pub values: [Result<i64, String>; 12],
}

#[derive(Default)]
pub struct SideData {
    pub attacks: Option<bool>,
    pub members: Vec<MemberRow>,
}

pub struct SelectedWar {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub as_of: i32,
    pub sides: [SideData; 2],
    pub leads: [Option<usize>; 2],
    pub side_titles: [&'static str; 2],
    pub partial_group: Option<String>,
}

struct WarMeta {
    label: TextValue,
    viewpoint: Option<u32>,
    representative: Vec<u32>,
}

#[derive(Default)]
struct GroupedWar {
    active: bool,
    as_of: i32,
    participants: usize,
    outside: usize,
    sides: [SideData; 2],
}

pub fn as_of_text(as_of: i32, hour: i32) -> Option<String> {
    (as_of != hour).then(|| format!("As of {}", format_day(as_of)))
}

pub fn partial_reason(group: Option<&str>, unattributed: bool) -> Option<String> {
    match (group, unattributed) {
        (Some(group), true) => Some(format!("{group} {UNATTRIBUTED}")),
        (Some(group), false) => Some(group.to_owned()),
        (None, true) => Some(UNATTRIBUTED.to_owned()),
        (None, false) => None,
    }
}

pub fn share_value(permyriad: Option<u32>, raw: i64, partial: Option<&str>, missing: &str) -> Value {
    let Some(permyriad) = permyriad else { return Value::NotRecorded(reason(missing)) };
    let Ok(fixed) = Fixed::new(i128::from(permyriad), 4) else { return Value::NotRecorded(reason(missing)) };
    if let Some(why) = partial {
        Value::partial(fixed, reason(why), Bound::Partial)
    } else if raw == 0 {
        Value::known(Fixed::integer(0))
    } else {
        Value::known(fixed)
    }
}

fn whole(value: &Value) -> Option<i128> {
    value.measured().map(Fixed::trunc)
}

fn raw5(value: &Value) -> Result<i64, String> {
    if let Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) = value {
        return Err(why.as_str().to_owned());
    }
    let fixed = value.measured().ok_or(UNREAD)?;
    let scale = u32::from(fixed.scale());
    let units = if scale <= 5 { fixed.units().checked_mul(10_i128.pow(5 - scale)) } else { None };
    units.and_then(|units| i64::try_from(units).ok()).ok_or_else(|| UNREAD.to_owned())
}

pub(crate) fn rank(war: &str) -> u64 {
    let (hour, number) = war.split_once('.').unwrap_or((war, "0"));
    let hour: i32 = hour.parse().unwrap_or(i32::MAX);
    let number: u32 = number.parse().unwrap_or(u32::MAX);
    (u64::from(hour.cast_unsigned() ^ 0x8000_0000) << 32) | u64::from(number)
}

fn matches_country(member: &MemberRow, wanted: &str) -> bool {
    if wanted.contains('#') {
        member.key.as_str().split_once(':').is_some_and(|(_, country)| country == wanted)
    } else {
        member.tag.as_deref().is_some_and(|tag| tag.split_once('#').map_or(tag, |(base, _)| base) == wanted)
    }
}

fn group_coverage_reason(outside: usize) -> Option<String> {
    if outside == 0 {
        return None;
    }
    let counted = widget_data::format::counted(outside, "country on the war roster is", "countries on the war roster are");
    Some(format!("Partial. Figures cover only the countries listed in the recorded group. {counted} outside this group."))
}

fn read_meta(beside: &Beside<'_>) -> HashMap<String, WarMeta> {
    let Some(Side::Read(state)) = beside.of(&WAR_LABELS) else { return HashMap::new() };
    if state.missing.is_some() {
        return HashMap::new();
    }
    let t = &state.table;
    let [kind, war, label, viewpoint, instigator, defender] = [KIND, WAR, LABEL, VIEWPOINT, INSTIGATOR, DEFENDER].map(|spec| t.column(spec.key));
    let text = |row: usize, col: Option<usize>| col.and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).map(|s| s.as_str());
    let slot = |row: usize, col: Option<usize>| col.and_then(|c| t.cell(row, c).value()).and_then(whole).and_then(|v| u32::try_from(v).ok());
    let mut out = HashMap::new();
    for row in 0..t.len() {
        if text(row, kind) != Some(WAR_ROW) {
            continue;
        }
        let Some(id) = text(row, war) else { continue };
        let Some(Cell::Text(war_label)) = label.map(|c| t.cell(row, c)) else { continue };
        let representative = [instigator, defender].into_iter().filter_map(|c| slot(row, c)).collect();
        out.insert(id.to_owned(), WarMeta { label: war_label.clone(), viewpoint: slot(row, viewpoint), representative });
    }
    out
}

pub fn select_war(options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<SelectedWar, views::Blocked> {
    views::recorded(state)?;
    let table = &state.table;
    let column = |key: &str| table.column(key).ok_or_else(|| format!("wars.contributions holds no {key} column"));
    let (war_at, side_at, attacks_at, participants_at, active_at, as_of_at, outside_at, slot_at) =
        (column(WAR.key).map_err(views::not_recorded)?, column(SIDE.key).map_err(views::not_recorded)?, column(ATTACKS.key).map_err(views::not_recorded)?, column(PARTICIPANTS.key).map_err(views::not_recorded)?, column(ACTIVE.key).map_err(views::not_recorded)?, column(AS_OF.key).map_err(views::not_recorded)?, column(OUTSIDE.key).map_err(views::not_recorded)?, column(SLOT.key).map_err(views::not_recorded)?);
    let measure_cols: [usize; 12] = std::array::from_fn(|i| table.column(MEASURE_COLUMNS[i].key).unwrap_or(usize::MAX));
    if let Some((i, _)) = measure_cols.iter().enumerate().find(|&(_, &c)| c == usize::MAX) {
        return Err(views::not_recorded(format!("wars.contributions holds no {} column", MEASURE_COLUMNS[i].key)));
    }
    let name_at = table.column(dataset::NAME.key);
    let paint_at = table.column(dataset::PAINT.key);
    let art_at = table.column(dataset::ART.key);
    let tag_at = table.column(dataset::TAG.key);
    let mut wars: BTreeMap<String, GroupedWar> = BTreeMap::new();
    for row in 0..table.rows().len() {
        let Some(war) = table.cell(row, war_at).text().and_then(TextValue::text) else { continue };
        let grouped = wars.entry(war.as_str().to_owned()).or_default();
        let at = |col: usize| table.cell(row, col).value().and_then(whole);
        grouped.participants = at(participants_at).and_then(|n| usize::try_from(n).ok()).unwrap_or(grouped.participants);
        grouped.active = at(active_at).is_some_and(|v| v != 0);
        grouped.as_of = at(as_of_at).and_then(|n| i32::try_from(n).ok()).unwrap_or(hour);
        grouped.outside = at(outside_at).and_then(|n| usize::try_from(n).ok()).unwrap_or(grouped.outside);
        let side = usize::from(at(side_at) == Some(1));
        grouped.sides[side].attacks = at(attacks_at).map(|attacks| attacks != 0);
        let slot = at(slot_at).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let name = name_at.and_then(|c| table.cell(row, c).text()).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("This country's name was not read")));
        let paint = paint_at.and_then(|c| table.cell(row, c).paint());
        let art = art_at.and_then(|c| table.cell(row, c).art()).cloned();
        let tag = tag_at.and_then(|c| table.cell(row, c).text()).and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let values = measure_cols.map(|c| table.cell(row, c).value().map_or_else(|| Err(UNREAD.to_owned()), raw5));
        grouped.sides[side].members.push(MemberRow { key: table.rows()[row].key.clone(), slot, tag, name, paint, art, values });
    }
    let viewpoint = options.country(COUNTRY.name);
    let meta = read_meta(beside);
    let chosen = match options.row(WAR_OPTION.name) {
        Some(id) => wars.remove_entry(id),
        None => {
            let candidates = wars.iter().filter(|(_, war)| viewpoint.is_none_or(|wanted| war.sides.iter().any(|s| s.members.iter().any(|m| matches_country(m, wanted)))));
            let main = war_overview::main_war(candidates.map(|(id, war)| Candidate {
                active: war.active,
                participants: war.participants,
                last: war.as_of,
                id: rank(id),
            }));
            let id = main.and_then(|main| wars.keys().find(|id| rank(id) == main.id).cloned());
            id.and_then(|id| wars.remove_entry(&id))
        }
    };
    if let Some((id, war)) = chosen {
        return Ok(describe(&id, war, meta.get(&id), viewpoint));
    }
    if wars.is_empty() {
        return Err(views::Blocked::NotHere(Ask::titled("No Wars Recorded Yet")));
    }
    let mut wars: Vec<_> = wars.into_iter().collect();
    wars.sort_by_key(|(id, war)| std::cmp::Reverse((war.active, war.as_of, rank(id))));
    let rows = wars.into_iter().map(|(id, grouped)| {
        let participants = grouped.participants;
        let war = describe(&id, grouped, meta.get(&id), viewpoint);
        let status = if war.active { "Active".to_owned() } else { format!("As of {}", format_day(war.as_of)) };
        let sides = opponents(&war.sides, war.leads)
            .filter(|names| *names != war.label)
            .unwrap_or_else(|| widget_data::format::counted(participants, "country", "countries"));
        let flags = [0, 1].map(|pos| war.sides[pos].members.get(war.leads[pos]?)?.art.clone());
        PickRow {
            pick: Pick::new(WAR_OPTION.name, &id, &war.label),
            flags,
            detail: format!("{status} · {sides}").into(),
            active: war.active,
        }
    }).collect();
    Err(views::Blocked::Choose(Ask { rows, ..Ask::titled("Wars") }))
}

fn opponents(sides: &[SideData; 2], leads: [Option<usize>; 2]) -> Option<String> {
    let names = [0, 1].map(|pos| {
        let member = sides[pos].members.get(leads[pos]?)?;
        member.name.text().map(|name| name.as_str()).or(member.tag.as_deref())
    });
    match names {
        [Some(a), Some(b)] => Some(format!("{a} vs. {b}")),
        [Some(name), None] | [None, Some(name)] => Some(format!("War involving {name}")),
        [None, None] => None,
    }
}

fn describe(id: &str, grouped: GroupedWar, war_meta: Option<&WarMeta>, viewpoint_tag: Option<&str>) -> SelectedWar {
    let (order, side_titles) = match grouped.sides[0].attacks {
        Some(true) => ([0, 1], ["Attackers", "Defenders"]),
        Some(false) => ([1, 0], ["Attackers", "Defenders"]),
        None => {
            let flip = viewpoint_tag.is_some_and(|wanted| {
                grouped.sides[1].members.iter().any(|m| matches_country(m, wanted)) && !grouped.sides[0].members.iter().any(|m| matches_country(m, wanted))
            });
            if flip { ([1, 0], ["The viewpoint's side", "The opposing side"]) } else { ([0, 1], ["The viewpoint's side", "The opposing side"]) }
        }
    };
    let [s0, s1] = grouped.sides;
    let sides = if order == [0, 1] { [s0, s1] } else { [s1, s0] };
    let viewpoint_slot = viewpoint_tag
        .and_then(|wanted| sides.iter().flat_map(|s| &s.members).find(|m| matches_country(m, wanted)).map(|m| m.slot))
        .or_else(|| war_meta.and_then(|m| m.viewpoint));
    let representative = war_meta.map_or(&[][..], |m| m.representative.as_slice());
    let leads = [0, 1].map(|pos| {
        let joined: Vec<(u32, i32)> = sides[pos].members.iter().map(|m| (m.slot, 0)).collect();
        let lead = war_overview::side_lead(&joined, viewpoint_slot, representative)?;
        sides[pos].members.iter().position(|m| m.slot == lead)
    });
    let label = war_meta.and_then(|m| m.label.text()).map(|text| text.as_str().to_owned())
        .or_else(|| opponents(&sides, leads)).unwrap_or_else(|| "Unnamed War".to_owned());
    SelectedWar {
        id: id.to_owned(),
        label,
        active: grouped.active,
        as_of: grouped.as_of,
        sides,
        leads,
        side_titles,
        partial_group: group_coverage_reason(grouped.outside),
    }
}
