use scene_marks::{Area, AreaPaint, ClipId, Color, Key, Node, Point, Reach, Rect, RectStyle, Role, Tween};
use widget_core::art::{art, art_alone};
use widget_core::ctx::Ctx;
use widget_core::model::RowKey;
use widget_core::out::{AxisKey, Moving, Out};
use widget_core::paint::{focus_ring, hatch, legend_at, legend_places};
use widget_core::states::{Nothing, nothing};
use widget_core::{Domain, Projection, Window};

use crate::layout::{Mark, TimelineLayout, TimelineState, TimelineTarget, list_key};
use crate::model::{Kind, TimelineModel};
use crate::window::Span;

fn lanes_y() -> AxisKey {
    AxisKey(Key::of(("timeline", "lanes y")))
}

pub fn window_key() -> Key {
    Key::of(("timeline", "window"))
}

fn k(what: &str, lane: &str) -> Key {
    Key::of(("timeline", what, lane))
}

pub fn draw(out: &mut Out<TimelineTarget>, key: Key, marks: &[Mark], cx: &Ctx<'_>) {
    let mut owner: Option<&TimelineTarget> = None;
    for (n, m) in marks.iter().enumerate() {
        let at = key.child(n);
        match m {
            Mark::Own(t) => owner = t.as_ref(),
            Mark::Area { target, rect } => {
                out.area(target.clone(), *rect);
            }
            Mark::Node { key, role, rect, name, value, parent } => {
                let mut node = Node::new(*key, *role, *rect).name(name.clone());
                if let Some((printed, spoken)) = value {
                    node = node.value(printed.clone(), spoken.clone());
                }
                out.b.node_in(node, *parent);
            }
            Mark::Shown { .. } => {}
            drawn => match owner {
                Some(t) => {
                    out.owned(t.clone(), Reach::EXACT, |out| paint(out, at, drawn, cx));
                }
                None => paint(out, at, drawn, cx),
            },
        }
    }
}

fn paint(out: &mut Out<TimelineTarget>, at: Key, m: &Mark, cx: &Ctx<'_>) {
    match m {
        Mark::Rect { rect, radius, ink } => out.b.rect(at, *rect, &RectStyle::fill(*ink).radius(*radius)),
        Mark::Outline { rect, radius, ink } => out.b.rect(at, *rect, &widget_core::paint::outline_in(cx, *ink, *radius)),
        Mark::Hatch { rect, radius } => out.b.hatch(at, *rect, &hatch(cx, *radius)),
        Mark::Stripes { rect, radius } => out.b.hatch(at, *rect, &widget_core::paint::stripes(cx, *radius)),
        Mark::Line { ends, width, ink } => out.b.line(at, *ends, *width, *ink),
        Mark::Text { origin, text, ink } => out.b.text(at, *origin, text, *ink),
        Mark::Art { rect, art: a, radius, alone: false } => art(out, at, *rect, a, *radius, cx),
        Mark::Art { rect, art: a, radius, alone: true } => art_alone(out, at, *rect, a, *radius, cx),
        Mark::Plated { rect, art: a } => widget_core::art::plated(out, at, *rect, a, cx),
        Mark::Ring { rect } => focus_ring(out, at, *rect, cx),
        Mark::Chip(chip) => widget_core::date_chip::marks(at, chip, widget_core::date_chip::Look::Playhead, cx, out),
        Mark::Diamond { centre, half, fill, edge, stroke } => diamond(out, at, *centre, *half, (*fill, *edge), *stroke),
        Mark::Own(_) | Mark::Area { .. } | Mark::Node { .. } | Mark::Shown { .. } => {}
    }
}

fn diamond(out: &mut Out<TimelineTarget>, at: Key, c: Point, r: f32, (fill, edge): (Color, Color), stroke: f32) {
    let seam = f32::midpoint(0.0, 1.0);
    let paint = AreaPaint::Solid(fill);
    let halves = [
        Area { x0: c.x - r, x1: c.x + seam, top0: c.y, top1: c.y - r - seam, bottom: c.y + seam },
        Area { x0: c.x - r, x1: c.x + seam, top0: c.y, top1: c.y + r + seam, bottom: c.y - seam },
        Area { x0: c.x - seam, x1: c.x + r, top0: c.y - r - seam, top1: c.y, bottom: c.y + seam },
        Area { x0: c.x - seam, x1: c.x + r, top0: c.y + r + seam, top1: c.y, bottom: c.y - seam },
    ];
    for (n, area) in halves.into_iter().enumerate() {
        out.b.area(at.child(("fill", n)), area, &paint);
    }
    let e = (r - stroke * std::f32::consts::FRAC_1_SQRT_2).max(0.0);
    let corners = [Point::new(c.x - e, c.y), Point::new(c.x, c.y - e), Point::new(c.x + e, c.y), Point::new(c.x, c.y + e)];
    for n in 0..corners.len() {
        out.b.line(at.child(("edge", n)), (corners[n], corners[(n + 1) % corners.len()]), stroke, edge);
    }
}

fn data(l: &TimelineLayout, s: Span) -> (f32, f32) {
    ((i64::from(s.start) - i64::from(l.origin)) as f32, (i64::from(s.end) - i64::from(l.origin)) as f32)
}

