pub fn ship_maximum(maximum_strength: i64) -> i64 {
    maximum_strength.max(100)
}

pub fn finite(raw: i64) -> bool {
    raw != i64::MAX && raw != i64::MIN && raw != i64::MIN + 1
}

pub fn refit_cost(cost_raw: i64) -> Option<i64> {
    (cost_raw > 0 && cost_raw != i64::MAX).then_some(cost_raw)
}

pub fn share_hundredths(part: i64, whole: i64) -> Option<i64> {
    (whole > 0).then(|| {
        let part = i128::from(part.clamp(0, whole));
        (part * 10_000 / i128::from(whole)) as i64
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yard_shares_clamp_to_the_whole_and_refit_costs_must_be_positive_and_finite() {
        assert_eq!(ship_maximum(40), 100);
        assert_eq!(ship_maximum(270), 270);
        assert!(finite(5) && !finite(i64::MAX) && !finite(i64::MIN) && !finite(i64::MIN + 1));
        assert_eq!(refit_cost(0), None);
        assert_eq!(refit_cost(-3), None);
        assert_eq!(refit_cost(i64::MAX), None);
        assert_eq!(refit_cost(700_000), Some(700_000));
        assert_eq!(share_hundredths(1, 3), Some(3_333));
        assert_eq!(share_hundredths(-4, 3), Some(0));
        assert_eq!(share_hundredths(9, 3), Some(10_000));
        assert_eq!(share_hundredths(i64::MAX, i64::MAX), Some(10_000));
        assert_eq!(share_hundredths(1, 0), None);
    }
}
