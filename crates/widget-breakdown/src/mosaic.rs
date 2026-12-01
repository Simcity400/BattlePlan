use std::sync::Arc;

use scene_marks::{Corners, Key, Rect, Stamp, Tween};
use widget_core::ctx::mix;
use widget_core::{Shown, Value};

use crate::facts::{self, Split};
use crate::layout::{BreakdownLayout, Ctx2, Entry, Ink, Mark, Piece, amount, child_colour, exact, inner_rect, item_spoken, part_colour, positive, qualified, rest_spoken, shown, shown_as, text_mark, tint_of, total_line, whole_spoken};
use crate::list::label;
use crate::model::Form;
use crate::ring::footnote_marks;

fn worst(row: &[f64], sum: f64, short: f64, scale: f64) -> f64 {
    if row.is_empty() || short <= 0.0 || sum <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = short * short;
    let area = sum * scale;
    let (mut hi, mut lo) = (0.0f64, f64::INFINITY);
    for w in row {
        let a = w * scale;
        hi = hi.max(a);
        lo = lo.min(a);
    }
    if lo <= 0.0 {
        return f64::INFINITY;
    }
    ((s2 * hi) / (area * area)).max((area * area) / (s2 * lo))
}

pub fn squarify(weights: &[f64], bounds: Rect, gap: f32) -> (Vec<Option<Rect>>, Vec<i64>) {
    let mut rects = vec![None; weights.len()];
    let items: Vec<usize> = (0..weights.len()).filter(|&i| weights[i] > 0.0).collect();
    let mut packing = vec![items.len() as i64];
    let total: f64 = items.iter().map(|&i| weights[i]).sum();
    if total <= 0.0 || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return (rects, packing);
    }
    let (mut rx, mut ry, mut rw, mut rh) = (f64::from(bounds.x0), f64::from(bounds.y0), f64::from(bounds.width()), f64::from(bounds.height()));
    let mut remaining = total;
    let mut cursor = 0;
    let tiny = f64::from(f32::midpoint(1.0, 0.0));
    while cursor < items.len() && rw > tiny && rh > tiny {
        let scale = (rw * rh) / remaining;
        let horizontal = rw >= rh;
        let short = if horizontal { rh } else { rw };
        let mut row: Vec<f64> = Vec::new();
        let mut members = Vec::new();
        let mut sum = 0.0;
        let mut best = f64::INFINITY;
        while cursor < items.len() {
            let w = weights[items[cursor]];
            row.push(w);
            let next = worst(&row, sum + w, short, scale);
            if !members.is_empty() && next > best {
                row.pop();
                break;
            }
            members.push(items[cursor]);
            sum += w;
            best = next;
            cursor += 1;
        }
        packing.push(if horizontal { members.len() as i64 } else { -(members.len() as i64) });
        let thick = if short > 0.0 { sum * scale / short } else { 0.0 };
        let mut offset = 0.0;
        let g = f64::from(gap);
        for &m in &members {
            let len = if sum > 0.0 { weights[m] / sum * short } else { 0.0 };
            let (x, y, w, h) = if horizontal { (rx, ry + offset, thick, len) } else { (rx + offset, ry, len, thick) };
            let (tw, th) = ((w - g).max(0.0), (h - g).max(0.0));
            if tw > tiny && th > tiny {
                let half = g / (1.0 + 1.0);
                rects[m] = Some(Rect::from_size((x + half) as f32, (y + half) as f32, tw as f32, th as f32));
            }
            offset += len;
        }
        if horizontal {
            rx += thick;
            rw = (rw - thick).max(0.0);
        } else {
            ry += thick;
            rh = (rh - thick).max(0.0);
        }
        remaining -= sum;
    }
    (rects, packing)
}

struct Plan {
    pieces: Vec<Option<Piece>>,
    rects: Vec<Option<Rect>>,
    packing: Vec<i64>,
}

