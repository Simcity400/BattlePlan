use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use dataset::{ART, NAME, State};
use game_model::calendar::game_date;
use game_model::leader_career::{COMMAND_NAVY, GAIN_HELD_BEFORE, KIND_NAVY, experience_whole};
use views::common::COUNTRY;
use views::{Base, Beside, Choose, Family, Gain, OptionSpec, Options, Population, Program, Read, Side, Slice, Stepping, View};
use widget_card::{ArtShape, CardBuilder, CardModel, named};
use widget_core::date::format_day;
use widget_core::model::{Cell, Darkness, Paint, RowKey, Valid};
use widget_core::value::Reason;
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};
use widget_meter::Who as MeterWho;
use widget_timeline::{Gap, L, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::leader_career::{
    ATTACK, COUNTRY as CAREER_COUNTRY, DATE_HOUR, DATE_KIND, DEFENSE, EXPERIENCE, FLAG, FOUGHT, FOURTH, LEADER_CAREER, LEADER_KIND, LOST, MAX_SKILL,
    PARENT, RANK, REQUIRED, ROW_KIND, ROW_TRAINING, ROW_TRAIT, SERVICE_BEFORE, SERVICE_SINCE, SKILL, THIRD, TRAINING_STATUS, TRAIT_HELD_BEFORE,
    TRAITS_STATUS, WON,
};
use crate::leader_choices::{COMMANDER_OPTION, COUNTRY as CHOICE_COUNTRY, LEADER_CHOICES, SERVING};
use crate::leader_commands::{
    LEADER_COMMAND_NAMES, LEADER_COMMANDS, command_kind_of, command_source_of, formation_row_key, is_trait_key, trait_class_of, trait_row_key,
    trait_token_of,
};

pub const CHOOSE: &str = "Choose a country, or choose a commander";

const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const NOT_SERVING: &str = "This commander is not serving at this hour";
const MISSING_CAREER: &str = "land.leader-career is missing a required column";
const NO_NAMES_TABLE: &str = "Formation and trait names (land.leader-command-names) were not read";
const UNNAMED_FORMATION: &str = "The formation's name was not recorded";
const UNNAMED_TRAIT: &str = "The trait's name was not recorded";
pub const BEFORE: &str = "before";
pub const AT_HIGHEST: &str = "At the highest skill";
pub const NEEDED: &str = "Needed";
pub const NEXT_LEVEL: &str = "Next skill level";
pub const UNRESOLVED: &str = "unresolved";
pub const TRAINING_LANE: &str = "training";

const OPTIONS: &[OptionSpec] = &[COUNTRY, COMMANDER_OPTION];

const DOSSIER_READS: &[Read] = &[
    Read { dataset: &LEADER_CAREER, params: &[] },
    Read { dataset: &LEADER_CHOICES, params: &[] },
];

const TIMELINE_READS: &[Read] = &[
    Read { dataset: &LEADER_COMMANDS, params: &[] },
    Read { dataset: &LEADER_CHOICES, params: &[] },
    Read { dataset: &LEADER_COMMAND_NAMES, params: &[] },
    Read { dataset: &LEADER_CAREER, params: &[] },
];

fn safe_reason(text: &str) -> Reason {
    reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn partial_text(words: &str, why: Reason) -> TextValue {
    match Text::new(words) {
        Ok(text) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(why),
    }
}

fn cell_text(cell: &Cell, fallback: &str) -> TextValue {
    match cell {
        Cell::Text(tv) => tv.clone(),
        _ => TextValue::NotRecorded(reason(fallback)),
    }
}

fn cell_value(cell: &Cell, fallback: &str) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(fallback)))
}

fn known_str(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(t)) => Some(t.as_str()),
        _ => None,
    }
}

