use scene_marks::{ClipId, Key, Node, Point, Reach, Rect, RectStyle, Role, Tween};
use scene_style::TypeRole;
use widget_core::art::art;
use widget_core::body::{Body, EmptyReason, StateText};
use widget_core::ctx::{Ctx, baseline, shifted};
use widget_core::family::Skeleton;
use widget_core::out::{Axis, AxisKey, Moving, Out};
use widget_core::paint::{band, focus_ring, hatch, legend};

use crate::layout::{BarTarget, BarsLayout, BarsState, Mark, Placed, Sign};
use crate::model::{BarsModel, Form};

const UNRANKED: &str = "Ranking incomplete";
const TOP_EMPTY: &str = "No country is above zero at this date.";
const BARS_EMPTY: &str = "Nothing to show at this date.";

fn list_key() -> Key {
    Key::of(("bars", "list"))
}

pub fn axis_key(i: usize) -> AxisKey {
    AxisKey(Key::of(("bars-axis", i)))
}

pub fn marks(model: &BarsModel, l: &BarsLayout, _state: &BarsState, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let spec = &model.spec.0;
    if l.visible.is_empty() {
        out.clock(model.hour);
        widget_core::states::warning_marks("bars", &l.warnings, &spec.warnings, None, cx, out);
        let top = l.warnings.last().map_or(l.body.y0, |(r, _)| r.y1);
        let rect = Rect::new(l.body.x0, top, l.body.x1, l.body.y1);
        let message = match &spec.empty {
            Some(m) => m.to_string(),
            None if spec.top.is_some() => TOP_EMPTY.to_owned(),
            None => BARS_EMPTY.to_owned(),
        };
        let body = Body::Empty { reason: EmptyReason::Nothing { message: Some(message.clone()), partial: !spec.warnings.is_empty() } };
        let text = StateText { title: Some(message), ..StateText::default() };
        widget_core::states::marks(&body, &text, Skeleton::Rows, rect, cx, out);
        return;
    }
    for (i, a) in l.axes.iter().enumerate() {
        out.axis(Axis { key: axis_key(i), span: a.span, target: a.target, data: a.data });
    }
    let rows_bottom = l.rows_top + l.viewport;
    out.group(Key::of(("bars", "chrome")), l.chrome, |out| chrome(model, l, cx, out));

    let clip = out.b.clip(Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom));
    out.b.set_clip(clip);
    if matches!(spec.form, Form::Net | Form::Paired) {
        let role = if spec.form == Form::Net { cx.styles.bars.net_baseline } else { cx.styles.bars.paired_divider };
        let x = l.geo.centre;
        out.group(Key::of(("bars", "centre-group")), l.chrome, |out| {
            out.b.rect(Key::of(("bars", "centre")), Rect::new(x, l.rows_top, x + cx.hairline(), rows_bottom), &RectStyle::fill(cx.ink(role)));
        });
    }
    out.clock(model.hour);
    let mut node = Node::new(list_key(), Role::List, Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom)).clocked();
    let named: Vec<String> = spec.caption.iter().map(|c| crate::layout::name_of(c).spoken).chain(spec.unranked.iter().map(|w| w.to_string())).collect();
    if !named.is_empty() {
        node = node.name(named.join(", "));
    }
    out.node(node);
    let offset = l.rows_top - l.scroll;
    for p in &l.visible {
        let row_slot = out.moving(Moving { key: p.ids.slot, x: 0.0, y: p.top, offset, glide: true, axis: None, opacity: 1.0 });
        let mut bars = [None::<Key>, None];
        for (ai, a) in l.axes.iter().enumerate().take(bars.len()) {
            if p.axes & (1 << ai) != 0 {
                let key = p.ids.bar.child(ai);
                out.moving(Moving { key, x: a.origin, y: p.top, offset, glide: true, axis: Some((axis_key(ai), a.sign)), opacity: 1.0 });
                bars[ai] = Some(key);
            }
        }
        out.b.set_slot(row_slot);
        if p.head > 0 {
            out.group(p.ids.head, p.head_stamp, |out| head(p, cx, out));
        }
        out.group(p.ids.group, p.stamp, |out| row(l, p, &bars, cx, out));
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);

    if let Some((rect, entries)) = &l.legend {
        out.group(Key::of(("bars", "legend-group")), l.chrome, |out| legend(out, Key::of(("bars", "legend")), *rect, entries, spec.unit.as_deref(), cx));
    }
}

