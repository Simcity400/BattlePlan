use crate::calendar::{HOUR_EPOCH, MONTH_LENGTHS};

pub const SHIPS: u8 = 0;
pub const CONVOYS: u8 = 1;

pub fn month_start(hour: i32) -> i32 {
    let elapsed = i64::from(hour) - i64::from(HOUR_EPOCH);
    let year = elapsed.div_euclid(365 * 24);
    let mut day = elapsed.rem_euclid(365 * 24) / 24;
    let mut before = 0i64;
    for length in MONTH_LENGTHS {
        if day < i64::from(length) {
            break;
        }
        day -= i64::from(length);
        before += i64::from(length);
    }
    (i64::from(HOUR_EPOCH) + year * 365 * 24 + before * 24) as i32
}

pub fn month_index(start: i32) -> usize {
    let mut day = (i64::from(start) - i64::from(HOUR_EPOCH)).rem_euclid(365 * 24) / 24;
    for (index, length) in MONTH_LENGTHS.into_iter().enumerate() {
        if day < i64::from(length) {
            return index;
        }
        day -= i64::from(length);
    }
    11
}

pub fn counting_from(known: bool, counted_from: Option<i32>, hour: i32) -> Option<i32> {
    counted_from.filter(|&from| known && from <= hour)
}

pub fn month_opening(baseline: i32, hour: i32) -> i32 {
    (month_start(hour) - 1).max(baseline)
}

pub fn month_delta(now: i64, opening: Option<i64>, base: i32, hour: i32) -> Option<i64> {
    if base >= hour {
        return Some(0);
    }
    now.checked_sub(opening?)
}

pub(crate) fn month_retention_cleared(lost_from: i64, base: i32, continuous_known: bool) -> bool {
    lost_from <= i64::from(base) && continuous_known
}

pub(crate) fn month_uncounted(now: i64, before: i64) -> i64 {
    now.saturating_sub(before).max(0)
}

pub fn dotted_date(hour: i32) -> String {
    let elapsed = i64::from(hour) - i64::from(HOUR_EPOCH);
    let year = elapsed.div_euclid(8760);
    let mut day = elapsed.div_euclid(24).rem_euclid(365);
    let mut month = 1;
    for length in MONTH_LENGTHS {
        if day < i64::from(length) {
            break;
        }
        day -= i64::from(length);
        month += 1;
    }
    format!("{year}.{month}.{}", day + 1)
}

pub(crate) fn retention_note(kind: u8, from: i64) -> String {
    let what = if kind == SHIPS { "ship sinkings" } else { "convoy losses" };
    let date = i32::try_from(from).map_or_else(|_| "an unknown date".to_owned(), dotted_date);
    format!("Some {what} may be missing from {date}: hours went unread long enough for the game to forget sinkings, or its retention is not known.")
}

pub(crate) fn uncounted_note(kind: u8, count: i64) -> String {
    let what = match (kind == SHIPS, count == 1) {
        (true, true) => "ship sinking",
        (true, false) => "ship sinkings",
        (false, true) => "convoy loss",
        (false, false) => "convoy losses",
    };
    format!("{count} {what} could not be counted: the game listed an hour or a flag out of range.")
}

pub(crate) fn combine_partial_notes(retention: Option<String>, kind: u8, uncounted: i64) -> Option<String> {
    if uncounted <= 0 {
        return retention;
    }
    let refused = uncounted_note(kind, uncounted);
    Some(match retention {
        Some(reason) => format!("{reason} {refused}"),
        None => refused,
    })
}

pub fn partial_note(kind: u8, retention_from: Option<i32>, uncounted: i64) -> Option<String> {
    let retention = retention_from.map(|from| retention_note(kind, i64::from(from)));
    combine_partial_notes(retention, kind, uncounted)
}

pub fn month_partial_note(
    kind: u8,
    lost_from: Option<i64>,
    base: i32,
    continuous_known: bool,
    uncounted_now: i64,
    uncounted_before: i64,
) -> Option<String> {
    let retention = lost_from
        .filter(|&from| !month_retention_cleared(from, base, continuous_known))
        .map(|from| retention_note(kind, from));
    combine_partial_notes(retention, kind, month_uncounted(uncounted_now, uncounted_before))
}
