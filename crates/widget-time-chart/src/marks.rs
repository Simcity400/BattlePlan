use scene_marks::{Area, AreaPaint, BandEdges, BandStyle, ClipId, Color, Key, Node, Point, Reach, Rect, RectStyle, Role, ShapedText, Tween};
use scene_style::RadiusRole;
use widget_core::art::{art_alone, flag, flag_alone};
use widget_core::ctx::{Ctx, baseline};
use widget_core::states::{Nothing, nothing};
use widget_core::model::RowKey;
use widget_core::model::series::{Summary, flag};
use widget_core::paint::{hatch, hover_paced, legend_at, strike, text_at};
use widget_core::out::Eased;
use widget_core::{Drawn, Fade, Leader, Out, Projection, Shown, Stack, StackItem, Window};

use crate::facts::known_over;
use crate::layout::{ChartLayout, ChartTarget, EndLabel, LinePlace, Plot, Raw, chunk_origin, split, uneven};
use crate::model::{Composition, Form, TimeChartModel, Trace, composition, ending};
use crate::months::{MonthSlot, MonthsPlace};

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

struct Origins(Vec<(u64, Key)>);

impl Origins {
    fn at(&self, origin: u64) -> Option<Key> {
        self.0.iter().find(|(o, _)| *o == origin).map(|(_, k)| *k)
    }
}

fn riders(out: &mut Out<ChartTarget>, shared: &Origins, key: Key, origins: impl Iterator<Item = u64>, opacity: f32, cx: &Ctx<'_>) -> Origins {
    let mut seen: Vec<(u64, Key)> = Vec::new();
    for o in origins {
        if seen.iter().any(|(x, _)| *x == o) {
            continue;
        }
        let Some(parent) = shared.at(o) else { continue };
        let key = key.child(("origin", o));
        hover_paced(out, key, cx);
        out.ride(key, parent, opacity);
        seen.push((o, key));
    }
    Origins(seen)
}

fn declare(out: &mut Out<ChartTarget>, l: &ChartLayout, key: Key, origins: impl Iterator<Item = u64>, y: bool, opacity: f32) -> Origins {
    let mut seen: Vec<(u64, Key)> = Vec::new();
    for o in origins {
        if seen.iter().any(|(x, _)| *x == o) {
            continue;
        }
        let ys = y.then_some((l.domain.key, (l.plot.y1, l.plot.y0)));
        let key = key.child(("origin", o));
        out.project(Projection { key, x: Some(window(l, o as f32)), y: ys, point: None, fade: None, opacity });
        seen.push((o, key));
    }
    Origins(seen)
}

struct Slots {
    ticks: Vec<Key>,
    overlays: Option<Key>,
    clip: ClipId,
    times: Origins,
    lines: Vec<(RowKey, Origins)>,
    tails: Vec<(RowKey, Key)>,
    stack: Vec<(RowKey, Origins)>,
    tlabels: Vec<Key>,
    lane: Option<(Key, ClipId)>,
    icons: Vec<Key>,
    rules: Vec<Key>,
    labels: Vec<Key>,
    leaders: Vec<Option<Key>>,
    dots: Vec<Key>,
    cross: Option<Key>,
    halos: Vec<Key>,
}

impl Slots {
    fn line(&self, line: &RowKey, origin: u64) -> Option<Key> {
        self.lines.iter().find(|(k, _)| k == line).and_then(|(_, o)| o.at(origin))
    }

    fn tail(&self, line: &RowKey) -> Option<Key> {
        self.tails.iter().find(|(k, _)| k == line).map(|(_, s)| *s)
    }

    fn layer(&self, line: &RowKey, origin: u64) -> Option<Key> {
        self.stack.iter().find(|(k, _)| k == line).and_then(|(_, o)| o.at(origin))
    }
}

fn declare_all(l: &ChartLayout, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) -> Slots {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    let ys = (plot.y1, plot.y0);
    out.domain(l.domain);
    let ticks = l
        .y_ticks
        .iter()
        .map(|(d, _)| {
            let v = l.scale.y(d.to_f64() as f32);
            out.project(Projection { key: tick_key(l, d), x: None, y: Some((l.domain.key, ys)), point: None, fade: Some(Fade { at: Point::new(0.0, v), band: plot, px: st.tick_fade, top: true, sides: false }), opacity: 1.0 });
            tick_key(l, d)
        })
        .collect();
    let overlays = (!l.bands.is_empty() || !l.thresholds.is_empty()).then(|| {
        let key = Key::of((l.stacked.ns, "overlays"));
        out.project(Projection { key, x: None, y: Some((l.domain.key, ys)), point: None, fade: None, opacity: 1.0 });
        key
    });
    let bleed = if l.form == Form::Lines { f32::midpoint(cx.stroke(st.focus_stroke), 0.0) } else { 0.0 };
    let clip = out.b.clip(plot.with_y(plot.y0 - bleed, plot.y1 + bleed));
    let (first, head) = l.visible;
    let origins = || (first..=head).map(|c| chunk_origin(l, c));
    let x0 = l.x_origin as u64;
    let stacked = l.form != Form::Lines;
    let times = declare(out, l, Key::of((l.stacked.ns, "time")), std::iter::once(x0).chain(origins().filter(|_| stacked)), false, 1.0);
    let drawn = || l.lines.iter().filter(|line| l.form == Form::Lines || line.role == crate::model::Role::Ceiling);
    let head_chunk = chunk_origin(l, l.visible.1);
    let line_origins = |line: &LinePlace| {
        let (sparse, headed) = (line.sparse, line.head.is_some() && line.tail.is_none());
        std::iter::once(x0).filter(move |_| sparse).chain(origins().filter(move |_| !sparse)).chain(std::iter::once(head_chunk).filter(move |_| headed))
    };
    let shared = declare(out, l, Key::of((l.stacked.ns, "lines")), drawn().flat_map(line_origins), true, 1.0);
    let lines: Vec<(RowKey, Origins)> = drawn().map(|line| (line.key.clone(), riders(out, &shared, Key::of((l.stacked.ns, "lines", line.key.as_str())), line_origins(line), line.opacity, cx))).collect();
    let head_f = l.covered.saturating_sub(1) as f32;
    let mut tails: Vec<(RowKey, Key)> = Vec::new();
    for line in drawn() {
        let Some(t) = line.tail else { continue };
        let key = Key::of((l.stacked.ns, "tail-slot", line.key.as_str()));
        let anchored = Key::of((l.stacked.ns, "tail-window", t.anchor.to_bits()));
        let span_t = head_f - t.anchor;
        let win = if span_t > 0.0 {
            let d_now = ((l.window.0 - t.anchor) / span_t, (l.window.1 - t.anchor) / span_t);
            let d_next = ((l.window_next.0 - t.anchor) / span_t, (l.window_next.1 - t.anchor) / span_t);
            Window { px: (plot.x0, plot.x1), data: Tween::new(d_now, d_next), origin: 0.0 }
        } else {
            let px = l.to_px(t.anchor);
            Window { px: (px, px), data: Tween::from((0.0, 0.0)), origin: 0.0 }
        };
        out.project(Projection { key: anchored, x: Some(win), y: Some((l.domain.key, ys)), point: None, fade: None, opacity: 1.0 });
        hover_paced(out, key, cx);
        out.ride(key, anchored, line.opacity);
        tails.push((line.key.clone(), key));
    }
    let stack: Vec<(RowKey, Origins)> = if stacked {
        let shared = declare(out, l, Key::of((l.stacked.ns, "stack")), origins(), true, 1.0);
        l.lines.iter().filter(|line| line.role != crate::model::Role::Ceiling).map(|line| (line.key.clone(), riders(out, &shared, Key::of((l.stacked.ns, "stack", line.key.as_str())), origins(), 1.0, cx))).collect()
    } else {
        Vec::new()
    };
    let tlabels = l
        .time_ticks
        .iter()
        .filter(|(t, _)| l.tick_shown(t.hour))
        .filter_map(|(t, shaped)| {
            let text = shaped.as_ref()?;
            let at = (i64::from(t.hour) - i64::from(l.origin)) as f32;
            let fade = Fade { at: Point::new(at, 0.0), band: Rect::new(plot.x0, plot.y0, (plot.x1 - text.width).max(plot.x0), plot.y1), px: st.edge_fade_px, top: false, sides: true };
            out.project(Projection { x: Some(window(l, l.x_origin)), point: Some(Tween::from(Point::new(at, 0.0))), fade: Some(fade), ..plain(tlabel_key(l, t.hour)) });
            Some(tlabel_key(l, t.hour))
        })
        .collect();
    let lane = (!l.markers.is_empty() || !l.marker_gaps.is_empty()).then(|| {
        let key = Key::of((l.stacked.ns, "marker-lane"));
        out.project(Projection { x: Some(window(l, l.x_origin)), ..plain(key) });
        (key, out.b.clip(Rect::new(l.marker_lane.x0, l.marker_lane.y0, l.body.x1, l.marker_lane.y1)))
    });
    let icons = l
        .markers
        .iter()
        .filter(|m| m.icon.is_some())
        .map(|m| {
            let key = Key::of((l.stacked.ns, "marker-icon", m.key.as_str()));
            out.project(Projection { x: Some(window(l, l.x_origin)), point: Some(Tween::from(Point::new(m.at, l.marker_lane.centre().y))), ..plain(key) });
            key
        })
        .collect();
    let rules = l
        .markers
        .iter()
        .filter(|m| m.ruled)
        .map(|m| {
            let key = Key::of((l.stacked.ns, "marker-rule", m.key.as_str()));
            out.project(Projection { x: Some(window(l, l.x_origin)), point: Some(Tween::from(Point::new(m.at, 0.0))), ..plain(key) });
            key
        })
        .collect();
    let (labels, leaders) = if l.labels.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let leader = |e: &EndLabel| Some(Leader {
            key: Key::of((l.stacked.ns, "leader", e.key.as_str())),
            x: plot.x1 + if e.colour_leader() { 0.0 } else { st.leader_inset },
            min: if e.colour_leader() { 0.0 } else { st.leader_min_gap },
        });
        let items: Vec<StackItem> = l.labels.iter().map(|e| StackItem { key: Key::of((l.stacked.ns, "label", e.key.as_str())), x: l.label_x, anchor: e.anchor, height: st.end_label_height, leader: leader(e), tie: Some(widget_core::pose::tie_of(&e.printed)) }).collect();
        let keys = items.iter().map(|i| i.key).collect();
        let leaders = items.iter().map(|i| i.leader.map(|d| d.key)).collect();
        out.stack(Stack { axis: l.domain.key, px: (plot.y1, plot.y0), lane: l.label_lane, gap: st.end_label_gap, opacity: 1.0, glide: true, items });
        (keys, leaders)
    };
    let dots = l
        .lines
        .iter()
        .filter_map(|line| {
            let h = line.head?;
            let key = Key::of((l.stacked.ns, "dot", line.key.as_str()));
            let pin_x = l.window.1 > l.window.0 && h.now.x == l.window.1 && h.next.x == l.window_next.1;
            let proj = if pin_x {
                Projection { key, x: None, y: Some((l.domain.key, ys)), point: Some(Tween::new(Point::new(plot.x1, h.now.y), Point::new(plot.x1, h.next.y))), fade: None, opacity: line.opacity }
            } else {
                Projection { key, x: Some(window(l, l.x_origin)), y: Some((l.domain.key, ys)), point: Some(Tween::new(h.now, h.next)), fade: None, opacity: line.opacity }
            };
            hover_paced(out, key, cx);
            out.project(proj);
            Some(key)
        })
        .collect();
    let cross = l.hover.as_ref().map(|h| {
        let key = Key::of((l.stacked.ns, "crosshair"));
        out.project(Projection { x: Some(window(l, l.x_origin)), point: Some(Tween::from(Point::new(h.at, 0.0))), ..plain(key) });
        key
    });
    let halos = l
        .hover
        .iter()
        .flat_map(|h| h.dots.iter().map(move |d| (h.at, d)))
        .map(|(at, d)| {
            let key = Key::of((l.stacked.ns, "halo", d.key.as_str()));
            out.project(Projection { x: Some(window(l, l.x_origin)), y: Some((l.domain.key, ys)), point: Some(Tween::from(Point::new(at, d.value))), ..plain(key) });
            key
        })
        .collect();
    out.still();
    Slots { ticks, overlays, clip, times, lines, tails, stack, tlabels, lane, icons, rules, labels, leaders, dots, cross, halos }
}

