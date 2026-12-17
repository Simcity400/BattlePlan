pub const PAIRS: usize = 12;
pub const CHANNEL_COUNT: usize = PAIRS * 2;
pub const BUILDINGS_BOMBED_PAIR: usize = 0;
pub const DEFAULT_PAIR: usize = 3;

pub const DISPLAY_DIVISOR: i64 = 100_000;
pub const BUILDINGS_BOMBED_DISPLAY_DIVISOR: i64 = 1_000;

pub const DETAIL_CHANNELS: [u8; PAIRS] = [1, 2, 3, 4, 5, 6, 7, 9, 10, 11, 8, 12];

pub fn divisor(channel: usize) -> i32 {
    assert!(channel < CHANNEL_COUNT, "air statistics channel {channel} out of range");
    if channel % PAIRS == BUILDINGS_BOMBED_PAIR {
        BUILDINGS_BOMBED_DISPLAY_DIVISOR as i32
    } else {
        DISPLAY_DIVISOR as i32
    }
}

pub fn decimals(channel: usize) -> u8 {
    assert!(channel < CHANNEL_COUNT, "air statistics channel {channel} out of range");
    if channel % PAIRS == BUILDINGS_BOMBED_PAIR { 3 } else { 5 }
}

pub fn localisation_key(pair: usize, enemy: bool) -> Option<String> {
    let detail = *DETAIL_CHANNELS.get(pair)?;
    Some(format!("AIRVIEW_DETAILS_CHANNEL_{}", detail + if enemy { PAIRS as u8 } else { 0 }))
}

pub fn statistic_name(text: &str) -> &str {
    let trimmed = text.trim();
    trimmed.strip_suffix(':').map_or(trimmed, str::trim_end)
}

pub const WINDOW_SUM_LIMIT: i64 = 0x53e2_d620_fb40;

pub fn window_sum(values: &[i64]) -> i64 {
    values.iter().fold(0_i64, |sum, &value| {
        sum.wrapping_add(value).clamp(-WINDOW_SUM_LIMIT, WINDOW_SUM_LIMIT)
    })
}
