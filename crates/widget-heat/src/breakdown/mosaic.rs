use widget_core::hash::HashMap;

use scene_marks::{Corners, Key, Point, Rect};
use widget_core::ctx::Ctx;
use widget_core::model::RowKey;
use widget_core::legend_at::LegendAt;
use widget_core::paint::{LegendEntry, Pattern, legend_fit, legend_lines, legend_places, legend_rows_at};

use crate::breakdown::layout::{self, BreakdownLayout, Cx, Entry, Ink, Mark, Size, colour_of, dimmed, key, on_fill, text_mark};
use crate::breakdown::level::{Colour, Piece, Shown};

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

pub(crate) fn squarify(weights: &[f64], bounds: Rect, gap: f32, tiny: f32) -> Vec<Option<Rect>> {
    let mut rects = vec![None; weights.len()];
    let items: Vec<usize> = (0..weights.len()).filter(|&i| weights[i] > 0.0).collect();
    let total: f64 = items.iter().map(|&i| weights[i]).sum();
    if total <= 0.0 || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return rects;
    }
    let (mut rx, mut ry, mut rw, mut rh) = (f64::from(bounds.x0), f64::from(bounds.y0), f64::from(bounds.width()), f64::from(bounds.height()));
    let mut remaining = total;
    let mut cursor = 0;
    let tiny = f64::from(tiny);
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
        let thick = if short > 0.0 { sum * scale / short } else { 0.0 };
        let mut offset = 0.0;
        let g = f64::from(gap);
        for &m in &members {
            let len = if sum > 0.0 { weights[m] / sum * short } else { 0.0 };
            let (x, y, w, h) = if horizontal { (rx, ry + offset, thick, len) } else { (rx + offset, ry, len, thick) };
            let (tw, th) = ((w - g).max(0.0), (h - g).max(0.0));
            if tw > tiny && th > tiny {
                rects[m] = Some(Rect::from_size((x + f64::midpoint(g, 0.0)) as f32, (y + f64::midpoint(g, 0.0)) as f32, tw as f32, th as f32));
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
    rects
}

fn special(s: &Shown) -> bool {
    !matches!(s.piece, Piece::Row(_)) || s.colour == Colour::Other
}

pub fn ordered<'a>(parts: &'a [Shown]) -> Vec<&'a Shown> {
    let mut out: Vec<&Shown> = parts.iter().filter(|s| s.amount.is_some()).collect();
    out.sort_by(|a, b| special(a).cmp(&special(b)).then_with(|| b.amount.unwrap_or(0.0).total_cmp(&a.amount.unwrap_or(0.0))));
    out
}

fn tile_label(c: &Cx<'_, '_>, s: &Shown, rect: Rect, fill: scene_marks::Color, under: scene_marks::Color, marks: &mut Vec<Mark>) -> bool {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = on_fill(layout::drawn_over(fill, c.dim(&s.piece), under, cx), cx);
    let pad = st.tile_pad;
    let room = rect.width() - pad - pad;
    let name_h = cx.ty(st.tile_name_font).line_height;
    if room <= 0.0 || rect.height() < name_h + pad {
        return false;
    }
    let p = &s.piece;
    let top = rect.y0 + pad * st.tile_top_ratio;
    let flag = layout::flag_of(c, s).filter(|_| room >= st.flag_w && rect.height() >= st.flag_h + pad + pad);
    let lead = flag.as_ref().map_or(0.0, |_| st.flag_w + st.art_gap);
    let lines = super::ring::caption(c, &s.name, st.tile_name_font, room - lead).filter(|lines| rect.height() >= name_h * lines.len() as f32 + pad).unwrap_or_default();
    if lines.is_empty() && flag.is_none() {
        return false;
    }
    if let Some(art) = flag {
        let at = Rect::from_size(rect.x0 + pad, (top + f32::midpoint(name_h, -st.flag_h)).round(), st.flag_w, st.flag_h);
        marks.push(Mark::Art { key: key("tile flag", p), rect: at, art, radius: widget_core::art::flag_radius(cx) });
    }
    let names_h = name_h * lines.len().max(1) as f32;
    for (i, line) in lines.into_iter().enumerate() {
        marks.push(text_mark(key("tile name", p).child(i), rect.x0 + pad + lead, top + name_h * i as f32, name_h, line, ink));
    }
    let value_h = cx.ty(st.tile_value_font).line_height;
    if c.size == Size::Tiny || rect.height() < names_h + value_h + pad + pad {
        return true;
    }
    let amount = c.amount_text(s).drawn;
    let line = match layout::share_drawn(s) {
        Some(sh) => format!("{amount} \u{b7} {sh}"),
        None => amount,
    };
    let v = cx.shape(&line, st.tile_value_font, None);
    if v.width <= room {
        marks.push(text_mark(key("tile value", p), rect.x0 + pad, top + names_h + st.tile_line_gap, value_h, v, ink));
    }
    true
}

