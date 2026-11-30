use std::hash::Hash;

use scene_marks::motion::Decimal;
use scene_marks::{Color, Hatch, Key, Point, Rect, RectStyle, ShapedText};
use scene_style::{ColourRole, RadiusRole, SpaceRole, StrokeRole, TypeRole};

use crate::ctx::{Ctx, baseline};
use crate::fixed::Fixed;
use crate::format::{Format, Formatted, Look, format_shown};
use crate::out::Out;

pub fn hatch(cx: &Ctx<'_>, radius: f32) -> Hatch {
    Hatch {
        pitch: cx.styles.frame.hatch_pitch,
        width: cx.stroke(StrokeRole::Hatch),
        radius,
        line: cx.ink(ColourRole::MissingHatch),
        ground: cx.ink(ColourRole::MissingFill),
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
        &RectStyle::fill(Color::TRANSPARENT).radius(cx.radius(RadiusRole::Control)).stroke(ring.width, cx.ink(ColourRole::FocusRing)),
    );
}

pub fn partial_tab<T: Hash + Clone>(out: &mut Out<T>, key: Key, x: f32, middle: f32, cx: &Ctx<'_>) -> f32 {
    let t = &cx.styles.table;
    let r = Rect::from_size(x, (middle - f32::midpoint(t.partial_tab_h, 0.0)).round(), t.partial_tab_w, t.partial_tab_h);
    out.b.hatch(key, r, &hatch(cx, cx.radius(RadiusRole::Mark).min(t.partial_tab_w)));
    t.partial_tab_w
}

pub fn missing<T: Hash + Clone>(out: &mut Out<T>, key: Key, slot: Rect, label: &Formatted, right: bool, cx: &Ctx<'_>) -> Rect {
    if label.look == Look::NotApplicable {
        let t = cx.shape(&label.drawn, TypeRole::Data, Some(slot.width()));
        let x = if right { slot.x1 - t.width } else { slot.x0 };
        out.b.text(key, Point::new(x.round(), baseline(slot.y0, slot.height(), &t)), &t, cx.ink(ColourRole::TextTertiary));
        return Rect::new(x, slot.y0, x + t.width, slot.y1);
    }
    let stub = cx.styles.bars.value_slot.min(slot.width());
    let h = cx.styles.table.partial_tab_h.min(slot.height());
    let x0 = if right { slot.x1 - stub } else { slot.x0 };
    let r = Rect::from_size(x0, (slot.centre().y - f32::midpoint(h, 0.0)).round(), stub, h);
    out.b.hatch(key, r, &hatch(cx, cx.radius(RadiusRole::Mark)));
    let gap = cx.space(SpaceRole::Sm);
    let room = slot.width() - stub - gap;
    let words = cx.shape(&label.drawn, TypeRole::Label, None);
    if room >= words.width {
        let x = if right { x0 - gap - words.width } else { r.x1 + gap };
        out.b.text(key.child("words"), Point::new(x.round(), baseline(slot.y0, slot.height(), &words)), &words, cx.ink(ColourRole::Missing));
        let x_lo = x.min(r.x0);
        return Rect::new(x_lo, slot.y0, (x + words.width).max(r.x1), slot.y1);
    }
    r
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegendEntry {
    pub label: String,
    pub colour: Color,
    pub hatched: bool,
}

pub fn legend_rows(entries: &[LegendEntry], width: f32, note: Option<&str>, cx: &Ctx<'_>) -> Vec<std::ops::Range<usize>> {
    let b = &cx.styles.bars;
    let reserve = note.map_or(0.0, |n| cx.text.width(n, &cx.ty(TypeRole::Label)).min(width * b.legend_unit_max_ratio) + b.legend_entry_gap);
    let limit = width - reserve;
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = 0.0;
    for (i, e) in entries.iter().enumerate() {
        let w = b.legend_swatch + b.legend_swatch_gap + cx.text.width(&e.label, &cx.ty(TypeRole::Label));
        let next = if i > start { used + b.legend_entry_gap + w } else { w };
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

pub fn legend<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, entries: &[LegendEntry], note: Option<&str>, cx: &Ctx<'_>) {
    let b = &cx.styles.bars;
    let rows = legend_rows(entries, rect.width(), note, cx);
    let row_h = if rows.is_empty() { rect.height() } else { rect.height() / rows.len() as f32 };
    let label = cx.ty(TypeRole::Label);
    let ink = cx.ink(ColourRole::TextSecondary);
    for (r, range) in rows.iter().enumerate() {
        let top = rect.y0 + row_h * r as f32;
        let mut x = rect.x0;
        for i in range.clone() {
            let e = &entries[i];
            let k = key.child(i);
            let sw = Rect::from_size(x, (top + f32::midpoint(row_h, -b.legend_swatch)).round(), b.legend_swatch, b.legend_swatch);
            let radius = cx.radius(RadiusRole::Mark).min(b.flag_radius);
            if e.hatched {
                out.b.hatch(k, sw, &hatch(cx, radius));
            } else {
                out.b.rect(k, sw, &RectStyle::fill(e.colour).radius(radius));
            }
            let t = cx.text.shape(&e.label, &label, Some((rect.x1 - x - b.legend_swatch - b.legend_swatch_gap).max(0.0)));
            let tx = sw.x1 + b.legend_swatch_gap;
            out.b.text(k.child("label"), Point::new(tx.round(), baseline(top, row_h, &t)), &t, ink);
            x = tx + t.width + b.legend_entry_gap;
        }
        if r == 0
            && let Some(n) = note
        {
            let t = cx.text.shape(n, &label, Some(rect.width() * b.legend_unit_max_ratio));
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
