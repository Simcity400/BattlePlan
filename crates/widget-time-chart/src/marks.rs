use scene_marks::{Area, AreaPaint, ClipId, Color, Key, Node, Point, Rect, RectStyle, Role, ShapedText, SlotId, Tween};
use scene_style::{ColourRole, RadiusRole};
use widget_core::art::art;
use widget_core::ctx::{Ctx, baseline};
use widget_core::model::series::Summary;
use widget_core::paint::{hatch, legend};
use widget_core::{Fade, Out, Projection, Stack, StackItem, Window};

use crate::layout::{ChartLayout, ChartState, ChartTarget, LinePlace, Raw, axis_key, mixed, split};
use crate::model::{Form, Interpolation, TimeChartModel};

fn window(l: &ChartLayout, origin: f32) -> Window {
    Window { px: (l.plot.x0, l.plot.x1), data: Tween::new(l.window, l.window_next), origin }
}

fn plain(key: Key) -> Projection {
    Projection { key, x: None, y: None, point: None, fade: None, opacity: 1.0 }
}

fn lifted(mut t: ShapedText, dy: f32) -> ShapedText {
    let d = dy.round() as i32;
    for g in &mut t.glyphs {
        g.y += d;
    }
    t
}

fn centred(t: &ShapedText) -> ShapedText {
    lifted(t.clone(), f32::midpoint(t.ascent, -t.descent))
}

struct Origins(Vec<(u64, SlotId)>);

impl Origins {
    fn at(&self, origin: u64) -> SlotId {
        self.0.iter().find(|(o, _)| *o == origin).map_or(SlotId::NONE, |(_, s)| *s)
    }
}

fn declare(out: &mut Out<ChartTarget>, l: &ChartLayout, key: Key, origins: impl Iterator<Item = u64>, y: bool, opacity: f32) -> Origins {
    let mut seen: Vec<(u64, SlotId)> = Vec::new();
    for o in origins {
        if seen.iter().any(|(x, _)| *x == o) {
            continue;
        }
        let ys = y.then_some((axis_key(), (l.plot.y1, l.plot.y0)));
        let slot = out.project(Projection { key: key.child(("origin", o)), x: Some(window(l, o as f32)), y: ys, point: None, fade: None, opacity });
        seen.push((o, slot));
    }
    Origins(seen)
}

fn chunk_origin(l: &ChartLayout, chunk: u64, offset: u64) -> u64 {
    (((chunk * l.chunk).saturating_sub(offset)) << l.shift) / l.grain * l.grain
}

