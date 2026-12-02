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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_statistics_channel_keys_divisors_decimals_and_names_match_game_rules() {
        assert_eq!(divisor(0), 1_000);
        assert_eq!(divisor(PAIRS), 1_000);
        assert_eq!(divisor(3), 100_000);
        assert_eq!(divisor(PAIRS + 3), 100_000);
        assert_eq!(divisor(CHANNEL_COUNT - 1), 100_000);

        assert_eq!(decimals(0), 3);
        assert_eq!(decimals(PAIRS), 3);
        assert_eq!(decimals(3), 5);
        assert_eq!(decimals(CHANNEL_COUNT - 1), 5);

        assert_eq!(localisation_key(0, false).as_deref(), Some("AIRVIEW_DETAILS_CHANNEL_1"));
        assert_eq!(localisation_key(0, true).as_deref(), Some("AIRVIEW_DETAILS_CHANNEL_13"));
        assert_eq!(localisation_key(7, false).as_deref(), Some("AIRVIEW_DETAILS_CHANNEL_9"));
        assert_eq!(localisation_key(10, false).as_deref(), Some("AIRVIEW_DETAILS_CHANNEL_8"));
        assert_eq!(localisation_key(10, true).as_deref(), Some("AIRVIEW_DETAILS_CHANNEL_20"));
        assert_eq!(localisation_key(11, true).as_deref(), Some("AIRVIEW_DETAILS_CHANNEL_24"));
        assert_eq!(localisation_key(PAIRS, false), None);

        assert_eq!(statistic_name("  Sky craft lost :  "), "Sky craft lost");
        assert_eq!(statistic_name("Sites damaged:"), "Sites damaged");
        assert_eq!(statistic_name("Sorties flown"), "Sorties flown");
    }
}
