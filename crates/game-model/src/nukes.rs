pub const NUCLEAR_BOMB_TOKEN: u32 = 0x4bf0;
pub const THERMONUCLEAR_BOMB_TOKEN: u32 = 0x4bf1;
pub const NAMED_TYPES: [u32; 2] = [0, 1];

pub const fn type_token(ordinal: u32) -> Option<u32> {
    match ordinal {
        0 => Some(NUCLEAR_BOMB_TOKEN),
        1 => Some(THERMONUCLEAR_BOMB_TOKEN),
        _ => None,
    }
}

pub fn stockpile_total(counts: impl IntoIterator<Item = i32>) -> i32 {
    counts.into_iter().fold(0i32, i32::wrapping_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_nuclear_types_resolve_their_tokens_and_stockpile_total_wraps_like_the_top_bar() {
        assert_eq!(NAMED_TYPES, [0, 1]);
        assert_eq!(type_token(0), Some(NUCLEAR_BOMB_TOKEN));
        assert_eq!(type_token(1), Some(THERMONUCLEAR_BOMB_TOKEN));
        assert_eq!(type_token(2), None);
        assert_eq!(stockpile_total([4, 7]), 11);
        assert_eq!(stockpile_total([i32::MAX, 1]), i32::MIN);
    }
}
