use dataset::State;
use dataset::rows::reason;
use game_model::war_overview;
use views::common::COUNTRY;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, View};
use widget_models::bars::{BarsBuilder, BarsModel, Who};
use widget_data::model::Valid;
use widget_data::format::NumberFormat;
use widget_data::{Format, Text, TextValue, Value};

use crate::contributions::{
    AIR_DAMAGE, CASUALTIES, CONVOY_DAMAGE, EQUIPMENT_DAMAGE, LEND_LEASE_RECEIVED, LEND_LEASE_SENT, OCCUPATION, PARTICIPATION, SHIP_DAMAGE, STRATEGIC_BOMBING, UNKNOWN_CASUALTIES,
};
pub use crate::war_choice::{NO_SHARE, NO_WAR, UNATTRIBUTED};
use crate::contribution_sides::raw_value;
use crate::war_choice::{MemberRow, SelectedWar, UNREAD, WAR_OPTION, as_of_text, data_paint, partial_reason, select_war, share_value};

pub const DETAIL: &str = "wars:contributor";

pub const MEASURES: [(&str, &str); 10] = [
    ("equipment-damage", "Equipment Destroyed"),
    ("occupation", "Territory Occupied"),
    ("air-damage", "Air Damage"),
    ("strategic-bombing", "Strategic Bombing"),
    ("ship-damage", "Naval Damage"),
    ("convoy-damage", "Convoy Raiding"),
    ("casualties", "Casualties Inflicted"),
    ("lend-lease-sent", "Lend-Lease Sent"),
    ("lend-lease-received", "Lend-Lease Received"),
    ("participation", "War Participation"),
];

pub const MEASURE_INDEX: [usize; 10] = [
    EQUIPMENT_DAMAGE,
    OCCUPATION,
    AIR_DAMAGE,
    STRATEGIC_BOMBING,
    SHIP_DAMAGE,
    CONVOY_DAMAGE,
    CASUALTIES,
    LEND_LEASE_SENT,
    LEND_LEASE_RECEIVED,
    PARTICIPATION,
];

pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: "Measure", kind: OptionKind::Choice { choices: &MEASURES, default: "equipment-damage" } };

fn bars_who(member: &MemberRow) -> Who {
    let who = match data_paint(member.paint) {
        Some(paint) => Who::new(member.name.clone(), paint),
        None => Who::unpainted(member.name.clone()),
    };
    match member.art.clone() {
        Some(art) => who.art(art),
        None => who,
    }
}

fn side_summary(label: &str, permyriad: Option<u32>, raw_zero: bool, partial: bool) -> String {
    let Some(permyriad) = permyriad else {
        return format!("{label} not recorded");
    };
    let val = if raw_zero && !partial {
        Value::Zero
    } else {
        widget_data::Fixed::new(i128::from(permyriad), 4).map_or(Value::Zero, Value::known)
    };
    let shown = widget_data::fact::printed(&val, &Format::Share).drawn;
    if partial { format!("{label} {shown} partial") } else { format!("{label} {shown}") }
}

pub fn shares(war: &SelectedWar, col: usize) -> ([war_overview::MeasureSide<usize>; 2], String) {
    let participation = col == PARTICIPATION;
    let missing_err = war.sides.iter().flat_map(|side| &side.members).find_map(|member| member.values[col].as_ref().err().cloned());
    let complete = missing_err.is_none();
    let mag = |side: usize| war_overview::magnitude(war.sides[side].members.iter().filter_map(|m| m.values[col].as_ref().ok().copied()));
    let total = war_overview::war_total(complete, participation, mag(0), mag(1));
    let missing = missing_err.unwrap_or_else(|| NO_SHARE.to_owned());
    let computed = [0, 1].map(|side| {
        let scored: Vec<(usize, i64, i64)> = war.sides[side]
            .members
            .iter()
            .enumerate()
            .filter_map(|(idx, m)| {
                let value = *m.values[col].as_ref().ok()?;
                let unknown = if col == CASUALTIES { m.values[UNKNOWN_CASUALTIES].as_ref().ok().copied().unwrap_or(0) } else { 0 };
                Some((idx, value, unknown))
            })
            .collect();
        war_overview::measure_side(scored, participation, total)
    });
    (computed, missing)
}

