use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, TAU};

use scene_marks::{Key, Point, Rect};

use crate::breakdown::facts;
use crate::breakdown::layout::{self, BreakdownLayout, Cx, Ink, Mark, Size, colour_of, dimmed, key};
use crate::breakdown::level::{Colour, Piece, Shown};

const START: f32 = -FRAC_PI_2;

pub fn dial_size(c: &Cx<'_, '_>, room: Rect) -> f32 {
    let st = &c.cx.styles.breakdown;
    let want = match c.size {
        Size::Wide => (room.height() * st.ring_height_ratio).clamp(st.ring_wide, st.ring_grow_max.max(st.ring_wide)),
        Size::Medium => st.ring_medium,
        Size::Compressed | Size::Tiny => st.ring_compressed,
    };
    want.min(room.height()).min(room.width()).max(0.0)
}

fn natural_dial(c: &Cx<'_, '_>) -> f32 {
    let st = &c.cx.styles.breakdown;
    match c.size {
        Size::Wide => st.ring_wide,
        Size::Medium => st.ring_medium,
        Size::Compressed | Size::Tiny => st.ring_compressed,
    }
}

pub fn arc_bounds(centre: Point, r: f32, a0: f32, a1: f32) -> Rect {
    let pt = |a: f32| Point::new(centre.x + r * a.cos(), centre.y + r * a.sin());
    let mut x0 = centre.x.min(pt(a0).x).min(pt(a1).x);
    let mut x1 = centre.x.max(pt(a0).x).max(pt(a1).x);
    let mut y0 = centre.y.min(pt(a0).y).min(pt(a1).y);
    let mut y1 = centre.y.max(pt(a0).y).max(pt(a1).y);
    let mut q = (a0 / FRAC_PI_2).ceil() * FRAC_PI_2;
    while q < a1 {
        let p = pt(q);
        x0 = x0.min(p.x);
        x1 = x1.max(p.x);
        y0 = y0.min(p.y);
        y1 = y1.max(p.y);
        q += FRAC_PI_2;
    }
    Rect::new(x0, y0, x1, y1)
}

fn spans<'a>(parts: &[&'a Shown], base: Option<f64>, from: f32, to: f32) -> Vec<(&'a Shown, f32, f32)> {
    let drawn: Vec<(&Shown, f64)> = parts.iter().filter_map(|s| s.amount.map(|a| (*s, a))).collect();
    let sum: f64 = drawn.iter().map(|(_, a)| a).sum();
    let total = base.map_or(sum, |b| b.max(sum));
    if total <= 0.0 {
        return Vec::new();
    }
    let mut a = from;
    drawn
        .into_iter()
        .map(|(s, v)| {
            let span = (v / total) as f32 * (to - from);
            let out = (s, a, a + span);
            a += span;
            out
        })
        .collect()
}