fn tick_slots(l: &ChartLayout, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) -> Vec<Key> {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    l.y_ticks
        .iter()
        .map(|(d, _)| {
            let v = l.scale.y(d.to_f64() as f32);
            out.project(Projection { key: tick_key(l, d), x: None, y: Some((l.domain.key, (plot.y1, plot.y0))), point: None, fade: Some(Fade { at: Point::new(0.0, v), band: plot, px: st.tick_fade, top: true, sides: false }), opacity: 1.0 });
            tick_key(l, d)
        })
        .collect()
}

fn month_marks(model: &TimeChartModel, l: &ChartLayout, m: &MonthsPlace, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    out.domain(l.domain);
    let ticks_at = tick_slots(l, cx, out);
    let clip = out.b.clip(plot);
    let bars = Key::of((l.stacked.ns, "months"));
    out.project(Projection { key: bars, x: None, y: Some((l.domain.key, (plot.y1, plot.y0))), point: None, fade: None, opacity: 1.0 });
    out.still();
    out.group(Key::of((l.stacked.ns, "g", "ticks")), l.stamps.ticks, |out| ticks(l, &ticks_at, cx, out));
    out.b.set_clip(clip);
    out.still();
    let hovered = l.hover.as_ref().and_then(|h| m.slot_of(h.hour));
    if let Some(s) = hovered {
        area(l, out, ChartTarget::Hour(m.hour_of(s)), Rect::new(s.x0, plot.y0, s.x1, plot.y1));
    }
    area(l, out, ChartTarget::Plot, plot);
    if let Some(s) = hovered {
        let band = Rect::new(s.x0, plot.y0, s.x1, plot.y1);
        out.group(Key::of((l.stacked.ns, "g", "month-hover")), l.stamps.hover, |out| {
            out.still();
            out.b.rect(Key::of((l.stacked.ns, "month-hover")), band, &RectStyle::fill(cx.ink(st.crosshair).with_alpha(st.month_hover_opacity)));
        });
    }
    for s in &m.slots {
        out.group(Key::of((l.stacked.ns, "g", "month", s.months.0, s.months.1)), s.stamp, |out| month_slot(m, s, l, bars, cx, out));
    }
    out.still();
    if let Some(words) = &l.unread {
        out.group(Key::of((l.stacked.ns, "g", "unread")), l.stamps.unread, |out| unread(l, words, cx, out));
    }
    out.b.set_clip(ClipId::WIDGET);
    out.group(Key::of((l.stacked.ns, "g", "month-labels")), m.labels, |out| {
        out.still();
        let row_h = l.axis_band.height() / f32::from(m.rows.max(1));
        for s in &m.slots {
            for label in &s.labels {
                let ink = cx.ink(if label.major { st.major_tick_ink } else { st.tick_ink });
                let y = baseline(l.axis_band.y0 + row_h * f32::from(label.row), row_h, &label.shaped);
                out.b.text(Key::of((l.stacked.ns, "month-label", s.months.0, label.row)), Point::new((label.centre - f32::midpoint(label.shaped.width, 0.0)).round(), y), &label.shaped, ink);
            }
            if s.rule {
                let x = s.x0.round();
                out.b.line(Key::of((l.stacked.ns, "month-rule", s.months.0)), (Point::new(x, l.plot.y1), Point::new(x, l.axis_band.y1)), cx.hairline(), cx.ink(st.grid));
            }
        }
    });
    for (i, total) in m.totals.iter().enumerate() {
        let y = (l.y_px(total.value) - st.month_so_far_gap).max(l.plot.y0 - st.plot_pad_top + total.shaped.ascent).round();
        let at = Point::new((total.centre - f32::midpoint(total.shaped.width, 0.0)).max(l.plot.x0).round(), y);
        out.b.text(Key::of((l.stacked.ns, "month-total", i)), at, &total.shaped, cx.ink(st.month_so_far_ink));
    }
    legend_entries(out, l, cx);
    month_semantics(model, l, m, out);
}

fn month_slot(m: &MonthsPlace, s: &MonthSlot, l: &ChartLayout, bars: Key, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    let cols = &m.cols[s.cols.0..=s.cols.1];
    let band = Rect::new(s.x0, plot.y0, s.x1, plot.y1);
    let key = Key::of((l.stacked.ns, "month", s.months.0, s.months.1));
    if let Some(dark) = cols.iter().find_map(|c| c.dark.clone()) {
        out.still();
        owned(l, out, ChartTarget::Gap(dark), Reach::EXACT, |out| out.b.hatch(key.child("gap"), band, &hatch(cx, 0.0)));
        return;
    }
    if cols.iter().all(|c| c.outside) {
        out.still();
        return;
    }
    if m.unread(s) {
        out.still();
        return;
    }
    let col = &cols[0];
    out.b.select_slot(bars);
    let faded = if col.open { st.month_partial_opacity } else { 1.0 };
    for (i, p) in col.parts.iter().enumerate().filter(|(_, p)| p.hi > p.lo) {
        let edges = BandEdges { a0: p.hi, a1: p.lo, b0: p.hi, b1: p.lo };
        out.eased(Eased::band(key.child((i, "eased")), bars, Tween::from(edges)));
        out.b.band(key.child(i), s.bar, edges, &BandStyle::solid(p.colour.with_alpha(p.opacity * faded)));
        out.b.select_slot(bars);
    }
}

fn month_semantics(model: &TimeChartModel, l: &ChartLayout, m: &MonthsPlace, out: &mut Out<ChartTarget>) {
    let spec = model.spec();
    let (Some(first), Some(last)) = (m.cols.first(), m.cols.last()) else { return };
    let name = format!("{}: {} series, {}", spec.measure, l.lines.len(), crate::months::span_title(first, last, m.columns));
    let chart = out.node(Node::new(Key::of((l.stacked.ns, "chart")), Role::Chart, l.plot).name(name).hour(l.hour));
    for line in &l.lines {
        let mut node = Node::new(Key::of((l.stacked.ns, "series-node", line.key.as_str())), Role::Series, l.plot).parent(chart).name(line.spoken.name.clone()).value(line.spoken.printed.clone(), line.spoken.spoken.clone());
        if let Some(h) = line.spoken.hour {
            node = node.hour(h);
        }
        out.node(node);
    }
    for s in m.slots.iter().filter(|s| m.unread(s)) {
        let said = widget_core::missing::BLANK_VALUE;
        out.node(Node::new(Key::of((l.stacked.ns, "unread-node", s.months.0)), Role::Point, Rect::new(s.x0, l.plot.y0, s.x1, l.plot.y1)).parent(chart).name(m.slot_title(s)).value(said.to_owned(), said.to_owned()));
    }
    let Some(h) = &l.hover else { return };
    let Some(s) = m.slot_of(h.hour) else { return };
    let point = Node::new(Key::of((l.stacked.ns, "point")), Role::Point, Rect::new(s.x0, l.plot.y0, s.x1, l.plot.y1)).parent(chart);
    if m.drills() {
        let Some(total) = m.cols[s.cols.0].total() else { return };
        let figure = crate::facts::formatted(&total, model);
        out.node(point.name(m.slot_title(s)).value(figure.drawn, figure.spoken).hour(m.hour_of(s)));
        return;
    }
    let key = h.nearest.clone().or_else(|| l.lines.first().map(|x| x.key.clone()));
    if let Some(key) = key
        && let Some(said) = crate::facts::said_at(model, &key, m.hour_of(s))
    {
        let who = l.line(&key).map_or_else(String::new, |x| x.spoken.name.clone());
        let when = if s.folded() { crate::months::span_title(&m.cols[s.cols.0], &m.cols[s.cols.1], m.columns) } else { crate::months::title(&m.cols[s.cols.0], m.columns) };
        let (printed, spoken) = said.node();
        out.node(point.name(format!("{who}, {when}")).value(printed, spoken).hour(said.at));
    }
}

fn tick_key(l: &ChartLayout, d: &scene_marks::motion::Decimal) -> Key {
    Key::of((l.stacked.ns, "ytick", d.units, d.scale))
}

fn tlabel_key(l: &ChartLayout, hour: i32) -> Key {
    Key::of((l.stacked.ns, "tlabel", hour))
}

fn readout(l: &ChartLayout, r: &crate::layout::Readout, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let k = Key::of((l.stacked.ns, "readout"));
    let y = baseline(r.rect.y0, r.rect.height(), &r.figure);
    area(l, out, ChartTarget::Readout, r.rect);
    out.group(Key::of((l.stacked.ns, "g", "readout")), r.stamp, |out| {
        out.b.text(k.child("figure"), Point::new(r.rect.x0.round(), y), &r.figure, cx.ink(st.value_ink));
        out.b.text(k.child("said"), Point::new((r.rect.x0 + r.figure.width + st.end_label_offset).round(), y), &r.said, cx.ink(st.tick_ink));
    });
    out.node(Node::new(k.child("label"), Role::Label, r.rect).name(r.spoken.clone()).hour(l.hour));
}