fn whole_i64(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

fn xp_whole_value(value: &Value) -> Value {
    match value {
        Value::Known(f) => Value::known(Fixed::integer(i128::from(experience_whole(i64::try_from(f.get().trunc()).unwrap_or(0))))),
        Value::Zero => Value::Zero,
        Value::Partial { value: f, reason: r, bound } => Value::partial(Fixed::integer(i128::from(experience_whole(i64::try_from(f.trunc()).unwrap_or(0)))), r.clone(), *bound),
        other => other.clone(),
    }
}

fn format_trait_item(name: &TextValue, date_hour: &Cell, held_before: bool) -> TextValue {
    let base = match name {
        TextValue::Known(t) => t.as_str().to_owned(),
        TextValue::Partial { text, .. } => text.as_str().to_owned(),
        other => return other.clone(),
    };
    let suffix = match whole_i64(date_hour).and_then(|h| i32::try_from(h).ok()) {
        Some(hour) => {
            let shown = game_date(hour).map_or_else(|| format_day(hour), |d| d.year.to_string());
            if held_before { format!("{BEFORE} {shown}") } else { shown }
        }
        None => "date not recorded".to_owned(),
    };
    let joined = format!("{base} \u{00b7} {suffix}");
    match name {
        TextValue::Partial { reason: r, .. } => partial_text(&joined, r.clone()),
        _ => known_text(&joined),
    }
}

fn dossier(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, String> {
    let picked = match views::choices::one_followed(options, beside, &COMMANDER_OPTION)? {
        views::Followed::Row(picked) => picked,
        views::Followed::Absent(why) => {
            let mut b = CardBuilder::new(hour, "Experience", Format::Integer);
            b.empty(&why);
            return b.build().map_err(|e| e.to_string());
        }
    };
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let at = |k: &str| t.column(k).ok_or_else(|| MISSING_CAREER.to_owned());
    let (
        parent_c,
        kind_c,
        name_c,
        art_c,
        rank_c,
        country_c,
        flag_c,
        lkind_c,
        skill_c,
        max_skill_c,
        attack_c,
        defense_c,
        third_c,
        fourth_c,
        xp_c,
        req_c,
        fought_c,
        won_c,
        lost_c,
        dkind_c,
        dhour_c,
        traits_status_c,
        training_status_c,
    ) = (
        at(PARENT.key)?,
        at(ROW_KIND.key)?,
        at(NAME.key)?,
        at(ART.key)?,
        at(RANK.key)?,
        at(CAREER_COUNTRY.key)?,
        at(FLAG.key)?,
        at(LEADER_KIND.key)?,
        at(SKILL.key)?,
        at(MAX_SKILL.key)?,
        at(ATTACK.key)?,
        at(DEFENSE.key)?,
        at(THIRD.key)?,
        at(FOURTH.key)?,
        at(EXPERIENCE.key)?,
        at(REQUIRED.key)?,
        at(FOUGHT.key)?,
        at(WON.key)?,
        at(LOST.key)?,
        at(DATE_KIND.key)?,
        at(DATE_HOUR.key)?,
        at(TRAITS_STATUS.key)?,
        at(TRAINING_STATUS.key)?,
    );

    let Some(row) = t.position(&RowKey::from(picked.key.as_str())) else {
        return Err(NOT_SERVING.to_owned());
    };
    let name = cell_text(t.cell(row, name_c), "Commander name was not recorded");
    let rank_tv = cell_text(t.cell(row, rank_c), "Commander rank was not recorded");
    let rank_word = rank_tv.text().map_or("Commander", |text| text.as_str());
    let skill_str = match (whole_i64(t.cell(row, skill_c)), whole_i64(t.cell(row, max_skill_c))) {
        (Some(s), Some(m)) => format!("\u{2605} {s} / {m}"),
        (Some(s), None) => format!("\u{2605} {s}"),
        (None, _) => "skill not recorded".to_owned(),
    };
    let country_tag = t.cell(row, country_c).text().and_then(TextValue::text).map(|text| text.as_str());
    let subtitle = match country_tag {
        Some(tag) => format!("{tag} \u{00b7} {rank_word} \u{00b7} {skill_str}"),
        None => format!("{rank_word} \u{00b7} {skill_str}"),
    };
    let is_navy = whole_i64(t.cell(row, lkind_c)) == Some(i64::from(KIND_NAVY));
    let comp_labels = if is_navy {
        ["Attack", "Defense", "Maneuvering", "Coordination"]
    } else {
        ["Attack", "Defense", "Planning", "Logistics"]
    };

    let fought_val = cell_value(t.cell(row, fought_c), "Battle counts were not recorded");
    let won_val = cell_value(t.cell(row, won_c), "Battle counts were not recorded");
    let battles_figure = match (whole_i64(t.cell(row, won_c)), whole_i64(t.cell(row, lost_c))) {
        (Some(w), Some(l)) => {
            let open = whole_i64(t.cell(row, fought_c)).map_or(0, |f| f - w - l);
            let unresolved = if open > 0 { format!(" \u{00b7} {open} {UNRESOLVED}") } else { String::new() };
            match decided_share(w, l) {
                Some(pct) => known_text(&format!("{w} won \u{00b7} {l} lost \u{00b7} {pct}%{unresolved}")),
                None => known_text(&format!("{w} won \u{00b7} {l} lost \u{00b7} no results{unresolved}")),
            }
        }
        _ => TextValue::NotRecorded(won_val.reason().cloned().unwrap_or_else(|| reason("Battle counts were not recorded"))),
    };

    let mut b = CardBuilder::new(hour, "Experience", Format::Integer);
    b.art_shape(ArtShape::Portrait).strong_titles().meter_figure(widget_meter::Figure::OfMax).meter_max_label(NEEDED).meter_note_label(NEXT_LEVEL);
    if let Cell::Art(flag) = t.cell(row, flag_c) {
        b.flag(flag.clone());
    }
    for (&(key, col_idx), &label) in [("attack", attack_c), ("defense", defense_c), ("third", third_c), ("fourth", fourth_c)].iter().zip(&comp_labels) {
        b.hero(key, label, Format::Integer, cell_value(t.cell(row, col_idx), "Skill component was not recorded"));
    }

    {
        let mut head = b.item("leader", name).sub(known_text(&subtitle)).figure("Battles", battles_figure);
        if let Cell::Art(portrait) = t.cell(row, art_c) {
            head = head.art(portrait.clone());
        }
        if let Cell::Art(flag) = t.cell(row, flag_c) {
            head = head.sub_flag(flag.clone());
        }
        let _ = head;
    }

    match (whole_i64(t.cell(row, won_c)), whole_i64(t.cell(row, lost_c)), whole_i64(t.cell(row, fought_c))) {
        (Some(w), Some(l), _) if w + l > 0 => {
            let _ = b.meter(
                "record",
                Some(named("Record")),
                MeterWho::named(&format!("{w} won \u{00b7} {l} lost")),
                Value::known(Fixed::integer(i128::from(w))),
                Value::known(Fixed::integer(i128::from(w + l))),
            );
        }
        (Some(_), Some(_), Some(f)) => {
            let text = if f > 0 { format!("{f} fought, none with a result yet") } else { "No battles yet".to_owned() };
            b.list("record", Some(named("Record")), Vec::new(), known_text(&text));
        }
        _ => {
            let why = fought_val.reason().cloned().unwrap_or_else(|| reason("Battle counts were not recorded"));
            b.list("record", Some(named("Record")), Vec::new(), TextValue::NotRecorded(why));
        }
    }

    let service_item = match (known_str(t.cell(row, dkind_c)), whole_i64(t.cell(row, dhour_c)).and_then(|h| i32::try_from(h).ok())) {
        (Some(SERVICE_SINCE), Some(h)) => Ok(known_text(&format!("Serving since {}", format_day(h)))),
        (Some(SERVICE_BEFORE), Some(h)) => Ok(known_text(&format!("Serving {BEFORE} {}", format_day(h)))),
        _ => Err(t.cell(row, dhour_c).value().and_then(Value::reason).cloned().unwrap_or_else(|| reason("Service start was not recorded"))),
    };
    match service_item {
        Ok(item) => {
            b.list("service", Some(named("Service")), vec![item], named("Service start"));
        }
        Err(why) => {
            b.list("service", Some(named("Service")), Vec::new(), TextValue::NotRecorded(why));
        }
    }

    let xp_raw = cell_value(t.cell(row, xp_c), "Commander experience was not recorded");
    let req_raw = cell_value(t.cell(row, req_c), "Experience needed for the next skill level was not recorded");
    let top = matches!((whole_i64(t.cell(row, skill_c)), whole_i64(t.cell(row, max_skill_c))), (Some(s), Some(m)) if s >= m);
    let xp = xp_whole_value(&xp_raw);
    if top && xp.measured().is_some() {
        let _ = b.meter("experience", Some(named("XP")), MeterWho::named("Experience"), xp.clone(), xp).note(known_text(AT_HIGHEST));
    } else {
        let _ = b.meter("experience", Some(named("XP")), MeterWho::named("Experience"), xp, xp_whole_value(&req_raw));
    }

    let mut trait_items = Vec::new();
    let mut training_rows: Vec<(String, TextValue, Value, Value)> = Vec::new();
    for r in 0..t.len() {
        if known_str(t.cell(r, parent_c)) != Some(picked.key.as_str()) {
            continue;
        }
        match known_str(t.cell(r, kind_c)) {
            Some(ROW_TRAIT) => {
                let tname = cell_text(t.cell(r, name_c), UNNAMED_TRAIT);
                trait_items.push(format_trait_item(&tname, t.cell(r, dhour_c), known_str(t.cell(r, dkind_c)) == Some(TRAIT_HELD_BEFORE)));
            }
            Some(ROW_TRAINING) => {
                let tname = cell_text(t.cell(r, name_c), UNNAMED_TRAIT);
                let txp = cell_value(t.cell(r, xp_c), "Training experience was not recorded");
                let treq = cell_value(t.cell(r, req_c), "Required trait experience was not recorded");
                training_rows.push((t.rows()[r].key.as_str().to_owned(), tname, xp_whole_value(&txp), xp_whole_value(&treq)));
            }
            _ => {}
        }
    }

    match t.cell(row, traits_status_c) {
        Cell::Text(TextValue::NotRecorded(why)) => {
            b.list("traits", Some(named("Traits")), Vec::new(), TextValue::NotRecorded(why.clone()));
        }
        _ => {
            b.list("traits", Some(named("Traits")), trait_items, named("No traits"));
        }
    }

    match t.cell(row, training_status_c) {
        Cell::Text(TextValue::NotRecorded(why)) => {
            b.list("training", Some(named("Training")), Vec::new(), TextValue::NotRecorded(why.clone()));
        }
        _ if training_rows.is_empty() => {
            b.list("training", Some(named("Training")), Vec::new(), named("No traits in training"));
        }
        _ => {
            for (at_idx, (rkey, tname, txp, treq)) in training_rows.into_iter().enumerate() {
                let gutter = (at_idx == 0).then(|| named("Training"));
                let _ = b.meter(&format!("training:{rkey}"), gutter, MeterWho::new(tname), txp, treq);
            }
        }
    }

    b.build().map_err(|e| e.to_string())
}

fn darkness(dark: &Dark) -> Darkness {
    match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    }
}

fn replay_gains(replay: &mut HistoryReplay, gains: &[(i32, Gain)], through: i32, gaps: &mut Vec<Gap>) {
    for (hour, gain) in gains {
        if *hour > through {
            continue;
        }
        if let Gain::History { hour, records } = gain {
            for event in replay.hour(*hour, records) {
                match event {
                    HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => {
                        gaps.push(Gap { first: hour, last: None, kind: darkness(&dark), reason: safe_reason(dark.reason()) });
                    }
                    HistoryEvent::GapEnds { last } => {
                        if let Some(g) = gaps.last_mut().filter(|g| g.last.is_none()) {
                            g.last = Some(last.max(g.first));
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(g), Some(dark)) = (gaps.last_mut().filter(|g| g.last.is_none()), replay.dark()) {
                g.kind = darkness(dark);
            }
        }
    }
}

fn lookup_name(names_side: Option<&Side>, key: &str, fallback_label: String, missing_fallback: &str) -> TextValue {
    match names_side {
        Some(Side::Read(state)) if state.missing.is_none() => {
            if let Some(pos) = state.table.position(&RowKey::from(key))
                && let Some(col) = state.table.column(NAME.key)
            {
                match state.table.cell(pos, col) {
                    Cell::Text(TextValue::Known(t)) => return TextValue::Known(t.clone()),
                    Cell::Text(TextValue::Partial { text, reason: r, bound }) => {
                        return TextValue::Partial { text: text.clone(), reason: r.clone(), bound: *bound };
                    }
                    Cell::Text(TextValue::NotRecorded(r)) => return partial_text(&fallback_label, r.clone()),
                    _ => {}
                }
            }
            partial_text(&fallback_label, reason(missing_fallback))
        }
        Some(Side::Read(state)) => partial_text(&fallback_label, safe_reason(state.missing.as_deref().unwrap_or(missing_fallback))),
        Some(Side::Without(why)) => partial_text(&fallback_label, safe_reason(why)),
        None => partial_text(&fallback_label, reason(NO_NAMES_TABLE)),
    }
}

enum TimelineEntry {
    Command { id: String, start: i32, end: Option<i32>, held_before: bool, unseen: bool, label: TextValue, color_index: u8 },
    Trait { id: String, start: i32, held_before: bool, label: TextValue, gained: bool },
}

impl TimelineEntry {
    fn start(&self) -> i32 {
        match self {
            Self::Command { start, .. } | Self::Trait { start, .. } => *start,
        }
    }

    fn order_key(&self) -> (i32, u8, &str) {
        match self {
            Self::Command { start, id, .. } => (*start, 0, id.as_str()),
            Self::Trait { start, id, .. } => (*start, 1, id.as_str()),
        }
    }
}

#[derive(Default)]
struct Career {
    standing: Option<String>,
    battles: Option<TextValue>,
    training: Option<TextValue>,
}

fn decided_share(won: i64, lost: i64) -> Option<i64> {
    let decided = won + lost;
    (decided > 0).then(|| ((won as f64 / decided as f64) * 100.0).round() as i64)
}

fn career_of(beside: &Beside<'_>, key: &str) -> Career {
    let Some(Side::Read(state)) = beside.of(&LEADER_CAREER) else { return Career::default() };
    if state.missing.is_some() {
        return Career::default();
    }
    let t = &state.table;
    let Some(row) = t.position(&RowKey::from(key)) else { return Career::default() };
    let at = |k: &str| t.column(k).map(|c| t.cell(row, c));
    let number = |k: &str| at(k).and_then(whole_i64);
    let rank = at(RANK.key).and_then(Cell::text).and_then(TextValue::text).map(|r| r.as_str().to_owned());
    let skill = match (number(SKILL.key), number(MAX_SKILL.key)) {
        (Some(s), Some(m)) => Some(format!("\u{2605} {s} / {m}")),
        (Some(s), None) => Some(format!("\u{2605} {s}")),
        (None, _) => None,
    };
    let standing = [rank, skill].into_iter().flatten().collect::<Vec<_>>().join(" \u{00b7} ");
    let battles = match (number(FOUGHT.key), number(WON.key), number(LOST.key)) {
        (Some(f), Some(w), Some(l)) => {
            let rate = decided_share(w, l).map_or_else(|| "no results".to_owned(), |pct| format!("{pct}%"));
            Some(known_text(&format!("{f} fought \u{00b7} {w} won \u{00b7} {l} lost \u{00b7} {} {UNRESOLVED} \u{00b7} {rate}", (f - w - l).max(0))))
        }
        _ => at(FOUGHT.key).and_then(Cell::value).and_then(Value::reason).map(|why| TextValue::NotRecorded(why.clone())),
    };
    let (parent, kind, name, xp, req) = (t.column(PARENT.key), t.column(ROW_KIND.key), t.column(NAME.key), t.column(EXPERIENCE.key), t.column(REQUIRED.key));
    let training: Vec<String> = match (parent, kind, name, xp, req) {
        (Some(parent), Some(kind), Some(name), Some(xp), Some(req)) => (0..t.len())
            .filter(|&r| known_str(t.cell(r, parent)) == Some(key) && known_str(t.cell(r, kind)) == Some(ROW_TRAINING))
            .map(|r| {
                let named = cell_text(t.cell(r, name), UNNAMED_TRAIT).text().map_or_else(|| widget_core::missing::DASH.to_owned(), |n| n.as_str().to_owned());
                match (whole_i64(t.cell(r, xp)), whole_i64(t.cell(r, req))) {
                    (Some(x), Some(q)) if q > 0 => format!("{named} {}%", ((x as f64 / q as f64) * 100.0).floor().min(100.0) as i64),
                    _ => format!("{named} {}", widget_core::missing::DASH),
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    Career { standing: (!standing.is_empty()).then_some(standing), battles, training: (!training.is_empty()).then(|| known_text(&training.join(" \u{00b7} "))) }
}

fn timeline_heading(picked: &views::choices::Picked<'_>, career: &Career) -> (TextValue, Option<widget_core::Art>, Option<TextValue>) {
    let t = &picked.state.table;
    let name = picked.label(&crate::leader_choices::COMMANDER_CHOICES);
    let art = t.column(ART.key).and_then(|c| match t.cell(picked.row, c) {
        Cell::Art(art) => Some(art.clone()),
        _ => None,
    });
    let country = t.column(CHOICE_COUNTRY.key).and_then(|c| t.cell(picked.row, c).text().and_then(TextValue::text).map(|s| s.as_str()));
    let serving = t.column(SERVING.key).and_then(|c| whole_i64(t.cell(picked.row, c))).unwrap_or(0);
    let parts: Vec<&str> = [country, career.standing.as_deref(), (serving == 0).then_some(NOT_SERVING)].into_iter().flatten().collect();
    let sub = (!parts.is_empty()).then(|| known_text(&parts.join(" \u{00b7} ")));
    (name, art, sub)
}

fn project_timeline(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(NOT_HISTORY.to_owned());
    }
    let picked = match views::choices::one_followed(options, beside, &COMMANDER_OPTION)? {
        views::Followed::Row(picked) => picked,
        views::Followed::Absent(why) => {
            let mut b = TimelineBuilder::new(hour, slice.window.first);
            b.empty(Text::new(why.as_str()).map_err(|e| e.to_string())?);
            return b.build().map_err(|e| e.to_string());
        }
    };
    let leader: u64 = picked.key.parse().map_err(|_| format!("Leader key {:?} is not a valid 64-bit reference", picked.key))?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);

    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, hour, &mut gaps));
    let runs: Vec<Run> = replay.shown(first).runs.into_iter().filter(|run| run.lane == leader).collect();
    let names_side = beside.of(&LEADER_COMMAND_NAMES);

    let mut entries: Vec<TimelineEntry> = Vec::with_capacity(runs.len());
    let mut command_index = 0u8;
    for run in runs {
        if run.start > hour {
            continue;
        }
        if let Some(end) = run.end
            && end < first
        {
            continue;
        }
        let start = run.start.max(first);
        if is_trait_key(run.key) {
            if run.start < first {
                continue;
            }
            let token_id = trait_token_of(run.id);
            let class = trait_class_of(run.id);
            let label = lookup_name(names_side, &trait_row_key(token_id), format!("Trait {token_id}"), UNNAMED_TRAIT);
            let id = format!("t:{}:{token_id}:{class}", run.start);
            entries.push(TimelineEntry::Trait { id, start: run.start, held_before: class == GAIN_HELD_BEFORE, label, gained: class != GAIN_HELD_BEFORE });
        } else {
            let formation = run.id as u64;
            let source = command_source_of(run.key);
            let kind = command_kind_of(run.key);
            let fallback = if kind == COMMAND_NAVY { format!("Fleet {formation}") } else { format!("Formation {formation}") };
            let label = lookup_name(names_side, &formation_row_key(source, formation), fallback, UNNAMED_FORMATION);
            let end = run.end.map(|e| e.min(hour).max(start));
            let unseen = end.is_some() && run.unseen;
            let id = format!("c:{source}:{formation}:{}", run.start);
            entries.push(TimelineEntry::Command { id, start, end, held_before: run.held_before, unseen, label, color_index: command_index });
            command_index = command_index.wrapping_add(1);
        }
    }
    entries.sort_by(|a, b| a.order_key().cmp(&b.order_key()));

    let mut b = TimelineBuilder::new(hour, first);
    b.legend(known_text("Command"), Some(Paint::Series(0)))
        .legend(known_text("Gained trait"), Some(Paint::Series(1)))
        .legend(known_text("Held trait"), Some(Paint::Series(2)));
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last.map(|l| l.min(hour).max(g.first.max(first))), g.kind, g.reason);
    }

    let career = career_of(beside, &picked.key);
    let (leader_name, portrait, sub) = timeline_heading(&picked, &career);
    {
        let mut heading = b.heading("leader", leader_name);
        if let Some(art) = portrait {
            heading = heading.icon(art);
        }
        if let Some(sub) = sub {
            heading = heading.sub(sub);
        }
        if let Some(battles) = career.battles {
            heading = heading.outcome(battles);
        }
        let _ = heading;
    }
    let _ = b.lane("command", known_text("Command"));
    let _ = b.lane("traits", known_text("Traits"));
    if let Some(training) = career.training {
        let _ = b.lane(TRAINING_LANE, known_text("Training")).sub(training);
    }
    if entries.is_empty() {
        b.empty(Text::new("No recorded commands or traits for this commander yet.").expect("fixed text"));
    }

    let mut seen_ids = std::collections::HashSet::with_capacity(entries.len());
    for entry in entries {
        let _ = entry.start();
        match entry {
            TimelineEntry::Command { id, start, end, held_before, unseen, label, color_index } => {
                if !seen_ids.insert(id.clone()) {
                    continue;
                }
                let shape_is_event = end.is_some_and(|e| e == start);
                let mut r = if shape_is_event {
                    b.event("command", &id, start)
                } else {
                    b.run("command", &id, start, end)
                };
                r = r
                    .label(label)
                    .since(if held_before { Since::HeldBefore } else { Since::Seen })
                    .until(if unseen { Until::Unseen } else { Until::Seen })
                    .paint(Paint::Series(color_index));
                let _ = r;
            }
            TimelineEntry::Trait { id, start, held_before, label, gained } => {
                if !seen_ids.insert(id.clone()) {
                    continue;
                }
                let _ = b
                    .event("traits", &id, start)
                    .label(label)
                    .since(if held_before { Since::HeldBefore } else { Since::Seen })
                    .until(Until::Seen)
                    .paint(Paint::Series(if gained { 1 } else { 2 }));
            }
        }
    }

    b.build().map_err(|e| e.to_string())
}

fn step_timeline(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let picked = match views::choices::one_followed(options, beside, &COMMANDER_OPTION)? {
        views::Followed::Row(picked) => picked,
        views::Followed::Absent(_) => {
            *model = project_timeline(options, slice, beside, hour)?;
            return Ok(());
        }
    };
    let career = career_of(beside, &picked.key);
    let (leader_name, portrait, sub) = timeline_heading(&picked, &career);
    let same_heading = model.lanes.position(&RowKey::from("leader")).is_some_and(|pos| {
        model.lanes.cell(pos, L::Name.at()) == &Cell::Text(leader_name)
            && model.lanes.cell(pos, L::Icon.at()) == &portrait.map_or(Cell::Empty, Cell::Art)
            && model.lanes.cell(pos, L::Sub.at()) == &sub.map_or(Cell::Empty, Cell::Text)
            && model.lanes.cell(pos, L::Outcome.at()) == &career.battles.map_or(Cell::Empty, Cell::Text)
    }) && model.lanes.position(&RowKey::from(TRAINING_LANE)).map(|pos| model.lanes.cell(pos, L::Sub.at()).clone()) == career.training.map(Cell::Text);
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let quiet = same_heading
        && target >= base
        && !has_open_gap
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.is_empty(),
            Gain::Series(_) | Gain::Log { .. } => false,
        });
    if quiet {
        let delta = TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() };
        return model.apply(&delta).map_err(|e| e.to_string());
    }
    *model = project_timeline(options, slice, beside, target)?;
    Ok(())
}

pub static TIMELINE: View = View {
    kind: "general-career",
    view: "timeline",
    title: "General Career",
    group: "Army",
    label: "Timeline",
    family: Family::Timeline,
    reads: TIMELINE_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Timeline(Stepping { project: project_timeline, step: step_timeline, trailing: |_| None }),
};

pub static DOSSIER: View = View {
    kind: "general-career",
    view: "dossier",
    title: "General Career",
    group: "Army",
    label: "Dossier",
    family: Family::Card,
    reads: DOSSIER_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Card(dossier)),
};