fn top_plan(c: &Ctx2<'_, '_>, area: Rect) -> Plan {
    let st = &c.cx.styles.breakdown;
    let mut pieces = Vec::new();
    let mut weights = Vec::new();
    for &p in &c.tree.parts {
        if let Some(v) = positive(&c.value(p)) {
            pieces.push(Some(Piece::Row(c.model.rows.rows()[p].key.clone())));
            weights.push(v);
        }
    }
    let sum: f64 = weights.iter().sum();
    let gross = c.whole.withheld.is_some() && !matches!(c.model.spec.0.whole, Value::Partial { bound: widget_core::Bound::AtLeast, .. });
    if !gross
        && c.whole.unsplit.is_none()
        && let Some(whole) = positive(&c.model.spec.0.whole).filter(|w| *w > sum)
    {
        pieces.push(c.whole.rest.is_some().then_some(Piece::Rest));
        weights.push(whole - sum);
    }
    let (rects, packing) = squarify(&weights, area, st.mosaic_gap);
    Plan { pieces, rects, packing }
}

pub fn layout(c: &Ctx2<'_, '_>, body: Rect) -> BreakdownLayout {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let narrow = body.width() < st.narrow_below;
    let inner = inner_rect(body, narrow, cx);
    let mut picture = Vec::new();
    let total = total_line(c, Rect::new(inner.x0, inner.y0, inner.x1, inner.y0 + st.total_line_height), narrow, &mut picture);
    let undrawn: Vec<usize> = c.tree.parts.iter().copied().filter(|&p| positive(&c.value(p)).is_none() && amount(&c.value(p)).is_none_or(|v| v < 0.0)).collect();
    let foot_h = if undrawn.is_empty() { 0.0 } else { st.legend_row_height };
    let top = (total.rect.y1 + st.total_gap).min(inner.y1);
    let area = Rect::new(inner.x0, top, inner.x1, (inner.y1 - foot_h).max(top));
    let none: Arc<str> = Arc::from("");
    let mut entries = vec![Entry { piece: Piece::Whole, name: label(&c.model.spec.0.label), span: (0.0, 0.0), node: Some((total.figure, whole_spoken(c))) }];
    let ground = cx.ink(cx.styles.missing.hatch_ground);
    if c.whole.unsplit.is_some() {
        picture.push(Mark::Own(Some(Piece::Whole)));
        picture.push(Mark::Fill { key: Key::of(("breakdown", "unsplit", "ground")), rect: Tween::from(area), colour: ground, radius: st.mosaic_radius, corners: Corners::ROUND });
        picture.push(Mark::Hatch { key: Key::of(("breakdown", "unsplit")), rect: Tween::from(area), radius: st.mosaic_radius });
    }
    let now = top_plan(c, area);
    let then = c.next.filter(|n| n.spec.0.form == Form::Mosaic).map(|n| {
        let cols = facts::Cols::of(&n.rows);
        let tree = facts::Tree::of(&n.rows, &cols);
        let whole = facts::whole(&n.rows, &cols, &tree, &n.spec.0);
        let nc = Ctx2 { model: n, next: None, state: c.state, cx, cols, tree, whole };
        let same_hatch = exact(nc.whole_look()) == exact(c.whole_look());
        (top_plan(&nc, area), same_hatch)
    });
    let then = then.filter(|(t, same)| *same && t.pieces == now.pieces && t.packing == now.packing && t.rects.iter().zip(&now.rects).all(|(a, b)| a.is_some() == b.is_some())).map(|(t, _)| t);
    let whole_q = !exact(c.whole_look());
    let active = c.state.list.hover.clone().or_else(|| c.state.list.keyboard.then(|| c.state.list.focus.clone()).flatten());
    for (n, piece) in now.pieces.iter().enumerate() {
        let Some(rect) = now.rects[n] else { continue };
        let to = then.as_ref().and_then(|t| t.rects[n]).unwrap_or(rect);
        let tw = Tween::new(rect, to);
        picture.push(Mark::Own(Some(piece.clone().unwrap_or(Piece::Whole))));
        let Some(piece) = piece else {
            let key = Key::of(("breakdown", "tile", "not known"));
            picture.push(Mark::Fill { key, rect: tw, colour: ground, radius: st.mosaic_radius, corners: Corners::ROUND });
            picture.push(Mark::Hatch { key: key.child("hatch"), rect: tw, radius: st.mosaic_radius });
            shown_as(&mut picture, &none, "not known", Shown::Missing);
            continue;
        };
        let key = Key::of(("breakdown", "tile", format!("{piece:?}").as_str()));
        match piece {
            Piece::Rest => {
                picture.push(Mark::Fill { key, rect: tw, colour: ground, radius: st.mosaic_radius, corners: Corners::ROUND });
                picture.push(Mark::Hatch { key: key.child("hatch"), rect: tw, radius: st.mosaic_radius });
                shown_as(&mut picture, &none, "unaccounted", Shown::Missing);
                if let Some(rest) = &c.whole.rest {
                    entries.push(Entry { piece: Piece::Rest, name: label(facts::REST), span: (0.0, 0.0), node: Some((rect, rest_spoken(c, rest))) });
                    labels(c, key, held(tw), facts::REST, &crate::layout::printed(rest, &c.model.spec.0.format).drawn, None, ink.secondary, false, &mut picture);
                }
            }
            Piece::Row(k) => {
                let Some(p) = c.model.rows.position(k) else { continue };
                let it = c.item(p);
                let subject = c.subject(p);
                let base = part_colour(&c.model.rows, &c.cols, p, cx);
                let hatched = whole_q || qualified(it.value.text().look);
                let kids: Vec<usize> = c.kids(p).into_iter().filter(|&kid| positive(&c.value(kid)).is_some()).collect();
                let group = matches!(it.split, Split::Drawn { .. }) && !kids.is_empty() && rect.width() > st.mosaic_group_min_width && rect.height() > st.mosaic_group_min_height;
                let share = it.share.as_ref().filter(|s| !s.text().look.is_missing() && !whole_q);
                let value = it.value.text().drawn.clone();
                let value_line = share.map_or_else(|| value.clone(), |s| format!("{value} · {}", s.text().drawn));
                let name = facts::name_of(it.name).drawn;
                let colour = if group { mix(base, cx.ink(st.group_tint), st.mosaic_group_shade_ratio) } else { base };
                picture.push(Mark::Fill { key, rect: tw, colour, radius: st.mosaic_radius, corners: Corners::ROUND });
                if hatched && !group {
                    picture.push(Mark::Hatch { key: key.child("hatch"), rect: tw, radius: st.mosaic_radius });
                }
                if active.as_ref() == Some(piece) && !group {
                    picture.push(Mark::Outline { key: key.child("active"), rect: tw, colour: cx.ink(st.active_line), width: st.mosaic_active_width, radius: st.mosaic_radius });
                }
                let on = crate::layout::on_fill(colour, cx);
                labels(c, key, held(tw), &name, &value, Some(&value_line), on, group, &mut picture);
                shown_as(&mut picture, &subject, "tile", if hatched { Shown::Partial } else { Shown::Exact });
                if let Some(s) = share
                    && rect.width() >= st.mosaic_share_min_width
                {
                    shown(&mut picture, &subject, "share", s.text().look);
                }
                if let Split::Withheld(_) = it.split {
                    shown_as(&mut picture, &subject, "split", Shown::Withheld);
                }
                entries.push(Entry { piece: piece.clone(), name: c.model.rows.cell(p, c.cols.name).text().cloned(), span: (0.0, 0.0), node: Some((rect, item_spoken(c, &it))) });
                if group {
                    let inner_of = |r: Rect| Rect::new(r.x0 + st.mosaic_child_gap + st.mosaic_child_gap, r.y0 + st.mosaic_group_header, r.x1 - st.mosaic_child_gap - st.mosaic_child_gap, r.y1 - st.mosaic_child_gap - st.mosaic_child_gap);
                    let (inner, inner_to) = (inner_of(rect), inner_of(to));
                    let follow = |r: Rect| Tween::new(r, within(r, inner, inner_to));
                    let pv = positive(&it.value.value()).unwrap_or(0.0);
                    let mut weights: Vec<f64> = kids.iter().map(|&kid| positive(&c.value(kid)).unwrap_or(0.0) / pv.max(f64::MIN_POSITIVE)).collect();
                    let filled: f64 = weights.iter().sum();
                    let rest = matches!(it.split, Split::Drawn { rest: Some(_) }) && filled < 1.0;
                    if rest {
                        weights.push(1.0 - filled);
                    }
                    let (child_rects, _) = squarify(&weights, inner, st.mosaic_child_gap);
                    for (j, &kid) in kids.iter().enumerate() {
                        let Some(cr) = child_rects[j] else { continue };
                        let kit = c.item(kid);
                        let kpiece = Piece::Row(c.model.rows.rows()[kid].key.clone());
                        let kkey = Key::of(("breakdown", "tile", format!("{kpiece:?}").as_str()));
                        let kc = child_colour(base, tint_of(&c.model.rows, &c.cols, kid), &st.tile_tint_ratios, cx);
                        let kh = hatched || qualified(kit.value.text().look);
                        let ctw = follow(cr);
                        picture.push(Mark::Own(Some(kpiece.clone())));
                        picture.push(Mark::Fill { key: kkey, rect: ctw, colour: kc, radius: st.mosaic_child_radius, corners: Corners::ROUND });
                        if kh {
                            picture.push(Mark::Hatch { key: kkey.child("hatch"), rect: ctw, radius: st.mosaic_child_radius });
                        }
                        if active.as_ref() == Some(&kpiece) {
                            picture.push(Mark::Outline { key: kkey.child("active"), rect: ctw, colour: cx.ink(st.active_line), width: st.mosaic_active_width, radius: st.mosaic_child_radius });
                        }
                        let kshare = kit.share.as_ref().filter(|s| !s.text().look.is_missing() && !whole_q);
                        let kv = kit.value.text().drawn.clone();
                        let kline = kshare.map_or_else(|| kv.clone(), |s| format!("{kv} · {}", s.text().drawn));
                        let kon = crate::layout::on_fill(kc, cx);
                        labels(c, kkey, held(ctw), &facts::name_of(kit.name).drawn, &kv, Some(&kline), kon, false, &mut picture);
                        let ksub = c.subject(kid);
                        shown_as(&mut picture, &ksub, "tile", if kh { Shown::Partial } else { Shown::Exact });
                        entries.push(Entry { piece: kpiece, name: c.model.rows.cell(kid, c.cols.name).text().cloned(), span: (0.0, 0.0), node: Some((cr, item_spoken(c, &kit))) });
                    }
                    if rest && let Some(rr) = child_rects[kids.len()] {
                        let rkey = key.child("rest");
                        picture.push(Mark::Own(Some(piece.clone())));
                        picture.push(Mark::Fill { key: rkey, rect: follow(rr), colour: ground, radius: st.mosaic_child_radius, corners: Corners::ROUND });
                        picture.push(Mark::Hatch { key: rkey.child("hatch"), rect: follow(rr), radius: st.mosaic_child_radius });
                        shown_as(&mut picture, &subject, "split rest", Shown::Missing);
                    }
                }
            }
            _ => {}
        }
    }
    picture.push(Mark::Own(None));
    if !undrawn.is_empty() {
        let rect = Rect::new(inner.x0, inner.y1 - foot_h, inner.x1, inner.y1);
        footnote_marks(c, rect, &undrawn, &mut picture);
        for &p in &undrawn {
            let it = c.item(p);
            entries.push(Entry { piece: Piece::Row(c.model.rows.rows()[p].key.clone()), name: c.model.rows.cell(p, c.cols.name).text().cloned(), span: (0.0, 0.0), node: Some((rect, item_spoken(c, &it))) });
            let look = c.look(&c.value(p));
            shown_as(&mut picture, &c.subject(p), "tile", if look.is_missing() { Shown::Missing } else { Shown::Withheld });
        }
    }
    BreakdownLayout { body, form: Form::Mosaic, narrow, cols: c.cols.clone(), picture, picture_stamp: Stamp::fresh(), whole_rect: total.figure, list: None, entries, unlisted: Vec::new(), ring: None, open: Vec::new(), expandable: Vec::new(), composition: Default::default(), index: Default::default() }
}

