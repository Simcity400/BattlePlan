use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use scene_marks::{Color, Corners, Key, Point, Rect, Stamp, Tween};
use widget_core::ctx::mix;
use widget_core::{Shown, Value};

use crate::facts::{self, Split};
use crate::layout::{BreakdownLayout, Ctx2, Entry, Ink, Mark, Piece, Prior, RingGeo, Slice, Spoken, amount, child_colour, comparison_drawn, composition_note, composition_shown, exact, inner_rect, item_spoken, missing_marks, part_colour, positive, printed, rest_spoken, shown, shown_as, text_mark, tint_of, whole_spoken};
use crate::list::{self, Line, label};
use crate::model::Form;

const START: f32 = -FRAC_PI_2;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Part { row: usize },
    Child { row: usize },
    PartRest,
    PartTint { row: usize },
    Rest,
    Unsplit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arc_ {
    pub piece: Piece,
    pub kind: Kind,
    pub a0: f32,
    pub a1: f32,
}

pub fn plan(c: &Ctx2<'_, '_>) -> Vec<Arc_> {
    let mut arcs = Vec::new();
    if c.whole.unsplit.is_some() {
        arcs.push(Arc_ { piece: Piece::Whole, kind: Kind::Unsplit, a0: START, a1: START + TAU });
        return arcs;
    }
    let rows = &c.model.rows;
    let positives: Vec<(usize, f64)> = c.tree.parts.iter().filter_map(|&p| positive(&c.value(p)).map(|v| (p, v))).collect();
    let sum: f64 = positives.iter().map(|(_, v)| v).sum();
    let gross = c.whole.withheld.is_some() && !matches!(c.model.spec.0.whole, Value::Partial { bound: widget_core::Bound::AtLeast, .. });
    let scale = if gross { sum } else { positive(&c.model.spec.0.whole).unwrap_or(sum).max(sum) };
    if scale <= 0.0 {
        return arcs;
    }
    let mut a = START;
    for &(p, v) in &positives {
        let span = (v / scale) as f32 * TAU;
        let piece = Piece::Row(rows.rows()[p].key.clone());
        arcs.push(Arc_ { piece: piece.clone(), kind: Kind::Part { row: p }, a0: a, a1: a + span });
        match c.split(p) {
            Split::Drawn { rest } => {
                let mut b = a;
                for kid in c.kids(p) {
                    let Some(kv) = positive(&c.value(kid)) else { continue };
                    let bs = (kv / v) as f32 * span;
                    arcs.push(Arc_ { piece: Piece::Row(rows.rows()[kid].key.clone()), kind: Kind::Child { row: kid }, a0: b, a1: b + bs });
                    b += bs;
                }
                if rest.is_some() && b < a + span {
                    arcs.push(Arc_ { piece: piece.clone(), kind: Kind::PartRest, a0: b, a1: a + span });
                }
            }
            Split::None | Split::Withheld(_) => arcs.push(Arc_ { piece: piece.clone(), kind: Kind::PartTint { row: p }, a0: a, a1: a + span }),
        }
        a += span;
    }
    if c.whole.rest.is_some() && a < START + TAU && !gross {
        arcs.push(Arc_ { piece: Piece::Rest, kind: Kind::Rest, a0: a, a1: START + TAU });
    }
    arcs
}

fn same_shape(a: &[Arc_], b: &[Arc_]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.piece == y.piece && std::mem::discriminant(&x.kind) == std::mem::discriminant(&y.kind))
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

fn inside(p: Point, centre: Point, radii: (f32, f32), a0: f32, a1: f32, margin: f32) -> bool {
    let (dx, dy) = (p.x - centre.x, p.y - centre.y);
    let r = dx.hypot(dy);
    if r < radii.0 + margin || r > radii.1 - margin {
        return false;
    }
    let mut a = dy.atan2(dx);
    while a < a0 {
        a += TAU;
    }
    while a > a0 + TAU {
        a -= TAU;
    }
    let am = margin / r.max(1.0);
    a >= a0 + am && a <= a1 - am
}

