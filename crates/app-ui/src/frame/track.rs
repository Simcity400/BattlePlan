use scene_controls::Kind as Button;
use scene_controls::paint::{Live, button_face};
use scene_marks::{BandEdges, BandStyle, ClipId, Color, Hatch, Key, Point, Rect, RectStyle};
use scene_style::{ChromeStyle, ColourRole};
use widget_core::Ctx;
use widget_core::date::Part;
use widget_core::out::Out;

use super::line::{self, Scale, View};
use super::{Timeline, half, mid};
use crate::components::{self as kit_ui, Kit};
use crate::menu::egui_rect;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zoom {
    held: Option<(u64, View, View)>,
    pub least: f64,
}

impl Zoom {
    pub fn view(&self, timeline: &Timeline) -> View {
        self.held.filter(|(key, ..)| *key == timeline.key).map_or_else(|| View::whole(timeline.extent), |(.., shown)| shown)
    }

    pub fn goal(&self, timeline: &Timeline) -> View {
        self.held.filter(|(key, ..)| *key == timeline.key).map_or_else(|| View::whole(timeline.extent), |(_, goal, _)| goal)
    }

    fn aim(&mut self, timeline: &Timeline, goal: View) {
        self.held = Some((timeline.key, goal.within(timeline.extent, self.least), self.view(timeline)));
    }

    pub fn step(&mut self, timeline: &Timeline, factor: f64, around: Option<(f64, f64)>) {
        let goal = self.goal(timeline);
        let (hour, fraction) = around.unwrap_or_else(|| {
            let centre = if goal.shown(timeline.position) { timeline.position } else { f64::midpoint(goal.from, goal.to) };
            (centre, (centre - goal.from) / goal.span())
        });
        self.aim(timeline, goal.zoomed_at(hour, fraction, factor, timeline.extent, self.least));
    }

    pub fn reveal(&mut self, timeline: &Timeline, hour: f64) {
        let goal = self.goal(timeline);
        let by = (hour - goal.to).max(0.0) + (hour - goal.from).min(0.0);
        if by != 0.0 {
            self.aim(timeline, View { from: goal.from + by, to: goal.to + by });
        }
    }

    pub fn ease(&mut self, timeline: &Timeline, c: &ChromeStyle, dt: f64, reduced: bool) -> bool {
        let keep = if reduced || dt <= 0.0 { 0.0 } else { (-dt * f64::from(c.line_ease_ratio)).exp() };
        self.least = f64::from(c.line_zoom_min_hours_count);
        let mut goal = self.goal(timeline).within(timeline.extent, self.least);
        let ahead_of = timeline.position > goal.from + goal.span() * f64::from(c.line_follow_ahead_ratio) && goal.to < timeline.extent.last;
        if timeline.enabled && timeline.playing && (!goal.shown(timeline.position) || ahead_of) {
            let from = timeline.position - goal.span() * f64::from(c.line_follow_behind_ratio);
            goal = View { from, to: from + goal.span() }.within(timeline.extent, self.least);
        }
        let shown = self.view(timeline).within(timeline.extent, self.least).eased(goal, keep, f64::from(c.line_snap_ratio));
        self.held = Some((timeline.key, goal, shown));
        shown != goal
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineLook {
    pub hover: Option<f32>,
    pub scrubbing: bool,
    pub hovered: bool,
    pub pressed: bool,
    pub ring: bool,
    pub trimming: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub timeline: Timeline,
    pub view: View,
    pub look: LineLook,
}

pub struct LinePaint<'a> {
    pub cx: &'a Ctx<'a>,
    pub c: &'a ChromeStyle,
    pub s: f32,
    pub dim: f32,
    pub opacity: f32,
    pub clip: ClipId,
}

fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(f32::from(color.a()) / f32::from(u8::MAX) * opacity)
}

