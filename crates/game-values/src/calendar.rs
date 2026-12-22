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

pub fn month_zero_based(engine_hour: i32) -> i32 {
    let mut day = (engine_hour.wrapping_sub(HOUR_EPOCH) / HOURS_PER_DAY) % DAYS_PER_YEAR - MONTH_LENGTHS[0];
    let mut month = 0;
    while day >= 0 && month < 11 {
        month += 1;
        day -= MONTH_LENGTHS[month as usize];
    }
    month
}

pub fn month_bucket(engine_hour: i32) -> i32 {
    let years = engine_hour.wrapping_sub(HOUR_EPOCH) / (HOURS_PER_DAY * DAYS_PER_YEAR);
    month_zero_based(engine_hour).wrapping_add(years.wrapping_mul(12))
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
pub const QUARTERS_PER_YEAR: u8 = 4;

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