pub(crate) fn says_nothing(l: &ChartLayout) -> bool {
    l.panels.is_none() && l.legend.is_none() && l.lines.is_empty() && l.gaps.is_empty()
}

fn area(l: &ChartLayout, out: &mut Out<ChartTarget>, target: ChartTarget, rect: Rect) {
    if l.stacked.interactive() {
        out.area(target, rect);
    }
}

fn owned(l: &ChartLayout, out: &mut Out<ChartTarget>, target: ChartTarget, reach: Reach, draw: impl FnOnce(&mut Out<ChartTarget>)) {
    if l.stacked.interactive() {
        out.owned(target, reach, draw);
    } else {
        draw(out);
    }
}

pub fn marks(model: &TimeChartModel, l: &ChartLayout, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    out.clock(model.hour());
    if let Some(p) = &l.panels {
        crate::panels::marks(model, l, p, cx, out);
        return;
    }
    if let Some(r) = &l.readout {
        readout(l, r, cx, out);
        return;
    }
    if says_nothing(l) {
        let said = Nothing::of(model.spec().empty.as_ref(), false);
        nothing("time-chart", model.hour(), &said, l.body, cx, out);
        return;
    }
    if let Some(m) = &l.months {
        month_marks(model, l, m, cx, out);
        return;
    }
    let slots = declare_all(l, cx, out);
    let plot = l.plot;
    let stamps = &l.stamps;
    if let Some(text) = &l.headline {
        let y = plot.y0 - cx.styles.time_chart.rule_label_gap - text.descent;
        out.b.text(Key::of((l.stacked.ns, "headline")), Point::new(plot.x0, y.round()), text, cx.ink(cx.styles.time_chart.value_ink));
    }
    out.group(Key::of((l.stacked.ns, "g", "ticks")), stamps.ticks, |out| ticks(l, &slots.ticks, cx, out));
    out.b.set_clip(slots.clip);
    if let Some(slot) = slots.overlays {
        out.group(Key::of((l.stacked.ns, "g", "overlays")), stamps.overlays, |out| overlays(l, slot, cx, out));
    }
    match slots.times.at(l.x_origin as u64) {
        Some(time) => {
            out.b.select_slot(time);
            if let Some(h) = &l.hover {
                let x = h.at - l.x_origin;
                area(l, out, ChartTarget::Hour(h.hour), Rect::new(x, plot.y0, x + l.px_per_hour.recip(), plot.y1));
            }
            let (a, z) = (l.window.0.min(l.window_next.0), l.window.1.max(l.window_next.1));
            area(l, out, ChartTarget::Plot, Rect::new(a - l.x_origin - 1.0, plot.y0, z - l.x_origin + 1.0, plot.y1));
            out.still();
        }
        None => {
            if let Some(h) = &l.hover {
                area(l, out, ChartTarget::Hour(h.hour), Rect::new(h.px, plot.y0, h.px + 1.0, plot.y1));
            }
            area(l, out, ChartTarget::Plot, plot);
        }
    }
    out.group(Key::of((l.stacked.ns, "g", "time")), stamps.time, |out| time(l, &slots, cx, out));
    if let Some((_, at)) = l.playback {
        out.group(Key::of((l.stacked.ns, "g", "future")), stamps.playhead, |out| {
            out.still();
            let x = l.to_px(at).round();
            out.b.rect(Key::of((l.stacked.ns, "future")), Rect::new(x, plot.y0, plot.x1, plot.y1), &RectStyle::fill(cx.ink(cx.styles.time_chart.future_tint)));
        });
    }
    if let Some(words) = &l.unread {
        out.group(Key::of((l.stacked.ns, "g", "unread")), stamps.unread, |out| unread(l, words, cx, out));
    }
    let mut scratch = Scratch::default();
    let last_bucket = l.covered.saturating_sub(1) >> l.shift;
    let has_chunked = l.form != Form::Lines || l.lines.iter().any(|line| !line.sparse);
    if has_chunked {
        for &(c, _, stamp, _) in &stamps.chunks {
            if l.form == Form::Lines {
                let lo = c * l.chunk;
                if !l.lines.iter().any(|line| !line.sparse && lo <= line.tail.map_or(last_bucket, |t| t.bucket)) {
                    continue;
                }
            }
            out.group(Key::of((l.stacked.ns, "g", "chunk", c)), stamp, |out| match l.form {
                Form::Lines => {
                    let o = chunk_origin(l, c);
                    for line in painted(l) {
                        if line.sparse {
                            continue;
                        }
                        let Some(slot) = slots.line(&line.key, o) else { continue };
                        out.b.select_slot(slot);
                        line_chunk(model, l, line, c, o as f32, &mut scratch, cx, out);
                    }
                }
                Form::Stacked | Form::Share => {
                    let o = chunk_origin(l, c);
                    if let Some(time) = slots.times.at(o) {
                        stack_chunk(model, l, c, (&slots, o, time), cx, out);
                    }
                    for line in l.lines.iter().filter(|line| line.role == crate::model::Role::Ceiling && !line.sparse) {
                        let Some(slot) = slots.line(&line.key, o) else { continue };
                        out.b.select_slot(slot);
                        line_chunk(model, l, line, c, o as f32, &mut scratch, cx, out);
                    }
                }
            });
        }
    }
    let x0 = l.x_origin as u64;
    for line in painted(l).filter(|line| l.form == Form::Lines || line.role == crate::model::Role::Ceiling) {
        if line.sparse {
            let Some(slot) = slots.line(&line.key, x0) else { continue };
            let tail_slot = line.tail.and_then(|_| slots.tail(&line.key));
            out.group(Key::of((l.stacked.ns, "g", "sparse", line.key.as_str())), line.stamp, |out| {
                sparse_line(model, l, line, slot, tail_slot, out);
            });
        } else if let Some(t) = line.tail {
            let Some(tail_slot) = slots.tail(&line.key) else { continue };
            out.group(Key::of((l.stacked.ns, "g", "tail", line.key.as_str())), line.stamp, |out| {
                out.b.select_slot(tail_slot);
                match line.dash {
                    Some(dash) => out.b.dashed(line_key(l, line).child("tail"), (Point::new(0.0, t.y), Point::new(1.0, t.y)), line.width, line.colour, dash, 0.0),
                    None => out.b.line(line_key(l, line).child("tail"), (Point::new(0.0, t.y), Point::new(1.0, t.y)), line.width, line.colour),
                }
            });
        }
    }
    if l.lines.iter().any(|line| line.head.is_some() && line.tail.is_none()) {
        out.group(Key::of((l.stacked.ns, "g", "head")), stamps.head, |out| heads(l, &slots, out));
    }
    out.b.set_clip(ClipId::WIDGET);
    if !slots.rules.is_empty() {
        out.group(Key::of((l.stacked.ns, "g", "rules")), stamps.markers, |out| rules(l, &slots.rules, cx, out));
    }
    if !slots.dots.is_empty() {
        out.group(Key::of((l.stacked.ns, "g", "dots")), stamps.dots, |out| dots(l, &slots, cx, out));
    }
    out.group(Key::of((l.stacked.ns, "g", "tlabels")), stamps.tlabels, |out| tlabels(l, &slots, cx, out));
    if l.playhead.is_some() {
        out.group(Key::of((l.stacked.ns, "g", "playhead")), stamps.playhead, |out| playhead(l, cx, out));
    }
    if let Some((lane, clip)) = slots.lane {
        out.b.set_clip(clip);
        out.group(Key::of((l.stacked.ns, "g", "markers")), stamps.markers, |out| markers(l, lane, &slots.icons, cx, out));
        out.b.set_clip(ClipId::WIDGET);
    }
    if cx.styles.time_chart.show_end_labels {
        for ((e, slot), leader) in l.labels.iter().zip(&slots.labels).zip(&slots.leaders) {
            out.group(Key::of((l.stacked.ns, "g", "who", e.key.as_str())), e.who, |out| {
                if !e.value_only {
                    out.b.select_slot(*slot);
                    who_marks(e, l.stacked.ns, cx, out);
                    if l.stacked.interactive() {
                        label_targets(model, e, cx, out);
                    }
                }
                if let Some(leader) = leader {
                    lead(e, *leader, l.stacked.ns, cx, out);
                }
            });
            out.group(Key::of((l.stacked.ns, "g", "label", e.key.as_str())), e.stamp, |out| owned_label(e, *slot, l.stacked, cx, out, label_marks));
        }
    }
    if let Some(more) = l.label_more.as_ref().filter(|_| cx.styles.time_chart.show_end_labels) {
        more_marks(l, more, cx, out);
    }
    legend_entries(out, l, cx);
    if let Some(h) = &l.hover {
        out.b.set_clip(slots.clip);
        out.group(Key::of((l.stacked.ns, "g", "hover")), stamps.hover, |out| hover(l, &slots, cx, out));
        out.b.set_clip(ClipId::WIDGET);
        if let Some(chip) = h.chip.as_ref().filter(|_| l.stacked.dates()) {
            out.group(Key::of((l.stacked.ns, "g", "hover-chip")), stamps.hover, |out| {
                out.still();
                widget_core::date_chip::marks(Key::of((l.stacked.ns, "hover-chip")), chip, widget_core::date_chip::Look::Hover, cx, out);
            });
        }
    }
    semantics(model, l, out);
    if let Some(under) = &l.under {
        marks(model, under, cx, out);
    }
}

fn overlays(l: &ChartLayout, slot: Key, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    out.b.select_slot(slot);
    let label_ink = cx.ink(st.band_label_ink);
    let rule_ink = cx.ink(st.band_rule);
    let rule_w = cx.hairline();
    for (i, b) in l.bands.iter().enumerate() {
        let key = Key::of((l.stacked.ns, "band", i));
        if b.max > b.min {
            out.b.band(key.child("fill"), (plot.x0, plot.x1), BandEdges { a0: b.max, a1: b.min, b0: b.max, b1: b.min }, &BandStyle::solid(b.fill));
            out.b.line(key.child("top"), (Point::new(plot.x0, b.max), Point::new(plot.x1, b.max)), rule_w, rule_ink);
        }
        if let Some(label) = &b.label {
            let h_px = (l.y_px(b.min) - l.y_px(b.max)).abs();
            if h_px >= st.band_label_min_height {
                out.b.text(key.child("label"), Point::new((plot.x0 + st.band_label_pad_x).round(), f32::midpoint(b.min, b.max)), &centred(label), label_ink);
            }
        }
    }
    let thresh_w = cx.stroke(st.threshold_stroke);
    for (i, t) in l.thresholds.iter().enumerate() {
        let key = Key::of((l.stacked.ns, "threshold", i));
        out.b.line(key.child("rule"), (Point::new(plot.x0, t.value), Point::new(plot.x1, t.value)), thresh_w, t.colour);
        if let Some(label) = &t.label {
            let y_px = l.y_px(t.value);
            let dy = if y_px - plot.y0 < label.ascent + st.band_label_pad_y { label.ascent + st.band_label_pad_y } else { -(st.band_label_pad_y + label.descent) };
            out.b.text(key.child("label"), Point::new((plot.x1 - st.band_label_pad_x - label.width).round(), t.value), &lifted(label.clone(), dy), label_ink);
        }
    }
}

