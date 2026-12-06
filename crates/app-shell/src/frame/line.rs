use widget_core::date::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS, first_hour_of_month, game_date, short_month};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    Year,
    Month,
    Hour,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Level {
    pub unit: Unit,
    pub every: i32,
    pub hours: f64,
}

const YEAR: f64 = (DAYS_PER_YEAR * HOURS_PER_DAY) as f64;
const MONTH: f64 = YEAR / MONTH_LENGTHS.len() as f64;
const DAY: f64 = HOURS_PER_DAY as f64;
const WEEK: i32 = HOURS_PER_DAY * 7;
const DECADE: i32 = 10;
const LUSTRUM: i32 = 5;
const QUARTER: i32 = 3;
const WATCH: i32 = 6;

pub const LEVELS: [Level; 9] = [
    Level { unit: Unit::Year, every: DECADE, hours: YEAR * DECADE as f64 },
    Level { unit: Unit::Year, every: LUSTRUM, hours: YEAR * LUSTRUM as f64 },
    Level { unit: Unit::Year, every: 1, hours: YEAR },
    Level { unit: Unit::Month, every: QUARTER, hours: MONTH * QUARTER as f64 },
    Level { unit: Unit::Month, every: 1, hours: MONTH },
    Level { unit: Unit::Hour, every: WEEK, hours: WEEK as f64 },
    Level { unit: Unit::Hour, every: HOURS_PER_DAY, hours: DAY },
    Level { unit: Unit::Hour, every: WATCH, hours: WATCH as f64 },
    Level { unit: Unit::Hour, every: 1, hours: 1.0 },
];

const PARENT: [Option<usize>; LEVELS.len()] = [None, Some(0), Some(0), Some(2), Some(2), Some(4), Some(4), Some(6), Some(6)];

pub fn parent(level: usize) -> Option<usize> {
    PARENT.get(level).copied().flatten()
}

pub fn boundaries(level: Level, from: f64, to: f64) -> Vec<f64> {
    let mut out = Vec::new();
    if level.unit == Unit::Hour {
        let every = f64::from(level.every);
        let epoch = f64::from(HOUR_EPOCH);
        let mut h = ((from - epoch) / every).ceil() * every + epoch;
        while h <= to {
            out.push(h);
            h += every;
        }
        return out;
    }
    let Some(start) = game_date(from.floor() as i32) else { return out };
    let (mut year, mut month) = (start.year, i32::from(start.month) - 1);
    match level.unit {
        Unit::Year => {
            year = year.div_euclid(level.every) * level.every;
            month = 0;
        }
        _ => month = month.div_euclid(level.every) * level.every,
    }
    let months = MONTH_LENGTHS.len() as i32;
    while let Some(h) = u8::try_from(month + 1).ok().and_then(|m| first_hour_of_month(year, m)).map(f64::from) {
        if h > to {
            break;
        }
        if h >= from {
            out.push(h);
        }
        match level.unit {
            Unit::Year => year += level.every,
            _ => {
                month += level.every;
                year += month.div_euclid(months);
                month = month.rem_euclid(months);
            }
        }
    }
    out
}

pub fn label(level: Level, hour: f64) -> String {
    let Some(d) = game_date(hour.floor() as i32) else { return String::new() };
    match level.unit {
        Unit::Year => d.year.to_string(),
        Unit::Month => short_month(d.month).to_owned(),
        Unit::Hour if level.every >= HOURS_PER_DAY => d.day.to_string(),
        Unit::Hour => widget_core::date::format_time(d.hour - 1),
    }
}

pub fn major(level: Level, hour: f64) -> String {
    let Some(d) = game_date(hour.floor() as i32) else { return String::new() };
    match level.unit {
        Unit::Year | Unit::Month => d.year.to_string(),
        Unit::Hour if level.every >= HOURS_PER_DAY => format!("{} {}", short_month(d.month), d.year),
        Unit::Hour => format!("{} {} {}", d.day, short_month(d.month), d.year),
    }
}

