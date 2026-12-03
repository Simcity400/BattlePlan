use std::sync::Arc;

use dataset::rows::reason;
use dataset::stream_replay::{HistoryReplay, Run};
use dataset::{ART, NAME, State};
use game_model::calendar::game_date;
use game_model::leader_career::{
    COMMAND_ARMY_GROUP, COMMAND_NAVY, KIND_NAVY, LeaderRank, experience_points_text, experience_progress, experience_whole, leader_rank_cmp,
};
use views::{Base, Gain, Slice};
use widget_core::date::format_day;
use widget_core::model::{Cell, RowKey};
use widget_core::value::Reason;
use widget_core::{Art, Bound, Text, TextValue, Value};

use crate::leader_career::{
    ATTACK, COUNTRY as CAREER_COUNTRY, DATE_HOUR, DATE_KIND, DEFENSE, EXPERIENCE, FLAG, FOUGHT, FOURTH, LEADER_KIND, LOST, MAX_SKILL, PARENT, RANK,
    REQUIRED, ROW_KIND, ROW_TRAINING, ROW_TRAIT, SERVICE_BEFORE, SERVICE_SINCE, SKILL, THIRD, TRAINING_STATUS, TRAIT_GAINED, TRAIT_HELD_BEFORE,
    TRAITS_STATUS, WON,
};
use crate::leader_choices::{
    COMPONENTS_SUM, COUNTRY as CHOICE_COUNTRY, FOUGHT as CHOICE_FOUGHT, KIND as CHOICE_KIND, SERVING, SKILL as CHOICE_SKILL, WON as CHOICE_WON,
};
use crate::leader_commands::{command_kind_of, command_source_of, formation_row_key, is_trait_key};

pub const DETAIL: &str = "leaders:dossier";

