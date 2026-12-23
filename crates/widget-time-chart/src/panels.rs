use widget_core::Resolve;
use std::sync::Arc;

use scene_marks::{BandEdges, BandStyle, Color, Key, Node, Point, Rect, RectStyle, Role as NodeRole, ShapedText, Stamp, Tween};
use scene_style::TypeRole;
use widget_core::art::flag;
use widget_core::ctx::{Ctx, baseline};
use widget_core::model::series::Summary;
use widget_core::model::{Paint, RowKey};
use widget_core::legend_at::LegendAt;
use widget_core::paint::{LegendEntry, legend_at, legend_places, legend_rows_at};
use widget_core::{Art, Domain, Out, Projection};

use crate::axis::value_axis;
use crate::paints::Paints;
use crate::facts::{centre, known_over, name_of, said_at};
use crate::layout::{ChartLayout, ChartState, ChartTarget, HoverPlace, LabelMore, Stamps, axis_key, shift_for, window_of};
use crate::model::{AxisRule, Form, Role, Scale, TimeChartModel};

pub const OTHER: &str = "Other";

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub paint: Paint,
    pub colour: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub key: RowKey,
    pub head: Rect,
    pub plot: Rect,
    pub art: Option<Art>,
    pub name: ShapedText,
    pub total: ShapedText,
    pub total_at: Point,
    pub xs: Vec<f32>,
    pub stacks: Vec<Option<Vec<f32>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelsPlace {
    pub layers: Vec<Layer>,
    pub entries: Vec<LegendEntry>,
    pub legend: Rect,
    pub placed: LegendAt,
    pub panels: Vec<Panel>,
    pub top: f32,
    pub top_label: ShapedText,
    pub dates: Vec<(Point, ShapedText, bool)>,
    pub window: (f32, f32),
}

impl PanelsPlace {
    pub fn at(&self, at: Point) -> Option<(&Panel, f32)> {
        let p = self.panels.iter().find(|p| at.x >= p.plot.x0 && at.x <= p.plot.x1 && at.y >= p.head.y0 && at.y <= p.plot.y1)?;
        let (w0, w1) = self.window;
        let f = if p.plot.width() > 0.0 { ((at.x - p.plot.x0) / p.plot.width()).clamp(0.0, 1.0) } else { 1.0 };
        Some((p, w0 + f * (w1 - w0)))
    }

    pub(crate) fn x_in(&self, p: &Panel, at: f32) -> f32 {
        let (w0, w1) = self.window;
        if w1 > w0 { p.plot.x0 + (at - w0) / (w1 - w0) * p.plot.width() } else { p.plot.x1 }
    }
}

pub(crate) fn layers_of(model: &TimeChartModel, paints: &Paints, totals: &[RowKey], count: usize, cx: &Ctx<'_>) -> Vec<(Layer, Vec<String>)> {
    let mut named: Vec<(String, Paint)> = Vec::new();
    for total in totals {
        for part in model.parts_of(total) {
            let name = name_of(model.name(part)).drawn;
            if !named.iter().any(|(n, _)| *n == name) {
                named.push((name, model.paint(part)));
            }
        }
    }
    let other = Paint::Role(cx.styles.time_chart.other_part_mark);
    paints
        .layers(named.into_iter().map(|(name, paint)| (name.clone(), paint, name)).collect(), count, other)
        .into_iter()
        .map(|(name, paint, names)| (Layer { name, paint, colour: paint.resolve(cx.tokens) }, names))
        .collect()
}

pub(crate) fn layer_of(layers: &[(Layer, Vec<String>)], name: &str) -> Option<usize> {
    layers.iter().position(|(_, names)| names.iter().any(|n| n == name))
}

fn level(s: &Summary) -> Option<f32> {
    s.has_value().then_some(s.last)
}

fn held_none(s: &Summary) -> bool {
    s.is_absent() && !s.is_missing()
}

fn date_label(hour: i32, yearly: bool) -> String {
    let Some(d) = game_values::calendar::game_date(hour) else { return widget_core::missing::BLANK_VALUE.to_owned() };
    if yearly { widget_core::date::year_tick(d.year) } else { widget_core::date::month_tick(d.month, Some(d.year)).unwrap_or_else(|| widget_core::date::year_tick(d.year)) }
}

fn held(room: f32, least: f32, gap: f32) -> usize {
    (((room + gap) / (least + gap)).floor() as usize).max(1)
}