fn tiles(c: &Cx<'_, '_>, area: Rect, legend: bool, marks: &mut Vec<Mark>, anchors: &mut HashMap<Piece, Rect>) -> Vec<Piece> {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let parts = ordered(&c.level.parts);
    let weights: Vec<f64> = parts.iter().map(|s| if hidden(c.model, s) { 0.0 } else { s.amount.unwrap_or(0.0) }).collect();
    let rects = squarify(&weights, area, st.mosaic_gap, st.tile_min);
    let mut cut = Vec::new();
    for (s, r) in parts.iter().zip(rects) {
        let Some(r) = r else {
            cut.push(s.piece.clone());
            continue;
        };
        let p = &s.piece;
        anchors.insert(p.clone(), r);
        marks.push(Mark::Own(Some(p.clone())));
        if s.colour == Colour::Hatch {
            marks.push(Mark::Hatch { key: key("tile", p), rect: r, radius: st.mosaic_radius });
            marks.push(Mark::Own(None));
            marks.push(Mark::Area { piece: p.clone(), rect: r });
            continue;
        }
        let fill = colour_of(s, cx);
        marks.push(Mark::Fill { key: key("tile", p), rect: r, colour: dimmed(fill, c.dim(p), cx), radius: st.mosaic_radius, corners: Corners::ROUND });
        marks.push(Mark::Own(None));
        marks.push(Mark::Area { piece: p.clone(), rect: r });
        let roomy = r.width() > st.group_min_w && r.height() > st.group_min_h;
        let keyed = roomy && legend;
        let grouped = !s.own.is_empty() && roomy;
        if !grouped {
            if !tile_label(c, s, r, fill, layout::ground(cx), marks) && !keyed {
                cut.push(p.clone());
            }
            continue;
        }
        let head = Rect::new(r.x0, r.y0, r.x1, r.y0 + st.group_height);
        let text = match layout::share_drawn(s) {
            Some(sh) => format!("{} \u{b7} {sh}", s.name),
            None => s.name.clone(),
        };
        let flag = layout::flag_of(c, s);
        let lead = flag.as_ref().map_or(0.0, |_| st.flag_w + st.art_gap);
        let room = head.width() - st.tile_pad - st.tile_pad - lead;
        match cx.fit_entire(&text, st.group_font, room).or_else(|| cx.fit_entire(&s.name, st.group_font, room)) {
            Some(t) => marks.push(text_mark(key("group name", p), head.x0 + st.tile_pad + lead, head.y0, head.height(), t, layout::ink_on(fill, c.dim(p), cx))),
            None if keyed || flag.is_some() => {}
            None => cut.push(p.clone()),
        }
        if let Some(art) = flag {
            let at = Rect::from_size(head.x0 + st.tile_pad, (head.y0 + f32::midpoint(head.height(), -st.flag_h)).round(), st.flag_w, st.flag_h);
            marks.push(Mark::Art { key: key("group flag", p), rect: at, art, radius: widget_core::art::flag_radius(cx) });
        }
        let inner = Rect::new(r.x0 + st.mosaic_gap, head.y1, r.x1 - st.mosaic_gap, r.y1 - st.mosaic_gap);
        let own = ordered(&s.own);
        let weights: Vec<f64> = own.iter().map(|o| o.amount.unwrap_or(0.0)).collect();
        for (o, rr) in own.iter().zip(squarify(&weights, inner, st.mosaic_child_gap, st.tile_min)) {
            let Some(rr) = rr else { continue };
            let q = &o.piece;
            anchors.insert(q.clone(), rr);
            marks.push(Mark::Own(Some(q.clone())));
            if o.colour == Colour::Hatch {
                marks.push(Mark::Hatch { key: key("tile", q), rect: rr, radius: st.mosaic_child_radius });
            } else {
                let f = colour_of(o, cx);
                marks.push(Mark::Fill { key: key("tile", q), rect: rr, colour: dimmed(f, c.dim(q), cx), radius: st.mosaic_child_radius, corners: Corners::ROUND });
                marks.push(Mark::Own(None));
                marks.push(Mark::Area { piece: q.clone(), rect: rr });
                tile_label(c, o, rr, f, layout::drawn_over(fill, c.dim(p), layout::ground(cx), cx), marks);
                continue;
            }
            marks.push(Mark::Own(None));
            marks.push(Mark::Area { piece: q.clone(), rect: rr });
        }
    }
    cut
}

