use std::borrow::Cow;
use std::hash::Hash;

use scene_marks::{Color, Key, Paint, Point, Rect, RectStyle, ShapedText};
use scene_style::RampKind;
use widget_core::ctx::{Ctx, baseline};
use widget_core::paint::{hatch, partial_tab, ramp_id};
use widget_core::{Fact, Format, Look, Out, Shown};

use crate::scale::Ramp;
use crate::span::{Seen, Span};

pub const NOT_RECORDED: &str = "Not recorded";
pub const PARTLY: &str = "Partly recorded, at least";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    Fill(Color),
    Hatch,
    Partial,
    Outline(Color),
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub label: String,
    pub look: Sample,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RampKey {
    pub kind: RampKind,
    pub low: (String, Look),
    pub high: (String, Look),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Legend {
    pub states: Vec<Entry>,
    pub ramp: Option<RampKey>,
    pub unit: Option<String>,
    pub entries: Vec<Entry>,
}

pub fn kind_of(ramp: Ramp) -> RampKind {
    match ramp {
        Ramp::Sequential => RampKind::Sequential,
        Ramp::Diverging => RampKind::Diverging,
    }
}

pub fn ramp_key(span: &Span, format: &Format) -> RampKey {
    let end = |v| {
        let f = Fact::new("", Cow::Owned(v), format);
        let t = f.text();
        (t.drawn.clone(), t.look)
    };
    RampKey { kind: kind_of(span.ramp), low: end(span.low.clone()), high: end(span.high.clone()) }
}

pub fn states(seen: &Seen) -> Vec<Entry> {
    let mut entries = Vec::new();
    if seen.missing {
        entries.push(Entry { label: NOT_RECORDED.into(), look: Sample::Hatch });
    }
    if seen.partial {
        entries.push(Entry { label: PARTLY.into(), look: Sample::Partial });
    }
    entries
}

impl Legend {
    pub fn is_empty(&self) -> bool {
        self.ramp.is_none() && self.entries.is_empty() && self.states.is_empty() && self.unit.is_none()
    }

    pub fn drawn(&self) -> Vec<(&'static str, Shown)> {
        self.ramp.iter().flat_map(|r| [("range low", Shown::of(r.low.1)), ("range high", Shown::of(r.high.1))]).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Step { rect: Rect, kind: RampKind, t: f32 },
    Swatch { rect: Rect, look: Sample, kind: RampKind },
    Text { origin: Point, text: ShapedText, ink: Color },
    Tab { x: f32, middle: f32 },
}

fn entry_width(e: &Entry, cx: &Ctx<'_>) -> f32 {
    let l = &cx.styles.legend;
    l.swatch + l.swatch_gap + cx.text.width(&e.label, &cx.ty(l.font))
}

fn tabbed(look: Look) -> bool {
    matches!(look, Look::Partial | Look::AtLeast)
}

fn ramp_width(r: &RampKey, unit: Option<&str>, step: f32, cx: &Ctx<'_>) -> f32 {
    let l = &cx.styles.legend;
    let font = cx.ty(l.font);
    let tab = l.swatch_gap + cx.styles.table.partial_tab_w;
    let n = cx.tokens.ramp(r.kind).steps().len().max(1) as f32;
    let mut w = cx.text.width(&r.low.0, &font) + l.swatch_gap + n * step + l.swatch_gap + cx.text.width(&r.high.0, &font);
    w += if tabbed(r.low.1) { tab } else { 0.0 } + if tabbed(r.high.1) { tab } else { 0.0 };
    w + unit.map_or(0.0, |u| l.swatch_gap + cx.text.width(u, &font))
}

pub fn rows(legend: &Legend, width: f32, cx: &Ctx<'_>) -> usize {
    let gap = cx.styles.legend.entry_gap;
    let states: f32 = legend.states.iter().map(|e| entry_width(e, cx)).sum::<f32>() + gap * legend.states.len().saturating_sub(1) as f32;
    if legend.states.len() > 1 && states > width { 1 + 1 } else { 1 }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Placed {
    pub marks: Vec<Mark>,
    pub ramp: bool,
}

pub fn place(legend: &Legend, rect: Rect, step: f32, cx: &Ctx<'_>) -> Placed {
    let l = &cx.styles.legend;
    let ink = cx.ink(l.ink);
    let n_rows = rows(legend, rect.width(), cx);
    let row_h = rect.height() / n_rows as f32;
    let mut marks = Vec::new();
    let mut x = rect.x0;
    let mut r = 0usize;
    let band = |r: usize| (rect.y0 + row_h * r as f32, row_h);
    let middle = |r: usize| f32::midpoint(band(r).0, band(r).0 + row_h);
    let sw = |x: f32, r: usize| Rect::from_size(x, (middle(r) - f32::midpoint(l.swatch, 0.0)).round(), l.swatch, l.swatch);
    let text = |marks: &mut Vec<Mark>, x: f32, r: usize, s: &str| -> f32 {
        let t = cx.shape(s, l.font, Some((rect.x1 - x).max(0.0)));
        let w = t.width;
        let (y, h) = band(r);
        marks.push(Mark::Text { origin: Point::new(x.round(), baseline(y, h, &t)), text: t, ink });
        x + w
    };
    let kind = legend.ramp.as_ref().map_or(RampKind::Sequential, |k| k.kind);
    for e in &legend.states {
        if x > rect.x0 && x + entry_width(e, cx) > rect.x1 && r + 1 < n_rows {
            r += 1;
            x = rect.x0;
        }
        marks.push(Mark::Swatch { rect: sw(x, r), look: e.look, kind });
        x = text(&mut marks, x + l.swatch + l.swatch_gap, r, &e.label) + l.entry_gap;
    }
    let mut ramp = false;
    if let Some(k) = &legend.ramp
        && x + ramp_width(k, legend.unit.as_deref(), step, cx) <= rect.x1
    {
        ramp = true;
        x = text(&mut marks, x, r, &k.low.0);
        if tabbed(k.low.1) {
            marks.push(Mark::Tab { x: x + l.swatch_gap, middle: middle(r) });
            x += l.swatch_gap + cx.styles.table.partial_tab_w;
        }
        x += l.swatch_gap;
        let n = cx.tokens.ramp(k.kind).steps().len().max(1);
        let last = (n - 1).max(1) as f32;
        for i in 0..n {
            marks.push(Mark::Step { rect: Rect::from_size(x, (middle(r) - f32::midpoint(l.swatch, 0.0)).round(), step, l.swatch), kind: k.kind, t: i as f32 / last });
            x += step;
        }
        x += l.swatch_gap;
        x = text(&mut marks, x, r, &k.high.0);
        if tabbed(k.high.1) {
            marks.push(Mark::Tab { x: x + l.swatch_gap, middle: middle(r) });
            x += l.swatch_gap + cx.styles.table.partial_tab_w;
        }
        if let Some(u) = &legend.unit {
            x = text(&mut marks, x + l.swatch_gap, r, u);
        }
        x += l.entry_gap;
    }
    for e in &legend.entries {
        if x + entry_width(e, cx) > rect.x1 {
            break;
        }
        marks.push(Mark::Swatch { rect: sw(x, r), look: e.look, kind });
        x = text(&mut marks, x + l.swatch + l.swatch_gap, r, &e.label) + l.entry_gap;
    }
    Placed { marks, ramp }
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, marks: &[Mark], cx: &Ctx<'_>) {
    let l = &cx.styles.legend;
    let radius = cx.radius(l.swatch_radius).min(l.swatch_radius_max);
    for (i, m) in marks.iter().enumerate() {
        let k = key.child(i);
        match m {
            Mark::Step { rect, kind, t } => out.b.rect(k, *rect, &RectStyle::paint(Paint::Ramp { ramp: ramp_id(*kind), t: (*t).into(), alpha: 1.0 })),
            Mark::Swatch { rect, look, kind } => match look {
                Sample::Fill(c) => out.b.rect(k, *rect, &RectStyle::fill(*c).radius(radius)),
                Sample::Hatch => out.b.hatch(k, *rect, &hatch(cx, radius)),
                Sample::Partial => {
                    let mid = f32::midpoint(0.0, 1.0);
                    out.b.rect(k, *rect, &RectStyle::paint(Paint::Ramp { ramp: ramp_id(*kind), t: mid.into(), alpha: 1.0 }).radius(radius));
                    out.b.hatch(k.child("hatch"), *rect, &hatch(cx, radius));
                }
                Sample::Outline(c) => out.b.rect(k, *rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(cx.hairline(), *c)),
                Sample::Blank => {}
            },
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Tab { x, middle } => {
                partial_tab(out, k, *x, *middle, cx);
            }
        }
    }
}
