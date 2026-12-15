use game_base::calendar::{HOUR_EPOCH, engine_hour};

use super::*;

fn hour(year: i32, month: u8, day: u8, hour: u8) -> i32 {
    engine_hour(GameDate {
        year,
        month,
        day,
        hour,
    })
    .unwrap()
}

#[test]
fn dates_show_the_day_on_screen_and_the_hour_on_hover() {
    let at = hour(1941, 9, 14, 8);
    assert_eq!(format_day(at), "14 Sep 1941");
    assert!(!format_day(at).contains(':'));
    assert_eq!(format_date_time(at), "14 Sep 1941 · 08:00");
    assert_eq!(
        date_parts(at),
        Some(DateParts {
            day_month: "14 Sep".into(),
            year: "1941".into(),
            full: "14 Sep 1941".into(),
            hover: "14 Sep 1941 · 08:00".into(),
        })
    );
    assert_eq!(date_parts(HOUR_EPOCH - 1), None);
    assert_eq!(format_day(1234), "Hour 1,234");
    assert_eq!(format_date_time(-5), "Hour -5");
}

#[test]
fn the_days_twenty_fourth_hour_reads_midnight_of_the_next_day() {
    let midnight = hour(1941, 9, 10, 24);
    assert_eq!(format_date_time(midnight), "11 Sep 1941 · 00:00");
    assert_eq!(format_day(midnight), "11 Sep 1941");
    assert_eq!(format_hour_of_day(midnight).as_deref(), Some("00:00"));
    assert_eq!(format_hour_span(hour(1941, 9, 10, 22), midnight), "10 Sep 1941 · 22:00 to 11 Sep 1941 · 00:00");
    assert_eq!(format_date_time(hour(1941, 12, 31, 24)), "1 Jan 1942 · 00:00");
    assert_eq!(format_date_time(hour(1941, 9, 11, 1)), "11 Sep 1941 · 01:00");
    assert!(same_day(midnight, hour(1941, 9, 11, 1)) && !same_day(midnight, hour(1941, 9, 10, 22)), "two hours are one day exactly when their days print alike");
    assert!(same_day(1234, 1234) && !same_day(1234, 1235) && !same_day(1234, midnight), "an hour before the calendar is its own day");
}

#[test]
fn ranges_spans_chips_ticks_and_the_transport_date() {
    let start = hour(1941, 3, 12, 14);
    assert_eq!(format_transport_date(start), "12 March 1941");
    assert_eq!(
        format_chip(Chip::Held, hour(1940, 10, 5, 1)),
        "Held · 5 Oct 1940 · 01:00"
    );
    assert_eq!(format_chip(Chip::Reading, start), "Reading · 12 Mar 1941");
    assert_eq!(format_date_range(start, start + 3), "12 Mar 1941");
    assert_eq!(
        format_date_range(start, hour(1941, 3, 20, 1)),
        "12–20 Mar 1941"
    );
    assert_eq!(
        format_date_range(start, hour(1941, 5, 2, 1)),
        "12 Mar – 2 May 1941"
    );
    assert_eq!(
        format_date_range(start, hour(1942, 1, 1, 1)),
        "12 Mar 1941 – 1 Jan 1942"
    );
    assert_eq!(format_date_range(5, start), "Hour 5 – 12 Mar 1941");
    assert_eq!(
        format_hour_span(start, start + 3),
        "12 Mar 1941 · 14:00 to 17:00"
    );
    assert_eq!(
        format_hour_span(start, hour(1941, 3, 13, 2)),
        "12 Mar 1941 · 14:00 to 13 Mar 1941 · 02:00"
    );
    assert_eq!(year_tick(1941), "1941");
    assert_eq!(month_tick(4, None).as_deref(), Some("Apr"));
    assert_eq!(month_tick(4, Some(1941)).as_deref(), Some("Apr 1941"));
    let date = game_date(start).unwrap();
    assert_eq!(day_tick(date, false), "12 Mar");
    assert_eq!(day_tick(date, true), "12 Mar 1941");
    assert_eq!(month_name(13), "");
    assert_eq!(month_name(0), "");
    assert_eq!(month_tick(0, Some(1941)), None);
    assert_eq!(month_tick(13, None), None);
}