fn toggle_id(piece: &Piece) -> Option<std::sync::Arc<str>> {
    match piece {
        Piece::Row(k) => Some(k.0.clone()),
        Piece::Other { .. } => Some(std::sync::Arc::from(widget_core::legend_toggle::OTHER_ID)),
        _ => None,
    }
}

pub(crate) fn hidden(model: &crate::breakdown::model::BreakdownModel, s: &Shown) -> bool {
    toggle_id(&s.piece).is_some_and(|id| widget_core::legend_toggle::is_hidden(&model.spec.0.hidden, &id))
}

pub(super) fn legend(c: &Cx<'_, '_>, area: Rect, room: f32, at: LegendAt, marks: &mut Vec<Mark>, more: &mut Option<LegendEntry>) -> f32 {
    let cx = c.cx;
    let l = &cx.styles.legend;
    let radius = cx.radius(l.swatch_radius).min(l.swatch_radius_max);
    let (ink, hidden_ink) = (Ink::of(cx).secondary, cx.ink(l.hidden_ink));
    let ring = c.form == super::model::Form::Ring;
    let parts = if ring { &c.level.hidden } else { &c.level.parts };
    let id = |piece: &Piece| if ring { Some(layout::piece_key(piece).into()) } else { toggle_id(piece) };
    let entries: Vec<LegendEntry> = parts
        .iter()
        .map(|s| LegendEntry {
            id: id(&s.piece),
            hidden: ring || hidden(c.model, s),
            hatched: s.colour == Colour::Hatch,
            art: layout::flag_of(c, s),
            ..LegendEntry::new(s.name.clone(), colour_of(s, cx)).sized(s.amount)
        })
        .collect();
    let entries = legend_fit(entries, area.width(), widget_core::paint::Fold { lines: legend_lines(at, room, cx), open: c.state.legend_open }, None, at, cx);
    let rows = legend_rows_at(&entries, area.width(), None, at, cx).len();
    let rect = Rect::new(area.x0, area.y0, area.x1, area.y0 + rows as f32 * l.row_height);
    let places = legend_places(&entries, rect, None, at, cx);
    let part_of = |e: &LegendEntry| parts.iter().find(|s| id(&s.piece) == e.id && (e.id.is_some() || s.name == e.label));
    for (e, place) in entries.iter().zip(&places) {
        let (y, row_h) = (place.y0, place.height());
        let Some(s) = part_of(e).filter(|_| e.pattern != Pattern::Words) else {
            let t = cx.shape(&e.label, l.font, None);
            marks.push(text_mark(Key::of(("breakdown", "legend more")), place.x0, y, row_h, t, hidden_ink));
            let id: std::sync::Arc<str> = std::sync::Arc::from(widget_core::legend_toggle::MORE_ID);
            marks.push(Mark::Area { piece: Piece::Legend(RowKey(id.clone())), rect: *place });
            marks.push(Mark::Toggle { key: Key::of(("breakdown", "legend more toggle")), rect: *place, name: widget_core::legend_toggle::spoken(e), id, hidden: e.hidden });
            *more = Some(e.clone());
            continue;
        };
        let sw = Rect::from_size(place.x0.round(), (y + f32::midpoint(row_h, -l.swatch)).round(), l.swatch, l.swatch);
        if e.hidden {
            marks.push(Mark::Outline { key: key("legend swatch", &s.piece), rect: sw, colour: hidden_ink, radius });
        } else if e.hatched {
            marks.push(Mark::Hatch { key: key("legend swatch", &s.piece), rect: sw, radius });
        } else {
            marks.push(Mark::Fill { key: key("legend swatch", &s.piece), rect: sw, colour: e.colour, radius, corners: Corners::ROUND });
        }
        let x = sw.x1 + l.swatch_gap;
        let t = cx.fit_whole(&e.label, l.font, (rect.x1 - x).max(0.0));
        let tw = t.width;
        marks.push(text_mark(key("legend name", &s.piece), x, y, row_h, t, if e.hidden { hidden_ink } else { ink }));
        if e.hidden {
            let mid = (y + f32::midpoint(row_h, 0.0)).round();
            marks.push(Mark::Line { key: key("legend strike", &s.piece), from: Point::new(x.round(), mid), to: Point::new((x + tw).round(), mid), width: cx.hairline(), colour: hidden_ink });
        }
        if let Some(id) = &e.id {
            marks.push(Mark::Area { piece: Piece::Legend(RowKey(id.clone())), rect: *place });
            marks.push(Mark::Toggle { key: key("legend toggle", &s.piece), rect: *place, name: e.label.clone(), id: id.clone(), hidden: e.hidden });
        }
    }
    rect.height() + cx.styles.breakdown.legend_bottom
}

