use std::hash::Hash;

use scene_marks::motion::Decimal;
use scene_marks::{Color, Hatch, Key, Point, RampId, Rect, RectStyle, ShapedText};
use scene_style::{ColourRole, RadiusRole, RampKind, StrokeRole};

use crate::ctx::{Ctx, baseline};
use crate::fixed::Fixed;
use crate::format::{Format, Formatted, Look, format_shown};
use crate::out::Out;

pub fn ramp_id(kind: RampKind) -> RampId {
    match kind {
        RampKind::Sequential => RampId(0),
        RampKind::Diverging => RampId(1),
    }
}

pub fn hatch(cx: &Ctx<'_>, radius: f32) -> Hatch {
    Hatch {
        pitch: cx.styles.frame.hatch_pitch,
        width: cx.stroke(StrokeRole::Hatch),
        radius,
        line: cx.ink(cx.styles.missing.hatch_line),
        ground: cx.ink(cx.styles.missing.hatch_ground),
    }
}

pub fn band<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, role: ColourRole, cx: &Ctx<'_>) {
    out.b.rect(key, rect, &RectStyle::fill(cx.ink(role)).radius(cx.radius(RadiusRole::Control)));
}

pub fn focus_ring<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, cx: &Ctx<'_>) {
    let ring = &cx.tokens.focus_ring;
    out.b.rect(
        key,
        rect,
        &RectStyle::fill(Color::TRANSPARENT).radius(cx.radius(RadiusRole::Control)).stroke(ring.width, cx.ink(ring.colour)),
    );
}

pub fn partial_tab<T: Hash + Clone>(out: &mut Out<T>, key: Key, x: f32, middle: f32, cx: &Ctx<'_>) -> f32 {
    let t = &cx.styles.table;
    let r = Rect::from_size(x, (middle - f32::midpoint(t.partial_tab_h, 0.0)).round(), t.partial_tab_w, t.partial_tab_h);
    out.b.hatch(key, r, &hatch(cx, cx.radius(RadiusRole::Mark).min(t.partial_tab_w)));
    t.partial_tab_w
}

#[derive(Clone, Debug, PartialEq)]
pub struct MissingStub {
    pub hatch: Option<Rect>,
    pub words: Option<(f32, ShapedText, Color)>,
    pub extent: Rect,
}

pub fn missing_stub(slot: Rect, label: &Formatted, right: bool, cx: &Ctx<'_>) -> MissingStub {
    let m = &cx.styles.missing;
    let width = slot.width().max(0.0);
    if label.look == Look::NotApplicable {
        let t = cx.shape(&label.drawn, m.not_applicable_font, Some(width));
        let x = if right { slot.x1 - t.width } else { slot.x0 };
        let extent = Rect::new(x, slot.y0, x + t.width, slot.y1);
        return MissingStub { hatch: None, words: Some((x, t, cx.ink(m.not_applicable_ink))), extent };
    }
    let stub = m.stub_width.min(width);
    let h = m.stub_height.min(slot.height());
    let words = cx.shape(&label.drawn, m.words_font, None);
    let fits = width - stub - m.gap >= words.width;
    let run = if fits { stub + m.gap + words.width } else { stub };
    let x0 = if right { slot.x1 - run } else { slot.x0 };
    let r = Rect::from_size(x0, (slot.centre().y - f32::midpoint(h, 0.0)).round(), stub, h);
    if fits {
        let x = r.x1 + m.gap;
        let extent = Rect::new(r.x0, slot.y0, x + words.width, slot.y1);
        return MissingStub { hatch: Some(r), words: Some((x, words, cx.ink(m.words_ink))), extent };
    }
    MissingStub { hatch: Some(r), words: None, extent: r }
}

