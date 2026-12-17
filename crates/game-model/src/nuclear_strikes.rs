pub const BUILDING_LEVEL_HEALTH: i64 = 10_000_000;
pub const BUILDING_LEVEL_SCALE: u8 = 7;

pub fn building_damage_raw(amounts_raw: impl IntoIterator<Item = i64>) -> i128 {
    amounts_raw.into_iter().fold(0i128, |sum, raw| sum + i128::from(raw))
}

pub fn building_levels(amounts_raw: impl IntoIterator<Item = i64>) -> f64 {
    building_damage_raw(amounts_raw) as f64 / BUILDING_LEVEL_HEALTH as f64
}