pub const INVALID_REFERENCE: &str = "That item names no recorded commander.";
pub const NOT_SERVING: &str = "This commander is not serving at this hour";
pub const MISSING_CAREER_COLUMN: &str = "land.leader-career is missing a required column";
pub const PORTRAIT_NOT_RECORDED: &str = "Portrait not recorded";
pub const ASSIGNMENTS_NOT_READ: &str = "Commander assignments (land.leader-commands) were not read";
pub const ASSIGNMENTS_NOT_HISTORY: &str = "Commander assignments were not read as a history stream";
pub const COMMAND_NAMES_NOT_READ: &str = "Formation names (land.leader-command-names) were not read";
pub const UNNAMED_FORMATION: &str = "The formation's name was not recorded";
pub const UNNAMED_TRAIT: &str = "The trait's name was not recorded";
pub const UNREASONED: &str = "The recording gives no reason.";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SkillComponent {
    pub label: &'static str,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ServiceStartRead {
    Since(i32),
    Before(i32),
    Unknown(Reason),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CombatRecordRead {
    pub fought: Value,
    pub won: Value,
    pub lost: Value,
    pub unresolved: Option<i64>,
    pub win_share: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExperienceRead {
    pub raw: Value,
    pub required_raw: Value,
    pub whole: Option<i64>,
    pub required_whole: Option<i64>,
    pub exact_text: Option<String>,
    pub required_exact_text: Option<String>,
    pub progress: Option<f64>,
    pub at_max: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssignmentEntry {
    pub formation: u64,
    pub kind: u8,
    pub kind_label: &'static str,
    pub name: TextValue,
    pub start: i32,
    pub end: Option<i32>,
    pub held_before: bool,
    pub unseen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssignmentsRead {
    pub current_missing: Option<Reason>,
    pub current: Vec<AssignmentEntry>,
    pub past: Vec<AssignmentEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TraitDateRead {
    HeldBefore(i32),
    Gained(i32),
    FirstObserved(i32),
    NotRecorded(Reason),
}

impl TraitDateRead {
    pub fn short_label(&self) -> String {
        match self {
            Self::HeldBefore(hour) => {
                let shown = game_date(*hour).map_or_else(|| format_day(*hour), |d| d.year.to_string());
                format!("before {shown}")
            }
            Self::Gained(hour) | Self::FirstObserved(hour) => {
                game_date(*hour).map_or_else(|| format_day(*hour), |d| d.year.to_string())
            }
            Self::NotRecorded(_) => "date not recorded".to_owned(),
        }
    }

    pub fn detail_label(&self) -> String {
        match self {
            Self::HeldBefore(hour) => format!("Held before {}", format_day(*hour)),
            Self::Gained(hour) => format!("Gained {}", format_day(*hour)),
            Self::FirstObserved(hour) => format!("First observed {}", format_day(*hour)),
            Self::NotRecorded(why) => why.as_str().to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeldTraitEntry {
    pub name: TextValue,
    pub art: Option<Art>,
    pub date: TraitDateRead,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TraitsRead {
    Available(Vec<HeldTraitEntry>),
    Missing(Reason),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrainingTraitEntry {
    pub key: String,
    pub name: TextValue,
    pub experience: ExperienceRead,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrainingRead {
    Available(Vec<TrainingTraitEntry>),
    Missing(Reason),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommanderChoice {
    pub reference: String,
    pub name: TextValue,
    pub country: Option<String>,
    pub kind: u8,
    pub serving: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommanderDossier {
    pub reference: String,
    pub hour: i32,
    pub serving: bool,
    pub status: Option<String>,
    pub name: TextValue,
    pub portrait: Option<Art>,
    pub portrait_missing: Option<Reason>,
    pub rank: TextValue,
    pub country: TextValue,
    pub flag: Option<Art>,
    pub kind: Option<u8>,
    pub skill: Value,
    pub max_skill: Value,
    pub components: [SkillComponent; 4],
    pub service_start: ServiceStartRead,
    pub combat: CombatRecordRead,
    pub experience: ExperienceRead,
    pub assignments: AssignmentsRead,
    pub traits: TraitsRead,
    pub training: TrainingRead,
    pub choices: Vec<CommanderChoice>,
}

impl CommanderDossier {
    pub fn wanted_art(&self) -> Vec<Arc<str>> {
        let mut out = Vec::new();
        let mut push = |art: &Art| {
            if art.why_missing().is_none() && !out.contains(&art.handle) {
                out.push(Arc::clone(&art.handle));
            }
        };
        if let Some(portrait) = &self.portrait {
            push(portrait);
        }
        if let Some(flag) = &self.flag {
            push(flag);
        }
        if let TraitsRead::Available(traits) = &self.traits {
            for item in traits {
                if let Some(art) = &item.art {
                    push(art);
                }
            }
        }
        out
    }

    pub fn adjacent(&self, delta: isize) -> Option<&str> {
        if self.choices.len() <= 1 {
            return None;
        }
        let current = self.choices.iter().position(|c| c.reference == self.reference)?;
        let len = self.choices.len() as isize;
        let next = ((current as isize + delta).rem_euclid(len)) as usize;
        (next != current).then(|| self.choices[next].reference.as_str())
    }
}

fn safe_reason(text: &str) -> Reason {
    reason(if text.trim().is_empty() { UNREASONED } else { text })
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

fn raw_i64(value: &Value) -> Option<i64> {
    value.measured().and_then(|f| i64::try_from(f.trunc()).ok())
}

fn base_tag(text: &str) -> &str {
    text.split_once('#').map_or(text, |(tag, _)| tag)
}

fn component_labels(kind: Option<u8>) -> [&'static str; 4] {
    if kind == Some(KIND_NAVY) {
        ["Attack", "Defense", "Maneuvering", "Coordination"]
    } else {
        ["Attack", "Defense", "Planning", "Logistics"]
    }
}

fn command_kind_label(kind: u8) -> &'static str {
    match kind {
        COMMAND_ARMY_GROUP => "Army group",
        COMMAND_NAVY => "Fleet",
        _ => "Army",
    }
}

fn read_experience(raw: Value, required_raw: Value) -> ExperienceRead {
    let whole_raw = raw_i64(&raw);
    let req_raw = raw_i64(&required_raw);
    let at_max = matches!(required_raw, Value::NotApplicable(_));
    let progress = match (whole_raw, req_raw, at_max) {
        (Some(_), _, true) => Some(1.0),
        (Some(cur), Some(req), false) => Some(experience_progress(cur, req)),
        _ => None,
    };
    ExperienceRead {
        raw,
        required_raw,
        whole: whole_raw.map(experience_whole),
        required_whole: req_raw.map(experience_whole),
        exact_text: whole_raw.map(experience_points_text),
        required_exact_text: req_raw.map(experience_points_text),
        progress,
        at_max,
    }
}

fn read_combat(fought: Value, won: Value, lost: Value) -> CombatRecordRead {
    let (unresolved, win_share) = match (raw_i64(&fought), raw_i64(&won), raw_i64(&lost)) {
        (Some(f), Some(w), Some(l)) => {
            let decided = w.saturating_add(l);
            let share = (decided > 0).then(|| (w as f64 / decided as f64).clamp(0.0, 1.0));
            (Some(f.saturating_sub(decided).max(0)), share)
        }
        _ => (None, None),
    };
    CombatRecordRead { fought, won, lost, unresolved, win_share }
}

fn lookup_formation_name(command_names: Option<Result<&State, &str>>, key: &str, fallback_label: String) -> TextValue {
    match command_names {
        Some(Ok(state)) if state.missing.is_none() => {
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
            partial_text(&fallback_label, reason(UNNAMED_FORMATION))
        }
        Some(Ok(state)) => partial_text(&fallback_label, safe_reason(state.missing.as_deref().unwrap_or(UNNAMED_FORMATION))),
        Some(Err(why)) => partial_text(&fallback_label, safe_reason(why)),
        None => partial_text(&fallback_label, reason(COMMAND_NAMES_NOT_READ)),
    }
}

fn read_assignments(leader: u64, hour: i32, commands: Option<Result<&Slice, &str>>, command_names: Option<Result<&State, &str>>) -> AssignmentsRead {
    let slice = match commands {
        Some(Ok(slice)) => slice,
        Some(Err(why)) => return AssignmentsRead { current_missing: Some(safe_reason(why)), current: Vec::new(), past: Vec::new() },
        None => return AssignmentsRead { current_missing: Some(reason(ASSIGNMENTS_NOT_READ)), current: Vec::new(), past: Vec::new() },
    };
    if !matches!(slice.window.base, Base::History { .. }) {
        return AssignmentsRead { current_missing: Some(reason(ASSIGNMENTS_NOT_HISTORY)), current: Vec::new(), past: Vec::new() };
    }
    let first = slice.window.first;
    let through = hour.min(slice.through).max(first);
    let mut replay = HistoryReplay::default();
    slice.window.gains(None, through, |gains| {
        for (h, gain) in gains {
            if *h > through {
                continue;
            }
            if let Gain::History { hour: gh, records } = gain {
                let _ = replay.hour(*gh, records);
            }
        }
    });
    let shown = replay.shown(first);
    let current_missing = shown.dark.as_ref().map(|dark| safe_reason(dark.reason()));
    let mut current = Vec::new();
    let mut past = Vec::new();
    for run in shown.runs.into_iter().filter(|run: &Run| run.lane == leader && !is_trait_key(run.key) && run.start <= through) {
        let formation = run.id as u64;
        let source = command_source_of(run.key);
        let kind = command_kind_of(run.key);
        let fallback = if kind == COMMAND_NAVY { format!("Fleet {formation}") } else { format!("Formation {formation}") };
        let name = lookup_formation_name(command_names, &formation_row_key(source, formation), fallback);
        let entry = AssignmentEntry {
            formation,
            kind,
            kind_label: command_kind_label(kind),
            name,
            start: run.start,
            end: run.end,
            held_before: run.held_before,
            unseen: run.end.is_some() && run.unseen,
        };
        if entry.end.is_none() && current_missing.is_none() {
            current.push(entry);
        } else {
            past.push(entry);
        }
    }
    past.sort_by(|a, b| b.end.unwrap_or(b.start).cmp(&a.end.unwrap_or(a.start)).then_with(|| b.start.cmp(&a.start)));
    AssignmentsRead { current_missing, current, past }
}

struct RememberedChoice {
    name: TextValue,
    portrait: Option<Art>,
    country: TextValue,
    kind: Option<u8>,
}

fn read_choices(reference: &str, choices_in: Option<Result<&State, &str>>) -> (Option<RememberedChoice>, Vec<CommanderChoice>) {
    let Some(Ok(state)) = choices_in else {
        return (None, Vec::new());
    };
    if state.missing.is_some() {
        return (None, Vec::new());
    }
    let t = &state.table;
    let (Some(name_c), Some(art_c), Some(country_c), Some(kind_c), Some(serving_c), Some(skill_c), Some(won_c), Some(fought_c), Some(sum_c)) = (
        t.column(NAME.key),
        t.column(ART.key),
        t.column(CHOICE_COUNTRY.key),
        t.column(CHOICE_KIND.key),
        t.column(SERVING.key),
        t.column(CHOICE_SKILL.key),
        t.column(CHOICE_WON.key),
        t.column(CHOICE_FOUGHT.key),
        t.column(COMPONENTS_SUM.key),
    ) else {
        return (None, Vec::new());
    };

    let mut remembered = None;
    let mut ranked: Vec<(bool, Option<i32>, u64, u64, i64, Option<String>, u64, CommanderChoice)> = Vec::with_capacity(t.len());
    for row in 0..t.len() {
        let key = t.rows()[row].key.as_str();
        let Ok(handle) = key.parse::<u64>() else { continue };
        let name = cell_text(t.cell(row, name_c), "Commander name was not recorded");
        let portrait = match t.cell(row, art_c) {
            Cell::Art(art) => Some(art.clone()),
            _ => None,
        };
        let country_tv = cell_text(t.cell(row, country_c), "Country was not recorded");
        let country_tag = country_tv.text().map(|s| base_tag(s.as_str()).to_owned());
        let kind = whole_i64(t.cell(row, kind_c)).and_then(|v| u8::try_from(v).ok()).unwrap_or(0);
        let serving = whole_i64(t.cell(row, serving_c)).unwrap_or(0) != 0;
        if key == reference {
            remembered = Some(RememberedChoice {
                name: name.clone(),
                portrait,
                country: country_tv,
                kind: (kind != 0).then_some(kind),
            });
        }
        let skill = whole_i64(t.cell(row, skill_c)).and_then(|v| i32::try_from(v).ok());
        let won = whole_i64(t.cell(row, won_c)).and_then(|v| u64::try_from(v).ok()).unwrap_or(0);
        let fought = whole_i64(t.cell(row, fought_c)).and_then(|v| u64::try_from(v).ok()).unwrap_or(0);
        let comp = whole_i64(t.cell(row, sum_c)).unwrap_or(0);
        let name_owned = name.text().map(|s| s.as_str().to_owned());
        ranked.push((
            serving,
            skill,
            won,
            fought,
            comp,
            name_owned,
            handle,
            CommanderChoice { reference: key.to_owned(), name, country: country_tag, kind, serving },
        ));
    }
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0).then_with(|| {
            let ra = LeaderRank { skill: a.1, won: a.2, fought: a.3, components_sum: a.4, name: a.5.as_deref(), handle: a.6 };
            let rb = LeaderRank { skill: b.1, won: b.2, fought: b.3, components_sum: b.4, name: b.5.as_deref(), handle: b.6 };
            leader_rank_cmp(ra, rb)
        })
    });
    let current_country = remembered.as_ref().and_then(|r| r.country.text()).map(|t| base_tag(t.as_str()).to_owned());
    let current_kind = remembered.as_ref().and_then(|r| r.kind);
    let mut filtered: Vec<CommanderChoice> = ranked
        .iter()
        .filter(|item| {
            current_country.as_ref().is_none_or(|c| item.7.country.as_ref() == Some(c))
                && current_kind.is_none_or(|k| item.7.kind == k)
        })
        .map(|item| item.7.clone())
        .collect();
    if filtered.len() <= 1 {
        filtered = ranked.into_iter().map(|item| item.7).collect();
    }
    (remembered, filtered)
}

fn empty_dossier(
    reference: &str,
    hour: i32,
    status: String,
    remembered: Option<RememberedChoice>,
    assignments: AssignmentsRead,
    choices: Vec<CommanderChoice>,
) -> CommanderDossier {
    let why = safe_reason(&status);
    let (name, portrait, country, kind) = match remembered {
        Some(r) => (r.name, r.portrait, r.country, r.kind),
        None => (
            TextValue::NotRecorded(why.clone()),
            None,
            TextValue::NotRecorded(why.clone()),
            None,
        ),
    };
    let portrait_missing = portrait.is_none().then(|| reason(PORTRAIT_NOT_RECORDED));
    let labels = component_labels(kind);
    let components = labels.map(|label| SkillComponent { label, value: Value::NotRecorded(why.clone()) });
    CommanderDossier {
        reference: reference.to_owned(),
        hour,
        serving: false,
        status: Some(status),
        name,
        portrait,
        portrait_missing,
        rank: TextValue::NotRecorded(why.clone()),
        country,
        flag: None,
        kind,
        skill: Value::NotRecorded(why.clone()),
        max_skill: Value::NotRecorded(why.clone()),
        components,
        service_start: ServiceStartRead::Unknown(why.clone()),
        combat: CombatRecordRead {
            fought: Value::NotRecorded(why.clone()),
            won: Value::NotRecorded(why.clone()),
            lost: Value::NotRecorded(why.clone()),
            unresolved: None,
            win_share: None,
        },
        experience: read_experience(Value::NotRecorded(why.clone()), Value::NotRecorded(why.clone())),
        assignments,
        traits: TraitsRead::Missing(why.clone()),
        training: TrainingRead::Missing(why),
        choices,
    }
}

pub fn build_dossier(
    reference: &str,
    hour: i32,
    career: Result<&State, &str>,
    choices_in: Option<Result<&State, &str>>,
    commands: Option<Result<&Slice, &str>>,
    command_names: Option<Result<&State, &str>>,
) -> Result<CommanderDossier, String> {
    let trimmed = reference.trim();
    let leader: u64 = trimmed.parse().map_err(|_| INVALID_REFERENCE.to_owned())?;
    let (remembered, choices) = read_choices(trimmed, choices_in);
    let assignments = read_assignments(leader, hour, commands, command_names);

    let state = career.map_err(str::to_owned)?;
    if let Some(why) = &state.missing {
        return Ok(empty_dossier(trimmed, hour, why.to_string(), remembered, assignments, choices));
    }

    let t = &state.table;
    let at = |k: &str| t.column(k).ok_or_else(|| MISSING_CAREER_COLUMN.to_owned());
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

    let Some(row) = t.position(&RowKey::from(trimmed)) else {
        return Ok(empty_dossier(trimmed, hour, NOT_SERVING.to_owned(), remembered, assignments, choices));
    };

    let name = cell_text(t.cell(row, name_c), "Commander name was not recorded");
    let portrait = match t.cell(row, art_c) {
        Cell::Art(art) => Some(art.clone()),
        _ => None,
    };
    let portrait_missing = match &portrait {
        Some(art) => art.why_missing().map(safe_reason),
        None => Some(reason(PORTRAIT_NOT_RECORDED)),
    };
    let rank = cell_text(t.cell(row, rank_c), "Commander rank was not recorded");
    let country = cell_text(t.cell(row, country_c), "Country was not recorded");
    let flag = match t.cell(row, flag_c) {
        Cell::Art(art) => Some(art.clone()),
        _ => None,
    };
    let kind = whole_i64(t.cell(row, lkind_c)).and_then(|v| u8::try_from(v).ok());
    let skill = cell_value(t.cell(row, skill_c), "Commander skill was not recorded");
    let max_skill = cell_value(t.cell(row, max_skill_c), "Maximum skill level was not recorded");
    let labels = component_labels(kind);
    let comp_cols = [attack_c, defense_c, third_c, fourth_c];
    let components = std::array::from_fn(|i| SkillComponent {
        label: labels[i],
        value: cell_value(t.cell(row, comp_cols[i]), "Skill component was not recorded"),
    });

    let service_start = match (known_str(t.cell(row, dkind_c)), whole_i64(t.cell(row, dhour_c)).and_then(|h| i32::try_from(h).ok())) {
        (Some(SERVICE_SINCE), Some(h)) => ServiceStartRead::Since(h),
        (Some(SERVICE_BEFORE), Some(h)) => ServiceStartRead::Before(h),
        _ => ServiceStartRead::Unknown(
            t.cell(row, dhour_c)
                .value()
                .and_then(Value::reason)
                .cloned()
                .unwrap_or_else(|| reason("Service start was not recorded")),
        ),
    };

    let combat = read_combat(
        cell_value(t.cell(row, fought_c), "Battle counts were not recorded"),
        cell_value(t.cell(row, won_c), "Battle counts were not recorded"),
        cell_value(t.cell(row, lost_c), "Battle counts were not recorded"),
    );

    let experience = read_experience(
        cell_value(t.cell(row, xp_c), "Commander experience was not recorded"),
        cell_value(t.cell(row, req_c), "Experience needed for the next skill level was not recorded"),
    );

    let mut held_traits = Vec::new();
    let mut training_rows = Vec::new();
    for r in 0..t.len() {
        if known_str(t.cell(r, parent_c)) != Some(trimmed) {
            continue;
        }
        match known_str(t.cell(r, kind_c)) {
            Some(ROW_TRAIT) => {
                let tname = cell_text(t.cell(r, name_c), UNNAMED_TRAIT);
                let tart = match t.cell(r, art_c) {
                    Cell::Art(art) => Some(art.clone()),
                    _ => None,
                };
                let date = match whole_i64(t.cell(r, dhour_c)).and_then(|h| i32::try_from(h).ok()) {
                    Some(h) if known_str(t.cell(r, dkind_c)) == Some(TRAIT_HELD_BEFORE) => TraitDateRead::HeldBefore(h),
                    Some(h) if known_str(t.cell(r, dkind_c)) == Some(TRAIT_GAINED) => TraitDateRead::Gained(h),
                    Some(h) => TraitDateRead::FirstObserved(h),
                    None => TraitDateRead::NotRecorded(
                        t.cell(r, dhour_c)
                            .value()
                            .and_then(Value::reason)
                            .cloned()
                            .unwrap_or_else(|| reason("When this trait was acquired was not recorded")),
                    ),
                };
                held_traits.push(HeldTraitEntry { name: tname, art: tart, date });
            }
            Some(ROW_TRAINING) => {
                let tname = cell_text(t.cell(r, name_c), UNNAMED_TRAIT);
                let txp = cell_value(t.cell(r, xp_c), "Training experience was not recorded");
                let treq = cell_value(t.cell(r, req_c), "Required trait experience was not recorded");
                training_rows.push(TrainingTraitEntry {
                    key: t.rows()[r].key.as_str().to_owned(),
                    name: tname,
                    experience: read_experience(txp, treq),
                });
            }
            _ => {}
        }
    }

    let traits = match t.cell(row, traits_status_c) {
        Cell::Text(TextValue::NotRecorded(why)) => TraitsRead::Missing(why.clone()),
        _ => TraitsRead::Available(held_traits),
    };
    let training = match t.cell(row, training_status_c) {
        Cell::Text(TextValue::NotRecorded(why)) => TrainingRead::Missing(why.clone()),
        _ => TrainingRead::Available(training_rows),
    };

    Ok(CommanderDossier {
        reference: trimmed.to_owned(),
        hour,
        serving: true,
        status: None,
        name,
        portrait,
        portrait_missing,
        rank,
        country,
        flag,
        kind,
        skill,
        max_skill,
        components,
        service_start,
        combat,
        experience,
        assignments,
        traits,
        training,
        choices,
    })
}