pub fn missing<T: Hash + Clone>(out: &mut Out<T>, key: Key, slot: Rect, label: &Formatted, right: bool, cx: &Ctx<'_>) -> Rect {
    let stub = missing_stub(slot, label, right, cx);
    if let Some(r) = stub.hatch {
        out.b.hatch(key, r, &hatch(cx, cx.radius(cx.styles.missing.stub_radius)));
    }
    if let Some((x, t, ink)) = &stub.words {
        let k = if stub.hatch.is_some() { key.child("words") } else { key };
        out.b.text(k, Point::new(x.round(), baseline(slot.y0, slot.height(), t)), t, *ink);
    }
    stub.extent
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegendEntry {
    pub label: String,
    pub colour: Color,
    pub hatched: bool,
}

pub fn legend_rows(entries: &[LegendEntry], width: f32, note: Option<&str>, cx: &Ctx<'_>) -> Vec<std::ops::Range<usize>> {
    let l = &cx.styles.legend;
    let font = cx.ty(l.font);
    let reserve = note.map_or(0.0, |n| cx.text.width(n, &font).min(width * l.unit_max_ratio) + l.entry_gap);
    let limit = width - reserve;
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = 0.0;
    for (i, e) in entries.iter().enumerate() {
        let w = l.swatch + l.swatch_gap + cx.text.width(&e.label, &font);
        let next = if i > start { used + l.entry_gap + w } else { w };
        if i > start && next > limit {
            rows.push(start..i);
            start = i;
            used = w;
        } else {
            used = next;
        }
    }
    if start < entries.len() || rows.is_empty() {
        rows.push(start..entries.len());
    }
    rows
}

pub fn legend_height(entries: &[LegendEntry], width: f32, height: f32, note: Option<&str>, cx: &Ctx<'_>) -> f32 {
    let l = &cx.styles.legend;
    let lines = if height >= l.wrap_min_height { legend_rows(entries, width, note, cx).len().max(1) } else { 1 };
    lines as f32 * l.row_height
}

pub fn legend<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, entries: &[LegendEntry], note: Option<&str>, cx: &Ctx<'_>) {
    let l = &cx.styles.legend;
    let rows = legend_rows(entries, rect.width(), note, cx);
    let row_h = if rows.is_empty() { rect.height() } else { rect.height() / rows.len() as f32 };
    let font = cx.ty(l.font);
    let ink = cx.ink(l.ink);
    let radius = cx.radius(l.swatch_radius).min(l.swatch_radius_max);
    for (r, range) in rows.iter().enumerate() {
        let top = rect.y0 + row_h * r as f32;
        let mut x = rect.x0;
        for i in range.clone() {
            let e = &entries[i];
            let k = key.child(i);
            let sw = Rect::from_size(x, (top + f32::midpoint(row_h, -l.swatch)).round(), l.swatch, l.swatch);
            if e.hatched {
                out.b.hatch(k, sw, &hatch(cx, radius));
            } else {
                out.b.rect(k, sw, &RectStyle::fill(e.colour).radius(radius));
            }
            let t = cx.text.shape(&e.label, &font, Some((rect.x1 - x - l.swatch - l.swatch_gap).max(0.0)));
            let tx = sw.x1 + l.swatch_gap;
            out.b.text(k.child("label"), Point::new(tx.round(), baseline(top, row_h, &t)), &t, ink);
            x = tx + t.width + l.entry_gap;
        }
        if r == 0
            && let Some(n) = note
        {
            let t = cx.text.shape(n, &font, Some(rect.width() * l.unit_max_ratio));
            out.b.text(key.child("note"), Point::new((rect.x1 - t.width).round(), baseline(top, row_h, &t)), &t, ink);
        }
    }
}

pub fn tick_label(tick: Decimal, format: &Format) -> String {
    let fixed = Fixed::new(tick.units, tick.scale).unwrap_or(Fixed::ZERO);
    format_shown(fixed, format).unwrap_or_else(|_| fixed.to_string())
}

pub fn text_at<T: Hash + Clone>(out: &mut Out<T>, key: Key, text: &ShapedText, x: f32, row: (f32, f32), ink: Color) -> Rect {
    out.b.text(key, Point::new(x.round(), baseline(row.0, row.1, text)), text, ink);
    Rect::new(x, row.0, x + text.width, row.0 + row.1)
}