pub fn marks(model: &TimelineModel, l: &TimelineLayout, _state: &TimelineState, cx: &Ctx<'_>, out: &mut Out<TimelineTarget>) {
    if l.empty.is_some() {
        let said = Nothing { said: Some(model.spec.0.empty.as_ref().map_or("", widget_core::Text::as_str)), pick: None, ranked: false };
        nothing("timeline", model.hour, &said, l.body, cx, out);
        return;
    }
    let geo = &l.geo;
    let body = l.body;
    let bottom = geo.rows_top + l.whole;
    let window = Window { px: geo.plot, data: Tween::new(data(l, l.window), data(l, l.next_window.unwrap_or(l.window))), origin: 0.0 };
    out.domain(Domain { key: lanes_y(), target: (0.0, 1.0), data: Tween::from((0.0, 1.0)) });
    out.clock(model.hour);
    out.node(Node::new(list_key(), Role::List, Rect::new(body.x0, geo.rows_top, body.x1, bottom)).clocked());
    if let Some((r, entries, stamp)) = &l.legend {
        out.still();
        let key = Key::of(("timeline", "legend"));
        out.group(key, *stamp, |out| legend_at(out, key.child("marks"), *r, entries, None, geo.placed, cx));
        let places = legend_places(entries, *r, None, geo.placed, cx);
        widget_core::legend_toggle::targets(out, key.child("entry"), entries, &places, |id| TimelineTarget::Legend(RowKey(id)));
    }
    let plot_band = Rect::new(geo.plot.0, geo.top, geo.plot.1, geo.axis.y1);
    let axis_clip = out.b.clip(plot_band);
    out.b.set_clip(axis_clip);
    out.project(Projection { key: window_key(), x: Some(window), y: None, point: None, fade: None, opacity: 1.0 });
    let axis = Key::of(("timeline", "axis"));
    out.group(axis, l.axis.stamp, |out| draw(out, axis.child("marks"), &l.axis.marks, cx));
    let lanes_clip = out.b.clip(Rect::new(body.x0, geo.rows_top, body.x1, bottom));
    let plot_clip = out.b.clip(Rect::new(geo.plot.0, geo.rows_top, geo.plot.1, bottom));
    for p in &l.placed {
        let lane = p.key.as_str();
        let y = geo.rows_top + p.top - l.scroll;
        out.b.set_clip(lanes_clip);
        let slot = out.moving(Moving { key: k("head", lane), x: 0.0, y: p.top, offset: geo.rows_top - l.scroll, glide: false, axis: None, opacity: 1.0 });
        if let Some(rect) = p.lit {
            widget_core::paint::hover_band(out, k("lit", lane), (k("head", lane), slot), rect, cx.styles.timeline.hover_band, cx);
        }
        let head = k("head group", lane);
        out.group(head, p.head_stamp, |out| draw(out, head.child("marks"), &p.head, cx));
        if p.kind == Kind::Heading {
            continue;
        }
        out.b.set_clip(plot_clip);
        let y = y + p.run_offset;
        let rows = Some((lanes_y(), (y, y + 1.0)));
        out.project(Projection { key: k("plot", lane), x: Some(window), y: rows, point: None, fade: None, opacity: 1.0 });
        let done = k("runs group", lane);
        out.group(done, p.runs_stamp, |out| draw(out, done.child("marks"), &p.runs, cx));
        let live = k("live group", lane);
        out.group(live, p.live_stamp, |out| draw(out, live.child("marks"), &p.live, cx));
        if let Some(at) = p.edge_at {
            out.project(Projection { key: k("edge", lane), x: Some(window), y: rows, point: Some(at.map(|x| Point::new(x, 0.0))), fade: None, opacity: 1.0 });
            let edge = k("edge group", lane);
            out.group(edge, p.edge_stamp, |out| draw(out, edge.child("marks"), &p.edges, cx));
        }
        for a in &p.arts {
            out.project(Projection { key: a.key, x: Some(window), y: rows, point: Some(Tween::from(Point::new(a.at, 0.0))), fade: None, opacity: 1.0 });
            let group = a.key.child("group");
            out.group(group, a.stamp, |out| art(out, group.child("art"), a.rect, &a.art, cx.styles.timeline.icon_radius, cx));
        }
        for point in &p.points {
            out.project(Projection { key: point.key, x: Some(window), y: rows, point: Some(Tween::from(Point::new(point.at, 0.0))), fade: None, opacity: 1.0 });
            let group = point.key.child("group");
            out.group(group, point.stamp, |out| draw(out, group.child("marks"), &point.marks, cx));
        }
    }
    out.b.set_clip(plot_clip);
    out.still();
    let focus = Key::of(("timeline", "focus"));
    out.group(focus, l.focus.stamp, |out| draw(out, focus.child("marks"), &l.focus.marks, cx));
    out.b.set_clip(axis_clip);
    out.b.select_slot(window_key());
    let gaps = Key::of(("timeline", "gaps"));
    out.group(gaps, l.gaps.stamp, |out| draw(out, gaps.child("marks"), &l.gaps.marks, cx));
    let half = cx.styles.timeline.playhead_width;
    let head_clip = out.b.clip(Rect::new(geo.plot.0 - half, geo.top, geo.plot.1 + half, geo.axis.y1));
    out.b.set_clip(head_clip);
    let now = data(l, Span { start: l.hour.saturating_add(1), end: l.hour.saturating_add(1) }).0;
    let then = l.next_hour.map_or(now, |h| data(l, Span { start: h.saturating_add(1), end: h.saturating_add(1) }).0);
    out.project(Projection { key: Key::of(("timeline", "playhead")), x: Some(window), y: None, point: Some(Tween::new(Point::new(now, 0.0), Point::new(then, 0.0))), fade: None, opacity: 1.0 });
    let playhead = Key::of(("timeline", "playhead group"));
    out.group(playhead, l.playhead.stamp, |out| draw(out, playhead.child("marks"), &l.playhead.marks, cx));
    out.b.set_clip(ClipId::WIDGET);
    out.still();
    widget_core::frame::row_rail(Key::of(("timeline", "rail")), body.with_y(geo.rows_top, geo.rows_top + geo.viewport), l.scroll, &l.rows(model), cx, out);
}
