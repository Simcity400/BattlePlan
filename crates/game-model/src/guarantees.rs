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