fn held(t: Tween<Rect>) -> Rect {
    let (a, b) = (t.from, t.to);
    let r = Rect::new(a.x0.max(b.x0), a.y0.max(b.y0), a.x1.min(b.x1), a.y1.min(b.y1));
    Rect::new(r.x0, r.y0, r.x1.max(r.x0), r.y1.max(r.y0))
}

fn within(r: Rect, from: Rect, to: Rect) -> Rect {
    let sx = (to.width() / from.width()).max(0.0);
    let sy = (to.height() / from.height()).max(0.0);
    let x = |v: f32| to.x0 + (v - from.x0) * sx;
    let y = |v: f32| to.y0 + (v - from.y0) * sy;
    Rect::new(x(r.x0), y(r.y0), x(r.x1), y(r.y1))
}

#[expect(clippy::too_many_arguments, reason = "a tile's labels read its rect, both lines and the ink chosen for its fill")]
fn labels(c: &Ctx2<'_, '_>, key: Key, rect: Rect, name: &str, value: &str, wide_value: Option<&str>, ink: scene_marks::Color, group: bool, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let pad = st.mosaic_label_pad;
    let room = (rect.width() - pad - pad).max(0.0);
    if group {
        let h = st.mosaic_group_header;
        let mut right = rect.x1 - pad;
        if rect.width() > st.mosaic_group_value_min_width {
            let t = cx.shape(wide_value.unwrap_or(value), st.mosaic_value_font, None);
            right -= t.width;
            marks.push(text_mark(key.child("value"), right, rect.y0, h, t, ink.with_alpha(st.mosaic_value_opacity)));
            right -= st.mosaic_header_gap;
        }
        let t = cx.shape(name, st.mosaic_name_font, Some((right - rect.x0 - pad).max(0.0)));
        marks.push(text_mark(key.child("name"), rect.x0 + pad, rect.y0, h, t, ink));
        return;
    }
    if rect.width() < st.mosaic_label_min_width || rect.height() < st.mosaic_label_min_height {
        return;
    }
    if rect.height() >= st.mosaic_two_line_min_height {
        let nt = cx.shape(name, st.mosaic_name_font, Some(room));
        let line = nt.ascent + nt.descent;
        marks.push(text_mark(key.child("name"), rect.x0 + pad, rect.y0 + pad, line, nt, ink));
        let shown = if rect.width() >= st.mosaic_share_min_width { wide_value.unwrap_or(value) } else { value };
        let vt = cx.shape(shown, st.mosaic_value_font, Some(room));
        let vl = vt.ascent + vt.descent;
        marks.push(text_mark(key.child("value"), rect.x0 + pad, rect.y0 + pad + line + st.mosaic_line_gap, vl, vt, ink.with_alpha(st.mosaic_value_opacity)));
    } else {
        let nt = cx.shape(name, st.mosaic_name_font, Some(room));
        let x = rect.centre().x - f32::midpoint(nt.width, 0.0);
        marks.push(text_mark(key.child("name"), x, rect.y0, rect.height(), nt, ink));
    }
}
