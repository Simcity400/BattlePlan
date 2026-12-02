pub const BUILDING_LEVEL_HEALTH: i64 = 10_000_000;
pub const BUILDING_LEVEL_SCALE: u8 = 7;

pub fn building_damage_raw(amounts_raw: impl IntoIterator<Item = i64>) -> i128 {
    amounts_raw.into_iter().fold(0i128, |sum, raw| sum + i128::from(raw))
}

pub fn building_levels(amounts_raw: impl IntoIterator<Item = i64>) -> f64 {
    building_damage_raw(amounts_raw) as f64 / BUILDING_LEVEL_HEALTH as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nuclear_building_damage_converts_raw_health_to_levels() {
        assert_eq!(building_damage_raw([]), 0);
        assert_eq!(building_levels([]), 0.0);
        assert_eq!(building_damage_raw([20_000_000, 5_000_000]), 25_000_000);
        assert_eq!(building_levels([20_000_000, 5_000_000]), 2.5);
        assert_eq!(building_damage_raw([i64::MAX, 1]), i128::from(i64::MAX) + 1);
    }
}