pub fn measure(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let chosen = options.choice(MEASURE.name);
    let pos = MEASURES.iter().position(|&(key, _)| key == chosen).unwrap_or(0);
    let (_, label) = MEASURES[pos];
    let war = match select_war(options, state, beside, hour)? {
        views::Followed::Row(war) => war,
        views::Followed::Absent(why) => {
            let mut b = BarsBuilder::opponents(hour, label, Format::Share);
            if why.is_empty() { b.empty(NO_WAR) } else { b.empty_because(NO_WAR, &why) };
            return b.build().map_err(|e| e.to_string());
        }
    };
    let col = MEASURE_INDEX[pos];
    let participation = col == PARTICIPATION;
    let (computed, missing) = shares(&war, col);

    let build_half = |side: usize| -> Vec<(String, Who, Value, Value)> {
        let mut out = Vec::with_capacity(war.sides[side].members.len());
        for mm in &computed[side].members {
            let member = &war.sides[side].members[mm.who];
            let permyriad = if participation { mm.share_of_side } else { mm.share_of_war };
            let partial = partial_reason(war.partial_group.as_deref(), mm.partial);
            let value = share_value(permyriad, mm.value, partial.as_deref(), &missing);
            let raw = member.values[col].as_ref().map_or_else(|why| Value::NotRecorded(reason(why)), |&raw| raw_value(raw, partial.as_deref()));
            out.push((member.key.as_str().to_owned(), bars_who(member), value, raw));
        }
        for member in war.sides[side].members.iter().filter(|m| m.values[col].is_err()) {
            let why = member.values[col].as_ref().err().map_or(UNREAD, String::as_str);
            out.push((member.key.as_str().to_owned(), bars_who(member), Value::NotRecorded(reason(why)), Value::NotRecorded(reason(why))));
        }
        out
    };

    let left = build_half(0);
    let right = build_half(1);

    let measure_caption = if participation {
        if war.partial_group.is_some() {
            "Participation within each side of the recorded group".to_owned()
        } else {
            format!("{label} · Each country's share of its side's participation")
        }
    } else if war.partial_group.is_some() {
        format!("{label} · Each country's share of {} in the recorded group", label.to_lowercase())
    } else {
        format!("{label} · Each country's share of all {} in this war", label.to_lowercase())
    };
    let caption = match war.label.as_ref().and_then(TextValue::text) {
        Some(name) => format!("{} · {measure_caption}", name.as_str()),
        None => measure_caption,
    };

    let side_shares = (!participation).then(|| {
        let part = |side: usize| {
            let lead = war.leads[side]
                .and_then(|idx| war.sides[side].members.get(idx))
                .and_then(|m| m.name.text())
                .map_or(war.side_titles[side], Text::as_str);
            let ms = &computed[side];
            side_summary(lead, ms.share_of_war, ms.total == Some(0), war.partial_group.is_some() || ms.partial)
        };
        format!("{} · {}", part(0), part(1))
    });
    let as_of = as_of_text(war.as_of, hour);
    let caption_right = match (side_shares, as_of) {
        (Some(shares), Some(as_of)) => Some(format!("{shares} · {as_of}")),
        (Some(shares), None) => Some(shares),
        (None, Some(as_of)) => Some(as_of),
        (None, None) => None,
    };

    let mut b = BarsBuilder::opponents(hour, label, Format::Share);
    if let Ok(text) = Text::new(caption.as_str()) {
        b.caption(TextValue::Known(text), caption_right.as_deref());
    }
    if let Some(note) = &war.partial_group {
        b.warn(note);
    }

    let raw_format = Format::Number(NumberFormat::new(5));
    let count = left.len().max(right.len());
    for i in 0..count {
        let left_item = left.get(i).map(|(_, who, val, _)| (who.clone(), val.clone()));
        let right_item = right.get(i).map(|(key, who, val, _)| (key.as_str(), who.clone(), val.clone()));
        let row_key = left.get(i).map_or_else(|| format!("right-only:{i}"), |(key, ..)| key.clone());
        let mut row = b.pair_row(&row_key, left_item, right_item).detail(DETAIL);
        for (half, title) in [(left.get(i), war.side_titles[0]), (right.get(i), war.side_titles[1])] {
            if let Some((.., raw)) = half {
                row = row.fact_value(title, raw.clone(), raw_format.clone());
            }
        }
    }

    b.build().map_err(|e| e.to_string())
}

pub static MEASURE_VIEW: View = View {
    kind: "war-contribution",
    view: "measure",
    title: "War Contribution",
    group: "Diplomacy",
    label: "By Measure",
    family: Family::Bars,
    reads: crate::war_choice::READS,
    options: &[COUNTRY, WAR_OPTION, MEASURE],
    choose: None,
    program: Program::BarsAt(measure),
};
