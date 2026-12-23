use crate::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};

pub(crate) const NULL_ELECTION_HOUR: i32 = HOUR_EPOCH + DAYS_PER_YEAR * HOURS_PER_DAY;
pub const RESET_LAST_ELECTION: i32 = HOUR_EPOCH - DAYS_PER_YEAR * HOURS_PER_DAY;

pub fn needs_election_cache(last: i32) -> bool {
    matches!(last, NULL_ELECTION_HOUR | RESET_LAST_ELECTION)
}

pub fn last_election(last: i32) -> Option<i32> {
    (!needs_election_cache(last)).then_some(last)
}

pub(crate) fn election_date(last: i32, interval: i32) -> i32 {
    fn parts(hour: i32) -> (i32, i32, i32) {
        let days = hour.wrapping_sub(HOUR_EPOCH) / HOURS_PER_DAY;
        let ordinal = days % DAYS_PER_YEAR;
        let mut month = 0;
        let mut prefix = 0;
        while month < 11 && ordinal >= prefix + MONTH_LENGTHS[month] {
            prefix += MONTH_LENGTHS[month];
            month += 1;
        }
        (days, month as i32, prefix)
    }
    fn replace_year(hour: i32, year: i32) -> i32 {
        let (days, _, _) = parts(hour);
        let ordinal = days % DAYS_PER_YEAR;
        let absolute = year.wrapping_abs().wrapping_mul(DAYS_PER_YEAR).wrapping_add(ordinal);
        let shifted = if year < 0 { absolute.wrapping_neg() } else { absolute };
        hour.wrapping_add(shifted.wrapping_sub(days).wrapping_mul(HOURS_PER_DAY))
    }
    let (days, month, _) = parts(last);
    let combined = month.wrapping_add(interval);
    let mut years = combined / 12;
    let mut destination = combined;
    let mut hour = last;
    if years == 0 {
        if combined < 0 {
            hour = replace_year(hour, (days / DAYS_PER_YEAR).wrapping_sub(1));
            destination = destination.wrapping_add(12);
        }
    } else {
        hour = replace_year(hour, (days / DAYS_PER_YEAR).wrapping_add(years));
        if combined < 0 {
            destination = destination.wrapping_add(12);
            years = destination / 12;
        }
        destination = destination.wrapping_sub(years.wrapping_mul(12));
    }
    let (days, _, old_prefix) = parts(hour);
    let year = days / DAYS_PER_YEAR;
    let new_prefix: i32 = MONTH_LENGTHS[..destination.max(0) as usize].iter().sum();
    let ordinal = (days % DAYS_PER_YEAR).wrapping_sub(old_prefix).wrapping_add(new_prefix);
    let absolute = year.wrapping_abs().wrapping_mul(DAYS_PER_YEAR).wrapping_add(ordinal);
    let shifted = if year < 0 { absolute.wrapping_neg() } else { absolute };
    hour.wrapping_add(shifted.wrapping_sub(days).wrapping_mul(HOURS_PER_DAY))
}

pub fn next_election(last: i32, interval: Option<i32>, cache: Option<Option<i32>>) -> Option<i32> {
    if needs_election_cache(last) {
        cache.flatten()
    } else {
        interval.map(|interval| election_date(last, interval))
    }
}