fn box_inside(at: Point, w: f32, h: f32, centre: Point, radii: (f32, f32), a0: f32, a1: f32, margin: f32) -> bool {
    let (hw, hh) = (f32::midpoint(w, 0.0), f32::midpoint(h, 0.0));
    [(-hw, -hh), (hw, -hh), (-hw, hh), (hw, hh), (0.0, -hh), (0.0, hh), (-hw, 0.0), (hw, 0.0)].iter().all(|(dx, dy)| inside(Point::new(at.x + dx, at.y + dy), centre, radii, a0, a1, margin))
}

fn place_box(w: f32, h: f32, centre: Point, radii: (f32, f32), a0: f32, a1: f32, cx: &widget_core::Ctx<'_>) -> Option<Point> {
    let st = &cx.styles.breakdown;
    let mid = f32::midpoint(a0, a1);
    let rm = f32::midpoint(radii.0, radii.1);
    for k in 0..=st.label_step_count {
        let dist = k as f32 * st.label_step;
        let dirs: &[f32] = if k == 0 { &[0.0] } else { &[-1.0, 1.0] };
        for dir in dirs {
            let angle = mid + dir * dist / rm.max(1.0);
            if angle <= a0 || angle >= a1 {
                continue;
            }
            let s = st.label_radial_shift;
            for dr in [0.0, -s, s, -s - s, s + s] {
                let r = rm + dr;
                let p = Point::new(centre.x + r * angle.cos(), centre.y + r * angle.sin());
                if box_inside(p, w, h, centre, radii, a0, a1, st.label_margin) {
                    return Some(p);
                }
            }
        }
    }
    None
}

