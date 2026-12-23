mod change;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use app_agent::{Failure, Reply, Request, Warning};
use app_state::app::{AppEvent, Location, MapPage, Section};
use serde_json::{Map, Value, json};

use crate::data;
use crate::shell::Shell;

pub(crate) const HOVER_SECONDS: f64 = 1.0;

pub trait Frames {
    fn shell(&mut self) -> &mut Shell;
    fn view(&self) -> &Shell;
    fn turn(&mut self, dt: f64, app: Vec<AppEvent>, events: Vec<egui::Event>) -> Result<(), String>;
    fn shot(&mut self) -> Result<app_capture::Shot, String>;
    fn shot_region(&mut self, clip: [u32; 4]) -> Result<app_capture::Shot, String> {
        self.shot()?.crop(clip[0], clip[1], clip[2], clip[3])
    }
    fn popout_shot(&mut self) -> Result<Option<(app_capture::Shot, f32)>, String>;
    fn drawing(&self) -> bool {
        true
    }
    fn set_drawing(&mut self, _on: bool) {}
    fn hold_clock(&mut self, _on: bool) {}
    fn draw_once(&mut self) -> Result<(), String> {
        self.turn(0.0, Vec::new(), Vec::new())
    }
    fn wait_wake(&self, within: Duration) {
        std::thread::sleep(within);
    }
    fn as_headless_mut(&mut self) -> Option<&mut super::host::Headless> {
        None
    }
    fn resize(&mut self, size: [u32; 2], scale: Option<f32>) -> Result<(), String>;
    fn size(&self) -> [u32; 2];
    fn scale(&self) -> f32;
    fn window(&self) -> bool;
    fn out(&self) -> PathBuf;
    fn session(&self) -> String;
    fn user_active(&self) -> bool {
        false
    }
    fn lease(&self) -> bool {
        false
    }
}

pub trait App {
    fn view(&self) -> &Shell;
    fn run(&mut self, request: &Request, cancel: &Arc<AtomicBool>) -> Reply;
}

pub fn takes_clicks<'a>(role: &str, mut actions: impl Iterator<Item = &'a str>) -> bool {
    actions.any(|action| action == "click" || (action == "focus" && role != "group"))
}

#[derive(Clone, Debug, PartialEq)]
struct Node {
    role: String,
    name: String,
    value: Option<String>,
    rect: egui::Rect,
    visible: bool,
    depth: usize,
    actions: Vec<String>,
    state: Vec<String>,
}

impl Node {
    fn takes_clicks(&self) -> bool {
        takes_clicks(&self.role, self.actions.iter().map(String::as_str))
    }

    fn inside(&self, outer: &Node) -> bool {
        outer.rect.expand(0.5).contains_rect(self.rect) && self != outer
    }

    fn json(&self, at: usize) -> Value {
        let mut out = json!({ "ref": format!("e{}", at + 1), "role": self.role, "name": self.name, "box": edges(self.rect).map(|v| (v * 10.0).round() / 10.0), "depth": self.depth });
        if let Some(value) = &self.value {
            out["value"] = json!(value);
        }
        if !self.actions.is_empty() {
            out["actions"] = json!(self.actions);
        }
        if !self.state.is_empty() {
            out["state"] = json!(self.state);
        }
        out
    }
}

#[derive(Default)]
pub struct Memory {
    generation: u64,
    ref_offset: usize,
    published: bool,
    nodes: Vec<Node>,
    shots: u64,
}

pub struct Picture {
    shot: app_capture::Shot,
    region: Option<[f32; 4]>,
    ppp: f32,
    edge: u32,
    path: PathBuf,
    generation: u64,
    inline: bool,
    beside: bool,
}

impl Picture {
    fn pack(self) -> Result<Value, Failure> {
        let failed = |error: std::io::Error| Failure::failed("write.failed", format!("{}: {error}", self.path.display()));
        let shot = match self.region {
            Some(region) => crop(&self.shot, region, self.ppp)?,
            None => self.shot,
        };
        let shot = shrink(shot, self.edge);
        let mut bytes = Vec::new();
        shot.png_fast_into(&mut bytes).map_err(failed)?;
        content_reader_layers::disk_cache::write_atomic(&self.path, &bytes).map_err(failed)?;
        let mut out = json!({ "path": self.path, "size": [shot.width, shot.height], "bytes": bytes.len(), "generation": self.generation });
        if self.inline {
            out["png"] = json!(base64(&bytes));
        }
        Ok(out)
    }

    pub fn packed_into(self, mut reply: Reply) -> Reply {
        let beside = self.beside;
        reply.result = reply.result.and_then(|mut value| {
            let shot = self.pack()?;
            if !beside {
                return Ok(shot);
            }
            value["shot"] = shot;
            Ok(value)
        });
        reply
    }
}

pub struct Operator<'a> {
    pub frames: &'a mut dyn Frames,
    pub picture: Option<Picture>,
    memory: Memory,
    cancel: Arc<AtomicBool>,
    warnings: Vec<Warning>,
}

struct Target {
    at: egui::Pos2,
    said: Value,
    named: Option<String>,
    camera: Option<app_state::map::Place>,
}

impl<'a> Operator<'a> {
    pub fn new(frames: &'a mut dyn Frames) -> Self {
        Self::with(frames, Memory::default())
    }

    pub fn with(frames: &'a mut dyn Frames, memory: Memory) -> Self {
        Operator { frames, picture: None, memory, cancel: Arc::default(), warnings: Vec::new() }
    }

    pub(crate) fn into_memory(self) -> Memory {
        self.memory
    }

    pub(super) fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }
}

fn body_reading(body: Option<&widget_core::Body>, out: &mut Map<String, Value>) {
    out.insert("body".into(), json!(body.map_or("absent", |body| body.kind().name())));
    let Some(body) = body else { return };
    if let widget_core::Body::Blocked { ask, .. } = body {
        if let Some(says) = &ask.title {
            out.insert("says".into(), json!(&**says));
        }
        if let Some(control) = &ask.control {
            out.insert("control".into(), json!(control.label()));
        }
    }
    if let Some(reason) = body.reason() {
        out.insert("reason".into(), json!(reason));
    }
}

fn lower(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.chars().enumerate() {
        if c.is_uppercase() && at > 0 {
            out.push('-');
        }
        out.extend(c.to_lowercase());
    }
    out
}

fn edges(rect: egui::Rect) -> [f32; 4] {
    [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
}

fn map_on_page(shell: &Shell) -> bool {
    shell.app.location() == Location::Map && shell.map.is_open() && shell.app.map_place() == Some(app_state::map::MapSurface::Page)
}

fn nodes(shell: &Shell, size: [f32; 2]) -> Vec<Node> {
    let mut out = Vec::new();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));
    let tree = shell.chrome.tree();
    let mut published = HashMap::new();
    let ppp = shell.pixels_per_point;
    let pixels = |rect: egui::Rect| edges(rect).map(|point| (point * ppp).round() as i32);
    for node in &tree {
        let unlabelled = if node.role == "ScrollBar" { "Scroll Bar" } else { "" };
        let name = node.label.as_deref().filter(|label| !label.is_empty()).unwrap_or(unlabelled);
        if name.is_empty() && node.actions.is_empty() && node.value.is_none() {
            continue;
        }
        let Some(bounds) = node.bounds else { continue };
        let mut state = Vec::new();
        if node.focused {
            state.push("focused".to_owned());
        }
        if shell.app.location() == Location::Analytics {
            published.insert((node.role.as_str(), name, pixels(bounds)), out.len());
        }
        out.push(Node {
            role: lower(&node.role),
            name: name.to_owned(),
            value: node.value.clone(),
            rect: bounds,
            visible: bounds.intersect(screen).is_positive(),
            depth: node.depth,
            actions: if node.role == "Label" { Vec::new() } else { node.actions.iter().map(|action| lower(action)).collect() },
            state,
        });
    }
    if map_on_page(shell) {
        out.push(Node { role: "map".into(), name: "Map".into(), value: None, rect: shell.central.intersect(screen), visible: true, depth: 1, actions: vec!["hover".into(), "click".into(), "scroll".into()], state: Vec::new() });
    }
    if shell.app.location() != Location::Analytics {
        return out;
    }
    let area = shell.points(shell.dashboard_area()).intersect(screen);
    for (at, widget) in shell.dashboard.widgets().iter().enumerate() {
        if widget.hidden {
            continue;
        }
        let shown = shell.points(shell.dashboard.shown_rect(widget));
        let clip = shown.intersect(area);
        for node in shell.dashboard.semantics(at) {
            let Some(bounds) = crate::access::node_rect(shown, egui::Rect::EVERYTHING, node.bounds, ppp) else { continue };
            let clipped = bounds.intersect(clip);
            let visible = clipped.is_positive();
            let bounds = if visible { clipped } else { bounds };
            let role = format!("{:?}", node.role);
            let index = published.get(&(role.as_str(), node.name.as_str(), pixels(bounds))).copied().unwrap_or_else(|| {
                let index = out.len();
                out.push(Node {
                    role: lower(&role),
                    name: node.name,
                    value: node.value.map(|value| value.spoken),
                    rect: bounds,
                    visible,
                    depth: 4,
                    actions: Vec::new(),
                    state: Vec::new(),
                });
                index
            });
            let target = &mut out[index];
            let actions: &[&str] = if matches!(role.as_str(), "List" | "Label") { &["hover"] } else { &["hover", "click"] };
            for &action in actions {
                if !target.actions.iter().any(|held| held == action) {
                    target.actions.push(action.to_owned());
                }
            }
            if node.pressed == Some(true) {
                target.state.push("pressed".to_owned());
            }
        }
    }
    out
}

fn pair(text: &str, what: &str) -> Result<[f32; 2], Failure> {
    let parts: Vec<f32> = text.split(',').map(|part| part.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| Failure::usage("args.invalid", format!("{what} takes X,Y numbers, not {text:?}.")))?;
    match parts[..] {
        [x, y] if x.is_finite() && y.is_finite() => Ok([x, y]),
        _ => Err(Failure::usage("args.invalid", format!("{what} takes X,Y numbers, not {text:?}."))),
    }
}

fn triple(text: &str, what: &str) -> Result<[f32; 3], Failure> {
    let parts: Vec<f32> = text.split(',').map(|part| part.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| Failure::usage("args.invalid", format!("{what} takes X,Z,HEIGHT, not {text:?}.")))?;
    match parts[..] {
        [x, z, h] if parts.iter().all(|v| v.is_finite()) && h > 0.0 => Ok([x, z, h]),
        _ => Err(Failure::usage("args.invalid", format!("{what} takes X,Z,HEIGHT with a height above zero, not {text:?}."))),
    }
}

