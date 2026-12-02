use std::collections::BTreeMap;

use dataset::State;
use dataset::rows::reason;
use game_model::war_overview::{self, Candidate};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_bars::{BarsBuilder, BarsModel, Who};
use widget_core::model::{Paint, Table, Valid};
use widget_core::{Bound, Cell, Fixed, Format, Text, TextValue, Value};

use crate::contributions::{ATTACKS, CONTRIBUTIONS, MEASURE_COLUMNS, PARTICIPANTS, PARTICIPATION, SIDE, UNKNOWN_CASUALTIES, WAR};

pub const MEASURES: [(&str, &str); 10] = [
    ("equipment-damage", "Equipment destroyed"),
    ("occupation", "Territory occupied"),
    ("air-damage", "Air damage"),
    ("strategic-bombing", "Strategic bombing"),
    ("ship-damage", "Naval damage"),
    ("convoy-damage", "Convoy raiding"),
    ("casualties", "Casualties inflicted"),
    ("lend-lease-sent", "Lend-lease sent"),
    ("lend-lease-received", "Lend-lease received"),
    ("participation", "War participation"),
];

pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: "Measure", kind: OptionKind::Choice { choices: &MEASURES, default: "equipment-damage" } };

pub const NO_WAR: &str = "The viewpoint is not at war at this hour.";
pub const NO_SHARE: &str = "No part of this measure was recorded for either side";
pub const UNATTRIBUTED: &str = "Part of these casualties the game attributes to no single enemy";
const UNREAD: &str = "This war's contributions were not read at this hour";

const READS: &[Read] = &[Read { dataset: &CONTRIBUTIONS, params: &[] }];

struct Member {
    row: usize,
    value: Result<i64, String>,
    unknown: i64,
}

#[derive(Default)]
struct Side {
    members: Vec<Member>,
    attacks: Option<bool>,
}

#[derive(Default)]
struct Grouped {
    participants: usize,
    sides: [Side; 2],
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

fn rank(war: &str) -> u64 {
    let (hour, number) = war.split_once('.').unwrap_or((war, "0"));
    let hour: i32 = hour.parse().unwrap_or(i32::MAX);
    let number: u32 = number.parse().unwrap_or(u32::MAX);
    (u64::from(hour.cast_unsigned() ^ 0x8000_0000) << 32) | u64::from(number)
}

fn who(table: &Table<Cell>, row: usize, columns: [Option<usize>; 3]) -> Who {
    let cell = |at: Option<usize>| at.map(|at| table.cell(row, at));
    let name = cell(columns[0]).and_then(Cell::text).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("This country's name was not read")));
    let who = match cell(columns[1]).and_then(Cell::paint) {
        Some(Paint::Role(_)) | None => Who::unpainted(name),
        Some(paint) => Who::new(name, paint),
    };
    match cell(columns[2]).and_then(Cell::art) {
        Some(art) => who.art(art.clone()),
        None => who,
    }
}

fn share(permyriad: Option<u32>, value: i64, partial: bool, missing: &str) -> Value {
    let Some(permyriad) = permyriad else { return Value::NotRecorded(reason(missing)) };
    let Ok(fixed) = Fixed::new(i128::from(permyriad), 4) else { return Value::NotRecorded(reason(missing)) };
    if partial {
        Value::partial(fixed, reason(UNATTRIBUTED), Bound::Partial)
    } else if value == 0 {
        Value::known(Fixed::integer(0))
    } else {
        Value::known(fixed)
    }
}

fn side_label(attacks: Option<bool>, viewpoint: bool) -> &'static str {
    match (attacks, viewpoint) {
        (Some(true), _) => "Attackers",
        (Some(false), _) => "Defenders",
        (None, true) => "The viewpoint's side",
        (None, false) => "The opposing side",
    }
}

