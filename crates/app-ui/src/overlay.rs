use app_state::app::AppEvent;
use app_state::map::{MapEvent, MapSurface, PopOutEvent};
use app_state::playback::{PlaybackEvent, Step};
use app_state::settings::{OverlayPlace, PLACE_WHOLE};
use egui::accesskit::Role;
use egui::{Pos2, Rect, Sense, Vec2};
use scene_style::{RadiusRole, TypeRole};
use taffy::prelude::*;

use crate::chrome::{Act, WindowAsk};
use crate::components::{self as kit_ui, AnchorRect, Kit, PopoverAlign, PopoverScope};
use crate::frame::line::{Extent, View};
use crate::frame::paint::Geometry;
use crate::icons::Icon;
use crate::menu::{Look, Menu, build};

pub const FULL_SCREEN_CONTROLS: &str = "Full Screen Controls";
pub const CAMPAIGN_TIMELINE: &str = "Campaign Timeline";
pub const LOADED_A_SAVE: &str = "Loaded A Save";
pub const HOT_EDGE: f32 = 4.0;
pub const TOP_GAP: f32 = 12.0;
pub const REVEAL_MARGIN: f32 = 12.0;
pub const HIDE_AFTER: f64 = 1.5;
pub const SCRUBBER_WIDTH: f32 = 240.0;
pub const KNOB: f32 = 12.0;
pub const KNOB_HELD: f32 = 16.0;
pub const DROP: f32 = 8.0;

fn room(screen: Rect, plate: Vec2, edge: f32) -> Rect {
    let min = screen.min + Vec2::splat(edge);
    let max = (screen.max - plate - Vec2::splat(edge)).max(min);
    Rect::from_min_max(min, max)
}

pub fn clamped(top_left: Pos2, screen: Rect, plate: Vec2, edge: f32) -> Pos2 {
    room(screen, plate, edge).clamp(top_left)
}

pub fn default_at(screen: Rect, plate: Vec2, edge: f32) -> Pos2 {
    clamped(Pos2::new(screen.center().x - plate.x / 2.0, screen.top() + TOP_GAP), screen, plate, edge)
}

pub fn at(place: Option<OverlayPlace>, screen: Rect, plate: Vec2, edge: f32) -> Pos2 {
    let Some(place) = place else { return default_at(screen, plate, edge) };
    let room = room(screen, plate, edge);
    let share = |part: u16| f32::from(part.min(PLACE_WHOLE)) / f32::from(PLACE_WHOLE);
    Pos2::new(room.left() + room.width() * share(place.x), room.top() + room.height() * share(place.y))
}