pub(super) fn size_of(text: &str) -> Result<[u32; 2], Failure> {
    use app_agent::registry::LARGEST_FRAME;
    app_agent::request::size_of(text, LARGEST_FRAME).ok_or_else(|| Failure::usage("args.invalid", format!("A size is WxH in whole pixels up to {}x{}, not {text:?}.", LARGEST_FRAME[0], LARGEST_FRAME[1])))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from(chunk[0]) << 16 | u32::from(*chunk.get(1).unwrap_or(&0)) << 8 | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

pub(super) fn crop_bounds(size: [u32; 2], region: [f32; 4], ppp: f32) -> Result<[u32; 4], Failure> {
    if !region.iter().all(|v| v.is_finite()) {
        return Err(Failure::usage("region.invalid", "The region needs finite coordinates."));
    }
    let clamp = |v: f32, max: u32| ((v * ppp).round().max(0.0) as u32).min(max);
    let (x0, y0, x1, y1) = (clamp(region[0], size[0]), clamp(region[1], size[1]), clamp(region[2], size[0]), clamp(region[3], size[1]));
    let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    if w == 0 || h == 0 {
        return Err(Failure::usage("region.invalid", format!("crop {x0},{y0},{w},{h} is not inside the {}x{} picture", size[0], size[1])));
    }
    Ok([x0, y0, w, h])
}

pub(super) fn crop(shot: &app_capture::Shot, region: [f32; 4], ppp: f32) -> Result<app_capture::Shot, Failure> {
    let [x0, y0, w, h] = crop_bounds([shot.width, shot.height], region, ppp)?;
    shot.crop(x0, y0, w, h).map_err(|why| Failure::usage("region.invalid", why))
}

fn shrink(shot: app_capture::Shot, edge: u32) -> app_capture::Shot {
    let longest = shot.width.max(shot.height);
    if edge == 0 || longest <= edge {
        return shot;
    }
    let scale = f64::from(edge) / f64::from(longest);
    let (width, height) = (((f64::from(shot.width) * scale).round() as u32).max(1), ((f64::from(shot.height) * scale).round() as u32).max(1));
    let mut rgba = vec![0_u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let (sx0, sy0) = ((f64::from(x) / scale) as u32, (f64::from(y) / scale) as u32);
            let (sx1, sy1) = ((((f64::from(x) + 1.0) / scale) as u32).clamp(sx0 + 1, shot.width), (((f64::from(y) + 1.0) / scale) as u32).clamp(sy0 + 1, shot.height));
            let mut sum = [0_u64; 4];
            let mut count = 0;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let at = ((sy * shot.width + sx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += u64::from(shot.rgba[at + c]);
                    }
                    count += 1;
                }
            }
            let at = ((y * width + x) * 4) as usize;
            for c in 0..4 {
                rgba[at + c] = (sum[c] / count.max(1)) as u8;
            }
        }
    }
    app_capture::Shot { width, height, rgba }
}

fn modifiers(names: &[&str]) -> Result<egui::Modifiers, Failure> {
    let mut out = egui::Modifiers::NONE;
    for name in names {
        match name.to_lowercase().as_str() {
            "ctrl" | "control" => {
                out.ctrl = true;
                out.command = true;
            }
            "shift" => out.shift = true,
            "alt" => out.alt = true,
            other => return Err(Failure::usage("key.unknown", format!("{other} isn't a modifier: use ctrl, shift or alt."))),
        }
    }
    Ok(out)
}

fn key_events(combo: &str) -> Result<Vec<egui::Event>, Failure> {
    let parts: Vec<&str> = combo.split('+').map(str::trim).filter(|part| !part.is_empty()).collect();
    let (last, held) = parts.split_last().ok_or_else(|| Failure::usage("key.unknown", "An empty key was given."))?;
    let key = egui::Key::from_name(last).or_else(|| egui::Key::from_name(&last.to_uppercase())).or_else(|| {
        let mut chars = last.chars();
        let first = chars.next()?.to_uppercase().collect::<String>();
        egui::Key::from_name(&format!("{first}{}", chars.as_str().to_lowercase()))
    });
    let key = key.ok_or_else(|| Failure::usage("key.unknown", format!("{last:?} isn't a key name (try Escape, Enter, Tab, Space, ArrowUp, A, F1).")))?;
    let modifiers = modifiers(held)?;
    let event = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
    Ok(vec![event(true), event(false)])
}

enum DragStep {
    Frame(f64, Vec<egui::Event>),
    Cancel,
}

fn button(request: &Request) -> egui::PointerButton {
    match request.str("button") {
        Some("secondary") => egui::PointerButton::Secondary,
        Some("middle") => egui::PointerButton::Middle,
        _ => egui::PointerButton::Primary,
    }
}