pub fn dial(c: &Cx<'_, '_>, centre: Point, size: f32, marks: &mut Vec<Mark>, anchors: &mut HashMap<Piece, Rect>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let r_outer_ring = f32::midpoint(size, 0.0);
    let r1 = r_outer_ring - st.outer_width - st.outer_gap;
    let r0 = r1 * (1.0 - st.ring_thickness * st.ring_band_ratio);
    let parts: Vec<&Shown> = c.level.parts.iter().collect();
    let hover = c.hover().cloned();
    let hole = (r0 + r0) * st.hole_fill_ratio;
    if let Some(one) = parts.iter().find(|s| s.share.is_some_and(|share| share > f64::from(st.ring_one_ratio))) {
        let p = &one.piece;
        let lifted = hover.as_ref() == Some(p);
        let lift = if lifted { st.ring_lift } else { 0.0 };
        let fill = if one.colour == Colour::Hatch { cx.ink(cx.styles.missing.hatch_ground) } else { colour_of(one, cx) };
        marks.push(Mark::Own(Some(p.clone())));
        marks.push(Mark::SectorHit { key: key("arc hit", p), centre, radii: (r0, r1), angles: (START, START + TAU), gap: 0.0 });
        marks.push(Mark::Sector { key: key("arc", p), centre, radii: (r0 + f32::midpoint(lift, 0.0), r1 + lift), angles: (START, START + TAU), gap: 0.0, colour: dimmed(fill, c.dim(p) && !lifted, cx) });
        marks.push(Mark::Own(None));
        anchors.insert(p.clone(), arc_bounds(centre, r1, START, START + TAU));
        let shown = hover.as_ref().and_then(|h| c.level.parts.iter().flat_map(|p| std::iter::once(p).chain(p.own.iter())).find(|p| p.piece == *h)).unwrap_or(one);
        if let Some(text) = layout::share_drawn(shown) {
            hole_text(c, centre, hole, &text, &shown.name, marks);
        }
        return;
    }
    let inner = spans(&parts, c.level.base, START, START + TAU);
    let mut labels = Vec::new();
    for (s, a0, a1) in &inner {
        let p = &s.piece;
        let lifted = hover.as_ref() == Some(p);
        let lift = if lifted { st.ring_lift } else { 0.0 };
        let fill = if s.colour == Colour::Hatch { cx.ink(cx.styles.missing.hatch_ground) } else { colour_of(s, cx) };
        marks.push(Mark::Own(Some(p.clone())));
        marks.push(Mark::SectorHit { key: key("arc hit", p), centre, radii: (r0, r1), angles: (*a0, *a1), gap: st.sector_gap });
        marks.push(Mark::Sector { key: key("arc", p), centre, radii: (r0 + f32::midpoint(lift, 0.0), r1 + lift), angles: (*a0, *a1), gap: st.sector_gap, colour: dimmed(fill, c.dim(p) && !lifted, cx) });
        marks.push(Mark::Own(None));
        anchors.insert(p.clone(), arc_bounds(centre, r1, *a0, *a1));
        if c.model.spec.0.labels && c.size >= Size::Medium
            && let Some(text) = layout::share_drawn(s)
        {
            let t = cx.shape(&text, st.segment_label_font, None);
            let mid = f32::midpoint(*a0, *a1);
            let rr = f32::midpoint(r0, r1);
            let arc_len = (a1 - a0) * rr;
            let (half_w, half_h) = (f32::midpoint(t.width, 0.0), f32::midpoint(t.ascent + t.descent, 0.0));
            let in_band = |rho: f32| {
                let (x, y) = (rho * mid.cos(), rho * mid.sin());
                [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].iter().all(|(sx, sy): &(f32, f32)| (x + sx * half_w).hypot(y + sy * half_h) <= r_outer_ring) && (x.abs() - half_w).max(0.0).hypot((y.abs() - half_h).max(0.0)) >= r0
            };
            let room = (r1 - r0).max(0.0) as u32;
            let placed = (0..=room).flat_map(|k| [rr - k as f32, rr + k as f32]).find(|&rho| in_band(rho));
            if let Some(rho) = placed.filter(|_| arc_len >= t.width + st.segment_label_pad + st.segment_label_pad) {
                let at = Point::new(centre.x + rho * mid.cos(), centre.y + rho * mid.sin());
                labels.push(Mark::Text { key: key("arc label", p), origin: Point::new((at.x - half_w).round(), (at.y + f32::midpoint(t.ascent - t.descent, 0.0)).round()), ink: layout::ink_on(fill, c.dim(p) && !lifted, cx), text: t });
            }
        }
        if s.own.is_empty() {
            continue;
        }
        let own: Vec<&Shown> = s.own.iter().collect();
        let base = s.amount;
        for (o, b0, b1) in spans(&own, base, *a0, *a1) {
            let fill = if o.colour == Colour::Hatch { cx.ink(cx.styles.missing.hatch_ground) } else { colour_of(o, cx) };
            let ro_base = r1 + st.outer_gap;
            let ro = ro_base + lift;
            marks.push(Mark::Own(Some(o.piece.clone())));
            marks.push(Mark::SectorHit { key: key("outer hit", &o.piece), centre, radii: (ro_base, ro_base + st.outer_width), angles: (b0, b1), gap: f32::midpoint(st.sector_gap, 0.0) });
            marks.push(Mark::Sector { key: key("outer", &o.piece), centre, radii: (ro, ro + st.outer_width), angles: (b0, b1), gap: f32::midpoint(st.sector_gap, 0.0), colour: dimmed(fill, c.dim(&o.piece) && hover.as_ref() != Some(&o.piece) && !lifted, cx) });
            marks.push(Mark::Own(None));
            anchors.insert(o.piece.clone(), arc_bounds(centre, ro + st.outer_width, b0, b1));
        }
    }
    marks.extend(labels);
    if let Some(h) = hover.as_ref().and_then(|h| c.level.parts.iter().flat_map(|p| std::iter::once(p).chain(p.own.iter())).find(|p| p.piece == *h)) {
        if let Some(text) = layout::share_drawn(h) {
            hole_text(c, centre, hole, &text, &h.name, marks);
        }
    } else if hover.is_none() && size >= st.ring_wide
        && let Some(figure) = hole_total(c).filter(|f| cx.text.width(f, &cx.ty(st.hole_figure_font)) <= hole)
    {
        hole_text(c, centre, hole, &figure, facts::TOTAL, marks);
    }
}

