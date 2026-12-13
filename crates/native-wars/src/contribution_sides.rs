use std::collections::HashMap;

use dataset::State;
use dataset::rows::reason;
use dataset::stream_replay::Run;
use game_model::war_overview::{self, MeasureMember, MeasureSide};
use views::common::COUNTRY;
use views::{Beside, Family, Population, Program, Read, Side, View, WindowSide};
use widget_data::date::format_date_time;
use widget_data::format::NumberFormat;
use widget_data::model::Valid;
use widget_data::{Bound, Direction, Fixed, Format, Text, TextValue, Value};
use widget_models::table::{BarsMode, Figure, TableBuilder, TableModel, TipLine, Who, kind};

use crate::contributions::{
    AIR_DAMAGE, CASUALTIES, CONTRIBUTIONS, CONVOY_DAMAGE, EQUIPMENT_DAMAGE, LEND_LEASE_RECEIVED, LEND_LEASE_SENT, OCCUPATION, PARTICIPATION, SHIP_DAMAGE, STRATEGIC_BOMBING, UNKNOWN_CASUALTIES, WAR, fixed5,
};
use crate::war_choice::{MemberRow, NO_SHARE, UNREAD, WAR_OPTION, as_of_text, data_paint, partial_reason, select_war, share_value};
use crate::war_history::{CAPITULATION_ROW, HOUR, KIND, PARTICIPANTS, SLOT, WAR_LABELS, run_slot};

const NOT_SUMMED: &str = "Not Summed";
pub const PARTICIPATION_IS_A_SHARE: &str = "Participation is already each country's share of its side";
pub const JOINED: &str = "Joined";
pub const LEFT: &str = "Left";
pub const CAPITULATED: &str = "Capitulated";
pub const JOINED_BEFORE: &str = "It joined the war before the recorded hours";
pub const LEFT_UNSEEN: &str = "It left the war inside a recording gap";
pub const NO_MEMBERSHIP: &str = "No membership of this war is recorded for this country up to this hour";
pub const NO_PARTICIPANTS: &str = "The war's participants (wars.participants) were not read";

const READS: &[Read] = &[Read { dataset: &CONTRIBUTIONS, params: &[] }, Read { dataset: &WAR_LABELS, params: &[] }, views::series::HOLDERS, Read { dataset: &PARTICIPANTS, params: &[] }];

fn dated(hour: i32) -> TextValue {
    Text::new(format_date_time(hour)).map_or_else(|_| TextValue::NotRecorded(reason(UNREAD)), TextValue::Known)
}

fn memberships(beside: &Beside<'_>, hour: i32) -> Result<Vec<Run>, String> {
    match beside.window(&PARTICIPANTS) {
        Some(WindowSide::Read(slice)) => crate::war_histories::replay(slice, hour).map(|replayed| replayed.runs),
        Some(WindowSide::Without(why)) => Err(why.to_string()),
        None => Err(NO_PARTICIPANTS.to_owned()),
    }
}

fn capitulations(beside: &Beside<'_>, war: &str) -> HashMap<u32, i32> {
    let Some(Side::Read(state)) = beside.of(&WAR_LABELS) else { return HashMap::new() };
    let t = &state.table;
    let [kind, of_war, slot, hour] = [KIND, WAR, SLOT, HOUR].map(|spec| t.column(spec.key));
    let text = |row: usize, col: Option<usize>| col.and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).map(Text::as_str);
    let whole = |row: usize, col: Option<usize>| col.and_then(|c| crate::war_histories::whole(t.cell(row, c)));
    (0..t.len())
        .filter(|&row| text(row, kind) == Some(CAPITULATION_ROW) && text(row, of_war) == Some(war))
        .filter_map(|row| Some((u32::try_from(whole(row, slot)?).ok()?, i32::try_from(whole(row, hour)?).ok()?)))
        .collect()
}

fn membership(runs: &Result<Vec<Run>, String>, lane: u64, slot: u32, capitulated: Option<i32>) -> Vec<TipLine> {
    let spans: Vec<&Run> = match runs {
        Ok(runs) => runs.iter().filter(|run| run.lane == lane && run_slot(run.key) == slot).collect(),
        Err(why) => return vec![TipLine::text(JOINED, TextValue::NotRecorded(reason(why)))],
    };
    let mut lines = Vec::with_capacity(3);
    match spans.iter().min_by_key(|run| run.start) {
        Some(first) if first.held_before => lines.push(TipLine::text(JOINED, TextValue::NotRecorded(reason(JOINED_BEFORE)))),
        Some(first) => lines.push(TipLine::text(JOINED, dated(first.start))),
        None => lines.push(TipLine::text(JOINED, TextValue::NotRecorded(reason(NO_MEMBERSHIP)))),
    }
    if spans.iter().all(|run| run.end.is_some())
        && let Some(last) = spans.iter().max_by_key(|run| run.end)
        && let Some(end) = last.end
    {
        lines.push(TipLine::text(LEFT, if last.unseen { TextValue::NotRecorded(reason(LEFT_UNSEEN)) } else { dated(end) }));
    }
    if let Some(at) = capitulated {
        lines.push(TipLine::text(CAPITULATED, dated(at)));
    }
    lines
}

