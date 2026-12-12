pub use game_base::calendar::{
    DAYS_PER_WEEK, DAYS_PER_YEAR, GameDate, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS, MONTH_NAMES, engine_hour,
    first_hour_of_month, game_date,
};

pub fn grouped(hour: i32) -> String {
    let digits = hour.unsigned_abs().to_string();
    let mut out = String::new();
    if hour < 0 {
        out.push('-');
    }
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn unknown_hour(hour: i32) -> String {
    format!("Hour {}", grouped(hour))
}

fn named_month(month: u8) -> Option<&'static str> {
    MONTH_NAMES.get(usize::from(month.checked_sub(1)?)).copied()
}

pub fn month_name(month: u8) -> &'static str {
    named_month(month).unwrap_or_default()
}

pub fn short_month(month: u8) -> &'static str {
    let name = month_name(month);
    &name[..name.len().min(3)]
}

pub fn clock(hour: i32) -> Option<GameDate> {
    let date = game_date(hour)?;
    if i32::from(date.hour) < HOURS_PER_DAY {
        return Some(date);
    }
    game_date(hour.checked_add(1)?).map(|next| GameDate { hour: 0, ..next })
}

pub fn format_time(hour_of_day: u8) -> String {
    format!("{hour_of_day:02}:00")
}

pub fn format_date(date: GameDate) -> String {
    format!("{} {} {}", date.day, short_month(date.month), date.year)
}

pub fn format_long_date(date: GameDate) -> String {
    format!("{} {} {}", date.day, month_name(date.month), date.year)
}

pub fn format_date_time(hour: i32) -> String {
    match clock(hour) {
        Some(date) => format!("{} · {}", format_date(date), format_time(date.hour)),
        None => unknown_hour(hour),
    }
}