pub fn marks(model: &TimeChartModel, l: &ChartLayout, state: &ChartState, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    let ys = (plot.y1, plot.y0);
    out.domain(l.domain);

    for (d, label) in &l.y_ticks {
        let v = d.to_f64() as f32;
        let key = Key::of(("tc", "ytick", d.units, d.scale));
        out.project(Projection { key, x: None, y: Some((axis_key(), ys)), point: None, fade: Some(Fade { at: Point::new(0.0, v), band: plot, px: st.tick_fade, top: true, sides: false }), opacity: 1.0 });
        let ink = cx.ink(if d.units == 0 { st.baseline } else { st.grid });
        let width = if d.units == 0 { cx.stroke(scene_style::StrokeRole::Axis) } else { cx.hairline() };
        out.b.line(key.child("grid"), (Point::new(plot.x0, v), Point::new(plot.x1, v)), width, ink);
        out.b.text(key.child("label"), Point::new((l.y_label_right - label.width).round(), v), &centred(label), cx.ink(st.tick_ink));
    }
    out.still();

    let clip = out.b.clip(plot);
    out.b.set_clip(clip);
    let n = l.lines.len().max(1) as u64;
    let offsets: Vec<u64> = match l.form {
        Form::Lines => (0..n).map(|i| i * l.chunk / n).collect(),
        Form::Stacked | Form::Share => vec![0],
    };
    let ranges: Vec<(u64, u64)> = offsets.iter().map(|o| chunks(l, *o)).collect();
    let (first, head_chunk) = (ranges.iter().map(|r| r.0).min().unwrap_or(0), ranges.iter().map(|r| r.1).max().unwrap_or(0));
    let x0 = l.x_origin as u64;
    let stacked = l.form != Form::Lines;
    let times = declare(out, l, Key::of(("tc", "time")), std::iter::once(x0).chain((first..=head_chunk).filter(|_| stacked).map(|c| chunk_origin(l, c, 0))), false, 1.0);
    out.b.set_slot(times.at(x0));
    for g in &l.gaps {
        let k = Key::of(("tc", "gap", g.key.as_str()));
        out.b.hatch(k, Rect::new(g.x0 - l.x_origin, plot.y0, g.x1 - l.x_origin, plot.y1), &hatch(cx, 0.0));
        if let Some(words) = &g.label {
            out.b.text(k.child("words"), Point::new(g.x0 - l.x_origin, (plot.y0 + st.gap_label_gap + words.ascent).round()), &lifted(words.clone(), 0.0), cx.ink(ColourRole::Missing));
        }
    }
    for (t, _) in &l.time_ticks {
        if t.major && t.label.is_some() {
            let at = (i64::from(t.hour) - i64::from(l.origin)) as f32 - l.x_origin;
            out.b.line(Key::of(("tc", "year", t.hour)), (Point::new(at, plot.y0), Point::new(at, plot.y1)), cx.hairline(), cx.ink(st.grid));
        }
    }

    let slots: Vec<Origins> = match l.form {
        Form::Lines => l
            .lines
            .iter()
            .zip(ranges.iter().zip(&offsets))
            .map(|(line, (r, off))| declare(out, l, line_key(line), (r.0..=r.1).map(|c| chunk_origin(l, c, *off)), true, line.opacity))
            .collect(),
        Form::Stacked | Form::Share => vec![declare(out, l, Key::of(("tc", "stack")), (first..=head_chunk).map(|c| chunk_origin(l, c, 0)), true, 1.0)],
    };
    for c in first..head_chunk {
        match l.form {
            Form::Lines => {
                for ((line, slot), (r, off)) in l.lines.iter().zip(&slots).zip(ranges.iter().zip(&offsets)) {
                    if c >= r.0 && c < r.1 {
                        let o = chunk_origin(l, c, *off);
                        out.b.set_slot(slot.at(o));
                        line_chunk(model, l, line, c, *off, o as f32, cx, out);
                    }
                }
            }
            Form::Stacked | Form::Share => {
                let o = chunk_origin(l, c, 0);
                out.b.set_slot(slots[0].at(o));
                stack_chunk(model, l, c, times.at(o), o as f32, cx, out);
            }
        }
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
    edge(model, l, cx, out);
    out.b.set_clip(clip);
    match l.form {
        Form::Lines => {
            for ((line, slot), (r, off)) in l.lines.iter().zip(&slots).zip(ranges.iter().zip(&offsets)) {
                let o = chunk_origin(l, r.1, *off);
                out.b.set_slot(slot.at(o));
                line_chunk(model, l, line, r.1, *off, o as f32, cx, out);
            }
            for ((line, slot), (r, off)) in l.lines.iter().zip(&slots).zip(ranges.iter().zip(&offsets)) {
                let o = chunk_origin(l, r.1, *off);
                head(l, line, slot.at(o), o as f32, cx, out);
            }
        }
        Form::Stacked | Form::Share => {
            let o = chunk_origin(l, head_chunk, 0);
            out.b.set_slot(slots[0].at(o));
            stack_chunk(model, l, head_chunk, times.at(o), o as f32, cx, out);
        }
    }

    if let Some(h) = &l.hover {
        let k = Key::of(("tc", "crosshair"));
        out.project(Projection { x: Some(window(l, l.x_origin)), point: Some(Tween::from(Point::new(h.at, 0.0))), ..plain(k) });
        out.b.line(k.child("rule"), (Point::new(0.0, plot.y0), Point::new(0.0, plot.y1)), cx.hairline(), cx.ink(ColourRole::Crosshair));
        for d in &h.dots {
            let dk = Key::of(("tc", "halo", d.key.as_str()));
            out.project(Projection { x: Some(window(l, l.x_origin)), y: Some((axis_key(), ys)), point: Some(Tween::from(Point::new(h.at, d.value))), ..plain(dk) });
            let r = st.hover_halo;
            let fill = if d.partial { Color::TRANSPARENT } else { d.colour };
            let ring = if d.partial { d.colour } else { cx.ink(ColourRole::MarkRing) };
            out.b.rect(dk.child("dot"), Rect::new(-r, -r, r, r), &RectStyle::fill(fill).radius(r).stroke(st.end_dot_ring, ring));
        }
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
    let hovered = state.shown_hour().unwrap_or(l.hour);
    out.hit(ChartTarget::Hour(hovered), plot);
    out.b.set_slot(times.at(x0));
    out.b.set_clip(clip);
    for g in &l.gaps {
        out.hit(ChartTarget::Gap(g.key.clone()), Rect::new(g.x0 - l.x_origin, plot.y0, g.x1 - l.x_origin, plot.y1));
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
    semantics(model, l, out);
}

fn line_key(line: &LinePlace) -> Key {
    Key::of(("tc", "line", line.key.as_str()))
}

fn chunks(l: &ChartLayout, offset: u64) -> (u64, u64) {
    let head = l.covered.saturating_sub(1);
    let first = (((l.window.0.max(0.0) as u64) >> l.shift) + offset) / l.chunk;
    (first - first % l.batch, ((head >> l.shift) + offset) / l.chunk)
}

fn edge(model: &TimeChartModel, l: &ChartLayout, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    for (t, shaped) in &l.time_ticks {
        let Some(text) = shaped else { continue };
        let at = (i64::from(t.hour) - i64::from(l.origin)) as f32;
        let k = Key::of(("tc", "tlabel", t.hour));
        let half = f32::midpoint(text.width, 0.0);
        let fade = Fade { at: Point::new(at, 0.0), band: Rect::new(plot.x0 + half, plot.y0, plot.x1 - half, plot.y1), px: st.edge_fade_px, top: false, sides: true };
        out.project(Projection { x: Some(window(l, l.x_origin)), point: Some(Tween::from(Point::new(at, 0.0))), fade: Some(fade), ..plain(k) });
        let ink = cx.ink(if t.major { ColourRole::TextPrimary } else { st.tick_ink });
        let y = baseline(l.axis_band.y0, l.axis_band.height(), text);
        out.b.text(k.child("text"), Point::new(-f32::midpoint(text.width, 0.0).round(), y), text, ink);
    }

    if !l.markers.is_empty() {
        let lane_slot = out.project(Projection { x: Some(window(l, l.x_origin)), ..plain(Key::of(("tc", "marker-lane"))) });
        let lane = l.marker_lane;
        for m in l.markers.iter().filter(|m| m.icon.is_none()) {
            let tick = if lane.height() >= st.marker_lane { st.marker_tick } else { st.marker_tick_small };
            let y = lane.centre().y;
            let x = m.at - l.x_origin;
            out.b.line(Key::of(("tc", "marker", m.key.as_str())), (Point::new(x, y - f32::midpoint(tick, 0.0)), Point::new(x, y + f32::midpoint(tick, 0.0))), cx.stroke(scene_style::StrokeRole::Axis), m.colour);
        }
        for m in &l.markers {
            let Some(icon) = &m.icon else { continue };
            let k = Key::of(("tc", "marker-icon", m.key.as_str()));
            out.project(Projection { x: Some(window(l, l.x_origin)), point: Some(Tween::from(Point::new(m.at, lane.centre().y))), ..plain(k) });
            let h = f32::midpoint(st.marker_icon, 0.0);
            art(out, k.child("art"), Rect::new(-h, -h, h, h), icon, cx.radius(RadiusRole::Mark), cx);
        }
        out.b.set_slot(lane_slot);
        for m in &l.markers {
            let half = f32::midpoint(m.hit.width(), 0.0) / l.px_per_hour.max(f32::MIN_POSITIVE);
            let x = m.at - l.x_origin;
            out.hit(ChartTarget::Marker(m.key.clone()), Rect::new(x - half, m.hit.y0, x + half, m.hit.y1));
        }
        out.still();
    }

    labels(l, cx, out);
    out.still();

    if let Some((rect, entries, hits)) = &l.legend {
        legend(out, Key::of(("tc", "legend")), *rect, entries, model.spec().unit.as_deref(), cx);
        for (k, r) in hits {
            out.hit(ChartTarget::Legend(k.clone()), *r);
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "a chunk is drawn from the layout, its line, its place in the history and the origin its records are relative to")]
fn line_chunk(model: &TimeChartModel, l: &ChartLayout, line: &LinePlace, chunk: u64, offset: u64, o: f32, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let Some(series) = model.series.line(&line.key) else { return };
    let h = &series.history;
    let (s, c) = (l.shift, l.chunk);
    let head = l.covered.saturating_sub(1);
    let last = head >> s;
    let lo = (chunk * c).saturating_sub(offset);
    if lo > last {
        return;
    }
    let step = model.spec().interpolation == Interpolation::Step;
    let area = line.area.then(|| line.colour.with_alpha(cx.styles.time_chart.focus_area_top_opacity * f32::from(line.colour.a()) / f32::from(u8::MAX)));
    let style = Key::of((line.colour.0, line.width.to_bits(), step, area.map(|a| a.0))).0;
    let end = ((chunk + 1) * c).saturating_sub(offset);
    if end == 0 {
        return;
    }
    let hi = (end - 1).min(last);
    let sealed = end << s < l.covered;
    let gk = line_key(line).child(("chunk", line.lineage, s, offset, chunk, style, sealed, o.to_bits()));
    let mut n = 0u32;
    let from = lo.saturating_sub(1);
    let ahead = (hi + 1).min(last);
    let mut buf = Vec::new();
    h.buckets(s, from, usize::try_from(ahead - from + 1).unwrap_or_default(), &mut buf);
    let mut raw = Raw::new(h, from << s, ((ahead + 1) << s).min(l.covered));
    let headf = head as f32;
    let mut pieces = Vec::new();
    let mut prev: Option<Point> = None;
    if lo > 0 {
        split(&mut raw, s, from, buf[0], headf, &mut pieces);
        prev = pieces.last().filter(|p| p.sum.has_value() && !p.sum.breaks_after()).map(|p| Point::new(p.x - o, p.sum.last));
        pieces.clear();
    }
    for b in lo..=hi {
        split(&mut raw, s, b, buf[usize::try_from(b - from).unwrap_or_default()], headf, &mut pieces);
    }
    for p in &mut pieces {
        p.x -= o;
    }
    let onward = hi < last && {
        let nb = buf[usize::try_from(ahead - from).unwrap_or_default()];
        nb.has_value() && !nb.breaks_before()
    };
    let mut run: Option<(Point, f32)> = None;
    let mut lone: Option<Point> = None;
    for p in &pieces {
        let (sum, x) = (p.sum, p.x);
        if !sum.has_value() {
            flush(out, &mut run, line, gk, &mut n);
            dot(out, &mut lone, line, gk, &mut n);
            prev = None;
            continue;
        }
        let (lo, hi) = (sum.drawn_min(), sum.drawn_max());
        let flat = lo == hi;
        match prev.filter(|_| !sum.breaks_before()) {
            Some(p) => {
                lone = None;
                if let Some(fill) = area {
                    out.b.tiled_area(next(gk, &mut n), Area { x0: p.x, x1: x, top0: p.y, top1: if step { p.y } else { sum.first }, bottom: 0.0 }, &AreaPaint::Solid(fill));
                }
                if flat && p.y == sum.first {
                    run = Some(run.map_or((p, x), |(a, _)| (a, x)));
                } else {
                    flush(out, &mut run, line, gk, &mut n);
                    if step {
                        seg(out, next(gk, &mut n), p, Point::new(x, p.y), line);
                        seg(out, next(gk, &mut n), Point::new(x, p.y), Point::new(x, sum.first), line);
                    } else {
                        seg(out, next(gk, &mut n), p, Point::new(x, sum.first), line);
                    }
                }
            }
            None => {
                flush(out, &mut run, line, gk, &mut n);
                dot(out, &mut lone, line, gk, &mut n);
                lone = Some(Point::new(x, sum.first));
            }
        }
        if !flat {
            flush(out, &mut run, line, gk, &mut n);
            seg(out, next(gk, &mut n), Point::new(x, lo), Point::new(x, hi), line);
            lone = None;
        }
        prev = if sum.breaks_after() { None } else { Some(Point::new(x, sum.last)) };
        if prev.is_none() {
            flush(out, &mut run, line, gk, &mut n);
            dot(out, &mut lone, line, gk, &mut n);
        }
    }
    flush(out, &mut run, line, gk, &mut n);
    if !(prev.is_some() && onward) {
        dot(out, &mut lone, line, gk, &mut n);
    }
}

fn dot(out: &mut Out<ChartTarget>, lone: &mut Option<Point>, line: &LinePlace, group: Key, n: &mut u32) {
    if let Some(p) = lone.take() {
        seg(out, next(group, n), p, p, line);
    }
}

fn next(group: Key, n: &mut u32) -> Key {
    *n += 1;
    group.child(*n)
}

fn seg(out: &mut Out<ChartTarget>, key: Key, a: Point, b: Point, line: &LinePlace) {
    out.b.line(key, (a, b), line.width, line.colour);
}

fn flush(out: &mut Out<ChartTarget>, run: &mut Option<(Point, f32)>, line: &LinePlace, group: Key, n: &mut u32) {
    if let Some((a, x)) = run.take() {
        seg(out, next(group, n), a, Point::new(x, a.y), line);
    }
}

fn head(l: &ChartLayout, line: &LinePlace, slot: SlotId, o: f32, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let Some(h) = line.head else { return };
    let key = line_key(line);
    out.b.set_slot(slot);
    let local = |p: Point| Point::new(p.x - o, p.y);
    out.b.line(key.child("lead"), Tween::new((local(h.from), local(h.now)), (local(h.from), local(h.next))), line.width, line.colour);
    let dk = Key::of(("tc", "dot", line.key.as_str()));
    out.project(Projection { key: dk, x: Some(window(l, l.x_origin)), y: Some((axis_key(), (l.plot.y1, l.plot.y0))), point: Some(Tween::new(h.now, h.next)), fade: None, opacity: line.opacity });
    let r = st.end_dot_radius;
    let (fill, ring) = if h.partial { (Color::TRANSPARENT, line.colour) } else { (line.colour, cx.ink(ColourRole::MarkRing)) };
    out.b.rect(dk.child("dot"), Rect::new(-r, -r, r, r), &RectStyle::fill(fill).radius(r).stroke(st.end_dot_ring, ring));
}

fn columns(raws: &mut [Raw<'_>], shift: u32, b: u64, sums: &[Summary], out: &mut Vec<(u64, u64)>, cols: &mut Vec<Summary>) {
    if sums.iter().all(Summary::is_empty) {
        return;
    }
    if shift == 0 || !sums.iter().any(mixed) {
        out.push((b << shift, (b + 1) << shift));
        cols.extend_from_slice(sums);
        return;
    }
    let k = shift - 1;
    let n = 1u64 << k;
    let start = b << shift;
    let left: Vec<Summary> = raws.iter_mut().map(|r| r.sum(start, n)).collect();
    let right: Vec<Summary> = raws.iter_mut().map(|r| r.sum(start + n, n)).collect();
    columns(raws, k, b << 1, &left, out, cols);
    columns(raws, k, (b << 1) + 1, &right, out, cols);
}

#[expect(clippy::too_many_arguments, reason = "a chunk is drawn from the layout, its place in the history, its slots and the origin its records are relative to")]
fn stack_chunk(model: &TimeChartModel, l: &ChartLayout, chunk: u64, time: SlotId, o: f32, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let (s, c) = (l.shift, l.chunk);
    let head = l.covered.saturating_sub(1);
    let last = head >> s;
    let key = Key::of(("tc", "stack"));
    let lines = model.series.lines();
    let share = l.form == Form::Share;
    let lo = chunk * c;
    if lo > last {
        return;
    }
    let hi = ((chunk + 1) * c - 1).min(last);
    let sealed = ((chunk + 1) * c) << s < l.covered;
    let gk = key.child(("chunk", l.stack_key, s, chunk, sealed, o.to_bits()));
    let mut keys = 0u32;
    let n = usize::try_from(hi - lo + 1).unwrap_or_default();
    let mut sums: Vec<Vec<Summary>> = vec![Vec::new(); lines.len()];
    for (line, col) in lines.iter().zip(sums.iter_mut()) {
        line.history.buckets(s, lo, n, col);
    }
    let mut raws: Vec<Raw<'_>> = lines.iter().map(|line| Raw::new(&line.history, lo << s, ((hi + 1) << s).min(l.covered))).collect();
    let mut spans: Vec<(u64, u64)> = Vec::new();
    let mut cols: Vec<Summary> = Vec::new();
    let mut at: Vec<Summary> = Vec::with_capacity(lines.len());
    for k in 0..n {
        at.clear();
        at.extend(sums.iter().map(|col| col[k]));
        columns(&mut raws, s, lo + k as u64, &at, &mut spans, &mut cols);
    }
    let width = lines.len();
    let mut runs: Vec<Option<(f32, f32, f32, f32)>> = vec![None; width];
    let mut edges: Vec<(Point, Point, Color)> = Vec::new();
    let mut unknown: Vec<(f32, f32)> = Vec::new();
    let emit = |out: &mut Out<ChartTarget>, i: usize, r: (f32, f32, f32, f32), edges: &mut Vec<(Point, Point, Color)>, keys: &mut u32| {
        let colour = l.lines[i].colour;
        let fill = colour.with_alpha(st.stack_fill_opacity * l.lines[i].opacity);
        out.b.tiled_area(next(gk, keys), Area { x0: r.0, x1: r.1, top0: r.3, top1: r.3, bottom: r.2 }, &AreaPaint::Solid(fill));
        edges.push((Point::new(r.0, r.3), Point::new(r.1, r.3), colour.with_alpha(l.lines[i].opacity)));
    };
    for (p, &(a, z)) in spans.iter().enumerate() {
        let col = &cols[p * width..(p + 1) * width];
        let x0 = a as f32 - o;
        let x1 = z.min(l.covered) as f32 - o;
        let negative_share = share && col.iter().any(|v| v.has_value() && v.last < 0.0);
        let partial = col.iter().any(|v| v.is_missing() || v.is_partial());
        if partial {
            match unknown.last_mut() {
                Some(u) if u.1 == x0 => u.1 = x1,
                _ => unknown.push((x0, x1)),
            }
        }
        let gap = negative_share || partial;
        let total: f32 = if share { col.iter().filter(|v| v.has_value()).map(|v| v.last).sum() } else { 1.0 };
        let (mut up, mut down) = (0.0f32, 0.0f32);
        for (i, sum) in col.iter().enumerate() {
            let v = if gap || !sum.has_value() || total <= 0.0 { None } else { Some(if share { sum.last / total } else { sum.last }) };
            let next = v.map(|v| if v >= 0.0 { (x0, x1, up, up + v) } else { (x0, x1, down + v, down) }).filter(|r| r.3 > r.2);
            match (runs[i], next) {
                (Some(r), Some(n)) if r.1 == n.0 && r.2 == n.2 && r.3 == n.3 => runs[i] = Some((r.0, n.1, r.2, r.3)),
                (r, n) => {
                    if let Some(r) = r {
                        emit(out, i, r, &mut edges, &mut keys);
                    }
                    runs[i] = n;
                }
            }
            match v {
                Some(v) if v >= 0.0 => up += v,
                Some(v) => down += v,
                None => {}
            }
        }
    }
    for (i, r) in runs.iter().enumerate() {
        if let Some(r) = r {
            emit(out, i, *r, &mut edges, &mut keys);
        }
    }
    for (a, b, colour) in edges {
        out.b.line(next(gk, &mut keys), (a, b), st.stack_edge, colour);
    }
    if !unknown.is_empty() {
        out.b.set_slot(time);
        let ground = hatch(cx, 0.0);
        for (a, z) in unknown {
            out.b.hatch(next(gk, &mut keys), Rect::new(a, l.plot.y0, z, l.plot.y1), &ground);
        }
    }
}

fn labels(l: &ChartLayout, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    if l.labels.is_empty() {
        return;
    }
    let st = &cx.styles.time_chart;
    let b = &cx.styles.bars;
    let h = st.end_label_height;
    let items = l.labels.iter().map(|e| StackItem { key: Key::of(("tc", "label", e.key.as_str())), x: l.label_x, anchor: e.anchor, height: h }).collect();
    let slots = out.stack(Stack { axis: axis_key(), px: (l.plot.y1, l.plot.y0), lane: l.label_lane, gap: st.end_label_gap, opacity: 1.0, items });
    for (e, slot) in l.labels.iter().zip(slots) {
        out.b.set_slot(slot);
        let k = Key::of(("tc", "label-marks", e.key.as_str()));
        let row = (-f32::midpoint(h, 0.0), h);
        let mut x = 0.0f32;
        if let Some(a) = &e.art {
            let r = Rect::from_size(x, (-f32::midpoint(b.flag_h, 0.0)).round(), b.flag_w, b.flag_h);
            art(out, k.child("art"), r, a, b.flag_radius, cx);
            x += st.end_label_art;
        } else {
            let sw = cx.styles.legend.swatch;
            out.b.rect(k.child("swatch"), Rect::from_size(x, (-f32::midpoint(sw, 0.0)).round(), sw, sw), &RectStyle::fill(e.colour).radius(cx.radius(RadiusRole::Mark)));
            x += sw + cx.styles.legend.swatch_gap;
        }
        if let Some(n) = &e.name {
            out.b.text(k.child("name"), Point::new(x.round(), baseline(row.0, row.1, n)), n, cx.ink(ColourRole::TextSecondary));
            x += n.width + st.end_label_inner_gap;
        }
        out.b.text(k.child("value"), Point::new(x.round(), baseline(row.0, row.1, &e.value)), &e.value, e.value_ink);
        out.hit(ChartTarget::Label(e.key.clone()), Rect::new(0.0, row.0, e.width.max(x + e.value.width), row.0 + row.1));
    }
}

fn semantics(model: &TimeChartModel, l: &ChartLayout, out: &mut Out<ChartTarget>) {
    let spec = model.spec();
    let range = widget_core::date::format_date_range(l.origin.saturating_add(l.window.0.max(0.0) as i32), l.hour);
    let n = l.lines.len();
    let name = format!("{}: {n} series, {range}", spec.measure);
    let chart = out.node(Node::new(Key::of(("tc", "chart")), Role::Chart, l.plot).name(name).hour(l.hour));
    for line in &l.lines {
        let mut node = Node::new(Key::of(("tc", "series-node", line.key.as_str())), Role::Series, l.plot).parent(chart).name(line.spoken.name.clone()).value(line.spoken.printed.clone(), line.spoken.spoken.clone());
        if let Some(h) = line.spoken.hour {
            node = node.hour(h);
        }
        out.node(node);
    }
    if let Some(h) = &l.hover {
        let s = &model.series;
        let key = h.nearest.clone().or_else(|| h.dots.first().map(|d| d.key.clone())).or_else(|| l.lines.first().map(|x| x.key.clone()));
        if let Some(key) = key
            && let Some((rec, v)) = s.value_at(&key, h.hour)
        {
            let f = crate::layout::formatted(&v, model);
            let who = l.line(&key).map_or_else(String::new, |x| x.spoken.name.clone());
            let at = widget_core::date::format_date_time(rec);
            let node = Node::new(Key::of(("tc", "point")), Role::Point, Rect::new(h.px, l.plot.y0, h.px + 1.0, l.plot.y1)).parent(chart).name(format!("{who}, {at}")).value(f.drawn, f.spoken).hour(rec);
            out.node(node);
        }
    }
}