struct SideMeasure {
    key: &'static str,
    label: &'static str,
    hint: &'static str,
    column: usize,
}

pub const SIDES_MEASURES: [(&str, &str, &str, usize); 10] = [
    ("participation", "Participation", "War Participation", PARTICIPATION),
    ("equipment-damage", "Equipment", "Equipment Destroyed", EQUIPMENT_DAMAGE),
    ("occupation", "Territory", "Territory Occupied", OCCUPATION),
    ("air-damage", "Air", "Air Damage", AIR_DAMAGE),
    ("ship-damage", "Naval", "Naval Damage", SHIP_DAMAGE),
    ("casualties", "Casualties", "Casualties Inflicted", CASUALTIES),
    ("strategic-bombing", "Bombing", "Strategic Bombing", STRATEGIC_BOMBING),
    ("convoy-damage", "Convoys", "Convoy Raiding", CONVOY_DAMAGE),
    ("lend-lease-sent", "Lend-Lease Out", "Lend-Lease Sent", LEND_LEASE_SENT),
    ("lend-lease-received", "Lend-Lease In", "Lend-Lease Received", LEND_LEASE_RECEIVED),
];

fn measure_specs() -> [SideMeasure; 10] {
    SIDES_MEASURES.map(|(key, label, hint, column)| SideMeasure { key, label, hint, column })
}

fn table_who(member: &MemberRow) -> Who {
    let mut who = Who::new(member.name.clone());
    if let Some(paint) = data_paint(member.paint) {
        who = who.paint(paint);
    }
    if let Some(art) = member.art.clone() {
        who = who.art(art);
    }
    who
}

pub(crate) fn raw_value(raw: i64, partial: Option<&str>) -> Value {
    match (fixed5(raw), partial) {
        (Value::Known(fixed), Some(why)) => Value::partial(fixed.get(), reason(why), Bound::Partial),
        (Value::Zero, Some(why)) => Value::partial(Fixed::integer(0), reason(why), Bound::Partial),
        (other, _) => other,
    }
}

fn title_of(war_label: Option<&TextValue>, as_of: Option<&str>) -> Option<String> {
    let name = war_label.and_then(TextValue::text).map(Text::as_str);
    match (name, as_of) {
        (Some(name), Some(as_of)) => Some(format!("{name} · {as_of}")),
        (Some(name), None) => Some(name.to_owned()),
        (None, Some(as_of)) => Some(as_of.to_owned()),
        (None, None) => None,
    }
}

