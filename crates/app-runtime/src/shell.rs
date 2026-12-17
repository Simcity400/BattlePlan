use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use app_state::app::{App, AppEffect, AppEvent, Location, Start};
use app_state::country::HeaderEffect;
use app_state::details::DetailsEvent;
use app_state::document::{Document, SaveEffect, SaveEvent, Stored};
use app_state::export::{ExportEffect, ExportEvent};
use app_state::files::{FilesEffect, FilesEvent};
use app_state::input::{InputEffect, InputEvent, Shortcut, Surface};
use app_state::library::{Entry, LibraryEffect, LibraryEvent};
use app_state::map::{MapEffect, MapEvent, MapSurface};
use app_state::notice::{About, Dismissal, NoticeEvent, Restored, Version};
use app_state::session::{Campaign, CampaignEffect, CampaignEvent, Recording, RecordingId, Role};
use app_state::{Ignored, Outcome, Token};
use dashboard_engine::Delivery;
use scene_render::{Renderer, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use viewer::embed;

use crate::chrome::{Act, ChromeHost};
use crate::dashboard::{Content, Dashboard};
use dataset::Instance;
use crate::input::Routed;
use crate::io::{self, Documents, Reader};
use crate::passes::Pass;
use crate::pool::{InFrame, Pool};

pub use app_base::notices::{BACKDROP_CLEAR, BACKDROP_IMAGE, DASHBOARD, DETAIL, DETECT, DEVICE, EXPORT, FLAGS, FRAME, REFUSED, THEME, UNCONFIRMED, WATCHER};
pub const FOLDERS_NOT_FOUND: &str = "BattlePlan couldn’t find the game or Paradox user folder automatically. Choose them below.";
pub const FILE_JOB: &str = "file job";
pub const NO_CLEAR_BACKDROP: &str = "BattlePlan can’t draw a clear window yet, so this theme’s backdrop is solid.";
pub const SCRAMBLE_MULTIPLIER: u64 = 6364136223846793005;
pub const SCRAMBLE_INCREMENT: u64 = 1442695040888963407;
pub const SCRAMBLE_SHIFT: u32 = 33;
pub const NOT_SETTLED: &str = "BattlePlan could not finish saving before it closed";
pub const NOT_SAVED: &str = "BattlePlan closed, but its last save failed";
pub const HELD_BY_SCRIPT: &str = "held by the script";
pub const UNFINISHED: &str = "BattlePlan stopped waiting at its closing deadline for";
pub use app_base::publish::UNCONFIRMED_BY_SCRIPT;
pub const FINISH_SECONDS: u64 = 10;
#[cfg(not(windows))]
const EXIT_GPU_WAIT: std::time::Duration = std::time::Duration::from_secs(1);
pub type Pixels = [u32; 2];

fn undrawn(what: &str, why: &app_capture::capture::CaptureError) -> String {
    use app_capture::capture::CaptureError;
    eprintln!("battleplan: {what} {}: {why:?}", crate::dashboard::UNDRAWN);
    let plain = match why {
        CaptureError::EmptyDimensions { .. } => "the window has no area to draw in",
        CaptureError::DimensionBeyondDevice { .. } | CaptureError::BufferBeyondDevice { .. } => "the window is larger than the graphics device can draw",
        CaptureError::DeviceLost(_) => "the graphics device was lost",
        CaptureError::InvalidLayout(_) | CaptureError::Overflow(_) => "its layers could not be laid out",
        CaptureError::OddNv12Dimensions { .. } | CaptureError::StagingTooSmall { .. } | CaptureError::EmptyBuffer | CaptureError::UnsupportedTextureFormat(_) | CaptureError::MissingCopySrc | CaptureError::SlotBusy(_) | CaptureError::SlotRetired | CaptureError::Poll(_) | CaptureError::Map(_) => "its picture could not be copied",
    };
    format!("{what} {}: {plain}.", crate::dashboard::UNDRAWN)
}

fn text_system() -> TextSystem {
    if std::env::var_os("BATTLEPLAN_BUNDLED_FONTS").is_some_and(|v| !v.is_empty()) {
        TextSystem::bundled_only()
    } else {
        TextSystem::new()
    }
}

fn pipeline_cache_dir(fallback: &Path) -> PathBuf {
    std::env::var_os("BATTLEPLAN_TEST_SHADER_CACHE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| fallback.to_path_buf())
}

pub fn load_ramps(renderer: &mut Renderer, tokens: &scene_style::Tokens) {
    for kind in [scene_style::RampKind::Sequential, scene_style::RampKind::Diverging] {
        renderer.set_ramp(widget_core::paint::ramp_id(kind), tokens.ramp(kind));
    }
}

pub(crate) fn unstarted(error: &scene_render::OptionsError) -> String {
    eprintln!("battleplan: drawing couldn’t be set up: {error:?}");
    format!("Drawing couldn’t be set up: {error}.")
}
const FOLLOW_ZOOM: [f32; 2] = [0.05, 20.0];
const CHROME_ART_FRAMES: u64 = 60;

struct ChromeArt {
    shown: Option<Result<egui::TextureHandle, String>>,
    used: u64,
}

pub struct Folders {
    pub data: PathBuf,
    pub content_cache: PathBuf,
    pub documents: Documents,
    pub roots: Vec<PathBuf>,
    pub explicit_data: bool,
    pub recorder_settings: PathBuf,
    pub shared: replay_settings::shared_folders::Store,
}

pub const SHARED_FOLDERS: &str = "shared folders";
const SHARED_CHECK: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq)]
struct SharedKnown {
    user: Option<PathBuf>,
    recordings: Option<PathBuf>,
    detected_user: Option<PathBuf>,
    stamp: replay_settings::shared_folders::Stamp,
    checked: Option<std::time::Instant>,
}

impl SharedKnown {
    fn of(store: &replay_settings::shared_folders::Store, read: &replay_settings::shared_folders::Read) -> Self {
        Self { user: read.folders.user.clone(), recordings: Some(store.effective_recordings(&read.folders)), detected_user: None, stamp: store.stamp(), checked: None }
    }

    fn folders(&self) -> app_state::settings::Folders {
        app_state::settings::Folders { game: None, user: self.user.clone(), recordings: self.recordings.clone() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub interactive: bool,
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub library: Option<PathBuf>,
    pub launch: Option<app_state::app::Launch>,
    pub set_aside: app_state::settings::Folders,
    pub dev_styles: Option<PathBuf>,
    pub dev_theme: Option<PathBuf>,
    pub dev_session: Option<PathBuf>,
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

#[derive(Clone)]
pub struct Gpu {
    pub map: embed::Gpu,
    pub format: wgpu::TextureFormat,
    lost: Arc<Mutex<Option<String>>>,
}

impl Gpu {
    fn from_embed(map: embed::Gpu, surface: Option<&wgpu::Surface<'_>>, format: Option<wgpu::TextureFormat>) -> Result<Self, String> {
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

    pub fn new(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>, format: Option<wgpu::TextureFormat>) -> Result<Self, String> {
        let map = embed::Gpu::new(instance, surface)?;
        Self::from_embed(map, surface, format)
    }

    pub fn open_headless() -> Result<Self, String> {
        let (map, _) = embed::Gpu::open_with(|_| Ok(None))?;
        Self::from_embed(map, None, None)
    }

    pub fn open_recycled(format: wgpu::TextureFormat) -> Result<Self, String> {
        let map = embed::Gpu::open_recycled()?;
        Self::from_embed(map, None, Some(format))
    }

    pub fn open_for_window(window: impl Into<wgpu::SurfaceTarget<'static>> + Clone) -> Result<(Self, wgpu::Surface<'static>), String> {
        let (map, surface) = embed::Gpu::open_with(|instance| {
            dashboard_base::stamps::span("window: surface", || {
                instance.create_surface(window.clone()).map(Some).map_err(|error| error.to_string())
            })
        })?;
        let surface = surface.ok_or_else(|| "No window surface was created.".to_owned())?;
        let gpu = Self::from_embed(map, Some(&surface), None)?;
        Ok((gpu, surface))
    }

    pub fn instance(&self) -> &wgpu::Instance {
        &self.map.instance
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

type RecycledGpu = (Gpu, Option<Vec<u8>>);

#[derive(Default)]
struct GpuRecycle {
    pending: Option<std::sync::mpsc::Receiver<Result<RecycledGpu, String>>>,
    ready: Option<RecycledGpu>,
    retiring: Vec<std::thread::JoinHandle<()>>,
}

impl GpuRecycle {
    fn start(&mut self, teardown: Box<dyn FnOnce() + Send>, gpu: &Gpu, cache_path: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) {
        if self.pending.is_some() {
            self.run_teardown(teardown);
            return;
        }
        let instance = gpu.instance().clone();
        let format = gpu.format;
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new()
            .name("battleplan gpu recycle".into())
            .spawn(move || {
                viewer_runtime::worker_priority::background_priority();
                teardown();
                content_reader_layers::release_playback_caches();
                content_reader_layers::disk_cache::flush_async();
                shader_pipeline::artwork::release_caches();
                recording::release_scratch();
                engine_heap::purge_all();
                let pipeline_cache_bytes = std::fs::read(&cache_path).ok();
                let result = Gpu::new(&instance, None, Some(format)).map(|gpu| (gpu, pipeline_cache_bytes));
                let _ = tx.send(result);
                wake();
                engine_heap::purge_all();
            })
            .is_ok()
        {
            self.pending = Some(rx);
        }
    }

    fn run_teardown(&mut self, teardown: Box<dyn FnOnce() + Send>) {
        self.retiring.retain(|handle| !handle.is_finished());
        if let Ok(handle) = std::thread::Builder::new().name("battleplan map teardown".into()).spawn(move || {
            viewer_runtime::worker_priority::background_priority();
            teardown();
            content_reader_layers::release_playback_caches();
            content_reader_layers::disk_cache::flush_async();
            shader_pipeline::artwork::release_caches();
            recording::release_scratch();
            engine_heap::purge_all();
        }) {
            self.retiring.push(handle);
        }
    }

    fn poll(&mut self) -> Option<RecycledGpu> {
        if let Some(ready) = self.ready.take() {
            return Some(ready);
        }
        let rx = self.pending.as_ref()?;
        match rx.try_recv() {
            Ok(Ok(ready)) => {
                self.pending = None;
                Some(ready)
            }
            Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
        }
    }

    fn park_ready(&mut self, gpu: RecycledGpu) {
        self.ready = Some(gpu);
    }

    fn wait_open(&mut self) -> Option<RecycledGpu> {
        if let Some(ready) = self.ready.take() {
            return Some(ready);
        }
        let rx = self.pending.take()?;
        rx.recv().ok().and_then(Result::ok)
    }

    fn retire(&mut self, old: Gpu, old_instance: Option<wgpu::Instance>, prev_shared: Option<wgpu::Instance>) {
        self.retiring.retain(|handle| !handle.is_finished());
        if let Ok(handle) = std::thread::Builder::new().name("battleplan gpu retire".into()).spawn(move || {
            viewer_runtime::worker_priority::background_priority();
            viewer::embed::drop_device(old.device());
            old.queue().submit(std::iter::empty());
            let _ = old.device().poll(wgpu::PollType::wait_indefinitely());
            {
                let _held = shader_pipeline::gpu::device_lifecycle();
                old.device().destroy();
                drop(old);
                drop(old_instance);
                drop(prev_shared);
            }
            content_reader_layers::release_playback_caches();
            recording::release_scratch();
            recording::broadcast_workers(|| {
                recording::release_scratch();
                engine_heap::return_freed();
            });
            dashboard_engine::broadcast_workers(|| {
                recording::release_scratch();
                engine_heap::return_freed();
            });
            engine_heap::purge_all();
        }) {
            self.retiring.push(handle);
        }
    }

    fn wait_retire(&mut self) {
        for handle in self.retiring.drain(..) {
            let _ = handle.join();
        }
    }

    fn shutdown(&mut self) {
        self.pending = None;
        self.wait_retire();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doc {
    Settings,
    Layouts,
    Notes,
}

impl Doc {
    fn name(self) -> &'static str {
        match self {
            Doc::Settings => app_state::settings::Settings::NAME,
            Doc::Layouts => app_state::layout::PagesDocument::NAME,
            Doc::Notes => app_state::session::CampaignNotes::NAME,
        }
    }
}

pub struct Unopened {
    why: String,
    gone: bool,
}

fn unopened(path: &Path) -> impl FnOnce(String) -> Unopened + '_ {
    move |why| Unopened { why, gone: !path.exists() }
}

struct StartupPrewarm {
    placements: Vec<app_state::layout::Placement>,
    catalogue: app_state::layout::Catalogue,
    shown_role: Role,
    followed: crate::export::Follow,
    joins: app_state::session::Joins,
    notes: app_state::session::CampaignNotes,
    launch_branch: Option<u64>,
    launch_hour: Option<i32>,
    size: [u32; 2],
    ppp: f32,
    sidebar_width: f32,
    grid: app_state::layout::GridMetrics,
    want_groups: bool,
}

pub(crate) type PrewarmedArt = (crate::art::Set, Result<Arc<dyn crate::art::Loader>, String>, u64);

fn load_prewarmed_art(reader: &Arc<Reader>, art_folders: (PathBuf, PathBuf, PathBuf, io::Guard)) -> PrewarmedArt {
    let (game, user, cache, guard) = art_folders;
    let set = crate::art::Set { recording: reader.path(), game: Some(game.clone()), user: Some(user.clone()) };
    let revision = reader.revision();
    let started = platform::meter::thread_cpu_ns();
    let result = match guard.check(&cache).err().or_else(|| crate::revision::follow(&set.recording, &revision).err()) {
        Some(why) => Err(why),
        None => Ok(reader.native().scoped(|| crate::art::read_native(reader.native().recorded(), &game, &user, &cache))),
    };
    let cpu_ns = platform::meter::thread_cpu_ns().saturating_sub(started);
    (set, result, cpu_ns)
}

pub struct Prewarmed {
    branch: u64,
    hour: i32,
    countries: Option<(Arc<[crate::header::Country]>, (i32, i32))>,
    groups: Option<crate::groups::Held>,
    deliveries: Vec<(Instance, i32, Option<views::Scope>, dashboard_engine::Found)>,
    art_loader: Option<PrewarmedArt>,
}

fn prewarm_analytics(
    reader: &Arc<Reader>,
    recording: &Recording,
    role: Role,
    prewarm: StartupPrewarm,
    art_folders: &mut Option<(PathBuf, PathBuf, PathBuf, io::Guard)>,
) -> Option<Prewarmed> {
    let saved = prewarm.notes.of(&recording.id);
    if saved.is_some_and(|s| s.joins_for(recording).0 != prewarm.joins) {
        return None;
    }
    let branch = prewarm
        .launch_branch
        .and_then(|id| recording.branches.iter().find(|b| b.id == id))
        .or_else(|| saved.and_then(|s| s.branch).and_then(|id| recording.branches.iter().find(|b| b.id == id)))
        .or_else(|| app_state::session::default_branch(&recording.branches))?;
    let hour = prewarm
        .launch_hour
        .or_else(|| saved.and_then(|s| s.place.as_ref().map(|p| p.hour)))
        .map(|h| h.clamp(branch.extent.first, branch.extent.last))
        .unwrap_or(branch.extent.first);
    let extent = timeline::Span::new(branch.extent.first, branch.extent.last)?;
    let follow = saved
        .and_then(|s| s.place.as_ref().and_then(|p| p.header.as_ref()))
        .map(|pick| crate::export::Follow::Country(pick.tag.clone(), pick.slot))
        .unwrap_or(prewarm.followed);

    let countries_handle = reader.countries(branch.id).ok();
    let Ok(live) = reader.live(branch.id) else {
        let (countries_res, groups_res, art_loader) = std::thread::scope(|scope| {
            let t_groups = prewarm.want_groups.then(|| {
                let r_groups = Arc::clone(reader);
                scope.spawn(move || r_groups.groups(branch.id))
            });
            let t_art = art_folders.take().map(|art_folders| scope.spawn(move || load_prewarmed_art(reader, art_folders)));
            let countries = countries_handle.map(|c| (Arc::from(c.at(hour)), c.valid_range(hour)));
            let groups = t_groups.and_then(|t| t.join().ok());
            let art_loader = t_art.and_then(|t| t.join().ok());
            (countries, groups, art_loader)
        });
        return Some(Prewarmed { branch: branch.id, hour, countries: countries_res, groups: groups_res, deliveries: Vec::new(), art_loader });
    };

    let ppp = prewarm.ppp.max(0.5);
    let logical_w = (prewarm.size[0] as f32 / ppp - prewarm.sidebar_width - crate::arrange::inset(prewarm.grid)).max(320.0);
    let logical_h = (prewarm.size[1] as f32 / ppp - 48.0).max(240.0);
    let grid_w = crate::arrange::grid_width(logical_w, prewarm.grid) as u32;
    let arrangement = app_state::layout::arranged(&prewarm.placements, grid_w, prewarm.grid, |placement| prewarm.catalogue.least_rows(&placement.view));
    let inset = crate::arrange::inset(prewarm.grid);
    let area = scene_marks::Rect::new(0.0, 0.0, logical_w * ppp, (logical_h + 240.0) * ppp);
    let (gx, gy) = (inset * ppp, 0.0);
    let rects: BTreeMap<app_state::layout::PlacementId, scene_marks::Rect> = arrangement
        .widgets
        .iter()
        .map(|arranged| {
            let r = arranged.rect;
            (arranged.id, scene_marks::Rect::new((gx + r.x * ppp).round(), (gy + r.y * ppp).round(), (gx + (r.x + r.w) * ppp).round(), (gy + (r.y + r.h) * ppp).round()))
        })
        .collect();

    let (groups_res, countries_res, deliveries, art_loader) = std::thread::scope(|scope| {
        let t_countries = countries_handle.as_ref().map(|c| {
            let c = Arc::clone(c);
            scope.spawn(move || (Arc::from(c.at(hour)), c.valid_range(hour)))
        });
        let t_art = art_folders.take().map(|art_folders| scope.spawn(move || load_prewarmed_art(reader, art_folders)));
        let groups_res = prewarm.want_groups.then(|| reader.groups(branch.id));
        let source = crate::export::Source {
            follow,
            player: branch.player_slot,
            countries: countries_handle,
            memberships: groups_res.clone(),
            hour,
            extent: branch.extent,
            game_start: reader.game_start(branch.id),
            pending: false,
        };
        let (effective_options, _, unavailable, waiting) = crate::export::presented(&prewarm.catalogue, &prewarm.placements, |_| Some(&source), false);

        let mut engine_placements = Vec::new();
        let mut times = Vec::new();
        for placement in &prewarm.placements {
            let placement_role = match placement.reads {
                app_state::layout::Reads::Shown => prewarm.shown_role,
                app_state::layout::Reads::Role(other) => other,
            };
            if placement_role != role {
                continue;
            }
            if crate::catalogue::is_map(&placement.view) || unavailable.contains_key(&placement.id) || waiting.contains(&placement.id) {
                continue;
            }
            let Some(&rect) = rects.get(&placement.id) else { continue };
            if !rect.intersects(&area) {
                continue;
            }
            let effective = effective_options.get(&placement.id).unwrap_or(&placement.options);
            let Some(view) = crate::catalogue::find(&placement.view) else { continue };
            let Ok(options) = crate::catalogue::options(view, &crate::catalogue::while_following(effective, placement.time, branch.extent.last)) else { continue };
            let bind = match placement.time {
                app_state::layout::TimeMode::Follow => dashboard_engine::TimeBind::Follow,
                app_state::layout::TimeMode::Campaign => dashboard_engine::TimeBind::Campaign,
                app_state::layout::TimeMode::Pin(h) => dashboard_engine::TimeBind::Pin(h),
                app_state::layout::TimeMode::Range { from, to } => dashboard_engine::TimeBind::Range { from, to },
            };
            engine_placements.push(dashboard_engine::Placement { key: u64::from(placement.id.0), view, options, rect });
            times.push(bind);
        }

        let mut deliveries = Vec::new();
        if !engine_placements.is_empty()
            && let Ok(mut page) = dashboard_engine::Page::new(engine_placements, extent)
        {
            for (at, time) in times.into_iter().enumerate() {
                page.set_time(at, time);
            }
            let clock = dashboard_engine::Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
            for pass in 0..2 {
                let frame = page.frame(&clock);
                if frame.requests.is_empty() {
                    break;
                }
                let wanted = page.wanted();
                let all_asks: Vec<(Instance, dashboard_engine::Request)> = frame.requests.into_iter().map(|req| (page.engine().instance(req.source).clone(), req)).collect();
                let (win_asks, tbl_asks): (Vec<_>, Vec<_>) = all_asks.into_iter().partition(|(_, req)| req.window.is_some());
                let t_win = (!win_asks.is_empty()).then(|| {
                    let live_w = Arc::clone(&live);
                    let wanted_w = wanted.clone();
                    scope.spawn(move || {
                        if pass == 0 {
                            dashboard_base::stamps::span("prewarm: windows", || live_w.deliver(&win_asks, &wanted_w))
                        } else {
                            live_w.deliver(&win_asks, &wanted_w)
                        }
                    })
                });
                let tbl_out = if tbl_asks.is_empty() {
                    Vec::new()
                } else if pass == 0 {
                    dashboard_base::stamps::span("prewarm: tables", || live.deliver(&tbl_asks, &wanted))
                } else {
                    live.deliver(&tbl_asks, &wanted)
                };
                let win_out = t_win.and_then(|t| t.join().ok()).unwrap_or_default();
                for delivery in tbl_out.into_iter().chain(win_out) {
                    let instance = page.engine().instance(delivery.request.source).clone();
                    deliveries.push((instance, delivery.request.hour, delivery.request.window.clone(), delivery.found.clone()));
                    let _ = page.deliver(delivery);
                }
            }
        }
        let countries_res = t_countries.and_then(|t| t.join().ok());
        let art_loader = t_art.and_then(|t| t.join().ok());
        (groups_res, countries_res, deliveries, art_loader)
    });

    Some(Prewarmed { branch: branch.id, hour, countries: countries_res, groups: groups_res, deliveries, art_loader })
}

pub enum Done {
    Opened { role: Role, token: Token, result: Result<Box<(Recording, Arc<Reader>, Option<Prewarmed>, Option<PrewarmedArt>)>, Unopened> },
    IdeaPresets { key: (Role, usize, u64), presets: Vec<app_state::layout::PresetEntry> },
    FeedCounts { key: (Role, usize, u64), result: Result<Option<Arc<[(Arc<str>, u64)]>>, String> },
    CachesReleased(Vec<usize>),
    Listed { token: Token, born: Option<std::time::SystemTime>, result: Result<Vec<Entry>, String> },
    Edited { token: Token, result: Result<app_state::library::Finished, String> },
    Flags(Result<app_state::library::Flags, String>),
    Written { doc: Doc, token: Token, destination: PathBuf, result: Result<Option<String>, String> },
    Filed { destination: PathBuf, event: FilesEvent, warning: Option<String> },
    Delivered { generation: u64, ask: u64, deliveries: Vec<Delivery> },
    Skipped { generation: u64, ask: u64, requests: Vec<dashboard_engine::Request> },
    Groups { role: Role, reader: std::sync::Weak<io::Reader>, content_gen: u64, branch: u64, result: crate::groups::Held },
    Watching { folder: PathBuf, result: Result<Option<crate::watch::Watcher>, String> },
    Picked { folder: crate::settings_page::Folder, path: Option<PathBuf> },
    InvalidGame,
    Fonts(Option<Arc<scene_text::Catalogue>>),
    LastResortFonts,
    PickedRecording { path: Option<PathBuf>, replace_failed: Option<(Role, PathBuf)> },
    #[cfg(windows)]
    RecorderPanel(Result<(), String>),
    Detected(crate::detect::Detected),
    Chosen { job: Option<app_state::files::Job> },
    Backdrop { name: String, result: Result<crate::theme_file::Pixels, String> },
    Forgotten(Result<(), String>),
    Art(crate::art::Done),
    Held,
    CacheSize { visit: u64, result: Result<(u64, Vec<String>), String> },
    GameSettings { asked: (PathBuf, Option<PathBuf>), result: Result<dashboard_core::map_settings::Game, String>, map_scale: (f32, Option<String>) },
    VisualMods { folders: crate::map_mods::Folders, asked: u64, result: Result<Vec<content_reader_layers::content::visual::InstalledMod>, String> },
    Header { role: Role, event: app_state::country::HeaderEvent },
    Countries { scope: CountryScope, picker: bool, result: Result<(Arc<[crate::header::Country]>, (i32, i32)), String> },
    Moved { role: Role, event: CampaignEvent },
    FoldersChecked { token: Token, refused: Option<String> },
    ChromeArt { source: u64, art: Arc<str>, size: scene_marks::ArtSize, result: Result<dashboard_base::flags::Image, String> },
    HeaderShield { source: u64, art: Arc<str>, size: scene_marks::ArtSize, result: Result<dashboard_base::flags::Image, String> },
    Aircraft(crate::details::aircraft::JobResult),
    BattleLinked { id: app_state::details::DetailId, result: Result<Result<game_model::battle_link::BattleSelection, String>, String> },
    SinkingResolved { id: app_state::details::DetailId, result: Result<crate::details::battle::SinkingResolution, String> },
    LandCourse { id: app_state::details::DetailId, result: Result<Option<game_model::land_battle::LandBattleCourse>, String> },
    NavalDetail { id: app_state::details::DetailId, result: Result<Option<game_model::naval_battle::NavalBattleDetail>, String> },
    BattleRows { id: app_state::details::DetailId, result: Result<Arc<crate::details::battle_rows::BattleRows>, String> },
    NavalHover { ticket: app_state::details::Ticket, read: app_state::details::Read<game_model::naval_battle::NavalBattleDetail> },
    GameComposed(crate::details::game::Reply),
    LeaderDossier { id: app_state::details::DetailId, ticket: app_state::details::Ticket, result: app_state::details::Read<native_land::detail::leaders::CommanderDossier> },
    ReaderWindow { id: app_state::details::DetailId, ticket: u64, handle: Option<Arc<crate::details::reading::Handle>>, facts: widget_core::tooltip::Tooltip, links: Vec<(usize, crate::details::projects::Link)> },
    Panicked { job: &'static str, why: String, then: Box<Done> },
    ExportPicked { token: Token, path: Option<PathBuf> },
    ExportPreviewed { token: Token, result: Result<crate::export::PreviewTexture, String>, render_ms: f64 },
    ExportUnits { key: ExportUnitsKey, units: Vec<app_base::ui_types::UnitChoice> },
    ExportNeed { id: u64, need: Result<app_base::export_plan::Need, String> },
    ExportThumb { framing: app_state::export::KeyFraming, shot: Result<app_capture::Shot, String> },
    MapStill { work: video_export::Work, result: Result<app_capture::Shot, String> },
    BattleBackdrop { id: app_state::details::DetailId, key: crate::details::battle::BackdropKey, result: Result<app_capture::Shot, String> },
    Exported { token: Token, result: Result<crate::export::Finished, (String, Option<Box<crate::export::Held>>)> },
    ExportPartial { token: Token, result: Result<crate::publish::MediaPublished, String> },
    ExportProbed(Option<String>),
    EncodersProbed { backend: app_state::settings::ExportBackend, found: app_base::chrome_host::Encoders },
    EncoderPicked(Option<PathBuf>),
    ExportSummarized { key: Option<ExportSummaryKey>, summary: Option<video_export::schedule::ScheduleSummary> },
    ExportRevealed(Result<(), String>),
    TabWarmed { id: u64, key: (RecordingId, u64, i32), page: app_state::layout::PageId, completed: bool },
}

#[derive(Default)]
struct TabPrewarm {
    key: Option<(RecordingId, u64, i32)>,
    warmed: std::collections::HashSet<app_state::layout::PageId>,
    settled_since: Option<std::time::Instant>,
    next_id: u64,
    in_flight: Option<(u64, app_state::layout::PageId, Arc<std::sync::atomic::AtomicBool>, dashboard_engine::Wanted)>,
}

impl TabPrewarm {
    fn cancel(&mut self) {
        if let Some((_, _, flag, wanted)) = self.in_flight.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            wanted.cancel();
        }
    }

    fn reset(&mut self, key: Option<(RecordingId, u64, i32)>) {
        self.cancel();
        self.key = key;
        self.warmed.clear();
        self.settled_since = None;
    }
}

pub struct Exporting {
    token: Token,
    control: crate::export::Control,
    progress: Arc<Mutex<Option<app_state::export::Progress>>>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ExportSource {
    recording: RecordingId,
    branch: u64,
    reader: Arc<app_state::export::ReaderBinding>,
}

type ExportUnitsKey = (ExportSource, u32, i32, i32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportSummaryKey {
    recording: RecordingId,
    branch: u64,
    output: app_state::export::Output,
    from: i32,
    to: i32,
    fps: app_state::export::Fps,
    loop_fps: u32,
    hours_per_second_bits: u64,
    skip_gaps: bool,
    cut_card_bits: u64,
    seam: app_state::export::Seam,
}

impl ExportSummaryKey {
    fn of(job: &app_state::export::Job) -> Self {
        let c = job.config;
        Self {
            recording: job.recording.clone(),
            branch: job.branch,
            output: c.output,
            from: c.from,
            to: c.to,
            fps: c.fps,
            loop_fps: c.loop_fps,
            hours_per_second_bits: c.hours_per_second.to_bits(),
            skip_gaps: c.skip_gaps,
            cut_card_bits: c.cut_card_seconds.to_bits(),
            seam: c.seam,
        }
    }
}

struct SizeProbe {
    key: app_state::export::Job,
    id: u64,
    need: Option<Result<app_base::export_plan::Need, String>>,
}

impl SizeProbe {
    fn key(job: &app_state::export::Job) -> Option<app_state::export::Job> {
        use app_state::export::{ExportConfig, Fps, Quality};
        if job.config.size_limit.is_none() || !job.config.output.moving() {
            return None;
        }
        let mut key = job.clone();
        key.config = ExportConfig { size_limit: None, auto_size: false, auto_fps: false, width: 0, height: 0, fps: Fps::Sixty, quality: Quality::High, ..job.config };
        key.destination = None;
        key.framed.preview = None;
        key.framed.pending = None;
        Some(key)
    }

    fn current(&self, state: &app_state::export::Exporting) -> bool {
        matches!(state, app_state::export::Exporting::Configuring { job, .. } if Self::key(job).as_ref() == Some(&self.key))
    }
}

struct Progressing {
    latest: Arc<Mutex<Option<app_state::export::Progress>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct OpeningProgress {
    token: Token,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<replay::campaign::recorded::UpdateProgress>,
    latest: Option<app_base::ui_types::SaveUpgrade>,
}

fn next_refresh_signal(rx: &std::sync::mpsc::Receiver<RefreshSignal>) -> Option<RefreshSignal> {
    use std::sync::mpsc::TryRecvError;
    match rx.try_recv() {
        Ok(signal) => Some(signal),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => {
            let error = std::io::Error::other("The analytics update stopped before it finished");
            Some(RefreshSignal::Done(Box::new(Err(error))))
        }
    }
}

enum RefreshSignal {
    Waiting,
    Progress(replay::campaign::recorded::UpdateProgress),
    ShardReady { reader: Arc<Reader>, groups: Vec<String> },
    Done(Box<std::io::Result<Result<(Recording, Reader), replay::campaign::recorded::Views>>>),
}

enum RefreshWork {
    Queued(Box<dyn FnOnce() + Send>),
    Running(std::thread::JoinHandle<()>),
}

struct AnalyticsRefresh {
    from_revision: String,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<RefreshSignal>,
    upgrade: app_base::ui_types::SaveUpgrade,
    waiting: bool,
    work: RefreshWork,
}

fn join_refresh_handles(
    active: &mut BTreeMap<Role, AnalyticsRefresh>,
    cancelled: &mut Vec<std::thread::JoinHandle<()>>,
) {
    for (_, entry) in std::mem::take(active) {
        entry.cancel.store(true, std::sync::atomic::Ordering::Release);
        if let RefreshWork::Running(handle) = entry.work {
            cancelled.push(handle);
        }
    }
    for handle in cancelled.drain(..) {
        let _ = handle.join();
    }
}

impl crate::export::Watch for Progressing {
    fn progress(&mut self, progress: app_state::export::Progress) {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
        (self.wake)();
    }
}

pub const NOT_OPEN: &str = "The recording to export is no longer open";

enum Installed {
    Unasked,
    Listing,
    Ready(Arc<scene_text::Catalogue>),
}

fn panicked(job: &'static str, why: String, then: Done) -> Done {
    Done::Panicked { job, why, then: Box::new(then) }
}

pub fn rewritten(readers: &BTreeMap<Role, Arc<Reader>>, campaigns: &app_state::session::Campaigns) -> VecDeque<AppEvent> {
    readers
        .iter()
        .filter(|(_, reader)| reader.superseded())
        .filter_map(|(role, reader)| match campaigns.slot(*role).map(app_state::session::Slot::state) {
            Some(Campaign::Open { recording, moving: None, lost: false, following: None, .. }) if recording.revision == reader.revision() => Some(AppEvent::Campaign(*role, CampaignEvent::Superseded { revision: recording.revision.clone(), hour: None })),
            _ => None,
        })
        .collect()
}

pub struct FrameInput {
    pub dt: f64,
    pub redraw: bool,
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

#[derive(Clone, PartialEq)]
struct MapStillKey {
    role: Role,
    selection: app_state::session::Selection,
    hour: i32,
    place: Option<app_state::map::Place>,
    projection_scale: Option<f32>,
    options: app_state::map::ViewerOptions,
    settings: dashboard_core::protocol::ResolvedMapSettings,
    folders: app_state::settings::Folders,
    style: u64,
}

struct MapStillHeld {
    key: MapStillKey,
    work: video_export::Work,
    shown: crate::add_widgets::MapStill,
    texture: Option<egui::TextureHandle>,
}

impl MapStillHeld {
    fn reusable(&self, key: &MapStillKey) -> bool {
        self.key == *key && !matches!(self.shown, crate::add_widgets::MapStill::Failed(_))
    }

    fn finish(&mut self, work: video_export::Work, result: Result<app_capture::Shot, String>, context: &egui::Context) -> bool {
        if self.work != work {
            return false;
        }
        self.shown = match result {
            Ok(shot) => {
                let size = [shot.width, shot.height];
                let image = egui::ColorImage::from_rgba_unmultiplied([shot.width as usize, shot.height as usize], &shot.rgba);
                let texture = context.load_texture("catalogue map", image, egui::TextureOptions::LINEAR);
                let shown = crate::add_widgets::MapStill::Shown { texture: texture.id(), size, hour: self.key.hour };
                self.texture = Some(texture);
                shown
            }
            Err(why) => crate::add_widgets::MapStill::Failed(why),
        };
        true
    }
}

const MAP_STILL_SIZE: [u32; 2] = [960, 540];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullScreen {
    Main,
    PopOut,
}

struct Overlaying {
    texture: wgpu::Texture,
    drawn: Option<crate::headless::draw::PixelClip>,
}

enum MapAt<'a> {
    Page,
    Tile { area: embed::Area, follows_main: bool },
    Lend(&'a crate::details::battle::Lend),
    PopOut { area: embed::Area, pixels_per_point: f32, focused: bool },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub readers_opened: u64,
    pub readers_released: u64,
    pub readers_stale: u64,
    pub frames: u64,
    pub hidden_turns: u64,
    pub idle_turns: u64,
    pub device_losses: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Drawn,
    Idle,
    Hidden,
    DeviceLost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WheelOwner {
    Widget(app_state::layout::PlacementId),
    Page,
}

fn wheel_owner(held: Option<(WheelOwner, u64)>, now_ms: u64, gesture_ms: u64, over: Option<app_state::layout::PlacementId>, page_scrolling: bool) -> Option<WheelOwner> {
    let (owner, last) = held?;
    match owner {
        WheelOwner::Page if page_scrolling || now_ms.saturating_sub(last) <= gesture_ms => Some(WheelOwner::Page),
        WheelOwner::Page => None,
        WheelOwner::Widget(placement) if over == Some(placement) && now_ms.saturating_sub(last) <= gesture_ms => Some(WheelOwner::Widget(placement)),
        WheelOwner::Widget(_) => None,
    }
}

#[derive(Default)]
struct Routing {
    wheel: Option<(WheelOwner, u64)>,
    event: Option<egui::Event>,
    hovered: Option<Surface>,
    pointer: Option<egui::Pos2>,
    keys: HashMap<u32, egui::Key>,
    chrome: Vec<egui::Event>,
    given: Vec<String>,
    under_popover: Option<Surface>,
    widget_focus: Option<app_state::layout::PlacementId>,
    widget_open: Option<(app_state::layout::PlacementId, widget_core::FrameControl)>,
    drag: Option<(app_state::details::DetailId, egui::Pos2)>,
    detail_scroll: Option<(app_state::details::DetailId, widget_core::list::RailDrag)>,
    pressed: Option<(app_state::details::DetailId, crate::details::Part)>,
    typed_key: Option<char>,
    shortcut_text: Option<char>,
    copied_key: bool,
    header_press: Option<(app_state::layout::PlacementId, f64, egui::Pos2)>,
    escape: Option<FullScreen>,
}

#[derive(Default)]
struct LiveLaneState {
    active: usize,
    running_pages: Vec<u64>,
    clock_hour: i32,
    clock_speed: f64,
    ema_sec: f64,
    reads: dashboard_engine::cadence::Reads,
    queue: Vec<LiveBatch>,
}

impl LiveLaneState {
    fn follow(&mut self, hour: i32, speed: f64) {
        (self.clock_hour, self.clock_speed) = (hour, speed);
        if speed <= 0.0 {
            self.reads.forget();
        }
    }
}

struct LiveBatch {
    reader: Arc<Reader>,
    branch: u64,
    page_gen: u64,
    req_gen: u64,
    hour: i32,
    ask: u64,
    items: Vec<(Instance, dashboard_engine::Request)>,
    wanted: dashboard_engine::Wanted,
}

#[derive(Default)]
struct LiveLane {
    state: Mutex<LiveLaneState>,
}

const PROBE_REVISION: u64 = 1 << 63;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marked {
    Frame(app_base::chrome_host::FramePlane),
    Menus,
    Widget(scene_render::WidgetId),
}

#[derive(Debug, Default)]
pub(crate) struct Usage {
    pub(crate) asked: Option<Vec<app_base::chrome_host::Paint>>,
    matched: Vec<(Marked, scene_marks::Key)>,
    probed: f64,
    changes: u64,
    pub(crate) uses: Vec<app_base::chrome_host::Use>,
    pub(crate) inspected: Option<app_base::chrome_host::Inspected>,
}

pub struct Shell {
    pub(crate) app: App,
    pub(crate) gpu: Gpu,
    gpu_timer: Option<crate::headless::draw::GpuFrameTimer>,
    text: Arc<TextSystem>,
    pub(crate) tokens: Tokens,
    styles: FamilyStyles,
    measures: scene_controls::runtime::Measures,
    pub(crate) look: crate::style::Look,
    revision: u64,
    grid: app_state::layout::GridMetrics,
    unavailable: BTreeMap<app_state::layout::ViewRef, String>,
    window_ppp: f32,
    renderer: Renderer,
    pub(crate) chrome: Box<dyn ChromeHost>,
    seen: crate::seen::Seen,
    pub(crate) map: crate::map::MapView,
    pub(crate) dashboard: Dashboard,
    pool: Pool<Done>,
    held: Vec<Done>,
    pub(crate) readers: BTreeMap<Role, Arc<Reader>>,
    folders: Folders,
    pub(crate) counts: Counts,
    routing: Routing,
    pub(crate) central: egui::Rect,
    pub(crate) pixels_per_point: f32,
    size: [u32; 2],
    visible: bool,
    typing: Option<app_state::input::Field>,
    pub(crate) last_lost: Option<String>,
    passes: crate::passes::Passes,
    pub(crate) meter: BTreeMap<String, (u64, u64, u64)>,
    time: f64,
    deadline: f64,
    redraw: bool,
    resting: f64,
    window: Option<Window>,
    pub(crate) because: Vec<&'static str>,
    system_dark: bool,
    system_reduced: bool,
    display_rate: Option<f64>,
    watcher: Option<crate::watch::Watcher>,
    shared_known: SharedKnown,
    header_reads: Vec<Option<usize>>,
    header_measures: Vec<Option<String>>,
    dev: Option<crate::dev_styles::DevStyles>,
    dev_theme: Option<app_state::settings::Theme>,
    dev_theme_rev: u64,
    restyle_key: Option<(u64, bool, bool, u32, u64)>,
    arrangement_version: u64,
    arrangement_cache: Option<(u64, u32, Option<crate::arrange::Lift>, u64, Arc<app_state::layout::Arrangement>)>,
    rects_cache: Option<(u64, scene_marks::Rect, u32, BTreeMap<app_state::layout::PlacementId, scene_marks::Rect>)>,
    presets_loaded: Option<(Role, usize, u64)>,
    presets_asked: Option<(Role, usize, u64)>,
    caches_releasing: std::collections::HashSet<usize>,
    feed_counts_asked: Option<(Role, usize, u64)>,
    startup_listing: bool,
    prewarmed: BTreeMap<Role, (std::sync::Weak<io::Reader>, u64, Vec<(Instance, i32, Option<views::Scope>, dashboard_engine::Found)>)>,
    prewarmed_art: Option<PrewarmedArt>,
    protected_key: Option<(u64, u64)>,
    readers_rev: u64,
    menu_empty: bool,
    dev_session: Option<crate::dev_session::DevSession>,
    watching: Option<PathBuf>,
    pub(crate) refreshes: u64,
    pub(crate) watched: u64,
    pub(crate) lists: u64,
    wake: Arc<dyn Fn() + Send + Sync>,
    lane: crate::lane::Lane<Done>,
    pub(crate) published: crate::publish::Shared,
    opening: BTreeMap<Role, OpeningProgress>,
    analytics_refreshes: BTreeMap<Role, AnalyticsRefresh>,
    cancelled_refreshes: Vec<std::thread::JoinHandle<()>>,
    exporting: Option<Exporting>,
    export_held: Option<(Token, Box<crate::export::Held>)>,
    export_source: Option<ExportSource>,
    export_shot: Option<(Token, crate::export::PreviewTexture)>,
    export_texture: Option<(wgpu::Texture, egui::TextureId, app_base::ui_types::ExportPreview)>,
    export_preview_worker: Option<crate::export::PreviewWorker>,
    export_preview_gen: u64,
    export_preview_render_ms: Option<f64>,
    paused_analytics_for_export: bool,
    backdrop_pixels: Vec<crate::theme_file::Pixels>,
    main_rect: Option<scene_marks::Rect>,
    map_still: Option<MapStillHeld>,
    battle_art: Vec<scene_marks::ArtId>,
    picking: bool,
    export_encoder: Option<Option<String>>,
    export_jobs: u64,
    previews: crate::export::Previews,
    export_counts: Option<(u64, f64)>,
    export_summary: Option<(ExportSummaryKey, Option<video_export::schedule::ScheduleSummary>)>,
    export_bands: Vec<app_base::ui_types::Band>,
    export_thumbs: Vec<(app_state::export::KeyFraming, Option<egui::TextureHandle>)>,
    export_thumb_busy: bool,
    export_thumb_ids: Vec<(app_state::export::KeyFraming, egui::TextureId)>,
    export_units: Option<(ExportUnitsKey, Option<Vec<app_base::ui_types::UnitChoice>>)>,
    export_need: Option<SizeProbe>,
    encoders: Option<(app_state::settings::ExportBackend, Option<app_base::chrome_host::Encoders>)>,
    dispatched: Vec<(app_state::snapshot::Request, Token, Arc<std::sync::atomic::AtomicBool>)>,
    held_pool: Option<Arc<(Mutex<bool>, std::sync::Condvar)>>,
    finish_budget: std::time::Duration,
    answer_wait: Option<std::time::Duration>,
    first_frame_drawn: bool,
    asked_live: u64,
    live_tables: Arc<LiveLane>,
    live_walked: Arc<LiveLane>,
    live_windows: Arc<LiveLane>,
    tab_prewarm: TabPrewarm,
    art_held: Option<(RecordingId, f64)>,
    art_told: Option<u64>,
    unconfirmed: BTreeMap<Doc, String>,
    drawn_zoom: f32,
    timed_since: BTreeMap<app_state::layout::PlacementId, f64>,
    pub(crate) intents: Vec<String>,
    pub(crate) art: crate::art::Art,
    cache: Option<CacheMeasure>,
    pub(crate) game_settings: crate::map_settings::GameSettings,
    game_asked: Option<(PathBuf, Option<PathBuf>)>,
    pub(crate) visual_mods: crate::map_mods::Mods,
    mods_asked: u64,
    map_framed: f64,
    diagnostics_shown: bool,
    diagnostics_visit: u64,
    keybinds: Option<((Option<std::path::PathBuf>, Option<std::path::PathBuf>, bool), crate::input::GameKeybinds)>,
    game_buttons: crate::input::CampaignRead<crate::input::ButtonRead>,
    campaign_keybinds: crate::input::CampaignRead<crate::input::GameKeybinds>,
    keys_cached: Option<(
        (Option<std::path::PathBuf>, Option<std::path::PathBuf>, bool),
        Option<String>,
        (Option<usize>, Option<bool>, usize),
        app_state::keys::Overrides,
        app_state::keys::Keymap,
    )>,
    pub(crate) copied: Option<String>,
    draft_refused: crate::settings_page::DraftRefused,
    pub(crate) countries: BTreeMap<Role, (CountryScope, Arc<[crate::header::Country]>)>,
    countries_failed: BTreeMap<Role, (CountryScope, String)>,
    countries_asked: BTreeMap<Role, CountryScope>,
    picker_countries: Option<(CountryScope, Arc<[crate::header::Country]>)>,
    pub(crate) groups: BTreeMap<Role, (std::sync::Weak<io::Reader>, u64, crate::groups::Held)>,
    groups_asked: std::collections::BTreeSet<(Role, u64)>,
    choice_rows: BTreeMap<(app_state::layout::PlacementId, &'static str), (Arc<dataset::State>, Arc<[views::choices::Listed]>)>,
    replace_on_open: Option<PathBuf>,
    scratch: Option<PathBuf>,
    watch_failed: Option<PathBuf>,
    pub(crate) countries_requests: u64,
    chrome_art: BTreeMap<(u64, Arc<str>, scene_marks::ArtSize), ChromeArt>,
    pub(crate) header_shield: crate::shield_flag::HeaderShield,
    pub(crate) releases: Vec<u32>,
    pub(crate) presses: Vec<u32>,
    pub(crate) paged: Vec<String>,
    pub(crate) due_why: &'static str,
    pub(crate) held_frames: Vec<u32>,
    trace: bool,
    detail_modal: Option<crate::chrome::FailureDetail>,
    icon_menu: Option<crate::popovers::IconMenu>,
    installed: Installed,
    announcement: Option<String>,
    lift: Option<crate::arrange::Lift>,
    raised: Option<app_state::layout::PlacementId>,
    reserved: Option<app_state::layout::PlacementId>,
    plate: Option<(app_state::layout::PlacementId, Option<widget_core::natural::Plate>)>,
    room: Option<(app_state::layout::PlacementId, (u32, u32), u32)>,
    updates: crate::update_host::UpdateHost,
    cursor_grab: Option<bool>,
    map_cursor: egui::CursorIcon,
    pub(crate) details: crate::details::Host,
    aircraft: crate::details::aircraft::AircraftPicker,
    battles: crate::details::battle::Battles,
    naval_hover: app_state::details::Reads<game_model::naval_battle::NavalBattleDetail>,
    naval_hover_key: Option<(app_state::layout::PlacementId, app_state::details::ReadKey)>,
    lent: Option<(app_state::details::DetailId, dashboard_core::protocol::MapOptions)>,
    popout_asks: Vec<app_state::map::PopOutEffect>,
    window_asks: Vec<crate::chrome::WindowAsk>,
    renderer_size: Pixels,
    maximised: bool,
    pub(crate) full_screen: Option<FullScreen>,
    pub agent: Option<String>,
    pub agent_stop: bool,
    agent_refresh: BTreeMap<PathBuf, replay::campaign::recorded::CanWriteIn>,
    overlaying: Option<Overlaying>,
    popout_central: egui::Rect,
    popout_menu_scene: Option<(scene_render::WidgetId, scene_marks::Scene)>,
    popout_window_asks: Vec<crate::chrome::WindowAsk>,
    overlay_pixels: Option<crate::overlay_window::Pixels>,
    frame_scenes: Vec<(app_base::chrome_host::FramePlane, scene_render::WidgetId, scene_marks::Scene, bool)>,
    menu_scene: Option<(scene_render::WidgetId, scene_marks::Scene)>,
    pub(crate) usage: Usage,
    frame_wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
    brand_art: Option<scene_marks::ArtId>,
    pub popout_drawn: u64,
    popout_chrome: Option<Box<dyn ChromeHost>>,
    battle_pressed: Option<(app_state::details::DetailId, crate::details::battle::Hit)>,
    games: crate::details::game::Games,
    leaders: crate::details::leaders::Leaders,
    leader_pressed: Option<(app_state::details::DetailId, crate::details::leaders::Hit)>,
    reader_windows: crate::details::reader::Readers,
    gpu_recycle: GpuRecycle,
    last_trim: std::time::Instant,
    cache_writer: Option<std::thread::JoinHandle<()>>,
    keep_shared_caches: bool,
    exit: bool,
}

pub const WIDGET_SETTINGS: &str = "Widget Settings";

fn restored<T: Document>(path: &Path) -> Restored<T> {
    match std::fs::read(path) {
        Ok(bytes) => app_state::notice::restored(serde_json::from_slice::<Version>(&bytes).map_err(|error| error.to_string()), || T::read(&bytes).map_err(|error| error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Restored::Missing,
        Err(error) => Restored::Unreadable(app_state::notice::Unreadable::Damaged(error.to_string())),
    }
}

fn zoom(app: &App) -> f32 {
    f32::from(app.interface_scale()) / 100.0
}

pub fn map_zoom(settings: &app_state::settings::Settings, matched: f32) -> f32 {
    settings.map.map_scale.map_or(matched, |scale| f32::from(scale) / 100.0)
}

pub fn frame_wait(limit: Option<u16>, since: f64) -> Option<f64> {
    let interval = 1.0 / f64::from(limit?);
    (since < interval).then_some(interval - since)
}

pub fn present_mode(vsync: bool) -> wgpu::PresentMode {
    if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync }
}

#[derive(Clone, Debug)]
pub struct CountryScope {
    pub role: Role,
    reader: std::sync::Weak<io::Reader>,
    content_gen: u64,
    pub branch: u64,
    pub hour: i32,
    pub first: i32,
    pub last: i32,
}

impl CountryScope {
    fn at(role: Role, reader: &Arc<io::Reader>, branch: u64, hour: i32) -> Self {
        Self { role, reader: Arc::downgrade(reader), content_gen: reader.content_generation(), branch, hour, first: hour, last: hour }
    }

    fn covers(&self, other: &Self) -> bool {
        self.role == other.role
            && self.reader.ptr_eq(&other.reader)
            && self.content_gen == other.content_gen
            && self.branch == other.branch
            && (self.first..=self.last).contains(&other.hour)
    }
}

impl PartialEq for CountryScope {
    fn eq(&self, other: &Self) -> bool {
        self.role == other.role && self.reader.ptr_eq(&other.reader) && self.content_gen == other.content_gen && self.branch == other.branch && self.hour == other.hour
    }
}

enum CacheMeasure {
    Measuring,
    Measured { bytes: u64, unreadable: Vec<String> },
    Failed(String),
}

fn folder_bytes(folder: &Path, unreadable: &mut Vec<String>) -> u64 {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            unreadable.push(format!("{}: {error}", folder.display()));
            return 0;
        }
    };
    entries
        .map(|entry| match entry.and_then(|entry| entry.metadata().map(|meta| (entry.path(), meta))) {
            Ok((path, meta)) if meta.is_dir() => folder_bytes(&path, unreadable),
            Ok((_, meta)) => meta.len(),
            Err(error) => {
                unreadable.push(format!("{}: {error}", folder.display()));
                0
            }
        })
        .sum()
}

const ART_HELD_SECONDS: f64 = 1.5;

pub const UNKNOWN_DISPLAY_RATE: f64 = 60.0;

pub fn frame_rate(settings: &app_state::settings::Settings, display: Option<f64>) -> f64 {
    match settings.appearance.frame_rate {
        app_state::settings::FrameRate::Thirty => 30.0,
        app_state::settings::FrameRate::Sixty => 60.0,
        app_state::settings::FrameRate::HundredTwenty => 120.0,
        app_state::settings::FrameRate::Uncapped => display.filter(|hz| hz.is_finite() && *hz > 0.0).unwrap_or(UNKNOWN_DISPLAY_RATE),
    }
}

fn pixels(rect: egui::Rect, pixels_per_point: f32) -> scene_marks::Rect {
    let r = rect * pixels_per_point;
    scene_marks::Rect::new(r.min.x.round(), r.min.y.round(), r.max.x.round(), r.max.y.round())
}

#[cfg(test)]
#[test]
fn auto_detection_fills_only_unset_locations_before_opening_the_first_replay() {
    let mut chosen = app_state::settings::Folders { game: Some("custom".into()), recordings: Some("archive".into()), ..Default::default() };
    let found = crate::detect::Detected { game: Some("steam".into()), user: Some("documents".into()) };
    let mut known = SharedKnown::default();
    apply_detected(&mut chosen, found, &mut known);
    assert_eq!(chosen.game.as_deref(), Some(Path::new("custom")));
    assert_eq!(chosen.user.as_deref(), Some(Path::new("documents")));
    assert_eq!(known.detected_user, chosen.user);
    assert_eq!(chosen.recordings.as_deref(), Some(Path::new("archive")));
}

fn apply_detected(chosen: &mut app_state::settings::Folders, found: crate::detect::Detected, known: &mut SharedKnown) {
    if chosen.game.is_none() {
        chosen.game = found.game;
    }
    if chosen.user.is_none() {
        known.detected_user.clone_from(&found.user);
        chosen.user = found.user;
    }
}

fn safe_detected(found: crate::detect::Detected, roots: &[PathBuf], session: &app_state::settings::Folders) -> crate::detect::Detected {
    let safe = |path: PathBuf, pick: fn(&mut app_state::settings::Folders, PathBuf)| {
        let mut check = app_state::settings::Folders::default();
        pick(&mut check, path.clone());
        let protection = crate::publish::Protection::of(Vec::new(), &check, session);
        crate::publish::holding(roots, &protection).is_none().then_some(path)
    };
    crate::detect::Detected {
        game: found.game.and_then(|path| safe(path, |folders, p| folders.game = Some(p))),
        user: found.user.and_then(|path| safe(path, |folders, p| folders.user = Some(p))),
    }
}

fn unit_grid() -> Result<app_state::layout::GridMetrics, String> {
    let unit = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(1.0).map_err(|_| "no unit scale")?);
    Ok(app_state::layout::GridMetrics { row: unit.grid.row, gap: unit.grid.gap, least: unit.grid.least })
}

fn make_opening(token: Token, wake: &Arc<dyn Fn() + Send + Sync>) -> (OpeningProgress, replay::campaign::recorded::OpenControl) {
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let wake = Arc::clone(wake);
    let progress = Arc::new(move |update: replay::campaign::recorded::UpdateProgress| {
        let _ = tx.send(update);
        (wake)();
    });
    (
        OpeningProgress { token, cancel: Arc::clone(&cancel), rx, latest: None },
        replay::campaign::recorded::OpenControl { cancel: Some(cancel), progress: Some(progress), ..Default::default() },
    )
}

pub struct PreparedShell {
    app: App,
    remaining_effects: Vec<AppEffect>,
    folders: Folders,
    updates: crate::update_host::UpdateHost,
    shared_known: SharedKnown,
    shared_notice: Option<String>,
    resumed_location: Option<Location>,
    dev: Option<crate::dev_styles::DevStyles>,
    dev_session: Option<crate::dev_session::DevSession>,
    grid: app_state::layout::GridMetrics,
    unavailable: BTreeMap<app_state::layout::ViewRef, String>,
    system_reduced: bool,
    window_ppp: f32,
    ppp: f32,
    look: crate::style::Look,
    styled: crate::style::Styled,
    refused: Option<String>,
    text: Arc<TextSystem>,
    dashboard: Dashboard,
    pool: Pool<Done>,
    opening: BTreeMap<Role, OpeningProgress>,
    lists: u64,
    startup_listing: bool,
    wake: Arc<dyn Fn() + Send + Sync>,
    pipeline_cache_bytes: Option<Vec<u8>>,
}

impl Shell {
    pub fn prepare(
        folders: Folders,
        overrides: &Overrides,
        size: [u32; 2],
        pixels_per_point: f32,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<PreparedShell, String> {
        Self::prepare_with(folders, overrides, size, pixels_per_point, wake, None)
    }

    fn prepare_with(
        folders: Folders,
        overrides: &Overrides,
        size: [u32; 2],
        pixels_per_point: f32,
        wake: Arc<dyn Fn() + Send + Sync>,
        shared_text: Option<Arc<TextSystem>>,
    ) -> Result<PreparedShell, String> {
        dashboard_base::stamps::span("startup: rayon pool", viewer_runtime::parallel::name_shared_pool);
        let settings_began = dashboard_base::stamps::began();
        let documents = &folders.documents;
        let update_data = platform::data_dir().unwrap_or_else(|_| folders.data.clone());
        let channel = crate::update_host::initial_channel(&update_data, app_update::Build::current());
        let updates = crate::update_host::UpdateHost::headless(update_data, Arc::clone(&wake));
        let session_folders = app_state::settings::Folders { game: overrides.game.clone(), user: overrides.user.clone(), recordings: overrides.library.clone() };
        let shared_read = folders.shared.read();
        let mut settings_restored: Restored<app_state::settings::Settings> = restored(&documents.settings);
        let (mut shared_known, shared_notice) = match &shared_read {
            Ok(read) => {
                for warning in &read.warnings {
                    eprintln!("battleplan: {warning}");
                }
                (SharedKnown::of(&folders.shared, read), None)
            }
            Err(error) => (SharedKnown { recordings: Some(folders.shared.default_recordings.clone()), ..SharedKnown::default() }, Some(format!("Folders Unreadable: BattlePlan uses the default folders until the shared folder settings can be read. {error}"))),
        };
        let shared_folders = shared_known.folders();
        match &mut settings_restored {
            Restored::Read(saved) => {
                saved.folders.user.clone_from(&shared_folders.user);
                saved.folders.recordings.clone_from(&shared_folders.recordings);
            }
            Restored::Missing => {
                let mut fresh = app_state::settings::Settings { review_folders: overrides.interactive, ..Default::default() };
                fresh.folders.user.clone_from(&shared_folders.user);
                fresh.folders.recordings.clone_from(&shared_folders.recordings);
                settings_restored = Restored::Read(fresh);
            }
            Restored::Unreadable(_) => {}
        }
        if !folders.explicit_data && let Restored::Read(saved) = &mut settings_restored {
            let chosen = &mut saved.folders;
            if session_folders.game.is_none() && chosen.game.as_deref().is_some_and(|game| !crate::detect::game_installed(game)) {
                chosen.game = None;
            }
            let need_game = chosen.game.is_none() && session_folders.game.is_none();
            let need_user = chosen.user.is_none() && session_folders.user.is_none();
            if need_game || need_user {
                let mut found = dashboard_base::stamps::span("startup: detect folders", || safe_detected(crate::detect::detect_folders(documents.settings.parent()), &folders.roots, &session_folders));
                found.game = found.game.filter(|_| need_game);
                found.user = found.user.filter(|_| need_user);
                apply_detected(chosen, found, &mut shared_known);
            }
        }
        let saved_folders = match &settings_restored {
            Restored::Read(saved) => saved.folders.without(&overrides.set_aside),
            Restored::Missing | Restored::Unreadable(_) => app_state::settings::Folders::default(),
        };
        let effective_folders = session_folders.over(&saved_folders);
        let held = match overrides.dev_session.as_deref().map(crate::dev_session::read).transpose() {
            Ok(held) => held.flatten(),
            Err(why) => {
                eprintln!("battleplan: {}: starting afresh: {why}", crate::dev_session::NOTICE);
                None
            }
        };
        let resumed = held.filter(|_| overrides.launch.is_none()).and_then(|held| Some((held.launch()?, held)));
        let content_ready = effective_folders.game.is_some() && effective_folders.user.is_some();
        let start = Start {
            catalogue: dashboard_base::stamps::span("startup: catalogue", crate::catalogue::build),
            pages: restored(&documents.layouts),
            settings: settings_restored,
            session: session_folders,
            set_aside: overrides.set_aside.clone(),
            notes: restored(&documents.notes),
            updates_off: crate::update_host::initial_disabled(),
            content_ready,
            launch: overrides.launch.clone().or_else(|| resumed.as_ref().map(|(launch, _)| launch.clone())),
            paths: if cfg!(windows) { app_state::settings::PathSyntax::Windows } else { app_state::settings::PathSyntax::Unix },
            grid: unit_grid()?,
        };
        let grid = start.grid;
        let (app, effects) = App::new_with_channel(start, Some(channel));
        dashboard_base::stamps::ended("startup: settings & pages", settings_began);
        let settings = app.settings().value();
        let system_reduced = crate::style::system_reduced_motion();
        let ppp = pixels_per_point * zoom(&app);
        let look = crate::style::Look::of(settings, (true, system_reduced), ppp);
        let mut refused = None;
        let theme = crate::style::theme(settings, look.mode).unwrap_or_else(|why| {
            refused = Some(why);
            crate::style::built_in(settings, look.mode)
        });
        let styled = crate::style::styled(&theme, ppp)?.typed(look.typography);
        let text = shared_text.unwrap_or_else(|| Arc::new(dashboard_base::stamps::span("fonts: text system", text_system)));
        if look.families.iter().any(Option::is_some) {
            text.choose(look.families.clone());
        }
        let _ = dashboard_base::stamps::span("fonts: tabular primary", scene_text::tabular_primary_font);
        let wake_pool = Arc::clone(&wake);
        let threads = viewer_runtime::parallel::usable_processors().saturating_sub(1).clamp(1, 6);
        let measuring: Arc<dyn scene_marks::TextMeasure + Send + Sync> = text.clone();
        let (projector, mut pool) = dashboard_base::stamps::span("startup: pools", || {
            let projector = dashboard_engine::projector(crate::dashboard::projection_threads(), Arc::clone(&wake)).map_err(|error| error.to_string())?;
            let pool = Pool::new(threads, wake_pool).map_err(|error| error.to_string())?;
            Ok::<_, String>((projector, pool))
        })?;
        let mut opening = BTreeMap::new();
        let mut lists = 0u64;
        let mut startup_listing = false;
        let mut remaining_effects = Vec::with_capacity(effects.len());
        let resumed_location = resumed.as_ref().and_then(|(_, held)| held.location);
        let initial_analytics = resumed_location.unwrap_or_else(|| app.location()) == Location::Analytics;
        let launch_target = overrides.launch.as_ref().or_else(|| resumed.as_ref().map(|(launch, _)| launch));
        crate::native::show_hidden(app.settings().value().show_hidden);
        recording_facts::set_cache_dir(folders.content_cache.clone());
        recorder_forms::local_cache::set_cache_root(folders.content_cache.join("form-cache"));
        content_reader_layers::set_hash_cache_dir(folders.content_cache.clone());
        content_reader_layers::set_install_dirs(
            effective_folders.game.clone().unwrap_or_default(),
            effective_folders.user.clone().unwrap_or_default(),
        );
        for effect in effects {
            match effect {
                AppEffect::Library(LibraryEffect::List { token, folder }) => {
                    lists += 1;
                    startup_listing = true;
                    let cache_dir = folders.data.clone();
                    let made_when_needed = replay_settings::recorder_settings::same_path(&folder, &folders.shared.default_recordings);
                    pool.run(
                        move || Done::Listed { token, born: crate::watch::born(&folder), result: io::list_cached(&folder, made_when_needed, &cache_dir) },
                        move |why| Done::Listed { token, born: None, result: Err(why) },
                    );
                }
                AppEffect::Campaign(role, CampaignEffect::Open { token, path, joins, revision }) => {
                    let (entry, control) = make_opening(token, &wake);
                    if let Some(previous) = opening.insert(role, entry) {
                        previous.cancel.store(true, std::sync::atomic::Ordering::Release);
                    }
                    let shown_role = app.campaigns().shown_role().unwrap_or(Role(0));
                    let placements = app.pages().placements();
                    let role_used = role == shown_role || placements.iter().any(|p| app.role_for(p.reads) == role);
                    let mut art_folders = (role == shown_role)
                        .then(|| {
                            let game = effective_folders.game.clone()?;
                            let user = effective_folders.user.clone()?;
                            let guard = io::Guard(
                                crate::publish::Protection::of(vec![path.clone()], &app.in_use(), app.session())
                                    .asking(app.asked_folders(), app.session(), &folders.roots),
                            );
                            Some((game, user, folders.content_cache.clone(), guard))
                        })
                        .flatten();
                    let prewarm = (initial_analytics && role_used).then(|| {
                        let placements = placements.to_vec();
                        let catalogue = app.pages().catalogue().clone();
                        let want_groups = placements.iter().any(|p| app.role_for(p.reads) == role && crate::groups::wants(&catalogue, p));
                        let sidebar = &app.settings().value().sidebar;
                        let sidebar_width = if sidebar.shown { f32::from(sidebar.width) } else { 0.0 };
                        StartupPrewarm {
                            placements,
                            catalogue,
                            shown_role,
                            followed: crate::export::Follow::at(&app, role),
                            joins: joins.clone(),
                            notes: app.notes().value().clone(),
                            launch_branch: (role == shown_role).then(|| launch_target.and_then(|l| l.branch)).flatten(),
                            launch_hour: (role == shown_role).then(|| launch_target.and_then(|l| l.hour)).flatten(),
                            size,
                            ppp,
                            sidebar_width,
                            grid,
                            want_groups,
                        }
                    });
                    pool.run(
                        move || {
                            let cancelled = control.cancel.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
                            let result = if cancelled {
                                Err("The recording open was cancelled.".to_owned())
                            } else {
                                io::open_watched_immediate(&path, &joins, || Ok(()))
                            }
                            .and_then(|opened| match revision {
                                Some(revision) if opened.0.revision != revision => Err(format!("{} {}", crate::revision::ANOTHER_REVISION, path.display())),
                                _ => Ok(opened),
                            });
                            let result = result.map(|(recording, reader)| {
                                let reader = Arc::new(reader);
                                let mut warmed = prewarm.and_then(|plan| prewarm_analytics(&reader, &recording, role, plan, &mut art_folders));
                                let art_loader = warmed
                                    .as_mut()
                                    .and_then(|w| w.art_loader.take())
                                    .or_else(|| art_folders.map(|f| load_prewarmed_art(&reader, f)));
                                Box::new((recording, reader, warmed, art_loader))
                            }).map_err(unopened(&path));
                            Done::Opened { role, token, result }
                        },
                        move |why| Done::Opened { role, token, result: Err(Unopened { why, gone: false }) },
                    );
                }
                other => remaining_effects.push(other),
            }
        }
        let recorder_settings = folders.recorder_settings.clone();
        pool.run(move || Done::Flags(crate::library_controls::flags(&recorder_settings)), |why| Done::Flags(Err(why)));
        let pipeline_cache_bytes = std::fs::read(pipeline_cache_dir(&folders.data).join(crate::gpu_startup::PIPELINE_CACHE_FILE)).ok();
        let dev = match (&overrides.dev_styles, &overrides.dev_theme) {
            (None, None) => None,
            (design, theme) => Some(crate::dev_styles::DevStyles::start(design.clone(), theme.clone(), Arc::clone(&wake))?),
        };
        let dev_session = overrides.dev_session.clone().map(|path| crate::dev_session::DevSession::new(path, resumed.as_ref().map(|(_, held)| crate::dev_session::Restoring::new(held.clone()))));
        let dashboard = Dashboard::detached(projector, measuring);
        Ok(PreparedShell {
            app,
            remaining_effects,
            folders,
            updates,
            shared_known,
            shared_notice,
            resumed_location,
            dev,
            dev_session,
            grid,
            unavailable: crate::catalogue::unavailable(),
            system_reduced,
            window_ppp: pixels_per_point,
            ppp,
            look,
            styled,
            refused,
            text,
            dashboard,
            pool,
            opening,
            lists,
            startup_listing,
            wake,
            pipeline_cache_bytes,
        })
    }

    pub fn assemble(
        prepared: PreparedShell,
        gpu: Gpu,
        prepared_gpu: Option<crate::gpu_startup::PreparedGpu>,
        size: [u32; 2],
        pixels_per_point: f32,
    ) -> Result<Self, String> {
        let PreparedShell {
            app,
            remaining_effects,
            folders,
            updates,
            shared_known,
            shared_notice,
            resumed_location,
            dev,
            dev_session,
            grid,
            unavailable,
            system_reduced,
            window_ppp,
            mut ppp,
            mut look,
            mut styled,
            mut refused,
            text,
            dashboard,
            pool,
            opening,
            lists,
            startup_listing,
            wake,
            pipeline_cache_bytes,
        } = prepared;
        if (pixels_per_point - window_ppp).abs() > f32::EPSILON {
            let settings = app.settings().value();
            ppp = pixels_per_point * zoom(&app);
            look = crate::style::Look::of(settings, (true, system_reduced), ppp);
            refused = None;
            let theme = crate::style::theme(settings, look.mode).unwrap_or_else(|why| {
                refused = Some(why);
                crate::style::built_in(settings, look.mode)
            });
            styled = crate::style::styled(&theme, ppp)?.typed(look.typography);
        }
        let reduced = look.reduced;
        let map_wake = Arc::clone(&wake);
        let mut map = crate::map::MapView::new(Arc::new(move |_: Duration| map_wake()));
        map.restyle(&styled.logical, &styled.logical_styles, reduced);
        let mut chrome = dashboard_base::stamps::span("startup: chrome", || crate::chrome::new_chrome(gpu.device(), gpu.format, &styled.logical, &styled.logical_styles, reduced));
        let (tokens, styles, mode) = (styled.tokens, styled.styles, look.mode);
        if look.families.iter().any(Option::is_some) {
            dashboard_base::stamps::span("fonts: refont", || {
                chrome.refont(&look.families);
            });
        }
        let adapter_info = gpu.map.adapter.get_info();
        let shader_digest = crate::gpu_startup::shader_digest(&scene_render::SHADER_SOURCES);
        let pipeline_key = crate::gpu_startup::pipeline_cache_key(&adapter_info, gpu.format, shader_digest);
        let cached_pipeline_data = pipeline_cache_bytes.as_deref().and_then(|bytes| crate::gpu_startup::decode_pipeline_cache(bytes, &pipeline_key));
        let pipeline_cache_hit = cached_pipeline_data.is_some();
        let pipeline_cache = if gpu.device().features().contains(wgpu::Features::PIPELINE_CACHE) {
            // SAFETY: wgpu validates or ignores driver cache data via fallback: true, and decode_pipeline_cache verified the adapter, format, and shader digest match.
            Some(unsafe {
                gpu.device().create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                    label: Some("battleplan scene pipeline cache"),
                    data: cached_pipeline_data,
                    fallback: true,
                })
            })
        } else {
            None
        };
        let renderer = dashboard_base::stamps::span("shaders: scene renderer", || {
            Renderer::new_with_cache(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text), pipeline_cache.as_ref())
        })
        .map_err(|error| unstarted(&error))?;
        let pipeline_to_save = if !pipeline_cache_hit {
            pipeline_cache.as_ref().and_then(wgpu::PipelineCache::get_data).filter(|data| !data.is_empty())
        } else {
            None
        };
        let gpu_to_record = prepared_gpu.filter(|prep| crate::gpu_startup::needs_record(prep, &adapter_info));
        let cache_writer = if pipeline_to_save.is_some() || gpu_to_record.is_some() {
            let cache_dir = pipeline_cache_dir(&folders.data);
            let format = gpu.format;
            let info = adapter_info;
            std::thread::Builder::new()
                .name("battleplan cache".into())
                .spawn(move || {
                    viewer_runtime::worker_priority::background_priority();
                    if let Some(prep) = gpu_to_record {
                        crate::gpu_startup::record_after_open(&prep, &info);
                    }
                    if let Some(data) = pipeline_to_save {
                        crate::gpu_startup::save_pipeline_cache(&cache_dir, &info, format, shader_digest, &data);
                    }
                })
                .ok()
        } else {
            None
        };
        shader_pipeline::artwork::share_device(gpu.device().clone(), gpu.queue().clone());
        recording::set_spare_cap(1 << 20);
        chrome.measure_with(Arc::clone(&text) as Arc<dyn scene_marks::TextMeasure + Send + Sync>);
        let gpu_timer = crate::headless::draw::GpuFrameTimer::new(gpu.device(), gpu.queue());
        let mut shell = Self {
            app,
            gpu_timer,
            text,
            revision: app_capture::ctx_revision(mode, ppp),
            look,
            grid,
            unavailable,
            window_ppp: pixels_per_point,
            measures: scene_controls::runtime::Measures::of(&tokens, &styles),
            tokens,
            styles,
            renderer,
            chrome,
            seen: crate::seen::Seen::default(),
            map,
            dashboard,
            pool,
            held: Vec::new(),
            readers: BTreeMap::new(),
            folders,
            counts: Counts::default(),
            routing: Routing::default(),
            central: egui::Rect::NOTHING,
            pixels_per_point: ppp,
            size,
            visible: true,
            typing: None,
            last_lost: None,
            passes: crate::passes::Passes::default(),
            meter: BTreeMap::new(),
            time: 0.0,
            deadline: f64::INFINITY,
            redraw: true,
            resting: 0.0,
            window: None,
            because: Vec::new(),
            system_dark: true,
            system_reduced,
            display_rate: None,
            watcher: None,
            shared_known,
            dev,
            dev_theme: None,
            dev_theme_rev: 0,
            restyle_key: None,
            arrangement_version: 0,
            arrangement_cache: None,
            rects_cache: None,
            presets_loaded: None,
            presets_asked: None,
            caches_releasing: std::collections::HashSet::new(),
            feed_counts_asked: None,
            startup_listing,
            prewarmed: BTreeMap::new(),
            prewarmed_art: None,
            protected_key: None,
            readers_rev: 0,
            menu_empty: true,
            dev_session,
            watching: None,
            refreshes: 0,
            watched: 0,
            lists,
            wake,
            lane: crate::lane::Lane::default(),
            published: Arc::default(),
            opening,
            analytics_refreshes: BTreeMap::new(),
            cancelled_refreshes: Vec::new(),
            exporting: None,
            export_held: None,
            export_source: None,
            export_shot: None,
            export_texture: None,
            export_preview_worker: None,
            export_preview_gen: 0,
            export_preview_render_ms: None,
            paused_analytics_for_export: false,
            backdrop_pixels: Vec::new(),
            main_rect: None,
            map_still: None,
            battle_art: Vec::new(),
            picking: false,
            export_encoder: None,
            export_jobs: 0,
            previews: crate::export::Previews::default(),
            export_counts: None,
            export_summary: None,
            export_bands: Vec::new(),
            export_thumbs: Vec::new(),
            export_thumb_busy: false,
            export_thumb_ids: Vec::new(),
            export_units: None,
            export_need: None,
            encoders: None,
            dispatched: Vec::new(),
            held_pool: None,
            finish_budget: std::time::Duration::from_secs(FINISH_SECONDS),
            answer_wait: None,
            first_frame_drawn: false,
            asked_live: 0,
            live_tables: Arc::default(),
            live_walked: Arc::default(),
            live_windows: Arc::default(),
            tab_prewarm: TabPrewarm::default(),
            art_held: None,
            art_told: None,
            unconfirmed: BTreeMap::new(),
            drawn_zoom: 1.0,
            timed_since: BTreeMap::new(),
            intents: Vec::new(),
            art: crate::art::Art::default(),
            cache: None,
            diagnostics_shown: false,
            diagnostics_visit: 0,
            keybinds: None,
            game_buttons: crate::input::CampaignRead::default(),
            campaign_keybinds: crate::input::CampaignRead::default(),
            keys_cached: None,
            game_settings: crate::map_settings::GameSettings::default(),
            game_asked: None,
            visual_mods: crate::map_mods::Mods::default(),
            mods_asked: 0,
            map_framed: f64::NEG_INFINITY,
            copied: None,
            draft_refused: crate::settings_page::DraftRefused::default(),
            countries: BTreeMap::new(),
            countries_failed: BTreeMap::new(),
            countries_asked: BTreeMap::new(),
            picker_countries: None,
            groups: BTreeMap::new(),
            groups_asked: std::collections::BTreeSet::new(),
            choice_rows: BTreeMap::new(),
            replace_on_open: None,
            scratch: None,
            watch_failed: None,
            countries_requests: 0,
            header_reads: Vec::new(),
            header_measures: Vec::new(),
            chrome_art: BTreeMap::new(),
            header_shield: crate::shield_flag::HeaderShield::default(),
            releases: Vec::new(),
            presses: Vec::new(),
            paged: Vec::new(),
            due_why: "",
            held_frames: Vec::new(),
            trace: false,
            detail_modal: None,
            icon_menu: None,
            installed: Installed::Unasked,
            announcement: None,
            lift: None,
            raised: None,
            reserved: None,
            plate: None,
            room: None,
            updates,
            cursor_grab: None,
            map_cursor: egui::CursorIcon::Default,
            details: crate::details::Host::default(),
            aircraft: crate::details::aircraft::AircraftPicker::default(),
            battles: crate::details::battle::Battles::default(),
            naval_hover: app_state::details::Reads::default(),
            naval_hover_key: None,
            lent: None,
            popout_asks: Vec::new(),
            window_asks: Vec::new(),
            renderer_size: [0, 0],
            maximised: false,
            full_screen: None,
            agent: None,
            agent_stop: false,
            agent_refresh: BTreeMap::new(),
            overlaying: None,
            popout_central: egui::Rect::ZERO,
            popout_menu_scene: None,
            popout_window_asks: Vec::new(),
            overlay_pixels: None,
            frame_scenes: Vec::new(),
            menu_scene: None,
            usage: Usage::default(),
            frame_wants: Vec::new(),
            brand_art: None,
            popout_drawn: 0,
            popout_chrome: None,
            battle_pressed: None,
            games: crate::details::game::Games::default(),
            leaders: crate::details::leaders::Leaders::default(),
            reader_windows: crate::details::reader::Readers::default(),
            leader_pressed: None,
            gpu_recycle: GpuRecycle::default(),
            last_trim: std::time::Instant::now(),
            cache_writer,
            keep_shared_caches: false,
            exit: false,
            gpu,
        };
        shell.dress();
        if let Some(why) = refused {
            shell.post(About::Fact(THEME.into()), why, Dismissal::ByUser);
        }
        let mut queue = VecDeque::new();
        for effect in remaining_effects {
            shell.execute(effect, &mut queue);
        }
        shell.drain(queue);
        if let Some(location) = resumed_location {
            shell.act(AppEvent::Go(location));
        }
        if let Some(text) = shared_notice {
            shell.post(About::Fact(SHARED_FOLDERS.into()), text, Dismissal::ByUser);
        }
        for name in shell.look.theme.images().map(str::to_owned).collect::<Vec<_>>() {
            shell.check_backdrop(name);
        }
        Ok(shell)
    }

    pub fn new(gpu: Gpu, folders: Folders, overrides: &Overrides, size: [u32; 2], pixels_per_point: f32, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        let prepared = Self::prepare(folders, overrides, size, pixels_per_point, wake)?;
        Self::assemble(prepared, gpu, None, size, pixels_per_point)
    }

    pub(crate) fn shared_text() -> Arc<TextSystem> {
        Arc::new(text_system())
    }

    pub(crate) fn new_shared(
        gpu: Gpu,
        folders: Folders,
        overrides: &Overrides,
        size: [u32; 2],
        pixels_per_point: f32,
        wake: Arc<dyn Fn() + Send + Sync>,
        text: Arc<TextSystem>,
    ) -> Result<Self, String> {
        let prepared = Self::prepare_with(folders, overrides, size, pixels_per_point, wake, Some(text))?;
        Self::assemble(prepared, gpu, None, size, pixels_per_point)
    }

    #[expect(clippy::too_many_arguments, reason = "pre-opened recording state shared across headless widget workers")]
    pub(crate) fn seed_opened(
        &mut self,
        recording: app_state::session::Recording,
        reader: Arc<Reader>,
        branch: u64,
        hour: i32,
        countries: Option<(Arc<[crate::header::Country]>, (i32, i32))>,
        groups: Option<crate::groups::Held>,
        art: Option<PrewarmedArt>,
        presets: Vec<app_state::layout::PresetEntry>,
        guard: Vec<PathBuf>,
    ) {
        self.keep_shared_caches = true;
        self.guard_agent_open(reader.path(), Arc::new(move |folder: &Path| !guard.iter().any(|kept| crate::publish::overlaps(folder, kept))));
        let launch = app_state::app::Launch { recording: reader.path(), joins: Default::default(), branch: Some(branch), hour: Some(hour), camera: None };
        let mut queue = VecDeque::new();
        let mut opened = None;
        if let Outcome::Applied(effects) = self.app.step(AppEvent::Launch(Box::new(launch))) {
            for effect in effects {
                match effect {
                    AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => {
                        opened = Some((role, token));
                    }
                    other => self.execute(other, &mut queue),
                }
            }
        }
        if let Some((role, token)) = opened {
            let warmed = Prewarmed { branch, hour, countries, groups, deliveries: Vec::new(), art_loader: None };
            self.reply(Done::Opened { role, token, result: Ok(Box::new((recording, Arc::clone(&reader), Some(warmed), art))) });
            self.presets_loaded = Some((role, Arc::as_ptr(&reader) as usize, reader.content_generation()));
            self.app.set_recording_presets(presets);
        }
        self.drain(queue);
    }

    fn dress(&mut self) {
        let mut look = app_capture::look(&self.tokens);
        look.backdrop = self.backdrop_spec();
        look.dress(&mut self.renderer);
        load_ramps(&mut self.renderer, &self.tokens);
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn enable_trace(&mut self) {
        self.trace = true;
    }

    pub fn find_node_id(&self, label: &str) -> Option<egui::accesskit::NodeId> {
        self.chrome.find_id(label)
    }

    pub fn exiting(&self) -> bool {
        self.exit
    }

    pub fn in_flight(&self) -> u64 {
        self.pool.in_flight() + u64::from(self.export_preview_worker.as_ref().is_some_and(crate::export::PreviewWorker::in_flight))
    }

    fn drain_export_preview_done(&mut self) {
        if let Some(worker) = &self.export_preview_worker {
            for done in worker.finished() {
                self.held.push(Done::ExportPreviewed { token: done.token, result: done.result, render_ms: done.render_ms });
            }
        }
    }

    fn clear_export_texture(&mut self) {
        if let Some((_, id, _)) = self.export_texture.take() {
            self.chrome.free_native_texture(id);
        }
    }

    pub(crate) fn still(&self) -> bool {
        !self.redraw && !self.dashboard.turning() && !self.chrome.moving()
    }

    pub fn settle(&mut self) {
        for handle in self.cancelled_refreshes.drain(..) {
            let _ = handle.join();
        }
        while !self.analytics_refreshes.is_empty() {
            self.start_next_refresh();
            let Some((&role, entry)) = self
                .analytics_refreshes
                .iter()
                .find(|(_, entry)| matches!(entry.work, RefreshWork::Running(_)))
            else {
                continue;
            };
            let mut done = None;
            while let Ok(signal) = entry.rx.recv() {
                if let RefreshSignal::Done(result) = signal {
                    done = Some(*result);
                    break;
                }
            }
            let Some(entry) = self.analytics_refreshes.remove(&role) else {
                break;
            };
            if let RefreshWork::Running(handle) = entry.work {
                let _ = handle.join();
            }
            let result = done.unwrap_or_else(|| Err(std::io::Error::other("analytics refresh worker stopped")));
            self.finish_analytics_refresh(role, entry.from_revision, result);
        }
        while self.pool.in_flight() > 0 {
            match self.pool.wait_one() {
                Some(done) => self.held.push(done),
                None => break,
            }
        }
        if let Some(worker) = &self.export_preview_worker {
            worker.wait_idle();
        }
        self.drain_export_preview_done();
        self.gpu_recycle.wait_retire();
        self.renderer.release_page_cache();
        content_reader_layers::release_playback_caches();
        recording::release_scratch();
        recording::broadcast_workers(|| {
            recording::release_scratch();
            engine_heap::return_freed();
        });
        dashboard_engine::broadcast_workers(|| {
            recording::release_scratch();
            engine_heap::return_freed();
        });
        engine_heap::purge_all();
    }

    pub fn release_all_caches(&mut self) {
        self.tab_prewarm.reset(None);
        self.renderer.release_page_cache();
        content_reader_layers::release_playback_caches();
        for reader in self.readers.values() {
            reader.native().release_all_caches();
        }
        recording::release_scratch();
    }

    pub fn fail_jobs(&mut self, jobs: u32) {
        self.pool.fail_next(jobs);
    }

    pub fn scramble(&mut self, seed: u64) {
        self.settle();
        self.held.extend(self.pool.finished());
        self.drain_export_preview_done();
        let mut state = seed;
        for at in (1..self.held.len()).rev() {
            state = state.wrapping_mul(SCRAMBLE_MULTIPLIER).wrapping_add(SCRAMBLE_INCREMENT);
            let other = usize::try_from((state >> SCRAMBLE_SHIFT) % (at as u64 + 1)).unwrap_or(0);
            self.held.swap(at, other);
        }
        self.redraw = true;
    }

    pub fn end(&mut self, app: Vec<AppEvent>, events: Vec<egui::Event>) -> Result<(), String> {
        if !app.is_empty() || !events.is_empty() {
            let _in = InFrame::enter();
            self.drain(app.into());
            self.absorb(events);
            self.replies();
        }
        self.finish()
    }

    pub fn finish(&mut self) -> Result<(), String> {
        use app_state::snapshot::Request;
        self.cancel_opening();
        self.join_analytics_refreshes();
        self.previews.close();
        if let Some(mut worker) = self.export_preview_worker.take() {
            worker.shutdown();
            for done in worker.finished() {
                self.held.push(Done::ExportPreviewed { token: done.token, result: done.result, render_ms: done.render_ms });
            }
        }
        let unfinished = match self.app.leaving() {
            app_state::leaving::Leaving::Going { unfinished, .. } => unfinished.unfinished(),
            _ => String::new(),
        };
        let budget = if unfinished.is_empty() { self.finish_budget } else { Duration::ZERO };
        let deadline = std::time::Instant::now() + budget;
        let mut failures = Vec::new();
        if !unfinished.is_empty() {
            failures.push(format!("{UNFINISHED} {unfinished}"));
        }
        self.lane.hold(false);
        loop {
            while self.pool.in_flight() > 0 {
                match self.pool.wait_until(deadline) {
                    Some(done) => self.held.push(done),
                    None => break,
                }
            }
            self.replies();
            self.pump();
            let left: Vec<_> = self.app.snapshot().awaiting.into_iter().filter(|awaited| matches!(awaited.request, Request::Settings | Request::Layouts | Request::Notes | Request::Files)).collect();
            if left.is_empty() && self.pool.in_flight() == 0 && self.held.is_empty() {
                break;
            }
            if self.pool.in_flight() > 0 && std::time::Instant::now() >= deadline || self.pool.in_flight() == 0 && self.held.is_empty() {
                let doing = self.pool.doing();
                failures.push(format!("{NOT_SETTLED}: waiting for {left:?}; still running: {}", if doing.is_empty() { "nothing".to_owned() } else { doing.join(", ") }));
                break;
            }
        }
        let writes = self.app.snapshot().writes;
        let failed: Vec<String> = [("settings", writes.settings), ("pages and layouts", writes.layouts), ("campaign notes", writes.notes)].into_iter().filter(|(_, write)| write.state == "failed").map(|(name, write)| format!("the {name}: {}", write.why.unwrap_or_default())).collect();
        if !failed.is_empty() {
            failures.push(format!("{NOT_SAVED}: {}", failed.join("; ")));
        }
        if budget > Duration::ZERO {
            self.replies();
        }
        failures.extend(self.unconfirmed.iter().map(|(doc, warning)| format!("{UNCONFIRMED}: the {}: {warning}", doc.name())));
        if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
    }

    pub fn finish_within(&mut self, budget: std::time::Duration) {
        self.finish_budget = budget;
    }

    pub fn answer_within(&mut self, budget: std::time::Duration) {
        self.answer_wait = Some(budget);
    }

    fn answered_in_frame(&mut self, asks: &[u64], budget: std::time::Duration) {
        let began = std::time::Instant::now();
        let deadline = began + budget;
        let mut outstanding = asks.to_vec();
        while let Some(done) = self.pool.wait_until(deadline) {
            match done {
                Done::Delivered { generation, ask: arrived, deliveries } => {
                    dashboard_base::stamps::first("first answers applied");
                    self.dashboard.arrived(generation, deliveries);
                    outstanding.retain(|ask| *ask != arrived);
                    if outstanding.is_empty() {
                        break;
                    }
                }
                Done::Skipped { generation, ask: arrived, requests } => {
                    self.dashboard.skipped(generation, &requests);
                    outstanding.retain(|ask| *ask != arrived);
                    if outstanding.is_empty() {
                        break;
                    }
                }
                other => self.held.push(other),
            }
        }
        self.passes.waited(began.elapsed());
        self.dashboard.offer();
    }

    pub fn bind_close_coordinator(&mut self, coordinator: Arc<crate::update_host::CloseCoordinator>) {
        self.updates.bind_interactive(coordinator);
    }

    pub fn shutdown(&mut self) {
        self.tab_prewarm.cancel();
        self.previews.close();
        if let Some(mut worker) = self.export_preview_worker.take() {
            worker.shutdown();
        }
        self.clear_export_texture();
        self.export_shot = None;
        if !self.keep_shared_caches {
            self.updates.shutdown();
        }
        self.gpu_recycle.shutdown();
        if let Some(writer) = self.cache_writer.take() {
            let _ = writer.join();
        }
        #[cfg(not(windows))]
        let _ = self.gpu.device().poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(EXIT_GPU_WAIT) });
    }

    pub fn turn(&mut self, input: FrameInput, window: &Window, target: impl FnOnce(&Gpu) -> Option<wgpu::SurfaceTexture>) -> (Turn, FrameOutput, Option<wgpu::SurfaceTexture>) {
        if let Some(why) = self.gpu.lost() {
            return (Turn::DeviceLost, self.lost_turn(input, why), None);
        }
        if !window.visible() {
            self.hidden(input);
            return (Turn::Hidden, FrameOutput { exit: self.exit, platform: None }, None);
        }
        self.saw(window);
        if !self.wants_frame(&input) {
            self.rest(input);
            return (Turn::Idle, FrameOutput { exit: self.exit, platform: None }, None);
        }
        let Some(texture) = target(&self.gpu) else {
            let output = self.frame(input, None);
            self.redraw = true;
            return (Turn::Hidden, output, None);
        };
        let output = self.frame(input, Some(&texture.texture));
        (Turn::Drawn, output, Some(texture))
    }

    pub fn turn_offscreen(&mut self, input: FrameInput, window: &Window, texture: &wgpu::Texture) -> (Turn, FrameOutput) {
        if let Some(why) = self.gpu.lost() {
            return (Turn::DeviceLost, self.lost_turn(input, why));
        }
        if !window.visible() {
            self.hidden(input);
            return (Turn::Hidden, FrameOutput { exit: self.exit, platform: None });
        }
        self.saw(window);
        if !self.wants_frame(&input) {
            self.rest(input);
            return (Turn::Idle, FrameOutput { exit: self.exit, platform: None });
        }
        (Turn::Drawn, self.frame(input, Some(texture)))
    }

    pub fn turn_without_draw(&mut self, input: FrameInput, window: &Window) -> (Turn, FrameOutput) {
        if let Some(why) = self.gpu.lost() {
            return (Turn::DeviceLost, self.lost_turn(input, why));
        }
        if !window.visible() {
            self.hidden(input);
            return (Turn::Hidden, FrameOutput { exit: self.exit, platform: None });
        }
        self.saw(window);
        if !self.wants_frame(&input) {
            self.rest(input);
            return (Turn::Idle, FrameOutput { exit: self.exit, platform: None });
        }
        let output = self.frame(input, None);
        self.prewarmed.clear();
        self.prewarmed_art = None;
        self.find_last_resort_fonts();
        self.first_frame_drawn = true;
        (Turn::Hidden, output)
    }

    fn find_last_resort_fonts(&mut self) {
        if !self.first_frame_drawn && scene_text::cjk_faces_ready().is_none() {
            self.pool.run(
                || {
                    dashboard_base::stamps::span("fonts: find system CJK", scene_text::cjk_faces);
                    Done::LastResortFonts
                },
                |why| panicked("system CJK fonts", why, Done::Held),
            );
        }
    }

    fn saw(&mut self, window: &Window) {
        if self.window != Some(*window) {
            self.window = Some(*window);
            self.redraw = true;
        }
        self.size = window.size;
    }

    pub fn wants_frame(&mut self, input: &FrameInput) -> bool {
        self.held.extend(self.pool.finished());
        self.drain_export_preview_done();
        self.follow_shared_folders();
        let playing = self.app.sample().is_some_and(|sample| sample.playing) || matches!(self.app.playback(), app_state::playback::Playback::Scrubbing { .. });
        if self.watcher.as_ref().is_some_and(crate::watch::Watcher::changed) {
            self.refreshes += 1;
        }
        if let Some(why) = self.watcher.as_ref().and_then(crate::watch::Watcher::failure) {
            self.post(About::Fact(WATCHER.into()), why, Dismissal::ByUser);
        }
        let reasons = [
            (self.refreshes > 0, "folder changed"),
            (input.redraw, "window asked"),
            (!input.events.is_empty(), "input"),
            (!input.app.is_empty(), "app event"),
            (self.redraw, "picture changing"),
            (!self.held.is_empty(), "pool reply"),
            (self.updates.has_pending(), "update or close"),
            (self.dashboard.waiting(), "readings waiting"),
            (playing, "clock playing"),
            (self.time + input.dt >= self.deadline, "deadline"),
        ];
        let because: Vec<&'static str> = reasons.iter().filter(|(on, _)| *on).map(|(_, why)| *why).collect();
        if because.is_empty() {
            return false;
        }
        self.because = because;
        true
    }

    pub fn next_due(&self) -> Option<f64> {
        self.deadline.is_finite().then(|| (self.deadline - self.time).max(0.0))
    }

    fn rest(&mut self, input: FrameInput) {
        self.counts.idle_turns += 1;
        self.time += input.dt;
        self.resting += input.dt;
        if self.resting >= 2.0 {
            self.renderer.release_page_cache();
        }
    }

    fn rested(&mut self) -> AppEvent {
        AppEvent::Tick(std::mem::take(&mut self.resting))
    }

    fn hidden(&mut self, input: FrameInput) {
        let _in = InFrame::enter();
        self.counts.hidden_turns += 1;
        self.renderer.release_page_cache();
        self.time += input.dt;
        self.redraw = true;
        self.deadline = f64::INFINITY;
        let FrameInput { app, events, dt, .. } = input;
        let mut queue: VecDeque<AppEvent> = [self.rested()].into();
        queue.extend(app);
        let hiding = self.visible;
        if hiding {
            self.visible = false;
            queue.push_back(AppEvent::Visible(false));
        }
        queue.push_back(AppEvent::Tick(dt));
        self.drain(queue);
        if hiding {
            self.cancel_pointer();
        }
        self.absorb(events);
        self.replies();
    }

    fn absorb(&mut self, events: Vec<egui::Event>) {
        for event in events {
            self.route(event);
        }
        self.routing.chrome.clear();
    }

    fn cancel_pointer(&mut self) {
        self.drain([AppEvent::Input(InputEvent::PointerCancel { pointer: crate::input::POINTER })].into());
    }

    pub(crate) fn cancel_agent_drag(&mut self) {
        if self.app.input().holder(crate::input::POINTER).is_some() {
            self.route(egui::Event::PointerGone);
            self.redraw = true;
        }
    }

    fn lost_turn(&mut self, input: FrameInput, why: String) -> FrameOutput {
        self.time += input.dt;
        let FrameInput { app, events, dt, .. } = input;
        let mut queue: VecDeque<AppEvent> = [self.rested()].into();
        queue.extend(app);
        queue.push_back(AppEvent::Tick(dt));
        self.drain(queue);
        self.cancel_pointer();
        self.absorb(events);
        self.lose_device(why);
        FrameOutput { exit: self.exit, platform: None }
    }

    pub fn display_rate(&mut self, hz: Option<f64>) {
        self.display_rate = hz;
        viewer_runtime::display_refresh::pace_at(frame_rate(self.app.settings().value(), self.display_rate));
    }

    pub fn system_theme(&mut self, dark: bool) {
        let reduced = crate::style::system_reduced_motion();
        if (self.system_dark, self.system_reduced) != (dark, reduced) {
            (self.system_dark, self.system_reduced) = (dark, reduced);
            self.redraw = true;
        }
    }

    pub fn take_grab(&mut self) -> Option<bool> {
        self.cursor_grab.take()
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn gpu_info(&self) -> wgpu::AdapterInfo {
        self.gpu.map.adapter.get_info()
    }

    pub fn take_gpu_frame_ms(&mut self) -> Option<f64> {
        let device = &self.gpu.map.device;
        let draw_ms = self.gpu_timer.as_mut().and_then(|timer| timer.take(device));
        let map_ms = self.map.take_gpu_ms();
        match (draw_ms, map_ms) {
            (Some(d), Some(m)) => Some(d + m),
            (Some(d), None) => Some(d),
            (None, Some(m)) => Some(m),
            (None, None) => None,
        }
    }

    pub fn mark_device_lost(&self, why: &str) {
        self.gpu.mark_lost(why);
    }

    pub fn take_recycled_gpu(&mut self) -> Option<(Gpu, Option<Vec<u8>>)> {
        let (gpu, cache) = self.gpu_recycle.poll()?;
        if self.map.is_open() {
            self.gpu_recycle.retire(gpu, None, None);
            return None;
        }
        if self.dashboard.patched || self.dashboard.turning() || self.chrome.moving() {
            self.gpu_recycle.park_ready((gpu, cache));
            self.redraw = true;
            return None;
        }
        Some((gpu, cache))
    }

    pub fn wait_recycled_gpu(&mut self) -> Option<(Gpu, Option<Vec<u8>>)> {
        let (gpu, cache) = self.gpu_recycle.wait_open()?;
        if self.map.is_open() {
            self.gpu_recycle.retire(gpu, None, None);
            return None;
        }
        Some((gpu, cache))
    }

    pub fn retire_gpu_async(&mut self, old: Gpu, old_instance: Option<wgpu::Instance>, prev_shared: Option<wgpu::Instance>) {
        self.gpu_recycle.retire(old, old_instance, prev_shared);
    }

    pub fn wait_gpu_retire(&mut self) {
        self.gpu_recycle.wait_retire();
    }

    fn lose_device(&mut self, why: String) {
        self.counts.device_losses += 1;
        self.redraw = true;
        self.last_lost = Some(why.clone());
        self.dashboard.forget();
        self.details.forget();
        self.battles.forget();
        self.games.forget();
        self.leaders.forget();
        self.lent = None;
        self.popout_chrome = None;
        let stopped = self.map.lose_device();
        self.post(About::Fact(DEVICE.into()), format!("The graphics device was lost ({why}); the window was rebuilt."), Dismissal::ByUser);
        if let Some(token) = stopped {
            let place = self.app.map_place().unwrap_or(MapSurface::Page);
            self.drain([AppEvent::Map(place, MapEvent::Stopped { token, why: crate::map::DEVICE_LOST.into() })].into());
        }
    }

    pub fn replace_gpu(&mut self, gpu: Gpu, pipeline_cache_bytes: Option<&[u8]>) -> Result<(Gpu, Option<wgpu::Instance>), String> {
        self.previews.cancel_superseded(&app_state::export::Exporting::Idle, None);
        if let Some(worker) = &self.export_preview_worker {
            worker.clear_sync();
        }
        self.export_shot = None;
        self.export_texture = None;
        self.chrome.replace_device(gpu.device(), gpu.format);
        self.chrome_art.clear();
        self.header_shield.clear();
        self.art.drop_atlas();
        self.frame_scenes.clear();
        self.menu_scene = None;
        self.popout_menu_scene = None;
        self.brand_art = None;
        self.renderer_size = [0, 0];
        let pipeline_cache = if gpu.device().features().contains(wgpu::Features::PIPELINE_CACHE) {
            let adapter_info = gpu.map.adapter.get_info();
            let shader_digest = crate::gpu_startup::shader_digest(&scene_render::SHADER_SOURCES);
            let pipeline_key = crate::gpu_startup::pipeline_cache_key(&adapter_info, gpu.format, shader_digest);
            let cached = pipeline_cache_bytes.and_then(|bytes| crate::gpu_startup::decode_pipeline_cache(bytes, &pipeline_key));
            // SAFETY: wgpu validates or ignores driver cache data via fallback: true, and decode_pipeline_cache verified the adapter, format, and shader digest match.
            Some(unsafe {
                gpu.device().create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                    label: Some("battleplan scene pipeline cache"),
                    data: cached,
                    fallback: true,
                })
            })
        } else {
            None
        };
        self.renderer = Renderer::new_with_cache(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&self.text), pipeline_cache.as_ref()).map_err(|error| unstarted(&error))?;
        self.dashboard.reattach(&mut self.renderer)?;
        self.details.forget();
        self.battles.forget();
        self.games.forget();
        self.leaders.forget();
        self.popout_chrome = None;
        self.overlaying = None;
        self.export_texture = None;
        self.map_still = None;
        self.gpu_timer = crate::headless::draw::GpuFrameTimer::new(gpu.device(), gpu.queue());
        shader_pipeline::artwork::share_device(gpu.device().clone(), gpu.queue().clone());
        let prev_shared = shader_pipeline::gpu::share_instance(gpu.instance().clone());
        let old = std::mem::replace(&mut self.gpu, gpu);
        self.redraw = true;
        self.dress();
        let rerender = match self.app.export().state() {
            app_state::export::Exporting::Configuring { preview: app_state::export::Preview::Whole | app_state::export::Preview::RenderingWhole(_), .. } => Some(ExportEvent::PreviewWhole),
            app_state::export::Exporting::Configuring { preview: app_state::export::Preview::Shown | app_state::export::Preview::Rendering(_), .. } => Some(ExportEvent::Preview),
            _ => None,
        };
        if let Some(event) = rerender {
            self.drain([AppEvent::Export(event)].into());
        }
        Ok((old, prev_shared))
    }

    fn previewed(&self) -> app_state::settings::Settings {
        let mut settings = self.app.settings().value().clone();
        if let app_state::settings::ThemeEditor::Editing { draft, half, .. } = self.app.theme() {
            settings.themes.retain(|theme| theme.id != draft.id);
            settings.themes.push(draft.clone());
            settings.appearance.theme = draft.id.clone();
            settings.appearance.scheme = match half {
                app_state::settings::Half::Dark => app_state::settings::Scheme::Dark,
                app_state::settings::Half::Light => app_state::settings::Scheme::Light,
            };
        } else if let Some(theme) = &self.dev_theme {
            settings.themes.retain(|saved| saved.id != theme.id);
            settings.themes.push(theme.clone());
            settings.appearance.theme = theme.id.clone();
        }
        settings
    }

    fn follow_dev_styles(&mut self) {
        use crate::dev_styles::{NOTICE, News, since};
        let Some(dev) = &self.dev else { return };
        let news: Vec<News> = dev.news().collect();
        let about = || About::Fact(NOTICE.into());
        for news in news {
            match news {
                News::Design { result: Ok(design), saved } => {
                    let stale = design.stale().join(", ");
                    scene_style::live::install(design);
                    if let Ok(grid) = unit_grid() {
                        self.grid = grid;
                        self.app.set_grid(grid);
                    }
                    eprintln!("battleplan: {NOTICE}: restyled from design/*.json {}", since(saved));
                    if stale.is_empty() {
                        self.drain([AppEvent::Notice(NoticeEvent::End(about()))].into());
                    } else {
                        self.post(about(), format!("tokens.json changed in {stale}, which this build holds compiled in, so that part is not shown: {}.", scene_style::live::REBUILD), Dismissal::ByUser);
                    }
                }
                News::Theme { result: Ok(theme), saved } => {
                    self.dev_theme = Some(theme);
                    self.dev_theme_rev = self.dev_theme_rev.wrapping_add(1);
                    eprintln!("battleplan: {NOTICE}: restyled from the theme file {}", since(saved));
                    self.drain([AppEvent::Notice(NoticeEvent::End(about()))].into());
                }
                News::Design { result: Err(why), .. } | News::Theme { result: Err(why), .. } => {
                    eprintln!("battleplan: {NOTICE}: kept the last good styles: {why}");
                    self.post(about(), format!("The last good styles are kept: {why}"), Dismissal::ByUser);
                }
            }
        }
    }

    fn follow_dev_session(&mut self) {
        use crate::dev_session::{Held, Progress, Seen, Step};
        let Some(session) = &mut self.dev_session else { return };
        session.shown();
        let shown = self.app.campaigns().shown();
        let sample = self.app.playback().sample();
        let menu = match self.app.frames() {
            app_state::frame::Frames::Open { placement, popover, .. } => Some((*placement, *popover)),
            _ => None,
        };
        let scroll = self.dashboard.offset() / self.pixels_per_point;
        let held = Held {
            recording: shown.map(|(recording, _)| recording.path.clone()),
            branch: shown.map(|(_, branch)| branch.id),
            hour: sample.map(|sample| sample.hour()),
            playing: sample.is_some_and(|sample| sample.playing),
            location: Some(self.app.location()),
            scroll,
            menu,
            camera: self.app.map().kept().place,
        };
        let progress = session.restoring.as_mut().map(|restoring| {
            let read = |at: usize| self.dashboard.body(at).is_some_and(|body| !matches!(body, widget_core::Body::Loading { .. } | widget_core::Body::Waiting));
            let widgets: Vec<_> = self.dashboard.widgets().iter().map(|widget| widget.placement).collect();
            let ready: Vec<_> = widgets.iter().enumerate().filter(|&(at, _)| read(at)).map(|(_, placement)| *placement).collect();
            let seen = Seen { now: self.time, open: shown.is_some() && sample.is_some(), location: self.app.location(), playing: held.playing, scroll, laid: self.dashboard.bottom > 0.0, widgets: &widgets, ready: &ready, menu };
            restoring.step(&seen)
        });
        match progress {
            Some(Progress::Done) => session.restored(&held, &[]),
            Some(Progress::GaveUp(left)) => session.restored(&held, &left),
            Some(Progress::Doing(steps)) => {
                for step in steps {
                    match step {
                        Step::Play => self.act(AppEvent::Playback(app_state::playback::PlaybackEvent::Play)),
                        Step::ScrollTo(points) => self.chrome.scroll_to(points),
                        Step::Open(placement, popover) => self.act(AppEvent::Frames(app_state::frame::FramesEvent::Open(placement, popover))),
                    }
                }
                self.redraw = true;
                return;
            }
            Some(Progress::Waiting) | None => {}
        }
        if let Some(session) = &mut self.dev_session {
            session.keep(held, self.time);
        }
    }

    fn restyle(&mut self) {
        let key = (self.app.changes(), self.system_dark, self.system_reduced, self.pixels_per_point.to_bits(), self.dev_theme_rev);
        if self.restyle_key == Some(key) {
            return;
        }
        self.restyle_key = Some(key);
        let settings = self.previewed();
        let look = crate::style::Look::of(&settings, (self.system_dark, self.system_reduced), self.pixels_per_point);
        if self.look == look {
            return;
        }
        self.draft_refused = match self.app.theme() {
            app_state::settings::ThemeEditor::Editing { .. } => crate::settings_page::DraftRefused { dark: crate::style::theme(&settings, scene_style::Mode::Dark).err(), light: crate::style::theme(&settings, scene_style::Mode::Light).err() },
            _ => crate::settings_page::DraftRefused::default(),
        };
        let grounds = |theme: &app_state::settings::Theme| (theme.style.backdrop.clone(), theme.style.main.as_ref().map(|main| main.backdrop.clone()));
        if grounds(&self.look.theme) != grounds(&look.theme) {
            let clear = About::Fact(BACKDROP_CLEAR.into());
            let cleared = look.theme.style.backdrop == app_state::settings::Backdrop::Clear || look.theme.style.main.as_ref().is_some_and(|main| main.backdrop == app_state::settings::Backdrop::Clear);
            if cleared {
                self.post(clear, NO_CLEAR_BACKDROP.into(), Dismissal::BySender);
            } else {
                self.drain([AppEvent::Notice(NoticeEvent::End(clear))].into());
            }
            let wanted: Vec<String> = look.theme.images().map(str::to_owned).collect();
            self.backdrop_pixels.retain(|held| wanted.contains(&held.name));
            if wanted.is_empty() {
                self.drain([AppEvent::Notice(NoticeEvent::End(About::Fact(BACKDROP_IMAGE.into())))].into());
            }
            let missing: Vec<String> = wanted.into_iter().filter(|name| !self.backdrop_pixels.iter().any(|held| held.name == *name)).collect();
            for name in missing {
                self.check_backdrop(name);
            }
        }
        let theme = match crate::style::theme(&settings, look.mode) {
            Ok(theme) => {
                self.drain([AppEvent::Notice(NoticeEvent::End(About::Fact(THEME.into())))].into());
                theme
            }
            Err(why) => {
                self.post(About::Fact(THEME.into()), why, Dismissal::ByUser);
                crate::style::built_in(&settings, look.mode)
            }
        };
        let Ok(styled) = crate::style::styled(&theme, self.pixels_per_point) else { return };
        let styled = styled.typed(look.typography);
        if self.look.families != look.families {
            self.chrome.refont(&look.families);
            if let Some(chrome) = &mut self.popout_chrome {
                chrome.refont(&look.families);
            }
            self.text.choose(look.families.clone());
        }
        self.look = look;
        self.tokens = styled.tokens;
        self.styles = styled.styles;
        self.measures = scene_controls::runtime::Measures::of(&self.tokens, &self.styles);
        self.revision = self.revision.wrapping_add(1);
        self.chrome.restyle(&styled.logical, &styled.logical_styles, self.look.reduced);
        if let Some(chrome) = &mut self.popout_chrome {
            chrome.restyle(&styled.logical, &styled.logical_styles, self.look.reduced);
        }
        self.map.restyle(&styled.logical, &styled.logical_styles, self.look.reduced);
        self.dress();
        self.redraw = true;
    }

    fn frame(&mut self, input: FrameInput, target: Option<&wgpu::Texture>) -> FrameOutput {
        self.passes.begin();
        let _in = InFrame::enter();
        let _unheld = self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role)).map(|reader| reader.unheld.enter());
        if target.is_some() {
            self.counts.frames += 1;
        }
        let dt = self.resting + input.dt;
        self.time += input.dt;
        self.renderer.set_clock(self.time);
        self.renderer.set_page_cache_enabled(true);
        engine_heap::collect_periodic();
        self.redraw = false;
        self.deadline = f64::INFINITY;
        self.window_ppp = input.pixels_per_point;
        let room = self.size.map(|side| (side as f32 / input.pixels_per_point).floor() as u32);
        self.drain([AppEvent::Room(room)].into());
        self.pixels_per_point = input.pixels_per_point * zoom(&self.app);
        self.art.rescale(self.pixels_per_point);
        self.follow_dev_styles();
        self.restyle();
        if !self.visible {
            self.visible = true;
            self.drain([AppEvent::Visible(true)].into());
        }
        self.replies();
        if !self.first_frame_drawn && self.held_pool.is_none() {
            self.await_startup_open_and_list();
        }
        crate::native::show_hidden(self.app.settings().value().show_hidden);
        self.follow_rewritten();
        self.dashboard.offer();
        let rested = self.rested();
        self.drain([rested].into());
        self.drain(input.app.into());
        self.routing.typed_key = None;
        self.routing.shortcut_text = None;
        self.routing.copied_key = false;
        let mut coalesced: Vec<egui::Event> = Vec::with_capacity(input.events.len());
        for event in input.events {
            if matches!(event, egui::Event::PointerMoved(_)) && matches!(coalesced.last(), Some(egui::Event::PointerMoved(_))) {
                *coalesced.last_mut().expect("non-empty") = event;
            } else {
                coalesced.push(event);
            }
        }
        for event in coalesced {
            self.route(event);
        }
        if std::mem::take(&mut self.refreshes) > 0 {
            self.watched += 1;
            self.drain([AppEvent::Library(LibraryEvent::Refresh)].into());
        }
        self.drain([AppEvent::Tick(input.dt)].into());
        if !self.first_frame_drawn && self.held_pool.is_none() {
            self.await_startup_header_and_groups();
        }
        if !self.first_frame_drawn && let Some((_, reader)) = self.country_scope() {
            self.install_prewarmed_art(&reader);
        }
        self.passes.end(Pass::Intake);
        let out = dashboard_base::stamps::first_span("first paint: chrome", || self.chrome_pass(dt, input.focused));
        self.passes.end(Pass::Chrome);
        self.follow_resources();
        self.follow_game_settings();
        self.follow_visual_mods(false);
        let sample = self.app.sample();
        let location = self.app.page();
        self.battles_pass(dt);
        let borrow = self.battles.borrow_map();
        if borrow != self.app.map_borrowed() {
            self.drain([AppEvent::MapBorrowed(borrow)].into());
        }
        self.hover_reads_pass();
        self.games_pass();
        self.leaders_pass();
        self.reader_windows_pass();
        let lend = if self.details_shown() { self.battles.lend(self.app.details()) } else { None };
        self.passes.end(Pass::Panes);
        self.keys_pass();
        self.follow_map_tiles();
        let place = self.app.map_place();
        let tile = match place {
            Some(MapSurface::Widget(id)) => self.tile_area(id).map(|area| (id, area)),
            _ => None,
        };
        match (place, lend.as_ref(), tile) {
            (Some(MapSurface::PopOut), _, _) => self.lent = None,
            (_, Some(lend), _) => self.map_pass(sample, input.focused, MapAt::Lend(lend)),
            (Some(MapSurface::Page), None, _) => self.map_pass(sample, input.focused, MapAt::Page),
            (Some(MapSurface::Widget(_)), None, Some((id, area))) => {
                let follows_main = self.tile_follows_main(id);
                let sample = sample.map(|sample| self.tile_sample(id, sample));
                self.map_pass(sample, input.focused, MapAt::Tile { area, follows_main });
            }
            _ => {
                self.lent = None;
                self.map.release_input();
                if self.battles.waiting() {
                    self.map_settle(sample);
                }
            }
        }
        self.passes.end(Pass::Map);
        let analytics = location == Location::Analytics && sample.is_some();
        if analytics && let Some(sample) = sample {
            self.dashboard_pass(&sample, dt);
            if !self.first_frame_drawn && self.held_pool.is_none() && tile.is_none() && lend.is_none() {
                self.follow_map_tiles();
                if let Some(MapSurface::Widget(id)) = self.app.map_place()
                    && let Some(area) = self.tile_area(id)
                {
                    let follows_main = self.tile_follows_main(id);
                    let tile_sample = self.tile_sample(id, sample);
                    let deadline = std::time::Instant::now() + self.answer_wait.unwrap_or(std::time::Duration::from_secs(5));
                    loop {
                        self.map_framed = f64::NEG_INFINITY;
                        self.map_pass(Some(tile_sample), input.focused, MapAt::Tile { area, follows_main });
                        self.follow_map_tiles();
                        let ready = self.map.refused.is_some()
                            || !self.map.is_open()
                            || (!self.map.loading()
                                && matches!(self.map.showing().and_then(|s| s.shown), Some((_, shown_h, false)) if shown_h == tile_sample.hour()))
                            || !matches!(self.app.map_place(), Some(MapSurface::Widget(now)) if now == id)
                            || self.app.map_shows(MapSurface::Widget(id)) != app_state::map::Shows::Live;
                        if ready || std::time::Instant::now() >= deadline {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    self.refresh_dashboard_art(&sample);
                    if self.dashboard.visible() > 0 && !self.first_pictures_pending() {
                        dashboard_base::stamps::first("every visible widget at the hour");
                    }
                }
            }
            if !self.first_frame_drawn && let Some((_, reader)) = self.country_scope() {
                let art_rev = widget_core::ArtAtlas::revision(&self.art);
                self.art_pass(&reader);
                if widget_core::ArtAtlas::revision(&self.art) != art_rev {
                    self.refresh_dashboard_art(&sample);
                }
            }
            if self.dashboard.stats.models > 0 {
                dashboard_base::stamps::first("first model built");
            }
            self.redraw |= self.dashboard.patched || self.dashboard.turning() || self.renderer.waving();
            if sample.playing && self.trace {
                let held = (0..self.dashboard.widgets().len()).filter(|at| matches!(self.dashboard.body(*at), Some(widget_core::Body::Held { .. }))).count();
                self.held_frames.push(u32::try_from(held).unwrap_or(u32::MAX));
            }
            let timed = self.dashboard.timed();
            let now = self.time;
            self.timed_since.retain(|placement, _| timed.contains(placement));
            for placement in timed {
                self.timed_since.entry(placement).or_insert(now);
            }
            let delays = self.measures.frame_states;
            if let Some(next) = self.timed_since.values().flat_map(|since| delays.map(|delay| since + delay)).filter(|at| *at > now).reduce(f64::min) {
                self.due_for("widget timer", next - now);
            }
            if let Some(after) = self.dashboard.due() {
                self.due_for("widget motion", f64::from(after));
            }
            self.passes.end(Pass::Dashboard);
        }
        if !self.analytics_refreshes.is_empty() {
            let idle_for_refresh = self.first_frame_drawn
                && !self.map.loading()
                && !self.map.showing().is_some_and(|s| matches!(s.shown, Some((_, _, true))))
                && !self.first_pictures_pending()
                && self.opening.is_empty()
                && !self.dashboard.turning()
                && matches!(self.app.export().state(), app_state::export::Exporting::Idle)
                && self.live_tables.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
                && self.live_windows.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
                && self.live_walked.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0;
            if idle_for_refresh {
                self.start_next_refresh();
            }
        }
        if self.opening.values().any(|entry| entry.latest.is_some()) || !self.analytics_refreshes.is_empty() {
            self.due_for("updating recording", 0.05);
        }
        if let Some(after) = self.app.leaving().due() {
            self.due_for("closing deadline", after);
        }
        if let app_state::frame::Frames::Undoable { left, .. } = self.app.frames() {
            let to_next = left.fract();
            self.due_for("undo countdown", if to_next > 0.0 { to_next } else { left.min(1.0) });
        }
        self.details_pass(location, dt);
        if let Some(after) = self.games.due() {
            self.due_for("game window tooltip", after.as_secs_f64());
        }
        self.passes.end(Pass::Details);
        dashboard_base::stamps::first_span("first paint: frame scenes", || {
            self.paint_frame(dt);
            if !self.first_frame_drawn && self.held_pool.is_none() && !self.frame_wants.is_empty()
                && let Some((_, reader)) = self.country_scope()
            {
                let art_rev = widget_core::ArtAtlas::revision(&self.art);
                self.art_pass(&reader);
                if widget_core::ArtAtlas::revision(&self.art) != art_rev {
                    self.paint_frame(0.0);
                }
            }
            self.paint_menus();
        });
        self.usage_pass();
        self.dashboard.raise_previews(&mut self.renderer);
        if let Some(target) = target {
            let map_clip = self.map_clip();
            dashboard_base::stamps::first_span("first paint: draw", || self.draw(target, map_clip, analytics));
        }
        self.restyle();
        self.passes.end(Pass::Draw);
        let frame_cpu_ns = self.passes.frame_ns();
        if target.is_some() {
            self.prewarmed.clear();
            self.prewarmed_art = None;
            self.find_last_resort_fonts();
            self.first_frame_drawn = true;
            dashboard_base::stamps::first("first frame drawn");
        }
        self.follow_dev_session();
        let mode = format!("{}/{}", if location == Location::Map { "map" } else { "dashboard" }, if sample.is_some_and(|sample| sample.playing) { "playing" } else { "paused" });
        let entry = self.meter.entry(mode).or_default();
        *entry = (entry.0 + 1, entry.1 + frame_cpu_ns, entry.2.max(frame_cpu_ns));
        let mut out = out;
        if analytics && out.cursor_icon == egui::CursorIcon::Default && self.dashboard.column_resize_cursor() {
            out.cursor_icon = egui::CursorIcon::ResizeHorizontal;
        }
        if matches!(self.app.map_place(), Some(MapSurface::Page | MapSurface::Widget(_))) && out.cursor_icon == egui::CursorIcon::Default {
            out.cursor_icon = self.map_cursor;
        }
        if !self.keep_shared_caches && self.last_trim.elapsed() >= std::time::Duration::from_millis(1000) {
            self.last_trim = std::time::Instant::now();
            engine_heap::return_freed();
            recording::spawn_broadcast_workers(engine_heap::return_freed);
            dashboard_engine::spawn_broadcast_workers(engine_heap::return_freed);
        }
        FrameOutput { exit: self.exit, platform: Some(out) }
    }

    fn due_for(&mut self, why: &'static str, seconds: f64) {
        if self.time + seconds < self.deadline {
            self.due_why = why;
        }
        self.deadline = self.deadline.min(self.time + seconds);
    }

    fn follow_map_still(&mut self) {
        let picking = self.app.location() == Location::Analytics && crate::arrange::editing(&self.app).is_some_and(|(_, panel)| matches!(panel, app_state::pages::Panel::Picker { .. }));
        let opened = picking && !self.picking;
        self.picking = picking;
        if !picking {
            return;
        }
        let campaigns = self.app.campaigns();
        let shown = campaigns.shown_role().and_then(|role| {
            let slot = campaigns.slot(role)?;
            Some((role, slot.shown()?, slot.joins()?))
        });
        let Some((role, (recording, branch), joins)) = shown else {
            self.map_still = None;
            return;
        };
        if !opened && self.map_still.as_ref().is_some_and(|held| {
            let selected = &held.key.selection;
            held.key.role == role && selected.recording == recording.id && selected.revision == recording.revision && selected.branch == branch.id && selected.joins == *joins
        }) {
            return;
        }
        let extent = branch.extent;
        let hour = self.app.sample().map_or(extent.first, |sample| (sample.position.floor() as i32).clamp(extent.first, extent.last));
        let key = MapStillKey {
            role,
            selection: app_state::session::Selection { recording: recording.id.clone(), revision: recording.revision.clone(), branch: branch.id, joins: joins.clone() },
            hour,
            place: self.app.map().kept().place,
            projection_scale: self.app.map().kept().projection_scale,
            options: self.app.map_options(),
            settings: self.map_settings(),
            folders: self.app.folders(),
            style: self.revision,
        };
        if self.map_still.as_ref().is_some_and(|held| held.reusable(&key)) {
            return;
        }
        for reader in self.readers.values() {
            reader.native().release_dashboard();
        }
        let config = app_state::export::ExportConfig { output: app_state::export::Output::Picture, at: f64::from(hour), width: MAP_STILL_SIZE[0], height: MAP_STILL_SIZE[1], date_stamp: false, ..app_state::export::ExportConfig::new(extent) };
        let framed = app_state::export::Framed { reader: app_state::export::ReaderBinding::shown(campaigns), hour, place: key.place, projection_scale: key.projection_scale, map: Box::new(key.options.clone()), ..app_state::export::Framed::default() };
        let job = app_state::export::Job { recording: key.selection.recording.clone(), branch: key.selection.branch, extent, target: app_state::export::Target::Map, config, destination: Some(std::env::temp_dir().join("catalogue-map.png")), framed };
        self.export_jobs += 1;
        let work = video_export::Work { job: self.export_jobs, generation: 1 };
        let (inputs, reader) = match (self.export_inputs(&job), self.export_reader(&job)) {
            (Ok(inputs), Some(reader)) => (inputs, reader),
            (Err(why), _) => {
                self.map_still = Some(MapStillHeld { key, work, shown: crate::add_widgets::MapStill::Failed(why), texture: None });
                return;
            }
            (_, None) => {
                self.map_still = Some(MapStillHeld { key, work, shown: crate::add_widgets::MapStill::Failed(NOT_OPEN.into()), texture: None });
                return;
            }
        };
        let (device, text, art, published) = (crate::export::Device::of(&self.gpu), Arc::clone(&self.text), self.art.loader(), Arc::clone(&self.published));
        self.map_still = Some(MapStillHeld { key, work, shown: crate::add_widgets::MapStill::Drawing, texture: None });
        let previews = self.previews.clone();
        self.pool.run_named(
            "catalogue map".to_owned(),
            move || {
                let result = (|| {
                    let preview = previews.begin()?;
                    let recipe = crate::export::freeze(inputs, &reader)?;
                    let run = crate::export::Run { recipe: &recipe, reader: &reader, device: &device, text, art, published: &published, worker: None, control: &preview.control, work };
                    crate::export::preview(&run, video_export::schedule::frame_plan::PreviewTarget::AxisHour(hour))
                })();
                Done::MapStill { work, result }
            },
            move |why| Done::MapStill { work, result: Err(why) },
        );
    }

    fn chrome_pass(&mut self, dt: f64, focused: bool) -> egui::PlatformOutput {
        let events = std::mem::take(&mut self.routing.chrome);
        self.follow_map_still();
        let (export_preview, export_counts) = self.export_shown();
        let export_encoder = self.export_encoder.clone().flatten();
        let export_summary = self.export_summary.as_ref().and_then(|(_, summary)| summary.clone());
        let encoders = self.encoders_shown();
        let map = (!self.app.map().closed()).then(|| self.app.map().state().clone());
        self.sweep_chrome_art();
        let header = self.header_shown();
        if let Some((role, reader)) = self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role).map(|reader| (role, Arc::clone(reader)))) {
            let key = (role, Arc::as_ptr(&reader) as usize, reader.content_generation());
            if self.presets_loaded != Some(key) {
                if let Some(presets) = reader.cached_idea_presets() {
                    self.presets_loaded = Some(key);
                    self.app.set_recording_presets(presets);
                } else {
                    self.app.set_recording_presets(Vec::new());
                    let editing = crate::arrange::editing(&self.app).is_some();
                    let staying = *self.app.leaving() == app_state::leaving::Leaving::Staying;
                    if staying
                        && self.app.page() == Location::Analytics
                        && self.presets_asked != Some(key)
                        && (editing || (self.first_frame_drawn && !self.first_pictures_pending()))
                        && let Some((_, branch)) = self.app.campaigns().shown()
                    {
                        self.presets_asked = Some(key);
                        let ptr = Arc::as_ptr(&reader) as usize;
                        self.caches_releasing.insert(ptr);
                        let branch_id = branch.id;
                        let reader_bg = Arc::clone(&reader);
                        self.pool.run(
                            move || {
                                let presets = reader_bg.idea_presets(branch_id);
                                Done::IdeaPresets { key, presets }
                            },
                            move |_| Done::IdeaPresets { key, presets: Vec::new() },
                        );
                    }
                }
            }
        } else if self.presets_loaded.take().is_some() {
            self.presets_asked = None;
            self.app.set_recording_presets(Vec::new());
        }
        let playing_analytics = self.app.location() == Location::Analytics
            && (self.app.sample().is_some_and(|sample| sample.playing)
                || matches!(self.app.playback(), app_state::playback::Playback::Scrubbing { .. }));
        if !self.keep_shared_caches
            && *self.app.leaving() == app_state::leaving::Leaving::Staying
            && self.first_frame_drawn
            && !self.first_pictures_pending()
            && self.in_flight() == 0
            && !playing_analytics
        {
            let live_ptrs: std::collections::HashSet<usize> = self.readers.values().map(|r| Arc::as_ptr(r) as usize).collect();
            self.caches_releasing.retain(|ptr| live_ptrs.contains(ptr));
            let pending_release: Vec<(usize, Arc<Reader>)> = self
                .readers
                .values()
                .filter(|r| r.has_content_caches())
                .filter_map(|r| {
                    let ptr = Arc::as_ptr(r) as usize;
                    self.caches_releasing.insert(ptr).then(|| (ptr, Arc::clone(r)))
                })
                .collect();
            let release_art = self.art.take_idle_caches();
            if !pending_release.is_empty() || release_art.is_some() {
                let ptrs: Vec<usize> = pending_release.iter().map(|(ptr, _)| *ptr).collect();
                let failed_ptrs = ptrs.clone();
                self.pool.run(
                    move || {
                        for (_, reader) in pending_release {
                            reader.release_content_caches();
                        }
                        drop(release_art);
                        engine_heap::return_freed();
                        Done::CachesReleased(ptrs)
                    },
                    move |_| Done::CachesReleased(failed_ptrs),
                );
            }
        }
        let feed_counts = match self.app.frames() {
            app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::Settings, .. } => self
                .app
                .pages()
                .placement(*placement)
                .filter(|placed| placed.view.kind == "event-feed")
                .and_then(|placed| {
                    let role = self.app.role_for(placed.reads);
                    let reader = self.readers.get(&role).map(Arc::clone)?;
                    let (_, branch) = self.app.campaigns().slot(role).and_then(app_state::session::Slot::shown)?;
                    if let Some(cached) = reader.cached_feed_kind_counts(branch.id) {
                        return cached.ok().flatten();
                    }
                    let key = (role, Arc::as_ptr(&reader) as usize, branch.id);
                    if self.feed_counts_asked != Some(key) {
                        self.feed_counts_asked = Some(key);
                        let branch_id = branch.id;
                        self.pool.run(
                            move || Done::FeedCounts { key, result: reader.feed_kind_counts(branch_id) },
                            move |why| Done::FeedCounts { key, result: Err(why) },
                        );
                    }
                    None
                }),
            _ => None,
        };
        let on_diagnostics = self.app.location() == Location::Settings(app_state::app::Section::About);
        self.diagnostics_shown &= on_diagnostics;
        let diagnostics = on_diagnostics.then(|| self.diagnostics());
        let (_, arrangement) = self.shown_arrangement();
        let inset = crate::arrange::inset(self.grid);
        let grid_height = arrangement.height;
        self.dashboard.offer_views(match self.app.frames() {
            app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::View, .. } => Some(*placement),
            _ => None,
        });
        self.seen.follow(&self.dashboard, &self.app, self.pixels_per_point, self.measures.header, feed_counts.as_ref(), self.chrome.scrolling());
        let tooltips = self.tooltips();
        let row_choices = self.row_choices();
        let aircraft_flags = self.aircraft_pass(header.as_ref());
        let aircraft_status = self.app.map().feedback().aircraft.as_ref();
        let aircraft_view = self.aircraft.view(aircraft_status, &aircraft_flags);
        let windows = if self.details_shown() {
            let mut windows = self.details.access(self.app.details(), self.pixels_per_point, &self.reader_windows);
            windows.extend(self.battles.access(self.app.details(), self.pixels_per_point));
            windows.extend(self.games.access(self.app.details(), self.pixels_per_point));
            windows.extend(self.leaders.access(self.app.details(), self.pixels_per_point));
            windows
        } else {
            Vec::new()
        };
        let shown = crate::chrome::Shown {
            export: crate::export::dialog::Shown {
                preview: export_preview,
                counts: export_counts,
                encoder: export_encoder.as_deref(),
                summary: export_summary.as_ref(),
                units: self.export_units.as_ref().and_then(|(_, units)| units.as_deref()),
                bands: &self.export_bands,
                need: self.export_need.as_ref().and_then(|probe| probe.need.as_ref()),
                countries: header.as_ref().map_or(&[][..], |header| &header.list[..]),
                thumbs: &self.export_thumb_ids,
            },
            encoders: encoders.as_ref(),
            version: app_update::current_version(),
            grid_height,
            grid_inset: inset,
            semantics: self.seen.frames(),
            app: &self.app,
            map: map.as_ref(),
            map_refused: self.map.refused.as_deref(),
            map_pane_cut: self.map.pane_cut_note().filter(|_| matches!(self.app.map_place(), Some(MapSurface::Page | MapSurface::Widget(_)))),
            map_loading: matches!(crate::popout::busy_over(self.app.map_place(), self.map.loading()), Some(MapSurface::Page | MapSurface::Widget(_))).then(|| crate::map::loading_parts(self.map.loading_parts().unwrap_or_default())),
            page_note: self.page_note(),
            upgrades: self.save_upgrades(),
            map_tile: match self.app.map_place() {
                Some(MapSurface::Widget(id)) => self.dashboard.map_body(id).map(|body| self.points(body)),
                _ => None,
            },
            spots: self.seen.spots(),
            tooltips: &tooltips,
            row_choices: row_choices.as_ref(),
            widget_country_name: &|placement, tag| self.dashboard.country_name(self.app.role_for(placement.reads), placement, tag),
            cells: crate::arrange::editing(&self.app).map(|_| crate::arrange::Grid {
                page: app_state::layout::Room::new(crate::arrange::grid_width(self.central.width(), self.grid), self.grid),
                origin: self.central.min + egui::vec2(inset, -self.dashboard.offset() / self.pixels_per_point),
            }),
            unavailable: &self.unavailable,
            map_still: self.map_still.as_ref().map(|held| &held.shown),
            header: header.as_ref(),
            diagnostics: diagnostics.as_deref(),
            draft_refused: &self.draft_refused,
            detail: self.detail_modal.as_ref(),
            icon_menu: self.icon_menu.as_ref(),
            uses: &self.usage.uses,
            inspected: self.usage.inspected.as_ref(),
            fonts: match &self.installed {
                Installed::Ready(catalogue) => Some(catalogue.families()),
                Installed::Unasked | Installed::Listing => None,
            },
            pointer: self.routing.pointer,
            announcement: self.announcement.as_deref(),
            map_access: self.map.access().filter(|_| matches!(self.app.map_place(), Some(MapSurface::Page | MapSurface::Widget(_)))).map(|(tree, ppp)| crate::access::MapTree { tree, scale: ppp / self.pixels_per_point }),
            map_ring: self.map_ring(self.pixels_per_point),
            details: &windows,
            recording: self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role)).map(|reader| app_base::chrome_host::RecordingMeta {
                reader_id: std::ptr::from_ref(&**reader) as usize,
                recorded_with: reader.recorded_with(),
                unheld: reader.unheld.groups(),
            }),
            map_inputs: crate::map_gear::Inputs { game: &self.game_settings, countries: header.as_ref().map_or(&[][..], |header| &header.list[..]), mods: &self.visual_mods, visual_notes: self.map.visual_mod_notes() },
            aircraft: Some(aircraft_view),
            text: &*self.text,
            brand: self.brand_art,
            maximised: self.maximised,
            full_screen: self.full_screen == Some(FullScreen::Main),
            agent: self.agent.as_deref(),
        };
        let zoom = zoom(&self.app);
        self.drawn_zoom = zoom;
        let out = self.chrome.run(&shown, events, self.size, self.window_ppp, zoom, dt, focused);
        self.central = out.central;
        self.follow_main_ground();
        self.dashboard.scroll((out.scroll * self.pixels_per_point).round(), &mut self.renderer);
        if let Some(delay) = out.repaint {
            self.due_for("chrome repaint", delay);
        } else if !self.chrome.scrolling() && (self.seen.pending_access_sync() || self.chrome.scrolled_this_frame()) {
            self.due_for("scroll access sync", 0.0);
        }
        let mut queue = VecDeque::new();
        let mut lift = None;
        let span = self.chrome.timeline_span();
        if span != self.app.timeline_span() {
            queue.push_back(AppEvent::TimelineSpan(span));
        }
        let focus = self.app.input().focus();
        match out.typing.map(Surface::Text) {
            Some(field) if focus != field => queue.push_back(AppEvent::Input(InputEvent::Focus(field))),
            None if matches!(focus, Surface::Text(_)) => queue.push_back(AppEvent::Input(InputEvent::Focus(Surface::Chrome))),
            _ => {}
        }
        if out.speed_keys != self.app.input().speed_keys() {
            queue.push_back(AppEvent::Input(InputEvent::SpeedKeys(out.speed_keys)));
        }
        if out.typing != self.typing {
            self.typing = out.typing;
            if out.typing == Some(app_state::input::Field::Search) {
                queue.push_back(AppEvent::Library(LibraryEvent::Refresh));
            }
        }
        let nav_before = (self.app.location(), self.app.page(), self.app.pages().shown().clone());
        for act in out.acts {
            match act {
                Act::App(event) => {
                    self.act(*event);
                    self.redraw = true;
                }
                Act::AgentStop => {
                    self.agent_stop = true;
                    self.agent = None;
                }
                Act::RetryMap => self.act(AppEvent::Map(self.app.map_place().unwrap_or(MapSurface::Page), MapEvent::Retry)),
                Act::RetryCountries => {
                    let role = match self.app.frames() {
                        app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::Countries, .. } => self.app.pages().placement(*placement).map(|placed| self.app.role_for(placed.reads)),
                        _ => self.app.campaigns().shown_role(),
                    };
                    if let Some(role) = role {
                        self.countries_failed.remove(&role);
                        if let Some(reader) = self.readers.get(&role) {
                            reader.forget_failed_countries();
                        }
                    }
                    self.act(AppEvent::Library(LibraryEvent::Refresh));
                    self.redraw = true;
                }
                Act::ListFonts => {
                    if matches!(self.installed, Installed::Unasked) {
                        self.installed = Installed::Listing;
                        self.pool.run(|| Done::Fonts(Some(scene_text::Catalogue::system())), |why| panicked("font list", why, Done::Fonts(None)));
                    }
                }
                Act::CopyDiagnostics => {
                    let text = self.diagnostics();
                    self.chrome.context().copy_text(text.clone());
                    self.copied = Some(text);
                }
                Act::CopyText(text) => {
                    self.chrome.context().copy_text(text.clone());
                    self.copied = Some(text);
                }
                Act::RefreshVisualMods => self.follow_visual_mods(true),
                Act::ShowDetail(detail) => {
                    self.detail_modal = Some(detail);
                    self.redraw = true;
                }
                Act::CloseDetail => {
                    self.detail_modal = None;
                    self.redraw = true;
                }
                Act::CloseIconMenu => {
                    self.icon_menu = None;
                    self.redraw = true;
                }
                Act::StaleActivation => {
                    self.announcement = Some(crate::access::STALE.into());
                    self.redraw = true;
                }
                Act::FocusWidget { placement } => queue.push_back(AppEvent::Input(InputEvent::Focus(Surface::Widget(placement)))),
                Act::KeysInto { into, back } => {
                    queue.push_back(AppEvent::Input(InputEvent::Focus(into)));
                    if let Surface::Widget(placement) = into {
                        if back && self.map_tile(placement) {
                            self.map.enter(true);
                        } else {
                            self.widget_tab(placement, back);
                        }
                        self.reveal_widget(placement);
                    }
                    if let Surface::Map(_) = into {
                        self.map.enter(back);
                    }
                    self.redraw = true;
                }
                Act::MapAccess(request) => self.map.input(egui::Event::AccessKitActionRequest(request)),
                Act::FocusDetail { id } => self.act(AppEvent::Details(DetailsEvent::Raise(id))),
                Act::StepDetail { id, key, by } => {
                    if self.battles.hit_of(id, key) == Some(crate::details::battle::Hit::Scrub) {
                        if let Some(held) = self.battles.get_mut(id) {
                            held.focus = Some(crate::details::battle::Hit::Scrub);
                            held.key(if by > 0 { egui::Key::ArrowRight } else { egui::Key::ArrowLeft }, false, false);
                        }
                        self.redraw = true;
                    }
                }
                Act::ActivateDetail { id, key } => {
                    if let Some(hit) = self.battles.hit_of(id, key) {
                        self.press_battle(id, hit);
                    } else if let Some(hit) = self.leaders.hit_of(id, key) {
                        self.press_leader(id, hit);
                    } else if let Some(part) = self.details.part_of(id, key) {
                        self.press_detail(id, part);
                    } else if let Some(hit) = self.games.hit_of(id, key) {
                        self.press_game(id, hit, None, egui::Modifiers::NONE);
                    }
                }
                Act::Aircraft(action) => {
                    if self.aircraft.apply(action) {
                        self.redraw = true;
                    }
                }
                Act::Lifted(lifted) => lift = Some(lifted),
                Act::Window(ask) => self.window_asks.push(ask),
                Act::Announce(text) => {
                    self.announcement = Some(text);
                    self.redraw = true;
                }
                Act::ActivateWidget { placement, key, stamp: _ } => {
                    if let Some(at) = self.dashboard.widgets().iter().position(|widget| widget.placement == placement) {
                        let collected = self.collected();
                        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).withholding(self.withheld_details()).collecting(&collected);
                        let intents = self.dashboard.activate(at, &cx, key);
                        self.redraw = true;
                        self.keep_table();
                        self.intents(Some(at), intents);
                    }
                }
                Act::PickTheme => self.pool.run(|| Done::Chosen { job: crate::io::pick_file(crate::settings_page::IMPORT_THEME, "json").map(|from| app_state::files::Job::ImportTheme { from }) }, |why| panicked("file picker", why, Done::Chosen { job: None })),
                Act::PickImage(use_for) => self.pool.run(
                    move || Done::Chosen { job: crate::io::pick_file(crate::settings_page::STORE_IMAGE, "png").map(|from| app_state::files::Job::StoreImage { from, use_for }) },
                    |why| panicked("file picker", why, Done::Chosen { job: None }),
                ),
                Act::ForgetImage(name) => {
                    let draft = self.app.theme().draft().is_some_and(|draft| draft.images().any(|held| held == name));
                    if !draft && !self.app.settings().value().uses_image(&name) {
                        let data = self.folders.data.clone();
                        self.pool.run(move || Done::Forgotten(crate::theme_file::forget(&data, &name)), |why| Done::Forgotten(Err(why)));
                    }
                }
                Act::PickExport(theme) => {
                    let name = format!("{}.json", theme.name);
                    self.pool.run(move || Done::Chosen { job: crate::io::pick_save(crate::settings_page::EXPORT_THEME, &name).map(|to| app_state::files::Job::ExportTheme { theme, to }) }, |why| panicked("file picker", why, Done::Chosen { job: None }));
                }
                Act::UpdateAndReopen(role) => {
                    use app_state::update::{Offer, Updating};
                    let (Updating::Downloaded { version, offer: Offer::Update }
                        | Updating::InstallFailed { version, offer: Offer::Update, .. }) = self.app.update().state() else { continue };
                    let Some(app_state::session::Campaign::Failed { path, why, .. }) = self.app.campaigns().slot(role).map(app_state::session::Slot::state) else { continue };
                    if why == app_base::chrome_host::NEWER_FORMAT {
                        let request = (version.clone(), path.clone());
                        self.act(AppEvent::Leave(app_state::leaving::Leave::Restart));
                        if matches!(self.app.leaving(), app_state::leaving::Leaving::Asking { .. }) {
                            self.updates.reopen = Some(request);
                        }
                    }
                }
                Act::PickRecording { replace_failed } => {
                    let replace_failed = replace_failed.and_then(|role| Some((role, self.app.campaigns().slot(role)?.path()?.clone())));
                    self.pool.run(
                        move || Done::PickedRecording {
                            path: crate::io::pick_file(crate::chrome::OPEN_RECORDING, replay_files::recording_files::EXTENSION),
                            replace_failed,
                        },
                        |why| panicked("file picker", why, Done::PickedRecording { path: None, replace_failed: None }),
                    );
                }
                #[cfg(windows)]
                Act::OpenRecorder => self.pool.run(|| Done::RecorderPanel(crate::recorder_launch::open_panel()), |why| Done::RecorderPanel(Err(why))),
                Act::PickFolder(folder) => self.pick_folder(folder),
                Act::PickEncoder => self.pool.run(move || Done::EncoderPicked(crate::io::pick_program(crate::settings_page::FFMPEG_PATH)), |why| panicked("file picker", why, Done::EncoderPicked(None))),
                Act::DetectFolders => {
                    let config_dir = self.folders.documents.settings.parent().map(Path::to_path_buf);
                    let explicit_data = self.folders.explicit_data;
                    self.pool.run(
                        move || {
                            let found = if explicit_data {
                                config_dir.as_deref().map(crate::detect::from_content_json).unwrap_or_default()
                            } else {
                                crate::detect::detect_folders(config_dir.as_deref())
                            };
                            Done::Detected(found)
                        },
                        |why| panicked(DETECT, why, Done::Detected(crate::detect::Detected::default())),
                    );
                }
            }
        }
        if lift != self.lift {
            self.lift = lift;
            self.redraw = true;
        }
        let width = crate::arrange::grid_width(out.central.width(), self.grid) as u32;
        queue.push_back(AppEvent::Width(width));
        self.drain(queue);
        self.sync_widget_focus();
        self.sync_widget_open();
        let nav_after = (self.app.location(), self.app.page(), self.app.pages().shown().clone());
        if nav_after != nav_before {
            let aircraft_status = self.app.map().feedback().aircraft.as_ref();
            let aircraft_view = self.aircraft.view(aircraft_status, &aircraft_flags);
            let shown_after = crate::chrome::Shown {
                export: crate::export::dialog::Shown {
                    preview: export_preview,
                    counts: export_counts,
                    encoder: export_encoder.as_deref(),
                    summary: export_summary.as_ref(),
                    units: self.export_units.as_ref().and_then(|(_, units)| units.as_deref()),
                    bands: &self.export_bands,
                    need: self.export_need.as_ref().and_then(|probe| probe.need.as_ref()),
                    countries: header.as_ref().map_or(&[][..], |header| &header.list[..]),
                    thumbs: &self.export_thumb_ids,
                },
                encoders: encoders.as_ref(),
                version: app_update::current_version(),
                grid_height,
                grid_inset: inset,
                semantics: self.seen.frames(),
                app: &self.app,
                map: map.as_ref(),
                map_refused: self.map.refused.as_deref(),
                map_pane_cut: self.map.pane_cut_note().filter(|_| matches!(self.app.map_place(), Some(MapSurface::Page | MapSurface::Widget(_)))),
                map_loading: matches!(crate::popout::busy_over(self.app.map_place(), self.map.loading()), Some(MapSurface::Page | MapSurface::Widget(_))).then(|| crate::map::loading_parts(self.map.loading_parts().unwrap_or_default())),
                page_note: self.page_note(),
                upgrades: self.save_upgrades(),
                map_tile: match self.app.map_place() {
                    Some(MapSurface::Widget(id)) => self.dashboard.map_body(id).map(|body| self.points(body)),
                    _ => None,
                },
                spots: self.seen.spots(),
                tooltips: &tooltips,
                row_choices: row_choices.as_ref(),
                widget_country_name: &|placement, tag| self.dashboard.country_name(self.app.role_for(placement.reads), placement, tag),
                cells: crate::arrange::editing(&self.app).map(|_| crate::arrange::Grid {
                    page: app_state::layout::Room::new(crate::arrange::grid_width(self.central.width(), self.grid), self.grid),
                    origin: self.central.min + egui::vec2(inset, -self.dashboard.offset() / self.pixels_per_point),
                }),
                unavailable: &self.unavailable,
                map_still: self.map_still.as_ref().map(|held| &held.shown),
                header: header.as_ref(),
                diagnostics: diagnostics.as_deref(),
                draft_refused: &self.draft_refused,
                detail: self.detail_modal.as_ref(),
                icon_menu: self.icon_menu.as_ref(),
                uses: &self.usage.uses,
                inspected: self.usage.inspected.as_ref(),
                fonts: match &self.installed {
                    Installed::Ready(catalogue) => Some(catalogue.families()),
                    Installed::Unasked | Installed::Listing => None,
                },
                pointer: self.routing.pointer,
                announcement: self.announcement.as_deref(),
                map_access: self.map.access().filter(|_| matches!(self.app.map_place(), Some(MapSurface::Page | MapSurface::Widget(_)))).map(|(tree, ppp)| crate::access::MapTree { tree, scale: ppp / self.pixels_per_point }),
                map_ring: self.map_ring(self.pixels_per_point),
                details: &windows,
                recording: self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role)).map(|reader| app_base::chrome_host::RecordingMeta {
                    reader_id: std::ptr::from_ref(&**reader) as usize,
                    recorded_with: reader.recorded_with(),
                    unheld: reader.unheld.groups(),
                }),
                map_inputs: crate::map_gear::Inputs { game: &self.game_settings, countries: header.as_ref().map_or(&[][..], |header| &header.list[..]), mods: &self.visual_mods, visual_notes: self.map.visual_mod_notes() },
                aircraft: Some(aircraft_view),
                text: &*self.text,
                brand: self.brand_art,
                maximised: self.maximised,
                full_screen: self.full_screen == Some(FullScreen::Main),
                agent: self.agent.as_deref(),
            };
            let zoom_after = self::zoom(&self.app);
            self.drawn_zoom = zoom_after;
            self.chrome.refresh_layout(&shown_after, self.size, self.window_ppp, zoom_after);
        }
        out.platform
    }

    fn first_pictures_pending(&self) -> bool {
        if self.app.page() != Location::Analytics {
            return false;
        }
        if self.dashboard.shown().is_none() {
            return true;
        }
        let Some(sample) = self.app.sample() else {
            return true;
        };
        let hour = sample.hour();
        crate::measure::census(self, |shown| shown == hour).pending() > 0
    }

    fn install_prewarmed_art(&mut self, reader: &Arc<Reader>) {
        let folders = self.app.folders();
        let set = crate::art::Set { recording: reader.path(), game: folders.game.clone(), user: folders.user };
        let Some(preloaded) = self.prewarmed_art.take().filter(|(warm_set, ..)| *warm_set == set) else {
            if set.game.is_none() || set.user.is_none() {
                let _ = self.art.show(Some(set));
                let queue = self.gpu.queue().clone();
                self.art.register(&mut self.renderer, &queue);
            }
            return;
        };
        if self.art.show(Some(set)).is_some() {
            let token = self.art.token();
            let queue = self.gpu.queue().clone();
            if let Some(why) = self.art.reply(crate::art::Done::Read { token, result: preloaded.1, cpu_ns: preloaded.2 }, &mut self.renderer, &queue) {
                self.post(About::Fact(FLAGS.into()), why, Dismissal::ByUser);
            }
        }
    }

    fn refresh_dashboard_art(&mut self, sample: &playback_clock::Sample) {
        let clock = self.dashboard.clock(sample, frame_rate(self.app.settings().value(), self.display_rate));
        let collected = self.collected();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).withholding(self.withheld_details()).collecting(&collected);
        let pool = dashboard_engine::Pool { text: &*self.text, art: &self.art };
        if let Err(why) = self.dashboard.update(&cx, pool, &clock, 0.0, scene_marks::Fades::NONE, (0.0, 0.0), self.look.reduced, u64::MAX, &mut self.renderer) {
            self.post(About::Fact(DASHBOARD.into()), why, Dismissal::ByUser);
        }
    }

    fn art_pass(&mut self, reader: &Arc<Reader>) {
        let folders = self.app.folders();
        let has_folders = folders.game.is_some() && folders.user.is_some();
        if has_folders && self.art.loader().is_none() && self.prewarmed_art.is_none() && self.first_pictures_pending() {
            let since = match &self.art_held {
                Some((held, since)) if *held == reader.id => *since,
                _ => {
                    self.art_held = Some((reader.id.clone(), self.time));
                    self.time
                }
            };
            let left = ART_HELD_SECONDS - (self.time - since);
            if left > 0.0 {
                self.due_for("art held for first pictures", left);
                return;
            }
        }
        let set = crate::art::Set { recording: reader.path(), game: folders.game.clone(), user: folders.user };
        let preloaded = self.prewarmed_art.take().filter(|(warm_set, ..)| *warm_set == set);
        if let Some(set) = self.art.show(Some(set)) {
            let token = self.art.token();
            if let Some((_, result, cpu_ns)) = preloaded {
                let queue = self.gpu.queue().clone();
                if let Some(why) = self.art.reply(crate::art::Done::Read { token, result, cpu_ns }, &mut self.renderer, &queue) {
                    self.post(About::Fact(FLAGS.into()), why, Dismissal::ByUser);
                }
            } else {
                let (cache, guard, revision, held) = (self.folders.content_cache.clone(), self.guard(), reader.revision(), Arc::clone(reader));
                self.pool.run(move || {
                    let started = platform::meter::thread_cpu_ns();
                    let result = match (&set.game, &set.user, guard.check(&cache).err().or_else(|| crate::revision::follow(&set.recording, &revision).err())) {
                        (_, _, Some(why)) => Err(why),
                        (Some(game), Some(user), None) => Ok(held.native().scoped(|| crate::art::read_native(held.native().recorded(), game, user, &cache))),
                        (None, _, None) => Err(crate::art::NO_GAME_FOLDER.to_owned()),
                        (_, None, None) => Err(crate::art::NO_USER_FOLDER.to_owned()),
                    };
                    Done::Art(crate::art::Done::Read { token, result, cpu_ns: platform::meter::thread_cpu_ns().saturating_sub(started) })
                }, move |why| Done::Art(crate::art::Done::Read { token, result: Err(why), cpu_ns: 0 }));
            }
        }
        if let Some(why) = self.art.trouble().filter(|_| self.art_told != Some(self.art.token())) {
            self.art_told = Some(self.art.token());
            self.post(About::Fact(FLAGS.into()), why, Dismissal::ByUser);
        }
        if !self.first_frame_drawn && self.held_pool.is_none() && self.art.reading() {
            let token = self.art.token();
            let deadline = std::time::Instant::now() + self.answer_wait.unwrap_or(std::time::Duration::from_secs(5));
            while self.art.reading() && self.art.token() == token {
                let Some(done) = self.pool.wait_until(deadline) else { break };
                match done {
                    Done::Art(done) => self.reply(Done::Art(done)),
                    other => self.held.push(other),
                }
            }
        }
        self.load_wanted_art();
    }

    fn load_wanted_art(&mut self) {
        let mut wanted_handles = self.dashboard.wanted_art();
        wanted_handles.extend(self.frame_wants.iter().cloned());
        wanted_handles.extend(self.leaders.wanted_art());
        wanted_handles.extend(self.details.wanted_art());
        wanted_handles.extend(self.battles.wanted_art());
        let wanted = self.art.wanted(wanted_handles);
        let queue = self.gpu.queue().clone();
        self.art.register(&mut self.renderer, &queue);
        let loader = self.art.loader();
        if loader.is_some() || !wanted.is_empty() {
            let token = self.art.token();
            let sync_first = !self.first_frame_drawn && self.held_pool.is_none() && !wanted.is_empty();
            let mut pending: std::collections::HashSet<(Arc<str>, scene_marks::ArtSize)> = if sync_first {
                wanted.iter().map(|(handle, size)| (Arc::clone(handle), *size)).collect()
            } else {
                std::collections::HashSet::new()
            };
            for (handle, size) in wanted {
                let (loader, failed, data, largest) = (loader.clone(), Arc::clone(&handle), self.folders.data.clone(), self.largest_image());
                self.pool.run(move || {
                    let started = platform::meter::thread_cpu_ns();
                    let result = crate::art::load(loader.as_deref(), (&data, largest), &handle, size);
                    Done::Art(crate::art::Done::Loaded { token, handle, size, result, cpu_ns: platform::meter::thread_cpu_ns().saturating_sub(started) })
                }, move |why| Done::Art(crate::art::Done::Loaded { token, handle: failed, size, result: Err(dashboard_base::flags::Unavailable::new(why)), cpu_ns: 0 }));
            }
            if !pending.is_empty() {
                let deadline = std::time::Instant::now() + self.answer_wait.unwrap_or(std::time::Duration::from_secs(5));
                while !pending.is_empty() {
                    let Some(done) = self.pool.wait_until(deadline) else { break };
                    match done {
                        Done::Art(crate::art::Done::Loaded { token: got, handle, size, result, cpu_ns }) => {
                            if got == token {
                                pending.remove(&(Arc::clone(&handle), size));
                            }
                            self.reply(Done::Art(crate::art::Done::Loaded { token: got, handle, size, result, cpu_ns }));
                        }
                        Done::Art(done) => self.reply(Done::Art(done)),
                        other => self.held.push(other),
                    }
                }
            }
        }
    }

    fn diagnostics(&mut self) -> String {
        if !self.diagnostics_shown {
            self.diagnostics_shown = true;
            self.diagnostics_visit += 1;
            let visit = self.diagnostics_visit;
            self.cache = Some(CacheMeasure::Measuring);
            let data = self.folders.data.clone();
            self.pool.run(move || {
                let mut unreadable = Vec::new();
                let bytes = folder_bytes(&data, &mut unreadable);
                Done::CacheSize { visit, result: Ok((bytes, unreadable)) }
            }, move |why| Done::CacheSize { visit, result: Err(why) });
        }
        let settings = self.app.settings().value();
        let recordings: Vec<serde_json::Value> = self.readers.iter().map(|(role, reader)| {
            let branch = self.app.campaigns().slot(*role).and_then(|slot| match slot.state() {
                Campaign::Open { branch, .. } => Some(*branch),
                _ => None,
            });
            serde_json::json!({ "role": role.0, "path": reader.path(), "identity": reader.id.0, "branch": branch })
        }).collect();
        let failures: Vec<String> = self.app.notices().shown().iter().map(|notice| notice.text.clone()).chain(self.dashboard.failed.iter().cloned()).collect();
        let census = self.detail_census();
        let report = serde_json::json!({
            "versions": { "battleplan": app_update::current_version() },
            "folders": { "saved": settings.folders, "session": self.app.session() },
            "recordings": recordings,
            "cache": match &self.cache {
                Some(CacheMeasure::Measured { bytes, unreadable }) => serde_json::json!({ "bytes": bytes, "complete": unreadable.is_empty(), "unreadable": unreadable, "visit": self.diagnostics_visit, "when": "measured on entering this page" }),
                Some(CacheMeasure::Failed(why)) => serde_json::json!({ "failed": why, "visit": self.diagnostics_visit }),
                Some(CacheMeasure::Measuring) | None => serde_json::json!({ "measuring": true }),
            },
            "failures": failures,
            "detailWindows": { "windows": census.windows, "retainedTargets": census.targets, "gpuBytes": census.gpu_bytes, "cpuBytes": census.cpu_bytes },
            "gameKeys": match self.campaign_keybinds.held().or(self.keybinds.as_ref().map(|(_, read)| read)) {
                Some(Ok(read)) => serde_json::json!({ "notices": read.notices }),
                Some(Err(why)) => serde_json::json!({ "notRead": why }),
                None => serde_json::Value::Null,
            },
        });
        serde_json::to_string_pretty(&report).unwrap_or_default()
    }

    fn country_scope(&self) -> Option<(CountryScope, Arc<io::Reader>)> {
        let role = self.app.campaigns().shown_role()?;
        let (_, branch) = self.app.campaigns().shown()?;
        let hour = self.app.sample()?.hour();
        let reader = self.readers.get(&role).map(Arc::clone)?;
        Some((CountryScope::at(role, &reader, branch.id, hour), reader))
    }

    fn groups_source(&self, role: Role) -> Option<(&Arc<io::Reader>, u64)> {
        let reader = self.readers.get(&role)?;
        let (_, branch) = self.app.campaigns().slot(role).and_then(app_state::session::Slot::shown)?;
        Some((reader, branch.id))
    }

    fn ask_groups(&mut self, role: Role) {
        let Some((reader, branch)) = self.groups_source(role).map(|(reader, branch)| (Arc::clone(reader), branch)) else { return };
        if self.groups_of(role).is_some() || !self.groups_asked.insert((role, branch)) {
            return;
        }
        let content_gen = reader.content_generation();
        let (weak, failed) = (Arc::downgrade(&reader), Arc::downgrade(&reader));
        self.pool.run(move || Done::Groups { role, reader: weak, content_gen, branch, result: reader.groups(branch) }, move |why| Done::Groups { role, reader: failed, content_gen, branch, result: Err(why) });
    }

    pub(crate) fn groups_of(&self, role: Role) -> Option<&crate::groups::Held> {
        let (reader, branch) = self.groups_source(role)?;
        self.groups.get(&role).filter(|(held, at, _)| held.ptr_eq(&Arc::downgrade(reader)) && *at == branch).map(|(_, _, groups)| groups)
    }

    fn group_hour(&self, reads: app_state::layout::Reads, time: app_state::layout::TimeMode) -> Option<i32> {
        let (branch, now) = self.app.read_by(reads)?;
        let sampled = now.or_else(|| self.app.sample().map(|sample| sample.hour()))?;
        Some(crate::groups::shown_hour(time, sampled, branch.extent))
    }

    pub(crate) fn dashboard_area(&self) -> scene_marks::Rect {
        pixels(self.central, self.pixels_per_point)
    }

    pub(crate) fn countries_shown(&self) -> Option<(&(CountryScope, Arc<[crate::header::Country]>), i32)> {
        let (scope, _) = self.country_scope()?;
        read_for(self.countries.get(&scope.role), &scope).map(|stored| (stored, scope.hour))
    }

    pub(crate) fn needs_countries_table(&self) -> bool {
        let Some(role) = self.app.campaigns().shown_role() else { return false };
        if !matches!(self.app.followed(role), app_state::country::Followed::Player) {
            return false;
        }
        let Some((_, branch)) = self.app.campaigns().shown() else { return false };
        if branch.player_slot.is_none() {
            return false;
        }
        self.readers.get(&role).is_some_and(|reader| reader.cached_countries(branch.id).is_none())
    }

    pub(crate) fn player_country_at(&self, hour: i32) -> Option<String> {
        let role = self.app.campaigns().shown_role()?;
        match self.app.followed(role) {
            app_state::country::Followed::Country { tag, .. } | app_state::country::Followed::Gone { tag, .. } => Some(tag.to_owned()),
            app_state::country::Followed::Player => {
                let (_, branch) = self.app.campaigns().shown()?;
                let slot = branch.player_slot?;
                let reader = self.readers.get(&role)?;
                let countries = reader.cached_countries(branch.id)?;
                countries.table.ok()?.held_tag(slot, hour).map(str::to_owned)
            }
        }
    }

    fn await_startup_open_and_list(&mut self) {
        let wait_list = self.opening.is_empty() && self.app.campaigns().shown().is_none() && self.startup_listing;
        if self.opening.is_empty() && !wait_list {
            return;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !self.opening.is_empty() || (self.app.campaigns().shown().is_none() && self.startup_listing) {
            let Some(done) = self.pool.wait_until(deadline) else { break };
            match done {
                done @ (Done::Opened { .. } | Done::Listed { .. }) => self.reply(done),
                other => self.held.push(other),
            }
        }
        self.replies();
    }

    fn ask_countries(&mut self, scope: CountryScope, reader: Arc<io::Reader>, picker: bool) {
        if self.countries_asked.contains_key(&scope.role) || self.countries_failed.get(&scope.role).is_some_and(|(at, _)| *at == scope) {
            return;
        }
        self.countries_asked.insert(scope.role, scope.clone());
        self.countries_requests += 1;
        let (branch, hour) = (scope.branch, scope.hour);
        let failed = scope.clone();
        self.pool.run(
            move || Done::Countries { result: reader.countries(branch).map(|countries| (countries.at(hour).into(), countries.valid_range(hour))), scope, picker },
            move |why| Done::Countries { scope: failed, picker, result: Err(why) },
        );
    }

    fn await_startup_header_and_groups(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        if self.countries_shown().is_none()
            && let Some((scope, reader)) = self.country_scope()
        {
            self.ask_countries(scope, reader, false);
        }
        let wanted_groups: Vec<Role> = if self.app.page() == Location::Analytics {
            let catalogue = self.app.pages().catalogue();
            self.app
                .pages()
                .placements()
                .iter()
                .filter(|placement| crate::groups::wants(catalogue, placement))
                .map(|placement| self.app.role_for(placement.reads))
                .collect()
        } else {
            Vec::new()
        };
        let mut waiting_groups = false;
        for role in &wanted_groups {
            if self.groups_of(*role).is_none() {
                self.ask_groups(*role);
                if self.groups_of(*role).is_none() && self.groups_source(*role).is_some() {
                    waiting_groups = true;
                }
            }
        }
        if self.countries_asked.is_empty() && !waiting_groups && !self.app.header_resolving() {
            return;
        }
        while !self.countries_asked.is_empty()
            || (waiting_groups && wanted_groups.iter().any(|role| self.groups_of(*role).is_none() && self.groups_source(*role).is_some()))
            || self.app.header_resolving()
        {
            let Some(done) = self.pool.wait_until(deadline) else { break };
            match done {
                done @ (Done::Countries { .. } | Done::Groups { .. } | Done::Header { .. }) => self.reply(done),
                other => self.held.push(other),
            }
        }
        self.replies();
    }

    fn header_shown(&mut self) -> Option<crate::chrome::HeaderShown> {
        let Some((scope, reader)) = self.country_scope() else {
            self.load_wanted_art();
            return None;
        };
        self.art_pass(&reader);
        let (role, hour) = (scope.role, scope.hour);
        let failed_here = self.countries_failed.get(&role).filter(|(at, _)| *at == scope).map(|(_, why)| why.clone());
        let covered = if let Some((at, _)) = self.countries.get_mut(&role).filter(|(at, _)| at.covers(&scope)) {
            at.hour = hour;
            true
        } else {
            false
        };
        if !covered {
            self.ask_countries(scope, reader, false);
        }
        let read = self.countries_shown().map(|((_, list), _)| Arc::clone(list));
        let choosing = self.app.header_choosing(role);
        let pending = (read.is_none() && failed_here.is_none()) || choosing;
        let list = read.unwrap_or_else(|| Arc::from([]));
        let followed = if choosing {
            self.app.header(role).map_or(app_state::country::Followed::Player, app_state::country::Header::asked)
        } else {
            self.app.followed(role)
        };
        let gone = matches!(followed, app_state::country::Followed::Gone { .. });
        let chosen = chosen_country(followed, &list).or_else(|| {
            let slot = self.app.campaigns().shown()?.1.player_slot?;
            list.iter().find(|country| country.slot == slot).cloned()
        });
        let shown_art = chosen.as_ref().filter(|_| !pending).map(|country| country.art.clone());
        let c = self.chrome.chrome_style();
        let header_size = crate::components::pixels(self.chrome.header_flag_size(), self.pixels_per_point);
        let campaign_size = crate::components::pixels(egui::vec2(c.campaign_flag_width, c.campaign_flag_height), self.pixels_per_point);
        let mut shield = match &shown_art {
            Some(Some(art)) => self.header_shield(art, header_size),
            None if pending => None,
            None | Some(None) => {
                self.header_shield.clear();
                None
            }
        };
        let mut flag = match &shown_art {
            None => None,
            Some(Some(art)) => self.chrome_texture(art, header_size),
            Some(None) if self.art.loader().is_none() => self.art.trouble().map(Err),
            Some(None) => Some(Err(crate::header::NO_FLAG.to_owned())),
        };
        let chosen_flag = self.app.campaigns().shown().and_then(|(recording, _)| self.app.edits().flag(&recording.id)).map(str::to_owned);
        let campaign_art = chosen_flag.and_then(|tag| list.iter().find(|country| country.tag == tag).and_then(|country| country.art.clone()));
        let mut campaign_flag = campaign_art.as_ref().and_then(|art| self.chrome_texture(art, campaign_size)).and_then(Result::ok);
        if !self.first_frame_drawn && self.held_pool.is_none() && self.art.loader().is_some() {
            let token = self.art.token();
            let waiting_chrome = |shell: &Self| {
                let shield_pending = matches!(&shown_art, Some(Some(_))) && shell.header_shield.pending();
                let flag_pending = matches!(&shown_art, Some(Some(art)) if shell.chrome_art.get(&(token, Arc::clone(art), header_size)).is_some_and(|held| held.shown.is_none()));
                let campaign_pending = campaign_art.as_ref().is_some_and(|art| shell.chrome_art.get(&(token, Arc::clone(art), campaign_size)).is_some_and(|held| held.shown.is_none()));
                shield_pending || flag_pending || campaign_pending
            };
            if waiting_chrome(self) {
                let deadline = std::time::Instant::now() + self.answer_wait.unwrap_or(std::time::Duration::from_secs(5));
                while waiting_chrome(self) {
                    let Some(done) = self.pool.wait_until(deadline) else { break };
                    match done {
                        done @ (Done::HeaderShield { .. } | Done::ChromeArt { .. }) => self.reply(done),
                        other => self.held.push(other),
                    }
                }
                if matches!(&shown_art, Some(Some(_))) {
                    shield = self.header_shield.shown();
                }
                if let Some(Some(art)) = &shown_art {
                    flag = self.chrome_texture(art, header_size);
                }
                campaign_flag = campaign_art.as_ref().and_then(|art| self.chrome_texture(art, campaign_size)).and_then(Result::ok);
            }
        }
        Some(crate::chrome::HeaderShown { role, chosen, gone, pending, error: failed_here, flag, campaign_flag, shield, list })
    }

    fn header_shield(&mut self, art: &Arc<str>, size: scene_marks::ArtSize) -> Option<crate::shield_flag::Shield> {
        let source = self.art.token();
        if self.header_shield.want(source, art, size) {
            match self.art.loader() {
                Some(loader) => {
                    let (art, failed) = (Arc::clone(art), Arc::clone(art));
                    self.pool.run(move || Done::HeaderShield { source, size, result: loader.shield(&art).map(|image| crate::shield_flag::fit(image, size)).map_err(|unavailable| unavailable.reason), art }, move |why| Done::HeaderShield { source, art: failed, size, result: Err(why) });
                }
                None if self.art.without_folders() => {
                    if let Some(why) = self.art.trouble() {
                        self.header_shield_done(source, Arc::clone(art), size, Err(why));
                    }
                }
                None => self.header_shield.clear(),
            }
        }
        self.header_shield.shown()
    }

    fn header_shield_done(&mut self, source: u64, art: Arc<str>, size: scene_marks::ArtSize, result: Result<dashboard_base::flags::Image, String>) {
        if let Some(why) = self.header_shield.finish(self.chrome.context(), source, &art, size, result) {
            *self.art.reasons.entry(why).or_default() += 1;
        }
        self.redraw = true;
    }

    fn sweep_chrome_art(&mut self) {
        let (source, frame) = (self.art.token(), self.counts.frames);
        self.chrome_art.retain(|(from, ..), held| *from == source && held.used.saturating_add(CHROME_ART_FRAMES) >= frame);
    }

    fn chrome_texture(&mut self, art: &Arc<str>, size: scene_marks::ArtSize) -> Option<Result<egui::TextureId, String>> {
        let (source, frame) = (self.art.token(), self.counts.frames);
        let key = (source, Arc::clone(art), size);
        if let Some(held) = self.chrome_art.get_mut(&key) {
            held.used = frame;
            return held.shown.as_ref().map(|result| result.as_ref().map(egui::TextureHandle::id).map_err(Clone::clone));
        }
        let Some(loader) = self.art.loader() else { return self.art.trouble().map(Err) };
        self.chrome_art.insert(key, ChromeArt { shown: None, used: frame });
        let (art, failed) = (Arc::clone(art), Arc::clone(art));
        self.pool.run(move || Done::ChromeArt { source, size, result: crate::art::dispatch(&*loader, &art, size).map_err(|unavailable| unavailable.reason), art }, move |why| Done::ChromeArt { source, art: failed, size, result: Err(why) });
        None
    }

    fn widget_countries(&mut self, role: Role, hour: i32) -> app_base::ui_types::CountryChoices {
        use app_base::ui_types::CountryChoices;

        let Some((_, branch)) = self.app.campaigns().slot(role).and_then(app_state::session::Slot::shown) else { return CountryChoices::default() };
        let Some(reader) = self.readers.get(&role) else { return CountryChoices::default() };
        let scope = CountryScope::at(role, reader, branch.id, hour);
        if let Some((_, list)) = self.countries.get(&role).into_iter().chain(&self.picker_countries).find(|(at, _)| at.covers(&scope)) {
            let selected = self.app.header(role).and_then(|header| header.asked().selection()).map(|(_, slot)| slot).or(branch.player_slot);
            let shown = selected.and_then(|slot| list.iter().find(|country| country.slot == slot)).map(|country| country.tag.clone());
            return CountryChoices { list: Arc::clone(list), shown, ..CountryChoices::default() };
        }
        let error = self.countries_failed.get(&role).filter(|(at, _)| *at == scope).map(|(_, why)| why.clone());
        self.ask_countries(scope, Arc::clone(reader), true);
        CountryChoices { pending: error.is_none(), error, ..CountryChoices::default() }
    }

    fn row_choices(&mut self) -> Option<crate::arrange::RowChoices> {
        let app_state::frame::Frames::Open { placement, popover, .. } = self.app.frames() else {
            self.choice_rows.clear();
            self.picker_countries = None;
            return None;
        };
        let picking = *popover == app_state::frame::Popover::Countries;
        let placement = *placement;
        self.choice_rows.retain(|(at, _), _| *at == placement);
        let view = self.app.pages().placement(placement).and_then(|placed| crate::catalogue::find(&placed.view))?;
        let given = self.dashboard.shown().and_then(|content| content.effective_options.get(&placement)).cloned().or_else(|| self.app.pages().placement(placement).map(|placed| placed.options.clone())).unwrap_or_default();
        let read = crate::catalogue::options(view, &given).ok();
        let mut options = BTreeMap::new();
        let mut within = BTreeMap::new();
        for spec in view.options {
            let Some(choices) = spec.kind.choices() else { continue };
            let listed = match self.dashboard.side(placement, choices.dataset) {
                Some(views::Side::Read(state)) => match state.missing.as_deref().map(str::to_owned) {
                    Some(why) => Err(why),
                    None => {
                        if let Some(scoped) = read.as_ref().and_then(|read| views::common::scope(read, choices.choose).ok()).and_then(|scope| views::choices::within(choices, &state, &scope)) {
                            within.insert(spec.name.to_owned(), scoped);
                        }
                        let held = self.choice_rows.get(&(placement, spec.name)).filter(|(held, _)| Arc::ptr_eq(held, &state)).map(|(_, listed)| Arc::clone(listed));
                        let listed = held.unwrap_or_else(|| views::choices::listed(choices, &state).into());
                        self.choice_rows.insert((placement, spec.name), (state, Arc::clone(&listed)));
                        Ok(listed)
                    }
                },
                Some(views::Side::Without(why)) => Err(why.to_string()),
                None => continue,
            };
            options.insert(spec.name.to_owned(), listed);
        }
        let placed = self.app.pages().placement(placement)?;
        let role = self.app.role_for(placed.reads);
        let groups = self.groups_of(role).cloned();
        let hour = self.group_hour(placed.reads, placed.time).unwrap_or(0);
        let countries = picking.then(|| self.widget_countries(role, hour));
        Some(crate::arrange::RowChoices { placement, options, groups, countries, hour, within })
    }

    fn pick_folder(&mut self, folder: crate::settings_page::Folder) {
        let start = folder.get(self.app.settings().value()).cloned();
        self.pool.run(move || {
            let game = folder == crate::settings_page::Folder::Game;
            let title = if game { dashboard_core::config::MISSING_GAME } else { folder.label() };
            let path = crate::io::pick_folder(title, start.as_deref());
            if game && path.as_deref().is_some_and(|path| !crate::detect::game_installed(path)) {
                return Done::InvalidGame;
            }
            Done::Picked { folder, path }
        }, move |why| panicked("folder picker", why, Done::Picked { folder, path: None }));
    }

    fn act(&mut self, event: AppEvent) {
        if matches!(event, AppEvent::Leave(_) | AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)) {
            self.updates.reopen = None;
        }
        if self.trace
            && let AppEvent::Pages(pages) = &event
        {
            self.paged.push(format!("{pages:?}"));
        }
        let mut queue = VecDeque::new();
        match self.app.step(event) {
            Outcome::Applied(effects) => {
                self.redraw = true;
                for effect in effects {
                    self.execute(effect, &mut queue);
                }
            }
            Outcome::Refused(refusal) => {
                self.redraw = true;
                self.post(About::Fact(REFUSED.into()), refusal.0, Dismissal::ByUser);
            }
            Outcome::Ignored(_) => {}
        }
        self.drain(queue);
    }

    pub(crate) fn points(&self, rect: scene_marks::Rect) -> egui::Rect {
        let ppp = self.pixels_per_point;
        egui::Rect::from_min_max(egui::pos2(rect.x0 / ppp, rect.y0 / ppp), egui::pos2(rect.x1 / ppp, rect.y1 / ppp))
    }

    pub(crate) fn hover_lines(&self) -> Option<(widget_core::Tooltip, Vec<(String, String)>)> {
        let (tip, ..) = self.tooltips().into_iter().next()?;
        let lines = self.chrome.card_printed(&tip);
        Some((tip, lines))
    }

    fn tooltips(&self) -> Vec<(widget_core::Tooltip, egui::Rect, egui::Rect)> {
        self.dashboard
            .tooltips()
            .into_iter()
            .map(|(at, mut tip)| {
                if let Some((placement, key)) = &self.naval_hover_key
                    && self.dashboard.widgets().get(at).is_some_and(|w| w.placement == *placement)
                    && let Some(read) = self.naval_hover.get(key)
                {
                    tip.rows.extend(crate::details::naval_battle::hover_tooltip_rows(read, key.hours.0));
                }
                let anchor = self.points(self.dashboard.scrolled(tip.anchor));
                let within = self.dashboard.widgets().get(at).map_or(anchor, |w| self.points(self.dashboard.scrolled(w.rect)));
                (tip, anchor, within)
            })
            .collect()
    }

    fn shown_arrangement(&mut self) -> (u64, Arc<app_state::layout::Arrangement>) {
        let width = crate::arrange::grid_width(self.central.width(), self.grid) as u32;
        let key = (self.app.changes(), width, self.lift);
        if let Some((changes, w, held_lift, version, cached)) = &self.arrangement_cache
            && (*changes, *w, *held_lift) == key
        {
            return (*version, Arc::clone(cached));
        }
        let previewed = self.lift.as_ref().and_then(|lift| self.app.pages().arranged_with(lift.placement, lift.cell));
        let built = Arc::new(previewed.map_or_else(|| self.app.arrangement(), |placements| self.app.arranged(&placements)));
        self.arrangement_version = self.arrangement_version.wrapping_add(1);
        let version = self.arrangement_version;
        self.arrangement_cache = Some((key.0, key.1, key.2, version, Arc::clone(&built)));
        (version, built)
    }

    fn map_folders(&self) -> crate::map::Folders {
        let folders = self.app.folders();
        crate::map::Folders { game: folders.game, user: folders.user }
    }

    fn follow_library(&mut self) {
        let folder = match self.app.library().state() {
            app_state::library::Listing::NoFolder => None,
            app_state::library::Listing::Reading { folder, .. } | app_state::library::Listing::Listed { folder, .. } | app_state::library::Listing::Failed { folder, .. } => Some(folder.clone()),
        };
        if self.watcher.as_ref().is_some_and(crate::watch::Watcher::lost) && let Some(lost) = self.watcher.take() {
            self.post(About::Fact(WATCHER.into()), crate::watch::ROOT_GONE.into(), Dismissal::BySender);
            self.watch_failed = Some(lost.folder.clone());
            self.watching = None;
            self.retire(lost);
        }
        if folder == self.watching || folder.is_some() && folder == self.watch_failed {
            return;
        }
        if let Some(old) = self.watcher.take() {
            self.retire(old);
        }
        self.watching = folder.clone();
        if let Some(folder) = folder {
            let wake = Arc::clone(&self.wake);
            let failed = folder.clone();
            self.pool.run(move || Done::Watching { result: if folder.is_dir() { crate::watch::watch(&folder, wake).map(Some) } else { Ok(None) }, folder }, move |why| Done::Watching { result: Err(why), folder: failed });
        }
    }

    fn follow_visual_mods(&mut self, refresh: bool) {
        let shown = matches!(self.app.location(), Location::Map | Location::Settings(app_state::app::Section::Map(_))) || self.app.page() == Location::Map;
        let folders = self.app.folders();
        let (Some(game), Some(user)) = (folders.game, folders.user) else { return };
        let folders = crate::map_mods::Folders { game, user };
        if !refresh && !(shown && self.visual_mods.wants(&folders)) {
            return;
        }
        self.mods_asked += 1;
        let asked = self.mods_asked;
        self.visual_mods.ask(folders.clone(), asked);
        let cache = self.folders.content_cache.clone();
        let failed = folders.clone();
        self.pool.run(
            move || {
                let options = content_reader_layers::ResolveOptions { game_dir: folders.game.clone(), user_dir: folders.user.clone(), cache_dir: cache };
                let result = content_reader_layers::content::visual::installed(&options, &std::sync::atomic::AtomicBool::new(false)).map_err(|error| error.to_string());
                Done::VisualMods { folders, asked, result }
            },
            move |why| Done::VisualMods { folders: failed, asked, result: Err(why) },
        );
    }

    fn follow_game_settings(&mut self) {
        let folders = self.app.folders();
        let Some(user) = folders.user else { return };
        let asked = (user, folders.game);
        if self.game_settings.read.as_ref() == Some(&asked) || self.game_asked.as_ref() == Some(&asked) {
            return;
        }
        self.game_asked = Some(asked.clone());
        let failed = asked.clone();
        self.pool.run(
            move || {
                let (user, game) = (&asked.0, asked.1.as_deref());
                let result = dashboard_core::map_settings::read_installed(user, game).map_err(|error| error.to_string());
                Done::GameSettings { map_scale: viewer::embed::game_map_scale(user, game), result, asked }
            },
            move |why| Done::GameSettings { asked: failed, result: Err(why.clone()), map_scale: (1.0, Some(why)) },
        );
    }

    pub(crate) fn map_settings(&self) -> dashboard_core::protocol::ResolvedMapSettings {
        crate::map_settings::resolve(&self.game_settings.game, &self.app.settings().value().map.choices)
    }

    pub fn vsync(&self) -> bool {
        self.app.settings().value().map.vsync
    }

    pub(crate) fn map_host(&self) -> crate::map::Host {
        let map = &self.app.settings().value().map;
        crate::map::Host { muted: map.muted, diagnostics: map.diagnostics }
    }

    fn follow_resources(&mut self) {
        self.follow_library();
        if self.app.location() != Location::Analytics {
            self.tab_prewarm.cancel();
        }
        if self.app.campaigns().shown().is_none() {
            self.tab_prewarm.reset(None);
            self.dashboard.clear(&mut self.renderer);
        } else if self.app.page() == Location::Map && self.dashboard.shown().is_some() {
            self.tab_prewarm.reset(None);
            self.dashboard.clear(&mut self.renderer);
            for reader in self.readers.values() {
                reader.native().release_dashboard();
            }
        }
    }

    fn aircraft_pass(&mut self, header: Option<&crate::chrome::HeaderShown>) -> BTreeMap<String, Result<egui::TextureId, String>> {
        let in_fly_map = self.app.page() == Location::Map
            && matches!(self.app.map_place(), Some(MapSurface::Page | MapSurface::PopOut))
            && matches!(self.app.map().state(), app_state::map::MapView::Ready { camera, .. } if camera.mode == app_state::map::CameraMode::Fly);
        if !in_fly_map {
            self.aircraft.close();
        }
        let scope = self.app.campaigns().shown_role().and_then(|role| {
            let slot = self.app.campaigns().slot(role)?;
            let selection = slot.selection()?;
            let folders = self.app.folders();
            Some(crate::details::aircraft::Scope {
                role,
                recording: selection.recording,
                revision: selection.revision,
                joins: selection.joins,
                game: folders.game,
                user: folders.user,
            })
        });
        self.aircraft.sync_scope(scope);
        if let Some(job) = self.aircraft.next_job() {
            match (self.readers.get(&job.scope.role).map(Arc::clone), job.scope.game.clone(), job.scope.user.clone()) {
                (Some(reader), Some(game), Some(user)) => {
                    let held = Arc::clone(&reader);
                    let cache_dir = self.folders.content_cache.clone();
                    let guard = self.guard();
                    let job_id = job.job_id;
                    let scope = job.scope.clone();
                    let failed_scope = job.scope;
                    let cancel = job.cancel;
                    let cached_recording = job.cached_recording;
                    let include_installed = job.include_installed;
                    self.pool.run(
                        move || {
                            let outcome = guard.check(&cache_dir).and_then(|()| app_base::aircraft_state::load_picker_catalogue(held.native().recorded(), &scope.revision, &game, &user, &cache_dir, cached_recording, include_installed, &cancel));
                            Done::Aircraft(crate::details::aircraft::JobResult { job_id, scope, outcome })
                        },
                        move |why| Done::Aircraft(crate::details::aircraft::JobResult { job_id, scope: failed_scope, outcome: Err(why) }),
                    );
                }
                _ => {
                    self.aircraft.finish(crate::details::aircraft::JobResult {
                        job_id: job.job_id,
                        scope: job.scope,
                        outcome: Err("The campaign reader isn’t ready yet.".to_owned()),
                    });
                }
            }
        }
        let mut flags = BTreeMap::new();
        let c = self.chrome.chrome_style();
        let size = crate::components::pixels(egui::vec2(c.aircraft_flag_width, c.aircraft_flag_height), self.pixels_per_point);
        for tag in self.aircraft.visible_country_tags() {
            let handle = header
                .and_then(|header| header.list.iter().find(|country| country.tag == tag).and_then(|country| country.art.clone()))
                .unwrap_or_else(|| app_base::aircraft_state::fallback_flag_handle(&tag));
            if let Some(shown) = self.chrome_texture(&handle, size) {
                flags.insert(tag, shown);
            }
        }
        flags
    }

    fn chrome_covered(&self) -> bool {
        self.app.frames().about().is_some()
            || self.detail_modal.is_some()
            || self.icon_menu.is_some()
            || self.app.prompt().is_some()
            || egui::Popup::is_any_open(self.chrome.context())
            || self.chrome.any_popover_open()
            || self.aircraft.is_open()
    }

    fn map_settle(&mut self, sample: Option<playback_clock::Sample>) {
        let map_ppp = self.window_ppp;
        self.map.interface_scale(self.app.settings().value().map.map_scale.map(|scale| f32::from(scale) / 100.0));
        let scrubbing = matches!(self.app.playback(), app_state::playback::Playback::Scrubbing { .. });
        let frame = self.map.frame_at(embed::View { area: embed::Area { x: 0, y: 0, width: 1, height: 1 }, pixels_per_point: map_ppp, focused: false, sample, scrubbing, apart: false, reveal: 0.0, corner: 0.0, text: 1.0 }, self.time);
        if let Some(delay) = frame.repaint {
            self.due_for("map loading for a battle", delay.as_secs_f64());
        }
        if let Some((token, why)) = frame.failed {
            self.drain([AppEvent::Map(MapSurface::Page, MapEvent::Stopped { token, why })].into());
        }
    }

    fn battle_map_options(&self) -> dashboard_core::protocol::MapOptions {
        let (country, country_slot) = self.app.map_observer();
        dashboard_core::protocol::MapOptions { country: country.map(str::to_owned), country_slot, fog: false, picker_hidden: true, ..Default::default() }
    }

    fn keys_pass(&mut self) {
        let folders = self.app.folders();
        let wanted = (folders.game, folders.user, self.app.location() == Location::Settings(app_state::app::Section::KeyBindings));
        let campaign = self.app.campaigns().shown().map(|(recording, _)| recording.id.0.as_str());
        let map_sig = self.map.keys_signature();
        let overrides = &self.app.settings().value().keys;
        let keymap = self.app.keymap();
        if let Some((held_wanted, held_campaign, held_sig, held_overrides, held_keymap)) = &self.keys_cached
            && *held_wanted == wanted
            && held_campaign.as_deref() == campaign
            && *held_sig == map_sig
            && held_overrides == overrides
            && held_keymap == keymap
        {
            return;
        }
        let campaign_owned = campaign.map(str::to_owned);
        let overrides_owned = overrides.clone();
        if self.keybinds.as_ref().is_none_or(|(held, _)| *held != wanted) {
            let read = crate::input::read_keybinds(wanted.0.as_deref(), wanted.1.as_deref());
            self.keybinds = Some((wanted.clone(), read));
        }
        let Some((_, installed)) = &self.keybinds else { return };
        let read = self.map.game_buttons();
        let buttons = self.game_buttons.follow(campaign_owned.as_deref(), read);
        let layered = self.map.game_keybinds();
        let keybinds = self.campaign_keybinds.follow(campaign_owned.as_deref(), layered).unwrap_or(installed);
        let modes = buttons.and_then(|read| read.as_ref().ok()).map(|read| crate::input::slot_modes(read)).unwrap_or_default();
        let game = app_state::keys::GameKeys { defaults: crate::input::game_defaults(buttons, keybinds), modes };
        if game.defaults != *self.app.game_keys() || (1..=app_state::keys::MAP_SLOTS).any(|slot| game.modes.get(&slot).map(String::as_str) != self.app.slot_mode(slot)) {
            self.drain([AppEvent::GameKeys(game)].into());
        }
        let keys = crate::input::viewer_keys(self.app.keymap(), &self.app.settings().value().keys);
        self.map.keys(&keys);
        self.keys_cached = Some((
            wanted,
            campaign_owned,
            map_sig,
            overrides_owned,
            self.app.keymap().clone(),
        ));
    }

    fn map_pass(&mut self, sample: Option<playback_clock::Sample>, window_focused: bool, at: MapAt<'_>) {
        viewer_runtime::display_refresh::pace_at(frame_rate(self.app.settings().value(), self.display_rate));
        let covered = self.chrome_covered();
        let lend = match at {
            MapAt::Lend(lend) => Some(lend),
            _ => None,
        };
        let surface = match at {
            MapAt::Page | MapAt::Lend(_) => Surface::Map(0),
            MapAt::PopOut { .. } => Surface::Map(1),
            MapAt::Tile { .. } => Surface::Map(2),
        };
        let place = self.app.map_place().unwrap_or(MapSurface::Page);
        let settings = self.map_settings();
        if self.map.settings(&settings, self.map_host()).is_some() {
            self.drain([AppEvent::Map(place, MapEvent::Retry)].into());
        }
        if let Some(wait) = frame_wait(self.app.settings().value().map.frame_limit, self.time - self.map_framed)
            && lend.is_none()
            && self.map.is_open()
        {
            self.due_for("map frame limit", wait);
            return;
        }
        self.map_framed = self.time;
        let map_scale = self.app.settings().value().map.map_scale.map(|scale| f32::from(scale) / 100.0);
        self.map.interface_scale(map_scale);
        let mut map_ppp = self.window_ppp;
        let (area, focused, sample) = match at {
            MapAt::Lend(lend) => {
                let options = self.battle_map_options();
                if self.lent.as_ref() != Some(&(lend.id, options.clone())) {
                    let fresh = self.lent.as_ref().is_none_or(|(id, _)| *id != lend.id);
                    self.map.lend(&options, fresh.then_some((lend.province, lend.combat, lend.naval)));
                    self.lent = Some((lend.id, options));
                }
                let area = embed::Area { x: lend.body.x0.max(0.0) as u32, y: lend.body.y0.max(0.0) as u32, width: lend.body.width().max(1.0) as u32, height: lend.body.height().max(1.0) as u32 };
                (area, window_focused && !covered && self.app.input().focus() == Surface::Detail(lend.id), Some(lend.sample))
            }
            MapAt::Page => {
                self.lent = None;
                let area = pixels(self.central, self.pixels_per_point);
                let area = embed::Area { x: area.x0 as u32, y: area.y0 as u32, width: area.width().max(1.0) as u32, height: area.height().max(1.0) as u32 };
                self.map.options(&self.app.map_options());
                (area, window_focused && !covered && self.app.input().focus() == Surface::Map(0), sample)
            }
            MapAt::Tile { area, .. } => {
                self.lent = None;
                self.map.options(&self.app.map_options());
                (area, window_focused && !covered && self.app.input().focus() == Surface::Map(2), sample)
            }
            MapAt::PopOut { area, pixels_per_point, focused } => {
                self.lent = None;
                map_ppp = pixels_per_point;
                self.map.options(&self.app.map_options());
                (area, focused, sample)
            }
        };
        let follows_main = match at {
            MapAt::Page | MapAt::PopOut { .. } => true,
            MapAt::Tile { follows_main, .. } => follows_main,
            MapAt::Lend(_) => false,
        };
        let scrubbing = follows_main && matches!(self.app.playback(), app_state::playback::Playback::Scrubbing { .. });
        let apart = crate::overlay_window::NATIVE && match at {
            MapAt::Page => self.full_screen == Some(FullScreen::Main),
            MapAt::PopOut { .. } => self.full_screen == Some(FullScreen::PopOut),
            MapAt::Tile { .. } | MapAt::Lend(_) => false,
        };
        let canvas = scene_controls::paint::canvas(&self.tokens);
        self.map.canvas(egui::Color32::from_rgb(canvas.srgb.r, canvas.srgb.g, canvas.srgb.b));
        self.map.set_tile(matches!(at, MapAt::Tile { .. }));
        let reveal = if self.look.reduced { 0.0 } else { self.measures.page_turn };
        let corner = match at {
            MapAt::Page if !apart => {
                let hairline = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).hairline();
                (self.chrome.main_corner() * self.pixels_per_point - hairline).max(0.0)
            }
            _ => 0.0,
        };
        let frame = self.map.frame_at(embed::View { area, pixels_per_point: map_ppp, focused, sample, scrubbing, apart, reveal, corner, text: 1.0 }, self.time);
        if let Some(delay) = frame.repaint {
            self.due_for("map repaint", delay.as_secs_f64());
        }
        self.map_cursor = frame.cursor;
        let mut queue: VecDeque<AppEvent> = VecDeque::new();
        queue.extend(frame.changes.iter().filter_map(|change| crate::map_settings::flipped(change, &settings)).map(AppEvent::MapChoice));
        if let Some(token) = frame.token {
            queue.extend(frame.changes.into_iter().map(|change| AppEvent::Map(place, MapEvent::Changed { token, generation: frame.generation, change })));
        }
        let popped = matches!(at, MapAt::PopOut { .. });
        let up = if popped { focused } else { !covered && window_focused };
        match frame.grab {
            Some(on) if lend.is_none() => queue.push_back(AppEvent::Input(InputEvent::Grab { surface, on: on && up })),
            Some(_) => {}
            None if !up && self.app.input().grab() == Some(surface) => queue.push_back(AppEvent::Input(InputEvent::Grab { surface, on: false })),
            None => {}
        }
        if frame.close && focused && lend.is_none() && !popped {
            queue.push_back(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
        }
        if let Some((token, why)) = frame.failed {
            queue.push_back(AppEvent::Map(place, MapEvent::Stopped { token, why }));
        }
        self.drain(queue);
        if frame.captured && self.app.input().grab().is_none() {
            self.map.release_input();
        }
        let full = match at {
            MapAt::Page => Some(FullScreen::Main),
            MapAt::PopOut { .. } => Some(FullScreen::PopOut),
            MapAt::Tile { .. } | MapAt::Lend(_) => None,
        };
        if let Some(full) = full
            && self.routing.escape == Some(full)
        {
            self.routing.escape = None;
            if !frame.escape_kept {
                self.leave_full_screen(full);
            }
        }
    }

    fn leave_full_screen(&mut self, full: FullScreen) {
        if self.full_screen != Some(full) {
            return;
        }
        match full {
            FullScreen::Main => self.window_asks.push(crate::chrome::WindowAsk::FullScreen(false)),
            FullScreen::PopOut => self.popout_window_asks.push(crate::chrome::WindowAsk::FullScreen(false)),
        }
    }

    fn escape_to_map(&mut self, full: FullScreen) {
        if self.full_screen != Some(full) {
            return;
        }
        if self.map.is_open() {
            self.routing.escape = Some(full);
        } else {
            self.leave_full_screen(full);
        }
    }

    fn campaign_named(&self, role: Role, shown: &RecordingId) -> String {
        let Some((recording, branch)) = self.app.campaigns().slot(role).and_then(app_state::session::Slot::shown) else {
            return format!("Campaign {}", role.0);
        };
        let name = self.app.notes().value().name(recording);
        if recording.id == *shown {
            format!("{name} \u{b7} {} \u{2013} {}", widget_core::date::format_day(branch.extent.first), widget_core::date::format_day(branch.extent.last))
        } else {
            name.to_owned()
        }
    }

    fn compared_tracks(&self, shown: Role) -> Vec<crate::dashboard::Track> {
        let Some(compare) = self.app.compare() else { return Vec::new() };
        compare
            .roles()
            .filter(|role| *role != shown && self.readers.contains_key(role))
            .filter_map(|role| {
                let (recording, branch) = self.app.campaigns().slot(role).and_then(app_state::session::Slot::shown)?;
                let country_colours = self.app.notes().value().country_colours(&recording.id).cloned();
                Some(crate::dashboard::Track { role, recording: recording.id.clone(), country_colours, revision: recording.revision.clone(), branch: branch.id, extent: branch.extent, offset: compare.offset(role) })
            })
            .collect()
    }

    fn compared_asks(&mut self, clock: &dashboard_engine::Clock) -> Vec<u64> {
        let mut waits = Vec::new();
        let speed = if clock.playing { clock.speed } else { 0.0 };
        for crate::dashboard::Compared { role, branch, mut asks } in self.dashboard.compared(clock) {
            let Some(reader) = self.readers.get(&role).map(Arc::clone) else { continue };
            if !reader.superseded()
                && let Some((warm_reader, warm_branch, warm_list)) = self.prewarmed.get_mut(&role)
                && warm_reader.ptr_eq(&Arc::downgrade(&reader))
                && *warm_branch == branch
            {
                let mut hit = Vec::new();
                let mut miss = Vec::new();
                for (instance, request) in asks.asks {
                    if let Some(pos) = warm_list.iter().position(|(inst, h, win, _)| *inst == instance && *h == request.hour && *win == request.window) {
                        let (_, _, _, found) = warm_list.swap_remove(pos);
                        hit.push(Delivery { request, found });
                    } else {
                        miss.push((instance, request));
                    }
                }
                if !hit.is_empty() {
                    self.dashboard.arrived(asks.generation, hit);
                    self.dashboard.offer();
                }
                asks.asks = miss;
            }
            if asks.asks.is_empty() {
                continue;
            }
            waits.extend(self.ask_live(&reader, branch, asks.generation, &asks.wanted, asks.asks, clock.position.floor() as i32, speed));
        }
        waits
    }

    fn ask_live(&mut self, reader: &Arc<Reader>, branch: u64, generation: u64, wanted: &dashboard_engine::Wanted, live: Vec<(Instance, dashboard_engine::Request)>, clock_hour: i32, clock_speed: f64) -> Vec<u64> {
        self.tab_prewarm.cancel();
        let mut waits = Vec::new();
        let mut live_tbl = Vec::new();
        let mut live_wlk = Vec::new();
        let mut live_win = Vec::new();
        for item in live {
            if recorder_forms::decl::written_of(item.0.name()).is_some_and(|decl| decl.walked) {
                live_wlk.push(item);
            } else if item.1.window.is_some() {
                live_win.push(item);
            } else {
                live_tbl.push(item);
            }
        }
        for (lane_name, lane, items) in [
            ("live tables", Arc::clone(&self.live_tables), live_tbl),
            ("live walked", Arc::clone(&self.live_walked), live_wlk),
            ("live windows", Arc::clone(&self.live_windows), live_win),
        ] {
            if items.is_empty() {
                let mut state = lane.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.follow(clock_hour, clock_speed);
                continue;
            }
            let mut by_hour: Vec<((u64, i32), Vec<(Instance, dashboard_engine::Request)>)> = Vec::new();
            for item in items {
                let key = (item.1.generation, item.1.hour);
                if let Some((_, group)) = by_hour.iter_mut().find(|(held, _)| *held == key) {
                    group.push(item);
                } else {
                    by_hour.push((key, vec![item]));
                }
            }
            let spawn = {
                let mut state = lane.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.follow(clock_hour, clock_speed);
                let fast_enough = state.ema_sec < 0.008;
                state.queue.retain(|entry| entry.items.iter().any(|(_, r)| entry.wanted.wants(r)));
                for ((req_gen, hour), group) in by_hour {
                    let urgent = req_gen == 0 || (hour <= clock_hour && (clock_speed <= 0.0 || fast_enough));
                    if let Some(existing) = state.queue.iter_mut().find(|e| Arc::ptr_eq(&e.reader, reader) && e.branch == branch && e.page_gen == generation && e.req_gen == req_gen && e.hour == hour) {
                        existing.items.extend(group);
                        existing.wanted = wanted.clone();
                        if urgent {
                            if existing.ask == 0 {
                                self.asked_live += 1;
                                existing.ask = self.asked_live;
                            }
                            waits.push(existing.ask);
                        }
                    } else {
                        let ask = if urgent {
                            self.asked_live += 1;
                            waits.push(self.asked_live);
                            self.asked_live
                        } else {
                            0
                        };
                        state.queue.push(LiveBatch {
                            reader: Arc::clone(reader),
                            branch,
                            page_gen: generation,
                            req_gen,
                            hour,
                            ask,
                            items: group,
                            wanted: wanted.clone(),
                        });
                    }
                }
                for entry in &mut state.queue {
                    entry.items.retain(|(_, r)| entry.wanted.wants(r));
                }
                state.queue.retain(|e| !e.items.is_empty());
                let can_spawn = state.active == 0
                    || (state.active < 2 && !state.queue.is_empty() && state.running_pages.iter().all(|&g| g != generation));
                if !can_spawn {
                    false
                } else {
                    state.active += 1;
                    true
                }
            };
            if spawn {
                struct ClearActive(Option<Arc<LiveLane>>, Option<u64>);
                impl Drop for ClearActive {
                    fn drop(&mut self) {
                        if let Some(lane) = self.0.take() {
                            let mut st = lane.state.lock().unwrap_or_else(PoisonError::into_inner);
                            st.active = st.active.saturating_sub(1);
                            if let Some(pg) = self.1.take()
                                && let Some(pos) = st.running_pages.iter().position(|&g| g == pg)
                            {
                                st.running_pages.swap_remove(pos);
                            }
                        }
                    }
                }
                let mut guard = ClearActive(Some(Arc::clone(&lane)), None);
                self.pool.run_each(lane_name.to_owned(), move |emit| {
                    let guard = &mut guard;
                    loop {
                        let (next, refused) = {
                            let mut held = lane.state.lock().unwrap_or_else(PoisonError::into_inner);
                            let state = &mut *held;
                            if let Some(pg) = guard.1.take()
                                && let Some(pos) = state.running_pages.iter().position(|&g| g == pg)
                            {
                                state.running_pages.swap_remove(pos);
                            }
                            let playing = state.clock_speed > 0.0;
                            let mut refused: Vec<(u64, u64, Vec<dashboard_engine::Request>)> = Vec::new();
                            for entry in &mut state.queue {
                                let mut behind = Vec::new();
                                entry.items.retain(|(_, r)| {
                                    let kept = entry.wanted.wants(r);
                                    if kept && playing && state.reads.behind(entry.page_gen, r) {
                                        behind.push(r.clone());
                                        return false;
                                    }
                                    kept
                                });
                                if !behind.is_empty() {
                                    refused.push((entry.page_gen, if entry.items.is_empty() { entry.ask } else { 0 }, behind));
                                }
                            }
                            state.queue.retain(|entry| !entry.items.is_empty());
                            let queued: Vec<dashboard_engine::cadence::Queued> = state.queue.iter().map(|e| dashboard_engine::cadence::Queued { paused: e.req_gen == 0, page: e.page_gen, generation: e.req_gen, hour: e.hour }).collect();
                            let next = dashboard_engine::cadence::next_read(&queued, state.clock_hour, state.clock_speed, state.ema_sec).map(|i| state.queue.swap_remove(i));
                            match &next {
                                Some(next) => {
                                    state.running_pages.push(next.page_gen);
                                    guard.1 = Some(next.page_gen);
                                    if playing {
                                        for (_, request) in &next.items {
                                            state.reads.read(next.page_gen, request);
                                        }
                                    }
                                }
                                None => {
                                    state.active = state.active.saturating_sub(1);
                                    guard.0 = None;
                                }
                            }
                            (next, refused)
                        };
                        for (generation, ask, requests) in refused {
                            emit(Done::Skipped { generation, ask, requests });
                        }
                        let Some(next) = next else { return };
                        let started = std::time::Instant::now();
                        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match next.reader.live(next.branch) {
                            Ok(held) => dashboard_base::stamps::first_span("first live answer", || io::deliver_live(&held, &next.items, &next.wanted)),
                            Err(why) => next.items.iter().map(|(_, request)| Delivery { request: request.clone(), found: dashboard_engine::Found::Failed(why.clone()) }).collect(),
                        }));
                        let dur = started.elapsed().as_secs_f64();
                        {
                            let mut state = lane.state.lock().unwrap_or_else(PoisonError::into_inner);
                            state.ema_sec = if state.ema_sec == 0.0 { dur } else { state.ema_sec * 0.7 + dur * 0.3 };
                        }
                        let deliveries = match ran {
                            Ok(deliveries) => io::answered(&next.reader, deliveries),
                            Err(payload) => {
                                let why = payload.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "worker panicked".to_owned());
                                next.items.iter().map(|(_, request)| Delivery { request: request.clone(), found: dashboard_engine::Found::Failed(why.clone()) }).collect()
                            }
                        };
                        emit(Done::Delivered { generation: next.page_gen, ask: next.ask, deliveries });
                    }
                });
            }
        }
        waits
    }

    fn stacked_plates(&mut self, owner: app_state::layout::PlacementId, plate: Option<widget_core::natural::Plate>) {
        self.dashboard.set_plate(owner, plate);
        let parts = self.app.pages().placement(owner).map_or(0, |placement| placement.stack.len());
        for at in 1..parts {
            self.dashboard.set_plate(crate::dashboard::stacked(owner, at), plate.map(|_| widget_core::natural::Plate::Whole));
        }
    }

    fn expanded_plate(&mut self, expansion: Option<app_base::ui_types::Expansion>, area: scene_marks::Rect, gap: f32) {
        use widget_core::natural::{Plate, Room};
        let Some(expansion) = expansion else {
            self.plate = None;
            if let Some(old) = self.reserved.take() {
                self.stacked_plates(old, None);
            }
            return;
        };
        let stacked = self.app.pages().placement(expansion.placement).is_some_and(|placement| placement.stack.len() > 1);
        let plate = if stacked {
            Some(Plate::Whole)
        } else {
            let room = Room::of((area.width(), area.height()), gap, &self.styles);
            let held = self.plate.filter(|(at, _)| *at == expansion.placement).map(|(_, plate)| plate);
            held.and_then(|held| self.dashboard.plate(expansion.placement, room).or(held))
        };
        self.plate = Some((expansion.placement, plate));
        if let Some(old) = self.reserved.filter(|&old| old != expansion.placement) {
            self.stacked_plates(old, None);
        }
        self.stacked_plates(expansion.placement, plate);
        self.reserved = Some(expansion.placement);
    }

    fn stack_panes(&self, rects: &mut BTreeMap<app_state::layout::PlacementId, scene_marks::Rect>) -> Vec<app_state::layout::Placement> {
        let catalogue = self.app.pages().catalogue();
        let mut panes = Vec::new();
        for placement in self.app.pages().placements().iter().filter(|placement| placement.stack.len() > 1) {
            let Some(rect) = rects.get(&placement.id).copied() else { continue };
            let Some(laid) = app_base::stack::lay(&placement.stack, rect, widget_core::natural::stack_least(&self.styles)) else { continue };
            for (at, part) in laid.parts.iter().enumerate().skip(1) {
                let id = crate::dashboard::stacked(placement.id, at);
                let view = app_state::layout::ViewRef { kind: placement.view.kind.clone(), view: part.view.clone() };
                let Some(pane) = crate::catalogue::stacked(catalogue, placement, &view, id) else { continue };
                rects.insert(id, part.rect);
                panes.push(pane);
            }
        }
        panes
    }

    fn dashboard_source(&mut self, role: Role, hour: i32, grouped: bool) -> Option<crate::export::Source> {
        let (_, branch) = self.app.campaigns().slot(role)?.shown()?;
        let (branch, extent, player) = (branch.id, branch.extent, branch.player_slot);
        let reader = self.readers.get(&role)?;
        let cached = reader.cached_countries(branch);
        if cached.is_none() {
            let scope = CountryScope::at(role, reader, branch, hour);
            self.ask_countries(scope, Arc::clone(reader), false);
        }
        let pending = self.app.header_choosing(role) || (cached.is_none() && self.countries_asked.contains_key(&role));
        let selection = self.app.header(role).and_then(|header| header.asked().selection());
        let follow = selection.map_or(crate::export::Follow::Player, |(tag, slot)| crate::export::Follow::Country(tag.to_owned(), slot));
        Some(crate::export::Source {
            follow,
            player,
            hour,
            extent,
            pending,
            game_start: cached.as_ref().and_then(|data| data.game_start),
            countries: cached.and_then(|data| data.table.ok()),
            memberships: if grouped { self.groups_of(role).cloned() } else { None },
        })
    }

    fn dashboard_pass(&mut self, sample: &playback_clock::Sample, dt: f64) {
        let Some((role, recording, branch)) = self
            .app
            .campaigns()
            .shown_role()
            .and_then(|role| self.app.campaigns().shown().map(|(recording, branch)| (role, recording.id.clone(), branch.clone())))
        else {
            return;
        };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else { return };
        let area = pixels(self.central, self.pixels_per_point);
        let (arrangement_version, arrangement) = self.shown_arrangement();
        let ppp = self.pixels_per_point;
        let inset = crate::arrange::inset(self.grid);
        let rects_key = (arrangement_version, area, ppp.to_bits());
        let base_rects = if let Some((ptr, a, p, cached)) = &self.rects_cache
            && (*ptr, *a, *p) == rects_key
        {
            cached
        } else {
            let (gx, gy) = (area.x0 + inset * ppp, area.y0);
            let placed = |r: app_state::layout::Rect| scene_marks::Rect::new((gx + r.x * ppp).round(), (gy + r.y * ppp).round(), (gx + (r.x + r.w) * ppp).round(), (gy + (r.y + r.h) * ppp).round());
            let rects = arrangement.widgets.iter().map(|arranged| (arranged.id, placed(arranged.rect))).collect();
            self.rects_cache = Some((rects_key.0, rects_key.1, rects_key.2, rects));
            &self.rects_cache.as_ref().expect("just cached").3
        };
        let edit = crate::arrange::editing(&self.app);
        let expansion = self.chrome.expansion().filter(|expansion| edit.is_none() && base_rects.contains_key(&expansion.placement));
        let picking = matches!(edit, Some((_, app_state::pages::Panel::Picker { .. })));
        let stacks = self.app.pages().placements().iter().any(|placement| placement.stack.len() > 1);
        let mut owned_rects = (expansion.is_some() || picking || stacks).then(|| base_rects.clone());
        let tile = expansion.and_then(|expansion| owned_rects.as_ref()?.get(&expansion.placement).copied());
        let (edge, offset) = (inset * ppp, self.dashboard.offset());
        let full = scene_marks::Rect::new(area.x0 + edge, area.y0 + offset, area.x1 - edge, area.y1 + offset).round();
        self.expanded_plate(expansion.filter(|_| tile.is_some()), full, inset * ppp);
        let solo = if let Some(expansion) = expansion
            && let Some(rects) = owned_rects.as_mut()
            && let Some(tile) = tile
        {
            let at = |from: f32, to: f32| (from + (to - from) * expansion.grow).round();
            let viewport = scene_marks::Rect::new(at(tile.x0, full.x0), at(tile.y0, full.y0), at(tile.x1, full.x1), at(tile.y1, full.y1));
            let layout = scene_marks::Rect::from_size(viewport.x0, viewport.y0, full.width(), full.height());
            rects.insert(expansion.placement, layout);
            if self.raised != Some(expansion.placement) {
                self.dashboard.raise(expansion.placement, &mut self.renderer);
                let parts = self.app.pages().placement(expansion.placement).map_or(0, |placement| placement.stack.len());
                for at in 1..parts {
                    self.dashboard.raise(crate::dashboard::stacked(expansion.placement, at), &mut self.renderer);
                }
            }
            Some(crate::dashboard::Solo { placement: expansion.placement, others: expansion.others, viewport })
        } else {
            None
        };
        self.raised = expansion.map(|expansion| expansion.placement);
        self.dashboard.set_solo(solo, &mut self.renderer);
        let picked = match self.app.frames() {
            app_state::frame::Frames::Open { popover: app_state::frame::Popover::Countries, placement, .. } => self.app.pages().placement(*placement).map(|placed| placed.reads),
            _ => None,
        };
        let grouped: std::collections::BTreeSet<Role> = {
            let catalogue = self.app.pages().catalogue();
            let base = self.app.pages().placements();
            let extra = if picking {
                self.chrome
                    .catalogue_previews()
                    .iter()
                    .filter_map(|shown| catalogue.placement(&shown.view, shown.placement, None))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            base.iter()
                .chain(&extra)
                .filter(|placement| crate::groups::wants(catalogue, placement))
                .map(|placement| placement.reads)
                .chain(picked)
                .map(|reads| self.app.role_for(reads))
                .collect()
        };
        for wanted in &grouped {
            self.ask_groups(*wanted);
        }
        let compared = self.compared_tracks(role);
        let mut sources = BTreeMap::new();
        let tracks = std::iter::once((role, 0)).chain(compared.iter().filter_map(|track| Some((track.role, track.offset?))));
        for (assigned, offset) in tracks {
            let hour = sample.hour().saturating_add(offset);
            if let Some(source) = self.dashboard_source(assigned, hour, grouped.contains(&assigned)) {
                sources.insert(assigned, source);
            }
        }
        let mut clips = BTreeMap::new();
        let panes = match owned_rects.as_mut() {
            Some(rects) if stacks => self.stack_panes(rects),
            _ => Vec::new(),
        };
        let placements: std::borrow::Cow<'_, [app_state::layout::Placement]> = if !panes.is_empty() && !picking {
            let mut list = self.app.pages().placements().to_vec();
            list.extend(panes);
            std::borrow::Cow::Owned(list)
        } else if picking {
            let mut list = self.app.pages().placements().to_vec();
            list.extend(panes);
            for shown in self.chrome.catalogue_previews() {
                if let Some(preview) = self.app.pages().catalogue().placement(&shown.view, shown.placement, None) {
                    list.push(preview);
                    clips.insert(shown.placement, pixels(shown.clip, ppp));
                    if let Some(rects) = owned_rects.as_mut() {
                        rects.insert(shown.placement, pixels(shown.rect, ppp));
                    }
                }
            }
            std::borrow::Cow::Owned(list)
        } else {
            std::borrow::Cow::Borrowed(self.app.pages().placements())
        };
        let drawn_by = self.dashboard.drawn_by();
        let placements: std::borrow::Cow<'_, [app_state::layout::Placement]> = if drawn_by.is_empty() {
            placements
        } else {
            let drawn = |placement: &app_state::layout::Placement| drawn_by.iter().find(|(id, _)| *id == placement.id).and_then(|(_, step)| crate::catalogue::drawn(self.app.pages().catalogue(), placement, step.view.as_ref()?));
            std::borrow::Cow::Owned(placements.iter().map(|placement| drawn(placement).unwrap_or_else(|| placement.clone())).collect())
        };
        let settled = expansion.filter(|expansion| expansion.grow >= 1.0 && expansion.others <= 0.0).map(|expansion| (expansion.placement, (full.width() as u32, full.height() as u32)));
        self.room = match (settled, self.room) {
            (Some((placement, area)), Some(held)) if (held.0, held.1) == (placement, area) => Some(held),
            (Some((placement, area)), _) => self.dashboard.rows_in(placement).map(|rows| (placement, area, rows)),
            (None, _) => None,
        };
        let room = self.room.map(|(placement, _, rows)| (placement, rows));
        let catalogue = self.app.pages().catalogue();
        let editing = crate::arrange::editing(&self.app).is_some();
        let expanded = self.app.expanded();
        let cut = match self.app.map_place() {
            Some(MapSurface::Widget(id)) if self.map.pane_cut() && expanded != Some(id) => Some(id),
            _ => None,
        };
        let shown = crate::dashboard::Shown {
            widgets: &catalogue.widgets,
            icons: &self.app.settings().value().widget_icons,
            country_colours: self.app.notes().value().country_colours(&recording),
            placements: &placements,
            page: self.app.pages().shown(),
            recording: &recording,
            role,
            branch: branch.id,
            extent: branch.extent,
            revision: self.revision,
            sources: &sources,
            editing,
            expanded,
            cut,
            room,
            compared: &compared,
        };
        let rects = owned_rects.as_ref().unwrap_or_else(|| &self.rects_cache.as_ref().expect("cached above").3);
        let header_reads = self.header_reads(&placements);
        let held_layout = self.dashboard.holds(&shown);
        let mut same_headers = header_reads == self.header_reads;
        if held_layout && !same_headers {
            let measures: Vec<Option<String>> = placements
                .iter()
                .map(|placement| {
                    let (spec, _) = crate::catalogue::header_rows(&placement.view)?;
                    let choices = spec.kind.choices()?;
                    let read = match self.dashboard.side(placement.id, choices.dataset) {
                        Some(views::Side::Read(state)) if state.missing.is_none() => Some(state),
                        _ => None,
                    };
                    let listed = read.as_ref().map(|state| views::choices::listed(choices, state)).unwrap_or_default();
                    let name_of = |key: &str| listed.iter().find(|row| row.key == key).map(|row| row.label.clone());
                    let unset = matches!(spec.kind, views::OptionKind::Row(_)) && !matches!(placement.options.get(spec.name), Some(app_state::layout::OptionValue::Row(Some(_))));
                    let country = self.dashboard.shown().and_then(|held| held.effective_options.get(&placement.id)).and_then(|options| {
                        options.values().find_map(|value| match value {
                            app_state::layout::OptionValue::Country(Some(tag)) => Some(tag.clone()),
                            _ => None,
                        })
                    });
                    let followed = match (unset, choices.unset, country, read.as_ref()) {
                        (true, views::Unset::Follow(follow), Some(tag), Some(state)) => match follow(&tag, state) {
                            Ok(views::Followed::Row(key)) => name_of(&key),
                            _ => None,
                        },
                        _ => None,
                    };
                    let shown = self.dashboard.lanes_shown(placement.id);
                    followed.or_else(|| crate::catalogue::header_rows_label(&placement.view, &placement.options, name_of, shown))
                })
                .collect();
            if measures == self.header_measures {
                self.header_reads = header_reads.clone();
                same_headers = true;
            }
        }
        if held_layout && same_headers {
            self.dashboard.show_held(rects, area, arrangement.height * ppp, &mut self.renderer);
        } else {
            let source = |placement: &app_state::layout::Placement| sources.get(&self.app.role_for(placement.reads));
            let (effective_options, mut presentations, unavailable, waiting) = crate::export::presented(catalogue, &placements, source, editing);
            crate::export::with_icons(&mut presentations, &placements, &self.app.settings().value().widget_icons);
            for (id, presentation) in presentations.iter_mut().filter(|_| !editing) {
                let expand = if expanded == Some(*id) { widget_core::Expand::Restore } else { widget_core::Expand::Expand };
                presentation.expand = Some(expand);
                presentation.expand_key = app_state::keys::expand_key(self.app.keymap(), expand == widget_core::Expand::Restore).map(|chord| chord.to_string());
                presentation.room = room.filter(|(placement, _)| placement == id).map(|(_, rows)| rows);
                if cut == Some(*id) {
                    presentation.counted = self.map.pane_cut_foot();
                }
            }
            for (id, presentation) in presentations.iter_mut() {
                if let Some((_, step)) = drawn_by.iter().find(|(drawn, _)| drawn == id) {
                    presentation.views = None;
                    presentation.country = None;
                    presentation.dated = step.view.as_ref().is_some_and(|sibling| sibling.hour.is_some());
                } else {
                    presentation.over_time = self.app.pages().placement(*id).and_then(|entry| crate::catalogue::over_time(&entry.view)).map(|view| view.view);
                }
            }
            for (_, presentation) in presentations.iter_mut().filter(|(id, _)| crate::dashboard::stack_owner(**id).is_some()) {
                presentation.pane = true;
                presentation.icon = None;
                presentation.expand = None;
                presentation.expand_key = None;
                presentation.views = None;
            }
            let mut header_measures: Vec<Option<String>> = Vec::with_capacity(placements.len());
            for placement in placements.iter() {
                let Some((spec, _)) = crate::catalogue::header_rows(&placement.view) else {
                    header_measures.push(None);
                    continue;
                };
                let Some(choices) = spec.kind.choices() else {
                    header_measures.push(None);
                    continue;
                };
                let read = match self.dashboard.side(placement.id, choices.dataset) {
                    Some(views::Side::Read(state)) if state.missing.is_none() => Some(state),
                    _ => None,
                };
                let listed = read.as_ref().map(|state| views::choices::listed(choices, state)).unwrap_or_default();
                let name_of = |key: &str| listed.iter().find(|row| row.key == key).map(|row| row.label.clone());
                let unset = matches!(spec.kind, views::OptionKind::Row(_)) && !matches!(placement.options.get(spec.name), Some(app_state::layout::OptionValue::Row(Some(_))));
                let country = effective_options.get(&placement.id).and_then(|options| options.values().find_map(|value| match value {
                    app_state::layout::OptionValue::Country(Some(tag)) => Some(tag.clone()),
                    _ => None,
                }));
                let followed = match (unset, choices.unset, country, read.as_ref()) {
                    (true, views::Unset::Follow(follow), Some(tag), Some(state)) => match follow(&tag, state) {
                        Ok(views::Followed::Row(key)) => name_of(&key),
                        _ => None,
                    },
                    _ => None,
                };
                let shown = self.dashboard.lanes_shown(placement.id);
                let label = followed.or_else(|| crate::catalogue::header_rows_label(&placement.view, &placement.options, name_of, shown));
                header_measures.push(label.clone());
                if let Some(presentation) = presentations.get_mut(&placement.id) {
                    presentation.measure = label;
                }
            }
            self.header_reads = header_reads;
            self.header_measures = header_measures;
            for placement in placements.iter() {
                let app_state::layout::Reads::Role(other) = placement.reads else { continue };
                let Some(track) = compared.iter().find(|track| track.role == other && other != role) else { continue };
                if let Some(presentation) = presentations.get_mut(&placement.id) {
                    presentation.campaign = Some(self.campaign_named(track.role, &recording));
                }
            }
            let content = Content {
                country_colours: shown.country_colours.cloned(),
                page: self.app.pages().shown().clone(),
                placements: placements.to_vec(),
                effective_options,
                presentations,
                unavailable,
                waiting,
                recording: recording.clone(),
                role: Some(role),
                branch: branch.id,
                extent: branch.extent,
                revision: self.revision,
                compared: compared.clone(),
            };
            if self.dashboard.shown().is_some_and(|held| held.page != content.page) {
                let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art);
                self.dashboard.hover(None, &cx);
            }
            if let Err(why) = self.dashboard.show(content, rects, area, arrangement.height * ppp, &mut self.renderer) {
                self.post(About::Fact(DASHBOARD.into()), why, Dismissal::ByUser);
                return;
            }
            self.dashboard.remember(&shown);
        }
        self.dashboard.clip_previews(&clips, &mut self.renderer);
        self.sync_dashboard_analytics_updating(role);
        let clock = self.dashboard.clock(sample, frame_rate(self.app.settings().value(), self.display_rate));
        let clock_hour = clock.position.floor() as i32;
        let clock_speed = if clock.playing { clock.speed } else { 0.0 };
        let reduced = self.look.reduced;
        let interval = if clock.playing && clock.speed > 0.0 { (1.0 / clock.speed) as f32 } else { f32::INFINITY };
        let fades = if dt > 0.0 && !reduced { scene_controls::runtime::fades(&self.tokens, interval) } else { scene_marks::Fades::NONE };
        let scrubbing = matches!(self.app.playback(), app_state::playback::Playback::Scrubbing { .. });
        let scrolling = self.chrome.scrolling() || self.chrome.scrolled_this_frame();
        let discrete_settle = self.first_frame_drawn && !clock.playing && !scrubbing && !scrolling;
        let discrete_deadline = discrete_settle.then(|| std::time::Instant::now() + std::time::Duration::from_millis(45));
        let max_passes = if !self.first_frame_drawn {
            3
        } else if discrete_settle {
            2
        } else {
            1
        };
        for pass in 0..max_passes {
            let mut waits: Vec<u64> = Vec::new();
            if let Some(mut asks) = self.dashboard.asks(&clock) {
                dashboard_base::stamps::first("first ask sent");
                let (branch_id, generation, wanted) = (branch.id, asks.generation, asks.wanted);
                if !reader.superseded()
                    && let Some((warm_reader, warm_branch, warm_list)) = self.prewarmed.get_mut(&role)
                    && warm_reader.ptr_eq(&Arc::downgrade(&reader))
                    && *warm_branch == branch_id
                {
                    let mut hit = Vec::new();
                    let mut miss = Vec::new();
                    for (instance, request) in asks.asks {
                        if let Some(pos) = warm_list.iter().position(|(inst, h, win, _)| *inst == instance && *h == request.hour && *win == request.window) {
                            let (_, _, _, found) = warm_list.swap_remove(pos);
                            hit.push(Delivery { request, found });
                        } else {
                            miss.push((instance, request));
                        }
                    }
                    if !hit.is_empty() {
                        dashboard_base::stamps::first("first answers applied");
                        self.dashboard.arrived(generation, hit);
                        self.dashboard.offer();
                    }
                    asks.asks = miss;
                }
                if !asks.asks.is_empty() {
                    waits.extend(self.ask_live(&reader, branch_id, generation, &wanted, asks.asks, clock_hour, clock_speed));
                }
            } else if pass == 0 {
                for lane in [&self.live_tables, &self.live_walked, &self.live_windows] {
                    let mut state = lane.state.lock().unwrap_or_else(PoisonError::into_inner);
                    state.follow(clock_hour, clock_speed);
                }
            }
            waits.extend(self.compared_asks(&clock));
            let cold_turn = self.dashboard.take_cold_turn();
            if !waits.is_empty() && (self.first_frame_drawn || self.held_pool.is_none() || self.answer_wait.is_some()) {
                let budget = if !self.first_frame_drawn && self.held_pool.is_none() {
                    self.answer_wait.unwrap_or(std::time::Duration::from_secs(5))
                } else {
                    self.answer_wait.unwrap_or_else(|| {
                        if clock.playing {
                            std::time::Duration::from_micros(1500)
                        } else if let Some(deadline) = discrete_deadline {
                            let rem = deadline.saturating_duration_since(std::time::Instant::now());
                            if pass > 0 { rem.max(std::time::Duration::from_millis(6)) } else { rem }
                        } else if cold_turn {
                            std::time::Duration::from_millis(12)
                        } else {
                            std::time::Duration::from_secs_f64(0.5 / frame_rate(self.app.settings().value(), self.display_rate))
                        }
                    })
                };
                if !budget.is_zero() {
                    self.answered_in_frame(&waits, budget);
                }
            }
            {
                let queue = self.gpu.queue().clone();
                self.art.register(&mut self.renderer, &queue);
            }
            let collected = self.collected();
            let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).withholding(self.withheld_details()).collecting(&collected);
            let pool = dashboard_engine::Pool { text: &*self.text, art: &self.art };
            if pass == 0 {
                self.passes.end(Pass::Dashboard);
            }
            let budget = if !self.first_frame_drawn || discrete_settle {
                u64::MAX
            } else {
                crate::dashboard::update_budget(frame_rate(self.app.settings().value(), self.display_rate), self.passes.frame_ns())
            };
            let turn = if reduced { (0.0, 0.0) } else { (self.measures.page_turn, self.measures.page_turn_hold) };
            let updated = self.dashboard.update(&cx, pool, &clock, dt as f32, fades, turn, reduced, budget, &mut self.renderer);
            if let Err(why) = updated {
                self.post(About::Fact(DASHBOARD.into()), why, Dismissal::ByUser);
                break;
            }
            if self.first_frame_drawn {
                let more_time = discrete_deadline.is_some_and(|d| std::time::Instant::now() < d);
                if !self.first_pictures_pending() {
                    break;
                }
                if !more_time && !(pass == 0 && discrete_settle) {
                    break;
                }
            } else if self.held_pool.is_some() || !self.first_pictures_pending() {
                break;
            }
        }
        self.passes.end(Pass::Update);
        if self.dashboard.visible() > 0 && !self.first_pictures_pending() {
            dashboard_base::stamps::first("every visible widget at the hour");
        }
        self.maybe_prewarm_tab(&role, &recording, &branch, &reader, &clock);
        for (placement, kind) in self.dashboard.moves() {
            let Some(view) = self.app.pages().placement(placement).filter(|placed| placed.view.kind != kind).map(|placed| app_state::layout::ViewRef { kind, view: placed.view.view.clone() }) else { continue };
            self.act(AppEvent::Frames(app_state::frame::FramesEvent::Set(placement, app_state::layout::Change::View(view))));
        }
    }

    fn maybe_prewarm_tab(
        &mut self,
        role: &Role,
        recording: &RecordingId,
        branch: &app_state::session::Branch,
        reader: &Arc<Reader>,
        clock: &dashboard_engine::Clock,
    ) {
        let hour = clock.position.floor() as i32;
        let key = (recording.clone(), branch.id, hour);
        if self.tab_prewarm.key.as_ref() != Some(&key) {
            self.tab_prewarm.reset(Some(key.clone()));
        }
        let idle_ok = !self.keep_shared_caches
            && self.first_frame_drawn
            && self.app.location() == Location::Analytics
            && matches!(self.app.export().state(), app_state::export::Exporting::Idle)
            && !matches!(self.app.frames(), app_state::frame::Frames::Open { .. })
            && !clock.playing
            && !self.dashboard.turning()
            && !self.first_pictures_pending()
            && !self.map.loading()
            && self.opening.is_empty()
            && self.analytics_refreshes.is_empty()
            && self.held_pool.is_none()
            && (self.tab_prewarm.in_flight.is_some() || self.pool.in_flight() == 0)
            && self.live_tables.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
            && self.live_windows.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
            && self.live_walked.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0;
        if !idle_ok {
            self.tab_prewarm.cancel();
            self.tab_prewarm.settled_since = None;
            return;
        }
        if self.tab_prewarm.in_flight.is_some() {
            return;
        }
        let now = std::time::Instant::now();
        let settled_since = *self.tab_prewarm.settled_since.get_or_insert(now);
        let delay = std::time::Duration::from_millis(450);
        if let Some(left) = delay.checked_sub(now.saturating_duration_since(settled_since)) {
            self.due_for("tab prewarm", left.as_secs_f64().max(0.05));
            return;
        }
        let current = self.app.pages().shown().clone();
        self.tab_prewarm.warmed.insert(current.clone());
        let candidates: Vec<app_state::layout::PageId> = self
            .app
            .pages()
            .document()
            .pages
            .iter()
            .filter(|p| p.id != current && !self.dashboard.has_parked(&p.id) && !self.tab_prewarm.warmed.contains(&p.id))
            .map(|p| p.id.clone())
            .collect();
        if candidates.is_empty() {
            return;
        }
        let Some(extent) = timeline::Span::new(branch.extent.first, branch.extent.last) else { return };
        let ppp = self.pixels_per_point.max(0.5);
        let logical_w = self.central.width().max(320.0);
        let logical_h = self.central.height().max(240.0);
        let grid = self.grid;
        let catalogue = self.app.pages().catalogue().clone();
        let grid_w = crate::arrange::grid_width(logical_w, grid) as u32;
        let inset = crate::arrange::inset(grid);
        let area = scene_marks::Rect::new(0.0, 0.0, logical_w * ppp, (logical_h + 240.0) * ppp);
        let (gx, gy) = (inset * ppp, 0.0);
        for page_id in candidates {
            let Some(placements) = self.app.pages().placements_of(&page_id).map(|p| p.to_vec()) else {
                self.tab_prewarm.warmed.insert(page_id);
                continue;
            };
            let arrangement = app_state::layout::arranged(&placements, grid_w, grid, |pl| catalogue.least_rows(&pl.view));
            let rects: BTreeMap<app_state::layout::PlacementId, scene_marks::Rect> = arrangement
                .widgets
                .iter()
                .map(|arranged| {
                    let r = arranged.rect;
                    (arranged.id, scene_marks::Rect::new((gx + r.x * ppp).round(), (gy + r.y * ppp).round(), (gx + (r.x + r.w) * ppp).round(), (gy + (r.y + r.h) * ppp).round()))
                })
                .collect();
            let grouped = placements.iter().any(|p| crate::groups::wants(&catalogue, p));
            let Some(source) = self.dashboard_source(*role, hour, grouped) else { return };
            let (effective_options, _, unavailable, waiting) = crate::export::presented(&catalogue, &placements, |_| Some(&source), false);
            let mut engine_placements = Vec::new();
            let mut times = Vec::new();
            for placement in &placements {
                let placement_role = match placement.reads {
                    app_state::layout::Reads::Shown => *role,
                    app_state::layout::Reads::Role(other) => other,
                };
                if placement_role != *role || crate::catalogue::is_map(&placement.view) || unavailable.contains_key(&placement.id) || waiting.contains(&placement.id) {
                    continue;
                }
                let Some(&rect) = rects.get(&placement.id) else { continue };
                if !rect.intersects(&area) {
                    continue;
                }
                let effective = effective_options.get(&placement.id).unwrap_or(&placement.options);
                let Some(view) = crate::catalogue::find(&placement.view) else { continue };
                let Ok(options) = crate::catalogue::options(view, &crate::catalogue::while_following(effective, placement.time, branch.extent.last)) else { continue };
                let bind = match placement.time {
                    app_state::layout::TimeMode::Follow => dashboard_engine::TimeBind::Follow,
                    app_state::layout::TimeMode::Campaign => dashboard_engine::TimeBind::Campaign,
                    app_state::layout::TimeMode::Pin(h) => dashboard_engine::TimeBind::Pin(h),
                    app_state::layout::TimeMode::Range { from, to } => dashboard_engine::TimeBind::Range { from, to },
                };
                engine_placements.push(dashboard_engine::Placement { key: u64::from(placement.id.0), view, options, rect });
                times.push(bind);
            }
            if engine_placements.is_empty() {
                self.tab_prewarm.warmed.insert(page_id);
                continue;
            }
            let Ok(mut page) = dashboard_engine::Page::new(engine_placements, extent) else {
                self.tab_prewarm.warmed.insert(page_id);
                continue;
            };
            for (at, time) in times.into_iter().enumerate() {
                page.set_time(at, time);
            }
            let prewarm_clock = dashboard_engine::Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: 1 };
            let frame = page.frame(&prewarm_clock);
            if frame.requests.is_empty() {
                self.tab_prewarm.warmed.insert(page_id);
                continue;
            }
            let asks: Vec<(Instance, dashboard_engine::Request)> = frame.requests.into_iter().map(|req| (page.engine().instance(req.source).clone(), req)).collect();
            let wanted = dashboard_engine::Wanted::with_generation(asks.iter().map(|(_, req)| req.serial), prewarm_clock.generation);
            drop(page);
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            self.tab_prewarm.next_id = self.tab_prewarm.next_id.wrapping_add(1);
            let job_id = self.tab_prewarm.next_id;
            self.tab_prewarm.in_flight = Some((job_id, page_id.clone(), Arc::clone(&cancel), wanted.clone()));
            let reader = Arc::clone(reader);
            let branch_id = branch.id;
            let done_key = key.clone();
            let fail_key = key;
            let done_page = page_id.clone();
            let fail_page = page_id;
            self.pool.run(
                move || {
                    let mut completed = false;
                    if !cancel.load(std::sync::atomic::Ordering::Relaxed)
                        && let Ok(live) = reader.live(branch_id)
                    {
                        let (walked, fast): (Vec<_>, Vec<_>) = asks.into_iter().partition(|(inst, _)| recorder_forms::decl::written_of(inst.name()).is_some_and(|d| d.walked));
                        if !fast.is_empty() && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = live.deliver(&fast, &wanted);
                        }
                        if !walked.is_empty() && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = live.deliver(&walked, &wanted);
                        }
                        completed = !cancel.load(std::sync::atomic::Ordering::Relaxed);
                    }
                    Done::TabWarmed { id: job_id, key: done_key, page: done_page, completed }
                },
                move |_| Done::TabWarmed { id: job_id, key: fail_key, page: fail_page, completed: false },
            );
            return;
        }
    }

    fn draw(&mut self, target: &wgpu::Texture, map_clip: Option<crate::headless::draw::PixelClip>, analytics: bool) {
        use crate::details::Pane;
        use crate::details::battle::Pass;
        use crate::headless::draw::{DrawLayout, DrawPasses, DrawTarget, Layer, PixelClip, PreparedPass};
        let (device, queue) = (self.gpu.map.device.clone(), self.gpu.map.queue.clone());
        let size = [target.width(), target.height()];
        let shown = self.details_shown();
        let windows = if shown { self.details.order(self.app.details(), size) } else { Vec::new() };
        let leader_windows = if shown { self.leaders.order(self.app.details(), size) } else { Vec::new() };
        let lent = self.lent.as_ref().map(|(id, _)| *id).filter(|_| shown);
        let page = analytics.then(|| self.central_pixels()).flatten();
        let ppp = self.pixels_per_point;
        let order: Vec<app_state::details::DetailId> = if shown { self.app.details().windows().iter().map(|window| window.id).collect() } else { Vec::new() };
        let mut slot: Option<&mut crate::map::MapView> = Some(&mut self.map);
        let map_pass: Option<(&mut dyn PreparedPass, _)> = match map_clip {
            Some(clip) if lent.is_none() => slot.take().map(|map| (map as &mut dyn PreparedPass, Some(clip))),
            _ => None,
        };
        let battle_panes = if shown { self.battles.panes(self.app.details(), size, lent) } else { Vec::new() };
        let mut passes: Vec<(app_state::details::DetailId, Pass<'_>)> = Vec::new();
        let mut lent_pass: Option<(app_state::details::DetailId, Lent<'_>)> = None;
        let mut frames: BTreeMap<app_state::details::DetailId, (scene_render::WidgetId, PixelClip, Option<PixelClip>, Option<PixelClip>)> = BTreeMap::new();
        for pane in battle_panes {
            let game = pane.game.map(|(view, origin, clip, scale)| {
                passes.push((pane.id, Pass { view, origin: [origin.x0, origin.y0], ppp: ppp * scale }));
                clip
            });
            let map = pane.map.and_then(|clip| {
                lent_pass = slot.take().map(|map| (pane.id, Lent(map)));
                lent_pass.as_ref().map(|_| clip)
            });
            frames.insert(pane.id, (pane.widget, pane.clip, game, map));
        }
        let mut game_passes: Vec<(app_state::details::DetailId, crate::details::game::Pass<'_>, PixelClip)> = Vec::new();
        let mut game_tips: Vec<(app_state::details::DetailId, crate::details::game::TipPass<'_>, PixelClip)> = Vec::new();
        let mut game_frames: BTreeMap<app_state::details::DetailId, (scene_render::WidgetId, PixelClip, Option<(scene_render::WidgetId, PixelClip)>)> = BTreeMap::new();
        for pane in if shown { self.games.panes(self.app.details(), size) } else { Vec::new() } {
            if let Some((pass, body)) = pane.body {
                game_passes.push((pane.id, pass, body));
            }
            if let Some((pass, body)) = pane.top {
                game_tips.push((pane.id, pass, body));
            }
            game_frames.insert(pane.id, (pane.widget, pane.clip, pane.front));
        }
        let mut game_pass_of: BTreeMap<app_state::details::DetailId, (&mut crate::details::game::Pass<'_>, PixelClip)> = game_passes.iter_mut().map(|(id, pass, body)| (*id, (pass, *body))).collect();
        let mut game_tip_of: BTreeMap<app_state::details::DetailId, (&mut crate::details::game::TipPass<'_>, PixelClip)> = game_tips.iter_mut().map(|(id, pass, body)| (*id, (pass, *body))).collect();
        let mut pass_of: BTreeMap<app_state::details::DetailId, &mut Pass<'_>> = passes.iter_mut().map(|(id, pass)| (*id, pass)).collect();
        let mut lent_of = lent_pass.as_mut();
        let mut panes = Vec::new();
        for id in order {
            if let Some((_, widget, clip)) = windows.iter().find(|(window, ..)| *window == id) {
                panes.push(Pane::Rows(*widget, *clip));
            } else if let Some((_, widget, clip)) = leader_windows.iter().find(|(window, ..)| *window == id) {
                panes.push(Pane::Rows(*widget, *clip));
            } else if let Some((widget, clip, game, map)) = frames.remove(&id) {
                let game = game.and_then(|body| pass_of.remove(&id).map(|pass| (pass as &mut dyn PreparedPass, body)));
                let map = map.and_then(|body| lent_of.take().filter(|(lent, _)| *lent == id).map(|(_, map)| (map as &mut dyn PreparedPass, body)));
                panes.push(Pane::Battle { widget, clip, map, game });
            } else if let Some((widget, clip, front)) = game_frames.remove(&id) {
                let body = game_pass_of.remove(&id).map(|(pass, body)| (pass as &mut dyn PreparedPass, body));
                let top = game_tip_of.remove(&id).map(|(pass, body)| (pass as &mut dyn PreparedPass, body));
                panes.push(Pane::Layered { widget, clip, body, front, top });
            }
        }
        for (widget, clip, ..) in std::mem::take(&mut frames).into_values() {
            panes.push(Pane::Battle { widget, clip, map: None, game: None });
        }
        let apart = self.full_screen == Some(FullScreen::Main) && crate::overlay_window::NATIVE;
        let layers = if apart {
            drop(panes);
            map_pass.map(|(pass, clip)| vec![Layer::Map { pass, clip }]).unwrap_or_default()
        } else {
            crate::details::stacked(page, map_pass, panes, Some(&mut self.chrome))
        };
        let passes = DrawPasses { canvas_clear: Some(scene_controls::paint::canvas(&self.tokens)), renderers: if apart { Vec::new() } else { vec![&mut self.renderer] }, layers };
        let drawn = DrawLayout::screen(size, self.pixels_per_point).and_then(|layout| {
            crate::headless::draw::draw_frame_timed(
                &device,
                &queue,
                &DrawTarget { texture: target, layout, frame: app_capture::capture::FrameKey::screen(self.counts.frames) },
                passes,
                self.gpu_timer.as_mut(),
            )
        });
        if let Err(why) = drawn {
            self.post(About::Fact(FRAME.into()), undrawn("The frame", &why), Dismissal::ByUser);
        }
        if apart {
            self.draw_overlay(size);
        }
    }

    fn map_clip(&self) -> Option<crate::headless::draw::PixelClip> {
        match self.app.map_place()? {
            MapSurface::Page if self.app.page() == Location::Map => self.central_pixels(),
            MapSurface::Widget(id) if self.app.page() == Location::Analytics => {
                let body = self.dashboard.map_body(id)?;
                let view = pixels(self.central, self.pixels_per_point);
                let (x0, y0, x1, y1) = (body.x0.max(view.x0).max(0.0), body.y0.max(view.y0).max(0.0), body.x1.min(view.x1), body.y1.min(view.y1));
                (x1 - x0 >= 1.0 && y1 - y0 >= 1.0).then(|| crate::headless::draw::PixelClip { x: x0 as u32, y: y0 as u32, width: (x1 - x0) as u32, height: (y1 - y0) as u32 })
            }
            _ => None,
        }
    }

    fn tile_area(&self, id: app_state::layout::PlacementId) -> Option<embed::Area> {
        let body = self.dashboard.map_body(id)?;
        let view = pixels(self.central, self.pixels_per_point);
        let (x0, y0, x1, y1) = (body.x0.max(view.x0).max(0.0), body.y0.max(view.y0).max(0.0), body.x1.min(view.x1), body.y1.min(view.y1));
        (x1 - x0 >= 1.0 && y1 - y0 >= 1.0 && body.width() >= 1.0 && body.height() >= 1.0)
            .then(|| embed::Area { x: body.x0.max(0.0) as u32, y: body.y0.max(0.0) as u32, width: body.width() as u32, height: body.height() as u32 })
    }

    pub(crate) fn tile_sample(&self, id: app_state::layout::PlacementId, sample: playback_clock::Sample) -> playback_clock::Sample {
        let time = self.app.pages().placement(id).map(|placement| placement.time);
        let last = self.app.campaigns().shown().map(|(_, branch)| branch.extent.last);
        crate::popout::tile_sample(sample, time, last)
    }

    fn tile_follows_main(&self, id: app_state::layout::PlacementId) -> bool {
        matches!(self.app.pages().placement(id).map(|placement| placement.time), None | Some(app_state::layout::TimeMode::Follow))
    }

    fn follow_map_tiles(&mut self) {
        for tile in self.dashboard.map_tiles() {
            let body = crate::popout::tile_body(self.app.map_shows(MapSurface::Widget(tile)), self.app.map().state(), self.app.map().closed(), self.app.folders().game.is_some());
            self.dashboard.set_map_body(tile, body);
        }
    }

    pub fn take_popout(&mut self) -> Vec<app_state::map::PopOutEffect> {
        std::mem::take(&mut self.popout_asks)
    }

    pub fn ask_window(&mut self, ask: crate::chrome::WindowAsk) {
        self.window_asks.push(ask);
    }

    pub fn take_window_asks(&mut self) -> Vec<crate::chrome::WindowAsk> {
        std::mem::take(&mut self.window_asks)
    }

    pub fn set_full_screen(&mut self, at: Option<FullScreen>) {
        if self.full_screen != at {
            self.full_screen = at;
            self.routing.escape = None;
            if at.is_none() {
                self.overlaying = None;
                self.overlay_pixels = None;
            }
            self.redraw = true;
        }
    }

    pub fn full_screen(&self) -> Option<FullScreen> {
        self.full_screen
    }

    pub fn take_overlay(&mut self) -> Option<crate::overlay_window::Pixels> {
        self.overlay_pixels.take()
    }

    fn draw_overlay(&mut self, size: [u32; 2]) {
        use crate::headless::draw::{DrawLayout, DrawPasses, DrawTarget, Layer, PixelClip};
        let scale = self.pixels_per_point;
        let map_scale = self.window_ppp;
        let apart = self.map.apart_bounds().map(|rect| scene_marks::Rect::new(rect.left(), rect.top(), rect.right(), rect.bottom()));
        let bounds = PixelClip::union(self.chrome.drawn_bounds().and_then(|rect| PixelClip::from_points(rect, scale).intersect_target(size)), apart.and_then(|rect| PixelClip::from_points(rect, map_scale).intersect_target(size)));
        let held = self.overlaying.as_ref().and_then(|held| held.drawn);
        let Some(dirty) = PixelClip::union(bounds, held) else { return };
        let (device, queue) = (self.gpu.map.device.clone(), self.gpu.map.queue.clone());
        if self.overlaying.as_ref().is_none_or(|held| [held.texture.width(), held.texture.height()] != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("full-screen controls"),
                size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.gpu.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            self.overlaying = Some(Overlaying { texture, drawn: None });
        }
        let Some(held) = self.overlaying.as_mut() else { return };
        let mut apart_pass = crate::headless::draw::MapApart(&mut self.map);
        let layers: Vec<Layer<'_>> = vec![Layer::Sprite { pass: &mut apart_pass, clip: None }, Layer::Above { renderer: 0 }, Layer::Chrome(&mut self.chrome)];
        let passes = DrawPasses { canvas_clear: Some(scene_style::Colour::TRANSPARENT), renderers: vec![&mut self.renderer], layers };
        let drawn = DrawLayout::screen(size, scale).and_then(|layout| crate::headless::draw::draw_frame(&device, &queue, &DrawTarget { texture: &held.texture, layout, frame: app_capture::capture::FrameKey::screen(self.counts.frames) }, passes));
        if let Err(why) = drawn {
            self.post(About::Fact(FRAME.into()), undrawn("The full-screen controls", &why), Dismissal::ByUser);
            return;
        }
        match crate::headless::read_premultiplied(&self.gpu, &held.texture, dirty) {
            Ok(bgra) => {
                held.drawn = bounds;
                self.overlay_pixels = Some(crate::overlay_window::Pixels { surface: size, dirty: crate::overlay_window::Painted { origin: [dirty.x, dirty.y], size: [dirty.width, dirty.height] }, bgra });
            }
            Err(why) => self.post(About::Fact(FRAME.into()), format!("The full-screen controls couldn’t be read back: {why}"), Dismissal::ByUser),
        }
    }

    pub fn window_maximised(&mut self, maximised: bool) {
        if self.maximised != maximised {
            self.maximised = maximised;
            self.redraw = true;
        }
    }

    fn paint_frame(&mut self, dt: f64) {
        if self.brand_art.is_none()
            && let Some(image) = crate::brand::mark()
        {
            let id = self.art.reserve();
            let rgba: Vec<u8> = image.pixels.iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
            let queue = self.gpu.queue().clone();
            if self.renderer.set_art(&queue, id, "brand mark", image.size[0] as u32, image.size[1] as u32, &rgba).is_ok() {
                self.brand_art = Some(id);
            }
        }
        let tier = self.renderer.tier();
        let s = self.pixels_per_point;
        let collected = self.collected();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).collecting(&collected);
        let Some(built) = self.chrome.build_frame(&cx, dt, self.look.reduced, s, tier) else { return };
        if built.easing {
            self.redraw = true;
        }
        let peeking = built.peeking;
        let full = scene_marks::Rect::new(0.0, 0.0, self.size[0] as f32, self.size[1] as f32);
        for (plane, layer, build) in built.planes {
            let at = match self.frame_scenes.iter().position(|(held, ..)| *held == plane) {
                Some(at) => at,
                None => {
                    let Ok(id) = self.renderer.add_widget(scene_render::Placement { rect: full, layer }) else { continue };
                    self.frame_scenes.push((plane, id, scene_marks::Scene::new(), peeking));
                    self.frame_scenes.len() - 1
                }
            };
            let (_, id, scene, was) = &mut self.frame_scenes[at];
            if *was != peeking || self.renderer_size != self.size {
                let _ = self.renderer.set_placement(*id, scene_render::Placement { rect: full, layer });
                *was = peeking;
            }
            scene.reconcile(build, scene_marks::Fades::NONE);
            let patch = scene.patch();
            if !patch.is_empty() && let Err(why) = self.renderer.apply(*id, &patch) {
                self.post(About::Fact(FRAME.into()), why.to_string(), Dismissal::ByUser);
            }
        }
        self.renderer_size = self.size;
        self.frame_wants = built.wants;
    }

    pub(crate) fn inspect_shown(&self) -> bool {
        self.menu_scene.as_ref().is_some_and(|(_, scene)| scene.painted_bounds(scene_marks::Key::of("inspect box")).is_some())
    }

    pub(crate) fn spotlight_shown(&self) -> bool {
        self.menu_scene.as_ref().is_some_and(|(_, scene)| scene.painted_bounds(scene_marks::Key::of(("spotlight glow", 0_usize))).is_some())
    }

    fn usage_pass(&mut self) {
        let ask = self.chrome.usage_ask();
        let paints = ask.as_ref().map(|ask| ask.paints.clone());
        let changes = self.app.changes();
        let refresh = self.measures.usage_refresh;
        let changed = changes != self.usage.changes || self.redraw || self.dashboard.patched;
        if paints != self.usage.asked {
            self.usage.asked.clone_from(&paints);
            self.usage.matched = paints.as_deref().map(|paints| self.probe_usage(paints)).unwrap_or_default();
            (self.usage.probed, self.usage.changes) = (self.time, changes);
        } else if let Some(paints) = paints.as_deref().filter(|_| changed) {
            let since = self.time - self.usage.probed;
            if since >= refresh {
                self.usage.matched = self.probe_usage(paints);
                (self.usage.probed, self.usage.changes) = (self.time, changes);
            } else {
                self.due_for("colour usage refresh", refresh - since);
            }
        }
        self.usage.uses = ask.map(|ask| self.uses_now(&ask.skip)).unwrap_or_default();
        let inspect = self.chrome.inspect_ask();
        let cached = self.usage.inspected.filter(|held| inspect.as_ref().is_some_and(|ask| ask.at == held.at));
        self.usage.inspected = match (cached, inspect) {
            (Some(held), _) => Some(held),
            (None, Some(ask)) => Some(app_base::chrome_host::Inspected { at: ask.at, found: self.inspect_at(&ask) }),
            (None, None) => None,
        };
    }

    fn probe_usage(&mut self, paints: &[app_base::chrome_host::Paint]) -> Vec<(Marked, scene_marks::Key)> {
        let probe_tokens = app_base::usage::probing(&self.tokens, paints);
        let (s, tier) = (self.pixels_per_point, self.renderer.tier());
        let revision = self.revision ^ PROBE_REVISION;
        let probe = widget_core::Ctx::new(&probe_tokens, &self.styles, &*self.text, revision).with_art(&self.art);
        let collected = self.collected();
        let live = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).collecting(&collected);
        let mut out = Vec::new();
        for (plane, build) in self.chrome.probe_frame(&probe, s, tier) {
            let Some((_, _, scene, _)) = self.frame_scenes.iter().find(|(held, ..)| *held == plane) else { continue };
            let mut probed = scene_marks::Scene::new();
            probed.reconcile(build, scene_marks::Fades::NONE);
            out.extend(app_base::usage::used(&scene.painted(), &probed.painted()).into_iter().map(|key| (Marked::Frame(plane), key)));
        }
        if let Some((_, scene)) = &self.menu_scene {
            let mut probed = scene_marks::Scene::new();
            probed.reconcile(self.chrome.probe_menus(&probe, s), scene_marks::Fades::NONE);
            out.extend(app_base::usage::used(&scene.painted(), &probed.painted()).into_iter().map(|key| (Marked::Menus, key)));
        }
        if self.app.page() == Location::Analytics {
            out.extend(self.dashboard.probe(&probe, &live).into_iter().map(|(id, key)| (Marked::Widget(id), key)));
        }
        out
    }

    fn bounds_of(&self, marked: Marked, key: scene_marks::Key) -> Option<(scene_marks::Rect, f32)> {
        match marked {
            Marked::Frame(plane) => self.frame_scenes.iter().find(|(held, ..)| *held == plane).and_then(|(_, _, scene, _)| scene.painted_bounds(key)),
            Marked::Menus => self.menu_scene.as_ref().and_then(|(_, scene)| scene.painted_bounds(key)),
            Marked::Widget(id) => self.dashboard.painted_bounds(id, key),
        }
    }

    fn uses_now(&self, skip: &[egui::Rect]) -> Vec<app_base::chrome_host::Use> {
        let s = self.pixels_per_point;
        let found = self.usage.matched.iter().filter_map(|(marked, key)| self.bounds_of(*marked, *key)).map(|(rect, radius)| app_base::chrome_host::Use { rect: egui::Rect::from_min_max(egui::pos2(rect.x0 / s, rect.y0 / s), egui::pos2(rect.x1 / s, rect.y1 / s)), radius: radius / s });
        app_base::usage::merged(found.filter(|shown| !skip.iter().any(|own| own.contains_rect(shown.rect))))
    }

    fn inspect_at(&mut self, ask: &app_base::chrome_host::InspectAsk) -> Option<(scene_style::ColourRole, app_base::chrome_host::Use)> {
        let s = self.pixels_per_point;
        let (x, y) = (ask.at.x * s, ask.at.y * s);
        let holds = |rect: &scene_marks::Rect| x >= rect.x0 && x <= rect.x1 && y >= rect.y0 && y <= rect.y1;
        let smallest = |painted: &[scene_marks::Painted], bounds: &dyn Fn(scene_marks::Key) -> Option<(scene_marks::Rect, f32)>| {
            let mut best: Option<(scene_marks::Key, [u32; 2], scene_marks::Rect, f32)> = None;
            for mark in painted.iter().filter(|mark| mark.at == 0 && (mark.inks[0] >> 24 > 0 || mark.inks[1] >> 24 > 0)) {
                let Some((rect, radius)) = bounds(mark.key).filter(|(rect, _)| holds(rect)) else { continue };
                if best.is_none_or(|(_, _, held, _)| rect.width() * rect.height() < held.width() * held.height()) {
                    best = Some((mark.key, mark.inks, rect, radius));
                }
            }
            best
        };
        let mut found: Option<(Marked, scene_marks::Key, [u32; 2], scene_marks::Rect, f32)> = None;
        if let Some((_, scene)) = &self.menu_scene {
            found = smallest(&scene.painted(), &|key| scene.painted_bounds(key)).map(|(key, inks, rect, radius)| (Marked::Menus, key, inks, rect, radius));
        }
        if found.is_none() && self.app.page() == Location::Analytics
            && let Some(id) = self.dashboard.widget_at([x, y]).and_then(|at| self.dashboard.widget_id(at))
            && let Some((painted, _)) = self.dashboard.painted_of(id)
        {
            found = smallest(&painted, &|key| self.dashboard.bounds_in(id, key)).map(|(key, inks, rect, radius)| (Marked::Widget(id), key, inks, rect, radius));
        }
        if found.is_none() {
            for (plane, _, scene, _) in self.frame_scenes.iter().rev() {
                if let Some((key, inks, rect, radius)) = smallest(&scene.painted(), &|key| scene.painted_bounds(key)) {
                    found = Some((Marked::Frame(*plane), key, inks, rect, radius));
                    break;
                }
            }
        }
        let (marked, key, inks, rect, radius) = found?;
        let candidates = app_base::usage::candidates(&self.tokens, inks);
        let role = app_base::usage::resolve(&candidates, |role| self.repaints(marked, key, role))?;
        Some((role, app_base::chrome_host::Use { rect: egui::Rect::from_min_max(egui::pos2(rect.x0 / s, rect.y0 / s), egui::pos2(rect.x1 / s, rect.y1 / s)), radius: radius / s }))
    }

    fn repaints(&mut self, marked: Marked, key: scene_marks::Key, role: scene_style::ColourRole) -> bool {
        let probe_tokens = app_base::usage::probing(&self.tokens, &[app_base::chrome_host::Paint::Role(role)]);
        let (s, tier) = (self.pixels_per_point, self.renderer.tier());
        let probe = widget_core::Ctx::new(&probe_tokens, &self.styles, &*self.text, self.revision ^ PROBE_REVISION).with_art(&self.art);
        let collected = self.collected();
        let live = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).collecting(&collected);
        let (before, after) = match marked {
            Marked::Frame(plane) => {
                let Some((_, _, scene, _)) = self.frame_scenes.iter().find(|(held, ..)| *held == plane) else { return false };
                let Some((_, build)) = self.chrome.probe_frame(&probe, s, tier).into_iter().find(|(held, _)| *held == plane) else { return false };
                let mut probed = scene_marks::Scene::new();
                probed.reconcile(build, scene_marks::Fades::NONE);
                (scene.painted(), probed.painted())
            }
            Marked::Menus => {
                let Some((_, scene)) = &self.menu_scene else { return false };
                let mut probed = scene_marks::Scene::new();
                probed.reconcile(self.chrome.probe_menus(&probe, s), scene_marks::Fades::NONE);
                (scene.painted(), probed.painted())
            }
            Marked::Widget(id) => match self.dashboard.probe_one(id, &probe, &live) {
                Some(pair) => pair,
                None => return false,
            },
        };
        app_base::usage::used(&before, &after).contains(&key)
    }

    fn paint_menus(&mut self) {
        let has = self.chrome.has_menus();
        if !has && (self.menu_scene.is_none() || self.menu_empty) {
            return;
        }
        let collected = self.collected();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).collecting(&collected);
        let (build, wants) = self.chrome.build_menus(&cx, self.pixels_per_point);
        let full = scene_marks::Rect::new(0.0, 0.0, self.size[0] as f32, self.size[1] as f32);
        let placement = scene_render::Placement { rect: full, layer: scene_render::Layer::Overlay };
        if self.menu_scene.is_none()
            && let Ok(id) = self.renderer.add_widget(placement)
        {
            self.menu_scene = Some((id, scene_marks::Scene::new()));
        }
        let Some((id, scene)) = self.menu_scene.as_mut() else { return };
        if has {
            let _ = self.renderer.set_placement(*id, placement);
            let _ = self.renderer.raise(*id);
        }
        scene.reconcile(build, scene_marks::Fades::NONE);
        let patch = scene.patch();
        if !patch.is_empty()
            && let Err(why) = self.renderer.apply(*id, &patch)
        {
            self.post(About::Fact(FRAME.into()), why.to_string(), Dismissal::ByUser);
        }
        self.menu_empty = !has;
        self.frame_wants.extend(wants);
    }

    pub fn popout_awaits(&self, token: Token) -> bool {
        app_state::Machine::awaiting(self.app.popout()).contains(&token)
    }

    pub fn grab_in_popout(&self) -> bool {
        self.app.input().grab() == Some(Surface::Map(1))
    }

    pub fn popout_turn(&mut self, frame: crate::popout::PopOutFrame, texture: Option<&wgpu::Texture>) -> crate::popout::PopOutOutput {
        use crate::headless::draw::{DrawLayout, DrawPasses, DrawTarget, Layer, PixelClip};
        if self.app.map_place() != Some(MapSurface::PopOut) || frame.size[0] == 0 || frame.size[1] == 0 {
            return crate::popout::PopOutOutput::default();
        }
        let _in = InFrame::enter();
        let interface = self.interface_zoom();
        let chrome_ppp = frame.pixels_per_point * interface;
        let events: Vec<egui::Event> = frame.events.into_iter().map(|event| in_map_points(event, 1.0 / interface)).collect();
        let open = self.map.is_open();
        let full_screen = self.full_screen == Some(FullScreen::PopOut);
        let text = Arc::clone(&self.text);
        let chrome = self.popout_chrome.get_or_insert_with(|| {
            let mut chrome = self.chrome.pop_out(self.gpu.device(), self.gpu.format);
            if self.look.families.iter().any(Option::is_some) {
                chrome.refont(&self.look.families);
            }
            chrome.measure_with(text as Arc<dyn scene_marks::TextMeasure + Send + Sync>);
            chrome
        });
        chrome.note_input(&events);
        let ctx = chrome.context().clone();
        let chrome_takes_escape = chrome.plate_holds_escape();
        let over_ours = |at: egui::Pos2| ctx.layer_id_at(at).is_some_and(|layer| layer.order != egui::Order::Background);
        let full_screen_keys = self.app.keymap().chords(Shortcut::FullScreen).to_vec();
        let mut over_chrome = ctx.pointer_latest_pos().is_some_and(over_ours);
        let popout_menus = chrome.has_menus();
        let mut playback_events = Vec::new();
        let mut map_events = Vec::new();
        let mut chrome_events = Vec::with_capacity(events.len());
        for event in events {
            if frame.focused
                && !popout_menus
                && !self.map.holds_playback_keys()
                && !self.grab_in_popout()
                && !self.app.input().recording()
                && let egui::Event::Key { key, physical_key, pressed: true, repeat, modifiers, .. } = &event
                && let Some(chord) = app_state::keys::Chord::of(crate::input::key_of(*key, *physical_key), crate::input::mods(*modifiers))
                && let Some(action) = self.app.keymap().action(&[app_state::keys::Scope::Playback], chord)
            {
                if !*repeat {
                    match action {
                        app_state::keys::Action::Play => playback_events.push(AppEvent::Playback(app_state::playback::PlaybackEvent::Toggle)),
                        app_state::keys::Action::SpeedUp => playback_events.push(AppEvent::Speeds(app_state::speeds::SpeedEvent::Up)),
                        app_state::keys::Action::SpeedDown => playback_events.push(AppEvent::Speeds(app_state::speeds::SpeedEvent::Down)),
                        app_state::keys::Action::Speed(n) => playback_events.push(AppEvent::Speeds(app_state::speeds::SpeedEvent::Level(n))),
                        _ => {}
                    }
                }
                continue;
            }
            let for_chrome = match &event {
                egui::Event::PointerMoved(at) | egui::Event::PointerButton { pos: at, .. } => {
                    let was_over = std::mem::replace(&mut over_chrome, over_ours(*at));
                    if over_chrome && !was_over {
                        map_events.push(egui::Event::PointerGone);
                    }
                    over_chrome
                }
                egui::Event::MouseWheel { .. } => over_chrome,
                egui::Event::AccessKitActionRequest(_) => true,
                _ => false,
            };
            if full_screen && escape(&event) {
                if chrome_takes_escape {
                    chrome_events.push(event);
                    continue;
                }
                self.escape_to_map(FullScreen::PopOut);
            }
            if open && !for_chrome && !crate::input::names_key(&event, &full_screen_keys) {
                map_events.push(in_map_points(event.clone(), interface));
            }
            chrome_events.push(event);
        }
        for event in playback_events {
            self.act(event);
        }
        let header = self.header_shown();
        let game = &self.game_settings;
        let countries = header.as_ref().map_or(&[][..], |header| &header.list[..]);
        let flag = self.chrome.campaign_flag();
        let plate = crate::chrome::PopOutShown {
            app: &self.app,
            time: self.time,
            map: (!self.app.map().closed()).then(|| self.app.map().state()),
            loading: (crate::popout::busy_over(self.app.map_place(), self.map.loading()) == Some(MapSurface::PopOut)).then(|| crate::map::loading_parts(self.map.loading_parts().unwrap_or_default())),
            pane_cut: self.map.pane_cut_note(),
            access: self.map.access().map(|(tree, ppp)| crate::access::MapTree { tree, scale: ppp / chrome_ppp }),
            ring: self.map.focus_ring().zip(self.map.access().map(|(_, ppp)| ppp / chrome_ppp)).map(|(ring, scale)| egui::Rect::from_min_max((ring.min.to_vec2() * scale).to_pos2(), (ring.max.to_vec2() * scale).to_pos2())),
            map_inputs: crate::map_gear::Inputs { game, countries, mods: &self.visual_mods, visual_notes: self.map.visual_mod_notes() },
            flag,
            full_screen,
            maximised: frame.maximised,
        };
        let Some(chrome) = self.popout_chrome.as_mut() else { return crate::popout::PopOutOutput::default() };
        let mut out = chrome.run_popout(&plate, chrome_events, frame.size, (frame.pixels_per_point, interface), frame.focused);
        self.popout_central = out.central;
        if let Some(delay) = out.repaint {
            self.due_for("pop-out repaint", delay);
        }
        for act in out.acts {
            match act {
                Act::RetryMap => self.act(AppEvent::Map(MapSurface::PopOut, MapEvent::Retry)),
                Act::PickFolder(folder) => self.pick_folder(folder),
                Act::App(event) => self.act(*event),
                Act::MapAccess(request) => self.map.input(egui::Event::AccessKitActionRequest(request)),
                Act::Window(ask) => self.popout_window_asks.push(ask),
                _ => {}
            }
        }
        for event in map_events {
            self.map.input(event);
        }
        let bar = (self.popout_central.top() * chrome_ppp).round().max(0.0) as u32;
        let bar = if full_screen { 0 } else { bar.min(frame.size[1].saturating_sub(1)) };
        let area = embed::Area { x: 0, y: bar, width: frame.size[0], height: frame.size[1] - bar };
        self.map_pass(self.app.sample(), frame.focused, MapAt::PopOut { area, pixels_per_point: frame.pixels_per_point, focused: frame.focused });
        if open && !over_chrome && out.platform.cursor_icon == egui::CursorIcon::Default {
            out.platform.cursor_icon = self.map_cursor;
        }
        self.paint_popout_menus(frame.size, chrome_ppp);
        let mut output = crate::popout::PopOutOutput { platform: Some(out.platform), drawn: false };
        let apart = full_screen && crate::overlay_window::NATIVE;
        let menus = self.popout_menu_scene.as_ref().map(|(id, _)| *id);
        if let Some(texture) = texture.filter(|_| frame.visible) {
            let (device, queue) = (self.gpu.map.device.clone(), self.gpu.map.queue.clone());
            let map_clip = PixelClip { x: 0, y: bar, width: frame.size[0], height: frame.size[1] - bar };
            let mut layers: Vec<Layer<'_>> = Vec::new();
            if open {
                layers.push(Layer::Map { pass: &mut self.map, clip: Some(map_clip) });
            }
            if !apart {
                if let Some(id) = menus {
                    layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![id]), clip: None });
                }
                if let Some(chrome) = self.popout_chrome.as_mut() {
                    layers.push(Layer::Chrome(chrome));
                }
            }
            let renderers = if !apart && menus.is_some() { vec![&mut self.renderer] } else { Vec::new() };
            let passes = DrawPasses { canvas_clear: Some(scene_controls::paint::canvas(&self.tokens)), renderers, layers };
            let drawn = DrawLayout::screen(frame.size, chrome_ppp).and_then(|layout| crate::headless::draw::draw_frame(&device, &queue, &DrawTarget { texture, layout, frame: app_capture::capture::FrameKey::screen(self.counts.frames) }, passes));
            match drawn {
                Ok(_) => output.drawn = true,
                Err(why) => self.post(About::Fact(FRAME.into()), undrawn("The pop-out map", &why), Dismissal::ByUser),
            }
        }
        if apart {
            self.draw_popout_overlay(frame.size, (chrome_ppp, frame.pixels_per_point), menus);
        }
        output
    }

    fn paint_popout_menus(&mut self, size: [u32; 2], pixels_per_point: f32) {
        let Some(chrome) = self.popout_chrome.as_ref() else { return };
        if !chrome.has_menus() && self.popout_menu_scene.is_none() {
            return;
        }
        let collected = self.collected();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art).collecting(&collected);
        let (build, wants) = chrome.build_menus(&cx, pixels_per_point);
        let placement = scene_render::Placement { rect: scene_marks::Rect::new(0.0, 0.0, size[0] as f32, size[1] as f32), layer: scene_render::Layer::Detached };
        if self.popout_menu_scene.is_none()
            && let Ok(id) = self.renderer.add_widget(placement)
        {
            self.popout_menu_scene = Some((id, scene_marks::Scene::new()));
        }
        let Some((id, scene)) = self.popout_menu_scene.as_mut() else { return };
        let _ = self.renderer.set_placement(*id, placement);
        scene.reconcile(build, scene_marks::Fades::NONE);
        let patch = scene.patch();
        if !patch.is_empty()
            && let Err(why) = self.renderer.apply(*id, &patch)
        {
            self.post(About::Fact(FRAME.into()), why.to_string(), Dismissal::ByUser);
        }
        self.frame_wants.extend(wants);
    }

    fn draw_popout_overlay(&mut self, size: [u32; 2], (scale, window): (f32, f32), menus: Option<scene_render::WidgetId>) {
        use crate::headless::draw::{DrawLayout, DrawPasses, DrawTarget, Layer, PixelClip};
        let map_scale = window;
        let apart = self.map.apart_bounds().map(|rect| scene_marks::Rect::new(rect.left(), rect.top(), rect.right(), rect.bottom())).and_then(|rect| PixelClip::from_points(rect, map_scale).intersect_target(size));
        let Some(chrome) = self.popout_chrome.as_mut() else { return };
        let bounds = PixelClip::union(chrome.drawn_bounds().and_then(|rect| PixelClip::from_points(rect, scale).intersect_target(size)), apart);
        let held = self.overlaying.as_ref().and_then(|held| held.drawn);
        let Some(dirty) = PixelClip::union(bounds, held) else { return };
        let (device, queue) = (self.gpu.map.device.clone(), self.gpu.map.queue.clone());
        if self.overlaying.as_ref().is_none_or(|held| [held.texture.width(), held.texture.height()] != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("full-screen controls"),
                size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.gpu.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            self.overlaying = Some(Overlaying { texture, drawn: None });
        }
        let Some(held) = self.overlaying.as_mut() else { return };
        let mut apart_pass = crate::headless::draw::MapApart(&mut self.map);
        let mut layers: Vec<Layer<'_>> = vec![Layer::Sprite { pass: &mut apart_pass, clip: None }];
        if let Some(id) = menus {
            layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![id]), clip: None });
        }
        layers.push(Layer::Chrome(chrome));
        let passes = DrawPasses { canvas_clear: Some(scene_style::Colour::TRANSPARENT), renderers: vec![&mut self.renderer], layers };
        let drawn = DrawLayout::screen(size, scale).and_then(|layout| crate::headless::draw::draw_frame(&device, &queue, &DrawTarget { texture: &held.texture, layout, frame: app_capture::capture::FrameKey::screen(self.counts.frames) }, passes));
        if let Err(why) = drawn {
            self.post(About::Fact(FRAME.into()), undrawn("The full-screen controls", &why), Dismissal::ByUser);
            return;
        }
        match crate::headless::read_premultiplied(&self.gpu, &held.texture, dirty) {
            Ok(bgra) => {
                held.drawn = bounds;
                self.overlay_pixels = Some(crate::overlay_window::Pixels { surface: size, dirty: crate::overlay_window::Painted { origin: [dirty.x, dirty.y], size: [dirty.width, dirty.height] }, bgra });
            }
            Err(why) => self.post(About::Fact(FRAME.into()), format!("The full-screen controls couldn’t be read back: {why}"), Dismissal::ByUser),
        }
    }

    pub fn take_popout_window_asks(&mut self) -> Vec<crate::chrome::WindowAsk> {
        std::mem::take(&mut self.popout_window_asks)
    }

    fn central_pixels(&self) -> Option<crate::headless::draw::PixelClip> {
        let area = pixels(self.central, self.pixels_per_point);
        (area.width() >= 1.0 && area.height() >= 1.0).then(|| crate::headless::draw::PixelClip { x: area.x0.max(0.0) as u32, y: area.y0.max(0.0) as u32, width: area.width() as u32, height: area.height() as u32 })
    }

    fn details_shown(&self) -> bool {
        matches!(self.app.page(), Location::Map | Location::Analytics) && self.app.campaigns().shown().is_some()
    }

    fn battles_pass(&mut self, dt: f64) {
        use crate::details::battle;
        if !self.details_shown() {
            return;
        }
        let saved = self.app.settings().value().windows.battle.clone();
        for want in self.battles.follow(self.app.details(), &mut self.renderer, &saved) {
            self.link_battle(want);
        }
        for want in self.battles.follow_courses(self.app.details()) {
            self.load_battle_course(want);
        }
        for want in self.battles.follow_rows() {
            self.walk_battle(want);
        }
        for (id, rect) in self.battles.take_resizes() {
            self.act(AppEvent::Details(DetailsEvent::Resize { id, rect }));
        }
        self.battle_art.extend(self.battles.take_freed_art());
        for want in self.battles.follow_backdrops() {
            self.draw_backdrop(want);
        }
        if self.battles.advance(dt) {
            self.due_for("battle playing", 1.0 / 60.0);
            self.redraw = true;
        }
        let ppp = self.pixels_per_point;
        let mut closing = Vec::new();
        for id in self.battles.ids() {
            let format = self.gpu.format;
            let wake = Arc::clone(&self.wake);
            let Some(held) = self.battles.get_mut(id) else { continue };
            held.caught();
            let open = held.selection().is_some() && held.clock.is_some();
            if !open {
                held.view = None;
                held.presented = None;
                continue;
            }
            let Some(chosen) = held.selection().and_then(battle::battle_of) else { continue };
            if held.view.as_ref().is_some_and(|view| !self.map.holds(view) || view.battle() != chosen) {
                held.view = None;
            }
            if held.view.is_none() {
                match self.map.battle(chosen, format, move || wake()) {
                    Ok(view) => held.view = Some(view),
                    Err(why) => {
                        held.note = Some(app_base::map::battle_unavailable(self.app.map().state(), why));
                        continue;
                    }
                }
            }
            if !held.wants_view() {
                held.note = None;
                continue;
            }
            let (Some(selection), Some(clock), Some(body)) = (held.selection(), held.clock.as_ref(), held.body()) else { continue };
            let request = match battle::request(selection, clock, held.ending.as_ref()) {
                Ok(request) => request,
                Err(why) => {
                    held.note = Some(why);
                    continue;
                }
            };
            let pointer = held.pointer.take();
            let size = [body.width().max(1.0) as u32, body.height().max(1.0) as u32];
            let Some(view) = held.view.as_mut() else { continue };
            let out = view.frame(&request, size, ppp * held.arranged.map_or(1.0, |arranged| arranged.scale), pointer);
            if let Some((hour, sequence)) = out.presented {
                held.presented = Some((hour, sequence));
                if let Some(clock) = held.clock.as_mut() {
                    clock.acknowledge(hour, sequence);
                }
            }
            if out.native.is_some() && held.native != out.native {
                held.native = out.native;
                self.redraw = true;
            }
            held.failed = out.failed;
            held.note = out.note;
            crate::missing::log_changed("battle window", &held.notes, &out.notes);
            if let Some(why) = &out.missing {
                crate::missing::met("Battle window", why, Some(request.hour));
            }
            held.notes = out.notes;
            held.hover = out.hover;
            if out.close {
                closing.push(id);
            }
            if let Some(after) = out.repaint {
                self.due_for("battle window", after.as_secs_f64());
            }
        }
        for id in closing {
            self.act(AppEvent::Details(DetailsEvent::Close(id)));
        }
    }

    fn draw_backdrop(&mut self, want: crate::details::battle::WantedBackdrop) {
        let (Some((recording, branch)), Some([x, z])) = (self.app.campaigns().shown(), self.map.sea_anchor(want.key.province)) else {
            self.battles.backdrop_waits(want.id);
            return;
        };
        let extent = branch.extent;
        let config = app_state::export::ExportConfig { output: app_state::export::Output::Picture, at: f64::from(want.hour), width: want.key.size[0], height: want.key.size[1], date_stamp: false, ..app_state::export::ExportConfig::new(extent) };
        let place = app_state::map::Place { x, z, height: crate::details::battle::BACKDROP_HEIGHT };
        let framed = app_state::export::Framed { reader: app_state::export::ReaderBinding::shown(self.app.campaigns()), hour: want.hour, place: Some(place), map: Box::new(self.app.map_options()), ..app_state::export::Framed::default() };
        let job = app_state::export::Job { recording: recording.id.clone(), branch: want.branch, extent, target: app_state::export::Target::Map, config, destination: Some(std::env::temp_dir().join("battle-backdrop.png")), framed };
        let (Ok(inputs), Some(reader)) = (self.export_inputs(&job), self.export_reader(&job)) else {
            self.battles.backdrop_waits(want.id);
            return;
        };
        let (device, text, art, published) = (crate::export::Device::of(&self.gpu), Arc::clone(&self.text), self.art.loader(), Arc::clone(&self.published));
        self.export_jobs += 1;
        let work = video_export::Work { job: self.export_jobs, generation: 1 };
        let (id, key, hour) = (want.id, want.key, want.hour);
        let previews = self.previews.clone();
        self.pool.run_named(
            "battle backdrop".to_owned(),
            move || {
                let result = (|| {
                    let preview = previews.begin()?;
                    let recipe = crate::export::freeze(inputs, &reader)?;
                    let run = crate::export::Run { recipe: &recipe, reader: &reader, device: &device, text, art, published: &published, worker: None, control: &preview.control, work };
                    crate::export::preview(&run, video_export::schedule::frame_plan::PreviewTarget::AxisHour(hour))
                })();
                Done::BattleBackdrop { id, key, result }
            },
            move |why| Done::BattleBackdrop { id, key, result: Err(why) },
        );
    }

    fn backdrop_drawn(&mut self, id: app_state::details::DetailId, key: crate::details::battle::BackdropKey, shot: &app_capture::Shot) {
        let queue = self.gpu.queue().clone();
        let mut tiles = Vec::new();
        for (y0, x0, w, h) in crate::details::battle::backdrop_tiles([shot.width, shot.height]) {
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for row in y0..y0 + h {
                let start = ((row * shot.width + x0) * 4) as usize;
                rgba.extend_from_slice(&shot.rgba[start..start + (w * 4) as usize]);
            }
            let art = self.battle_art.pop().unwrap_or_else(|| self.art.reserve());
            match self.renderer.set_art(&queue, art, "battle backdrop", w, h, &rgba) {
                Ok(()) => tiles.push((scene_marks::Rect::new(x0 as f32, y0 as f32, (x0 + w) as f32, (y0 + h) as f32), art)),
                Err(why) => {
                    self.battle_art.push(art);
                    crate::missing::met("Battle backdrop", &why.to_string(), None);
                }
            }
        }
        let old = self.battles.backdrop_drawn(id, crate::details::battle::Backdrop { key, tiles });
        self.battle_art.extend(old);
        self.redraw = true;
    }

    fn walk_battle(&mut self, want: crate::details::battle::WantedRows) {
        let Some(role) = self.app.campaigns().shown_role() else { return };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else { return };
        let id = want.id;
        self.pool.run_each("battle rows".to_owned(), move |emit| {
            let native = reader.native();
            let facts = match native.facts(want.branch) {
                Ok(facts) => facts,
                Err(why) => return emit(Done::BattleRows { id, result: Err(why) }),
            };
            let region = want.province.and_then(|province| facts.definitions.province_strategic_region(province).ok().flatten());
            let walk = crate::details::battle_rows::Walk { kind: want.kind, combat: want.combat, branch: want.branch, hours: want.hours, region };
            let frames = viewer::embed::reader_frames::Frames::new(native.reader(), native.choices().clone());
            native.scoped(|| {
                crate::details::battle_rows::walk(&frames, &walk, &facts.names, |rows| {
                    emit(Done::BattleRows { id, result: Ok(rows) });
                    true
                });
            });
        });
    }

    fn hover_reads_pass(&mut self) {
        if self.app.page() != Location::Analytics {
            self.naval_hover.hover(None);
            self.naval_hover_key = None;
            return;
        }
        let hovered = self.dashboard.tooltips().into_iter().find_map(|(at, _)| {
            let detail = self.dashboard.hovered_detail(at)?;
            (detail.detail.as_ref() == crate::details::battle::NAVAL).then_some(detail)
        });
        let Some(hovered) = hovered else {
            self.naval_hover.hover(None);
            self.naval_hover_key = None;
            return;
        };
        let owner = app_state::details::Owner::Hover { placement: hovered.placement, key: hovered.row_key };
        self.naval_hover.hover(Some(&owner));
        let key = app_state::details::ReadKey {
            owner,
            descriptor: native_naval::detail::naval_battle::BATTLE_DETAILS.name.to_owned(),
            parameters: hovered.subject.to_string(),
            hours: (hovered.hour, hovered.hour),
        };
        self.naval_hover_key = Some((hovered.placement, key.clone()));
        let Some(ticket) = self.naval_hover.want(key) else { return };
        let Some(role) = self.app.campaigns().shown_role() else { return };
        let Some((_, branch)) = self.app.campaigns().shown() else { return };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else { return };
        let (branch, subject, hour) = (branch.id, hovered.subject.to_string(), hovered.hour);
        self.pool.run(
            move || {
                let read = match reader.logs(branch).and_then(|store| {
                        let descriptor = &native_naval::detail::naval_battle::BATTLE_DETAILS;
                        let mut read_page = |h: i32, ask: dataset::log_read::Ask| crate::details::battle::read_log(&store, descriptor, h, ask);
                        crate::details::battle::read_naval_detail(&subject, hour, &mut read_page)
                    }) {
                    Ok(Some(detail)) => app_state::details::Read::Ready(Arc::new(detail)),
                    Ok(None) => app_state::details::Read::Empty,
                    Err(why) => app_state::details::Read::Failed(why),
                };
                Done::NavalHover { ticket, read }
            },
            move |why| Done::NavalHover { ticket, read: app_state::details::Read::Failed(why) },
        );
    }

    fn link_battle(&mut self, want: crate::details::battle::Wanted) {
        let Some(role) = self.app.campaigns().shown_role() else { return };
        let Some((recording, branch)) = self.app.campaigns().shown() else { return };
        let (Some(reader), Some(span)) = (self.readers.get(&role).map(Arc::clone), game_model::battle_link::HourSpan::new(branch.extent.first, branch.extent.last)) else { return };
        let scope = game_model::battle_link::Scope::new(recording.revision.clone(), branch.id);
        let (id, branch) = (want.id, branch.id);
        if want.sinking {
            self.pool.run(
                move || {
                    let resolved = reader.logs(branch).and_then(|store| {
                            let sinkings_desc = &native_naval::sinkings_log::SINKINGS_LOG;
                            let links_desc = &native_naval::battle_link::BATTLE_LINKS;
                            let mut read_sinkings = |hour: i32, ask: dataset::log_read::Ask| crate::details::battle::read_log(&store, sinkings_desc, hour, ask);
                            let mut read_links = |hour: i32, ask: dataset::log_read::Ask| crate::details::battle::read_log(&store, links_desc, hour, ask);
                            crate::details::battle::resolve_sinking(&want.subject, &scope, want.as_of, span, &mut read_sinkings, &mut read_links)
                        });
                    Done::SinkingResolved { id, result: resolved }
                },
                move |why| Done::SinkingResolved { id, result: Err(why) },
            );
            return;
        }
        self.pool.run(
            move || {
                let linked = reader.logs(branch).and_then(|store| {
                    let descriptor = crate::details::battle::links(want.kind);
                    let mut read = |hour: i32, ask: dataset::log_read::Ask| crate::details::battle::read_log(&store, descriptor, hour, ask);
                    crate::details::battle::resolve(want.kind, &want.subject, &scope, want.as_of, span, &mut read)
                });
                Done::BattleLinked { id, result: linked }
            },
            move |why| Done::BattleLinked { id, result: Err(why) },
        );
    }

    fn load_battle_course(&mut self, want: crate::details::battle::WantedCourse) {
        let Some(role) = self.app.campaigns().shown_role() else { return };
        let Some((_, branch)) = self.app.campaigns().shown() else { return };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else { return };
        let (id, branch) = (want.id, branch.id);
        match want.kind {
            game_model::battle_link::BattleKind::Land => {
                self.pool.run(
                    move || {
                        let course = reader.logs(branch).and_then(|store| {
                                let descriptor = &native_land::detail::land_battle::BATTLE_DETAILS;
                                let mut read = |hour: i32, ask: dataset::log_read::Ask| crate::details::battle::read_log(&store, descriptor, hour, ask);
                                crate::details::battle::read_land_course(&want.subject, want.as_of, &mut read)
                            });
                        Done::LandCourse { id, result: course }
                    },
                    move |why| Done::LandCourse { id, result: Err(why) },
                );
            }
            game_model::battle_link::BattleKind::Naval => {
                self.pool.run(
                    move || {
                        let detail = reader.logs(branch).and_then(|store| {
                                let descriptor = &native_naval::detail::naval_battle::BATTLE_DETAILS;
                                let mut read = |hour: i32, ask: dataset::log_read::Ask| crate::details::battle::read_log(&store, descriptor, hour, ask);
                                crate::details::battle::read_naval_detail(&want.subject, want.as_of, &mut read)
                            });
                        Done::NavalDetail { id, result: detail }
                    },
                    move |why| Done::NavalDetail { id, result: Err(why) },
                );
            }
        }
    }

    fn press_battle(&mut self, id: app_state::details::DetailId, hit: crate::details::battle::Hit) {
        use crate::details::battle::Hit;
        match hit {
            Hit::Close => self.act(AppEvent::Details(DetailsEvent::Close(id))),
            _ => {
                let mut saved = None;
                if let Some(held) = self.battles.get_mut(id)
                    && held.press(hit)
                    && crate::details::battle::Held::saves(hit)
                {
                    saved = Some(held.saved(&self.app.settings().value().windows.battle));
                }
                if let Some(battle) = saved {
                    let mut next = self.app.settings().value().clone();
                    next.windows.battle = battle;
                    self.act(AppEvent::Settings(next));
                }
                self.act(AppEvent::Details(DetailsEvent::Raise(id)));
            }
        }
        self.redraw = true;
    }

    fn battle_input(&mut self, id: app_state::details::DetailId, event: &egui::Event) {
        if matches!(event, egui::Event::PointerButton { pressed: true, .. })
            && let Some(held) = self.battles.get_mut(id)
        {
            held.keys = false;
        }
        use crate::details::battle::{Hit, Side};
        let ppp = self.pixels_per_point;
        let px = |at: egui::Pos2| [at.x * ppp, at.y * ppp];
        let lent = self.lent.as_ref().is_some_and(|(lent, _)| *lent == id);
        let on_map = lent && self.battles.get(id).is_some_and(|held| held.side == Side::Map && !held.collapsed);
        let pressed_game = self.battle_pressed.is_some_and(|(pressed, hit)| pressed == id && hit == Hit::Game);
        match event {
            egui::Event::PointerButton { pos, button, pressed: true, modifiers } => {
                for popup in self.app.details().windows().iter().filter(|window| window.fit == app_state::details::Fit::Popup && window.id != id).map(|window| window.id).collect::<Vec<_>>() {
                    self.act(AppEvent::Details(DetailsEvent::Close(popup)));
                }
                self.act(AppEvent::Details(DetailsEvent::Raise(id)));
                let hit = self.battle_hit(id, px(*pos));
                self.battle_pressed = hit.map(|hit| (id, hit));
                let primary = *button == egui::PointerButton::Primary;
                match hit {
                    Some(Hit::Title) if primary => self.routing.drag = Some((id, *pos)),
                    Some(Hit::Scrub) if primary => {
                        if let Some(held) = self.battles.get_mut(id) {
                            held.scrubbing = true;
                            held.scrub_to(px(*pos)[0]);
                        }
                    }
                    Some(Hit::Body) if on_map => self.battle_map_input(event),
                    Some(Hit::Game) if primary => {
                        if let Some(held) = self.battles.get_mut(id) {
                            held.point(Some(px(*pos)), Some(true), 0.0, *modifiers);
                        }
                    }
                    _ => {}
                }
            }
            egui::Event::PointerButton { pos, button, pressed: false, modifiers } => {
                self.routing.drag = None;
                let hit = self.battle_hit(id, px(*pos));
                let pressed = self.battle_pressed.take();
                if let Some(held) = self.battles.get_mut(id) {
                    held.scrubbing = false;
                    if *button == egui::PointerButton::Primary && pressed.is_some_and(|(_, hit)| hit == Hit::Game) {
                        held.point(Some(px(*pos)), Some(false), 0.0, *modifiers);
                    }
                }
                if on_map {
                    self.battle_map_input(event);
                }
                if let Some((pressed, at)) = pressed
                    && pressed == id
                    && hit == Some(at)
                    && crate::details::battle::presses(at)
                {
                    self.press_battle(id, at);
                }
            }
            egui::Event::PointerMoved(at) => {
                if let Some((dragged, from)) = self.routing.drag
                    && dragged == id
                {
                    let delta = *at - from;
                    self.routing.drag = Some((id, *at));
                    self.act(AppEvent::Details(DetailsEvent::Drag { id, dx: delta.x, dy: delta.y }));
                } else {
                    let hit = self.battle_hit(id, px(*at));
                    if on_map && hit == Some(Hit::Body) {
                        self.battle_map_input(event);
                    }
                    if let Some(held) = self.battles.get_mut(id) {
                        held.hover_pane(Some(px(*at)));
                        if held.scrubbing {
                            held.scrub_to(px(*at)[0]);
                        } else if hit == Some(Hit::Game) || pressed_game {
                            held.point(Some(px(*at)), None, 0.0, egui::Modifiers::NONE);
                        } else {
                            held.point(None, None, 0.0, egui::Modifiers::NONE);
                        }
                    }
                }
            }
            egui::Event::PointerGone => {
                if let Some(held) = self.battles.get_mut(id) {
                    held.point(None, None, 0.0, egui::Modifiers::NONE);
                    held.hover_pane(None);
                }
                if lent {
                    self.battle_map_input(event);
                }
            }
            egui::Event::MouseWheel { unit, delta, modifiers, .. } => {
                let at = self.routing.pointer.map(px);
                let hit = at.and_then(|at| self.battle_hit(id, at));
                match hit {
                    Some(Hit::Game) => {
                        if let Some(held) = self.battles.get_mut(id) {
                            held.point(at, None, delta.y, *modifiers);
                        }
                    }
                    Some(Hit::Body) if on_map => self.battle_map_input(event),
                    _ => {
                        let line = self.measures.battle_line;
                        if let Some(held) = self.battles.get_mut(id) {
                            let page = held.pane().map_or(line, |pane| pane.height());
                            match unit {
                                egui::MouseWheelUnit::Point => held.scroll_by(-delta.y * ppp),
                                egui::MouseWheelUnit::Line => held.scroll_smooth_by(-delta.y * line),
                                egui::MouseWheelUnit::Page => held.scroll_smooth_by(-delta.y * page),
                            }
                            held.hover_pane(at);
                        }
                    }
                }
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => self.battle_key(id, *key, *modifiers),
            _ => {}
        }
        self.redraw = true;
    }

    fn battle_hit(&self, id: app_state::details::DetailId, px: [f32; 2]) -> Option<crate::details::battle::Hit> {
        self.battles.at(self.app.details(), px).filter(|(_, over, _)| *over == id).map(|(_, _, hit)| hit)
    }

    fn battle_map_input(&mut self, event: &egui::Event) {
        let event = in_map_points(event.clone(), self.map_points());
        self.map.input(event);
    }

    fn battle_key(&mut self, id: app_state::details::DetailId, key: egui::Key, modifiers: egui::Modifiers) {
        use egui::Key;
        let nudge = app_state::details::NUDGE;
        let focus = self.battles.get(id).and_then(|held| held.focus);
        match key {
            Key::Escape => self.act(AppEvent::Details(DetailsEvent::Escape)),
            Key::Tab => {
                let inside = self.battles.get_mut(id).is_some_and(|held| held.focus_next(modifiers.shift));
                if !inside {
                    self.act(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
                }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if modifiers.ctrl => {
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-nudge, 0.0),
                    Key::ArrowRight => (nudge, 0.0),
                    Key::ArrowUp => (0.0, -nudge),
                    _ => (0.0, nudge),
                };
                self.act(AppEvent::Details(DetailsEvent::Drag { id, dx, dy }));
            }
            Key::Home if modifiers.ctrl => self.act(AppEvent::Details(DetailsEvent::Home(id))),
            Key::Enter | Key::Space if focus.is_some_and(crate::details::battle::presses) => {
                if let Some(hit) = focus {
                    self.press_battle(id, hit);
                }
            }
            _ => {
                let play = app_state::keys::Chord::of(crate::input::key(key), crate::input::mods(modifiers)).is_some_and(|chord| self.app.keymap().chords(app_state::keys::Action::Play).contains(&chord));
                if let Some(held) = self.battles.get_mut(id) {
                    held.key(key, modifiers.shift, play);
                }
            }
        }
        self.redraw = true;
    }

    pub(crate) fn any_scrolling(&self) -> bool {
        self.chrome.scrolling()
            || self.chrome.scrolled_this_frame()
            || self.seen.pending_access_sync()
            || self.chrome.chrome_scrolling()
            || self.dashboard.scrolling()
            || (self.details_shown() && (self.details.scrolling() || self.battles.scrolling() || self.leaders.scrolling()))
    }

    fn details_pass(&mut self, location: Location, dt: f64) {
        let eps = scene_style::scroll_eps(self.pixels_per_point);
        let detail_reduced = self.look.reduced || !self.details_shown();
        let detail_scrolling = self.details.tick_scroll(dt as f32, detail_reduced, eps)
            | self.battles.tick_scroll(dt as f32, detail_reduced, eps)
            | self.leaders.tick_scroll(dt as f32, detail_reduced, eps);
        if detail_scrolling {
            self.due_for("detail scroll", 0.0);
            self.redraw = true;
        }
        if let Some(hour) = self.app.sample().map(|sample| sample.hour())
            && self.app.details().windows().iter().any(|window| window.clock == app_state::details::Clock::Playhead && window.hour != hour)
        {
            self.act(AppEvent::Details(DetailsEvent::Playhead(hour)));
        }
        let viewport = app_state::details::Area::new(self.central.min.x, self.central.min.y, self.central.width(), self.central.height());
        if viewport.w > 0.0 && viewport.h > 0.0 && self.app.details().viewport() != Some(viewport) && matches!(location, Location::Map | Location::Analytics) {
            self.act(AppEvent::Details(DetailsEvent::Viewport(viewport)));
        }
        let view = pixels(self.central, self.pixels_per_point);
        let countries = self.countries_shown().map(|((_, list), _)| Arc::clone(list));
        let country_rev = countries.as_ref().map_or(0, |list| (list.as_ptr() as usize as u64) ^ (list.len() as u64));
        let resolve_country = |slot: u32| -> Option<crate::details::battle::Country> {
            countries
                .as_deref()?
                .iter()
                .find(|country| country.slot == slot)
                .map(|country| crate::details::battle::Country { name: country.display_name().unwrap_or(&country.tag).to_owned(), art: country.art.clone() })
        };
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).with_art(&self.art);
        let synced = self.details.sync(self.app.details(), view, &mut self.renderer, &cx, self.pixels_per_point, &self.reader_windows).and_then(|()| {
            let lent = self.lent.as_ref().map(|(id, _)| *id);
            self.battles.set_reduced(self.look.reduced);
            self.battles.sync(
                self.app.details(),
                view,
                &mut self.renderer,
                &self.tokens,
                &*self.text,
                &self.art,
                self.pixels_per_point,
                self.revision,
                lent,
                self.map.is_open(),
                &resolve_country,
                country_rev,
            )
        }).and_then(|()| self.games.sync(self.app.details(), view, &mut self.renderer, &self.tokens, &self.styles, &*self.text, self.pixels_per_point, self.revision))
            .and_then(|()| {
                let shown = self.app.campaigns().shown();
                let pages = self.app.pages();
                let window_shown = self.app.details().shown();
                self.leaders.set_columns(self.app.settings().value().windows.dossier_columns);
                self.leaders.sync(
                    self.app.details(),
                    view,
                    &mut self.renderer,
                    &self.tokens,
                    &self.styles,
                    &*self.text,
                    &self.art,
                    self.pixels_per_point,
                    self.revision,
                    &|tag: &str| countries.as_deref()?.iter().find(|country| country.tag == tag).map(|country| country.display_name().unwrap_or(&country.tag).to_owned()),
                    |window, held| crate::details::leaders::plan_pin(&held.subject, window.clock == app_state::details::Clock::Playhead, held.hour, window.from, window_shown, shown, pages),
                )
            });
        if let Err(why) = synced {
            self.post(About::Fact(FRAME.into()), format!("A detail window couldn’t be drawn: {why}"), Dismissal::ByUser);
        }
        if self.battles.animating() {
            self.due_for("battle motion", 1.0 / 60.0);
            self.redraw = true;
        }
        for (id, rect) in self.leaders.take_resizes() {
            self.act(AppEvent::Details(DetailsEvent::Resize { id, rect }));
            self.redraw = true;
        }
    }

    pub fn detail_census(&self) -> crate::details::Census {
        let (rows, battles, games, leaders) = (self.details.census(), self.battles.census(), self.games.census(), self.leaders.census());
        crate::details::Census {
            windows: rows.windows + battles.windows + games.windows + leaders.windows,
            targets: rows.targets + battles.targets + games.targets + leaders.targets,
            gpu_bytes: rows.gpu_bytes + battles.gpu_bytes + games.gpu_bytes + leaders.gpu_bytes,
            cpu_bytes: rows.cpu_bytes + battles.cpu_bytes + games.cpu_bytes + leaders.cpu_bytes,
        }
    }

    fn leaders_pass(&mut self) {
        if !self.details_shown() {
            return;
        }
        for want in self.leaders.follow(self.app.details(), &mut self.renderer) {
            self.read_leader(want);
        }
    }

    fn reader_windows_pass(&mut self) {
        let Some(role) = self.app.campaigns().shown_role() else { return };
        let Some((_, branch)) = self.app.campaigns().shown() else { return };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else { return };
        let branch = branch.id;
        for job in self.reader_windows.follow(self.app.details()) {
            let reader = Arc::clone(&reader);
            let (id, ticket, hour) = (job.id, job.ticket, job.hour);
            let title = crate::details::reader::title(&job.endpoint).unwrap_or_default();
            self.pool.run(
                move || {
                    let _unheld = reader.unheld.enter();
                    let _within = widget_core::missing::within(title);
                    let (handle, facts, links) = crate::details::reader::run(&job, || reader.native().live(branch));
                    Done::ReaderWindow { id, ticket, handle, facts, links }
                },
                move |why| Done::ReaderWindow { id, ticket, handle: None, facts: crate::details::reader::missing(title, hour, &why), links: Vec::new() },
            );
        }
    }

    fn read_leader(&mut self, want: crate::details::leaders::Wanted) {
        let Some(role) = self.app.campaigns().shown_role() else { return };
        let Some((_, branch)) = self.app.campaigns().shown() else { return };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else { return };
        let (id, ticket, subject, hour, branch_id) = (want.id, want.ticket, want.subject, want.hour, branch.id);
        let Some(live) = self.leaders.reading(id, branch_id, || reader.native().window_live(branch_id)) else { return };
        self.pool.run(
            move || {
                let result = match live {
                    Ok(live) => crate::details::leaders::read_dossier(&live, &subject, hour),
                    Err(why) => app_state::details::Read::Failed(why),
                };
                Done::LeaderDossier { id, ticket, result }
            },
            move |why| Done::LeaderDossier { id, ticket, result: app_state::details::Read::Failed(why) },
        );
    }

    fn pin_leader(&mut self, id: app_state::details::DetailId) {
        let Some(window) = self.app.details().window(id).cloned() else { return };
        let Some((subject, hour)) = self.leaders.get(id).map(|held| (held.subject.clone(), held.hour)) else { return };
        let plan = crate::details::leaders::plan_pin(
            &subject,
            window.clock == app_state::details::Clock::Playhead,
            hour,
            window.from,
            self.app.details().shown(),
            self.app.campaigns().shown(),
            self.app.pages(),
        );
        match plan {
            Err(why) => {
                self.leaders.set_pin_notice(id, Some(why.clone()));
                self.announcement = Some(why.clone());
                self.post(About::Fact(DETAIL.into()), why, Dismissal::ByUser);
            }
            Ok(plan) => {
                let next_id = app_state::layout::fresh_placement(self.app.pages().placements());
                self.act(AppEvent::Pages(app_state::pages::PagesEvent::Add(plan.view.clone())));
                if let Some(added) = self.app.pages().placement(next_id).cloned() {
                    let configured = crate::details::leaders::configure_pinned(&added, &plan);
                    self.act(AppEvent::Frames(app_state::frame::FramesEvent::Set(next_id, app_state::layout::Change::Settings(Box::new(configured)))));
                    self.leaders.set_pin_notice(id, Some(crate::details::leaders::PINNED_NOTICE.to_owned()));
                    self.announcement = Some(crate::details::leaders::PINNED_NOTICE.to_owned());
                }
            }
        }
        self.redraw = true;
    }

    fn press_leader(&mut self, id: app_state::details::DetailId, hit: crate::details::leaders::Hit) {
        use crate::details::leaders::{Hit, Menu};
        if !matches!(hit, Hit::Gear | Hit::Columns(_)) {
            self.leaders.close_menu(id);
        }
        match hit {
            Hit::Close => self.act(AppEvent::Details(DetailsEvent::Close(id))),
            Hit::Gear => self.leaders.toggle_menu(id, Menu::Gear),
            Hit::Columns(columns) => {
                self.leaders.close_menu(id);
                if self.app.settings().value().windows.dossier_columns != columns {
                    let mut next = self.app.settings().value().clone();
                    next.windows.dossier_columns = columns;
                    self.act(AppEvent::Settings(next));
                }
                self.leaders.set_columns(columns);
            }
            Hit::Fold(fold) => self.leaders.toggle_fold(id, fold),
            Hit::Pin => self.pin_leader(id),
            Hit::Prev => {
                self.leaders.step_commander(id, -1);
            }
            Hit::Next => {
                self.leaders.step_commander(id, 1);
            }
            Hit::Retry => self.leaders.retry(id),
            Hit::Title | Hit::Body => {}
        }
        if hit != Hit::Close {
            self.act(AppEvent::Details(DetailsEvent::Raise(id)));
        }
        self.redraw = true;
    }

    fn leader_hit(&self, id: app_state::details::DetailId, px: [f32; 2]) -> Option<crate::details::leaders::Hit> {
        self.leaders.at(self.app.details(), px).filter(|(_, over, _)| *over == id).map(|(_, _, hit)| hit)
    }

    fn leader_input(&mut self, id: app_state::details::DetailId, event: &egui::Event) {
        if matches!(event, egui::Event::PointerButton { pressed: true, .. })
            && let Some(held) = self.leaders.get_mut(id)
        {
            held.keys = false;
        }
        use crate::details::leaders::Hit;
        let ppp = self.pixels_per_point;
        let px = |at: egui::Pos2| [at.x * ppp, at.y * ppp];
        match event {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => {
                for popup in self.app.details().windows().iter().filter(|window| window.fit == app_state::details::Fit::Popup && window.id != id).map(|window| window.id).collect::<Vec<_>>() {
                    self.act(AppEvent::Details(DetailsEvent::Close(popup)));
                }
                self.act(AppEvent::Details(DetailsEvent::Raise(id)));
                let hit = self.leader_hit(id, px(*pos));
                if hit.is_none_or(|hit| !hit.presses()) && self.leaders.close_menu(id) {
                    self.redraw = true;
                }
                self.leader_pressed = hit.map(|hit| (id, hit));
                if hit == Some(Hit::Title) {
                    self.routing.drag = Some((id, *pos));
                }
            }
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => {
                self.routing.drag = None;
                let hit = self.leader_hit(id, px(*pos));
                if let Some((pressed, at)) = self.leader_pressed.take()
                    && pressed == id
                    && hit == Some(at)
                    && at.presses()
                {
                    self.press_leader(id, at);
                }
            }
            egui::Event::PointerMoved(at) => {
                if self.leaders.hover(id, Some(px(*at))) {
                    self.redraw = true;
                }
                if let Some((dragged, from)) = self.routing.drag
                    && dragged == id
                {
                    let delta = *at - from;
                    self.routing.drag = Some((id, *at));
                    self.act(AppEvent::Details(DetailsEvent::Drag { id, dx: delta.x, dy: delta.y }));
                    self.redraw = true;
                }
            }
            egui::Event::MouseWheel { unit, delta, .. } => {
                let step = self.measures.dossier_line;
                match unit {
                    egui::MouseWheelUnit::Point => {
                        self.leaders.scroll_by(id, -delta.y * ppp);
                    }
                    egui::MouseWheelUnit::Line => {
                        self.leaders.scroll_smooth_by(id, -delta.y * step);
                    }
                    egui::MouseWheelUnit::Page => {
                        let page = self.app.details().window(id).map_or(step, |window| window.rect.h * ppp);
                        self.leaders.scroll_smooth_by(id, -delta.y * page);
                    }
                }
                self.redraw = true;
            }
            egui::Event::PointerGone => {
                if self.leaders.hover(id, None) {
                    self.redraw = true;
                }
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => self.leader_key(id, *key, *modifiers),
            _ => {}
        }
    }

    fn leader_key(&mut self, id: app_state::details::DetailId, key: egui::Key, modifiers: egui::Modifiers) {
        use egui::Key;
        let nudge = app_state::details::NUDGE;
        let step = self.measures.dossier_line;
        let focus = self.leaders.get(id).and_then(|held| held.focus);
        match key {
            Key::Escape => {
                if !self.leaders.close_menu(id) {
                    self.act(AppEvent::Details(DetailsEvent::Escape));
                }
            }
            Key::Tab => {
                let inside = self.leaders.get_mut(id).is_some_and(|held| held.focus_next(modifiers.shift));
                if !inside {
                    self.act(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
                }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if modifiers.ctrl => {
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-nudge, 0.0),
                    Key::ArrowRight => (nudge, 0.0),
                    Key::ArrowUp => (0.0, -nudge),
                    _ => (0.0, nudge),
                };
                self.act(AppEvent::Details(DetailsEvent::Drag { id, dx, dy }));
            }
            Key::Home if modifiers.ctrl => self.act(AppEvent::Details(DetailsEvent::Home(id))),
            Key::ArrowDown => {
                self.leaders.scroll_by(id, step);
            }
            Key::ArrowUp => {
                self.leaders.scroll_by(id, -step);
            }
            Key::PageDown | Key::PageUp => {
                let page = self.app.details().window(id).map_or(step, |window| window.rect.h * self.pixels_per_point - step);
                self.leaders.scroll_by(id, if key == Key::PageDown { page } else { -page });
            }
            Key::Home => self.leaders.scroll_to(id, 0.0),
            Key::End => {
                self.leaders.scroll_by(id, f32::MAX / 4.0);
            }
            Key::Enter | Key::Space => {
                if let Some(hit) = focus.filter(|hit| hit.presses()) {
                    self.press_leader(id, hit);
                }
            }
            _ => {}
        }
        self.redraw = true;
    }

    fn collected(&self) -> Vec<Arc<str>> {
        let mut keys = Vec::new();
        for placement in self.app.pages().placements() {
            for (option, value) in &placement.options {
                if let app_state::layout::OptionValue::Rows(rows) = value {
                    keys.extend(rows.iter().map(|key| Arc::from(widget_core::ctx::collected_key(&placement.view.kind, option, key))));
                }
            }
        }
        keys
    }

    fn withheld_details(&self) -> &'static [&'static str] {
        let native = self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role)).is_some();
        crate::details::withheld_from_rows(native)
    }

    fn open_detail(&mut self, placement: Option<app_state::layout::PlacementId>, open: widget_core::family::Open) {
        let (endpoint, subject) = (open.endpoint.0.to_string(), open.subject.0.to_string());
        let Some(spec) = crate::details::spec(&endpoint).filter(|_| !self.withheld_details().contains(&endpoint.as_str())) else {
            self.post(About::NotBuilt(format!("detail:{endpoint}")), crate::details::not_built(&endpoint, &subject), Dismissal::ByUser);
            return;
        };
        let Some((recording, branch)) = self.app.campaigns().shown() else { return };
        let shown = app_state::details::Shown { recording: recording.id.clone(), revision: recording.revision.clone(), branch: branch.id };
        let playhead = self.app.sample().map(|sample| sample.hour());
        let source_time = placement.and_then(|p| self.app.pages().placement(p)).map(|p| p.time);
        let clock = match source_time {
            None | Some(app_state::layout::TimeMode::Follow) if !crate::details::keeps_its_hour(&endpoint) => app_state::details::Clock::Playhead,
            _ => app_state::details::Clock::Fixed,
        };
        let pinned = match source_time {
            Some(app_state::layout::TimeMode::Pin(pinned)) => Some(pinned),
            Some(app_state::layout::TimeMode::Campaign) => Some(branch.extent.last),
            Some(app_state::layout::TimeMode::Range { to, .. }) => Some(to),
            _ => None,
        };
        let hour = match clock {
            app_state::details::Clock::Playhead => playhead,
            app_state::details::Clock::Fixed => open.hour.or(pinned).or(playhead),
        }
        .unwrap_or(branch.extent.first);
        if endpoint == crate::details::leaders::DETAIL
            && let Some(p) = placement
            && let Some(existing) = self.leaders.find_for_widget(self.app.details(), p)
        {
            self.leaders.switch_commander(existing, subject);
            self.act(AppEvent::Details(DetailsEvent::Raise(existing)));
            self.redraw = true;
            return;
        }
        let widget = placement.and_then(|placement| self.dashboard.widgets().iter().find(|widget| widget.placement == placement)).map(|widget| widget.rect);
        let source = open.source.map(|rect| {
            let points = self.points(self.dashboard.scrolled(widget.map_or(rect, |widget| crate::details::on_page(rect, widget))));
            app_state::details::Area::new(points.min.x, points.min.y, points.width(), points.height())
        });
        let from = match placement {
            Some(placement) => app_state::details::Origin::Widget { placement, key: scene_marks::Key::of(subject.as_str()).0 },
            None => app_state::details::Origin::Chrome,
        };
        let title = match (crate::details::battle::title_for(&endpoint), endpoint.as_str()) {
            (Some(title), _) => title.to_owned(),
            (None, crate::details::leaders::DETAIL) => crate::details::leaders::TITLE.to_owned(),
            (None, _) => crate::details::game::title(&endpoint).or_else(|| crate::details::reader::title(&endpoint)).map_or_else(|| subject.clone(), str::to_owned),
        };
        let opening = app_state::details::Opening { endpoint: endpoint.clone(), subject: subject.clone(), title, from, source, size: spec.size, fit: spec.fit, shown, hour, stamp: self.dashboard.generation(), parent: None, pauses: spec.pauses, playing: false, clock };
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision);
        self.dashboard.hover(None, &cx);
        self.act(AppEvent::Details(DetailsEvent::Open(opening)));
        if crate::details::reader::hosted(&endpoint)
            && let Some(window) = self.app.details().windows().iter().find(|window| window.endpoint == endpoint && window.subject == subject && window.hour == hour)
        {
            self.details.adopt(window.id, Arc::new(crate::details::reader::busy(&window.title, hour)));
        }
        self.redraw = true;
    }

    fn open_child(&mut self, parent: app_state::details::DetailId, from: scene_marks::Key, link: crate::details::projects::Link) {
        let Some(spec) = crate::details::spec(link.endpoint) else { return };
        let Some((recording, branch)) = self.app.campaigns().shown() else { return };
        let shown = app_state::details::Shown { recording: recording.id.clone(), revision: recording.revision.clone(), branch: branch.id };
        let mut opening = crate::details::child_opening_from(parent, from, &link, spec, shown, self.dashboard.generation());
        if let Some(above) = self.app.details().window(parent) {
            opening.clock = above.clock;
            if above.clock == app_state::details::Clock::Playhead {
                opening.hour = above.hour;
            }
        }
        let hour = opening.hour;
        self.act(AppEvent::Details(DetailsEvent::Open(opening)));
        if let Some(window) = self.app.details().windows().iter().find(|window| window.endpoint == link.endpoint && window.subject == link.subject && window.hour == hour) {
            self.details.adopt(window.id, Arc::new(crate::details::reader::busy(&window.title, hour)));
        }
        self.redraw = true;
    }

    fn press_detail(&mut self, id: app_state::details::DetailId, part: crate::details::Part) {
        use crate::details::Part;
        match part {
            Part::Close => self.act(AppEvent::Details(DetailsEvent::Close(id))),
            Part::Row(at) => {
                if let Some(link) = self.reader_windows.link(id, at).cloned() {
                    self.open_child(id, crate::details::layout::key(Part::Row(at)), link);
                } else {
                    self.details.focus(id, Some(part));
                    self.act(AppEvent::Details(DetailsEvent::Raise(id)));
                }
            }
            Part::Title | Part::Body => self.act(AppEvent::Details(DetailsEvent::Raise(id))),
        }
        self.redraw = true;
    }

    fn scroll_detail(&mut self, id: app_state::details::DetailId, event: &egui::Event) -> bool {
        let ppp = self.pixels_per_point;
        let point = |p: egui::Pos2| scene_marks::Point::new(p.x * ppp, p.y * ppp);
        let at = match event {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => {
                self.routing.detail_scroll = None;
                let rail = self.details.scrollbar(id, &self.styles)
                    .or_else(|| self.leaders.scrollbar(id, &self.styles))
                    .or_else(|| self.battles.scrollbar(id, &self.styles));
                let at = point(*pos);
                let Some(rail) = rail.filter(|rail| rail.hit(self.measures.detail_scroll_pad).contains(at)) else { return false };
                self.routing.detail_scroll = Some((id, rail.grab(at)));
                self.act(AppEvent::Details(DetailsEvent::Raise(id)));
                at
            }
            egui::Event::PointerMoved(at) => point(*at),
            egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: false, .. } | egui::Event::PointerGone => {
                return self.routing.detail_scroll.take_if(|(dragged, _)| *dragged == id).is_some();
            }
            _ => return false,
        };
        let Some((_, drag)) = self.routing.detail_scroll.filter(|(dragged, _)| *dragged == id) else { return false };
        let scroll = drag.offset(at);
        if let Some(held) = self.battles.get_mut(id) {
            held.scroll_to(scroll);
        } else if self.leaders.has(id) {
            self.leaders.scroll_to(id, scroll);
        } else {
            self.details.scroll_to(id, scroll);
        }
        self.redraw = true;
        true
    }

    fn detail_input(&mut self, id: app_state::details::DetailId, event: &egui::Event) {
        use crate::details::Part;
        let ppp = self.pixels_per_point;
        let px = |at: egui::Pos2| [at.x * ppp, at.y * ppp];
        match event {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => {
                let part = self.details.at(self.app.details(), px(*pos)).filter(|(over, _)| *over == id).map(|(_, part)| part);
                for popup in self.app.details().windows().iter().filter(|window| window.fit == app_state::details::Fit::Popup && window.id != id).map(|window| window.id).collect::<Vec<_>>() {
                    self.act(AppEvent::Details(DetailsEvent::Close(popup)));
                }
                self.act(AppEvent::Details(DetailsEvent::Raise(id)));
                self.routing.pressed = part.map(|part| (id, part));
                if part == Some(Part::Title) {
                    self.routing.drag = Some((id, *pos));
                }
            }
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => {
                self.routing.drag = None;
                let over = self.details.at(self.app.details(), px(*pos)).filter(|(over, _)| *over == id).map(|(_, part)| part);
                if let Some((pressed, part)) = self.routing.pressed.take()
                    && pressed == id
                    && over == Some(part)
                    && matches!(part, Part::Close | Part::Row(_))
                {
                    self.press_detail(id, part);
                }
            }
            egui::Event::PointerMoved(at) => {
                if let Some((dragged, from)) = self.routing.drag
                    && dragged == id
                {
                    let delta = *at - from;
                    self.routing.drag = Some((id, *at));
                    self.act(AppEvent::Details(DetailsEvent::Drag { id, dx: delta.x, dy: delta.y }));
                    self.redraw = true;
                } else {
                    let over = self.details.at(self.app.details(), px(*at)).filter(|(over, part)| *over == id && match part {
                        Part::Close => true,
                        Part::Row(row) => self.reader_windows.link(id, *row).is_some(),
                        Part::Title | Part::Body => false,
                    });
                    self.redraw |= self.details.hover(over);
                }
            }
            egui::Event::PointerGone => self.redraw |= self.details.hover(None),
            egui::Event::MouseWheel { unit, delta, .. } => {
                let line = self.measures.detail_row;
                match unit {
                    egui::MouseWheelUnit::Point => {
                        self.details.scroll_by(id, -delta.y * ppp);
                    }
                    egui::MouseWheelUnit::Line => {
                        self.details.scroll_smooth_by(id, -delta.y * line);
                    }
                    egui::MouseWheelUnit::Page => {
                        let page = self.app.details().window(id).map_or(line, |window| window.rect.h * ppp);
                        self.details.scroll_smooth_by(id, -delta.y * page);
                    }
                }
                self.redraw = true;
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => self.detail_key(id, *key, *modifiers),
            _ => {}
        }
    }

    fn detail_key(&mut self, id: app_state::details::DetailId, key: egui::Key, modifiers: egui::Modifiers) {
        use crate::details::Part;
        use egui::Key;
        let nudge = app_state::details::NUDGE;
        let rows = self.details.facts(id).map_or(0, |facts| facts.rows.len());
        let line = self.measures.detail_row;
        let focused = self.details.focused(id);
        match key {
            Key::Escape => self.act(AppEvent::Details(DetailsEvent::Escape)),
            Key::Tab if modifiers.shift => self.act(AppEvent::Input(InputEvent::Focus(Surface::Chrome))),
            Key::Tab => {
                let next = match focused {
                    None => Some(Part::Close),
                    Some(Part::Close) if rows > 0 => Some(Part::Row(0)),
                    Some(Part::Row(at)) if at + 1 < rows => Some(Part::Row(at + 1)),
                    _ => None,
                };
                self.details.focus(id, next);
                if next.is_none() {
                    self.act(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
                }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if modifiers.ctrl => {
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-nudge, 0.0),
                    Key::ArrowRight => (nudge, 0.0),
                    Key::ArrowUp => (0.0, -nudge),
                    _ => (0.0, nudge),
                };
                self.act(AppEvent::Details(DetailsEvent::Drag { id, dx, dy }));
            }
            Key::Home if modifiers.ctrl => self.act(AppEvent::Details(DetailsEvent::Home(id))),
            Key::ArrowDown | Key::ArrowUp if rows > 0 => {
                let at = match (focused, key) {
                    (Some(Part::Row(at)), Key::ArrowDown) => (at + 1).min(rows - 1),
                    (Some(Part::Row(at)), _) => at.saturating_sub(1),
                    (_, Key::ArrowDown) => 0,
                    _ => rows - 1,
                };
                self.details.focus(id, Some(Part::Row(at)));
            }
            Key::PageDown | Key::PageUp => {
                let page = self.app.details().window(id).map_or(line, |window| window.rect.h * self.pixels_per_point - 2.0 * line);
                self.details.scroll_by(id, if key == Key::PageDown { page } else { -page });
            }
            Key::Home => self.details.scroll_to(id, 0.0),
            Key::End => {
                self.details.scroll_by(id, f32::MAX / 4.0);
            }
            Key::Enter | Key::Space => {
                if let Some(part @ (Part::Close | Part::Row(_))) = focused {
                    self.press_detail(id, part);
                }
            }
            _ => {}
        }
        self.redraw = true;
    }

    pub(crate) fn keys_given(&self) -> &[String] {
        &self.routing.given
    }

    fn route(&mut self, event: egui::Event) {
        if let egui::Event::Text(text) = &event
            && let Some(typed) = self.routing.shortcut_text.take()
            && text.chars().map(|ch| ch.to_ascii_lowercase()).eq([typed])
        {
            return;
        }
        self.chrome.note_input(std::slice::from_ref(&event));
        if let egui::Event::PointerMoved(at) = &event {
            if !self.chrome.scrolling()
                && matches!(self.routing.wheel, Some((WheelOwner::Page, _)))
                && self.routing.pointer.is_some_and(|prev| prev.distance(*at) > 2.0)
            {
                self.routing.wheel = None;
            }
            self.routing.pointer = Some(*at);
        } else if let egui::Event::PointerButton { pos: at, pressed, .. } = &event {
            if *pressed {
                self.routing.wheel = None;
            }
            self.routing.pointer = Some(*at);
        }
        let routed = {
            let over = |at: egui::Pos2| self.surface_at(at);
            crate::input::route(&event, over, self.routing.pointer)
        };
        match routed {
            Routed::Chrome => self.routing.chrome.push(event),
            Routed::Focused => {
                let focus = self.app.input().focus();
                self.give(focus, event);
            }
            Routed::Everyone => {
                let gone = matches!(event, egui::Event::PointerGone);
                self.routing.chrome.push(event.clone());
                let event = in_map_points(event, self.map_points());
                self.map.input(event);
                if gone {
                    self.routing.pointer = None;
                    self.cancel_pointer();
                }
            }
            Routed::Router(input) => {
                self.popover_focus(&input);
                let focus = self.app.input().focus();
                if let InputEvent::PointerDown { over, .. } = &input
                    && focus != *over
                    && !(*over == Surface::Chrome && matches!(focus, Surface::Text(_)))
                {
                    if !matches!(over, Surface::Chrome | Surface::Text(_)) {
                        self.chrome.context().memory_mut(|memory| {
                            if let Some(id) = memory.focused() {
                                memory.surrender_focus(id);
                            }
                        });
                    }
                    self.drain([AppEvent::Input(InputEvent::Focus(*over))].into());
                }
                if let InputEvent::KeyDown { code, .. } = &input
                    && let egui::Event::Key { key, .. } = &event
                {
                    self.routing.keys.insert(*code, *key);
                }
                self.routing.event = Some(event);
                self.drain([AppEvent::Input(input)].into());
                self.routing.event = None;
            }
        }
        self.sync_widget_focus();
        self.sync_widget_open();
    }

    fn sync_widget_open(&mut self) {
        use app_state::frame::Popover;
        use widget_core::FrameControl;
        let now = match self.app.frames() {
            app_state::frame::Frames::Open { placement, popover, .. } => Some((
                *placement,
                match popover {
                    Popover::Settings => FrameControl::Menu,
                    Popover::Countries => FrameControl::Country,
                    Popover::Time => FrameControl::Time,
                    Popover::View => FrameControl::ViewMenu,
                    Popover::Measure => FrameControl::Measure,
                },
            )),
            _ => None,
        };
        if now == self.routing.widget_open {
            return;
        }
        let previous = std::mem::replace(&mut self.routing.widget_open, now);
        let collected = self.collected();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).withholding(self.withheld_details()).collecting(&collected);
        for (placement, control) in [previous.map(|(placement, _)| (placement, None)), now.map(|(placement, control)| (placement, Some(control)))].into_iter().flatten() {
            if let Some(at) = self.dashboard.widgets().iter().position(|widget| widget.placement == placement) {
                self.dashboard.input(at, &cx, dashboard_engine::Input::Opened(control));
            }
        }
        self.redraw = true;
    }

    fn sync_widget_focus(&mut self) {
        let now = match self.app.input().focus() {
            Surface::Widget(placement) => Some(placement),
            _ => None,
        };
        if now == self.routing.widget_focus {
            return;
        }
        let previous = std::mem::replace(&mut self.routing.widget_focus, now);
        if let Some(old) = previous
            && let Some(at) = self.dashboard.widgets().iter().position(|widget| widget.placement == old)
        {
            let intents = {
                let collected = self.collected();
                let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).withholding(self.withheld_details()).collecting(&collected);
                self.dashboard.input(at, &cx, dashboard_engine::Input::Focus(false)).intents
            };
            self.intents(Some(at), intents);
        }
        if let Some(next) = now
            && let Some(at) = self.dashboard.widgets().iter().position(|widget| widget.placement == next)
        {
            let intents = {
                let collected = self.collected();
                let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).withholding(self.withheld_details()).collecting(&collected);
                self.dashboard.input(at, &cx, dashboard_engine::Input::Focus(true)).intents
            };
            self.intents(Some(at), intents);
        }
        self.redraw = true;
    }

    fn popover_focus(&mut self, input: &InputEvent) {
        let open = self.chrome_covered();
        let focus = self.app.input().focus();
        if open && matches!(input, InputEvent::KeyDown { .. }) && !matches!(focus, Surface::Chrome | Surface::Text(_)) {
            self.routing.under_popover = Some(focus);
            self.drain([AppEvent::Input(InputEvent::Focus(Surface::Chrome))].into());
        } else if !open
            && let Some(under) = self.routing.under_popover.take()
            && focus == Surface::Chrome
        {
            self.drain([AppEvent::Input(InputEvent::Focus(under))].into());
        }
    }

    fn surface_at(&self, at: egui::Pos2) -> Surface {
        let overlay = self.chrome.context().layer_id_at(at).is_some_and(|layer| layer.order != egui::Order::Background)
            || matches!(self.app.frames(), app_state::frame::Frames::Open { .. })
            || self.icon_menu.is_some()
            || self.chrome.any_popover_open();
        if overlay || !self.central.contains(at) {
            return Surface::Chrome;
        }
        if self.details_shown()
            && let Some(id) = self.detail_at([at.x * self.pixels_per_point, at.y * self.pixels_per_point])
        {
            return Surface::Detail(id);
        }
        match self.app.location() {
            Location::Map if self.map.is_open() && self.app.map_place() == Some(MapSurface::Page) => Surface::Map(0),
            Location::Analytics if crate::arrange::editing(&self.app).is_some() || self.dashboard.widgets().is_empty() => Surface::Chrome,
            Location::Analytics if self.app.campaigns().shown().is_some() => {
                let px = [at.x * self.pixels_per_point, at.y * self.pixels_per_point];
                let over = self.dashboard.widget_at(px).and_then(|index| self.dashboard.widgets().get(index));
                match over {
                    Some(widget) if self.map.is_open() && self.app.map_place() == Some(MapSurface::Widget(widget.placement)) && self.dashboard.map_body(widget.placement).is_some_and(|body| body.contains(scene_marks::Point::new(px[0], px[1]))) => Surface::Map(2),
                    Some(widget) => Surface::Widget(widget.placement),
                    None if self.app.expanded().is_none() && at.x >= self.central.right() - crate::arrange::inset(self.grid) => Surface::Chrome,
                    None => Surface::Dashboard,
                }
            }
            Location::Map | Location::Analytics | Location::Settings(_) => Surface::Chrome,
        }
    }

    fn detail_at(&self, px: [f32; 2]) -> Option<app_state::details::DetailId> {
        let details = self.app.details();
        let rows = self.details.at(details, px).and_then(|(id, _)| details.windows().iter().position(|window| window.id == id).map(|index| (index, id)));
        let battles = self.battles.at(details, px).map(|(index, id, _)| (index, id));
        let games = self.games.at(details, px).map(|(index, id, _)| (index, id));
        let leaders = self.leaders.at(details, px).map(|(index, id, _)| (index, id));
        rows.into_iter().chain(battles).chain(games).chain(leaders).max_by_key(|(index, _)| *index).map(|(_, id)| id)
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
        if self.trace
            && let egui::Event::Key { key, pressed: true, .. } = &event
        {
            let surface = match to {
                Surface::Chrome | Surface::Text(_) => "chrome",
                Surface::Map(_) => "map",
                Surface::Dashboard | Surface::Widget(_) => "widget",
                Surface::Detail(_) => "detail",
            };
            self.routing.given.push(format!("{surface} {}", key.name()));
        }
        if let egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. } = &event
            && !modifiers.ctrl
            && !modifiers.alt
            && matches!(to, Surface::Widget(_) | Surface::Dashboard | Surface::Map(0 | 2))
        {
            let kept = match to {
                Surface::Widget(placement) => self.widget_tab(placement, modifiers.shift),
                Surface::Map(_) => self.map.key(egui::Key::Tab, *modifiers),
                _ => false,
            };
            if !kept {
                self.act(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
                self.routing.chrome.push(event);
            }
            self.redraw = true;
            return;
        }
        if let egui::Event::Key { key: egui::Key::F6, pressed: true, modifiers, .. } = &event
            && !modifiers.ctrl
            && !modifiers.alt
            && matches!(to, Surface::Widget(_) | Surface::Dashboard | Surface::Map(0 | 2))
            && (modifiers.shift || !self.map_keeps_f6(to))
        {
            self.act(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
            self.routing.chrome.push(event);
            self.redraw = true;
            return;
        }
        match to {
            Surface::Chrome | Surface::Text(_) => {
                if to == Surface::Chrome
                    && escape(&event)
                    && self.app.location() == Location::Map
                    && !self.chrome.plate_holds_escape()
                    && self.app.prompt().is_none()
                    && self.detail_modal.is_none()
                    && !self.aircraft.is_open()
                {
                    self.leave_full_screen(FullScreen::Main);
                }
                self.routing.chrome.push(event);
            }
            Surface::Widget(placement)
                if self.map_tile(placement)
                    && self.map.holds_focus()
                    && let egui::Event::Key { key, pressed: true, modifiers, .. } = &event
                    && self.map.key(*key, *modifiers) =>
            {
                self.redraw = true;
            }
            Surface::Map(_)
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = &event
                    && self.map.key(*key, *modifiers) =>
            {
                self.redraw = true;
            }
            Surface::Map(n) => {
                if n == 2
                    && self.app.location() == Location::Analytics
                    && matches!(event, egui::Event::MouseWheel { .. })
                    && wheel_owner(self.routing.wheel, (self.time * 1000.0) as u64, self.measures.wheel_gesture_ms, None, self.chrome.scrolling()) == Some(WheelOwner::Page)
                {
                    self.widget_input(Surface::Dashboard, &event);
                    return;
                }
                let here = match self.app.map_place() {
                    Some(MapSurface::Page) => n == 0 && self.app.location() == Location::Map,
                    Some(MapSurface::Widget(_)) => n == 2 && self.app.location() == Location::Analytics,
                    _ => false,
                };
                if here {
                    if n == 0 && escape(&event) {
                        self.escape_to_map(FullScreen::Main);
                    }
                    let event = in_map_points(event, self.map_points());
                    self.map.input(event);
                }
            }
            Surface::Dashboard | Surface::Widget(_) => {
                self.widget_input(to, &event);
            }
            Surface::Detail(id) if self.scroll_detail(id, &event) => {}
            Surface::Detail(id) if self.battles.has(id) => self.battle_input(id, &event),
            Surface::Detail(id) if self.games.has(id) => self.game_input(id, &event),
            Surface::Detail(id) if self.leaders.has(id) => self.leader_input(id, &event),
            Surface::Detail(id) => self.detail_input(id, &event),
        }
    }

    fn map_keeps_f6(&self, to: Surface) -> bool {
        match to {
            Surface::Map(_) => true,
            Surface::Widget(placement) => self.map_tile(placement) && self.map.holds_focus(),
            _ => false,
        }
    }

    fn map_tile(&self, placement: app_state::layout::PlacementId) -> bool {
        self.map.is_open() && self.app.map_place() == Some(MapSurface::Widget(placement))
    }

    fn map_ring(&self, chrome_ppp: f32) -> Option<egui::Rect> {
        let focused = match self.app.input().focus() {
            Surface::Map(0 | 2) => true,
            Surface::Widget(placement) => self.map_tile(placement),
            _ => false,
        };
        let scale = self.map.access().map(|(_, ppp)| ppp / chrome_ppp)?;
        let ring = self.map.focus_ring().filter(|_| focused)?;
        Some(egui::Rect::from_min_max((ring.min.to_vec2() * scale).to_pos2(), (ring.max.to_vec2() * scale).to_pos2()))
    }

    fn widget_tab(&mut self, placement: app_state::layout::PlacementId, back: bool) -> bool {
        let tile = self.map_tile(placement);
        let tab = if back { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
        if tile && self.map.holds_focus() {
            let kept = self.map.key(egui::Key::Tab, tab);
            self.redraw = true;
            if (kept && self.map.holds_focus()) || !back {
                return kept;
            }
        }
        let Some(at) = self.dashboard.widgets().iter().position(|widget| widget.placement == placement) else { return false };
        let collected = self.collected();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).withholding(self.withheld_details()).collecting(&collected);
        let moved = self.dashboard.input(at, &cx, dashboard_engine::Input::Tab { back }).used;
        self.redraw = true;
        if !moved && !back && tile {
            return self.map.key(egui::Key::Tab, tab);
        }
        moved
    }

    fn reveal_widget(&mut self, placement: app_state::layout::PlacementId) {
        let Some(rect) = self.seen.spots().iter().find(|spot| spot.placement == placement).map(|spot| spot.rect) else { return };
        let view = self.central;
        let by = if rect.top() < view.top() {
            rect.top() - view.top()
        } else if rect.bottom() > view.bottom() {
            (rect.bottom() - view.bottom()).min(rect.top() - view.top())
        } else {
            0.0
        };
        if by != 0.0 {
            self.chrome.scroll_by(by);
        }
    }

    fn widget_input(&mut self, to: Surface, event: &egui::Event) {
        let ppp = self.pixels_per_point;
        let px = |at: egui::Pos2| [at.x * ppp, at.y * ppp];
        let focused = match to {
            Surface::Widget(placement) => self.dashboard.widgets().iter().position(|widget| widget.placement == placement),
            _ => None,
        };
        let collected = self.collected();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, self.revision).withholding(self.withheld_details()).collecting(&collected);
        let mut intents = Vec::new();
        let mut scroll = None;
        let mut used_wheel = false;
        let mut from = focused;
        let mut expand = None;
        let time_ms = (self.time * 1000.0) as u64;
        match event {
            egui::Event::PointerMoved(at) => {
                let over = focused;
                from = over;
                intents.extend(self.dashboard.hover(over, &cx));
                if let Some(over) = over {
                    let point = self.dashboard.page_point(px(*at));
                    intents.extend(self.dashboard.input(over, &cx, dashboard_engine::Input::Move(point)).intents);
                }
            }
            egui::Event::PointerGone => intents.extend(self.dashboard.hover(None, &cx)),
            egui::Event::PointerButton { pos, button, pressed, .. } => {
                let button = match button {
                    egui::PointerButton::Primary => Some(widget_core::Button::Primary),
                    egui::PointerButton::Secondary => Some(widget_core::Button::Secondary),
                    egui::PointerButton::Middle | egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => None,
                };
                if let (Some(over), Some(widget_core::Button::Primary), true) = (focused, button, *pressed) {
                    let placement = self.dashboard.widgets()[over].placement;
                    let header = self.seen.on_header_background(placement, px(*pos));
                    let (delay, reach) = self.chrome.context().options(|options| (options.input_options.max_double_click_delay, options.input_options.max_click_dist));
                    let now = self.time;
                    let twice = header && self.routing.header_press.take_if(|(held, at, from)| *held == placement && now - *at <= delay && from.distance(*pos) <= reach).is_some();
                    self.routing.header_press = (header && !twice).then_some((placement, now, *pos));
                    if twice {
                        expand = Some(app_state::frame::Expand::Toggle(placement));
                    }
                }
                if let (Some(over), Some(button)) = (focused, button) {
                    from = Some(over);
                    let point = self.dashboard.page_point(px(*pos));
                    let input = if *pressed { dashboard_engine::Input::Press(point, button) } else { dashboard_engine::Input::Release(point, button) };
                    if self.trace {
                        if *pressed {
                            self.presses.push(self.dashboard.widgets()[over].placement.0);
                        } else {
                            self.releases.push(self.dashboard.widgets()[over].placement.0);
                        }
                    }
                    intents.extend(self.dashboard.input(over, &cx, input).intents);
                }
            }
            egui::Event::MouseWheel { unit, delta, .. } => {
                let placement = focused.map(|over| self.dashboard.widgets()[over].placement);
                let held = wheel_owner(self.routing.wheel, time_ms, self.measures.wheel_gesture_ms, placement, self.chrome.scrolling());
                if held != Some(WheelOwner::Page)
                    && let Some(at) = self.routing.pointer
                    && let Some(over) = focused
                {
                    let rect = self.dashboard.widgets()[over].rect;
                    let converted = widget_wheel_delta(*unit, *delta, ppp, self.measures.table_row, self.dashboard.zoom_of(over), rect);
                    let input = dashboard_engine::Input::Wheel { at: self.dashboard.page_point(px(at)), delta: converted, step: widget_wheel_step(*unit, *delta) };
                    let handled = self.dashboard.input(over, &cx, input);
                    used_wheel = handled.used || held.is_some();
                    intents.extend(handled.intents);
                }
                let owner = match placement.filter(|_| used_wheel) {
                    Some(placement) => WheelOwner::Widget(placement),
                    None => WheelOwner::Page,
                };
                self.routing.wheel = Some((owner, time_ms));
            }
            egui::Event::Key { key: egui::Key::F10, pressed: true, modifiers, .. } if modifiers.shift => {
                if let Some(widget) = focused.and_then(|at| self.dashboard.widgets().get(at)) {
                    let open = AppEvent::Frames(app_state::frame::FramesEvent::Open(widget.placement, app_state::frame::Popover::Settings));
                    self.act(open);
                }
            }
            egui::Event::Key { key: egui::Key::C, pressed: true, modifiers, .. } if modifiers.ctrl && !modifiers.alt => {
                if let Some(widget) = focused
                    && !self.routing.copied_key
                {
                    self.routing.copied_key = true;
                    let mods = widget_core::Mods { shift: modifiers.shift, ctrl: true, alt: false };
                    let input = dashboard_engine::Input::Key { nav: widget_core::Nav::Char('c'), mods, time_ms };
                    intents.extend(self.dashboard.input(widget, &cx, input).intents);
                }
            }
            egui::Event::Copy => {
                if let Some(widget) = focused
                    && !self.routing.copied_key
                {
                    self.routing.copied_key = true;
                    let mods = widget_core::Mods { ctrl: true, ..widget_core::Mods::default() };
                    let input = dashboard_engine::Input::Key { nav: widget_core::Nav::Char('c'), mods, time_ms };
                    intents.extend(self.dashboard.input(widget, &cx, input).intents);
                }
            }
            egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } if self.app.expanded().is_some() && focused.is_none_or(|at| self.dashboard.drilled(at).is_none()) => {
                expand = Some(app_state::frame::Expand::Restore);
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => match (focused, nav(*key)) {
                (Some(widget), Some(nav)) => {
                    if let widget_core::Nav::Char(ch) = nav
                        && !modifiers.ctrl
                        && !modifiers.alt
                    {
                        self.routing.typed_key = Some(ch.to_ascii_lowercase());
                    }
                    let mods = widget_core::Mods { shift: modifiers.shift, ctrl: modifiers.ctrl, alt: modifiers.alt };
                    let input = dashboard_engine::Input::Key { nav, mods, time_ms };
                    intents.extend(self.dashboard.input(widget, &cx, input).intents);
                }
                _ => scroll = Some(*key),
            },
            egui::Event::Text(text) => {
                if let Some(widget) = focused {
                    for ch in text.chars().filter(|ch| !ch.is_control()) {
                        if self.routing.typed_key.take_if(|typed| typed.eq_ignore_ascii_case(&ch)).is_some() {
                            continue;
                        }
                        let input = dashboard_engine::Input::Key { nav: widget_core::Nav::Char(ch), mods: widget_core::Mods::default(), time_ms };
                        intents.extend(self.dashboard.input(widget, &cx, input).intents);
                    }
                }
            }
            egui::Event::Key { pressed: false, .. }
            | egui::Event::Cut
            | egui::Event::Paste(_)
            | egui::Event::Ime(_)
            | egui::Event::Touch { .. }
            | egui::Event::Zoom(_)
            | egui::Event::Rotate(_)
            | egui::Event::WindowFocused(_)
            | egui::Event::ModifiersChanged(_)
            | egui::Event::MouseMoved(_)
            | egui::Event::AccessKitActionRequest(_)
            | egui::Event::Screenshot { .. } => {}
        }
        if let Some(key) = scroll {
            self.scroll_key(key);
        }
        if let Some(expand) = expand {
            self.act(AppEvent::Expand(expand));
        }
        if let egui::Event::MouseWheel { unit, delta, .. } = event
            && !used_wheel
            && self.app.expanded().is_none()
        {
            match unit {
                egui::MouseWheelUnit::Point => self.chrome.scroll_by_direct(-delta.y),
                egui::MouseWheelUnit::Line => self.chrome.scroll_by(-delta.y * (self.measures.page_line / self.pixels_per_point) * 1.35),
                egui::MouseWheelUnit::Page => self.chrome.scroll_by(-delta.y * self.central.height()),
            }
        }
        self.redraw = true;
        self.keep_table();
        self.intents(from, intents);
    }

    fn keep_table(&mut self) {
        if let Some((placement, folded)) = self.dashboard.take_kept_folds()
            && self.app.pages().placement(placement).is_some_and(|held| held.folded != folded)
        {
            self.act(AppEvent::Frames(app_state::frame::FramesEvent::Set(placement, app_state::layout::Change::Folded(folded))));
        }
        let Some((placement, saved)) = self.dashboard.take_kept() else { return };
        let chosen = crate::table_choices::chosen(&saved);
        if self.app.pages().placement(placement).is_some_and(|held| *held.table != chosen) {
            self.act(AppEvent::Frames(app_state::frame::FramesEvent::Set(placement, app_state::layout::Change::Table(chosen))));
        }
    }

    fn scroll_key(&mut self, key: egui::Key) {
        if self.app.expanded().is_some() {
            return;
        }
        let page = self.central.height();
        let step = self.measures.page_line / self.pixels_per_point;
        let by = match key {
            egui::Key::PageDown => page,
            egui::Key::PageUp => -page,
            egui::Key::ArrowDown => step,
            egui::Key::ArrowUp => -step,
            egui::Key::End => self.dashboard.bottom,
            egui::Key::Home => -self.dashboard.bottom,
            _ => 0.0,
        };
        if by != 0.0 {
            self.chrome.scroll_by(by);
        }
    }

    fn intents(&mut self, from: Option<usize>, intents: Vec<widget_core::Intent>) {
        use app_state::frame::FramesEvent;
        let placement = from.and_then(|at| self.dashboard.widgets().get(at)).map(|widget| widget.placement);
        let tile = placement.filter(|placement| self.dashboard.map_tiles().contains(placement));
        for intent in intents {
            if self.trace {
                self.intents.push(format!("{intent:?}"));
            }
            if let Some(event) = tile.and_then(|tile| crate::popout::tile_act(tile, self.app.map_shows(MapSurface::Widget(tile)), &intent)) {
                self.act(event);
                continue;
            }
            match classify_intent(intent) {
                IntentAction::Copy(text) => {
                    self.chrome.context().copy_text(text.clone());
                    self.copied = Some(text);
                }
                IntentAction::OpenDetail(open) => self.open_detail(placement, open),
                IntentAction::Announce(text) => {
                    self.announcement = Some(text);
                    self.redraw = true;
                }
                IntentAction::OpenPopover(popover) => {
                    if let Some(placement) = placement {
                        self.icon_menu = None;
                        self.act(AppEvent::Frames(FramesEvent::Open(placement, popover)));
                    }
                }
                IntentAction::ChooseColumns => {
                    let lifted = placement.and_then(app_base::stack::owner_of).and_then(|(owner, at)| {
                        let stack = app_base::stack::moved(self.app.pages().placement(owner)?, at, 0);
                        self.act(AppEvent::Frames(FramesEvent::Set(owner, app_state::layout::Change::Stack(stack))));
                        Some(owner)
                    });
                    if let Some(placement) = lifted.or(placement) {
                        self.icon_menu = None;
                        app_base::table_choices::reveal_columns(self.chrome.context(), placement);
                        self.act(AppEvent::Frames(FramesEvent::Open(placement, app_state::frame::Popover::Settings)));
                    }
                }
                IntentAction::Choose => {
                    if let Some((placement, entry)) = placement.and_then(|placement| Some((placement, self.app.pages().placement(placement)?))) {
                        self.icon_menu = None;
                        self.act(AppEvent::Frames(FramesEvent::Open(placement, choose_popover(&entry.view))));
                    }
                }
                IntentAction::OpenIconMenu { at: (x, y) } => {
                    if let (Some(index), Some(placement)) = (from, placement)
                        && let Some(widget) = self.dashboard.widgets().get(index)
                        && let Some(entry) = self.app.pages().placement(placement)
                    {
                        let rect = self.points(self.dashboard.shown_rect(widget));
                        let anchor = egui::pos2(rect.min.x + x as f32 / self.pixels_per_point, rect.min.y + y as f32 / self.pixels_per_point);
                        self.icon_menu = Some(crate::popovers::IconMenu {
                            placement,
                            anchor,
                            title: widget.title.clone(),
                            view: entry.view.clone(),
                        });
                        self.redraw = true;
                    }
                }
                IntentAction::Retry => {
                    if let Some(at) = from {
                        self.retry_widget(at);
                        self.redraw = true;
                    }
                }
                IntentAction::ShowDetails(technical) => {
                    let title = from.and_then(|at| self.dashboard.widgets().get(at)).map_or_else(|| "Widget".to_owned(), |widget| widget.title.clone());
                    self.detail_modal = Some(crate::chrome::FailureDetail { title, detail: technical });
                    self.redraw = true;
                }
                IntentAction::Collect { into, option, key } => {
                    if let Some(source) = placement {
                        self.act(AppEvent::Pages(app_state::pages::PagesEvent::Collect { source, kind: into.to_string(), option: option.to_string(), key: key.to_string() }));
                    }
                }
                IntentAction::Rows(option, keys) => {
                    if let Some(placement) = placement {
                        let keys: Vec<String> = keys.iter().map(|key| key.to_string()).collect();
                        let value = if &*option == views::common::COUNTRIES.name { app_state::layout::OptionValue::Countries(keys) } else { app_state::layout::OptionValue::Rows(keys) };
                        self.act(AppEvent::Frames(app_state::frame::FramesEvent::Set(placement, app_state::layout::Change::Option(option.to_string(), value))));
                    }
                }
                IntentAction::Pick { option, set } => {
                    if let Some((placement, entry)) = placement.and_then(|placement| Some((placement, self.app.pages().placement(placement)?))) {
                        let kind = crate::catalogue::find(&entry.view).and_then(|view| view.options.iter().find(|spec| *spec.name == *option)).map(|spec| spec.kind.plain());
                        if let Some(value) = picked(&set, kind) {
                            self.act(AppEvent::Frames(app_state::frame::FramesEvent::Set(placement, app_state::layout::Change::Option(option.to_string(), value))));
                        }
                    }
                }
                IntentAction::Expand => {
                    if let Some(placement) = placement {
                        self.act(AppEvent::Expand(app_state::frame::Expand::Toggle(placement)));
                    }
                }
                IntentAction::ChromeOnly => {}
            }
        }
    }

    fn lists_run(&mut self, token: Token, folder: PathBuf) {
        self.lists += 1;
        let cache_dir = self.folders.data.clone();
        let made_when_needed = replay_settings::recorder_settings::same_path(&folder, &self.folders.shared.default_recordings);
        self.pool.run(
            move || Done::Listed { token, born: crate::watch::born(&folder), result: io::list_cached(&folder, made_when_needed, &cache_dir) },
            move |why| Done::Listed { token, born: None, result: Err(why) },
        );
    }

    pub fn watched_folder(&self) -> Option<&Path> {
        self.watcher.as_ref().map(|watcher| watcher.folder.as_path())
    }

    pub fn visible_widgets(&self) -> usize {
        self.dashboard.visible()
    }

    pub fn find(&self, label: &str) -> Option<egui::Pos2> {
        self.chrome.find(label)
    }

    pub fn pressable(&self, label: &str, at: Option<egui::Pos2>) -> Result<egui::Pos2, String> {
        let at = at.ok_or_else(|| format!("Nothing on screen is labelled “{label}”."))?;
        if !self.chrome.context().content_rect().contains(at) {
            return Err(format!("“{label}” is not on screen: it is outside the window, so a press would press nothing."));
        }
        if let Some(cover) = self.chrome.cover(label, at) {
            return Err(format!("“{label}” is covered by {cover}, so a press would reach that instead."));
        }
        Ok(at)
    }

    pub fn guard(&self) -> io::Guard {
        io::Guard(self.protection())
    }

    fn retire(&mut self, watcher: crate::watch::Watcher) {
        self.pool.run(move || {
            drop(watcher);
            Done::Held
        }, |_| Done::Held);
    }

    fn backdrop_spec(&self) -> scene_render::BackdropSpec {
        let spec = crate::style::backdrop(&self.tokens, &app_state::look::ground(&self.look.theme), &self.backdrop_pixels, self.pixels_per_point);
        crate::style::with_main(spec, &self.look.theme, &self.backdrop_pixels, self.main_rect, self.pixels_per_point)
    }

    fn follow_main_ground(&mut self) {
        let rect = (self.look.theme.style.main.is_some() && self.central.is_positive()).then(|| pixels(self.central, self.pixels_per_point));
        if rect != self.main_rect {
            self.main_rect = rect;
            let spec = self.backdrop_spec();
            self.renderer.set_backdrop(spec);
            self.redraw = true;
        }
    }

    fn largest_image(&self) -> u32 {
        self.gpu.device().limits().max_texture_dimension_2d
    }

    fn check_backdrop(&mut self, name: String) {
        let (data, largest, failed) = (self.folders.data.clone(), self.largest_image(), name.clone());
        self.pool.run(move || Done::Backdrop { result: crate::theme_file::backdrop_image(&data, &name, largest), name }, move |why| Done::Backdrop { name: failed, result: Err(why) });
    }

    pub(crate) fn export_protection(&self) -> crate::publish::Protection {
        let mut protection = self.protection();
        protection.folders.extend(self.folders.roots.iter().cloned());
        protection
    }

    pub(crate) fn export_profile(&self) -> crate::export::SessionProfile {
        let mut settings = self.app.settings().value().clone();
        settings.folders = self.app.folders();
        let campaigns = self.app.campaigns();
        let header = campaigns.shown_role().and_then(|role| {
            let shown = campaigns.slot(role)?.selection()?;
            Some((role, shown, crate::export::Follow::at(&self.app, role)))
        });
        crate::export::SessionProfile {
            notes: self.app.notes().value().clone(),
            pages: self.app.pages().clone(),
            header,
            settings,
            mode: self.look.mode,
            grid: self.grid,
            map: self.map_settings(),
            backdrop: self.backdrop_pixels.clone(),
            cache: self.folders.data.clone(),
            protection: self.export_protection(),
        }
    }

    fn export_inputs(&self, job: &app_state::export::Job) -> Result<crate::export::Inputs, String> {
        let (role, recording) = job.bound_recording(self.app.campaigns()).ok_or(NOT_OPEN)?;
        let shown = self.app.campaigns().shown_role().ok_or(NOT_OPEN)?;
        if job.source_role(self.app.pages(), shown)? != role {
            return Err(NOT_OPEN.into());
        }
        let chosen = crate::export::Chosen {
            notes: self.app.notes().value(),
            pages: self.app.pages(),
            settings: self.app.settings().value(),
            mode: self.look.mode,
            follow: crate::export::Follow::at(&self.app, role),
            player: recording.branch(job.branch).and_then(|branch| branch.player_slot),
            role: Some(role),
            grid: self.grid,
            overwrite: crate::publish::Overwrite::Confirmed,
            profile: video_export::schedule::frame_plan::ValidationProfile::Gui,
            folders: self.app.folders(),
            map: self.map_settings(),
            backdrop: &self.backdrop_pixels,
            data: Some(&self.folders.data),
        };
        let mut inputs = crate::export::Inputs::of(job, &chosen)?;
        if role != shown && let Some((reference, _)) = self.app.campaigns().shown() {
            inputs.campaign = Some(self.campaign_named(role, &reference.id));
        }
        Ok(inputs)
    }

    fn export_thumbs_for(&mut self, job: &app_state::export::Job) {
        let framings = &job.framed.camera.framings;
        self.export_thumbs.retain(|(framing, _)| framings.contains(framing));
        self.export_thumb_ids = self.export_thumbs.iter().filter_map(|(framing, texture)| texture.as_ref().map(|texture| (*framing, texture.id()))).collect();
        if self.export_thumb_busy || job.framed.camera.mode != app_state::export::CameraMode::Scripted {
            return;
        }
        let Some(framing) = framings.iter().find(|framing| !self.export_thumbs.iter().any(|(held, _)| held == *framing)).copied() else { return };
        let still = job.thumb(&framing);
        let named = std::env::temp_dir().join(crate::export::dialog::file_name(self.app.pages(), &still));
        let still = app_state::export::Job { destination: Some(named), ..still };
        let (Ok(inputs), Some(reader)) = (self.export_inputs(&still), self.export_reader(&still)) else { return };
        self.export_thumbs.push((framing, None));
        self.export_thumb_busy = true;
        let (device, text, art, published) = (crate::export::Device::of(&self.gpu), Arc::clone(&self.text), self.art.loader(), Arc::clone(&self.published));
        self.export_jobs += 1;
        let work = video_export::Work { job: self.export_jobs, generation: 1 };
        let previews = self.previews.clone();
        self.pool.run_named(
            "export framing thumbnail".to_owned(),
            move || {
                let shot = (|| {
                    let preview = previews.begin()?;
                    let recipe = crate::export::freeze(inputs, &reader)?;
                    let run = crate::export::Run { recipe: &recipe, reader: &reader, device: &device, text, art, published: &published, worker: None, control: &preview.control, work };
                    crate::export::preview(&run, video_export::schedule::frame_plan::PreviewTarget::AxisHour(framing.hour))
                })();
                Done::ExportThumb { framing, shot }
            },
            move |why| Done::ExportThumb { framing, shot: Err(why) },
        );
    }

    fn export_units_for(&mut self, job: &app_state::export::Job) {
        use app_state::export::{CameraMode, FollowTarget};
        let camera = &job.framed.camera;
        let Some(slot) = camera.country_slot.filter(|_| camera.mode == CameraMode::Follow && camera.follow == FollowTarget::Unit) else { return };
        let Some(source) = self.export_source.clone() else { return };
        let key = (source, slot, job.config.from, job.config.to);
        if self.export_units.as_ref().is_some_and(|(held, _)| *held == key) {
            return;
        }
        let Some(reader) = self.export_reader(job) else { return };
        self.export_units = Some((key.clone(), None));
        let failed = key.clone();
        self.pool.run(
            move || {
                let (source, slot, from, to) = &key;
                Done::ExportUnits { units: crate::export::units_of(&reader, source.branch, *slot, *from, *to), key }
            },
            move |_| Done::ExportUnits { key: failed, units: Vec::new() },
        );
    }

    fn export_need_for(&mut self, job: &app_state::export::Job) {
        if self.export_need.is_some() {
            return;
        }
        let Some(key) = SizeProbe::key(job) else { return };
        let named = job.destination.clone().unwrap_or_else(|| std::env::temp_dir().join(crate::export::dialog::file_name(self.app.pages(), job)));
        let probed = app_state::export::Job { destination: Some(named), ..job.clone() };
        let (Ok(inputs), Some(reader)) = (self.export_inputs(&probed), self.export_reader(&probed)) else { return };
        let queued = self.previews.queue_size_probe();
        let id = queued.id;
        self.export_need = Some(SizeProbe { key, id, need: None });
        let (device, text, art, published) = (crate::export::Device::of(&self.gpu), Arc::clone(&self.text), self.export_art(&reader), Arc::clone(&self.published));
        self.export_jobs += 1;
        let work = video_export::Work { job: self.export_jobs, generation: 1 };
        self.pool.run_named(
            "export size probe".to_owned(),
            move || {
                let need = (|| {
                    let preview = queued.start()?;
                    let recipe = crate::export::freeze(inputs, &reader)?;
                    let art = art();
                    let run = crate::export::Run { recipe: &recipe, reader: &reader, device: &device, text, art, published: &published, worker: None, control: &preview.control, work };
                    crate::export::need(&run)
                })();
                Done::ExportNeed { id, need }
            },
            move |why| Done::ExportNeed { id, need: Err(why) },
        );
    }

    fn reframed(&self, gesture: &app_state::export::Gesture, job: &app_state::export::Job) -> Option<ExportEvent> {
        use app_state::export::{CameraMode, Crop};
        let g = gesture;
        let scale = job.framed.projection_scale;
        match job.framed.camera.mode {
            CameraMode::Fixed => {
                let (reference, view) = (job.framed.place?, job.framed.viewport?);
                let crop = job.config.crop.normalized();
                let from = self.map.crop_camera(reference, view, [crop.x, crop.y, crop.width, crop.height], scale)?;
                let to = self.map.reframed(from, g.frame, g.drag, g.notches, g.at, scale)?;
                let [x, y, width, height] = self.map.camera_crop(reference, view, to, g.frame, scale)?;
                Some(job.fixed_framing(Crop { x, y, width, height }, to, job.default_crop().height))
            }
            CameraMode::Scripted => self.map.reframed(g.from, g.frame, g.drag, g.notches, g.at, scale).map(ExportEvent::Frame),
            CameraMode::Follow => {
                let to = self.map.reframed(g.from, g.frame, None, g.notches, g.at, None)?;
                let ratio = to.height / g.from.height.max(f32::MIN_POSITIVE);
                let mut camera = (*job.framed.camera).clone();
                camera.zoom = (camera.zoom * ratio).clamp(FOLLOW_ZOOM[0], FOLLOW_ZOOM[1]);
                Some(ExportEvent::Camera(camera))
            }
        }
    }

    fn export_reader(&self, job: &app_state::export::Job) -> Option<Arc<Reader>> {
        let bound = job.framed.reader.as_ref()?;
        self.readers.get(&bound.role).filter(|reader| reader.holds(&job.recording, &bound.revision, &bound.joins)).cloned()
    }

    fn export_art(&self, reader: &Arc<Reader>) -> impl FnOnce() -> Option<Arc<dyn crate::art::Loader>> + use<> {
        let folders = self.app.folders();
        let set = crate::art::Set { recording: reader.path(), game: folders.game, user: folders.user };
        let ready = self.art.loader_for(&set);
        let reader = Arc::clone(reader);
        let cache = self.folders.content_cache.clone();
        let guard = self.guard();
        move || ready.or_else(|| load_prewarmed_art(&reader, (set.game?, set.user?, cache, guard)).1.ok())
    }

    fn export_effect(&mut self, effect: ExportEffect, queue: &mut VecDeque<AppEvent>) {
        match effect {
            ExportEffect::Pick { token, name, output } => {
                let title = match output {
                    app_state::export::Output::Video => crate::export::dialog::TITLE_VIDEO,
                    app_state::export::Output::Loop(_) => crate::export::dialog::TITLE_LOOP,
                    app_state::export::Output::Picture => crate::export::dialog::TITLE_PICTURE,
                };
                let name = crate::export::dialog::job_of(&self.app).map_or(name, |job| crate::export::dialog::file_name(self.app.pages(), job));
                self.pool.run(move || Done::ExportPicked { token, path: crate::io::pick_media(title, &name, output.extension()) }, move |why| panicked("file picker", why, Done::ExportPicked { token, path: None }));
            }
            ExportEffect::RenderPreview { token, job } => {
                let job = *job;
                let named = job.destination.clone().unwrap_or_else(|| std::env::temp_dir().join(crate::export::dialog::file_name(self.app.pages(), &job)));
                let job = app_state::export::Job { destination: Some(named), ..job };
                let (inputs, reader) = match (self.export_inputs(&job), self.export_reader(&job)) {
                    (Ok(inputs), Some(reader)) => (inputs, reader),
                    (Err(why), _) => return queue.push_back(AppEvent::Export(ExportEvent::PreviewFailed { token, why })),
                    (_, None) => return queue.push_back(AppEvent::Export(ExportEvent::PreviewFailed { token, why: NOT_OPEN.into() })),
                };
                let (device, text, art, published) = (crate::export::Device::of(&self.gpu), Arc::clone(&self.text), self.export_art(&reader), Arc::clone(&self.published));
                let at = job.preview_hour();
                self.export_jobs += 1;
                let work = video_export::Work { job: self.export_jobs, generation: self.export_jobs };
                let queued = self.previews.queue(token);
                let worker = self.export_preview_worker.get_or_insert_with(|| crate::export::PreviewWorker::spawn(Arc::clone(&self.wake)));
                worker.submit(crate::export::PreviewTask {
                    token,
                    queued,
                    inputs,
                    reader,
                    device,
                    text,
                    art: Box::new(art),
                    published,
                    work,
                    hour: at,
                });
            }
            ExportEffect::Start { token, job } => {
                let job = *job;
                self.export_held = None;
                let (inputs, reader) = match (self.export_inputs(&job), self.export_reader(&job)) {
                    (Ok(inputs), Some(reader)) => (inputs, reader),
                    (Err(why), _) => return queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why, partial: None })),
                    (_, None) => return queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why: NOT_OPEN.into(), partial: None })),
                };
                let (device, text, art, published) = (crate::export::Device::of(&self.gpu), Arc::clone(&self.text), self.export_art(&reader), Arc::clone(&self.published));
                let control = crate::export::Control::default();
                let progress = Arc::new(Mutex::new(None));
                let mut watch = Progressing { latest: Arc::clone(&progress), wake: Arc::clone(&self.wake) };
                self.exporting = Some(Exporting { token, control: control.clone(), progress });
                self.export_jobs += 1;
                let work = video_export::Work { job: self.export_jobs, generation: 1 };
                self.pool.run_named(
                    "video export".to_owned(),
                    move || {
                        let result = crate::export::freeze(inputs, &reader).map_err(|why| (why, None)).and_then(|recipe| {
                            let art = art();
                            let run = crate::export::Run { recipe: &recipe, reader: &reader, device: &device, text, art, published: &published, worker: video_export::WorkerCommand::this_executable().ok(), control: &control, work };
                            crate::export::run(&run, &mut watch).map_err(|stopped| match stopped {
                                crate::export::Stopped::Cancelled => (crate::export::CANCELLED.to_owned(), None),
                                crate::export::Stopped::Failed { why, partial, .. } => (why, partial),
                            })
                        });
                        Done::Exported { token, result }
                    },
                    move |why| Done::Exported { token, result: Err((why, None)) },
                );
            }
            ExportEffect::Cancel { token } => {
                if let Some(running) = self.exporting.as_ref().filter(|running| running.token == token) {
                    running.control.cancel();
                }
            }
            ExportEffect::SavePartial { token, .. } => match self.export_held.take() {
                Some((held_token, held)) if held_token == token => {
                    let published = Arc::clone(&self.published);
                    self.pool.run(move || Done::ExportPartial { token, result: (*held).publish(&published) }, move |why| Done::ExportPartial { token, result: Err(why) });
                }
                other => {
                    self.export_held = other;
                    queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why: crate::publish::STOPPED.into(), partial: None }));
                }
            },
            ExportEffect::Forget { token } => {
                if self.export_held.as_ref().is_some_and(|(held, _)| *held == token) {
                    self.export_held = None;
                }
            }
            ExportEffect::Reveal { path } => self.pool.run(move || Done::ExportRevealed(crate::export::reveal(&path)), |why| Done::ExportRevealed(Err(why))),
            ExportEffect::Reframe { gesture, job } => {
                if let Some(event) = self.reframed(&gesture, &job) {
                    queue.push_back(AppEvent::Export(event));
                }
            }
        }
    }

    fn encoders_shown(&mut self) -> Option<app_base::chrome_host::Encoders> {
        if self.app.location() != Location::Settings(app_state::app::Section::About) {
            self.encoders = None;
            return None;
        }
        let backend = self.app.settings().value().export_backend.clone();
        if self.encoders.as_ref().is_none_or(|(probed, _)| *probed != backend) {
            self.encoders = Some((backend.clone(), None));
            let (_, ffmpeg) = crate::export::backend(self.app.settings().value());
            let failed = backend.clone();
            self.pool.run(
                move || {
                    let found = video_export::probe_backends(ffmpeg.as_deref());
                    Done::EncodersProbed { backend, found: crate::settings_page::encoders(&found.media_foundation, &found.ffmpeg) }
                },
                move |why| Done::EncodersProbed { backend: failed, found: app_base::chrome_host::Encoders { media_foundation: Some(why.clone()), ffmpeg: Some(why) } },
            );
        }
        self.encoders.as_ref().and_then(|(_, found)| found.clone())
    }

    fn export_probe(&mut self) {
        self.export_encoder = Some(None);
        let (choice, ffmpeg) = crate::export::backend(self.app.settings().value());
        self.pool.run(
            move || {
                let found = video_export::probe_backends(ffmpeg.as_deref());
                let tried: Vec<String> = video_export::candidates(choice)
                    .into_iter()
                    .filter_map(|backend| match backend {
                        video_export::Backend::MediaFoundation => found.media_foundation.clone().err(),
                        video_export::Backend::Ffmpeg => found.ffmpeg.clone().err(),
                    })
                    .collect();
                let usable = tried.len() < video_export::candidates(choice).len();
                Done::ExportProbed((!usable).then(|| tried.join(" ")))
            },
            |why| Done::ExportProbed(Some(why)),
        );
    }

    fn sync_export_source(&mut self) {
        let source = crate::export::dialog::job_of(&self.app).and_then(|job| {
            Some(ExportSource { recording: job.recording.clone(), branch: job.branch, reader: job.framed.reader.clone()? })
        });
        if self.export_source == source {
            return;
        }
        self.export_source = source;
        self.export_shot = None;
        self.clear_export_texture();
        self.export_counts = None;
        self.export_summary = None;
        self.export_bands.clear();
        self.export_thumbs.clear();
        self.export_thumb_ids.clear();
        self.export_units = None;
        self.export_need = None;
    }

    fn export_shown(&mut self) -> (Option<app_base::ui_types::ExportPreview>, Option<(u64, f64)>) {
        use app_state::export::Exporting;
        self.sync_export_source();
        let configuring = match self.app.export().state() {
            Exporting::Configuring { job, preview, .. } => Some((job.clone(), !matches!(preview, app_state::export::Preview::Failed(_)))),
            Exporting::Running { .. } | Exporting::Saving { .. } | Exporting::Done { .. } | Exporting::Failed { .. } | Exporting::Cancelled { .. } => {
                let kept = self.export_texture.as_ref().map(|(_, _, preview)| *preview);
                return (kept, self.export_counts);
            }
            Exporting::Idle => None,
        };
        let Some((job, shown)) = configuring else {
            self.export_encoder = None;
            return (None, None);
        };
        let output = job.config.output;
        self.export_units_for(&job);
        self.export_need_for(&job);
        self.export_thumbs_for(&job);
        let summary_key = ExportSummaryKey::of(&job);
        if output.moving() && self.export_summary.as_ref().is_none_or(|(counted, _)| *counted != summary_key) {
            self.export_summary = Some((summary_key.clone(), None));
            if let Some(reader) = self.export_reader(&job) {
                self.pool.run(
                    move || {
                        let summary = crate::export::summary(&job, &reader).ok();
                        Done::ExportSummarized { key: Some(summary_key), summary }
                    },
                    |_| Done::ExportSummarized { key: None, summary: None },
                );
            }
        }
        if output == app_state::export::Output::Video && self.export_encoder.is_none() {
            self.export_probe();
        }
        if let Some((_, rendered)) = self.export_shot.take() {
            let view = rendered.texture.create_view(&wgpu::TextureViewDescriptor::default());
            let existing = self.export_texture.as_ref().map(|(_, id, _)| *id);
            let id = self.chrome.set_native_texture(self.gpu.device(), existing, &view);
            let preview = app_base::ui_types::ExportPreview { texture: id, size: rendered.size, hour: rendered.hour };
            self.export_texture = Some((rendered.texture, id, preview));
            self.export_preview_gen += 1;
        }
        let preview = self.export_texture.as_ref().filter(|_| shown).map(|(_, _, preview)| *preview);
        (preview, self.export_counts)
    }

    pub(crate) fn export_preview_shown(&self) -> Option<(i32, u64)> {
        self.export_texture.as_ref().map(|(_, _, preview)| (preview.hour, self.export_preview_gen))
    }

    pub(crate) fn export_preview_render_ms(&self) -> Option<f64> {
        self.export_preview_render_ms
    }

    fn protection(&self) -> crate::publish::Protection {
        crate::publish::Protection::of(self.readers.values().map(|reader| reader.path()).collect(), &self.app.in_use(), self.app.session()).asking(self.app.asked_folders(), self.app.session(), &self.folders.roots)
    }

    fn cancel_opening(&mut self) {
        for entry in self.opening.values() {
            entry.cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        self.opening.clear();
    }

    fn begin_opening(&mut self, role: Role, token: Token) -> replay::campaign::recorded::OpenControl {
        self.tab_prewarm.cancel();
        let (entry, control) = make_opening(token, &self.wake);
        if let Some(previous) = self.opening.insert(role, entry) {
            previous.cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        control
    }

    pub fn analytics_updating(&self) -> bool {
        !self.analytics_refreshes.is_empty()
    }

    fn page_note(&self) -> Option<app_base::chrome_host::PageNote> {
        self.dashboard
            .page_note()
            .filter(|_| self.app.page() == app_state::app::Location::Analytics)
            .map(|note| app_base::chrome_host::PageNote { title: note.title.clone(), value: note.value(), progress: note.fraction() })
    }

    fn save_upgrades(&self) -> BTreeMap<Role, app_base::ui_types::SaveUpgrade> {
        self.analytics_refreshes.iter().map(|(&role, entry)| (role, entry.upgrade))
            .chain(self.opening.iter().filter_map(|(&role, entry)| Some((role, entry.latest?))))
            .collect()
    }

    fn analytics_updating_for(&self, role: Role) -> Option<(Option<String>, String)> {
        let entry = self.analytics_refreshes.get(&role)?;
        let (progress, reason) = if entry.waiting {
            (Some("Another window is upgrading this save".to_owned()), app_details::native::ANALYTICS_WAITING.to_owned())
        } else {
            let progress = entry.upgrade.progress.map(|fraction| format!("{}%", (fraction.clamp(0.0, 1.0) * 100.0).round() as u32));
            (progress, app_details::native::ANALYTICS_UPDATING.to_owned())
        };
        Some((progress, reason))
    }

    fn sync_dashboard_analytics_updating(&mut self, shown_role: Role) {
        let updating = self.analytics_updating_for(shown_role);
        self.dashboard.set_analytics_updating(shown_role, updating);
        let compared: Vec<Role> = self.dashboard.shown().map(|content| content.compared.iter().map(|track| track.role).collect()).unwrap_or_default();
        for role in compared {
            let updating = self.analytics_updating_for(role);
            self.dashboard.set_analytics_updating(role, updating);
        }
    }

    pub(crate) fn guard_agent_open(&mut self, path: PathBuf, guard: replay::campaign::recorded::CanWriteIn) {
        self.agent_refresh.retain(|held, _| self.app.campaigns().holding(held).is_some());
        self.agent_refresh.insert(path, guard);
    }

    fn priority_groups_for(&self, role: Role) -> std::collections::BTreeSet<String> {
        let mut groups = std::collections::BTreeSet::new();
        if self.app.campaigns().shown_role() == Some(role)
            && (self.app.page() == Location::Map || self.app.map_place().is_some())
        {
            groups.extend(recorder_forms::cache::groups_for_dataset("map.engaged"));
        }
        for placement in self.app.pages().placements() {
            if self.app.role_for(placement.reads) != role {
                continue;
            }
            if crate::catalogue::is_map(&placement.view) {
                groups.extend(recorder_forms::cache::groups_for_dataset("map.engaged"));
                continue;
            }
            if let Some(view) = crate::catalogue::find(&placement.view) {
                for read in view.reads {
                    groups.extend(recorder_forms::cache::groups_for_dataset(read.dataset.name));
                }
            }
        }
        groups
    }

    fn reader_has_engaged(reader: &Reader) -> bool {
        recorder_forms::cache::version_of("map.engaged")
            .is_some_and(|version| matches!(reader.native().reader().form("map.engaged", version), recording::Stored::Current(_)))
    }

    fn refresh_map_if_engaged_ready(
        &mut self,
        outgoing: Option<&Arc<Reader>>,
        new_reader: &Arc<Reader>,
        ready_groups: Option<&std::collections::BTreeSet<String>>,
    ) {
        let engaged_arrived = ready_groups.is_some_and(|groups| groups.contains("map.engaged"))
            || (outgoing.is_none_or(|old| !Self::reader_has_engaged(old)) && Self::reader_has_engaged(new_reader));
        if !engaged_arrived {
            return;
        }
        if let Some(surface) = self.app.map_place()
            && (self.map.is_open() || self.map.loading())
            && self.app.map().showing().is_some_and(|showing| {
                new_reader.holds(&showing.recording, &showing.revision, &showing.joins)
            })
        {
            self.drain([AppEvent::Map(surface, MapEvent::Retry)].into());
            self.redraw = true;
        }
    }

    fn rebind_reader_caches(&mut self, role: Role, outgoing: Option<&Arc<Reader>>, new_reader: &Arc<Reader>) {
        let Some(outgoing) = outgoing else { return };
        let old_weak = Arc::downgrade(outgoing);
        let new_weak = Arc::downgrade(new_reader);
        if let Some((scope, _)) = self.countries.get_mut(&role)
            && scope.reader.ptr_eq(&old_weak)
        {
            scope.reader = new_weak.clone();
        }
        if let Some((scope, _)) = self.countries_failed.get_mut(&role)
            && scope.reader.ptr_eq(&old_weak)
        {
            scope.reader = new_weak.clone();
        }
        if self.countries_asked.get(&role).is_some_and(|scope| scope.reader.ptr_eq(&old_weak)) {
            self.countries_asked.remove(&role);
        }
        if let Some((scope, _)) = self.picker_countries.as_mut()
            && scope.role == role
            && scope.reader.ptr_eq(&old_weak)
        {
            scope.reader = new_weak.clone();
        }
        if let Some((held, _, _)) = self.groups.get_mut(&role)
            && held.ptr_eq(&old_weak)
        {
            *held = new_weak;
        }
    }

    fn apply_analytics_shards(
        &mut self,
        role: Role,
        from_revision: &str,
        new_reader: Arc<Reader>,
        ready_groups: &std::collections::BTreeSet<String>,
    ) {
        if ready_groups.is_empty() {
            return;
        }
        let matches_open = matches!(
            self.app.campaigns().slot(role).map(app_state::session::Slot::state),
            Some(Campaign::Open { recording, following: None, .. }) if recording.revision == from_revision
        );
        if !matches_open {
            return;
        }
        let outgoing = self.readers.insert(role, Arc::clone(&new_reader));
        self.rebind_reader_caches(role, outgoing.as_ref(), &new_reader);
        self.readers_rev = self.readers_rev.wrapping_add(1);
        let retried = self.dashboard.refresh_not_up_to_date_for(role, ready_groups);
        self.refresh_map_if_engaged_ready(outgoing.as_ref(), &new_reader, Some(ready_groups));
        if retried || ready_groups.contains("map.engaged") {
            self.redraw = true;
        }
    }

    fn queue_analytics_refresh(&mut self, role: Role, reader: &Arc<Reader>, waiting: bool) {
        self.cancel_analytics_refresh(role);
        let Some(slot) = self.app.campaigns().slot(role) else { return };
        let Campaign::Open { recording, joins, .. } = slot.state() else { return };
        let (path, joins, from_revision) = (reader.path(), joins.clone(), recording.revision.clone());
        let priority_groups = self.priority_groups_for(role);
        let reader = Arc::clone(reader);
        let live_reader = Arc::new(std::sync::Mutex::new(Arc::clone(&reader)));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let wake_progress = Arc::clone(&self.wake);
        let tx_progress = tx.clone();
        let progress = Arc::new(move |update: replay::campaign::recorded::UpdateProgress| {
            let _ = tx_progress.send(RefreshSignal::Progress(update));
            (wake_progress)();
        });
        let wake_shard = Arc::clone(&self.wake);
        let tx_shard = tx.clone();
        let cancel_shard = Arc::clone(&cancel);
        let shard_reader = Arc::clone(&live_reader);
        let on_shard_ready = Arc::new(move |shard_path: PathBuf, groups: Vec<String>| {
            if cancel_shard.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            let sent = {
                let mut guard = shard_reader.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(next) = io::attach_overlay_path(&guard, &shard_path, &groups) {
                    let next = Arc::new(next);
                    *guard = Arc::clone(&next);
                    let _ = tx_shard.send(RefreshSignal::ShardReady { reader: next, groups });
                    true
                } else {
                    false
                }
            };
            if sent {
                (wake_shard)();
            }
        });
        let wake_wait = Arc::clone(&self.wake);
        let tx_wait = tx.clone();
        let on_waiting = move || {
            let _ = tx_wait.send(RefreshSignal::Waiting);
            (wake_wait)();
        };
        let published = Arc::clone(&self.published);
        let caller = self.agent_refresh.get(&path).cloned();
        let control = replay::campaign::recorded::OpenControl {
            cancel: Some(Arc::clone(&cancel)),
            progress: Some(progress),
            can_write_in: Some(Arc::new(move |folder| {
                published.now().can_refresh_in(folder) && caller.as_ref().is_none_or(|allow| allow(folder))
            })),
            priority_groups,
            on_shard_ready: Some(on_shard_ready),
            cache_root: Some(self.folders.content_cache.join("form-cache")),
            ..Default::default()
        };
        let wake_done = Arc::clone(&self.wake);
        let pending = Box::new(move || {
            let result = job_priority::confined(|| {
                job_priority::background_thread();
                job_priority::lowest_thread();
                io::refresh_analytics(&path, &reader, &joins, &control, on_waiting)
            });
            let _ = tx.send(RefreshSignal::Done(Box::new(result)));
            (wake_done)();
        });
        let upgrade = app_base::ui_types::SaveUpgrade { progress: None };
        self.analytics_refreshes.insert(role, AnalyticsRefresh { from_revision, cancel, rx, upgrade, waiting, work: RefreshWork::Queued(pending) });
        let updating = self.analytics_updating_for(role);
        self.dashboard.set_analytics_updating(role, updating);
        self.redraw = true;
    }

    fn start_next_refresh(&mut self) {
        if !self.cancelled_refreshes.is_empty() || self.analytics_refreshes.values().any(|entry| matches!(entry.work, RefreshWork::Running(_))) {
            return;
        }
        let Some((role, mut entry)) = self.analytics_refreshes.pop_first() else { return };
        let RefreshWork::Queued(work) = entry.work else { unreachable!() };
        match std::thread::Builder::new().name("analytics-refresh".into()).spawn(work) {
            Ok(handle) => {
                entry.work = RefreshWork::Running(handle);
                self.analytics_refreshes.insert(role, entry);
            }
            Err(error) => self.finish_analytics_refresh(role, entry.from_revision, Err(error)),
        }
    }

    fn cancel_analytics_refresh(&mut self, role: Role) {
        if let Some(entry) = self.analytics_refreshes.remove(&role) {
            entry.cancel.store(true, std::sync::atomic::Ordering::Release);
            if let RefreshWork::Running(handle) = entry.work {
                self.cancelled_refreshes.push(handle);
            }
            self.dashboard.set_analytics_updating(role, None);
        }
    }

    fn cancel_all_analytics_refreshes(&mut self) {
        let roles: Vec<Role> = self.analytics_refreshes.keys().copied().collect();
        for role in roles {
            self.cancel_analytics_refresh(role);
        }
    }

    fn reap_cancelled_refreshes(&mut self) {
        let mut kept = Vec::new();
        for handle in self.cancelled_refreshes.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                kept.push(handle);
            }
        }
        self.cancelled_refreshes = kept;
    }

    fn join_analytics_refreshes(&mut self) {
        join_refresh_handles(&mut self.analytics_refreshes, &mut self.cancelled_refreshes);
    }

    fn finish_analytics_refresh(
        &mut self,
        role: Role,
        from_revision: String,
        result: std::io::Result<Result<(Recording, Reader), replay::campaign::recorded::Views>>,
    ) {
        let current = match self.app.campaigns().slot(role).map(app_state::session::Slot::state) {
            Some(Campaign::Open { recording, following: None, .. }) if recording.revision == from_revision => recording.clone(),
            _ => return,
        };
        let result = match result {
            Ok(Ok((updated, _))) if updated.origin != current.origin => Ok(Err(replay::campaign::recorded::Views::NotUpdated(io::CHANGED_WHILE_OPENING.to_owned()))),
            result => result,
        };
        match result {
            Ok(Ok((new_recording, new_reader))) => {
                dashboard_base::stamps::first("analytics: current");
                let new_reader = Arc::new(new_reader);
                let outgoing = self.readers.insert(role, Arc::clone(&new_reader));
                self.rebind_reader_caches(role, outgoing.as_ref(), &new_reader);
                self.readers_rev = self.readers_rev.wrapping_add(1);
                self.prewarmed.remove(&role);
                let mut queue = VecDeque::new();
                let stale = self.step(AppEvent::Campaign(role, CampaignEvent::AnalyticsUpdated { from_revision, recording: new_recording }), &mut queue);
                self.drain(queue);
                if stale.is_none() {
                    self.dashboard.set_analytics_updating(role, None);
                    self.dashboard.refresh_not_up_to_date(role);
                    self.refresh_map_if_engaged_ready(outgoing.as_ref(), &new_reader, None);
                    self.redraw = true;
                }
            }
            Ok(Err(views)) => {
                let mut updated = current;
                updated.notices.retain(|notice| !matches!(notice, app_state::session::Notice::Analytics { .. }));
                if let Some(detail) = app_details::native::analytics_notice(&views) {
                    updated.notices.push(app_state::session::Notice::Analytics { detail: detail.to_owned() });
                }
                let mut queue = VecDeque::new();
                let _ = self.step(AppEvent::Campaign(role, CampaignEvent::AnalyticsUpdated { from_revision, recording: updated }), &mut queue);
                self.drain(queue);
                self.dashboard.set_analytics_updating(role, None);
                self.redraw = true;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                self.dashboard.set_analytics_updating(role, None);
            }
            Err(error) => {
                let views = replay::campaign::recorded::Views::NotUpdated(error.to_string());
                let mut updated = current;
                updated.notices.retain(|notice| !matches!(notice, app_state::session::Notice::Analytics { .. }));
                if let Some(detail) = app_details::native::analytics_notice(&views) {
                    updated.notices.push(app_state::session::Notice::Analytics { detail: detail.to_owned() });
                }
                let mut queue = VecDeque::new();
                let _ = self.step(AppEvent::Campaign(role, CampaignEvent::AnalyticsUpdated { from_revision, recording: updated }), &mut queue);
                self.drain(queue);
                self.dashboard.set_analytics_updating(role, None);
                self.redraw = true;
            }
        }
    }

    fn protect(&mut self) {
        let key = (self.app.changes(), self.readers_rev);
        if self.protected_key != Some(key) {
            self.protected_key = Some(key);
            self.published.set(self.protection());
            let state = self.app.export().state();
            if self.export_need.as_ref().is_some_and(|probe| !probe.current(state)) {
                self.export_need = None;
            }
            self.previews.cancel_superseded(state, self.export_need.as_ref().map(|probe| probe.id));
            if !matches!(state, app_state::export::Exporting::Configuring { .. })
                && let Some(worker) = &self.export_preview_worker
            {
                worker.clear();
            }
            if let app_state::export::Exporting::Configuring { preview, .. } = state
                && !matches!(preview, app_state::export::Preview::Shown | app_state::export::Preview::Whole)
            {
                self.export_counts = None;
            }
            let export_active = matches!(state, app_state::export::Exporting::Configuring { .. } | app_state::export::Exporting::Running { .. });
            if export_active {
                if !self.analytics_refreshes.is_empty() {
                    self.paused_analytics_for_export = true;
                    self.cancel_all_analytics_refreshes();
                }
            } else if self.paused_analytics_for_export {
                self.paused_analytics_for_export = false;
                let readers: Vec<(Role, Arc<Reader>)> = self.readers.iter().map(|(&role, reader)| (role, Arc::clone(reader))).collect();
                for (role, reader) in readers {
                    match reader.native().recorded().views {
                        replay::campaign::recorded::Views::Stale { .. } => self.queue_analytics_refresh(role, &reader, false),
                        replay::campaign::recorded::Views::Updating => self.queue_analytics_refresh(role, &reader, true),
                        _ => {}
                    }
                }
            }
        }
        self.reap_cancelled_refreshes();
        if *self.app.leaving() != app_state::leaving::Leaving::Staying {
            self.cancel_opening();
            self.cancel_all_analytics_refreshes();
        } else {
            if !self.opening.is_empty() {
                self.opening.retain(|role, entry| {
                    let active = self.app.campaigns().slot(*role).is_some_and(|slot| match slot.state() {
                        Campaign::Opening { token, .. } => *token == entry.token,
                        Campaign::Open { following: Some(following), .. } => following.token == entry.token,
                        _ => false,
                    });
                    if !active {
                        entry.cancel.store(true, std::sync::atomic::Ordering::Release);
                    }
                    active
                });
            }
            if !self.analytics_refreshes.is_empty() {
                let stale_roles: Vec<Role> = self
                    .analytics_refreshes
                    .iter()
                    .filter(|(role, entry)| {
                        !self.app.campaigns().slot(**role).is_some_and(|slot| {
                            matches!(slot.state(), Campaign::Open { recording, following: None, .. } if recording.revision == entry.from_revision)
                        })
                    })
                    .map(|(role, _)| *role)
                    .collect();
                for role in stale_roles {
                    self.cancel_analytics_refresh(role);
                }
            }
        }
        if !self.dispatched.is_empty() {
            let awaiting = self.app.awaiting();
            self.dispatched.retain(|(request, token, stopped)| {
                let awaited = awaiting.iter().any(|awaited| awaited.request == *request && awaited.token == *token);
                if !awaited {
                    stopped.store(true, std::sync::atomic::Ordering::Release);
                }
                awaited
            });
        }
    }

    pub fn frames_drawn(&self) -> u64 {
        self.counts.frames
    }

    fn map_points(&self) -> f32 {
        self.pixels_per_point / self.window_ppp
    }

    pub fn interface_zoom(&self) -> f32 {
        zoom(&self.app)
    }

    pub fn drawn_zoom(&self) -> f32 {
        self.drawn_zoom
    }

    pub fn explicit_data(&self) -> bool {
        self.folders.explicit_data
    }

    fn require_explicit_data(&self, step: &str) -> Result<(), String> {
        if self.folders.explicit_data {
            Ok(())
        } else {
            Err(format!("{}: “{step}” was refused.", crate::script::NEEDS_DATA))
        }
    }

    pub fn set_scratch(&mut self, folder: PathBuf) {
        self.scratch = Some(folder);
    }

    pub fn confine(&self, path: &Path, recording: bool) -> Result<(), String> {
        let refused = || format!("{}: {}", crate::script::CONFINED, path.display());
        let allowed: Vec<PathBuf> = std::iter::once(self.folders.data.clone()).chain(self.scratch.clone()).collect();
        let resolved = std::fs::canonicalize(path).ok().or_else(|| crate::publish::nearest_existing(path)).ok_or_else(refused)?;
        if !crate::publish::within(&resolved, &allowed) {
            return Err(refused());
        }
        let protection = self.protection();
        if recording {
            self.require_explicit_data("replace-on-open")?;
            let open = same_file::Handle::from_path(path).ok().is_some_and(|here| protection.open.iter().any(|open| same_file::Handle::from_path(open).is_ok_and(|handle| handle == here)));
            let guarded = protection.guarded();
            let protected = crate::publish::within(&resolved, &guarded)
                || crate::publish::nearest_existing(path).is_some_and(|ancestor| crate::publish::within(&ancestor, &guarded));
            return if open || protected { Err(format!("{}: {} was not written.", io::RECORDING_DESTINATION, path.display())) } else { Ok(()) };
        }
        crate::publish::judge(&protection, path)
    }

    pub fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        self.require_explicit_data("rename")?;
        self.confine(from, false)?;
        self.confine(to, false)?;
        std::fs::rename(from, to).map_err(|error| format!("{}: {error}", from.display()))
    }

    pub fn replace_on_open(&mut self, from: PathBuf) -> Result<(), String> {
        self.require_explicit_data("replace-on-open")?;
        self.confine(&from, false)?;
        self.replace_on_open = Some(from);
        Ok(())
    }

    pub fn unconfirm_writes(&self, writes: u32) {
        self.published.unconfirm_next(writes);
    }

    pub fn fail_writes(&self, writes: u32) {
        self.published.fail_next(writes);
    }

    pub fn hold_pool(&mut self, held: bool) {
        if let Some(gate) = self.held_pool.take() {
            *gate.0.lock().unwrap_or_else(PoisonError::into_inner) = false;
            gate.1.notify_all();
        }
        if held {
            let gate = Arc::new((Mutex::new(true), std::sync::Condvar::new()));
            for _ in 0..self.pool.threads() {
                let gate = Arc::clone(&gate);
                self.pool.run_named(HELD_BY_SCRIPT.to_owned(), move || {
                    let mut waiting = gate.0.lock().unwrap_or_else(PoisonError::into_inner);
                    while *waiting {
                        waiting = gate.1.wait(waiting).unwrap_or_else(PoisonError::into_inner);
                    }
                    Done::Held
                }, |_| Done::Held);
            }
            self.held_pool = Some(gate);
        }
    }

    pub fn hold_previews(&self) {
        self.previews.hold();
    }

    pub fn retry_widget(&mut self, index: usize) -> bool {
        self.dashboard.retry(index)
    }

    fn header_reads(&self, placements: &[app_state::layout::Placement]) -> Vec<Option<usize>> {
        placements
            .iter()
            .map(|placement| {
                let choices = crate::catalogue::header_rows(&placement.view)?.0.kind.choices()?;
                match self.dashboard.side(placement.id, choices.dataset)? {
                    views::Side::Read(state) => Some(Arc::as_ptr(&state) as usize),
                    views::Side::Without(_) => None,
                }
            })
            .collect()
    }

    fn share_folders(&mut self, folders: &app_state::settings::Folders) {
        let known = &self.shared_known;
        let recordings = folders.recordings.clone().filter(|chosen| known.recordings.as_ref().is_none_or(|known| !replay_settings::recorder_settings::same_path(known, chosen)));
        let user = (folders.user != known.user && folders.user != known.detected_user).then(|| folders.user.clone());
        if recordings.is_none() && user.is_none() {
            return;
        }
        if let Some(chosen) = &recordings {
            self.shared_known.recordings = Some(chosen.clone());
        }
        if let Some(user) = &user {
            self.shared_known.user.clone_from(user);
        }
        let store = self.folders.shared.clone();
        let default = store.default_recordings.clone();
        let written = store.change(move |shared| {
            if let Some(chosen) = recordings {
                shared.choose_recordings(chosen, &default)?;
            }
            if let Some(user) = user {
                shared.user = user;
            }
            Ok(())
        });
        match written {
            Ok(_) => self.shared_known.stamp = store.stamp(),
            Err(error) => self.post(About::Fact(SHARED_FOLDERS.into()), format!("Folders Not Shared: BattlePlan Recorder keeps its earlier folders until this saves. {error}"), Dismissal::ByUser),
        }
    }

    fn follow_shared_folders(&mut self) {
        let now = std::time::Instant::now();
        if self.shared_known.checked.is_some_and(|checked| now.saturating_duration_since(checked) < SHARED_CHECK) {
            return;
        }
        self.shared_known.checked = Some(now);
        let stamp = self.folders.shared.stamp();
        if stamp == self.shared_known.stamp {
            return;
        }
        self.shared_known.stamp = stamp;
        let Ok(read) = self.folders.shared.read() else { return };
        let next = SharedKnown { detected_user: self.shared_known.detected_user.clone(), checked: Some(now), ..SharedKnown::of(&self.folders.shared, &read) };
        if (next.user.as_ref(), next.recordings.as_ref()) == (self.shared_known.user.as_ref(), self.shared_known.recordings.as_ref()) {
            return;
        }
        let mut shared = next.folders();
        if shared.user.is_none() {
            shared.user.clone_from(&next.detected_user);
        }
        self.shared_known = next;
        self.act(AppEvent::FoldersShared(shared));
    }

    fn post(&mut self, about: About, text: String, dismissal: Dismissal) {
        self.drain([AppEvent::Notice(NoticeEvent::Post { about, text, dismissal })].into());
    }

    fn drain(&mut self, mut queue: VecDeque<AppEvent>) {
        while let Some(event) = queue.pop_front() {
            self.step(event, &mut queue);
        }
        if !self.app.export().behind()
            && let app_state::export::Exporting::Configuring { job, preview: app_state::export::Preview::Stale, .. } = self.app.export().state()
            && job.framed.viewport.is_some()
        {
            self.step(AppEvent::Export(ExportEvent::Preview), &mut queue);
            while let Some(event) = queue.pop_front() {
                self.step(event, &mut queue);
            }
        }
        self.protect();
    }

    fn step(&mut self, event: AppEvent, queue: &mut VecDeque<AppEvent>) -> Option<Ignored> {
        match self.app.step(event) {
            Outcome::Applied(effects) => {
                for effect in effects {
                    self.execute(effect, queue);
                }
                None
            }
            Outcome::Refused(_) => None,
            Outcome::Ignored(ignored) => Some(ignored),
        }
    }

    fn write<T: Document + Send + 'static>(&mut self, doc: Doc, token: Token, document: Stored<T>) {
        let (path, request) = match doc {
            Doc::Settings => (self.folders.documents.settings.clone(), app_state::snapshot::Request::Settings),
            Doc::Layouts => (self.folders.documents.layouts.clone(), app_state::snapshot::Request::Layouts),
            Doc::Notes => (self.folders.documents.notes.clone(), app_state::snapshot::Request::Notes),
        };
        let destination = path.clone();
        let label = format!("{} {token:?}", T::NAME);
        let published = Arc::clone(&self.published);
        let failed = destination.clone();
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = Arc::clone(&stopped);
        let channel_write = match self.app.settings().state() {
            app_state::document::Save::Saving { disk, writing, .. } if doc == Doc::Settings && writing.channel != disk.channel => Some(self.updates.channel_write(writing.channel)),
            _ => None,
        };
        let lane_path = path.clone();
        let run = move || {
            let result = io::write(&published, &path, &document, &stop).and_then(|warning| match channel_write {
                Some(write) => write().map(|shared_warning| warning.or(shared_warning)),
                None => Ok(warning),
            });
            Done::Written { doc, token, destination, result }
        };
        self.lane.push(crate::lane::Job {
            destination: lane_path, request, token, label, run: Box::new(run),
            failed: Box::new(move |why| Done::Written { doc, token, destination: failed, result: Err(why) }),
            stopped,
        });
        self.pump();
    }

    fn file_job(&mut self, token: Token, destination: PathBuf, what: &str, run: Box<dyn FnOnce(&crate::publish::Published, &std::sync::atomic::AtomicBool) -> (FilesEvent, Option<String>) + Send>) {
        let label = format!("{what} {} {token:?}", destination.display());
        let done = destination.clone();
        let failed = destination.clone();
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (stop, published) = (Arc::clone(&stopped), Arc::clone(&self.published));
        self.lane.push(crate::lane::Job { destination, request: app_state::snapshot::Request::Files, token, label, run: Box::new(move || {
            let (event, warning) = run(&published, &stop);
            Done::Filed { destination: done, event, warning }
        }), failed: Box::new(move |why| Done::Filed { destination: failed, event: FilesEvent::NotDone { token, why }, warning: None }), stopped });
        self.pump();
    }

    fn pump(&mut self) {
        let awaiting = self.app.snapshot().awaiting;
        for job in self.lane.next(|request, token| awaiting.iter().any(|awaited| awaited.request == *request && awaited.token == token)) {
            self.dispatched.push((job.request, job.token, Arc::clone(&job.stopped)));
            self.pool.run_named(job.label, job.run, job.failed);
        }
    }

    pub fn hold_files(&mut self, held: bool) {
        self.lane.hold(held);
        if !held {
            self.pump();
        }
    }

    pub fn lane(&self) -> crate::lane::View {
        self.lane.view()
    }

    fn execute(&mut self, effect: AppEffect, queue: &mut VecDeque<AppEvent>) {
        match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, path, joins, revision }) => {
                let replace = match self.replace_on_open.take() {
                    Some(from) => match self.confine(&path, true) {
                        Ok(()) => Ok(Some(from)),
                        Err(why) => Err(why),
                    },
                    None => Ok(None),
                };
                let art_folders = (!self.first_frame_drawn
                    && self.art.loader().is_none()
                    && self.prewarmed_art.is_none()
                    && self.app.campaigns().shown_role().unwrap_or(Role(0)) == role)
                    .then(|| {
                        let folders = self.app.folders();
                        Some((folders.game?, folders.user?, self.folders.content_cache.clone(), self.guard()))
                    })
                    .flatten();
                let control = self.begin_opening(role, token);
                self.pool.run(move || {
                    let cancelled = control.cancel.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
                    let result = if cancelled {
                        Err("The recording open was cancelled.".to_owned())
                    } else {
                        replace.and_then(|replace| io::open_watched_immediate(&path, &joins, || match replace {
                            Some(from) => std::fs::copy(&from, &path).map(drop).map_err(|error| format!("Couldn’t replace {} for the script: {error}", path.display())),
                            None => Ok(()),
                        }))
                    }
                    .and_then(|opened| match revision {
                        Some(revision) if opened.0.revision != revision => Err(format!("{} {}", crate::revision::ANOTHER_REVISION, path.display())),
                        _ => Ok(opened),
                    });
                    Done::Opened {
                        role,
                        token,
                        result: result
                            .map(|(recording, reader)| {
                                let reader = Arc::new(reader);
                                let art_loader = art_folders.map(|f| load_prewarmed_art(&reader, f));
                                Box::new((recording, reader, None, art_loader))
                            })
                            .map_err(unopened(&path)),
                    }
                }, move |why| Done::Opened { role, token, result: Err(Unopened { why, gone: false }) });
            }
            AppEffect::Campaign(role, CampaignEffect::Follow { token, path, joins }) => {
                let control = self.begin_opening(role, token);
                self.pool.run(
                    move || {
                        let cancelled = control.cancel.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
                        let result = if cancelled {
                            Err("The recording open was cancelled.".to_owned())
                        } else {
                            io::reopen_immediate(&path, &joins)
                        };
                        Done::Opened { role, token, result: result.map(|(recording, reader)| Box::new((recording, Arc::new(reader), None, None))).map_err(unopened(&path)) }
                    },
                    move |why| Done::Opened { role, token, result: Err(Unopened { why, gone: false }) },
                );
            }
            AppEffect::Campaign(role, CampaignEffect::Release { recording }) => {
                if let Some(entry) = self.opening.remove(&role) {
                    entry.cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                self.cancel_analytics_refresh(role);
                self.prewarmed.remove(&role);
                if let Some(reader) = self.readers.remove(&role) {
                    let path = reader.path();
                    if self.app.campaigns().holding(&path).is_none() {
                        self.agent_refresh.remove(&path);
                    }
                    self.readers_rev = self.readers_rev.wrapping_add(1);
                    self.counts.readers_released += 1;
                }
                if self.dashboard.shown().is_some_and(|key| key.role == Some(role) && key.recording == recording) {
                    self.dashboard.clear(&mut self.renderer);
                }
                content_reader_layers::release_playback_caches();
                shader_pipeline::artwork::release_caches();
                recording::broadcast_workers(engine_heap::return_freed);
                dashboard_engine::broadcast_workers(engine_heap::return_freed);
                engine_heap::purge_all();
            }
            AppEffect::Campaign(role, CampaignEffect::Check { token, revision, paths }) => {
                self.pool.run(move || {
                    let event = match crate::revision::first(&paths, &revision, crate::revision::at) {
                        Ok(to) => CampaignEvent::Repointed { token, to },
                        Err(why) => CampaignEvent::NotRepointed { token, why },
                    };
                    Done::Moved { role, event }
                }, move |why| Done::Moved { role, event: CampaignEvent::NotRepointed { token, why } });
            }
            AppEffect::Campaign(role, CampaignEffect::Repoint { path, .. }) => {
                if let Some(reader) = self.readers.get(&role) {
                    if let Some(guard) = self.agent_refresh.remove(&reader.path()) {
                        self.agent_refresh.insert(path.clone(), guard);
                    }
                    reader.repoint(path);
                }
            }
            AppEffect::Header(role, HeaderEffect::Resolve { token, slot, branch, hour }) => match self.readers.get(&role).map(Arc::clone) {
                Some(reader) => {
                    self.pool.run(
                        move || Done::Header { role, event: app_state::country::HeaderEvent::Resolved { token, holder: reader.countries(branch).ok().and_then(|countries| countries.holder(slot, hour)) } },
                        move |why| panicked("header country", why, Done::Header { role, event: app_state::country::HeaderEvent::Resolved { token, holder: None } }),
                    );
                }
                None => queue.push_back(AppEvent::Header(role, app_state::country::HeaderEvent::Resolved { token, holder: None })),
            },
            AppEffect::Header(_, HeaderEffect::Dropped { .. }) => {}
            AppEffect::PopOut(ask) => {
                if matches!(ask, app_state::map::PopOutEffect::Drop { .. }) {
                    self.popout_chrome = None;
                    self.popout_central = egui::Rect::ZERO;
                    self.popout_window_asks.clear();
                    if let Some((id, _)) = self.popout_menu_scene.take() {
                        let _ = self.renderer.remove_widget(id);
                    }
                    if self.full_screen == Some(FullScreen::PopOut) {
                        self.set_full_screen(None);
                    }
                }
                self.popout_asks.push(ask);
                self.redraw = true;
            }
            AppEffect::Map(surface, MapEffect::Create { token, generation, camera, showing, kept }) => {
                let folders = self.map_folders();
                let holder = self.readers.values().find(|reader| reader.holds(&showing.recording, &showing.revision, &showing.joins));
                let made = match holder.map(|reader| reader.map_source()).transpose() {
                    Ok(source) => {
                        let settings = self.map_settings();
                        let host = self.map_host();
                        let created = self.map.create((token, generation), (camera, &kept), &showing, source, &self.gpu.map, self.gpu.format, (&folders, &settings, host));
                        if created.is_ok() {
                            self.map.options(&self.app.map_options());
                        }
                        created
                    }
                    Err(why) => Err(why),
                };
                queue.push_back(AppEvent::Map(surface, match made {
                    Ok(()) => MapEvent::Created { token },
                    Err(why) => MapEvent::NotCreated { token, why },
                }));
            }
            AppEffect::Map(_, MapEffect::Configure { token, generation, camera }) => self.map.configure(token, generation, camera),
            AppEffect::Map(_, MapEffect::PointerGone) => {
                self.map.input(egui::Event::PointerGone);
                self.map_cursor = egui::CursorIcon::Default;
                self.redraw = true;
            }
            AppEffect::Map(_, MapEffect::Destroy { token }) => {
                let Some(teardown) = self.map.destroy_async(token) else { return };
                for reader in self.readers.values() {
                    reader.native().release_map();
                }
                content_reader_layers::release_playback_caches();
                shader_pipeline::artwork::release_caches();
                if !self.map.is_open() {
                    let cache_path = pipeline_cache_dir(&self.folders.data).join(crate::gpu_startup::PIPELINE_CACHE_FILE);
                    self.gpu_recycle.start(teardown, &self.gpu, cache_path, Arc::clone(&self.wake));
                } else {
                    self.gpu_recycle.run_teardown(teardown);
                }
            }
            AppEffect::Files(FilesEffect::Import { token, from }) => {
                let source = from.clone();
                self.file_job(token, from, "import", Box::new(move |_, _| match crate::theme_file::read(&source) {
                    Ok(theme) => (FilesEvent::Imported { token, theme }, None),
                    Err(why) => (FilesEvent::NotDone { token, why }, None),
                }));
            }
            AppEffect::Files(FilesEffect::Export { token, theme, to }) => {
                let destination = to.clone();
                self.file_job(token, to, "export", Box::new(move |published, stopped| match crate::theme_file::write(published, &destination, &theme, stopped) {
                    Ok(warning) => (FilesEvent::Exported { token }, warning),
                    Err(why) => (FilesEvent::NotDone { token, why }, None),
                }));
            }
            AppEffect::Files(FilesEffect::Store { token, from }) => {
                let (data, source, largest) = (self.folders.data.clone(), from.clone(), self.largest_image());
                self.file_job(token, from, "store", Box::new(move |published, stopped| match crate::theme_file::store_image(published, &data, &source, stopped, largest) {
                    Ok((image, warning)) => (FilesEvent::Stored { token, image }, warning),
                    Err(why) => (FilesEvent::NotDone { token, why }, None),
                }));
            }
            AppEffect::Library(LibraryEffect::List { token, folder }) => self.lists_run(token, folder),
            AppEffect::Edits(app_state::library::EditsEffect::Run { token, job }) => {
                let settings = self.folders.recorder_settings.clone();
                self.pool.run(move || Done::Edited { token, result: crate::library_controls::run(&job, &settings) }, move |why| Done::Edited { token, result: Err(why) });
            }
            AppEffect::Layouts(SaveEffect::Write { token, document }) => self.write(Doc::Layouts, token, *document),
            AppEffect::Settings(SaveEffect::Write { token, document }) => {
                self.share_folders(&document.0.folders);
                let effective = self.app.folders();
                let next_dirs = (
                    effective.game.unwrap_or_default(),
                    effective.user.unwrap_or_default(),
                );
                if content_reader_layers::install_dirs() != next_dirs {
                    content_reader_layers::set_install_dirs(next_dirs.0, next_dirs.1);
                    content_reader_layers::release_playback_caches();
                    for reader in self.readers.values() {
                        reader.reload_content();
                    }
                    self.readers_rev = self.readers_rev.wrapping_add(1);
                    self.countries.clear();
                    self.countries_failed.clear();
                    self.countries_asked.clear();
                    self.picker_countries = None;
                    self.groups.clear();
                    self.groups_asked.clear();
                    self.presets_loaded = None;
                    self.presets_asked = None;
                    self.dashboard.forget();
                    self.details.forget();
                    self.battles.forget();
                    self.games.forget();
                    self.art.retry();
                    self.redraw = true;
                }
                self.write(Doc::Settings, token, *document);
            }
            AppEffect::RetryArt => {
                self.art.retry();
                self.art_told = None;
                queue.push_back(AppEvent::Notice(NoticeEvent::Dismiss(About::Fact(FLAGS.into()))));
            }
            AppEffect::CheckFolders { token, folders } => {
                let (roots, protection) = (self.folders.roots.clone(), crate::publish::Protection::of(Vec::new(), &folders, self.app.session()));
                self.pool.run(move || Done::FoldersChecked { token, refused: crate::publish::holding(&roots, &protection) }, move |why| Done::FoldersChecked { token, refused: Some(why) });
            }
            AppEffect::Notes(SaveEffect::Write { token, document }) => self.write(Doc::Notes, token, *document),
            AppEffect::Export(effect) => self.export_effect(effect, queue),
            AppEffect::Update(effect) => self.updates.handle(effect, self.app.settings()),
            AppEffect::Input(InputEffect::Deliver { to, .. }) => {
                if let Some(event) = self.routing.event.clone() {
                    self.deliver(to, event);
                }
            }
            AppEffect::Input(InputEffect::Released { pointers, keys }) => {
                let at = self.routing.pointer.unwrap_or(egui::Pos2::ZERO);
                for (owner, _, buttons) in pointers {
                    for button in buttons.into_iter().filter_map(crate::input::native) {
                        self.give(owner, egui::Event::PointerButton { pos: at, button, pressed: false, modifiers: egui::Modifiers::NONE });
                    }
                    self.give(owner, egui::Event::PointerGone);
                }
                for (owner, code) in keys {
                    if let Some(key) = self.routing.keys.remove(&code) {
                        self.give(owner, crate::input::key_released(key));
                    }
                }
            }
            AppEffect::Input(InputEffect::Grab(on)) => {
                self.cursor_grab = Some(on);
                if !on {
                    self.map.release_input();
                }
            }
            AppEffect::Input(InputEffect::Shortcut(Shortcut::Search)) => {
                self.routing.shortcut_text = self.app.keymap().chords(Shortcut::Search).iter().find_map(|chord| match chord.key {
                    app_state::keys::Key::Char(ch) if !chord.ctrl && !chord.alt => Some(ch),
                    _ => None,
                });
                self.chrome.focus_search();
            }
            AppEffect::Input(InputEffect::Shortcut(Shortcut::FullScreen)) => {
                if self.app.page() == Location::Map && self.app.map_place() == Some(MapSurface::Page) {
                    self.window_asks.push(crate::chrome::WindowAsk::FullScreen(self.full_screen != Some(FullScreen::Main)));
                }
            }
            AppEffect::Input(InputEffect::Shortcut(Shortcut::Expand)) => {
                let focused = match self.app.input().focus() {
                    Surface::Widget(placement) => Some(placement),
                    _ => None,
                };
                if let Some(placement) = focused.or(self.app.expanded()) {
                    queue.push_back(AppEvent::Expand(app_state::frame::Expand::Toggle(placement)));
                }
            }
            AppEffect::Input(InputEffect::Shortcut(_)) => {}
            AppEffect::Exit => {
                self.cancel_opening();
                self.exit = true;
            }
        }
    }

    fn replies(&mut self) {
        for entry in self.opening.values_mut() {
            let mut latest = None;
            while let Ok(update) = entry.rx.try_recv() {
                latest = Some(update);
            }
            if let Some(update) = latest {
                entry.latest = Some(app_base::ui_types::SaveUpgrade { progress: update.fraction() });
                self.redraw = true;
            }
        }
        let mut finished_refreshes = Vec::new();
        let mut updated_roles = Vec::new();
        let mut ready_shards: Vec<(Role, String, Arc<Reader>, std::collections::BTreeSet<String>)> = Vec::new();
        for (&role, entry) in &mut self.analytics_refreshes {
            let mut changed = false;
            let mut done = None;
            let mut latest_reader: Option<Arc<Reader>> = None;
            let mut ready_groups = std::collections::BTreeSet::new();
            let prev_pct = entry.upgrade.progress.map(|fraction| (fraction.clamp(0.0, 1.0) * 100.0).round() as u32);
            let prev_waiting = entry.waiting;
            while let Some(signal) = next_refresh_signal(&entry.rx) {
                match signal {
                    RefreshSignal::Waiting => {
                        entry.upgrade.progress = None;
                        entry.waiting = true;
                        changed = true;
                    }
                    RefreshSignal::Progress(update) => {
                        entry.upgrade.progress = update.fraction();
                        entry.waiting = false;
                        changed = true;
                    }
                    RefreshSignal::ShardReady { reader, groups } => {
                        latest_reader = Some(reader);
                        ready_groups.extend(groups);
                    }
                    RefreshSignal::Done(result) => {
                        done = Some(*result);
                        break;
                    }
                }
            }
            if let Some(reader) = latest_reader
                && done.is_none()
            {
                ready_shards.push((role, entry.from_revision.clone(), reader, ready_groups));
            }
            if changed {
                let next_pct = entry.upgrade.progress.map(|fraction| (fraction.clamp(0.0, 1.0) * 100.0).round() as u32);
                if done.is_none() && (next_pct != prev_pct || entry.waiting != prev_waiting) {
                    updated_roles.push(role);
                }
                self.redraw = true;
            }
            if let Some(result) = done {
                finished_refreshes.push((role, entry.from_revision.clone(), result));
            }
        }
        for (role, from_revision, reader, groups) in ready_shards {
            self.apply_analytics_shards(role, &from_revision, reader, &groups);
        }
        for role in updated_roles {
            let updating = self.analytics_updating_for(role);
            self.dashboard.set_analytics_updating(role, updating);
        }
        for (role, from_revision, result) in finished_refreshes {
            if let Some(entry) = self.analytics_refreshes.remove(&role)
                && let RefreshWork::Running(handle) = entry.work
            {
                let _ = handle.join();
            }
            self.finish_analytics_refresh(role, from_revision, result);
        }
        let progressed = self.exporting.as_ref().and_then(|running| running.progress.lock().unwrap_or_else(PoisonError::into_inner).take().map(|progress| (running.token, progress)));
        if let Some((token, progress)) = progressed {
            self.drain([AppEvent::Export(ExportEvent::Progress { token, progress })].into());
        }
        self.drain_export_preview_done();
        let mut done = std::mem::take(&mut self.held);
        done.extend(self.pool.finished());
        let received = !done.is_empty();
        for one in done {
            self.reply(one);
        }
        let configuring_export = matches!(self.app.export().state(), app_state::export::Exporting::Configuring { .. });
        if received && self.pool.in_flight() == 0 && !self.keep_shared_caches && !configuring_export {
            content_reader_layers::release_playback_caches();
        }
        let update_events: VecDeque<AppEvent> = self.updates.take_events().into_iter().map(AppEvent::Update).collect();
        if !update_events.is_empty() {
            self.drain(update_events);
        }
        let effects = self.updates.poll_close_requests(&mut self.app, &mut self.exit);
        if !effects.is_empty() {
            let mut queue = VecDeque::new();
            for effect in effects {
                self.execute(effect, &mut queue);
            }
            self.drain(queue);
        }
    }

    fn follow_rewritten(&mut self) {
        if *self.app.leaving() != app_state::leaving::Leaving::Staying {
            return;
        }
        let mut rewritten = rewritten(&self.readers, self.app.campaigns());
        rewritten.retain(|event| match event {
            AppEvent::Campaign(role, _) => !self.analytics_refreshes.contains_key(role),
            _ => true,
        });
        if !rewritten.is_empty() {
            self.drain(rewritten);
        }
    }

    fn reply(&mut self, done: Done) {
        let mut queue = VecDeque::new();
        match done {
            Done::Opened { role, token, result: Ok(opened) } => {
                dashboard_base::stamps::first("open: ready");
                if self.opening.get(&role).is_some_and(|entry| entry.token == token) {
                    self.opening.remove(&role);
                }
                let (recording, reader, prewarmed, art_loader) = *opened;
                let followed = self.app.campaigns().slot(role).is_some_and(|slot| matches!(slot.state(), Campaign::Open { following: Some(following), .. } if following.token == token));
                let previous = self.readers.insert(role, Arc::clone(&reader));
                self.readers_rev = self.readers_rev.wrapping_add(1);
                let stale = self.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording }), &mut queue);
                let open = self.app.campaigns().slot(role).is_some_and(|slot| matches!(slot.state(), Campaign::Open { .. }));
                let held = self.readers.get(&role).is_some_and(|held| Arc::ptr_eq(held, &reader));
                if stale.is_none() && open && held {
                    self.counts.readers_opened += 1;
                    if followed && previous.is_some() {
                        self.counts.readers_released += 1;
                        self.dashboard.refresh_not_up_to_date(role);
                    }
                    self.prewarmed.remove(&role);
                    if let Some(warmed) = prewarmed {
                        if let Some((list, (first, last))) = warmed.countries {
                            let scope = CountryScope { role, reader: Arc::downgrade(&reader), content_gen: reader.content_generation(), branch: warmed.branch, hour: warmed.hour, first, last };
                            self.countries_failed.remove(&role);
                            answered(&mut self.countries, scope, Some(list));
                        }
                        if let Some(groups) = warmed.groups {
                            self.groups.insert(role, (Arc::downgrade(&reader), warmed.branch, groups));
                        }
                        if !warmed.deliveries.is_empty() {
                            self.prewarmed.insert(role, (Arc::downgrade(&reader), warmed.branch, warmed.deliveries));
                        }
                    }
                    if let Some(art_loader) = art_loader {
                        self.prewarmed_art = Some(art_loader);
                    }
                    if self.keep_shared_caches {
                        self.cancel_analytics_refresh(role);
                    } else {
                        match reader.native().recorded().views {
                            replay::campaign::recorded::Views::Stale { .. } => self.queue_analytics_refresh(role, &reader, false),
                            replay::campaign::recorded::Views::Updating => self.queue_analytics_refresh(role, &reader, true),
                            _ => self.cancel_analytics_refresh(role),
                        }
                    }
                } else {
                    self.counts.readers_stale += 1;
                    if held {
                        match previous {
                            Some(previous) => self.readers.insert(role, previous),
                            None => self.readers.remove(&role),
                        };
                        self.readers_rev = self.readers_rev.wrapping_add(1);
                    }
                }
            }
            Done::IdeaPresets { key, presets } => {
                if self.presets_asked == Some(key) {
                    self.presets_asked = None;
                }
                self.caches_releasing.remove(&key.1);
                if self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role).map(|reader| (role, Arc::as_ptr(reader) as usize, reader.content_generation()))) == Some(key) {
                    self.presets_loaded = Some(key);
                    self.app.set_recording_presets(presets);
                    self.redraw = true;
                }
            }
            Done::FeedCounts { key, result } => {
                if self.feed_counts_asked == Some(key) {
                    self.feed_counts_asked = None;
                }
                if let Err(why) = result {
                    if let Some(reader) = self.readers.get(&key.0).filter(|r| Arc::as_ptr(r) as usize == key.1) {
                        reader.record_feed_kind_counts_error(key.2, why.clone());
                    }
                    self.post(About::Fact("Event feed counts".into()), why, Dismissal::ByUser);
                }
                self.redraw = true;
            }
            Done::CachesReleased(ptrs) => {
                for ptr in ptrs {
                    self.caches_releasing.remove(&ptr);
                }
            }
            Done::TabWarmed { id, key, page, completed } => {
                let is_current = self.tab_prewarm.in_flight.as_ref().is_some_and(|(cur, ..)| *cur == id);
                if is_current {
                    self.tab_prewarm.in_flight = None;
                }
                if is_current && completed && self.tab_prewarm.key.as_ref() == Some(&key) {
                    self.tab_prewarm.warmed.insert(page);
                    self.due_for("tab prewarm", 0.15);
                }
            }
            Done::Opened { role, token, result: Err(Unopened { why, gone }) } => {
                if self.opening.get(&role).is_some_and(|entry| entry.token == token) {
                    self.opening.remove(&role);
                }
                self.step(AppEvent::Campaign(role, CampaignEvent::NotOpened { token, why, gone }), &mut queue);
            }
            Done::Listed { token, born, result } => {
                dashboard_base::stamps::first("library: ready");
                self.startup_listing = false;
                if result.is_ok() {
                    self.watch_failed = None;
                    if self.watcher.as_ref().is_some_and(|watcher| watcher.born() != born)
                        && let Some(old) = self.watcher.take()
                    {
                        self.retire(old);
                        self.watching = None;
                    }
                }
                let event = match result {
                    Ok(entries) => LibraryEvent::Listed { token, entries },
                    Err(why) => LibraryEvent::NotListed { token, why },
                };
                self.step(AppEvent::Library(event), &mut queue);
            }
            Done::Edited { token, result } => self.step(AppEvent::Edits(app_state::library::EditsEvent::Done { token, result }), &mut queue).map_or((), drop),
            Done::Flags(Ok(flags)) => self.step(AppEvent::Edits(app_state::library::EditsEvent::Loaded(flags)), &mut queue).map_or((), drop),
            Done::Flags(Err(why)) => self.post(About::Fact(crate::library_controls::FLAGS.into()), why, Dismissal::ByUser),
            Done::Filed { destination, event, warning } => {
                self.lane.done(&destination);
                if let Some(warning) = warning {
                    self.post(About::Fact(format!("{UNCONFIRMED} {}", destination.display())), format!("{UNCONFIRMED}: {}: {warning}", destination.display()), Dismissal::ByUser);
                }
                let event = match event {
                    FilesEvent::Imported { token, theme } => match self.app.settings().value().themes.iter().find(|saved| saved.id == theme.id) {
                        Some(saved) => FilesEvent::NotDone { token, why: format!("{} “{}”; edit that one, or change the file and import it again.", crate::theme_file::ALREADY_SAVED, saved.name) },
                        None => FilesEvent::Imported { token, theme },
                    },
                    other => other,
                };
                let failed = match &event {
                    FilesEvent::NotDone { why, .. } => self.app.files().job().map(|job| (app_state::files::failure(job), why.clone())),
                    _ => None,
                };
                self.step(AppEvent::Files(event), &mut queue);
                if let Some((title, why)) = failed.filter(|_| self.app.location() != Location::Settings(app_state::app::Section::Appearance)) {
                    self.post(About::Fact(FILE_JOB.into()), format!("{title} {why}"), Dismissal::ByUser);
                }
                self.pump();
            }
            Done::Chosen { job: Some(job) } => self.act(AppEvent::Files(FilesEvent::Start(job))),
            Done::Chosen { job: None } => {}
            Done::PickedRecording { path: Some(path), replace_failed } => {
                self.chrome.dismiss_archive();
                self.act(AppEvent::Open(path));
                if let Some((role, old)) = replace_failed
                    && matches!(self.app.campaigns().slot(role).map(|slot| slot.state()), Some(Campaign::Failed { path, .. }) if path == &old)
                {
                    self.act(AppEvent::Campaign(role, CampaignEvent::Close));
                }
            }
            Done::PickedRecording { path: None, .. } => {}
            #[cfg(windows)]
            Done::RecorderPanel(Ok(())) => self.act(AppEvent::Notice(NoticeEvent::End(About::Fact(crate::recorder_launch::RECORDER.into())))),
            #[cfg(windows)]
            Done::RecorderPanel(Err(why)) => self.post(About::Fact(crate::recorder_launch::RECORDER.into()), why, Dismissal::ByUser),
            Done::Forgotten(Ok(())) => {}
            Done::Forgotten(Err(why)) => self.post(About::Fact(BACKDROP_IMAGE.into()), why, Dismissal::ByUser),
            Done::Backdrop { name, result } => {
                let about = About::Fact(BACKDROP_IMAGE.into());
                let shown = self.look.theme.images().any(|held| held == name) && !self.backdrop_pixels.iter().any(|held| held.name == name);
                match result {
                    _ if !shown => {}
                    Err(why) => self.post(about, why, Dismissal::BySender),
                    Ok(pixels) => {
                        self.backdrop_pixels.push(pixels);
                        self.drain([AppEvent::Notice(NoticeEvent::End(about))].into());
                        self.dress();
                        self.redraw = true;
                    }
                }
            }
            Done::Written { doc, token, destination, result } => {
                self.lane.done(&destination);
                let about = About::Fact(format!("{UNCONFIRMED} {}", doc.name()));
                match &result {
                    Ok(Some(warning)) => {
                        self.unconfirmed.insert(doc, warning.clone());
                        self.post(about, format!("{UNCONFIRMED}: the {}: {warning}", doc.name()), Dismissal::ByUser);
                    }
                    Ok(None) => {
                        if self.unconfirmed.remove(&doc).is_some() {
                            self.drain([AppEvent::Notice(NoticeEvent::End(about))].into());
                        }
                    }
                    Err(_) => {}
                }
                let event = match doc {
                    Doc::Settings => AppEvent::SettingsWrite(saved(token, result)),
                    Doc::Layouts => AppEvent::LayoutsWrite(saved(token, result)),
                    Doc::Notes => AppEvent::NotesWrite(saved(token, result)),
                };
                self.step(event, &mut queue);
                if doc == Doc::Settings {
                    self.updates.settings_written(self.app.settings());
                }
                self.pump();
            }
            Done::Delivered { generation, deliveries, .. } => {
                dashboard_base::stamps::first("first answers applied");
                self.dashboard.arrived(generation, deliveries);
            }
            Done::Skipped { generation, requests, .. } => self.dashboard.skipped(generation, &requests),
            Done::InvalidGame => self.post(About::Fact(app_state::app::FOLDER_REFUSED.into()), dashboard_core::config::MISSING_GAME.into(), Dismissal::ByUser),
            Done::Picked { folder, path: Some(path) } => {
                if folder == crate::settings_page::Folder::Game {
                    let refused = About::Fact(app_state::app::FOLDER_REFUSED.into());
                    if self.app.notices().about(&refused).is_some_and(|notice| notice.text == dashboard_core::config::MISSING_GAME) {
                        queue.push_back(AppEvent::Notice(NoticeEvent::Dismiss(refused)));
                    }
                }
                let next = folder.with(self.app.settings().value(), Some(path));
                self.step(AppEvent::Settings(next), &mut queue);
            }
            Done::Picked { path: None, .. } => {}
            Done::LastResortFonts => {
                let families = self.look.families.clone();
                dashboard_base::stamps::span("fonts: refont with system CJK", || {
                    self.chrome.refont(&families);
                    if let Some(chrome) = &mut self.popout_chrome {
                        chrome.refont(&families);
                    }
                });
                self.redraw = true;
            }
            Done::Fonts(catalogue) => {
                self.installed = catalogue.map_or(Installed::Unasked, Installed::Ready);
                self.redraw = true;
            }
            Done::Detected(found) => {
                let safe = safe_detected(found, &self.folders.roots, self.app.session());
                if safe.is_empty() {
                    self.post(About::Fact(DETECT.into()), FOLDERS_NOT_FOUND.into(), Dismissal::ByUser);
                } else {
                    let mut next = self.app.settings().value().clone();
                    let rescan = next.folders.game.is_some() && next.folders.user.is_some();
                    if (rescan || next.folders.game.is_none()) && safe.game.is_some() {
                        next.folders.game = safe.game;
                    }
                    if (rescan || next.folders.user.is_none()) && safe.user.is_some() {
                        next.folders.user = safe.user;
                    }
                    if next.folders != self.app.settings().value().folders {
                        self.step(AppEvent::Settings(next), &mut queue);
                    } else if !rescan {
                        self.post(About::Fact(DETECT.into()), FOLDERS_NOT_FOUND.into(), Dismissal::ByUser);
                    }
                }
            }
            Done::Held => {}
            Done::CacheSize { visit, result } if visit == self.diagnostics_visit => {
                self.cache = Some(match result {
                    Ok((bytes, unreadable)) => CacheMeasure::Measured { bytes, unreadable },
                    Err(why) => CacheMeasure::Failed(why),
                });
                self.redraw = true;
            }
            Done::CacheSize { .. } => {}
            Done::VisualMods { folders, asked, result } => {
                self.visual_mods.take(folders, asked, result);
                self.redraw = true;
            }
            Done::GameSettings { asked, result, map_scale } => {
                if self.game_asked.as_ref() == Some(&asked) {
                    self.game_asked = None;
                }
                self.game_settings.take(asked, result, map_scale);
                self.redraw = true;
            }
            Done::Header { role, event } => self.step(AppEvent::Header(role, event), &mut queue).map_or((), drop),
            Done::Groups { role, reader, content_gen, branch, result } => {
                self.groups_asked.remove(&(role, branch));
                if self.readers.get(&role).is_some_and(|current| reader.ptr_eq(&Arc::downgrade(current)) && current.content_generation() == content_gen) {
                    self.groups.insert(role, (reader, branch, result));
                }
                self.redraw = true;
            }
            Done::Countries { scope, picker, result } => {
                if self.countries_asked.get(&scope.role) == Some(&scope) {
                    self.countries_asked.remove(&scope.role);
                }
                let current = self.readers.get(&scope.role).is_some_and(|reader| {
                    scope.reader.ptr_eq(&Arc::downgrade(reader))
                        && reader.content_generation() == scope.content_gen
                        && !reader.superseded()
                });
                match result {
                    _ if !current => {}
                    Ok((list, (first, last))) => {
                        self.countries_failed.remove(&scope.role);
                        let scope = CountryScope { first, last, ..scope };
                        if picker {
                            self.picker_countries = Some((scope, list));
                        } else {
                            answered(&mut self.countries, scope, Some(list));
                        }
                    }
                    Err(why) => {
                        self.countries_failed.insert(scope.role, (scope.clone(), why.clone()));
                        if !picker {
                            answered(&mut self.countries, scope, None);
                        }
                        self.post(About::Fact(crate::header::HEADER.into()), why, Dismissal::ByUser);
                    }
                }
                self.redraw = true;
            }
            Done::ChromeArt { source, .. } if source != self.art.token() => {}
            Done::HeaderShield { source, art, size, result } => self.header_shield_done(source, art, size, result),
            Done::ChromeArt { source, art, size, result } => {
                if let Ok(Some(note)) = result.as_ref().map(|image| image.fallback.as_ref()) {
                    *self.art.fallbacks.entry(note.clone()).or_default() += 1;
                }
                let context = self.chrome.context().clone();
                if let Some(held) = self.chrome_art.get_mut(&(source, Arc::clone(&art), size)) {
                    held.shown = Some(result.map(|image| context.load_texture(format!("flag {source} {art} {}x{}", size[0], size[1]), egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba), egui::TextureOptions::LINEAR)));
                    self.redraw = true;
                }
            }
            Done::Aircraft(result) => {
                if self.aircraft.finish(result) {
                    self.redraw = true;
                }
            }
            Done::BattleLinked { id, result } => {
                let result = match result {
                    Ok(linked) => linked,
                    Err(why) => Err(why),
                };
                self.battles.linked(id, result);
                self.redraw = true;
            }
            Done::SinkingResolved { id, result } => {
                self.battles.sinking_resolved(id, result);
                self.redraw = true;
            }
            Done::LandCourse { id, result } => {
                self.battles.land_course_loaded(id, result);
                self.redraw = true;
            }
            Done::NavalDetail { id, result } => {
                self.battles.naval_detail_loaded(id, result);
                self.redraw = true;
            }
            Done::BattleRows { id, result } => {
                self.battles.rows_loaded(id, result);
                self.redraw = true;
            }
            Done::NavalHover { ticket, read } => {
                if self.naval_hover.arrived(ticket, read) {
                    self.redraw = true;
                }
            }
            Done::GameComposed(reply) => {
                if self.games.composed(reply) {
                    self.redraw = true;
                }
            }
            Done::LeaderDossier { id, ticket, result } => {
                if self.leaders.loaded(id, ticket, result) {
                    self.redraw = true;
                }
            }
            Done::ReaderWindow { id, ticket, handle, facts, links } => {
                if self.reader_windows.loaded(id, ticket, handle, links) {
                    self.details.replace(id, Arc::new(facts));
                    self.redraw = true;
                }
            }
            Done::Moved { role, event } => self.step(AppEvent::Campaign(role, event), &mut queue).map_or((), drop),
            Done::FoldersChecked { token, refused } => self.step(AppEvent::FoldersChecked { token, refused }, &mut queue).map_or((), drop),
            Done::ExportPicked { token, path } => queue.push_back(AppEvent::Export(ExportEvent::Picked { token, path })),
            Done::BattleBackdrop { id, key, result } => match result {
                Ok(shot) => self.backdrop_drawn(id, key, &shot),
                Err(why) => crate::missing::met("Battle backdrop", &why, None),
            },
            Done::MapStill { work, result } => {
                if self.map_still.as_mut().is_some_and(|held| held.finish(work, result, self.chrome.context())) {
                    self.redraw = true;
                }
            }
            Done::ExportThumb { framing, shot } => {
                self.export_thumb_busy = false;
                if let Some((_, slot)) = self.export_thumbs.iter_mut().find(|(held, _)| *held == framing)
                    && let Ok(shot) = shot
                {
                    let image = egui::ColorImage::from_rgba_unmultiplied([shot.width as usize, shot.height as usize], &shot.rgba);
                    *slot = Some(self.chrome.context().load_texture(format!("export framing {}", framing.hour), image, egui::TextureOptions::LINEAR));
                }
                self.redraw = true;
            }
            Done::ExportUnits { key, units } => {
                if let Some((held, slot)) = self.export_units.as_mut()
                    && *held == key
                {
                    *slot = Some(units);
                    self.redraw = true;
                }
            }
            Done::ExportNeed { id, need } => {
                if let Some(probe) = self.export_need.as_mut().filter(|probe| probe.id == id) {
                    probe.need = Some(need);
                    self.redraw = true;
                }
            }
            Done::ExportPreviewed { token, result, render_ms } => match result {
                Ok(preview) => {
                    if self.step(AppEvent::Export(ExportEvent::PreviewShown { token }), &mut queue).is_none() {
                        self.sync_export_source();
                        self.export_bands = preview.bands.clone();
                        self.export_counts = Some(preview.counts);
                        self.export_shot = Some((token, preview));
                        self.export_preview_render_ms = Some(render_ms);
                        self.redraw = true;
                    }
                }
                Err(why) => queue.push_back(AppEvent::Export(ExportEvent::PreviewFailed { token, why })),
            },
            Done::Exported { token, result } => {
                if self.exporting.as_ref().is_some_and(|running| running.token == token) {
                    self.exporting = None;
                }
                match result {
                    Ok(finished) => queue.push_back(AppEvent::Export(ExportEvent::Finished { token, output: finished.path, warnings: finished.warnings })),
                    Err((why, held)) => {
                        let partial = held.as_ref().map(|held| held.through());
                        self.export_held = held.map(|held| (token, held));
                        queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why, partial }));
                    }
                }
            }
            Done::ExportPartial { token, result } => match result {
                Ok(saved) => queue.push_back(AppEvent::Export(ExportEvent::Finished { token, output: saved.path, warnings: saved.warning.into_iter().collect() })),
                Err(why) => queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why, partial: None })),
            },
            Done::ExportProbed(note) => self.export_encoder = Some(note),
            Done::EncodersProbed { backend, found } => {
                if self.encoders.as_ref().is_some_and(|(probed, _)| *probed == backend) {
                    self.encoders = Some((backend, Some(found)));
                }
            }
            Done::EncoderPicked(Some(path)) => {
                let mut next = self.app.settings().value().clone();
                next.export_backend = app_state::settings::ExportBackend::Ffmpeg(Some(path));
                self.step(AppEvent::Settings(next), &mut queue);
            }
            Done::EncoderPicked(None) => {}
            Done::ExportSummarized { key, summary } => {
                if let (Some(key), Some((counted, held))) = (key, self.export_summary.as_mut())
                    && *counted == key
                {
                    *held = summary;
                }
            }
            Done::ExportRevealed(result) => {
                if let Err(why) = result {
                    self.post(About::Fact(EXPORT.into()), why, Dismissal::ByUser);
                }
            }
            Done::Panicked { job, why, then } => {
                self.post(About::Fact(format!("{job} job")), why, Dismissal::ByUser);
                self.reply(*then);
            }
            Done::Art(done) => {
                let queue = self.gpu.queue().clone();
                if let Some(why) = self.art.reply(done, &mut self.renderer, &queue) {
                    self.post(About::Fact(FLAGS.into()), why, Dismissal::ByUser);
                }
                self.redraw = true;
            }
            Done::Watching { folder, result } => match result {
                Ok(Some(watcher)) if self.watching.as_ref() == Some(&folder) => {
                    self.watcher = Some(watcher);
                    self.refreshes += 1;
                }
                Ok(Some(stale)) => self.retire(stale),
                Ok(None) => {
                    if self.watching.as_ref() == Some(&folder) {
                        self.watching = None;
                        self.watch_failed = Some(folder);
                    }
                }
                Err(why) => {
                    if self.watching.as_ref() == Some(&folder) {
                        self.watching = None;
                        self.watch_failed = Some(folder);
                    }
                    self.post(About::Fact(WATCHER.into()), why, Dismissal::ByUser);
                }
            },
        }
        self.drain(queue);
    }

    pub fn routed_hover(&self) -> Option<Surface> {
        self.routing.hovered
    }

    pub fn seconds(&self) -> f64 {
        self.time
    }

    pub fn frame_cpu_ns(&self) -> u64 {
        self.passes.frame_ns()
    }

    pub fn passes(&self) -> &crate::passes::Passes {
        &self.passes
    }

    pub fn pool_cpu_ns(&self) -> u64 {
        self.pool.cpu_ns()
    }

    pub fn data_roots(&self) -> &[PathBuf] {
        &self.folders.roots
    }

    pub fn renderer_memory(&self) -> scene_render::MemoryStats {
        self.renderer.memory()
    }

}

type CountriesRead = BTreeMap<Role, (CountryScope, Arc<[crate::header::Country]>)>;

fn chosen_country(followed: app_state::country::Followed<'_>, list: &[crate::header::Country]) -> Option<crate::header::Country> {
    let (tag, slot) = followed.selection()?;
    if matches!(followed, app_state::country::Followed::Country { .. })
        && let Some(holder) = list.iter().find(|country| country.slot == slot && country.tag.split('#').next() == Some(tag))
    {
        return Some(holder.clone());
    }
    Some(crate::header::Country { selectable: true, tag: tag.to_owned(), slot, name: None, name_missing: None, art: None, colour: None })
}

fn answered(read: &mut CountriesRead, scope: CountryScope, list: Option<Arc<[crate::header::Country]>>) {
    match list {
        Some(list) => {
            let list = match read.get(&scope.role) {
                Some((_, held)) if **held == *list => Arc::clone(held),
                _ => list,
            };
            drop(read.insert(scope.role, (scope, list)));
        }
        None => drop(read.remove(&scope.role)),
    }
}

fn read_for<'a>(stored: Option<&'a (CountryScope, Arc<[crate::header::Country]>)>, scope: &CountryScope) -> Option<&'a (CountryScope, Arc<[crate::header::Country]>)> {
    stored.filter(|(at, _)| at.reader.ptr_eq(&scope.reader) && at.branch == scope.branch)
}

struct Lent<'a>(&'a mut crate::map::MapView);

impl crate::headless::draw::PreparedPass for Lent<'_> {
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target_size: [u32; 2], layout: &crate::headless::draw::DrawLayout) -> Vec<wgpu::CommandBuffer> {
        crate::headless::draw::PreparedPass::prepare(self.0, device, queue, encoder, target_size, layout)
    }

    fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, target_size: [u32; 2], clip: Option<crate::headless::draw::PixelClip>) {
        crate::headless::draw::PreparedPass::render(self.0, device, queue, encoder, target, target_size, clip);
    }
}

pub(crate) const EVERY_COUNTRY: &str = "Every Country";

pub(crate) fn multi_country_chip(
    catalogue: &app_state::layout::Catalogue,
    placement: &app_state::layout::Placement,
    lookup: &dyn Fn(&str) -> (String, Option<widget_core::Art>, bool),
) -> Option<widget_core::CountryChip> {
    use app_state::layout::{OptionKind, OptionValue};
    let entry = catalogue.view(&placement.view)?;
    let option = entry.options.iter().find(|opt| opt.kind == OptionKind::Countries).filter(|opt| opt.when.is_none() || app_state::layout::Catalogue::shown(entry, &placement.options).contains(opt))?;
    if let Some(OptionValue::Countries(tags)) = placement.options.get(&option.name)
        && !tags.is_empty()
    {
        if tags.len() > 1 {
            let count = u32::try_from(tags.len()).unwrap_or(u32::MAX);
            return Some(widget_core::CountryChip { label: format!("{count} Countries"), art: Some(widget_core::Icon::Globe.art()), count: Some(count), shown: None, pinned: false });
        }
        let (name, art, present) = lookup(&tags[0]);
        let label = if present { name } else { format!("{name} · Not at this date") };
        return Some(widget_core::CountryChip { label, art: if present { art } else { None }, count: None, shown: None, pinned: false });
    }
    let top_limit = entry
        .options
        .iter()
        .find(|opt| opt.name == views::common::TOP.name)
        .and_then(|opt| match placement.options.get(&opt.name) {
            Some(OptionValue::Count(count)) => *count,
            _ => match opt.kind {
                OptionKind::Count { default, .. } => default,
                _ => None,
            },
        });
    let label = match top_limit {
        Some(n) => format!("Top {n}"),
        None => EVERY_COUNTRY.to_owned(),
    };
    Some(widget_core::CountryChip { label, art: Some(widget_core::Icon::Globe.art()), count: top_limit, shown: None, pinned: false })
}

fn escape(event: &egui::Event) -> bool {
    matches!(event, egui::Event::Key { key: egui::Key::Escape, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none())
}

fn in_map_points(event: egui::Event, per_chrome_point: f32) -> egui::Event {
    let scaled = |at: egui::Pos2| (at.to_vec2() * per_chrome_point).to_pos2();
    match event {
        egui::Event::PointerMoved(at) => egui::Event::PointerMoved(scaled(at)),
        egui::Event::PointerButton { pos, button, pressed, modifiers } => egui::Event::PointerButton { pos: scaled(pos), button, pressed, modifiers },
        other => other,
    }
}

fn saved<T>(token: Token, result: Result<Option<String>, String>) -> SaveEvent<T> {
    match result {
        Ok(_) => SaveEvent::Written(token),
        Err(why) => SaveEvent::NotWritten(token, why),
    }
}


#[derive(Clone, Debug, PartialEq, Eq)]
enum IntentAction {
    Copy(String),
    OpenDetail(widget_core::family::Open),
    Announce(String),
    OpenPopover(app_state::frame::Popover),
    ChooseColumns,
    Choose,
    OpenIconMenu { at: (i32, i32) },
    Retry,
    ShowDetails(String),
    Rows(Arc<str>, Vec<Arc<str>>),
    Pick { option: Arc<str>, set: widget_core::body::Set },
    Collect { into: Arc<str>, option: Arc<str>, key: Arc<str> },
    Expand,
    ChromeOnly,
}

fn picked(set: &widget_core::body::Set, kind: Option<views::OptionKind>) -> Option<app_state::layout::OptionValue> {
    use app_state::layout::OptionValue;
    use widget_core::body::Set;
    Some(match (set, kind?) {
        (Set::Choice(choice), views::OptionKind::Choice { .. }) => OptionValue::Choice(choice.to_string()),
        (Set::Toggle(on), views::OptionKind::Toggle { .. }) => OptionValue::Toggle(*on),
        (Set::Every, views::OptionKind::Country) => OptionValue::NoCountry,
        (Set::Every, views::OptionKind::Countries) => OptionValue::Countries(Vec::new()),
        (Set::Every, views::OptionKind::Row(_)) => OptionValue::Row(None),
        (Set::Every, views::OptionKind::Rows(_)) => OptionValue::Rows(Vec::new()),
        (Set::Every, views::OptionKind::Text { .. }) => OptionValue::Text(String::new()),
        _ => return None,
    })
}

fn choose_popover(view: &app_state::layout::ViewRef) -> app_state::frame::Popover {
    let in_header = crate::catalogue::find(view).and_then(|found| Some(found.choose?.option == found.header_rows()?.0.name));
    if in_header == Some(true) { app_state::frame::Popover::Measure } else { app_state::frame::Popover::Countries }
}

fn classify_intent(intent: widget_core::Intent) -> IntentAction {
    use app_state::frame::Popover;
    use widget_core::body::Action;
    use widget_core::{FrameControl, Intent};
    match intent {
        Intent::Copy { text } => IntentAction::Copy(text),
        Intent::OpenDetail(open) => IntentAction::OpenDetail(open),
        Intent::Announce(text) => IntentAction::Announce(text),
        Intent::Drill(_) => IntentAction::ChromeOnly,
        Intent::Rows { option, keys } => IntentAction::Rows(option, keys),
        Intent::Collect { into, option, key } => IntentAction::Collect { into, option, key },
        Intent::ChooseColumns => IntentAction::ChooseColumns,
        Intent::IconMenu { at } => IntentAction::OpenIconMenu { at },
        Intent::Control(control) => match control {
            FrameControl::Menu => IntentAction::OpenPopover(Popover::Settings),
            FrameControl::Country => IntentAction::OpenPopover(Popover::Countries),
            FrameControl::Time => IntentAction::OpenPopover(Popover::Time),
            FrameControl::ViewMenu => IntentAction::OpenPopover(Popover::View),
            FrameControl::Measure => IntentAction::OpenPopover(Popover::Measure),
            FrameControl::Expand => IntentAction::Expand,
            FrameControl::Grip | FrameControl::Icon | FrameControl::Title | FrameControl::Back | FrameControl::Crumb(_) | FrameControl::Total | FrameControl::Scope => IntentAction::ChromeOnly,
        },
        Intent::State(action) => match action {
            Action::ChooseCountry | Action::ChooseCountries => IntentAction::OpenPopover(Popover::Countries),
            Action::Choose(_) => IntentAction::Choose,
            Action::Pick(pick) => IntentAction::Pick { option: pick.option, set: pick.set },
            Action::Back(_) => IntentAction::ChromeOnly,
            Action::ChangeTime => IntentAction::OpenPopover(Popover::Time),
            Action::Retry(_) => IntentAction::Retry,
            Action::Details { technical } => IntentAction::ShowDetails(technical),
        },
    }
}

fn widget_wheel_delta(unit: egui::MouseWheelUnit, delta: egui::Vec2, ppp: f32, row_height: f32, zoom: f32, widget: scene_marks::Rect) -> scene_marks::Point {
    let (sx, sy) = match unit {
        egui::MouseWheelUnit::Point => (ppp, ppp),
        egui::MouseWheelUnit::Line => {
            let line = row_height * zoom;
            (line, line)
        }
        egui::MouseWheelUnit::Page => (widget.width(), widget.height()),
    };
    scene_marks::Point::new(-delta.x * sx, -delta.y * sy)
}

fn widget_wheel_step(unit: egui::MouseWheelUnit, delta: egui::Vec2) -> widget_core::Step {
    let turns = -delta.y;
    let whole = turns != 0.0 && turns.fract() == 0.0 && turns.abs() <= i32::MAX as f32;
    match unit {
        egui::MouseWheelUnit::Line if whole => widget_core::Step::Notches(turns as i32),
        egui::MouseWheelUnit::Page if whole => widget_core::Step::Pages(turns as i32),
        egui::MouseWheelUnit::Point | egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => widget_core::Step::Free,
    }
}

fn nav(key: egui::Key) -> Option<widget_core::Nav> {
    use widget_core::Nav;
    Some(match key {
        egui::Key::ArrowUp => Nav::Up,
        egui::Key::ArrowDown => Nav::Down,
        egui::Key::ArrowLeft => Nav::Left,
        egui::Key::ArrowRight => Nav::Right,
        egui::Key::Home => Nav::Home,
        egui::Key::End => Nav::End,
        egui::Key::PageUp => Nav::PageUp,
        egui::Key::PageDown => Nav::PageDown,
        egui::Key::Enter | egui::Key::Space => Nav::Activate,
        egui::Key::Escape => Nav::Escape,
        egui::Key::A => Nav::Char('a'),
        egui::Key::B => Nav::Char('b'),
        egui::Key::C => Nav::Char('c'),
        egui::Key::D => Nav::Char('d'),
        egui::Key::E => Nav::Char('e'),
        egui::Key::F => Nav::Char('f'),
        egui::Key::G => Nav::Char('g'),
        egui::Key::H => Nav::Char('h'),
        egui::Key::I => Nav::Char('i'),
        egui::Key::J => Nav::Char('j'),
        egui::Key::K => Nav::Char('k'),
        egui::Key::L => Nav::Char('l'),
        egui::Key::M => Nav::Char('m'),
        egui::Key::N => Nav::Char('n'),
        egui::Key::O => Nav::Char('o'),
        egui::Key::P => Nav::Char('p'),
        egui::Key::Q => Nav::Char('q'),
        egui::Key::R => Nav::Char('r'),
        egui::Key::S => Nav::Char('s'),
        egui::Key::T => Nav::Char('t'),
        egui::Key::U => Nav::Char('u'),
        egui::Key::V => Nav::Char('v'),
        egui::Key::W => Nav::Char('w'),
        egui::Key::X => Nav::Char('x'),
        egui::Key::Y => Nav::Char('y'),
        egui::Key::Z => Nav::Char('z'),
        egui::Key::Num0 => Nav::Char('0'),
        egui::Key::Num1 => Nav::Char('1'),
        egui::Key::Num2 => Nav::Char('2'),
        egui::Key::Num3 => Nav::Char('3'),
        egui::Key::Num4 => Nav::Char('4'),
        egui::Key::Num5 => Nav::Char('5'),
        egui::Key::Num6 => Nav::Char('6'),
        egui::Key::Num7 => Nav::Char('7'),
        egui::Key::Num8 => Nav::Char('8'),
        egui::Key::Num9 => Nav::Char('9'),
        _ => return None,
    })
}

impl Shell {
    fn games_pass(&mut self) {
        use crate::details::game::Step;
        if !self.details_shown() {
            return;
        }
        let any_game_window = self.app.details().windows().iter().any(|window| self.games.kind(&window.endpoint).is_some());
        if !any_game_window && self.games.is_empty() {
            return;
        }
        let (device, queue, format) = (self.gpu.map.device.clone(), self.gpu.map.queue.clone(), self.gpu.format);
        let service = self.games.bind(&device, &queue, format);
        let shown = self.app.campaigns().shown().map(|(recording, branch)| (recording.id.0.clone(), recording.revision.clone(), branch.id));
        let reading = if any_game_window {
            self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role)).map(|reader| reader.native()).and_then(|native| native.on_reader().ok())
        } else {
            None
        };
        let frames = reading.map(|on| move || Arc::new(viewer::embed::reader_frames::Frames::new(on.reader(), on.choices().clone())));
        let made = frames.as_ref().map(|made| made as &dyn Fn() -> Arc<viewer::embed::reader_frames::Frames>);
        self.games.limit_designers(self.app.settings().value().windows.designers_unlocked_only);
        let steps = self.games.follow(self.app.details(), &mut self.renderer, self.pixels_per_point, shown.as_ref().map(|(recording, revision, branch)| (recording.as_str(), revision.as_str(), *branch)), made);
        for step in steps {
            match step {
                Step::Close(id) => self.act(AppEvent::Details(DetailsEvent::Close(id))),
                Step::Move { id, dx, dy } => self.act(AppEvent::Details(DetailsEvent::Drag { id, dx, dy })),
                Step::Resize { id, rect } => self.act(AppEvent::Details(DetailsEvent::Resize { id, rect })),
                Step::Compose(job) => self.compose_game(*job, Arc::clone(&service)),
            }
        }
        self.games.panels(&device, &queue, format);
        if self.games.is_empty() {
            self.games.release_unused();
        }
    }

    fn compose_game(&mut self, job: crate::details::game::Job, service: Arc<viewer::game_windows::Service>) {
        use crate::details::game::{self, Inputs, Reply};
        use viewer::game_windows::GameWindowError;
        let (id, epoch, hour, scale) = (job.id, job.epoch, job.asked.hour, job.view.scale);
        let refuse = |games: &mut game::Games, why: GameWindowError| {
            games.composed(Reply { id, epoch, hour, scale, result: Err(why) });
        };
        let Some(kind) = self.games.kind(job.endpoint) else { return };
        let Some(role) = self.app.campaigns().shown_role() else { return };
        let folders = self.app.folders();
        let (Some(game_dir), Some(user_dir)) = (folders.game.clone(), folders.user) else {
            refuse(&mut self.games, GameWindowError::Setup(game::NO_FOLDERS.to_owned()));
            return;
        };
        let Some(reader) = self.readers.get(&role).map(Arc::clone) else {
            refuse(&mut self.games, GameWindowError::Waiting(game::NO_READER.to_owned()));
            return;
        };
        let cache = self.folders.content_cache.clone();
        let guard = self.guard();
        let art = self.games.art();
        self.pool.run(
            move || {
                let result = guard.check(&cache).map_err(GameWindowError::refused).and_then(|()| {
                    let native = reader.native();
                    let reading = native.on_reader().map_err(GameWindowError::refused)?;
                    let definitions = native.facts(job.asked.branch).ok().map(|facts| Arc::clone(&facts.definitions));
                    let inputs = Inputs { reading, game: game_dir, user: user_dir, cache, service, art, definitions };
                    native.scoped(|| game::run(&job, &inputs, kind))
                });
                Done::GameComposed(Reply { id, epoch, hour, scale, result })
            },
            move |why| Done::GameComposed(Reply { id, epoch, hour, scale, result: Err(GameWindowError::failed(why)) }),
        );
    }

    fn press_game(&mut self, id: app_state::details::DetailId, hit: crate::details::game::Hit, at: Option<[f32; 2]>, modifiers: egui::Modifiers) {
        use crate::details::game::{Hit, Press};
        let pressed = self.games.get_mut(id).map_or(Press::Nothing, |held| {
            if hit != Hit::Body {
                held.focus = Some(hit);
            }
            held.press(hit, at, viewer::game_windows::Modifiers { shift: modifiers.shift, ctrl: modifiers.ctrl })
        });
        match pressed {
            Press::Close => self.act(AppEvent::Details(DetailsEvent::Close(id))),
            Press::Changed | Press::Nothing => self.act(AppEvent::Details(DetailsEvent::Raise(id))),
        }
        self.redraw = true;
    }

    fn game_hit(&self, id: app_state::details::DetailId, px: [f32; 2]) -> Option<crate::details::game::Hit> {
        self.games.at(self.app.details(), px).filter(|(_, over, _)| *over == id).map(|(_, _, hit)| hit)
    }

    fn game_input(&mut self, id: app_state::details::DetailId, event: &egui::Event) {
        if matches!(event, egui::Event::PointerButton { pressed: true, .. })
            && let Some(held) = self.games.get_mut(id)
        {
            held.keys = false;
        }
        use crate::details::game::Hit;
        let ppp = self.pixels_per_point;
        let px = |at: egui::Pos2| [at.x * ppp, at.y * ppp];
        match event {
            egui::Event::PointerButton { pos, button, pressed: true, modifiers } => {
                for popup in self.app.details().windows().iter().filter(|window| window.fit == app_state::details::Fit::Popup && window.id != id).map(|window| window.id).collect::<Vec<_>>() {
                    self.act(AppEvent::Details(DetailsEvent::Close(popup)));
                }
                self.act(AppEvent::Details(DetailsEvent::Raise(id)));
                let hit = self.game_hit(id, px(*pos));
                self.games.pressed = hit.map(|hit| (id, hit));
                let at = self.games.get(id).and_then(|held| held.at_point(px(*pos)));
                let thumb = hit.is_some_and(|hit| self.games.get(id).is_some_and(|held| held.thumb_at(hit)));
                let drags = hit.is_some_and(|hit| self.games.get(id).is_some_and(|held| held.drags(hit)));
                match hit {
                    Some(hit) if thumb && *button == egui::PointerButton::Primary => self.press_game(id, hit, at, *modifiers),
                    Some(_) if drags && *button == egui::PointerButton::Primary => self.routing.drag = Some((id, *pos)),
                    _ => {}
                }
            }
            egui::Event::PointerButton { pos, button, pressed: false, modifiers } => {
                self.routing.drag = None;
                if let Some(held) = self.games.get_mut(id) {
                    held.release();
                }
                let hit = self.game_hit(id, px(*pos));
                let at = self.games.get(id).and_then(|held| held.at_point(px(*pos)));
                let thumb = hit.is_some_and(|hit| self.games.get(id).is_some_and(|held| held.thumb_at(hit)));
                if let Some((pressed, down)) = self.games.pressed.take()
                    && pressed == id
                    && hit == Some(down)
                    && *button == egui::PointerButton::Primary
                    && !thumb
                    && matches!(down, Hit::Close | Hit::Region(_))
                {
                    self.press_game(id, down, at, *modifiers);
                }
            }
            egui::Event::PointerMoved(at) => {
                if let Some((dragged, from)) = self.routing.drag
                    && dragged == id
                {
                    let delta = *at - from;
                    self.routing.drag = Some((id, *at));
                    self.act(AppEvent::Details(DetailsEvent::Drag { id, dx: delta.x, dy: delta.y }));
                } else if let Some(held) = self.games.get_mut(id) {
                    let point = held.at_point(px(*at));
                    if let Some(point) = point {
                        held.drag_thumb(point);
                    }
                    held.hover_at(point);
                }
            }
            egui::Event::PointerGone => {
                if let Some(held) = self.games.get_mut(id) {
                    held.hover_at(None);
                }
            }
            egui::Event::MouseWheel { delta, .. } => {
                let pointer = self.routing.pointer.map(px);
                if let Some(held) = self.games.get_mut(id)
                    && let Some(point) = pointer.and_then(|pointer| held.at_point(pointer))
                {
                    held.wheel(point, delta.y);
                }
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => self.game_key(id, *key, *modifiers),
            _ => {}
        }
        self.redraw = true;
    }

    fn game_key(&mut self, id: app_state::details::DetailId, key: egui::Key, modifiers: egui::Modifiers) {
        use crate::details::game::{Hit, actionable};
        use egui::Key;
        let nudge = app_state::details::NUDGE;
        let focus = self.games.get(id).and_then(|held| held.focus);
        let pressable = self.games.get(id).zip(focus).is_some_and(|(held, focus)| match focus {
            Hit::Close => true,
            Hit::Region(at) => held.regions().get(at).is_some_and(|region| actionable(region) && region.scroll.as_ref().is_none_or(|scroll| scroll.control != viewer::game_windows::GameWindowScrollControl::List)),
            Hit::Body => false,
        });
        match key {
            Key::Escape => self.act(AppEvent::Details(DetailsEvent::Escape)),
            Key::Tab => {
                let inside = self.games.get_mut(id).is_some_and(|held| held.focus_next(modifiers.shift));
                if !inside {
                    self.act(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
                }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if modifiers.ctrl => {
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-nudge, 0.0),
                    Key::ArrowRight => (nudge, 0.0),
                    Key::ArrowUp => (0.0, -nudge),
                    _ => (0.0, nudge),
                };
                self.act(AppEvent::Details(DetailsEvent::Drag { id, dx, dy }));
            }
            Key::Home if modifiers.ctrl => self.act(AppEvent::Details(DetailsEvent::Home(id))),
            Key::Enter | Key::Space if pressable => {
                if let Some(hit) = focus {
                    self.press_game(id, hit, None, modifiers);
                }
            }
            _ => {
                if let Some(held) = self.games.get_mut(id) {
                    held.key(key);
                }
            }
        }
        self.redraw = true;
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.cancel_opening();
        self.join_analytics_refreshes();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    #[test]
    fn a_wheel_gesture_keeps_the_owner_it_started_with_until_it_pauses_or_leaves_the_widget() {
        use super::{WheelOwner, wheel_owner};
        let (chart, table) = (app_state::layout::PlacementId(1), app_state::layout::PlacementId(2));
        assert_eq!(wheel_owner(None, 1_000, 350, Some(chart), false), None, "a first turn has no owner yet");
        let zooming = Some((WheelOwner::Widget(chart), 1_000));
        assert_eq!(wheel_owner(zooming, 1_200, 350, Some(chart), false), Some(WheelOwner::Widget(chart)), "a chart zoomed to its limit keeps the wheel, so the page stays still");
        assert_eq!(wheel_owner(zooming, 1_351, 350, Some(chart), false), None, "after a pause the next turn is a new gesture");
        assert_eq!(wheel_owner(zooming, 1_200, 350, Some(table), false), None, "over another widget the gesture is new");
        let scrolling = Some((WheelOwner::Page, 1_000));
        assert_eq!(wheel_owner(scrolling, 1_200, 350, Some(chart), true), Some(WheelOwner::Page), "a page scroll passing over a chart keeps scrolling the page");
        assert_eq!(wheel_owner(scrolling, 1_500, 350, Some(chart), true), Some(WheelOwner::Page), "while the page is still gliding, wheel stays on the page");
        assert_eq!(wheel_owner(scrolling, 1_200, 350, None, false), Some(WheelOwner::Page));
        assert_eq!(wheel_owner(scrolling, 1_400, 350, Some(chart), false), None);
    }

    fn picker_still() -> super::MapStillHeld {
        let selection = app_state::session::Selection { recording: super::RecordingId("campaign".into()), revision: "saved".into(), branch: 2, joins: Default::default() };
        let key = super::MapStillKey { role: super::Role(0), selection, hour: 40, place: None, projection_scale: None, options: Default::default(), settings: Default::default(), folders: Default::default(), style: 0 };
        super::MapStillHeld { key, work: video_export::Work { job: 5, generation: 1 }, shown: crate::add_widgets::MapStill::Drawing, texture: None }
    }

    fn finish_picker_still(held: &mut super::MapStillHeld, context: &egui::Context) {
        let shot = app_capture::Shot { width: 1, height: 1, rgba: vec![255; 4] };
        assert!(held.finish(held.work, Ok(shot), context));
        assert!(matches!(held.shown, crate::add_widgets::MapStill::Shown { hour: 40, .. }));
    }

    #[test]
    fn reopening_the_picker_at_the_same_hour_checks_the_map_and_recording_again() {
        let mut held = picker_still();
        assert!(held.reusable(&held.key));
        finish_picker_still(&mut held, &egui::Context::default());
        assert!(held.reusable(&held.key));
        let mut changed = held.key.clone();
        changed.place = Some(app_state::map::Place { x: 10.0, z: 25.0, height: 2.0 });
        assert!(!held.reusable(&changed), "the camera moved");
        let mut changed = held.key.clone();
        changed.options.country = Some("ITA".into());
        assert!(!held.reusable(&changed), "the perspective changed");
        let mut changed = held.key.clone();
        changed.options.fog = !changed.options.fog;
        assert!(!held.reusable(&changed), "fog changed");
        let mut changed = held.key.clone();
        changed.role = super::Role(1);
        assert!(!held.reusable(&changed), "another role may follow a different country");
        let mut changed = held.key.clone();
        changed.selection.revision = "continued".into();
        assert!(!held.reusable(&changed), "the recording advanced");
        let mut changed = held.key.clone();
        changed.selection.joins.insert("3".into(), "1".into());
        assert!(!held.reusable(&changed), "a different history was chosen");
    }

    #[test]
    fn reopening_the_picker_retries_a_failed_map_still() {
        let mut held = picker_still();
        let context = egui::Context::default();
        assert!(held.finish(held.work, Err("the game folder was unavailable".into()), &context));
        assert!(!held.reusable(&held.key), "the folder is available again");
        held.work.job += 1;
        held.shown = crate::add_widgets::MapStill::Drawing;
        finish_picker_still(&mut held, &context);
    }

    #[test]
    fn a_late_picker_still_cannot_replace_a_newer_picture_of_the_same_hour() {
        let mut held = picker_still();
        let context = egui::Context::default();
        let old = held.work;
        held.work.job += 1;
        finish_picker_still(&mut held, &context);
        assert!(!held.finish(old, Err("previous request".into()), &context));
        assert!(matches!(held.shown, crate::add_widgets::MapStill::Shown { hour: 40, .. }));
    }

    #[test]
    fn an_uncapped_playback_rate_follows_the_display_and_the_others_are_what_they_say() {
        use app_state::settings::{FrameRate, Settings};
        let at = |rate| {
            let mut settings = Settings::default();
            settings.appearance.frame_rate = rate;
            settings
        };
        assert_eq!(super::frame_rate(&at(FrameRate::Uncapped), Some(144.0)), 144.0, "Uncapped is the display's own rate, not 60");
        assert_eq!(super::frame_rate(&at(FrameRate::Uncapped), Some(59.94)), 59.94);
        assert_eq!(super::frame_rate(&at(FrameRate::Uncapped), None), super::UNKNOWN_DISPLAY_RATE, "a display that names no rate gets the named fallback");
        assert_eq!(super::frame_rate(&at(FrameRate::Uncapped), Some(0.0)), super::UNKNOWN_DISPLAY_RATE);
        for (rate, hz) in [(FrameRate::Thirty, 30.0), (FrameRate::Sixty, 60.0), (FrameRate::HundredTwenty, 120.0)] {
            assert_eq!(super::frame_rate(&at(rate), Some(144.0)), hz, "{rate:?} holds whatever the display");
        }
    }

    fn scope(hour: i32, branch: u64) -> super::CountryScope {
        super::CountryScope { role: app_state::session::Role(0), reader: std::sync::Weak::new(), content_gen: 0, branch, hour, first: hour, last: hour }
    }

    fn list(tag: &str) -> Arc<[crate::header::Country]> {
        Arc::from([crate::header::Country { selectable: true, tag: tag.into(), slot: 3, name: None, name_missing: None, art: None, colour: None }])
    }

    fn shown(read: &super::CountriesRead, at: &super::CountryScope) -> Option<(i32, String)> {
        super::read_for(read.get(&at.role), at).map(|(scope, list)| (scope.hour, list[0].tag.clone()))
    }

    #[test]
    fn a_failed_seek_never_offers_the_previous_hours_countries() {
        let mut read = super::CountriesRead::new();
        super::answered(&mut read, scope(10, 1), Some(list("GER")));
        assert_eq!(shown(&read, &scope(10, 1)), Some((10, "GER".into())), "the list is offered for the hour it was read for");
        super::answered(&mut read, scope(40, 1), None);
        assert_eq!(shown(&read, &scope(40, 1)), None, "after a seek whose read failed, the previous hour's list is not offered");
        assert_eq!(shown(&read, &scope(10, 1)), None, "the failure withdraws it");
    }

    #[test]
    fn the_header_keeps_its_last_list_for_the_same_reader_and_branch_while_the_next_hour_is_read() {
        let mut read = super::CountriesRead::new();
        super::answered(&mut read, scope(10, 1), Some(list("GER")));
        assert_eq!(shown(&read, &scope(11, 1)), Some((10, "GER".into())), "while hour 11 is read, hour 10's list is kept and known as hour 10's");
        super::answered(&mut read, scope(11, 1), Some(list("DDR")));
        assert_eq!(shown(&read, &scope(11, 1)), Some((11, "DDR".into())), "the answer makes it hour 11's");
        assert_eq!(shown(&read, &scope(11, 2)), None, "another branch withdraws it at once");
        let holder = crate::header::Country { name: Some("Another holder".into()), art: Some("flag.dds".into()), ..list("DDR")[0].clone() };
        let countries = std::slice::from_ref(&holder);
        let chosen = super::chosen_country(app_state::country::Followed::Gone { tag: "DDR", slot: 7 }, countries).unwrap();
        assert_eq!((chosen.slot, chosen.name, chosen.art), (7, None, None), "a reused tag cannot lend its new holder's name and flag to a vacant slot");
        let current = super::chosen_country(app_state::country::Followed::Country { tag: "DDR", slot: 3 }, countries);
        assert_eq!(current.as_ref(), Some(&holder));
    }

    #[test]
    fn native_map_clicks_hit_the_drawn_control_with_independent_interface_zoom() {
        let (window, interface, map) = (1.5_f32, 2.0_f32, 1.0_f32);
        let control_in_map_points = egui::pos2(300.0, 120.0);
        let physical = control_in_map_points.to_vec2() * window * map;
        let chrome_point = (physical / (window * interface)).to_pos2();
        let press = egui::Event::PointerButton { pos: chrome_point, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
        let forwarded = super::in_map_points(press, (window * interface) / (window * map));
        assert!(matches!(forwarded, egui::Event::PointerButton { pos, .. } if (pos - control_in_map_points).length() < 1e-3), "the map receives the press where it drew its control: {forwarded:?}");
        let moved = super::in_map_points(egui::Event::PointerMoved(chrome_point), (window * interface) / (window * map));
        assert!(matches!(moved, egui::Event::PointerMoved(at) if (at - control_in_map_points).length() < 1e-3), "and the motion too: {moved:?}");
    }

    #[test]
    fn every_intent_variant_is_classified_and_routed() {
        use app_state::frame::Popover;
        use super::{IntentAction, classify_intent};
        use widget_core::body::{Action, Retry};
        use widget_core::{FrameControl, Intent};
        let cases = [
            (Intent::Copy { text: "row".into() }, IntentAction::Copy("row".into())),
            (Intent::OpenDetail(widget_core::family::Open::new("war", "w1")), IntentAction::OpenDetail(widget_core::family::Open::new("war", "w1"))),
            (Intent::Announce("spoken".into()), IntentAction::Announce("spoken".into())),
            (Intent::IconMenu { at: (12, 18) }, IntentAction::OpenIconMenu { at: (12, 18) }),
            (Intent::Control(FrameControl::Menu), IntentAction::OpenPopover(Popover::Settings)),
            (Intent::ChooseColumns, IntentAction::ChooseColumns),
            (Intent::Control(FrameControl::Country), IntentAction::OpenPopover(Popover::Countries)),
            (Intent::Control(FrameControl::Time), IntentAction::OpenPopover(Popover::Time)),
            (Intent::Control(FrameControl::ViewMenu), IntentAction::OpenPopover(Popover::View)),
            (Intent::Control(FrameControl::Measure), IntentAction::OpenPopover(Popover::Measure)),
            (Intent::Control(FrameControl::Expand), IntentAction::Expand),
            (Intent::Control(FrameControl::Grip), IntentAction::ChromeOnly),
            (Intent::Control(FrameControl::Icon), IntentAction::ChromeOnly),
            (Intent::Control(FrameControl::Title), IntentAction::ChromeOnly),
            (Intent::State(Action::ChooseCountry), IntentAction::OpenPopover(Popover::Countries)),
            (Intent::State(Action::ChooseCountries), IntentAction::OpenPopover(Popover::Countries)),
            (Intent::State(Action::Choose("Choose A Faction")), IntentAction::Choose),
            (Intent::State(Action::Pick(widget_core::body::Pick::new("rankBy", "land", "Rank By Land"))), IntentAction::Pick { option: Arc::from("rankBy"), set: widget_core::body::Set::Choice(Arc::from("land")) }),
            (Intent::State(Action::ChangeTime), IntentAction::OpenPopover(Popover::Time)),
            (Intent::State(Action::Retry(Retry::Stream)), IntentAction::Retry),
            (Intent::State(Action::Details { technical: "trace".into() }), IntentAction::ShowDetails("trace".into())),
        ];
        for (intent, expected) in cases {
            assert_eq!(classify_intent(intent), expected);
        }
        let view = |kind: &str| app_state::layout::ViewRef { kind: kind.into(), view: "default".into() };
        assert_eq!(super::choose_popover(&view("template-comparison")), Popover::Measure, "Choose Templates opens the templates picker its header chip opens");
        assert_eq!(super::choose_popover(&view("division-service-record")), Popover::Countries, "Choose A Division opens the picker that holds the division");
        let lines = app_state::layout::ViewRef { kind: "equipment-produced".into(), view: "lines".into() };
        assert_eq!(super::choose_popover(&lines), Popover::Countries, "Choose An Equipment Type opens the picker that holds the type");
        for (kind, war) in [("war-contribution", "sides"), ("faction-goals", "default"), ("general-career", "dossier")] {
            let found = crate::catalogue::find(&app_state::layout::ViewRef { kind: kind.into(), view: war.into() }).unwrap_or_else(|| panic!("{kind}/{war}"));
            assert!(found.options.iter().any(|spec| spec.kind.choices().is_some()), "{kind} has the rows chooser its blocked state opens");
        }
        use views::OptionKind;
        use widget_core::body::{Pick, Set};
        assert_eq!(classify_intent(Intent::State(Action::Pick(Pick::toggle("conversions", true, "Count Conversions")))), IntentAction::Pick { option: Arc::from("conversions"), set: Set::Toggle(true) });
        assert_eq!(classify_intent(Intent::State(Action::Back(Arc::from("Leave Land Equipment")))), IntentAction::ChromeOnly, "leaving a level is the panel's own step, like its breadcrumb");
        let toggle = OptionKind::Toggle { default: true };
        let picked = |set: Set, kind| super::picked(&set, Some(kind));
        assert_eq!(picked(Set::Toggle(true), toggle), Some(app_state::layout::OptionValue::Toggle(true)), "a toggle control sets the toggle");
        assert_eq!(picked(Set::Every, OptionKind::Country), Some(app_state::layout::OptionValue::NoCountry), "Clear Filter on a country shows every country");
        assert_eq!(picked(Set::Every, OptionKind::Countries), Some(app_state::layout::OptionValue::Countries(Vec::new())));
        assert_eq!(picked(Set::Choice(Arc::from("ic")), toggle), None, "a control never writes a value of the wrong kind");
    }

    #[test]
    fn wheel_delta_flips_sign_and_scales_by_unit() {
        let rect = scene_marks::Rect::new(0.0, 0.0, 400.0, 300.0);
        assert_eq!(super::widget_wheel_delta(egui::MouseWheelUnit::Point, egui::vec2(-10.0, -40.0), 1.5, 36.0, 1.0, rect), scene_marks::Point::new(15.0, 60.0));
        assert_eq!(super::widget_wheel_delta(egui::MouseWheelUnit::Line, egui::vec2(0.0, -3.0), 1.0, 36.0, 1.5, rect), scene_marks::Point::new(0.0, 162.0));
        assert_eq!(super::widget_wheel_delta(egui::MouseWheelUnit::Page, egui::vec2(-1.0, -1.0), 1.0, 36.0, 1.0, rect), scene_marks::Point::new(400.0, 300.0));
        assert_eq!(super::widget_wheel_step(egui::MouseWheelUnit::Line, egui::vec2(0.0, -3.0)), widget_core::Step::Notches(3));
        assert_eq!(super::widget_wheel_step(egui::MouseWheelUnit::Line, egui::vec2(0.0, 1.0)), widget_core::Step::Notches(-1));
        assert_eq!(super::widget_wheel_step(egui::MouseWheelUnit::Line, egui::vec2(0.0, -0.35)), widget_core::Step::Free);
        assert_eq!(super::widget_wheel_step(egui::MouseWheelUnit::Line, egui::vec2(-2.0, 0.0)), widget_core::Step::Free);
        assert_eq!(super::widget_wheel_step(egui::MouseWheelUnit::Page, egui::vec2(0.0, -1.0)), widget_core::Step::Pages(1));
        assert_eq!(super::widget_wheel_step(egui::MouseWheelUnit::Point, egui::vec2(0.0, -40.0)), widget_core::Step::Free);
        assert_eq!(super::nav(egui::Key::T), Some(widget_core::Nav::Char('t')));
        assert_eq!(super::nav(egui::Key::Num7), Some(widget_core::Nav::Char('7')));
    }

    #[test]
    fn vertical_sync_the_frame_limit_and_the_map_scale_reach_the_window_and_the_map() {
        use super::{frame_wait, map_zoom, present_mode};
        assert_eq!((present_mode(true), present_mode(false)), (wgpu::PresentMode::AutoVsync, wgpu::PresentMode::AutoNoVsync), "vertical sync chooses the swapchain's present mode");
        assert_eq!(frame_wait(None, 0.0), None, "no limit never holds a map frame");
        assert_eq!(frame_wait(Some(20), 0.06), None, "a frame is drawn once its interval has passed");
        let wait = frame_wait(Some(20), 0.01).expect("a frame inside its interval waits");
        assert!((wait - 0.04).abs() < 1e-9);
        let mut settings = app_state::settings::Settings::default();
        settings.map.map_scale = Some(150);
        assert_eq!(map_zoom(&settings, 1.25), 1.5, "a chosen scale is the map's");
        settings.map.map_scale = None;
        assert_eq!(map_zoom(&settings, 1.25), 1.25, "Match game takes the game's own scale on this desktop");
    }

    #[test]
    fn analytics_refresh_rejects_a_worker_disconnect_after_reporting_progress() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(super::next_refresh_signal(&rx).is_none());
        tx.send(super::RefreshSignal::Waiting).unwrap();
        drop(tx);
        assert!(matches!(super::next_refresh_signal(&rx), Some(super::RefreshSignal::Waiting)));
        assert!(matches!(super::next_refresh_signal(&rx), Some(super::RefreshSignal::Done(result)) if result.is_err()), "the UI must leave its updating state when the worker exits");
    }

    #[test]
    fn closing_app_mid_update_cancels_joins_and_cleans_up_refresh_temp() {
        use std::sync::atomic::AtomicBool;
        let dir = std::env::temp_dir().join(format!("battleplan-shell-close-mid-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("closing.battleplan");
        let cache_root = std::env::temp_dir().join(format!("battleplan-shell-close-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache_root);
        let campaign = format!("shell-close-{}", std::process::id());
        dashboard_base::test_fixtures::fixture_recording(&path, campaign.as_bytes(), 8);
        let original_bytes = std::fs::read(&path).unwrap();

        let (recording, reader) = crate::io::open_watched_immediate_in(&path, &app_state::session::Joins::new(), Some(&cache_root), || Ok(())).unwrap();
        assert!(matches!(reader.native().recorded().views, replay::campaign::recorded::Views::Stale { .. }));

        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let tx_progress = tx.clone();
        let progress = Arc::new(move |update: replay::campaign::recorded::UpdateProgress| {
            let _ = entered_tx.send(());
            let _ = tx_progress.send(super::RefreshSignal::Progress(update));
        });
        let control = replay::campaign::recorded::OpenControl {
            cancel: Some(Arc::clone(&cancel)),
            progress: Some(progress),
            cache_root: Some(cache_root.clone()),
            ..Default::default()
        };
        let path_bg = path.clone();
        let reader = Arc::new(reader);
        let reader_bg = Arc::clone(&reader);
        let handle = std::thread::Builder::new()
            .name("analytics-refresh-test".into())
            .spawn(move || {
                let result = crate::io::refresh_analytics(&path_bg, &reader_bg, &app_state::session::Joins::new(), &control, || {});
                let _ = tx.send(super::RefreshSignal::Done(Box::new(result)));
            })
            .unwrap();

        let mut active = std::collections::BTreeMap::new();
        active.insert(
            app_state::session::Role(0),
            super::AnalyticsRefresh {
                from_revision: recording.revision,
                cancel: Arc::clone(&cancel),
                rx,
                upgrade: app_base::ui_types::SaveUpgrade { progress: None },
                waiting: false,
                work: super::RefreshWork::Running(handle),
            },
        );
        let mut cancelled = Vec::new();
        entered_rx.recv().expect("refresh entered progress");
        assert!(replay::campaign::recorded::Recorded::is_refresh_active(&path));

        super::join_refresh_handles(&mut active, &mut cancelled);
        assert!(active.is_empty());
        assert!(cancelled.is_empty());
        assert!(!replay::campaign::recorded::Recorded::is_refresh_active(&path));
        let siblings: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert_eq!(siblings, vec![std::ffi::OsString::from("closing.battleplan")], "no temp file left beside recording: {siblings:?}");
        assert_eq!(std::fs::read(&path).unwrap(), original_bytes, "original recording untouched on close mid-update");
        drop(reader);
        let _ = std::fs::remove_dir_all(&cache_root);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
