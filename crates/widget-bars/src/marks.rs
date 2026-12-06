use std::hash::{DefaultHasher, Hash, Hasher};

use scene_marks::{ClipId, Color, Key, Node, Point, Reach, Rect, RectStyle, Role, Stamp, Tween};
use widget_core::out::{TickLabel, Ticks};
use scene_style::{ShadowLayer, TypeRole};
use widget_core::art::art;
use widget_core::ctx::{Ctx, baseline};
use widget_core::out::{Axis, AxisKey, Eased, Moving, Out, Ranked};
use widget_core::paint::{band, focus_ring, legend, shadow, sort_arrow, triangle};
use widget_core::value::Direction;
use widget_core::states::{Nothing, nothing};

use crate::layout::{BarTarget, BarsLayout, BarsState, Mark, Placed, Sign};
use crate::model::{BarsModel, Form};


fn list_key() -> Key {
    Key::of(("bars", "list"))
}

struct Cue {
    plate: Key,
    up: Key,
    down: Key,
}

fn cue_keys(row: &str) -> Cue {
    Cue { plate: Key::of(("bars", "lift", row)), up: Key::of(("bars", "up", row)), down: Key::of(("bars", "down", row)) }
}

fn plate_stamp(rect: Rect, radius: f32, fill: Color, layers: &[ShadowLayer]) -> Stamp {
    let mut h = DefaultHasher::new();
    ([rect.x0, rect.y0, rect.x1, rect.y1, radius].map(f32::to_bits), fill).hash(&mut h);
    for s in layers {
        ([s.x, s.y, s.blur, s.spread].map(f32::to_bits), Color::from(s.colour)).hash(&mut h);
    }
    Stamp::of(h.finish())
}

fn segmented(marks: &[Mark], axis: usize) -> bool {
    marks.iter().filter(|m| matches!(m, Mark::Bar { axis: a, .. } if *a == axis)).count() > 1
}

fn length(marks: &[Mark], axis: usize) -> Option<Tween<f32>> {
    let far = |r: Rect| r.x0.abs().max(r.x1.abs());
    marks
        .iter()
        .filter_map(|m| match m {
            Mark::Bar { axis: a, rect, .. } | Mark::Hatched { axis: a, rect, .. } | Mark::Outline { axis: a, rect, .. } if *a == axis => Some(rect.map(far)),
            _ => None,
        })
        .reduce(|a, b| Tween::new(a.from.max(b.from), a.to.max(b.to)))
}

pub fn axis_key(i: usize) -> AxisKey {
    AxisKey(Key::of(("bars-axis", i)))
}

