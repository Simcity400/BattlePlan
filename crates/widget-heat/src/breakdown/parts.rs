use std::collections::HashMap;

use scene_marks::{Corners, Key, Rect, Stamp};

use crate::breakdown::facts;
use crate::breakdown::layout::{self, BreakdownLayout, Cx, Ink, Mark, colour_of, dimmed, key, segments, text_mark};
use crate::breakdown::level::{Colour, Piece, Shown};

pub fn bar(c: &Cx<'_, '_>, rect: Rect, marks: &mut Vec<Mark>, anchors: &mut HashMap<Piece, Rect>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let segs = segments(c);
    let drawn: Vec<(&Shown, f64)> = segs.iter().filter_map(|s| s.amount.map(|a| (*s, a))).collect();
    let total: f64 = match c.level.base {
        Some(b) => b.max(drawn.iter().map(|(_, a)| a).sum()),
        None => drawn.iter().map(|(_, a)| a).sum(),
    };
    marks.push(Mark::Fill { key: Key::of(("breakdown", "track")), rect, colour: cx.ink(st.track_ground), radius: st.bar_radius, corners: Corners::ROUND });
    if total <= 0.0 {
        return;
    }
    let width = f64::from(rect.width());
    let gap = st.segment_gap;
    let mut x = f64::from(rect.x0);
    let n = drawn.len();
    for (i, (s, a)) in drawn.iter().enumerate() {
        let w = a / total * width;
        let x0 = x as f32;
        let x1 = ((x + w) as f32 - if i + 1 < n { gap } else { 0.0 }).max(x0);
        x += w;
        let seg = Rect::new(x0, rect.y0, x1, rect.y1);
        let corners = match (i == 0, i + 1 == n) {
            (true, true) => Corners::ROUND,
            (true, false) => Corners::ROUND_LEFT,
            (false, true) => Corners::ROUND_RIGHT,
            (false, false) => Corners::SQUARE,
        };
        let p = &s.piece;
        marks.push(Mark::Own(Some(p.clone())));
        if s.colour == Colour::Hatch {
            marks.push(Mark::Hatch { key: key("segment", p), rect: seg, radius: 0.0 });
        } else {
            let fill = colour_of(s, cx);
            marks.push(Mark::Fill { key: key("segment", p), rect: seg, colour: dimmed(fill, c.dim(p), cx), radius: st.bar_radius, corners });
            if c.model.spec.0.labels && seg.width() >= st.segment_label_min
                && let Some(text) = layout::share_drawn(s)
            {
                let t = cx.shape(&text, st.segment_label_font, None);
                if t.width <= seg.width() - st.segment_label_pad - st.segment_label_pad {
                    let tx = seg.centre().x - f32::midpoint(t.width, 0.0);
                    let under = widget_core::ctx::over(cx.ink(st.track_ground), layout::ground(cx));
                    marks.push(text_mark(key("segment label", p), tx, seg.y0, seg.height(), t, layout::on_fill(layout::drawn_over(fill, c.dim(p), under, cx), cx)));
                }
            }
        }
        marks.push(Mark::Own(None));
        marks.push(Mark::Area { piece: p.clone(), rect: seg });
        anchors.insert(p.clone(), seg);
    }
    for p in &c.level.parts {
        if !(p.open && !p.own.is_empty()) {
            continue;
        }
        let spans: Vec<Rect> = p.own.iter().filter_map(|o| anchors.get(&o.piece).copied()).collect();
        let (Some(first), Some(last)) = (spans.first(), spans.last()) else { continue };
        let r = Rect::new(first.x0, rect.y1 + st.bracket_gap, last.x1, rect.y1 + st.bracket_gap + st.bracket_height);
        marks.push(Mark::Fill { key: key("bracket", &p.piece), rect: r, colour: colour_of(p, cx), radius: 1.0, corners: Corners::ROUND });
        anchors.insert(p.piece.clone(), Rect::new(first.x0, rect.y0, last.x1, rect.y1));
    }
}