fn st_gap(cx: &Ctx<'_>) -> f32 {
    cx.styles.legend.entry_gap
}

pub fn layout(c: &Cx<'_, '_>, body: Rect) -> BreakdownLayout {
    let cx = c.cx;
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
    let mut anchors = HashMap::default();
    let details = layout::details_of(c);
    let has_parts = !c.level.parts.is_empty();
    let detail_h = crate::breakdown::detail::heights(c, &details, content.height(), !has_parts);
    let upper = Rect::new(content.x0, content.y0, content.x1, (content.y1 - detail_h).max(content.y0));
    if !details.is_empty() {
        crate::breakdown::detail::draw(c, &details, Rect::new(content.x0, upper.y1, content.x1, content.y1), &mut marks);
    }
    if has_parts {
        let at = c.model.spec.0.placed.shown(c.size == Size::Wide);
        let area = match at {
            _ if c.size == Size::Tiny => upper,
            LegendAt::Top => {
                let top = legend(c, upper, upper.height(), at, &mut marks, &mut l.more);
                Rect::new(upper.x0, upper.y0 + top, upper.x1, upper.y1)
            }
            LegendAt::Bottom => {
                let h = legend(c, upper, upper.height(), at, &mut Vec::new(), &mut None);
                legend(c, Rect::new(upper.x0, (upper.y1 - h).max(upper.y0), upper.x1, upper.y1), upper.height(), at, &mut marks, &mut l.more);
                Rect::new(upper.x0, upper.y0, upper.x1, (upper.y1 - h).max(upper.y0))
            }
            LegendAt::Side => {
                let named: Vec<LegendEntry> = c.level.parts.iter().map(|s| LegendEntry { art: layout::flag_of(c, s), ..LegendEntry::new(s.name.clone(), colour_of(s, cx)) }).collect();
                let side = widget_core::paint::legend_side_width(&named, cx).min(upper.width());
                legend(c, Rect::new(upper.x1 - side, upper.y0, upper.x1, upper.y1), upper.height(), at, &mut marks, &mut l.more);
                Rect::new(upper.x0, upper.y0, (upper.x1 - side - st_gap(cx)).max(upper.x0), upper.y1)
            }
        };
        l.cut = tiles(c, area, c.size != Size::Tiny && l.more.is_none(), &mut marks, &mut anchors);
        l.entries = c.level.parts.iter().flat_map(|p| std::iter::once(p).chain(p.own.iter())).filter(|s| anchors.contains_key(&s.piece)).map(|s| Entry { piece: s.piece.clone(), name: s.name.clone(), span: (0.0, 0.0) }).collect();
    }
    let _ = cx;
    layout::shown_marks(c, &mut marks);
    l.picture = marks;
    l.anchors = anchors;
    l
}