fn ticks(l: &ChartLayout, slots: &[Key], cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    for ((d, label), slot) in l.y_ticks.iter().zip(slots) {
        out.b.select_slot(*slot);
        let v = l.scale.y(d.to_f64() as f32);
        let key = tick_key(l, d);
        let zero = d.units == 0 && l.axis.lo < 0.0 && l.axis.hi > 0.0;
        if st.show_grid || zero {
            let ink = cx.ink(if zero { st.baseline } else { st.grid });
            let width = if zero { cx.stroke(scene_style::StrokeRole::Axis) } else { cx.hairline() };
            out.b.line(key.child("grid"), (Point::new(plot.x0, v), Point::new(plot.x1, v)), width, ink);
        }
        out.b.text(key.child("label"), Point::new((l.y_label_right - label.width).round(), v), &centred(label), cx.ink(st.tick_ink));
    }
}

fn time(l: &ChartLayout, slots: &Slots, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    let Some(slot) = slots.times.at(l.x_origin as u64) else { return };
    out.b.select_slot(slot);
    for g in &l.gaps {
        let k = Key::of((l.stacked.ns, "gap", g.key.as_str()));
        owned(l, out, ChartTarget::Gap(g.key.clone()), Reach::EXACT, |out| {
            out.b.hatch(k, Rect::new(g.x0 - l.x_origin, plot.y0, g.x1 - l.x_origin, plot.y1), &hatch(cx, 0.0));
            if let Some(words) = &g.label {
                out.b.text(k.child("words"), Point::new(g.x0 - l.x_origin, (plot.y0 + st.gap_label_gap + words.ascent).round()), &lifted(words.clone(), 0.0), cx.ink(st.missing_ink));
            }
        });
    }
}

fn unread(l: &ChartLayout, words: &ShapedText, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    let k = Key::of((l.stacked.ns, "unread"));
    out.b.rect(k, plot, &RectStyle::fill(cx.ink(cx.styles.missing.hatch_ground)));
    if plot.width() >= words.width + st.gap_label_gap {
        out.b.text(k.child("words"), Point::new(plot.x0 + st.gap_label_gap, (plot.y0 + st.gap_label_gap + words.ascent).round()), words, cx.ink(st.missing_ink));
    }
}

fn tlabels(l: &ChartLayout, slots: &Slots, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    for ((t, text), slot) in l.time_ticks.iter().filter(|(t, _)| l.tick_shown(t.hour)).filter_map(|(t, s)| Some((t, s.as_ref()?))).zip(&slots.tlabels) {
        out.b.select_slot(*slot);
        let ink = cx.ink(if t.major { st.major_tick_ink } else { st.tick_ink });
        let y = baseline(l.axis_band.y0, l.axis_band.height(), text);
        out.b.text(tlabel_key(l, t.hour).child("text"), Point::new(0.0, y), text, ink);
    }
}

fn markers(l: &ChartLayout, lane_slot: Key, icons: &[Key], cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let lane = l.marker_lane;
    let reach = Reach::EXACT.at_least(st.marker_icon);
    out.b.select_slot(lane_slot);
    for g in &l.marker_gaps {
        let k = Key::of((l.stacked.ns, "mgap", g.key.as_str()));
        owned(l, out, ChartTarget::MarkerGap(g.key.clone()), Reach::EXACT, |out| {
            out.b.hatch(k, Rect::new(g.x0 - l.x_origin, lane.y0, g.x1 - l.x_origin, lane.y1), &hatch(cx, 0.0));
        });
    }
    for m in l.markers.iter().filter(|m| m.icon.is_none() && !m.ruled) {
        let tick = if lane.height() >= st.marker_lane { st.marker_tick } else { st.marker_tick_small };
        let y = lane.centre().y;
        let x = m.at - l.x_origin;
        owned(l, out, ChartTarget::Marker(m.key.clone()), reach, |out| {
            let key = Key::of((l.stacked.ns, "marker", m.key.as_str()));
            out.b.line(key, (Point::new(x, y - f32::midpoint(tick, 0.0)), Point::new(x, y + f32::midpoint(tick, 0.0))), cx.stroke(scene_style::StrokeRole::Axis), m.colour);
            if let Some(count) = &m.count {
                let gap = (st.marker_icon_gap - st.marker_icon).max(0.0);
                out.b.text(key.child("count"), Point::new(x + f32::midpoint(tick, 0.0) + gap, widget_core::ctx::baseline(lane.y0, lane.height(), count)), count, cx.ink(st.marker_label_ink));
            }
        });
    }
    for (m, slot) in l.markers.iter().filter(|m| m.icon.is_some()).zip(icons) {
        let Some(icon) = &m.icon else { continue };
        out.b.select_slot(*slot);
        let h = f32::midpoint(st.marker_icon, 0.0);
        let key = Key::of((l.stacked.ns, "marker-icon", m.key.as_str()));
        owned(l, out, ChartTarget::Marker(m.key.clone()), reach, |out| {
            art_alone(out, key.child("art"), Rect::new(-h, -h, h, h), icon, cx.radius(RadiusRole::Mark), cx);
            if let Some(count) = &m.count {
                let gap = (st.marker_icon_gap - st.marker_icon).max(0.0);
                out.b.text(key.child("count"), Point::new(h + gap, widget_core::ctx::baseline(-h, h + h, count)), count, cx.ink(st.marker_label_ink));
            }
        });
    }
}

fn rules(l: &ChartLayout, slots: &[Key], cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    let reach = Reach::EXACT.at_least(st.marker_tick);
    for (m, slot) in l.markers.iter().filter(|m| m.ruled).zip(slots) {
        out.b.select_slot(*slot);
        let k = Key::of((l.stacked.ns, "marker-rule", m.key.as_str()));
        owned(l, out, ChartTarget::Marker(m.key.clone()), reach, |out| {
            for (at, &(y0, y1, ink)) in m.rule.iter().enumerate() {
                out.b.line(k.child(("rule", at)), (Point::new(0.0, y0), Point::new(0.0, y1)), st.rule_stroke, ink);
            }
            if let Some(label) = &m.label {
                out.b.text(k.child("label"), Point::new(st.rule_label_gap, (plot.y0 - st.rule_label_gap - label.descent).round()), label, m.ink);
            }
        });
    }
}

fn sample_x(e: &EndLabel, cx: &Ctx<'_>) -> f32 {
    if e.art.is_some() { cx.styles.time_chart.end_label_art * (1 + e.flags.len()) as f32 } else { (cx.styles.legend.swatch + cx.styles.legend.swatch_gap) * e.swatches() as f32 }
}

fn label_x(e: &EndLabel, cx: &Ctx<'_>) -> (f32, f32) {
    let st = &cx.styles.time_chart;
    let art = sample_x(e, cx) + if e.sample.is_some() { st.end_label_sample + st.end_label_inner_gap } else { 0.0 };
    (art, art + e.name.as_ref().map_or(0.0, |n| n.width + st.end_label_inner_gap))
}

fn label_baseline(e: &EndLabel, cx: &Ctx<'_>) -> f32 {
    let height = cx.styles.time_chart.end_label_height;
    baseline(-f32::midpoint(height, 0.0), height, e.name.as_ref().unwrap_or(&e.value))
}

pub(crate) fn more_marks(l: &ChartLayout, more: &crate::layout::LabelMore, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    out.group(Key::of((l.stacked.ns, "g", "label-more")), more.stamp, |out| {
        out.still();
        out.owned(ChartTarget::LabelMore, label_reach(cx), |out| {
            out.b.text(Key::of((l.stacked.ns, "label-more")), Point::new(more.rect.x0.round(), baseline(more.rect.y0, more.rect.height(), &more.text)), &more.text, cx.ink(cx.styles.legend.ink));
        });
    });
}

fn label_reach(cx: &Ctx<'_>) -> Reach {
    Reach::EXACT.at_least(cx.styles.time_chart.end_label_height)
}

fn owned_label(e: &EndLabel, slot: Key, plot: Plot, cx: &Ctx<'_>, out: &mut Out<ChartTarget>, marks: impl Fn(&EndLabel, &'static str, &Ctx<'_>, &mut Out<ChartTarget>)) {
    out.b.select_slot(slot);
    if plot.interactive() {
        out.owned(ChartTarget::Label(e.key.clone()), label_reach(cx), |out| marks(e, plot.ns, cx, out));
    } else {
        marks(e, plot.ns, cx, out);
    }
}

fn label_targets(model: &TimeChartModel, e: &EndLabel, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let height = st.end_label_height;
    let step = if e.art.is_some() { st.end_label_art } else { cx.styles.legend.swatch + cx.styles.legend.swatch_gap };
    let area = |x, w| Rect::from_size(x, f32::midpoint(-height, 0.0), w, height);
    if e.with.is_empty() {
        out.area(ChartTarget::Label(e.key.clone()), area(0.0, label_x(e, cx).1));
        return;
    }
    let font = cx.ty(if e.strong { st.end_label_focus_font } else { st.end_label_font });
    let mut x = label_x(e, cx).0;
    for (i, key) in std::iter::once(&e.key).chain(&e.with).enumerate() {
        let target = ChartTarget::Label(key.clone());
        out.area(target.clone(), area(i as f32 * step, step));
        if e.name.is_some() {
            let width = cx.text.width(&crate::layout::name_of(model.name(key)).drawn, &font);
            out.area(target, area(x, width));
            x += width + cx.text.width(" · ", &font);
        }
    }
}