#[expect(clippy::too_many_lines, reason = "the split layout places the legend, every panel's head, stack, total and dates from one set of measurements")]
pub fn layout(model: &TimeChartModel, state: &ChartState, body: Rect, cx: &Ctx<'_>, before: Option<ChartLayout>, jump: bool) -> ChartLayout {
    let st = &cx.styles.time_chart;
    let spec = model.spec();
    let totals: Vec<RowKey> = model.visible_keys().filter(|k| model.role(k) != Role::Part && model.role(k) != Role::Tail).cloned().collect();
    let paints = Paints::of(model, cx);
    let layers = layers_of(model, &paints, &totals, usize::try_from(st.part_count).unwrap_or(usize::MAX), cx);
    let entries: Vec<LegendEntry> = layers.iter().map(|(l, _)| LegendEntry::new(l.name.clone(), l.colour).toggles(Arc::from(l.name.as_str()), &spec.hidden)).collect();
    let placed = spec.placed.shown(widget_core::paint::wide(body, cx));
    let side_w = widget_core::paint::legend_side_width(&entries, cx).min(body.width());
    let legend_w = if placed == LegendAt::Side { side_w } else { body.width() };
    let legend_h = legend_rows_at(&entries, legend_w, None, placed, cx).len() as f32 * cx.styles.legend.row_height;
    let full = body;
    let (body, legend_rect) = match placed {
        LegendAt::Top => (Rect::new(full.x0, full.y0 + legend_h, full.x1, full.y1), Rect::new(full.x0, full.y0, full.x1, full.y0 + legend_h)),
        LegendAt::Bottom => (Rect::new(full.x0, full.y0, full.x1, full.y1 - legend_h), Rect::new(full.x0, full.y1 - legend_h, full.x1, full.y1)),
        LegendAt::Side => (Rect::new(full.x0, full.y0, (full.x1 - side_w - cx.styles.legend.entry_gap).max(full.x0), full.y1), Rect::new(full.x1 - side_w, full.y0 + st.plot_pad_top, full.x1, (full.y0 + st.plot_pad_top + legend_h).min(full.y1))),
    };
    let area = Rect::new(body.x0, body.y0 + st.plot_pad_top, body.x1, body.y1 - st.panel_axis_height);
    let window = window_of(model, state.zoom);
    let head = model.covered().saturating_sub(1);
    let mut order: Vec<(RowKey, f32)> = {
        let mut ranked: Vec<(RowKey, f32)> = totals.iter().map(|k| (k.clone(), model.trace(k).and_then(|t| level(&t.bucket(0, head))).unwrap_or(f32::NEG_INFINITY))).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        ranked
    };
    let n = order.len().max(1);
    let wide = usize::try_from(st.panel_column_count).unwrap_or(1).max(1);
    let least_width = (st.panel_narrow_width - (wide - 1) as f32 * st.panel_gap) / wide as f32;
    let (most_cols, most_rows) = (held(area.width(), least_width, st.panel_gap), held(area.height(), st.panel_head_height + st.panel_plot_min_height, st.panel_row_gap));
    let resting = if body.width() >= st.panel_narrow_width { wide } else { usize::try_from(st.panel_narrow_count).unwrap_or(1) };
    let cols = n.div_ceil(most_rows).min(most_cols).max(resting).clamp(1, n);
    let slots = cols * most_rows;
    let unshown: Vec<RowKey> = if n > slots {
        let room = slots.saturating_sub(1).max(1);
        if let Some(at) = order.iter().position(|(key, _)| crate::layout::followed(model, key)).filter(|&at| at >= room) {
            order[..=at].rotate_right(1);
            order[..room].rotate_left(1);
        }
        order.split_off(room).into_iter().map(|(key, _)| key).collect()
    } else {
        Vec::new()
    };
    let rows = n.min(slots).div_ceil(cols);
    let pw = ((area.width() - (cols - 1) as f32 * st.panel_gap) / cols as f32).max(1.0);
    let ph = ((area.height() - (rows - 1) as f32 * st.panel_row_gap) / rows as f32).max(st.panel_head_height + 1.0);
    let place_of = |i: usize| ((area.x0 + (i % cols) as f32 * (pw + st.panel_gap)).round(), (area.y0 + (i / cols) as f32 * (ph + st.panel_row_gap)).round());
    let (w0, w1) = window;
    let span = (w1 - w0).max(1.0);
    let shift = shift_for(span / (pw / st.panel_sample_gap).max(1.0)).max(model.floor());
    let b0 = (w0.max(0.0) as u64).min(head) >> shift;
    let b1 = (w1.max(0.0) as u64).min(head) >> shift;
    let count = usize::try_from(b1 - b0 + 1).unwrap_or(0);
    let recorded: Vec<bool> = (b0..=b1).map(|b| known_over(model, (b << shift, (b + 1) << shift))).collect();
    let mut most = 0.0f32;
    let mut buf: Vec<Summary> = Vec::with_capacity(count);
    let mut sampled: Vec<(RowKey, Vec<f32>, Vec<Option<Vec<f32>>>)> = Vec::with_capacity(order.len());
    for (key, _) in &order {
        let offsets: Vec<f32> = (b0..=b1).map(|b| centre(b, shift, head as f32)).collect();
        let mut values: Vec<Option<Vec<f32>>> = recorded.iter().map(|&known| known.then(|| vec![0.0; layers.len()])).collect();
        let parts: Vec<&RowKey> = model.parts_of(key).collect();
        for part in &parts {
            let name = name_of(model.name(part)).drawn;
            let Some(j) = layer_of(&layers, &name).filter(|&j| !widget_core::legend_toggle::is_hidden(&spec.hidden, &layers[j].0.name)) else { continue };
            let Some(trace) = model.trace(part) else { continue };
            buf.clear();
            trace.buckets(shift, b0, count, &mut buf);
            for (i, s) in buf.iter().enumerate() {
                match (values.get_mut(i), level(s)) {
                    (Some(Some(v)), Some(x)) => v[j] += x.max(0.0),
                    (Some(slot), None) if !held_none(s) => *slot = None,
                    _ => {}
                }
            }
        }
        buf.clear();
        if let Some(t) = model.trace(key) {
            t.buckets(shift, b0, count, &mut buf);
        }
        for (i, slot) in values.iter_mut().enumerate() {
            match buf.get(i).and_then(level) {
                None => *slot = None,
                Some(total) if parts.is_empty() && total != 0.0 => *slot = None,
                Some(_) => {}
            }
        }
        for v in values.iter_mut().flatten() {
            let mut sum = 0.0f32;
            for x in v.iter_mut() {
                sum += *x;
                *x = sum;
            }
            most = most.max(sum);
        }
        if let Some(t) = model.trace(key) {
            let r = t.range(b0 << shift, ((b1 + 1) << shift).min(model.covered()), shift);
            if r.has_value() {
                most = most.max(r.drawn_max());
            }
        }
        sampled.push((key.clone(), offsets, values));
    }
    let axis = value_axis(Some((0.0, f64::from(most.max(0.0)))), &AxisRule::default(), &spec.format, true, st);
    let stride = match axis.ticks.as_slice() {
        [a, b, ..] => (b.to_f64() - a.to_f64()) as f32,
        _ => 0.0,
    };
    let top = if stride > 0.0 { (most / stride).ceil().max(1.0) * stride } else { axis.hi as f32 }.max(f32::MIN_POSITIVE);
    let top_text = widget_core::Fixed::from_f64(f64::from(top)).ok().and_then(|f| widget_core::format::format_compact(f, &spec.format).ok()).map_or_else(String::new, |c| c.text);
    let top_label = cx.shape(&top_text, st.tick_font, None);
    let end_hour = model.hour_of(head);
    let mut panels = Vec::with_capacity(sampled.len());
    for (i, (key, offsets, stacks)) in sampled.into_iter().enumerate() {
        let (x0, y0) = place_of(i);
        let head_rect = Rect::new(x0, y0, x0 + pw, y0 + st.panel_head_height);
        let plot = Rect::new(x0, head_rect.y1, x0 + pw, y0 + ph);
        let art = model.art(&key).cloned();
        let flag = if art.is_some() { cx.styles.bars.flag_w + cx.styles.bars.flag_gap } else { 0.0 };
        let name = cx.shape(&name_of(model.name(&key)).drawn, st.end_label_font, Some((pw - flag).max(0.0)));
        let said = said_at(model, &key, end_hour);
        let measured = said.as_ref().and_then(|s| s.measured);
        let printed = match measured {
            Some(m) => widget_core::format::format_compact(m, &spec.format).map_or_else(|_| said.as_ref().map_or_else(String::new, |s| s.text.drawn.clone()), |c| c.text),
            None => said.as_ref().map_or_else(|| widget_core::missing::BLANK_VALUE.to_owned(), |s| s.text.drawn.clone()),
        };
        let total = cx.shape(&printed, TypeRole::Data, None);
        let level_y = measured.map_or(plot.y1, |m| plot.y1 - m.plotted() / top * plot.height());
        let total_at = Point::new(plot.x1 - total.width, (level_y - st.end_label_height).max(plot.y0 + 1.0));
        let xs = offsets.iter().map(|o| if w1 > w0 { plot.x0 + (o - w0) / (w1 - w0) * pw } else { plot.x1 }).collect();
        panels.push(Panel { key, head: head_rect, plot, art, name, total, total_at, xs, stacks });
    }
    let yearly = span > (game_values::calendar::DAYS_PER_YEAR * game_values::calendar::HOURS_PER_DAY) as f32;
    let bottom = panels.iter().map(|p| p.plot.y1).fold(area.y0, f32::max);
    let start = cx.shape(&date_label(model.hour_of(w0.max(0.0) as u64), yearly), st.tick_font, None);
    let end = cx.shape(&date_label(model.hour_of(w1.max(0.0) as u64), yearly), st.tick_font, None);
    let dates = panels
        .iter()
        .filter(|p| (p.plot.y1 - bottom).abs() < f32::EPSILON)
        .flat_map(|p| {
            let y = baseline(p.plot.y1, st.panel_axis_height, &start);
            [(Point::new(p.plot.x0, y), start.clone(), false), (Point::new(p.plot.x1 - end.width, y), end.clone(), true)]
        })
        .collect();
    let place = PanelsPlace { layers: layers.into_iter().map(|(l, _)| l).collect(), entries, legend: legend_rect, placed, panels, top, top_label, dates, window };
    let label_more = (!unshown.is_empty()).then(|| {
        let text = cx.shape(&widget_core::paint::more_label(unshown.len()), st.end_label_font, Some(pw));
        let (x0, y0) = place_of(place.panels.len());
        let rect = Rect::new(x0, y0, x0 + text.width, y0 + st.panel_head_height);
        let stamp = before.as_ref().and_then(|b| b.label_more.as_ref()).filter(|m| m.rect == rect && m.keys == unshown && m.text == text).map_or_else(Stamp::fresh, |m| m.stamp);
        LabelMore { keys: unshown, text, rect, stamp }
    });
    let plot = Rect::new(area.x0, area.y0, area.x1, area.y1);
    let hover = hover(model, state, &place);
    let playback = crate::layout::playback_in(model, state, window);
    let fresh = Stamp::fresh;
    let kept = before.as_ref().filter(|b| !jump && b.panels.as_ref() == Some(&place) && b.playback == playback && b.body == body);
    let stamps = Stamps {
        chunks: Vec::new(),
        overlays: fresh(),
        head: fresh(),
        dots: fresh(),
        ticks: fresh(),
        time: kept.map_or_else(fresh, |b| b.stamps.time),
        tlabels: fresh(),
        markers: fresh(),
        legend: fresh(),
        hover: before.as_ref().filter(|b| b.hover == hover && b.panels.as_ref() == Some(&place)).map_or_else(fresh, |b| b.stamps.hover),
        unread: fresh(),
        playhead: fresh(),
    };
    let target = (0.0, top);
    let domain = Domain { key: axis_key(), target, data: Tween::from((0.0, most.max(0.0))) };
    ChartLayout {
        headline: None,
        body,
        plot,
        small: true,
        form: Form::Lines,
        stacked: crate::layout::Plot::ONLY,
        under: None,
        origin: model.origin(),
        hour: model.hour(),
        covered: model.covered(),
        window,
        window_next: window,
        shift,
        chunk: 1,
        visible: (0, 0),
        step: false,
        px_per_hour: pw / span,
        grain: 1,
        x_origin: 0.0,
        domain,
        hold: crate::facts::hold_hours(model, window, shift),
        scale: Scale::Linear,
        axis,
        y_ticks: Vec::new(),
        y_label_right: plot.x0,
        time_ticks: Vec::new(),
        tick_widths: crate::axis::Measured::default(),
        axis_band: Rect::new(plot.x0, plot.y1, plot.x1, body.y1),
        playhead: None,
        hidden_ticks: Vec::new(),
        legend: None,
        readings: Vec::new(),
        placed,
        legend_hidden: None,
        lines: Vec::new(),
        stack_key: 0,
        mark_ring: cx.ink(st.mark_ring),
        last_gap_end: 0,
        labels: Vec::new(),
        label_order: Vec::new(),
        label_x: plot.x1,
        label_lane: (plot.y0, plot.y1),
        label_more,
        gaps: Vec::new(),
        unread: None,
        markers: Vec::new(),
        marker_gaps: Vec::new(),
        marker_lane: Rect::new(plot.x0, plot.y1, plot.x1, plot.y1),
        bands: Vec::new(),
        thresholds: Vec::new(),
        hover,
        pointer: state.pointer_x.filter(|_| state.hover.is_some()),
        months: None,
        playback,
        tip_rows: usize::try_from(cx.styles.chrome.tooltip_rows_count).unwrap_or(usize::MAX),
        tip_list: usize::try_from(cx.styles.chrome.tooltip_list_count).unwrap_or(usize::MAX),
        paints,
        panels: Some(place),
        value_slot: (Vec::new(), 0.0),
        figure_widths: Vec::new(),
        readout: None,
        stamps,
        max_aspect: cx.styles.time_chart.max_aspect,
    }
}

