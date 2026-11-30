use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use app_state::app::{App, AppEffect, AppEvent, Location, Start};
use app_state::country::HeaderEffect;
use app_state::document::{Document, SaveEffect, SaveEvent, Stored};
use app_state::export::{ExportEffect, ExportEvent};
use app_state::files::{FilesEffect, FilesEvent};
use app_state::input::{InputEffect, InputEvent, Shortcut, Surface};
use app_state::library::{Entry, LibraryEffect, LibraryEvent};
use app_state::map::{MapEffect, MapEvent, MapSurface};
use app_state::notice::{Restored, Version};
use app_state::session::{Campaign, CampaignEffect, CampaignEvent, Recording, RecordingId, Role};
use app_state::update::{UpdateEffect, UpdateEvent};
use app_state::{Ignored, Outcome, Token};
use dashboard_engine::{Delivery, Progress};
use scene_render::{Renderer, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use viewer::embed;

use crate::chrome::{Act, Chrome};
use crate::dashboard::{Dashboard, Key};
use crate::input::Routed;
use crate::io::{self, Documents, Reader};
use crate::pool::{InFrame, Pool};

pub const EXPORT_NOT_BUILT: &str = "Video export isn’t built in the native app yet.";
pub const UPDATES_NOT_BUILT: &str = "Updates aren’t built in the native app yet.";
pub const FILES_NOT_BUILT: &str = "Theme files and stored images aren’t built in the native app yet.";
pub const HEADER_NOT_BUILT: &str = "Choosing a header country isn’t built in the native app yet.";
pub const JOINS_NOT_APPLIED: &str = "Saved history choices aren’t applied in the native app yet; the recording’s own joins are shown.";
pub const PROGRESS_FRAMES: u64 = 30;

pub struct Folders {
    pub data: PathBuf,
    pub content_cache: PathBuf,
    pub documents: Documents,
    pub baker: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub library: Option<PathBuf>,
    pub launch: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub minimised: bool,
    pub occluded: bool,
    pub size: [u32; 2],
}

impl Window {
    pub fn visible(&self) -> bool {
        !self.minimised && !self.occluded && self.size[0] > 0 && self.size[1] > 0
    }
}

pub struct Gpu {
    pub map: embed::Gpu,
    pub format: wgpu::TextureFormat,
    lost: Arc<Mutex<Option<String>>>,
}

impl Gpu {
    pub fn new(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>, format: Option<wgpu::TextureFormat>) -> Result<Self, String> {
        let map = embed::Gpu::new(instance, surface)?;
        let format = match (format, surface) {
            (Some(format), _) => format,
            (None, Some(surface)) => map.surface_format(surface)?,
            (None, None) => wgpu::TextureFormat::Bgra8Unorm,
        };
        let lost = Arc::new(Mutex::new(None));
        let held = Arc::clone(&lost);
        map.device.set_device_lost_callback(move |reason, message| {
            *held.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("{reason:?}: {message}"));
        });
        Ok(Self { map, format, lost })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.map.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.map.queue
    }

    pub fn lost(&self) -> Option<String> {
        self.lost.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn mark_lost(&self, why: &str) {
        *self.lost.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.to_owned());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doc {
    Settings,
    Layouts,
    Notes,
}

pub enum Done {
    Opened { role: Role, token: Token, result: Result<(Recording, Reader), String> },
    Listed { token: Token, result: Result<Vec<Entry>, String> },
    Written { doc: Doc, token: Token, result: Result<(), String> },
    Delivered { generation: u64, deliveries: Vec<Delivery> },
    Progressed { generation: u64, recording: RecordingId, branch: u64, progress: Vec<Progress>, baked: bool },
    BakeStarted { recording: RecordingId, branch: u64, child: Result<Child, String> },
}

pub struct FrameInput {
    pub dt: f64,
    pub pixels_per_point: f32,
    pub events: Vec<egui::Event>,
    pub app: Vec<AppEvent>,
    pub focused: bool,
}

#[derive(Default)]
pub struct FrameOutput {
    pub exit: bool,
    pub platform: Option<egui::PlatformOutput>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub readers_opened: u64,
    pub readers_released: u64,
    pub readers_stale: u64,
    pub frames: u64,
    pub hidden_turns: u64,
    pub device_losses: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Drawn,
    Hidden,
    DeviceLost,
}

#[derive(Default)]
struct Routing {
    event: Option<egui::Event>,
    hovered: Option<Surface>,
    pointer: Option<egui::Pos2>,
    keys: HashMap<u32, egui::Key>,
    chrome: Vec<egui::Event>,
}

pub struct Shell {
    pub(crate) app: App,
    pub(crate) gpu: Gpu,
    text: Arc<TextSystem>,
    pub(crate) tokens: Tokens,
    styles: FamilyStyles,
    look: (Mode, u32),
    revision: u64,
    renderer: Renderer,
    pub(crate) chrome: Chrome,
    pub(crate) map: crate::map::MapView,
    pub(crate) dashboard: Dashboard,
    pool: Pool<Done>,
    held: Vec<Done>,
    pub(crate) readers: BTreeMap<Role, Arc<Reader>>,
    pub(crate) bakes: crate::bake::Bakes,
    folders: Folders,
    pub(crate) notices: Vec<String>,
    pub(crate) counts: Counts,
    routing: Routing,
    central: egui::Rect,
    pixels_per_point: f32,
    size: [u32; 2],
    pub(crate) progress: Option<(RecordingId, u64, Progress)>,
    progressing: bool,
    progressed_for: Option<u64>,
    visible: bool,
    search_focused: bool,
    pub(crate) last_lost: Option<String>,
    pub(crate) frame_cpu_ns: u64,
    pub(crate) meter: BTreeMap<String, (u64, u64, u64)>,
    exit: bool,
}

fn restored<T: Document>(path: &Path) -> Restored<T> {
    match std::fs::read(path) {
        Ok(bytes) => app_state::notice::restored(serde_json::from_slice::<Version>(&bytes).map_err(|error| error.to_string()), || serde_json::from_slice::<Stored<T>>(&bytes).map_err(|error| error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Restored::Missing,
        Err(error) => Restored::Unreadable(app_state::notice::Unreadable::Damaged(error.to_string())),
    }
}

fn overridden(settings: Restored<app_state::settings::Settings>, overrides: &Overrides) -> Restored<app_state::settings::Settings> {
    let wanted = overrides.game.is_some() || overrides.user.is_some() || overrides.library.is_some();
    let mut value = match settings {
        Restored::Read(value) => value,
        Restored::Missing if wanted => app_state::settings::Settings::default(),
        other => return other,
    };
    let folders = &mut value.folders;
    folders.game = overrides.game.clone().or(folders.game.take());
    folders.user = overrides.user.clone().or(folders.user.take());
    folders.recordings = overrides.library.clone().or(folders.recordings.take());
    Restored::Read(value)
}

fn frame_rate(settings: &app_state::settings::Settings) -> f64 {
    match settings.appearance.frame_rate {
        app_state::settings::FrameRate::Thirty => 30.0,
        app_state::settings::FrameRate::Sixty | app_state::settings::FrameRate::Uncapped => 60.0,
        app_state::settings::FrameRate::HundredTwenty => 120.0,
    }
}

fn pixels(rect: egui::Rect, pixels_per_point: f32) -> scene_marks::Rect {
    let r = rect * pixels_per_point;
    scene_marks::Rect::new(r.min.x.round(), r.min.y.round(), r.max.x.round(), r.max.y.round())
}

impl Shell {
    pub fn new(gpu: Gpu, folders: Folders, overrides: &Overrides, size: [u32; 2], pixels_per_point: f32, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        let documents = &folders.documents;
        let start = Start {
            catalogue: crate::catalogue::build(),
            pages: restored(&documents.layouts),
            settings: overridden(restored(&documents.settings), overrides),
            notes: restored(&documents.notes),
            updates_off: Some(UPDATES_NOT_BUILT.into()),
            content_ready: true,
            launch: overrides.launch.clone(),
            built_in_themes: vec![app_state::settings::DEFAULT_THEME.to_owned()],
        };
        let (app, effects) = App::new(start);
        let mode = crate::style::theme_mode(app.settings().value());
        let scale = Scale::new(pixels_per_point).map_err(|_| "The window reports no usable scale.")?;
        let tokens = Tokens::resolve(Theme::built_in(mode), scale);
        let styles = FamilyStyles::at(scale);
        let logical = Tokens::resolve(Theme::built_in(mode), Scale::new(1.0).map_err(|_| "no unit scale")?);
        let chrome = Chrome::new(gpu.device(), gpu.format, &logical, &FamilyStyles::at(Scale::new(1.0).map_err(|_| "no unit scale")?));
        let text = Arc::new(TextSystem::new());
        let renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).map_err(|error| error.to_string())?;
        let map_wake = Arc::clone(&wake);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).max(1);
        let mut shell = Self {
            app,
            text,
            revision: app_harness::ctx_revision(mode, scale.factor()),
            look: (mode, pixels_per_point.to_bits()),
            tokens,
            styles,
            renderer,
            chrome,
            map: crate::map::MapView::new(Arc::new(move |_: Duration| map_wake())),
            dashboard: Dashboard::default(),
            pool: Pool::new(threads, wake).map_err(|error| error.to_string())?,
            held: Vec::new(),
            readers: BTreeMap::new(),
            bakes: crate::bake::Bakes::default(),
            folders,
            notices: Vec::new(),
            counts: Counts::default(),
            routing: Routing::default(),
            central: egui::Rect::NOTHING,
            pixels_per_point,
            size,
            progress: None,
            progressing: false,
            progressed_for: None,
            visible: true,
            search_focused: false,
            last_lost: None,
            frame_cpu_ns: 0,
            meter: BTreeMap::new(),
            exit: false,
            gpu,
        };
        shell.dress();
        let mut queue = VecDeque::new();
        for effect in effects {
            shell.execute(effect, &mut queue);
        }
        shell.drain(queue);
        Ok(shell)
    }

    fn dress(&mut self) {
        let look = app_harness::family_page::look(&self.tokens);
        self.renderer.set_backdrop(look.backdrop);
        self.renderer.set_tier(look.tier);
        self.renderer.set_text_gamma(look.text_gamma.0, look.text_gamma.1);
        for (id, kind) in [(app_harness::page::SEQUENTIAL, scene_style::RampKind::Sequential), (app_harness::page::DIVERGING, scene_style::RampKind::Diverging)] {
            self.renderer.set_ramp(id, self.tokens.ramp(kind));
        }
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn exiting(&self) -> bool {
        self.exit
    }

    pub fn in_flight(&self) -> u64 {
        self.pool.in_flight()
    }

    pub fn settle(&mut self) {
        while self.pool.in_flight() > 0 {
            match self.pool.wait_one() {
                Some(done) => self.held.push(done),
                None => break,
            }
        }
    }

    pub fn shutdown(&mut self) {
        self.bakes.stop_all();
        replay_settings::exit::EXIT.seal();
    }

    pub fn turn(&mut self, input: FrameInput, window: &Window, target: impl FnOnce(&Gpu) -> Option<wgpu::SurfaceTexture>) -> (Turn, FrameOutput, Option<wgpu::SurfaceTexture>) {
        if let Some(why) = self.gpu.lost() {
            self.lose_device(why);
            return (Turn::DeviceLost, FrameOutput::default(), None);
        }
        if !window.visible() {
            self.hidden(input);
            return (Turn::Hidden, FrameOutput { exit: self.exit, platform: None }, None);
        }
        self.size = window.size;
        let Some(texture) = target(&self.gpu) else {
            return (Turn::Hidden, FrameOutput { exit: self.exit, platform: None }, None);
        };
        let output = self.frame(input, &texture.texture);
        (Turn::Drawn, output, Some(texture))
    }

    pub fn turn_offscreen(&mut self, input: FrameInput, window: &Window, texture: &wgpu::Texture) -> (Turn, FrameOutput) {
        if let Some(why) = self.gpu.lost() {
            self.lose_device(why);
            return (Turn::DeviceLost, FrameOutput::default());
        }
        if !window.visible() {
            self.hidden(input);
            return (Turn::Hidden, FrameOutput { exit: self.exit, platform: None });
        }
        self.size = window.size;
        (Turn::Drawn, self.frame(input, texture))
    }

    fn hidden(&mut self, input: FrameInput) {
        let _in = InFrame::enter();
        self.counts.hidden_turns += 1;
        let mut queue: VecDeque<AppEvent> = input.app.into();
        if self.visible {
            self.visible = false;
            queue.push_back(AppEvent::Visible(false));
        }
        self.drain(queue);
        self.replies();
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn mark_device_lost(&self, why: &str) {
        self.gpu.mark_lost(why);
    }

    pub fn needs_gpu(&self) -> bool {
        self.gpu.lost().is_some()
    }

    fn lose_device(&mut self, why: String) {
        self.counts.device_losses += 1;
        self.last_lost = Some(why.clone());
        self.dashboard.forget();
        let stopped = self.map.lose_device();
        self.notices.push(format!("The graphics device was lost ({why}); the window was rebuilt."));
        if let Some(token) = stopped {
            self.drain([AppEvent::Map(MapSurface::Page, MapEvent::Stopped { token, why: crate::map::DEVICE_LOST.into() })].into());
        }
    }

    pub fn replace_gpu(&mut self, gpu: Gpu) -> Result<(), String> {
        let scale = Scale::new(1.0).map_err(|_| "no unit scale")?;
        let mode = self.tokens.mode;
        self.chrome = Chrome::new(gpu.device(), gpu.format, &Tokens::resolve(Theme::built_in(mode), scale), &FamilyStyles::at(scale));
        self.renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&self.text)).map_err(|error| error.to_string())?;
        self.gpu = gpu;
        self.dress();
        Ok(())
    }

    fn restyle(&mut self, pixels_per_point: f32) {
        let mode = crate::style::theme_mode(self.app.settings().value());
        if self.look == (mode, pixels_per_point.to_bits()) {
            return;
        }
        let Ok(scale) = Scale::new(pixels_per_point) else { return };
        self.look = (mode, pixels_per_point.to_bits());
        self.tokens = Tokens::resolve(Theme::built_in(mode), scale);
        self.styles = FamilyStyles::at(scale);
        self.revision = app_harness::ctx_revision(mode, scale.factor());
        if let Ok(unit) = Scale::new(1.0) {
            self.chrome.restyle(&Tokens::resolve(Theme::built_in(mode), unit), &FamilyStyles::at(unit));
        }
        self.dress();
    }

    fn frame(&mut self, input: FrameInput, target: &wgpu::Texture) -> FrameOutput {
        let cpu = cpu_now();
        let _in = InFrame::enter();
        self.counts.frames += 1;
        self.pixels_per_point = input.pixels_per_point;
        self.restyle(input.pixels_per_point);
        if !self.visible {
            self.visible = true;
            self.drain([AppEvent::Visible(true)].into());
        }
        self.replies();
        self.bakes.poll();
        self.drain(input.app.into());
        for event in input.events {
            self.route(event);
        }
        self.drain([AppEvent::Tick(input.dt)].into());
        let out = self.chrome_pass(input.dt, input.focused);
        self.follow_resources();
        let sample = self.app.sample();
        let location = self.app.location();
        if location == Location::Map {
            self.map_pass(sample);
        }
        let analytics = location == Location::Analytics && sample.is_some();
        if analytics && let Some(sample) = sample {
            self.dashboard_pass(&sample, input.dt);
        }
        self.draw(target, location == Location::Map, analytics);
        self.frame_cpu_ns = cpu_now().saturating_sub(cpu);
        let mode = format!("{}/{}", if location == Location::Map { "map" } else { "dashboard" }, if sample.is_some_and(|sample| sample.playing) { "playing" } else { "paused" });
        let entry = self.meter.entry(mode).or_default();
        *entry = (entry.0 + 1, entry.1 + self.frame_cpu_ns, entry.2.max(self.frame_cpu_ns));
        FrameOutput { exit: self.exit, platform: Some(out) }
    }

    fn chrome_pass(&mut self, dt: f64, focused: bool) -> egui::PlatformOutput {
        let events = std::mem::take(&mut self.routing.chrome);
        let map = self.app.map(MapSurface::Page).map(|map| map.state().clone());
        let bake = self.app.campaigns().shown().and_then(|(recording, _)| self.bakes.of(&recording.id)).map(|(_, state)| state.clone());
        let progress = self.progress.as_ref().map(|(_, _, progress)| *progress);
        let shown = crate::chrome::Shown { app: &self.app, notices: &self.notices, map: map.as_ref(), bake: bake.as_ref(), progress, map_refused: self.map.refused.as_deref() };
        let out = self.chrome.run(&shown, events, self.size, self.pixels_per_point, dt, focused);
        self.central = out.central;
        let mut queue = VecDeque::new();
        if out.search_focused != self.search_focused {
            self.search_focused = out.search_focused;
            let surface = if out.search_focused { Surface::Text(app_state::input::Field::Search) } else { Surface::Chrome };
            queue.push_back(AppEvent::Input(InputEvent::Focus(surface)));
            if out.search_focused {
                queue.push_back(AppEvent::Library(LibraryEvent::Refresh));
            }
        }
        for act in out.acts {
            match act {
                Act::App(event) => queue.push_back(event),
                Act::Dismiss(at) => {
                    if at < self.notices.len() {
                        self.notices.remove(at);
                    }
                }
                Act::RetryMap => queue.push_back(AppEvent::Map(MapSurface::Page, MapEvent::Retry)),
            }
        }
        let width = (out.central.width().max(0.0)).round() as u32;
        queue.push_back(AppEvent::Width(width));
        self.drain(queue);
        out.platform
    }

    fn shown_recording(&self) -> Option<(RecordingId, PathBuf)> {
        self.app.campaigns().shown().map(|(recording, _)| (recording.id.clone(), recording.path.clone()))
    }

    fn map_folders(&self) -> crate::map::Folders {
        let folders = &self.app.settings().value().folders;
        crate::map::Folders { game: folders.game.clone(), user: folders.user.clone() }
    }

    fn follow_resources(&mut self) {
        let shown = self.shown_recording();
        let folders = self.map_folders();
        if let Some((token, why)) = self.map.follow(shown.as_ref().map(|(id, path)| (id, path.as_path())), &self.gpu.map, self.gpu.format, &folders) {
            self.drain([AppEvent::Map(MapSurface::Page, MapEvent::Stopped { token, why })].into());
        }
        if shown.is_none() {
            self.dashboard.clear(&mut self.renderer);
            self.progress = None;
        }
    }

    fn map_pass(&mut self, sample: Option<playback_clock::Sample>) {
        let area = pixels(self.central, self.pixels_per_point);
        let area = embed::Area { x: area.x0 as u32, y: area.y0 as u32, width: area.width().max(1.0) as u32, height: area.height().max(1.0) as u32 };
        let focused = matches!(self.app.input().focus(), Surface::Map(_));
        if let Some((token, why)) = self.map.frame(embed::View { area, pixels_per_point: self.pixels_per_point, focused, sample }) {
            self.drain([AppEvent::Map(MapSurface::Page, MapEvent::Stopped { token, why })].into());
        }
    }

    fn dashboard_pass(&mut self, sample: &playback_clock::Sample, dt: f64) {
        let Some((role, recording, branch)) = self.app.campaigns().shown_role().and_then(|role| self.app.campaigns().shown().map(|(recording, branch)| (role, recording.id.clone(), branch.clone()))) else { return };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else { return };
        let area = pixels(self.central, self.pixels_per_point);
        let arrangement = self.app.arrangement();
        let placements = self.app.pages().placements().iter().map(|placement| {
            let cell = arrangement.cells.iter().find(|(id, _)| *id == placement.id).map_or(placement.cell, |(_, cell)| *cell);
            app_state::layout::Placement { cell, ..placement.clone() }
        });
        let key = Key {
            page: self.app.pages().shown().clone(),
            placements: placements.collect(),
            columns: arrangement.columns,
            recording: recording.clone(),
            branch: branch.id,
            extent: branch.extent,
            area: [area.x0 as u32, area.y0 as u32, area.width() as u32, area.height() as u32],
            scale: self.pixels_per_point.to_bits(),
            revision: self.revision,
        };
        let grid = crate::style::Metrics::of(&self.tokens, &self.styles).grid;
        if let Err(why) = self.dashboard.show(key, area, grid, &mut self.renderer) {
            self.notices.push(why);
            return;
        }
        let clock = crate::dashboard::clock(sample, frame_rate(self.app.settings().value()));
        if let Some(asks) = self.dashboard.asks(&clock) {
            let (reader, branch) = (Arc::clone(&reader), branch.id);
            self.pool.run(move || {
                let deliveries = match reader.store(branch) {
                    Ok(Some(store)) => io::deliver(&store, &asks.asks),
                    Ok(None) => asks.asks.iter().map(|(_, request)| Delivery { request: *request, found: dashboard_engine::Found::Nothing }).collect(),
                    Err(why) => asks.asks.iter().map(|(_, request)| Delivery { request: *request, found: dashboard_engine::Found::Failed(why.to_string()) }).collect(),
                };
                Done::Delivered { generation: asks.generation, deliveries }
            });
        }
        let fresh = self.progressed_for != Some(self.dashboard.generation());
        if !self.progressing && (fresh || self.counts.frames % PROGRESS_FRAMES == 0) {
            self.progressed_for = Some(self.dashboard.generation());
            self.progressing = true;
            let (instances, generation, branch, recording) = (self.dashboard.instances(), self.dashboard.generation(), branch.id, recording.clone());
            self.pool.run(move || {
                let (progress, baked) = match reader.store(branch) {
                    Ok(Some(store)) => (io::progress(&store, &instances), true),
                    _ => (instances.iter().map(|_| Progress::default()).collect(), false),
                };
                Done::Progressed { generation, recording, branch, progress, baked }
            });
        }
        let interval = if clock.playing && clock.speed > 0.0 { (1.0 / clock.speed) as f32 } else { f32::INFINITY };
        let fades = if dt > 0.0 { app_harness::family_page::fades(&self.tokens, interval) } else { scene_marks::Fades::NONE };
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision);
        if let Err(why) = self.dashboard.update(&cx, &clock, dt as f32, fades, &mut self.renderer) {
            self.notices.push(why);
        }
    }

    fn draw(&mut self, target: &wgpu::Texture, map: bool, analytics: bool) {
        let (device, queue) = (self.gpu.map.device.clone(), self.gpu.map.queue.clone());
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let size = (target.width(), target.height());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan frame") });
        let mut buffers = Vec::new();
        buffers.extend(self.map.prepare(&mut encoder, [size.0, size.1]));
        if analytics {
            self.renderer.prepare(&device, &queue);
        }
        buffers.extend(self.chrome.prepare(&device, &queue, &mut encoder));
        if analytics {
            self.renderer.render(&device, &queue, &mut encoder, &scene_render::Target { view: &view, texture: Some(target), size, backdrop: true });
        } else {
            clear(&mut encoder, &view, self.tokens.colour(scene_style::ColourRole::SurfaceCanvas));
            if map {
                self.map.render(&mut encoder, &view);
            }
        }
        self.chrome.render(&mut encoder, &view);
        queue.submit(buffers.into_iter().chain([encoder.finish()]));
        self.map.retired();
    }

    fn route(&mut self, event: egui::Event) {
        if let egui::Event::PointerMoved(at) | egui::Event::PointerButton { pos: at, .. } = &event {
            self.routing.pointer = Some(*at);
        }
        let routed = {
            let over = |at: egui::Pos2| self.surface_at(at);
            crate::input::route(&event, over, self.routing.pointer)
        };
        match routed {
            Routed::Chrome => self.routing.chrome.push(event),
            Routed::Everyone => {
                self.routing.chrome.push(event.clone());
                self.map.input(event);
            }
            Routed::Router(input) => {
                let pressed = match &input {
                    InputEvent::PointerDown { over, .. } => Some(*over),
                    _ => None,
                };
                if let InputEvent::KeyDown { code, .. } = &input
                    && let egui::Event::Key { key, .. } = &event
                {
                    self.routing.keys.insert(*code, *key);
                }
                self.routing.event = Some(event);
                self.drain([AppEvent::Input(input)].into());
                self.routing.event = None;
                if let Some(over) = pressed
                    && !matches!(over, Surface::Chrome)
                    && self.app.input().focus() != over
                {
                    self.drain([AppEvent::Input(InputEvent::Focus(over))].into());
                }
            }
        }
    }

    fn surface_at(&self, at: egui::Pos2) -> Surface {
        if !self.central.contains(at) {
            return Surface::Chrome;
        }
        match self.app.location() {
            Location::Map => Surface::Map(0),
            Location::Analytics => {
                let px = [at.x * self.pixels_per_point, at.y * self.pixels_per_point];
                self.dashboard.widget_at(px).and_then(|index| self.dashboard.widgets().get(index)).map_or(Surface::Dashboard, |widget| Surface::Widget(widget.placement))
            }
            Location::Settings(_) => Surface::Chrome,
        }
    }

    fn deliver(&mut self, to: Surface, event: egui::Event) {
        if self.routing.hovered != Some(to) && matches!(event, egui::Event::PointerMoved(_)) {
            if let Some(left) = self.routing.hovered.replace(to) {
                self.give(left, egui::Event::PointerGone);
            }
        }
        self.give(to, event);
    }

    fn give(&mut self, to: Surface, event: egui::Event) {
        match to {
            Surface::Chrome | Surface::Text(_) => self.routing.chrome.push(event),
            Surface::Map(_) => self.map.input(event),
            Surface::Dashboard | Surface::Widget(_) => {
                if let egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } = event {
                    let px = [pos.x * self.pixels_per_point, pos.y * self.pixels_per_point];
                    if let Some(index) = self.dashboard.widget_at(px) {
                        if pressed {
                            self.dashboard.press(index, px);
                        } else {
                            self.dashboard.release(index, px);
                        }
                    }
                }
            }
        }
    }

    pub fn retry_widget(&mut self, index: usize) -> bool {
        self.dashboard.retry(index)
    }

    fn drain(&mut self, mut queue: VecDeque<AppEvent>) {
        while let Some(event) = queue.pop_front() {
            self.step(event, &mut queue);
        }
    }

    fn step(&mut self, event: AppEvent, queue: &mut VecDeque<AppEvent>) -> Option<Ignored> {
        match self.app.step(event) {
            Outcome::Applied(effects) => {
                for effect in effects {
                    self.execute(effect, queue);
                }
                None
            }
            Outcome::Refused(refusal) => {
                self.notices.push(refusal.0);
                None
            }
            Outcome::Ignored(ignored) => Some(ignored),
        }
    }

    fn write<T: Document + Send + 'static>(&mut self, doc: Doc, token: Token, document: Stored<T>) {
        let path = match doc {
            Doc::Settings => self.folders.documents.settings.clone(),
            Doc::Layouts => self.folders.documents.layouts.clone(),
            Doc::Notes => self.folders.documents.notes.clone(),
        };
        self.pool.run(move || Done::Written { doc, token, result: io::write(&path, &document) });
    }

    fn execute(&mut self, effect: AppEffect, queue: &mut VecDeque<AppEvent>) {
        match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, path, joins }) => {
                if !joins.is_empty() {
                    self.notices.push(JOINS_NOT_APPLIED.into());
                }
                let cache = self.folders.data.clone();
                self.pool.run(move || Done::Opened { role, token, result: io::open(&path, &cache) });
            }
            AppEffect::Campaign(role, CampaignEffect::Release { recording }) => {
                if self.readers.remove(&role).is_some() {
                    self.counts.readers_released += 1;
                }
                if self.dashboard.shown().is_some_and(|key| key.recording == recording) {
                    self.dashboard.clear(&mut self.renderer);
                }
                if self.readers.values().all(|reader| reader.id != recording) {
                    self.bakes.stop(&recording);
                }
            }
            AppEffect::Campaign(_, CampaignEffect::Repoint { .. }) => {}
            AppEffect::Header(role, HeaderEffect::Resolve { .. }) => {
                let _ = role;
                self.notices.push(HEADER_NOT_BUILT.into());
            }
            AppEffect::Map(surface, MapEffect::Create { token, camera }) => {
                let shown = self.shown_recording();
                let folders = self.map_folders();
                let made = self.map.create(surface, token, camera, shown.as_ref().map(|(id, path)| (id, path.as_path())), &self.gpu.map, self.gpu.format, &folders);
                queue.push_back(AppEvent::Map(surface, match made {
                    Ok(()) => MapEvent::Created { token },
                    Err(why) => MapEvent::NotCreated { token, why },
                }));
            }
            AppEffect::Map(_, MapEffect::Configure { token, camera }) => self.map.configure(token, camera),
            AppEffect::Map(_, MapEffect::NextMonitor { .. }) => self.notices.push(crate::map::NOT_BUILT.into()),
            AppEffect::Map(_, MapEffect::Destroy { token }) => self.map.destroy(token),
            AppEffect::Files(FilesEffect::Import { token, .. } | FilesEffect::Export { token, .. } | FilesEffect::Store { token, .. }) => {
                queue.push_back(AppEvent::Files(FilesEvent::NotDone { token, why: FILES_NOT_BUILT.into() }));
            }
            AppEffect::Library(LibraryEffect::List { token, folder }) => self.pool.run(move || Done::Listed { token, result: io::list(&folder) }),
            AppEffect::Layouts(SaveEffect::Write { token, document }) => self.write(Doc::Layouts, token, document),
            AppEffect::Settings(SaveEffect::Write { token, document }) => self.write(Doc::Settings, token, document),
            AppEffect::Notes(SaveEffect::Write { token, document }) => self.write(Doc::Notes, token, document),
            AppEffect::Export(ExportEffect::RenderPreview { token, .. }) => queue.push_back(AppEvent::Export(ExportEvent::PreviewFailed { token, why: EXPORT_NOT_BUILT.into() })),
            AppEffect::Export(ExportEffect::Start { token, .. }) => queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why: EXPORT_NOT_BUILT.into(), partial: None })),
            AppEffect::Export(ExportEffect::Cancel { .. }) => {}
            AppEffect::Update(UpdateEffect::Check { token }) => queue.push_back(AppEvent::Update(UpdateEvent::NotChecked { token, why: UPDATES_NOT_BUILT.into() })),
            AppEffect::Update(UpdateEffect::Download { token }) => queue.push_back(AppEvent::Update(UpdateEvent::NotDownloaded { token, why: UPDATES_NOT_BUILT.into() })),
            AppEffect::Update(UpdateEffect::Install { token }) => queue.push_back(AppEvent::Update(UpdateEvent::NotInstalled { token, why: UPDATES_NOT_BUILT.into() })),
            AppEffect::Input(InputEffect::Deliver { to, .. }) => {
                if let Some(event) = self.routing.event.clone() {
                    self.deliver(to, event);
                }
            }
            AppEffect::Input(InputEffect::Released { pointers, keys }) => {
                for (owner, _) in pointers {
                    self.give(owner, egui::Event::PointerGone);
                }
                for (owner, code) in keys {
                    if let Some(key) = self.routing.keys.remove(&code) {
                        self.give(owner, crate::input::key_released(key));
                    }
                }
            }
            AppEffect::Input(InputEffect::Shortcut(Shortcut::FindCampaign)) => self.chrome.focus_search(),
            AppEffect::Input(InputEffect::Shortcut(Shortcut::ToggleSidebar | Shortcut::ToggleDiagnostics)) => {}
            AppEffect::Exit => self.exit = true,
        }
    }

    fn replies(&mut self) {
        let mut done = std::mem::take(&mut self.held);
        done.extend(self.pool.finished());
        for one in done {
            self.reply(one);
        }
    }

    fn reply(&mut self, done: Done) {
        let mut queue = VecDeque::new();
        match done {
            Done::Opened { role, token, result: Ok((recording, reader)) } => {
                let stale = self.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording }), &mut queue);
                let open = self.app.campaigns().slot(role).is_some_and(|slot| matches!(slot.state(), Campaign::Open { .. }));
                if stale.is_none() && open {
                    self.readers.insert(role, Arc::new(reader));
                    self.counts.readers_opened += 1;
                } else {
                    self.counts.readers_stale += 1;
                    drop(reader);
                }
            }
            Done::Opened { role, token, result: Err(why) } => {
                self.step(AppEvent::Campaign(role, CampaignEvent::NotOpened { token, why }), &mut queue);
            }
            Done::Listed { token, result } => {
                let event = match result {
                    Ok(entries) => LibraryEvent::Listed { token, entries },
                    Err(why) => LibraryEvent::NotListed { token, why },
                };
                self.step(AppEvent::Library(event), &mut queue);
            }
            Done::Written { doc, token, result } => {
                let event = match doc {
                    Doc::Settings => AppEvent::SettingsWrite(saved(token, result)),
                    Doc::Layouts => AppEvent::LayoutsWrite(saved(token, result)),
                    Doc::Notes => AppEvent::NotesWrite(saved(token, result)),
                };
                self.step(event, &mut queue);
            }
            Done::Delivered { generation, deliveries } => self.dashboard.arrived(generation, deliveries),
            Done::Progressed { generation, recording, branch, progress, baked } => {
                self.progressing = false;
                let whole = progress.iter().fold(Progress::default(), |sum, p| Progress { hours_baked: sum.hours_baked + p.hours_baked, hours: sum.hours + p.hours, days_baked: sum.days_baked + p.days_baked, days: sum.days + p.days });
                let incomplete = !baked || whole.hours_baked < whole.hours || whole.days_baked < whole.days;
                self.dashboard.progressed(generation, progress);
                if generation == self.dashboard.generation() {
                    self.progress = Some((recording.clone(), branch, whole));
                    if incomplete && !self.bakes.asked(&recording, branch) {
                        self.start_bake(recording, branch);
                    }
                }
            }
            Done::BakeStarted { recording, branch, child } => {
                let wanted = self.readers.values().any(|reader| reader.id == recording);
                self.bakes.started(&recording, branch, child, wanted);
            }
        }
        self.drain(queue);
    }

    fn start_bake(&mut self, recording: RecordingId, branch: u64) {
        let Some(path) = self.app.campaigns().roles().find_map(|(_, slot)| match slot.state() {
            Campaign::Open { recording: open, .. } if open.id == recording => Some(open.path.clone()),
            _ => None,
        }) else {
            return;
        };
        let folders = &self.app.settings().value().folders;
        let content = match (&folders.game, &folders.user) {
            (Some(game), Some(user)) => Some((game.clone(), user.clone())),
            _ => None,
        };
        let (cache, content_cache) = (self.folders.data.clone(), self.folders.content_cache.clone());
        let order = crate::bake::order(&self.folders.baker, &path, branch, &cache, content.as_ref().map(|(game, user)| crate::bake::Content { game, user, cache: &content_cache }));
        self.bakes.starting(recording.clone(), branch);
        self.pool.run(move || Done::BakeStarted { recording, branch, child: crate::bake::start(&order) });
    }

    pub fn routed_hover(&self) -> Option<Surface> {
        self.routing.hovered
    }

    pub fn frame_cpu_ns(&self) -> u64 {
        self.frame_cpu_ns
    }

    pub fn renderer_memory(&self) -> scene_render::MemoryStats {
        self.renderer.memory()
    }

    pub fn widget_count(&self) -> usize {
        self.dashboard.widgets().len()
    }
}

fn cpu_now() -> u64 {
    if platform::meter::calibrated() { platform::meter::precise_thread_ns() } else { platform::meter::thread_cpu_ns() }
}

fn saved<T>(token: Token, result: Result<(), String>) -> SaveEvent<T> {
    match result {
        Ok(()) => SaveEvent::Written(token),
        Err(why) => SaveEvent::NotWritten(token, why),
    }
}

fn clear(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, colour: scene_style::Colour) {
    let channel = |value: u8| f64::from(value) / f64::from(u8::MAX);
    let color = wgpu::Color { r: channel(colour.srgb.r), g: channel(colour.srgb.g), b: channel(colour.srgb.b), a: 1.0 };
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("canvas"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(color), store: wgpu::StoreOp::Store },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
}
