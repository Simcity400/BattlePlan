use game_base::calendar::{first_hour_of_month, game_date};

use crate::model::{Scope, TimelineModel, start_of};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: i32,
    pub end: i32,
}

impl Span {
    pub fn hours(self) -> i32 {
        self.end - self.start
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Zoom {
    pub span: i32,
    pub end: Option<i32>,
}

const QUARTER_MONTHS: u8 = 3;

fn quarter_of(hour: i32) -> Option<i32> {
    let date = game_date(hour)?;
    first_hour_of_month(date.year, date.month - (date.month - 1) % QUARTER_MONTHS)
}

pub fn first_shown(m: &TimelineModel) -> i32 {
    let first = m.spec.0.first;
    let bar = m.runs.rows().next().and_then(start_of).and_then(|h| i32::try_from(h).ok());
    bar.and_then(quarter_of).map_or(first, |q| q.max(first))
}

pub fn full(m: &TimelineModel) -> Span {
    let start = first_shown(m);
    Span { start, end: m.hour.saturating_add(1).max(start.saturating_add(1)) }
}

pub fn clamp(all: Span, span: i32, end: Option<i32>) -> Span {
    let span = span.clamp(1, all.hours().max(1));
    let end = end.map_or(all.end, |e| e.min(all.end));
    let start = end.saturating_sub(span).max(all.start);
    Span { start, end: start + span }
}

pub fn shown(m: &TimelineModel, zoom: Option<&Zoom>) -> Span {
    let all = full(m);
    match (zoom, m.spec.0.scope) {
        (Some(z), _) => clamp(all, z.span, z.end),
        (None, Scope::Campaign) => all,
        (None, Scope::Trailing(h)) => clamp(all, i32::try_from(h).unwrap_or(i32::MAX), None),
    }
}

pub fn settled(m: &TimelineModel, zoom: Option<&Zoom>) -> Option<Zoom> {
    let z = zoom?;
    let all = full(m);
    let span = z.span.clamp(1, all.hours().max(1));
    let end = z.end.map(|e| e.max(all.start.saturating_add(span))).filter(|&e| e < all.end);
    if span >= all.hours() && end.is_none() {
        return None;
    }
    Some(Zoom { span, end })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub bucket: i32,
    pub grain: f64,
}

impl Scale {
    pub fn of(span: Span, plot_width: f32) -> Option<Scale> {
        if !(plot_width.is_finite() && plot_width > 0.0) || span.hours() <= 0 {
            return None;
        }
        let per_px = f64::from(span.hours()) / f64::from(plot_width);
        let bucket = per_px.log2().floor();
        if !bucket.is_finite() {
            return None;
        }
        let bucket = bucket as i32;
        Some(Scale { bucket, grain: f64::from(bucket).exp2() })
    }

    pub fn coarse(self) -> f64 {
        self.grain + self.grain
    }

    pub fn px_at_least(self, hours: f64) -> f64 {
        hours / self.coarse()
    }
}

pub fn origin(span: Span) -> i32 {
    let quantum = u32::try_from(span.hours().max(1)).map_or(1, u32::next_power_of_two);
    let quantum = i64::from(quantum);
    i32::try_from(i64::from(span.start) - i64::from(span.start).rem_euclid(quantum)).unwrap_or(span.start)
}

pub fn hours_px(span: Span, plot: (f32, f32)) -> f64 {
    f64::from(plot.1 - plot.0) / f64::from(span.hours().max(1))
}

pub fn x_of(span: Span, plot: (f32, f32), hour: i32) -> f32 {
    plot.0 + (f64::from(hour - span.start) * hours_px(span, plot)) as f32
}

pub fn hour_at(span: Span, plot: (f32, f32), x: f32) -> i32 {
    let per = hours_px(span, plot);
    if per <= 0.0 {
        return span.start;
    }
    let h = f64::from(span.start) + f64::from(x.clamp(plot.0, plot.1) - plot.0) / per;
    (h.floor() as i64).clamp(i64::from(span.start), i64::from(span.end - 1)) as i32
}
