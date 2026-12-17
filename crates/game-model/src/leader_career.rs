use std::cmp::Ordering;
use std::collections::HashSet;

pub const KIND_ARMY: u8 = 1;
pub const KIND_NAVY: u8 = 2;

pub const CATEGORY_FIELD_MARSHAL: i32 = 0;
pub const CATEGORY_GENERAL: i32 = 1;
pub const CATEGORY_ADMIRAL: i32 = 2;

pub const PORTRAIT_ARMY: u32 = 1;
pub const PORTRAIT_NAVY: u32 = 2;

pub const EXPERIENCE_SCALE: i64 = 100_000;

pub const TRAIT_LIST_TRAINING: u8 = 0;
pub const TRAIT_LIST_FACTOR: u8 = 1;

pub const GAIN_HELD_BEFORE: u8 = 0;
pub const GAIN_GAINED: u8 = 1;
pub const GAIN_FIRST_OBSERVED: u8 = 2;

pub const COMMAND_ARMY: u8 = 0;
pub const COMMAND_ARMY_GROUP: u8 = 1;
pub const COMMAND_NAVY: u8 = 2;

pub const SKILL_WINDOW: &str = "unitleader_trait_tree_window";
pub const LAND_ENTRY_WINDOW: &str = "armyleaderentry";
pub const NAVY_ENTRY_WINDOW: &str = "navyleaderentry";

pub const LAND_SKILL_ICONS: [(&str, &str); 5] = [
    (SKILL_WINDOW, "skill_bg"),
    (LAND_ENTRY_WINDOW, "leader_stat_attack_bg"),
    (LAND_ENTRY_WINDOW, "leader_stat_defense_bg"),
    (LAND_ENTRY_WINDOW, "leader_stat_planning_bg"),
    (LAND_ENTRY_WINDOW, "leader_stat_logistics_bg"),
];

pub const NAVY_SKILL_ICONS: [(&str, &str); 5] = [
    (SKILL_WINDOW, "skill_bg"),
    (NAVY_ENTRY_WINDOW, "leader_stat_attack_bg"),
    (NAVY_ENTRY_WINDOW, "leader_stat_defense_bg"),
    (NAVY_ENTRY_WINDOW, "leader_stat_maneuvering_bg"),
    (NAVY_ENTRY_WINDOW, "leader_stat_coordination_bg"),
];

pub const LEADERS_NOT_RECORDED_BEFORE: &str = "Unit leaders were not recorded before this leader was observed";
pub const LEADERS_WITHHELD_BEFORE: &str = "Unit leaders were withheld before this leader was observed";
pub const LEADERS_TRUNCATED_BEFORE: &str = "Unit leaders were only partly recorded before this leader was observed";
pub const LEADERS_UNAVAILABLE_BEFORE: &str = "Unit leaders were unavailable before this leader was observed";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriorLeaders {
    BranchStart,
    Gap,
    Withheld,
    Complete,
    Truncated,
    Unavailable,
    NotRecorded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceStart {
    Since { hour: i32 },
    Before { hour: i32 },
    Unknown { reason: &'static str },
}

pub fn classify_service_start(first_hour: i32, prior: PriorLeaders) -> ServiceStart {
    match prior {
        PriorLeaders::BranchStart => ServiceStart::Before { hour: first_hour },
        PriorLeaders::Complete => ServiceStart::Since { hour: first_hour },
        PriorLeaders::Gap | PriorLeaders::NotRecorded => ServiceStart::Unknown { reason: LEADERS_NOT_RECORDED_BEFORE },
        PriorLeaders::Withheld => ServiceStart::Unknown { reason: LEADERS_WITHHELD_BEFORE },
        PriorLeaders::Truncated => ServiceStart::Unknown { reason: LEADERS_TRUNCATED_BEFORE },
        PriorLeaders::Unavailable => ServiceStart::Unknown { reason: LEADERS_UNAVAILABLE_BEFORE },
    }
}

pub fn step_service_start(hour: i32, prior: PriorLeaders, previous: Option<ServiceStart>) -> ServiceStart {
    match (prior, previous) {
        (PriorLeaders::Complete, Some(start)) => start,
        _ => classify_service_start(hour, prior),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraitExperienceKind {
    Training,
    Factor,
}

pub fn trait_experience_kind(list: u8) -> TraitExperienceKind {
    if list == TRAIT_LIST_FACTOR {
        TraitExperienceKind::Factor
    } else {
        TraitExperienceKind::Training
    }
}

pub fn required_experience_raw(required_points: i32) -> i64 {
    i64::from(required_points) * EXPERIENCE_SCALE
}

pub fn experience_whole(raw: i64) -> i64 {
    raw / EXPERIENCE_SCALE
}

pub fn experience_progress(raw: i64, required_raw: i64) -> f64 {
    if required_raw <= 0 {
        1.0
    } else {
        (raw as f64 / required_raw as f64).clamp(0.0, 1.0)
    }
}

pub fn experience_points_text(raw: i64) -> String {
    let negative = raw < 0;
    let mag = raw.unsigned_abs();
    let scale = EXPERIENCE_SCALE as u64;
    let whole = mag / scale;
    let frac = mag % scale;
    let padded = format!("{frac:05}");
    let trimmed = padded.trim_end_matches('0');
    let frac_shown = if trimmed.is_empty() { "0" } else { trimmed };
    if negative {
        format!("-{whole}.{frac_shown}")
    } else {
        format!("{whole}.{frac_shown}")
    }
}

pub fn maximum_skill(level: i32, mut next_required: impl FnMut(i32) -> Option<Option<i32>>) -> Option<i32> {
    if level < 0 {
        return None;
    }
    let mut ceiling = level;
    while next_required(ceiling)?.is_some() {
        ceiling = ceiling.checked_add(1)?;
    }
    Some(ceiling)
}

pub fn portrait_category(kind: u8) -> u32 {
    if kind == KIND_NAVY { PORTRAIT_NAVY } else { PORTRAIT_ARMY }
}

pub fn fold_trait_date(existing: Option<(i32, u8)>, hour: i32, class: u8) -> (i32, u8) {
    match (existing, class) {
        (_, GAIN_GAINED) | (None, _) => (hour, class),
        (Some(held), _) => held,
    }
}

pub fn career_gains(rows: &[(i32, String, u8)]) -> Vec<(i32, String, u8)> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    for (hour, token, class) in rows {
        if *class == GAIN_GAINED || seen.insert(token.as_str()) {
            seen.insert(token.as_str());
            out.push((*hour, token.clone(), *class));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaderRank<'a> {
    pub skill: Option<i32>,
    pub won: u64,
    pub fought: u64,
    pub components_sum: i64,
    pub name: Option<&'a str>,
    pub handle: u64,
}

pub fn components_sum(components: [i32; 4]) -> i64 {
    components.iter().map(|&value| i64::from(value)).sum()
}

pub fn leader_rank_cmp(a: LeaderRank<'_>, b: LeaderRank<'_>) -> Ordering {
    b.skill
        .is_some()
        .cmp(&a.skill.is_some())
        .then_with(|| b.skill.cmp(&a.skill))
        .then_with(|| b.won.cmp(&a.won))
        .then_with(|| b.fought.cmp(&a.fought))
        .then_with(|| b.components_sum.cmp(&a.components_sum))
        .then_with(|| b.name.is_some().cmp(&a.name.is_some()))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.handle.cmp(&b.handle))
}