impl LinePaint<'_> {
    fn r(&self, r: Rect) -> Rect {
        Rect::new(r.x0 * self.s, r.y0 * self.s, r.x1 * self.s, r.y1 * self.s)
    }

    fn ink(&self, role: ColourRole) -> Color {
        faded(self.cx.ink(role), self.opacity)
    }

    fn kit(&self) -> chrome_controls::scene::Paint<'_> {
        chrome_controls::scene::Paint { c: self.c, tokens: self.cx.tokens, scale: self.s, opacity: self.opacity }
    }

    pub fn track(&self, out: &mut Out<()>, Line { timeline, view, look }: &Line, tl: Rect) {
        let (c, view) = (self.c, *view);
        let geometry = Geometry::of(c, tl, view, timeline.drawn, timeline.knob_width(c));
        let lr = |x0: f32, y0: f32, x1: f32, y1: f32| self.r(Rect::new(tl.x0 + x0, tl.y0 + y0, tl.x0 + x1, tl.y0 + y1));
        let snap = |x: f32| (x * self.s).round() / self.s;
        let base = c.line_base_y;
        let (left, right, px) = (geometry.left, geometry.right, geometry.playhead);
        let scale = geometry.scale;
        let dim = self.dim;
        let (quiet, faint, track) = (faded(self.ink(c.shell_quiet_ink), dim), faded(self.ink(c.shell_faint_ink), dim), faded(self.ink(c.shell_track), dim));
        let load = faded(self.ink(c.line_load_dot_ink), dim);
        let thin = half(c.line_track_height);
        let mut spans: Vec<(f32, f32)> = Vec::new();
        let mut from = left;
        let mut gaps: Vec<(f32, f32)> = timeline.gaps.iter().map(|&(a, z)| (scale.x(a), scale.x(z))).filter(|&(a, z)| z >= left && a <= right).collect();
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(g0, g1) in &gaps {
            spans.push((from, g0 - c.line_gap_clear));
            from = g1 + c.line_gap_clear;
        }
        spans.push((from, right));
        let played = faded(self.ink(c.shell_accent_tint), c.line_played_opacity * dim);
        let kept = faded(self.ink(c.shell_accent_tint), c.export_dim_opacity * dim);
        let (start, stop) = timeline.trim.map_or((f32::NEG_INFINITY, f32::INFINITY), |(from, to)| (scale.x(from), scale.x(to)));
        let inside = |x: f32| x >= start - 1.0 && x <= stop + 1.0;
        for (k, &(a, z)) in spans.iter().enumerate() {
            for (layer, (begin, end, colour)) in [(a, z, track), (a.max(start), if timeline.trim.is_some() { z.min(stop) } else { a }, kept), (a.max(start), z.min(px), played)].into_iter().enumerate() {
                let (x0, x1) = (begin.max(left), end.min(right));
                if x1 - x0 > 0.0 {
                    out.b.rect(Key::of(("bar", k, layer)), lr(x0, base - thin, x1, base + thin), &RectStyle::fill(colour).radius(thin * self.s));
                }
            }
        }
        let gap_half = half(c.line_gap_height);
        for (k, &(g0, g1)) in gaps.iter().enumerate() {
            let (h0, h1) = (g0.max(left), g1.min(right).max(g0.max(left) + c.line_mark_width));
            out.b.hatch(
                Key::of(("gap", k)),
                lr(h0, base - gap_half, h1, base + gap_half),
                &Hatch { pitch: c.line_hatch_pitch * self.s, width: c.line_hatch_stroke * self.s, radius: c.line_hatch_radius * self.s, line: self.ink(c.shell_hatch), ground: Color::TRANSPARENT },
            );
        }
        for (k, &(first, last, role)) in timeline.bands.iter().enumerate() {
            let (x0, x1) = (scale.x(first).max(left), scale.x(last).min(right));
            if x1 > x0 {
                out.b.rect(Key::of(("band", k)), lr(x0, base - gap_half, x1, base + gap_half), &RectStyle::fill(faded(self.ink(role), c.export_band_opacity)));
            }
        }
        let dot = half(c.line_load_dot_size);
        for (k, (at, _)) in timeline.loads.iter().enumerate() {
            let x = snap(scale.x(*at));
            if x < left || x > right {
                continue;
            }
            let y = base - c.line_load_dot_rise;
            out.b.rect(Key::of(("load", k)), lr(x - dot, y - dot, x + dot, y + dot), &RectStyle::fill(load).radius(dot * self.s));
        }
        let reach = c.export_diamond_ratio * c.line_knob_height;
        for (k, &(hour, on)) in timeline.framings.iter().enumerate() {
            let x = scale.x(hour);
            if x < left || x > right {
                continue;
            }
            let shape = |b: &mut scene_marks::SceneBuilder, part: &'static str, reach: f32, colour: Color| {
                let (centre, y) = (self.r(Rect::new(tl.x0 + x, tl.y0 + base, tl.x0 + x, tl.y0 + base)), reach * self.s);
                let (x, middle) = (centre.x0, centre.y0);
                let sides = [((x - y, x), (0.0, y)), ((x, x + y), (y, 0.0))];
                for (side, (across, (a, z))) in sides.into_iter().enumerate() {
                    b.band(Key::of(("framing", k, part, side)), across, BandEdges { a0: middle - a, a1: middle + a, b0: middle - z, b1: middle + z }, &BandStyle::solid(colour));
                }
            };
            shape(&mut out.b, "edge", reach, self.ink(c.primary_band));
            if !on {
                shape(&mut out.b, "face", reach - c.focus_stroke, self.ink(c.overlay_ground));
            }
        }
        if let Some((from, to)) = timeline.trim {
            for (end, hour) in [(false, from), (true, to)] {
                if view.shown(hour) || look.trimming == Some(end) {
                    let hour = hour.clamp(view.from, view.to);
                    out.b.rect(Key::of(("trim", end)), self.r(geometry.grip(c, tl, hour, end)), &RectStyle::fill(self.ink(c.shell_ink)).radius(c.line_hatch_radius * self.s));
                }
            }
        }
        let ticks = out.b.clip(lr(left - 1.0, 0.0, right + 1.0, c.line_height - c.line_strip_inset - c.line_strip_height));
        out.b.set_clip(ticks);
        let axis = &self.cx.styles.date_axis;
        let ladder = widget_core::date_axis::ladder(axis);
        let level = scale.label_step(&ladder, axis.tick_gap, |text| self.cx.shape(text, c.line_tick_font, None).width / self.s);
        let month = line::Step::new(line::Unit::Month, 1);
        let (level, parent) = match level.parent(&ladder) {
            Some(parent) => (level, Some(parent)),
            None if level.unit == line::Unit::Day => {
                let wide = self.cx.shape(&line::major(level, view.from), c.line_tick_major_font, None).width / self.s;
                if month.hours() * f64::from(scale.width) / view.span() >= f64::from(wide + axis.tick_gap) { (level, Some(month)) } else { (month, month.parent(&ladder)) }
            }
            None => (level, None),
        };
        let minor = scale.minor_step(level, &ladder, axis.min_mark_spacing);
        let margin = view.span() * f64::from(c.line_edge_ratio);
        let (from, to) = (view.from - margin, view.to + margin);
        let majors = parent.map_or_else(Vec::new, |p| line::boundaries(p, from, to));
        let labels = line::boundaries(level, from, to);
        let minors = minor.map_or_else(Vec::new, |m| line::boundaries(m, from, to));
        let key = |h: f64| h.round() as i64;
        let major_set: std::collections::HashSet<i64> = majors.iter().map(|&h| key(h)).collect();
        let label_set: std::collections::HashSet<i64> = labels.iter().map(|&h| key(h)).collect();
        let in_gap = |h: f64| timeline.gaps.iter().any(|&(a, z)| h > a && h < z);
        let mut n = 0usize;
        let mut tick = |b: &mut scene_marks::SceneBuilder, h: f64, length: f32, (on, off): (f32, f32), width: f32| {
            let x = scale.x(h);
            let played = x <= px && inside(x);
            let alpha = if played { on } else { off } * if in_gap(h) { c.line_gap_tick_opacity } else { 1.0 } * if inside(x) { 1.0 } else { c.export_dim_opacity };
            let colour = if played { quiet } else { faint };
            let x0 = snap(x) - half(width);
            b.rect(Key::of(("tick", n)), lr(x0, base - c.line_tick_inset - length, x0 + width, base - c.line_tick_inset), &RectStyle::fill(faded(colour, alpha)));
            n += 1;
        };
        for &h in &minors {
            if !label_set.contains(&key(h)) && !major_set.contains(&key(h)) {
                tick(&mut out.b, h, c.line_minor_tick, (c.line_minor_played_opacity, c.line_minor_opacity), c.line_tick_width);
            }
        }
        for &h in &labels {
            if !major_set.contains(&key(h)) {
                tick(&mut out.b, h, c.line_mid_tick, (c.line_mid_played_opacity, c.line_mid_opacity), c.line_tick_width);
            }
        }
        for &h in &majors {
            tick(&mut out.b, h, c.line_major_tick, (c.line_major_played_opacity, c.line_major_opacity), c.line_major_tick_width);
        }
        let mut taken: Vec<(f32, f32)> = Vec::new();
        let mut put = |b: &mut scene_marks::SceneBuilder, text: String, x: f32, major: bool, anchor_left: bool| {
            let role = if major { c.line_tick_major_font } else { c.line_tick_font };
            let shaped = self.cx.shape(&text, role, None);
            let w = shaped.width / self.s;
            let a = (if anchor_left { x } else { x - half(w) }).clamp(left, (right - w).max(left));
            if !taken.iter().all(|&(c0, d0)| a + w < c0 - c.line_label_spacing || a > d0 + c.line_label_spacing) {
                return;
            }
            taken.push((a, a + w));
            let colour = if major && x <= px && inside(x) { quiet } else { faint };
            let o = (tl.x0 + a, tl.y0 + c.line_label_y);
            b.text(Key::of(("label", taken.len())), Point::new((o.0 * self.s).round(), (o.1 * self.s).round()), &shaped, colour);
        };
        for &h in &majors {
            put(&mut out.b, line::major(level, h), scale.x(h), true, false);
        }
        if let Some(p) = parent {
            let before = line::boundaries(p, (view.from - p.hours() * f64::from(c.line_label_reach_ratio)).max(timeline.extent.first), view.from);
            let before = if before.is_empty() { vec![timeline.extent.first] } else { before };
            if let Some(&h) = before.last()
                && scale.x(h) < left + c.line_gap_clear
            {
                put(&mut out.b, line::major(level, h), left, true, true);
            }
        }
        for &h in &labels {
            if !major_set.contains(&key(h)) {
                put(&mut out.b, line::label(level, h), scale.x(h), false, false);
            }
        }
        out.b.set_clip(self.clip);
        let zoomed = ((1.0 - view.span() / timeline.extent.span()) * f64::from(c.line_strip_fade_ratio)).clamp(0.0, 1.0) as f32;
        if c.show_timeline_strip && zoomed > f32::EPSILON {
            let y = c.line_height - c.line_strip_inset;
            let whole = Scale { left, width: right - left, view: View::whole(timeline.extent) };
            out.b.rect(Key::of("strip"), lr(left, y, right, y + c.line_strip_height), &RectStyle::fill(faded(track, zoomed)).radius(c.line_strip_radius * self.s));
            let (a, z) = (whole.x(view.from), whole.x(view.to).max(whole.x(view.from) + c.line_strip_min_width));
            let reach = half(c.line_head_reach);
            out.b.rect(Key::of("strip-view"), lr(a, y - reach, z, y + c.line_strip_height + reach), &RectStyle::fill(faded(faint, zoomed)).radius((half(c.line_strip_height) + reach) * self.s));
            let x = whole.x(timeline.drawn);
            out.b.rect(Key::of("strip-head"), lr(x - half(c.line_head_width), y - c.line_head_reach, x + half(c.line_head_width), y + c.line_strip_height + c.line_head_reach), &RectStyle::fill(faded(self.ink(c.shell_accent_tint), zoomed)));
        }
    }

    pub fn knob(&self, out: &mut Out<()>, Line { timeline, view, look }: &Line, tl: Rect) {
        let c = self.c;
        let geometry = Geometry::of(c, tl, *view, timeline.drawn, timeline.knob_width(c));
        let rect = geometry.knob_rect(c, tl);
        let dim = self.dim;
        let live = Live { hovered: look.hovered, pressed: look.pressed, ..Live::default() };
        if geometry.on {
            let x = tl.x0 + geometry.playhead;
            let stem = Rect::new(x - half(c.line_head_width), rect.y1, x + half(c.line_head_width), tl.y0 + c.line_base_y + half(c.line_track_height) + c.line_head_reach);
            out.b.rect(Key::of("knob-stem"), self.r(stem), &RectStyle::fill(faded(self.ink(c.shell_accent_tint), dim)));
        }
        button_face(&mut out.b, &self.kit(), Key::of("knob"), self.r(rect), c.line_knob_radius * self.s, Button::Primary, live);
        if look.ring {
            chrome_controls::scene::ring(&mut out.b, &self.kit(), Key::of("knob"), self.r(rect), c.line_knob_radius * self.s, false);
        }
        if dim < 1.0 {
            let r = self.r(rect);
            out.b.rect(Key::of("knob-dim"), r, &RectStyle::fill(faded(self.ink(ColourRole::GlassChromeFlat), 1.0 - dim)).radius(c.line_knob_radius * self.s));
        }
        let ink = faded(self.ink(c.primary_ink), dim);
        let hour = timeline.position.floor() as i32;
        let font = |part: Part| if part == Part::Year { c.line_year_font } else { c.line_day_font };
        let space = self.cx.shape("0 0", c.line_day_font, None).width - self.cx.shape("00", c.line_day_font, None).width;
        let Some(slots) = widget_core::date::date_slots(hour, true, timeline.clock, space, |part, text| self.cx.shape(text, font(part), None).width) else { return };
        let r = self.r(rect);
        let gap = c.line_date_gap * self.s - space;
        let total = slots.width + gap;
        let sliding = geometry.knob == geometry.playhead && (timeline.playing || timeline.drawn != timeline.position);
        let centre = if sliding { r.centre().x } else { r.centre().x.round() };
        for placed in &slots.parts {
            let t = self.cx.shape(&placed.text, font(placed.part), None);
            let (at, ink) = if placed.part == Part::Year { (placed.x + gap, faded(ink, c.line_year_opacity)) } else { (placed.x, ink) };
            let baseline = (mid(r.y0, r.y1) + half(t.ascent - t.descent)).round();
            let key = Key::of(("knob-date", placed.part as u8));
            let origin = Point::new(centre + (at - half(total)).round(), baseline);
            if sliding {
                out.b.sliding_text(key, origin, &t, ink);
            } else {
                out.b.text(key, origin, &t, ink);
            }
        }
        if let Some(hx) = look.hover.filter(|_| !look.scrubbing) {
            let tip_x = hx.clamp(geometry.left, geometry.right);
            let gx = ((tl.x0 + tip_x) * self.s).round() / self.s;
            let ghost = Rect::new(gx - half(c.line_ghost_width), tl.y0 + c.line_base_y - c.line_major_tick - c.line_tick_inset, gx + half(c.line_ghost_width), tl.y0 + c.line_base_y + c.line_major_tick);
            out.b.rect(Key::of("ghost"), self.r(ghost), &RectStyle::fill(faded(self.ink(c.shell_faint_ink), dim)));
            let h = geometry.scale.hour(tip_x);
            let text = if timeline.gaps.iter().any(|&(a, z)| h > a && h < z) {
                crate::missing::RECORDING_GAP.to_owned()
            } else {
                widget_core::date::format_date_time(h.floor() as i32)
            };
            let shaped = self.cx.shape(&text, c.line_tick_major_font, None);
            let w = shaped.width / self.s + c.line_tip_pad_x + c.line_tip_pad_x;
            let x0 = (tl.x0 + tip_x - half(w)).clamp(tl.x0, tl.x1 - w);
            let (before, after) = (rect.x0 - c.line_tip_gap - w, rect.x1 + c.line_tip_gap);
            let x0 = if x0 > before && x0 < after {
                let ahead = tl.x0 + tip_x >= mid(rect.x0, rect.x1);
                if (ahead && after + w <= tl.x1) || before < tl.x0 { after } else { before }
            } else {
                x0
            };
            let tip = Rect::new(x0, rect.y0, x0 + w, rect.y1);
            button_face(&mut out.b, &self.kit(), Key::of("tip"), self.r(tip), c.line_knob_radius * self.s, Button::Secondary, Live::default());
            let t = self.r(tip);
            let baseline = (mid(t.y0, t.y1) + half(shaped.ascent - shaped.descent)).round();
            out.b.text(Key::of("tip-text"), Point::new((t.x0 + c.line_tip_pad_x * self.s).round(), baseline), &shaped, self.ink(c.shell_ink));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub left: f32,
    pub right: f32,
    pub playhead: f32,
    pub knob: f32,
    pub on: bool,
    pub knob_width: f32,
    pub scale: Scale,
}

impl Geometry {
    pub fn of(c: &ChromeStyle, tl: Rect, view: View, position: f64, knob_width: f32) -> Geometry {
        let w = tl.width();
        let (left, right) = (c.line_pad, (w - c.line_pad).max(c.line_pad));
        let scale = Scale { left, width: right - left, view };
        let playhead = scale.x(position);
        let on = playhead >= left - half(1.0) && playhead <= right + half(1.0);
        let reach = half(knob_width) + c.line_knob_inset;
        let knob = playhead.clamp(reach, (w - reach).max(reach));
        Geometry { left, right, playhead, knob, on, knob_width, scale }
    }

    pub fn knob_rect(&self, c: &ChromeStyle, tl: Rect) -> Rect {
        let kx = tl.x0 + self.knob;
        Rect::new(kx - half(self.knob_width), tl.y0 + c.line_knob_top, kx + half(self.knob_width), tl.y0 + c.line_knob_top + c.line_knob_height)
    }
    pub fn grip(&self, c: &ChromeStyle, tl: Rect, hour: f64, end: bool) -> Rect {
        let x = tl.x0 + self.scale.x(hour) - if end { 0.0 } else { c.export_trim_width };
        let y = tl.y0 + c.line_base_y - half(c.export_trim_height);
        Rect::new(x, y, x + c.export_trim_width, y + c.export_trim_height)
    }
}

#[derive(Clone, Copy, Default)]
enum Grab {
    Playhead { offset: f64 },
    #[default]
    Overview,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pull {
    pub hover: Option<f32>,
    pub target: Option<f64>,
    pub scrubbing: bool,
}

pub fn pull(ui: &egui::Ui, kit: &Kit, zoom: &mut Zoom, timeline: &Timeline, tl: Rect, response: &egui::Response, chip: bool) -> Pull {
    let c = &kit.c;
    let mut pull = Pull::default();
    let view = zoom.view(timeline);
    let geometry = Geometry::of(c, tl, view, timeline.position, timeline.knob_width(c));
    let local = |x: f32| x - tl.x0;
    let hour_at = |x: f32| geometry.scale.hour(local(x));
    let pointer = ui.input(|input| input.pointer.interact_pos());
    let strip_y = tl.y0 + c.line_height - c.line_strip_inset - c.line_strip_height - c.line_strip_inset;
    let zoomed = view.span() < timeline.extent.span() * (1.0 - f64::from(c.line_edge_ratio));
    let overview_at = |at: egui::Pos2| !chip && zoomed && c.show_timeline_strip && at.y >= strip_y;
    let hover = ui.input(|input| input.pointer.hover_pos()).filter(|_| !chip && response.hovered());
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if hover.is_some_and(overview_at) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    } else {
        pull.hover = hover.map(|at| local(at.x));
    }
    let id = response.id.with(timeline.key);
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(at) = ui.input(|input| input.pointer.press_origin()).or(pointer)
    {
        response.request_focus();
        let grab = if overview_at(at) { Grab::Overview } else { Grab::Playhead { offset: if chip { hour_at(at.x) - timeline.drawn } else { 0.0 } } };
        ui.data_mut(|data| data.insert_temp(id, grab));
    }
    let grab = if response.drag_stopped() {
        ui.data_mut(|data| data.remove_temp::<Grab>(id))
    } else if response.dragged() {
        ui.data(|data| data.get_temp::<Grab>(id))
    } else {
        None
    };
    match (grab, pointer) {
        (Some(Grab::Overview), Some(at)) => {
            let whole = Scale { left: geometry.left, width: geometry.right - geometry.left, view: View::whole(timeline.extent) };
            let centre = whole.hour(local(at.x));
            let reach = f64::midpoint(zoom.goal(timeline).span(), 0.0);
            zoom.aim(timeline, View { from: centre - reach, to: centre + reach });
            zoom.held = zoom.held.map(|(key, goal, _)| (key, goal, goal));
        }
        (Some(Grab::Playhead { offset }), pointer) => {
            pull.scrubbing = true;
            pull.target = pointer.map(|at| (hour_at(at.x) - offset).clamp(timeline.extent.first, timeline.extent.last));
        }
        _ => {}
    }
    if let Some(at) = ui.input(|input| input.pointer.hover_pos()).filter(|_| !chip && response.contains_pointer()) {
        let (scroll, pinch) = ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
        let across = (geometry.right - geometry.left).max(1.0);
        let factor = if (pinch - 1.0).abs() > f32::EPSILON { f64::from(1.0 / pinch) } else { (-f64::from(scroll.y) / f64::from(c.line_wheel_span)).exp() };
        if (factor - 1.0).abs() > f64::from(f32::EPSILON) {
            zoom.step(timeline, factor, Some((hour_at(at.x), f64::from((local(at.x) - geometry.left) / across))));
        }
        if scroll.x.abs() > f32::EPSILON {
            let goal = zoom.goal(timeline);
            let shift = -f64::from(scroll.x / across) * goal.span();
            zoom.aim(timeline, View { from: goal.from + shift, to: goal.to + shift });
        }
    }
    pull
}

pub fn gaps(ui: &mut egui::Ui, id: egui::Id, kit: &Kit, timeline: &Timeline, tl: Rect, zoom: &Zoom) {
    use egui::accesskit::Role;
    if timeline.gaps.is_empty() {
        return;
    }
    let c = &kit.c;
    let scale = Geometry::of(c, tl, zoom.view(timeline), timeline.position, timeline.knob_width(c)).scale;
    let list = ui.new_child(egui::UiBuilder::new().id_salt("recording gaps").max_rect(egui_rect(tl)));
    ui.ctx().accesskit_node_builder(list.unique_id(), |node| {
        node.set_role(Role::List);
        node.set_label(crate::chrome::RECORDING_GAPS);
    });
    for (at, &(first, last)) in timeline.gaps.iter().enumerate() {
        let (x0, x1) = (tl.x0 + scale.x(first), tl.x0 + scale.x(last));
        let rect = Rect::new(x0.min(x1 - c.line_mark_width), tl.y0, x1.max(x0 + c.line_mark_width), tl.y0 + c.line_base_y + c.line_base_y);
        let gap = list.interact(egui_rect(rect), id.with(at), egui::Sense::hover());
        let text = format!("{} · {}–{}", crate::missing::RECORDING_GAP, widget_core::date::format_date_time(first.ceil() as i32), widget_core::date::format_date_time(last.floor() as i32));
        gap.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text.as_str()));
        ui.ctx().accesskit_node_builder(gap.id, |node| node.set_role(Role::ListItem));
    }
}

pub fn loads(ui: &egui::Ui, id: egui::Id, kit: &Kit, timeline: &Timeline, tl: Rect, geometry: &Geometry) {
    let c = &kit.c;
    let (left, right) = (geometry.left, geometry.right);
    let reach = c.line_load_dot_size;
    for (k, (hour, text)) in timeline.loads.iter().enumerate() {
        let x = geometry.scale.x(*hour);
        if x < left || x > right {
            continue;
        }
        let y = tl.y0 + c.line_base_y - c.line_load_dot_rise;
        let at = Rect::new(tl.x0 + x - reach, y - reach, tl.x0 + x + reach, y + reach);
        let response = ui.interact(egui_rect(at), id.with(k), egui::Sense::hover());
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(egui::accesskit::Role::Label);
            node.set_label(text.as_str());
        });
        let _ = kit_ui::on_hover_tooltip(response, kit, text, true);
    }
}
