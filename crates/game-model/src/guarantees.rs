pub fn guarantee_date<T: Eq>(
    read_hour: i32,
    dated: Option<i32>,
    at_read: &[Option<T>; 2],
    at_start: &[Option<T>; 2],
) -> (i32, bool) {
    let start = dated.unwrap_or(read_hour);
    let exact = at_read.iter().all(Option::is_some) && at_start == at_read;
    let hour = if exact { start } else { read_hour };
    (hour, exact)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarantee_is_dated_at_recorded_start_only_when_both_tags_match() {
        assert_eq!(guarantee_date(10, Some(4), &[Some("AAA"), Some("BBB")], &[Some("AAA"), Some("BBB")]), (4, true));
        assert_eq!(guarantee_date(10, Some(4), &[Some("AAA"), Some("BBB")], &[Some("AAA"), Some("CCC")]), (10, false));
        assert_eq!(guarantee_date(10, Some(4), &[Some("AAA"), None], &[Some("AAA"), None]), (10, false));
        assert_eq!(guarantee_date(10, None, &[Some("AAA"), Some("BBB")], &[Some("AAA"), Some("BBB")]), (10, true));
    }
}