pub fn measure(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let table = &state.table;
    let chosen = options.choice(MEASURE.name);
    let (key, label) = MEASURES.iter().copied().find(|&(key, _)| key == chosen).unwrap_or(MEASURES[0]);
    let participation = key == MEASURE_COLUMNS[PARTICIPATION].key;
    let column = |key: &str| table.column(key).ok_or_else(|| format!("wars.contributions holds no {key} column"));
    let (war_at, side_at, attacks_at, participants_at, value_at, unknown_at) =
        (column(WAR.key)?, column(SIDE.key)?, column(ATTACKS.key)?, column(PARTICIPANTS.key)?, column(key)?, column(MEASURE_COLUMNS[UNKNOWN_CASUALTIES].key)?);
    let identity = [table.column(dataset::NAME.key), table.column(dataset::PAINT.key), table.column(dataset::ART.key)];
    let mut wars: BTreeMap<String, Grouped> = BTreeMap::new();
    for row in 0..table.rows().len() {
        let Some(war) = table.cell(row, war_at).text().and_then(TextValue::text) else { continue };
        let grouped = wars.entry(war.as_str().to_owned()).or_default();
        let at = |column: usize| table.cell(row, column).value().and_then(whole);
        grouped.participants = at(participants_at).and_then(|n| usize::try_from(n).ok()).unwrap_or(grouped.participants);
        let side = usize::from(at(side_at) == Some(1));
        grouped.sides[side].attacks = at(attacks_at).map(|attacks| attacks != 0);
        let value = table.cell(row, value_at).value().map_or_else(|| Err(UNREAD.to_owned()), raw5);
        let unknown = if key == "casualties" { table.cell(row, unknown_at).value().and_then(|v| raw5(v).ok()).unwrap_or(0) } else { 0 };
        grouped.sides[side].members.push(Member { row, value, unknown });
    }
    let main = war_overview::main_war(wars.iter().map(|(war, grouped)| Candidate { active: true, participants: grouped.participants, last: hour, id: rank(war) })).ok_or(NO_WAR)?;
    let grouped = wars.into_iter().find(|(war, _)| rank(war) == main.id).map(|(_, grouped)| grouped).ok_or(NO_WAR)?;
    let missing = grouped.sides.iter().flat_map(|side| &side.members).find_map(|member| member.value.as_ref().err().cloned());
    let complete = missing.is_none();
    let magnitude = |side: &Side| war_overview::magnitude(side.members.iter().filter_map(|member| member.value.as_ref().ok().copied()));
    let total = war_overview::war_total(complete, participation, magnitude(&grouped.sides[0]), magnitude(&grouped.sides[1]));
    let missing = missing.unwrap_or_else(|| NO_SHARE.to_owned());
    let caption = if participation { format!("{label} · Each country's share of its side's participation") } else { format!("{label} · Each country's share of all {} in this war", label.to_lowercase()) };
    let mut b = BarsBuilder::race(hour, label, Format::Share);
    if let Ok(text) = Text::new(caption.as_str()) {
        b.caption(TextValue::Known(text), None);
    }
    for (index, side) in grouped.sides.iter().enumerate() {
        b.section(&format!("side:{index}"), side_label(side.attacks, index == 0));
        let scored: Vec<(usize, i64, i64)> = side.members.iter().filter_map(|member| member.value.as_ref().ok().map(|&value| (member.row, value, member.unknown))).collect();
        let shares = war_overview::measure_side(scored, participation, total);
        for member in &shares.members {
            let permyriad = if participation { member.share_of_side } else { member.share_of_war };
            let value = share(permyriad, member.value, member.partial, &missing);
            b.row(table.rows()[member.who].key.as_str(), who(table, member.who, identity), value);
        }
        for member in side.members.iter().filter(|member| member.value.is_err()) {
            let why = member.value.as_ref().err().map_or(UNREAD, String::as_str);
            b.row(table.rows()[member.row].key.as_str(), who(table, member.row, identity), Value::NotRecorded(reason(why)));
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub static MEASURE_VIEW: View = View {
    kind: "war-contribution",
    view: "measure",
    title: "War contribution",
    group: "Diplomacy",
    label: "By measure",
    family: Family::Bars,
    reads: READS,
    options: &[MEASURE],
    choose: None,
    program: Program::BarsAt(measure),
};