fn held(request: &Request) -> Result<egui::Modifiers, Failure> {
    let names = request.list("hold");
    modifiers(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

fn press(at: egui::Pos2, button: egui::PointerButton, modifiers: egui::Modifiers, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos: at, button, pressed, modifiers }
}

fn drag(from: egui::Pos2, to: egui::Pos2, button: egui::PointerButton, held: egui::Modifiers, mut send: impl FnMut(DragStep) -> Result<(), Failure>) -> Result<(), Failure> {
    let mut turn = |dt, events| {
        send(DragStep::Frame(dt, events)).inspect_err(|_| {
            let _ = send(DragStep::Cancel);
        })
    };
    turn(0.0, vec![egui::Event::PointerMoved(from), press(from, button, held, true)])?;
    for step in 1..=10 {
        let at = from + (to - from) * (step as f32 / 10.0);
        turn(1.0 / 60.0, vec![egui::Event::PointerMoved(at)])?;
    }
    turn(0.0, vec![egui::Event::PointerMoved(to), press(to, button, held, false)])
}

enum Ground {
    Province(u32),
    Followed { follow: app_state::export::FollowTarget, unit: Option<app_state::export::UnitRef>, tag: Option<String> },
}

impl Ground {
    fn of(text: &str) -> Result<Self, Failure> {
        let unsupported = || Failure::usage("map.frameUnsupported", format!("{text} can't be framed: give province:ID, territory[:TAG], front[:TAG], unit:ID or unit:army:ID."));
        if let Some(id) = text.strip_prefix("province:") {
            return id.parse().map(Ground::Province).map_err(|_| unsupported());
        }
        let (what, tag) = match text.split_once(':') {
            Some((what @ ("territory" | "front"), tag)) => (what, Some(tag.to_uppercase())),
            _ => (text, None),
        };
        let (follow, unit) = crate::args::follow(what).map_err(|_| unsupported())?;
        Ok(Ground::Followed { follow, unit, tag })
    }
}

enum Framing {
    Province(u32),
    Place(app_state::map::Place),
}

struct Settled {
    settled: bool,
    pictured: bool,
    waiting: Vec<Value>,
}

impl Operator<'_> {
    fn logical(&self) -> [f32; 2] {
        let [w, h] = self.frames.size();
        let scale = self.frames.view().pixels_per_point;
        [w as f32 / scale, h as f32 / scale]
    }

    pub(super) fn turn(&mut self, dt: f64, app: Vec<AppEvent>, events: Vec<egui::Event>) -> Result<(), Failure> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(super::cancelled());
        }
        self.frames.turn(dt, app, events).map_err(|why| Failure::failed("gpu.lost", why))?;
        if self.frames.view().agent_stop {
            return Err(super::window::stopped());
        }
        if self.cancel.load(Ordering::Acquire) {
            return Err(super::cancelled());
        }
        Ok(())
    }

    fn holding(&mut self, held: egui::Modifiers, act: impl FnOnce(&mut Self) -> Result<(), Failure>) -> Result<(), Failure> {
        if held.is_none() {
            return act(self);
        }
        let done = self.turn(0.0, Vec::new(), vec![egui::Event::ModifiersChanged(held)]).and_then(|()| act(self));
        self.let_go(egui::Event::ModifiersChanged(egui::Modifiers::NONE))?;
        done
    }

    fn let_go(&mut self, event: egui::Event) -> Result<(), Failure> {
        self.frames.turn(0.0, Vec::new(), vec![event]).map_err(|why| Failure::failed("gpu.lost", why))
    }

    fn run_for(&mut self, seconds: f64) -> Result<(), Failure> {
        let mut last = Instant::now();
        let deadline = last + Duration::from_secs_f64(seconds);
        while last < deadline {
            self.breathe();
            let now = Instant::now();
            self.frames.shell().redraw = true;
            self.turn((now - last).as_secs_f64(), Vec::new(), Vec::new())?;
            last = now;
        }
        Ok(())
    }

    pub(super) fn pictured(&self) -> (bool, Vec<Value>) {
        self.pictured_since(None)
    }

    fn pictured_since(&self, asked: Option<i32>) -> (bool, Vec<Value>) {
        let shell = self.frames.view();
        if shell.app.page() == Location::Simulator {
            let waiting: Vec<Value> = shell.simulator_waits().into_iter().map(|reason| json!({ "widget": 0, "title": "Simulator", "reason": reason })).collect();
            return (waiting.is_empty(), waiting);
        }
        if shell.app.campaigns().shown().is_none() {
            return (true, Vec::new());
        }
        let Some(sample) = crate::measure::playhead(shell) else { return (false, Vec::new()) };
        let hour = sample.hour();
        let caught_up = |shown: i32| shown == hour || (sample.playing && asked.is_some_and(|asked| (asked..=hour).contains(&shown)));
        let census = crate::measure::census(shell, caught_up);
        let waiting: Vec<Value> = census
            .widgets
            .iter()
            .filter(|(_, standing)| !standing.settled())
            .map(|(at, _)| {
                let title = shell.dashboard.widgets().get(*at).map_or_else(|| "Map".to_owned(), |widget| widget.title.clone());
                json!({ "widget": shell.dashboard.widgets().get(*at).map_or(0, |widget| widget.placement.0), "title": title })
            })
            .collect();
        let mut waiting = waiting;
        let mut pictured = census.visible() > 0 && census.pending() == 0;
        if shell.app.page() == Location::Map && shell.map.loading() {
            pictured = false;
            let parts = shell.map.loading_parts().map(|parts| parts.join(", ")).unwrap_or_default();
            waiting.push(json!({ "widget": 0, "title": "Map", "reason": format!("the map is still loading {parts}") }));
        }
        if shell.analytics_updating() {
            pictured = false;
            waiting.push(json!({ "widget": 0, "title": "Analytics", "reason": app_details::native::ANALYTICS_UPDATING }));
        }
        let windows = shell.windows_awaited(self.frames.window());
        pictured &= windows.is_empty();
        waiting.extend(windows.into_iter().map(|reason| json!({ "widget": 0, "title": "Window", "reason": reason })));
        (pictured, waiting)
    }

    fn choose_map_mode(&mut self, request: &Request, token: &str) -> Result<(), Failure> {
        let modes = &self.frames.view().app.map().feedback().modes;
        let Some(choice) = modes.iter().find(|mode| mode.token == token) else {
            let listed: Vec<&str> = modes.iter().map(|mode| mode.token.as_str()).collect();
            let failure = Failure::usage("map.modeUnknown", format!("The map lists no mode {token}.")).details(json!({ "modes": listed }));
            return Err(if listed.is_empty() { failure.hint("The map lists its modes once it has loaded; `app wait --pictured` first.") } else { failure });
        };
        if let Some(why) = &choice.unavailable {
            return Err(Failure::usage("map.modeUnavailable", format!("The map can't show {}: {}", choice.label, viewer::embed::plain(why))));
        }
        self.turn(0.0, vec![AppEvent::Map(app_state::map::MapSurface::Page, app_state::map::MapEvent::Mode(token.to_owned()))], Vec::new())?;
        if request.flag("noSettle") {
            return Ok(());
        }
        let timeout = request.number("timeout").unwrap_or(10.0);
        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        self.clock_held(|this| loop {
            let shown = this.frames.view().map.mode_shown();
            let ready = this.frames.view().map.report_ready();
            if shown.as_deref() == Some(token) && ready {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(Failure::timeout(format!("The map didn't finish showing {token} within {timeout} seconds.")).details(json!({ "shown": shown, "ready": ready })));
            }
            this.turn(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
            this.breathe();
        })
    }

    fn loaded_map_report(&mut self, request: &Request) -> Result<Value, Failure> {
        let timeout = request.number("timeout").unwrap_or(10.0);
        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        self.clock_held(|this| loop {
            let report = this.map_report();
            if report["loaded"] == true || Instant::now() >= deadline {
                return Ok(report);
            }
            this.turn(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
            this.breathe();
        })
    }

    fn map_report(&self) -> Value {
        let shell = self.frames.view();
        let Some(report) = shell.map.report() else { return Value::Null };
        let modes: Vec<Value> = shell.app.map().feedback().modes.iter().map(|mode| json!({ "token": mode.token, "label": mode.label, "unavailable": mode.unavailable.as_deref().map(viewer::embed::plain) })).collect();
        json!({
            "shown": report.shown.map(|shown| json!({ "branch": shown.branch, "hour": data::time(shown.hour), "stale": shown.stale })),
            "loaded": report.loaded,
            "waiting": report.waiting,
            "side": report.side,
            "mode": report.mode,
            "modeShown": report.mode_shown,
            "modeLine": report.mode_line,
            "modes": modes,
            "layersHour": report.layers_hour,
            "layers": report.layers.iter().map(|layer| json!({ "name": layer.name, "ready": layer.ready, "hour": layer.hour, "refused": layer.refused })).collect::<Vec<_>>(),
            "province": report.province.map(|province| json!({ "id": province.id, "owner": province.owner, "controller": province.controller, "painted": province.painted })),
            "counters": { "hour": report.counters.hour, "land": report.counters.land, "naval": report.counters.naval, "landCombats": report.counters.land_combats, "navalCombats": report.counters.naval_combats, "questionMarked": report.counters.question_marked, "unplaced": report.counters.unplaced, "units": report.counters.units },
            "refused": shell.map.refused,
            "layersRefused": shell.map.layers_refused,
            "warnings": report.warnings,
        })
    }

    fn without_drawing<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        if self.frames.window() {
            return body(self);
        }
        let was = self.frames.drawing();
        self.frames.set_drawing(false);
        let out = body(self);
        self.frames.set_drawing(was);
        out
    }

    fn clock_held<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        self.frames.hold_clock(true);
        let out = self.without_drawing(body);
        self.frames.hold_clock(false);
        out
    }

    fn draw_once(&mut self) -> Result<(), Failure> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(super::cancelled());
        }
        self.frames.draw_once().map_err(|why| Failure::failed("gpu.lost", why))?;
        if self.frames.view().agent_stop {
            return Err(super::window::stopped());
        }
        if self.cancel.load(Ordering::Acquire) {
            return Err(super::cancelled());
        }
        Ok(())
    }

    fn map_closed(&self) -> Option<String> {
        let shell = self.frames.view();
        (shell.app.page() == Location::Map && !shell.map.is_open() && !shell.map.loading()).then(|| {
            let failed = shell.app.snapshot().json().ok().and_then(|snapshot| snapshot["map"]["why"].as_str().map(str::to_owned));
            failed.or_else(|| shell.map.refused.clone()).unwrap_or_else(|| "The map isn't open, so nothing on it can be pictured.".to_owned())
        })
    }

    fn settle(&mut self, request: &Request) -> Result<Settled, Failure> {
        if request.flag("noSettle") {
            self.turn(0.0, Vec::new(), Vec::new())?;
            return Ok(Settled { settled: false, pictured: false, waiting: Vec::new() });
        }
        let default_timeout = if self.frames.view().analytics_updating() { 60.0 } else { 10.0 };
        let timeout = Duration::from_secs_f64(request.number("timeout").unwrap_or(default_timeout));
        let deadline = Instant::now() + timeout;
        self.clock_held(|this| {
            this.turn(0.0, Vec::new(), Vec::new())?;
            let asked = this.frames.view().app.sample().map(|sample| sample.hour());
            let mut ready_before = false;
            loop {
                let (pictured, waiting) = this.pictured_since(asked);
                let shell = this.frames.view();
                let scrolling = shell.any_scrolling();
                let expanding = shell.app.page() == Location::Analytics && shell.chrome.expansion().is_some_and(|frame| {
                    shell.app.expanded() != Some(frame.placement) || frame.grow < 1.0 || frame.others > 0.0
                });
                let gliding = shell.map_settling();
                let opening = shell.chrome.moving();
                let moving = scrolling || expanding || opening || gliding.is_some();
                let ready = pictured && !moving;
                if ready && (ready_before || !this.window_open()) {
                    return Ok(Settled { settled: true, pictured: true, waiting: Vec::new() });
                }
                ready_before = ready;
                if !pictured && !moving && let Some(why) = this.map_closed() {
                    return Ok(Settled { settled: true, pictured: false, waiting: vec![json!({ "widget": 0, "title": "Map", "reason": why })] });
                }
                if !ready && Instant::now() >= deadline {
                    let mut waiting = waiting;
                    if scrolling {
                        waiting.push(json!({ "widget": 0, "title": "Scroll", "reason": "Scrolling is still settling." }));
                    }
                    if expanding {
                        waiting.push(json!({ "widget": 0, "title": "Analytics", "reason": "The widget is still expanding or restoring." }));
                    }
                    if opening {
                        waiting.push(json!({ "widget": 0, "title": "BattlePlan", "reason": "A menu or bar is still opening or closing." }));
                    }
                    if let Some(why) = gliding {
                        waiting.push(json!({ "widget": 0, "title": "Map", "reason": why }));
                    }
                    return Ok(Settled { settled: true, pictured: false, waiting });
                }
                this.turn(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
                if !moving {
                    this.breathe();
                }
            }
        })
    }

    fn window_open(&self) -> bool {
        !self.frames.view().app.details().windows().is_empty()
    }

    pub(super) fn breathe(&self) {
        if !self.frames.window() {
            self.frames.wait_wake(Duration::from_millis(5));
        }
    }

    fn observed(&mut self, request: &Request, out: Map<String, Value>) -> Result<Value, Failure> {
        let settled = self.settle(request)?;
        self.with_observations(request, out, settled)
    }

    fn with_observations(&mut self, request: &Request, mut out: Map<String, Value>, settled: Settled) -> Result<Value, Failure> {
        out.insert("settled".into(), json!(settled.settled));
        out.insert("pictured".into(), json!(settled.pictured));
        if !settled.waiting.is_empty() {
            out.insert("waiting".into(), Value::Array(settled.waiting));
        }
        if request.flag("state") {
            out.insert("state".into(), self.state(&[]));
        }
        if request.flag("ui") {
            out.insert("ui".into(), self.ui(None, None, None, None, false, 150, 0)?);
        }
        if request.flag("shot") {
            self.shoot(None, 0, false, false, true)?;
        }
        Ok(Value::Object(out))
    }

    fn listing(&mut self) -> &[Node] {
        let size = self.logical();
        let fresh = nodes(self.frames.view(), size);
        if fresh != self.memory.nodes {
            self.memory.generation += 1;
            self.memory.ref_offset += self.memory.nodes.len();
            self.memory.published = false;
            self.memory.nodes = fresh;
        }
        &self.memory.nodes
    }

    fn on_frame(&self, at: egui::Pos2, said: &str) -> Result<egui::Pos2, Failure> {
        let [width, height] = self.logical();
        if (0.0..width).contains(&at.x) && (0.0..height).contains(&at.y) {
            return Ok(at);
        }
        Err(Failure::usage("ui.offScreen", format!("{said} is outside the frame, which is {width:.0} by {height:.0}.")))
    }

    fn target(&mut self, request: &Request, key: &str) -> Result<Target, Failure> {
        let text = request.str(key).unwrap_or_default();
        let [width, height] = self.logical();
        if let Some(at) = text.strip_prefix("at:") {
            let [x, y] = pair(at, "at:")?;
            let at = self.on_frame(egui::pos2(x, y), text)?;
            return Ok(Target { at, said: json!({ "at": [x, y] }), named: None, camera: None });
        }
        if let Some(at) = text.strip_prefix("map:") {
            let [x, z] = pair(at, "map:")?;
            let shell = self.frames.view();
            if shell.app.location() != Location::Map {
                return Err(Failure::usage("map.notOpen", "The map isn't showing.").hint("`app show map` first."));
            }
            if !map_on_page(shell) {
                let why = if shell.map.is_open() { "The map is open in another window, so it isn't on this page.".to_owned() } else { self.map_closed().unwrap_or_else(|| "The map is still loading.".to_owned()) };
                return Err(Failure::usage("map.notOpen", why).hint("`app state --fields map` says what the map is doing."));
            }
            let camera = app_state::map::Place { x, z, height: shell.map.camera().map_or(600.0, |place| place.height) };
            return Ok(Target { at: shell.central.center(), said: json!({ "map": [x, z], "cameraMoved": true }), named: None, camera: Some(camera) });
        }
        let (at, node) = self.target_node(request, text)?;
        let seen = node.rect.intersect(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height)));
        Ok(Target { at: seen.center(), said: node.json(at), named: Some(node.name.clone()), camera: None })
    }

    fn reach(&mut self, target: &Target) -> Result<(), Failure> {
        let Some(place) = target.camera else { return Ok(()) };
        self.frames.shell().map.place(place);
        self.turn(0.0, Vec::new(), Vec::new())
    }

    fn target_node(&mut self, request: &Request, text: &str) -> Result<(usize, &Node), Failure> {
        self.listing();
        let listing = &self.memory.nodes;
        let offset = self.memory.ref_offset;
        if let Some(reference) = text.strip_prefix("ref:") {
            let index = reference.trim_start_matches('e').parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or_else(|| Failure::usage("args.invalid", format!("{text} isn't a ref like ref:e12.")))?;
            let Some(node) = index.checked_sub(offset).and_then(|at| listing.get(at)).filter(|_| self.memory.published) else {
                return Err(Failure::usage("ui.stale", format!("{text} is from an older UI; what is on screen changed.")).hint("Run `app ui` again for fresh refs."));
            };
            if !node.visible {
                return Err(Failure::usage("ui.notFound", format!("{text} is off screen.")));
            }
            return Ok((index, node));
        }
        let role = request.str("role");
        let within = request.str("within").map(|name| listing.iter().filter(|node| node.name == name).cloned().collect::<Vec<_>>());
        if let Some(outer) = &within
            && outer.is_empty()
        {
            return Err(Failure::usage("ui.notFound", format!("Nothing is named {:?} to look within.", request.str("within").unwrap_or_default())));
        }
        let found: Vec<(usize, &Node)> = listing
            .iter()
            .enumerate()
            .filter(|(_, node)| node.name == text && role.is_none_or(|role| node.role == role) && within.as_ref().is_none_or(|outer| outer.iter().any(|outer| node.inside(outer))))
            .filter(|(_, node)| node.visible)
            .collect();
        match found.as_slice() {
            [] => {
                let near = app_agent::request::nearest(text, listing.iter().filter(|node| !node.name.is_empty()).map(|node| node.name.as_str()));
                Err(Failure::usage("ui.notFound", format!("Nothing on screen is named {text:?}.")).hint(format!("Nearest: {}. `app ui --match TEXT` lists names.", near.join(", "))).details(json!({ "nearest": near })))
            }
            [(at, node)] => Ok((offset + at, node)),
            many => Err(Failure::usage("ui.ambiguous", format!("{} nodes are named {text:?}.", many.len())).hint("Narrow with --role or --within, or use a ref.").details(json!({ "candidates": many.iter().take(8).map(|(at, node)| node.json(offset + at)).collect::<Vec<_>>() }))),
        }
    }

    fn hands_off(&self) -> Result<(), Failure> {
        if self.frames.user_active() || self.frames.view().app.input().holder(crate::input::POINTER).is_some() {
            return Err(Failure::busy("window.userActive", "The user is using the window right now, so pointer and key commands wait.").hint("Try again in a few seconds."));
        }
        Ok(())
    }

    fn by_hand(&mut self, request: &Request, act: impl FnOnce(&mut Self) -> Result<(), Failure>) -> Result<(), Failure> {
        let path = request.path("file");
        let unwritable = path.as_deref().and_then(|path| super::unwritable(path, request.data.as_deref()));
        let context = self.frames.view().chrome.context().clone();
        let before = context.memory(Clone::clone);
        self.frames.shell().agent_file = Some(crate::shell::AgentFile { path, unwritable, ..Default::default() });
        let done = act(self).and_then(|()| self.turn(0.0, Vec::new(), Vec::new())).and_then(|()| self.file_used());
        let headless = !self.frames.window();
        let file = std::mem::replace(&mut self.frames.shell().agent_file, headless.then(Default::default)).unwrap_or_default();
        done?;
        if let Some(refused) = file.refused {
            return Err(refused);
        }
        if file.asked && file.path.is_none() {
            context.memory_mut(|memory| *memory = before);
            self.clock_held(|this| this.run_for(0.2))?;
            return Err(Failure::usage("ui.needsFile", "That opens a file window, which an agent can't use.").hint("Give the file or folder with `app click TARGET --file PATH`."));
        }
        if let Some(path) = file.path.filter(|_| !file.asked) {
            self.warnings.push(Warning::new("ui.fileUnused", format!("Nothing asked for a file, so {} was not used.", path.display())));
        }
        Ok(())
    }

    fn file_used(&mut self) -> Result<(), Failure> {
        use app_state::files::Files;
        use app_state::session::Campaign;
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let shell = self.frames.view();
            let Some(file) = shell.agent_file.as_ref().filter(|file| file.asked) else { return Ok(()) };
            let working = file.job && matches!(shell.app.files().state(), Files::Busy { .. });
            if file.answers_due == 0 && !working && (file.path.is_none() || file.refused.is_some()) {
                return Ok(());
            }
            let path = file.path.clone().unwrap_or_default();
            let slot = shell.app.campaigns().holding(&path).and_then(|role| shell.app.campaigns().slot(role));
            let refused = shell.app.notices().about(&app_state::notice::About::Fact(app_state::app::FOLDER_REFUSED.into())).map(|notice| notice.text.clone());
            let chosen = file.folder.is_none_or(|folder| folder.get(shell.app.settings().value()) == Some(&path));
            let ended = match (shell.app.files().state(), slot.map(app_state::session::Slot::state)) {
                _ if file.answers_due > 0 => None,
                (Files::Busy { .. }, _) if file.job => None,
                (Files::Failed { why, .. }, _) if file.job => Some(Err(why.clone())),
                (_, Some(Campaign::Opening { .. })) => None,
                (_, Some(Campaign::Failed { why, .. })) => Some(Err(why.clone())),
                _ if !chosen => refused.map(Err),
                _ => Some(Ok(())),
            };
            match ended {
                Some(Ok(())) => return Ok(()),
                Some(Err(why)) => {
                    if file.job {
                        self.turn(0.0, vec![AppEvent::Files(app_state::files::FilesEvent::Dismiss)], Vec::new())?;
                    }
                    return Err(Failure::failed("ui.fileRefused", why));
                }
                None if Instant::now() >= deadline => return Err(Failure::timeout(format!("BattlePlan was still working with {} after a minute.", path.display()))),
                None => {
                    self.breathe();
                    self.turn(0.0, Vec::new(), Vec::new())?;
                }
            }
        }
    }

    fn off_frame<T: Send + 'static>(&mut self, name: &str, job: impl FnOnce() -> Result<T, Failure> + Send + 'static) -> Result<T, Failure> {
        let working = std::thread::Builder::new().name(format!("battleplan {name}")).stack_size(crate::window::FRAME_STACK).spawn(job).map_err(|error| Failure::internal(error.to_string()))?;
        self.without_drawing(|this| {
            while !working.is_finished() {
                this.turn(0.0, Vec::new(), Vec::new())?;
                this.breathe();
            }
            working.join().unwrap_or_else(|_| Err(Failure::internal(format!("The {name} stopped unexpectedly."))))
        })
    }

    fn checked_to_open(&mut self, path: &PathBuf, asked: std::collections::BTreeMap<u64, u64>, branch: Option<i64>, hour: Option<i32>) -> Result<Option<u64>, Failure> {
        let app = &self.frames.view().app;
        let held = app.campaigns().holding(path).and_then(|role| app.campaigns().slot(role)?.joins().cloned());
        let (ancestry, path) = (super::Ancestry { asked, held, notes: app.notes().value().clone() }, path.clone());
        self.off_frame("open check", move || super::history_to_open(&path, ancestry, branch, hour))
    }

    fn steady(&mut self, request: &Request) -> Result<(), Failure> {
        self.hands_off()?;
        if request.flag("noSettle") || self.pictured().0 {
            return Ok(());
        }
        self.settle(request)?;
        self.hands_off()
    }

    fn state(&mut self, fields: &[String]) -> Value {
        let session = self.frames.session();
        let window = self.frames.window();
        let lease = self.frames.lease();
        let shell = self.frames.view();
        let app = &shell.app;
        let snapshot = app.snapshot().json().unwrap_or(Value::Null);
        let location = match app.location() {
            Location::Map => "map",
            Location::Analytics => "analytics",
            Location::Simulator => "simulator",
            Location::Settings(_) => "settings",
        };
        let section = match app.location() {
            Location::Settings(Section::Map(_)) => Some("map".to_owned()),
            Location::Settings(section) => Some(lower(&format!("{section:?}"))),
            _ => None,
        };
        let shown = &snapshot["shown"];
        let recording = (!shown.is_null()).then(|| json!({ "path": shown["path"], "name": shown["name"], "branch": shown["branch"], "first": data::time(shown["first"].as_i64().unwrap_or(0) as i32), "last": data::time(shown["last"].as_i64().unwrap_or(0) as i32) }));
        let playback = &snapshot["playback"];
        let playhead = playback["hour"].as_i64().map(|hour| {
            let hour = hour as i32;
            json!({ "hour": hour, "date": data::date(hour), "shownDate": data::shown_date(hour) })
        });
        let level = match app.chosen_speed() {
            app_state::speeds::Chosen::Level(level) => Some(level),
            app_state::speeds::Chosen::Speed(_) => None,
        };
        let page = &snapshot["page"];
        let widgets: Vec<Value> = shell
            .dashboard
            .widgets()
            .iter()
            .enumerate()
            .filter(|(_, widget)| !widget.hidden)
            .map(|(at, widget)| {
                let body = shell.dashboard.body(at);
                let mut out = Map::new();
                out.insert("n".into(), json!(widget.placement.0));
                out.insert("title".into(), json!(widget.title));
                body_reading(body, &mut out);
                Value::Object(out)
            })
            .collect();
        let page_json = (location == "analytics" && !page.is_null()).then(|| json!({ "id": page["id"], "title": page["label"], "widgets": widgets }));
        let menu = page["widgets"].as_array().and_then(|all| all.iter().find(|widget| !widget["popover"].is_null())).map(|widget| json!({ "widget": widget["placement"], "menu": lower(widget["popover"].as_str().unwrap_or_default()) }));
        let map = (location == "map" || shell.map.is_open()).then(|| {
            let mut map = json!({ "open": shell.map.is_open(), "camera": shell.map.camera().map(|place| json!({ "x": place.x, "z": place.z, "height": place.height })) });
            if let Some(why) = snapshot["map"]["why"].as_str().or(shell.map.refused.as_deref()) {
                map["failed"] = json!(why);
            }
            map
        });
        let notices: Vec<Value> = snapshot["notices"].as_array().into_iter().flatten().map(|notice| json!({ "kind": notice["about"].as_object().and_then(|about| about.keys().next().cloned()).unwrap_or_else(|| "notice".into()), "text": notice["text"] })).collect();
        let dialog = snapshot["leaving"]["prompt"].as_object().map(|prompt| json!({ "title": prompt.get("title"), "detail": prompt.get("detail") }));
        let mut loading = Vec::new();
        if shell.map.loading() {
            loading.push("map".to_owned());
        }
        for (at, widget) in shell.dashboard.widgets().iter().enumerate() {
            if !widget.hidden && matches!(shell.dashboard.body(at), Some(widget_core::Body::Loading { .. } | widget_core::Body::Waiting) | None) {
                loading.push(widget.title.clone());
            }
        }
        let mut out = json!({
            "session": session,
            "kind": if window { "window" } else { "headless" },
            "location": location,
            "settingsSection": section,
            "recording": recording,
            "playhead": playhead,
            "playing": playback["playing"].as_bool().unwrap_or(false),
            "speed": { "level": level, "hoursPerSecond": playback["hours_per_second"].as_f64().unwrap_or(0.0) },
            "page": page_json,
            "pages": snapshot["pages"].as_array().into_iter().flatten().map(|entry| json!({ "id": entry["id"], "title": entry["label"] })).collect::<Vec<_>>(),
            "expanded": page["expanded"],
            "menu": menu,
            "details": app.details().windows().iter().map(|window| json!({ "id": window.id.0, "subject": window.subject, "title": window.title })).collect::<Vec<_>>(),
            "map": map,
            "notices": notices,
            "dialog": dialog,
            "loading": loading,
            "agent": { "lease": lease },
        });
        if !fields.is_empty()
            && let Some(object) = out.as_object_mut()
        {
            object.retain(|key, _| fields.iter().any(|field| field == key));
        }
        out
    }

    #[expect(clippy::too_many_arguments, reason = "the ui command's filters are its arguments")]
    fn ui(&mut self, within: Option<&str>, role: Option<&str>, matching: Option<&str>, depth: Option<usize>, all: bool, limit: usize, after: usize) -> Result<Value, Failure> {
        let size = self.logical();
        self.listing();
        let listing = &self.memory.nodes;
        let outer: Option<Vec<Node>> = within.map(|name| listing.iter().filter(|node| node.name == name).cloned().collect());
        if let Some(outer) = &outer
            && outer.is_empty()
        {
            return Err(Failure::usage("ui.notFound", format!("Nothing is named {:?} to look within.", within.unwrap_or_default())));
        }
        let needle = matching.map(str::to_lowercase);
        let kept: Vec<Value> = listing
            .iter()
            .enumerate()
            .filter(|(_, node)| all || node.visible)
            .filter(|(_, node)| role.is_none_or(|role| node.role == role))
            .filter(|(_, node)| depth.is_none_or(|depth| node.depth <= depth))
            .filter(|(_, node)| needle.as_ref().is_none_or(|needle| node.name.to_lowercase().contains(needle) || node.value.as_ref().is_some_and(|value| value.to_lowercase().contains(needle))))
            .filter(|(_, node)| outer.as_ref().is_none_or(|outer| outer.iter().any(|outer| node.inside(outer))))
            .map(|(at, node)| node.json(self.memory.ref_offset + at))
            .collect();
        let end = if limit == 0 { kept.len() } else { after.saturating_add(limit).min(kept.len()) };
        let mut out = json!({ "generation": self.memory.generation, "size": size, "nodes": kept[after.min(kept.len())..end], "truncated": end < kept.len() });
        if end < kept.len() {
            out["next"] = json!(format!("r{end}"));
        }
        Ok(out)
    }

    fn shoot(&mut self, region: Option<[f32; 4]>, edge: u32, popout: bool, inline: bool, beside: bool) -> Result<(), Failure> {
        self.draw_once()?;
        let ppp = self.frames.view().pixels_per_point;
        let shot = if popout { self.frames.popout_shot() } else { self.frames.shot().map(|shot| Some((shot, ppp))) };
        let shot = shot.map_err(|why| if popout && self.frames.window() { Failure::refused("window.popoutUnsupported", why) } else { Failure::failed("gpu.lost", why) })?;
        let (shot, ppp) = shot.ok_or_else(|| Failure::usage("popout.none", crate::headless::NO_POPOUT_TO_SHOOT))?;
        self.memory.shots += 1;
        let path = self.frames.out().join(format!("shot-{:04}.png", self.memory.shots));
        self.picture = Some(Picture { shot, region, ppp, edge, path, generation: self.memory.generation, inline, beside });
        Ok(())
    }

    fn page_and_number(&self, text: &str) -> Result<Option<(app_state::layout::PageId, app_state::layout::Placement)>, Failure> {
        let Some((page, number)) = text.rsplit_once('/') else { return Ok(None) };
        let Ok(number) = number.parse::<u32>() else { return Ok(None) };
        let page = app_state::layout::PageId(page.to_owned());
        let placed = self.frames.view().app.pages().placements_of(&page).and_then(|all| all.iter().find(|placed| placed.id.0 == number)).cloned();
        placed.map(|placed| Some((page, placed))).ok_or_else(|| Failure::usage("widget.unknown", format!("No widget is {text:?}.")))
    }

    fn widget(&mut self, text: &str, allow_navigation: bool) -> Result<(usize, app_state::layout::PlacementId), Failure> {
        let mut wanted = text.to_owned();
        if let Some((id, placed)) = self.page_and_number(text)? {
            let app = &self.frames.view().app;
            if allow_navigation && (app.location() != Location::Analytics || app.pages().shown() != &id) {
                self.turn(0.0, vec![AppEvent::Go(Location::Analytics), AppEvent::Pages(app_state::pages::PagesEvent::Show(id.clone()))], Vec::new())?;
                self.turn(0.0, Vec::new(), Vec::new())?;
            }
            if self.frames.view().app.pages().shown() != &id {
                return Err(Failure::usage("widget.unknown", format!("Page {:?} isn't showing.", id.0)).hint(format!("Run `app show page:{}` first.", id.0)));
            }
            wanted = placed.id.0.to_string();
        }
        let shell = self.frames.view();
        if shell.app.location() != Location::Analytics || shell.dashboard.shown().is_none_or(|content| &content.page != shell.app.pages().shown()) {
            return Err(Failure::usage("widget.unknown", "The requested analytics page isn't showing.").hint("Run `app show page:PAGE` first."));
        }
        let widgets = shell.dashboard.widgets();
        let matches: Vec<usize> = match wanted.parse::<u32>() {
            Ok(number) => widgets.iter().enumerate().filter(|(_, widget)| widget.placement.0 == number && !widget.hidden).map(|(at, _)| at).collect(),
            Err(_) => widgets.iter().enumerate().filter(|(_, widget)| widget.title == wanted && !widget.hidden).map(|(at, _)| at).collect(),
        };
        match matches.as_slice() {
            [at] => Ok((*at, widgets[*at].placement)),
            [] => Err(Failure::usage("widget.unknown", format!("No widget on the shown page is {text:?}.")).hint("`app state --fields page` lists the widgets.").details(json!({ "widgets": widgets.iter().filter(|w| !w.hidden).map(|w| json!({ "n": w.placement.0, "title": w.title })).collect::<Vec<_>>() }))),
            _ => Err(Failure::usage("widget.ambiguous", format!("Several widgets are titled {text:?}; use the number."))),
        }
    }

    fn option_changes(request: &Request, placed: Option<&app_state::layout::Placement>) -> Result<Vec<app_state::layout::Change>, Failure> {
        let refuse = |why: String| Failure::usage("widget.option", why);
        request
            .pairs("option")
            .into_iter()
            .map(|(option, text)| {
                let placed = placed.ok_or_else(|| refuse("This widget takes no options.".to_owned()))?;
                let view = crate::catalogue::find(&placed.view).ok_or_else(|| refuse("This widget's view isn't known.".to_owned()))?;
                let spec = view.options.iter().find(|spec| spec.name == option).ok_or_else(|| refuse(format!("The widget has no option {option}.")).details(json!({ "options": view.options.iter().map(|spec| spec.name).collect::<Vec<_>>() })))?;
                let value = Self::option_value(&spec.kind.plain(), &text).ok_or_else(|| refuse(format!("{option} can't be {text:?}.")).details(json!({ "choices": Self::choices_json(&spec.kind.plain()) })))?;
                Ok(app_state::layout::Change::Option(option, value))
            })
            .collect()
    }

    fn option_value(kind: &views::OptionKind, text: &str) -> Option<app_state::layout::OptionValue> {
        use app_state::layout::OptionValue;
        let none = matches!(text, "none" | "");
        Some(match kind {
            views::OptionKind::Choice { choices, .. } | views::OptionKind::Measure { choices, .. } => {
                let found = choices.iter().find(|(key, label)| *key == text || label.eq_ignore_ascii_case(text))?;
                OptionValue::Choice(found.0.to_owned())
            }
            views::OptionKind::Toggle { .. } => OptionValue::Toggle(match text {
                "on" | "true" | "yes" => true,
                "off" | "false" | "no" => false,
                _ => return None,
            }),
            views::OptionKind::Count { min, max, .. } => OptionValue::Count(if none { None } else { Some(text.parse::<u32>().ok().filter(|n| (*min..=*max).contains(n))?) }),
            views::OptionKind::Number { min, max } => OptionValue::Number(if none { None } else { Some(text.parse::<i64>().ok().filter(|n| (*min..=*max).contains(n))?) }),
            views::OptionKind::Country if none => OptionValue::NoCountry,
            views::OptionKind::Country => OptionValue::Country(Some(text.to_uppercase())),
            views::OptionKind::Countries => OptionValue::Countries(text.split(',').map(|tag| tag.trim().to_uppercase()).filter(|tag| !tag.is_empty()).collect()),
            views::OptionKind::Row(_) => OptionValue::Row(if none { None } else { Some(text.to_owned()) }),
            views::OptionKind::Text { max } => OptionValue::Text(if none { String::new() } else { Some(text.to_owned()).filter(|text| text.chars().count() <= usize::from(*max))? }),
            views::OptionKind::Rows(_) | views::OptionKind::Keys | views::OptionKind::Shown { .. } => return None,
        })
    }

    fn choices_json(kind: &views::OptionKind) -> Value {
        match kind {
            views::OptionKind::Choice { choices, .. } | views::OptionKind::Measure { choices, .. } => json!(choices.iter().map(|(key, _)| key).collect::<Vec<_>>()),
            views::OptionKind::Toggle { .. } => json!(["on", "off"]),
            views::OptionKind::Count { min, max, .. } => json!([format!("{min}..{max}"), "none"]),
            views::OptionKind::Number { min, max } => json!([format!("{min}..{max}"), "none"]),
            views::OptionKind::Country => json!(["TAG", "none"]),
            views::OptionKind::Countries => json!(["TAG,TAG,…"]),
            views::OptionKind::Row(_) => json!(["a row key", "none"]),
            views::OptionKind::Text { max } => json!([format!("text of up to {max} characters"), "none"]),
            views::OptionKind::Rows(_) | views::OptionKind::Keys | views::OptionKind::Shown { .. } => json!(["set through the widget's menu"]),
        }
    }

    fn widget_json(&mut self, at: usize, placement: app_state::layout::PlacementId, values: bool) -> Map<String, Value> {
        let shell = self.frames.view();
        let widget = &shell.dashboard.widgets()[at];
        let placed = shell.app.pages().placement(placement).cloned();
        let body = shell.dashboard.body(at);
        let mut out = Map::new();
        out.insert("page".into(), json!(shell.app.pages().shown().0));
        out.insert("n".into(), json!(placement.0));
        out.insert("title".into(), json!(widget.title));
        out.insert("view".into(), json!(widget.name));
        body_reading(body, &mut out);
        let snapshot = shell.app.snapshot().json().unwrap_or(Value::Null);
        let entry = snapshot["page"]["widgets"].as_array().and_then(|all| all.iter().find(|w| w["placement"] == json!(placement.0)).cloned()).unwrap_or(Value::Null);
        out.insert("expanded".into(), json!(snapshot["page"]["expanded"] == json!(placement.0)));
        out.insert("menu".into(), entry["popover"].as_str().map_or(Value::Null, |menu| json!(lower(menu))));
        let options: Vec<Value> = placed
            .as_ref()
            .and_then(|placed| crate::catalogue::find(&placed.view).map(|view| (placed, view)))
            .map(|(placed, view)| view.options.iter().map(|spec| json!({ "name": spec.name, "label": spec.label, "value": placed.options.get(spec.name).map(|value| serde_json::to_value(value).unwrap_or(Value::Null)).unwrap_or(json!("default")), "choices": Self::choices_json(&spec.kind.plain()) })).collect())
            .unwrap_or_default();
        out.insert("options".into(), Value::Array(options));
        let beside = placed.as_ref().and_then(|placed| placed.reads.other_role(None)).and_then(|role| shell.app.campaigns().slot(role)?.path());
        out.insert("campaign".into(), json!(beside));
        if values && shell.dashboard.showing(at).is_some_and(|showing| !showing.answered) {
            out.insert("values".into(), Value::Array(Vec::new()));
        } else if values {
            let semantics: Vec<Value> = shell.dashboard.semantics(at).iter().take(200).map(|node| json!({ "role": lower(&format!("{:?}", node.role)), "name": node.name, "hour": node.hour, "value": node.value.as_ref().map(|value| value.spoken.clone()) })).collect();
            out.insert("values".into(), Value::Array(semantics));
        }
        out
    }

    fn map_card(&mut self, request: &Request) -> Result<Value, Failure> {
        let deadline = Instant::now() + Duration::from_secs_f64(request.number("timeout").unwrap_or(5.0));
        let unseen = Instant::now() + Duration::from_secs(1);
        loop {
            let card = self.frames.view().map.card();
            let late = Instant::now() >= deadline;
            match card {
                Some((lines, whole)) if whole || late => {
                    if !whole {
                        self.warnings.push(Warning::new("map.cardPartial", "The map was still writing this card when the time ran out, so it may be cut short."));
                    }
                    return Ok(json!({ "title": lines.first(), "rows": [], "lines": lines.get(1..) }));
                }
                None if late || Instant::now() >= unseen => return Ok(Value::Null),
                _ => self.run_for(1.0 / 60.0)?,
            }
        }
    }

    fn resolved(&mut self, ground: Ground) -> Result<Framing, Failure> {
        let missing = |why: String| Failure::usage("map.frameMissing", why);
        let shell = self.frames.view();
        let (follow, unit, tag) = match ground {
            Ground::Province(id) if !shell.map.is_open() => return Err(Failure::usage("map.notOpen", format!("The map isn't open, so province {id} can't be framed."))),
            Ground::Province(id) if shell.map.has_province(id) => return Ok(Framing::Province(id)),
            Ground::Province(id) => return Err(missing(format!("The map has no province {id}."))),
            Ground::Followed { follow, unit, tag } => (follow, unit, tag),
        };
        let provinces = match shell.map.follow_provinces() {
            Some(provinces) => provinces.map_err(missing)?,
            None => return Err(Failure::usage("map.notOpen", self.map_closed().unwrap_or_else(|| "The map is still loading.".to_owned())).hint("`app wait --pictured` waits for it.")),
        };
        let (observer, slot) = shell.app.map_observer();
        let (country, country_slot) = match (tag, unit) {
            (_, Some(_)) => (None, None),
            (Some(tag), _) => (Some(tag), None),
            (None, None) => (observer.map(str::to_owned), slot),
        };
        if unit.is_none() && country.is_none() && country_slot.is_none() {
            return Err(missing("No country is chosen; name one, as in territory:GER.".to_owned()));
        }
        let camera = app_state::export::CameraSpec { follow, unit, country, country_slot, ..Default::default() };
        let (role, shown) = (shell.app.campaigns().shown_role(), shell.map.showing().and_then(|showing| showing.shown));
        let (Some(reader), Some((branch, hour, _))) = (role.and_then(|role| shell.readers.get(&role)).cloned(), shown) else {
            return Err(Failure::usage("map.notOpen", "The map isn't showing a recorded hour yet.").hint("`app wait --pictured` waits for it."));
        };
        let (bounds, front) = self.off_frame("framing", move || crate::export::ground_of(&reader, branch, hour, &camera, &provinces).map_err(missing))?;
        let shell = self.frames.view();
        let size = shell.central.size() * shell.pixels_per_point;
        let place = shell.map.fit_ground(bounds, [size.x as u32, size.y as u32], crate::export::FOLLOW_MARGIN).ok_or_else(|| Failure::usage("map.notOpen", "The map closed before it could be moved."))?;
        if follow == app_state::export::FollowTarget::Front && !front {
            self.warnings.push(Warning::new("map.noFront", "That country has no front at this hour, so its territory is framed instead."));
        }
        Ok(Framing::Place(place))
    }

    fn tooltip(&self) -> Value {
        let shell = self.frames.view();
        let Some((tip, lines)) = shell.hover_lines() else { return Value::Null };
        let rows: Vec<Value> = lines.into_iter().map(|(label, value)| json!({ "label": label, "value": value })).collect();
        json!({ "title": tip.title, "at": tip.hour.map(data::time), "rows": rows })
    }

    pub(super) fn opened_role(&mut self, path: &PathBuf, deadline: Instant) -> Result<app_state::session::Role, Failure> {
        use app_state::session::Campaign;
        let interrupted = || Failure::failed("recording.unreadable", format!("Opening {} was interrupted.", path.display()));
        let role = self.frames.view().app.campaigns().holding(path).ok_or_else(interrupted)?;
        self.without_drawing(|this| loop {
            let app = &this.frames.view().app;
            let campaigns = app.campaigns();
            let slot = campaigns.slot(role).filter(|slot| slot.path() == Some(path)).ok_or_else(interrupted)?;
            match slot.state() {
                Campaign::Failed { why, .. } => return Err(data::open_failure(path, why, data::Unopened::of_file(path))),
                Campaign::Open { .. } if campaigns.shown_role() == Some(role) && app.sample().is_some() => return Ok(role),
                Campaign::Opening { .. } => {}
                _ => return Err(interrupted()),
            }
            if Instant::now() > deadline {
                return Err(Failure::timeout(format!("{} didn't open within the timeout.", path.display())));
            }
            this.turn(1.0 / 60.0, Vec::new(), Vec::new())?;
            this.breathe();
        })
    }

    fn act(&mut self, request: &Request) -> Result<Value, Failure> {
        let name = request.command.name;
        let mut out = Map::new();
        match name {
            "app open" => {
                let path = data::recording_path(request.path("recording").unwrap_or_default())?;
                let hour = request.str("hour").map(data::when).transpose()?;
                let camera = request.str("camera").map(|text| triple(text, "--camera")).transpose()?.map(|[x, z, height]| app_state::map::Place { x, z, height });
                let joins = super::joins(request)?;
                let deadline = Instant::now() + Duration::from_secs_f64(request.number("timeout").unwrap_or(60.0).max(1.0));
                let branch = self.checked_to_open(&path, joins.clone(), request.int("branch"), hour)?;
                self.frames.shell().guard_agent_open(path.clone(), super::refresh_guard(request, None));
                let launch = app_state::app::Launch {
                    recording: path.clone(),
                    joins: joins.into_iter().map(|(child, parent)| (child.to_string(), parent.to_string())).collect(),
                    branch,
                    hour,
                    camera,
                };
                self.turn(0.0, vec![AppEvent::Launch(Box::new(launch))], Vec::new())?;
                self.opened_role(&path, deadline)?;
                let app = &self.frames.view().app;
                let (recording, shown) = app.campaigns().shown().ok_or_else(|| Failure::internal("The opened campaign has no history."))?;
                if let Some(branch) = request.int("branch") && u64::try_from(branch).ok() != Some(shown.id) {
                    return Err(Failure::usage("branch.unknown", format!("The recording holds no history {branch}.")).hint("`recording branches` lists them."));
                }
                let (first, last) = (shown.extent.first, shown.extent.last);
                if let Some(hour) = hour && !(first..=last).contains(&hour) {
                    return Err(data::outside(hour, shown.id, timeline::Span::new(first, last).expect("a loaded history has a valid extent")));
                }
                out.insert("recording".into(), json!({ "path": recording.path, "name": app.notes().value().name(recording), "branch": shown.id, "first": data::time(first), "last": data::time(last) }));
                out.insert("playhead".into(), app.sample().map(|sample| data::time(sample.hour())).unwrap_or(Value::Null));
            }
            "app playback" => {
                use app_state::playback::PlaybackEvent;
                if self.frames.view().app.campaigns().shown().is_none() && request.command.actions.iter().any(|action| request.get(&app_agent::registry::camel(action)).is_some()) {
                    return Err(Failure::usage("app.noRecording", "No recording is open.").hint("`app open FILE` first."));
                }
                let mut events = Vec::new();
                let seek = request.str("seek").map(data::when).transpose()?;
                let steps = request.int("step").unwrap_or(0);
                if seek.is_some() || steps != 0 {
                    let playback = self.frames.view().app.playback();
                    let (Some(extent), Some(sample)) = (playback.extent(), playback.sample()) else {
                        return Err(Failure::usage("app.noRecording", "No history is open."));
                    };
                    let hour = seek.unwrap_or_else(|| sample.hour());
                    let (first, last) = (extent.first, extent.last);
                    if !(first..=last).contains(&hour) {
                        return Err(Failure::usage("hour.outside", format!("Hour {hour} is outside the history, which holds {first} to {last}.")).details(json!({ "first": data::time(first), "last": data::time(last) })));
                    }
                    let target = i64::from(hour).saturating_add(steps).clamp(i64::from(first), i64::from(last));
                    events.push(AppEvent::Playback(PlaybackEvent::Seek(target as i32)));
                }
                if let Some(level) = request.int("speed") {
                    events.push(AppEvent::Speeds(app_state::speeds::SpeedEvent::Level(u8::try_from(level).unwrap_or(u8::MAX))));
                }
                if let Some(rate) = request.number("hoursPerSecond") {
                    let speed = app_state::playback::Speed::custom(rate).map_err(|why| Failure::usage("args.invalid", why))?;
                    events.push(AppEvent::Playback(PlaybackEvent::Speed(speed)));
                }
                if request.flag("play") {
                    events.push(AppEvent::Playback(PlaybackEvent::Play));
                }
                if request.flag("pause") {
                    events.push(AppEvent::Playback(PlaybackEvent::Pause));
                }
                if events.is_empty() {
                    let state = self.state(&[]);
                    return Ok(json!({ "playhead": state["playhead"], "playing": state["playing"], "speed": state["speed"], "branch": state["recording"]["branch"], "span": state["recording"].as_object().map(|r| json!({ "first": r["first"], "last": r["last"] })), "settled": true, "pictured": self.pictured().0 }));
                }
                self.turn(0.0, events, Vec::new())?;
                let state = self.state(&[]);
                out.insert("playhead".into(), state["playhead"].clone());
                out.insert("playing".into(), state["playing"].clone());
                out.insert("speed".into(), state["speed"].clone());
                out.insert("branch".into(), state["recording"]["branch"].clone());
                out.insert("span".into(), state["recording"].as_object().map_or(Value::Null, |r| json!({ "first": r["first"], "last": r["last"] })));
            }
            "app show" => {
                let place = request.str("place").unwrap_or_default();
                let events = match place {
                    "map" => vec![AppEvent::Go(Location::Map)],
                    "analytics" => vec![AppEvent::Go(Location::Analytics)],
                    "simulator" => vec![AppEvent::Go(Location::Simulator)],
                    other => match (other.strip_prefix("page:"), other.strip_prefix("settings")) {
                        (Some(page), _) => {
                            vec![AppEvent::Go(Location::Analytics), AppEvent::Pages(app_state::pages::PagesEvent::Show(self.page_named(page)?))]
                        }
                        (None, Some(section)) if section.is_empty() || section.starts_with(':') => {
                            let section = section.strip_prefix(':').unwrap_or(section);
                            let parsed = match section.to_ascii_lowercase().as_str() {
                                "" | "folders" => Section::Folders,
                                "appearance" => Section::Appearance,
                                "map" => Section::Map(MapPage::Graphics),
                                "widgets" => Section::Widgets,
                                "key-bindings" | "keybindings" => Section::KeyBindings,
                                "about" => Section::About,
                                _ => return Err(Failure::usage("section.unknown", format!("Settings has no section {section:?}."))),
                            };
                            vec![AppEvent::Go(Location::Settings(parsed))]
                        }
                        _ => return Err(Failure::usage("args.invalid", format!("`app show` takes map, analytics, page:PAGE or settings[:SECTION], not {other:?}."))),
                    },
                };
                self.turn(0.0, events, Vec::new())?;
                let mut value = self.observed(request, out)?;
                let state = self.state(&["location".into(), "page".into()]);
                value["location"] = state["location"].clone();
                value["page"] = state["page"].clone();
                return Ok(value);
            }
            "app widget" => {
                use app_state::frame::FramesEvent;
                use app_state::layout::Change;
                let allow_navigation = !self.frames.window() || request.command.changes_the_app(&request.args);
                let text = request.str("widget").unwrap_or_default();
                if let Some((_, placed)) = self.page_and_number(text)? {
                    Self::option_changes(request, Some(&placed))?;
                }
                let beside = request.path("campaign").filter(|campaign| campaign.as_os_str() != "shown").map(data::recording_path).transpose()?;
                if let Some(path) = &beside {
                    self.checked_to_open(path, Default::default(), None, None)?;
                    self.frames.shell().guard_agent_open(path.clone(), super::refresh_guard(request, None));
                }
                let (at, placement) = self.widget(text, allow_navigation)?;
                let pages = self.frames.view().app.pages();
                let page = pages.shown().clone();
                let mut events: Vec<AppEvent> = Self::option_changes(request, pages.placement(placement))?.into_iter().map(|change| AppEvent::Frames(FramesEvent::Set(placement, change))).collect();
                if let Some(title) = request.str("title") {
                    events.push(AppEvent::Frames(FramesEvent::Set(placement, Change::Title(Some(title.to_owned())))));
                }
                if request.flag("noTitle") {
                    events.push(AppEvent::Frames(FramesEvent::Set(placement, Change::Title(None))));
                }
                if let Some(zoom) = request.int("zoom") {
                    events.push(AppEvent::Frames(FramesEvent::Set(placement, Change::Zoom(u16::try_from(zoom.max(0)).unwrap_or(u16::MAX)))));
                }
                if let Some(path) = &beside {
                    self.compare(placement, path, Instant::now() + Duration::from_secs_f64(request.number("timeout").unwrap_or(60.0)))?;
                } else if request.str("campaign").is_some() {
                    events.push(AppEvent::Frames(FramesEvent::Set(placement, Change::Reads(app_state::layout::Reads::Shown))));
                }
                if request.flag("expand") || request.flag("restore") {
                    let expanded = self.frames.view().app.snapshot().json().unwrap_or(Value::Null)["page"]["expanded"] == json!(placement.0);
                    if request.flag("expand") != expanded {
                        events.push(AppEvent::Expand(if request.flag("restore") { app_state::frame::Expand::Restore } else { app_state::frame::Expand::Toggle(placement) }));
                    }
                }
                match request.str("menu") {
                    Some("close") => events.push(AppEvent::Frames(FramesEvent::Close)),
                    Some(menu) => {
                        let popover: app_state::frame::Popover = serde_json::from_value(json!(menu.chars().next().map(|c| c.to_uppercase().collect::<String>() + &menu[1..]).unwrap_or_default())).map_err(|_| Failure::usage("args.invalid", format!("{menu} isn't a widget menu.")))?;
                        events.push(AppEvent::Frames(FramesEvent::Open(placement, popover)));
                    }
                    None => {}
                }
                if request.flag("reset") {
                    events.push(AppEvent::ResetWidget(placement));
                }
                if request.flag("undo") {
                    events.push(AppEvent::Frames(FramesEvent::Undo));
                }
                if events.is_empty() && beside.is_none() {
                    let mut read = self.widget_json(at, placement, request.flag("values"));
                    let answered = self.frames.view().dashboard.showing(at).is_none_or(|showing| showing.answered);
                    read.insert("settled".into(), json!(answered));
                    read.insert("pictured".into(), json!(self.pictured().0));
                    return Ok(Value::Object(read));
                }
                self.turn(0.0, events, Vec::new())?;
                let settled = self.observed(request, Map::new())?;
                let (at, placement) = self.widget(&format!("{}/{}", page.0, placement.0), false)?;
                let mut read = self.widget_json(at, placement, request.flag("values"));
                if let Value::Object(more) = settled {
                    read.extend(more);
                }
                if self.frames.view().dashboard.showing(at).is_some_and(|showing| !showing.answered) {
                    read.insert("settled".into(), json!(false));
                }
                return Ok(Value::Object(read));
            }
            "app map" => {
                let moving = request.str("move").is_some() || request.str("frame").is_some();
                let mode = request.str("mode");
                let place = request.str("move").map(|text| triple(text, "--move")).transpose()?;
                let frame = request.str("frame").map(|text| Ground::of(text).map(|ground| (ground, text))).transpose()?;
                if (moving || mode.is_some()) && self.frames.view().app.location() != Location::Map {
                    return Err(Failure::usage("map.notOpen", "The map isn't showing.").hint("`app show map` first."));
                }
                if (moving || mode.is_some()) && !self.frames.view().map.is_open() && !self.frames.view().map.loading() {
                    return Err(Failure::usage("map.notOpen", "No recording's map is open.").hint("`app open FILE` first."));
                }
                let framing = frame.map(|(ground, text)| Ok::<_, Failure>((self.resolved(ground)?, text))).transpose()?;
                if let Some(token) = mode {
                    self.choose_map_mode(request, token)?;
                    out.insert("mode".into(), json!(token));
                }
                let mut moved = None;
                if let Some([x, z, height]) = place {
                    moved = Some(json!({ "x": x, "z": z, "height": height }));
                    self.frames.shell().map.place(app_state::map::Place { x, z, height });
                }
                if let Some((framing, text)) = framing {
                    let map = &mut self.frames.shell().map;
                    match framing {
                        Framing::Province(id) => drop(map.focus(id)),
                        Framing::Place(place) => map.place(place),
                    }
                    out.insert("framed".into(), json!(text));
                }
                if moving {
                    self.frames.shell().map_changed();
                }
                let settled = if moving || mode.is_some() {
                    self.settle(request)?
                } else {
                    let (pictured, waiting) = self.pictured();
                    Settled { settled: true, pictured, waiting }
                };
                out.insert("open".into(), json!(self.frames.view().map.is_open()));
                out.insert("camera".into(), moved.unwrap_or_else(|| self.frames.view().map.camera().map_or(Value::Null, |place| json!({ "x": place.x, "z": place.z, "height": place.height }))));
                if request.flag("report") {
                    let report = if mode.is_some() && !request.flag("noSettle") { self.loaded_map_report(request)? } else { self.map_report() };
                    out.insert("report".into(), report);
                }
                return self.with_observations(request, out, settled);
            }
            "app hover" => {
                self.steady(request)?;
                let target = self.target(request, "target")?;
                self.reach(&target)?;
                self.turn(0.0, Vec::new(), vec![egui::Event::PointerMoved(target.at)])?;
                let frames = (HOVER_SECONDS * 20.0) as usize;
                self.clock_held(|this| {
                    for _ in 0..frames {
                        this.turn(0.05, Vec::new(), Vec::new())?;
                        if !this.tooltip().is_null() {
                            break;
                        }
                    }
                    Ok(())
                })?;
                out.insert("target".into(), target.said);
                let tooltip = self.tooltip();
                let on_map = tooltip.is_null() && map_on_page(self.frames.view()) && self.frames.view().central.contains(target.at);
                out.insert("tooltip".into(), if on_map { self.clock_held(|this| this.map_card(request))? } else { tooltip });
            }
            "app click" => {
                self.steady(request)?;
                let target = self.target(request, "target")?;
                self.reach(&target)?;
                let at = target.at;
                if !self.listing().iter().any(|node| node.visible && node.rect.contains(at) && node.takes_clicks()) {
                    if let Some(name) = target.named {
                        return Err(Failure::usage("ui.notActionable", format!("{name:?} takes no click.")).hint("`app ui` lists each node's actions."));
                    }
                    self.warnings.push(Warning::new("ui.nothingThere", format!("No control is listed at {:.0},{:.0}, so this click may have reached nothing. `app ui` lists what takes a click.", at.x, at.y)));
                }
                let (button, held) = (button(request), held(request)?);
                let clicks = if request.flag("double") { 2 } else { 1 };
                self.by_hand(request, |this| {
                    this.holding(held, |this| {
                        let clicked = (0..clicks).try_for_each(|_| {
                            this.frames.shell().draw_map_next();
                            this.turn(0.0, Vec::new(), vec![egui::Event::PointerMoved(at), press(at, button, held, true)])?;
                            this.frames.shell().draw_map_next();
                            this.turn(0.0, Vec::new(), vec![press(at, button, held, false)])
                        });
                        if clicked.is_err() {
                            this.frames.shell().cancel_agent_drag();
                        }
                        clicked
                    })
                })?;
                out.insert("target".into(), target.said);
            }
            "app key" => {
                self.hands_off()?;
                let mut events = Vec::new();
                for combo in request.list("combo") {
                    events.extend(key_events(&combo)?);
                }
                let release = request.number("seconds").filter(|seconds| *seconds > 0.0).and_then(|seconds| Some((seconds, events.pop()?)));
                let held = match &release {
                    Some((_, egui::Event::Key { modifiers, .. })) => *modifiers,
                    _ => egui::Modifiers::NONE,
                };
                self.holding(held, |this| {
                    let pressed = this.by_hand(request, |this| this.turn(0.0, Vec::new(), events));
                    let Some((seconds, release)) = release else { return pressed };
                    let kept = pressed.and_then(|()| this.run_for(seconds));
                    let released = this.by_hand(request, |this| this.let_go(release));
                    kept.and(released)
                })?;
            }
            "app type" => {
                self.hands_off()?;
                if !self.frames.view().typing() {
                    return Err(Failure::usage("ui.notFocused", "No text field has the focus, so nothing was typed.").hint("`app click` a field first."));
                }
                self.turn(0.0, Vec::new(), vec![egui::Event::Text(request.str("text").unwrap_or_default().to_owned())])?;
            }
            "app scroll" => {
                self.steady(request)?;
                let target = self.target(request, "target")?;
                self.reach(&target)?;
                let unit = match request.str("unit") {
                    Some("point") => egui::MouseWheelUnit::Point,
                    Some("page") => egui::MouseWheelUnit::Page,
                    _ => egui::MouseWheelUnit::Line,
                };
                let delta = egui::vec2(request.number("dx").unwrap_or(0.0) as f32, request.number("by").unwrap_or(0.0) as f32);
                let modifiers = held(request)?;
                self.holding(modifiers, |this| this.turn(0.0, Vec::new(), vec![egui::Event::PointerMoved(target.at), egui::Event::MouseWheel { unit, delta, phase: egui::TouchPhase::Move, modifiers }]))?;
                out.insert("target".into(), target.said);
            }
            "app drag" => {
                self.steady(request)?;
                let from = self.target(request, "target")?;
                let to = match request.str("by") {
                    Some(by) => {
                        let [dx, dy] = pair(by, "--by")?;
                        self.on_frame(from.at + egui::vec2(dx, dy), &format!("A drag by {by} from there"))?
                    }
                    None => self.target(request, "to")?.at,
                };
                let (button, held) = (button(request), held(request)?);
                self.reach(&from)?;
                self.by_hand(request, |this| {
                    this.holding(held, |this| {
                        drag(from.at, to, button, held, |step| match step {
                            DragStep::Frame(dt, events) => this.turn(dt, Vec::new(), events),
                            DragStep::Cancel => {
                                this.frames.shell().cancel_agent_drag();
                                Ok(())
                            }
                        })
                    })
                })?;
                out.insert("target".into(), from.said);
            }
            "app resize" => {
                if self.frames.window() {
                    return Err(Failure::refused("window.resizeRefused", "The user owns the window's size."));
                }
                let size = size_of(request.str("size").unwrap_or_default())?;
                let scale = request.number("scale").map(|scale| scale as f32);
                self.frames.resize(size, scale).map_err(|why| Failure::failed("gpu.lost", why))?;
                self.turn(0.0, Vec::new(), Vec::new())?;
                return Ok(json!({ "size": self.frames.size(), "scale": self.frames.scale() }));
            }
            other => return Err(Failure::internal(format!("{other} isn't an app action"))),
        }
        self.observed(request, out)
    }

    fn wait(&mut self, request: &Request) -> Result<Value, Failure> {
        let started = Instant::now();
        let timeout = request.number("timeout").unwrap_or(30.0);
        if let Some(seconds) = request.number("seconds") {
            if self.frames.window() {
                let deadline = Instant::now() + Duration::from_secs_f64(seconds);
                while Instant::now() < deadline {
                    self.turn(1.0 / 60.0, Vec::new(), Vec::new())?;
                }
            } else {
                let frames = seconds * 30.0;
                for _ in 0..frames.floor() as usize {
                    self.turn(1.0 / 30.0, Vec::new(), Vec::new())?;
                }
                if frames.fract() > 0.0 {
                    self.turn(frames.fract() / 30.0, Vec::new(), Vec::new())?;
                }
            }
            return Ok(json!({ "met": true, "waitedSeconds": started.elapsed().as_secs_f64() }));
        }
        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        let pictured = request.flag("pictured");
        let mut asked = None;
        let mut met_before = false;
        let wait = |this: &mut Self| loop {
            asked = asked.or_else(|| this.frames.view().app.sample().map(|sample| sample.hour()));
            let met = match (request.str("shown"), request.str("gone"), request.flag("pictured")) {
                (Some(name), _, _) => this.listing().iter().any(|node| node.visible && node.name == name),
                (_, Some(name), _) => !this.listing().iter().any(|node| node.name == name),
                (_, _, true) => this.pictured_since(asked).0,
                _ => return Err(Failure::internal("`app wait` was asked for nothing")),
            };
            if met && (!pictured || met_before || !this.window_open()) {
                return Ok(json!({ "met": true, "waitedSeconds": started.elapsed().as_secs_f64() }));
            }
            met_before = met;
            if !met && pictured && let Some(why) = this.map_closed() {
                return Err(Failure::usage("map.notOpen", why).hint("`app show analytics` leaves the map; `app state --fields map` says what it is."));
            }
            if !met && Instant::now() >= deadline {
                return Err(Failure::timeout(format!("The condition wasn't met within {timeout} seconds.")).details(json!({ "waiting": this.pictured().1 })));
            }
            this.turn(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
            this.breathe();
        };
        if pictured { self.clock_held(wait) } else { self.without_drawing(wait) }
    }
}