fn who_marks(e: &EndLabel, ns: &'static str, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let b = &cx.styles.bars;
    let h = cx.styles.time_chart.end_label_height;
    let k = Key::of((ns, "label-marks", e.key.as_str()));
    if let Some(first) = &e.art {
        for (n, a) in std::iter::once(first).chain(&e.flags).enumerate() {
            let r = Rect::from_size(cx.styles.time_chart.end_label_art * n as f32, (-f32::midpoint(b.flag_h, 0.0)).round(), b.flag_w, b.flag_h);
            let key = if n == 0 { k.child("art") } else { k.child(("art", n)) };
            if !a.is_flag() {
                let icon = Rect::from_size(r.x0, (-f32::midpoint(h, 0.0)).round(), b.flag_w, h);
                widget_core::art::trimmed_icon(out, key, icon, a, e.opacity, cx);
            } else if e.opacity < 1.0 {
                widget_core::art::art_toned(out, key, r, a, widget_core::art::flag_radius(cx), widget_core::flag::Tone { grey: 0.0, opacity: e.opacity }, cx);
            } else if e.name.is_some() {
                flag(out, key, r, a, cx);
            } else {
                flag_alone(out, key, r, a, cx);
            }
        }
    } else {
        let sw = cx.styles.legend.swatch;
        for (n, colour) in std::iter::once(e.colour).chain(e.also.iter().copied()).enumerate().take(e.swatches()) {
            let x = (sw + cx.styles.legend.swatch_gap) * n as f32;
            out.b.rect(k.child(("swatch", n)), Rect::from_size(x, (-f32::midpoint(sw, 0.0)).round(), sw, sw), &RectStyle::fill(faded(colour, e.opacity)).radius(cx.radius(RadiusRole::Mark)));
        }
    }
    if let Some(sample) = e.sample {
        let x = sample_x(e, cx);
        let ends = (Point::new(x, 0.0), Point::new(x + cx.styles.time_chart.end_label_sample, 0.0));
        let width = cx.stroke(cx.styles.time_chart.series_stroke);
        match sample {
            crate::layout::Sample::Solid => out.b.line(k.child("sample"), ends, width, faded(e.colour, e.opacity)),
            crate::layout::Sample::Dashed(dash) => out.b.dashed(k.child("sample"), ends, width, faded(e.colour, e.opacity), dash, 0.0),
        }
    }
    if let Some(n) = &e.name {
        out.b.text(k.child("name"), Point::new(label_x(e, cx).0.round(), label_baseline(e, cx)), n, faded(cx.ink(cx.styles.time_chart.name_ink), e.opacity));
    }
}

fn faded(colour: Color, opacity: f32) -> Color {
    colour.with_alpha(opacity * f32::from(colour.a()) / f32::from(u8::MAX))
}

fn lead(e: &EndLabel, slot: Key, ns: &'static str, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    let inset = if e.colour_leader() { 0.0 } else { st.leader_inset };
    let reach = (st.end_label_offset - inset - st.leader_gap).max(0.0);
    let bend = reach * st.leader_bend_ratio;
    let ink = if e.colour_leader() { faded(e.colour, e.opacity) } else { cx.ink(st.leader_line) };
    out.b.select_slot(slot);
    let k = Key::of((ns, "leader-marks", e.key.as_str()));
    let (start, out_of, into, end) = (Point::new(0.0, 0.0), Point::new(bend, 0.0), Point::new(reach - bend, 1.0), Point::new(reach, 1.0));
    if e.value_only && let Some(crate::layout::Sample::Dashed(dash)) = e.sample {
        out.b.dashed(k.child("across"), (start, end), cx.hairline(), ink, dash, 0.0);
        return;
    }
    out.b.line(k.child("out"), (start, out_of), cx.hairline(), ink);
    out.b.line(k.child("across"), (out_of, into), cx.hairline(), ink);
    out.b.line(k.child("in"), (into, end), cx.hairline(), ink);
}

fn label_marks(e: &EndLabel, ns: &'static str, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let k = Key::of((ns, "label-marks", e.key.as_str()));
    let x = if e.value_only { 0.0 } else { label_x(e, cx).1 };
    out.b.text(k.child("value"), Point::new(x.round(), label_baseline(e, cx)), &e.value, faded(e.value_ink, e.opacity));
}

fn legend_entries(out: &mut Out<ChartTarget>, l: &ChartLayout, cx: &Ctx<'_>) {
    let Some((rect, entries, placed)) = &l.legend else { return };
    let key = Key::of((l.stacked.ns, "legend"));
    out.group(Key::of((l.stacked.ns, "g", "legend")), l.stamps.legend, |out| {
        out.still();
        if l.readings.is_empty() {
            legend_at(out, key, *rect, entries, None, l.placed, cx);
        }
        for (i, ((target, r), entry)) in placed.iter().zip(entries).enumerate() {
            if let (Some(reading), Some(art)) = (l.readings.get(i), &entry.art) {
                let k = key.child(i);
                let st = &cx.styles.time_chart;
                let edge = cx.styles.table.media_art_w.min(r.height());
                let icon = Rect::from_size(r.x0, (r.centre().y - f32::midpoint(edge, 0.0)).round(), edge, edge);
                widget_core::art::trimmed_icon(out, k.child("icon"), icon, art, if entry.hidden { st.dim_opacity } else { 1.0 }, cx);
                let x = icon.x1 + cx.styles.legend.swatch_gap;
                let top = r.y0 + f32::midpoint(st.plot_pad_top, 0.0);
                let h = cx.ty(scene_style::TypeRole::BodyStrong).line_height;
                let muted = cx.ink(cx.styles.legend.hidden_ink);
                let ink = widget_core::ctx::readable_on(cx.ink(scene_style::ColourRole::GlassPanelFlat), entry.colour, cx.ink(st.name_ink));
                text_at(out, k.child("name"), &reading.name, x, (top, h), if entry.hidden { muted } else { cx.ink(st.name_ink) });
                text_at(out, k.child("value"), &reading.value, x, (top + h, cx.ty(scene_style::TypeRole::FigureTotal).line_height), if entry.hidden { muted } else { ink });
                if entry.hidden {
                    strike(out, k.child("strike"), (x, x + reading.name.width), (top, h), muted, cx);
                }
                if i > 0 {
                    let split = (r.x0 - cx.styles.legend.entry_gap).round();
                    out.b.line(k.child("divider"), (Point::new(split, icon.y0), Point::new(split, icon.y1)), cx.hairline(), cx.ink(cx.styles.table.divider));
                }
            }
            out.area(target.clone(), *r);
            if let Some(id) = &entry.id {
                out.node(widget_core::legend_toggle::node(key.child(("toggle", &**id)), *r, &widget_core::legend_toggle::spoken(entry), id, entry.hidden));
            }
        }
    });
}

fn playhead(l: &ChartLayout, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    out.still();
    match l.playback {
        Some((_, at)) => {
            let x = l.to_px(at).round();
            out.b.line(Key::of((l.stacked.ns, "playhead")).child("rule"), (Point::new(x, l.plot.y0), Point::new(x, l.axis_band.y0)), st.playback_stroke, cx.ink(st.playback_rule));
        }
        None => {
            let x = l.plot.x1;
            out.b.line(Key::of((l.stacked.ns, "playhead")).child("rule"), (Point::new(x, l.plot.y0), Point::new(x, l.axis_band.y0)), cx.hairline(), cx.ink(st.playhead_rule));
        }
    }
    if l.stacked.dates() && let Some(chip) = l.playhead_chip(cx) {
        widget_core::date_chip::marks(Key::of((l.stacked.ns, "playhead-chip")), chip, widget_core::date_chip::Look::Playhead, cx, out);
    }
}

fn painted(l: &ChartLayout) -> impl Iterator<Item = &crate::layout::LinePlace> {
    l.lines.iter().filter(|line| !line.top).chain(l.lines.iter().filter(|line| line.top))
}

fn heads(l: &ChartLayout, slots: &Slots, out: &mut Out<ChartTarget>) {
    let o = chunk_origin(l, l.visible.1);
    for line in painted(l) {
        if line.tail.is_some() {
            continue;
        }
        let Some(h) = line.head else { continue };
        let Some(slot) = slots.line(&line.key, o) else { continue };
        out.b.select_slot(slot);
        let local = |p: Point| Point::new(p.x - o as f32, p.y);
        let ends = Tween::new((local(h.from), local(h.now)), (local(h.from), local(h.next)));
        match line.dash {
            Some(dash) => out.b.dashed(line_key(l, line).child("lead"), ends, line.width, line.colour, dash, o as f32),
            None => out.b.line(line_key(l, line).child("lead"), ends, line.width, line.colour),
        }
    }
}

fn dots(l: &ChartLayout, slots: &Slots, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    if !st.show_end_dots {
        return;
    }
    let mut dots = slots.dots.iter();
    for line in &l.lines {
        if line.head.is_none() {
            continue;
        }
        let Some(dot) = dots.next() else { break };
        out.b.select_slot(*dot);
        let r = st.end_dot_radius + f32::midpoint(st.end_dot_ring, 0.0);
        out.b.rect(Key::of((l.stacked.ns, "dot", line.key.as_str())).child("dot"), Rect::new(-r, -r, r, r), &RectStyle::fill(line.colour).radius(r).stroke(st.end_dot_ring, cx.ink(st.mark_ring)));
    }
}

fn hover(l: &ChartLayout, slots: &Slots, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let (Some(h), Some(cross)) = (&l.hover, slots.cross) else { return };
    let st = &cx.styles.time_chart;
    let plot = l.plot;
    out.b.select_slot(cross);
    out.b.line(Key::of((l.stacked.ns, "crosshair")).child("rule"), (Point::new(0.0, plot.y0), Point::new(0.0, plot.y1)), cx.hairline(), cx.ink(st.crosshair));
    for (d, slot) in h.dots.iter().zip(&slots.halos) {
        out.b.select_slot(*slot);
        let r = st.hover_halo + f32::midpoint(st.end_dot_ring, 0.0);
        out.b.rect(Key::of((l.stacked.ns, "halo", d.key.as_str())).child("dot"), Rect::new(-r, -r, r, r), &RectStyle::fill(d.colour).radius(r).stroke(st.end_dot_ring, cx.ink(st.mark_ring)));
    }
}

fn line_key(l: &ChartLayout, line: &LinePlace) -> Key {
    Key::of((l.stacked.ns, "line", line.key.as_str()))
}

#[derive(Default)]
struct Scratch {
    buf: Vec<Summary>,
    pieces: Vec<crate::layout::Piece>,
}

fn piece_shown(sum: &Summary) -> Option<Shown> {
    sum.has_value().then_some(Shown::Exact)
}

fn darkened(model: &TimeChartModel, lo: u64, hi: u64, sum: Summary) -> Summary {
    match model.darkness_over(lo, hi) {
        (false, _) => sum,
        (true, true) => Summary { flags: flag::MISSING | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..Summary::EMPTY },
        (true, false) => Summary { flags: sum.flags | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..sum },
    }
}

fn holds(l: &ChartLayout, lo: u64, hi: u64) -> bool {
    l.hold.0 <= lo && hi <= l.hold.1
}

