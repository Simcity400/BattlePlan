use scene_marks::{ClipId, Color, Corners, Key, Node, Paint, Point, Reach, Rect, RectStyle, Role, Tween};
use widget_core::art::art;
use widget_core::body::{Body, EmptyReason, StateText};
use widget_core::ctx::{Ctx, baseline};
use widget_core::family::Skeleton;
use widget_core::out::{Moving, Out};
use widget_core::paint::{focus_ring, hatch, partial_tab, ramp_id};
use widget_core::project::{Projection, Window};

use crate::lanes::layout::{DateChip, LaneTarget, LanesLayout, LanesState, PlacedLane, PlacedTile, TileLook};
use crate::lanes::model::LanesModel;
use crate::legend;

const LANES_EMPTY: &str = "Nothing to show at this date.";

pub fn list_key() -> Key {
    Key::of(("heat-lanes", "list"))
}

fn lanes_slot() -> Key {
    Key::of(("heat-lanes", "slot", "lanes"))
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
    Rect::new(g.body.x0, g.rows_top, g.body.x1, g.rows_top + g.viewport)
}

fn plot_clip(l: &LanesLayout) -> Rect {
    let g = &l.geo;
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
    let x = f32::midpoint(r.x0, r.x1) - f32::midpoint(chip.text.width, 0.0);
    out.b.text(key.child("text"), Point::new(x.round(), baseline(r.y0, r.height(), &chip.text)), &chip.text, ink);
}

