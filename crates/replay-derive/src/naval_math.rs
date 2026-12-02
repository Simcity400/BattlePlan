pub use game_model::naval_supremacy::dominance_value;

#[cfg(test)]
mod tests {
    use super::*;
    const ONE: i64 = game_model::naval_supremacy::ONE;
    #[test]
    fn dominance_saturates_only_on_the_native_fixed_overflow_guard() {
        let minimum = (u32::MAX as i64 + 1) * ONE;
        assert_eq!(dominance_value(minimum, 1), minimum / (ONE - 1));
        assert_ne!(dominance_value(minimum, 1), u32::MAX as i64);
    }
}
