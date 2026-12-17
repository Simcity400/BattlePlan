use engine_reference_values::fixed_tokens::FixedToken;

pub const NAMED_TYPES: [u32; 2] = [0, 1];

pub const fn type_token(ordinal: u32) -> Option<FixedToken> {
    match ordinal {
        0 => Some(FixedToken::NuclearBomb),
        1 => Some(FixedToken::ThermonuclearBomb),
        _ => None,
    }
}

pub fn stockpile_total(counts: impl IntoIterator<Item = i32>) -> i32 {
    counts.into_iter().fold(0i32, i32::wrapping_add)
}
