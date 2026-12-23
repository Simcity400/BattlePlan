use scene_marks::{ClipId, Key, Node, Point, Reach, Rect, RectStyle, Role, Tween};
use widget_core::out::{TickLabel, Ticks};
use widget_core::art::{flag, flag_alone};
use widget_core::ctx::{Ctx, baseline};
use widget_core::out::{Axis, AxisKey, Eased, Moving, Out, Phases, Ranked};
use widget_core::legend_at::LegendAt;
use widget_core::legend_toggle;
use widget_core::paint::{band, drawn_stamp, focus_ring, hover_band, legend, legend_at, legend_places, rank_cues, rect_bits, sort_arrow};
use widget_core::value::Direction;
use widget_core::states::{Nothing, nothing};

use crate::layout::{BarTarget, BarsLayout, BarsState, Mark, Placed, Sign};
use crate::model::{BarsModel, Form};


fn list_key() -> Key {
    Key::of(("bars", "list"))
}

struct Cue {
    marks: Key,
    up: Key,
    down: Key,
}

fn cue_keys(row: &str) -> Cue {
    Cue { marks: Key::of(("bars", "cues", row)), up: Key::of(("bars", "up", row)), down: Key::of(("bars", "down", row)) }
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

pub fn marks(model: &BarsModel, l: &BarsLayout, state: &BarsState, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let spec = &model.spec.0;
    if l.visible.is_empty() {
        if !spec.hidden.is_empty() && l.legend.is_some() {
            legend_marks(model, l, cx, out);
            return;
        }
        let said = Nothing::of(spec.empty.as_ref(), spec.top.is_some());
        nothing("bars", model.hour, &said, l.body, cx, out);
        return;
    }
    for (i, a) in l.axes.iter().enumerate() {
        out.axis(Axis { key: axis_key(i), span: a.span, target: a.target, data: a.data });
    }
    let rows_bottom = l.rows_end();
    out.group(Key::of(("bars", "chrome")), l.chrome, |out| chrome(model, l, cx, out));
    head_cue(l, state, cx, out);

    let clip = out.b.clip(Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom));
    out.b.set_clip(clip);
    if cx.styles.bars.show_baseline && matches!(spec.form, Form::Net | Form::Paired) {
        let role = if spec.form == Form::Net { cx.styles.bars.net_baseline } else { cx.styles.bars.paired_divider };
        let x = l.geo.centre;
        out.group(Key::of(("bars", "centre-group")), l.chrome, |out| {
            out.b.rect(Key::of(("bars", "centre")), Rect::new(x, l.rows_top, x + cx.hairline(), l.rows_end()), &RectStyle::fill(cx.ink(role)));
        });
    }
    out.clock(model.hour);
    let mut node = Node::new(list_key(), Role::List, Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom)).clocked();
    let named: Vec<String> = spec.caption.iter().map(|c| crate::layout::name_of(c).spoken).chain(spec.caption_right.iter().map(|r| r.to_string())).collect();
    if !named.is_empty() {
        node = node.name(named.join(", "));
    }
    out.node(node);
    let offset = l.rows_top - l.scroll;
    let rows = Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom);
    let (y0, y1) = widget_core::list::beside_held(l.visible.iter().find(|p| p.held).map(|p| (offset + p.top, p.height)), (l.rows_top, rows_bottom));
    let beside = Rect::new(rows.x0, y0, rows.x1, y1);
    let beside_clip = out.b.clip(beside);
    let st = &cx.styles.bars;
    let ranking = spec.ranks && spec.form == Form::Race || matches!(spec.form, Form::Shares | Form::Paired);
    let cued = st.show_rank_cues && spec.cues && spec.form == Form::Race && l.geo.ranked;
    let below = (l.extent <= l.viewport).then_some(l.extent);
    let place = |p: &Placed| u32::try_from(p.slot).unwrap_or(u32::MAX);
    let mut slots = Vec::with_capacity(l.visible.len());
    for p in &l.visible {
        let (row_clip, bar_clip) = if p.held {
            (clip, clip)
        } else if ranking && !p.section {
            let fill = p.marks.iter().find_map(|mark| match mark {
                Mark::Bar { rect, .. } | Mark::Hatched { rect, .. } => Some(rect.from),
                _ => None,
            });
            out.row_clips(p.ids.slot, beside, offset + p.top, p.height, fill)
        } else {
            (beside_clip, beside_clip)
        };
        out.b.set_clip(row_clip);
        let row_slot = out.moving(Moving { key: p.ids.slot, x: 0.0, y: p.top, offset, glide: !p.held, axis: None, opacity: 1.0 });
        if let Some(rect) = p.selected {
            band(out, p.ids.slot.child("selected band"), rect, st.selected_band, cx);
            out.b.rect(p.ids.slot.child("selected edge"), Rect::new(rect.x0, rect.y0, rect.x0 + st.selected_edge, rect.y1), &RectStyle::fill(cx.ink(st.selected_edge_mark)));
        }
        if let Some(rect) = p.lit {
            hover_band(out, p.ids.slot.child("lit"), (p.ids.slot, row_slot), rect, st.hover_band, cx);
        }
        let mut bars = [None::<Key>, None];
        for (ai, a) in l.axes.iter().enumerate().take(bars.len()) {
            if p.axes & (1 << ai) != 0 {
                let key = p.ids.bar.child(ai);
                out.moving(Moving { key, x: a.origin, y: p.top, offset, glide: !p.held, axis: Some((axis_key(ai), a.sign)), opacity: 1.0 });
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
        slots.push((row_slot, bars, row_clip, bar_clip));
    }
    let paint = if ranking { out.layered(l.visible.iter().map(|p| (p.ids.slot, p.top))) } else { (0..l.visible.len()).collect() };
    for i in paint {
        let p = &l.visible[i];
        let (row_slot, bars, row_clip, bar_clip) = slots[i];
        let cue = (ranking && !p.section).then(|| {
            let keys = cue_keys(p.key.as_str());
            let with = (bars[0], bars[1]);
            let tie = (!p.spoken.printed.is_empty()).then(|| widget_core::pose::tie_of(&p.spoken.printed));
            let _ = out.ranked(Ranked { row: p.ids.slot, with, place: place(p), enter: below, leave: below, up: keys.up, down: keys.down, tie });
            keys
        });
        let rows = if p.held { rows } else { beside };
        out.b.set_clip(row_clip);
        out.b.set_slot(row_slot);
        if p.head > 0 {
            out.group(p.ids.head, drawn_stamp((p.head_stamp, rect_bits(rows))), |out| head(p, cx, out));
        }
        for (target, rect) in &p.areas {
            out.area(target.clone(), *rect);
        }
        out.b.set_clip(bar_clip);
        out.group(p.ids.group, drawn_stamp((p.stamp, rect_bits(rows))), |out| row(l, p, &bars, rows, cx, out));
        out.b.set_clip(row_clip);
        if let Some(keys) = cue.filter(|_| cued) {
            let size = st.rank_cue_size;
            let x = l.geo.rank_x + cx.styles.ranked_row.rank_width + f32::midpoint(cx.styles.ranked_row.rank_cue_width - size, 0.0);
            let mark = Rect::from_size(x.round(), (f32::midpoint(p.height, 0.0) - f32::midpoint(size, 0.0)).round(), size, size);
            rank_cues(out, keys.marks, (keys.up, keys.down), mark, cx);
        }
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
    widget_core::frame::row_rail(Key::of(("bars", "rail")), l.body.with_y(l.rows_top, l.rows_top + l.viewport), l.scroll, &l.rows(model), cx, out);

    legend_marks(model, l, cx, out);
}

fn legend_marks(model: &BarsModel, l: &BarsLayout, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let spec = &model.spec.0;
    let note = spec.readout_header.as_deref().filter(|_| matches!(spec.form, Form::Race | Form::Shares) && l.geo.show_readout);
    if let Some(band) = l.legend_note {
        out.group(Key::of(("bars", "legend-note-group")), l.chrome, |out| legend(out, Key::of(("bars", "legend-note")), band, &[], note, cx));
    }
    if let Some((rect, entries)) = &l.legend {
        let note = note.filter(|_| l.legend_at != LegendAt::Side);
        out.group(Key::of(("bars", "legend-group")), l.chrome, |out| legend_at(out, Key::of(("bars", "legend")), *rect, entries, note, l.legend_at, cx));
        let places = legend_places(entries, *rect, note, l.legend_at, cx);
        legend_toggle::targets(out, Key::of(("bars", "legend-entry")), entries, &places, BarTarget::Legend);
    }
}

fn chrome(model: &BarsModel, l: &BarsLayout, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let st = &cx.styles.bars;
    let spec = &model.spec.0;
    let ink = cx.ink(st.primary_ink);
    let muted = cx.ink(st.secondary_ink);
    let rows_bottom = l.rows_end();
    if let Some(h) = l.head_rect {
        heads(l, h, cx, out);
    }
    if let (Some(c), Some(laid)) = (l.caption, &l.caption_text) {
        let line = if laid.stacked { st.caption_height } else { c.height() };
        if let (Some(text), Some(t)) = (&spec.caption, &laid.left) {
            let missing = crate::layout::name_of(text).look.is_missing();
            let mut x = c.x0;
            if let Some(art) = &spec.caption_flag {
                let rect = Rect::from_size(x, c.y0 + f32::midpoint(line - st.flag_h, 0.0).round(), st.flag_w, st.flag_h);
                flag(out, Key::of(("bars", "caption-flag")), rect, art, cx);
                x = rect.x1 + st.flag_gap;
            }
            out.b.text(Key::of(("bars", "caption")), Point::new(x, baseline(c.y0, line, t)), t, if missing { muted } else { ink });
        }
        if let Some(t) = &laid.right {
            let at = if laid.stacked { Point::new(c.x0, baseline(c.y0 + line, line, t)) } else { Point::new((c.x1 - t.width).round(), baseline(c.y0, line, t)) };
            out.b.text(Key::of(("bars", "caption-right")), at, t, muted);
        }
        if laid.cut {
            out.area(BarTarget::Caption, c);
        }
    }

    if let Some(ticks) = &l.ticks {
        let a = l.axes[0];
        let ty = ticks.top;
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
        if let Some((x, unit)) = &l.axis_unit {
            out.b.text(Key::of(("bars", "axis-unit")), Point::new(*x, baseline(ty + ticks.height, cx.ty(scene_style::TypeRole::Label).line_height.ceil(), unit)), unit, muted);
        }
    }
}

fn heads(l: &BarsLayout, h: Rect, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let st = &cx.styles.bars;
    let band = Rect::new(h.x0, (h.y1 - st.head_height).max(h.y0), h.x1, h.y1);
    let mid = f32::midpoint(band.y0, band.y1);
    for (k, head) in l.heads.iter().enumerate() {
        let key = Key::of(("bars", "head", k));
        if let Some(t) = &head.text {
            out.b.text(key, Point::new(head.x, baseline(band.y0, band.height(), t)), t, head.ink);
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

fn head_cue(l: &BarsLayout, state: &BarsState, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let (Some(h), Some(BarTarget::Head(hovered))) = (l.head_rect, &state.list.hover) else { return };
    let band = Rect::new(h.x0, (h.y1 - cx.styles.bars.head_height).max(h.y0), h.x1, h.y1);
    let y = f32::midpoint(band.y0, band.y1);
    let cues: Vec<(usize, f32, bool)> = l.heads.iter().enumerate().filter(|(_, head)| head.head == Some(*hovered)).filter_map(|(k, head)| head.cue.map(|(x, d)| (k, x, d == Direction::Descending))).collect();
    if cues.is_empty() {
        return;
    }
    let stamp = drawn_stamp((y.to_bits(), cues.iter().map(|&(k, x, down)| (k, x.to_bits(), down)).collect::<Vec<_>>()));
    out.group(Key::of(("bars", "head cue")), stamp, |out| {
        for &(k, x, down) in &cues {
            widget_core::paint::sort_cue(out, Key::of(("bars", "head cue", k)), Point::new(x, y), down, cx);
        }
    });
}

fn plain(out: &mut Out<BarTarget>, rk: &str, n: &mut u32, m: &Mark, cx: &Ctx<'_>) {
    let mut next_key = |kind: &'static str| {
        *n += 1;
        Key::of(("bars", rk, kind, *n))
    };
    match m {
        Mark::Focus { rect } => focus_ring(out, next_key("focus"), *rect, cx),
        Mark::Rule { rect, role } => out.b.rect(next_key("rule"), *rect, &RectStyle::fill(cx.ink(*role))),
        Mark::Art { rect, art: a, alone: false } if !a.is_flag() => {
            widget_core::art::trimmed_icon(out, next_key("art"), *rect, a, 1.0, cx);
        }
        Mark::Art { rect, art: a, alone: false } => flag(out, next_key("art"), *rect, a, cx),
        Mark::Art { rect, art: a, alone: true } => flag_alone(out, next_key("art"), *rect, a, cx),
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

fn row(l: &BarsLayout, p: &Placed, bars: &[Option<Key>], rows: Rect, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
    let rk = p.key.as_str();
    let mut n = p.head as u32;
    for m in &p.marks[p.head..] {
        plain(out, rk, &mut n, m, cx);
    }
    let mut next_key = |kind: &'static str| {
        n += 1;
        Key::of(("bars", rk, kind, n))
    };
    for (ai, key) in bars.iter().enumerate().take(l.axes.len()) {
        let Some(key) = *key else { continue };
        let slot = out.b.select_slot(key);
        out.b.set_slot(slot);
        let within = segmented(&p.marks, ai).then_some(key);
        let mut rest = &p.marks[..];
        while let Some((m, after)) = rest.split_first() {
            let Mark::Own(Some(t)) = m else {
                on_axis(l, ai, m, rows, (within, None), &mut next_key, out);
                rest = after;
                continue;
            };
            let end = after.iter().position(|m| matches!(m, Mark::Own(_))).unwrap_or(after.len());
            let (run, tail) = after.split_at(end);
            if run.iter().any(|m| m.axis() == Some(ai)) {
                let from = run.iter().find_map(|m| if let Mark::From(d) = m { Some(drill(d, cx)) } else { None });
                let gone = run.iter().any(|m| matches!(m, Mark::Leaving));
                let mut part_key = |kind: &'static str| match t {
                    BarTarget::Part(_, part) if kind == "bar" => Key::of(("bars", rk, if gone { "gone" } else { "part" }, &**part)),
                    _ => next_key(kind),
                };
                let reach = if matches!(t, BarTarget::Row(_)) { Reach::EXACT } else { Reach::EXACT.span_y(0.0, p.height) };
                out.owned(t.clone(), reach, |out| {
                    for m in run {
                        on_axis(l, ai, m, rows, (within, from), &mut part_key, out);
                    }
                });
            }
            rest = tail;
        }
    }
}

fn drill(d: &crate::layout::Drill, cx: &Ctx<'_>) -> (Rect, Phases) {
    let m = &cx.tokens.motion;
    let (first, second) = if d.out { (m.split, m.widen) } else { (m.widen, m.split) };
    (d.from, Phases { via: d.via.to_array(), tint: d.tint, tint_first: d.out, first, second })
}

fn on_axis(l: &BarsLayout, ai: usize, m: &Mark, rows: Rect, (within, from): (Option<Key>, Option<(Rect, Phases)>), next_key: &mut impl FnMut(&'static str) -> Key, out: &mut Out<BarTarget>) {
    match m {
        Mark::Bar { axis, rect, colour, corners, radius, sign } if *axis == ai => {
            let a = l.axes[ai];
            let half = match (*sign, a.sign > 0.0) {
                (Sign::Any, _) => None,
                (Sign::Positive, true) | (Sign::Negative, false) => Some(Rect::new(a.origin, rows.y0, rows.x1, rows.y1)),
                (Sign::Positive, false) | (Sign::Negative, true) => Some(Rect::new(rows.x0, rows.y0, a.origin, rows.y1)),
            };
            if let Some(h) = half {
                let c = out.b.clip(h);
                out.b.set_clip(c);
            }
            let key = next_key("bar");
            if let Some(bar) = within {
                out.eased(Eased::rect(key.child("eased"), bar, *rect).entering(from.map(|f| f.0)).phased(from.map(|f| f.1)));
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