pub fn layout(c: &Ctx2<'_, '_>, body: Rect, prior: Option<&mut Prior<'_>>) -> BreakdownLayout {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let spec = &c.model.spec.0;
    let narrow = body.width() < st.narrow_below;
    let area = inner_rect(body, narrow, cx);
    let mut picture = Vec::new();
    let mut y = area.y0;
    let none: Arc<str> = Arc::from("");
    if !narrow {
        let rect = Rect::new(area.x0, y, area.x1, y + st.top_line_height);
        let mut right = rect.x1;
        if let Some(cmp) = &c.whole.comparison {
            let cf = cmp.text();
            let v = cx.shape(&comparison_drawn(cf, spec.unit.as_deref()), st.value_font, None);
            let lab = cx.shape(cmp.label, st.period_font, None);
            let need = lab.width + st.legend_gap + v.width;
            if right - need > rect.x0 + st.period_gap {
                let vx = right - v.width;
                picture.push(text_mark(Key::of(("breakdown", "ring", "comparison-label")), vx - st.legend_gap - lab.width, rect.y0, rect.height(), lab, ink.secondary));
                picture.push(text_mark(Key::of(("breakdown", "ring", "comparison")), vx, rect.y0, rect.height(), v, if cf.look.is_missing() { ink.missing } else { ink.primary }));
                shown(&mut picture, &none, "comparison", cf.look);
                right -= need + st.period_gap;
            }
        }
        let words: Vec<String> = [spec.period.as_ref().map(|p| facts::name_of(p).drawn), spec.unrecorded.as_ref().map(ToString::to_string)].into_iter().flatten().collect();
        if !words.is_empty() && right > rect.x0 {
            let t = cx.shape(&words.join(" · "), st.period_font, Some(right - rect.x0));
            picture.push(text_mark(Key::of(("breakdown", "ring", "period")), rect.x0, rect.y0, rect.height(), t, ink.secondary));
        }
        picture.push(Mark::Fill { key: Key::of(("breakdown", "ring", "rule")), rect: Tween::from(Rect::new(rect.x0, rect.y1 - cx.hairline(), rect.x1, rect.y1)), colour: cx.ink(st.top_rule), radius: 0.0, corners: Corners::SQUARE });
        y = rect.y1 + st.top_line_gap;
    }
    let undrawn: Vec<usize> = c.tree.parts.iter().copied().filter(|&p| positive(&c.value(p)).is_none() && amount(&c.value(p)).is_none_or(|v| v < 0.0)).collect();
    let body_h = (area.y1 - y).max(0.0);
    let max_r = if narrow { (area.width().min(body_h) / (1.0 + 1.0)).floor() - st.ring_inset } else { st.ring_radius_max.min(((body_h - st.ring_pad_y) / (1.0 + 1.0)).floor()) };
    let r = st.ring_min.max(max_r);
    let w1 = (st.inner_width_ratio * r).round();
    let w2 = (st.outer_width_ratio * r).round();
    let outer = (r - w2, r);
    let r1o = outer.0 - st.ring_gap;
    let inner = (st.hole_min.max(r1o - w1), r1o);
    let show_legend = !narrow && area.width() - (r + r + st.list_gap + st.ring_left) >= st.legend_min;
    let ring_h = body_h;
    let centre = Point::new(if show_legend { area.x0 + r + st.ring_left } else { area.centre().x.round() }, (y + f32::midpoint(ring_h, 0.0)).round());
    let bounds = Rect::new(centre.x - r, centre.y - r, centre.x + r, centre.y + r);

    let now = plan(c);
    let then = c.next.filter(|n| n.spec.0.form == Form::Ring).map(|n| {
        let cols = facts::Cols::of(&n.rows);
        let tree = facts::Tree::of(&n.rows, &cols);
        let whole = facts::whole(&n.rows, &cols, &tree, &n.spec.0);
        plan(&Ctx2 { model: n, next: None, state: c.state, cx, cols, tree, whole })
    });
    let then = then.filter(|t| same_shape(&now, t));
    let active = c.state.list.hover.clone().or_else(|| c.state.list.keyboard.then(|| c.state.list.focus.clone()).flatten());
    let parent_of = |piece: &Piece| -> Option<Piece> {
        match piece {
            Piece::Row(k) => c.model.rows.position(k).map(|i| {
                let mut top = i;
                while let Some(p) = c.tree.parent[top] {
                    top = p;
                }
                Piece::Row(c.model.rows.rows()[top].key.clone())
            }),
            other => Some(other.clone()),
        }
    };
    let active_part = active.as_ref().and_then(parent_of);
    let hatched_ring = !exact(c.whole_look());
    let names = spec.names_in_ring && !narrow && !hatched_ring;
    let ground_ink = cx.ink(cx.styles.missing.hatch_ground);
    let mut slices = Vec::new();
    let mut hidden = Vec::new();
    let mut entries = vec![Entry { piece: Piece::Whole, name: label(&spec.label), span: (0.0, 0.0), node: None }];
    let wide = (inner.0, outer.1);
    for (n, arc) in now.iter().enumerate() {
        let to = then.as_ref().map_or((arc.a0, arc.a1), |t| (t[n].a0, t[n].a1));
        let angles = Tween::new((arc.a0, arc.a1), to);
        let key = Key::of(("breakdown", "arc", n as u64, format!("{:?}", arc.piece).as_str()));
        let dimmed = |piece: &Piece| active.is_some() && active.as_ref() != Some(piece) && active_part.as_ref() != parent_of(piece).as_ref();
        picture.push(Mark::Own(Some(arc.piece.clone())));
        match &arc.kind {
            Kind::Part { row } => {
                let colour = part_colour(&c.model.rows, &c.cols, *row, cx);
                let shownc = if dimmed(&arc.piece) { colour.with_alpha(st.dim_opacity) } else { colour };
                picture.push(Mark::Sector { key, centre, radii: inner, angles, gap: st.sector_gap_px, colour: shownc });
                let subject = c.subject(*row);
                shown_as(&mut picture, &subject, "slice", Shown::Exact);
                slices.push(Slice { piece: arc.piece.clone(), radii: inner, a0: arc.a0, a1: arc.a1, then: to });
                let it = c.item(*row);
                if let Split::Withheld(_) = it.split {
                    shown_as(&mut picture, &subject, "split", Shown::Withheld);
                }
                let (o0, o1) = (arc.a0.max(to.0), arc.a1.min(to.1));
                let thick = (o1 - o0) * f32::midpoint(inner.0, inner.1) >= cx.ty(st.sector_share_font).size;
                if !hatched_ring && thick {
                    let share = it.share.as_ref().filter(|s| !s.text().look.is_missing());
                    let base_on = crate::layout::on_fill(colour, cx);
                    let on = if dimmed(&arc.piece) { base_on.with_alpha(st.label_dim_opacity) } else { base_on };
                    let name = facts::name_of(it.name).drawn;
                    let nt = cx.shape(&name, st.sector_name_font, None);
                    let placed = share.and_then(|s| {
                        let stt = cx.shape(&s.text().drawn, st.sector_share_font, None);
                        if names {
                            let w = nt.width.max(stt.width);
                            let h = nt.ascent + nt.descent + stt.ascent + stt.descent;
                            place_box(w, h, centre, inner, o0, o1, cx).map(|p| (p, Some((nt.clone(), w, h)), Some(stt)))
                        } else {
                            let w = stt.width;
                            let h = stt.ascent + stt.descent;
                            place_box(w, h, centre, inner, o0, o1, cx).map(|p| (p, None, Some(stt)))
                        }
                    });
                    let placed = placed.or_else(|| names.then(|| place_box(nt.width, nt.ascent + nt.descent, centre, inner, o0, o1, cx).map(|p| (p, Some((nt.clone(), nt.width, nt.ascent + nt.descent)), None))).flatten());
                    if let Some((p, name_line, share_line)) = placed {
                        let total_h = name_line.as_ref().map_or(0.0, |(t, _, _)| t.ascent + t.descent) + share_line.as_ref().map_or(0.0, |t| t.ascent + t.descent);
                        let mut top = p.y - f32::midpoint(total_h, 0.0);
                        if let Some((t, _, _)) = name_line {
                            let lh = t.ascent + t.descent;
                            picture.push(text_mark(key.child("name"), p.x - f32::midpoint(t.width, 0.0), top, lh, t, on));
                            top += lh;
                        }
                        if let Some(t) = share_line {
                            let lh = t.ascent + t.descent;
                            let x = p.x - f32::midpoint(t.width, 0.0);
                            picture.push(text_mark(key.child("share"), x, top, lh, t, on));
                            if let Some(s) = share {
                                shown(&mut picture, &subject, "share", s.text().look);
                            }
                        }
                    }
                }
                if !show_legend {
                    entries.push(Entry { piece: arc.piece.clone(), name: c.model.rows.cell(*row, c.cols.name).text().cloned(), span: (0.0, 0.0), node: Some((arc_bounds(centre, inner.1, arc.a0, arc.a1), item_spoken(c, &it))) });
                }
            }
            Kind::Child { row } => {
                if w2 < st.outer_min {
                    continue;
                }
                let parent = c.tree.parent[*row].map_or_else(|| ink.other, |p| part_colour(&c.model.rows, &c.cols, p, cx));
                let colour = child_colour(parent, tint_of(&c.model.rows, &c.cols, *row), &st.child_tint_ratios, cx);
                let alpha = if dimmed(&arc.piece) { st.outer_dim_opacity } else if active.as_ref() == Some(&arc.piece) { 1.0 } else { st.outer_rest_opacity };
                picture.push(Mark::Sector { key, centre, radii: outer, angles, gap: st.outer_sector_gap_px, colour: colour.with_alpha(alpha) });
                shown_as(&mut picture, &c.subject(*row), "slice", Shown::Exact);
                slices.push(Slice { piece: arc.piece.clone(), radii: outer, a0: arc.a0, a1: arc.a1, then: to });
                if show_legend {
                    if let Some(p) = c.tree.parent[*row] {
                        hidden.push((arc.piece.clone(), p));
                    }
                } else {
                    let it = c.item(*row);
                    entries.push(Entry { piece: arc.piece.clone(), name: c.model.rows.cell(*row, c.cols.name).text().cloned(), span: (0.0, 0.0), node: Some((arc_bounds(centre, outer.1, arc.a0, arc.a1), item_spoken(c, &it))) });
                }
            }
            Kind::PartRest => {
                if w2 < st.outer_min {
                    continue;
                }
                picture.push(Mark::Sector { key, centre, radii: outer, angles, gap: 0.0, colour: ground_ink });
                slices.push(Slice { piece: arc.piece.clone(), radii: outer, a0: arc.a0, a1: arc.a1, then: to });
                if let Piece::Row(k) = &arc.piece {
                    shown_as(&mut picture, &k.0, "split rest", Shown::Missing);
                }
            }
            Kind::PartTint { row } => {
                if w2 < st.outer_min {
                    continue;
                }
                let colour = mix(part_colour(&c.model.rows, &c.cols, *row, cx), cx.ink(st.child_tint), st.child_tint_ratios[0]);
                let alpha = if dimmed(&arc.piece) { st.outer_dim_opacity } else { st.outer_rest_opacity };
                picture.push(Mark::Sector { key, centre, radii: outer, angles, gap: st.sector_gap_px, colour: colour.with_alpha(alpha) });
                slices.push(Slice { piece: arc.piece.clone(), radii: outer, a0: arc.a0, a1: arc.a1, then: to });
            }
            Kind::Rest => {
                picture.push(Mark::Sector { key, centre, radii: wide, angles, gap: 0.0, colour: ground_ink });
                shown_as(&mut picture, &none, "unaccounted", Shown::Missing);
                slices.push(Slice { piece: Piece::Rest, radii: wide, a0: arc.a0, a1: arc.a1, then: to });
                if !show_legend && let Some(rest) = &c.whole.rest {
                    entries.push(Entry { piece: Piece::Rest, name: label(facts::REST), span: (0.0, 0.0), node: Some((arc_bounds(centre, outer.1, arc.a0, arc.a1), rest_spoken(c, rest))) });
                }
            }
            Kind::Unsplit => {
                picture.push(Mark::Sector { key, centre, radii: wide, angles, gap: 0.0, colour: ground_ink });
                slices.push(Slice { piece: Piece::Whole, radii: wide, a0: arc.a0, a1: arc.a1, then: to });
            }
        }
    }
    picture.push(Mark::Own(None));
    for &p in &undrawn {
        let v = c.value(p);
        let subject = c.subject(p);
        let look = c.look(&v);
        shown_as(&mut picture, &subject, "slice", if look.is_missing() { Shown::Missing } else { Shown::Withheld });
    }

    let hole = Rect::new(centre.x - inner.0, centre.y - inner.0, centre.x + inner.0, centre.y + inner.0);
    picture.push(Mark::Own(Some(Piece::Whole)));
    let whole_rect = centre_marks(c, hole, r, narrow, &mut picture);
    picture.push(Mark::Own(None));
    entries[0].node = Some((whole_rect, whole_spoken(c)));

    if !show_legend {
        for &p in &undrawn {
            let it = c.item(p);
            entries.push(Entry { piece: Piece::Row(c.model.rows.rows()[p].key.clone()), name: c.model.rows.cell(p, c.cols.name).text().cloned(), span: (0.0, 0.0), node: Some((bounds, item_spoken(c, &it))) });
        }
    }

    let mut open = Vec::new();
    let mut expandable = Vec::new();
    let list = show_legend.then(|| {
        let x = centre.x + r + st.list_gap;
        let w = st.legend_max.min(area.x1 - x);
        let inset = st.legend_band_inset;
        let rect = Rect::new((x - inset).max(body.x0), y + st.legend_top, (x + w + inset).min(body.x1), area.y1);
        let default = c.tree.parts.iter().copied().find(|&p| list::rows_below(c, p) > 0);
        let open_row = c.tree.parts.iter().copied().find(|&p| {
            let k = &c.model.rows.rows()[p].key;
            list::rows_below(c, p) > 0 && c.state.toggle(k).unwrap_or(Some(p) == default)
        });
        let mut lines = Vec::new();
        for &p in &c.tree.parts {
            let has = list::rows_below(c, p) > 0;
            let key = c.model.rows.rows()[p].key.clone();
            if has {
                expandable.push(key.clone());
            }
            let is_open = Some(p) == open_row;
            if is_open {
                open.push(key.clone());
            }
            lines.push(Line { piece: Piece::Row(key), row: Some(p), depth: 0, height: st.legend_row_height, open: has.then_some(is_open), last: false });
            if is_open {
                for kid in c.kids(p) {
                    lines.push(Line { piece: Piece::Row(c.model.rows.rows()[kid].key.clone()), row: Some(kid), depth: 1, height: st.legend_child_height, open: None, last: false });
                    for &item in &c.tree.kids[kid] {
                        lines.push(Line { piece: Piece::Row(c.model.rows.rows()[item].key.clone()), row: Some(item), depth: 1 + 1, height: st.legend_item_height, open: None, last: false });
                    }
                }
            }
        }
        if c.whole.rest.is_some() {
            lines.push(Line { piece: Piece::Rest, row: None, depth: 0, height: st.legend_row_height, open: None, last: false });
        }
        let sample = cx.styles.frame.label_sample_count as usize;
        let name_style = cx.ty(st.name_font);
        let item_style = cx.ty(st.item_font);
        let value_left = x + w - st.legend_share_width - st.legend_gap - st.legend_value_width;
        let in_view = list::in_view(&lines, rect.height(), c.state.list.scroll);
        let use_tags = widget_core::fit::use_alt_for_group_with(
            &in_view,
            sample,
            |line| {
                let Some(i) = line.row else { return 0 };
                if facts::country_of(&c.model.rows, &c.cols, i).is_none() {
                    return 0;
                }
                c.model.rows.cell(i, c.cols.name).text().and_then(widget_core::TextValue::text).map_or(0, |s| s.as_str().len()) + usize::from(line.depth)
            },
            |line| {
                let i = line.row?;
                let _ = facts::country_of(&c.model.rows, &c.cols, i)?;
                let tv = c.model.rows.cell(i, c.cols.name).text()?;
                let f = facts::name_of(tv);
                if f.look.is_missing() {
                    return Some(true);
                }
                let sw_size = if line.depth == 0 { st.swatch } else { st.child_swatch };
                let sw_x = x + if line.depth == 0 { st.legend_swatch_x } else { st.legend_name_x + st.child_indent * f32::from(line.depth.saturating_sub(1)) };
                let name_x = sw_x + sw_size + st.legend_name_gap;
                let room = (value_left - st.legend_name_gap - name_x).max(0.0);
                let font = if line.depth == 0 { &name_style } else { &item_style };
                Some(cx.text.width(&f.drawn, font) <= room)
            },
        );
        let (area, more) = list::area(c, rect, &lines, (w, 0.0, 0.0, 0.0), use_tags, prior, |_| true, |line| legend_row(c, line, rect, (x, x + w), use_tags));
        entries.extend(more);
        area
    });
    let listed: std::collections::HashMap<&Piece, usize> = entries.iter().enumerate().map(|(i, e)| (&e.piece, i)).collect();
    let unlisted = hidden
        .into_iter()
        .filter(|(piece, _)| !listed.contains_key(piece))
        .map(|(piece, p)| {
            let parent = Piece::Row(c.model.rows.rows()[p].key.clone());
            let at = listed.get(&parent).copied().unwrap_or(0);
            (piece, at)
        })
        .collect();
    composition_shown(c, &mut picture);
    let ring = Some(RingGeo { centre, inner, outer: if w2 < st.outer_min { (0.0, 0.0) } else { outer }, slices, bounds });
    BreakdownLayout { body, form: Form::Ring, narrow, cols: c.cols.clone(), picture, picture_stamp: Stamp::fresh(), whole_rect, list, entries, unlisted, ring, open, expandable, composition: Default::default(), index: Default::default() }
}

