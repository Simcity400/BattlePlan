use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use dataset::{ART, NAME, State};
use game_model::leader_career::{COMMAND_NAVY, GAIN_HELD_BEFORE, KIND_NAVY, experience_whole};
use views::common::COUNTRY;
use views::{Base, Beside, Choose, Family, Gain, OptionSpec, Options, Population, Program, Read, Side, Slice, Stepping, View};
use widget_models::card::{ArtShape, CardBuilder, CardModel, HeroLook, ItemLook, named};
use widget_data::date::format_day;
use widget_data::model::{Cell, Darkness, Paint, RowKey, Valid};
use widget_data::value::Reason;
use widget_data::{Bound, Fixed, Format, Text, TextValue, Tone, Value};
use widget_models::timeline::{Gap, L, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::leader_career::{
    ATTACK, CATEGORY, COUNTRY as CAREER_COUNTRY, DATE_HOUR, DATE_KIND, DEFENSE, EXPERIENCE, FLAG, FOUGHT, FOURTH, LEADER_CAREER, LEADER_KIND, LOST, MAX_SKILL,
    PARENT, RANK, REQUIRED, ROW_KIND, ROW_TRAINING, ROW_TRAIT, SKILL, THIRD, TRAINING_STATUS, TRAIT_HELD_BEFORE, TRAITS_STATUS, WON,
};
use crate::leader_values::{self, SKILL_VALUES, TRAIT_VALUES};
use crate::leaders::{LEADERS, SKILL_PARENT};
use crate::leader_choices::{COMMANDER_OPTION, COUNTRY as CHOICE_COUNTRY, LEADER_CHOICES, SERVING};
use crate::leader_commands::{
    LEADER_COMMAND_NAMES, LEADER_COMMANDS, command_kind_of, command_source_of, formation_row_key, is_trait_key, trait_class_of, trait_row_key,
    trait_token_of,
};

pub const CHOOSE: &str = "Choose a country, or choose a commander";

const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const NOT_SERVING: &str = "This commander is not serving at this hour";
const MISSING_CAREER: &str = "This commander's career was not read";
const NO_NAMES_TABLE: &str = "Formation and trait names were not read";
const UNNAMED_FORMATION: &str = "The formation's name was not recorded";
const UNNAMED_TRAIT: &str = "The trait's name was not recorded";
pub const BEFORE: &str = "before";
pub const AT_HIGHEST: &str = "At the highest skill";
pub const NEEDED: &str = "Needed";
pub const NEXT_LEVEL: &str = "Next skill level";
pub const UNRESOLVED: &str = "unresolved";
pub const TRAINING_LANE: &str = "training";

const OPTIONS: &[OptionSpec] = &[COUNTRY, COMMANDER_OPTION];
const TIMELINE_OPTIONS: &[OptionSpec] = &[COUNTRY, COMMANDER_OPTION, views::chart::LEGEND, views::chart::HIDDEN];

const DOSSIER_READS: &[Read] = &[
    Read { dataset: &LEADER_CAREER, params: &[] },
    Read { dataset: &LEADER_CHOICES, params: &[] },
    Read { dataset: &LEADERS, params: &[] },
    Read { dataset: &TRAIT_VALUES, params: &[] },
    Read { dataset: &SKILL_VALUES, params: &[] },
    views::series::LABELS,
];

pub const TRAITS_SECTION: &str = "traits";
pub const BADGE_ALPHA_PERMILLE: u32 = 1540;
pub const TRAINING_SECTION: &str = "training";


const TIMELINE_READS: &[Read] = &[
    Read { dataset: &LEADER_COMMANDS, params: &[] },
    Read { dataset: &LEADER_CHOICES, params: &[] },
    Read { dataset: &LEADER_COMMAND_NAMES, params: &[] },
    Read { dataset: &LEADER_CAREER, params: &[] },
    views::series::LABELS,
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

fn read<'a>(beside: &'a Beside<'_>, dataset: &dataset::Descriptor) -> Option<&'a State> {
    match beside.of(dataset) {
        Some(Side::Read(state)) if state.missing.is_none() => Some(state),
        _ => None,
    }
}

fn tone_of(cell: &Cell) -> Tone {
    match known_str(cell) {
        Some("good") => Tone::Positive,
        Some("bad") => Tone::Negative,
        _ => Tone::Default,
    }
}

struct ValueRow {
    label: TextValue,
    value: TextValue,
    tone: Tone,
}

fn value_row(t: &widget_data::model::Table, r: usize, scope: Option<usize>) -> Option<ValueRow> {
    let at = |spec: &dataset::ColumnSpec| t.column(spec.key).map(|c| t.cell(r, c));
    let name = at(&dataset::modifier_values::NAME).and_then(Cell::text).cloned()?;
    let label = match (scope.map(|c| t.cell(r, c)).and_then(known_str), name.text()) {
        (Some(scope), Some(name)) => known_text(&format!("{scope}: {}", name.as_str())),
        _ => name,
    };
    let tone = at(&dataset::modifier_values::TONE).map_or(Tone::Default, tone_of);
    match at(&dataset::modifier_values::TEXT).and_then(Cell::text).cloned() {
        Some(TextValue::NotApplicable(_)) | None => {
            let line = label.text().map(|t| t.as_str().to_owned());
            match line.as_deref().and_then(|line| line.rsplit_once(": ")) {
                Some((name, value)) => Some(ValueRow { label: known_text(name), value: known_text(value), tone }),
                None => Some(ValueRow { label, value: TextValue::NotApplicable(reason(WRITTEN_IN_LINE)), tone }),
            }
        }
        Some(value) => Some(ValueRow { label, value, tone }),
    }
}

const WRITTEN_IN_LINE: &str = "The game writes this value into the line";

const SHOWN_GROUPS: [&str; 6] = [leader_values::GROUP_SKILL, leader_values::GROUP_MODIFIER, leader_values::GROUP_NON_SHARED, leader_values::GROUP_TERRAIN, leader_values::GROUP_SUB_UNIT, leader_values::GROUP_PROXIMITY];

fn trait_values(traits: Option<&State>, art: Option<&widget_data::Art>, name: &TextValue, category: Option<i64>) -> Vec<ValueRow> {
    let Some(t) = traits.map(|s| &s.table) else { return Vec::new() };
    let (Some(kind_c), Some(token_c), Some(art_c), Some(name_c), Some(parent_c), Some(group_c)) =
        (t.column(leader_values::ROW_KIND.key), t.column(leader_values::TRAIT.key), t.column(leader_values::ART.key), t.column(leader_values::NAME.key), t.column(leader_values::PARENT.key), t.column(leader_values::GROUP.key))
    else {
        return Vec::new();
    };
    let found = (0..t.len()).find(|&r| known_str(t.cell(r, kind_c)) == Some(leader_values::ROW_TRAIT) && (art.is_some_and(|a| t.cell(r, art_c).art() == Some(a)) || (t.cell(r, name_c) == &Cell::Text(name.clone()) && name.text().is_some())));
    let Some(token) = found.and_then(|r| known_str(t.cell(r, token_c))) else { return Vec::new() };
    let own = match category {
        Some(0) => Some(leader_values::GROUP_FIELD_MARSHAL),
        Some(1) => Some(leader_values::GROUP_CORPS_COMMANDER),
        _ => None,
    };
    let scope = t.column(leader_values::SCOPE.key);
    let mut rows: Vec<(i64, ValueRow)> = (0..t.len())
        .filter(|&r| known_str(t.cell(r, parent_c)) == Some(token))
        .filter(|&r| known_str(t.cell(r, group_c)).is_some_and(|g| SHOWN_GROUPS.contains(&g) || Some(g) == own))
        .filter_map(|r| Some((t.column(leader_values::ORDER.key).and_then(|c| whole_i64(t.cell(r, c))).unwrap_or(i64::MAX), value_row(t, r, scope)?)))
        .collect();
    rows.sort_by_key(|(order, _)| *order);
    rows.into_iter().map(|(_, row)| row).collect()
}

fn skill_values(skills: Option<&State>, category: Option<i64>, skill: &str, level: Option<i64>) -> Vec<ValueRow> {
    let (Some(t), Some(category), Some(level)) = (skills.map(|s| &s.table), category, level) else { return Vec::new() };
    let prefix = format!("{category}/{skill}/{level}/");
    let mut rows: Vec<(i64, ValueRow)> = (0..t.len())
        .filter(|&r| t.rows()[r].key.as_str().starts_with(&prefix))
        .filter_map(|r| Some((t.column(leader_values::ORDER.key).and_then(|c| whole_i64(t.cell(r, c))).unwrap_or(i64::MAX), value_row(t, r, None)?)))
        .collect();
    rows.sort_by_key(|(order, _)| *order);
    rows.into_iter().map(|(_, row)| row).collect()
}

fn skill_sprite(leaders: Option<&State>, at: usize) -> Option<widget_data::Art> {
    let t = &leaders?.table;
    let row = t.position(&RowKey::new(format!("{SKILL_PARENT}/{at}")))?;
    match t.cell(row, t.column(ART.key)?) {
        Cell::Art(art) => Some(art.clone()),
        _ => None,
    }
}

fn country_name(labels: Option<&State>, tag: &str) -> Option<String> {
    let t = &labels?.table;
    let row = dataset::rows::holder(t, tag).ok().flatten()?;
    t.cell(row, t.column(NAME.key)?).text().and_then(TextValue::text).map(|name| name.as_str().to_owned())
}

fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (k, ch) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 { format!("{}{out}", widget_data::format::MINUS) } else { out }
}

fn dossier(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    let picked = match views::choices::one_followed(options, beside, &COMMANDER_OPTION)? {
        views::Followed::Row(picked) => picked,
        views::Followed::Absent(why) => return Err(views::choices::not_here(&COMMANDER_OPTION, &why)),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let at = |k: &str| t.column(k).ok_or_else(|| MISSING_CAREER.to_owned());
    let (parent_c, kind_c, name_c, art_c, rank_c, flag_c, lkind_c, skill_c, max_skill_c) =
        (at(PARENT.key).map_err(views::not_recorded)?, at(ROW_KIND.key).map_err(views::not_recorded)?, at(NAME.key).map_err(views::not_recorded)?, at(ART.key).map_err(views::not_recorded)?, at(RANK.key).map_err(views::not_recorded)?, at(FLAG.key).map_err(views::not_recorded)?, at(LEADER_KIND.key).map_err(views::not_recorded)?, at(SKILL.key).map_err(views::not_recorded)?, at(MAX_SKILL.key).map_err(views::not_recorded)?);
    let (attack_c, defense_c, third_c, fourth_c, xp_c, req_c, fought_c, won_c, lost_c) =
        (at(ATTACK.key).map_err(views::not_recorded)?, at(DEFENSE.key).map_err(views::not_recorded)?, at(THIRD.key).map_err(views::not_recorded)?, at(FOURTH.key).map_err(views::not_recorded)?, at(EXPERIENCE.key).map_err(views::not_recorded)?, at(REQUIRED.key).map_err(views::not_recorded)?, at(FOUGHT.key).map_err(views::not_recorded)?, at(WON.key).map_err(views::not_recorded)?, at(LOST.key).map_err(views::not_recorded)?);
    let (dkind_c, dhour_c, traits_status_c, training_status_c) = (at(DATE_KIND.key).map_err(views::not_recorded)?, at(DATE_HOUR.key).map_err(views::not_recorded)?, at(TRAITS_STATUS.key).map_err(views::not_recorded)?, at(TRAINING_STATUS.key).map_err(views::not_recorded)?);
    let Some(row) = t.position(&RowKey::from(picked.key.as_str())) else {
        return Err(views::choices::not_here(&COMMANDER_OPTION, NOT_SERVING));
    };
    let (leaders, trait_table, skill_table, labels) = (read(beside, &LEADERS), read(beside, &TRAIT_VALUES), read(beside, &SKILL_VALUES), read(beside, views::series::LABELS.dataset));
    let category = t.column(CATEGORY.key).and_then(|c| whole_i64(t.cell(row, c)));
    let is_navy = whole_i64(t.cell(row, lkind_c)) == Some(i64::from(KIND_NAVY));
    let skills: [(&str, &str, &str, usize); 4] = if is_navy {
        [("attack", "Attack", "attack", attack_c), ("defense", "Defense", "defense", defense_c), ("third", "Maneuvering", "maneuvering", third_c), ("fourth", "Coordination", "coordination", fourth_c)]
    } else {
        [("attack", "Attack", "attack", attack_c), ("defense", "Defense", "defense", defense_c), ("third", "Planning", "planning", third_c), ("fourth", "Logistics", "logistics", fourth_c)]
    };

    let mut b = CardBuilder::new(hour, "Experience", Format::Integer);
    b.art_shape(ArtShape::Square).strong_titles().meter_figure(widget_models::meter::Figure::OfMax);

    let rank = cell_text(t.cell(row, rank_c), "Commander rank was not recorded");
    let tag = t.column(CAREER_COUNTRY.key).and_then(|c| known_str(t.cell(row, c)));
    let country = tag.and_then(|tag| country_name(labels, tag));
    let sub = match (rank.text(), country) {
        (Some(rank), Some(country)) => known_text(&format!("{}{}{country}", rank.as_str(), widget_models::card::SUB_JOIN)),
        (Some(rank), None) => known_text(rank.as_str()),
        (None, _) => rank,
    };
    let battles = match (whole_i64(t.cell(row, fought_c)), whole_i64(t.cell(row, won_c)), whole_i64(t.cell(row, lost_c))) {
        (Some(f), Some(w), Some(l)) => known_text(&format!("{} Battles{j}{} Won{j}{} Lost", grouped(f), grouped(w), grouped(l), j = widget_models::card::SUB_JOIN)),
        _ => TextValue::NotRecorded(cell_value(t.cell(row, fought_c), "Battle counts were not recorded").reason().cloned().unwrap_or_else(|| reason("Battle counts were not recorded"))),
    };
    let xp = xp_whole_value(&cell_value(t.cell(row, xp_c), "Commander experience was not recorded"));
    let req = xp_whole_value(&cell_value(t.cell(row, req_c), "Experience needed for the next skill level was not recorded"));
    let skill = whole_i64(t.cell(row, skill_c));
    let max_skill = whole_i64(t.cell(row, max_skill_c));
    let top = matches!((skill, max_skill), (Some(s), Some(m)) if s >= m);
    {
        let (value, max) = if top && xp.measured().is_some() { (xp.clone(), xp.clone()) } else { (xp.clone(), req.clone()) };
        let mut profile = b.profile(cell_text(t.cell(row, name_c), "Commander name was not recorded")).sub(sub).line(battles).meter("Experience", value, max);
        if let Cell::Art(portrait) = t.cell(row, art_c) {
            profile = profile.art(portrait.clone());
        }
        if let Cell::Art(flag) = t.cell(row, flag_c) {
            profile = profile.sub_flag(flag.clone());
        }
        let _ = profile;
    }

    let experience_text = match (xp.measured().and_then(|f| i64::try_from(f.trunc()).ok()), req.measured().and_then(|f| i64::try_from(f.trunc()).ok())) {
        (Some(x), Some(r)) => known_text(&format!("{} / {}", grouped(x), grouped(r))),
        (Some(x), None) => known_text(&grouped(x)),
        _ => TextValue::NotRecorded(xp.reason().cloned().unwrap_or_else(|| reason("Commander experience was not recorded"))),
    };
    {
        let mut badge = b.hero("skill", "Skill", Format::Integer, cell_value(t.cell(row, skill_c), "Commander skill was not recorded")).look(HeroLook::Badge);
        if let Some(art) = skill_sprite(leaders, 0) {
            badge = badge.art(dataset::art::badge(&dataset::art::alpha(BADGE_ALPHA_PERMILLE, &art)));
        }
        let maximum = max_skill.map_or_else(|| TextValue::NotRecorded(reason("The maximum skill was not recorded")), |m| known_text(&m.to_string()));
        let _ = badge.tip_row(named("Maximum"), maximum, Tone::Default).tip_row(named("Experience"), experience_text, Tone::Default);
    }
    for (n, &(key, label, table_key, column)) in skills.iter().enumerate() {
        let value = cell_value(t.cell(row, column), "Skill component was not recorded");
        let level = whole_i64(t.cell(row, column));
        let mut hero = b.hero(key, label, Format::Integer, value).look(HeroLook::Skill);
        if let Some(art) = skill_sprite(leaders, n + 1) {
            hero = hero.art(art);
        }
        for v in skill_values(skill_table, category, table_key, level) {
            hero = hero.tip_row(v.label, v.value, v.tone);
        }
        let _ = hero;
    }


    let mut held = Vec::new();
    let mut training = Vec::new();
    for r in 0..t.len() {
        if known_str(t.cell(r, parent_c)) != Some(picked.key.as_str()) {
            continue;
        }
        match known_str(t.cell(r, kind_c)) {
            Some(ROW_TRAIT) => held.push(r),
            Some(ROW_TRAINING) => training.push(r),
            _ => {}
        }
    }
    match t.cell(row, traits_status_c) {
        Cell::Text(TextValue::NotRecorded(why)) => {
            b.section(TRAITS_SECTION, named("Traits"));
            b.list("traits-unread", None, Vec::new(), TextValue::NotRecorded(why.clone()));
        }
        _ if held.is_empty() => {}
        _ => {
            b.section(TRAITS_SECTION, named("Traits")).tally(known_text(&held.len().to_string()));
            for r in held {
                let name = cell_text(t.cell(r, name_c), UNNAMED_TRAIT);
                let art = t.cell(r, art_c).art().cloned();
                let gained = match whole_i64(t.cell(r, dhour_c)).and_then(|h| i32::try_from(h).ok()) {
                    Some(h) if known_str(t.cell(r, dkind_c)) == Some(TRAIT_HELD_BEFORE) => known_text(&format!("Held By {}", format_day(h))),
                    Some(h) => known_text(&format!("Gained {}", format_day(h))),
                    None => TextValue::NotRecorded(t.cell(r, dhour_c).value().and_then(Value::reason).cloned().unwrap_or_else(|| reason("The trait's date was not recorded"))),
                };
                let values = trait_values(trait_table, art.as_ref(), &name, category);
                let mut item = b.item(t.rows()[r].key.as_str(), name).look(ItemLook::Tile).sub(gained);
                if let Some(art) = art {
                    item = item.art(art);
                }
                for v in values {
                    item = item.tip_row(v.label, v.value, v.tone);
                }
                let _ = item;
            }
        }
    }
    match t.cell(row, training_status_c) {
        Cell::Text(TextValue::NotRecorded(why)) => {
            b.section(TRAINING_SECTION, named("Trait Experience"));
            b.list("training-unread", None, Vec::new(), TextValue::NotRecorded(why.clone()));
        }
        _ if training.is_empty() => {}
        _ => {
            b.section(TRAINING_SECTION, named("Trait Experience")).tally(known_text(&training.len().to_string()));
            for r in training {
                let name = cell_text(t.cell(r, name_c), UNNAMED_TRAIT);
                let art = t.cell(r, art_c).art().cloned();
                let txp = xp_whole_value(&cell_value(t.cell(r, xp_c), "Training experience was not recorded"));
                let treq = xp_whole_value(&cell_value(t.cell(r, req_c), "Required trait experience was not recorded"));
                let values = trait_values(trait_table, art.as_ref(), &name, category);
                let mut item = b.item(t.rows()[r].key.as_str(), name).meter(txp, treq);
                if let Some(art) = art {
                    item = item.art(art);
                }
                for v in values {
                    item = item.tip_row(v.label, v.value, v.tone);
                }
                let _ = item;
            }
        }
    }
    b.build().map_err(views::not_built)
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
    Command { id: String, start: i32, end: Option<i32>, held_before: bool, unseen: bool, label: TextValue },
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
    training: Vec<(TextValue, TextValue)>,
}

fn training_key(at: usize) -> String {
    format!("{TRAINING_LANE}:{at}")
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
    let training: Vec<(TextValue, TextValue)> = match (parent, kind, name, xp, req) {
        (Some(parent), Some(kind), Some(name), Some(xp), Some(req)) => (0..t.len())
            .filter(|&r| known_str(t.cell(r, parent)) == Some(key) && known_str(t.cell(r, kind)) == Some(ROW_TRAINING))
            .map(|r| {
                let progress = match (whole_i64(t.cell(r, xp)), whole_i64(t.cell(r, req))) {
                    (Some(x), Some(q)) if q > 0 => known_text(&format!("{}%", ((x as f64 / q as f64) * 100.0).floor().min(100.0) as i64)),
                    _ => TextValue::NotRecorded(dataset::rows::reason("Training experience was not recorded")),
                };
                (cell_text(t.cell(r, name), UNNAMED_TRAIT), progress)
            })
            .collect(),
        _ => Vec::new(),
    };
    Career { standing: (!standing.is_empty()).then_some(standing), battles, training }
}

fn timeline_heading(picked: &views::choices::Picked<'_>, career: &Career, labels: Option<&State>) -> (TextValue, Option<widget_data::Art>, Option<TextValue>) {
    let t = &picked.state.table;
    let name = picked.label(&crate::leader_choices::COMMANDER_CHOICES);
    let art = t.column(ART.key).and_then(|c| match t.cell(picked.row, c) {
        Cell::Art(art) => Some(art.clone()),
        _ => None,
    });
    let tag = t.column(CHOICE_COUNTRY.key).and_then(|c| t.cell(picked.row, c).text().and_then(TextValue::text).map(|s| s.as_str()));
    let country = tag.and_then(|tag| country_name(labels, tag));
    let serving = t.column(SERVING.key).and_then(|c| whole_i64(t.cell(picked.row, c))).unwrap_or(0);
    let parts: Vec<&str> = [country.as_deref(), career.standing.as_deref(), (serving == 0).then_some(NOT_SERVING)].into_iter().flatten().collect();
    let sub = (!parts.is_empty()).then(|| known_text(&parts.join(" \u{00b7} ")));
    (name, art, sub)
}

fn project_timeline(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let picked = match views::choices::one_followed(options, beside, &COMMANDER_OPTION)? {
        views::Followed::Row(picked) => picked,
        views::Followed::Absent(why) => return Err(views::choices::not_here(&COMMANDER_OPTION, &why)),
    };
    let leader: u64 = picked.key.parse().map_err(|_| format!("Leader key {:?} is not a valid 64-bit reference", picked.key)).map_err(views::not_recorded)?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);

    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, hour, &mut gaps));
    let runs: Vec<Run> = replay.shown(first).runs.into_iter().filter(|run| run.lane == leader).collect();
    let names_side = beside.of(&LEADER_COMMAND_NAMES);

    let mut entries: Vec<TimelineEntry> = Vec::with_capacity(runs.len());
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
            entries.push(TimelineEntry::Command { id, start, end, held_before: run.held_before, unseen, label });
        }
    }
    entries.sort_by(|a, b| a.order_key().cmp(&b.order_key()));

    let mut b = TimelineBuilder::new(hour, first);
    b.placed(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    b.legend(known_text("Command"), Some(Paint::Series(0)))
        .legend(known_text("Gained Trait"), Some(Paint::Series(1)))
        .legend(known_text("Held Trait"), Some(Paint::Series(2)));
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last.map(|l| l.min(hour).max(g.first.max(first))), g.kind, g.reason);
    }

    let career = career_of(beside, &picked.key);
    let (leader_name, portrait, sub) = timeline_heading(&picked, &career, read(beside, views::series::LABELS.dataset));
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
    if !career.training.is_empty() {
        let _ = b.group(TRAINING_LANE, known_text("Training")).opens(false);
        for (at, (name, progress)) in career.training.iter().enumerate() {
            let _ = b.lane(&training_key(at), name.clone()).note(progress.clone()).within(TRAINING_LANE);
        }
    }
    if entries.is_empty() {
        b.empty(Text::new("No Commands Or Traits Yet").expect("fixed text"));
    }

    let mut seen_ids = std::collections::HashSet::with_capacity(entries.len());
    for entry in entries {
        let _ = entry.start();
        match entry {
            TimelineEntry::Command { id, start, end, held_before, unseen, label } => {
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
                    .paint(Paint::Series(0));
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

    b.build().map_err(views::not_built)
}

fn step_timeline(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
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
    let (leader_name, portrait, sub) = timeline_heading(&picked, &career, read(beside, views::series::LABELS.dataset));
    let same_heading = model.lanes.position(&RowKey::from("leader")).is_some_and(|pos| {
        model.lanes.cell(pos, L::Name.at()) == &Cell::Text(leader_name)
            && model.lanes.cell(pos, L::Icon.at()) == &portrait.map_or(Cell::Empty, Cell::Art)
            && model.lanes.cell(pos, L::Sub.at()) == &sub.map_or(Cell::Empty, Cell::Text)
            && model.lanes.cell(pos, L::Outcome.at()) == &career.battles.map_or(Cell::Empty, Cell::Text)
    }) && career.training.iter().enumerate().all(|(at, (name, progress))| {
        model.lanes.position(&RowKey::from(training_key(at).as_str())).is_some_and(|pos| model.lanes.cell(pos, L::Name.at()) == &Cell::Text(name.clone()) && model.lanes.cell(pos, L::Note.at()) == &Cell::Text(progress.clone()))
    }) && model.lanes.position(&RowKey::from(training_key(career.training.len()).as_str())).is_none();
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
        return model.apply(&delta).map_err(views::not_built);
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
    options: TIMELINE_OPTIONS,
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