pub fn span_label(hours: f64) -> String {
    let near = |unit: f64| hours >= unit * 1.5;
    if near(YEAR) {
        format!("{} yr", (hours / YEAR).round())
    } else if near(MONTH) {
        format!("{} mo", (hours / MONTH).round())
    } else if near(f64::from(WEEK)) {
        format!("{} wk", (hours / f64::from(WEEK)).round())
    } else if hours >= DAY * 2.0 {
        format!("{} d", (hours / DAY).round())
    } else {
        format!("{} h", hours.round())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Extent {
    pub first: f64,
    pub last: f64,
}

impl Extent {
    pub fn span(&self) -> f64 {
        (self.last - self.first).max(1.0)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub from: f64,
    pub to: f64,
}

impl View {
    pub fn whole(extent: Extent) -> View {
        View { from: extent.first, to: extent.first + extent.span() }
    }

    pub fn span(&self) -> f64 {
        (self.to - self.from).max(f64::MIN_POSITIVE)
    }

    pub fn within(self, extent: Extent, least: f64) -> View {
        let span = self.span().clamp(least.min(extent.span()), extent.span());
        let from = self.from.clamp(extent.first, extent.first + extent.span() - span);
        View { from, to: from + span }
    }

    pub fn zoomed_at(self, hour: f64, fraction: f64, factor: f64, extent: Extent, least: f64) -> View {
        let span = (self.span() * factor).clamp(least.min(extent.span()), extent.span());
        let from = hour - fraction.clamp(0.0, 1.0) * span;
        View { from, to: from + span }.within(extent, least)
    }

    pub fn spanning(self, span: f64, around: f64, anchor: f64, extent: Extent, least: f64) -> View {
        let span = span.clamp(least.min(extent.span()), extent.span());
        let from = if around >= self.from && around <= self.to { around - (around - self.from) / self.span() * span } else { around - anchor * span };
        View { from, to: from + span }.within(extent, least)
    }

    pub fn shown(&self, hour: f64) -> bool {
        hour >= self.from && hour <= self.to
    }

    pub fn eased(self, goal: View, keep: f64) -> View {
        let k = keep.clamp(0.0, 1.0);
        let next = View { from: goal.from + (self.from - goal.from) * k, to: goal.to + (self.to - goal.to) * k };
        let close = (next.from - goal.from).abs().max((next.to - goal.to).abs()) < goal.span() * 1e-4;
        if close { goal } else { next }
    }
}

pub fn zoom_position(span: f64, extent: Extent, least: f64) -> f64 {
    let least = least.min(extent.span());
    let range = (extent.span() / least).ln();
    if range <= 0.0 {
        return 0.0;
    }
    (1.0 - (span / least).ln() / range).clamp(0.0, 1.0)
}

pub fn span_at(position: f64, extent: Extent, least: f64) -> f64 {
    let least = least.min(extent.span());
    least * (extent.span() / least).powf(1.0 - position.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scale {
    pub left: f32,
    pub width: f32,
    pub view: View,
}

impl Scale {
    pub fn x(&self, hour: f64) -> f32 {
        self.left + ((hour - self.view.from) / self.view.span()) as f32 * self.width
    }

    pub fn hour(&self, x: f32) -> f64 {
        self.view.from + f64::from((x - self.left) / self.width.max(f32::MIN_POSITIVE)) * self.view.span()
    }

    pub fn label_level(&self, gap: f32) -> usize {
        let per_hour = f64::from(self.width) / self.view.span();
        (0..LEVELS.len()).rev().find(|&at| LEVELS[at].hours * per_hour >= f64::from(gap)).unwrap_or(0)
    }

    pub fn minor_level(&self, label: usize, gap: f32) -> Option<usize> {
        let per_hour = f64::from(self.width) / self.view.span();
        (label + 1..LEVELS.len()).rev().find(|&at| LEVELS[at].hours * per_hour >= f64::from(gap))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hour(year: i32, month: u8, day: u8) -> f64 {
        f64::from(widget_core::date::engine_hour(widget_core::date::GameDate { year, month, day, hour: 1 }).expect("a date in the calendar"))
    }

    #[test]
    fn year_and_month_boundaries_fall_on_the_first_hour_of_the_game_calendar() {
        let (from, to) = (hour(1936, 1, 1), hour(1941, 6, 14));
        let years: Vec<String> = boundaries(LEVELS[2], from, to).into_iter().map(|h| major(LEVELS[2], h)).collect();
        assert_eq!(years, ["1936", "1937", "1938", "1939", "1940", "1941"]);
        let months = boundaries(LEVELS[4], hour(1939, 11, 3), hour(1940, 3, 1));
        let names: Vec<String> = months.iter().map(|&h| label(LEVELS[4], h)).collect();
        assert_eq!(names, ["Dec", "Jan", "Feb", "Mar"], "February has 28 days every year and the boundary on 1 Mar is kept");
        let decades = boundaries(LEVELS[0], hour(1936, 1, 1), hour(1960, 1, 1));
        assert_eq!(decades.iter().map(|&h| label(LEVELS[0], h)).collect::<Vec<_>>(), ["1940", "1950", "1960"]);
    }

    #[test]
    fn hour_boundaries_align_to_the_game_day() {
        let start = hour(1940, 5, 10) + 3.0;
        let days = boundaries(LEVELS[6], start, start + 72.0);
        assert_eq!(days.len(), 3);
        assert!(days.iter().all(|&h| game_date(h as i32).is_some_and(|d| d.hour == 1)), "each day tick is the day's first hour");
        let watches = boundaries(LEVELS[7], hour(1940, 5, 10), hour(1940, 5, 10) + 23.0);
        assert_eq!(watches.iter().map(|&h| label(LEVELS[7], h)).collect::<Vec<_>>(), ["00:00", "06:00", "12:00", "18:00"]);
    }

    #[test]
    fn zoom_maps_the_slider_logarithmically_between_the_least_span_and_the_whole_recording() {
        let extent = Extent { first: hour(1936, 1, 1), last: hour(1946, 1, 1) };
        let least = 12.0;
        assert!((zoom_position(extent.span(), extent, least)).abs() < 1e-9, "the whole recording is fully zoomed out");
        assert!((zoom_position(least, extent, least) - 1.0).abs() < 1e-9);
        for position in [0.0, 0.25, 0.5, 0.9, 1.0] {
            assert!((zoom_position(span_at(position, extent, least), extent, least) - position).abs() < 1e-9);
        }
        assert_eq!(span_label(extent.span()), "10 yr");
        assert_eq!(span_label(DAY * 3.0), "3 d");
        assert_eq!(span_label(least), "12 h");
    }

    #[test]
    fn a_zoom_keeps_the_hour_under_the_pointer_and_never_leaves_the_recording() {
        let extent = Extent { first: 0.0, last: 10_000.0 };
        let whole = View::whole(extent);
        let zoomed = whole.zoomed_at(2_500.0, 0.25, 0.1, extent, 12.0);
        assert!((zoomed.span() - 1_000.0).abs() < 1e-9);
        assert!((zoomed.from + 0.25 * zoomed.span() - 2_500.0).abs() < 1e-9, "the pointer's hour stays under the pointer");
        let edge = whole.zoomed_at(9_990.0, 0.999, 0.1, extent, 12.0);
        assert!(edge.to <= extent.last + 1e-9 && edge.from >= extent.first, "{edge:?}");
        let tight = whole.zoomed_at(5_000.0, 0.5, 1e-9, extent, 12.0);
        assert!((tight.span() - 12.0).abs() < 1e-9, "never narrower than the least span");
        let tiny = Extent { first: 0.0, last: 4.0 };
        assert!((View::whole(tiny).zoomed_at(2.0, 0.5, 0.1, tiny, 12.0).span() - 4.0).abs() < 1e-9, "a recording shorter than the least span shows whole");
    }

    #[test]
    fn ticks_thin_out_to_the_level_whose_labels_fit() {
        let extent = Extent { first: hour(1936, 1, 1), last: hour(1948, 1, 1) };
        let scale = Scale { left: 14.0, width: 1_200.0, view: View::whole(extent) };
        let level = scale.label_level(70.0);
        assert_eq!(LEVELS[level].unit, Unit::Year, "twelve years over 1,200 px label every year");
        assert!(scale.minor_level(level, 6.0).is_some_and(|m| LEVELS[m].unit == Unit::Month));
        let narrow = Scale { width: 300.0, ..scale };
        assert_eq!(LEVELS[narrow.label_level(70.0)].every, LUSTRUM);
        let at = hour(1941, 3, 14);
        assert!((scale.hour(scale.x(at)) - at).abs() < 0.05, "an hour maps to a point and back within a twentieth of an hour");
    }
}