fn hole_text(c: &Cx<'_, '_>, centre: Point, hole: f32, figure: &str, name: &str, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let t = cx.shape(figure, st.hole_figure_font, Some(hole));
    let tw = t.width;
    let th = t.ascent + t.descent;
    let lines = cx.fit_entire(name, st.hole_name_font, hole).map(|n| vec![n]).unwrap_or_else(|| cx.wrap_beside(name, st.hole_name_font, hole, st.hole_name_line_count as usize, true, widget_core::ctx::FlagSet::Named));
    let lines = if lines.is_empty() { cx.fit_words(name, st.hole_name_font, hole).into_iter().collect() } else { lines };
    let step = lines.first().map_or(0.0, |n| n.ascent + n.descent);
    let rise = f32::midpoint(step * (lines.len().max(1) - 1) as f32, 0.0);
    marks.push(Mark::Text { key: Key::of(("breakdown", "hole", "share")), origin: Point::new((centre.x - f32::midpoint(tw, 0.0)).round(), (centre.y - 1.0 - rise).round()), text: t, ink: ink.primary });
    for (i, n) in lines.into_iter().enumerate() {
        let nw = n.width;
        let key = if i == 0 { Key::of(("breakdown", "hole", "name")) } else { Key::of(("breakdown", "hole", "name 2")) };
        marks.push(Mark::Text { key, origin: Point::new((centre.x - f32::midpoint(nw, 0.0)).round(), (centre.y - rise + th * st.hole_name_drop_ratio + step * i as f32).round()), text: n, ink: ink.secondary });
    }
}

fn hole_total(c: &Cx<'_, '_>) -> Option<String> {
    let spec = &c.model.spec.0;
    let total = widget_core::frame::Total { value: layout::drawn_whole(c.model, &c.level), format: spec.format.clone(), unit: spec.unit.clone(), out: None };
    total.value.measured()?;
    let words: Vec<String> = total.words(false).into_iter().skip(1).map(|(w, _)| w).collect();
    Some(words.join(" "))
}

pub fn layout(c: &Cx<'_, '_>, body: Rect) -> BreakdownLayout {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let mut l = layout::empty_layout(c, body);
    if layout::says_nothing(c.model) {
        return l;
    }
    let mut marks = Vec::new();
    let content = layout::split_outside(c, body, &mut marks);
    let whole_missing = c.level.depth == 0 && c.model.spec.0.whole.measured().is_none() && c.level.parts.is_empty();
    if whole_missing {
        layout::missing_whole(c, content, &mut marks);
        l.picture = marks;
        return l;
    }
    let mut anchors = HashMap::new();
    let details = layout::details_of(c);
    let has_parts = !c.level.parts.is_empty();
    let detail_h = crate::breakdown::detail::heights(c, &details, content.width(), content.height(), !has_parts);
    let upper = Rect::new(content.x0, content.y0, content.x1, (content.y1 - detail_h).max(content.y0));
    if !details.is_empty() {
        crate::breakdown::detail::draw(c, &details, Rect::new(content.x0, upper.y1, content.x1, content.y1), &mut marks);
    }
    if has_parts {
        let cols = layout::columns(c.size, c.form);
        let (list_nat_w, list_nat_h) = layout::list_natural(c, &cols);
        let others = body.height() - content.height() + crate::breakdown::detail::wanted(c, &details, content.width());
        let dial_nat = natural_dial(c);
        l.natural = match c.size {
            Size::Tiny => widget_core::natural::Natural::size(list_nat_w.max(dial_nat), dial_nat + st.bar_gap + list_nat_h + others),
            _ => widget_core::natural::Natural::size((dial_nat + st.ring_list_gap + list_nat_w).max(layout::wide_floor(cx)), list_nat_h.max(dial_nat) + others),
        };
        let (dial_rect, list_rect) = if c.size == Size::Tiny {
            let size = dial_size(c, upper);
            let d = Rect::from_size((upper.centre().x - f32::midpoint(size, 0.0)).round(), upper.y0, size, size);
            (d, Rect::new(upper.x0, d.y1 + st.bar_gap, upper.x1, upper.y1))
        } else {
            let size = dial_size(c, upper);
            let size = size.min(upper.width() - st.ring_list_gap - list_nat_w).max(st.ring_compressed.min(size));
            let list_w = (upper.width() - size - st.ring_list_gap).clamp(0.0, list_nat_w);
            let list_h = layout::list_rows(c).iter().map(|r| if r.sub { st.sub_row_height } else { st.row_height }).sum::<f32>().min(upper.height());
            let (group_w, group_h) = (size + st.ring_list_gap + list_w, size.max(list_h));
            let x0 = (upper.x0 + f32::midpoint(upper.width() - group_w, 0.0)).round().max(upper.x0);
            let y0 = (upper.y0 + f32::midpoint(upper.height() - group_h, 0.0)).round().max(upper.y0);
            let d = Rect::from_size(x0, (y0 + f32::midpoint(group_h - size, 0.0)).round(), size, size);
            let top = (y0 + f32::midpoint(group_h - list_h, 0.0)).round();
            (d, Rect::new(d.x1 + st.ring_list_gap, top, d.x1 + st.ring_list_gap + list_w, top + list_h))
        };
        dial(c, dial_rect.centre(), dial_rect.width(), &mut marks, &mut anchors);
        let (list, entries) = layout::list(c, list_rect, &cols);
        l.list = Some(list);
        l.entries = entries;
        l.dial = Some(dial_rect);
    }
    layout::shown_marks(c, &mut marks);
    l.picture = marks;
    l.anchors = anchors;
    l
}
