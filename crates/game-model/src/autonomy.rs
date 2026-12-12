pub const WHOLE_MILLI: i64 = 100_000;

pub fn progress_milli(score: i64, lower: i64, upper: i64) -> i64 {
    let above = (i128::from(score) - i128::from(lower)).max(0);
    let below = (i128::from(upper) - i128::from(score)).max(0);
    let room = above + below;
    let ratio = if room > 0 { above * i128::from(WHOLE_MILLI) / room } else { above };
    i64::try_from(ratio.clamp(0, i128::from(WHOLE_MILLI))).unwrap_or(WHOLE_MILLI)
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
        assert_eq!(progress_milli(200_000, 0, 1_000_000), 20_000);
        assert_eq!(progress_milli(600_000, 0, 1_000_000), 60_000);
        assert_eq!(progress_milli(512_500_000, 400_000_000, 500_000_000), 100_000, "a score past the tier's upper bound fills the bar, as the game's ratio clamps (a satellite at 5,125 of 4,000 to 5,000)");
        assert_eq!(progress_milli(-100_000, 0, 1_000_000), 0, "a score below the lower bound is an empty bar");
        assert_eq!(progress_milli(500_000, 1_000_000, 1_000_000), 0, "no room between the bounds and a score below them: empty");
        assert_eq!(progress_milli(1_500_000, 1_000_000, 1_000_000), 100_000, "no room and a score above them: full");
        assert_eq!(progress_milli(1_000_000, 1_000_000, 1_000_000), 0);
        assert_eq!(progress_milli(1_500_000, 2_000_000, 1_000_000), 0, "bounds out of order: the game's two clamped distances still decide");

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
