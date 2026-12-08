use widget_core::date::{DAYS_PER_YEAR, HOURS_PER_DAY, MONTH_LENGTHS, format_time, game_date, short_month};
pub use widget_core::date_axis::{Step, Unit, boundaries};

const YEAR: f64 = (DAYS_PER_YEAR * HOURS_PER_DAY) as f64;
const MONTH: f64 = YEAR / MONTH_LENGTHS.len() as f64;
const DAY: f64 = HOURS_PER_DAY as f64;
const WEEK: i32 = HOURS_PER_DAY * 7;

pub fn label(step: Step, hour: f64) -> String {
    let Some(d) = game_date(hour.floor() as i32) else { return String::new() };
    match step.unit {
        Unit::Year => d.year.to_string(),
        Unit::Month => short_month(d.month).to_owned(),
        Unit::Day => d.day.to_string(),
        Unit::Hour => format_time(d.hour.saturating_sub(1)),
    }
}

pub fn major(step: Step, hour: f64) -> String {
    let Some(d) = game_date(hour.floor() as i32) else { return String::new() };
    match step.unit {
        Unit::Year | Unit::Month => d.year.to_string(),
        Unit::Day => format!("{} {}", short_month(d.month), d.year),
        Unit::Hour => format!("{} {} {}", d.day, short_month(d.month), d.year),
    }
}

fn widest(step: Step) -> &'static str {
    match step.unit {
        Unit::Year => "1940",
        Unit::Month => "May",
        Unit::Day => "28",
        Unit::Hour => "18:00",
    }
}

pub fn span_label(hours: f64) -> String {
    let near = |unit: f64| hours >= unit * 1.5;
    if near(YEAR) {
        format!("{} Yr", (hours / YEAR).round())
    } else if near(MONTH) {
        format!("{} Mo", (hours / MONTH).round())
    } else if near(f64::from(WEEK)) {
        format!("{} Wk", (hours / f64::from(WEEK)).round())
    } else if hours >= DAY * 2.0 {
        format!("{} D", (hours / DAY).round())
    } else {
        format!("{} H", hours.round())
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

    fn per_hour(&self) -> f64 {
        f64::from(self.width) / self.view.span()
    }

    pub fn label_step(&self, ladder: &[Step], gap: f32, measure: impl Fn(&str) -> f32) -> Step {
        widget_core::date_axis::label_step(self.per_hour(), Unit::Hour, |s| measure(widest(s)), ladder, gap)
    }

    pub fn minor_step(&self, label: Step, ladder: &[Step], spacing: f32) -> Option<Step> {
        widget_core::date_axis::mark_step(label, self.per_hour(), ladder, spacing)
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
        let (year, month, decade) = (Step::new(Unit::Year, 1), Step::new(Unit::Month, 1), Step::new(Unit::Year, 10));
        let years: Vec<String> = boundaries(year, from, to).into_iter().map(|h| major(year, h)).collect();
        assert_eq!(years, ["1936", "1937", "1938", "1939", "1940", "1941"]);
        let months = boundaries(month, hour(1939, 11, 3), hour(1940, 3, 1));
        let names: Vec<String> = months.iter().map(|&h| label(month, h)).collect();
        assert_eq!(names, ["Dec", "Jan", "Feb", "Mar"], "February has 28 days every year and the boundary on 1 Mar is kept");
        let decades = boundaries(decade, hour(1936, 1, 1), hour(1960, 1, 1));
        assert_eq!(decades.iter().map(|&h| label(decade, h)).collect::<Vec<_>>(), ["1940", "1950", "1960"]);
    }

    #[test]
    fn hour_boundaries_align_to_the_game_day() {
        let start = hour(1940, 5, 10) + 3.0;
        let days = boundaries(Step::new(Unit::Day, 1), start, start + 72.0);
        assert_eq!(days.len(), 3);
        assert!(days.iter().all(|&h| game_date(h as i32).is_some_and(|d| d.hour == 1)), "each day tick is the day's first hour");
        let watch = Step::new(Unit::Hour, 6);
        let watches = boundaries(watch, hour(1940, 5, 10), hour(1940, 5, 10) + 23.0);
        assert_eq!(watches.iter().map(|&h| label(watch, h)).collect::<Vec<_>>(), ["00:00", "06:00", "12:00", "18:00"]);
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
        assert_eq!(span_label(extent.span()), "10 Yr");
        assert_eq!(span_label(DAY * 3.0), "3 D");
        assert_eq!(span_label(least), "12 H");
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
        let ladder = widget_core::date_axis::ladder(&scene_style::FamilyStyles::at(scene_style::Scale::ONE).date_axis);
        let measure = |s: &str| s.chars().count() as f32 * 7.0;
        let level = scale.label_step(&ladder, 8.0, measure);
        assert_eq!(level, Step::new(Unit::Month, 6), "twelve years over 1,200 px label each half year, the widest month name and the gap fitting");
        assert_eq!(scale.minor_step(level, &ladder, 4.0), Some(Step::new(Unit::Month, 3)), "the next finer step of the shared ladder marks between labels");
        let narrow = Scale { width: 300.0, ..scale };
        assert_eq!(narrow.label_step(&ladder, 8.0, measure), Step::new(Unit::Year, 2));
        let at = hour(1941, 3, 14);
        assert!((scale.hour(scale.x(at)) - at).abs() < 0.05, "an hour maps to a point and back within a twentieth of an hour");
    }
}