pub fn sides(options: &views::Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let war = match select_war(options, state, beside, hour)? {
        views::Followed::Row(war) => war,
        views::Followed::Absent(why) => return Err(views::choices::not_here(&crate::war_choice::WAR_OPTION, &crate::faction_goals_table::named_absence(&why, options, beside))),
    };
    let specs = measure_specs();
    let mut computed: Vec<([MeasureSide<usize>; 2], Option<String>)> = Vec::with_capacity(specs.len());
    for spec in &specs {
        let col = spec.column;
        let participation = col == PARTICIPATION;
        let missing = war.sides.iter().flat_map(|side| &side.members).find_map(|member| member.values[col].as_ref().err().cloned());
        let complete = missing.is_none();
        let mag = |pos: usize| war_overview::magnitude(war.sides[pos].members.iter().filter_map(|m| m.values[col].as_ref().ok().copied()));
        let total = war_overview::war_total(complete, participation, mag(0), mag(1));
        let side_of = |pos: usize| {
            let scored: Vec<(usize, i64, i64)> = war.sides[pos]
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
        };
        computed.push(([side_of(0), side_of(1)], missing));
    }

    let mut b = TableBuilder::new(hour);
    b.bars(BarsMode::Off);
    let as_of = as_of_text(war.as_of, hour);
    if let Some(title) = title_of(war.label.as_ref(), as_of.as_deref()) {
        b.title(&title);
    }
    if let Some(note) = &war.partial_group {
        b.warn(note);
    }
    b.noun("Side", "Sides");
    let country_col = b.who("country", "Country").pinned().priority(0).id();
    let mut cols: Vec<widget_models::table::Col<kind::Figure>> = Vec::with_capacity(specs.len());
    for (at, spec) in specs.iter().enumerate() {
        let col = b.figure_as(spec.key, spec.label, Format::Share, widget_models::table::Kind::Share).hint(spec.hint).priority((at + 1) as u16);
        cols.push(if spec.column == PARTICIPATION { col.inapplicable(NOT_SUMMED).id() } else { col.id() });
    }
    b.sort(cols[0], Direction::Descending);

    let raw_format = Format::Number(NumberFormat::new(5));
    let total_label = if war.partial_group.is_some() { "Share within the recorded group" } else { "Share of the war" };
    let runs = memberships(beside, hour);
    let fallen = capitulations(beside, &war.id);
    let lane = crate::war_choice::rank(&war.id);

    for pos in 0..2 {
        let side = &war.sides[pos];
        let (pane_title, pane_art) = match war.leads[pos].and_then(|idx| side.members.get(idx)) {
            Some(lead) => (lead.name.clone(), lead.art.clone()),
            None => (Text::new(war.side_titles[pos]).map_or_else(|_| TextValue::NotRecorded(reason("Side has no title")), TextValue::Known), None),
        };
        let pane = b.pane(&format!("side:{pos}"), pane_title, pane_art);
        let by_measure: Vec<HashMap<usize, &MeasureMember<usize>>> = computed.iter().map(|(sides, _)| sides[pos].members.iter().map(|m| (m.who, m)).collect()).collect();
        let mut order: Vec<usize> = computed[0].0[pos].members.iter().map(|m| m.who).collect();
        for idx in 0..side.members.len() {
            if !order.contains(&idx) {
                order.push(idx);
            }
        }
        for idx in order {
            let member = &side.members[idx];
            let paint = data_paint(member.paint);
            let mut tips: Vec<TipLine> = specs
                .iter()
                .enumerate()
                .map(|(m_idx, spec)| {
                    let value = match &member.values[spec.column] {
                        Ok(raw) => {
                            let unattributed = by_measure[m_idx].get(&idx).is_some_and(|m| m.partial);
                            let partial = partial_reason(war.partial_group.as_deref(), unattributed);
                            raw_value(*raw, partial.as_deref())
                        }
                        Err(why) => Value::NotRecorded(reason(why)),
                    };
                    TipLine::value(spec.hint, value, raw_format.clone())
                })
                .collect();
            tips.extend(membership(&runs, lane, member.slot, fallen.get(&member.slot).copied()));
            let mut row = b.row(&format!("{pos}:{}", member.key.as_str())).pane(pane).who(country_col, table_who(member)).tips(tips);
            if let Some(title) = member.name.text() {
                row = row.tip_title(title.as_str());
            }
            if let Some(tag) = &member.tag {
                row = row.country(tag);
            }
            for (m_idx, spec) in specs.iter().enumerate() {
                let figure = match by_measure[m_idx].get(&idx) {
                    Some(mm) => {
                        let partial = partial_reason(war.partial_group.as_deref(), mm.partial);
                        let value = share_value(mm.share_of_side, mm.value, partial.as_deref(), NO_SHARE);
                        let mut fig = Figure::of(value);
                        if let Some(permyriad) = mm.share_of_side
                            && let Ok(fixed) = Fixed::new(i128::from(permyriad), 4)
                        {
                            fig = fig.bar(if permyriad == 0 { Value::Zero } else { Value::known(fixed) });
                        }
                        if let Some(paint) = paint {
                            fig = fig.paint(paint);
                        }
                        fig
                    }
                    None => {
                        let why = member.values[spec.column].as_ref().err().map_or(UNREAD, String::as_str);
                        Figure::of(Value::NotRecorded(reason(why)))
                    }
                };
                row = row.figure(cols[m_idx], figure);
            }
        }
        let mut total = b.row(&format!("total:{pos}")).pane(pane).total().who(country_col, Who::named(total_label));
        for (m_idx, spec) in specs.iter().enumerate() {
            let value = if spec.column == PARTICIPATION {
                Value::NotApplicable(reason(PARTICIPATION_IS_A_SHARE))
            } else {
                let side_measure = &computed[m_idx].0[pos];
                let missing = computed[m_idx].1.as_deref().unwrap_or(NO_SHARE);
                let partial = partial_reason(war.partial_group.as_deref(), side_measure.partial);
                let raw = if side_measure.total == Some(0) { 0 } else { 1 };
                share_value(side_measure.share_of_war, raw, partial.as_deref(), missing)
            };
            total = total.value(cols[m_idx], value);
        }
    }
    b.empty("No War Contribution", None);
    b.build().map_err(views::not_built)
}

pub static SIDES_VIEW: View = View {
    kind: "war-contribution",
    view: "sides",
    title: "War Contribution",
    group: "Diplomacy",
    label: "Sides",
    family: Family::Table,
    reads: READS,
    options: &[COUNTRY, WAR_OPTION],
    choose: None,
    program: Program::Table(sides),
};