pub fn place(top_left: Pos2, screen: Rect, plate: Vec2, edge: f32) -> OverlayPlace {
    let room = room(screen, plate, edge);
    let at = room.clamp(top_left);
    let share = |offset: f32, span: f32| if span <= 0.0 { 0 } else { ((offset / span) * f32::from(PLACE_WHOLE)).round().clamp(0.0, f32::from(PLACE_WHOLE)) as u16 };
    OverlayPlace { x: share(at.x - room.left(), room.width()), y: share(at.y - room.top(), room.height()) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sensed {
    pub pointer: Option<Pos2>,
    pub plate: Rect,
    pub screen: Rect,
    pub held: bool,
    pub escape: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reveal {
    shown: bool,
    left_at: Option<f64>,
    changed_at: f64,
    dismissed: bool,
}

impl Default for Reveal {
    fn default() -> Self {
        Self { shown: false, left_at: None, changed_at: f64::NEG_INFINITY, dismissed: false }
    }
}

impl Reveal {
    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn changed_at(&self) -> f64 {
        self.changed_at
    }

    fn set(&mut self, shown: bool, now: f64) {
        if self.shown != shown {
            self.shown = shown;
            self.changed_at = now;
        }
        self.left_at = None;
    }

    pub fn step(&mut self, now: f64, sensed: &Sensed) -> bool {
        let near = sensed.pointer.is_some_and(|at| sensed.plate.expand(REVEAL_MARGIN).contains(at));
        let edge = sensed.pointer.is_some_and(|at| at.y <= sensed.screen.top() + HOT_EDGE && sensed.screen.x_range().contains(at.x));
        if sensed.escape && self.shown && !sensed.held {
            self.set(false, now);
            self.dismissed = true;
            return false;
        }
        if self.dismissed && !near && !edge {
            self.dismissed = false;
        }
        if sensed.held || ((near || edge) && !self.dismissed) {
            self.set(true, now);
            return true;
        }
        if self.shown {
            let left = *self.left_at.get_or_insert(now);
            if now - left >= HIDE_AFTER {
                self.set(false, now);
            }
        }
        self.shown
    }

    pub fn show_now(&mut self, now: f64) {
        self.dismissed = false;
        self.set(true, now);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Glide {
    from: Pos2,
    start: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seek {
    from: f64,
    to: f64,
    start: f64,
}

#[derive(Default)]
pub struct Overlay {
    pub reveal: Reveal,
    drag: Option<(Pos2, Vec2)>,
    glide: Option<Glide>,
    seek: Option<Seek>,
    scrubbing: bool,
    size: Vec2,
}

pub struct Shown<'a> {
    pub app: &'a app_state::app::App,
    pub transport: Option<&'a crate::frame::Transport>,
    pub timeline: Option<&'a crate::frame::Timeline>,
    pub camera: Option<&'a app_state::map::Camera>,
    pub pop_out: bool,
    pub map_inputs: &'a crate::map_gear::Inputs<'a>,
}

impl<'a> Shown<'a> {
    pub fn camera_of(map: Option<&'a app_state::map::MapView>) -> Option<&'a app_state::map::Camera> {
        match map {
            Some(app_state::map::MapView::Ready { camera, .. }) => Some(camera),
            _ => None,
        }
    }
}

pub fn plate_id() -> egui::Id {
    egui::Id::new("full screen overlay")
}

/// The transport's five speed steps, as the top bar draws them: a click picks a level, arrows step it.
fn speed_steps(m: &mut Menu<'_>, steps: &crate::frame::Steps, open: bool, acts: &mut Vec<Act>) {
    use app_state::speeds::SpeedEvent;
    let c = m.kit.c;
    let group = Style { padding: build::pad(c.speed_group_pad_x, 0.0), ..build::row(0.0) };
    let (response, ()) = m.hit(plate_id().with("steps"), Look::Bare, Sense::click(), group, |m, _| {
        for k in 1..=crate::frame::STEPS {
            let column = Style { size: Size { width: length(c.speed_step_column), height: length(c.speed_group_height) }, justify_content: JustifyContent::CENTER, ..build::row(0.0) };
            m.boxed(column, |m| {
                let filled = (steps.filled - f32::from(k - 1)).clamp(0.0, 1.0);
                let bar = m.add(build::fixed(c.speed_step_width, c.speed_step_height), crate::menu::Kind::Fill { role: c.speed_step_track, radius: c.speed_step_radius, opacity: 1.0 });
                if filled > 0.0 {
                    m.inside(bar, |m| {
                        let whole = Style { position: Position::Absolute, size: Size { width: percent(1.0), height: percent(1.0) }, ..Default::default() };
                        m.add(whole, crate::menu::Kind::Fill { role: c.speed_step_on_mark, radius: c.speed_step_radius, opacity: filled });
                    });
                }
            });
        }
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, open, crate::frame::input::SPEED_LEVELS));
    if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        app(acts, AppEvent::Speeds(SpeedEvent::Level(crate::frame::input::step_column(&c, response.rect, at.x))));
    }
    if response.has_focus() {
        let keys = response.ctx.input(|input| input.events.iter().filter_map(|event| match event {
            egui::Event::Key { key: egui::Key::ArrowRight, pressed: true, .. } => Some(SpeedEvent::Up),
            egui::Event::Key { key: egui::Key::ArrowLeft, pressed: true, .. } => Some(SpeedEvent::Down),
            _ => None,
        }).collect::<Vec<_>>());
        for event in keys {
            app(acts, AppEvent::Speeds(event));
        }
    }
    if let Some(at) = response.hover_pos() {
        let k = crate::frame::input::step_column(&c, response.rect, at.x);
        let tip = match &steps.missing {
            Some(_) => app_state::speeds::NO_LEVELS.to_owned(),
            None => steps.hovers[usize::from(k.clamp(1, crate::frame::STEPS) - 1)].clone(),
        };
        kit_ui::on_hover_tooltip(response, &m.kit, &tip, true);
    }
}

pub fn speed_id() -> egui::Id {
    egui::Id::new("full screen speed")
}

pub fn gear_id() -> egui::Id {
    egui::Id::new("full screen map settings")
}

fn scrubber_id() -> egui::Id {
    egui::Id::new("full screen scrubber")
}

fn app(acts: &mut Vec<Act>, event: AppEvent) {
    acts.push(Act::app(event));
}

pub fn popover_open(ctx: &egui::Context) -> bool {
    kit_ui::popover_is_open(ctx, speed_id()) || kit_ui::popover_is_open(ctx, gear_id())
}

impl Overlay {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn scrubbing(&self) -> bool {
        self.scrubbing
    }

    fn plate_at(&self, ctx: &egui::Context, kit: &Kit, place: Option<OverlayPlace>, screen: Rect, now: f64) -> Pos2 {
        let edge = kit.c.popover_edge;
        if let Some((at, _)) = self.drag {
            return clamped(at, screen, self.size, edge);
        }
        let goal = at(place, screen, self.size, edge);
        let Some(glide) = self.glide else { return goal };
        let settle = kit.tokens.motion.settle;
        let elapsed = (now - glide.start).max(0.0) as f32;
        if kit.reduced || elapsed >= settle.seconds() {
            return goal;
        }
        ctx.request_repaint();
        let t = settle.progress(elapsed);
        glide.from + (goal - glide.from) * t
    }

    pub fn show(&mut self, ctx: &egui::Context, kit: &Kit, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        let now = ctx.input(|input| input.time);
        let screen = ctx.content_rect();
        let place = shown.app.settings().value().map.overlay;
        if self.size == Vec2::ZERO {
            self.size = Vec2::new(SCRUBBER_WIDTH * 3.0, kit.c.bar_row_height);
        }
        let top_left = self.plate_at(ctx, kit, place, screen, now);
        let plate = Rect::from_min_size(top_left, self.size);
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape)) && !popover_open(ctx);
        let held = popover_open(ctx) || self.scrubbing || self.drag.is_some();
        let sensed = Sensed { pointer: ctx.pointer_latest_pos(), plate, screen, held, escape };
        let was = self.reveal.shown();
        let showing = self.reveal.step(now, &sensed);
        if was != showing {
            ctx.request_repaint();
        }
        let motion = if showing { kit.tokens.motion.overlay_in } else { kit.tokens.motion.overlay_out };
        let elapsed = (now - self.reveal.changed_at()).max(0.0) as f32;
        let progress = if kit.reduced || elapsed >= motion.seconds() { 1.0 } else { motion.progress(elapsed) };
        if progress < 1.0 {
            ctx.request_repaint();
        }
        let opacity = if showing { progress } else { 1.0 - progress };
        if opacity <= 0.0 {
            if !showing {
                kit_ui::popover_close(ctx, speed_id(), false);
                kit_ui::popover_close(ctx, gear_id(), false);
            } else {
                ctx.request_repaint();
            }
            if !showing {
                return;
            }
        }
        let dy = if showing { -DROP * (1.0 - progress) } else { -DROP * progress };
        if !showing && !held {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(HIDE_AFTER));
        }
        if showing && self.reveal.left_at_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let surface = crate::menu::Surface {
            id: plate_id(),
            label: FULL_SCREEN_CONTROLS,
            order: egui::Order::Foreground,
            padding: Vec2::new(kit.c.widget_menu_pad, kit.c.widget_menu_pad),
            width: None,
            min_width: 0.0,
            max_height: None,
            interactable: showing,
            scrim: false,
            radius: Some(RadiusRole::Panel),
            elevation: None,
        };
        let floating = kit.floating().compact();
        let scope = PopoverScope::opened(false, kit_ui::keyboard_led(ctx));
        let mut anchors = Anchors::default();
        let hosted = crate::menu::surface(ctx, &floating, &surface, scope, opacity, |_| top_left + Vec2::new(0.0, dy), |m| self.row(m, shown, &mut anchors, acts));
        if (hosted.rect.size() - self.size).length() >= 1.0 {
            self.size = hosted.rect.size();
            ctx.request_repaint();
        }
        self.popovers(ctx, kit, shown, hosted.rect, &anchors, acts);
        self.finish_drag(ctx, kit, shown.app, screen, acts);
    }

    fn row(&mut self, m: &mut Menu<'_>, shown: &Shown<'_>, anchors: &mut Anchors, acts: &mut Vec<Act>) {
        let c = m.kit.c;
        let grab = m.hit(plate_id().with("grab"), Look::Bare, Sense::click_and_drag(), build::row(c.button_gap), |m, _| {
            self.transport(m, shown, anchors, acts);
            rule(m);
            self.scrubber(m, shown, acts);
            rule(m);
            self.tools(m, shown, anchors, acts);
        });
        let response = grab.0;
        if response.hovered() || response.dragged() {
            response.ctx.set_cursor_icon(if response.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Move });
        }
        if response.drag_started() {
            let origin = response.rect.min - Vec2::splat(c.widget_menu_pad);
            let grabbed = response.interact_pointer_pos().map_or(Vec2::ZERO, |at| at - origin);
            self.drag = Some((origin, grabbed));
            self.glide = None;
        }
        if response.dragged()
            && let (Some((_, grabbed)), Some(at)) = (self.drag, response.interact_pointer_pos())
        {
            self.drag = Some((at - grabbed, grabbed));
        }
        if response.double_clicked() {
            self.glide = Some(Glide { from: response.rect.min - Vec2::splat(c.widget_menu_pad), start: response.ctx.input(|input| input.time) });
            let mut next = shown.app.settings().value().clone();
            next.map.overlay = None;
            app(acts, AppEvent::Settings(next));
        }
        if response.drag_stopped() {
            response.ctx.data_mut(|data| data.insert_temp(plate_id().with("dropped"), true));
        }
    }

    fn finish_drag(&mut self, ctx: &egui::Context, kit: &Kit, app_ref: &app_state::app::App, screen: Rect, acts: &mut Vec<Act>) {
        let dropped = ctx.data_mut(|data| data.remove_temp::<bool>(plate_id().with("dropped"))).unwrap_or(false);
        if !dropped {
            return;
        }
        if let Some((at, _)) = self.drag.take() {
            let mut next = app_ref.settings().value().clone();
            next.map.overlay = Some(place(at, screen, self.size, kit.c.popover_edge));
            app(acts, AppEvent::Settings(next));
        }
    }

    fn transport(&mut self, m: &mut Menu<'_>, shown: &Shown<'_>, anchors: &mut Anchors, acts: &mut Vec<Act>) {
        let c = m.kit.c;
        let transport = shown.transport;
        let playing = transport.is_some_and(|t| t.playing);
        let label = if playing { crate::chrome::PAUSE } else { crate::chrome::PLAY };
        if ghost(m, plate_id().with("play"), if playing { Icon::Pause } else { Icon::Play }, label, false, transport.is_some_and(|t| t.can_play)).clicked() {
            app(acts, AppEvent::Playback(PlaybackEvent::Toggle));
        }
        if let Some(transport) = transport {
            speed_steps(m, &transport.steps, transport.open, acts);
            let id = plate_id().with("speed");
            let (response, ()) = m.hit(id, Look::Button(crate::components::Kind::Quiet), Sense::click(), Style { size: Size { width: auto(), height: length(c.button_small_height) }, padding: build::pad(c.menu_row_pad_x, 0.0), ..build::row(c.menu_item_gap) }, |m, _| {
                m.text(&transport.speed, TypeRole::Data, c.overlay_ink);
                m.icon(Icon::ChevronDown, c.menu_icon_size, c.overlay_quiet_ink, false);
            });
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, transport.open, crate::frame::input::SPEED));
            if response.clicked() && transport.open {
                kit_ui::popover_toggle(&response.ctx, speed_id(), Some(response.id));
            }
            anchors.speed = Some(response.rect);
        }
        if let Some(timeline) = shown.timeline
            && let Some(parts) = widget_core::date::date_parts(timeline.position.floor() as i32)
        {
            m.row(c.menu_item_gap, |m| {
                m.said(&parts.day_month, TypeRole::BodyStrong, c.overlay_ink, Role::Label);
                m.said(&parts.year, TypeRole::Body, c.overlay_quiet_ink, Role::Label);
            });
        }
    }

    fn scrubber(&mut self, m: &mut Menu<'_>, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        let Some(timeline) = shown.timeline.cloned() else { return };
        let kit = m.kit.clone();
        let c = kit.c;
        let reduced = kit.reduced;
        let settle = kit.tokens.motion.settle;
        let edges = |hour: f64| widget_core::date::game_date(hour as i32).map_or_else(String::new, |date| date.year.to_string());
        let ctx = m.ctx();
        m.row(c.menu_item_gap, |m| {
            m.text(&edges(timeline.extent.first), TypeRole::Label, c.overlay_quiet_ink);
            m.slot(scrubber_id(), |ui| {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(SCRUBBER_WIDTH, c.button_small_height.max(KNOB_HELD + 4.0)), Sense::click_and_drag());
                let now = ui.input(|input| input.time);
                let scrub = Scrub { rect, extent: timeline.extent, c: &c };
                let hour_at = |x: f32| scrub.hour_at(x);
                if response.drag_started() {
                    self.scrubbing = true;
                    self.seek = None;
                    if let Some(at) = response.interact_pointer_pos() {
                        app(acts, AppEvent::Playback(PlaybackEvent::ScrubBegin(hour_at(at.x))));
                    }
                }
                if response.dragged()
                    && let Some(at) = response.interact_pointer_pos()
                {
                    app(acts, AppEvent::Playback(PlaybackEvent::ScrubMove(hour_at(at.x))));
                }
                if response.drag_stopped() {
                    self.scrubbing = false;
                    app(acts, AppEvent::Playback(PlaybackEvent::ScrubEnd));
                }
                let mut sought = None;
                if response.clicked()
                    && let Some(at) = response.interact_pointer_pos()
                {
                    response.request_focus();
                    sought = Some(PlaybackEvent::Seek(hour_at(at.x).round() as i32));
                }
                if response.has_focus() {
                    let keyed = ui.input(|input| {
                        if input.key_pressed(egui::Key::ArrowLeft) {
                            Some(PlaybackEvent::Step(Step::HourBack))
                        } else if input.key_pressed(egui::Key::ArrowRight) {
                            Some(PlaybackEvent::Step(Step::HourOn))
                        } else if input.key_pressed(egui::Key::Home) {
                            Some(PlaybackEvent::Seek(timeline.extent.first as i32))
                        } else if input.key_pressed(egui::Key::End) {
                            Some(PlaybackEvent::Seek(timeline.extent.last as i32))
                        } else {
                            None
                        }
                    });
                    sought = sought.or(keyed);
                }
                if let Some(event) = sought {
                    let to = match event {
                        PlaybackEvent::Seek(hour) => f64::from(hour),
                        PlaybackEvent::Step(Step::HourBack) => timeline.position - 1.0,
                        _ => timeline.position + 1.0,
                    };
                    self.seek = (!reduced).then_some(Seek { from: self.shown_position(timeline.position, now, settle), to, start: now });
                    app(acts, AppEvent::Playback(event));
                }
                let position = if self.scrubbing { timeline.position } else { self.shown_position(timeline.position, now, settle) };
                if self.seek.is_some() {
                    ui.ctx().request_repaint();
                }
                let value = crate::frame::input::date_value(&timeline).unwrap_or_default();
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_role(Role::Slider);
                    node.set_label(CAMPAIGN_TIMELINE);
                    node.set_value(value.as_str());
                    node.set_numeric_value(timeline.position);
                    node.set_min_numeric_value(timeline.extent.first);
                    node.set_max_numeric_value(timeline.extent.last);
                });
                scrub.paint(ui, &kit, &timeline, position, response.hovered() || response.dragged(), self.scrubbing || response.dragged(), response.has_focus() && kit_ui::keyboard_led(ui.ctx()));
                if let Some(at) = ui.input(|input| input.pointer.hover_pos()).filter(|_| response.hovered() || response.dragged()) {
                    let hour = if self.scrubbing { timeline.position } else { hour_at(at.x) };
                    let text = scrub.tip(&timeline, hour, at.x, self.scrubbing);
                    let anchor = egui::Rect::from_center_size(egui::pos2(at.x, rect.center().y), Vec2::new(1.0, rect.height()));
                    let tip = widget_core::Tooltip::new(text, None, Vec::new(), scene_marks::Rect::new(anchor.left(), anchor.top(), anchor.right(), anchor.bottom()));
                    kit_ui::tooltip(&ctx, &kit, scrubber_id().with("tip"), &tip, anchor, ctx.content_rect(), Some(egui::pos2(at.x, rect.bottom())));
                }
            });
            m.text(&edges(timeline.extent.last), TypeRole::Label, c.overlay_quiet_ink);
        });
        if !self.scrubbing && self.seek.is_some_and(|seek| shown.timeline.is_some_and(|t| (t.position - seek.to).abs() > 1.0)) {
            self.seek = None;
        }
    }

    fn shown_position(&mut self, actual: f64, now: f64, settle: scene_style::Motion) -> f64 {
        let Some(seek) = self.seek else { return actual };
        let elapsed = (now - seek.start).max(0.0) as f32;
        if elapsed >= settle.seconds() {
            self.seek = None;
            return actual;
        }
        seek.from + (seek.to - seek.from) * f64::from(settle.progress(elapsed))
    }

    fn tools(&mut self, m: &mut Menu<'_>, shown: &Shown<'_>, anchors: &mut Anchors, acts: &mut Vec<Act>) {
        let gear = ghost(m, plate_id().with("gear"), Icon::Settings, crate::map_gear::MAP_SETTINGS, kit_ui::popover_is_open(&m.ctx(), gear_id()), true);
        if gear.clicked() {
            kit_ui::popover_toggle(&gear.ctx, gear_id(), Some(gear.id));
        }
        anchors.gear = Some(gear.rect);
        if let Some(held) = shown.camera {
            let current = crate::map_controls::MODES.iter().position(|option| option.mode == held.mode).unwrap_or_default();
            let overlays = held.mode != app_state::map::CameraMode::Map;
            m.named(plate_id().with("camera"), Role::Group, crate::map_controls::CAMERA, |m| {
                for (at, option) in crate::map_controls::MODES.iter().enumerate() {
                    let selected = at == current;
                    if ghost(m, plate_id().with(("camera", at)), option.icon, option.label, selected, true).clicked() && !selected {
                        camera(shown, acts, |camera| camera.with_mode(option.mode));
                    }
                }
                if overlays {
                    let on = held.overlays;
                    if ghost(m, plate_id().with("overlays"), Icon::Eye, crate::map_controls::OVERLAYS, on, true).clicked() {
                        camera(shown, acts, |camera| camera.with_overlays(!camera.overlays));
                    }
                }
            });
        }
        let muted = shown.app.settings().value().map.muted;
        if ghost(m, plate_id().with("mute"), if muted { Icon::VolumeOff } else { Icon::Volume }, if muted { crate::chrome::UNMUTE } else { crate::chrome::MUTE }, false, true).clicked() {
            let mut next = shown.app.settings().value().clone();
            next.map.muted = !muted;
            app(acts, AppEvent::Settings(next));
        }
        rule(m);
        if shown.pop_out && ghost(m, plate_id().with("back"), Icon::External, crate::map::BRING_BACK, true, true).clicked() {
            app(acts, AppEvent::PopOut(PopOutEvent::Close));
        }
        if ghost(m, plate_id().with("exit"), Icon::Shrink, crate::frame::input::EXIT_FULL_SCREEN, false, true).clicked() {
            acts.push(Act::Window(WindowAsk::FullScreen(false)));
        }
    }

    fn popovers(&mut self, ctx: &egui::Context, kit: &Kit, shown: &Shown<'_>, plate: Rect, anchors: &Anchors, acts: &mut Vec<Act>) {
        let aside = |rect: Rect| AnchorRect { rect: Rect::from_x_y_ranges(rect.x_range(), plate.y_range()), aside: None };
        if kit_ui::popover_is_open(ctx, speed_id())
            && let Some(rect) = anchors.speed
        {
            crate::popovers::speed_popover(ctx, kit, shown.app.playback().speed(), speed_id(), aside(rect), PopoverAlign::Start, acts);
        }
        if kit_ui::popover_is_open(ctx, gear_id())
            && let Some(rect) = anchors.gear
        {
            crate::map_gear::popover(ctx, kit, shown.app, shown.map_inputs, gear_id(), aside(rect), PopoverAlign::Centre, acts);
        }
    }
}