fn line_pieces(model: &TimeChartModel, h: Trace<'_>, l: &ChartLayout, chunk: u64, o: f32, cap: Option<u64>, scratch: &mut Scratch) -> Option<(Option<(Point, bool)>, bool)> {
    let (s, c) = (l.shift, l.chunk);
    let head = l.covered.saturating_sub(1);
    let last = head >> s;
    let limit = cap.map_or(last, |b| b.min(last));
    let lo = chunk * c;
    if lo > limit {
        return None;
    }
    let hi = ((chunk + 1) * c - 1).min(limit);
    let from = lo.saturating_sub(1);
    let ahead = (hi + 1).min(last);
    let Scratch { buf, pieces } = scratch;
    pieces.clear();
    h.buckets(s, from, usize::try_from(ahead - from + 1).unwrap_or_default(), buf);
    let mut raw = Raw::new(h, from << s, ((ahead + 1) << s).min(l.covered));
    let headf = head as f32;
    let mut prev: Option<(Point, bool)> = None;
    if lo > 0 {
        split(&mut raw, s, from, buf[0], headf, pieces);
        prev = pieces.last().map(|p| (p, darkened(model, p.lo, p.hi, p.sum))).filter(|(_, sum)| sum.has_value() && !sum.breaks_after()).map(|(p, sum)| (Point::new(p.x - o, sum.last), holds(l, p.lo, p.hi)));
        pieces.clear();
    }
    for b in lo..=hi {
        split(&mut raw, s, b, buf[usize::try_from(b - from).unwrap_or_default()], headf, pieces);
    }
    for p in pieces.iter_mut() {
        p.x -= o;
        p.sum = darkened(model, p.lo, p.hi, p.sum);
    }
    let onward = if cap.is_some_and(|b| hi == b) {
        true
    } else {
        hi < last && {
            let nb = darkened(model, ahead << s, (ahead + 1) << s, buf[usize::try_from(ahead - from).unwrap_or_default()]);
            nb.has_value() && !nb.breaks_before()
        }
    };
    Some((prev, onward))
}

#[expect(clippy::too_many_arguments, reason = "a chunk line is drawn from the layout, its line, its chunk, the origin its records are relative to and the step's scratch buffers")]
fn line_chunk(model: &TimeChartModel, l: &ChartLayout, line: &LinePlace, chunk: u64, o: f32, scratch: &mut Scratch, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let Some(trace) = model.trace(&line.key).map(|t| t.scaled(l.scale)) else { return };
    let Some((mut prev, onward)) = line_pieces(model, trace, l, chunk, o, line.tail.map(|t| t.bucket), scratch) else { return };
    let step = l.step;
    let area = line.area.then(|| line.colour.with_alpha(cx.styles.time_chart.focus_area_top_opacity * f32::from(line.colour.a()) / f32::from(u8::MAX)));
    let gk = line_key(l, line).child(("chunk", chunk));
    out.b.join(gk);
    let mut n = 0u32;
    let pieces = &scratch.pieces;
    let mut run: Option<(Point, f32, Color)> = None;
    let mut lone: Option<(Point, Color)> = None;
    let merge = sub_pixel(l, line);
    for p in pieces.iter() {
        let (sum, x) = (p.sum, p.x);
        if !sum.has_value() {
            flush(out, &mut run, line, gk, &mut n, o);
            dot(out, &mut lone, line, gk, &mut n, o);
            prev = None;
            continue;
        }
        let ink = line.colour;
        let inside = holds(l, p.lo, p.hi);
        let tol = if inside { merge } else { 0.0 };
        let held = prev.filter(|&(_, kept)| kept && !sum.breaks_before()).map(|(p, _)| p.y);
        let snap = |v: f32| held.filter(|y| (v - y).abs() <= tol).unwrap_or(v);
        let (lo, hi) = (snap(sum.drawn_min()), snap(sum.drawn_max()));
        let flat = hi - lo <= tol;
        let (lo, hi, first, last) = if flat { (snap(sum.first), snap(sum.first), snap(sum.first), snap(sum.first)) } else { (lo, hi, snap(sum.first), snap(sum.last)) };
        match prev.filter(|_| !sum.breaks_before()) {
            Some((p, _)) => {
                lone = None;
                if let Some(fill) = area {
                    let paint = if step {
                        AreaPaint::Gradient { top: fill, bottom: Color::TRANSPARENT, y_top: p.y, y_bottom: f32::midpoint(p.y, 0.0) }
                    } else {
                        AreaPaint::Solid(fill)
                    };
                    out.b.tiled_area(next(gk, &mut n), Area { x0: p.x, x1: x, top0: p.y, top1: if step { p.y } else { first }, bottom: 0.0 }, &paint);
                }
                if run.is_some_and(|r| r.2 != ink) {
                    flush(out, &mut run, line, gk, &mut n, o);
                }
                if flat && p.y == first {
                    run = Some(run.map_or((p, x, ink), |(a, _, c)| (a, x, c)));
                } else {
                    flush(out, &mut run, line, gk, &mut n, o);
                    if step {
                        seg(out, next(gk, &mut n), p, Point::new(x, p.y), line, ink, o);
                        seg(out, next(gk, &mut n), Point::new(x, p.y), Point::new(x, first), line, ink, o);
                    } else {
                        seg(out, next(gk, &mut n), p, Point::new(x, first), line, ink, o);
                    }
                }
            }
            None => {
                flush(out, &mut run, line, gk, &mut n, o);
                dot(out, &mut lone, line, gk, &mut n, o);
                lone = Some((Point::new(x, first), ink));
            }
        }
        if !flat {
            flush(out, &mut run, line, gk, &mut n, o);
            seg(out, next(gk, &mut n), Point::new(x, lo), Point::new(x, hi), line, ink, o);
            lone = None;
        }
        prev = if sum.breaks_after() { None } else { Some((Point::new(x, last), inside)) };
        if prev.is_none() {
            flush(out, &mut run, line, gk, &mut n, o);
            dot(out, &mut lone, line, gk, &mut n, o);
        }
    }
    flush(out, &mut run, line, gk, &mut n, o);
    if !(prev.is_some() && onward) {
        dot(out, &mut lone, line, gk, &mut n, o);
    }
    out.b.end_join();
}

fn sub_pixel(l: &ChartLayout, line: &LinePlace) -> f32 {
    crate::layout::merge_tolerance(&l.domain, l.plot, line.width)
}

fn dot(out: &mut Out<ChartTarget>, lone: &mut Option<(Point, Color)>, line: &LinePlace, group: Key, n: &mut u32, o: f32) {
    if let Some((p, ink)) = lone.take() {
        seg(out, next(group, n), p, p, line, ink, o);
    }
}

fn next(group: Key, n: &mut u32) -> Key {
    *n += 1;
    group.child(*n)
}

fn seg(out: &mut Out<ChartTarget>, key: Key, a: Point, b: Point, line: &LinePlace, ink: Color, o: f32) {
    match line.dash {
        Some(dash) => out.b.dashed(key, (a, b), line.width, ink, dash, o),
        None => out.b.line(key, (a, b), line.width, ink),
    }
}

fn flush(out: &mut Out<ChartTarget>, run: &mut Option<(Point, f32, Color)>, line: &LinePlace, group: Key, n: &mut u32, o: f32) {
    if let Some((a, x, ink)) = run.take() {
        seg(out, next(group, n), a, Point::new(x, a.y), line, ink, o);
    }
}

fn sparse_line(model: &TimeChartModel, l: &ChartLayout, line: &LinePlace, slot: Key, tail_slot: Option<Key>, out: &mut Out<ChartTarget>) {
    use widget_core::model::series::Reading;
    let Some(trace) = model.trace(&line.key).map(|t| t.scaled(l.scale)) else { return };
    let covered = l.covered;
    if covered == 0 {
        return;
    }
    let gaps = crate::facts::lit_gaps(model);
    let gk = line_key(l, line).child("sparse");
    out.b.select_slot(slot);
    out.b.join(gk);
    struct Drawer<'a> {
        line: &'a LinePlace,
        gk: Key,
        o: f32,
        step: bool,
        tol: f32,
        hold: (u64, u64),
        covered: u64,
        has_tail: bool,
        n: u32,
        run: Option<(Point, f32, Color)>,
        lone: Option<(Point, Color)>,
        prev: Option<(Point, Color, u64, bool)>,
        tail_drawn: Option<(f32, Color)>,
    }
    impl Drawer<'_> {
        fn break_run(&mut self, out: &mut Out<ChartTarget>) {
            flush(out, &mut self.run, self.line, self.gk, &mut self.n, self.o);
            dot(out, &mut self.lone, self.line, self.gk, &mut self.n, self.o);
            self.prev = None;
        }
        fn emit_lit(&mut self, ra: u64, rz: u64, v: f32, ink: Color, out: &mut Out<ChartTarget>) {
            let inside = self.hold.0 <= ra && rz <= self.hold.1;
            let v = self.prev.filter(|(p, c, pz, kept)| *kept && inside && *pz == ra && *c == ink && (p.y - v).abs() <= self.tol).map_or(v, |(p, ..)| p.y);
            let is_tail = rz == self.covered && self.has_tail;
            let xa = ra as f32 - self.o;
            let xz = (rz - 1) as f32 - self.o;
            match self.prev.filter(|(_, _, pz, _)| *pz == ra) {
                Some((p, pink, ..)) => {
                    self.lone = None;
                    if self.step {
                        if p.y == v && pink == ink {
                            if is_tail {
                                if xa > p.x {
                                    self.run = Some(self.run.map_or((p, xa, pink), |(a, _, c)| (a, xa, c)));
                                }
                                flush(out, &mut self.run, self.line, self.gk, &mut self.n, self.o);
                                self.tail_drawn = Some((v, ink));
                                self.prev = None;
                            } else {
                                if xz > p.x {
                                    self.run = Some(self.run.map_or((p, xz, pink), |(a, _, c)| (a, xz, c)));
                                }
                                self.prev = Some((Point::new(xz, v), ink, rz, inside));
                            }
                        } else {
                            if xa > p.x {
                                self.run = Some(self.run.map_or((p, xa, pink), |(a, _, c)| (a, xa, c)));
                            }
                            flush(out, &mut self.run, self.line, self.gk, &mut self.n, self.o);
                            if p.y != v {
                                seg(out, next(self.gk, &mut self.n), Point::new(xa, p.y), Point::new(xa, v), self.line, ink, self.o);
                            }
                            if is_tail {
                                self.tail_drawn = Some((v, ink));
                                self.prev = None;
                            } else {
                                if xz > xa {
                                    self.run = Some((Point::new(xa, v), xz, ink));
                                }
                                self.prev = Some((Point::new(xz, v), ink, rz, inside));
                            }
                        }
                    } else if p.y == v && pink == ink {
                        if is_tail {
                            if xa > p.x {
                                self.run = Some(self.run.map_or((p, xa, pink), |(a, _, c)| (a, xa, c)));
                            }
                            flush(out, &mut self.run, self.line, self.gk, &mut self.n, self.o);
                            self.tail_drawn = Some((v, ink));
                            self.prev = None;
                        } else {
                            if xz > p.x {
                                self.run = Some(self.run.map_or((p, xz, pink), |(a, _, c)| (a, xz, c)));
                            }
                            self.prev = Some((Point::new(xz, v), ink, rz, inside));
                        }
                    } else {
                        flush(out, &mut self.run, self.line, self.gk, &mut self.n, self.o);
                        seg(out, next(self.gk, &mut self.n), p, Point::new(xa, v), self.line, ink, self.o);
                        if is_tail {
                            self.tail_drawn = Some((v, ink));
                            self.prev = None;
                        } else {
                            if xz > xa {
                                self.run = Some((Point::new(xa, v), xz, ink));
                            }
                            self.prev = Some((Point::new(xz, v), ink, rz, inside));
                        }
                    }
                }
                None => {
                    flush(out, &mut self.run, self.line, self.gk, &mut self.n, self.o);
                    dot(out, &mut self.lone, self.line, self.gk, &mut self.n, self.o);
                    if is_tail && ra + 1 < rz {
                        self.tail_drawn = Some((v, ink));
                        self.prev = None;
                    } else {
                        if xz > xa {
                            self.run = Some((Point::new(xa, v), xz, ink));
                        } else {
                            self.lone = Some((Point::new(xa, v), ink));
                        }
                        self.prev = Some((Point::new(xz, v), ink, rz, inside));
                    }
                }
            }
        }
    }
    let mut drawer = Drawer {
        line,
        gk,
        o: l.x_origin,
        step: l.step,
        tol: sub_pixel(l, line),
        hold: l.hold,
        covered,
        has_tail: line.tail.is_some() && tail_slot.is_some(),
        n: 0,
        run: None,
        lone: None,
        prev: None,
        tail_drawn: None,
    };

    trace.runs(0, covered, |a, z, reading| {
        if a >= z {
            return;
        }
        let Some(Reading::Value { .. }) = reading else {
            drawer.break_run(out);
            return;
        };
        let Some(v) = reading.and_then(Reading::drawn).and_then(|v| trace.scale.point(v)) else {
            drawer.break_run(out);
            return;
        };
        let ink = line.colour;
        let mut cur = a;
        for &(ga, gz) in &gaps {
            if gz <= cur {
                continue;
            }
            if ga >= z {
                break;
            }
            if ga > cur {
                drawer.emit_lit(cur, ga, v, ink, out);
            }
            drawer.break_run(out);
            cur = gz;
            if cur >= z {
                return;
            }
        }
        if cur < z {
            drawer.emit_lit(cur, z, v, ink, out);
        }
    });
    flush(out, &mut drawer.run, line, gk, &mut drawer.n, drawer.o);
    if drawer.tail_drawn.is_none() {
        dot(out, &mut drawer.lone, line, gk, &mut drawer.n, drawer.o);
    }
    out.b.end_join();
    if let (Some((v, ink)), Some(ts)) = (drawer.tail_drawn, tail_slot) {
        out.b.select_slot(ts);
        out.b.line(line_key(l, line).child("tail"), (Point::new(0.0, v), Point::new(1.0, v)), line.width, ink);
    }
}

