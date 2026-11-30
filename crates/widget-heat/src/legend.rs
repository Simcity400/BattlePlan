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

pub fn states(seen: &Seen, entries: &mut Vec<Entry>) {
    if seen.missing {
        entries.push(Entry { label: NOT_RECORDED.into(), look: Sample::Hatch });
    }
    if seen.partial {
        entries.push(Entry { label: PARTLY.into(), look: Sample::Partial });
    }
}

impl Legend {
    pub fn is_empty(&self) -> bool {
        self.ramp.is_none() && self.entries.is_empty() && self.unit.is_none()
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

pub fn place(legend: &Legend, rect: Rect, step: f32, cx: &Ctx<'_>) -> Vec<Mark> {
    let l = &cx.styles.legend;
    let ink = cx.ink(l.ink);
    let mut marks = Vec::new();
    let mut x = rect.x0;
    let row = (rect.y0, rect.height());
    let middle = f32::midpoint(rect.y0, rect.y1);
    let sw = |x: f32| Rect::from_size(x, (middle - f32::midpoint(l.swatch, 0.0)).round(), l.swatch, l.swatch);
    let text = |marks: &mut Vec<Mark>, x: f32, s: &str| -> f32 {
        let room = (rect.x1 - x).max(0.0);
        let t = cx.shape(s, l.font, Some(room));
        let w = t.width;
        marks.push(Mark::Text { origin: Point::new(x.round(), baseline(row.0, row.1, &t)), text: t, ink });
        x + w
    };
    let mut kind = RampKind::Sequential;
    if let Some(r) = &legend.ramp {
        kind = r.kind;
        x = text(&mut marks, x, &r.low.0);
        if matches!(r.low.1, Look::Partial | Look::AtLeast) {
            marks.push(Mark::Tab { x: x + l.swatch_gap, middle });
            x += l.swatch_gap + cx.styles.table.partial_tab_w;
        }
        x += l.swatch_gap;
        let n = cx.tokens.ramp(r.kind).steps().len().max(1);
        let last = (n - 1).max(1) as f32;
        for i in 0..n {
            marks.push(Mark::Step { rect: Rect::from_size(x, (middle - f32::midpoint(l.swatch, 0.0)).round(), step, l.swatch), kind: r.kind, t: i as f32 / last });
            x += step;
        }
        x += l.swatch_gap;
        x = text(&mut marks, x, &r.high.0);
        if matches!(r.high.1, Look::Partial | Look::AtLeast) {
            marks.push(Mark::Tab { x: x + l.swatch_gap, middle });
            x += l.swatch_gap + cx.styles.table.partial_tab_w;
        }
        if let Some(u) = &legend.unit {
            x += l.swatch_gap;
            x = text(&mut marks, x, u);
        }
        x += l.entry_gap;
    }
    for e in &legend.entries {
        if x + l.swatch > rect.x1 {
            break;
        }
        marks.push(Mark::Swatch { rect: sw(x), look: e.look, kind });
        x = text(&mut marks, x + l.swatch + l.swatch_gap, &e.label) + l.entry_gap;
    }
    marks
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
