use widget_core::hash::HashSet;

use scene_marks::{Point, Rect, ShapedText};
use widget_core::{Art, paint};

use super::layout::{self, BreakdownLayout, Cx, Entry, Ink, Mark, key, text_mark};
use super::level::{Piece, Shown};
use super::ring::caption;

pub(super) struct Slice<'a> {
    pub shown: &'a Shown,
    pub angle: f32,
    pub parent: bool,
    pub edge: f32,
    pub length: f32,
}

pub(super) fn dial_rect(c: &Cx<'_, '_>, room: Rect) -> Rect {
    let st = &c.cx.styles.breakdown;
    let minimum = st.name_min + st.value_gap + paint::drill_cue_width(c.cx);
    let available = room.width() - minimum - minimum;
    let width = if c.model.spec.0.labels && available >= st.ring_compressed {
        let margin = st.detail_name_min + st.value_gap;
        (room.width() - margin - margin).max(st.ring_medium.min(available))
    } else {
        room.width()
    };
    let size = width.min(room.height() * st.ring_height_ratio).max(0.0);
    let half = f32::midpoint(size, 0.0);
    Rect::from_size(room.centre().x - half, room.centre().y - half, size, size)
}

struct Label<'a> {
    slice: Slice<'a>,
    lines: Vec<ShapedText>,
    step: f32,
    art: Option<(Art, f32, f32)>,
    amount: ShapedText,
    exact: bool,
    share: Option<ShapedText>,
    width: f32,
    height: f32,
}

fn measure<'a>(c: &Cx<'_, '_>, slice: Slice<'a>, width: f32) -> Option<Label<'a>> {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let s = slice.shown;
    let title = if slice.parent { st.open_name_font } else { st.name_font };
    let number = if slice.parent { st.value_font } else { st.sub_value_font };
    let cue = if s.drills { paint::drill_cue_width(cx) } else { 0.0 };
    let art = layout::row_art(c, s).filter(|(_, w, _)| width - cue - w - st.art_gap >= st.name_min);
    let prefix = art.as_ref().map_or(0.0, |(_, w, _)| w + st.art_gap);
    let room = width - prefix - cue;
    if room < st.name_min {
        return None;
    }
    let lines = caption(c, &s.full, title, room)
        .or_else(|| caption(c, &s.name, title, room))
        .unwrap_or_else(|| cx.wrap_clamped(&s.full, title, room, st.hole_name_line_count as usize + 1));
    if lines.is_empty() {
        return None;
    }
    let name_w = lines.iter().map(|t| t.width).fold(0.0, f32::max) + prefix;
    let share = layout::share_drawn(s).map(|t| cx.shape(&t, st.share_font, None));
    let available = width - cue - share.as_ref().map_or(0.0, |t| st.art_gap + t.width);
    let full = cx.fit_entire(&c.amount_in(s, false).drawn, number, available);
    let exact = full.is_some();
    let amount = full.or_else(|| cx.fit_entire(&c.amount_in(s, true).drawn, number, width - cue))?;
    let share = share.filter(|_| amount.width <= available);
    let value_w = amount.width + share.as_ref().map_or(0.0, |t| st.art_gap + t.width);
    let step = cx.ty(title).line_height;
    let height = step * lines.len() as f32 + cx.ty(number).line_height;
    Some(Label { slice, lines, step, art, amount, exact, share, width: name_w.max(value_w) + cue, height })
}

pub(super) fn toggle(s: &Shown, rect: Rect, cue: f32, marks: &mut Vec<Mark>) {
    let mut rect = rect;
    if s.drills && cue > 0.0 {
        let arrow = rect.with_x((rect.x1 - cue).max(rect.x0), rect.x1);
        marks.push(Mark::Area { piece: s.piece.clone(), rect: arrow });
        rect.x1 = arrow.x0;
    }
    let id = widget_core::model::RowKey::new(layout::piece_key(&s.piece));
    marks.push(Mark::Area { piece: Piece::Legend(id.clone()), rect });
    marks.push(Mark::Toggle { key: key("label toggle", &s.piece), rect, name: s.full.clone(), id: id.0, hidden: false });
}