pub const WIDEST_DAY: &str = "30 Sep 1948";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Day,
    Month,
    Year,
    Time,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedPart {
    pub part: Part,
    pub text: String,
    pub x: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DateSlots {
    pub parts: Vec<PlacedPart>,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotWidths {
    pub day: f32,
    pub month: f32,
    pub gap: f32,
}

impl SlotWidths {
    pub fn measure(gap: f32, width: impl Fn(Part, &str) -> f32) -> Self {
        let widest = |part: Part, texts: &mut dyn Iterator<Item = String>| texts.map(|t| width(part, &t)).fold(0.0_f32, f32::max);
        Self { day: widest(Part::Day, &mut (1..=31).map(|d: u8| d.to_string())), month: widest(Part::Month, &mut (1..=12).map(|m: u8| short_month(m).to_owned())), gap }
    }
}

pub fn date_slots(hour: i32, year: bool, time: bool, gap: f32, width: impl Fn(Part, &str) -> f32) -> Option<DateSlots> {
    clock(hour)?;
    place_slots(hour, year, time, SlotWidths::measure(gap, &width), width)
}

pub fn place_slots(hour: i32, year: bool, time: bool, slots: SlotWidths, width: impl Fn(Part, &str) -> f32) -> Option<DateSlots> {
    let date = clock(hour)?;
    let SlotWidths { day: day_slot, month: month_slot, gap } = slots;
    let day = date.day.to_string();
    let mut parts = vec![
        PlacedPart { part: Part::Day, x: day_slot - width(Part::Day, &day), text: day },
        PlacedPart { part: Part::Month, text: short_month(date.month).to_owned(), x: day_slot + gap },
    ];
    let mut end = day_slot + gap + month_slot;
    if year {
        let text = date.year.to_string();
        let x = end + gap;
        end = x + width(Part::Year, &text);
        parts.push(PlacedPart { part: Part::Year, text, x });
    }
    if time {
        let text = format!("· {}", format_time(date.hour));
        let x = end + gap;
        end = x + width(Part::Time, &text);
        parts.push(PlacedPart { part: Part::Time, text, x });
    }
    Some(DateSlots { parts, width: end })
}

pub fn format_day(hour: i32) -> String {
    match clock(hour) {
        Some(date) => format_date(date),
        None => unknown_hour(hour),
    }
}

pub fn format_transport_date(hour: i32) -> String {
    match clock(hour) {
        Some(date) => format_long_date(date),
        None => unknown_hour(hour),
    }
}

pub fn format_date_range(first: i32, last: i32) -> String {
    let (Some(start), Some(end)) = (clock(first), clock(last)) else {
        return format!("{} – {}", format_day(first), format_day(last));
    };
    let same_month = start.year == end.year && start.month == end.month;
    if same_month && start.day == end.day {
        return format_date(start);
    }
    if same_month {
        return format!(
            "{}–{} {} {}",
            start.day,
            end.day,
            short_month(end.month),
            end.year
        );
    }
    if start.year == end.year {
        return format!(
            "{} {} – {} {} {}",
            start.day,
            short_month(start.month),
            end.day,
            short_month(end.month),
            end.year
        );
    }
    format!("{} – {}", format_date(start), format_date(end))
}

pub fn format_hour_span(first: i32, last: i32) -> String {
    match (clock(first), clock(last)) {
        (Some(start), Some(end))
            if (start.year, start.month, start.day) == (end.year, end.month, end.day) =>
        {
            format!(
                "{} · {} to {}",
                format_date(start),
                format_time(start.hour),
                format_time(end.hour)
            )
        }
        _ => format!("{} to {}", format_date_time(first), format_date_time(last)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateParts {
    pub day_month: String,
    pub year: String,
    pub full: String,
    pub hover: String,
}

pub fn date_parts(hour: i32) -> Option<DateParts> {
    let date = clock(hour)?;
    let day_month = format!("{} {}", date.day, short_month(date.month));
    let year = date.year.to_string();
    Some(DateParts {
        full: format!("{day_month} {year}"),
        hover: format_date_time(hour),
        day_month,
        year,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Chip {
    Held,
    Reading,
}

pub fn format_chip(chip: Chip, hour: i32) -> String {
    let lead = match chip {
        Chip::Held => "Held",
        Chip::Reading => "Reading",
    };
    match chip {
        Chip::Held => format!("{lead} · {}", format_date_time(hour)),
        Chip::Reading => format!("{lead} · {}", format_day(hour)),
    }
}

pub fn format_hour_of_day(hour: i32) -> Option<String> {
    clock(hour).map(|date| format_time(date.hour))
}

pub fn short_year(year: i32) -> String {
    format!("'{:02}", year.rem_euclid(100))
}

const QUARTER_MONTHS: u8 = 3;

pub fn quarter_of(hour: i32) -> Option<i32> {
    let date = game_date(hour)?;
    first_hour_of_month(date.year, date.month - (date.month - 1) % QUARTER_MONTHS)
}

const MONTHS_FROM_DAYS: i32 = 60;
const DAYS_PER_MONTH: f64 = 30.4;

pub fn lasted(hours: i32) -> String {
    let days = hours.max(0) / HOURS_PER_DAY;
    let plural = |n: &str, one: &str, many: &str| if n == "1" { format!("{n} {one}") } else { format!("{n} {many}") };
    if days >= DAYS_PER_YEAR {
        let tenths = (days * 10 + DAYS_PER_YEAR / 2) / DAYS_PER_YEAR;
        let n = if tenths % 10 == 0 { (tenths / 10).to_string() } else { format!("{}.{}", tenths / 10, tenths % 10) };
        plural(&n, "Year", "Years")
    } else if days >= MONTHS_FROM_DAYS {
        plural(&((f64::from(days) / DAYS_PER_MONTH).round() as i32).to_string(), "Month", "Months")
    } else {
        plural(&days.to_string(), "Day", "Days")
    }
}

pub fn span_label(hours: f64) -> String {
    let year = f64::from(DAYS_PER_YEAR * HOURS_PER_DAY);
    let month = year / MONTH_LENGTHS.len() as f64;
    let week = f64::from(DAYS_PER_WEEK * HOURS_PER_DAY);
    let day = f64::from(HOURS_PER_DAY);
    let near = |unit: f64| hours >= unit * 1.5;
    if near(year) {
        format!("{} Yr", (hours / year).round())
    } else if near(month) {
        format!("{} Mo", (hours / month).round())
    } else if near(week) {
        format!("{} Wk", (hours / week).round())
    } else if hours >= day * 2.0 {
        format!("{} D", (hours / day).round())
    } else {
        format!("{} H", hours.round())
    }
}

pub fn missing_time(hours: i64) -> String {
    let day = i64::from(HOURS_PER_DAY);
    if hours < day + day {
        if hours == 1 { "1 hour".to_owned() } else { format!("{hours} hours") }
    } else {
        format!("{} days", (hours + day / 2) / day)
    }
}

pub fn year_tick(year: i32) -> String {
    year.to_string()
}

pub fn month_tick(month: u8, year: Option<i32>) -> Option<String> {
    named_month(month)?;
    Some(match year {
        Some(year) => format!("{} {year}", short_month(month)),
        None => short_month(month).to_owned(),
    })
}

pub fn day_tick(date: GameDate, with_year: bool) -> String {
    if with_year {
        format_date(date)
    } else {
        format!("{} {}", date.day, short_month(date.month))
    }
}

pub fn jump_label(hour: i32) -> String {
    match clock(hour) {
        Some(date) => format!("Jump to {}", format_date(date)),
        None => format!("Jump to hour {hour}"),
    }
}

#[cfg(test)]
mod tests;