pub fn marks(model: &LanesModel, l: &LanesLayout, state: &LanesState, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let g = &l.geo;
    if l.visible.is_empty() && model.spec.0.gaps.is_empty() {
        out.clock(model.hour);
        let message = model.spec.0.empty.as_deref().unwrap_or(LANES_EMPTY).to_owned();
        let body = Body::Empty { reason: EmptyReason::Nothing { message: Some(message.clone()), partial: false } };
        let text = StateText { title: Some(message), ..StateText::default() };
        widget_core::states::marks(&body, &text, Skeleton::Rows, g.body, cx, out);
        return;
    }
    out.moving(Moving { key: lanes_slot(), x: 0.0, y: g.rows_top - l.scroll, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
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
        out.group(Key::of(("heat-lanes", "done", rk)), p.done_stamp, |out| done(l, p, cx, out));
        out.group(Key::of(("heat-lanes", "live", rk)), p.live_stamp, |out| live(l, p, cx, out));
    }
    out.group(Key::of(("heat-lanes", "playhead-rule")), l.chrome, |out| playhead(l, cx, out));
    out.group(Key::of(("heat-lanes", "over")), l.overlay, |out| over(model, l, state, cx, out));
}

fn chrome(l: &LanesLayout, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let g = &l.geo;
    select(out, body_slot(), None);
    if let Some(leg) = g.legend {
        out.b.rect(Key::of(("heat-lanes", "legend-rule")), Rect::new(g.body.x0, leg.y1 - cx.hairline(), g.body.x1, leg.y1), &RectStyle::fill(cx.ink(st.legend_rule)));
    }
    legend::draw(out, Key::of(("heat-lanes", "legend")), &l.legend_marks.marks, cx);
    out.b.rect(Key::of(("heat-lanes", "axis-rule")), Rect::new(g.body.x0, g.axis.y0, g.body.x1, g.axis.y0 + cx.hairline()), &RectStyle::fill(cx.ink(st.axis_rule)));
    let muted = cx.ink(st.muted_ink);
    for (i, (x, t)) in l.ticks.iter().enumerate() {
        out.b.text(Key::of(("heat-lanes", "tick", i)), Point::new(*x, baseline(g.axis.y0, g.axis.height(), t)), t, muted);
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

fn tile_marks(out: &mut Out<LaneTarget>, key: Key, t: &PlacedTile, track: Rect, l: &LanesLayout, cx: &Ctx<'_>) {
    let kind = legend::kind_of(l.census.span.ramp);
    let rect = t.rect;
    let (radius, corners) = tile_rounding(rect.from, track, cx);
    match &t.look {
        TileLook::Track | TileLook::Nothing => {
            out.area(t.target.clone(), rect);
        }
        _ => {
            out.owned(t.target.clone(), Reach::EXACT, |out| match &t.look {
                TileLook::Ramp { t: at, hatch: h } => {
                    out.b.rect(key, rect, &RectStyle::paint(Paint::Ramp { ramp: ramp_id(kind), t: (*at).into(), alpha: 1.0 }).radius(radius).corners(corners));
                    if *h {
                        out.b.hatch(key.child("hatch"), rect, &hatch(cx, 0.0));
                    }
                }
                TileLook::Hatch => out.b.hatch(key, rect, &hatch(cx, 0.0)),
                TileLook::Fill(c) => out.b.rect(key, rect, &RectStyle::fill(*c).radius(radius).corners(corners)),
                TileLook::Stripes { stripes, rest } => {
                    let single = stripes.len() == 1 && rest.is_none();
                    for (i, (y0, y1, c)) in stripes.iter().enumerate() {
                        let r = rect.map(|r| Rect::new(r.x0, *y0, r.x1, *y1));
                        let style = if single { RectStyle::fill(*c).radius(radius).corners(corners) } else { RectStyle::fill(*c) };
                        out.b.rect(key.child(i), r, &style);
                    }
                    if let Some((y0, y1)) = rest {
                        out.b.hatch(key.child("rest"), rect.map(|r| Rect::new(r.x0, *y0, r.x1, *y1)), &hatch(cx, 0.0));
                    }
                }
                TileLook::Track | TileLook::Nothing => {}
            });
        }
    }
}

fn tile_key(t: &PlacedTile) -> Key {
    match &t.target {
        LaneTarget::Run(k, s) => Key::of(("heat-lanes", "run", k.as_str(), *s, t.part)),
        LaneTarget::Hole(k, s) => Key::of(("heat-lanes", "hole", k.as_str(), *s)),
        LaneTarget::Lane(k) | LaneTarget::Readout(k) => Key::of(("heat-lanes", "tile", k.as_str())),
    }
}

fn done(l: &LanesLayout, p: &PlacedLane, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let g = &l.geo;
    let rk = p.key.as_str();
    let k = |part: &'static str| Key::of(("heat-lanes", rk, part));
    select(out, lanes_slot(), Some(rows_clip(l)));
    if let Some(t) = &p.section {
        out.b.text(k("section"), Point::new(g.body.x0, baseline(p.top, p.height, t)), t, cx.ink(st.muted_ink));
        out.b.node_in(Node::new(k("node"), Role::Label, Rect::new(g.body.x0, p.top, g.body.x1, p.top + p.height)).name(p.spoken.0.clone()), list_key());
        select(out, body_slot(), None);
        return;
    }
    if let Some((r, a)) = &p.art {
        art(out, k("art"), *r, a, st.flag_radius, cx);
    }
    if let Some((x, t, ink)) = &p.name {
        out.b.text(k("name"), Point::new(x.round(), baseline(p.top, p.height, t)), t, *ink);
    }
    if let Some(x) = p.name_tab {
        partial_tab(out, k("name-tab"), x, f32::midpoint(p.top, p.top + p.height), cx);
    }
    out.area(LaneTarget::Lane(p.key.clone()), Rect::new(g.body.x0, p.top, g.name_x1, p.top + p.height));
    out.b.rect(k("track"), p.track, &RectStyle::fill(cx.ink(st.track_ground)).radius(st.tile_radius));
    select(out, lanes_slot(), Some(plot_clip(l)));
    for t in &p.done {
        tile_marks(out, tile_key(t), t, p.track, l, cx);
    }
    select(out, body_slot(), None);
}

fn live(l: &LanesLayout, p: &PlacedLane, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    if p.section.is_some() {
        return;
    }
    let g = &l.geo;
    let rk = p.key.as_str();
    let k = |part: &'static str| Key::of(("heat-lanes", rk, part));
    select(out, lanes_slot(), Some(plot_clip(l)));
    for t in &p.live {
        tile_marks(out, tile_key(t), t, p.track, l, cx);
    }
    select(out, lanes_slot(), Some(rows_clip(l)));
    if let Some(ro) = &p.readout {
        let kind = legend::kind_of(l.census.span.ramp);
        if let Some((r, look)) = &ro.swatch {
            let radius = cx.radius(cx.styles.legend.swatch_radius).min(cx.styles.legend.swatch_radius_max);
            match look {
                TileLook::Ramp { t, hatch: h } => {
                    out.b.rect(k("swatch"), *r, &RectStyle::paint(Paint::Ramp { ramp: ramp_id(kind), t: (*t).into(), alpha: 1.0 }).radius(radius));
                    if *h {
                        out.b.hatch(k("swatch-hatch"), *r, &hatch(cx, radius));
                    }
                }
                TileLook::Fill(c) => out.b.rect(k("swatch"), *r, &RectStyle::fill(*c).radius(radius)),
                TileLook::Stripes { stripes, rest } => {
                    let c = stripes.iter().max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0))).map_or(cx.ink(st.track_ground), |s| s.2);
                    out.b.rect(k("swatch"), *r, &RectStyle::fill(c).radius(radius));
                    if rest.is_some() {
                        out.b.hatch(k("swatch-hatch"), *r, &hatch(cx, radius));
                    }
                }
                TileLook::Hatch => out.b.hatch(k("swatch"), *r, &hatch(cx, radius)),
                TileLook::Track | TileLook::Nothing => out.b.rect(k("swatch"), *r, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(cx.hairline(), cx.ink(st.track_ground))),
            }
        }
        if let Some((x, t, ink)) = &ro.text {
            out.b.text(k("readout"), Point::new(x.round(), baseline(p.top, p.height, t)), t, *ink);
        }
        if let Some((x, t, ink)) = &ro.secondary {
            out.b.text(k("readout-sec"), Point::new(x.round(), baseline(p.top, p.height, t)), t, *ink);
        }
        if let Some(x) = ro.tab {
            partial_tab(out, k("readout-tab"), x, f32::midpoint(p.top, p.top + p.height), cx);
        }
        if let Some(m) = &ro.missing {
            if let Some(h) = m.hatch {
                out.b.hatch(k("readout-hatch"), h, &hatch(cx, cx.radius(cx.styles.missing.stub_radius)));
            }
            if let Some((x, t, ink)) = &m.words {
                out.b.text(k("readout-words"), Point::new(x.round(), baseline(p.top, p.height, t)), t, *ink);
            }
        }
        out.area(LaneTarget::Readout(p.key.clone()), ro.rect);
    }
    let node = Node::new(k("node"), Role::ListItem, Rect::new(g.body.x0, p.top, g.body.x1, p.top + p.height)).name(p.spoken.0.clone()).value(p.spoken.1.clone(), p.spoken.2.clone());
    out.b.node_in(node, list_key());
    select(out, body_slot(), None);
}