fn paint_label(c: &Cx<'_, '_>, label: Label<'_>, rect: Rect, dial: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let s = label.slice.shown;
    let p = &s.piece;
    let hover = c.hover() == Some(p);
    let fill = layout::colour_of(s, cx);
    let lighter = widget_core::ctx::mix(fill, ink.primary, st.dim_opacity);
    let accent = widget_core::ctx::readable_on(layout::ground(cx), lighter, ink.primary);
    let colour = layout::dimmed(accent, !hover, cx);
    let centre = dial.centre();
    let (sin, cos) = label.slice.angle.sin_cos();
    let at = |r| Point::new(centre.x + r * cos, centre.y + r * sin);
    let radius = f32::midpoint(dial.width(), 0.0);
    let edge = at(radius);
    let left = cos < 0.0;
    let end = Point::new(if left { rect.x1 + st.art_gap } else { rect.x0 - st.art_gap }, rect.centre().y);
    let joint = Point::new(if left { dial.x0 } else { dial.x1 }, edge.y);
    let width = cx.hairline();
    let dot = st.dot_size;
    let half = f32::midpoint(dot, 0.0);
    let origin = at(label.slice.edge - st.art_gap);
    let pin = ink.primary;
    marks.push(Mark::Line { key: key("pin", p), from: origin, to: edge, width, colour: pin });
    marks.push(Mark::Band { key: key("dot", p), rect: Rect::from_size(origin.x - half, origin.y - half, dot, dot), colour: pin, radius: half });
    marks.push(Mark::Line { key: key("leader", p), from: edge, to: joint, width, colour });
    marks.push(Mark::Line { key: key("elbow", p), from: joint, to: end, width, colour });
    toggle(s, rect, paint::drill_cue_width(cx), marks);
    let mut x = rect.x0;
    let mut y = rect.y0;
    if let Some((art, w, h)) = label.art {
        let rect = Rect::from_size(x, y + f32::midpoint(label.step, -h), w, h);
        marks.push(Mark::Art { key: key("art", p), rect, art, radius: widget_core::art::flag_radius(cx) });
        x += w + st.art_gap;
    }
    let title = if hover { accent } else if label.slice.parent { ink.primary } else { ink.secondary };
    let last = label.lines.len() - 1;
    for (i, line) in label.lines.into_iter().enumerate() {
        let id = if i == last { key("name", p) } else { key("name", p).child(i) };
        marks.push(text_mark(id, x, y, label.step, line, title));
        y += label.step;
    }
    if s.drills {
        let (cue, colour) = paint::drill_cue(cx);
        marks.push(text_mark(key("drill", p), rect.x1 - cue.width, rect.y0, label.step, cue, colour));
    }
    let x = rect.x0 + label.amount.width + st.art_gap;
    let amount = key(if label.exact { "amount" } else { "compact" }, p);
    marks.push(text_mark(amount, rect.x0, y, rect.y1 - y, label.amount, ink.primary));
    if let Some(share) = label.share {
        marks.push(text_mark(key("share", p), x, y, rect.y1 - y, share, accent));
    }
}

pub(super) fn draw<'a>(c: &Cx<'_, '_>, room: Rect, dial: Rect, mut slices: Vec<Slice<'a>>, layout: &mut BreakdownLayout, marks: &mut Vec<Mark>) -> HashSet<&'a Piece> {
    let st = &c.cx.styles.breakdown;
    let mut shares = HashSet::default();
    for s in c.level.parts.iter().flat_map(|p| std::iter::once(p).chain(&p.own)) {
        let p = &s.piece;
        layout.entries.push(Entry { piece: p.clone(), name: s.name.clone(), span: (0.0, 0.0) });
        let amount = c.amount_in(s, false);
        let value = [Some(amount.spoken), layout::share_drawn(s)].into_iter().flatten().collect::<Vec<_>>().join(" ");
        let rect = layout.anchors.get(p).copied().unwrap_or_default();
        marks.push(Mark::Said { key: key("said", p), rect, name: s.full.clone(), value, amount: amount.drawn });
    }
    if !c.model.spec.0.labels {
        return shares;
    }
    let gap = st.art_gap;
    let gutter = st.value_gap.max((dial.x0 - room.x0 - st.detail_name_min).min(st.ring_list_gap));
    let width = dial.x0 - room.x0 - gutter;
    slices.sort_by(|a, b| b.parent.cmp(&a.parent).then_with(|| b.shown.amount.unwrap_or_default().total_cmp(&a.shown.amount.unwrap_or_default())));
    let mut sides = [Vec::new(), Vec::new()];
    let radius = f32::midpoint(dial.width(), 0.0);
    let mut centres = [Vec::new(), Vec::new()];
    for slice in slices {
        let side = usize::from(slice.angle.cos() >= 0.0);
        if slice.length < st.dot_size || (!slice.parent && (width < st.ring_medium || slice.length < st.dot_size + st.dot_size)) {
            continue;
        }
        let Some(label) = measure(c, slice, width) else { continue };
        let labels = &mut sides[side];
        labels.push(label);
        let wanted = |l: &Label<'_>| dial.centre().y + radius * l.slice.angle.sin();
        let mut positions: Vec<_> = labels.iter().map(wanted).collect();
        let heights: Vec<_> = labels.iter().map(|l| l.height).collect();
        widget_core::project::separate_labels(&mut positions, &heights, (room.y0, room.y1), gap);
        if labels.iter().zip(&positions).any(|(l, &y)| y + f32::midpoint(l.height, 0.0) > room.y1 || (y - wanted(l)).abs() > l.height + gap) {
            labels.pop();
        } else {
            centres[side] = positions;
        }
    }
    for (side, (labels, positions)) in sides.into_iter().zip(centres).enumerate() {
        for (label, y) in labels.into_iter().zip(positions) {
            let x = if side == 0 { dial.x0 - gutter - label.width } else { dial.x1 + gutter };
            let rect = Rect::from_size(x, y - f32::midpoint(label.height, 0.0), label.width, label.height);
            if label.slice.parent && label.share.is_some() {
                shares.insert(&label.slice.shown.piece);
            }
            paint_label(c, label, rect, dial, marks);
        }
    }
    shares
}
