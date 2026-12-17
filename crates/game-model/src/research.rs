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
