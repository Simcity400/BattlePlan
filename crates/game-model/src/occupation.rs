pub fn mean(sum: i64, count: i64) -> Option<i64> {
    if count <= 0 || sum <= i64::MIN + 1 || sum == i64::MAX {
        return None;
    }
    sum.checked_div(count)
}

#[cfg(test)]
mod tests {
    use super::mean;

    #[test]
    fn an_occupation_mean_truncates_toward_zero_and_has_none_without_states_or_past_a_saturated_sum() {
        assert_eq!(mean(250_000, 3), Some(83_333));
        assert_eq!(mean(-250_000, 3), Some(-83_333));
        for (sum, count, expected) in [(1 << 60, 2, 1 << 59), (i64::MAX - 1, 2, (i64::MAX - 1) / 2), (-((1 << 60) + 7), 2, -((1 << 59) + 3)), (7, i64::MAX, 0)] {
            assert_eq!(mean(sum, count), Some(expected), "{sum} / {count}");
        }
        assert_eq!(mean(1, 0), None, "no occupied state has no mean");
        assert_eq!(mean(1, -1), None);
        assert_eq!(mean(i64::MAX, 1), None, "a saturated sum has no mean");
        assert_eq!(mean(i64::MIN + 1, 1), None, "a saturated sum has no mean");
    }
}
