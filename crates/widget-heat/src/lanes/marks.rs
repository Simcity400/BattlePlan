use scene_marks::{ClipId, Color, Corners, Key, Node, Paint, Point, Reach, Rect, RectStyle, Role, Tween};
use widget_core::art::art;
use widget_core::ctx::{Ctx, baseline};
use widget_core::icons::{self, Icon};
use widget_core::out::{Eased, Moving, Out, Slide, UNSCALED};
use widget_core::paint::{focus_ring, hatch, lift_plate, ramp_id};
use widget_core::project::{Projection, Window};
use widget_core::states::{Nothing, nothing};

use crate::lanes::layout::{DateChip, LaneTarget, LanesLayout, LanesState, PlacedLane, PlacedTile, TileLook};
use crate::lanes::model::LanesModel;
use crate::legend;

pub fn list_key() -> Key {
    Key::of(("heat-lanes", "list"))
}

pub fn lane_slot(rk: &str) -> Key {
    Key::of(("heat-lanes", "slot", "lane", rk))
}

fn add_slot() -> Key {
    Key::of(("heat-lanes", "slot", "add"))
}

fn detail_slot() -> Key {
    Key::of(("heat-lanes", "slot", "detail"))
}

fn playhead_slot() -> Key {
    Key::of(("heat-lanes", "slot", "playhead"))
}

fn body_slot() -> Key {
    Key::of("body")
}

fn select(out: &mut Out<LaneTarget>, slot: Key, clip: Option<Rect>) {
    let s = out.b.select_slot(slot);
    out.b.set_slot(s);
    match clip {
        Some(r) => {
            let c = out.b.clip(r);
            out.b.set_clip(c);
        }
        None => out.b.set_clip(ClipId::WIDGET),
    }
}

fn rows_clip(l: &LanesLayout) -> Rect {
    let g = &l.geo;
    if l.drill.grow.is_some() {
        return l.drill.clip;
    }
    Rect::new(g.body.x0, g.rows_top, g.body.x1, g.rows_top + g.viewport)
}

fn plot_clip(l: &LanesLayout) -> Rect {
    let g = &l.geo;
    if l.drill.grow.is_some() {
        return Rect::new(g.plot.x0, l.drill.clip.y0, g.plot.x1, l.drill.clip.y1);
    }
    Rect::new(g.plot.x0, g.rows_top, g.plot.x1, g.rows_top + g.viewport)
}

fn draw_date_chip(key: Key, chip: &DateChip, plate: Color, ink: Color, edged: bool, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let mut style = RectStyle::fill(plate).radius(st.date_chip_radius);
    if edged {
        style = style.stroke(cx.hairline(), cx.ink(st.date_chip_rule));
    }
    out.b.rect(key.child("plate"), chip.rect, &style);
    let r = chip.rect;
    let x = r.x0 + st.date_chip_pad;
    for (i, (text, at)) in chip.date.parts.iter().enumerate() {
        out.b.text(key.child(("text", i)), Point::new((x + at).round(), baseline(r.y0, r.height(), text)), text, ink);
    }
}

