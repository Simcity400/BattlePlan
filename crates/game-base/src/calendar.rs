pub const HOUR_EPOCH: i32 = 43_800_000;
pub const MONTH_LENGTHS: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
pub const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub const HOURS_PER_DAY: i32 = 24;
pub const DAYS_PER_YEAR: i32 = 365;
pub const DAYS_PER_WEEK: i32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GameDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
}

pub fn game_date(engine_hour: i32) -> Option<GameDate> {
    let elapsed = engine_hour
        .checked_sub(HOUR_EPOCH)
        .filter(|elapsed| *elapsed >= 0)?;
    let days = elapsed / HOURS_PER_DAY;
    let year = days / DAYS_PER_YEAR;
    let mut day = days - year * DAYS_PER_YEAR;
    let mut month = 0;
    while day >= MONTH_LENGTHS[month] {
        day -= MONTH_LENGTHS[month];
        month += 1;
    }
    Some(GameDate {
        year,
        month: month as u8 + 1,
        day: day as u8 + 1,
        hour: (elapsed - days * HOURS_PER_DAY) as u8 + 1,
    })
}

pub fn engine_hour(date: GameDate) -> Option<i32> {
    let GameDate {
        year,
        month,
        day,
        hour,
    } = date;
    if year < 0
        || !(1..=12).contains(&month)
        || day < 1
        || i32::from(day) > MONTH_LENGTHS[usize::from(month) - 1]
        || !(1..=24).contains(&hour)
    {
        return None;
    }
    let before: i32 = MONTH_LENGTHS[..usize::from(month) - 1].iter().sum();
    let days = i64::from(year) * i64::from(DAYS_PER_YEAR) + i64::from(before) + i64::from(day) - 1;
    let hour = i64::from(HOUR_EPOCH) + days * i64::from(HOURS_PER_DAY) + i64::from(hour) - 1;
    i32::try_from(hour).ok()
}

pub fn first_hour_of_month(year: i32, month: u8) -> Option<i32> {
    engine_hour(GameDate {
        year,
        month,
        day: 1,
        hour: 1,
    })
}

pub fn month_index(engine_hour: i32) -> i32 {
    let days = (i64::from(engine_hour) - i64::from(HOUR_EPOCH)).div_euclid(i64::from(HOURS_PER_DAY));
    let year = days.div_euclid(i64::from(DAYS_PER_YEAR));
    let mut day = days.rem_euclid(i64::from(DAYS_PER_YEAR));
    let mut month = 0;
    while month < 11 && day >= i64::from(MONTH_LENGTHS[month]) {
        day -= i64::from(MONTH_LENGTHS[month]);
        month += 1;
    }
    i32::try_from(year * 12 + month as i64).unwrap_or(if year < 0 { i32::MIN } else { i32::MAX })
}

pub fn month_first_hour(index: i32) -> i32 {
    let (year, month) = (i64::from(index).div_euclid(12), index.rem_euclid(12) as usize);
    let before: i64 = MONTH_LENGTHS[..month].iter().map(|&d| i64::from(d)).sum();
    let hour = i64::from(HOUR_EPOCH) + (year * i64::from(DAYS_PER_YEAR) + before) * i64::from(HOURS_PER_DAY);
    i32::try_from(hour).unwrap_or(if hour < 0 { i32::MIN } else { i32::MAX })
}

pub fn month_last_hour(index: i32) -> i32 {
    month_first_hour(index.saturating_add(1)).saturating_sub(1)
}

pub fn month_year(index: i32) -> (i32, u8) {
    (index.div_euclid(12), index.rem_euclid(12) as u8 + 1)
}

pub fn month_name(month: u8) -> &'static str {
    MONTH_NAMES.get(usize::from(month).wrapping_sub(1)).copied().unwrap_or_default()
}

pub fn month_abbreviation(month: u8) -> &'static str {
    month_name(month).get(..3).unwrap_or_default()
}

pub const MONTHS_PER_QUARTER: u8 = 3;

pub fn year_months(year: i32) -> (i32, i32) {
    let months = MONTH_LENGTHS.len() as i32;
    (year * months, year * months + months - 1)
}

pub fn opens_quarter(month: u8) -> bool {
    matches!(month, 1 | 4 | 7 | 10)
}

pub fn year_in_century(year: i32) -> i32 {
    year.rem_euclid(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_follow_the_game_calendar_of_365_days_with_no_leap_day() {
        let at = |year: i32, month: u8, day: u8, hour: u8| engine_hour(GameDate { year, month, day, hour }).unwrap();
        let feb_1940 = month_index(at(1940, 2, 1, 1));
        assert_eq!(month_year(feb_1940), (1940, 2));
        assert_eq!(month_first_hour(feb_1940), at(1940, 2, 1, 1));
        assert_eq!(month_last_hour(feb_1940), at(1940, 2, 28, 24), "1940 is a leap year on the system calendar, but the game's February ends on the 28th");
        assert_eq!(month_index(at(1940, 2, 28, 24)), feb_1940);
        assert_eq!(month_index(at(1940, 3, 1, 1)), feb_1940 + 1, "the hour after the 28th of February is in March");
        for (year, month, last) in [(1936, 1, 31), (1936, 4, 30), (1939, 12, 31), (1944, 2, 28)] {
            let index = month_index(at(year, month, 15, 12));
            assert_eq!(month_year(index), (year, month));
            assert_eq!((month_first_hour(index), month_last_hour(index)), (at(year, month, 1, 1), at(year, month, last, 24)), "{year}-{month}");
            assert_eq!(month_index(month_last_hour(index) + 1), index + 1, "{year}-{month} ends where the next month begins");
        }
        assert_eq!(month_year(month_index(at(1939, 12, 31, 24)) + 1), (1940, 1), "December is followed by the next year's January");
        assert_eq!(month_index(HOUR_EPOCH - 1), -1, "an hour before the calendar's first day is in the month before it");
        assert_eq!(month_first_hour(-1), HOUR_EPOCH - 31 * HOURS_PER_DAY);
    }

    #[test]
    fn hours_and_dates_convert_both_ways() {
        let date = GameDate {
            year: 1941,
            month: 9,
            day: 14,
            hour: 8,
        };
        let hour = engine_hour(date).unwrap();
        assert_eq!(game_date(hour), Some(date));
        assert_eq!(
            game_date(HOUR_EPOCH),
            Some(GameDate {
                year: 0,
                month: 1,
                day: 1,
                hour: 1
            })
        );
        assert_eq!(game_date(HOUR_EPOCH - 1), None);
        assert_eq!(game_date(i32::MIN), None);
        for hour in [HOUR_EPOCH, HOUR_EPOCH + 8759, 60_759_360, i32::MAX] {
            assert_eq!(engine_hour(game_date(hour).unwrap()), Some(hour));
        }
        assert_eq!(
            engine_hour(GameDate {
                year: 1941,
                month: 2,
                day: 29,
                hour: 1
            }),
            None
        );
        assert_eq!(
            engine_hour(GameDate {
                year: 1941,
                month: 1,
                day: 1,
                hour: 0
            }),
            None
        );
        assert_eq!(
            engine_hour(GameDate {
                year: 300_000,
                month: 1,
                day: 1,
                hour: 1
            }),
            None
        );
    }
}
