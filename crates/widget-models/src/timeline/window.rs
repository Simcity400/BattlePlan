use super::model::{Scope, Shape, TimelineModel, end_of, pick, start_of, R, SHAPES};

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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub width: f32,
    pub pad: f32,
}

fn reach(m: &TimelineModel, now: i32) -> Option<(i32, i32)> {
    let first = m.runs.rows().next().and_then(start_of).and_then(|h| i32::try_from(h).ok())?;
    if m.open_runs().next().is_some() {
        return Some((first, now));
    }
    let after = |r: &widget_data::model::Row| {
        let end = end_of(r).and_then(|e| i32::try_from(e).ok())?;
        let event = r.cells.get(R::Shape.at()).and_then(|c| pick(SHAPES, c)) == Some(Shape::Event);
        Some(if event { end } else { end.saturating_add(1) })
    };
    let last = m.runs.rows().filter_map(after).max().unwrap_or(now);
    Some((first, last.min(now).max(first)))
}

pub fn full(m: &TimelineModel, room: Room) -> Span {
    let now = m.hour.saturating_add(1);
    let whole = Span { start: m.spec.0.first, end: now.max(m.spec.0.first.saturating_add(1)) };
    let (Scope::Campaign, Some((lo, hi))) = (m.spec.0.scope, reach(m, now)) else { return whole };
    let per_px = f64::from(hi.saturating_sub(lo).max(1)) / f64::from((room.width - room.pad - room.pad).max(1.0));
    let pad = (f64::from(room.pad.max(0.0)) * per_px).ceil() as i32;
    let start = lo.saturating_sub(pad);
    let end = hi.saturating_add(pad).min(now).max(hi);
    Span { start, end: end.max(start.saturating_add(1)) }
}

pub fn clamp(all: Span, span: i32, end: Option<i32>) -> Span {
    let span = span.clamp(1, all.hours().max(1));
    let end = end.map_or(all.end, |e| e.min(all.end));
    let start = end.saturating_sub(span).max(all.start);
    Span { start, end: start + span }
}

pub fn shown(m: &TimelineModel, zoom: Option<&Zoom>, room: Room) -> Span {
    let all = full(m, room);
    if let Some(z) = zoom {
        return clamp(all, z.span, z.end);
    }
    let limit = match m.spec.0.scope {
        Scope::Campaign => i32::MAX,
        Scope::Trailing(h) => i32::try_from(h).unwrap_or(i32::MAX),
    };
    let mut window = clamp(all, limit, None);
    let first_day = window.start.saturating_add(widget_data::date::HOURS_PER_DAY.min(limit));
    window.end = window.end.max(first_day);
    window
}

pub fn settled(m: &TimelineModel, zoom: Option<&Zoom>, room: Room) -> Option<Zoom> {
    let z = zoom?;
    let all = full(m, room);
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