fn centre_marks(c: &Ctx2<'_, '_>, hole: Rect, outer_r: f32, narrow: bool, marks: &mut Vec<Mark>) -> Rect {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let spec = &c.model.spec.0;
    let none: Arc<str> = Arc::from("");
    let k = |s: &'static str| Key::of(("breakdown", "centre", s));
    let f = c.whole.value.text();
    let room = hole.width();
    let verb = (!narrow).then(|| cx.shape(&spec.label, st.centre_label, None));
    let primary_font = if narrow || outer_r < st.centre_compact_radius { st.centre_figure_compact } else { st.centre_figure };
    let big = cx.shape(&f.drawn, primary_font, None);
    let figure = if big.width <= room {
        big
    } else {
        let mid = cx.shape(&f.drawn, st.centre_figure_compact, None);
        if mid.width <= room { mid } else { cx.shape(&f.drawn, st.value_font, None) }
    };
    let mut lines: Vec<String> = Vec::new();
    if !narrow && let Some(u) = &spec.unit {
        lines.push(u.to_string());
    }
    if let Some(n) = composition_note(c) {
        lines.push(n.to_owned());
    }
    let lh = |t: &scene_marks::ShapedText| t.ascent + t.descent;
    let notes: Vec<scene_marks::ShapedText> = lines.iter().map(|l| cx.shape(l, st.centre_label, None)).collect();
    let gap = st.centre_line_gap;
    let gaps = usize::from(verb.is_some()) + notes.len();
    let height = verb.as_ref().map_or(0.0, lh) + lh(&figure) + notes.iter().map(lh).sum::<f32>() + gap * gaps as f32;
    let r = f32::midpoint(hole.width(), 0.0);
    let cy = hole.centre().y;
    let chord = |y0: f32, y1: f32| {
        let d = (y0 - cy).abs().max((y1 - cy).abs());
        let half = (r * r - d * d).max(0.0).sqrt();
        (half + half - st.label_margin - st.label_margin).max(0.0)
    };
    let mut top = cy - f32::midpoint(height, 0.0);
    if let Some(t) = verb {
        let h = lh(&t);
        if t.width <= chord(top, top + h) {
            marks.push(text_mark(k("verb"), hole.centre().x - f32::midpoint(t.width, 0.0), top, h, t, ink.secondary));
        }
        top += h + gap;
    }
    let fh = lh(&figure);
    let fw = figure.width;
    let fx = hole.centre().x - f32::midpoint(fw, 0.0);
    let figure_rect = Rect::new(fx, top, fx + fw, top + fh);
    if f.look.is_missing() {
        let slot = Rect::new(hole.x0, top, hole.x1, top + fh);
        let stub = widget_core::paint::missing_stub(slot, f, false, cx);
        let shift = hole.centre().x - stub.extent.centre().x;
        let mut m = Vec::new();
        missing_marks(k("missing"), slot.translate(shift, 0.0), f, false, cx, &mut m);
        marks.extend(m);
    } else {
        marks.push(text_mark(k("figure"), fx, top, fh, figure, ink.primary));
    }
    shown(marks, &none, "whole", f.look);
    top += fh;
    for (n, t) in notes.into_iter().enumerate() {
        top += gap;
        let h = lh(&t);
        let room = chord(top, top + h);
        if t.width <= room && !t.truncated {
            marks.push(text_mark(k("note").child(n as u64), hole.centre().x - f32::midpoint(t.width, 0.0), top, h, t, ink.secondary));
        }
        top += h;
    }
    figure_rect
}

