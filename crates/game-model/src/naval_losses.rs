use crate::calendar::{HOUR_EPOCH, MONTH_LENGTHS};

pub const SHIPS: u8 = 0;
pub const CONVOYS: u8 = 1;

pub fn counting_from(known: bool, counted_from: Option<i32>, hour: i32) -> Option<i32> {
    counted_from.filter(|&from| known && from <= hour)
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

pub fn retention_note(kind: u8, from: i64) -> String {
    let what = if kind == SHIPS { "ship sinkings" } else { "convoy losses" };
    let date = i32::try_from(from).map_or_else(|_| "an unknown date".to_owned(), dotted_date);
    format!("Some {what} may be missing from {date}: hours went unread long enough for the game to forget sinkings, or its retention is not known.")
}

pub fn uncounted_note(kind: u8, count: i64) -> String {
    let what = match (kind == SHIPS, count == 1) {
        (true, true) => "ship sinking",
        (true, false) => "ship sinkings",
        (false, true) => "convoy loss",
        (false, false) => "convoy losses",
    };
    format!("{count} {what} could not be counted: the game listed an hour or a flag out of range.")
}

pub fn partial_note(kind: u8, retention_from: Option<i32>, uncounted: i64) -> Option<String> {
    let retention = retention_from.map(|from| retention_note(kind, i64::from(from)));
    if uncounted <= 0 {
        return retention;
    }
    let refused = uncounted_note(kind, uncounted);
    Some(match retention {
        Some(reason) => format!("{reason} {refused}"),
        None => refused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naval_loss_counting_starts_only_when_known_and_notes_name_retention_and_uncounted_sinkings() {
        assert_eq!(counting_from(true, Some(10), 12), Some(10));
        assert_eq!(counting_from(true, Some(13), 12), None);
        assert_eq!(counting_from(false, Some(10), 12), None);
        assert_eq!(counting_from(true, None, 12), None);

        let jan_2 = HOUR_EPOCH + 24 + 3;
        assert_eq!(dotted_date(jan_2), "0.1.2");
        assert_eq!(dotted_date(HOUR_EPOCH - 1), "-1.12.31");
        assert!(retention_note(SHIPS, i64::from(jan_2)).starts_with("Some ship sinkings may be missing from 0.1.2:"));
        assert!(retention_note(CONVOYS, i64::from(jan_2)).starts_with("Some convoy losses may be missing"));
        assert!(retention_note(SHIPS, i64::MAX).contains("from an unknown date:"));
        assert!(uncounted_note(SHIPS, 1).starts_with("1 ship sinking could"));
        assert!(uncounted_note(CONVOYS, 3).starts_with("3 convoy losses could"));

        assert_eq!(partial_note(SHIPS, None, 0), None);
        assert_eq!(partial_note(SHIPS, None, 2), Some(uncounted_note(SHIPS, 2)));
        let both = partial_note(SHIPS, Some(jan_2), 2).unwrap();
        assert!(both.starts_with(&retention_note(SHIPS, i64::from(jan_2))) && both.ends_with(&uncounted_note(SHIPS, 2)));
    }
}