impl Reveal {
    fn left_at_pending(&self) -> bool {
        self.left_at.is_some()
    }
}

#[derive(Default)]
struct Anchors {
    speed: Option<Rect>,
    gear: Option<Rect>,
}

fn camera(shown: &Shown<'_>, acts: &mut Vec<Act>, change: impl FnOnce(&app_state::map::Camera) -> app_state::map::Camera) {
    if let app_state::map::MapView::Ready { camera, .. } = shown.app.map().state() {
        let surface = if shown.pop_out { MapSurface::PopOut } else { MapSurface::Page };
        app(acts, AppEvent::Map(surface, MapEvent::Camera(change(camera))));
    }
}

fn rule(m: &mut Menu<'_>) {
    let c = m.kit.c;
    let stroke = m.kit.hairline();
    m.add(Style { size: Size { width: length(stroke), height: length(c.bar_sep_height) }, flex_shrink: 0.0, ..Default::default() }, crate::menu::Kind::Rule);
}

fn ghost(m: &mut Menu<'_>, id: egui::Id, icon: Icon, label: &str, selected: bool, enabled: bool) -> egui::Response {
    let c = m.kit.c;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (response, ()) = m.hit(id, Look::Segment { selected }, sense, build::centred(build::fixed(c.button_small_height, c.button_small_height)), |m, response| {
        let ink = if selected || response.hovered() || response.has_focus() { c.overlay_ink } else { c.overlay_quiet_ink };
        m.icon(icon, c.menu_icon_size, ink, !enabled);
    });
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, label));
    kit_ui::on_hover_tooltip(response, &m.kit, label, false)
}

