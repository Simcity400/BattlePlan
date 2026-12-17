use std::cmp::Ordering;

pub const KILLS_UNKNOWN: &str = "A battle exit's losses or pending damage was not recorded, so this division's kills are not known from then on";

pub const HISTORY_SUMMARY: u8 = 0;
pub const HISTORY_CAREER: u8 = 1;
pub const HISTORY_AWARDS: u8 = 2;

pub const HISTORY_OPERATION: i32 = 12;
pub const HISTORY_OPERATION_EXCELLED: i32 = 13;
pub const HISTORY_CUSTOM: i32 = 16;
pub const HISTORY_NAVAL_COMBAT: i32 = 23;
pub const HISTORY_NAVAL_COMBAT_EXCELLED: i32 = 24;

pub const BATTLE_TITLE: &str = "Land Battle";
pub const STATUS_AWARDED: &str = "Awarded";
pub const STATUS_TOOK_PART: &str = "Took Part";
pub const STATUS_CITED: &str = "Cited";

pub const EXP_LEVEL_PREFIX: &str = "UNIT_LEVEL_";

pub fn enemy_killed_men(raw: i64) -> i64 {
    raw.saturating_add(50_000) / 100_000
}

pub fn enemy_killed_men_i32(raw: i64) -> i32 {
    i32::try_from(enemy_killed_men(raw)).unwrap_or(i32::MAX)
}

pub fn manpower_sum(amounts: impl IntoIterator<Item = i32>) -> i32 {
    amounts.into_iter().fold(0i32, i32::wrapping_add)
}

pub fn normalized_experience(experience: i64, manpower: i32) -> i64 {
    if manpower < 1 {
        0
    } else if (experience as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        0xffff_ffff
    } else {
        experience.wrapping_mul(100_000) / (i64::from(manpower) * 100_000)
    }
}

pub fn experience_level(thresholds: &[i64], experience: i64) -> Result<i32, String> {
    if thresholds.is_empty() {
        return Err("NMilitary.UNIT_EXP_LEVELS is empty".to_owned());
    }
    let level = thresholds.iter().take_while(|&&threshold| threshold <= experience).count();
    i32::try_from(level).map_err(|_| "Division experience level is out of range".to_owned())
}

pub fn experience_level_key(level: i32) -> String {
    format!("{EXP_LEVEL_PREFIX}{level}")
}

pub fn unidentified_awards(total: i32, identified: u32) -> Option<u32> {
    let total = u32::try_from(total).ok()?;
    (total > identified).then(|| total - identified)
}

pub fn history_division(key: u128) -> u64 {
    (key >> 34) as u64
}

pub fn history_list(key: u128) -> u8 {
    ((key >> 32) & 3) as u8
}

pub fn history_ordinal(key: u128) -> u32 {
    key as u32
}

pub fn is_award_key(key: u128) -> bool {
    history_list(key) == HISTORY_AWARDS
}

pub fn history_status(award: bool, kind: i32) -> Option<&'static str> {
    match (award, kind) {
        (true, _) => Some(STATUS_AWARDED),
        (false, HISTORY_OPERATION | HISTORY_NAVAL_COMBAT) => Some(STATUS_TOOK_PART),
        (false, HISTORY_OPERATION_EXCELLED | HISTORY_NAVAL_COMBAT_EXCELLED) => Some(STATUS_CITED),
        _ => None,
    }
}

pub fn history_event_key(kind: i32, custom_name: &[u8]) -> Result<&[u8], String> {
    const KEYS: [&[u8]; 25] = [
        b"CONQUERED_PROVINCE_HISTORY",
        b"UNIT_KILL_HISTORY",
        b"COMMANDER_PROMOTED_HISTORY",
        b"NEW_COMMANDER_HISTORY",
        b"INVASION_SUCCESS_HISTORY",
        b"PROVINCE_LIBERATED_HISTORY",
        b"CORE_LIBERATED_HISTORY",
        b"HIGH_VP_HISTORY",
        b"AIRFIELD_HISTORY",
        b"CAPITAL_HISTORY",
        b"PARADROP_HISTORY",
        b"UNIT_RENAMED_HISTORY",
        b"WAS_ON_OPERATION_HISTORY",
        b"WAS_ON_OPERATION_EXCELLED_HISTORY",
        b"RECEIVED_MANY_CASUALTIES_HISTORY",
        b"RAID_HISTORY",
        b"",
        b"",
        b"CAPTAIN_PROMOTED_HISTORY",
        b"NEW_CAPTAIN_HISTORY",
        b"SHIP_LAUNCHED_HISTORY",
        b"SHIP_RENAMED_HISTORY",
        b"SHIP_REFITTED_HISTORY",
        b"WAS_IN_NAVAL_COMBAT_HISTORY",
        b"WAS_IN_NAVAL_COMBAT_EXCELLED_HISTORY",
    ];
    if kind == HISTORY_CUSTOM {
        return Ok(custom_name);
    }
    KEYS.get(usize::try_from(kind).unwrap_or(usize::MAX))
        .copied()
        .filter(|key| !key.is_empty())
        .ok_or_else(|| format!("division history event kind {kind} has no ordinary description"))
}

pub fn dotted_date(hour: i32) -> String {
    crate::naval_losses::dotted_date(hour)
}

pub fn single_side_country(primary: &[u32], secondary: &[u32]) -> Option<u32> {
    let mut refs = primary.iter().chain(secondary);
    let first = *refs.next()?;
    refs.all(|&r| r == first).then_some(first)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DivisionRank {
    pub medals: i32,
    pub experience: Option<i64>,
    pub casualties: Option<i32>,
    pub id: u64,
}

pub fn division_rank_cmp(a: DivisionRank, b: DivisionRank) -> Ordering {
    b.medals
        .cmp(&a.medals)
        .then_with(|| b.experience.cmp(&a.experience))
        .then_with(|| b.casualties.cmp(&a.casualties))
        .then_with(|| a.id.cmp(&b.id))
}
