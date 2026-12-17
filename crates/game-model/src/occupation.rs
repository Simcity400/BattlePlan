pub fn mean(sum: i64, count: i64) -> Option<i64> {
    if count <= 0 || sum <= i64::MIN + 1 || sum == i64::MAX {
        return None;
    }
    sum.checked_div(count)
}