pub fn bracket_room(c: &Cx<'_, '_>) -> f32 {
    let st = &c.cx.styles.breakdown;
    if c.level.parts.iter().any(|p| p.open && !p.own.is_empty()) { st.bracket_height + st.bracket_gap } else { 0.0 }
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
    let mut anchors = HashMap::new();
    let whole_missing = c.level.depth == 0 && c.model.spec.0.whole.measured().is_none() && c.level.parts.is_empty();
    if whole_missing {
        layout::missing_whole(c, content, &mut marks);
        l.picture = marks;
        return l;
    }
    let details = layout::details_of(c);
    let has_bar = !c.level.parts.is_empty();
    let cols = layout::columns(c.size, c.form);
    let (list_nat_w, list_nat_h) = if has_bar { layout::list_natural(c, &cols) } else { (0.0, 0.0) };
    let centred = c.state.every && has_bar && details.is_empty() && c.level.skipped.is_empty();
    let bar_h = if centred { st.bar_height.max(st.row_height) } else { st.bar_height };
    let bar_room = bar_h + st.bar_gap + bracket_room(c);
    let spare = (content.height() - list_nat_h - bar_room).max(0.0);
    let mut top = content.y0 + if centred { f32::midpoint(spare, 0.0).floor() } else { 0.0 };
    if c.state.path.is_empty() && let Some(&row) = c.level.skipped.first() {
        let context = crate::breakdown::level::plain_name(&c.model.rows, row);
        if context != "All" && !context.is_empty() {
            let h = cx.ty(st.name_font).line_height;
            let room = (content.height() - st.bar_height - st.bar_gap).max(0.0);
            let lines = ((room / h).floor() as usize).min(st.context_line_count as usize);
            for (index, line) in cx.wrap_clamped(&context, st.name_font, content.width(), lines).into_iter().enumerate() {
                marks.push(text_mark(Key::of(("breakdown context", index)), content.x0, top, h, line, Ink::of(cx).secondary));
                top += h;
            }
            if top > content.y0 {
                l.context = Some((Rect::new(content.x0, content.y0, content.x1, top), context));
                top += st.bar_gap;
            }
        }
    }
    let width = content.width().min(st.list_max_width);
    let left = content.x0 + f32::midpoint(content.width(), -width).round();
    let group = Rect::from_size(left, content.y0, width, content.height());
    if has_bar {
        let bar_rect = Rect::new(group.x0, top, group.x1, top + bar_h);
        bar(c, bar_rect, &mut marks, &mut anchors);
        top = bar_rect.y1 + st.bar_gap + bracket_room(c);
    }
    let detail_h = crate::breakdown::detail::heights(c, &details, content.width(), (content.y1 - top).max(0.0), !has_bar);
    let spare = (content.y1 - top - list_nat_h).max(0.0);
    let detail_h = if has_bar { detail_h.max(crate::breakdown::detail::wanted(c, &details, content.width()).min(spare)) } else { detail_h };
    if has_bar {
        let outside = body.height() - content.height();
        l.natural = if centred {
            widget_core::natural::Natural::wide(list_nat_w.max(cx.styles.frame.tile_width)).every(Some(bar_room + list_nat_h + outside))
        } else {
            widget_core::natural::Natural::size(list_nat_w.max(layout::wide_floor(cx)), top - body.y0 + list_nat_h + crate::breakdown::detail::wanted(c, &details, content.width()) + outside)
        };
    }
    let list_rect = Rect::new(group.x0, top, group.x1, (content.y1 - detail_h).max(top));
    if !details.is_empty() {
        let r = Rect::new(content.x0, list_rect.y1, content.x1, content.y1);
        crate::breakdown::detail::draw(c, &details, r, &mut marks);
    }
    if has_bar {
        let (list, entries) = layout::list(c, list_rect, &cols);
        l.list = Some(list);
        l.entries = entries;
    }
    layout::shown_marks(c, &mut marks);
    l.picture = marks;
    l.anchors = anchors;
    l.picture_stamp = Stamp::fresh();
    let _ = facts::TOTAL;
    l
}
