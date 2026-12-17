use widget_core::date::{format_time, game_date, short_month};
pub use widget_core::date_axis::{Step, Unit, boundaries};

pub use widget_core::date::span_label;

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

    pub fn eased(self, goal: View, keep: f64, snap: f64) -> View {
        let k = keep.clamp(0.0, 1.0);
        let next = View { from: goal.from + (self.from - goal.from) * k, to: goal.to + (self.to - goal.to) * k };
        let close = (next.from - goal.from).abs().max((next.to - goal.to).abs()) < goal.span() * snap;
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