pub fn marks(model: &BarsModel, l: &BarsLayout, _state: &BarsState, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let spec = &model.spec.0;
    if l.visible.is_empty() {
        let said = Nothing { said: spec.empty.as_deref(), ranked: spec.top.is_some() };
        nothing("bars", model.hour, &said, l.body, cx, out);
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
            out.b.rect(Key::of(("bars", "centre")), Rect::new(x, l.rows_top, x + cx.hairline(), l.rows_end()), &RectStyle::fill(cx.ink(role)));
        });
    }
    out.clock(model.hour);
    let mut node = Node::new(list_key(), Role::List, Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom)).clocked();
    let named: Vec<String> = spec.caption.iter().map(|c| crate::layout::name_of(c).spoken).collect();
    if !named.is_empty() {
        node = node.name(named.join(", "));
    }
    out.node(node);
    if let (Some((rect, _)), Some(line)) = (&l.info, &spec.info) {
        out.node(Node::new(Key::of(("bars", "info")), Role::Label, *rect).name(line.to_string()));
    }
    let offset = l.rows_top - l.scroll;
    let st = &cx.styles.bars;
    let ranking = spec.ranks && spec.form == Form::Race || matches!(spec.form, Form::Shares | Form::Paired);
    let cued = spec.form == Form::Race && l.geo.ranked;
    let below = (l.extent <= l.viewport).then_some(l.extent);
    let place = |p: &Placed| u32::try_from(p.slot).unwrap_or(u32::MAX);
    let mut slots = Vec::with_capacity(l.visible.len());
    for p in &l.visible {
        let row_slot = out.moving(Moving { key: p.ids.slot, x: 0.0, y: p.top, offset, glide: true, axis: None, opacity: 1.0 });
        let mut bars = [None::<Key>, None];
        for (ai, a) in l.axes.iter().enumerate().take(bars.len()) {
            if p.axes & (1 << ai) != 0 {
                let key = p.ids.bar.child(ai);
                out.moving(Moving { key, x: a.origin, y: p.top, offset, glide: true, axis: Some((axis_key(ai), a.sign)), opacity: 1.0 });
                if !segmented(&p.marks, ai)
                    && let Some(length) = length(&p.marks, ai)
                {
                    out.length(key, length);
                }
                bars[ai] = Some(key);
            }
        }
        out.b.set_slot(row_slot);
        out.b.node_in(row_node(l, p), list_key());
        slots.push((row_slot, bars));
    }
    let paint = if ranking { out.layered(l.visible.iter().map(|p| (p.ids.slot, p.top))) } else { (0..l.visible.len()).collect() };
    for i in paint {
        let p = &l.visible[i];
        let (row_slot, bars) = slots[i];
        let cue = (ranking && !p.section).then(|| {
            let keys = cue_keys(p.key.as_str());
            let with = (bars[0], bars[1]);
            let [plate, _, _] = out.ranked(Ranked { row: p.ids.slot, with, place: place(p), enter: below, leave: below, reach: p.height, plate: keys.plate, up: keys.up, down: keys.down });
            out.b.set_slot(plate);
            let rect = Rect::new((l.geo.left - st.lift_pad_x).max(l.body.x0), 0.0, (l.geo.right + st.lift_pad_x).min(l.body.x1), p.height);
            let radius = cx.radius(st.lift_radius);
            let layers = cx.tokens.elevation.get(st.lift_shadow);
            let fill: Color = cx.tokens.colour(st.lift_plate).with_alpha(1.0).into();
            out.group(keys.plate.child("group"), plate_stamp(rect, radius, fill, &layers), |out| {
                shadow(out, keys.plate.child("shadow"), rect, radius, &layers);
                out.b.rect(keys.plate.child("plate"), rect, &RectStyle::fill(fill).radius(radius));
            });
            keys
        });
        out.b.set_slot(row_slot);
        if p.head > 0 {
            out.group(p.ids.head, p.head_stamp, |out| head(p, cx, out));
        }
        out.group(p.ids.group, p.stamp, |out| {
            row(l, p, &bars, cx, out);
            if let Some(keys) = cue.filter(|_| cued) {
                let size = st.rank_cue_size;
                let x = l.geo.rank_x + st.rank_width + f32::midpoint(st.rank_cue_width - size, 0.0);
                let mark = Rect::from_size(x.round(), (f32::midpoint(p.height, 0.0) - f32::midpoint(size, 0.0)).round(), size, size);
                let up = out.b.select_slot(keys.up);
                out.b.set_slot(up);
                triangle(out, keys.up.child("mark"), mark, true, cx.ink(st.rank_up_mark));
                let down = out.b.select_slot(keys.down);
                out.b.set_slot(down);
                triangle(out, keys.down.child("mark"), mark, false, cx.ink(st.rank_down_mark));
            }
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);

    if let Some((rect, entries)) = &l.legend {
        let note = match spec.form {
            Form::Stacked => spec.unit.as_deref(),
            Form::Race => spec.readout_header.as_deref().filter(|_| l.geo.show_readout),
            _ => None,
        };
        out.group(Key::of(("bars", "legend-group")), l.chrome, |out| legend(out, Key::of(("bars", "legend")), *rect, entries, note, cx));
    }
    if let Some(foot) = &l.foot {
        out.group(Key::of(("bars", "foot-group")), l.chrome, |out| {
            let (font, ink) = if foot.left.is_some() { (st.foot_font, cx.ink(st.head_ink)) } else { (cx.styles.legend.font, cx.ink(cx.styles.legend.ink)) };
            let rect = foot.rect;
            let right = foot.right.as_ref().map(|unit| cx.fit_label(unit, font, rect.width()));
            if let Some(t) = &right {
                out.b.text(Key::of(("bars", "foot")), Point::new((rect.x1 - t.width).round(), baseline(rect.y0, rect.height(), t)), t, ink);
            }
            if let Some(text) = &foot.left {
                let room = rect.width() - right.as_ref().map_or(0.0, |t| t.width + st.name_gap);
                let t = cx.fit_label(text, font, room.max(0.0));
                out.b.text(Key::of(("bars", "foot-left")), Point::new(rect.x0, baseline(rect.y0, rect.height(), &t)), &t, ink);
                out.node(Node::new(Key::of(("bars", "foot-left")), Role::Label, rect).name(text.clone()));
            }
        });
    }
}

fn chrome(model: &BarsModel, l: &BarsLayout, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let st = &cx.styles.bars;
    let spec = &model.spec.0;
    let ink = cx.ink(st.primary_ink);
    let muted = cx.ink(st.secondary_ink);
    let rows_bottom = l.rows_top + l.viewport;
    if let Some(h) = l.head_rect {
        heads(l, h, cx, out);
    }
    if let Some(c) = l.caption {
        let row = (c.y0, c.height());
        match spec.form {
            Form::StackedPair => {
                let entries: Vec<widget_core::paint::LegendEntry> = [&spec.right_header, &spec.left_header]
                    .into_iter()
                    .flatten()
                    .map(|label| widget_core::paint::LegendEntry { label: label.to_string(), colour: ink, hatched: false, dash: None, pattern: widget_core::paint::Pattern::Solid })
                    .collect();
                legend(out, Key::of(("bars", "pair-legend")), Rect::new(l.geo.name_x, c.y0, c.x1, c.y1), &entries, None, cx);
            }
            _ => {
                if let Some(text) = &spec.caption {
                    let f = crate::layout::name_of(text);
                    let t = cx.shape(&f.drawn, TypeRole::Data, Some(c.width()));
                    out.b.text(Key::of(("bars", "caption")), Point::new(c.x0, baseline(row.0, row.1, &t)), &t, if f.look.is_missing() { muted } else { ink });
                }
                if let Some(text) = &spec.caption_right {
                    let t = cx.shape(text, TypeRole::Label, None);
                    out.b.text(Key::of(("bars", "caption-right")), Point::new((c.x1 - t.width).round(), baseline(row.0, row.1, &t)), &t, muted);
                }
            }
        }
    }

    if let Some((rect, text)) = &l.info {
        out.b.text(Key::of(("bars", "info")), Point::new(rect.x0, baseline(rect.y0, rect.height(), text)), text, muted);
    }

    if let Some(ticks) = &l.ticks {
        let a = l.axes[0];
        let ty = ticks.top;
        if let Some(unit) = &spec.unit {
            let t = cx.shape(unit, TypeRole::Label, Some((a.origin - l.geo.left - st.value_gap).max(0.0)));
            out.b.text(Key::of(("bars", "unit")), Point::new(l.geo.left, baseline(ty, ticks.height, &t)), &t, muted);
        }
        out.moving(Moving { key: Key::of(("bars", "ticks")), x: a.origin, y: 0.0, offset: 0.0, glide: false, axis: Some((axis_key(0), a.sign)), opacity: 1.0 });
        let key = |d: &scene_marks::motion::Decimal| Key::of(("bars", "tick", d.units, d.scale));
        for (d, _) in &ticks.ticks {
            let x = d.to_f64() as f32;
            if x <= a.target {
                out.b.line(key(d), (Point::new(x, l.rows_top), Point::new(x, rows_bottom)), cx.hairline(), cx.ink(st.grid));
            }
        }
        let every = ticks.every.max(1);
        let labelled = || ticks.ticks.iter().enumerate().filter(move |(i, _)| i % every == 0).map(|(_, t)| t);
        let labels = labelled().map(|(d, label)| TickLabel { key: key(d).child("label"), at: d.to_f64() as f32, width: label.width }).collect();
        let shown = a.target.max(a.data.from).max(a.data.to);
        let slots = out.ticks(Ticks { axis: axis_key(0), origin: a.origin, sign: a.sign, gap: st.value_gap, reach: l.geo.gutter_right, labels, opacity: 1.0 }, a.scale(), shown);
        for ((d, label), slot) in labelled().zip(slots) {
            out.b.set_slot(slot);
            out.b.text(key(d).child("label").child("text"), Point::new(0.0, baseline(ty, ticks.height, label)), label, muted);
        }
        out.still();
    }
}

fn heads(l: &BarsLayout, h: Rect, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let st = &cx.styles.bars;
    let mid = f32::midpoint(h.y0, h.y1);
    for (k, head) in l.heads.iter().enumerate() {
        let key = Key::of(("bars", "head", k));
        if let Some(t) = &head.text {
            out.b.text(key, Point::new(head.x, baseline(h.y0, h.height(), t)), t, head.ink);
        }
        if let Some((rect, colour)) = head.swatch {
            out.b.rect(key.child("swatch"), rect, &RectStyle::fill(colour).radius(cx.radius(st.bar_radius).min(f32::midpoint(rect.height(), 0.0))));
        }
        if let Some((x, d)) = head.arrow {
            sort_arrow(out, key, Point::new(x, mid), d == Direction::Descending, cx);
        }
        let mut node = Node::new(key.child("node"), Role::ColumnHeader, head.rect).name(head.name.clone());
        if let Some(which) = head.head {
            out.area(BarTarget::Head(which), head.rect);
            let said = match head.arrow.map(|(_, d)| d) {
                Some(Direction::Ascending) => "sorted ascending",
                Some(Direction::Descending) => "sorted descending",
                None => "sortable",
            };
            node = node.value(String::new(), said.to_owned());
        }
        out.node(node);
    }
    out.b.rect(Key::of(("bars", "head-rule")), Rect::new(h.x0, h.y1 - cx.hairline(), h.x1, h.y1), &RectStyle::fill(cx.ink(st.head_rule)));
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

fn row_node(l: &BarsLayout, p: &Placed) -> Node {
    let rect = Rect::new(l.body.x0, 0.0, l.body.x1, p.height);
    let role = if p.section { Role::Label } else { Role::ListItem };
    let node = Node::new(Key::of(("bars", "node", p.key.as_str())), role, rect).name(p.spoken.name.clone());
    if p.section { node } else { node.value(p.spoken.printed.clone(), p.spoken.spoken.clone()) }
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
    let rows = Rect::new(l.body.x0, l.rows_top, l.body.x1, l.rows_top + l.viewport);

    for (ai, key) in bars.iter().enumerate().take(l.axes.len()) {
        let Some(key) = *key else { continue };
        let slot = out.b.select_slot(key);
        out.b.set_slot(slot);
        let within = segmented(&p.marks, ai).then_some(key);
        let mut rest = &p.marks[..];
        while let Some((m, after)) = rest.split_first() {
            let Mark::Own(Some(t)) = m else {
                on_axis(l, ai, m, rows, within, &mut next_key, out);
                rest = after;
                continue;
            };
            let end = after.iter().position(|m| matches!(m, Mark::Own(_))).unwrap_or(after.len());
            let (run, tail) = after.split_at(end);
            if run.iter().any(|m| m.axis() == Some(ai)) {
                out.owned(t.clone(), Reach::EXACT.span_y(0.0, p.height), |out| {
                    for m in run {
                        on_axis(l, ai, m, rows, within, &mut next_key, out);
                    }
                });
            }
            rest = tail;
        }
    }
}

fn on_axis(l: &BarsLayout, ai: usize, m: &Mark, rows: Rect, within: Option<Key>, next_key: &mut impl FnMut(&'static str) -> Key, out: &mut Out<BarTarget>) {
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
            let key = next_key("bar");
            if let Some(bar) = within {
                out.eased(Eased::rect(key.child("eased"), bar, *rect));
            }
            out.b.rect(key, *rect, &RectStyle::fill(*colour).radius(*radius).corners(*corners));
            if let Some(bar) = within {
                out.b.select_slot(bar);
            }
            if half.is_some() {
                let c = out.b.clip(rows);
                out.b.set_clip(c);
            }
        }
        Mark::Hatched { axis, rect, hatch } if *axis == ai => out.b.hatch(next_key("hatch"), *rect, hatch),
        Mark::Outline { axis, rect, colour, width, radius, corners } if *axis == ai => {
            out.b.rect(next_key("outline"), *rect, &RectStyle::fill(scene_marks::Color::TRANSPARENT).radius(*radius).corners(*corners).stroke(*width, *colour));
        }
        Mark::Tick { axis, x, y0, y1, width, colour } if *axis == ai => {
            let ends = Tween::new((Point::new(x.from, *y0), Point::new(x.from, *y1)), (Point::new(x.to, *y0), Point::new(x.to, *y1)));
            out.b.line(next_key("tick"), ends, *width, *colour);
        }
        Mark::Text { axis: Some(x), origin, text, ink } if *x == ai => out.b.text(next_key("label"), *origin, text, *ink),
        _ => {}
    }
}