fn row_band(model: &LanesModel, l: &LanesLayout, lane: &widget_core::model::RowKey) -> Option<Rect> {
    let i = model.lanes.position(lane)?;
    let (top, h) = l.tops.get(i).copied()?;
    Some(Rect::new(l.geo.body.x0, top, l.geo.body.x1, top + h))
}

fn under(model: &LanesModel, l: &LanesLayout, state: &LanesState, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let rows = l.rows(model);
    select(out, lanes_slot(), Some(rows_clip(l)));
    let shown = [(state.list.pinned.clone(), st.selected_band), (state.list.hover.clone().filter(|h| state.list.pinned.as_ref().is_none_or(|p| p.lane() != h.lane())), st.hover_band)];
    for (n, (t, role)) in shown.iter().enumerate() {
        let Some(t) = t.as_ref().filter(|t| widget_core::Rows::position(&rows, t).is_some()) else { continue };
        if let Some(r) = row_band(model, l, t.lane()) {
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
        select(out, lanes_slot(), Some(plot_clip(l)));
        let h = hatch(cx, 0.0);
        for (i, r) in l.gap_bridges.iter().enumerate() {
            out.b.hatch(Key::of(("heat-lanes", "gap-bridge", i)), *r, &h);
        }
    }
    if let Some((hx, chip)) = &l.hover_chip {
        let half = f32::midpoint(st.playhead_width, 0.0);
        let x = hx.round();
        select(out, body_slot(), None);
        out.b.rect(Key::of(("heat-lanes", "crosshair")), Rect::new(x - half, g.rows_top, x + half, g.axis.y0), &RectStyle::fill(cx.ink(st.crosshair)));
        draw_date_chip(Key::of(("heat-lanes", "hover-chip")), chip, cx.ink(st.hover_chip_plate), cx.ink(st.hover_chip_ink), false, cx, out);
    }
    if state.list.keyboard
        && let Some(t) = valid(&state.list.focus)
        && let Some(r) = row_band(model, l, t.lane())
    {
        select(out, lanes_slot(), Some(rows_clip(l)));
        focus_ring(out, Key::of(("heat-lanes", "focus")), r, cx);
    }
    select(out, body_slot(), None);
}