fn chrome(model: &BarsModel, l: &BarsLayout, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let st = &cx.styles.bars;
    let spec = &model.spec.0;
    let ink = cx.ink(st.primary_ink);
    let muted = cx.ink(st.secondary_ink);
    let rows_bottom = l.rows_top + l.viewport;
    widget_core::states::warning_marks("bars", &l.warnings, &spec.warnings, None, cx, out);
    if let Some(c) = l.caption {
        let row = (c.y0, c.height());
        match spec.form {
            Form::Paired => {
                let g = &l.geo;
                for (text, x0, x1, k) in [(&spec.left_header, g.plot_left, g.centre, "left"), (&spec.right_header, g.centre, g.plot_right, "right")] {
                    if let Some(h) = text {
                        let t = cx.shape(h, TypeRole::Data, Some((x1 - x0).max(0.0)));
                        let x = (f32::midpoint(x0, x1) - f32::midpoint(t.width, 0.0)).round();
                        out.b.text(Key::of(("bars", "header", k)), Point::new(x, baseline(row.0, row.1, &t)), &t, ink);
                    }
                }
                if let (true, Some(h)) = (l.geo.show_readout, &spec.readout_header) {
                    let t = cx.shape(h, TypeRole::Label, Some(l.geo.readout_w));
                    out.b.text(Key::of(("bars", "header", "readout")), Point::new((l.geo.readout_x + l.geo.readout_w - t.width).round(), baseline(row.0, row.1, &t)), &t, muted);
                }
            }
            Form::StackedPair => {
                let entries: Vec<widget_core::paint::LegendEntry> = [&spec.right_header, &spec.left_header]
                    .into_iter()
                    .flatten()
                    .map(|label| widget_core::paint::LegendEntry { label: label.to_string(), colour: ink, hatched: false })
                    .collect();
                legend(out, Key::of(("bars", "pair-legend")), Rect::new(l.geo.name_x, c.y0, c.x1, c.y1), &entries, None, cx);
            }
            _ => {
                if let Some(text) = &spec.caption {
                    let f = crate::layout::name_of(text);
                    let t = cx.shape(&f.drawn, TypeRole::Data, Some(c.width()));
                    out.b.text(Key::of(("bars", "caption")), Point::new(c.x0, baseline(row.0, row.1, &t)), &t, if f.look.is_missing() { muted } else { ink });
                    if matches!(f.look, widget_core::Look::Partial | widget_core::Look::AtLeast) {
                        let x = c.x0 + t.width + cx.styles.bars.partial_tab_gap;
                        widget_core::paint::partial_tab(out, Key::of(("bars", "caption-tab")), x, f32::midpoint(row.0, row.0 + row.1), cx);
                    }
                }
                if spec.unranked.is_some() {
                    let t = cx.shape(UNRANKED, TypeRole::Label, None);
                    out.b.text(Key::of(("bars", "unranked")), Point::new((c.x1 - t.width).round(), baseline(row.0, row.1, &t)), &t, muted);
                } else if let Some(text) = &spec.caption_right {
                    let t = cx.shape(text, TypeRole::Label, None);
                    out.b.text(Key::of(("bars", "caption-right")), Point::new((c.x1 - t.width).round(), baseline(row.0, row.1, &t)), &t, muted);
                }
            }
        }
    }

    if let Some(ticks) = &l.ticks {
        let a = l.axes[0];
        let ty = ticks.top;
        if let Some(unit) = &spec.unit {
            let t = cx.shape(unit, TypeRole::Label, Some((a.origin - l.geo.left - st.value_gap).max(0.0)));
            out.b.text(Key::of(("bars", "unit")), Point::new(l.geo.left, baseline(ty, ticks.height, &t)), &t, muted);
        }
        out.moving(Moving { key: Key::of(("bars", "ticks")), x: a.origin, y: 0.0, offset: 0.0, glide: false, axis: Some((axis_key(0), a.sign)), opacity: 1.0 });
        let n = ticks.ticks.len();
        let mut free = f32::NEG_INFINITY;
        for (k, (d, label)) in ticks.ticks.iter().enumerate() {
            let x = d.to_f64() as f32;
            if x > a.target {
                continue;
            }
            let key = Key::of(("bars", "tick", d.units, d.scale));
            out.b.line(key, (Point::new(x, l.rows_top), Point::new(x, rows_bottom)), cx.hairline(), cx.ink(st.grid));
            let dx = if k == 0 {
                0.0
            } else if k + 1 == n {
                -label.width
            } else {
                -f32::midpoint(label.width, 0.0)
            };
            let left = a.px(x) + dx;
            if left < free {
                continue;
            }
            free = left + label.width + st.value_gap;
            out.b.text(key.child("label"), Point::new(x, baseline(ty, ticks.height, label)), &shifted(label.clone(), dx), muted);
        }
        out.still();
    }
}