pub struct Scrub<'a> {
    pub rect: Rect,
    pub extent: Extent,
    pub c: &'a scene_style::ChromeStyle,
}

impl Scrub<'_> {
    pub fn geometry(&self, position: f64) -> Geometry {
        let rail = scene_marks::Rect::new(self.rect.left(), self.rect.top(), self.rect.right(), self.rect.bottom());
        Geometry::of(self.c, rail, View::whole(self.extent), position)
    }

    pub fn hour_at(&self, x: f32) -> f64 {
        self.geometry(self.extent.first).scale.hour(x - self.rect.left()).clamp(self.extent.first, self.extent.last)
    }

    pub fn x_of(&self, hour: f64) -> f32 {
        self.rect.left() + self.geometry(self.extent.first).scale.x(hour)
    }

    pub fn tip(&self, timeline: &crate::frame::Timeline, hour: f64, x: f32, held: bool) -> String {
        let reach = f64::from(self.c.line_mark_width.max(KNOB) / 2.0) / f64::from(self.rect.width().max(1.0)) * self.extent.span();
        let mark = timeline.loads.iter().find(|(a, _)| (a - hour).abs() <= reach && (self.x_of(*a) - x).abs() <= KNOB);
        let hour = hour.floor() as i32;
        match mark {
            Some((_, label)) if !held => label.clone(),
            _ if held => widget_core::date::format_date_time(hour),
            _ => widget_core::date::date_parts(hour).map_or_else(String::new, |parts| parts.full),
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the rail paints the timeline's parts at its playhead with its hover, drag and focus looks")]
    fn paint(&self, ui: &egui::Ui, kit: &Kit, timeline: &crate::frame::Timeline, position: f64, hovered: bool, held: bool, focused: bool) {
        let c = self.c;
        let g = self.geometry(position);
        let painter = ui.painter();
        let y = self.rect.center().y;
        let thin = c.line_track_height / 2.0;
        let x0 = self.rect.left() + g.left;
        let x1 = self.rect.left() + g.right;
        let px = (self.rect.left() + g.playhead).clamp(x0, x1);
        let track = kit.ink(c.shell_track);
        let played = kit.ink(c.shell_quiet_ink).gamma_multiply(c.line_played_opacity);
        painter.rect_filled(Rect::from_min_max(egui::pos2(x0, y - thin), egui::pos2(x1, y + thin)), thin, track);
        painter.rect_filled(Rect::from_min_max(egui::pos2(x0, y - thin), egui::pos2(px, y + thin)), thin, played);
        for (a, _) in &timeline.loads {
            let x = self.x_of(*a).clamp(x0, x1);
            painter.circle_filled(egui::pos2(x, y), c.line_gap_height / 2.0, kit.ink(c.warning_mark));
        }
        if hovered && !held
            && let Some(at) = ui.input(|input| input.pointer.hover_pos())
        {
            let x = at.x.clamp(x0, x1);
            painter.line_segment([egui::pos2(x, y - c.line_gap_height), egui::pos2(x, y + c.line_gap_height)], egui::Stroke::new(c.line_mark_width / 2.0, kit.ink(c.shell_quiet_ink)));
        }
        let size = if held { KNOB_HELD } else { KNOB };
        let accent = kit.ink(c.primary_band);
        if held {
            painter.circle_filled(egui::pos2(px, y), size / 2.0 + c.focus_stroke * 2.0, accent.gamma_multiply(0.25));
        }
        painter.circle(egui::pos2(px, y), size / 2.0 - c.focus_stroke / 2.0, kit.ink(c.overlay_plate), egui::Stroke::new(c.focus_stroke, accent));
        if focused {
            painter.circle_stroke(egui::pos2(px, y), size / 2.0 + c.focus_stroke * 2.0, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { min: Pos2::new(0.0, 0.0), max: Pos2::new(1920.0, 1080.0) };
    const PLATE: Vec2 = Vec2::new(760.0, 44.0);
    const EDGE: f32 = 8.0;

    #[test]
    fn the_plate_starts_at_the_top_centre_and_a_dropped_place_survives_a_resolution_change_and_stays_on_screen() {
        let start = at(None, SCREEN, PLATE, EDGE);
        assert_eq!(start, Pos2::new(580.0, TOP_GAP), "top centre, 12 px from the top");
        let dropped = place(Pos2::new(1912.0 - 760.0, 1072.0 - 44.0), SCREEN, PLATE, EDGE);
        assert_eq!(dropped, OverlayPlace { x: PLACE_WHOLE, y: PLACE_WHOLE }, "the bottom-right corner of the room");
        let smaller = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        assert_eq!(at(Some(dropped), smaller, PLATE, EDGE), Pos2::new(1280.0 - 8.0 - 760.0, 720.0 - 8.0 - 44.0), "relative to the screen, it stays in the corner at another resolution");
        let middle = place(Pos2::new(580.0, 518.0), SCREEN, PLATE, EDGE);
        let back = at(Some(middle), SCREEN, PLATE, EDGE);
        assert!((back - Pos2::new(580.0, 518.0)).length() < 0.2, "a place reads back where it was dropped: {back:?}");
        let off = clamped(Pos2::new(-400.0, 5000.0), SCREEN, PLATE, EDGE);
        assert_eq!(off, Pos2::new(8.0, 1080.0 - 8.0 - 44.0), "a plate dragged off the screen is clamped fully on it");
        let narrow = Rect::from_min_size(Pos2::new(1920.0, 0.0), Vec2::new(640.0, 480.0));
        let squeezed = at(Some(dropped), narrow, PLATE, EDGE);
        assert_eq!(squeezed.x, 1928.0, "a monitor narrower than the plate pins it to the left edge of that monitor");
    }

    fn sensed(pointer: Option<Pos2>, held: bool, escape: bool) -> Sensed {
        let plate = Rect::from_min_size(Pos2::new(580.0, 400.0), PLATE);
        Sensed { pointer, plate, screen: SCREEN, held, escape }
    }

    #[test]
    fn the_overlay_shows_on_its_spot_or_the_top_edge_hides_after_a_second_and_a_half_and_never_while_held() {
        let mut reveal = Reveal::default();
        assert!(!reveal.step(0.0, &sensed(Some(Pos2::new(100.0, 900.0)), false, false)), "hidden until the pointer comes near");
        assert!(reveal.step(0.1, &sensed(Some(Pos2::new(900.0, 2.0)), false, false)), "the top-edge hot zone brings it back at its remembered spot");
        assert!(reveal.step(0.2, &sensed(Some(Pos2::new(900.0, 420.0)), false, false)), "on the plate it stays");
        assert!(reveal.step(0.3, &sensed(Some(Pos2::new(100.0, 900.0)), false, false)), "just left: still shown");
        assert!(reveal.step(1.79, &sensed(Some(Pos2::new(100.0, 900.0)), false, false)));
        assert!(!reveal.step(1.81, &sensed(Some(Pos2::new(100.0, 900.0)), false, false)), "hidden 1.5 s after the pointer left");
        assert!(reveal.step(2.0, &sensed(Some(Pos2::new(570.0, 395.0)), false, false)), "the plate's spot plus a margin reveals it");
        assert!(reveal.step(3.0, &sensed(Some(Pos2::new(100.0, 900.0)), true, false)), "a popover, scrubbing or a drag holds it");
        assert!(reveal.step(9.0, &sensed(Some(Pos2::new(100.0, 900.0)), true, false)));
        assert!(reveal.step(9.1, &sensed(Some(Pos2::new(100.0, 900.0)), false, false)), "released, the clock starts again");
        assert!(!reveal.step(10.7, &sensed(Some(Pos2::new(100.0, 900.0)), false, false)));
        reveal.step(11.0, &sensed(Some(Pos2::new(900.0, 420.0)), false, false));
        assert!(reveal.step(11.1, &sensed(Some(Pos2::new(900.0, 420.0)), true, true)), "Esc while a popover is open closes the popover, not the overlay");
        assert!(!reveal.step(11.2, &sensed(Some(Pos2::new(900.0, 420.0)), false, true)), "then Esc hides it");
        assert!(!reveal.step(11.3, &sensed(Some(Pos2::new(900.0, 420.0)), false, false)), "and the pointer resting on its spot does not bring it straight back");
        assert!(!reveal.step(11.4, &sensed(Some(Pos2::new(100.0, 900.0)), false, false)));
        assert!(reveal.step(11.5, &sensed(Some(Pos2::new(900.0, 420.0)), false, false)), "coming back to it does");
    }

    #[test]
    fn the_scrubber_maps_the_pointer_and_load_marks_as_the_shell_timeline_does_for_the_same_span() {
        let c = scene_style::FamilyStyles::at(scene_style::Scale::new(1.0).expect("a unit scale")).chrome;
        let extent = Extent { first: 0.0, last: 64_000.0 };
        let rect = Rect::from_min_size(Pos2::new(300.0, 20.0), Vec2::new(SCRUBBER_WIDTH, 24.0));
        let scrub = Scrub { rect, extent, c: &c };
        let timeline = Geometry::of(&c, scene_marks::Rect::new(300.0, 20.0, 540.0, 44.0), View::whole(extent), 0.0);
        for x in [300.0, 320.5, 420.0, 539.0] {
            let shell = timeline.scale.hour(x - 300.0).clamp(extent.first, extent.last);
            assert!((scrub.hour_at(x) - shell).abs() < 1e-6, "{x}: {} vs {shell}", scrub.hour_at(x));
        }
        for hour in [0.0, 16_000.0, 64_000.0] {
            assert!((scrub.x_of(hour) - (300.0 + timeline.scale.x(hour))).abs() < 1e-4, "{hour}");
        }
        assert_eq!(scrub.hour_at(0.0), extent.first, "left of the rail is the first hour");
        assert_eq!(scrub.hour_at(5000.0), extent.last);
    }
}
