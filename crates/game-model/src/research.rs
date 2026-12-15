const FIXED5_SCALE: i128 = 100_000;
const HOUR_ORIGIN: i128 = 43_800_000;
const HOURS_PER_DAY: i128 = 24;
const DAYS_PER_YEAR: i128 = 365;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateAtHour {
    pub rate_raw: i128,
    pub penalty_raw: i128,
    pub ahead_days: i128,
    pub floored: bool,
}

pub fn rate_at_hour(
    year: i32,
    ahead_factor_raw: i64,
    minimum_speed_raw: i64,
    total_bonus_raw: i64,
    ahead_reduction_raw: i64,
    hour: i32,
) -> Option<RateAtHour> {
    let reduction = i128::from(ahead_reduction_raw) * DAYS_PER_YEAR;
    let rounded = (reduction.abs() + 50_000) / FIXED5_SCALE * reduction.signum();
    let ahead_days = (i128::from(year) * DAYS_PER_YEAR - (i128::from(hour) - HOUR_ORIGIN) / HOURS_PER_DAY - rounded).max(0);
    let penalty_raw = ahead_days.checked_mul(i128::from(ahead_factor_raw))? / DAYS_PER_YEAR;
    let numerator = FIXED5_SCALE + i128::from(total_bonus_raw);
    let denominator = FIXED5_SCALE + penalty_raw;
    if denominator <= 0 {
        return None;
    }
    let raw = numerator * FIXED5_SCALE / denominator;
    let minimum = i128::from(minimum_speed_raw);
    let floored = raw < minimum;
    Some(RateAtHour { rate_raw: raw.max(minimum), penalty_raw, ahead_days, floored })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_follows_the_ahead_of_time_penalty_its_reduction_and_the_floor() {
        let epoch_hour = (HOUR_ORIGIN + 1937 * 8760) as i32;
        let r0 = rate_at_hour(1938, 200_000, 10_000, 20_000, 0, epoch_hour).unwrap();
        assert_eq!(r0.rate_raw, 40_000);
        assert_eq!(r0.ahead_days, 365);
        assert_eq!(r0.penalty_raw, 200_000);
        assert!(!r0.floored);
        let r_reduced = rate_at_hour(1938, 200_000, 10_000, 20_000, 100_000, epoch_hour).unwrap();
        assert_eq!(r_reduced.rate_raw, 120_000);
        assert_eq!(r_reduced.ahead_days, 0);
        let r_floored = rate_at_hour(1938, 200_000, 10_000, -250_000, 0, epoch_hour).unwrap();
        assert_eq!(r_floored.rate_raw, 10_000);
        assert!(r_floored.floored);
    }
}
