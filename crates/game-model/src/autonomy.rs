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
