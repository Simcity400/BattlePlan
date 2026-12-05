pub const NO_AUTONOMY_RANGE: &str = "No autonomy range";
pub const WHOLE_MILLI: i64 = 100_000;

pub fn progress_milli(score: i64, lower: i64, upper: i64) -> Result<Option<i64>, &'static str> {
    let room = i128::from(upper) - i128::from(lower);
    if room <= 0 {
        return Err(NO_AUTONOMY_RANGE);
    }
    Ok(i64::try_from((i128::from(score) - i128::from(lower)) * i128::from(WHOLE_MILLI) / room).ok())
}

pub fn closeness_milli(progress: i64) -> i64 {
    let clamped = progress.clamp(0, WHOLE_MILLI);
    clamped.min(WHOLE_MILLI - clamped)
}

pub fn is_active_subject(start_hour: i32, end_hour: i32, cancel: u8, hour: i32) -> bool {
    cancel == 0 && !(end_hour > start_hour && hour >= end_hour)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autonomy_progress_and_closeness_match_game_rules() {
        assert_eq!(progress_milli(200_000, 0, 1_000_000), Ok(Some(20_000)));
        assert_eq!(progress_milli(600_000, 0, 1_000_000), Ok(Some(60_000)));
        assert_eq!(progress_milli(1_500_000, 0, 1_000_000), Ok(Some(150_000)));
        assert_eq!(progress_milli(-100_000, 0, 1_000_000), Ok(Some(-10_000)));
        assert_eq!(progress_milli(500_000, 1_000_000, 1_000_000), Err(NO_AUTONOMY_RANGE));
        assert_eq!(progress_milli(500_000, 2_000_000, 1_000_000), Err(NO_AUTONOMY_RANGE));

        assert_eq!(closeness_milli(150_000), 0);
        assert_eq!(closeness_milli(-10_000), 0);
        assert_eq!(closeness_milli(1_000), 1_000);
        assert_eq!(closeness_milli(97_000), 3_000);
        assert_eq!(closeness_milli(50_000), 50_000);

        assert!(is_active_subject(90, 0, 0, 100));
        assert!(is_active_subject(90, 110, 0, 109));
        assert!(!is_active_subject(90, 110, 0, 110));
        assert!(!is_active_subject(90, 0, 1, 100));
    }
}
