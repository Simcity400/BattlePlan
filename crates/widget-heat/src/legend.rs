use widget_core::Resolve;
use std::borrow::Cow;
use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Color, Corners, GradientStyle, Key, Point, Rect, RectStyle, ShapedText, Tween};
use scene_style::{ColourRole, RampKind};
use widget_core::ctx::{Ctx, baseline};
use widget_core::format::format_compact;
use widget_core::model::Paint;
use widget_core::series::{Dealt, SeriesColours};
use widget_core::body::STATE_NOT_RECORDED;
use widget_core::paint::{Pattern, Swatch, draw_swatch, missing_cell_hatch, ramp_id};
use widget_core::{Fact, Format, Look, Out, Shown, Value};

use crate::scale::Ramp;
use crate::span::{Seen, Span};

pub(crate) const NOT_ACCOUNTED: &str = "Not accounted for";
pub const IDLE: &str = widget_core::missing::BLANK_VALUE;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    Fill(Color),
    Shade(Ramp, f32),
    Hatch,
    Missing,
    Unaccounted,
    Outline(Color),
    Own,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub label: String,
    pub look: Sample,
    pub art: Option<widget_core::Art>,
    pub id: Option<std::sync::Arc<str>>,
    pub hidden: bool,
}

impl Entry {
    pub fn key(label: &str, look: Sample) -> Self {
        Self { label: label.to_owned(), look, art: None, id: None, hidden: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RampKey {
    pub ramp: Ramp,
    pub reversed: bool,
    pub low: (String, Look),
    pub high: (String, Look),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Legend {
    pub states: Vec<Entry>,
    pub ramp: Option<RampKey>,
    pub unit: Option<String>,
    pub entries: Vec<Entry>,
    pub states_last: bool,
    pub open: bool,
}

pub fn kind_of(ramp: Ramp) -> RampKind {
    match ramp {
        Ramp::Sequential | Ramp::Status => RampKind::Sequential,
        Ramp::Diverging => RampKind::Diverging,
    }
}

pub fn categories(all: &[crate::scale::Category], tokens: &scene_style::Tokens) -> Dealt<Arc<str>> {
    let held = all.iter().filter_map(|c| match c.ramp_at() {
        Some((Ramp::Status, _)) => None,
        Some((ramp, t)) => Some((c.key.clone(), Paint::Recorded(tokens.ramp(kind_of(ramp)).at(t).into()))),
        None => c.paint.map(|p| (c.key.clone(), p)),
    });
    SeriesColours::new(tokens).deal(held.collect::<Vec<_>>())
}

pub fn category_paint(c: &crate::scale::Category, series: &Dealt<Arc<str>>) -> Option<Paint> {
    c.paint.and_then(|p| series.paint(&c.key, p))
}

pub(crate) fn category_colour(c: &crate::scale::Category, series: &Dealt<Arc<str>>, cx: &Ctx<'_>) -> Option<Color> {
    let colour = match (c.ramp_at(), c.paint) {
        (Some((Ramp::Status, t)), _) => status_colour(t, cx),
        (Some((ramp, t)), _) => cx.tokens.ramp(kind_of(ramp)).at(t).into(),
        (None, Some(_)) => return Some(category_paint(c, series).map_or_else(|| cx.ink(cx.styles.breakdown.other_mark), |p| p.resolve(cx.tokens))),
        (None, None) => return None,
    };
    let floored = cx.tokens.marks.floored(scene_style::Srgb8::new(colour.r(), colour.g(), colour.b()));
    Some(Color::rgba(floored.r, floored.g, floored.b, colour.a()))
}

pub(crate) fn status_colour(t: f32, cx: &Ctx<'_>) -> Color {
    let middle = cx.styles.heat_lanes.status_warn_ratio.clamp(f32::EPSILON, 1.0 - f32::EPSILON);
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let (bad, warn, good): (Color, Color, Color) = (cx.tokens.colour(ColourRole::StateBad).into(), cx.tokens.colour(ColourRole::StateCaution).into(), cx.tokens.colour(ColourRole::StateGood).into());
    let (a, b, f) = if t <= middle { (bad, warn, t / middle) } else { (warn, good, (t - middle) / (1.0 - middle)) };
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * f).round().clamp(0.0, f32::from(u8::MAX)) as u8;
    Color::rgba(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()), lerp(a.a(), b.a()))
}

pub fn shade(ramp: Ramp, t: f32, cx: &Ctx<'_>) -> RectStyle {
    match ramp {
        Ramp::Status => RectStyle::fill(status_colour(t, cx)),
        Ramp::Sequential | Ramp::Diverging => RectStyle::paint(scene_marks::Paint::Ramp { ramp: ramp_id(kind_of(ramp)), t: t.into(), alpha: 1.0 }),
    }
}

pub fn compact_text(v: &Value, format: &Format) -> (String, Look) {
    let f = Fact::new("", Cow::Borrowed(v), format);
    let t = f.text();
    let drawn = match v.measured() {
        Some(x) => format_compact(x, format).map_or_else(|_| t.drawn.clone(), |c| c.text),
        None => t.drawn.clone(),
    };
    (drawn, t.look)
}

pub(crate) fn ramp_key(span: &Span, format: &Format, ends: Option<(&str, &str)>) -> RampKey {
    match ends {
        Some((low, high)) => RampKey { ramp: span.ramp, reversed: span.reversed, low: (low.to_owned(), Look::Figure), high: (high.to_owned(), Look::Figure) },
        None => RampKey { ramp: span.ramp, reversed: span.reversed, low: compact_text(&span.low, format), high: compact_text(&span.high, format) },
    }
}

pub fn states(seen: &Seen, idle: bool) -> Vec<Entry> {
    let mut entries = Vec::new();
    let _ = idle;
    if seen.unaccounted {
        entries.push(Entry::key(NOT_ACCOUNTED, Sample::Unaccounted));
    }
    if seen.gap {
        entries.push(Entry::key(STATE_NOT_RECORDED, Sample::Hatch));
    }
    entries
}

impl Legend {
    pub(crate) fn category_swatch(&self, key: &str) -> Option<Swatch> {
        let entry = self.entries.iter().find(|e| e.id.as_deref() == Some(key))?;
        match entry.look {
            Sample::Fill(colour) => Some(Swatch::Legend(colour, Pattern::Solid)),
            Sample::Outline(colour) if colour != Color::TRANSPARENT => Some(Swatch::Legend(colour, Pattern::Outlined)),
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ramp.is_none() && self.entries.is_empty() && self.states.is_empty() && self.unit.is_none()
    }

    pub fn drawn(&self) -> Vec<(&'static str, Shown)> {
        self.ramp.iter().flat_map(|r| [("range low", Shown::of(r.low.1)), ("range high", Shown::of(r.high.1))]).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Ramp { rect: Rect, ramp: Ramp, reversed: bool, radius: f32 },
    Swatch { rect: Rect, look: Sample },
    Flag { rect: Rect, art: widget_core::Art },
    Text { origin: Point, text: ShapedText, ink: Color },
    Strike { from: (f32, f32), y: f32, ink: Color },
}

fn high_label(r: &RampKey, unit: Option<&str>) -> String {
    match unit {
        Some(u) if !r.high.0.ends_with(u) => format!("{} {u}", r.high.0),
        _ => r.high.0.clone(),
    }
}

fn ramp_bar_width(ramp: Ramp, step: f32, cx: &Ctx<'_>) -> f32 {
    let n = cx.tokens.ramp(kind_of(ramp)).steps().len().saturating_sub(1).max(1) as f32;
    n * step
}

enum Item<'a> {
    Ramp(&'a RampKey),
    Entry(&'a Entry),
}

fn item_width(item: &Item<'_>, unit: Option<&str>, step: f32, cx: &Ctx<'_>) -> f32 {
    let l = &cx.styles.legend;
    let font = cx.ty(l.font);
    match item {
        Item::Ramp(r) => cx.text.width(&r.low.0, &font) + l.swatch_gap + ramp_bar_width(r.ramp, step, cx) + l.swatch_gap + cx.text.width(&high_label(r, unit), &font),
        Item::Entry(e) => {
            let flag = if e.art.is_some() { cx.styles.frame.chip_flag_w + l.swatch_gap } else { 0.0 };
            l.swatch + l.swatch_gap + flag + cx.text.width(&e.label, &font)
        }
    }
}

fn items(legend: &Legend) -> Vec<Item<'_>> {
    let (first, last) = if legend.states_last { (&legend.entries, &legend.states) } else { (&legend.states, &legend.entries) };
    legend.ramp.iter().map(Item::Ramp).chain(first.iter().map(Item::Entry)).chain(last.iter().map(Item::Entry)).collect()
}

fn more(n: usize) -> String {
    widget_core::paint::more_label(n)
}

fn more_id() -> std::sync::Arc<str> {
    std::sync::Arc::from(widget_core::legend_toggle::MORE_ID)
}

pub fn lines(legend: &Legend, width: f32, max_lines: usize, step: f32, cx: &Ctx<'_>) -> usize {
    flow(legend, width, max_lines, step, cx).len().max(1)
}

fn folds(legend: &Legend, width: f32, max_lines: usize, step: f32, cx: &Ctx<'_>) -> bool {
    let shut = Legend { open: false, ..legend.clone() };
    flow(&shut, width, max_lines, step, cx).iter().map(Vec::len).sum::<usize>() < items(legend).len()
}

fn flow(legend: &Legend, width: f32, max_lines: usize, step: f32, cx: &Ctx<'_>) -> Vec<Vec<usize>> {
    let l = &cx.styles.legend;
    let font = cx.ty(l.font);
    let all = items(legend);
    let unit = legend.unit.as_deref();
    let mut widths: Vec<f32> = all.iter().map(|i| item_width(i, unit, step, cx)).collect();
    let open = legend.open && folds(legend, width, max_lines, step, cx);
    if open {
        widths.push(cx.text.width(widget_core::paint::FEWER, &font));
    }
    let max_lines = if open { usize::MAX } else { max_lines.max(1) };
    let mut out: Vec<Vec<usize>> = vec![Vec::new()];
    let mut x = 0.0f32;
    for (i, w) in widths.iter().enumerate() {
        let gap = if x > 0.0 { l.entry_gap } else { 0.0 };
        if x > 0.0 && x + gap + w > width {
            if out.len() == max_lines {
                break;
            }
            out.push(Vec::new());
            x = 0.0;
        }
        let gap = if x > 0.0 { l.entry_gap } else { 0.0 };
        x += gap + w;
        if let Some(line) = out.last_mut() {
            line.push(i);
        }
    }
    let shown: usize = out.iter().map(Vec::len).sum();
    if shown < all.len()
        && let Some(line) = out.last_mut()
    {
        let mut used: f32 = line.iter().map(|&i| widths[i]).sum::<f32>() + l.entry_gap * line.len().saturating_sub(1) as f32;
        loop {
            let hidden = all.len() - (out.iter().map(Vec::len).sum::<usize>());
            let note = l.entry_gap + cx.text.width(&more(hidden), &font);
            let line = out.last_mut().expect("a line");
            if used + note <= width || line.len() <= 1 {
                break;
            }
            if let Some(i) = line.pop() {
                used -= widths[i] + if line.is_empty() { 0.0 } else { l.entry_gap };
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Placed {
    pub marks: Vec<Mark>,
    pub ramp: bool,
    pub hits: Vec<(Rect, std::sync::Arc<str>, bool)>,
    pub more: Option<widget_core::paint::LegendEntry>,
}

impl Placed {
    pub fn tip(&self, id: &str) -> Option<widget_core::Tooltip> {
        if widget_core::legend_toggle::is_more(id) {
            return self.more_tip();
        }
        let (rect, ..) = self.hits.iter().find(|(_, hit, _)| &**hit == id)?;
        let entries: Vec<widget_core::paint::LegendEntry> = self.hits.iter().map(|(_, hit, hidden)| widget_core::paint::LegendEntry { id: Some(hit.clone()), hidden: *hidden, ..widget_core::paint::LegendEntry::default() }).collect();
        widget_core::paint::legend_tip(&entries, id, *rect)
    }

    pub fn more_tip(&self) -> Option<widget_core::Tooltip> {
        let rect = self.hits.iter().find(|(_, id, hidden)| *hidden && widget_core::legend_toggle::is_more(id)).map(|(r, ..)| *r)?;
        widget_core::paint::more_tip(self.more.as_slice(), rect)
    }

    pub fn spoken(&self, label: &str, id: &str) -> String {
        match &self.more {
            Some(more) if widget_core::legend_toggle::is_more(id) && label != widget_core::paint::FEWER => widget_core::legend_toggle::spoken(more),
            _ => label.to_owned(),
        }
    }
}

fn sample(look: Sample, cx: &Ctx<'_>) -> Swatch {
    let (colour, pattern) = match look {
        Sample::Fill(colour) => (colour, Pattern::Solid),
        Sample::Shade(Ramp::Status, t) => (status_colour(t, cx), Pattern::Solid),
        Sample::Shade(ramp, t) => (cx.tokens.ramp(kind_of(ramp)).at(t).into(), Pattern::Solid),
        Sample::Hatch => (cx.ink(cx.styles.missing.hatch_line), Pattern::Missing),
        Sample::Missing => (cx.ink(cx.styles.missing.hatch_line), Pattern::MissingCell),
        Sample::Unaccounted => (cx.ink(cx.styles.missing.hatch_ground), Pattern::Solid),
        Sample::Outline(colour) => {
            let ink = if colour == Color::TRANSPARENT { cx.ink(cx.styles.heat_lanes.track_ground) } else { colour };
            (ink, Pattern::Outlined)
        }
        Sample::Own => (cx.ink(cx.styles.heat_matrix.own_mark), Pattern::Dot),
    };
    Swatch::Legend(colour, pattern)
}

fn more_key(all: &[Item<'_>], shown: usize, cx: &Ctx<'_>) -> Option<widget_core::paint::LegendEntry> {
    let folded = all.get(shown..).filter(|items| !items.is_empty())?;
    let rows = folded.iter().map(|item| match item {
        Item::Entry(e) => {
            let look = if e.hidden { Sample::Outline(cx.ink(cx.styles.legend.hidden_ink)) } else { e.look };
            widget_core::paint::legend_row(&e.label, Some(sample(look, cx)), e.art.clone())
        }
        Item::Ramp(ramp) => widget_core::paint::legend_row(format!("{} – {}", ramp.low.0, ramp.high.0), None, None),
    });
    Some(widget_core::paint::legend_more(rows.collect()))
}

struct Pen<'a, 'c> {
    marks: Vec<Mark>,
    hits: Vec<(Rect, std::sync::Arc<str>, bool)>,
    cx: &'a Ctx<'c>,
    ink: Color,
    muted: Color,
    step: f32,
    radius: f32,
}

impl Pen<'_, '_> {
    fn text(&mut self, x: f32, band: (f32, f32), s: &str, room: f32, ink: Color) -> f32 {
        let t = self.cx.fit_whole(s, self.cx.styles.legend.font, room.max(0.0));
        let w = t.width;
        self.marks.push(Mark::Text { origin: Point::new(x.round(), baseline(band.0, band.1, &t)), text: t, ink });
        x + w
    }

    fn swatch(&mut self, x: f32, band: (f32, f32), look: Sample) -> f32 {
        let l = &self.cx.styles.legend;
        let middle = band.0 + f32::midpoint(band.1, 0.0);
        self.marks.push(Mark::Swatch { rect: Rect::from_size(x, (middle - f32::midpoint(l.swatch, 0.0)).round(), l.swatch, l.swatch), look });
        x + l.swatch + l.swatch_gap
    }

    fn item(&mut self, item: &Item<'_>, unit: Option<&str>, x: f32, band: (f32, f32), right: f32) -> f32 {
        let l = &self.cx.styles.legend;
        match item {
            Item::Ramp(k) => {
                let mut x = self.text(x, band, &k.low.0, right - x, self.ink);
                x += l.swatch_gap;
                let high = self.cx.text.width(&high_label(k, unit), &self.cx.ty(l.font));
                let bw = ramp_bar_width(k.ramp, self.step, self.cx).min((right - x - l.swatch_gap - high).floor()).max(l.swatch);
                let middle = band.0 + f32::midpoint(band.1, 0.0);
                self.marks.push(Mark::Ramp { rect: Rect::from_size(x, (middle - f32::midpoint(l.swatch, 0.0)).round(), bw, l.swatch), ramp: k.ramp, reversed: k.reversed, radius: self.radius });
                x += bw + l.swatch_gap;
                self.text(x, band, &high_label(k, unit), right - x, self.ink)
            }
            Item::Entry(e) => {
                let hidden = self.cx.ink(l.hidden_ink);
                let look = if e.hidden { Sample::Outline(hidden) } else { e.look };
                let start = x;
                let mut x = self.swatch(x, band, look);
                let f = &self.cx.styles.frame;
                if let Some(art) = &e.art
                    && x + f.chip_flag_w + l.swatch_gap < right
                {
                    let y = band.0 + f32::midpoint(band.1, -f.chip_flag_h);
                    let rect = Rect::from_size(x, y, f.chip_flag_w, f.chip_flag_h).round();
                    self.marks.push(Mark::Flag { rect, art: art.clone() });
                    x += f.chip_flag_w + l.swatch_gap;
                }
                let ink = if e.hidden { hidden } else { self.ink };
                let end = self.text(x, band, &e.label, right - x, ink);
                if e.hidden {
                    self.marks.push(Mark::Strike { from: (x.round(), end.round()), y: (band.0 + f32::midpoint(band.1, 0.0)).round(), ink });
                }
                if let Some(id) = &e.id {
                    self.hits.push((Rect::new(start, band.0, end, band.0 + band.1), id.clone(), e.hidden));
                }
                end
            }
        }
    }
}

pub fn place(legend: &Legend, rect: Rect, max_lines: usize, step: f32, ramp_radius: f32, cx: &Ctx<'_>) -> Placed {
    let l = &cx.styles.legend;
    let lines = flow(legend, rect.width(), max_lines, step, cx);
    let all = items(legend);
    let row_h = rect.height() / lines.len().max(1) as f32;
    let mut pen = Pen { marks: Vec::new(), hits: Vec::new(), cx, ink: cx.ink(l.ink), muted: cx.ink(l.hidden_ink), step, radius: ramp_radius };
    let unit = legend.unit.as_deref();
    let mut ramp = false;
    let shown: usize = lines.iter().flatten().filter(|&&i| i < all.len()).count();
    for (r, line) in lines.iter().enumerate() {
        let band = (rect.y0 + row_h * r as f32, row_h);
        let mut x = rect.x0;
        for &i in line {
            if x > rect.x0 {
                x += l.entry_gap;
            }
            let Some(item) = all.get(i) else {
                let muted = pen.muted;
                let end = pen.text(x, band, widget_core::paint::FEWER, rect.x1 - x, muted);
                pen.hits.push((Rect::new(x, band.0, end, band.0 + band.1), more_id(), false));
                x = end;
                continue;
            };
            ramp |= matches!(item, Item::Ramp(_));
            x = pen.item(item, unit, x, band, rect.x1);
        }
        if r + 1 == lines.len() && shown < all.len() {
            x += if x > rect.x0 { l.entry_gap } else { 0.0 };
            let muted = pen.muted;
            let end = pen.text(x, band, &more(all.len() - shown), rect.x1 - x, muted);
            pen.hits.push((Rect::new(x, band.0, end, band.0 + band.1), more_id(), true));
        }
    }
    Placed { marks: pen.marks, ramp, hits: pen.hits, more: more_key(&all, shown, cx) }
}

pub(crate) fn place_column(legend: &Legend, rect: Rect, row_h: f32, step: f32, ramp_radius: f32, cx: &Ctx<'_>) -> Placed {
    let l = &cx.styles.legend;
    let all = items(legend);
    let fit = ((rect.height() / row_h.max(1.0)).floor() as usize).max(1);
    let folded = all.len() > fit;
    let fit = if legend.open && folded { all.len() + 1 } else { fit };
    let hidden = all.len().saturating_sub(fit);
    let shown = if hidden > 0 { fit.saturating_sub(1) } else { all.len() };
    let mut pen = Pen { marks: Vec::new(), hits: Vec::new(), cx, ink: cx.ink(l.ink), muted: cx.ink(l.hidden_ink), step, radius: ramp_radius };
    let unit = legend.unit.as_deref();
    let mut ramp = false;
    for (r, item) in all.iter().take(shown).enumerate() {
        ramp |= matches!(item, Item::Ramp(_));
        pen.item(item, unit, rect.x0, (rect.y0 + row_h * r as f32, row_h), rect.x1);
    }
    let band = (rect.y0 + row_h * shown as f32, row_h);
    if hidden > 0 || legend.open && folded {
        let muted = pen.muted;
        let said = if hidden > 0 { more(all.len() - shown) } else { widget_core::paint::FEWER.to_owned() };
        let end = pen.text(rect.x0, band, &said, rect.width(), muted);
        pen.hits.push((Rect::new(rect.x0, band.0, end, band.0 + band.1), more_id(), hidden > 0));
    }
    Placed { marks: pen.marks, ramp, hits: pen.hits, more: more_key(&all, shown, cx) }
}

pub(crate) fn missing_hatch<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: impl Into<Tween<Rect>>, radius: f32, cx: &Ctx<'_>) {
    let rect = rect.into();
    if let Some(hatch) = missing_cell_hatch(rect.to, radius, cx) {
        out.b.hatch(key, rect, &hatch);
    }
}

fn status_bar<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, radius: f32, cx: &Ctx<'_>) {
    let middle = cx.styles.heat_lanes.status_warn_ratio;
    let mid = rect.x0 + rect.width() * middle;
    let stops = [(rect.x0, mid, 0.0, middle, Corners::ROUND_LEFT), (mid, rect.x1, middle, 1.0, Corners::ROUND_RIGHT)];
    for (j, (x0, x1, a, b, corners)) in stops.into_iter().enumerate() {
        let style = GradientStyle::new(status_colour(a, cx).into(), status_colour(b, cx).into(), true).radius(radius).corners(corners);
        out.b.gradient(key.child(j), Rect::new(x0, rect.y0, x1, rect.y1), &style);
    }
}

pub fn own_mark<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, radius: f32, cx: &Ctx<'_>) {
    let dot = Swatch::Legend(cx.ink(cx.styles.heat_matrix.own_mark), Pattern::Dot);
    draw_swatch(&mut out.b, key, rect, dot, radius, cx);
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, marks: &[Mark], cx: &Ctx<'_>) {
    let l = &cx.styles.legend;
    let radius = cx.radius(l.swatch_radius).min(l.swatch_radius_max);
    for (i, m) in marks.iter().enumerate() {
        let k = key.child(i);
        match m {
            Mark::Ramp { rect, ramp: Ramp::Status, radius: r, .. } => status_bar(out, k, *rect, *r, cx),
            Mark::Ramp { rect, ramp, reversed, radius: r } => {
                let mut steps = cx.tokens.ramp(kind_of(*ramp)).steps().to_vec();
                if *reversed {
                    steps.reverse();
                }
                let segs = steps.len().saturating_sub(1);
                if segs == 0 {
                    continue;
                }
                let w = rect.width() / segs as f32;
                for j in 0..segs {
                    let x0 = rect.x0 + w * j as f32;
                    let x1 = if j + 1 == segs { rect.x1 } else { rect.x0 + w * (j + 1) as f32 };
                    let corners = match (j == 0, j + 1 == segs) {
                        (true, true) => Corners::ROUND,
                        (true, false) => Corners::ROUND_LEFT,
                        (false, true) => Corners::ROUND_RIGHT,
                        (false, false) => Corners::SQUARE,
                    };
                    let seg_r = if corners == Corners::SQUARE { 0.0 } else { *r };
                    let style = GradientStyle::new(steps[j].into(), steps[j + 1].into(), true).radius(seg_r).corners(corners);
                    out.b.gradient(k.child(j), Rect::new(x0, rect.y0, x1, rect.y1), &style);
                }
                if *ramp == Ramp::Diverging {
                    let w = cx.styles.heat_matrix.ramp_mid_width;
                    let x = (rect.centre().x - f32::midpoint(w, 0.0)).round();
                    out.b.rect(k.child("mid"), Rect::new(x, rect.y0, x + w, rect.y1), &RectStyle::fill(cx.ink(l.ink)));
                }
            }
            Mark::Swatch { rect, look } => match look {
                Sample::Shade(ramp, t) => out.b.rect(k, *rect, &shade(*ramp, *t, cx).radius(radius)),
                _ => draw_swatch(&mut out.b, k, *rect, sample(*look, cx), radius, cx),
            },
            Mark::Flag { rect, art } => widget_core::art::flag(out, k, *rect, art, cx),
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Strike { from: (x0, x1), y, ink } => out.b.line(k, (Point::new(*x0, *y), Point::new(*x1, *y)), cx.hairline(), *ink),
        }
    }
}
