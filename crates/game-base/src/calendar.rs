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

#[cfg(test)]
mod tests {
    use super::*;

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