fn plain(out: &mut Out<BarTarget>, rk: &str, n: &mut u32, m: &Mark, cx: &Ctx<'_>) {
    let mut next_key = |kind: &'static str| {
        *n += 1;
        Key::of(("bars", rk, kind, *n))
    };
    match m {
        Mark::Band { rect, role } => band(out, next_key("band"), *rect, *role, cx),
        Mark::Focus { rect } => focus_ring(out, next_key("focus"), *rect, cx),
        Mark::Rule { rect, role } => out.b.rect(next_key("rule"), *rect, &RectStyle::fill(cx.ink(*role))),
        Mark::Art { rect, art: a } => art(out, next_key("art"), *rect, a, cx.styles.bars.flag_radius, cx),
        Mark::Hatch { axis: None, rect } => out.b.hatch(next_key("hatch"), *rect, &hatch(cx, cx.radius(scene_style::RadiusRole::Mark))),
        Mark::Text { axis: None, origin, text, ink } => out.b.text(next_key("text"), *origin, text, *ink),
        _ => {}
    }
}

fn head(p: &Placed, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let mut n = 0u32;
    for m in &p.marks[..p.head] {
        plain(out, p.key.as_str(), &mut n, m, cx);
    }
}

fn row(l: &BarsLayout, p: &Placed, bars: &[Option<Key>], cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let rk = p.key.as_str();
    let mut n = p.head as u32;
    for m in &p.marks[p.head..] {
        plain(out, rk, &mut n, m, cx);
    }
    let mut next_key = |kind: &'static str| {
        n += 1;
        Key::of(("bars", rk, kind, n))
    };
    for (target, rect) in &p.areas {
        out.area(target.clone(), *rect);
    }
    let rect = Rect::new(l.body.x0, 0.0, l.body.x1, p.height);
    let role = if p.section { Role::Label } else { Role::ListItem };
    let mut node = Node::new(Key::of(("bars", "node", rk)), role, rect).name(p.spoken.name.clone());
    if !p.section {
        node = node.value(p.spoken.printed.clone(), p.spoken.spoken.clone());
    }
    out.b.node_in(node, list_key());
    let rows = Rect::new(l.body.x0, l.rows_top, l.body.x1, l.rows_top + l.viewport);

    for (ai, key) in bars.iter().enumerate().take(l.axes.len()) {
        let Some(key) = *key else { continue };
        let slot = out.b.select_slot(key);
        out.b.set_slot(slot);
        let mut rest = &p.marks[..];
        while let Some((m, after)) = rest.split_first() {
            let Mark::Own(Some(t)) = m else {
                on_axis(l, ai, m, rows, &mut next_key, cx, out);
                rest = after;
                continue;
            };
            let end = after.iter().position(|m| matches!(m, Mark::Own(_))).unwrap_or(after.len());
            let (run, tail) = after.split_at(end);
            if run.iter().any(|m| m.axis() == Some(ai)) {
                out.owned(t.clone(), Reach::EXACT.span_y(0.0, p.height), |out| {
                    for m in run {
                        on_axis(l, ai, m, rows, &mut next_key, cx, out);
                    }
                });
            }
            rest = tail;
        }
    }
}

fn on_axis(l: &BarsLayout, ai: usize, m: &Mark, rows: Rect, next_key: &mut impl FnMut(&'static str) -> Key, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    match m {
        Mark::Bar { axis, rect, colour, corners, radius, sign } if *axis == ai => {
            let a = l.axes[ai];
            let half = match (*sign, a.sign > 0.0) {
                (Sign::Any, _) => None,
                (Sign::Positive, true) | (Sign::Negative, false) => Some(Rect::new(a.origin, l.rows_top, l.body.x1, l.rows_top + l.viewport)),
                (Sign::Positive, false) | (Sign::Negative, true) => Some(Rect::new(l.body.x0, l.rows_top, a.origin, l.rows_top + l.viewport)),
            };
            if let Some(h) = half {
                let c = out.b.clip(h);
                out.b.set_clip(c);
            }
            out.b.rect(next_key("bar"), *rect, &RectStyle::fill(*colour).radius(*radius).corners(*corners));
            if half.is_some() {
                let c = out.b.clip(rows);
                out.b.set_clip(c);
            }
        }
        Mark::Outline { axis, rect, colour, width, radius, corners } if *axis == ai => {
            out.b.rect(next_key("outline"), *rect, &RectStyle::fill(scene_marks::Color::TRANSPARENT).radius(*radius).corners(*corners).stroke(*width, *colour));
        }
        Mark::Tick { axis, x, y0, y1, width, colour } if *axis == ai => {
            let ends = Tween::new((Point::new(x.from, *y0), Point::new(x.from, *y1)), (Point::new(x.to, *y0), Point::new(x.to, *y1)));
            out.b.line(next_key("tick"), ends, *width, *colour);
        }
        Mark::Hatch { axis: Some(x), rect } if *x == ai => {
            out.b.hatch(next_key("hatch"), *rect, &hatch(cx, cx.radius(scene_style::RadiusRole::Mark)));
        }
        Mark::Text { axis: Some(x), origin, text, ink } if *x == ai => out.b.text(next_key("label"), *origin, text, *ink),
        _ => {}
    }
}
