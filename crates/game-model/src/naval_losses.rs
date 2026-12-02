use crate::calendar::game_date;

pub const SHIPS: u8 = 0;
pub const CONVOYS: u8 = 1;

pub fn counting_from(known: bool, counted_from: Option<i32>, hour: i32) -> Option<i32> {
    counted_from.filter(|&from| known && from <= hour)
}

pub fn dotted_date(hour: i32) -> String {
    game_date(hour).map_or_else(|| "an unknown date".to_owned(), |date| format!("{}.{}.{}", date.year, date.month, date.day))
}

pub fn retention_note(kind: u8, from: i32) -> String {
    let what = if kind == SHIPS { "ship sinkings" } else { "convoy losses" };
    format!("Some {what} may be missing from {}: hours went unread long enough for the game to forget sinkings, or its retention is not known.", dotted_date(from))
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
    let retention = retention_from.map(|from| retention_note(kind, from));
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
    use crate::calendar::HOUR_EPOCH;

    #[test]
    fn naval_loss_counting_starts_only_when_known_and_notes_name_retention_and_uncounted_sinkings() {
        assert_eq!(counting_from(true, Some(10), 12), Some(10));
        assert_eq!(counting_from(true, Some(13), 12), None);
        assert_eq!(counting_from(false, Some(10), 12), None);
        assert_eq!(counting_from(true, None, 12), None);

        let jan_2 = HOUR_EPOCH + 24 + 3;
        assert_eq!(dotted_date(jan_2), "0.1.2");
        assert_eq!(dotted_date(HOUR_EPOCH - 1), "an unknown date");
        assert!(retention_note(SHIPS, jan_2).starts_with("Some ship sinkings may be missing from 0.1.2:"));
        assert!(retention_note(CONVOYS, jan_2).starts_with("Some convoy losses may be missing"));
        assert!(uncounted_note(SHIPS, 1).starts_with("1 ship sinking could"));
        assert!(uncounted_note(CONVOYS, 3).starts_with("3 convoy losses could"));

        assert_eq!(partial_note(SHIPS, None, 0), None);
        assert_eq!(partial_note(SHIPS, None, 2), Some(uncounted_note(SHIPS, 2)));
        let both = partial_note(SHIPS, Some(jan_2), 2).unwrap();
        assert!(both.starts_with(&retention_note(SHIPS, jan_2)) && both.ends_with(&uncounted_note(SHIPS, 2)));
    }
}
