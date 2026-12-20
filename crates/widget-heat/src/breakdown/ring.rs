use std::f32::consts::{FRAC_PI_2, TAU};

use scene_marks::{Key, Point, Rect, ShapedText};
use scene_style::TypeRole;
use widget_core::frame::BodyBack;
use widget_core::tooltip::{Of, Seen};

use crate::breakdown::{facts, family, mosaic, ring_labels};
use crate::breakdown::layout::{self, BreakdownLayout, Cx, Ink, Mark, Size, colour_of, dimmed, key};
use crate::breakdown::level::{self, Colour, Shown};

const START: f32 = -FRAC_PI_2;

pub fn dial_size(c: &Cx<'_, '_>, room: Rect) -> f32 {
    let st = &c.cx.styles.breakdown;
    let want = match c.size {
        Size::Wide => (room.height() * st.ring_height_ratio).max(st.ring_wide),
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

fn arc_anchor(centre: Point, inner: f32, outer: f32, a0: f32, a1: f32) -> Rect {
    let radius = f32::midpoint(inner, outer);
    let (sin, cos) = f32::midpoint(a0, a1).sin_cos();
    let size = (outer - inner).min((a1 - a0) * radius);
    let half = f32::midpoint(size, 0.0);
    Rect::from_size(centre.x + radius * cos - half, centre.y + radius * sin - half, size, size)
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

struct Hub {
    centre: Point,
    radius: f32,
    width: f32,
    back: Option<BodyBack>,
}

impl Hub {
    fn new(c: &Cx<'_, '_>, centre: Point, inner: f32) -> Self {
        let st = &c.cx.styles.breakdown;
        let f = &c.cx.styles.frame;
        let radius = (inner - st.ring_lift).max(0.0);
        let width = (inner + inner) * st.hole_fill_ratio;
        let mut hub = Self { centre, radius, width, back: None };
        if c.level.depth <= c.state.root || c.state.path.len() <= c.state.root {
            return hub;
        }
        let (w, h) = BodyBack::size(c.cx);
        let y = f32::midpoint(radius, 0.0);
        let plate = if w.hypot(radius + h) <= radius + radius {
            Rect::from_size(centre.x - f32::midpoint(w, 0.0), centre.y + y - f32::midpoint(h, 0.0), w, h)
        } else {
            let edge = h.min(radius * std::f32::consts::SQRT_2);
            if edge < f.back_size {
                return hub;
            }
            let half = f32::midpoint(edge, 0.0);
            Rect::from_size(centre.x - half, centre.y - half, edge, edge)
        };
        let hit = Rect::new(plate.x0, plate.y0.min(centre.y - st.art_gap), plate.x1, plate.y1);
        hub.back = Some(BodyBack { plate, hit });
        hub
    }

    fn top(&self, height: f32, gap: f32) -> f32 {
        let centred = self.centre.y - f32::midpoint(height, 0.0);
        self.back.map_or(centred, |b| (centred - f32::midpoint(b.plate.height(), 0.0)).min(b.plate.y0 - gap - height))
    }

    fn fits(&self, top: f32, height: f32, width: f32) -> bool {
        let y = top - self.centre.y;
        f32::midpoint(width, 0.0).hypot(y.abs().max((y + height).abs())) <= self.radius
    }
}

fn dial(c: &Cx<'_, '_>, rect: Rect, room: Option<Rect>, marks: &mut Vec<Mark>, layout: &mut BreakdownLayout) -> Option<Rect> {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let centre = rect.centre();
    let size = rect.width();
    let parts: Vec<&Shown> = c.level.parts.iter().collect();
    let radius = f32::midpoint(size, 0.0) - st.ring_lift;
    let band = radius * st.ring_thickness;
    let outer = ((radius - band) * st.ring_thickness).max(st.outer_width);
    let has_detail = parts.iter().any(|s| !s.own.is_empty());
    let r1 = if has_detail { radius - outer - st.outer_gap } else { radius };
    let r0 = r1 - band;
    if r0 <= 0.0 {
        return None;
    }
    let detail_start = r1 + st.outer_gap;
    let boundary = f32::midpoint(r1, detail_start);
    let hover = c.hover();
    let hub = Hub::new(c, centre, r0);
    layout.centre_back = hub.back;
    let inner = spans(&parts, c.level.base, START, START + TAU);
    let mut labels = Vec::new();
    let mut slices = Vec::new();
    for (s, a0, a1) in &inner {
        let p = &s.piece;
        let selected = hover == Some(p);
        let dim = c.dim(p) && !s.own.iter().any(|child| hover == Some(&child.piece));
        let edge = if s.own.is_empty() { radius } else { r1 };
        let hit_edge = if s.own.is_empty() { radius } else { boundary };
        let gap = if inner.len() == 1 { 0.0 } else { st.sector_gap.min(f32::midpoint((a1 - a0) * r0, 0.0)) };
        let lift = if selected { st.ring_lift.min(r0) } else { 0.0 };
        let fill = if s.colour == Colour::Hatch { cx.ink(cx.styles.missing.hatch_ground) } else { colour_of(s, cx) };
        marks.push(Mark::Own(Some(p.clone())));
        marks.push(Mark::SectorHit { key: key("arc hit", p), centre, radii: (r0, hit_edge), angles: (*a0, *a1), gap: 0.0 });
        marks.push(Mark::Sector { key: key("arc", p), centre, radii: (r0 - lift, edge), angles: (*a0, *a1), gap, colour: dimmed(fill, dim, cx) });
        marks.push(Mark::Own(None));
        layout.anchors.insert(p.clone(), arc_anchor(centre, r0, edge, *a0, *a1));
        let mid = f32::midpoint(*a0, *a1);
        let mut has_share = false;
        if c.model.spec.0.labels && c.size >= Size::Medium
            && let Some(text) = layout::share_drawn(s)
        {
            let t = cx.shape(&text, st.segment_label_font, None);
            let rr = f32::midpoint(r0, r1);
            let arc_len = (a1 - a0) * rr;
            let (half_w, half_h) = (f32::midpoint(t.width, 0.0), f32::midpoint(t.ascent + t.descent, 0.0));
            let in_band = |rho: f32| {
                let (x, y) = (rho * mid.cos(), rho * mid.sin());
                let pad = if room.is_some() { st.art_gap + st.dot_size } else { st.segment_label_pad };
                (x.abs() + half_w).hypot(y.abs() + half_h) <= edge - pad
                    && (x.abs() - half_w).max(0.0).hypot((y.abs() - half_h).max(0.0)) >= r0 + pad
            };
            let room = (r1 - r0).max(0.0) as u32;
            let placed = (0..=room).flat_map(|k| [rr - k as f32, rr + k as f32]).find(|&rho| in_band(rho));
            if let Some(rho) = placed.filter(|_| arc_len >= t.width + st.segment_label_pad + st.segment_label_pad) {
                has_share = true;
                let at = Point::new(centre.x + rho * mid.cos(), centre.y + rho * mid.sin());
                labels.push(Mark::Text { key: key("arc label", p), origin: Point::new((at.x - half_w).round(), (at.y + f32::midpoint(t.ascent - t.descent, 0.0)).round()), ink: layout::ink_on(fill, dim, cx), text: t });
            }
        }
        if room.is_some() {
            slices.push(ring_labels::Slice { shown: s, angle: mid, parent: true, edge, has_share, length: (a1 - a0) * edge });
        }
        if s.own.is_empty() {
            continue;
        }
        let own: Vec<&Shown> = s.own.iter().collect();
        let base = s.amount;
        for (o, b0, b1) in spans(&own, base, *a0, *a1) {
            let fill = if o.colour == Colour::Hatch { cx.ink(cx.styles.missing.hatch_ground) } else { colour_of(o, cx) };
            let lifted = selected || hover == Some(&o.piece);
            let edge = if lifted { radius + st.ring_lift } else { radius };
            let gap = st.sector_gap.min(f32::midpoint((b1 - b0) * detail_start, 0.0));
            marks.push(Mark::Own(Some(o.piece.clone())));
            marks.push(Mark::SectorHit { key: key("outer hit", &o.piece), centre, radii: (boundary, radius), angles: (b0, b1), gap: 0.0 });
            marks.push(Mark::Sector { key: key("outer", &o.piece), centre, radii: (detail_start, edge), angles: (b0, b1), gap, colour: dimmed(fill, !lifted && c.dim(&o.piece), cx) });
            marks.push(Mark::Own(None));
            layout.anchors.insert(o.piece.clone(), arc_anchor(centre, detail_start, radius, b0, b1));
            if room.is_some() {
                let mut angle = f32::midpoint(b0, b1);
                if (angle - mid).abs() * radius < st.row_height {
                    angle = f32::midpoint(angle, if angle < mid { b0 } else { b1 });
                }
                slices.push(ring_labels::Slice { shown: o, angle, parent: false, edge: radius, has_share: false, length: (b1 - b0) * radius });
            }
        }
    }
    marks.extend(labels);
    if let Some(room) = room {
        ring_labels::draw(c, room, rect, slices, layout, marks);
    }
    if let Some(h) = hover.and_then(|h| layout.shown(h)) {
        if (c.state.every || room.is_some()) && let Some(seen) = focus_text(c, layout, h, &hub, marks) {
            layout.centre_seen = Some((h.piece.clone(), seen));
        } else if let Some(text) = layout::share_drawn(h) {
            hole_text(c, &hub, &text, None, &h.full, marks);
        }
    } else if size >= st.ring_medium {
        let spec = &c.model.spec.0;
        let value = layout::drawn_whole(c.model, &c.level);
        if value.measured().is_some() {
            let full = facts::figure(&value, &spec.format, false);
            let compact = facts::figure(&value, &spec.format, true);
            let section = hub.back.and_then(|_| {
                if c.level.other.is_some() { Some(level::OTHER.to_owned()) } else { c.level.parent.map(|i| level::plain_name(&c.model.rows, i)) }
            });
            let with_unit = |s: &str| c.model.spec.0.unit.as_deref().map_or_else(|| s.to_owned(), |unit| format!("{s} {unit}"));
            let total = if let Some(label) = section {
                hole_text(c, &hub, &with_unit(&full.drawn), Some(&with_unit(&compact.drawn)), &label, marks)
            } else {
                hole_text(c, &hub, &full.drawn, Some(&compact.drawn), &with_unit(facts::TOTAL), marks)
            };
            return total.filter(|_| c.state.every);
        }
    }
    None
}

pub(super) fn caption(c: &Cx<'_, '_>, label: &str, font: TypeRole, width: f32) -> Option<Vec<ShapedText>> {
    let cx = c.cx;
    if let Some(line) = cx.fit_entire(label, font, width) {
        return Some(vec![line]);
    }
    if cx.styles.breakdown.hole_name_line_count <= 1 {
        return None;
    }
    let style = cx.ty(font);
    let (first, last, _) = label.match_indices(char::is_whitespace)
        .map(|(i, _)| label.split_at(i))
        .map(|(first, rest)| {
            let last = rest.trim_start();
            let widest = cx.text.width(first, &style).max(cx.text.width(last, &style));
            (first, last, widest)
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
    Some(vec![cx.fit_entire(first, font, width)?, cx.fit_entire(last, font, width)?])
}

fn focus_text(c: &Cx<'_, '_>, layout: &BreakdownLayout, s: &Shown, hub: &Hub, marks: &mut Vec<Mark>) -> Option<Seen> {
    let cx = c.cx;
    let centre = hub.centre;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let accent = widget_core::ctx::readable_on(layout::ground(cx), layout::resolve(s.colour, cx), ink.primary);
    let value = c.amount_in(s, false).drawn;
    let amount = c.model.spec.0.unit.as_deref().map_or_else(|| value.clone(), |unit| format!("{value} {unit}"));
    let fonts = [st.hole_figure_font, TypeRole::FigureLarge, TypeRole::FigureStrong, st.value_font];
    let figure = fonts.into_iter().find_map(|font| cx.fit_entire(&amount, font, hub.width))?;
    let mut seen = Seen::new().with(Of::field(family::FACT_AMOUNT), value);
    let mut lines = Vec::new();
    let mut add = |label: &str, font, colour| {
        let wrapped = caption(c, label, font, hub.width)?;
        lines.extend(wrapped.into_iter().map(|line| (line, cx.ty(font).line_height, colour)));
        Some(lines.len())
    };
    let title = add(&s.full, st.open_name_font, ink.primary)?;
    seen.shows(Of::name(), &s.full);
    let quantities = family::quantities(c.model, s);
    if let Some(units) = quantities.first()
        && let Some(count) = units.figure()
    {
        let text = facts::quantity_caption(count, &units.label, quantities.get(1).and_then(|row| row.figure()));
        if add(&text, st.hole_name_font, ink.primary).is_some() {
            for row in &quantities {
                if let (Some(of), Some(value)) = (&row.of, row.figure()) {
                    seen.shows(of.clone(), value);
                }
            }
        }
    }
    for share in family::shares(c.model, layout, s) {
        let text = facts::share_caption(&share.figure, share.name.as_deref());
        if add(&text, st.hole_name_font, ink.secondary).is_some() {
            seen.shows(share.of, share.figure);
        }
    }
    let figure_h = figure.ascent + figure.descent;
    let gap = st.art_gap;
    lines.insert(title, (figure, figure_h + gap + gap, accent));
    let height = lines.iter().map(|(_, h, _)| h).sum::<f32>();
    let fits = |extra: f32| {
        let mut y = hub.top(height + extra, gap) + extra;
        lines.iter().all(|(line, step, _)| {
            let top = y;
            y += step;
            hub.fits(top, *step, line.width)
        })
    };
    if !fits(0.0) {
        return None;
    }
    let art = layout::row_art(c, s).and_then(|(art, w, h)| {
        let edge = [w + w, figure_h, w].into_iter().find(|&e| {
            let art_h = e * h / w;
            hub.fits(hub.top(height + art_h + gap, gap), art_h, e) && fits(art_h + gap)
        })?;
        Some((art, edge, edge * h / w))
    });
    let art_room = art.as_ref().map_or(0.0, |(_, _, h)| h + gap);
    let mut top = hub.top(height + art_room, gap);
    if let Some((art, w, h)) = art {
        let rect = Rect::from_size(centre.x - f32::midpoint(w, 0.0), top, w, h);
        marks.push(Mark::Art { key: key("centre art", &s.piece), rect, art, radius: widget_core::art::flag_radius(cx) });
        top += art_room;
    }
    for (i, (line, h, colour)) in lines.into_iter().enumerate() {
        let id = key("centre line", &s.piece).child(i);
        marks.push(layout::text_mark(id, centre.x - f32::midpoint(line.width, 0.0), top, h, line, colour));
        top += h;
    }
    Some(seen)
}

fn hole_text(c: &Cx<'_, '_>, hub: &Hub, figure: &str, compact: Option<&str>, name: &str, marks: &mut Vec<Mark>) -> Option<Rect> {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let centre = hub.centre;
    let ink = Ink::of(cx);
    let fonts = [st.hole_figure_font, TypeRole::FigureLarge, TypeRole::FigureStrong, st.value_font];
    let heading = hub.back.is_some() && compact.is_some();
    let role = if heading { st.open_name_font } else { st.hole_name_font };
    let lines = caption(c, name, role, hub.width).unwrap_or_default();
    let step = cx.ty(role).line_height;
    let labels = step * lines.len() as f32 + st.art_gap;
    let fit = |text: &str| fonts.into_iter().find_map(|font| {
        let t = cx.fit_entire(text, font, hub.radius + hub.radius)?;
        let height = t.ascent + t.descent;
        let top = hub.top(height + labels, st.art_gap);
        let mut label_y = if heading { top } else { top + height + st.art_gap };
        let figure_y = if heading { top + labels } else { top };
        let fits = !lines.is_empty() && hub.fits(figure_y, height, t.width) && lines.iter().all(|line| {
            let y = label_y;
            label_y += step;
            hub.fits(y, step, line.width)
        });
        fits.then_some((t, top))
    });
    let full = fit(figure);
    let exact = full.is_some();
    let Some((t, top)) = full.or_else(|| compact.and_then(fit)) else {
        for font in fonts {
            if let Some(t) = cx.fit_entire(figure, font, hub.width) {
                let h = t.ascent + t.descent;
                let y = hub.top(h, st.art_gap);
                if hub.fits(y, h, t.width) {
                    marks.push(layout::text_mark(Key::of(("breakdown", "hole", "share")), centre.x - f32::midpoint(t.width, 0.0), y, h, t, ink.primary));
                    break;
                }
            }
        }
        return None;
    };
    let height = t.ascent + t.descent;
    let width = lines.iter().map(|line| line.width).fold(t.width, f32::max);
    let bounds = Rect::from_size(centre.x - f32::midpoint(width, 0.0), top, width, height + labels);
    let y = if heading { top + labels } else { top };
    marks.push(layout::text_mark(Key::of(("breakdown", "hole", "share")), centre.x - f32::midpoint(t.width, 0.0), y, height, t, ink.primary));
    let mut label_y = if heading { top } else { top + height + st.art_gap };
    for (i, line) in lines.into_iter().enumerate() {
        let key = Key::of(("breakdown", "hole", "name", i));
        marks.push(layout::text_mark(key, centre.x - f32::midpoint(line.width, 0.0), label_y, step, line, ink.secondary));
        label_y += step;
    }
    exact.then_some(bounds)
}

pub fn layout(c: &Cx<'_, '_>, body: Rect) -> BreakdownLayout {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let mut l = layout::empty_layout(c, body);
    if layout::says_nothing(c.model) {
        return l;
    }
    let mut marks = Vec::new();
    let mut content = layout::split_outside(c, body, &mut marks);
    if !c.level.hidden.is_empty() {
        let at = widget_core::legend_at::LegendAt::Top;
        let height = mosaic::legend(c, content, content.height(), at, &mut marks, &mut l.more);
        content.y0 = (content.y0 + height).min(content.y1);
    }
    let whole_missing = c.level.depth == 0 && c.model.spec.0.whole.measured().is_none() && c.level.parts.is_empty();
    if whole_missing {
        layout::missing_whole(c, content, &mut marks);
        l.picture = marks;
        return l;
    }
    let details = layout::details_of(c);
    let has_parts = !c.level.parts.is_empty();
    if !has_parts && c.level.hidden.is_empty()
        && let [super::model::Detail::Table(table)] = details.as_slice()
        && table.note.is_none()
    {
        super::detail::table(c, table, content, &mut marks, Some(&mut l));
        l.picture = marks;
        return l;
    }
    let detail_h = crate::breakdown::detail::heights(c, &details, content.width(), content.height(), !has_parts);
    let upper = Rect::new(content.x0, content.y0, content.x1, (content.y1 - detail_h).max(content.y0));
    if !details.is_empty() {
        crate::breakdown::detail::draw(c, &details, Rect::new(content.x0, upper.y1, content.x1, content.y1), &mut marks);
    }
    let all_hidden = !c.level.hidden.is_empty() && !has_parts;
    if all_hidden || (!c.model.spec.0.legend && c.level.parts.iter().any(|s| s.amount.is_some_and(|n| n > 0.0))) {
        let rect = ring_labels::dial_rect(c, upper);
        l.dial = Some(rect);
        l.centre_total = dial(c, rect, Some(upper), &mut marks, &mut l);
    } else if has_parts {
        let cols = layout::columns(c.size, c.form);
        let (list_nat_w, list_nat_h) = layout::list_natural(c, &cols);
        let others = body.height() - content.height() + crate::breakdown::detail::wanted(c, &details, content.width());
        let dial_nat = natural_dial(c);
        let dial_width = if c.state.every { dial_nat.max(list_nat_w) } else { dial_nat };
        let (width, height) = match c.size {
            Size::Tiny => (list_nat_w.max(dial_nat), dial_nat + st.bar_gap + list_nat_h),
            _ => ((dial_width + st.ring_list_gap + list_nat_w).max(layout::wide_floor(cx)), list_nat_h.max(dial_nat)),
        };
        l.natural = widget_core::natural::Natural::wide(width).every(Some(height + others)).stretching(true);
        let (dial_rect, list_rect) = if c.size == Size::Tiny {
            let size = dial_size(c, upper);
            let d = Rect::from_size((upper.centre().x - f32::midpoint(size, 0.0)).round(), upper.y0, size, size);
            (d, Rect::new(upper.x0, d.y1 + st.bar_gap, upper.x1, upper.y1))
        } else {
            let size = dial_size(c, upper);
            let size = size.min(upper.width() - st.ring_list_gap - list_nat_w).max(st.ring_compressed.min(size));
            let column = if c.state.every { list_nat_w.max(size) } else { list_nat_w };
            let list_w = (upper.width() - size - st.ring_list_gap).clamp(0.0, column);
            let group_w = size + st.ring_list_gap + list_w;
            let x0 = (upper.x0 + f32::midpoint(upper.width() - group_w, 0.0)).round().max(upper.x0);
            let d = Rect::from_size(x0, (upper.centre().y - f32::midpoint(size, 0.0)).round(), size, size);
            (d, Rect::new(d.x1 + st.ring_list_gap, upper.y0, d.x1 + st.ring_list_gap + list_w, upper.y1))
        };
        l.dial = Some(dial_rect);
        l.centre_total = dial(c, dial_rect, None, &mut marks, &mut l);
        let (list, entries) = layout::list(c, list_rect, &cols);
        l.list = Some(list);
        l.entries = entries;
    }
    layout::shown_marks(c, &mut marks);
    l.picture = marks;
    l
}