fn chevron(key: Key, x: f32, mid: f32, open: bool, cx: &widget_core::Ctx<'_>, marks: &mut Vec<Mark>) {
    let f = &cx.styles.frame;
    let s = f.chevron_size;
    let colour = cx.ink(cx.styles.breakdown.secondary_ink);
    let (a, b, d) = if open { (Point::new(x - s, mid - f32::midpoint(s, 0.0)), Point::new(x + s, mid - f32::midpoint(s, 0.0)), Point::new(x, mid + f32::midpoint(s, 0.0))) } else { (Point::new(x - f32::midpoint(s, 0.0), mid - s), Point::new(x - f32::midpoint(s, 0.0), mid + s), Point::new(x + f32::midpoint(s, 0.0), mid)) };
    marks.push(Mark::Line { key: key.child("a"), from: a, to: d, width: f.chevron_stroke, colour });
    marks.push(Mark::Line { key: key.child("b"), from: b, to: d, width: f.chevron_stroke, colour });
}

fn legend_row(c: &Ctx2<'_, '_>, line: &Line, rect: Rect, (left, right): (f32, f32), use_tags: bool) -> (Vec<Mark>, Spoken) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let h = line.height;
    let mid = f32::midpoint(h, 0.0);
    let band = Rect::new(rect.x0, 0.0, rect.x1, h);
    let mut marks = Vec::new();
    list::bands(c, &line.piece, band, &mut marks);
    let (group, _) = list::group_key(&line.piece);
    let k = |s: &'static str| group.child(s);
    let share_right = right;
    let value_right = share_right - st.legend_share_width - st.legend_gap;
    let value_left = value_right - st.legend_value_width;
    let sw_size = if line.depth == 0 { st.swatch } else { st.child_swatch };
    let sw_x = left + if line.depth == 0 { st.legend_swatch_x } else { st.legend_name_x + st.child_indent * f32::from(line.depth.saturating_sub(1)) };
    let sw = Rect::from_size(sw_x, (mid - f32::midpoint(sw_size, 0.0)).round(), sw_size, sw_size);
    let name_x = sw.x1 + st.legend_name_gap;
    let name_w = (value_left - st.legend_name_gap - name_x).max(0.0);
    let Some(i) = line.row else {
        let rest = c.whole.rest.clone().expect("a rest line has a rest");
        crate::layout::missing_swatch(k("swatch"), sw, st.swatch_radius, cx, &mut marks);
        if let Some(name) = cx.fit_words(facts::REST, None, false, st.name_font, name_w) {
            marks.push(text_mark(k("name"), name_x, 0.0, h, name, ink.secondary));
        }
        legend_value(c, &rest, value_right, h, k("value"), st.value_font, ink.primary, &mut marks);
        shown_as(&mut marks, &Arc::from(""), "unaccounted", Shown::Missing);
        return (marks, rest_spoken(c, &rest));
    };
    let it = c.item(i);
    let subject = c.subject(i);
    if let Some(open) = line.open {
        chevron(k("chevron"), left + f32::midpoint(st.chevron_width, 0.0), mid, open, cx, &mut marks);
    }
    let colour = crate::layout::row_colour(&c.model.rows, &c.cols, &c.tree, i, &st.child_tint_ratios, cx);
    let f = it.value.text();
    if f.look.is_missing() {
        crate::layout::missing_swatch(k("swatch"), sw, st.swatch_radius, cx, &mut marks);
    } else {
        marks.push(Mark::Fill { key: k("swatch"), rect: Tween::from(sw), colour, radius: st.swatch_radius, corners: Corners::ROUND });
    }
    let name = widget_core::format::name_or_tag(facts::name_of(it.name), facts::country_of(&c.model.rows, &c.cols, i));
    let font = if line.depth == 0 { st.name_font } else { st.item_font };
    let name_ink = if name.look.is_missing() || f.look.is_missing() || line.depth > 0 { ink.secondary } else { ink.primary };
    let tag = (!name.look.is_missing()).then(|| facts::country_of(&c.model.rows, &c.cols, i)).flatten();
    if let Some(shaped) = cx.fit_words(&name.drawn, tag, use_tags, font, name_w) {
        marks.push(text_mark(k("name"), name_x, 0.0, h, shaped, name_ink));
    }
    shown(&mut marks, &subject, "name", name.look);
    if f.look.is_missing() {
        let t = cx.shape(&f.drawn, st.share_font, Some((share_right - value_left).max(0.0)));
        marks.push(text_mark(k("missing"), share_right - t.width, 0.0, h, t, ink.missing));
    } else {
        let (v_font, v_ink) = if line.depth == 0 { (st.value_font, ink.primary) } else { (st.item_font, ink.secondary) };
        legend_value(c, &it.value.value(), value_right, h, k("value"), v_font, v_ink, &mut marks);
        let drawn = it.share.as_ref().and_then(|s| {
            let sf = s.text();
            if sf.look.is_missing() {
                return None;
            }
            let t = cx.shape(&sf.drawn, st.share_font, None);
            marks.push(text_mark(k("share"), share_right - t.width, 0.0, h, t, ink.secondary));
            Some(sf.look)
        });
        list::share_shown(c, &it, drawn, &mut marks);
    }
    shown(&mut marks, &subject, "value", f.look);
    if let Some(_a) = &it.art {
        shown_as(&mut marks, &subject, "art", Shown::Missing);
    }
    (marks, item_spoken(c, &it))
}

#[expect(clippy::too_many_arguments, reason = "a legend value takes its position, style role and ink")]
fn legend_value(c: &Ctx2<'_, '_>, v: &Value, right: f32, h: f32, key: Key, font: scene_style::TypeRole, ink: Color, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let f = printed(v, &c.model.spec.0.format);
    let t = cx.shape(&f.drawn, font, None);
    marks.push(text_mark(key, right - t.width, 0.0, h, t, ink));
}