pub fn marks(model: &LanesModel, l: &LanesLayout, state: &LanesState, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let g = &l.geo;
    let st = &cx.styles.heat_lanes;
    if l.visible.is_empty() && model.spec.0.gaps.is_empty() && model.lanes.is_empty() {
        let said = Nothing { said: model.spec.0.empty.as_deref(), ranked: false };
        nothing("heat-lanes", model.hour, &said, g.body, cx, out);
        return;
    }
    let span = (g.end - g.start) as f32 + 1.0;
    let at = |x: f32| {
        let w = g.plot.width();
        if w > 0.0 { (x - g.plot.x0) / w * span } else { 0.0 }
    };
    let window = Window { px: (g.plot.x0, g.plot.x1), data: Tween::from((0.0, span)), origin: 0.0 };
    out.project(Projection { key: playhead_slot(), x: Some(window), y: None, point: Some(Tween::new(Point::new(at(l.playhead.from), 0.0), Point::new(at(l.playhead.to), 0.0))), fade: None, opacity: 1.0 });
    out.still();
    out.node(Node::new(list_key(), Role::List, rows_clip(l)).hour(model.hour));
    out.group(Key::of(("heat-lanes", "chrome")), l.chrome, |out| chrome(l, cx, out));
    out.group(Key::of(("heat-lanes", "under")), l.overlay, |out| under(model, l, state, cx, out));
    for p in &l.visible {
        let rk = p.key.as_str();
        let slot = lane_slot(rk);
        match state.drag.as_ref().filter(|_| p.lifted) {
            Some(d) => {
                let y = (d.at.y - d.grab).clamp(g.rows_top - f32::midpoint(p.height, 0.0), g.rows_top + g.viewport - f32::midpoint(p.height, 0.0));
                out.moving(Moving { key: slot, x: 0.0, y, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
            }
            None => {
                let arrived = l.drill.arrived.contains(&p.key);
                let enter = match l.drill.entering.contains(&p.key) {
                    true => Some((Point::new(0.0, g.rows_top + p.top + l.drill.shift), UNSCALED)),
                    false => arrived.then(|| (Point::new(0.0, if p.index == 0 { g.rows_top - p.height } else { g.rows_top + g.extent.max(g.viewport) }), UNSCALED)),
                };
                let lift = arrived.then(|| slot.child("plate"));
                let lane = out.slide(Slide { key: slot, at: Point::new(0.0, g.rows_top + p.top), offset: Point::new(0.0, -l.scroll), enter, leave: None, lift, opacity: 1.0 });
                if let Some(plate) = lift {
                    let s = out.b.select_slot(plate);
                    out.b.set_slot(s);
                    let clip = out.b.clip(rows_clip(l));
                    out.b.set_clip(clip);
                    lift_plate(out, plate, Rect::new(g.body.x0, 0.0, g.body.x1, p.height), cx);
                    out.b.set_slot(lane);
                }
            }
        }
        if p.lifted {
            lift_plate(out, slot.child("lift"), Rect::new(g.body.x0, 0.0, g.body.x1, p.height), cx);
        }
        out.group(Key::of(("heat-lanes", "done", rk)), p.done_stamp, |out| done(l, p, cx, out));
        out.group(Key::of(("heat-lanes", "live", rk)), p.live_stamp, |out| live(l, p, cx, out));
    }
    if let Some((top, text)) = &l.add {
        out.moving(Moving { key: add_slot(), x: 0.0, y: g.rows_top + top, offset: -l.scroll, glide: true, axis: None, opacity: 1.0 });
        let hovered = state.list.hover == Some(LaneTarget::Add);
        let ink = if hovered { cx.ink(st.name_ink) } else { cx.ink(st.muted_ink) };
        let clip = rows_clip(l);
        let stamp = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            ([clip.x0, clip.y0, clip.x1, clip.y1, g.body.x0, st.add_height, text.width].map(f32::to_bits), ink.0).hash(&mut h);
            scene_marks::Stamp::of(h.finish())
        };
        out.group(Key::of(("heat-lanes", "add-group")), stamp, |out| {
            let c = out.b.clip(clip);
            out.b.set_clip(c);
            let h = st.add_height;
            let r = Rect::new(g.body.x0, 0.0, g.body.x0 + text.width, h);
            out.b.text(Key::of(("heat-lanes", "add")), Point::new(g.body.x0, baseline(0.0, h, text)), text, ink);
            out.area(LaneTarget::Add, r);
            out.b.node_in(Node::new(Key::of(("heat-lanes", "add-node")), Role::Button, r).name(crate::lanes::layout::ADD.to_owned()), list_key());
        });
    }
    out.still();
    for (i, (p, from)) in l.drill.leaving.iter().enumerate() {
        let slot = lane_slot(p.key.as_str());
        out.slide(Slide { key: slot, at: Point::new(0.0, from + l.drill.shift), offset: Point::new(0.0, 0.0), enter: Some((Point::new(0.0, *from), UNSCALED)), leave: None, lift: None, opacity: 1.0 });
        out.group(Key::of(("heat-lanes", "leaving", i)), p.done_stamp, |out| ghost(l, p, cx, out));
    }
    if let Some(d) = &l.detail {
        let to = d.area;
        out.slide(Slide::growing(detail_slot(), l.drill.grow.unwrap_or(to), to));
        out.group(Key::of(("heat-lanes", "scores")), l.drill.detail_stamp, |out| {
            select(out, detail_slot(), None);
            crate::lanes::scores::marks(d, cx, out);
        });
    }
    if let Some((d, stamp)) = &l.drill.leaving_detail {
        let slot = Key::of(("heat-lanes", "slot", "leaving-detail"));
        out.slide(Slide { key: slot, at: Point::new(0.0, l.drill.shift), offset: Point::new(0.0, 0.0), enter: Some((Point::new(0.0, 0.0), UNSCALED)), leave: None, lift: None, opacity: 1.0 });
        out.group(Key::of(("heat-lanes", "leaving-detail")), *stamp, |out| {
            select(out, slot, Some(l.drill.clip));
            crate::lanes::scores::drawing(d, cx, out);
        });
    }
    out.group(Key::of(("heat-lanes", "playhead-rule")), l.chrome, |out| playhead(l, cx, out));
    out.group(Key::of(("heat-lanes", "over")), l.overlay, |out| over(model, l, state, cx, out));
}

fn chrome(l: &LanesLayout, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let g = &l.geo;
    select(out, body_slot(), None);
    legend::draw(out, Key::of(("heat-lanes", "legend")), &l.legend_marks.marks, cx);
    for (rect, id, hidden) in &l.legend_marks.hits {
        let key = Key::of(("heat-lanes", "legend-entry", &**id));
        out.area(LaneTarget::Legend(id.clone()), *rect);
        let label = l.legend.entries.iter().find(|e| e.id.as_ref() == Some(id)).map_or(if *hidden { crate::legend::MORE } else { widget_core::paint::FEWER }, |e| e.label.as_str());
        out.node(widget_core::legend_toggle::node(key, *rect, label, *hidden));
    }
    let grid = cx.ink(st.grid_rule);
    for (i, x) in l.grid.iter().enumerate() {
        out.b.rect(Key::of(("heat-lanes", "grid", i)), Rect::new(*x, g.rows_top, *x + cx.hairline(), g.axis.y0), &RectStyle::fill(grid));
    }
    out.b.rect(Key::of(("heat-lanes", "axis-rule")), Rect::new(g.plot.x0, g.axis.y0, g.plot.x1, g.axis.y0 + cx.hairline()), &RectStyle::fill(cx.ink(st.axis_rule)));
    let muted = cx.ink(st.muted_ink);
    for (i, t) in l.ticks.iter().enumerate() {
        out.b.text(Key::of(("heat-lanes", "tick", i)), Point::new(t.x, baseline(g.axis.y0, g.axis.height(), &t.text)), &t.text, muted);
    }
    if let Some(chip) = &l.playhead_chip {
        draw_date_chip(Key::of(("heat-lanes", "playhead-chip")), chip, cx.ink(st.date_chip_plate), cx.ink(st.date_chip_ink), true, cx, out);
    }
}

fn playhead(l: &LanesLayout, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let g = &l.geo;
    let half = f32::midpoint(st.playhead_width, 0.0);
    let ph_clip = Rect::new(g.plot.x0 - half, g.rows_top, g.plot.x1 + half, g.axis.y0);
    select(out, playhead_slot(), Some(ph_clip));
    out.b.rect(Key::of(("heat-lanes", "playhead")), Rect::new(-half, g.rows_top, half, g.axis.y0), &RectStyle::fill(cx.ink(st.playhead_rule)));
    select(out, body_slot(), None);
}

fn tile_rounding(rect: Rect, track: Rect, cx: &Ctx<'_>) -> (f32, Corners) {
    let r = cx.styles.heat_lanes.tile_radius;
    let eps = cx.hairline();
    let left = rect.x0 <= track.x0 + eps;
    let right = rect.x1 >= track.x1 - eps;
    match (left, right) {
        (true, true) => (r, Corners::ROUND),
        (true, false) => (r, Corners::ROUND_LEFT),
        (false, true) => (r, Corners::ROUND_RIGHT),
        (false, false) => (0.0, Corners::SQUARE),
    }
}

fn ghost(l: &LanesLayout, p: &PlacedLane, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let rk = p.key.as_str();
    let slot = lane_slot(rk);
    let k = |part: &'static str| Key::of(("heat-lanes", "leaving", rk, part));
    select(out, slot, Some(l.drill.clip));
    if let Some((r, a)) = &p.art {
        art(out, k("art"), *r, a, st.flag_radius, cx);
    }
    if let Some((x, band, t, ink)) = &p.name {
        out.b.text(k("name"), Point::new(x.round(), baseline(0.0, *band, t)), t, *ink);
    }
    out.b.rect(k("track"), p.track, &RectStyle::fill(Color::TRANSPARENT).radius(st.tile_radius).stroke(cx.hairline(), cx.ink(st.track_ground)));
    for (i, t) in p.done.iter().chain(&p.live).enumerate() {
        draw_tile(out, Key::of(("heat-lanes", "leaving", rk, "tile", i)), t, p.track, l, cx);
    }
    if let Some((x, t, ink)) = p.readout.as_ref().and_then(|ro| ro.text.as_ref().map(|text| (ro.rect, text))).map(|(r, (x, t, ink))| ((Point::new(x.round(), baseline(r.y0, r.height(), t))), t, *ink)) {
        out.b.text(k("readout"), x, t, ink);
    }
    select(out, body_slot(), None);
}

fn draw_tile(out: &mut Out<LaneTarget>, key: Key, t: &PlacedTile, track: Rect, l: &LanesLayout, cx: &Ctx<'_>) {
    let kind = legend::kind_of(l.census.span.ramp);
    let rect = t.rect;
    let (radius, corners) = tile_rounding(rect.from, track, cx);
    match &t.look {
        TileLook::Ramp { t: at } if l.census.span.ramp == crate::scale::Ramp::Status => {
            out.b.rect(key, rect, &legend::shade(crate::scale::Ramp::Status, *at, cx).radius(radius).corners(corners));
        }
        TileLook::Ramp { t: at } => {
            out.b.rect(key, rect, &RectStyle::paint(Paint::Ramp { ramp: ramp_id(kind), t: (*at).into(), alpha: 1.0 }).radius(radius).corners(corners));
        }
        TileLook::Shade(ramp, at) => out.b.rect(key, rect, &legend::shade(*ramp, *at, cx).radius(radius).corners(corners)),
        TileLook::Hatch => out.b.hatch(key, rect, &hatch(cx, 0.0)),
        TileLook::Missing => {
            out.b.rect(key, rect, &RectStyle::fill(cx.ink(cx.styles.missing.hatch_ground)).radius(radius).corners(corners));
            legend::missing_hatch(out, key.child("hatch"), rect, radius, cx);
        }
        TileLook::Fill(c) => out.b.rect(key, rect, &RectStyle::fill(*c).radius(radius).corners(corners)),
        TileLook::Track | TileLook::Nothing => {}
    }
}

fn tile_marks(out: &mut Out<LaneTarget>, key: Key, slot: Key, t: &PlacedTile, track: Rect, l: &LanesLayout, cx: &Ctx<'_>) {
    let rect = t.rect;
    match &t.look {
        TileLook::Track | TileLook::Nothing => {
            out.area(t.target.clone(), rect);
        }
        _ => {
            let shade = match t.look {
                TileLook::Ramp { t } | TileLook::Shade(_, t) => Tween::from(t),
                _ => Tween::from(0.0),
            };
            out.eased(Eased { shade, ..Eased::rect(key.child("eased"), slot, rect) });
            out.owned(t.target.clone(), Reach::EXACT, |out| draw_tile(out, key, t, track, l, cx));
            out.b.select_slot(slot);
        }
    }
}

fn tile_key(t: &PlacedTile) -> Key {
    match &t.target {
        LaneTarget::Run(k, s) => Key::of(("heat-lanes", "run", k.as_str(), *s, t.part)),
        LaneTarget::Hole(k, s) => Key::of(("heat-lanes", "hole", k.as_str(), *s)),
        LaneTarget::Lane(k) | LaneTarget::Readout(k) | LaneTarget::Remove(k) => Key::of(("heat-lanes", "tile", k.as_str())),
        LaneTarget::Add => Key::of(("heat-lanes", "tile", "add")),
        LaneTarget::Legend(id) => Key::of(("heat-lanes", "legend-hit", &**id)),
    }
}

fn done(l: &LanesLayout, p: &PlacedLane, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let g = &l.geo;
    let rk = p.key.as_str();
    let slot = lane_slot(rk);
    let k = |part: &'static str| Key::of(("heat-lanes", rk, part));
    let clip = if p.lifted { None } else { Some(rows_clip(l)) };
    select(out, slot, clip);
    if let Some(t) = &p.section {
        out.b.text(k("section"), Point::new(g.body.x0, baseline(0.0, p.height, t)), t, cx.ink(st.muted_ink));
        out.b.node_in(Node::new(k("node"), Role::Label, Rect::new(g.body.x0, 0.0, g.body.x1, p.height)).name(p.spoken.0.clone()), list_key());
        select(out, body_slot(), None);
        return;
    }
    if let Some((r, a)) = &p.art {
        art(out, k("art"), *r, a, st.flag_radius, cx);
    }
    if let Some((x, band, t, ink)) = &p.name {
        out.b.text(k("name"), Point::new(x.round(), baseline(0.0, *band, t)), t, *ink);
    }
    out.area(LaneTarget::Lane(p.key.clone()), p.name_band);
    if p.remove.width() > 0.0 {
        out.area(LaneTarget::Remove(p.key.clone()), p.remove);
    }
    out.b.rect(k("track"), p.track, &RectStyle::fill(Color::TRANSPARENT).radius(st.tile_radius).stroke(cx.hairline(), cx.ink(st.track_ground)));
    let clip = if p.lifted { None } else { Some(plot_clip(l)) };
    select(out, slot, clip);
    for t in &p.done {
        tile_marks(out, tile_key(t), slot, t, p.track, l, cx);
    }
    select(out, body_slot(), None);
}

fn live(l: &LanesLayout, p: &PlacedLane, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    if p.section.is_some() {
        return;
    }
    let g = &l.geo;
    let rk = p.key.as_str();
    let slot = lane_slot(rk);
    let k = |part: &'static str| Key::of(("heat-lanes", rk, part));
    select(out, slot, if p.lifted { None } else { Some(plot_clip(l)) });
    for t in &p.live {
        tile_marks(out, tile_key(t), slot, t, p.track, l, cx);
    }
    select(out, slot, if p.lifted { None } else { Some(rows_clip(l)) });
    if let Some(ro) = &p.readout {
        if let Some((x, t, ink)) = &ro.text {
            out.b.text(k("readout"), Point::new(x.round(), baseline(ro.rect.y0, ro.rect.height(), t)), t, *ink);
        }
        out.area(LaneTarget::Readout(p.key.clone()), ro.rect);
    }
    let node = Node::new(k("node"), Role::ListItem, Rect::new(g.body.x0, 0.0, g.body.x1, p.height)).name(p.spoken.0.clone()).value(p.spoken.1.clone(), p.spoken.2.clone());
    out.b.node_in(node, list_key());
    select(out, body_slot(), None);
}

fn row_band(model: &LanesModel, l: &LanesLayout, lane: &widget_core::model::RowKey) -> Option<Rect> {
    let i = model.lanes.position(lane)?;
    let (top, h) = l.tops.get(i).copied()?;
    let y = l.geo.rows_top + top - l.scroll;
    Some(Rect::new(l.geo.body.x0, y, l.geo.body.x1, y + h))
}

fn under(model: &LanesModel, l: &LanesLayout, state: &LanesState, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    if state.drag.as_ref().is_some_and(|d| d.moved) {
        return;
    }
    let rows = l.rows(model);
    select(out, body_slot(), Some(rows_clip(l)));
    let shown = [(state.list.pinned.clone(), st.selected_band), (state.list.hover.clone().filter(|h| state.list.pinned.as_ref().is_none_or(|p| p.lane() != h.lane())), st.hover_band)];
    for (n, (t, role)) in shown.iter().enumerate() {
        let Some(t) = t.as_ref().filter(|t| widget_core::Rows::position(&rows, t).is_some()) else { continue };
        if let Some(r) = t.lane().and_then(|lane| row_band(model, l, lane)) {
            out.b.rect(Key::of(("heat-lanes", "band", n)), r, &RectStyle::fill(cx.ink(*role)).radius(st.row_band_radius));
        }
    }
    select(out, body_slot(), None);
}

fn over(model: &LanesModel, l: &LanesLayout, state: &LanesState, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let g = &l.geo;
    let rows = l.rows(model);
    let valid = |t: &Option<LaneTarget>| t.clone().filter(|t| widget_core::Rows::position(&rows, t).is_some());
    if !l.gap_bridges.is_empty() {
        select(out, body_slot(), Some(plot_clip(l)));
        let h = hatch(cx, 0.0);
        for (i, r) in l.gap_bridges.iter().enumerate() {
            out.b.hatch(Key::of(("heat-lanes", "gap-bridge", i)), *r, &h);
        }
    }
    if let (Some((_, hx)), Some(chip)) = (l.hover, &l.hover_chip) {
        let half = f32::midpoint(st.playhead_width, 0.0);
        let x = hx.round();
        select(out, body_slot(), None);
        out.b.rect(Key::of(("heat-lanes", "crosshair")), Rect::new(x - half, g.rows_top, x + half, g.axis.y0), &RectStyle::fill(cx.ink(st.crosshair)));
        draw_date_chip(Key::of(("heat-lanes", "hover-chip")), chip, cx.ink(st.hover_chip_plate), cx.ink(st.hover_chip_ink), false, cx, out);
    }
    let dragging = state.drag.as_ref().is_some_and(|d| d.moved);
    if !dragging
        && !model.spec.0.drilled()
        && let Some(lane) = state.list.hover.as_ref().and_then(LaneTarget::lane)
        && let Some(r) = row_band(model, l, lane)
        && let Some(p) = l.placed(lane)
    {
        select(out, body_slot(), Some(rows_clip(l)));
        let rect = Rect::new(p.remove.x0, r.y0 + p.remove.y0, p.remove.x1, r.y0 + p.remove.y1);
        let hot = state.list.hover == Some(LaneTarget::Remove(lane.clone()));
        let ink = if hot { cx.ink(st.name_ink) } else { cx.ink(st.muted_ink) };
        icons::draw(out, Key::of(("heat-lanes", "remove")), rect, Icon::Close, ink);
        out.b.node_in(Node::new(Key::of(("heat-lanes", "remove-node")), Role::Button, rect).name(format!("{REMOVE} {}", p.spoken.0)), list_key());
    }
    if state.list.keyboard
        && let Some(t) = valid(&state.list.focus)
        && let Some(r) = t.lane().and_then(|lane| row_band(model, l, lane))
    {
        select(out, body_slot(), Some(rows_clip(l)));
        focus_ring(out, Key::of(("heat-lanes", "focus")), r, cx);
    }
    select(out, body_slot(), None);
}

pub const REMOVE: &str = "Remove";