impl App for Operator<'_> {
    fn view(&self) -> &Shell {
        self.frames.view()
    }

    fn run(&mut self, request: &Request, cancel: &Arc<AtomicBool>) -> Reply {
        self.cancel = Arc::clone(cancel);
        let name = request.command.name;
        let noticed = self.frames.view().app.notices().shown().to_vec();
        let result = match name {
            "app state" if request.flag("debug") => {
                let out = self.frames.out();
                let path = out.join(format!("snapshot-{}.json", std::process::id()));
                std::fs::create_dir_all(&out).map_err(|error| Failure::failed("write.failed", error.to_string())).and_then(|()| {
                    let text = serde_json::to_string_pretty(&crate::snapshot::snapshot(self.frames.view())).unwrap_or_default();
                    std::fs::write(&path, text).map(|()| json!({ "path": path, "unstable": true })).map_err(|error| Failure::failed("write.failed", error.to_string()))
                })
            }
            "app state" => Ok(self.state(&request.list("fields"))),
            "app ui" => data::cursor(request.str("after")).and_then(|after| self.ui(request.str("within"), request.str("role"), request.str("match"), request.int("depth").map(|d| d.max(0) as usize), request.flag("all"), request.int("limit").map_or(150, |l| l.max(0) as usize), after)),
            "app shot" => {
                let popout = request.flag("popout");
                let region = match (request.str("widget"), request.str("target"), request.str("region")) {
                    (Some(_), _, _) | (_, Some(_), _) if popout => Err(Failure::usage("region.invalid", "Widgets and UI targets belong to the main window. Use --region to crop the popped-out map.")),
                    (Some(widget), _, _) => self.widget(widget, !self.frames.window()).map(|(at, _)| {
                        let shell = self.frames.view();
                        let shown = shell.dashboard.shown_rect(&shell.dashboard.widgets()[at]);
                        Some(edges(shell.points(shown).intersect(shell.points(shell.dashboard_area()))))
                    }),
                    (_, Some(text), _) if text.starts_with("map:") || text.starts_with("at:") => Err(Failure::usage("region.invalid", "That target has no box to shoot.")),
                    (_, Some(text), _) => self.target_node(request, text).map(|(_, node)| Some(edges(node.rect))),
                    (_, _, Some(region)) => {
                        let parts = region.split(',').map(|part| part.trim().parse::<f32>()).collect::<Result<Vec<_>, _>>();
                        match parts.as_deref() {
                            Ok(&[x, y, w, h]) if w > 0.0 && h > 0.0 => Ok(Some([x, y, x + w, y + h])),
                            _ => Err(Failure::usage("region.invalid", format!("--region takes X,Y,W,H, not {region:?}."))),
                        }
                    }
                    _ => Ok(None),
                };
                region.and_then(|region| {
                    let edge = request.int("maxEdge").or_else(|| request.int("max-edge")).map_or(0, |edge| u32::try_from(edge.max(0)).unwrap_or(u32::MAX));
                    self.shoot(region, edge, popout, request.flag("inline"), false).map(|()| Value::Null)
                })
            }
            "app wait" => self.wait(request),
            "app settings" => self.settings(request),
            "app page" => self.page(request),
            "recording edit" => self.edit_recording(request),
            "dev widgets-job" => super::widgets::job::run(self, request),
            _ => self.act(request),
        };
        if request.command.effect == app_agent::registry::Effect::DrivesApp {
            let fresh = self.frames.view().app.notices().shown().iter().filter(|notice| !noticed.contains(notice)).map(|notice| Warning::new("app.notice", notice.text.clone()));
            self.warnings.extend(fresh);
        }
        if result.as_ref().is_ok_and(|value| name == "app ui" || value.get("ui").is_some()) {
            self.memory.published = true;
        }
        let unheld = request.str("role").filter(|role| name == "app ui" && !self.memory.nodes.iter().any(|node| node.role == *role)).map(|role| {
            let roles: std::collections::BTreeSet<&str> = self.memory.nodes.iter().map(|node| node.role.as_str()).collect();
            Warning::new("ui.roleUnknown", format!("Nothing here has the role {role:?}. Its roles: {}.", roles.into_iter().collect::<Vec<_>>().join(", ")))
        });
        let mut reply = match result {
            Ok(value) => Reply::ok(value),
            Err(failure) => Reply::failed(failure),
        };
        reply.session = Some(self.frames.session());
        reply.warnings.append(&mut self.warnings);
        reply.warnings.extend(unheld);
        match self.picture.take_if(|_| !self.frames.window()) {
            Some(picture) => picture.packed_into(reply),
            None => reply,
        }
    }
}