fn columns(raws: &mut [Raw<'_>], shift: u32, b: u64, sums: &[Summary], share: bool, out: &mut Vec<(u64, u64)>, cols: &mut Vec<Summary>) {
    if sums.iter().all(Summary::is_empty) {
        return;
    }
    let floor = raws.iter().map(|r| r.floor(b, shift)).max().unwrap_or(0);
    if shift == 0 || shift <= floor || !sums.iter().any(|s| uneven(s, share)) {
        out.push((b << shift, (b + 1) << shift));
        cols.extend_from_slice(sums);
        return;
    }
    let k = shift - 1;
    let n = 1u64 << k;
    let start = b << shift;
    let left: Vec<Summary> = raws.iter_mut().map(|r| r.sum(start, n)).collect();
    let right: Vec<Summary> = raws.iter_mut().map(|r| r.sum(start + n, n)).collect();
    columns(raws, k, b << 1, &left, share, out, cols);
    columns(raws, k, (b << 1) + 1, &right, share, out, cols);
}

fn shown_of(c: Composition, share: bool) -> Shown {
    match c {
        Composition::Exact => Shown::Exact,
        Composition::Partial if !share => Shown::Exact,
        Composition::Dark | Composition::Missing => Shown::Missing,
        Composition::Partial | Composition::Negative | Composition::ZeroTotal => Shown::Withheld,
    }
}

fn column_shown(col: &[Summary], share: bool, known: bool) -> Option<Shown> {
    composition(col, share, known).map(|c| shown_of(c, share))
}

struct Columns {
    indices: Vec<usize>,
    spans: Vec<(u64, u64)>,
    cols: Vec<Summary>,
    known: Vec<bool>,
    own: std::ops::Range<usize>,
}

fn stacked_lines(model: &TimeChartModel) -> Vec<(usize, Trace<'_>)> {
    model
        .visible_keys()
        .enumerate()
        .filter(|(_, k)| model.role(k) != crate::model::Role::Ceiling)
        .filter_map(|(i, k)| Some((i, model.trace(k)?)))
        .collect()
}

fn stack_columns(model: &TimeChartModel, l: &ChartLayout, chunk: u64, neighbours: bool) -> Option<Columns> {
    let (s, c) = (l.shift, l.chunk);
    let last = l.covered.saturating_sub(1) >> s;
    let stacked = stacked_lines(model);
    if stacked.is_empty() {
        return None;
    }
    let indices: Vec<usize> = stacked.iter().map(|(i, _)| *i).collect();
    let lines: Vec<Trace<'_>> = stacked.iter().map(|(_, t)| *t).collect();
    let share = l.form == Form::Share;
    let lo = chunk * c;
    if lo > last {
        return None;
    }
    let hi = ((chunk + 1) * c - 1).min(last);
    let n = usize::try_from(hi - lo + 1).unwrap_or_default();
    let mut sums: Vec<Vec<Summary>> = vec![Vec::new(); lines.len()];
    for (line, col) in lines.iter().zip(sums.iter_mut()) {
        line.buckets(s, lo, n, col);
    }
    let mut raws: Vec<Raw<'_>> = lines.iter().map(|&line| Raw::new(line, lo << s, ((hi + 1) << s).min(l.covered))).collect();
    let mut spans: Vec<(u64, u64)> = Vec::new();
    let mut cols: Vec<Summary> = Vec::new();
    let behind = neighbours.then(|| lo.checked_sub(1).and_then(|b| edge(model, l, b, false))).flatten();
    if let Some((span, col)) = behind {
        spans.push(span);
        cols.extend(col);
    }
    let start = spans.len();
    let mut at: Vec<Summary> = Vec::with_capacity(lines.len());
    for k in 0..n {
        at.clear();
        at.extend(sums.iter().map(|col| col[k]));
        columns(&mut raws, s, lo + k as u64, &at, share, &mut spans, &mut cols);
    }
    let own = start..spans.len();
    if let Some((span, col)) = (neighbours && hi < last).then(|| edge(model, l, hi + 1, true)).flatten() {
        spans.push(span);
        cols.extend(col);
    }
    let known = spans.iter().map(|&span| known_over(model, span)).collect();
    Some(Columns { indices, spans, cols, known, own })
}

fn edge(model: &TimeChartModel, l: &ChartLayout, b: u64, first: bool) -> Option<((u64, u64), Vec<Summary>)> {
    let s = l.shift;
    let lines: Vec<Trace<'_>> = stacked_lines(model).into_iter().map(|(_, t)| t).collect();
    let width = lines.len();
    if width == 0 {
        return None;
    }
    let at: Vec<Summary> = lines.iter().map(|line| line.bucket(s, b)).collect();
    let mut raws: Vec<Raw<'_>> = lines.iter().map(|&line| Raw::new(line, b << s, ((b + 1) << s).min(l.covered))).collect();
    let (mut spans, mut cols) = (Vec::new(), Vec::new());
    columns(&mut raws, s, b, &at, l.form == Form::Share, &mut spans, &mut cols);
    let p = if first { 0 } else { spans.len().checked_sub(1)? };
    let span = *spans.get(p)?;
    Some((span, cols[p * width..(p + 1) * width].to_vec()))
}

pub fn seam(model: &TimeChartModel, l: &ChartLayout, chunk: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    if l.form == Form::Lines || l.step {
        return 0;
    }
    let (s, c) = (l.shift, l.chunk);
    let last = l.covered.saturating_sub(1) >> s;
    let lo = chunk * c;
    if lo > last {
        return 0;
    }
    let hi = ((chunk + 1) * c - 1).min(last);
    let share = l.form == Form::Share;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut at: Vec<Option<Knot>> = Vec::new();
    if let Some((span, col)) = lo.checked_sub(1).and_then(|b| edge(model, l, b, false)) {
        let exact = knots(&col, share, known_over(model, span), &mut at).map(|c| shown_of(c, share)) == Some(Shown::Exact);
        (span, exact).hash(&mut h);
        for k in at.drain(..) {
            k.map(|k| (k.bottom.to_bits(), k.top.to_bits(), k.up)).hash(&mut h);
        }
    }
    if let Some((span, col)) = (hi < last).then(|| edge(model, l, hi + 1, true)).flatten() {
        let exact = knots(&col, share, known_over(model, span), &mut at).map(|c| shown_of(c, share)) == Some(Shown::Exact);
        (span.0, exact).hash(&mut h);
        for k in at.drain(..) {
            k.map(|k| k.up).hash(&mut h);
        }
    }
    h.finish()
}

#[derive(Clone, Copy, PartialEq)]
struct Knot {
    bottom: f32,
    top: f32,
    up: bool,
}

fn knots(col: &[Summary], share: bool, known: bool, out: &mut Vec<Option<Knot>>) -> Option<Composition> {
    let made = composition(col, share, known);
    let gap = made.map(|c| shown_of(c, share)) != Some(Shown::Exact);
    let total: f64 = if share { col.iter().filter_map(ending).map(f64::from).sum() } else { 1.0 };
    let (mut up, mut down) = (0.0f64, 0.0f64);
    for sum in col {
        let v = if gap || total <= 0.0 { None } else { ending(sum).map(|v| if share { f64::from(v) / total } else { f64::from(v) }) };
        out.push(v.map(|v| {
            let (bottom, top) = if v >= 0.0 { (up, up + v) } else { (down + v, down) };
            if v >= 0.0 { up += v } else { down += v }
            Knot { bottom: bottom as f32, top: top as f32, up: v >= 0.0 }
        }));
    }
    made
}

type Span = (f32, f32, BandEdges);

fn flat(x0: f32, x1: f32, k: &Knot) -> Option<Span> {
    (x1 > x0 && k.top > k.bottom).then_some((x0, x1, BandEdges { a0: k.top, a1: k.bottom, b0: k.top, b1: k.bottom }))
}

fn stack_chunk(model: &TimeChartModel, l: &ChartLayout, chunk: u64, (slots, origin, time): (&Slots, u64, Key), cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let o = origin as f32;
    let st = &cx.styles.time_chart;
    let share = l.form == Form::Share;
    let linear = !l.step;
    let Some(Columns { indices, spans, cols, known, own }) = stack_columns(model, l, chunk, linear) else { return };
    let gk = Key::of((l.stacked.ns, "stack")).child(("chunk", chunk));
    let mut keys = 0u32;
    let width = indices.len();
    let mut layers: Vec<Vec<(f32, f32, BandEdges)>> = vec![Vec::new(); width];
    let mut at: Vec<Option<Knot>> = Vec::with_capacity(cols.len());
    let mut cells: Vec<(f32, f32, bool)> = Vec::with_capacity(spans.len());
    let mut unknown: Vec<(f32, f32, bool)> = Vec::new();
    for (p, &(a, z)) in spans.iter().enumerate() {
        let x0 = a as f32 - o;
        let x1 = z.min(l.covered) as f32 - o;
        let made = knots(&cols[p * width..(p + 1) * width], share, known[p], &mut at);
        let shown = made.map(|c| shown_of(c, share));
        cells.push((x0, x1, shown == Some(Shown::Exact)));
        if own.contains(&p) && matches!(shown, Some(Shown::Missing | Shown::Withheld)) {
            let dark = made == Some(Composition::Dark);
            match unknown.last_mut() {
                Some(u) if u.1 == x0 && u.2 == dark => u.1 = x1,
                _ => unknown.push((x0, x1, dark)),
            }
        }
    }
    let knot = |p: usize, i: usize| at.get(p * width + i).copied().flatten();
    let joined = |p: usize| {
        let (Some(a), Some(b)) = (cells.get(p), cells.get(p + 1)) else { return false };
        a.2 && b.2 && a.1 == b.0 && (0..width).all(|i| match (knot(p, i), knot(p + 1, i)) {
            (Some(x), Some(y)) => x.up == y.up,
            (None, None) => true,
            _ => false,
        })
    };
    let mut runs: Vec<Option<Span>> = vec![None; width];
    let mut put = |i: usize, piece: Option<Span>| match (runs[i], piece) {
        (Some(r), Some(q)) if r.1 == q.0 && r.2 == q.2 && q.2.a0 == q.2.b0 && q.2.a1 == q.2.b1 => runs[i] = Some((r.0, q.1, r.2)),
        (r, q) => {
            if let Some(run) = r {
                layers[i].push(run);
            }
            runs[i] = q;
        }
    };
    let mid = |p: usize| f32::midpoint(cells[p].0, cells[p].1);
    for p in own {
        let (x0, x1, _) = cells[p];
        let (from, onward) = (linear && p > 0 && joined(p - 1), linear && joined(p));
        for i in 0..width {
            let Some(k) = knot(p, i) else {
                put(i, None);
                continue;
            };
            if !linear {
                put(i, flat(x0, x1, &k));
                continue;
            }
            match p.checked_sub(1).filter(|_| from).and_then(|q| knot(q, i)) {
                Some(b) => {
                    let e = BandEdges { a0: b.top, a1: b.bottom, b0: k.top, b1: k.bottom };
                    put(i, (e.a0 != e.a1 || e.b0 != e.b1).then_some((mid(p - 1), mid(p), e)));
                }
                None => put(i, flat(x0, mid(p), &k)),
            }
            if !onward {
                put(i, flat(mid(p), x1, &k));
            }
        }
    }
    for i in 0..width {
        put(i, None);
    }
    let separator = cx.ink(st.stack_rule);
    for edges in [false, true] {
        for (i, bands) in layers.iter().enumerate() {
            let line = &l.lines[indices[i]];
            let Some(slot) = slots.layer(&line.key, origin) else { continue };
            let lk = gk.child((line.key.as_str(), if edges { "edges" } else { "bands" }));
            let mut n = 0u32;
            out.b.select_slot(slot);
            out.b.join(lk);
            let fill = line.colour.with_alpha(st.stack_fill_opacity * line.opacity);
            for &(x0, x1, e) in bands {
                match edges {
                    false => out.b.band(next(lk, &mut n), (x0, x1), e, &BandStyle::solid(fill).tiled()),
                    true => out.b.line(next(lk, &mut n), (Point::new(x0, e.a0), Point::new(x1, e.b0)), st.stack_edge, separator.with_alpha(line.opacity)),
                }
            }
            out.b.end_join();
        }
    }
    if !unknown.is_empty() {
        out.b.select_slot(time);
        out.b.join(gk.child("unknown"));
        let gap = hatch(cx, 0.0);
        let ground = RectStyle::fill(cx.ink(cx.styles.missing.hatch_ground));
        for (a, z, dark) in unknown {
            let r = Rect::new(a, l.plot.y0, z, l.plot.y1);
            if dark {
                out.b.hatch(next(gk, &mut keys), r, &gap);
            } else {
                out.b.rect(next(gk, &mut keys), r, &ground);
            }
        }
        out.b.end_join();
    }
}

pub fn drawn(model: &TimeChartModel, l: &ChartLayout) -> Vec<Drawn> {
    let mut out: Vec<Drawn> = Vec::new();
    let mut add = |subject: &str, fact: &str, shown: Shown| {
        let d = Drawn { subject: subject.into(), fact: fact.into(), shown };
        if !out.contains(&d) {
            out.push(d);
        }
    };
    if let Some(m) = &l.months {
        for s in &m.slots {
            for c in &m.cols[s.cols.0..=s.cols.1] {
                match &c.dark {
                    Some(gap) => add(gap.as_str(), "gap", Shown::Missing),
                    None if c.outside => {}
                    None if !c.read || s.folded() => add("month", "column", Shown::Missing),
                    None => {
                        for p in &c.parts {
                            add(p.key.as_str(), "month", Shown::Exact);
                        }
                        if c.lower_bound() {
                            add("month", "lower bound", Shown::Missing);
                        }
                    }
                }
            }
        }
        if l.unread.is_some() {
            add("plot", "history", Shown::Missing);
        }
        if let Some(shown) = l.legend_hidden.filter(|_| l.legend.is_some()) {
            add("legend", "more", shown);
        }
        return out;
    }
    let mut scratch = Scratch::default();
    for &(c, ..) in &l.stamps.chunks {
        match l.form {
            Form::Lines => {
                for line in &l.lines {
                    let Some(trace) = model.trace(&line.key) else { continue };
                    if line_pieces(model, trace, l, c, 0.0, None, &mut scratch).is_some() {
                        for shown in scratch.pieces.iter().filter_map(|p| piece_shown(&p.sum)) {
                            add(line.key.as_str(), "history", shown);
                        }
                    }
                }
            }
            Form::Stacked | Form::Share => {
                if let Some(Columns { indices, cols, known, .. }) = stack_columns(model, l, c, false) {
                    let width = indices.len().max(1);
                    for (col, known) in cols.chunks(width).zip(known) {
                        if let Some(shown) = column_shown(col, l.form == Form::Share, known) {
                            add("stack", "column", shown);
                        }
                    }
                }
                for line in l.lines.iter().filter(|line| line.role == crate::model::Role::Ceiling) {
                    let Some(trace) = model.trace(&line.key) else { continue };
                    if line_pieces(model, trace, l, c, 0.0, None, &mut scratch).is_some() {
                        for shown in scratch.pieces.iter().filter_map(|p| piece_shown(&p.sum)) {
                            add(line.key.as_str(), "history", shown);
                        }
                    }
                }
            }
        }
    }
    for line in &l.lines {
        if let Some(h) = line.head {
            add(line.key.as_str(), "head", h.shown);
        }
    }
    for e in &l.labels {
        add(e.key.as_str(), "end label", e.shown);
        for k in &e.with {
            add(k.as_str(), "end label", e.shown);
        }
    }
    for g in &l.gaps {
        add(g.key.as_str(), "gap", Shown::Missing);
    }
    for g in &l.marker_gaps {
        add(g.key.as_str(), "marker gap", Shown::Missing);
    }
    for d in l.hover.iter().flat_map(|h| &h.dots) {
        add(d.key.as_str(), "point", d.shown);
    }
    if l.unread.is_some() {
        add("plot", "history", Shown::Missing);
    }
    if let Some(shown) = l.legend_hidden.filter(|_| l.legend.is_some()) {
        add("legend", "more", shown);
    }
    for e in l.labels.iter().filter(|e| e.unshown.is_some()) {
        add(e.key.as_str(), "flag", Shown::Missing);
    }
    for m in &l.markers {
        if m.shown != Shown::Exact {
            add(m.key.as_str(), "marker", m.shown);
        }
        if m.unshown.is_some() {
            add(m.key.as_str(), "icon", Shown::Missing);
        }
    }
    out
}

fn semantics(model: &TimeChartModel, l: &ChartLayout, out: &mut Out<ChartTarget>) {
    let spec = model.spec();
    let range = widget_core::date::format_date_range(l.origin.saturating_add(l.window.0.max(0.0) as i32), l.origin.saturating_add(l.window.1.max(0.0) as i32).min(model.hour()));
    let n = l.lines.len();
    let name = format!("{}: {n} series, {range}", spec.measure);
    let chart = out.node(Node::new(Key::of((l.stacked.ns, "chart")), Role::Chart, l.plot).name(name).hour(l.hour));
    for line in &l.lines {
        let spoken = line.spoken.spoken.clone();
        let mut node = Node::new(Key::of((l.stacked.ns, "series-node", line.key.as_str())), Role::Series, l.plot).parent(chart).name(line.spoken.name.clone()).value(line.spoken.printed.clone(), spoken);
        if let Some(h) = line.spoken.hour {
            node = node.hour(h);
        }
        out.node(node);
    }
    if let Some(h) = &l.hover {
        let key = h.nearest.clone().or_else(|| h.dots.first().map(|d| d.key.clone())).or_else(|| l.lines.first().map(|x| x.key.clone()));
        if let Some(key) = key
            && let Some(said) = crate::facts::said_at(model, &key, h.hour)
        {
            let who = l.line(&key).map_or_else(String::new, |x| x.spoken.name.clone());
            let at = widget_core::date::format_date_time(said.at);
            let (printed, spoken) = said.node();
            let node = Node::new(Key::of((l.stacked.ns, "point")), Role::Point, Rect::new(h.px, l.plot.y0, h.px + 1.0, l.plot.y1)).parent(chart).name(format!("{who}, {at}")).value(printed, spoken).hour(said.at);
            out.node(node);
        }
    }
}