fn hover(model: &TimeChartModel, state: &ChartState, place: &PanelsPlace) -> Option<HoverPlace> {
    let hour = state.shown_hour()?;
    let at = model.offset(hour)? as f32;
    let pointed = state.pointer_x.zip(state.pointer_y).and_then(|(x, y)| place.at(Point::new(x, y))).map(|(p, _)| p);
    let panel = pointed.or_else(|| state.line.as_ref().and_then(|k| place.panels.iter().find(|p| &p.key == k))).or_else(|| place.panels.first())?;
    Some(HoverPlace { hour, at, px: place.x_in(panel, at), nearest: Some(panel.key.clone()), on: Some(panel.key.clone()), dots: Vec::new(), chip: None, exact: crate::layout::Exactly::at(state.exact.as_ref(), hour).cloned(), held: crate::layout::HoverPlace::held(model, state, hour) })
}

pub fn marks(model: &TimeChartModel, l: &ChartLayout, p: &PanelsPlace, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
    let st = &cx.styles.time_chart;
    out.domain(l.domain);
    let shown: Vec<bool> = p.layers.iter().map(|layer| !widget_core::legend_toggle::is_hidden(&model.spec().hidden, &layer.name)).collect();
    let slots: Vec<(Key, Vec<Option<Key>>)> = p
        .panels
        .iter()
        .map(|q| {
            let y = Some((l.domain.key, (q.plot.y1, q.plot.y0)));
            let key = Key::of(("tc", "panel", q.key.as_str()));
            out.project(Projection { key, x: None, y, point: None, fade: None, opacity: 1.0 });
            let layers = p
                .layers
                .iter()
                .zip(&shown)
                .map(|(layer, &shown)| {
                    let key = key.child(("layer", layer.name.as_str()));
                    shown.then(|| {
                        out.project(Projection { key, x: None, y, point: None, fade: None, opacity: 1.0 });
                        key
                    })
                })
                .collect();
            (key, layers)
        })
        .collect();
    out.still();
    for q in &p.panels {
        out.area(ChartTarget::Plot, Rect::new(q.plot.x0, q.head.y0, q.plot.x1, q.plot.y1));
    }
    let places = legend_places(&p.entries, p.legend, None, p.placed, cx);
    widget_core::legend_toggle::targets(out, Key::of(("tc", "panel-legend-entry")), &p.entries, &places, |id| ChartTarget::Legend(RowKey(id)));
    out.group(Key::of(("tc", "g", "panels")), l.stamps.time, |out| {
        out.still();
        legend_at(out, Key::of(("tc", "panel-legend")), p.legend, &p.entries, None, p.placed, cx);
        out.still();
        let (grid, base) = (cx.ink(st.grid), cx.ink(st.baseline));
        for (q, (slot, layers)) in p.panels.iter().zip(&slots) {
            let k = Key::of(("tc", "panel-marks", q.key.as_str()));
            out.b.select_slot(*slot);
            for (n, v) in [p.top, f32::midpoint(p.top, 0.0)].into_iter().enumerate() {
                out.b.line(k.child(("grid", n)), (Point::new(q.plot.x0, v), Point::new(q.plot.x1, v)), cx.hairline(), grid);
            }
            for (j, (layer, layer_slot)) in p.layers.iter().zip(layers).enumerate() {
                let Some(layer_slot) = layer_slot else { continue };
                let lk = k.child(("layer", layer.name.as_str()));
                out.b.select_slot(*layer_slot);
                out.b.join(lk.child("stack"));
                for w in 0..q.xs.len().saturating_sub(1) {
                    let (Some(a), Some(b)) = (&q.stacks[w], &q.stacks[w + 1]) else { continue };
                    let below = |s: &[f32]| j.checked_sub(1).map_or(0.0, |under| s[under]);
                    let (lo_a, lo_b, hi_a, hi_b) = (below(a), below(b), a[j], b[j]);
                    if hi_a > lo_a || hi_b > lo_b {
                        out.b.band(lk.child(("band", w)), (q.xs[w], q.xs[w + 1]), BandEdges { a0: hi_a, a1: lo_a, b0: hi_b, b1: lo_b }, &BandStyle::solid(layer.colour.with_alpha(st.stack_fill_opacity)).tiled());
                    }
                }
                out.b.end_join();
            }
            out.b.select_slot(*slot);
            out.still();
            let y = q.plot.y1.round() + f32::midpoint(cx.hairline(), 0.0);
            out.b.line(k.child("base"), (Point::new(q.plot.x0, y), Point::new(q.plot.x1, y)), cx.hairline(), base);
            let mut x = q.head.x0;
            if let Some(a) = &q.art {
                let b = &cx.styles.bars;
                let r = Rect::from_size(x, (q.head.centre().y - f32::midpoint(b.flag_h, 0.0)).round(), b.flag_w, b.flag_h);
                flag(out, k.child("flag"), r, a, cx);
                x = r.x1 + b.flag_gap;
            }
            out.b.text(k.child("name"), Point::new(x.round(), baseline(q.head.y0, q.head.height(), &q.name)), &q.name, cx.ink(st.panel_name_ink));
            out.b.text(k.child("total"), Point::new(q.total_at.x.round(), (q.total_at.y + q.total.ascent).round()), &q.total, cx.ink(st.value_ink));
            if q.plot.x0 <= p.panels[0].plot.x0 {
                out.b.text(k.child("top"), Point::new((q.plot.x0 + 1.0).round(), (q.plot.y0 + p.top_label.ascent + 1.0).round()), &p.top_label, cx.ink(st.tick_ink));
            }
            if let Some((_, at)) = l.playback {
                let fx = p.x_in(q, at).round();
                out.b.rect(k.child("future"), Rect::new(fx, q.plot.y0, q.plot.x1, q.plot.y1), &RectStyle::fill(cx.ink(st.future_tint)));
                out.b.line(k.child("playback"), (Point::new(fx, q.plot.y0), Point::new(fx, q.plot.y1)), st.playback_stroke, cx.ink(st.playback_rule));
            }
        }
        for (n, (at, text, _)) in p.dates.iter().enumerate() {
            out.b.text(Key::of(("tc", "panel-date", n)), Point::new(at.x.round(), at.y.round()), text, cx.ink(st.tick_ink));
        }
    });
    if let Some(h) = &l.hover {
        out.group(Key::of(("tc", "g", "panel-hover")), l.stamps.hover, |out| {
            out.still();
            for q in &p.panels {
                let x = p.x_in(q, h.at).round() + f32::midpoint(cx.hairline(), 0.0);
                out.b.line(Key::of(("tc", "panel-cross", q.key.as_str())), (Point::new(x, q.plot.y0), Point::new(x, q.plot.y1)), cx.hairline(), cx.ink(st.crosshair));
            }
        });
    }
    if let Some(more) = &l.label_more {
        crate::marks::more_marks(l, more, cx, out);
    }
    let unshown = l.label_more.as_ref().map_or(0, |more| more.keys.len());
    let shown = if unshown > 0 { format!("{} of {}", p.panels.len(), p.panels.len() + unshown) } else { p.panels.len().to_string() };
    let name = format!("{}: {shown} countries", model.spec().measure);
    let chart = out.node(Node::new(Key::of(("tc", "chart")), NodeRole::Chart, l.plot).name(name).hour(l.hour));
    for q in &p.panels {
        out.node(Node::new(Key::of(("tc", "panel-node", q.key.as_str())), NodeRole::Series, q.plot).parent(chart).name(name_of(model.name(&q.key)).spoken));
    }
}
