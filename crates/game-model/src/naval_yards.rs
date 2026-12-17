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
