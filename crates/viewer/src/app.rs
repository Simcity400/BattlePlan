#[cfg(test)]
pub(crate) use viewer_playback::presentation::MAP_LINES_LOADING;
use crate::map_views::CounterView;
use dashboard_core::protocol::CameraMode;
use std::path::Path;
use std::sync::OnceLock;
use viewer_runtime::map_frame::{Cover, Diagnostics, Ended, Frame, Lay, Notices, Over, Picture, Shown};
use viewer_combat as combat;
#[cfg(test)]
use viewer_engagements::combat_selection::Hit as CombatHit;
use viewer_engagements::combat_selection::Selection;
use viewer_gpu::camera::Placement;
use viewer_gpu::camera::Pose;
use viewer_gpu::camera::motion::{Input as MotionInput, Motion, Pan};
use viewer_native_gui::free_icons;
use viewer_gpu::gpu_contract::SOFTWARE_RENDERER_NOTICE;
use viewer_native_gui::native_gui::pointer::Sound;
use viewer_gpu::gpu_contract::device_requirements;
use viewer_gpu::gpu_contract::is_software;
use viewer_foundation::perspective::Choice;
use viewer_runtime::presentation::Continuity;
use viewer_gpu::province_pick::{motion_ground_point, pick, terrain_height};
use viewer_gpu::ui_scale::PRESENTATION_FILTER;
use viewer_gpu::ui_scale::Raster;
use viewer_gpu::ui_scale::Setting;
use viewer_gpu::ui_scale::extent as ui_scale_extent;
use viewer_gpu::ui_scale::monitors as ui_scale_monitors;
use viewer_gpu::ui_scale::monitors_generation;
use viewer_gpu::ui_scale::points as ui_scale_points;
use viewer_gpu::ui_scale::refresh_monitors;
use viewer_gpu::ui_scale::to_interface;
use viewer_runtime::profile_writer::profile_print;
use viewer_runtime::profile_writer::profiling;
use viewer_runtime::profiling::hz;
use viewer_runtime::profiling::laps_line;
use viewer_runtime::profiling::sweep as profiling_sweep;
use viewer_runtime::retirement::Dropper;
use viewer_foundation::tooltip_text::Tooltip;
use viewer_runtime::unit_handle::Unit;
use viewer_world::scene::Scene;
use viewer_world::scene::parts::Part;
use crate::{Config, Options, document::{Document, InitialHour}, render};
use viewer_gpu::{camera::{Camera, MapSize}, frame::{DayNight, GameSpeeds}};
use eframe::{egui, wgpu};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use dashboard_core::map_display::option_defaults;
use viewer_runtime::diagnostics_panel::tooltip_warning_lines;
use viewer_world::scene::SceneInput;
use viewer_counter_kit::CounterReport;
use viewer_runtime::name_draw::Placements;
use viewer_native_gui::sprites::Batch;
use viewer_map_icons::labels::LabelReport;
use viewer_map_text::name_pass::{LayerFade, StrategicNames};
use viewer_world::scene::{Overlay, Request};

mod air_orders;
mod content_load;
mod residency;
pub(crate) mod combat_rows;
mod drop;
pub(crate) mod faction_highlight;
mod ground_click;
mod held_clicks;
mod raid_details;

pub(crate) mod head_rows;
pub(crate) mod highlight;
pub(crate) mod laid_proof;
pub(crate) mod map_hits;
mod hover_report;
pub(crate) mod map_keys;
mod observe;
mod switch_trace;
pub(crate) mod hover_rows;
pub(crate) mod fly;
mod fly_aircraft;
pub(crate) mod picker;
mod visual_mods;
pub(crate) mod find_view;
mod minimap;
pub(crate) mod opening;
pub(crate) mod playback_cost;
mod presentation;
mod profile_playback;
#[cfg(test)]
pub(crate) mod readback;
mod order_cursor;
mod pointer_changes;
mod selection_input;
mod unit_pick;
mod hud;
mod walk;

#[cfg(test)]
#[test]
fn escape_reaches_only_the_map_owning_its_keys() {
    let (a, b) = (egui::Id::new("map a"), egui::Id::new("map b"));
    assert!(takes_map_keys(true, Some(a), a, false));
    assert!(!takes_map_keys(true, Some(a), b, true));
    assert!(takes_map_keys(true, None, b, true));
    assert!(!takes_map_keys(true, None, a, false));
    assert!(takes_map_keys(false, Some(a), b, false));
    let source = include_str!("app.rs");
    let body = source.split("\n    fn draw_map(").nth(1).unwrap();
    assert!(
        body.contains("let escape = takes_keys && ctx.input("),
        "Escape is read for every map"
    );
}

#[cfg(test)]
mod camera_mode_tests;
#[cfg(test)]
mod warning_lines_tests;
#[cfg(test)]
mod spine_tests;

const MAP_INPUT_OWNER: &str = "map camera input owner";
pub const MAP_COULD_NOT_OPEN: &str = "Map Couldn’t Open";

const SETTLES: u32 = 8;

const HELD_GIVEN_UP: Duration = Duration::from_secs(300);

fn takes_map_keys(
    dashboard_map: bool,
    owner: Option<egui::Id>,
    me: egui::Id,
    hovered: bool,
) -> bool {
    !dashboard_map || owner.map_or(hovered, |owner| owner == me)
}

#[derive(Debug, Default)]
struct Presented {
    texture: Option<egui::TextureId>,
    bound: Option<u64>,
    request: Option<DrawnMapRequest>,
    stamp: Option<Stamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) branch: replay_data::BranchId,
    pub(crate) hour: i32,
    pub(crate) generation: Option<u64>,
}

#[derive(Debug, Default)]
struct Hosted {
    asked: Option<playback_clock::Sample>,
    followed: Option<playback_clock::Sample>,
    refused: Option<String>,
    opening: Option<u64>,
    reader: Option<u64>,
    last_hour: Option<(replay_data::BranchId, i32)>,
    generations: Vec<(u64, u64)>,
}

#[derive(Debug)]
struct DrawnMapRequest {
    branch: replay_data::BranchId,
    epoch: u64,
    country: Option<u32>,
    scripts_schema: Option<viewer_layers_political::scripts::Schema>,
    view: viewer_layer_core::layers::View,
}

impl Presented {
    fn stale(&self, generation: u64) -> bool {
        self.texture.is_none() || self.bound != Some(generation)
    }

    fn kept(&self, generation: Option<u64>) -> Option<egui::TextureId> {
        generation.filter(|&generation| !self.stale(generation)).and(self.texture)
    }

    fn take(&mut self) -> Option<egui::TextureId> {
        self.bound = None;
        self.request = None;
        self.stamp = None;
        self.texture.take()
    }
}

#[cfg(test)]
#[test]
fn a_map_retired_and_shown_again_registers_its_new_target() {
    let mut presented = Presented::default();
    assert!(presented.stale(1));
    assert_eq!(presented.kept(Some(1)), None, "nothing drawn yet: nothing to keep");
    presented.texture = Some(egui::TextureId::User(7));
    presented.bound = Some(1);
    assert!(!presented.stale(1));
    assert_eq!(presented.kept(Some(1)), Some(egui::TextureId::User(7)), "the picture last drawn stays on screen");
    assert_eq!(presented.kept(Some(2)), None, "a new target holds no picture yet");
    assert_eq!(presented.kept(None), None, "nor does a map without a scene");
    assert!(presented.stale(2));
    assert_eq!(presented.take(), Some(egui::TextureId::User(7)));
    assert!(presented.stale(1));
}

fn profile_hover_point(
    real: Option<[f32; 2]>,
    synthetic: Option<[f32; 2]>,
    enabled: bool,
    size: [u32; 2],
    ui_scale: f32,
) -> Option<[f32; 2]> {
    let point = match synthetic.filter(|_| enabled) {
        Some(point) => (point
            .into_iter()
            .zip(size)
            .all(|(p, size)| p.is_finite() && p >= 0.0 && p < size as f32))
        .then_some(point),
        None => real,
    };
    point.map(|point| to_interface(point, ui_scale))
}

struct Laps {
    enabled: bool,
    frame_cpu: Option<viewer_runtime::profiling::ThreadSpan>,
    start: Instant,
    last: Instant,
    outside: f64,
    laps: Vec<(&'static str, f64)>,
}

static FRAME_END: Mutex<Option<Instant>> = Mutex::new(None);

fn mark_frame_end() {
    if let Ok(mut end) = FRAME_END.lock() {
        *end = Some(Instant::now());
    }
}

impl Laps {
    fn new(waited: Duration) -> Self {
        let enabled = profiling() || std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
        viewer_runtime::profiling::begin_thread_frame();
        let frame_cpu = enabled.then(|| viewer_runtime::profiling::thread_span("frame"));
        let now = Instant::now();
        let outside = FRAME_END
            .lock()
            .ok()
            .and_then(|end| *end)
            .map_or(0.0, |end| {
                (now.saturating_duration_since(end).saturating_sub(waited)).as_secs_f64() * 1000.0
            });
        Self {
            enabled,
            frame_cpu,
            start: now,
            last: now,
            outside,
            laps: Vec::new(),
        }
    }

    fn lap(&mut self, name: &'static str) {
        if self.enabled {
            let now = Instant::now();
            self.laps
                .push((name, now.duration_since(self.last).as_secs_f64() * 1000.0));
            self.last = now;
        }
    }

    fn total(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    fn line(&self) -> String {
        laps_line(&self.laps, 0.05)
    }
}

fn gpu_wait(device: &wgpu::Device) -> f64 {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    if !ENABLED.get_or_init(|| std::env::var_os("BATTLEPLAN_VIEWER_GPU_WAIT").is_some()) {
        return 0.0;
    }
    let start = Instant::now();
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    start.elapsed().as_secs_f64() * 1000.0
}

fn pace_profiled_frame() -> Duration {
    let period = Duration::from_secs_f64(1.0 / hz());
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let started = Instant::now();
    let Ok(mut last) = LAST.lock() else {
        return Duration::ZERO;
    };
    if let Some(previous) = *last {
        let due = previous + period;
        while let Some(left) = due.checked_duration_since(Instant::now()) {
            if left > Duration::from_millis(2) {
                std::thread::sleep(left - Duration::from_millis(2));
            } else {
                std::hint::spin_loop();
            }
        }
    }
    *last = Some(Instant::now());
    started.elapsed()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    pub camera: Camera,
    pub viewport: [u32; 2],
    pub ui_scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaintingPlaced {
    Placed,
    Refused(viewer_native_gui::anchored::Refused),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum OverlayPlaced {
    Unchanged,
    Placed,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Playhead {
    pub(crate) branch: replay_data::BranchId,
    pub(crate) hour: i32,
    pub(crate) fraction: f64,
}

#[derive(Clone, Copy, Debug)]
struct HeldClock {
    playhead: Option<Playhead>,
    playing: bool,
    anchor: Option<(Playhead, bool, f64)>,
    at: Instant,
}

struct HeldView {
    path: PathBuf,
    revision: String,
    clock: HeldClock,
}

#[derive(Debug, Default)]
struct MapPresented {
    last: Option<(replay_data::BranchId, i32, Option<String>)>,
    seek: Option<u64>,
    reopened: bool,
}

fn overlay_matches_continuity(
    overlay: (u64, replay_data::BranchId, i32, u32),
    presented: (replay_data::BranchId, i32, Option<&str>),
    current_generation: Option<u64>,
    gaps: &[replay_frame::branches::Gap],
) -> bool {
    let (ov_gen, ov_branch, ov_hour, ov_ours) = overlay;
    let (branch, hour, viewing) = presented;
    current_generation.is_none_or(|generation| ov_gen == generation)
        && ov_branch == branch
        && viewing.is_none_or(|viewing| viewing == ov_ours.to_string())
        && !viewer_runtime::presentation::crosses_gap(
            gaps,
            branch,
            ov_hour.min(hour),
            ov_hour.max(hour),
        )
}

pub(crate) fn apart_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("viewer drawings apart from the map"))
}

impl Viewer {
    pub(crate) fn take_apart_shapes(&mut self) -> Vec<egui::epaint::ClippedShape> {
        std::mem::take(&mut self.apart_shapes)
    }

    fn shows_own_loading(&self) -> bool {
        !self.dashboard_map && !self.embedded
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CameraKeyFilter(std::collections::BTreeSet<egui::Key>);

impl CameraKeyFilter {
    pub(super) fn of(keys: &crate::keys::Keys, ids: &[&str]) -> Self {
        let mut held = keys.camera_keys(ids);
        held.insert(egui::Key::Escape);
        Self(held)
    }

    pub(super) fn blocks(&self, key: egui::Key) -> bool {
        self.0.contains(&key)
    }
}

fn mode_name(mode: replay_data::scope::CaptureMode) -> &'static str {
    match mode {
        replay_data::scope::CaptureMode::Full => "Full",
        replay_data::scope::CaptureMode::Map => "Map",
    }
}

#[derive(Clone, Default)]
struct Uploaded {
    order_key: Option<OrderKey>,
    air_field: Option<((usize, Vec<u64>), Arc<viewer_gpu::ribbon_content::OrderField>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OrderKey {
    pub plan: usize,
    pub raids: usize,
    pub routes: Option<u64>,
    pub air: Option<(usize, Vec<u64>)>,
}

pub(crate) fn order_at<T>(held: Option<&Arc<T>>) -> usize {
    held.map_or(0, |held| Arc::as_ptr(held) as usize)
}

struct LayeredOrders {
    plan: Option<Arc<viewer_gpu::ribbon_content::OrderField>>,
    raids: Option<Arc<viewer_gpu::ribbon_content::OrderField>>,
    routes: Option<u64>,
}

struct Capture {
    path: PathBuf,
    remaining: u32,
    pinned: Option<([u32; 2], Option<Placement>)>,
    exit: bool,
    time: Option<f32>,
    step: f32,
    frames: u32,
    index: u32,
    paced: bool,
    video: Option<Box<crate::video_export::VideoSession>>,
}

struct LoadedReplay {
    document: Document,
    revision: Option<String>,
    source: Option<Arc<playback_cost::harness_map::Source>>,
    config: Config,
}

type MatchGame = ((u64, usize), (Raster, Option<String>));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapHit {
    AirMission(usize),
    NavalMission(usize),
    NavalRegionHover(usize),
    Raid,
    Intel,
    Occupation(usize),
    Adjacency(usize),
    Combat(usize),
    NavalObserver(usize),
    PortTooltip(usize),
    Unit(usize),
    Base(usize),
    Pin(usize),
    Blocked,
}

fn prepared_naval_tooltip(
    report: &CounterReport,
    target: Option<MapHit>,
) -> Option<(Arc<Tooltip>, [f32; 4])> {
    let (text, rect) = match target? {
        MapHit::NavalMission(index) => {
            let hit = report.naval_mission_hits.get(index)?;
            (hit.text.as_ref()?, hit.rect)
        }
        MapHit::NavalRegionHover(index) => {
            let hit = report.naval_region_hovers.get(index)?;
            (hit.text.as_ref()?, hit.rect)
        }
        _ => return None,
    };
    Some((Arc::clone(text), rect))
}

fn radar_province(
    target: Option<MapHit>,
    report: &viewer_counter_kit::CounterReport,
) -> Option<u32> {
    let MapHit::Base(index) = target? else {
        return None;
    };
    report.radar_hits.get(&index).copied()
}

fn land_hover_matches_unit(
    hover: &viewer_native_gui::counter_hovers::land::CounterHover,
    unit: &viewer_native_gui::counter_hovers::unit_hits::Hit,
) -> bool {
    let kind = if hover.railway_gun {
        viewer_native_gui::counter_hovers::unit_hits::Kind::RailwayGun
    } else {
        viewer_native_gui::counter_hovers::unit_hits::Kind::Division
    };
    unit.kind == kind && unit.members == hover.members
}

#[cfg(test)]
fn top_map_hit(
    point: [f32; 2],
    report: &viewer_counter_kit::CounterReport,
    raids: &[viewer_raids::map::raids::tooltips::Hit],
    occupation: &[viewer_map_icons::occupation_icons::Hit],
    looks: Option<&free_icons::Looks>,
    intel: Option<&viewer_raids::map::intel_icons::IntelHit>,
) -> Option<MapHit> {
    let shapes = map_hits::Shapes { report, raids, occupation, adjacency: &[], looks, shifts: None };
    map_hits::Index::of(&shapes).top(point, &shapes, intel)
}

fn unit_family(
    report: &CounterReport,
    index: usize,
    hit: &viewer_native_gui::counter_hovers::unit_hits::Hit,
) -> viewer_gpu::icon_tracks::IconFamily {
    if report.regional_naval_unit_hits.contains(&index) {
        viewer_gpu::icon_tracks::IconFamily::Missions
    } else if hit.port {
        viewer_gpu::icon_tracks::IconFamily::Bases
    } else {
        viewer_gpu::icon_tracks::IconFamily::Columns
    }
}

#[derive(Clone, PartialEq)]
struct FullRenderedKey {
    pixels: [u32; 2],
    camera: Camera,
    shown_hour: i32,
    day_night: DayNight,
    graphics: dashboard_core::protocol::MapGraphics,
    postfx: bool,
    scene_generation: u64,
    upload_seq: u64,
    overlay_written: u64,
    overlay_installed: u64,
    overlay_moved_seq: u64,
    name_fade_bits: u32,
    interface: bool,
    ui_scale_bits: u32,
    ambient_bucket: u64,
}

pub struct Viewer {
    dashboard_map: bool,
    tile_map: bool,
    host_graphics: bool,
    shared_pool: Option<Arc<crate::worker_pool::WorkerPool>>,
    source: Option<Arc<playback_cost::harness_map::Source>>,
    loaded_config: Option<Config>,
    rendered: Option<Playhead>,
    drawn_at: Option<f64>,
    drawn_frame: u64,
    applying_options: Option<dashboard_core::protocol::MapOptions>,
    drawn_options: Option<dashboard_core::protocol::MapOptions>,
    hover: Option<String>,
    tooltip: Option<String>,
    tooltip_delay_ms: Option<f32>,
    map_warnings: Vec<String>,
    pub(crate) diagnostics: bool,
    diagnostics_open: bool,
    pub(crate) keys: crate::keys::Keys,
    pub(crate) game_buttons: Option<Result<Vec<(String, String)>, String>>,
    pub(crate) game_buttons_for: Option<(usize, bool)>,
    audio: Option<viewer_audio::Owner>,
    pub(crate) audio_focus: bool,
    pub(crate) campaign_tab: bool,
    pub(crate) muted: bool,
    pub(crate) audio_reset: bool,
    pub(crate) music: Option<Arc<viewer_audio::Chances>>,
    pub(crate) battles: Option<Arc<viewer_audio::Battles>>,
    pub(crate) interacted: bool,
    pub(crate) interface_points: f32,
    harness_map: Option<Arc<playback_cost::harness_map::HarnessMap>>,
    changes: Vec<picker::ViewEvent>,
    hosted: Option<Hosted>,
    extents: BTreeMap<replay_data::BranchId, Option<playback_clock::Extent>>,
    placed: Option<Stamp>,
    revision: Option<String>,
    combat: combat::Window,
    config: Config,
    options: Options,
    pub(crate) document: Option<Document>,
    loading: Option<content_load::Load<LoadedReplay>>,
    startup_content: Option<content_reader_layers::content::Loading>,
    error: Option<String>,
    scene: Option<Scene>,
    window_layout: Option<viewer_native_gui::native_windows::NativeWindows>,
    scene_build: Option<residency::SceneBuild>,
    trees_work: residency::TreesWork,
    scene_parts: Option<residency::LateParts>,
    scene_part_refusals: Vec<String>,
    scene_error: Option<String>,
    scene_target: Presented,
    map_error: Option<String>,
    camera: Option<Placement>,
    camera_manual: bool,
    settled_poses: bool,
    settled_capture: bool,
    held_view: Option<HeldView>,
    zoom: Motion,
    camera_mode: CameraMode,
    free_overlays: bool,
    start_pick: drop::Pick,
    free_overlay: Batch,
    overlay_written: u64,
    free_icon_prefetch: Option<std::sync::mpsc::Receiver<()>>,
    static_sprites_warmed: bool,
    free_presented: Option<(viewer_gpu::camera::Camera, [u32; 2], u32, u64, viewer_gpu::icon_tracks::Head)>,
    looks: Option<free_icons::Looks>,
    input: crate::controls::Input,
    walk: walk::Walk,
    flight: Option<crate::controls::flight::Flight>,
    flight_camera_size: f32,
    free_cam: Option<crate::controls::walker::Walker>,
    free_cam_speed: Option<f32>,
    fly_view: crate::controls::flight::View,
    last_fly_eye: Option<([f32; 3], f32, f32)>,
    mode_handover: Option<([f32; 3], f32, f32)>,
    fly_aircraft_source_failed: bool,
    last_mode_camera: Option<Camera>,
    mode_transition: ModeTransition,
    camera_layers_return: Option<(replay_data::BranchId, replay_data::Hour, u64)>,
    hud: hud::Hud,
    overlay_style: hud::OverlayStyle,
    status_look: Option<Box<(scene_style::Tokens, scene_style::FamilyStyles)>>,
    pub(crate) chrome_apart: bool,
    pub(crate) host_canvas: Option<egui::Color32>,
    pub(crate) embedded: bool,
    pub(crate) reveal_seconds: f32,
    pub(crate) corner: f32,
    pub(crate) text_scale: combat::TextScale,
    revealed_at: Option<f64>,
    apart_shapes: Vec<egui::epaint::ClippedShape>,
    flying: Option<(usize, viewer_models::ModelInstance)>,
    fly_clock: Option<f32>,
    fly_footprints: crate::controls::flight::Footprints,
    pointer_grabbed: bool,
    playing: bool,
    speed: f64,
    clock_anchor: Option<(Playhead, bool, f64)>,
    day_night: viewer_gpu::frame::DayNightPlayback,
    last_step: Instant,
    profile_playback: profile_playback::Clock,
    started: Instant,
    ambient_clock: AmbientClock,
    opened: Option<Instant>,
    postfx: bool,
    pub(crate) graphics: dashboard_core::protocol::MapGraphics,
    pub(crate) player_counters: bool,
    pub(crate) volumes: dashboard_core::protocol::MapAudio,
    overlay_layers: viewer_layer_core::scene_content::OverlayLayers,
    resolved_settings: crate::map_views::ResolvedSettings,
    pub(crate) ui_scale: Setting,
    fly_aircraft: fly_aircraft::FlyAircraft,
    match_game: Option<MatchGame>,
    monitor_seen: Option<(Option<egui::Vec2>, Option<f32>)>,
    visual_check: Option<std::sync::mpsc::Receiver<visual_mods::VisualStale>>,
    visual_check_note: Option<String>,
    visual_check_after_load: visual_mods::DeferredCheck,
    stale_visual_revision: Option<String>,
    pub(crate) visual_fallbacks: crate::visual_fallback::Shared,
    visual_report: Option<crate::visual_fallback::Report>,
    drew_frame: bool,
    pub(crate) warming: bool,
    visual_stale_campaign: Option<String>,
    map_preferences_seen: Option<(
        String,
        Option<Vec<content_reader_layers::content::visual::Choice>>,
        u32,
        u8,
    )>,
    playhead: Option<Playhead>,
    frame_head: viewer_native_gui::frame_head::FrameHead,
    animation_seek: bool,
    playhead_map: Option<viewer_playback::side::SideThread>,
    playhead_refused: Option<String>,
    playhead_for: Option<replay_data::BranchId>,
    playhead_opened: bool,
    seek_owed: bool,
    overlay_hour: Option<replay_data::Hour>,

    shown_whole: bool,
    opening_hour: Option<(replay_data::BranchId, Option<u64>, replay_data::Hour)>,
    scrubbing: bool,
    switch_trace: switch_trace::SwitchTrace,
    observing: observe::Observing,
    playhead_opening: Option<crate::playhead_host::Opening>,
    presented: MapPresented,
    last_view: Option<View>,
    opening_view: Option<View>,
    opening_east: Option<Option<f32>>,
    known_pane_size: Option<(egui::Vec2, f32)>,
    uploaded: Uploaded,
    dropper: Option<Arc<Dropper>>,
    worker_pool: Option<Arc<crate::worker_pool::WorkerPool>>,
    raid_tick: Option<f32>,
    convoys_sailing: bool,
    convoy_refused: BTreeMap<String, usize>,
    placements: Option<Arc<Placements>>,
    fade: Option<LayerFade>,
    hovered_name_region: Option<u32>,
    last_frame: Instant,
    camera_step: Option<f32>,
    label_report: Arc<LabelReport>,
    faction_highlight: faction_highlight::Lane<faction_highlight::Prepared>,
    hover_rows: hover_rows::HoverRows,
    head_rows: head_rows::HeadRows,
    highlight_wanted: bool,
    overlay_frame: Option<Arc<replay_frame::frame::DecodedFrame>>,
    overlay_moved: Arc<viewer_unit_reads::counter_move::MovedHours>,
    overlay_tables: Option<Arc<crate::document::OverlayTables>>,
    overlay_routes_pending: bool,
    overlay_left: viewer_layers_political::left_to_layers::LeftToLayers,
    overlay_lay_ins: Option<std::sync::Arc<viewer_playback::side::LayIns>>,
    overlay_layered: Option<(viewer_counters::counters::layered::Layered, viewer_counter_kit::Kinds)>,
    overlay_shown: Option<(replay_data::BranchId, replay_data::Hour)>,
    overlay_view: Option<CounterView>,
    overlay_placed: Option<Camera>,
    overlay_asked: Option<viewer_counters::counters::Shown>,
    overlay_placed_view: Option<([u32; 2], u32)>,
    overlay_shifts: viewer_native_gui::anchored::Shifts,
    overlay_camera_before: Option<Camera>,
    overlay_head_before: Option<viewer_gpu::icon_tracks::Head>,
    overlay_counted: viewer_native_gui::overlay_count::Watch,
    overlay_unpainted: bool,
    overlay_generation: Option<u64>,
    overlay_clock_unavailable: bool,
    overlay_drawn_fraction: Option<f32>,
    overlay_paced_skips: u8,
    overlay_explicit_redraw: bool,
    overlay_moved_seq: u64,
    full_upload_seq: u64,
    full_paced_skips: u8,
    full_rendered: Option<FullRenderedKey>,
    overlay_painted_at: Option<viewer_gpu::icon_tracks::Head>,
    pub(crate) chrome_hidden: bool,
    pub(crate) exported: Option<(f64, video_export::schedule::frame_plan::MotionIntent)>,
    overlay_lookups: Option<(usize, u64, u64)>,
    overlay_installed: u64,
    overlay_checked: u64,
    overlay_looks: u64,
    overlay_loading: Vec<String>,
    held_clicks: std::collections::VecDeque<held_clicks::Held>,
    overlay_missed: Vec<replay_data::rows::TableId>,
    combat_rows: combat_rows::CombatRows,
    tooltip_refused: BTreeMap<String, usize>,
    counter_report: Arc<CounterReport>,
    combat_painted: combat::Footprint,
    pane_cut: Option<String>,
    overlay_hits: crate::document::OverlayHits,
    map_hits: std::cell::RefCell<map_hits::Resolved>,
    hits_stamp: u64,
    map_tooltip_target: Option<highlight::TooltipTarget>,
    shown_tooltip: Option<highlight::TooltipTarget>,
    interface_sounds: Vec<InterfaceSound>,
    interface_key: u64,
    counter_held: Option<(Unit, bool)>,
    pressed_on: Option<(Option<Holder>, egui::Pos2, f64, bool)>,
    counter_selecting: Option<Unit>,
    secondary_on: Option<viewer_combat::picker::Control>,
    air_orders: air_orders::AirOrders,
    selection_input: selection_input::SelectionInput,
    overlay: Option<Batch>,
    prepared_overlay: Option<crate::document::PreparedOverlay>,
    overlay_fraction: Option<f32>,
    overlay_art_moved: bool,
    overlay_art_retries: u32,
    held_since: Option<Instant>,
    combat_inputs: Option<usize>,
    overlay_pools: viewer_native_gui::icon_windows::Pools,

    counter_view: CounterView,
    unit_selection: viewer_counters::unit_selection::Selection,
    air_selection: viewer_counters::air_selection::Selection,
    fleet_selection: viewer_counters::naval_selection::Selection,
    perspective: Choice,
    map_mode: viewer_map_modes::map_mode::MapMode,
    diplomatic_selected: Option<u32>,
    ground_selection: Option<ground_click::Outline>,
    escape_kept: bool,
    escape_find: bool,
    map_click_at: Option<[f32; 2]>,
    picker: picker::PickerState,
    picker_error: Option<String>,
    picker_refused: std::collections::BTreeMap<String, usize>,
    picker_controls: Option<([f32; 2], Vec<viewer_combat::picker::Placed>)>,
    pub(crate) map_keys: map_keys::MapKeys,
    capture: Option<Capture>,
    capture_note: Option<String>,
    private_playhead: bool,
    export_projection: Option<viewer_gpu::camera::Projection>,
    zoom_moving: bool,
    pub(crate) video_crop: Option<(Option<[u32; 2]>, crate::video_export::CropRect)>,
    video_preload: Option<(
        Arc<viewer_playback::on_reader::OnReader>,
        String,
        Option<dashboard_core::protocol::ResolvedMapSettings>,
    )>,
    failure: Arc<Mutex<Option<String>>>,
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    profile_frame: u32,
    gpu_time_seq: u64,
    laps: Option<Laps>,
}

fn sample_jumped(
    last_hour: Option<(replay_data::BranchId, i32)>,
    sample: playback_clock::Sample,
    scrubbing: bool,
    for_export: bool,
) -> bool {
    let hour = sample.hour();
    last_hour.is_some_and(|(branch, prev)| {
        branch != sample.branch
            || hour < prev
            || (!sample.playing
                && !for_export
                && ((scrubbing && hour - prev > 240) || (!scrubbing && hour != prev)))
    })
}

pub(crate) fn load_scene(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    document: &crate::document::Content,
    graphics: dashboard_core::protocol::MapGraphics,
    workers: &viewer_runtime::parallel::Workers,
) -> std::io::Result<Scene> {
    let _startup = crate::perf_log::StartupSpan::new("scene");
    let scene = engine_executable::executable_tables::scope(document.tables, || {
        let mut scene = first_scene(device, queue, document, graphics, workers, true)?;
        let maker = scene.maker();
        for part in Part::AFTER_FIRST_PICTURE {
            let _stage = viewer_runtime::load_record::stage(part.name());
            scene.install(maker.prepare(device, queue, late_input(document, part)?)?);
        }
        Ok(scene)
    });
    if scene.is_err() {
        document.release_loading();
    }
    scene
}

pub(crate) type ShownPart = (Part, Result<viewer_world::scene::parts::Prepared, String>);

pub(crate) fn load_scene_in_order(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    document: &crate::document::Content,
    graphics: dashboard_core::protocol::MapGraphics,
    workers: &viewer_runtime::parallel::Workers,
    (show_first, show): (impl FnOnce(Scene) -> bool, impl FnMut(ShownPart) -> bool),
    parts_stop: &content_reader_layers::stop::Stop,
) -> std::io::Result<()> {
    let _startup = crate::perf_log::StartupSpan::new("scene");
    let maker = std::cell::OnceCell::new();
    let startup_parts = [
        graphics.rails().then_some(Part::Railways),
        graphics.weather.then_some(Part::Weather),
        graphics.supply_trains().then_some(Part::Trains),
    ].into_iter().flatten().collect::<Vec<_>>();
    let built = engine_executable::executable_tables::scope(document.tables, || {
        viewer_world::scene::parts::build_in_order(
            || {
                let mut scene = first_scene(device, queue, document, graphics, workers, false)?;
                scene.expect_parts(&startup_parts);
                let _ = maker.set(scene.maker());
                Ok(scene)
            },
            show_first,
            &startup_parts,
            |part| {
                let _entered = parts_stop.enter();
                content_reader_layers::stop::check()?;
                let _stage = viewer_runtime::load_record::stage(part.name());
                let maker = maker.get().expect("the first scene made the maker");
                let prepared = late_input(document, part)
                    .and_then(|input| maker.prepare(device, queue, input))
                    .map_err(|error| error.to_string());
                Ok((part, prepared))
            },
            show,
        )
    });
    if built.is_err() {
        document.release_loading();
    }
    built
}

fn late_input(
    document: &crate::document::Content,
    part: Part,
) -> std::io::Result<viewer_world::scene::parts::Late<'_>> {
    use viewer_world::scene::parts::Late;
    Ok(match part {
        Part::Rivers => Late::Rivers { assets: &document.river_assets, mesh: &document.river_mesh },
        Part::Orders => Late::Orders(&document.orders),
        Part::Weather => Late::Weather(Arc::clone(document.weather_effects.try_load()?)),
        Part::Trains => Late::Trains(Arc::clone(document.trains.try_load()?)),
        Part::Railways => Late::Railways(document.rail_assets.try_load()?),
        Part::Trees => {
            let trees = document.trees.try_load()?;
            Late::Trees { assets: &trees.assets, geometry: trees.geometry.clone(), field: &trees.field }
        }
    })
}

fn first_scene(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    document: &crate::document::Content,
    graphics: dashboard_core::protocol::MapGraphics,
    workers: &viewer_runtime::parallel::Workers,
    warm_zoom_gated: bool,
) -> std::io::Result<Scene> {
    use viewer_runtime::load_record::stage;
    let prebuilt = if !warm_zoom_gated {
        document.take_prebuilt_scene(device, graphics)?
    } else {
        None
    };
    let textures = {
        let _stage = stage("scene.textures");
        match &prebuilt {
            Some(scene) => Arc::clone(&scene.textures),
            None => document.scene_textures.warm(device, queue, &document.assets)?,
        }
    };
    content_reader_layers::stop::check()?;
    let mut scene = {
        let _stage = stage("scene.passes");
        Scene::with_textures_and_prebuilt(
            device,
            queue,
            textures,
            &document.assets,
            &document.icons.lazy,
            graphics,
            workers,
            prebuilt,
        )?
    };
    let has_map_frame = scene.has_map_frame();
    let has_borders = scene.has_borders();
    let has_political = scene.has_political();
    let has_rivers = scene.has_rivers();
    let has_orders = scene.has_orders();
    let mut apply = |name: &'static str, input: SceneInput<'_>| {
        content_reader_layers::stop::check()?;
        let _stage = stage(name);
        scene.apply(device, queue, input)
    };
    apply(
        "scene.animated_text",
        SceneInput::InstallAnimatedText {
            assets: &document.icons.animated_text,
            gui: &document.icons.counters.gui,
        },
    )?;
    if !has_map_frame {
        apply("scene.map_frame", SceneInput::SetMapFrame(&document.frame_assets))?;
    }
    if !has_borders {
        apply(
            "scene.borders",
            SceneInput::SetBorders {
                assets: &document.border_assets,
                meshes: &document.border_meshes,
                straits: &document.straits,
            },
        )?;
    }
    if !has_political {
        apply(
            "scene.political",
            SceneInput::WarmPolitical {
                map: &document.map,
                strategic_regions: &document.strategic_regions,
                field: &document.map_defines.gradient_field,
                cache: &document.political_gpu,
            },
        )?;
    }
    if warm_zoom_gated {
        apply("scene.sprawl", SceneInput::SetSprawl(document.sprawl.try_load()?))?;
        apply("scene.trains", SceneInput::WarmTrains(document.trains.try_load()?))?;
        apply("scene.aircraft", SceneInput::WarmAircraft(document.aircraft.try_load()?))?;
        apply("scene.unit_models", SceneInput::WarmUnitModels(&document.unit_models))?;
        apply(
            "scene.map_buildings",
            SceneInput::WarmMapBuildings(document.map_buildings.try_load()?),
        )?;
        apply("scene.bridges", SceneInput::WarmBridges(document.bridges.try_load()?))?;
        apply("scene.railways", SceneInput::WarmRailways(document.rail_assets.try_load()?))?;
        apply(
            "scene.weather",
            SceneInput::WarmWeather(Arc::clone(document.weather_effects.try_load()?)),
        )?;
    } else {
        let maker = (!has_rivers || !has_orders).then(|| scene.maker());
        if let Some(maker) = &maker {
            if !has_rivers {
                content_reader_layers::stop::check()?;
                let _stage = stage("scene.rivers");
                scene.install(maker.prepare(device, queue, late_input(document, Part::Rivers)?)?);
            }
            if !has_orders {
                content_reader_layers::stop::check()?;
                let _stage = stage("scene.orders");
                scene.install(maker.prepare(device, queue, late_input(document, Part::Orders)?)?);
            }
        }
    }
    content_reader_layers::stop::check()?;
    {
        let _stage = stage("scene.map_frame_resident");
        scene.warm_map_frame_residency(device, queue)?;
    }
    let warm_started = Instant::now();
    let icons = &document.icons;
    {
        let _stage = stage("scene.warm_all");
        let effects: Vec<_> = icons
            .counters
            .gui
            .effects()
            .into_iter()
            .chain(icons.combat.gui.effects())
            .collect();
        scene.warm_startup(device, effects);
    }
    crate::perf_log::since("pipeline_warmup", warm_started);
    Ok(scene)
}

impl Viewer {
    fn check_overlay(
        &mut self,
        what: &str,
        now: &crate::document::Hour<'_>,
        camera: Camera,
        pixels: [u32; 2],
        ui_scale: f32,
        time: f32,
    ) -> Result<(), String> {
        let (Some(tables), true) = (self.overlay_tables.clone(), self.prepared_overlay.is_some()) else {
            overlay_checks::note(&overlay_checks::NO_OVERLAY);
            return Ok(());
        };
        if self.prepared_overlay.as_ref().is_some_and(|prepared| prepared.is_stale(now)) {
            overlay_checks::note(&overlay_checks::ART_MOVED);
            profile_print(format!("CHECK overlay {what} not compared: the art moved since it was laid out"));
            return Ok(());
        }
        let side = live_of(&self.playhead_map);
        let left = self.overlay_left;
        let rows = crate::document::OverlayRows::at_head(self.overlay_frame.clone().filter(|_| side.is_some())).leaving(left);
        let apart = || {
            let presentation = self.counter_view.presentation.snapshot();
            self.counter_view.presentation.lend_layered(&presentation);
            CounterView { presentation: Arc::new(presentation), ..self.counter_view.clone() }
        };
        let (for_shown, for_fresh) = (apart(), apart());
        let layers = self.overlay_layers.clone();
        let held = self.counter_view.clone();
        let full = now.prepare_overlay_at(camera, pixels, ui_scale, &tables, &for_fresh, &rows);
        if !rows.missed().is_empty() {
            overlay_checks::note(&overlay_checks::ROWS_MISSED);
            profile_print(format!(
                "CHECK overlay {what} not compared: the rows the overlay was made from hold none of {:?}",
                rows.missed()
            ));
            return Ok(());
        }
        let mut full = full.map_err(|error| format!("the overlay laid out afresh for the gate: {error}"))?;
        if let Some(moved) = laid_proof::layers_moved(
            self.prepared_overlay.as_ref().expect("held above").layers(),
            full.layers(),
        ) {
            overlay_checks::note(&overlay_checks::LAYERS_MOVED);
            profile_print(format!("CHECK overlay {what} not compared: the layers' product moved since it was laid out ({moved})"));
            return Ok(());
        }
        if let Some(lay_ins) = self.overlay_lay_ins.clone() {
            lay_ins.lay(&mut full, now, camera, pixels, ui_scale, tables.ours());
        }
        let draw = |prepared: &mut crate::document::PreparedOverlay| {
            let (mut batch, mut report) = (Batch::default(), Arc::new(CounterReport::default()));
            prepared
                .draw_into(now, camera, pixels, ui_scale, &layers, time, &mut batch, &mut report, &mut Default::default())
                .map(|()| (batch, (*report).clone(), prepared.label_report().clone(), prepared.raid_report().clone()))
        };
        let settle = |prepared: &mut crate::document::PreparedOverlay| {
            let mut rounds = viewer_native_gui::icon_windows::DumpFrames::default();
            let mut drawn = draw(prepared);
            while drawn.is_ok() && rounds.next(&prepared.retries()) {
                drawn = draw(prepared);
            }
            drawn
        };
        let shown = {
            let prepared = self.prepared_overlay.as_mut().expect("held above");
            prepared.set_counter_view(for_shown);
            let drawn = settle(prepared);
            prepared.set_counter_view(held);
            drawn
        };
        let fresh = settle(&mut full);
        if self.prepared_overlay.as_ref().is_some_and(|prepared| prepared.is_stale(now)) {
            overlay_checks::note(&overlay_checks::ART_MOVED);
            profile_print(format!("CHECK overlay {what} not compared: the art moved while it was compared"));
            return Ok(());
        }
        overlay_checks::note(&overlay_checks::COMPARED);
        let mut found = Vec::new();
        match (shown, fresh) {
            (Ok(shown), Ok(fresh)) => {
                if let Some(difference) = laid_proof::first_difference(&laid_proof::clockless(&shown.0), &laid_proof::clockless(&fresh.0)) {
                    found.push(difference);
                }
                if shown.1 != fresh.1 {
                    found.push(laid_proof::first_report_difference("counters' reports", &shown.1, &fresh.1));
                }
                if shown.2 != fresh.2 {
                    found.push(laid_proof::first_report_difference("labels' reports", &shown.2, &fresh.2));
                }
                if shown.3 != fresh.3 {
                    found.push(laid_proof::first_report_difference("raid icons' reports", &shown.3, &fresh.3));
                }
            }
            (shown, fresh) => {
                if shown.is_err() != fresh.is_err() {
                    found.push(format!("one draws and the other is refused (shown: {}, afresh: {})", shown.is_ok(), fresh.is_ok()));
                }
            }
        }
        let pairing = format!(
            "laid out over the tables of build {} and placed at {:?}, the frame holds build {} and draws at {:?}",
            self.prepared_overlay.as_ref().map_or(0, crate::document::PreparedOverlay::tables),
            self.overlay_placed.map(|placed| (placed.center, placed.height)),
            tables.identity(),
            (camera.center, camera.height)
        );
        profile_print(format!(
            "CHECK overlay {what} {}",
            if found.is_empty() { "equal".to_owned() } else { format!("DIFFER ({pairing}): {}", found.join("; ")) }
        ));
        if found.is_empty() {
            Ok(())
        } else {
            Err(format!("the overlay {what} differs from the same hour, view and camera laid out afresh ({pairing}): {}", found.join("; ")))
        }
    }

    pub(crate) fn harness_map(&self) -> Option<Arc<playback_cost::harness_map::HarnessMap>> {
        self.harness_map.clone()
    }

    #[expect(clippy::too_many_arguments, reason = "extends Viewer::new with verified video export replay and settings before initial load")]
    pub(crate) fn new_for_video_export(
        ctx: &egui::Context,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        config: Config,
        options: Options,
        failure: Arc<Mutex<Option<String>>>,
        reader: Arc<viewer_playback::on_reader::OnReader>,
        revision: String,
        settings: Option<dashboard_core::protocol::ResolvedMapSettings>,
    ) -> Self {
        Self::new_with_video_source(
            ctx,
            render_state,
            config,
            options,
            None,
            failure,
            Some((reader, revision, settings)),
        )
    }

    pub(crate) fn new_with_video_source(
        ctx: &egui::Context,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        config: Config,
        options: Options,
        error: Option<String>,
        failure: Arc<Mutex<Option<String>>>,
        video_source: Option<(
            Arc<viewer_playback::on_reader::OnReader>,
            String,
            Option<dashboard_core::protocol::ResolvedMapSettings>,
        )>,
    ) -> Self {
        ctx.set_theme(egui::Theme::Dark);
        let mut viewer = Self::create(
            config,
            options,
            error,
            failure,
            render_state.map(|state| (state.device.clone(), state.queue.clone())),
        );
        if let Some((replay, revision, settings)) = video_source {
            viewer.configure_video_source(replay, revision, settings);
        }
        if let Some(path) = viewer.options.replay.clone() {
            viewer.open(path, ctx, None);
        }
        viewer
    }

    fn create(
        config: Config,
        options: Options,
        error: Option<String>,
        failure: Arc<Mutex<Option<String>>>,
        gpu: Option<(wgpu::Device, wgpu::Queue)>,
    ) -> Self {
        #[cfg(test)]
        crate::install_test_painters();
        if let Some((device, _)) = &gpu {
            crate::perf_log::gpu_timer(viewer_gpu::gpu_frame_time::support(device));
        }
        let capture = options.window_dump.then(|| Capture {
            path: options.out.clone().unwrap_or_default(),
            remaining: if profiling() {
                if std::env::var("BATTLEPLAN_VIEWER_PROFILE").is_ok_and(|mode| mode == "seek_end") {
                    1921
                } else {
                    profiling_sweep().end
                }
            } else {
                1
            },
            pinned: Some((options.size, options.camera)),
            exit: true,
            time: Some(options.animation_time),
            step: options.animation_step,
            frames: options.window_frames.max(1),
            index: 0,
            paced: false,
            video: None,
        });
        let perspective = options.perspective.clone();
        let map_mode = options.map_mode.clone();
        let counter_view = CounterView::new(
            options.counter_settings(&content_reader_settings::settings::MapOptions::DEFAULT),
        );
        if options.playback_cost_end.is_none() {
            refresh_monitors(|| ());
        }
        Self {
            dashboard_map: false,
            tile_map: false,
            host_graphics: false,
            shared_pool: None,
            source: None,
            loaded_config: None,
            rendered: None,
            drawn_at: None,
            drawn_frame: 0,
            applying_options: None,
            drawn_options: None,
            hover: None,
            tooltip: None,
            tooltip_delay_ms: None,
            map_warnings: Vec::new(),
            diagnostics: options.diagnostics,
            diagnostics_open: false,
            keys: crate::keys::Keys::default(),
            game_buttons: None,
            game_buttons_for: None,
            audio: None,
            audio_focus: true,
            campaign_tab: false,
            muted: false,
            audio_reset: false,
            music: None,
            battles: None,
            interacted: false,
            interface_points: 1.0,
            harness_map: None,
            changes: Vec::new(),
            hosted: None,
            extents: BTreeMap::new(),
            placed: None,
            revision: None,
            combat: combat::Window::default(),
            camera: options.camera,
            camera_manual: options.camera.is_some(),
            settled_capture: false,
            settled_poses: false,
            held_view: None,
            zoom: Motion::default(),
            camera_mode: if options.walk.is_some() {
                CameraMode::Walk
            } else if options.fly.is_some() {
                CameraMode::Fly
            } else {
                CameraMode::Map
            },
            free_overlays: false,
            start_pick: drop::Pick::Idle,
            free_overlay: Batch::default(),
            overlay_written: 0,
            free_icon_prefetch: None,
            static_sprites_warmed: false,
            free_presented: None,
            looks: None,
            input: crate::controls::Input::default(),
            walk: walk::Walk::new(options.walk.clone()),
            flight: None,
            flight_camera_size: crate::controls::flight::DEFAULT_SIZE,
            free_cam: None,
            free_cam_speed: None,
            fly_view: Default::default(),
            last_fly_eye: None,
            mode_handover: None,
            fly_aircraft_source_failed: false,
            last_mode_camera: None,
            mode_transition: None,
            camera_layers_return: None,
            hud: hud::Hud::default(),
            overlay_style: hud::OverlayStyle::default(),
            status_look: None,
            chrome_apart: false,
            host_canvas: None,
            embedded: false,
            reveal_seconds: 0.0,
            corner: 0.0,
            text_scale: combat::TextScale::default(),
            revealed_at: None,
            apart_shapes: Vec::new(),
            flying: None,
            fly_clock: None,
            fly_footprints: Default::default(),
            pointer_grabbed: false,
            postfx: options.postfx,
            graphics: dashboard_core::protocol::MapGraphics {
                day_night: options.day_night.unwrap_or(option_defaults::DAY_NIGHT),
                show_allied_plans: options.allied_plans.unwrap_or(option_defaults::ALLIED_PLANS),
                ..Default::default()
            },
            player_counters: option_defaults::PLAYER_COUNTERS,
            volumes: Default::default(),
            overlay_layers: Default::default(),
            resolved_settings: Default::default(),
            ui_scale: Setting::MatchGame,
            fly_aircraft: Default::default(),
            match_game: None,
            monitor_seen: None,
            map_preferences_seen: None,
            visual_check: None,
            visual_check_note: None,
            visual_check_after_load: Default::default(),
            stale_visual_revision: None,
            visual_fallbacks: Default::default(),
            visual_report: None,
            drew_frame: false,
            warming: false,
            visual_stale_campaign: None,
            config,
            options,
            document: None,
            loading: None,
            startup_content: content_reader_layers::content::Generation::loading(),
            error,
            scene: None,
            window_layout: None,
            scene_build: None,
            trees_work: Default::default(),
            scene_parts: None,
            scene_part_refusals: Vec::new(),
            scene_error: None,
            scene_target: Presented::default(),
            map_error: None,
            playing: false,
            speed: 24.0,
            clock_anchor: None,
            day_night: Default::default(),
            last_step: Instant::now(),
            profile_playback: Default::default(),
            started: Instant::now(),
            ambient_clock: Default::default(),
            opened: None,
            playhead: None,
            frame_head: Default::default(),
            animation_seek: false,
            playhead_map: None,
            playhead_opened: false,
            seek_owed: false,
            overlay_hour: None,
            shown_whole: false,
            opening_hour: None,
            switch_trace: Default::default(),
            observing: Default::default(),
            playhead_opening: None,
            scrubbing: false,
            playhead_refused: None,
            playhead_for: None,
            presented: MapPresented::default(),
            last_view: None,
            opening_view: None,
            opening_east: None,
            known_pane_size: None,
            uploaded: Uploaded::default(),
            dropper: None,
            worker_pool: None,
            raid_tick: None,
            convoys_sailing: false,
            convoy_refused: BTreeMap::new(),
            placements: None,
            fade: None,
            hovered_name_region: None,
            last_frame: Instant::now(),
            camera_step: None,
            label_report: Arc::default(),
            faction_highlight: Default::default(),
            hover_rows: Default::default(),
            head_rows: Default::default(),
            highlight_wanted: false,
            overlay_frame: None,
            overlay_moved: Arc::default(),
            overlay_tables: None,
            overlay_routes_pending: false,
            overlay_left: Default::default(),
            overlay_lay_ins: None,
            overlay_shown: None,
            overlay_view: None,
            overlay_placed_view: None,
            overlay_head_before: None,
            overlay_counted: Default::default(),
            overlay_unpainted: false,
            overlay_generation: None,
            overlay_clock_unavailable: false,
            overlay_shifts: Default::default(),
            overlay_camera_before: None,
            overlay_placed: None,
            overlay_asked: None,
            overlay_layered: None,

            overlay_drawn_fraction: None,
            overlay_paced_skips: 0,
            overlay_explicit_redraw: false,
            overlay_moved_seq: 0,
            full_upload_seq: 0,
            full_paced_skips: 0,
            full_rendered: None,
            overlay_painted_at: None,
            chrome_hidden: false,
            exported: None,
            overlay_lookups: None,

            overlay_installed: 0,
            overlay_checked: 0,
            overlay_looks: 0,
            overlay_loading: Vec::new(),
            held_clicks: Default::default(),
            overlay_missed: Vec::new(),
            combat_rows: Default::default(),
            tooltip_refused: Default::default(),
            counter_report: Arc::default(),
            combat_painted: Default::default(),
            pane_cut: None,
            overlay_hits: Default::default(),
            map_hits: Default::default(),
            hits_stamp: 0,
            map_tooltip_target: None,
            shown_tooltip: None,
            interface_sounds: Vec::new(),
            interface_key: 0,
            counter_held: None,
            pressed_on: None,
            counter_selecting: None,
            secondary_on: None,
            air_orders: Default::default(),
            selection_input: Default::default(),
            overlay: None,
            prepared_overlay: None,
            overlay_pools: Default::default(),
            overlay_fraction: None,
            overlay_art_moved: false,
            overlay_art_retries: 0,
            held_since: None,
            combat_inputs: None,

            counter_view,
            unit_selection: Default::default(),
            air_selection: Default::default(),
            fleet_selection: Default::default(),
            perspective,
            map_mode,
            diplomatic_selected: None,
            ground_selection: None,
            escape_kept: false,
            escape_find: false,
            map_click_at: None,
            picker: Default::default(),
            picker_error: None,
            picker_refused: Default::default(),
            picker_controls: None,
            map_keys: Default::default(),
            capture,
            capture_note: None,
            private_playhead: false,
            export_projection: None,
            zoom_moving: false,
            video_crop: None,
            video_preload: None,
            failure,
            gpu,
            profile_frame: 0,
            gpu_time_seq: 0,
            laps: None,
        }
    }

    pub(crate) fn take_gpu_frame_ms(&mut self, device: &wgpu::Device) -> Option<f64> {
        self.scene.as_mut().and_then(|scene| {
            scene.gpu_frame_times(device).into_iter().filter_map(|(_, r)| r.ok()).next_back()
        })
    }

    fn orders_policy(&self) -> crate::playhead_host::OrdersPolicy {
        if self.dashboard_map {
            crate::playhead_host::OrdersPolicy::Bounded
        } else {
            crate::playhead_host::OrdersPolicy::MayLag
        }
    }

    pub(super) fn worker_pool(&mut self) -> std::io::Result<Arc<crate::worker_pool::WorkerPool>> {
        if let Some(pool) = &self.worker_pool {
            return Ok(Arc::clone(pool));
        }
        let pool = crate::worker_pool::WorkerPool::new()?;
        self.dropper.get_or_insert_with(|| Arc::clone(pool.dropper()));
        self.worker_pool = Some(Arc::clone(&pool));
        Ok(pool)
    }

    fn take_game_options(&mut self, game: &content_reader_settings::settings::MapOptions) {
        self.counter_view = CounterView::new(self.options.counter_settings(game));
        if !self.host_graphics {
            self.graphics.day_night = self.options.day_night.unwrap_or(game.day_night);
            self.graphics.show_allied_plans = self.options.allied_plans.unwrap_or(game.allied_plans);
        }
    }

    fn after_frame_with_visual_mods(&mut self, document: &Document, error: Option<&String>) {
        let Some(built) = document.content.fallback.clone() else {
            return;
        };
        let mut refusals = self
            .scene
            .as_ref()
            .map(|scene| scene.draw_refusals())
            .unwrap_or_default();
        if let Some(error) = error {
            refusals.insert(format!("frame: {error}"));
        }
        refusals.extend(document.content.uncovered_reads.refused());
        let requested = self.playhead.map_or(
            (document.playback.branch(), document.playback.hour()),
            |head| (head.branch, head.hour),
        );
        let shown = self.playhead_map.as_ref().and_then(|side| {
            side.on_screen()
                .filter(|on| on.settled)
                .and_then(|on| Some((side.branch().unwrap_or(requested.0), on.drawn?, self.map_error.is_some())))
        });
        let settled = crate::visual_fallback::settled(
            self.drew_frame && error.is_none(),
            requested,
            self.rendered.as_ref().map(|head| (head.branch, head.hour)),
            shown,
            document.icons.lazy.busy(),
        );
        self.visual_report = Some(crate::visual_fallback::Report {
            built,
            refusals,
            settled,
        });
    }

    pub(crate) fn take_visual_report(&mut self) -> Option<crate::visual_fallback::Report> {
        self.visual_report.take()
    }

    pub(crate) fn release_audio(&mut self) {
        if let Some(audio) = &mut self.audio {
            audio.release();
        }
    }

    fn silence_unshown(&mut self) {
        self.release_audio();
        self.audio_reset = true;
    }

    pub(crate) fn apply_audio_mix(&self) {
        if let (Some(audio), Some(document)) = (&self.audio, &self.document) {
            audio.set_mix(audio_mix(document, self.volumes, self.muted));
        }
    }

    pub(crate) fn follow_map_settings(
        &mut self,
        store: &dashboard_core::map_settings::Store,
        scope: String,
    ) -> std::sync::Arc<dashboard_core::protocol::ResolvedMapSettings> {
        let settings = self
            .resolved_settings
            .get(store.generation(), scope, |scope| store.get(scope));
        self.set_embedded_graphics(&settings);
        settings
    }

    fn orders_view_matches(&self, view: &viewer_layer_core::layers::View) -> bool {
        let plans = self.graphics.battle_plans;
        view.orders_request() == (&self.perspective, plans, plans && self.graphics.show_allied_plans)
    }

    fn layered_orders(&self, through: replay_data::Hour) -> Option<LayeredOrders> {
        let side = live_of(&self.playhead_map)?;
        let plan = if self.dashboard_map {
            side.products().plan.as_deref().map(|(_, plan)| Arc::clone(plan))
        } else {
            (self.graphics.battle_plans && self.orders_view_matches(side.view()))
                .then(|| side.orders_plan(through)).flatten().cloned()
        };
        let routes = side.products().routes.as_deref().map(|(seq, _)| *seq);
        let raids = self.overlay_tables.as_ref().map(|tables| Arc::clone(tables.raid_arrows()));
        Some(LayeredOrders { plan, raids, routes })
    }

    fn frame_day_night(&self, hour: i32, speeds: &Result<GameSpeeds, String>) -> DayNight {
        let playing = self.playing || self.capture.as_ref().is_some_and(|c| c.video.is_some());
        self.lit(DayNight::at_hour(hour), playing, self.speed, speeds)
    }

    fn lit(&self, light: DayNight, playing: bool, speed: f64, speeds: &Result<GameSpeeds, String>) -> DayNight {
        let shown = speeds.as_ref().map_or(!playing, |speeds| speeds.shows_cycle(playing, speed));
        light.with_cycle(self.graphics.day_night && shown)
    }

    fn frame_light(&mut self, hour: i32, time: f64, speeds: &Result<GameSpeeds, String>) -> (DayNight, DayNight) {
        if let Some((fraction, motion)) = self.exported {
            let light = self.lit(DayNight::at_position(hour, fraction), motion.playing, motion.hours_per_second, speeds);
            return (light, light);
        }
        let target = self.frame_day_night(hour, speeds);
        (target, self.day_night.update(hour, target, time, 1.0 / self.speed))
    }

    pub(crate) fn configure_video_export(
        &mut self,
        session: crate::video_export::VideoSession,
        speed: f64,
        source_viewport: Option<[u32; 2]>,
        crop: crate::video_export::CropRect,
    ) {
        self.private_playhead = true;
        self.speed = speed;
        self.video_crop = (!crop.is_full()).then_some((source_viewport, crop));
        let size = session.size;
        let first_time = session
            .current()
            .map_or(0.0, |f| f.presentation_time as f32);
        let step = 1.0 / session.fps() as f32;
        self.capture = Some(Capture {
            path: PathBuf::from("video-export"),
            remaining: 1,
            pinned: Some((size, self.camera)),
            exit: true,
            time: Some(first_time),
            step,
            frames: 1,
            index: 0,
            paced: false,
            video: Some(Box::new(session)),
        });
    }

    pub(crate) fn cancel_video_export(&mut self) {
        if let Some(mut capture) = self.end_capture()
            && let Some(mut session) = capture.video.take()
        {
            session.finish_cancelled();
        }
    }

    pub(crate) fn fail_video_export(&mut self, error: String) {
        if let Some(mut capture) = self.end_capture()
            && let Some(mut session) = capture.video.take()
        {
            session.finish_render_failure(error);
        }
    }

    pub(crate) fn video_export_idle(&self) -> bool {
        self.capture.is_none()
    }

    pub(crate) fn set_embedded_graphics(
        &mut self,
        settings: &dashboard_core::protocol::ResolvedMapSettings,
    ) {
        let graphics = settings.graphics;
        if self.graphics.samples != graphics.samples {
            self.scene_error = None;
        }
        self.graphics = graphics;
        self.host_graphics = true;
        if self.volumes != settings.audio {
            self.volumes = settings.audio;
            self.apply_audio_mix();
        }
        if let Some(document) = &self.document {
            self.counter_view.settings.nato = graphics
                .nato_counters
                .unwrap_or_else(|| self.options.counter_settings(&document.game_options).nato);
        }
    }

    pub(crate) fn configure_video_source(
        &mut self,
        replay: Arc<viewer_playback::on_reader::OnReader>,
        revision: String,
        settings: Option<dashboard_core::protocol::ResolvedMapSettings>,
    ) {
        if let Some(resolved) = &settings {
            self.set_embedded_graphics(resolved);
        }
        self.video_preload = Some((replay, revision, settings));
    }

    fn free_scene_target(&mut self, frame: &eframe::Frame) {
        if let Some(texture) = self.scene_target.take()
            && let Some(state) = frame.wgpu_render_state()
        {
            match crate::renderer_host::local(state) {
                Some(host) => host.free(texture),
                None => state.renderer.write().free_texture(&texture),
            }
        }
    }

    fn not_drawn(&mut self) {
        self.export_closed("its map was hidden before its picture was saved");
        self.release_audio();
        self.close_playhead();
    }

    pub(crate) fn close_playhead(&mut self) {
        self.full_rendered = None;
        self.camera_layers_return = None;
        self.window_layout = None;
        self.scene_target.request = None;
        for _ in 0..2 {
            self.hover_rows.end_frame(false);
            if self.playhead_map.is_some() {
                self.head_rows.end_frame(None);
                self.combat_rows.end_frame();
            }
        }
        if let Some(side) = self.playhead_map.take() {
            if !self.dashboard_map {
                self.shown_whole = false;
                self.opening_hour = None;
                self.revealed_at = None;
                self.rendered = None;
                self.forget_overlay();
                if side.has_campaign_buildings() && let Some(scene) = &mut self.scene {
                    scene.withhold_map_buildings(None);
                }
            }
            self.drop_later(side);
        }
        self.frame_head.forget();
        if let Some(hosted) = &mut self.hosted {
            hosted.reader = None;
            hosted.generations.clear();
        }
        self.playhead_opening = None;
        self.playhead_refused = None;
        self.playhead_opened = false;
        self.playhead_for = None;
    }

    fn drop_later(&self, side: viewer_playback::side::SideThread) {
        match &self.dropper {
            Some(dropper) => dropper.drop_later(side),
            None => drop(side),
        }
    }

    fn tick_playhead(&mut self, seconds: f64, last: i32) {
        if let Some(side) = &self.playhead_map {
            side.clock().follow_rate();
        }
        if self.playing
            && let Some(head) = &mut self.playhead
        {
            self.playing = tick_clock(head, self.speed, seconds, last);
        }
    }

    fn restore_reloaded_clock(&mut self, held: HeldClock, mut head: Playhead, last: i32, now: Instant) {
        self.playing = held.playing && tick_clock(&mut head, self.speed, now.duration_since(held.at).as_secs_f64(), last);
        self.playhead = Some(head);
        self.clock_anchor = held.anchor;
        self.last_step = now;
    }

    fn anchor_playback(
        &mut self,
        target: Playhead,
        playing: bool,
        speed: f64,
        sought: bool,
        age: Duration,
        now: Instant,
        last: i32,
    ) {
        let anchor = (target, playing, speed);
        self.seek_owed |= sought;
        if sought {
            self.frame_head.forget();
        }
        if !sought && !self.seek_owed && self.playhead.is_some() && self.clock_anchor == Some(anchor) {
            return;
        }
        if self.capture.is_none() {
            self.tick_playhead(now.duration_since(self.last_step).as_secs_f64(), last);
        }
        self.last_step = now;
        let moving = playing && !sought;
        self.playhead = Some(forward_only(
            self.playhead,
            placed_anchor(target, moving, speed, age, last),
            moving,
        ));
        self.speed = speed;
        self.playing = playing && self.playhead.is_some_and(|head| head.hour < last);
        self.clock_anchor = Some(anchor);
        self.follow_branch();
        self.give_anchor(target.hour, playing, speed);
    }

    fn give_anchor(&mut self, hour: i32, playing: bool, speed: f64) {
        let Some(side) = &self.playhead_map else { return };
        let sought = std::mem::take(&mut self.seek_owed);
        if sought {
            self.scene_target.request = None;
            self.presented.seek = side.on_screen().map(|on| on.resets);
        }
        side.anchor(hour, playing, speed, sought);
    }

    pub(crate) fn set_scrubbing(&mut self, scrubbing: bool) {
        self.scrubbing = scrubbing;
    }

    pub(crate) fn set_tile(&mut self, tile: bool) {
        self.tile_map = tile;
    }

    pub(crate) fn set_export(&mut self, projection: Option<f32>) {
        self.export_projection = Some(projection.map_or(
            viewer_gpu::camera::Projection::FitHeight,
            viewer_gpu::camera::Projection::FixedScale,
        ));
    }

    pub(crate) fn projection_scale(&self) -> Option<f32> {
        let view = self.last_view.as_ref()?;
        view.camera.defines.projection.scale_for(view.viewport)
    }

    fn for_export(&self) -> bool {
        self.export_projection.is_some() || self.exported.is_some()
    }

    pub(crate) fn holds_playback_keys(&self) -> bool {
        self.map_keys.holds()
            || (!self.picker.hidden && self.picker.find.typing())
            || self.input.captured()
            || self.camera_mode == dashboard_core::protocol::CameraMode::Walk
    }

    pub(crate) fn follow_sample(&mut self, sample: playback_clock::Sample) {
        self.hosted.get_or_insert_with(Hosted::default).asked = Some(sample);
        let Some(extent) = self.extent_of(sample.branch) else { return };
        let refused = match extent {
            None => Some(format!("Branch {} is not in this recording", sample.branch)),
            Some(extent) => playback_clock::outside(sample.branch, extent, sample.position).map(|refused| refused.0).or_else(|| {
                (!sample.hours_per_second.is_finite() || (sample.playing && sample.hours_per_second <= 0.0))
                    .then(|| format!("Speed {} hours a second cannot be followed", sample.hours_per_second))
            }).or_else(|| {
                (sample.playing && sample.position >= f64::from(extent.last))
                    .then(|| format!("Position {} is the end of branch {} ({}..{}) and cannot play", sample.position, sample.branch, extent.first, extent.last))
            }),
        };
        let hosted = self.hosted.get_or_insert_with(Hosted::default);
        if refused.is_none() {
            hosted.followed = Some(sample);
        }
        hosted.refused = refused;
        match self.head_sample() {
            Some(head) => {
                let hour = head.hour();
                self.playhead = Some(Playhead { branch: head.branch, hour, fraction: head.position - f64::from(hour) });
                self.playing = head.playing;
                self.speed = head.hours_per_second;
            }
            None => (self.playhead, self.playing) = (None, false),
        }
        self.follow_branch();
        self.give_reader();
    }

    fn installed(&mut self) {
        if let Some(sample) = self.hosted.as_ref().and_then(|hosted| hosted.asked) {
            self.follow_sample(sample);
        }
    }

    fn extent_of(&mut self, branch: replay_data::BranchId) -> Option<Option<playback_clock::Extent>> {
        if let Some(extent) = self.extents.get(&branch) {
            return Some(*extent);
        }
        let extent = self.document.as_ref()?.playback.range(branch).map(|(first, last)| playback_clock::Extent { first, last });
        self.extents.insert(branch, extent);
        Some(extent)
    }

    pub(crate) fn extent(&mut self) -> Option<playback_clock::Extent> {
        self.extent_of(self.playhead?.branch).flatten()
    }

    fn head_sample(&self) -> Option<playback_clock::Sample> {
        let hosted = self.hosted.as_ref()?;
        hosted.followed.map(|sample| playback_clock::Sample { playing: sample.playing && hosted.refused.is_none(), ..sample })
    }

    fn give_reader(&mut self) {
        let Some(sample) = self.head_sample() else { return };
        let for_export = self.for_export();
        let (Some(hosted), Some(side)) = (self.hosted.as_mut(), self.playhead_map.as_ref()) else { return };
        let hour = sample.hour();
        let generation_changed = hosted.reader != Some(sample.generation);
        let jumped = sample_jumped(hosted.last_hour, sample, self.scrubbing, for_export);
        let sought = generation_changed || jumped;
        let playing = sample.playing || self.scrubbing;
        let speed = if self.scrubbing { 1.0 } else { sample.hours_per_second };
        let before = side.clock().epoch();
        let epoch = side.clock().follow(sample.position, playing, speed, Instant::now(), sought);
        if sought || epoch != before {
            hosted.generations.push((epoch, sample.generation));
            hosted.reader = Some(sample.generation);
            self.animation_seek = true;
            self.frame_head.forget();
            self.scene_target.request = None;
            self.presented.seek = side.on_screen().map(|on| on.resets);
        }
        hosted.last_hour = Some((sample.branch, hour));
    }

    fn stamp_picture(&mut self) {
        let stamp = self.layers_on_screen().zip(self.playhead_map.as_ref().and_then(|side| side.on_screen())).map(|((branch, hour), on)| (branch, hour, on.drawn_epoch));
        self.scene_target.stamp = stamp.map(|(branch, hour, epoch)| {
            let generation = self.hosted.as_mut().and_then(|hosted| {
                let made = hosted.generations.iter().rposition(|&(first, _)| first <= epoch)?;
                hosted.generations.drain(..made);
                hosted.generations.first().map(|&(_, generation)| generation)
            });
            Stamp { branch, hour, generation }
        });
    }

    fn place_picture(&mut self) {
        self.placed = self.scene_target.stamp;
    }

    fn kept_picture(&self) -> Option<egui::TextureId> {
        self.shown_whole.then(|| self.scene_target.kept(self.scene.as_ref().map(Scene::generation))).flatten()
    }

    pub(crate) fn shown(&self) -> Option<(replay_data::BranchId, i32, bool)> {
        let stamp = self.placed?;
        let stale = self.head_sample().is_some_and(|head| {
            stamp.branch != head.branch || stamp.generation != Some(head.generation) || (!head.playing && stamp.hour != head.hour())
        });
        Some((stamp.branch, stamp.hour, stale))
    }

    pub(crate) fn clock_refused(&self) -> Option<&str> {
        self.hosted.as_ref().and_then(|hosted| hosted.refused.as_deref())
    }

    pub(crate) fn layers_refused(&self) -> Option<&str> {
        self.playhead_refused.as_deref()
    }

    pub(crate) fn drive_privately(&mut self) {
        self.private_playhead = true;
    }

    pub(crate) fn head(&self) -> Option<Playhead> {
        self.playhead
    }

    pub(crate) fn playing(&self) -> bool {
        self.playing
    }

    pub(crate) fn take_changes(&mut self) -> Vec<picker::ViewEvent> {
        std::mem::take(&mut self.changes)
    }

    pub(crate) fn choose_aircraft(&mut self, aircraft: Option<String>) {
        let placing = self.camera_mode == CameraMode::Fly
            && aircraft.is_some()
            && aircraft.as_deref() != self.fly_aircraft.choice();
        if aircraft.as_deref() != self.fly_aircraft.choice() {
            self.fly_aircraft_source_failed = false;
        }
        self.fly_aircraft.choose(aircraft);
        if placing {
            self.start_pick = drop::Pick::Choosing;
            self.input.release();
            self.flight = None;
            self.free_cam = None;
            self.last_fly_eye = None;
            self.mode_handover = None;
            self.flying = None;
            self.mode_transition = if self.overlay_style.reduced { None } else { self.last_mode_camera.map(|from| (from, None)) };
        }
    }

    pub(crate) fn poll_fly_aircraft(&mut self, ctx: &egui::Context) -> Option<dashboard_core::protocol::FlyAircraftStatus> {
        let repaint = ctx.clone();
        let selected = self.fly_aircraft.choice();
        let loaded = selected.and_then(|_| {
            let aircraft = &self.document.as_ref()?.content.aircraft;
            let wake = ctx.clone();
            aircraft.warm(move || wake.request_repaint());
            aircraft.try_get()
        });
        if let Some(Err(reason)) = loaded {
            if std::mem::replace(&mut self.fly_aircraft_source_failed, true) {
                return None;
            }
            return Some(dashboard_core::protocol::FlyAircraftStatus {
                aircraft: selected.map(str::to_owned),
                state: dashboard_core::protocol::FlyAircraftState::Refused { reason: reason.to_string() },
            });
        }
        self.fly_aircraft_source_failed = false;
        let assets = loaded.and_then(|result| result.as_ref().ok());
        self.fly_aircraft.poll(assets, move || repaint.request_repaint())
    }

    pub(crate) fn focus_province(&mut self, province: Option<u32>) {
        self.picker.find.focus(province);
    }

    pub(crate) fn flush_pending_submit(&mut self) {
        if let Some(scene) = self.scene.as_mut() {
            scene.flush_pending_submit();
        }
    }

    pub(crate) fn focus_battle(&mut self, battle: Option<find_view::Battle>) {
        self.picker.find.focus_battle(battle);
    }

    pub(crate) fn set_diagnostics(&mut self, shown: bool) {
        self.diagnostics = shown;
    }

    fn diagnostics_shown(&self) -> bool {
        self.diagnostics
    }

    pub(crate) fn configure(&mut self, options: &dashboard_core::protocol::MapOptions) {
        self.host_perspective(options);
        self.apply_host_options(options);
    }

    pub(crate) fn restyle(
        &mut self,
        tokens: &scene_style::Tokens,
        styles: &scene_style::FamilyStyles,
        reduced: bool,
    ) {
        self.overlay_style = hud::OverlayStyle::from_theme(tokens, styles, reduced);
        self.status_look = Some(Box::new((tokens.clone(), *styles)));
    }

    fn side_opened(&mut self, side: viewer_playback::side::SideThread) {
        self.playhead_map = Some(side);
        if let Some(hosted) = &mut self.hosted {
            let epoch = self.playhead_map.as_ref().map(|side| side.clock().epoch());
            hosted.reader = hosted.opening.filter(|_| self.private_playhead);
            hosted.generations = hosted.reader.zip(epoch).map(|(generation, epoch)| (epoch, generation)).into_iter().collect();
            self.give_reader();
        } else if let Some(clock) = self.playhead {
            self.give_anchor(clock.hour, self.playing, self.speed);
        }
    }

    fn saves_a_frame(&self) -> bool {
        self.capture.as_ref().is_some_and(|capture| !capture.paced) || self.options.window_dump
    }

    fn settles_windows(&self) -> bool {
        self.saves_a_frame() && !self.dashboard_map
    }

    fn saved_combat(&mut self, picture: bool, left_out: Option<&str>) -> Result<bool, String> {
        if let Some(why) = &self.combat_rows.selector_refused {
            return Err(why.clone());
        }
        if let Some(selector) = self.combat_rows.pending {
            self.combat_rows.selector_waits += u32::from(picture);
            if self.combat_rows.selector_waits > SETTLES {
                return Err(format!("{selector:?}, named at load, was not looked up: its rows of LandCombats, NavalCombats and NavalResults did not come in {SETTLES} frames of the picture"));
            }
            return Ok(false);
        }
        let named = self.options.combat.is_some();
        if self.combat.loading_art() || self.combat.loading_title() { return Ok(false); }
        if self.combat.selection.is_some() && self.combat.is_loading() {
            return match live_of(&self.playhead_map).and_then(|side| side.products().combat_whole.clone()) {
                Some(Err(why)) => Err(format!("its read was not made: {why}")),
                Some(Ok(())) => Err("its read was made but is not of the hour on screen".into()),
                None => Ok(false),
            };
        }
        match (self.combat.not_shown(), left_out) {
            (Some(why), _) if named => Err(why),
            (None, Some(why)) if named => Err(format!("{:?}: {why}", self.combat.selection)),
            _ => Ok(true),
        }
    }

    fn hold_saved_frame(&mut self, hour: replay_data::Hour, stale: Option<bool>, waiting: Option<String>, ctx: &egui::Context) -> Result<(), String> {
        self.hold_saved_frame_within(hour, stale, waiting, HELD_GIVEN_UP, ctx)
    }

    fn hold_saved_frame_within(&mut self, hour: replay_data::Hour, stale: Option<bool>, waiting: Option<String>, given_up: Duration, ctx: &egui::Context) -> Result<(), String> {
        let Some(capture) = self.capture.as_mut().filter(|capture| !capture.paced) else { return Ok(()) };
        let due = capture.remaining <= 1;
        let held = stale != Some(false) || waiting.is_some();
        if held {
            capture.remaining = capture.remaining.max(1);
        }
        if !(held && due) {
            self.held_since = None;
        } else {
            let what = || {
                waiting.clone().unwrap_or_else(|| match stale {
                    None => "no overlay was laid out for it".to_owned(),
                    _ => "its overlay was older than its art".to_owned(),
                })
            };
            if !self.held_within(hour, given_up, what, ctx)? {
                return Ok(());
            }
        }
        if stale != Some(true) {
            self.overlay_art_retries = 0;
            return Ok(());
        }
        if !due {
            return Ok(());
        }
        self.overlay_art_retries += 1;
        if self.overlay_art_retries > SETTLES {
            let why = format!("A saved frame draws the art of its own hour: art still arrived after the picture of hour {hour} was drawn, {SETTLES} frames running");
            return self.refused_frame(why, ctx);
        }
        self.overlay_fraction = None;
        self.overlay_explicit_redraw = true;
        self.overlay_art_moved = true;
        Ok(())
    }

    fn held_within(&mut self, hour: replay_data::Hour, given_up: Duration, what: impl FnOnce() -> String, ctx: &egui::Context) -> Result<bool, String> {
        if self.held_since.get_or_insert_with(Instant::now).elapsed() < given_up {
            return Ok(true);
        }
        let why = format!("A saved frame draws its own hour whole: hour {hour} was still held after {} s, {}", given_up.as_secs(), what());
        self.refused_frame(why, ctx).map(|()| false)
    }

    fn wait_to_draw(&mut self, hour: replay_data::Hour, what: impl FnOnce() -> String, ctx: &egui::Context) -> Result<(), String> {
        self.wait_to_draw_within(hour, what, HELD_GIVEN_UP, ctx)
    }

    fn wait_to_draw_within(&mut self, hour: replay_data::Hour, what: impl FnOnce() -> String, given_up: Duration, ctx: &egui::Context) -> Result<(), String> {
        if !self.capture.as_ref().is_some_and(|capture| !capture.paced) {
            return Ok(());
        }
        self.held_within(hour, given_up, what, ctx).map(drop)
    }

    fn install_overlay(&mut self, made: viewer_playback::overlay::Made, gaps: &[replay_frame::branches::Gap]) {
        let viewer_playback::overlay::Made {
            generation,
            hour,
            branch,
            mut prepared,
            tables,
            rows,
            placed_at,
            placed_pixels,
            placed_ui_scale,
            on: _,
            published,
            draws,
            view,
            left,
            lay_ins,
            moved,
            ..
        } = made;
        let current_epoch = self
            .counter_view
            .presentation
            .movement()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .continuity();
        let current_generation = live_of(&self.playhead_map)
            .and_then(|side| side.products().overlay_generation);
        let matches_continuity = self.presented.seek.is_none()
            && self.presented.last.as_ref().is_none_or(|(shown_branch, shown_hour, shown_viewing)| {
                overlay_matches_continuity(
                    (generation, rows.branch, rows.hour, tables.ours()),
                    (*shown_branch, *shown_hour, shown_viewing.as_deref()),
                    current_generation,
                    gaps,
                )
            });
        prepared.set_motion_continuity(if matches_continuity {
            current_epoch
        } else {
            current_epoch.saturating_sub(1)
        });
        self.overlay_generation = Some(generation);
        self.overlay_moved = moved;
        if let Some(old) = self.prepared_overlay.as_mut()
            && self.overlay_view.as_ref() == Some(&view)
        {
            prepared.carry_plates(old);
        }
        prepared.set_counter_view(self.counter_view.clone());
        let retired = (self.prepared_overlay.replace(prepared), self.overlay_tables.replace(tables), self.overlay_frame.replace(rows));
        self.retire(retired);
        self.overlay_routes_pending = true;
        self.overlay_left = left;
        self.overlay_lay_ins = Some(lay_ins);
        self.overlay_layered = Some((published, draws));
        self.overlay_view = Some(view);
        self.overlay_shown = Some((branch, hour));
        self.overlay_placed = Some(placed_at);
        self.overlay_placed_view = Some((placed_pixels, placed_ui_scale.to_bits()));
        self.overlay_fraction = None;
        self.overlay_unpainted = true;
        self.overlay_installed += 1;
        viewer_runtime::redraws::note("made.laid", 1);
    }

    fn withhold_overlay(&mut self, why: &str) {
        self.drop_overlay_drawn();
        self.overlay_unpainted = true;
        self.overlay_fraction = None;
        self.overlay_explicit_redraw = true;
        self.overlay_drawn_fraction = None;
        self.overlay_painted_at = None;
        self.overlay_paced_skips = 0;
        self.overlay_loading
            .push(format!("the overlay is withheld: {why}"));
    }

    #[expect(clippy::too_many_arguments, reason = "the frame's camera and what the placing reads")]
    fn place_overlay(
        &mut self,
        now: &crate::document::Hour<'_>,
        camera: Camera,
        pixels: [u32; 2],
        ui_scale: f32,
        tables: &crate::document::OverlayTables,
        rows: &Arc<replay_frame::frame::DecodedFrame>,
        left: viewer_layers_political::left_to_layers::LeftToLayers,
    ) -> OverlayPlaced {
        if self.overlay_placed == Some(camera)
            && self.overlay_placed_view == Some((pixels, ui_scale.to_bits()))
        {
            return OverlayPlaced::Unchanged;
        }
        let Some(prepared) = self.prepared_overlay.as_mut() else {
            return OverlayPlaced::Unchanged;
        };
        let read = crate::document::OverlayRows::at_head(Some(Arc::clone(rows))).leaving(left);
        match prepared.project(
            now,
            camera,
            pixels,
            ui_scale,
            tables,
            &self.counter_view,
            &read,
            self.overlay_lay_ins.as_deref(),
        ) {
            Ok(()) => {
                viewer_runtime::redraws::note("made.placed", 1);
                self.overlay_placed = Some(camera);
                self.overlay_placed_view = Some((pixels, ui_scale.to_bits()));
                self.overlay_fraction = None;
                self.overlay_explicit_redraw = true;
                self.overlay_shifts.clear();
                OverlayPlaced::Placed
            }
            Err(error) => {
                let why = error.to_string();
                self.withhold_overlay(&why);
                OverlayPlaced::Failed(why)
            }
        }
    }

    fn place_painting(
        &mut self,
        camera: Camera,
        pixels: [u32; 2],
        ui_scale: f32,
        at: viewer_gpu::icon_tracks::Head,
    ) -> Result<PaintingPlaced, String> {
        let Some(placed) = self.overlay_placed else {
            return Ok(PaintingPlaced::Placed);
        };
        if self.overlay_placed_view != Some((pixels, ui_scale.to_bits())) {
            return Ok(PaintingPlaced::Refused(
                viewer_native_gui::anchored::Refused::NotAMove,
            ));
        }
        if placed == camera
            && (camera.free().is_some() || !self.overlay.as_ref().is_some_and(Batch::moves))
        {
            return Ok(PaintingPlaced::Placed);
        }
        let extent = viewer_native_gui::gui_resources::viewport(pixels, ui_scale);
        let _span = viewer_runtime::profiling::span("overlay_painting_placed");
        let batch = self.overlay.as_mut().expect("the batch this frame painted");
        let moved = match self
            .overlay_shifts
            .move_to(batch, &placed, &camera, pixels, extent, at, check_anchor())
        {
            Ok(moved) => moved,
            Err(why) => {
                viewer_runtime::redraws::note("made.not_moved", 1);
                if viewer_runtime::view_record::on() {
                    viewer_runtime::view_record::add("overlay", why.why(), 1);
                }
                return Ok(PaintingPlaced::Refused(why));
            }
        };
        viewer_runtime::redraws::note("made.painting_placed", 1);
        viewer_runtime::redraws::note("moved.movers", moved.movers as u64);
        viewer_runtime::view_record::add("overlay", "movers_placed", moved.movers as u64);
        viewer_runtime::view_record::add("overlay", "quads_moved", moved.quads as u64);
        for (name, value) in moved.named() {
            viewer_runtime::view_record::add("overlay", name, value);
        }
        self.hits_stamp += 1;
        if !self.overlay_shifts.found().is_empty() {
            return Err(format!(
                "the overlay's painting does not stand where this frame's camera and head put its anchors: {}",
                self.overlay_shifts.found().join("; ")
            ));
        }
        Ok(PaintingPlaced::Placed)
    }

    #[expect(clippy::too_many_arguments, reason = "the frame's camera, view, head, clock state and repaint hook")]
    fn finish_painting(
        &mut self,
        camera: Camera,
        pixels: [u32; 2],
        ui_scale: f32,
        at: viewer_gpu::icon_tracks::Head,
        hour_fraction: f32,
        clock_unavailable: bool,
        relayout_and_repaint: impl FnOnce(&mut Self) -> Result<bool, String>,
    ) -> Result<Option<viewer_native_gui::anchored::Refused>, String> {
        self.overlay_shifts.clear();
        let outcome = match self.place_painting(camera, pixels, ui_scale, at)? {
            PaintingPlaced::Placed => PaintingPlaced::Placed,
            PaintingPlaced::Refused(why) => {
                let needs_relayout = self.overlay_placed != Some(camera)
                    || self.overlay_placed_view != Some((pixels, ui_scale.to_bits()));
                if needs_relayout && relayout_and_repaint(self)? {
                    self.overlay_shifts.clear();
                    self.place_painting(camera, pixels, ui_scale, at)?
                } else {
                    PaintingPlaced::Refused(why)
                }
            }
        };
        match outcome {
            PaintingPlaced::Placed => {
                if viewer_runtime::profiling::counting()
                    && let Some(batch) = self.overlay.as_ref()
                {
                    self.overlay_counted.painted(batch).record();
                }
                self.overlay_unpainted = false;
                self.overlay_clock_unavailable = clock_unavailable;
                self.overlay_fraction = Some(hour_fraction);
                self.overlay_drawn_fraction = Some(hour_fraction);
                self.overlay_painted_at = Some(at);
                Ok(None)
            }
            PaintingPlaced::Refused(why) => {
                self.withhold_overlay(why.why());
                Ok(Some(why))
            }
        }
    }

    fn saved_overlay_camera_waiting(
        &self,
        interface: bool,
        camera: Camera,
        pixels: [u32; 2],
        ui_scale: f32,
    ) -> Option<String> {
        if !interface {
            return None;
        }
        if self.overlay_placed != Some(camera)
            || self.overlay_placed_view != Some((pixels, ui_scale.to_bits()))
        {
            return Some("its overlay was not laid out for this frame's camera".to_owned());
        }
        if self.overlay_unpainted || self.overlay.is_none() {
            return Some("its overlay was withheld or not painted for this frame's camera".to_owned());
        }
        None
    }

    fn move_overlay(
        &mut self,
        camera: Camera,
        pixels: [u32; 2],
        ui_scale: f32,
        at: viewer_gpu::icon_tracks::Head,
        allow_zoom: bool,
    ) -> Result<bool, String> {
        let moved = self.overlay_camera_before.is_some_and(|before| before != camera);
        self.overlay_camera_before = Some(camera);
        let advanced = self.overlay_head_before.is_some_and(|before| before != at)
            && self.overlay.as_ref().is_some_and(Batch::moves);
        self.overlay_head_before = Some(at);
        let (Some(placed), true) = (self.overlay_placed, moved || advanced) else {
            return Ok(false);
        };
        if self.overlay_unpainted {
            viewer_runtime::redraws::note("made.not_moved", 1);
            if viewer_runtime::view_record::on() {
                viewer_runtime::view_record::add("overlay", "the batch is the painting before the overlay installed", 1);
            }
            return Ok(false);
        }
        if (placed == camera && !advanced && self.overlay_shifts.is_empty())
            || self.overlay_placed_view != Some((pixels, ui_scale.to_bits()))
            || self.overlay_drawn_fraction.is_none()
        {
            return Ok(false);
        }
        let Some(batch) = self.overlay.as_mut() else {
            return Ok(false);
        };
        let extent = viewer_native_gui::gui_resources::viewport(pixels, ui_scale);
        let _span = viewer_runtime::profiling::span("overlay_move");
        let shift_result = if allow_zoom {
            self.overlay_shifts
                .move_to_zoom(batch, &placed, &camera, pixels, extent, at, check_anchor())
        } else {
            self.overlay_shifts
                .move_to(batch, &placed, &camera, pixels, extent, at, check_anchor())
        };
        match shift_result {
            Ok(moved) => {
                viewer_runtime::redraws::note("made.moved", 1);
                viewer_runtime::redraws::note("moved.movers", moved.movers as u64);
                viewer_runtime::redraws::note("moved.pictures", u64::from(moved.quads > 0));
                viewer_runtime::view_record::add("overlay", "movers_placed", moved.movers as u64);
                viewer_runtime::view_record::add("overlay", "movers_still", moved.movers_still as u64);
                for (name, value) in moved.named() {
                    viewer_runtime::view_record::add("overlay", name, value);
                }
                viewer_runtime::view_record::set("overlay", "step_max", moved.step_max.unsigned_abs().into());
                viewer_runtime::view_record::add("overlay", "anchors_moved", moved.anchors_moved as u64);
                viewer_runtime::view_record::add("overlay", "quads_moved", moved.quads as u64);
                viewer_runtime::view_record::set("overlay", "anchors", moved.anchors as u64);
                self.hits_stamp += 1;
                self.overlay_moved_seq = self.overlay_moved_seq.wrapping_add(1);
                if !self.overlay_shifts.found().is_empty() {
                    return Err(format!(
                        "the overlay's windows do not stand where this frame's camera puts their anchors: {}",
                        self.overlay_shifts.found().join("; ")
                    ));
                }
                Ok(true)
            }
            Err(why) => {
                viewer_runtime::redraws::note("made.not_moved", 1);
                if viewer_runtime::view_record::on() {
                    viewer_runtime::view_record::add("overlay", why.why(), 1);
                }
                Ok(false)
            }
        }
    }

    fn replace_document(&mut self, document: Option<Document>) -> Option<Document> {
        self.retire_combat_inputs();
        self.extents.clear();
        std::mem::replace(&mut self.document, document)
    }

    fn retire_combat_inputs(&mut self) {
        self.combat_inputs = None;
        let inputs = self.combat.take_inputs();
        self.retire(inputs);
    }

    fn retire<T: Send + 'static>(&self, value: T) {
        match &self.dropper {
            Some(dropper) => dropper.drop_later(value),
            None => drop(value),
        }
    }

    fn forget_overlay_builds(&mut self) {
        self.forget_overlay();
        self.frame_head.forget();
    }

    fn forget_overlay(&mut self) {
        let retired = (self.overlay_tables.take(), self.overlay_frame.take(), self.prepared_overlay.take());
        self.retire(retired);
        self.overlay_hour = None;
        self.overlay_shifts.clear();
        self.overlay_placed_view = None;
        (self.overlay_shown, self.overlay_view, self.overlay_hour, self.overlay_drawn_fraction, self.overlay_lookups) = (None, None, None, None, None);
        self.overlay_painted_at = None;
        self.overlay_paced_skips = 0;
        self.overlay_generation = None;
        self.overlay_clock_unavailable = false;
        self.overlay_paced_skips = 0;
        self.overlay_layered = None;
        self.overlay_loading.clear();
        self.overlay_missed.clear();
    }

    fn drop_overlay_drawn(&mut self) -> bool {
        if self.overlay.take().is_none() && self.free_overlay.quads.is_empty() {
            return false;
        }
        self.free_overlay = Batch::default();
        self.overlay_written += 1;
        self.overlay_clock_unavailable = false;
        self.overlay_paced_skips = 0;
        self.overlay_shifts.clear();
        self.counter_report = Arc::default();
        self.overlay_hits = Default::default();
        self.hits_stamp += 1;
        true
    }

    fn shown_mode(&self) -> &viewer_map_modes::map_mode::MapMode {
        self.live_map().and_then(|side| side.mode_on_screen()).unwrap_or(&self.map_mode)
    }

    fn take_frame_head(&mut self) -> Option<viewer_gpu::icon_tracks::Head> {
        let clock = self.playhead?;
        let saved = self.options.window_dump || self.capture.as_ref().is_some_and(|capture| !capture.paced);
        let published = self.overlay_shown.map(|(_, hour)| hour);
        let clock = f64::from(clock.hour) + clock.fraction;
        let head = self.frame_head.take(viewer_native_gui::frame_head::Frame {
            clock,
            published,
            speed: self.speed,
            moving: self.playing && self.speed > 0.0 && !saved,
        });
        if viewer_runtime::view_record::on() {
            use viewer_runtime::view_record::{add, set};
            let at = f64::from(head.hour) + f64::from(head.fraction);
            add("head", "frames", 1);
            set("head", "behind_the_clock_milli_hours", ((clock - at) * 1e3) as u64);
            if let Some(published) = published {
                let above = f64::from(published) - at;
                add("head", "past_the_newest_published_hour", u64::from(above < 0.0));
                set("head", "the_newest_published_hour_above_milli", (above.max(0.0) * 1e3) as u64);
            }
        }
        Some(head)
    }

    fn picture_ready(&self) -> bool {
        let drawn = self.playhead_map.as_ref().and_then(|side| side.on_screen()?.drawn);
        crate::playhead_host::whole_picture_drawn(true, drawn, ..)
    }

    fn kept_map_texture(&self, generation: Option<u64>) -> Option<egui::TextureId> {
        let texture = self.scene_target.kept(generation)?;
        if self.dashboard_map {
            return Some(texture);
        }
        let request = self.scene_target.request.as_ref()?;
        let side = self.live_map()?;
        let view = self.layer_view();
        (self.playhead.is_some_and(|head| head.branch == request.branch)
            && request.epoch == side.clock().epoch()
            && request.country == side.products().ours
            && side.same_buildings_request(&request.view, &view)
            && (!side.has_lagging_scripts() || (side.scripts_view_matches(&view)
                && request.scripts_schema.as_ref() == side.scripts_schema()
                && viewer_layers_political::scripts::Scripts::same_request(&request.view, &view))))
            .then_some(texture)
    }

    fn remember_map_request(&mut self) {
        if self.dashboard_map {
            return;
        }
        let source = live_of(&self.playhead_map).and_then(|side| Some((side, side.branch()?, side.drawn_epoch()?)));
        let Some((side, branch, epoch)) = source else {
            self.scene_target.request = None;
            return;
        };
        let view = side.view();
        let scripts_schema = side.scripts_schema();
        let country = self.overlay_tables.as_ref().map(|tables| tables.ours()).or(side.products().ours);
        if self.scene_target.request.as_ref().is_none_or(|held| {
            held.branch != branch || held.epoch != epoch || held.country != country || !side.same_buildings_request(&held.view, view)
                || held.scripts_schema.as_ref() != scripts_schema || !viewer_layers_political::scripts::Scripts::same_request(&held.view, view)
        }) {
            self.scene_target.request = Some(DrawnMapRequest { branch, epoch, country, scripts_schema: scripts_schema.cloned(), view: view.clone() });
        }
    }

    fn orders_owed(&self) -> bool {
        !self.dashboard_map && !self.playing && !self.scrubbing && self.playhead.is_some_and(|head| {
            self.live_map().is_some_and(|side| side.names().contains(&"orders")
                && !(self.orders_view_matches(side.view()) && side.on_screen().is_some_and(|on| {
                    !on.composing && on.drawn == Some(head.hour) && on.lagging_layers_at == Some(head.hour)
                })))
        })
    }

    fn buildings_owed(&self) -> bool {
        (!(self.playing || self.scrubbing || self.zoom_moving) || self.saves_a_frame()) && self.playhead.is_some_and(|head| {
            self.live_map().is_some_and(|side| side.has_lagging_buildings()
                && !(side.buildings_view_matches(&self.layer_view()) && side.on_screen().is_some_and(|on| {
                    !on.composing && on.drawn == Some(head.hour) && on.lagging_layers_at == Some(head.hour)
                })))
        })
    }

    fn camera_can_present_base(&self) -> bool {
        if self.dashboard_map || self.capture.is_some() || self.saves_a_frame() || self.for_export()
            || !self.shown_whole || self.scrubbing || self.seek_owed
        {
            return false;
        }
        let (Some(head), Some(side)) = (self.playhead, self.live_map()) else {
            return false;
        };
        let epoch = side.clock().epoch();
        let moving = self.camera_mode != CameraMode::Map || self.mode_transition.is_some()
            || self.camera_layers_return == Some((head.branch, head.hour, epoch));
        moving
            && side.branch() == Some(head.branch)
            && side.mode_on_screen() == Some(&self.map_mode)
            && side.view().perspective == self.perspective
            && side.view().fog == self.perspective.fog
            && side.on_screen().is_some_and(|on| {
                !on.composing && on.drawn == Some(head.hour) && on.drawn_epoch == epoch && on.epoch == epoch
            })
    }

    fn scripts_owed(&self) -> bool {
        self.playhead.is_some_and(|head| self.live_map().is_some_and(|side| {
            side.has_campaign_scripts() && (!(self.playing || self.scrubbing) || self.saves_a_frame() || side.scripts_still())
                && !self.scripts_picture_matches(side, head.hour)
        }))
    }

    fn scripts_picture_matches(&self, side: &viewer_playback::side::SideThread, hour: replay_data::Hour) -> bool {
        !side.has_campaign_scripts() || side.scripts_view_matches(&self.layer_view()) && side.scripts_exact_at(hour)
            && side.on_screen().is_some_and(|on| !on.composing && on.drawn == Some(hour))
            && side.scripts_overlay_matches(self.overlay_tables.as_deref())
    }

    fn uses_map_seed(&self) -> bool {
        self.dashboard_map
            && self.capture.is_none()
            && !self.options.window_dump
    }

    fn begin_map_frame(&mut self) {
        self.drew_frame = false;
        if let Some(side) = &mut self.playhead_map {
            side.begin_frame(self.shown_whole);
        }
    }

    fn complete_first_picture(&mut self, playback: &mut viewer_playback::playback::Playback) {
        if self.shown_whole || !self.playhead.is_some_and(|head| self.picture_whole(head, self.playing)) {
            return;
        }
        self.shown_whole = true;
        self.opening_hour = None;
        if let Some(side) = &self.playhead_map {
            side.first_picture_shown();
        }
        if self.uses_map_seed() && let Some(frame) = playback.release_bootstrap_frame() {
            self.retire(frame);
        }
    }

    fn finish_first_picture(&mut self, playback: &mut viewer_playback::playback::Playback, art_busy: bool, overlay_fresh: bool) -> bool {
        let loaded = self.load_complete(art_busy, overlay_fresh);
        if self.dashboard_map || self.tile_map || loaded {
            self.complete_first_picture(playback);
        }
        loaded && (self.dashboard_map || self.shown_whole)
    }

    fn presentation_ready(&self, target: Playhead, playing: bool) -> bool {
        self.rendered.is_some_and(|rendered| rendered.branch == target.branch)
            && self.picture_whole(target, playing)
    }

    fn picture_whole(&self, target: Playhead, playing: bool) -> bool {
        self.playhead_map.as_ref().is_some_and(|side| {
            (self.dashboard_map || self.tile_map || !playing || side.answers_picture()) && side.mode_on_screen() == Some(&self.map_mode)
                && (!side.has_lagging_buildings() || side.buildings_view_matches(&self.layer_view()))
                && (playing || self.scripts_picture_matches(side, target.hour))
                && side.on_screen().is_some_and(|on| {
                    if !side.products().overlay_coming() {
                        return on.layers_show_at(target.hour, playing);
                    }
                    self.overlay_view.as_ref().is_some_and(|view| view.matches_mode(&self.map_mode))
                        && (self.dashboard_map || self.tile_map || playing || self.overlay_generation == side.products().overlay_generation)
                        && whole_picture(&on, self.overlay_hour(), target.hour, playing)
                })
        })
    }

    fn load_complete(&self, art_busy: bool, overlay_fresh: bool) -> bool {
        !art_busy && overlay_fresh && self.playhead.is_some_and(|head| self.picture_whole(head, self.playing))
    }

    pub(crate) fn overlay_hour(&self) -> Option<replay_data::Hour> {
        self.overlay_hour.filter(|_| self.overlay_missed.is_empty())
    }

    pub(crate) fn pane_cut(&self) -> Option<&str> {
        self.pane_cut.as_deref()
    }

    pub(crate) fn map_loading(&self) -> bool {
        !self.shown_whole || self.live_map().and_then(|side| side.on_screen()).is_some_and(|on| on.loading())
    }

    pub(crate) fn loading_parts(&self) -> Vec<&'static str> {
        let furthest = self.live_map().and_then(|side| side.on_screen()).filter(|on| on.loading()).and_then(|on| on.furthest);
        let pending = self.scene.iter().flat_map(|scene| scene.pending_parts()).map(|part| part.name());
        furthest.into_iter().chain(pending).collect()
    }

    pub(crate) fn place_camera(&mut self, placement: Placement) {
        if self.camera != Some(placement) || !self.camera_manual {
            self.camera = Some(placement);
            self.camera_manual = true;
        }
    }

    pub(crate) fn follow_provinces(&self) -> Option<Result<video_export::follow::Provinces, String>> {
        use content_reader_map::adjacencies::{IMPASSABLE, SEA_CROSSING};
        use video_export::follow::{Bounds, Link, Provinces};
        let document = self.document.as_ref()?;
        let (graph, geometry) = match document.icons.raids.mission_topology() {
            Ok(topology) => topology,
            Err(why) => return Some(Err(format!("The map's province links are unavailable: {why}"))),
        };
        let height = geometry.height as f32;
        let flipped = geometry.centroids.iter().find_map(|(&id, &[_, y])| {
            let world = document.province_geometry.centroid(id)?;
            Some((world[1] - y as f32).abs() > (world[1] - (height - y as f32)).abs())
        });
        let Some(flipped) = flipped else { return Some(Err("The map's province positions are unavailable".to_owned())) };
        let z = |y: i32| if flipped { height - y as f32 } else { y as f32 };
        let bounds = geometry
            .bounds
            .iter()
            .filter(|(id, _)| geometry.land.contains(id))
            .map(|(&id, &[x, y, width, rows])| (id, Bounds { min: [x as f32, z(y).min(z(y + rows))], max: [(x + width) as f32, z(y).max(z(y + rows))] }))
            .collect();
        let links = graph
            .edges
            .iter()
            .filter(|(id, _)| geometry.land.contains(id))
            .map(|(&from, edges)| {
                let linked = edges
                    .iter()
                    .filter(|(to, _)| geometry.land.contains(to))
                    .filter_map(|&(to, _)| match graph.crossing(from, to).map(|crossing| crossing.kind) {
                        Some(IMPASSABLE) => None,
                        Some(SEA_CROSSING) => Some((to, Link::Strait)),
                        _ => Some((to, Link::Land)),
                    })
                    .collect();
                (from, linked)
            })
            .collect();
        Some(Ok(Provinces { links, bounds }))
    }

    fn defines_with_scale(&self, document: &Document, projection_scale: Option<f32>) -> viewer_gpu::camera::MapDefines {
        let mut defines = document.map_defines;
        if let Some(scale) = projection_scale {
            defines.projection = viewer_gpu::camera::Projection::FixedScale(scale);
        } else if let Some(projection) = self.export_projection {
            defines.projection = projection;
        }
        defines
    }

    pub(crate) fn fit_ground(&self, bounds: [f32; 4], viewport: [u32; 2], margin: f32) -> Option<Placement> {
        let document = self.document.as_ref()?;
        let map = viewer_gpu::camera::MapSize::of(&document.map);
        let defines = self.defines_with_scale(document, None);
        let pad = |low: f32, high: f32| ((high - low) * margin).max(8.0);
        let (pad_x, pad_z) = (pad(bounds[0], bounds[2]), pad(bounds[1], bounds[3]));
        let wanted = [bounds[0] - pad_x, bounds[1] - pad_z, bounds[2] + pad_x, bounds[3] + pad_z];
        let center = [(wanted[0] + wanted[2]) * 0.5, (wanted[1] + wanted[3]) * 0.5];
        let covers = |height: f32| {
            Placement::map(center, height).on(map, defines).visible_ground(viewport, 0.0).is_some_and(|seen| seen[0] <= wanted[0] && seen[1] <= wanted[1] && seen[2] >= wanted[2] && seen[3] >= wanted[3])
        };
        let [mut low, mut high] = defines.heights;
        if !covers(high) {
            return Some(Placement::map(center, high));
        }
        for _ in 0..40 {
            let middle = 0.5 * (low + high);
            if covers(middle) { high = middle } else { low = middle }
        }
        Some(Placement::map(center, high))
    }

    pub(crate) fn reframed(&self, from: Placement, frame: [u32; 2], drag: Option<([f32; 2], [f32; 2])>, notches: i32, at: [f32; 2], projection_scale: Option<f32>) -> Option<Placement> {
        let document = self.document.as_ref()?;
        let map = viewer_gpu::camera::MapSize::of(&document.map);
        let defines = self.defines_with_scale(document, projection_scale);
        let mut camera = Placement::map(from.center, from.height).on(map, defines);
        if let Some((start, end)) = drag {
            camera.pan(start, end, frame);
        }
        if notches != 0 {
            let texels = document.assets.heightmap_texels();
            let fits = texels.len() as u64 == u64::from(document.map.width) * u64::from(document.map.height);
            let floor = |x: f32, z: f32| if fits { terrain_height(&document.map, texels, [x, z]) } else { 0.0 };
            let ground = motion_ground_point(&camera, at, frame, &document.map, texels).ok().flatten();
            let steps: Vec<i32> = std::iter::repeat_n(notches.signum(), notches.unsigned_abs() as usize).collect();
            let mut motion = Motion::default();
            motion.wheel(&camera, &document.camera_law, 1.0 / 60.0, &steps, ground, &floor);
            if let Some(target) = motion.target() {
                (camera.center, camera.height) = (target.center, target.height);
            }
        }
        let [low, high] = defines.heights;
        camera.height = camera.height.clamp(low, high);
        camera.clamp_center(frame);
        Some(camera.placement())
    }

    pub(crate) fn crop_camera(&self, reference: Placement, view: [u32; 2], crop: crate::video_export::CropRect, projection_scale: Option<f32>) -> Option<Placement> {
        let document = self.document.as_ref()?;
        let camera = reference.on(viewer_gpu::camera::MapSize::of(&document.map), self.defines_with_scale(document, projection_scale));
        Some(crate::video_export::cropped_placement(&camera, view, crop))
    }

    pub(crate) fn camera_crop(&self, reference: Placement, view: [u32; 2], framing: Placement, output: [u32; 2], projection_scale: Option<f32>) -> Option<crate::video_export::CropRect> {
        let document = self.document.as_ref()?;
        let camera = reference.on(viewer_gpu::camera::MapSize::of(&document.map), self.defines_with_scale(document, projection_scale));
        let [sx, sy] = camera.project([framing.center[0], 0.0, framing.center[1]], view)?;
        let height = framing.height / reference.height.max(f32::MIN_POSITIVE);
        let aspect = (output[0].max(1) as f32 / output[1].max(1) as f32) * (view[1].max(1) as f32 / view[0].max(1) as f32);
        let width = height * aspect;
        let (cx, cy) = (sx / view[0].max(1) as f32, sy / view[1].max(1) as f32);
        Some(crate::video_export::CropRect { x: cx - width * 0.5, y: cy - height * 0.5, width, height })
    }

    pub(crate) fn camera_limits(&self) -> Option<[f32; 2]> {
        self.document.as_ref().map(|document| document.map_defines.heights)
    }

    pub(crate) fn set_interface_scale(&mut self, scale: Option<f32>) -> bool {
        let next = scale.map_or(Setting::MatchGame, Setting::Manual);
        if self.ui_scale == next {
            return false;
        }
        self.ui_scale = next;
        true
    }

    pub(crate) fn export_line(&self, branch: replay_data::BranchId) -> Option<(recording::Revision, Option<recording::LineId>)> {
        let document = self.document.as_ref()?;
        let on = document.playback.recording();
        Some((on.reader().revision(), on.line(branch).map(|line| line.id)))
    }

    pub(crate) fn export_check(&mut self, ask: crate::playhead_host::fixed_turn::ExportAsk) -> Option<crate::playhead_host::fixed_turn::Exported> {
        let side = self.playhead_map.as_mut().filter(|side| side.failure().is_none())?;
        Some(side.export_check(ask))
    }

    pub(crate) fn export_side(&mut self, ask: crate::playhead_host::fixed_turn::ExportAsk) -> Option<crate::playhead_host::fixed_turn::Exported> {
        let side = self.playhead_map.as_mut().filter(|side| side.failure().is_none())?;
        Some(side.export(ask))
    }

    pub(crate) fn export_painted(&self, branch: replay_data::BranchId, hour: i32, generation: u64, fraction: f64) -> bool {
        let target = Playhead { branch, hour, fraction };
        let overlay_coming = self.live_map().is_some_and(|side| side.products().overlay_coming());
        !self.map_loading()
            && self.placed == Some(Stamp { branch, hour, generation: Some(generation) })
            && self.scene.as_ref().is_some_and(|scene| scene.pending_parts().next().is_none())
            && self.export_shows(branch, hour, fraction, overlay_coming)
            && !self.playing
            && !self.map_loading()
            && self.picture_whole(target, false)
    }

    pub(crate) fn export_painted_diag(&self, branch: replay_data::BranchId, hour: i32, generation: u64, fraction: f64) -> String {
        let target = Playhead { branch, hour, fraction };
        let overlay_coming = self.live_map().is_some_and(|side| side.products().overlay_coming());
        let pending: Vec<_> = self.scene.iter().flat_map(|s| s.pending_parts()).map(|p| p.name()).collect();
        format!(
            "loading={} placed={:?} want={:?} pending={:?} shows={} rendered={:?} overlay_at={:?} coming={} playing={} whole={} ov_h={:?} missed={}",
            self.map_loading(),
            self.placed,
            Stamp { branch, hour, generation: Some(generation) },
            pending,
            self.export_shows(branch, hour, fraction, overlay_coming),
            self.rendered,
            self.overlay_painted_at,
            overlay_coming,
            self.playing,
            self.picture_whole(target, false),
            self.overlay_hour,
            self.overlay_missed.len(),
        )
    }

    fn export_shows(&self, branch: replay_data::BranchId, hour: i32, fraction: f64, overlay_coming: bool) -> bool {
        let shown = viewer_gpu::icon_tracks::Head { hour, fraction: fraction as f32 };
        let target = Playhead { branch, hour, fraction: f64::from(shown.fraction) };
        let overlay = !overlay_coming || self.overlay_painted_at == Some(shown);
        self.rendered.is_some_and(|rendered| rendered == target) && overlay
    }

    fn live_map(&self) -> Option<&viewer_playback::side::SideThread> {
        self.playhead_map.as_ref().filter(|side| side.failure().is_none())
    }

    fn hour_on_screen(&self, document: &Document) -> (replay_data::BranchId, i32) {
        self.layers_on_screen().unwrap_or_else(|| {
            self.playhead.map_or_else(|| (document.playback.branch(), document.playback.hour()), |clock| (clock.branch, clock.hour))
        })
    }

    fn layers_on_screen(&self) -> Option<(replay_data::BranchId, i32)> {
        let side = self.playhead_map.as_ref()?;
        Some((side.branch().or(self.playhead.map(|clock| clock.branch))?, side.on_screen()?.drawn?))
    }

    fn follow_branch(&mut self) {
        let Some(clock) = self.playhead else {
            return;
        };
        if self.playhead_map.as_ref().and_then(|side| side.branch()).is_some_and(|branch| branch != clock.branch) {
            self.close_playhead();
        } else if self.playhead_map.is_none() && self.playhead_for != Some(clock.branch) && (self.playhead_opened || self.playhead_refused.is_some()) {
            (self.playhead_opening, self.playhead_refused, self.playhead_opened, self.playhead_for) = (None, None, false, None);
        }
    }

    fn follow_content(&mut self, content: *const crate::document::Content) {
        if self.playhead_map.as_ref().is_some_and(|side| !side.made_over(content)) {
            self.close_playhead();
        }
    }

    fn map_error_of(&mut self, document: &Document) -> Option<String> {
        let Some(side) = &self.playhead_map else {
            return self.playhead_refused.clone();
        };
        if let Some(failure) = side.failure() {
            return Some(failure.to_owned());
        }
        let clock = self.playhead?;
        (!document.playback.recording().records(clock.branch, clock.hour)).then(|| viewer_playback::on_reader::UNRECORDED.to_owned())
    }

    fn follow_continuity(&mut self, gaps: &[replay_frame::branches::Gap]) -> Option<(Continuity, viewer_runtime::presentation::UnitRestart)> {
        let side = self.live_map()?;
        let on = side.on_screen()?;
        let hour = on.drawn.filter(|&hour| crate::playhead_host::whole_picture_drawn(!on.composing, Some(hour), ..))?;
        let branch = side.branch().or(self.playhead.map(|clock| clock.branch))?;
        let viewing = side.products().ours.map(|slot| slot.to_string());
        let sought = self.presented.reopened || self.presented.seek.is_some_and(|asked| on.resets > asked);
        self.presented.reopened = false;
        if sought {
            self.presented.seek = None;
        }
        self.present_continuity((branch, hour, viewing), sought, gaps)
    }

    fn present_continuity(&mut self, next: (replay_data::BranchId, i32, Option<String>), sought: bool, gaps: &[replay_frame::branches::Gap]) -> Option<(Continuity, viewer_runtime::presentation::UnitRestart)> {
        use viewer_runtime::presentation::{UnitRestart, continuity, unit_restart};
        if !sought && self.presented.last.as_ref() == Some(&next) {
            return None;
        }
        let previous = self.presented.last.as_ref().map(|(branch, hour, viewing)| (*branch, *hour, viewing.as_deref()));
        let shown = (next.0, next.1, next.2.as_deref());
        let (continuity, restart) = (continuity(previous, shown, sought, gaps), unit_restart(previous, shown, sought));
        if continuity == Continuity::Reset {
            self.day_night = Default::default();
            let epoch = self
                .counter_view
                .presentation
                .movement()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clear();
            let current_generation = live_of(&self.playhead_map)
                .and_then(|side| side.products().overlay_generation);
            if let (Some(generation), Some(prepared), Some(rows), Some(tables)) = (
                self.overlay_generation,
                self.prepared_overlay.as_mut(),
                self.overlay_frame.as_ref(),
                self.overlay_tables.as_ref(),
            ) && overlay_matches_continuity(
                (generation, rows.branch, rows.hour, tables.ours()),
                (next.0, next.1, next.2.as_deref()),
                current_generation,
                gaps,
            ) {
                prepared.set_motion_continuity(epoch);
                if !self.overlay_unpainted {
                    self.overlay_unpainted = true;
                    self.overlay_fraction = None;
                    self.overlay_explicit_redraw = true;
                }
            }
        }
        if continuity == Continuity::Reset || restart != UnitRestart::Keep {
            self.audio_reset = true;
        }
        self.presented.last = Some(next);
        Some((continuity, restart))
    }

    pub(crate) fn battle_source(&self) -> Option<(Arc<crate::document::Content>, Arc<viewer_playback::on_reader::OnReader>)> {
        self.document.as_ref().map(|document| (Arc::clone(&document.content), document.playback.recording().clone()))
    }


    pub(crate) fn reported_error(&self) -> Option<&str> {
        self.error
            .as_deref()
            .or(self.scene_error.as_deref())
            .or(self.map_error.as_deref())
    }

    fn hour_lines(&self) -> Option<[Vec<String>; 2]> {
        let side = self.playhead_map.as_ref().filter(|side| side.on_screen().is_some())?;
        let lines = side.products().lines.as_ref()?;
        Some([lines.limitations.clone(), lines.political.iter().chain(&lines.reports).cloned().collect()])
    }

    pub(crate) fn vision_refusal_line(&self) -> Option<String> {
        self.live_map().filter(|side| side.on_screen().is_some()).and_then(|side| side.products().vision_refused.clone()).map(|why| format!("{}Viewing country: the vision layer refuses the hour: {why}", viewer_playback::limitations::NOT_GIVEN))
    }

    fn collect_warnings(&self, document: &Document) -> Vec<String> {
        let refused = self.vision_refusal_line();
        let Some([limitations, reports]) = self.hour_lines() else {
            return refused.into_iter().collect();
        };
        let mut warnings: Vec<_> = refused.into_iter().chain(tooltip_warning_lines(&self.tooltip_refused)).collect();
        warnings.extend(self.counter_report.combat_gap_lines());
        warnings.extend(self.combat.warnings(&document.icons.combat.warnings));
        warnings.extend(document.icons.combat.gui.window_warnings());
        warnings.extend(document.icons.counters.gui.window_warnings());
        warnings.extend(
            self.picker_error
                .iter()
                .map(|error| format!("Map mode picker: {error}")),
        );
        warnings.extend(
            self.picker_refused
                .iter()
                .map(|(reason, count)| format!("Map mode picker: {reason} ({count} refused)")),
        );
        warnings.extend(self.air_orders.warnings());
        warnings.extend(self.map_window_warnings());
        warnings.extend(limitations);
        if let Some((device, _)) = &self.gpu {
            warnings.extend(device_requirements(device.features()));
        }
        warnings.extend(document.warnings.iter().cloned());
        warnings.extend(
            document
                .content
                .cursors
                .refusals()
                .map(|why| format!("Cursor: not shown: {why}")),
        );
        warnings.extend(self.selection_input.warnings());
        warnings.extend(
            [Unit::Division(0), Unit::RailwayGun(0), Unit::TaskForce(0)]
                .into_iter()
                .filter_map(|unit| document.icons.counters.plate_sounds(unit).err())
                .map(|why| format!("Counters: their button sounds are not played: {why}")),
        );
        if self.graphics.day_night
            && let Err(error) = &document.game_speeds
        {
            warnings.push(format!(
                "Day/night cycle: {error}, so it shows only while paused"
            ));
        }
        warnings.extend(reports);
        if self.camera_mode == CameraMode::Walk {
            warnings.extend(self.walk.warning());
        }
        if let Some(placements) = &self.placements {
            warnings.extend(placements.warnings.iter().cloned());
        }
        warnings.extend(self.label_report.warnings());
        if let Some(overlay) = &self.prepared_overlay {
            warnings.extend(overlay.raid_report().warnings());
            warnings.extend(overlay.intel_report().warnings());
            warnings.extend(overlay.mode_icon_warnings());
            warnings.extend(overlay.air_orders.warnings());
            warnings.extend(
                overlay
                    .naval_selection
                    .refused
                    .iter()
                    .map(|(why, count)| format!("Navy selection: {count} withheld: {why}")),
            );
            warnings.extend(overlay.stripe_warnings());
        }
        warnings.extend(self.counter_report.warnings());
        for (reason, count) in &self.convoy_refused {
            warnings.push(format!("Trade-route convoys: {count} not drawn: {reason}."));
        }
        if let Some(scene) = &self.scene {
            warnings.extend(scene.pass_warnings());
            warnings.extend(
                scene
                    .shader_refusals()
                    .iter()
                    .map(|(reason, count)| format!("GUI shader: {count} refused draws: {reason}")),
            );
        }
        if let Some(history) = self.layer_history() {
            warnings.extend(history.byte_check().lines());
        }
        let pinned = self
            .capture
            .as_ref()
            .is_some_and(|capture| capture.pinned.is_some());
        if self.ui_scale == Setting::MatchGame
            && !pinned
            && let Some((_, (_, Some(note)))) = &self.match_game
        {
            warnings.push(note.clone());
        }
        if self.camera_mode == CameraMode::Fly {
            warnings.extend(self.fly_refusals(document));
        }
        document.uncovered_reads.append_to(&mut warnings);
        warnings
    }

    fn diagnostics(&self, document: &Document, software: bool) -> Diagnostics {
        let mut warned = Vec::new();
        if let Some(replay_recording::control::ControlRecord::Partial { reason, .. }) = document.playback.recording().recorded().partial() {
            warned.push(("Partial recording:".to_owned(), reason.to_string()));
        }
        let mode = document.capture_mode();
        if let Some(omits) = replay_data::scope::omits(mode) {
            warned.push((format!("{} recording:", mode_name(mode)), format!("not recorded: {omits}.")));
        }
        Diagnostics {
            warned,
            software: software.then_some(SOFTWARE_RENDERER_NOTICE),
            lines: self.diagnostic_lines(),
            warnings: self.map_warnings.clone(),
            open: self.diagnostics_open,
        }
    }

    fn diagnostic_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let side = self.playhead_map.as_ref().filter(|side| side.on_screen().is_some());
        if let Some(side) = side {
            lines.extend(side.products().snow.as_deref().map(|summary| format!("Snow and mud: {}", summary.line())));
            if let Some(target) = self.highlighted() {
                lines.push(format!("Highlighted: {target}"));
            }
            if let Some(target) = self.shown_tooltip() {
                lines.push(format!("Tooltip: {target}"));
            }
        }
        if self.paused_motion() == PausedMotion::Held {
            lines.push("Ambient animation: held while paused".to_owned());
        }
        if let Some(limit) = viewer_runtime::frame_limit::limit() {
            lines.push(format!("Frame rate limit: {limit:.0} a second"));
        }
        lines.extend(crate::screen_count::readout::lines());
        lines
    }

    pub(crate) fn open(
        &mut self,
        path: PathBuf,
        ctx: &egui::Context,
        expected_revision: Option<String>,
    ) {
        let _stage = viewer_runtime::load_record::stage("open.ui");
        self.export_closed("its map was replaced before its picture was saved");
        let same_reload = self.held_view.as_ref().is_some_and(|held| {
            held.path == path && expected_revision.as_deref() == Some(held.revision.as_str())
        });
        if !same_reload {
            self.held_view = None;
        }
        if self.gpu.is_none() {
            self.failed_load("WGPU renderer is unavailable".to_owned(), ctx);
            return;
        }
        self.options.replay = Some(path.clone());
        let options = self.options.clone();
        let harness_map = self.harness_map();
        let verify_revision = harness_map.is_some();
        let config = self.config.clone();
        let mut content = Vec::new();
        if let (Some(source), Some(document), Some(loaded)) =
            (&self.source, &self.document, &self.loaded_config)
            && loaded.game_dir == config.game_dir
            && loaded.user_dir == config.user_dir
        {
            content.push((source.key.clone(), Arc::clone(&document.content)));
        }
        if let Some(stale) = self.stale_visual_revision.take() {
            content.retain(|(_, content)| content.visual_revision != stale);
        }
        let fallbacks = Arc::clone(&self.visual_fallbacks);
        let wake = ctx.clone();
        let startup_content = self.startup_content.take();
        let video_preload = self.video_preload.take();
        let prebuild_gpu = self.gpu.as_ref().map(|(device, queue)| {
            viewer_playback::document::ScenePrebuild {
                device: device.clone(),
                queue: queue.clone(),
                graphics: self.graphics,
                workers: self
                    .shared_pool
                    .as_ref()
                    .map_or_else(Default::default, |pool| pool.workers()),
            }
        });
        let spawned = content_load::start(
            &content_load::LANE,
            move || viewer_runtime::worker_priority::at_least(Some(0), || wake.request_repaint()),
            move || {
                let _stage = viewer_runtime::load_record::stage("load");
                let _generation = startup_content.as_ref().map_or_else(
                    content_reader_layers::content::Generation::enter,
                    content_reader_layers::content::Loading::enter_generation,
                );
                drop(startup_content);
                let initial = InitialHour {
                    branch: options.branch,
                    hour: options.hour,
                    hour_fraction: options.hour_fraction,
                };
                let load = std::panic::AssertUnwindSafe(|| -> Result<LoadedReplay, String> {
                    let resolve = config.resolve_options().map_err(|error| error.to_string())?;
                    let revision = if verify_revision {
                        let _stage = viewer_runtime::load_record::stage("load.replay_revision");
                        let revision = dashboard_core::protocol::replay_revision(&path)
                            .map_err(|error| error.to_string())?;
                        if expected_revision
                            .as_ref()
                            .is_some_and(|expected| *expected != revision)
                        {
                            return Err("Recording changed since it was selected; reopen it in Analytics before viewing this snapshot".into());
                        }
                        Some(revision)
                    } else {
                        None
                    };
                    content_reader_layers::stop::check().map_err(|error| error.to_string())?;
                    let source = {
                        let _stage = viewer_runtime::load_record::stage("load.open_map");
                        harness_map
                            .as_ref()
                            .zip(revision.as_deref())
                            .map(|(map, revision)| map.open_map(&path, revision))
                            .transpose()
                            .map_err(|error| error.to_string())?
                    };
                    let preferences = source
                        .as_ref()
                        .and_then(|source| {
                            harness_map
                                .as_ref()
                                .map(|map| map.campaign_settings(&source.reader))
                        })
                        .or_else(|| {
                            video_preload
                                .as_ref()
                                .and_then(|(_, _, settings)| settings.clone())
                        })
                        .unwrap_or_default();
                    let recording = source.as_ref().map(|source| {
                        crate::visual_fallback::recording(
                            &source.key.source_id,
                            &source.key.revision,
                        )
                    });
                    let decisions = recording.as_ref().map(|recording| {
                        crate::visual_fallback::lock(&fallbacks).decisions(recording)
                    });
                    content_reader_layers::stop::check().map_err(|error| error.to_string())?;
                    let document = match &source {
                        Some(source) => match content.iter().find(|(key, content)| {
                            key == &source.key
                                && content.fallback.as_ref().is_none_or(|built| {
                                    crate::visual_fallback::lock(&fallbacks).current(built)
                                })
                                && content.visual_mods == preferences.visual_mods
                                && content.texture_quality == preferences.graphics.texture_quality
                        }) {
                            Some((_, content)) => {
                                let _stage = viewer_runtime::load_record::stage("load.shared_content");
                                viewer_runtime::load_record::count("content reused", 1, 0);
                                Document::from_shared_content(
                                    Arc::clone(content),
                                    Arc::clone(&source.reader),
                                    &initial,
                                )
                            }
                            None => Document::load_reading_with_gpu(
                                &path,
                                &source.reader,
                                &resolve,
                                options.allow_unverified,
                                &initial,
                                preferences.visual_mods.as_deref(),
                                preferences.graphics.texture_quality,
                                recording.as_deref().zip(decisions.as_ref()),
                                prebuild_gpu,
                            ),
                        },
                        None => match &video_preload {
                            Some((on, _, pre_settings)) => {
                                let mods = match pre_settings {
                                    Some(resolved) => resolved.visual_mods.as_deref(),
                                    None => (!options.visual_mods.is_empty())
                                        .then_some(options.visual_mods.as_slice()),
                                };
                                Document::load_reading_with_gpu(
                                    &path,
                                    on,
                                    &resolve,
                                    options.allow_unverified,
                                    &initial,
                                    mods,
                                    preferences.graphics.texture_quality,
                                    None,
                                    prebuild_gpu,
                                )
                            }
                            None => Document::load_with_gpu(
                                &path,
                                &resolve,
                                options.allow_unverified,
                                &initial,
                                (!options.visual_mods.is_empty())
                                    .then_some(options.visual_mods.as_slice()),
                                preferences.graphics.texture_quality,
                                prebuild_gpu,
                            ),
                        },
                    }
                    .map_err(|error| error.to_string())?;
                    Ok(LoadedReplay {
                        document,
                        revision,
                        source,
                        config,
                    })
                });
                std::panic::catch_unwind(load).unwrap_or_else(|stopped| {
                    Err(stopped
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| stopped.downcast_ref::<&str>().map(|said| (*said).to_owned()))
                        .unwrap_or_else(|| "Replay loader stopped before returning a result".into()))
                })
            },
        );
        match spawned {
            Ok(loading) => self.begin_open(loading),
            Err(error) => self.failed_load(error.to_string(), ctx),
        }
    }

    fn begin_open(&mut self, loading: content_load::Load<LoadedReplay>) {
        self.loading = Some(loading);
        self.opened = Some(Instant::now());
        self.combat.close();
        drop(self.replace_document(None));
        self.diplomatic_selected = None;
        self.ground_selection = None;
        self.hover_rows = Default::default();
        self.combat_rows = Default::default();
        self.tooltip_refused.clear();
        self.source = None;
        self.loaded_config = None;
        self.rendered = None;
        self.revision = None;
        if !self.dashboard_map
            && let Some(scene) = &mut self.scene
        {
            crate::perf_log::gpu_times(scene.retire_gpu_frame_times());
        }
        if let Some(scene) = self.scene.take() {
            self.retire(scene);
        }
        self.cancel_scene_build();
        self.trees_work = Default::default();
        self.scene_error = None;
        self.close_playhead();
        self.playhead = None;
        self.seek_owed = false;
        self.last_view = None;
        self.opening_view = None;
        self.opening_east = None;
        self.profile_frame = 0;
        self.scene_target.bound = None;
        self.full_rendered = None;
        self.fly_aircraft_source_failed = false;
        self.error = None;
        self.map_error = None;
        self.playing = false;
        if self.held_view.is_some() {
            self.walk.forget_figure();
        } else {
            self.camera = self.options.camera;
            self.camera_manual = self.options.camera.is_some();
            self.zoom.reset();
            self.zoom_moving = false;
            self.walk.reset();
            self.flight = None;
            self.free_cam = None;
            self.last_fly_eye = None;
            self.mode_handover = None;
            self.last_mode_camera = None;
            self.mode_transition = None;
            self.hud.leave();
            if self.start_pick.at().is_some() {
                self.start_pick = drop::Pick::Choosing;
                self.input.release();
            }
            self.fly_clock = None;
            self.fly_footprints = Default::default();
        }
        self.placements = None;
        self.fade = None;
        self.overlay = None;
        self.overlay_shifts.clear();
        self.overlay_written += 1;
        self.counter_report = Arc::default();
        self.combat_painted = Default::default();
        self.overlay_hits = Default::default();
        self.hits_stamp += 1;
        self.counter_held = None;
        self.unit_selection = Default::default();
        self.air_selection = Default::default();
        self.fleet_selection = Default::default();
        self.overlay_fraction = None;
        self.overlay_explicit_redraw = true;
        self.overlay_placed = None;
        self.forget_overlay_builds();
        if let Some(dropper) = &self.dropper {
            dropper.drop_later(std::mem::take(&mut self.faction_highlight));
        }
    }

    fn lap(&mut self, name: &'static str) {
        if let Some(laps) = &mut self.laps {
            laps.lap(name);
        }
    }

    fn failed_load(&mut self, error: String, ctx: &egui::Context) {
        self.refuse_capture(&format!("replay could not be loaded: {error}"), ctx);
        self.error = Some(error);
    }

    fn hour_error(&mut self, error: Option<String>, ctx: &egui::Context) {
        if let Some(error) = &error {
            self.refuse_capture(error, ctx);
        }
        self.map_error = error;
    }

    fn refuse_capture(&mut self, error: &str, ctx: &egui::Context) -> bool {
        let dump = self.refused(error).unwrap_or(false);
        if dump {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        dump
    }

    fn refused_frame(&mut self, why: String, ctx: &egui::Context) -> Result<(), String> {
        if self.refuse_capture(&why, ctx) { Err(why) } else { Ok(()) }
    }

    pub(crate) fn export_closed(&mut self, why: &str) {
        if self.capture.as_ref().is_some_and(|capture| !capture.exit) {
            self.refused(why);
        }
    }

    fn refused(&mut self, error: &str) -> Option<bool> {
        let mut capture = self.end_capture()?;
        let message = format!("Capture {} failed: {error}", capture.path.display());
        if let Some(mut session) = capture.video.take() {
            session.finish_render_failure(error.to_owned());
        } else if capture.exit {
            *self
                .failure
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(message.clone());
        }
        self.capture_note = Some(message);
        Some(capture.exit)
    }

    fn end_capture(&mut self) -> Option<Capture> {
        (self.overlay_art_retries, self.overlay_art_moved, self.held_since) = (0, false, None);
        self.capture.take()
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let result = self.loading.as_ref().map(content_load::Load::try_recv);
        if self.options.replay.is_none()
            && result
                .as_ref()
                .is_some_and(|result| !matches!(result, Err(mpsc::TryRecvError::Empty)))
        {
            self.loading = None;
            if let Some(Ok(Ok(loaded))) = result {
                self.retire(loaded);
            }
            return;
        }
        match result {
            Some(Ok(Ok(LoadedReplay {
                document,
                revision,
                source,
                config,
            }))) => {
                let _stage = viewer_runtime::load_record::stage("install");
                self.revision = revision;
                self.source = source;
                self.loaded_config = Some(config);
                self.combat_rows.pending = self.options.combat;
                self.combat_rows.selector_refused = None;
                self.combat_rows.selector_waits = 0;
                self.playhead = Some(Playhead {
                    branch: document.playback.branch(),
                    hour: document.playback.hour(),
                    fraction: f64::from(document.hour_fraction),
                });
                self.clock_anchor = None;
                if let Some(held) = self.held_view.take().map(|held| held.clock)
                    && let Some(head) = held.playhead
                    && let Some((_, last)) = document.playback.range(head.branch)
                {
                    self.restore_reloaded_clock(held, head, last, Instant::now());
                }
                self.take_game_options(&document.game_options);
                if !self.host_graphics {
                    self.graphics.full_resolution = document.game_full_resolution;
                    self.volumes = document.game_audio;
                }
                self.shown_whole = false;
                self.opening_hour = None;
                self.revealed_at = None;
                if let Some((source_viewport, crop)) = self.video_crop.take() {
                    let map_size = MapSize::of(&document.map);
                    let crop_defines = self.defines_with_scale(&document, None);
                    let base_vp = source_viewport.unwrap_or(self.options.size);
                    let base = match self.camera {
                        Some(placement) => placement,
                        None => self.opening_camera(&document, crop_defines, base_vp).placement(),
                    };
                    let cropped = crate::video_export::apply_crop_to_placement(
                        base,
                        map_size,
                        crop_defines,
                        source_viewport,
                        crop,
                    );
                    self.camera = Some(cropped);
                    self.camera_manual = true;
                    if let Some(capture) = self.capture.as_mut()
                        && let Some((_, pinned_cam)) = capture.pinned.as_mut()
                    {
                        *pinned_cam = Some(cropped);
                    }
                }
                self.close_playhead();
                self.scene_error = None;
                drop(self.replace_document(Some(document)));
                self.installed();
                self.uploaded = Uploaded::default();
                self.loading = None;
                if let (Some(map), Some(source)) = (self.harness_map(), &self.source) {
                    let settings = map.campaign_settings(&source.reader);
                    self.set_embedded_graphics(&settings);
                }
            }
            Some(Ok(Err(error))) => {
                self.loading = None;
                self.failed_load(error, ctx);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.loading = None;
                self.failed_load(
                    "Replay loader stopped before returning a result".into(),
                    ctx,
                );
            }
            _ => {}
        }
        if self.document.is_some() && self.scene.is_none() {
            self.ensure_playhead_open(ctx);
        }
    }

    fn compute_opening_view(&mut self, document: &Document, ctx: &egui::Context) -> Option<View> {
        let pinned = self.capture.as_ref().and_then(|capture| capture.pinned);
        let raster = match pinned {
            Some(_) => Raster::direct(self.options.ui_scale.unwrap_or(1.0)),
            None => {
                Self::watch_monitors(&mut self.monitor_seen, ctx);
                let setting = self.ui_scale;
                let (matched, _) = Self::match_game(&mut self.match_game, document);
                match setting {
                    Setting::Manual(scale) => Raster::direct(scale),
                    Setting::MatchGame => *matched,
                }
            }
        };
        let (pixels, opening_ppp) = match pinned {
            Some((size, _)) => (size, None),
            None => {
                let (size, ppp) = self.known_pane_size.unwrap_or_else(|| {
                    let rect = ctx.content_rect().size();
                    if rect.x > 0.0 && rect.y > 0.0 {
                        (rect, ctx.pixels_per_point())
                    } else {
                        (
                            egui::vec2(self.options.size[0] as f32, self.options.size[1] as f32),
                            1.0,
                        )
                    }
                });
                if size.x <= 0.0 || size.y <= 0.0 {
                    return None;
                }
                (
                    raster.target([
                        (size.x * ppp).round() as u32,
                        (size.y * ppp).round() as u32,
                    ]),
                    Some(ppp),
                )
            }
        };
        let map_size = MapSize::of(&document.map);
        let mut defines = document.map_defines;
        if let Some(projection) = self.export_projection {
            defines.projection = projection;
        } else if let Some(ppp) = opening_ppp
            && !self.for_export()
        {
            defines.projection = viewer_gpu::camera::Projection::ReferenceHeight(1080.0 * ppp);
        }
        let camera = match self.camera {
            Some(placement) => placement.on(map_size, defines),
            None => self.opening_camera(document, defines, pixels),
        };
        Some(View {
            camera,
            viewport: pixels,
            ui_scale: raster.ui_scale,
        })
    }

    fn ensure_playhead_open(&mut self, ctx: &egui::Context) {
        let Some(document) = self.document.take() else {
            return;
        };
        if self.last_view.is_none() && self.opening_view.is_none() {
            self.opening_view = self.compute_opening_view(&document, ctx);
        }
        self.follow_content(Arc::as_ptr(&document.content));
        self.follow_branch();
        if !self.playhead_opened
            && let Some(clock) = self.playhead
        {
            self.playhead_opened = true;
            self.playhead_for = Some(clock.branch);
            let at = crate::playhead_host::At {
                branch: clock.branch,
                hour: clock.hour,
                fraction: clock.fraction,
                playing: self.playing,
                speed: self.speed,
            };
            if let Some(hosted) = &mut self.hosted {
                hosted.opening = hosted.followed.map(|sample| sample.generation);
            }
            let wake: Arc<dyn Fn() + Send + Sync> = {
                let wake_ctx = ctx.clone();
                Arc::new(viewer_runtime::worker_priority::waking(move || {
                    wake_ctx.request_repaint()
                }))
            };
            let initial_view = self.layer_view();
            match viewer_playback::map_open::for_document_with_view(
                &document,
                Some(at),
                initial_view,
                self.orders_policy(),
            )
            .and_then(|side| viewer_playback::side::SideThread::new(side, wake))
            {
                Ok(side) => {
                    if self.rendered.is_some() && !self.chrome_hidden {
                        self.head_rows.open_clicks(side.views());
                    }
                    self.presented.reopened = true;
                    self.playhead_refused = None;
                    self.side_opened(side);
                    self.ask_live(&document);
                }
                Err(error) => self.playhead_refused = Some(refusal(&error)),
            }
        }
        self.document = Some(document);
    }

    fn watch_monitors(
        monitor_seen: &mut Option<(Option<egui::Vec2>, Option<f32>)>,
        ctx: &egui::Context,
    ) {
        let seen = ctx.input(|input| {
            let viewport = input.viewport();
            (viewport.monitor_size, viewport.native_pixels_per_point)
        });
        if *monitor_seen != Some(seen) {
            *monitor_seen = Some(seen);
            let ctx = ctx.clone();
            refresh_monitors(viewer_runtime::worker_priority::waking(move || ctx.request_repaint()));
        }
    }

    fn match_game<'a>(
        match_game: &'a mut Option<MatchGame>,
        document: &Document,
    ) -> &'a (Raster, Option<String>) {
        let key = (
            monitors_generation(),
            Arc::as_ptr(&document.content) as usize,
        );
        if match_game.as_ref().is_none_or(|(cached, _)| *cached != key) {
            let monitors = ui_scale_monitors();
            let resolved = Setting::MatchGame.resolve_raster(
                document.game_display.as_ref().map_err(String::as_str),
                monitors
                    .as_ref()
                    .as_ref()
                    .map(Vec::as_slice)
                    .map_err(String::as_str),
            );
            *match_game = Some((key, resolved));
        }
        &match_game.as_ref().expect("resolved above").1
    }

    fn save_capture(
        &mut self,
        state: &eframe::egui_wgpu::RenderState,
        document: &Document,
        camera: Camera,
        pixels: [u32; 2],
        warnings: &[String],
        shown: (replay_data::BranchId, replay_data::Hour),
        ctx: &egui::Context,
    ) {
        match &mut self.capture {
            Some(capture) if capture.remaining > 0 => {
                capture.remaining -= 1;
                ctx.request_repaint();
                return;
            }
            Some(_) => {}
            None => return,
        }
        let mut capture = self.end_capture().expect("matched above");
        if let Some(mut session) = capture.video.take() {
            let scene = self.scene.as_ref().expect("a frame was drawn");
            let unverified = document
                .warnings
                .iter()
                .filter(|warning| warning.starts_with("UNVERIFIED CONTENT"))
                .cloned()
                .collect::<Vec<_>>()
                .join("; ");
            let unverified_ref = (!unverified.is_empty()).then_some(unverified.as_str());
            session.ensure_mixer(document);
            match session.drain_non_recorded(&state.device, &state.queue) {
                Ok(true) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                Ok(false) => {}
                Err(error) => {
                    session.finish_render_failure(error);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
            let audio_frame = if session.audio_enabled {
                build_audio_frame(
                    document,
                    scene,
                    &camera,
                    AudioInputs {
                        volumes: self.volumes,
                        muted: false,
                        reset: std::mem::take(&mut self.audio_reset),
                        music: self
                            .playhead_map
                            .as_ref()
                            .and_then(|side| side.products().music.as_deref().cloned())
                            .or_else(|| self.music.clone()),
                        battles: self.battles.clone(),
                        interface: std::mem::take(&mut self.interface_sounds),
                        interface_key: &mut self.interface_key,
                    },
                )
            } else {
                None
            };
            let done = match session.consume_recorded(
                &state.device,
                &state.queue,
                scene,
                document,
                &camera,
                audio_frame,
                unverified_ref,
            ) {
                Ok(done) => done,
                Err(error) => {
                    session.finish_render_failure(error);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            };
            if done {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if let Some(next) = session.current().cloned()
                && let video_export::schedule::FrameKind::Recorded {
                    hour,
                    fraction,
                    reset_continuity,
                    ..
                } = next.kind
            {
                let branch = self
                    .playhead
                    .map_or_else(|| document.playback.branch(), |head| head.branch);
                self.playhead = Some(Playhead {
                    branch,
                    hour,
                    fraction,
                });
                if reset_continuity {
                    self.audio_reset = true;
                    self.presented.last = None;
                }
                capture.time = Some(next.presentation_time as f32);
                capture.remaining = 0;
                capture.video = Some(session);
                self.capture = Some(capture);
                ctx.request_repaint();
            } else {
                let _ = session.finish_complete();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        let output = if capture.frames > 1 || capture.index > 0 {
            let stem = capture
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy();
            capture
                .path
                .with_file_name(format!("{stem}-{:04}.png", capture.index))
        } else {
            capture.path.clone()
        };
        let scene = self.scene.as_ref().expect("a frame was drawn");
        let unverified = document
            .warnings
            .iter()
            .filter(|warning| warning.starts_with("UNVERIFIED CONTENT"))
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        let written = (|| -> std::io::Result<()> {
            if !unverified.is_empty() {
                render::render_banner(scene, &state.device, &state.queue, &unverified)?;
            }
            render::write_png(scene, &state.device, &state.queue, &output)
        })();
        if written.is_ok() {
            for warning in warnings {
                eprintln!("Warning: {warning}");
            }
            println!(
                "Captured branch {}, hour {}{} to {} at {}x{}",
                shown.0,
                shown.1,
                if document.hour_fraction > 0.0 {
                    format!(" + {:.3} h", document.hour_fraction)
                } else {
                    String::new()
                },
                output.display(),
                pixels[0],
                pixels[1]
            );
            println!(
                "Camera: {},{},{}",
                camera.center[0], camera.center[1], camera.height
            );
            if let Some(line) = self.flight_line(document) {
                println!("{line}");
            }
            if let Some(time) = capture.time {
                println!("Animation time: {time:.6} s");
            }
            if self.camera_mode == CameraMode::Walk
                && let Some(walk) = self.walk.report()
            {
                println!("{walk}; player draws {}", scene.player_drawn());
            }
            println!("Colour grading {}", if self.postfx { "on" } else { "off" });
        }
        self.capture_written(capture, &output, shown, written.map_err(|error| error.to_string()), ctx);
    }

    fn capture_written(&mut self, mut capture: Capture, output: &Path, shown: (replay_data::BranchId, replay_data::Hour), written: Result<(), String>, ctx: &egui::Context) {
        self.capture_note = Some(match written {
            Ok(()) => format!("Saved {}: branch {}, hour {}", output.display(), shown.0, shown.1),
            Err(error) => {
                let message = format!("{}: {error}", capture.path.display());
                if capture.exit
                    && let Ok(mut failure) = self.failure.lock()
                {
                    *failure = Some(message.clone());
                }
                eprintln!("{message}");
                message
            }
        });
        if capture.frames > 1 {
            capture.frames -= 1;
            capture.index += 1;
            capture.time = capture.time.map(|t| t + capture.step);
            capture.remaining = 0;
            self.capture = Some(capture);
            ctx.request_repaint();
        } else if capture.exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn hit_shifts(&self) -> Option<&viewer_native_gui::anchored::Shifts> {
        (!self.overlay_shifts.is_empty()).then_some(&self.overlay_shifts)
    }

    fn hit_shapes(&self) -> map_hits::Shapes<'_> {
        map_hits::Shapes {
            report: &self.counter_report,
            raids: &self.overlay_hits.raids,
            occupation: &self.overlay_hits.occupation,
            adjacency: &self.overlay_hits.adjacency,
            looks: self.looks.as_ref(),
            shifts: self.hit_shifts(),
        }
    }

    fn map_hit(&self, point: [f32; 2]) -> Option<MapHit> {
        let shapes = self.hit_shapes();
        self.map_hits.borrow_mut().at(self.hits_stamp, point, &shapes, |point| {
            self.overlay_hits.intel_at(|hit| self.icon_point(viewer_gpu::icon_tracks::IconFamily::Intel, hit.layer, point))
        })
    }

    fn icon_point(&self, family: viewer_gpu::icon_tracks::IconFamily, layer: u64, point: [f32; 2]) -> Option<([f32; 2], u32)> {
        map_hits::local(self.hit_shifts(), self.looks.as_ref(), family, layer, point)
    }

    fn hit_layer(&self, target: MapHit) -> Option<(viewer_gpu::icon_tracks::IconFamily, u64)> {
        map_hits::hit_layer(&self.hit_shapes(), target)
    }

    fn raid_hit(&self, point: [f32; 2]) -> Option<&viewer_raids::map::raids::tooltips::Hit> {
        map_hits::raid_at(&self.hit_shapes(), point)
    }

    fn local_point(
        &self,
        layer: Option<(viewer_gpu::icon_tracks::IconFamily, u64)>,
        point: [f32; 2],
    ) -> [f32; 2] {
        layer
            .and_then(|(family, layer)| self.icon_point(family, layer, point))
            .map_or(point, |(local, _)| local)
    }

    fn shown_rect(&self, layer: Option<(viewer_gpu::icon_tracks::IconFamily, u64)>, rect: [f32; 4]) -> [f32; 4] {
        layer
            .and_then(|(family, layer)| map_hits::shown(self.hit_shifts(), self.looks.as_ref(), family, layer, rect))
            .unwrap_or(rect)
    }

    fn faction_pin_at(
        &self,
        point: [f32; 2],
    ) -> Option<&viewer_counter_kit::PinHover> {
        let MapHit::Pin(index) = self.map_hit(point)? else {
            return None;
        };
        self.counter_report.faction_pin_hovers.get(index)
    }

    fn update_faction_highlight(
        &mut self,
        document: &Document,
        device: &eframe::wgpu::Device,
        queue: &eframe::wgpu::Queue,
        ctx: &egui::Context,
        point: Option<[f32; 2]>,
    ) -> Result<(), String> {
        let pool = self.worker_pool().map_err(|why| format!("Native map workers: {why}"))?;
        let adjacency = self.map_mode == viewer_map_modes::map_mode::MapMode::Stock(viewer_map_modes::map_mode::Stock::StrategicNavy);
        let color = if adjacency { &document.border_assets.adjacency_highlight_color } else { &document.border_assets.faction_highlight_color };
        let color = color.as_ref().ok().copied();
        let outline = self.ground_selection.clone().filter(|_| document.border_assets.selection_colors.is_ok());
        if color.is_none() && outline.is_none() {
            return Ok(());
        }
        let selected = if color.is_none() {
            Arc::default()
        } else if adjacency {
            point.and_then(|point| match self.map_hit(point) {
                Some(MapHit::Adjacency(index)) => self.overlay_hits.adjacency.get(index),
                _ => None,
            }).map(|hit| Arc::clone(&hit.area)).unwrap_or_default()
        } else {
            point.and_then(|point| self.faction_pin_at(point))
                .map(|hit| Arc::clone(&hit.regions)).unwrap_or_default()
        };
        self.highlight_wanted = faction_highlight::wanted(&selected, outline.as_ref(), self.scene.as_ref().is_some_and(|scene| !scene.faction_highlight_regions().is_empty()));
        let Some(side) = self.playhead_map.as_ref() else { return Ok(()) };
        let stale = side.products().highlight_hour.zip(side.plans_shown()).is_some_and(|(picture, plans)| picture < plans);
        let Some((picture, over)) = side.products().highlight.clone().filter(|_| !stale) else {
            if let Some(scene) = self.scene.as_mut()
                && !scene.faction_highlight_regions().is_empty()
                && let Some(restore) = self.faction_highlight.take_restore()
            {
                scene.apply(device, queue, SceneInput::SetFactionHighlight { plan: &restore, strategic_regions: &[], color: color.unwrap_or_default() }).map_err(|why| why.to_string())?;
                if let Some(side) = self.playhead_map.as_mut() {
                    side.reassert(&mut viewer_layer_core::layers::Gpu { device, queue, scene, content: &document.content, counter_gui: &document.icons.counters.gui, whole: false });
                }
            }
            return Ok(());
        };
        let Some((branch, hour)) = self.layers_on_screen() else { return Ok(()) };
        let key = faction_highlight::Key {
            branch,
            hour,
            perspective: self.perspective.clone(),
            borders: picture,
            regions: Arc::clone(&selected),
            adjacency,
            selection: outline.clone(),
        };
        let scene = self.scene.as_mut().expect("scene built");
        if self.faction_highlight.requested() != Some(&key)
            && scene.highlight_installed()
            && let Some(restore) = self.faction_highlight.take_restore()
        {
            scene
                .apply(device, queue, SceneInput::SetFactionHighlight { plan: &restore, strategic_regions: &[], color: color.unwrap_or_default() })
                .map_err(|why| why.to_string())?;
            if let Some(side) = self.playhead_map.as_mut() {
                side.reassert(&mut viewer_layer_core::layers::Gpu { device, queue, scene, content: &document.content, counter_gui: &document.icons.counters.gui, whole: false });
            }
        }
        let content = Arc::clone(&document.content);
        let dropper = pool.dropper();
        let outline = outline.zip(document.border_assets.selection_colors.as_ref().ok().copied()).map(|(outline, [province, state])| {
            (outline.provinces.iter().copied().collect::<std::collections::BTreeSet<u32>>(), if outline.state { state } else { province })
        });
        if let Some(prepared) = self.faction_highlight.update_with(
            key,
            |job| {
                let wake = ctx.clone();
                pool.try_submit(job, move || wake.request_repaint())
            },
            move || {
                let source = over;
                move || {
                    let provinces: std::collections::BTreeSet<u32> = if adjacency {
                        selected.iter().copied().collect()
                    } else { selected
                        .iter()
                        .flat_map(|id| {
                            content
                                .strategic_regions
                                .get(id)
                                .into_iter()
                                .flat_map(|region| region.provinces.iter().copied())
                        })
                        .collect() };
                    let meshes = &content.border_meshes;
                    let outline = outline.as_ref().map(|(provinces, color)| (provinces, *color));
                    let plan = |regions: &map_display_data::landscape::Regions, zone: &viewer_borders::demilitarized::Zone| faction_highlight::Prepared {
                        plan: viewer_world::scene::FactionHighlight::with_selection(meshes, regions, zone, &provinces, outline),
                        restore: Some(viewer_world::scene::FactionHighlight::new(meshes, regions, zone, &Default::default())),
                    };
                    match source {
                        faction_highlight::Over::Layer(picture) => {
                            let (regions, zone) = picture.regions_and_zone(&content.map);
                            plan(&regions, &zone)
                        }
                        faction_highlight::Over::Mode(regions, zone) => plan(&regions, &zone),
                    }
                }
            },
            dropper,
        ) {
            let result = scene.apply(
                device,
                queue,
                SceneInput::SetFactionHighlight {
                    plan: &prepared.plan,
                    strategic_regions: &self
                        .faction_highlight
                        .requested()
                        .expect("requested highlight")
                        .regions,
                    color: color.unwrap_or_default(),
                },
            );
            dropper.drop_later(prepared.plan);
            result.map_err(|why| why.to_string())?;
            self.faction_highlight.set_restore(prepared.restore);
            self.faction_highlight.installed();
        }
        Ok(())
    }

    fn hover_style(&self) -> viewer_counter_products::map::counter_tooltips::Style {
        viewer_counter_products::map::counter_tooltips::Style {
            nato: self.counter_view.settings.nato,
            diagnostics: self.diagnostics,
        }
    }

    fn map_tooltip(
        &mut self,
        document: &Document,
        point: Option<[f32; 2]>,
        extent: [f32; 2],
        ctx: &egui::Context,
    ) -> Option<(Arc<Tooltip>, [f32; 4], Option<u32>)> {
        self.hover_rows.present(self.layers_on_screen());
        let point = point?;
        let target = self.map_hit(point);
        if matches!(target, Some(MapHit::Intel)) {
            let hit = self.overlay_hits.intel_at(|hit| self.icon_point(viewer_gpu::icon_tracks::IconFamily::Intel, hit.layer, point))?;
            let layer = Some((viewer_gpu::icon_tracks::IconFamily::Intel, hit.layer));
            let rect = self.shown_rect(layer, hit.bounds());
            let empty = hit.tooltip.title.is_empty()
                && hit.tooltip.body.is_empty()
                && hit.tooltip.refused.is_empty();
            return (!empty).then(|| (Arc::clone(&hit.tooltip), rect, None));
        }
        let layer = target.and_then(|target| self.hit_layer(target));
        let local = self.local_point(layer, point);
        let views = self.rows_head()?;
        let head = &views;
        let repaint = || {
            let ctx = ctx.clone();
            viewer_runtime::worker_priority::waking(move || ctx.request_repaint())
        };
        if let Some(MapHit::Occupation(index)) = target {
            let hit = self.overlay_hits.occupation.get(index)?;
            let rect = self.shown_rect(layer, hit.bounds()?);
            use viewer_map_icons::occupation_icons::Hover;
            let hover = hit.hover.clone();
            let text = match &hover {
                Hover::Modifier { state, token } => {
                    let result = (|| {
                        let content = document.icons.occupation.as_ref().map_err(Clone::clone)?;
                        content
                            .definitions
                            .find(token)?
                            .ok_or_else(|| format!("active definition {token} is absent"))
                    })();
                    match result {
                        Ok(definition) => {
                            let vision = self.shown_vision().ok()?;
                            let inputs = self.hover_inputs(document, &vision, ctx);
                            let key = inputs.key(hover_rows::What::Occupation { state: *state, token: token.clone() }, [0, 0]);
                            self.hover_rows.ask_progressive(hover_rows::Family::Occupation, head, viewer_counter_products::map::occupation_modifier_tooltips::TABLES, key, |_| inputs.occupation(*state, definition.clone()))?
                        }
                        Err(why) => {
                            let mut text = Tooltip::default();
                            text.refused
                                .insert(format!("occupation badge {token}: {why}"), 1);
                            Arc::new(text)
                        }
                    }
                }
                Hover::Resistance { state } => {
                    let province = document
                        .icons
                        .raids
                        .trigger_content
                        .state_provinces
                        .get(state)
                        .and_then(|members| members.first())
                        .copied();
                    let Some(province) = province else {
                        let mut text = Tooltip::default();
                        text.refused.insert(format!("occupation marker state {state}: no member province supplies the resistance hover"), 1);
                        return Some((Arc::new(text), rect, None));
                    };
                    let vision = self.shown_vision().ok()?;
                    let inputs = self.hover_inputs(document, &vision, ctx);
                    let (mode, selected, rosters) = (viewer_counter_products::map::province_tooltips::ModeHover::OccupationMarker, self.unit_selection.ordered_units(), document.playback.roster_sampler());
                    let key = inputs.key(hover_rows::What::Province { province, mode: mode.clone(), routes: Vec::new() }, [hover_rows::id(selected), hover_rows::id(&rosters)]);
                    let tables = viewer_counter_products::map::province_tooltips::tables_for(&mode);
                    self.hover_rows.ask_progressive(hover_rows::Family::Province, head, tables, key, |caches| inputs.province(caches, province, mode, None, Vec::new(), Arc::clone(selected), rosters))?
                }
            };
            return Some((text, rect, None));
        }
        if let Some((text, rect)) = prepared_naval_tooltip(&self.counter_report, target) {
            return Some((text, self.shown_rect(layer, rect), None));
        }
        if let Some(MapHit::Base(index)) = target
            && let Some(hit) = self.counter_report.air_grid_hits.get(&index)
        {
            return Some((
                Arc::clone(&hit.text),
                self.shown_rect(layer, self.counter_report.base_hits[index].rect),
                None,
            ));
        }
        if let Some(MapHit::Base(index)) = target
            && let Some(&(province, kind)) = self.counter_report.air_base_hits.get(&index)
        {
            let vision = self.shown_vision().ok()?;
            let (inputs, wings) = (self.hover_inputs(document, &vision, ctx), self.air_selection.wings());
            let key = inputs.key(hover_rows::What::AirBase { province, kind }, [hover_rows::id(wings), 0]);
            let text = self.hover_rows.ask(hover_rows::Family::Counters, head, key, |_| inputs.air_base(province, kind, Arc::clone(wings)))?;
            return Some((
                text,
                self.shown_rect(layer, self.counter_report.base_hits[index].rect),
                None,
            ));
        }
        if let Some(MapHit::Base(index)) = target
            && let Some(&province) = self.counter_report.naval_base_hits.get(&index)
        {
            let vision = self.shown_vision().ok()?;
            let inputs = self.hover_inputs(document, &vision, ctx);
            let fleet_selected = !self.fleet_selection.fleets().is_empty()
                || self.unit_selection.units().iter().any(|unit| matches!(unit, viewer_runtime::unit_handle::Unit::TaskForce(_)));
            let key = inputs.key(hover_rows::What::NavalBase { province, fleet_selected }, [0, 0]);
            let text = self.hover_rows.ask(hover_rows::Family::Counters, head, key, |_| inputs.naval_base(province, fleet_selected))?;
            return Some((text, self.shown_rect(layer, self.counter_report.base_hits[index].rect), None));
        }
        if let Some(MapHit::AirMission(index)) = target {
            let hit = self.counter_report.air_mission_hits.get(index)?;
            return Some((
                Arc::clone(&hit.text),
                self.shown_rect(layer, hit.rect),
                None,
            ));
        }
        if let Some(MapHit::NavalRegionHover(index)) = target {
            use viewer_counter_kit::NavalRegionalControl;
            let (region, control, rect) = {
                let hit = self.counter_report.naval_region_hovers.get(index)?;
                (hit.region, hit.control, hit.rect)
            };
            let text = match control {
                NavalRegionalControl::Mines | NavalRegionalControl::Accidents => {
                    let mines = matches!(control, NavalRegionalControl::Mines);
                    let vision = self.shown_vision().ok()?;
                    let inputs = self.hover_inputs(document, &vision, ctx);
                    let key = inputs.key(if mines { hover_rows::What::Mines(region) } else { hover_rows::What::Accidents(region) }, [0, 0]);
                    let tables = if mines {
                        viewer_counter_products::map::province_tooltips::naval_mines::TABLES
                    } else {
                        viewer_counter_products::map::province_tooltips::naval_accidents::TABLES
                    };
                    self.hover_rows.ask_progressive(hover_rows::Family::Naval, head, tables, key, |_| inputs.naval(region, mines))?
                }
                _ => {
                    let mut text = Tooltip::default();
                    text.refuse(
                        "regional Navy control hover",
                        "drawn control has no prepared hover text".into(),
                    );
                    Arc::new(text)
                }
            };
            return Some((text, self.shown_rect(layer, rect), None));
        }
        if matches!(target, Some(MapHit::Raid))
            && let Some(hit) = self.raid_hit(point).cloned()
        {
            let ours = self.shown_vision().ok()?.ours();
            let text = self.combat_rows.raid(head, document, ours, self.counter_view.settings.nato, hit.key.clone(), ctx)?;
            let rect = [hit.origin[0], hit.origin[1], hit.size[0], hit.size[1]];
            let layer = Some((viewer_gpu::icon_tracks::IconFamily::Raids, hit.layer));
            return Some((text, self.shown_rect(layer, rect), None));
        }
        let land_hit = match target {
            Some(MapHit::Combat(index)) => {
                let hit = &self.counter_report.combat_hits[index];
                match hit.selection {
                    Selection::Land(id) => Some((id, hit.rect)),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some((id, rect)) = land_hit {
            let viewer = self.shown_vision().ok()?.ours();
            let index = self.layer_engaged();
            let text = self.combat_rows.land_marker(head, document, viewer, id, index, self.counter_view.settings.nato, repaint())?;
            return Some((text, self.shown_rect(layer, rect), None));
        }
        let naval_hit = match target {
            Some(MapHit::Combat(index)) => Some(&self.counter_report.combat_hits[index]),
            Some(MapHit::NavalObserver(index)) => {
                Some(&self.counter_report.naval_marker_hovers[index])
            }
            _ => None,
        }
        .and_then(|hit| match hit.selection {
            Selection::Naval(id) => Some((id, hit.rect)),
            _ => None,
        });
        if let Some((id, rect)) = naval_hit {
            let viewer = self.shown_vision().ok()?.ours();
            let index = self.layer_engaged();
            let text = self.combat_rows.naval_marker(head, document, viewer, id, index, repaint())?;
            return Some((text, self.shown_rect(layer, rect), None));
        }
        if let Some(hit) = self.counter_report.land_hovers.iter().rev().find(|hit| {
            hit.contains(local)
                && matches!(target, Some(MapHit::Unit(index))
                if land_hover_matches_unit(hit, &self.counter_report.unit_hits[index]))
        }).cloned()
        {
            let vision = self.shown_vision().ok()?;
            let inputs = self.hover_inputs(document, &vision, ctx);
            let key = inputs.key(hover_rows::What::Land(hit.clone()), [0, 0]);
            let text = self.hover_rows.ask(hover_rows::Family::Counters, head, key, |caches| inputs.land(caches, hit.clone()))?;
            let text = if hit.ours
                && !hit.hidden
                && !hit.railway_gun
                && hit.members.len() == 1
                && hit.control
                    == viewer_native_gui::counter_hovers::land::CounterControl::Normal
            {
                self.combat_rows.division_panel(head, document, text, hit.members[0], repaint())
            } else {
                text
            };
            return Some((text, self.shown_rect(layer, hit.rect), None));
        }
        if let Some(hit) = self
            .counter_report
            .task_force_hovers
            .iter()
            .rev()
            .find(|hit| {
                hit.contains(local)
                    && matches!(target, Some(MapHit::Unit(index))
                if index == hit.unit_hit && hit.matches(&self.counter_report.unit_hits[index]))
            })
            .cloned()
        {
            if !hit.supported {
                return None;
            }
            let vision = self.shown_vision().ok()?;
            let inputs = self.hover_inputs(document, &vision, ctx);
            let key = inputs.key(hover_rows::What::TaskForce(hit.clone()), [0, 0]);
            let text = self.hover_rows.ask(hover_rows::Family::Counters, head, key, |caches| inputs.task_force(caches, hit.clone()))?;
            return Some((text, self.shown_rect(layer, hit.rect), None));
        }
        if let Some(hit) = self.counter_report.task_force_port_hovers.iter().enumerate().rev()
            .find(|(hover_index, hit)| hit.contains(local) && hit.has_tooltip()
                && self.counter_report.unit_hits.get(hit.unit_hit).is_some_and(|unit| hit.matches(unit))
                && (matches!(target, Some(MapHit::Unit(index)) if index == hit.unit_hit)
                    || matches!(target, Some(MapHit::PortTooltip(index)) if index == *hover_index)))
            .map(|(_, hit)| hit.clone())
        {
            if !hit.supported { return None; }
            let vision = self.shown_vision().ok()?;
            let inputs = self.hover_inputs(document, &vision, ctx);
            let key = inputs.key(hover_rows::What::Port(hit.clone()), [0, 0]);
            let text = self.hover_rows.ask(hover_rows::Family::Counters, head, key, |caches| inputs.port(caches, hit.clone()))?;
            return Some((text, self.shown_rect(layer, hit.rect), None));
        }
        if let Some(MapHit::Pin(index)) = target {
            let (theatre, rect) = {
                let hit = self.counter_report.faction_pin_hovers.get(index)?;
                (hit.theatre, hit.rect)
            };
            let vision = self.shown_vision().ok()?;
            let inputs = self.hover_inputs(document, &vision, ctx);
            let key = inputs.key(hover_rows::What::FactionTheatre { faction: theatre.0, ordinal: theatre.1 }, [0, 0]);
            let text = self.hover_rows.ask(hover_rows::Family::Counters, head, key, |_| inputs.faction_theatre(theatre.0, theatre.1))?;
            return Some((text, self.shown_rect(layer, rect), None));
        }
        if target.is_some() {
            return None;
        }
        match self.model_at(document, point, false).map(|picked| picked.map(|picked| unit_pick::location(&picked.candidates, &picked.divisions, picked.unordered))) {
            Ok(None) => {}
            Ok(Some(Ok(province))) => {
                let vision = self.shown_vision().ok()?;
                let inputs = self.hover_inputs(document, &vision, ctx);
                let key = inputs.key(hover_rows::What::Location(province), [0, 0]);
                let text = self.hover_rows.ask(hover_rows::Family::Counters, head, key, |_| inputs.location(province))?;
                return Some((text, [0.0, 0.0, extent[0], extent[1]], None));
            }
            Ok(Some(Err(why))) | Err(why) => {
                let mut text = Tooltip::default();
                text.refused.insert(why.to_owned(), 1);
                return Some((Arc::new(text), [0.0, 0.0, extent[0], extent[1]], None));
            }
        }
        let view = self.last_view.as_ref()?;
        let routes = self.open_map().and_then(|side| side.products().routes.as_deref()).map(|(_, routes)| Arc::clone(routes));
        let route_lines: Vec<_> = routes
            .as_ref()
            .filter(|_| self.counter_view.visibility.trade_routes)
            .map(|routes| {
                viewer_gpu::ribbon_content::trade_route_hit(
                    &routes.field.trade_route_hovers,
                    view.camera.eye(),
                    view.camera.ray(point.map(|v| v * view.ui_scale), view.viewport),
                    document.map.width as f32,
                )
                .into_iter()
                .filter_map(|line| routes.field.trade_route_lines.get(line as usize).copied())
                .collect()
            })
            .unwrap_or_default();
        let province = match pick(
            &view.camera,
            point.map(|v| v * view.ui_scale),
            view.viewport,
            &document.map,
            document.assets.heightmap_texels(),
        ) {
            Ok(province) => province?,
            Err(reason) => {
                let mut text = Tooltip::default();
                text.refused.insert(reason, 1);
                return Some((Arc::new(text), [0.0, 0.0, extent[0], extent[1]], None));
            }
        };
        let vision = self.shown_vision().ok()?;
        let mode = self.shown_mode().clone();
        let counters = &document.content.counters;
        let region = picker::picks_region(counters.kinds.get(&province).copied(), counters.region(province));
        let mut mode_hover = picker::mode_hover(&mode, region, document.map_modes.defines.opinion_thresholds(), || self.combat_rows.infrastructure(head, document, province, repaint()));
        if let viewer_counter_products::map::province_tooltips::ModeHover::Terrain { region } = mode_hover {
            let text = if route_lines.is_empty() {
                self.combat_rows.terrain(head, document, province, &vision, repaint())?
            } else {
                let inputs = self.hover_inputs(document, &vision, ctx);
                let tables = viewer_counter_products::map::province_tooltips::tables_for(&mode_hover);
                let key = inputs.key(hover_rows::What::Province { province, mode: mode_hover, routes: route_lines.clone() }, [0, 0]);
                self.hover_rows.ask_progressive(hover_rows::Family::Province, head, tables, key, |_| inputs.terrain(Arc::clone(&document.combat), province, region, route_lines))?
            };
            return Some((text, [0.0, 0.0, extent[0], extent[1]], Some(province)));
        }
        if let viewer_counter_products::map::province_tooltips::ModeHover::StrategicAir(selected) =
            &mut mode_hover
        {
            *selected = Arc::clone(self.air_selection.wings());
        }
        let mut dominance_on_demand = None;
        if let viewer_counter_products::map::province_tooltips::ModeHover::StrategicNavy(sources)
        | viewer_counter_products::map::province_tooltips::ModeHover::SeaRegion(sources) = &mut mode_hover
        {
            match self.overlay_tables.as_ref() {
                Some(tables) => match tables.prepared_naval_dominance_sources() {
                    Some(prepared) => *sources = prepared,
                    None => dominance_on_demand = Some(Arc::clone(&document.content)),
                },
                None => *sources = Arc::new(Err("naval dominance sources: the overlay's tables at the head are loading".into())),
            }
        }
        let inputs = self.hover_inputs(document, &vision, ctx);
        let (selected, rosters) = (self.unit_selection.ordered_units(), document.playback.roster_sampler());
        let key = inputs.key(hover_rows::What::Province { province, mode: mode_hover.clone(), routes: route_lines.clone() }, [hover_rows::id(selected), hover_rows::id(&rosters)]);
        let progressive = !matches!(mode_hover, viewer_counter_products::map::province_tooltips::ModeHover::Nothing);
        let text = if progressive {
            let tables = viewer_counter_products::map::province_tooltips::tables_for(&mode_hover);
            self.hover_rows.ask_progressive(hover_rows::Family::Province, head, tables, key, |caches| inputs.province(caches, province, mode_hover, dominance_on_demand, route_lines, Arc::clone(selected), rosters))?
        } else {
            self.hover_rows.ask(hover_rows::Family::Province, head, key, |caches| inputs.province(caches, province, mode_hover, dominance_on_demand, route_lines, Arc::clone(selected), rosters))?
        };
        Some((text, [0.0, 0.0, extent[0], extent[1]], Some(province)))
    }

    pub(crate) fn window_frame(
        &mut self,
        ctx: &egui::Context,
        room: egui::Rect,
        lay: &mut dyn Lay,
        state: Option<&eframe::egui_wgpu::RenderState>,
        document: &mut Document,
    ) -> (bool, Shown<'static>) {
        let result = match state {
            Some(state) => self.map_with_state(ctx, room, lay, state, document, None),
            None => Err("WGPU renderer is unavailable".to_owned()),
        };
        self.after_frame_with_visual_mods(document, result.as_ref().err());
        match result {
            Err(error) => {
                self.refuse_capture(&error, ctx);
                self.error = Some(error);
                (false, Shown::Nothing)
            }
            Ok(shown) => (self.drew_frame, shown),
        }
    }

    fn map_with_state(
        &mut self,
        ctx: &egui::Context,
        room: egui::Rect,
        lay: &mut dyn Lay,
        state: &eframe::egui_wgpu::RenderState,
        document: &mut Document,
        view_id: Option<&str>,
    ) -> Result<Shown<'static>, String> {
        let tables = document.content.tables;
        let result = engine_executable::executable_tables::scope(tables, || {
            self.draw_map(ctx, room, lay, state, document, view_id)
        });
        if (self.dashboard_map || !self.drew_frame) && self.exported.is_none() {
            self.ask_live(document);
        }
        if !self.drew_frame {
            self.silence_unshown();
        }
        result
    }

    fn layer_view(&self) -> viewer_layer_core::layers::View {
        let mut overlay = self.overlay_layers.clone();
        if self.live_map().is_some_and(viewer_playback::side::SideThread::has_lagging_scripts) {
            overlay.raids = self.graphics.counter(self.graphics.raid_icons);
            overlay.raids_hovered = true;
        }
        let view = self.last_view.as_ref().or(self.opening_view.as_ref());
        viewer_layer_core::layers::View {
            map_mode: self.map_mode.clone(),
            perspective: self.perspective.clone(),
            camera_height: view.map_or(0.0, |view| view.camera.height),
            camera: view.map(|view| view.camera.placement()),
            target: self.zoom.target(),
            viewport: view.map_or([0, 0], |view| view.viewport),
            projection: view.map_or(viewer_gpu::camera::Projection::FitHeight, |view| view.camera.defines.projection),
            fog: self.perspective.fog,
            graphics: self.graphics,
            sound: self.audio_focus && !self.muted,
            audio: self.volumes,
            overlay,
            player_counters: self.player_counters,
            selected: self.diplomatic_selected,
        }
    }

    fn side_ask(
        &mut self,
        document: &Document,
    ) -> (
        viewer_layer_core::layers::View,
        crate::playhead_host::Head,
        Option<viewer_playback::overlay::Ask>,
        Option<viewer_combat::Asking>,
    ) {
        let drawing = self.last_view.is_some() && self.picture_ready();
        let at = self.wanted_head(drawing);
        let view = self.layer_view();
        let shown_mode = match at {
            crate::playhead_host::Head::Stepped(_) => self.map_mode.clone(),
            _ => self.shown_mode().clone(),
        };
        let overlay_view = {
            let mut view = self.counter_view.clone();
            view.set_mode(&shown_mode);
            view
        };
        let overlay_view_source = match self.last_view.as_ref() {
            Some(last) => drawing.then_some(last),
            None => self.opening_view.as_ref(),
        };
        let overlay_ask = overlay_view_source.map(|last| viewer_playback::overlay::Ask {
            camera: last.camera,
            target: self.zoom.target().map(|target| target.height),
            pixels: last.viewport,
            ui_scale: last.ui_scale,
            view: overlay_view,
            rosters: document.playback.air_rosters(),
        });
        self.combat.set_playing(self.playing);
        self.combat.set_settled(self.settles_windows());
        let content_at = Arc::as_ptr(&document.content) as usize;
        if self.combat_inputs != Some(content_at) {
            self.combat_inputs = Some(content_at);
            let raids = Arc::clone(&document.icons.raids);
            self.combat.set_rule_relations(Arc::new(move |frame, rule, country| {
                viewer_unit_reads::movement_reads::rule_relation(frame, raids.movement_reads(), rule, country)
            }));
            let content = Arc::clone(&document.content);
            self.combat.set_navy_sources_of(Arc::new(move |frame, ours, region| content.naval_dominance_sources(frame, ours, region)));
        }
        let combat_ask = self.combat.asking(&document.combat, &document.playback.roster_sampler(), &self.perspective, self.counter_view.settings.nato);
        self.overlay_asked = overlay_ask.as_ref().map(|ask| ask.shown(&document.content.counters.defines));
        (view, at, overlay_ask, combat_ask)
    }

    fn opening_still_hour(&mut self) -> Option<replay_data::Hour> {
        if self.shown_whole
            || !self.playing
            || self.hosted.is_some()
            || self.dashboard_map
            || self.tile_map
            || self.saves_a_frame()
            || self.options.window_dump
        {
            self.opening_hour = None;
            return None;
        }
        let head = self.playhead?;
        let epoch = self.playhead_map.as_ref().map(|side| side.clock().epoch());
        let held = match self.opening_hour {
            Some((branch, held_epoch, hour))
                if !self.seek_owed
                    && branch == head.branch
                    && held_epoch == epoch
                    && hour <= head.hour =>
            {
                hour
            }
            _ => {
                self.opening_hour = Some((head.branch, epoch, head.hour));
                head.hour
            }
        };
        Some(held)
    }

    fn wanted_head(&mut self, drawing: bool) -> crate::playhead_host::Head {
        if let Some(hour) = self.opening_still_hour() {
            return crate::playhead_host::Head::Sample(hour, true);
        }
        let sample = self.head_sample().map(|sample| (sample.hour(), sample.playing || self.scrubbing));
        head_wanted(self.capture.as_ref().map(|capture| capture.paced), self.playhead.map(|head| head.hour), self.options.window_dump, drawing, sample)
    }

    fn ask_live(&mut self, document: &Document) {
        if self.playhead_map.is_none() {
            return;
        }
        let (view, at, overlay_ask, combat_ask) = self.side_ask(document);
        if !matches!(at, crate::playhead_host::Head::Stepped(_))
            && let Some(side) = self.playhead_map.as_ref()
        {
            side.ask(view, at, overlay_ask, combat_ask);
        }
    }

    fn draw_map(
        &mut self,
        ctx: &egui::Context,
        room: egui::Rect,
        lay: &mut dyn Lay,
        state: &eframe::egui_wgpu::RenderState,
        document: &mut Document,
        view_id: Option<&str>,
    ) -> Result<Shown<'static>, String> {
        let _other_cost = replay_frame::cpu::scope("frame.refresh", Some("other"));
        let initial_load = !self.shown_whole && !self.dashboard_map;
        let whole = self.options.window_dump || self.capture.as_ref().is_some_and(|capture| !capture.paced);
        let _art = (whole || initial_load).then(viewer_native_gui::native_resources::SynchronousWindowArt::enter);
        let _budget = viewer_runtime::frame_budget::begin(!(whole || initial_load));
        let map_timer = Instant::now();
        self.begin_map_frame();
        let mut laps = self
            .laps
            .take()
            .unwrap_or_else(|| Laps::new(Duration::ZERO));
        laps.lap("before_map");
        viewer_unit_reads::counter_move::take_profile();
        if profiling() {
            static ADAPTER_ONCE: std::sync::Once = std::sync::Once::new();
            shader_pipeline::gpu::stats::mark_window_thread();
            let info = state.adapter.get_info();
            ADAPTER_ONCE.call_once(|| {
                profile_print(format!("PROFILE adapter {} {:?}", info.name, info.backend));
            });
        }
        let wall_clock = self
            .profile_playback
            .sample(Instant::now)
            .filter(|_| self.profile_playback.wall_active());
        if self.capture.is_none() || wall_clock.is_some() {
            let (now, elapsed) = wall_clock.map_or_else(
                || {
                    let now = Instant::now();
                    (now, now.duration_since(self.last_step).as_secs_f64())
                },
                |clock| (clock.now, clock.seconds),
            );
            self.last_step = now;
            if self.hosted.is_some() {
                if let Some(side) = &self.playhead_map {
                    side.clock().follow_rate();
                }
            } else if let Some(head) = self.playhead
                && let Some((_, last)) = document.playback.range(head.branch)
            {
                self.tick_playhead(elapsed, last);
            }
            if self.playing {
                ctx.request_repaint();
            }
        }
        if self.last_view.is_none() && self.opening_view.is_none() {
            let pane = room.size();
            if pane.x > 0.0 && pane.y > 0.0 {
                self.known_pane_size = Some((pane, ctx.pixels_per_point()));
            }
            self.opening_view = self.compute_opening_view(document, ctx);
        }
        self.follow_content(Arc::as_ptr(&document.content));
        self.follow_branch();
        if !self.playhead_opened
            && let Some(clock) = self.playhead
        {
            self.playhead_opened = true;
            self.playhead_for = Some(clock.branch);
            let at = crate::playhead_host::At { branch: clock.branch, hour: clock.hour, fraction: clock.fraction, playing: self.playing, speed: self.speed };
            if let Some(hosted) = &mut self.hosted {
                hosted.opening = hosted.followed.map(|sample| sample.generation);
            }
            let ctx = ctx.clone();
            let initial_view = self.layer_view();
            let opened = crate::playhead_host::open_document_with_view(document, Some(at), initial_view, self.orders_policy(), move || ctx.request_repaint());
            match opened {
                Ok(opening) => self.playhead_opening = Some(opening),
                Err(error) => self.playhead_refused = Some(refusal(&error)),
            }
        }
        if let Some(made) = self.playhead_opening.as_ref().and_then(crate::playhead_host::Opening::poll) {
            self.playhead_opening = None;
            let wake: Arc<dyn Fn() + Send + Sync> = {
                let ctx = ctx.clone();
                Arc::new(viewer_runtime::worker_priority::waking(move || ctx.request_repaint()))
            };
            match made.and_then(|side| viewer_playback::side::SideThread::new(side, wake)) {
                Ok(side) if self.playhead.is_some_and(|clock| side.branch().is_some_and(|branch| branch != clock.branch)) => {
                    self.drop_later(side);
                    self.playhead_opened = false;
                }
                Ok(side) => {
                    if self.rendered.is_some() && !self.chrome_hidden {
                        self.head_rows.open_clicks(side.views());
                    }
                    self.presented.reopened = true;
                    self.playhead_refused = None;
                    self.side_opened(side);
                }
                Err(_) if self.playhead.is_some_and(|clock| Some(clock.branch) != self.playhead_for) => self.playhead_opened = false,
                Err(error) => self.playhead_refused = Some(refusal(&error)),
            }
        }
        let mut shown_head = self.take_frame_head();
        let taken = shown_head.map(|head| head.hour).filter(|_| !self.saves_a_frame());
        if let Some(side) = self.playhead_map.as_ref() {
            side.views().show_through(taken);
        }
        self.hover_rows.playing = self.playing && !self.saves_a_frame();
        let hover_settled = self.saves_a_frame()
            || (ctx.input(|i| i.pointer.hover_pos()).is_some()
                && self.playhead_map.as_ref().is_some_and(|side| {
                    side.on_screen().is_some_and(|on| !on.composing && self.playhead.is_some_and(|p| on.drawn == Some(p.hour)))
                }));
        if self.for_export() || self.scrubbing {
            for _ in 0..2 {
                self.hover_rows.end_frame(false);
            }
        } else if !self.hover_rows.playing
            && !self.zoom_moving
            && hover_settled
            && let Some(head) = self.rows_head()
        {
            let mode = self.shown_mode().clone();
            let prepare = matches!(
                mode,
                viewer_map_modes::map_mode::MapMode::Stock(
                    viewer_map_modes::map_mode::Stock::Default
                        | viewer_map_modes::map_mode::Stock::States
                )
            )
            .then(|| Arc::new(document.counter_content.province_hover.clone()) as Arc<dyn hover_rows::Prepare>);
            self.hover_rows.prepare(hover_rows::Family::Province, &head, picker::mode_hover_tables(&mode), prepare);
            self.combat_rows.prepare(&head, &mode);
        }
        laps.lap("refresh_clock_and_content");
        let mut full_map_upload_busy = false;
        let prof_hm = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
        let hm_t0 = prof_hm.then(Instant::now);
        let mut hm_window_ms = 0.0f64;
        let mut hm_settle_ms = 0.0f64;
        let mut hm_upload_ms = 0.0f64;
        let mut hm_install_ms = 0.0f64;
        let mut hm_wait_ov_ms = 0.0f64;
        if self.playhead_map.is_some() {
            let drawing = self.last_view.is_some() && self.picture_ready();
            let at = self.wanted_head(drawing);
            let for_export = self.for_export();
            let stepped = (!for_export && matches!(at, crate::playhead_host::Head::Stepped(_))).then(|| self.side_ask(document));
            let live_ask = (!for_export && stepped.is_none() && self.hosted.is_some() && !self.dashboard_map && matches!(at, crate::playhead_host::Head::Sample(..)))
                .then(|| self.side_ask(document));
            let wanted = builds_warnings(self.diagnostics_shown(), self.capture.as_ref());
            let saved = self.saves_a_frame();
            let for_export = self.for_export();
            let camera_can_present_base = self.camera_can_present_base();
            let camera_moving = self.zoom_moving
                || self.mode_transition.is_some()
                || self.camera_mode != CameraMode::Map
                || self.last_view.as_ref().is_some_and(|view| view.camera.free().is_some())
                || camera_can_present_base;
            let whole_upload = saved || for_export || (!self.playing && !camera_moving);
            if !saved && !for_export && self.mode_transition.is_some() && self.graphics.weather {
                let wake = ctx.clone();
                document.content.weather_effects.warm(move || wake.request_repaint());
            }
            let mut installed = None;
            let mut withdrawn = false;
            let mut unsettled = None;
            {
                let presentation = Arc::clone(&self.counter_view.presentation);
                let side = self.playhead_map.as_mut().expect("the map's side is open");
                let settle_saved = saved && (stepped.is_some() || !(side.has_lagging_buildings() || side.has_lagging_scripts()));
                let hm_tw = prof_hm.then(Instant::now);
                let window = if for_export {
                    Some(side.window_blocking())
                } else {
                    match (stepped, live_ask) {
                        (Some((view, crate::playhead_host::Head::Stepped(hour), overlay_ask, combat_ask)), _) => {
                            side.ask(view, crate::playhead_host::Head::Stepped(hour), overlay_ask, combat_ask);
                            side.stepped_window(hour)
                        }
                        (_, Some((view, at @ crate::playhead_host::Head::Sample(hour, playing), overlay_ask, combat_ask))) => {
                            let serial = side.ask_serial(view, at, overlay_ask, combat_ask);
                            let settled = side.on_screen().is_some_and(|on| {
                                !on.composing && on.drawn == Some(hour) && (playing || on.epoch == side.clock().epoch())
                            });
                            let wait = if settled || (playing && !self.scrubbing) || (drawing && camera_moving) {
                                Duration::ZERO
                            } else if !playing && !self.scrubbing && !camera_moving {
                                Duration::from_millis(45)
                            } else {
                                Duration::from_millis(4)
                            };
                            side.window_for(serial, wait)
                        }
                        _ => side.window(),
                    }
                };
                laps.lap("refresh_window_poll");
                if let Some(mut window) = { window } {
                    if let Some(t) = hm_tw {
                        hm_window_ms = t.elapsed().as_secs_f64() * 1000.0;
                    }
                    let hm_ts = prof_hm.then(Instant::now);
                    if settle_saved && window.side().failure().is_none() {
                        let hour = window.side().last_frame().head;
                        unsettled = settle_models(window.side_mut(), hour, Duration::from_secs(120))
                            .and_then(|()| settle_plan(window.side_mut(), hour, Duration::from_secs(120)))
                            .err()
                            .map(|why| format!("A saved frame draws the models and plan of its own hour {hour}: {why}"));
                    }
                    if let Some(t) = hm_ts {
                        hm_settle_ms = t.elapsed().as_secs_f64() * 1000.0;
                    }
                    if let Some(scene) = self.scene.as_mut() {
                        let _f1 = initial_load.then(|| viewer_runtime::load_record::stage("frame1.upload"));
                        let upload_start = Instant::now();
                        let gpu_before = shader_pipeline::gpu::stats::peek();
                        let mut gpu = viewer_layer_core::layers::Gpu { device: &state.device, queue: &state.queue, scene, content: &document.content, counter_gui: &document.icons.counters.gui, whole: whole_upload };
                        laps.lap("refresh_before_window_upload");
                        window.upload(&mut gpu);
                        hm_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;
                        laps.lap("refresh_window_upload");
                        if shader_pipeline::gpu::stats::peek() != gpu_before {
                            self.full_upload_seq = self.full_upload_seq.wrapping_add(1);
                        }
                        if upload_start.elapsed() >= Duration::from_micros(400) || window.side().has_carried_uploads() {
                            full_map_upload_busy = true;
                        }
                        if window.side().has_carried_uploads() {
                            ctx.request_repaint();
                        }
                    }
                    window.take(viewer_playback::side::Wants { warnings: wanted, highlight: self.highlight_wanted });
                    withdrawn = window.take_overlay_withdrawal();
                    if let Some(made) = window.take_overlay() {
                        let made = made.into_inner();
                        if !Arc::ptr_eq(&presentation, &made.on) {
                            presentation.take_memory(&made.on);
                        }
                        installed = Some(made);
                    }
                    if let Some(made) = window.take_combat() {
                        self.combat.offer(made.into_inner());
                    }
                }
                let hm_tov = prof_hm.then(Instant::now);
                if installed.is_none()
                    && !withdrawn
                    && self.rendered.is_none()
                    && !self.playing
                    && !self.scrubbing
                    && self.exported.is_none()
                    && !camera_can_present_base
                    && !matches!(at, crate::playhead_host::Head::Sample(_, true))
                    && (self.overlay_frame.is_none()
                        || (side.has_campaign_scripts()
                            && !side.scripts_overlay_matches(self.overlay_tables.as_deref())))
                    && side.products().overlay_coming()
                    && !side.composing()
                    && side.products().applied.is_some()
                    && let Some(made) = side.wait_overlay(Duration::from_millis(45))
                {
                    let made = made.into_inner();
                    if !Arc::ptr_eq(&presentation, &made.on) {
                        presentation.take_memory(&made.on);
                    }
                    installed = Some(made);
                }
                if let Some(t) = hm_tov {
                    hm_wait_ov_ms = t.elapsed().as_secs_f64() * 1000.0;
                }
                if side.products().missed.is_some() {
                    ctx.request_repaint();
                }
                if let Some(why) = side.take_refusal() {
                    unsettled = Some(format!("A saved frame draws its own hour whole: {why}"));
                }
            }
            laps.lap("refresh_window_products");
            if withdrawn {
                self.forget_overlay();
            }
            if let Some(made) = installed {
                self.install_overlay(made, &document.playback.recording().gaps());
            }
            if let Some(side) = live_of(&self.playhead_map) {
                self.overlay_hour = side.products().overlay_hour;
            }
            laps.lap("refresh_overlay_install");
            if let Some(why) = unsettled {
                self.refused_frame(why, ctx)?;
                self.rendered = None;
                ctx.request_repaint();
                return Ok(Shown::Nothing);
            }
            if self.playing
                && !saved
                && let Some(covered) = live_of(&self.playhead_map).and_then(|side| side.products().overlay_hour)
            {
                shown_head = shown_head.map(|head| viewer_native_gui::frame_head::shown(head, Some(covered)));
            }
            if let Some(scene) = self.scene.as_mut() {
                let side = self.playhead_map.as_mut().expect("the map's side is open");
                let written = self.playhead.map(|head| head.hour).filter(|_| !saved);
                let install_start = Instant::now();
                let gpu_before = shader_pipeline::gpu::stats::peek();
                let mut gpu = viewer_layer_core::layers::Gpu { device: &state.device, queue: &state.queue, scene, content: &document.content, counter_gui: &document.icons.counters.gui, whole: whole_upload };
                laps.lap("refresh_before_side_install");
                side.install(&mut gpu, written);
                hm_install_ms = install_start.elapsed().as_secs_f64() * 1000.0;
                laps.lap("refresh_side_install");
                if shader_pipeline::gpu::stats::peek() != gpu_before {
                    self.full_upload_seq = self.full_upload_seq.wrapping_add(1);
                }
                if install_start.elapsed() >= Duration::from_micros(400) {
                    full_map_upload_busy = true;
                }
                if let Some(installed) = side.installed_through()
                    && shown_head.is_some_and(|head| head.hour > installed)
                {
                    shown_head = Some(viewer_gpu::icon_tracks::Head { hour: installed, fraction: 0.0 });
                }
                side.views().show_through(written.or(taken));
            }
            if let Some(retired) = self.combat.take_retired() {
                self.retire(retired);
            }
            if let Some(battles) = self.playhead_map.as_ref().and_then(|side| side.products().battles.as_deref().cloned()) {
                self.battles = battles;
            }
        }
        let pinned = self.capture.as_ref().and_then(|capture| capture.pinned);
        let raster = match pinned {
            Some(_) => Raster::direct(self.options.ui_scale.unwrap_or(1.0)),
            None => {
                Self::watch_monitors(&mut self.monitor_seen, ctx);
                let setting = self.ui_scale;
                let (matched, _) = Self::match_game(&mut self.match_game, document);
                match setting {
                    Setting::Manual(scale) => Raster::direct(scale),
                    Setting::MatchGame => *matched,
                }
            }
        };
        let ui_scale = raster.ui_scale;
        self.interface_points =
            ui_scale_points(1.0, raster.screen_scale(), ctx.pixels_per_point());
        let size = room.size();
        if size.x > 0.0 && size.y > 0.0 {
            self.known_pane_size = Some((size, ctx.pixels_per_point()));
        }
        if size.x <= 0.0 || size.y <= 0.0 {
            self.rendered = None;
            if self.capture.is_some() {
                ctx.request_repaint();
            }
            self.wait_to_draw(document.playback.hour(), || format!("its map had no area to draw in ({} by {} points)", size.x, size.y), ctx)?;
            return Ok(Shown::Nothing);
        }
        let pixels = match pinned {
            Some((size, _)) => size,
            None => raster.target([
                (size.x * ctx.pixels_per_point()).round() as u32,
                (size.y * ctx.pixels_per_point()).round() as u32,
            ]),
        };
        {
            laps.lap("refresh_raster");
            let _lap = replay_frame::cpu::scope("frame.refresh.counters", Some("other"));
            let left_out = self.overlay_tables.as_ref().map(|tables| tables.counters().left_out()).unwrap_or_default();
            let (published, draws) = match &self.overlay_layered {
                Some((published, draws)) => (published.clone(), *draws),
                None => self.playhead_map.as_ref().map(|side| (side.products().counters.clone(), side.products().counter_kinds)).unwrap_or_default(),
            };
            self.counter_view.presentation.counters.lock().unwrap_or_else(|error| error.into_inner()).set_layered(published, draws, left_out);
        }
        laps.lap("refresh_counter_publish");
        let map_error = self.map_error_of(document);
        self.hour_error(map_error, ctx);
        if let Some(error) = self.map_error.clone() {
            self.rendered = None;
            return Ok(Shown::Error { text: error, ink: self.overlay_style.error_ink });
        }
        let orders_owed = self.orders_owed();
        let buildings_owed = self.buildings_owed();
        let picture_ready = self.picture_ready();
        let keep_camera_live = pinned.is_none() && self.camera_can_present_base();
        if keep_camera_live && (orders_owed || buildings_owed) {
            if profiling() {
                profile_print(format!("PROFILE camera_base frame {} mode={:?} orders={orders_owed} buildings={buildings_owed}", self.profile_frame, self.camera_mode));
            }
            ctx.request_repaint();
        }
        if !picture_ready || (!keep_camera_live && (orders_owed || buildings_owed)) {
            if profiling() {
                profile_print(format!(
                    "PROFILE no_map frame {} mode={:?} picture={picture_ready} orders={orders_owed} buildings={buildings_owed} camera_base={keep_camera_live}",
                    self.profile_frame, self.camera_mode,
                ));
            }
            let asked = self.playhead.map_or_else(|| document.playback.hour(), |head| head.hour);
            self.wait_to_draw(asked, || {
                if buildings_owed {
                    "the map and its independently published layers did not show the requested hour"
                } else if orders_owed {
                    "the map and Orders did not show the requested hour"
                } else {
                    "no picture of it was composed"
                }.to_owned()
            }, ctx)?;
            self.rendered = None;
            ctx.request_repaint();
            let held = self.kept_picture();
            if held.is_some() {
                self.place_picture();
            }
            return Ok(Shown::Waiting { held, spinner: self.shows_own_loading() });
        }
        self.follow_continuity(&document.playback.recording().gaps());
        if self.warming {
            self.rendered = None;
            return Ok(Shown::Nothing);
        }
        let (stale_hour, perspective) = match self.live_map() {
            Some(side) => (side.composing(), side.on_screen().map_or_else(|| self.perspective.clone(), |_| side.view().perspective.clone())),
            None => (false, self.perspective.clone()),
        };
        if stale_hour && profiling() {
            profile_print(format!("PROFILE stale_hour frame {}", self.profile_frame));
        }
        let mode = self.shown_mode().clone();
        self.counter_view.set_mode(&mode);
        if let Some(t0) = hm_t0 {
            let tot = t0.elapsed().as_secs_f64() * 1000.0;
            if tot >= 3.5 {
                eprintln!(
                    "[PROF hour-misc] {:.1}ms (win={:.1} settle={:.1} upload={:.1} wait_ov={:.1} install={:.1})",
                    tot, hm_window_ms, hm_settle_ms, hm_upload_ms, hm_wait_ov_ms, hm_install_ms
                );
            }
        }
        laps.lap("hour_misc");
        drop(_other_cost);
        let _other_cost = replay_frame::cpu::scope("frame.camera", Some("other"));
        let build_warnings = builds_warnings(self.diagnostics_shown(), self.capture.as_ref());
        let slot = lay.slot(size);
        let rect = slot.rect;
        let map_size = MapSize::of(&document.map);
        if !self.camera_manual {
            self.camera = None;
        }
        let mut defines = document.map_defines;
        if let Some(projection) = self.export_projection {
            defines.projection = projection;
        } else if pinned.is_none() && !self.for_export() {
            defines.projection = viewer_gpu::camera::Projection::ReferenceHeight(1080.0 * ctx.pixels_per_point());
        }
        if pinned.is_none() && !self.saves_a_frame() && self.camera_mode == CameraMode::Walk {
            let _figure = viewer_runtime::profiling::thread_span("walk_figure_request");
            let head = head_rows::head(live_of(&self.playhead_map));
            let branch = head_rows::branch(live_of(&self.playhead_map), document);
            let ours = self.shown_vision().ok().map(|vision| vision.ours());
            if let Some(ours) = ours
                && let Some(hour) = self.head_rows.walk_hour(head)
            {
                let key = (branch, hour, perspective.clone());
                let read = &mut self.head_rows;
                let weak = Arc::downgrade(&document.content);
                let wake = ctx.clone();
                self.walk.sample_figure(
                    key,
                    || {
                        let entity = read.walk(head, None, |frame| document.unit_models.infantry_entity(frame, ours))?;
                        Some(Box::new(move || {
                            let content = weak.upgrade().ok_or_else(|| "the walk recording closed".to_owned())?;
                            content.unit_models.bake_infantry(entity?)
                        }))
                    },
                    move || wake.request_repaint(),
                );
            }
        }
        let mut camera = match self.camera {
            Some(placement) => placement.on(map_size, defines),
            None => self.opening_camera(document, defines, pixels),
        };
        let camera = &mut camera;
        let held_pointer = self.input.captured();
        let placed_walk = pinned.is_some() && self.walk.placed();
        let interface_visible = pinned.is_none()
            && (self.camera_mode == CameraMode::Map
                || self.start_pick.choosing()
                || self.free_overlays);
        let find_typing = interface_visible && !self.picker.hidden && self.picker.find.typing();
        let mut controls = if pinned.is_some() {
            let time = self.capture.as_ref().and_then(|capture| capture.time);
            self.walk
                .placed_frame(time.unwrap_or(0.0))
                .unwrap_or_default()
        } else {
            let (events, focused, modifiers) =
                ctx.input(|input| (input.events.clone(), input.focused, input.modifiers));
            self.input.frame(crate::controls::Window {
                events: &events,
                focused: focused && !find_typing,
                modifiers,
                now: Instant::now(),
            })
        };
        controls.keys = self.keys.clone();
        if pinned.is_none()
            && !self.dashboard_map
            && controls.pressed_any(&self.keys.chords(crate::keys::CAMERA_NEXT))
        {
            self.set_camera_mode(self.camera_mode.next(), self.free_overlays, ctx);
        }
        let free_mode = self.camera_mode != CameraMode::Map
            && !self.start_pick.choosing()
            && (pinned.is_none() || placed_walk || self.options.fly.is_some());
        let interface = match pinned {
            Some(_) if free_mode => self.options.free_overlays.unwrap_or(false),
            Some((_, Some(placement))) if placement.pose != Pose::Map => {
                self.options.free_overlays.unwrap_or(false)
            }
            Some(_) => true,
            None => !free_mode || self.free_overlays,
        };
        let map_layers = pinned.is_none() || interface;
        let scale = ctx.pixels_per_point() / raster.stretch;
        let frame_point = |position: egui::Pos2| {
            [
                (position.x - rect.left()) * scale,
                (position.y - rect.top()) * scale,
            ]
        };
        let extent = ui_scale_extent(pixels, ui_scale);
        self.window_layout = if interface {
            let viewport = extent.map(|value| value as u32);
            Some(document.icons.counters.window_cache.at(viewport).map_err(|error| error.to_string())?)
        } else {
            None
        };
        let owner = ctx
            .data(|data| data.get_temp::<egui::Id>(egui::Id::new(MAP_INPUT_OWNER)));
        let takes_keys = takes_map_keys(self.dashboard_map, owner, slot.id, slot.hovered);
        let escape = takes_keys && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let find_visible = interface && !self.picker.hidden && self.picker.find.open;
        if escape && !held_pointer && !self.start_pick.choosing() && !find_visible {
            if self.combat.tactics_open {
                self.combat.tactics_open = false;
                self.escape_kept = true;
            } else {
                let open = self.combat.is_open();
                self.combat.close();
                let units = self.unit_selection.clear();
                let ground = self.ground_selection.take().is_some();
                let air = self.air_selection.clear();
                let fleets = self.fleet_selection.clear();
                self.escape_kept |= open || units || ground || air || fleets;
            }
        }
        self.escape_kept |= escape && (held_pointer || self.start_pick.choosing());
        self.escape_find |= escape && find_visible;
        let paused_motion = self.paused_motion();
        let presentation_time = self
            .capture
            .as_ref()
            .and_then(|capture| capture.time)
            .map_or_else(|| self.started.elapsed().as_secs_f64(), f64::from);
        let animation_time = presentation_time as f32;
        let ambient_time = self.ambient_time_at(presentation_time);
        let prepared = self.combat_prepared().map_err(|error| error.to_string())?;
        let combat_geometry = self
            .combat
            .draw(&document.combat, prepared, extent, false, animation_time, false, None)
            .map_err(|error| error.to_string())?;
        let painted = self.combat_painted.clone();
        let over_window = |at: [f32; 2]| combat_geometry.as_ref().is_some_and(|window| window.contains(at)) || painted.contains(at);
        let point = profile_hover_point(
            slot.hover_pos
                .or(slot.pointer_pos)
                .map(frame_point),
            self.options.profile_pointer,
            profiling() || self.options.playback_cost_end.is_some(),
            pixels,
            ui_scale,
        );
        let reaches = interface && (!free_mode || !self.input.captured());
        let ((changes, change_modifiers), held, input_time) =
            ctx.input(|input| (pointer_changes::changes(input), input.pointer.primary_down(), input.time));
        let frame_modifiers = ctx.input(|input| input.modifiers);
        let modifiers_at = |order: usize| change_modifiers.get(order).copied().unwrap_or(frame_modifiers);
        let on_map = |pos: egui::Pos2| {
            slot.interact_rect.contains(pos)
                && ctx.layer_id_at(pos) == Some(slot.layer)
        };
        let admitted = |button: egui::PointerButton| -> Vec<(usize, egui::Pos2, bool)> {
            changes
                .iter()
                .enumerate()
                .filter_map(|(order, &(pos, change))| {
                    let (which, pressed) = change?;
                    (which == button && (!pressed || on_map(pos))).then_some((order, pos, pressed))
                })
                .collect()
        };
        let primary = if reaches {
            admitted(egui::PointerButton::Primary)
        } else {
            Vec::new()
        };
        let secondary = if reaches {
            admitted(egui::PointerButton::Secondary)
        } else {
            Vec::new()
        };
        let interface_at = |pos: egui::Pos2| to_interface(frame_point(pos), ui_scale);
        let gui_input = Some(reaches.then(|| {
            use viewer_native_gui::native_gui::pointer::{Button, Input, Place};
            Input {
                place: point.map(Place::new),
                buttons: primary
                    .iter()
                    .map(|&(order, pos, pressed)| Button {
                        down: pressed,
                        place: Some(Place::new(interface_at(pos))),
                        order,
                    })
                    .collect(),
                held,
            }
        }).unwrap_or_default());
        if takes_keys && reaches {
            let filter = if !free_mode {
                CameraKeyFilter::default()
            } else if self.camera_mode == CameraMode::Walk {
                CameraKeyFilter::of(&self.keys, &crate::keys::WALK_IDS)
            } else if self.fly_aircraft(document).is_some() {
                CameraKeyFilter::of(&self.keys, &crate::keys::FLY_IDS)
            } else {
                CameraKeyFilter::of(&self.keys, &crate::keys::FLY_FREE_IDS)
            };
            self.confirmation_keys(ctx, document, extent, &filter);
            self.picker_keys(ctx, document, extent, &filter);
        }
        let picker_controls = if !reaches {
            Vec::new()
        } else {
            match &self.picker_controls {
                Some((drawn_at, controls)) if !self.picker.hidden && *drawn_at == extent => {
                    controls.clone()
                }
                _ => {
                    match self.draw_picker(document, extent, false, animation_time, false, None) {
                        Some(Ok(drawn)) => drawn.controls,
                        _ => Vec::new(),
                    }
                }
            }
        };
        let stack = self.picker.stack.clone();
        let window_drawn_at = |at: [f32; 2]| combat_geometry.as_ref().is_some_and(|window| window.drawn_at(at));
        let picker_placed_at = |at: [f32; 2]| {
            picker_controls
                .iter()
                .rev()
                .find(|placed| placed.contains(at))
                .filter(|placed| !window_drawn_at(at) || !stack.above(viewer_combat::stack::Pane::Window, viewer_combat::picker::pane_of(&placed.control)))
                .cloned()
        };
        let pane_at = |at: [f32; 2]| match picker_placed_at(at) {
            Some(placed) => viewer_combat::picker::pane_of(&placed.control),
            None => over_window(at).then_some(viewer_combat::stack::Pane::Window),
        };
        let picker_at = |at: [f32; 2]| picker_placed_at(at).map(|placed| placed.control);
        let holder = if self.air_orders.holding() {
            Some(Holder::Confirmation)
        } else if self.picker.holding() {
            Some(Holder::Picker)
        } else if self.combat.holding() {
            Some(Holder::Combat)
        } else {
            self.counter_selecting.map(|_| Holder::Counters)
        };
        let owner = |at: [f32; 2]| {
            if self.air_orders.over(at) {
                Some(Holder::Confirmation)
            } else if picker_at(at).is_some() {
                Some(Holder::Picker)
            } else if over_window(at) {
                Some(Holder::Combat)
            } else {
                matches!(self.map_hit(at), Some(MapHit::Unit(_))).then_some(Holder::Counters)
            }
        };
        let [picker_input, combat_input, counters_input, confirmation_input] =
            [Holder::Picker, Holder::Combat, Holder::Counters, Holder::Confirmation].map(|me| {
                gui_input
                    .as_ref()
                    .map(|input| input.shared(holder, &owner, me))
            });
        let (click_dist, click_time) = ctx
            .options(|options| {
                (options.input_options.max_click_dist, options.input_options.max_click_duration)
            });
        let mut pressed_on = self.pressed_on;
        let mut raised = Vec::new();
        let mut bare_clicks = Vec::new();
        let mut off_picker_clicks = Vec::new();
        let mut box_press = self.selection_input.press;
        let mut box_releases = Vec::new();
        let boxes_from = |at: [f32; 2]| {
            !free_mode && !self.start_pick.choosing() && owner(at).is_none() && self.map_hit(at).is_none()
        };
        for (this, &(pos, change)) in changes.iter().enumerate().filter(|_| reaches) {
            let Some((egui::PointerButton::Primary, pressed)) = change else {
                if change.is_none()
                    && let Some((_, from, _, far)) = &mut pressed_on
                {
                    *far |= pos.distance(*from) > click_dist;
                }
                if change.is_none()
                    && let Some(press) = &mut box_press
                {
                    press.moved(pos, frame_point(pos));
                }
                continue;
            };
            if pressed && !on_map(pos) {
                continue;
            }
            let at = interface_at(pos);
            if pressed {
                raised.extend(pane_at(at));
                pressed_on = Some((owner(at), pos, input_time, false));
                box_press = boxes_from(at).then(|| selection_input::BoxPress::new(pos, frame_point(pos)));
                continue;
            }
            let boxed = box_press.take();
            if let Some(press) = boxed
                && viewer_counters::box_selection::boxes(press.from_frame, frame_point(pos))
            {
                pressed_on = None;
                box_releases.push((interface_at(press.from), at, this));
                continue;
            }
            if let Some((on, from, since, far)) = pressed_on.take()
                && ((!far && pos.distance(from) <= click_dist && input_time - since <= click_time)
                    || boxed.is_some())
            {
                if on != Some(Holder::Picker) {
                    off_picker_clicks.push(this);
                }
                if on.is_none() && owner(at).is_none() {
                    bare_clicks.push((at, this));
                }
            }
        }
        if !held || !reaches {
            pressed_on = None;
            box_press = None;
        }
        self.pressed_on = pressed_on;
        if primary.iter().chain(&secondary).any(|&(_, _, pressed)| pressed) {
            self.map_keys.ring = false;
        }
        for pane in raised {
            self.picker.stack.raise(pane);
        }
        self.selection_input.press = box_press;
        let mut secondary_clicks = Vec::new();
        let mut air_order_releases = Vec::new();
        for &(order, pos, pressed) in &secondary {
            let placed = picker_placed_at(interface_at(pos));
            let at = interface_at(pos);
            let free = placed.is_none()
                && !over_window(at)
                && !self.air_orders.over(at);
            let under = self.map_hit(at).map(|hit| air_orders::Under::of(hit, &self.counter_report));
            if let Some(under) = self.air_orders.secondary(pressed, free, under) {
                air_order_releases.push((order, at, under));
            }
            if pressed {
                self.secondary_on = placed.map(|placed| placed.control);
            } else if let Some(pressed_on) = self.secondary_on.take()
                && let Some(placed) = placed.filter(|placed| placed.control == pressed_on)
                && matches!(placed.control, viewer_combat::picker::Control::Slot(_))
                && !placed.disabled
            {
                secondary_clicks.push((order, placed));
            }
        }
        if !reaches || !ctx.input(|input| input.pointer.secondary_down()) {
            self.secondary_on = None;
            self.air_orders.release();
        }
        let picker_hit = point.filter(|_| reaches).and_then(picker_at);
        let over_picker = picker_hit.is_some();
        if reaches && slot.drag_started && !over_picker {
            self.combat.start_drag(combat_geometry.as_ref(), point);
        }
        if slot.drag_stopped {
            self.combat.dragging = false;
        }
        let over_combat =
            reaches && (self.combat.dragging || over_picker || point.is_some_and(&over_window));
        self.combat.set_modifiers(frame_modifiers.shift, frame_modifiers.ctrl);
        if over_combat {
            if slot.dragged && self.combat.dragging {
                let delta = slot.drag_delta;
                self.combat
                    .drag_by([delta.x * scale / ui_scale, delta.y * scale / ui_scale]);
            }
            if let Some(side) = point.and_then(|point| {
                combat_geometry
                    .as_ref()
                    .and_then(|window| window.list_at(point))
            }) {
                let scroll = ctx.input(|input| {
                    input
                        .raw
                        .events
                        .iter()
                        .filter_map(|event| match event {
                            egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                            _ => None,
                        })
                        .sum::<f32>()
                });
                if scroll < 0.0 {
                    self.combat.scroll(side.clone(), 1, true);
                }
                if scroll > 0.0 {
                    self.combat.scroll(side, -1, true);
                }
            }
        }
        let frame_delta = self
            .camera_step
            .unwrap_or_else(|| self.last_frame.elapsed().as_secs_f32().min(1.0 / 20.0));
        self.last_frame = Instant::now();
        let owner = egui::Id::new(MAP_INPUT_OWNER);
        if slot.pressed_on {
            ctx
                .data_mut(|data| data.insert_temp(owner, slot.id));
        }
        let owns = ctx.data(|data| data.get_temp::<egui::Id>(owner)) == Some(slot.id);
        let window_focused = ctx.input(|input| input.focused);
        let focused = window_focused && (!self.dashboard_map || owns) && !find_typing;
        let pointed = slot.hovered && !over_combat;
        let mut started = false;
        let mut placement_marker = None;
        if self.start_pick.choosing() {
            let shown = self.last_mode_camera.unwrap_or(*camera);
            let field = viewer_gpu::province_map::HeightField {
                width: document.map.width,
                height: document.map.height,
                values: document.assets.heightmap_texels(),
            };
            let ground = |screen: [f32; 2]| drop::ground_at(&shown, screen, pixels, &field);
            let pointer = if slot.clicked { slot.pointer_pos } else { slot.hover_pos };
            let candidate = pointer
                .filter(|_| (slot.hovered || slot.clicked) && !over_combat)
                .and_then(|position| {
                    let point = frame_point(position);
                    if self.air_orders.over(point) { None } else { ground(point).map(|ground| (position, ground)) }
                });
            placement_marker = candidate.map(|(position, _)| position);
            let clicked = candidate.filter(|_| slot.clicked).map(|(_, ground)| ground);
            match drop::choose(escape, clicked, camera.map.x()) {
                drop::Choice::Wait => {}
                drop::Choice::Cancel => {
                    self.set_camera_mode(CameraMode::Map, self.free_overlays, ctx);
                }
                drop::Choice::Start(at) => {
                    self.start_pick = drop::Pick::At(at);
                    self.mode_transition = (!self.overlay_style.reduced).then_some((shown, None));
                    self.picker.find.field.focused = false;
                    self.hud.enter_mode();
                    self.input.capture();
                    started = true;
                    ctx.request_repaint();
                }
            }
        }
        let icon_click = free_mode
            && interface
            && slot.clicked
            && !self.input.captured()
            && point.is_some_and(|point| {
                matches!(
                    self.map_hit(point),
                    Some(MapHit::Combat(_) | MapHit::Unit(_))
                )
            });
        if free_mode
            && !icon_click
            && !over_combat
            && (slot.clicked || slot.drag_started)
        {
            self.picker.find.field.focused = false;
            self.input.capture();
        }
        if !free_mode
            && slot.middle_dragged
            && !over_combat
            && let Some(pointer) = slot.pointer_pos
        {
            self.camera_manual = true;
            let delta = slot.drag_delta;
            let to = frame_point(pointer);
            let from = [to[0] - delta.x * scale, to[1] - delta.y * scale];
            let before = camera.center;
            camera.pan(from, to, pixels);
            self.zoom
                .shift([camera.center[0] - before[0], camera.center[1] - before[1]]);
        }
        let texels = document.assets.heightmap_texels();
        let raster_fits =
            texels.len() as u64 == u64::from(document.map.width) * u64::from(document.map.height);
        let floor = |x: f32, z: f32| {
            if raster_fits {
                terrain_height(&document.map, texels, [x, z])
            } else {
                0.0
            }
        };
        let presses: Vec<([f32; 2], bool, egui::Modifiers)> = primary
            .iter()
            .map(|&(order, pos, pressed)| (interface_at(pos), pressed, modifiers_at(order)))
            .collect();
        let map_pinged = self.map_windows_pointer(
            ctx,
            document,
            camera,
            &floor,
            if reaches { &picker_controls } else { &[] },
            point.filter(|_| reaches),
            &presses,
            held && reaches,
            extent,
            &over_window,
        );
        let law = &document.camera_law;
        let (lines, zoom_keys, keys) = ctx.input(|input| {
            let mut lines = Vec::new();
            let mut zoom_keys = Vec::new();
            for event in &input.raw.events {
                match event {
                    egui::Event::MouseWheel { unit, delta, .. } => match unit {
                        egui::MouseWheelUnit::Line => lines.push(delta.y),
                        egui::MouseWheelUnit::Point => lines.push(delta.y / 40.0),
                        egui::MouseWheelUnit::Page => lines.push(delta.y * 3.0),
                    },
                    event if self.keys.pressed_or_repeat(crate::keys::ZOOM_IN, std::slice::from_ref(event)) => zoom_keys.push(true),
                    event if self.keys.pressed_or_repeat(crate::keys::ZOOM_OUT, std::slice::from_ref(event)) => zoom_keys.push(false),
                    _ => {}
                }
            }
            let down: std::collections::BTreeSet<egui::Key> = input.keys_down.iter().map(|key| crate::keys::logical(*key, None)).collect();
            let held = |id: &str| self.keys.held(id, &down, input.modifiers);
            let keys = Pan {
                up: held(crate::keys::PAN_UP),
                down: held(crate::keys::PAN_DOWN),
                left: held(crate::keys::PAN_LEFT),
                right: held(crate::keys::PAN_RIGHT),
            };
            (lines, zoom_keys, keys)
        });
        let native = !free_mode;
        let mut zoom_key_stepped = false;
        if focused && !free_mode {
            for zoom_in in zoom_keys {
                self.camera_manual = true;
                let before = self.zoom.target();
                self.zoom.key(camera, law, zoom_in, &floor);
                zoom_key_stepped |= self.zoom.target() != before;
            }
        }
        let notches = if pointed && native {
            self.zoom.wheel_events(lines)
        } else {
            Vec::new()
        };
        self.interacted = slot.clicked || slot.dragged || !notches.is_empty();
        let pointer = slot.hover_pos.map(frame_point);
        let ground = match pointer {
            Some(point) if !notches.is_empty() => {
                motion_ground_point(camera, point, pixels, &document.map, texels)
                    .ok()
                    .flatten()
            }
            _ => None,
        };
        let held = if focused && !free_mode {
            keys
        } else {
            Pan::default()
        };
        let wheel_stepped = if !notches.is_empty() {
            let wheel_frame = self.camera_step.unwrap_or(1.0 / 60.0);
            let before = self.zoom.target();
            self.zoom.wheel(camera, law, wheel_frame, &notches, ground, &floor);
            self.zoom.target() != before
        } else {
            false
        };
        let input = MotionInput {
            cursor: pointer.filter(|_| focused && pointed && native),
            notches: &[],
            ground: None,
            keys: if native { held } else { Pan::default() },
        };
        let pan_stepped = self
            .zoom
            .step(camera, law, frame_delta, pixels, &input, &floor);
        let stepped = zoom_key_stepped || wheel_stepped || pan_stepped;
        let moved = self.zoom.ease(camera, law, frame_delta, pixels, &floor);
        self.zoom_moving = stepped || moved;
        if stepped || moved {
            self.camera_manual = true;
            request_animation_frame(ctx, map_timer.elapsed());
        }
        let pending_camera = crate::suite_input::take_camera(view_id).filter(|command| !command.is_cancelled());
        if let Some(command) = &pending_camera {
            self.zoom.reset();
            self.zoom_moving = false;
            self.camera_manual = crate::suite_input::apply_camera(camera, command.target, pixels, &floor, self.opening_east.flatten());
            ctx.request_repaint();
        }
        let shift = viewer_gpu::province_admission::seam_shift(*camera, pixels);
        if shift != 0.0 {
            camera.center[0] += shift;
            self.zoom.shift([shift, 0.0]);
        }
        if let Some(command) = pending_camera {
            command.finish(Ok(crate::suite_input::ResolvedCamera {
                center: camera.center,
                height: camera.height,
            }));
        }
        self.camera = Some(camera.placement());
        let (mut camera, overlay_camera) = match pinned.filter(|_| !placed_walk) {
            Some((size, camera)) => {
                let camera = match camera {
                    Some(placement) => placement.on(map_size, defines),
                    None => Camera::opening(map_size, defines, size, self.opening_east.flatten()),
                };
                match self.options.fly {
                    Some(scripted) if free_mode => {
                        let time = self.capture.as_ref().and_then(|capture| capture.time);
                        let dt = match (time, self.fly_clock) {
                            (Some(time), Some(last)) => (time - last).max(0.0),
                            _ => 0.0,
                        };
                        self.fly_clock = time;
                        let eye = self.fly(document, camera, None, 0.0, &scripted.frame(dt));
                        (eye, if interface { eye } else { camera })
                    }
                    _ => (camera, camera),
                }
            }
            None => {
                let map = *camera;
                if free_mode {
                    let texels = document.assets.heightmap_texels();
                    let field = viewer_gpu::province_map::HeightField {
                        width: document.map.width,
                        height: document.map.height,
                        values: texels,
                    };
                    let floor = |x: f32, z: f32| field.surface_height(x, z);
                    let wheel = if slot.hovered && !over_combat {
                        ctx.input(|input| input.smooth_scroll_delta.y)
                    } else {
                        0.0
                    };
                    let eye = if self.camera_mode == CameraMode::Walk {
                        if self.saves_a_frame() {
                            let vision = self.shown_vision().ok();
                            let head = head_rows::head(live_of(&self.playhead_map));
                            let branch = head_rows::branch(live_of(&self.playhead_map), document);
                            let key = self.head_rows.walk_hour(head).map(|hour| (branch, hour, perspective.clone()));
                            if let Some(key) = key.filter(|key| self.walk.stale(key))
                                && let Some(figure) = vision.and_then(|vision| self.head_rows.walk(head, None, |frame| document.unit_models.infantry_figure(frame, vision.ours())))
                            {
                                self.walk.set_figure(key, figure);
                            }
                        }
                        let world = crate::controls::walker::World::of(&map, &floor);
                        let start = self.start_pick.at().unwrap_or(camera.center);
                        let previous = self.walk.state().copied();
                        let eye = self.walk.camera(&controls, wheel, map, start, &world);
                        if self.walk.state() != previous.as_ref() || controls.moved_or_looked() {
                            request_animation_frame(ctx, map_timer.elapsed());
                        }
                        eye
                    } else {
                        let previous = self.free_cam;
                        let eye = self.fly(document, map, self.start_pick.at(), wheel, &controls);
                        if self.flight.is_some() || self.free_cam != previous || controls.moved_or_looked() {
                            request_animation_frame(ctx, map_timer.elapsed());
                        }
                        eye
                    };
                    (eye, if interface { eye } else { map })
                } else {
                    (map, map)
                }
            }
        };
        if pinned.is_none() && self.mode_transition.is_some() {
            (camera, self.mode_transition) = step_mode_transition(
                self.mode_transition,
                camera,
                pixels,
                ctx.input(|input| input.time),
                started,
                self.start_pick.choosing(),
            );
            if self.mode_transition.is_some() {
                request_animation_frame(ctx, map_timer.elapsed());
            }
        }
        let overlay_camera = if pinned.is_none() { camera } else { overlay_camera };
        crate::perf_log::frame_view(camera.free().is_some(), camera.height);
        self.grab_pointer(ctx);
        let mut box_stroke: Option<(egui::Rect, egui::Stroke)> = None;
        if slot.hovered && !self.pointer_grabbed {
            use viewer_playback::cursors::MapCursor;
            let shift = ctx.input(|input| input.modifiers.shift);
            let chosen = self.map_cursor(document, point.filter(|_| !free_mode || interface), over_combat, shift);
            let cursors = &document.content.cursors;
            if let Ok(cursor) = cursors.get(chosen).or_else(|_| cursors.get(MapCursor::Normal)) {
                let cursor_time = if self.dashboard_map {
                    f64::from(ambient_time)
                } else {
                    self.started.elapsed().as_secs_f64()
                };
                let (image, next) = cursor.at(cursor_time);
                ctx.output_mut(|output| output.cursor_image = Some(image.clone()));
                if let Some(delay) = next
                    && paused_motion != PausedMotion::Held
                {
                    ctx.request_repaint_after(Duration::from_secs_f64(delay));
                }
            }
        }
        if self.selection_input.dragging()
            && let Some(press) = self.selection_input.press
        {
            let stroke = egui::Stroke::new(2.0 / ctx.pixels_per_point(), egui::Color32::WHITE);
            box_stroke = Some((egui::Rect::from_two_pos(press.from, press.at), stroke));
        }
        laps.lap("panel_camera");
        drop(_other_cost);
        let _other_cost = replay_frame::cpu::scope("frame.movers", Some("other"));
        let scene = self.scene.as_mut().expect("created above");
        let saving = self.options.window_dump
            || self
                .capture
                .as_ref()
                .is_some_and(|capture| capture.remaining == 0);
        if saving != self.settled_capture {
            scene.settle_builds(saving);
            self.settled_capture = saving;
        }
        let stopped = saving || !self.playing;
        if stopped != self.settled_poses {
            scene.settle_poses(stopped);
            self.settled_poses = stopped;
        }
        let tick = 0.0;
        let convoys_shown = |defines: &viewer_unit_models::trade_routes::ConvoyDefines| {
            viewer_unit_models::trade_routes::convoys_shown(
                camera.height,
                defines,
                self.graphics.units,
                self.counter_view.visibility.trade_routes,
            )
        };
        let posed = live_of(&self.playhead_map).and_then(|side| side.products().units.as_deref().cloned());
        let sailing = posed.as_ref().is_some_and(|prepared| {
            prepared.has_convoys()
                && document
                    .trade_routes
                    .as_ref()
                    .is_ok_and(|defines| convoys_shown(&defines.convoys))
        });
        if (self.raid_tick != Some(tick) || sailing || self.convoys_sailing)
            && let Some(prepared) = posed.as_ref()
        {
            let heights = document.content.heights();
            let mut units = prepared.raid_units(&document.unit_models, Some((&heights, tick)));
            self.convoy_refused.clear();
            units.extend(prepared.convoy_units(
                &document.unit_models,
                ambient_time,
                &|x, z| heights.surface_height(x, z),
                convoys_shown,
                &mut self.convoy_refused,
            ));
            scene
                .apply(&state.device, &state.queue, SceneInput::SetRaidUnits(units))
                .map_err(|error| error.to_string())?;
            self.raid_tick = Some(tick);
            self.convoys_sailing = sailing;
        }
        laps.lap("movers_place");
        drop(_other_cost);
        let _other_cost = replay_frame::cpu::scope("frame.selection", Some("other"));
        let fade = self
            .fade
            .get_or_insert_with(|| LayerFade::instant(camera))
            .step(camera, frame_delta);
        self.fade = Some(fade);
        laps.lap("names_fade");
        let seen = self.shown_vision().ok();
        let head = head_rows::head(live_of(&self.playhead_map));
        let branch = head_rows::branch(live_of(&self.playhead_map), document);
        let frame = None;
        if let Some(ours) = seen.as_ref().map(|vision| vision.ours()) {
            if self.unit_selection.units().is_empty() {
                self.unit_selection.context(branch);
            } else {
                self.head_rows.units(head, frame, |frame| self.unit_selection.observe(branch, frame));
            }
            if self.air_selection.wings().is_empty() && self.air_selection.bases().is_empty() {
                self.air_selection.context(branch);
            } else {
                self.head_rows.air(head, frame, |frame| self.air_selection.observe(branch, ours, frame));
            }
            if self.fleet_selection.fleets().is_empty() {
                self.fleet_selection.context(branch);
            } else {
                self.head_rows.fleets(head, frame, |frame| self.fleet_selection.observe(branch, frame));
            }
        }
        self.counter_view.selected = Arc::clone(self.unit_selection.units());
        laps.lap("unit_selection");
        self.counter_view.air_selected = Arc::clone(self.air_selection.wings());
        self.counter_view.air_bases = Arc::clone(self.air_selection.bases());
        laps.lap("air_selection");
        self.counter_view.fleets_selected = Arc::clone(self.fleet_selection.fleets());
        laps.lap("fleet_selection");
        drop(_other_cost);
        let _other_cost = replay_frame::cpu::scope("frame.name-hover", Some("other"));
        let point = point.filter(|_| !free_mode || (interface && !self.input.captured()));
        let counters_point = point.filter(|_| {
            counters_input
                .as_ref()
                .is_none_or(|input| input.place.is_some())
        });
        self.counter_view.hovered = counters_point.filter(|_| !over_combat).and_then(|point| {
            let MapHit::Unit(index) = self.map_hit(point)? else {
                return None;
            };
            self.counter_report.unit_hits[index].units().next()
        });
        self.counter_view.raid_hovered = counters_point.filter(|_| !over_combat).and_then(|point| {
            matches!(self.map_hit(point)?, MapHit::Raid).then_some(())?;
            self.raid_hit(point).map(|hit| hit.province)
        });
        let frame_sounds = self.interface_sounds.len();
        let was = (self.counter_view.pressed, self.counter_view.plate_hovered);
        let mut held = self.counter_held;
        let mut counter_sounds = Vec::new();
        let mut counter_clicks: Vec<(Unit, usize)> = Vec::new();
        let plate = |pressed: Option<Unit>, hovered: Option<Unit>| {
            pressed
                .map(|unit| (unit, true))
                .or(hovered.map(|unit| (unit, false)))
        };
        let mut change =
            |next: Option<(Unit, bool)>, order: usize, sounds: &mut Vec<(Unit, Sound, usize)>| {
                if held == next {
                    return;
                }
                if let Some((before, _)) = held
                    && next.is_none_or(|(after, _)| after != before)
                {
                    sounds.push((before, Sound::Up, order));
                }
                if let Some((after, down)) = next {
                    let sound = if down { Sound::Down } else { Sound::Over };
                    sounds.push((after, sound, order));
                }
                held = next;
            };
        let counter_at = |at: [f32; 2]| {
            if picker_at(at).is_some() || over_window(at) {
                return None;
            }
            let target = self.map_hit(at)?;
            let MapHit::Unit(index) = target else {
                return None;
            };
            let hit = &self.counter_report.unit_hits[index];
            let local = self.local_point(self.hit_layer(target), at);
            Some((hit.units().next()?, hit.on_plate(local)))
        };
        let plate_of = |under: Option<(Unit, bool)>| under.filter(|(_, on)| *on).map(|(u, _)| u);
        let unders: Vec<_> = counters_input
            .iter()
            .flat_map(|input| &input.buttons)
            .map(|button| button.place.and_then(|place| counter_at(place.at)))
            .collect();
        let plate_hovered = plate_of(
            counters_point
                .filter(|_| !over_combat)
                .and_then(counter_at),
        );
        if let Some(input) = &counters_input {
            for (button, &under) in input.buttons.iter().zip(&unders) {
                if !button.down {
                    if let Some(selecting) = self.counter_selecting
                        && under.map(|(unit, _)| unit) == Some(selecting)
                    {
                        counter_clicks.push((selecting, button.order));
                    }
                    if let Some(pressed) = self.counter_view.pressed
                        && plate_of(under) == Some(pressed)
                    {
                        counter_sounds.push((pressed, Sound::Click, button.order));
                    }
                }
                self.counter_selecting = under.filter(|_| button.down).map(|(unit, _)| unit);
                self.counter_view.pressed = plate_of(under).filter(|_| button.down);
                change(
                    plate(self.counter_view.pressed, plate_of(under)),
                    button.order,
                    &mut counter_sounds,
                );
            }
            if !input.held {
                self.counter_selecting = None;
                self.counter_view.pressed = None;
            }
        }
        self.counter_view.plate_hovered = plate_hovered;
        change(
            plate(self.counter_view.pressed, self.counter_view.plate_hovered),
            viewer_native_gui::native_gui::pointer::LAST,
            &mut counter_sounds,
        );
        self.counter_held = held;
        for (unit, sound, order) in counter_sounds {
            let control = highlight::HoverTarget::Counter(unit).to_string();
            if let Ok(sounds) = document.icons.counters.plate_sounds(unit)
                && let Some(played) = sound.played(&control, &sounds, order)
            {
                self.interface_sounds
                    .push(InterfaceSound::new("counter", &played));
            }
        }
        if (self.counter_view.pressed, self.counter_view.plate_hovered) != was {
            viewer_runtime::redraws::note("asked.pointer", 1);
            self.overlay_fraction = None;
            self.overlay_explicit_redraw = true;
        }
        if let Some(prepared) = self.prepared_overlay.as_mut() {
            let now = (self.counter_view.raid_details.clone(), self.counter_view.raid_hovered);
            if raid_details::redraws(&prepared.raid_view(), &now) {
                prepared.set_raid_view(now);
                self.overlay_fraction = None;
                self.overlay_explicit_redraw = true;
            }
        }
        self.last_view = Some(View {
            camera: overlay_camera,
            viewport: pixels,
            ui_scale,
        });
        if self.scripts_owed() {
            self.rendered = None;
            let hour = self.playhead.map_or_else(|| document.playback.hour(), |head| head.hour);
            self.wait_to_draw(hour, || "the map and Scripts did not show the requested hour".to_owned(), ctx)?;
            ctx.request_repaint();
            let picture = self.kept_picture().map(Picture::Held);
            if picture.is_some() {
                self.place_picture();
            }
            return Ok(Shown::Map(Box::new(Frame { picture, spinner: self.shows_own_loading(), corner: self.corner, ..Frame::empty(rect, self.overlay_style) })));
        }
        let pointed_province = point.and_then(|point| {
            pick(
                &camera,
                point.map(|v| v * ui_scale),
                pixels,
                &document.map,
                document.assets.heightmap_texels(),
            )
            .ok()
            .flatten()
        });
        if !slot.middle_dragged
            && !moved
            && let Some(prepared) = self.prepared_overlay.as_mut()
            && prepared.pointed_province() != pointed_province
        {
            prepared.set_pointed_province(pointed_province);
            self.overlay_fraction = None;
            self.overlay_explicit_redraw = true;
        }
        let hovered_name_province = pointed_province.filter(|_| !document.content.game_strategic_names);
        let hovered_name_region = hovered_name_province
            .map(|province| document.content.counters.region(province).unwrap_or(0));
        let names_mode = self.shown_mode();
        let strategic_names = matches!(
            names_mode,
            viewer_map_modes::map_mode::MapMode::Stock(
                viewer_map_modes::map_mode::Stock::StrategicAir
                    | viewer_map_modes::map_mode::Stock::StrategicNavy
            )
        );
        let show_all_names = document.content.game_strategic_names || !strategic_names;
        let strategic_names = if show_all_names {
            StrategicNames::All
        } else {
            StrategicNames::Hover(hovered_name_province)
        };
        let name_fade = fade.strategic_hover(
            show_all_names,
            hovered_name_region,
            self.hovered_name_region,
        );
        self.fade = Some(name_fade);
        if name_fade != LayerFade::instant(camera) {
            request_animation_frame(ctx, map_timer.elapsed());
        }
        self.hovered_name_region = hovered_name_region;
        laps.lap("names_pick");
        drop(_other_cost);
        let overlay_prepare_cpu = viewer_runtime::profiling::thread_span("overlay_prepare");
        let left = self.overlay_left;
        let held = self.overlay_frame.clone().zip(self.overlay_tables.clone());
        if held.is_none() {
            self.rendered = None;
            if live_of(&self.playhead_map).is_none_or(|side| side.products().overlay_coming()) {
                let picture = self.kept_map_texture(self.scene.as_ref().map(|scene| scene.generation())).map(Picture::Map);
                if picture.is_some() {
                    self.place_picture();
                }
                return Ok(Shown::Map(Box::new(Frame { picture, corner: self.corner, ..Frame::empty(rect, self.overlay_style) })));
            }
            if self.drop_overlay_drawn()
                && let Some(scene) = self.scene.as_mut()
            {
                let (device, queue, none) = (&state.device, &state.queue, viewer_aircraft::radar_symbols::Field::default());
                for input in [SceneInput::SetAirRanges(&none), SceneInput::SetAirTransfers(&none), SceneInput::SetAirAssignment(&Default::default()), SceneInput::SetStrategicStyles(&Default::default())] {
                    scene.apply(device, queue, input).map_err(|error| error.to_string())?;
                }
            }
        }
        let window_misses = document.icons.combat.gui.window_art_misses();
        let (overlay_ms, additions, combat_out, combat_art) = 'overlay: {
            let Some((rows, tables)) = held.clone() else {
                let mut tooltip_refused = BTreeMap::new();
                if let Some(side) = live_of(&self.playhead_map) {
                    let products = side.products();
                    self.overlay_missed.clone_from(&products.overlay_missed);
                    for reason in &products.overlay_loading {
                        *tooltip_refused.entry(reason.clone()).or_default() += 1;
                    }
                }
                self.tooltip_refused = tooltip_refused;
                break 'overlay (0.0, Batch::default(), Some("the frame drew no overlay to draw it in".to_owned()), None);
            };
            let now = crate::document::Hour::new(&document.content, &rows, 0.0).with_air_rosters(Some(document.playback.air_rosters())).with_moved_hours(Arc::clone(&self.overlay_moved));
            let _other_cost = replay_frame::cpu::scope("frame.overlay.prepare", Some("other"));
            let overlay_timer = Instant::now();
            if !document.icons.lazy.has_wake() {
                let ctx = ctx.clone();
                document.icons.lazy.set_wake(viewer_runtime::worker_priority::waking(move || ctx.request_repaint()));
            }
            if std::mem::take(&mut self.overlay_routes_pending) && tables.counters().routes_by_key() {
                let pool = self.worker_pool().map_err(|why| format!("Native map workers: {why}"))?;
                let (fill, counters, movement, wake) = (Arc::clone(&tables), Arc::clone(&document.content.counters), document.content.movement.clone(), ctx.clone());
                pool.try_submit(Box::new(move || viewer_runtime::redraws::apart(|| fill.counters().fill_routes(&counters, movement.as_deref()))), move || wake.request_repaint());
            }
            let overlay_state = live_of(&self.playhead_map).map(|side| {
                let products = side.products();
                (products.overlay_missed.clone(), products.overlay_loading.clone())
            });
            if let Some((missed, loading)) = overlay_state {
                self.overlay_missed = missed;
                self.overlay_loading.extend(loading);
            }
            let at = shown_head.unwrap_or_default();
            let head = head_rows::head(live_of(&self.playhead_map));
            let clock_speed = self
                .head_rows
                .map(head, frame, viewer_unit_reads::counter_move::MovementFrame::clock_speed)
                .flatten();
            let clock_lost = clock_speed.is_none()
                && (self.overlay.as_ref().is_some_and(Batch::moves)
                    || (self.overlay.is_some() && !self.overlay_clock_unavailable));
            let clock_recovered = clock_speed.is_some() && self.overlay_clock_unavailable;
            if clock_lost || clock_recovered {
                self.overlay_fraction = None;
                self.overlay_explicit_redraw = true;
            }
            let saved = self.saves_a_frame();
            if saved
                && (!self.overlay_shifts.is_empty()
                    || self.overlay_placed != Some(overlay_camera)
                    || self.overlay_placed_view != Some((pixels, ui_scale.to_bits())))
            {
                self.overlay_fraction = None;
                self.overlay_explicit_redraw = true;
            }
            let pace_overlay = (self.dashboard_map || self.tile_map || self.speed >= 720.0)
                && self.shown_whole
                && self.playing
                && !saved
                && !self.scrubbing
                && self.overlay_fraction != Some(document.hour_fraction)
                && self.prepared_overlay.is_some()
                && (self.speed >= 120.0 || full_map_upload_busy)
                && !clock_lost
                && !clock_recovered
                && self.overlay.is_some()
                && self.overlay_drawn_fraction.is_some()
                && self.overlay_camera_before == Some(overlay_camera)
                && self.overlay_placed == Some(overlay_camera)
                && self.overlay_placed_view == Some((pixels, ui_scale.to_bits()))
                && self.overlay_paced_skips < if full_map_upload_busy || self.speed >= 720.0 { 3 } else { 2 };
            let needs_repaint = self.overlay_fraction != Some(document.hour_fraction)
                && !(self.overlay_fraction.is_some_and(f32::is_nan)
                    && self.overlay_drawn_fraction == Some(document.hour_fraction));
            let allow_zoom_shift = (stepped || moved || overlay_camera.free().is_some()) && !saved;
            let camera_moved_now = self
                .overlay_camera_before
                .is_some_and(|before| before != overlay_camera);
            let moved_now = !(clock_lost
                || clock_recovered
                || saved
                || pace_overlay
                || (needs_repaint && overlay_camera.free().is_some()))
                && self.move_overlay(overlay_camera, pixels, ui_scale, at, allow_zoom_shift)?;
            let place_outcome = if moved_now || pace_overlay {
                OverlayPlaced::Unchanged
            } else {
                self.place_overlay(&now, overlay_camera, pixels, ui_scale, &tables, &rows, left)
            };
            let placed_now = matches!(place_outcome, OverlayPlaced::Placed);
            if placed_now {
                full_map_upload_busy = true;
            }
            let place_failed = match place_outcome {
                OverlayPlaced::Failed(why) => Some(why),
                _ => None,
            };
            if let Some(side) = live_of(&self.playhead_map) {
                match side.products().placements.as_deref().cloned() {
                    Some(names) if !self.placements.as_ref().is_some_and(|held| Arc::ptr_eq(held, &names)) => {
                        viewer_runtime::view_record::add("names window", "taken_from_layer", 1);
                        drop(self.placements.replace(names));
                        self.full_upload_seq = self.full_upload_seq.wrapping_add(1);
                    }
                    None if side.draws("names") => {
                        if self.placements.take().is_some() {
                            self.full_upload_seq = self.full_upload_seq.wrapping_add(1);
                        }
                    }
                    _ => {}
                }
            }
            if viewer_runtime::view_record::on() {
                let draws = live_of(&self.playhead_map).is_some_and(|side| side.draws("names"));
                viewer_runtime::view_record::set("names window", "layer_draws", u64::from(draws));
                viewer_runtime::view_record::set("names window", "generation", self.placements.as_ref().map_or(0, |held| held.generation));
                viewer_runtime::view_record::set("names window", "names", self.placements.as_ref().map_or(0, |held| held.country.len() as u64));
            }
            overlay_prepare_cpu.finish();
            laps.lap("overlay_prepare");
            drop(_other_cost);
            let _other_cost = replay_frame::cpu::scope("frame.overlay.draw", Some("other"));
            let overlay_draw_cpu = viewer_runtime::profiling::thread_span("overlay_draw");
            let owners_span = viewer_runtime::profiling::span("overlay_owners");
            let ours = Some(tables.ours());
            let mut layers = viewer_layer_core::scene_content::OverlayLayers::shown(&self.graphics, ours.and_then(|ours| self.shown_counter_owners(ours)));
            let raids_drawable = live_of(&self.playhead_map).is_none_or(|side| {
                side.raids_drawable(&self.perspective, self.graphics.counter(self.graphics.raid_icons), self.audio_focus)
            });
            if !raids_drawable {
                (layers.raids, layers.raids_hovered) = (false, false);
            }
            let layers_changed = layers != self.overlay_layers;
            if layers_changed {
                self.overlay_layers = layers;
                self.overlay_fraction = None;
                self.overlay_explicit_redraw = true;
            }
            drop(owners_span);
            let scene_span = viewer_runtime::profiling::span("overlay_scene_inputs");
            let (_, movement_hour) = self.hour_on_screen(document);
            if !pace_overlay
                && let Some(scene) = self.scene.as_mut()
            {
                scene
                    .apply(
                        &state.device,
                        &state.queue,
                        SceneInput::ShareProvinceSchedule(
                            self.counter_view.presentation.schedule(),
                        ),
                    )
                    .map_err(|error| error.to_string())?;
                let head = head_rows::head(live_of(&self.playhead_map));
                let selected = self.unit_selection.units().as_ref();
                if let Some(ours) = ours {
                    let mut arrows = |frame: &replay_frame::frame::DecodedFrame| {
                        crate::document::select_movement(scene, &state.device, &state.queue, &document.content, frame, ours, selected)
                    };
                    let moved = if selected.is_empty() { Some(arrows(now.frame)) } else { self.head_rows.arrows(head, frame, arrows) };
                    if let Some(Err(error)) = moved {
                        self.overlay_loading.push(format!("the selection's movement arrows: {error}"));
                    }
                }
                scene
                    .apply(
                        &state.device,
                        &state.queue,
                        SceneInput::AdvanceProvinces {
                            camera: &camera,
                            size: pixels,
                        },
                    )
                    .map_err(|error| error.to_string())?;
                let presentation = &self.counter_view.presentation;
                {
                    let schedule = presentation
                        .schedule()
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    presentation
                        .movement()
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .begin_frame_from_set(
                            viewer_unit_reads::counter_move::MovementFrame {
                                time: animation_time,
                                hour: movement_hour,
                                head: at,
                                overlay_layout: self
                                    .prepared_overlay
                                    .as_ref()
                                    .and_then(|prepared| prepared.motion_layout().cloned()),
                                clock_speed,
                                speeds: document.content.counters.defines.movement_speeds,
                                steady: self.options.window_dump,
                            },
                            schedule.in_view_set(),
                            schedule.in_view_version(),
                        );
                }
            }
            drop(scene_span);
            let mut painted_now = false;
            if let Some(why) = place_failed {
                if self.saves_a_frame() {
                    let reason = format!(
                        "A saved frame draws the overlay for the requested camera: {why}"
                    );
                    if self.refuse_capture(&reason, ctx) {
                        return Err(reason);
                    }
                }
            } else if self.overlay_fraction != Some(document.hour_fraction)
                && let Some(prepared) = self.prepared_overlay.as_mut()
            {
                let pace_moving = should_pace_moving(
                    self.dashboard_map || self.tile_map || self.speed >= 720.0,
                    self.speed >= 120.0 || full_map_upload_busy,
                    self.shown_whole,
                    self.playing,
                    saved,
                    self.scrubbing,
                    camera_moved_now,
                    moved_now,
                    placed_now,
                    self.overlay_explicit_redraw || layers_changed,
                    clock_lost || clock_recovered,
                    self.overlay.is_some() && self.overlay_drawn_fraction.is_some(),
                    self.overlay_paced_skips,
                );
                let pace_skip = (pace_overlay && !placed_now) || pace_moving;
                let quiet = self.overlay_fraction.is_some_and(f32::is_nan)
                    && self.overlay_drawn_fraction == Some(document.hour_fraction);
                if pace_skip {
                    self.overlay_paced_skips += 1;
                    ctx.request_repaint();
                } else if quiet {
                    self.overlay_paced_skips = 0;
                    viewer_runtime::redraws::note("made.quiet", 1);
                    let draw_camera = self.overlay_placed.unwrap_or(overlay_camera);
                    prepared
                        .draw_quiet(&now, draw_camera, pixels, ui_scale, &self.overlay_layers, animation_time, self.overlay_pools)
                        .map_err(|error| error.to_string())?;
                    self.overlay_fraction = Some(document.hour_fraction);
                    self.overlay_drawn_fraction = Some(document.hour_fraction);
                    self.overlay_painted_at = Some(at);
                } else {
                    self.overlay_paced_skips = 0;
                    self.overlay_explicit_redraw = false;
                    viewer_runtime::redraws::note("made.draw", 1);
                    painted_now = true;
                    self.overlay_written += 1;
                    prepared.set_pressed(self.counter_view.pressed, self.counter_view.plate_hovered);
                    let _f1_draw = initial_load.then(|| viewer_runtime::load_record::stage("frame1.overlay_draw"));
                    let mut rounds = viewer_native_gui::icon_windows::DumpFrames::default();
                    let mut installed = false;
                    let mut settles = 0;
                    let mut art_place_failed = false;
                    let art_moved = std::mem::take(&mut self.overlay_art_moved);
                    loop {
                        let (Some(rows), Some(tables)) = (self.overlay_frame.clone(), self.overlay_tables.clone()) else {
                            break;
                        };
                        let held = crate::document::Hour::new(&document.content, &rows, 0.0).with_air_rosters(Some(document.playback.air_rosters())).with_moved_hours(Arc::clone(&self.overlay_moved));
                        if std::mem::take(&mut installed)
                            && let OverlayPlaced::Failed(why) = self.place_overlay(
                                &held,
                                overlay_camera,
                                pixels,
                                ui_scale,
                                &tables,
                                &rows,
                                self.overlay_left,
                            )
                        {
                            if self.saves_a_frame() {
                                let reason = format!(
                                    "A saved frame draws the overlay for the requested camera: {why}"
                                );
                                if self.refuse_capture(&reason, ctx) {
                                    return Err(reason);
                                }
                            }
                            art_place_failed = true;
                            break;
                        }
                        let prev_report = Arc::clone(&self.counter_report);
                        let draw_camera = self.overlay_placed.unwrap_or(overlay_camera);
                        let prepared = self.prepared_overlay.as_mut().expect("held above");
                        {
                            let _s = initial_load.then(|| viewer_runtime::load_record::stage("overlay1.draw"));
                            prepared
                                .draw_into(
                                    &held,
                                    draw_camera,
                                    pixels,
                                    ui_scale,
                                    &self.overlay_layers,
                                    animation_time,
                                    self.overlay.get_or_insert_with(Batch::default),
                                    &mut self.counter_report,
                                    &mut self.overlay_hits,
                                )
                                .map_err(|error| error.to_string())?;
                        }
                        if !Arc::ptr_eq(&self.label_report, prepared.label_report_arc()) {
                            self.label_report = Arc::clone(prepared.label_report_arc());
                        }
                        if !Arc::ptr_eq(&prev_report, &self.counter_report) {
                            self.retire(prev_report);
                        }
                        if self.rendered.is_some() && !art_moved {
                            break;
                        }
                        if self.playing && !saved && self.shown_whole {
                            let prepared = self.prepared_overlay.as_ref().expect("held above");
                            if !prepared.retries().is_empty() || document.icons.lazy.has_pending() {
                                ctx.request_repaint();
                            }
                            break;
                        }
                        let prepared = self.prepared_overlay.as_ref().expect("held above");
                        let pending = prepared.retries();
                        if rounds.next(&pending) {
                            continue;
                        }
                        if !pending.is_empty() {
                            viewer_runtime::redraws::note("made.icons_pending", pending.iter().map(|retry| retry.requests as u64).sum());
                        }
                        {
                            let _s = initial_load.then(|| viewer_runtime::load_record::stage("overlay1.settle"));
                            if self.capture.as_ref().is_some_and(|capture| !capture.paced) {
                                document.icons.lazy.settle();
                            } else {
                                document.icons.lazy.settle_on_frame();
                                if !prepared.is_stale(&held) && (document.icons.counters.gui.loading_window_art() || document.icons.combat.gui.loading_window_art()) {
                                    break;
                                }
                            }
                        }
                        if !prepared.is_stale(&held) && !document.icons.lazy.has_pending() {
                            break;
                        }
                        if self.playing && !saved && self.live_map().is_some_and(|side| side.has_lagging_scripts() && !side.scripts_still()) {
                            ctx.request_repaint();
                            break;
                        }
                        settles += 1;
                        let laid = {
                            let _s = initial_load.then(|| viewer_runtime::load_record::stage("overlay1.relay"));
                            match self.playhead_map.as_mut() {
                                Some(_) if settles > SETTLES => Err(format!("the art of hour {} was still arriving after {SETTLES} layouts", rows.hour)),
                                Some(side) => side.lay_overlay_again(),
                                None => Err("the map's side is not open".to_owned()),
                            }
                        };
                        let made = match laid {
                            Ok(made) => made,
                            Err(why) if self.saves_a_frame() => {
                                let why = format!("A saved frame draws the art of its own hour: the overlay of hour {} was not laid out again over the art that arrived while the frame drew it: {why}", rows.hour);
                                if self.refuse_capture(&why, ctx) {
                                    return Err(why);
                                }
                                break;
                            }
                            Err(_) => break,
                        };
                        self.install_overlay(made.into_inner(), &document.playback.recording().gaps());
                        installed = true;
                        rounds = viewer_native_gui::icon_windows::DumpFrames::default();
                    }
                    if !art_place_failed {
                        let withheld = self.finish_painting(
                            overlay_camera,
                            pixels,
                            ui_scale,
                            at,
                            document.hour_fraction,
                            clock_speed.is_none(),
                            |viewer| {
                                let (Some(rows), Some(tables)) = (viewer.overlay_frame.clone(), viewer.overlay_tables.clone()) else {
                                    return Ok(false);
                                };
                                let held = crate::document::Hour::new(&document.content, &rows, 0.0)
                                    .with_air_rosters(Some(document.playback.air_rosters()))
                                    .with_moved_hours(Arc::clone(&viewer.overlay_moved));
                                if !matches!(
                                    viewer.place_overlay(&held, overlay_camera, pixels, ui_scale, &tables, &rows, viewer.overlay_left),
                                    OverlayPlaced::Placed | OverlayPlaced::Unchanged
                                ) {
                                    return Ok(false);
                                }
                                let prev_report = Arc::clone(&viewer.counter_report);
                                let prepared = viewer.prepared_overlay.as_mut().expect("held above");
                                prepared.set_pressed(viewer.counter_view.pressed, viewer.counter_view.plate_hovered);
                                prepared
                                    .draw_into(
                                        &held,
                                        overlay_camera,
                                        pixels,
                                        ui_scale,
                                        &viewer.overlay_layers,
                                        animation_time,
                                        viewer.overlay.get_or_insert_with(Batch::default),
                                        &mut viewer.counter_report,
                                        &mut viewer.overlay_hits,
                                    )
                                    .map_err(|error| error.to_string())?;
                                if !Arc::ptr_eq(&viewer.label_report, prepared.label_report_arc()) {
                                    viewer.label_report = Arc::clone(prepared.label_report_arc());
                                }
                                if !Arc::ptr_eq(&prev_report, &viewer.counter_report) {
                                    viewer.retire(prev_report);
                                }
                                viewer.overlay_written += 1;
                                Ok(true)
                            },
                        )?;
                        if let Some(why) = withheld
                            && self.saves_a_frame()
                        {
                            let reason = format!(
                                "A saved frame draws the overlay for the requested camera: {}",
                                why.why()
                            );
                            if self.refuse_capture(&reason, ctx) {
                                return Err(reason);
                            }
                        }
                    }
                }
            }
            if !pace_overlay
                && let Some(scene) = self.scene.as_mut()
            {
                let movement_span = viewer_runtime::profiling::span("overlay_unit_movement");
                let presentation = &self.counter_view.presentation;
                presentation
                    .movement()
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .set_overlay_layout(
                        self.prepared_overlay
                            .as_ref()
                            .and_then(|prepared| prepared.motion_layout().cloned()),
                    );
                let positions: Option<Box<dyn Iterator<Item = (viewer_runtime::unit_handle::Unit, &viewer_unit_reads::counter_move::Position, f32, f32)> + '_>> =
                    live_of(&self.playhead_map).map(|side| Box::new(side.products().movement.iter().map(|(unit, place, scale, fade)| (*unit, place, *scale, *fade))) as _);
                if let Some(positions) = positions {
                    scene
                        .apply(
                            &state.device,
                            &state.queue,
                            SceneInput::SetUnitMovement {
                                positions,
                                history: presentation.movement(),
                            },
                        )
                        .map_err(|error| error.to_string())?;
                }
                drop(movement_span);
            }
            let rows = self.overlay_frame.clone().unwrap_or_else(|| Arc::clone(&rows));
            let tables = self.overlay_tables.clone().unwrap_or_else(|| Arc::clone(&tables));
            let now = crate::document::Hour::new(&document.content, &rows, 0.0).with_air_rosters(Some(document.playback.air_rosters())).with_moved_hours(Arc::clone(&self.overlay_moved));
            {
                let (identity, (made, kept)) = (tables.identity(), tables.counters().lookups());
                let (before_made, before_kept) = match self.overlay_lookups {
                    Some((held, made, kept)) if held == identity => (made, kept),
                    _ => (0, 0),
                };
                viewer_runtime::redraws::note("lookups.made", made.saturating_sub(before_made));
                viewer_runtime::redraws::note("lookups.kept", kept.saturating_sub(before_kept));
                viewer_runtime::view_record::add("overlay", "lookups_made", made.saturating_sub(before_made));
                viewer_runtime::view_record::add("overlay", "lookups_kept", kept.saturating_sub(before_kept));
                self.overlay_lookups = Some((identity, made, kept));
            }
            if let (Some((shown_branch, shown_hour)), Some((branch, drawn))) = (self.overlay_shown, self.layers_on_screen())
                && (shown_branch != branch || shown_hour != drawn)
            {
                viewer_runtime::redraws::note("overlay.hour_apart", 1);
                viewer_runtime::view_record::add("overlay", "hour_apart", 1);
                viewer_runtime::view_record::set("overlay", "hours_apart", u64::from(shown_hour.abs_diff(drawn)));
            }
            let running = self.counter_view.presentation.take_running();
            if running.any {
                viewer_runtime::redraws::note("asked.running", 1);
                if running.visible {
                    self.overlay_fraction = None;
                } else if running.windows.any() {
                    self.overlay_fraction = Some(f32::NAN);
                    self.overlay_pools = running.windows;
                } else {
                    viewer_runtime::redraws::note("asked.movement_only", 1);
                }
                ctx.request_repaint();
            }
            let presented = (overlay_camera, pixels, ui_scale.to_bits(), self.overlay_written, at);
            self.looks = if map_layers
                && overlay_camera.free().is_some()
                && let Some(sprites) = self.overlay.as_ref()
            {
                if self.free_presented == Some(presented) && self.looks.is_some() {
                    viewer_runtime::redraws::note("free.placed_kept", 1);
                    self.looks.take()
                } else {
                    let _span = viewer_runtime::profiling::span("overlay_free_present");
                    viewer_runtime::redraws::note("free.placed", 1);
                    let ground = free_icons::Ground {
                        field: document.assets.height_field(),
                        sight: document.assets.terrain_sight(),
                    };
                    self.free_presented = Some(presented);
                    let mut looks = free_icons::present(
                        &overlay_camera,
                        pixels,
                        ui_scale,
                        Some(&ground),
                        sprites,
                        at,
                        &mut self.free_overlay,
                    );
                    if pinned.is_none() && !self.saves_a_frame() && self.camera_mode != CameraMode::Map
                        && let Some((textures, pages)) = self.scene.as_ref().and_then(|scene| {
                            scene.defer_free_sprite_art(&mut self.free_overlay, &mut looks)
                        })
                    {
                        self.free_presented = None;
                        let in_flight = self.free_icon_prefetch.as_ref().is_some_and(|done| {
                            done.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty)
                        });
                        if !in_flight && !pages.is_empty() {
                            let (done, pending) = std::sync::mpsc::channel();
                            let wake = ctx.clone();
                            if self.worker_pool().is_ok_and(|pool| pool.try_submit(Box::new(move || {
                                if let Some(textures) = textures.upgrade() {
                                    textures.warm_pages(&pages);
                                }
                                drop(done);
                                wake.request_repaint();
                            }), || {})) {
                                self.free_icon_prefetch = Some(pending);
                            }
                        }
                        ctx.request_repaint_after(std::time::Duration::from_millis(16));
                    }
                    Some(looks)
                }
            } else {
                self.free_presented = None;
                None
            };
            self.hits_stamp += 1;
            if check_overlay() {
                let found = viewer_native_gui::sprites::overlay_check_failures();
                if !found.is_empty() {
                    return Err(format!(
                        "the overlay's resident GPU bytes differ from the same batch uploaded afresh: {}",
                        found.join("; ")
                    ));
                }
                self.overlay_looks = self.overlay_looks.wrapping_add(1);
                overlay_checks::note(&overlay_checks::LOOKED);
                let kept = (self.overlay_looks % 10 == 0 && self.overlay_shifts.is_empty())
                    .then_some("with its windows kept");
                if let Some(what) = painted_now
                    .then_some("as this frame painted it")
                    .or_else(|| placed_now.then_some("placed at this camera"))
                    .or_else(|| (self.overlay_checked != self.overlay_installed).then_some("as the step's maker laid it out"))
                    .or(kept)
                {
                    self.overlay_checked = self.overlay_installed;
                    let placed = self.overlay_placed.unwrap_or(overlay_camera);
                    self.check_overlay(what, &now, placed, pixels, ui_scale, animation_time)?;
                } else {
                    overlay_checks::note(&overlay_checks::NOTHING_NEW);
                }
            }
            self.head_rows.click_at(self.click_hour());
            self.head_rows.clickable(self.clickable(document));
            let overlay_ms = overlay_timer.elapsed().as_secs_f64() * 1000.0;
            overlay_draw_cpu.finish();
            laps.lap("overlay_draw");
            drop(_other_cost);
            let _other_cost = replay_frame::cpu::scope("frame.interface", Some("other"));
            let _combat_cost = replay_frame::cpu::scope("frame.interface.combat", Some("other"));
            self.combat.set_playing(self.playing);
            self.combat.set_text(self.text_scale);
            let prepared = self.combat_prepared().map_err(|error| error.to_string())?;
            let combat_art = document.icons.lazy.version();
            let drawn = self
                .combat
                .draw(
                    &document.combat,
                    prepared,
                    extent,
                    true,
                    animation_time,
                    true,
                    combat_input
                        .as_ref()
                        .map(|input| input.filter(|at| picker_at(at).is_none())),
                )
                .map_err(|error| error.to_string())?;
            if self.combat.gui_active() {
                ctx.request_repaint();
            }
            self.combat_painted = drawn.as_ref().map(combat::Drawn::footprint).unwrap_or_default();
            let cut = drawn.as_ref().is_some_and(|drawn| drawn.unfitted) || self.combat_painted.any(|[x, y, w, h]| x < 0.0 || y < 0.0 || x + w > extent[0] || y + h > extent[1]);
            self.pane_cut = cut.then(|| self.combat.title().unwrap_or_default());
            if let Some(drawn) = &drawn {
                self.interface_sounds.extend(
                    drawn
                        .sounds
                        .iter()
                        .map(|played| InterfaceSound::new("combat", played)),
                );
            }
            laps.lap("combat_draw");
            drop(_combat_cost);
            let _picker_cost = replay_frame::cpu::scope("frame.interface.picker", Some("other"));
            let picker_misses = document.icons.combat.gui.window_art_misses();
            let picker_drawn = match interface.then(|| self.draw_picker(
                document,
                extent,
                true,
                animation_time,
                true,
                picker_input,
            )).flatten() {
                Some(Ok(drawn)) => Some(drawn),
                Some(Err(error)) => {
                    self.picker_error = Some(error);
                    None
                }
                None => None,
            }.filter(|_| picker_misses == document.icons.combat.gui.window_art_misses());
            if interface && self.picker.pointing() {
                ctx.request_repaint();
            }
            let confirmation_misses = document.icons.combat.gui.window_art_misses();
            let confirmation_drawn = interface.then(|| self.draw_confirmation(document, extent, animation_time, confirmation_input)).flatten()
                .filter(|_| confirmation_misses == document.icons.combat.gui.window_art_misses());
            if interface && self.confirmation_pointing() {
                ctx.request_repaint();
            }
            if let Some(drawn) = &confirmation_drawn {
                self.interface_sounds.extend(drawn.drawn.sounds.iter().map(|played| InterfaceSound::new("confirmation", played)));
            }
            if let Some(picker_drawn) = &picker_drawn {
                self.interface_sounds.extend(
                    picker_drawn
                        .drawn
                        .sounds
                        .iter()
                        .map(|played| InterfaceSound::new("picker", played)),
                );
                self.picker_error = None;
                self.picker_refused.clone_from(&picker_drawn.drawn.refused);
            }
            match (&picker_drawn, &mut self.picker_controls) {
                (Some(drawn), Some((drawn_at, controls))) => {
                    *drawn_at = extent;
                    controls.clone_from(&drawn.controls);
                }
                (Some(drawn), held) => *held = Some((extent, drawn.controls.clone())),
                (None, held) => *held = None,
            }
            let over_picker = point.is_some_and(|point| {
                picker_drawn
                    .as_ref()
                    .is_some_and(|drawn| drawn.control_at(point).is_some())
            });
            let mut clicks: Vec<(usize, Act)> = picker_drawn
                .iter()
                .flat_map(|drawn| drawn.clicked.iter())
                .map(|(control, order)| (*order, Act::Picker(control.clone(), false)))
                .collect();
            for (order, placed) in secondary_clicks {
                if let Some((path, effect)) = &placed.click {
                    let played = viewer_native_gui::native_gui::pointer::Played {
                        effect: effect.clone(),
                        click: Some(path.clone()),
                        order,
                    };
                    self.interface_sounds
                        .push(InterfaceSound::new("picker", &played));
                }
                clicks.push((order, Act::Picker(placed.control, true)));
            }
            if let Some(window) = &drawn {
                clicks.extend(
                    window
                        .clicks
                        .iter()
                        .enumerate()
                        .map(|(at, (_, _, order))| (*order, Act::Combat(at))),
                );
            }
            clicks.extend(
                off_picker_clicks
                    .iter()
                    .map(|&order| (order, Act::Dismiss)),
            );
            clicks.extend(confirmation_drawn.iter().flat_map(|drawn| drawn.clicked.iter()).map(|&(control, order)| (order, Act::Confirmation(control))));
            clicks.extend(air_order_releases.iter().map(|&(order, point, under)| (order, Act::AirOrder(point, under))));
            if !started && !map_pinged {
                clicks.extend(
                    counter_clicks
                        .iter()
                        .map(|&(unit, order)| (order, Act::Counter(unit))),
                );
                if !self.combat.dragging && (!free_mode || icon_click) {
                    clicks.extend(
                        bare_clicks
                            .iter()
                            .map(|&(point, order)| (order, Act::Map(point))),
                    );
                }
                if !self.combat.dragging && !free_mode {
                    clicks.extend(box_releases.iter().map(|&(from, to, order)| (order, Act::Box(from, to))));
                }
            }
            let queued = std::mem::take(&mut self.map_keys.queued);
            if interface {
                for (target, secondary) in queued {
                    clicks.push((0, match target {
                        viewer_combat::focus::Target::Picker(control) => Act::Picker(control, secondary),
                        viewer_combat::focus::Target::Window(key) => Act::Keyed(key),
                    }));
                }
            }
            clicks.sort_by_key(|(order, _)| *order);
            self.answer_held(document, frame, ctx);
            let mut closed = false;
            for (order, click) in clicks {
                use viewer_combat::picker::Control;
                let modifiers = modifiers_at(order);
                match click {
                    Act::Dismiss => {
                        if self.picker.open != viewer_combat::picker::Open::None {
                            self.picker.open = viewer_combat::picker::Open::None;
                            closed = true;
                        }
                    }
                    Act::Counter(unit) => {
                        let hit = self
                            .counter_report
                            .unit_hits
                            .iter()
                            .position(|hit| hit.units().next() == Some(unit));
                        if hit.is_some() {
                            let before = Arc::clone(self.unit_selection.units());
                            self.click_units(hit, modifiers.shift, ctx);
                            self.selection_added(document, &before, ours, frame, order);
                        }
                    }
                    Act::Box(from, to) => self.select_box(document, from, to, ours, frame, modifiers, ctx, order),
                    Act::Map(point) => {
                        self.map_click_at = Some(point);
                        if self.map_hit(point).is_none() {
                            match self.model_at(document, point, true) {
                                Ok(Some(picked)) => {
                                    self.click_model(document, picked, ours, frame, modifiers.shift, ctx, order);
                                    continue;
                                }
                                Err(why) => {
                                    self.selection_input.refuse(why);
                                    continue;
                                }
                                Ok(None) => {}
                            }
                        }
                        if modifiers.ctrl
                            && self.map_hit(point).is_none()
                            && let Some(province) = pick(&camera, point.map(|value| value * ui_scale), pixels, &document.map, document.assets.heightmap_texels())?
                            && self.ctrl_click(document, frame, ours, province, modifiers.shift, ctx)
                        {
                            ctx.request_repaint();
                            continue;
                        }
                        let ground_blocked = modifiers.shift
                            && !(self.unit_selection.units().is_empty() && self.fleet_selection.fleets().is_empty() && self.air_selection.wings().is_empty());
                        if matches!(self.shown_mode(), viewer_map_modes::map_mode::MapMode::Stock(viewer_map_modes::map_mode::Stock::Diplomacy))
                            && !ground_blocked
                            && self.map_hit(point).is_none()
                            && let Some(province) = pick(
                                &camera,
                                point.map(|value| value * ui_scale),
                                pixels,
                                &document.map,
                                document.assets.heightmap_texels(),
                            )?
                            && let Some(country) = self.counter_report.perspective.province_controller(province)
                            && self.diplomatic_selected != Some(country)
                        {
                            self.diplomatic_selected = Some(country);
                            ctx.request_repaint();
                        }
                        match self.map_hit(point) {
                            Some(MapHit::NavalMission(index))
                                if self.counter_report.naval_mission_hits[index].mission != 0 =>
                            {
                                let Some(viewer) = self.viewing(ours, "the naval mission's members") else { continue };
                                let hit = &self.counter_report.naval_mission_hits[index];
                                let click = held_clicks::Click::NavalMission { viewer, region: hit.region, mission: hit.mission, rect: hit.rect, layer: hit.layer, order };
                                self.click(document, click, frame, ctx);
                            }
                            Some(MapHit::Base(index))
                                if self.counter_report.air_grid_hits.contains_key(&index) =>
                            {
                                if let Some(members) =
                                    self.counter_report.air_grid_hits[&index].members.clone()
                                {
                                    let shift = modifiers.shift;
                                    self.click(document, held_clicks::Click::AirGrid { members, shift }, frame, ctx);
                                }
                            }
                            Some(MapHit::Base(index))
                                if self.counter_report.air_base_hits.contains_key(&index) =>
                            {
                                let (province, kind) = self.counter_report.air_base_hits[&index];
                                let shift = modifiers.shift;
                                let Some(viewer) = self.viewing(ours, "the air base's target") else { continue };
                                self.click(document, held_clicks::Click::AirBase { viewer, province, kind, shift }, frame, ctx);
                            }
                            Some(MapHit::Base(index))
                                if self.counter_report.naval_base_hits.contains_key(&index) =>
                            {
                                if modifiers.shift || modifiers.ctrl {
                                    continue;
                                }
                                let province = self.counter_report.naval_base_hits[&index];
                                let Some(viewer) = self.viewing(ours, "the naval base's task forces") else { continue };
                                let base = &self.counter_report.base_hits[index];
                                let click = held_clicks::Click::NavalBase { viewer, province, rect: base.rect, layer: base.layer };
                                self.click(document, click, frame, ctx);
                            }
                            Some(MapHit::AirMission(index)) => {
                                use viewer_counter_kit::AirMissionClick;
                                let hit = &self.counter_report.air_mission_hits[index];
                                let mission = match hit.part.click() {
                                    AirMissionClick::SelectMission(mission) => mission,
                                    AirMissionClick::Nothing => continue,
                                    AirMissionClick::OpenRegion => {
                                        self.combat.open_at(viewer_engagements::combat_selection::Selection::AirRegion(hit.region), Some(point));
                                        continue;
                                    }
                                };
                                let region = hit.region;
                                let shift = modifiers.shift;
                                let Some(viewer) = self.viewing(ours, "the air mission's members") else { continue };
                                self.click(document, held_clicks::Click::AirMission { viewer, region, mission, shift }, frame, ctx);
                            }
                            Some(MapHit::Combat(index)) => self
                                .combat
                                .open_at(self.counter_report.combat_hits[index].selection, Some(point)),
                            Some(MapHit::Raid) => {
                                let Some(hit) = self.raid_hit(point).cloned() else {
                                    continue;
                                };
                                let viewer_raids::map::raids::tooltips::Key::Offer(targets) = &hit.key else {
                                    continue;
                                };
                                if !raid_details::opens(self.counter_view.raid_details.as_ref().map(|(province, _)| *province), hit.province) {
                                    self.counter_view.raid_details = None;
                                } else {
                                    let Some(viewer) = self.viewing(ours, "the raid targets' details") else { continue };
                                    let click = held_clicks::Click::Raid { viewer, province: hit.province, targets: Arc::clone(targets) };
                                    self.click(document, click, frame, ctx);
                                }
                                ctx.request_repaint();
                            }
                            None if ground_blocked => {}
                            None => {
                                self.click_units(None, modifiers.shift, ctx);
                                let Some(province) = pick(
                                    &camera,
                                    point.map(|v| v * ui_scale),
                                    pixels,
                                    &document.map,
                                    document.assets.heightmap_texels(),
                                )?
                                else {
                                    continue;
                                };
                                self.select_province(document, frame, province, ctx);
                            }
                            _ => {}
                        }
                    }
                    Act::Picker(Control::Entry(_) | Control::SlotEntry(_) | Control::Default, _)
                        if closed => {}
                    Act::Picker(control, secondary) => {
                        self.picker_click(document, &control, secondary);
                    }
                    Act::Keyed(key) => {
                        if let Some(window) = &drawn {
                            self.combat.press(window, &key);
                        }
                    }
                    Act::Combat(at) => {
                        if let Some(window) = &drawn {
                            let (path, rect, _) = &window.clicks[at];
                            self.combat.set_modifiers(modifiers.shift, modifiers.ctrl);
                            self.combat.click(window, path, *rect);
                        }
                    }
                    Act::Confirmation(control) => self.confirmation_click(control),
                    Act::AirOrder(point, under) => {
                        let shift = modifiers.shift;
                        let pick_at = |point: [f32; 2]| {
                            pick(&camera, point.map(|value| value * ui_scale), pixels, &document.map, document.assets.heightmap_texels()).ok().flatten()
                        };
                        self.air_order(document, point, under, order, shift, pick_at, ctx);
                    }
                }
            }
            self.interface_sounds[frame_sounds..].sort_by_key(|sound| sound.order);
            let mut drawn = drawn;
            if let Some(picker_drawn) = &picker_drawn {
                drawn
                    .get_or_insert_with(viewer_combat::Drawn::default)
                    .add_hovers(&picker_drawn.drawn);
            }
            if let Some(confirmation) = &confirmation_drawn {
                drawn.get_or_insert_with(viewer_combat::Drawn::default).add_hovers(&confirmation.drawn);
            }
            laps.lap("picker");
            drop(_picker_cost);
            let ui_point = point.filter(|_| interface);
            let over_confirmation = ui_point.is_some_and(|point| self.air_orders.over(point));
            let tooltip_point = ui_point.filter(|_| !started && !self.start_pick.choosing() && !over_combat && !over_picker && !over_confirmation);
            let map_hit = self.map_tooltip(document, tooltip_point, extent, ctx);
            self.combat_rows.end_frame();
            self.head_rows.end_frame(
                (self.rendered.is_some() && !self.chrome_hidden)
                    .then(|| head_rows::head(live_of(&self.playhead_map)))
                    .flatten(),
            );
            let tooltip_counter = tooltip_point.and_then(|point| match self.map_hit(point)? {
                MapHit::Unit(index) => self.counter_report.unit_hits[index].units().next(),
                _ => None,
            });
            laps.lap("map_tooltip");
            if picker_drawn.is_some() || self.picker.hidden {
                let placed = picker_drawn.as_ref().map(|picker| picker.controls.as_slice()).unwrap_or_default();
                let window_targets = drawn.as_ref().map(viewer_combat::Drawn::targets).unwrap_or_default();
                self.map_stops(document, extent, placed, &window_targets, rect.min, ui_scale / scale);
            }
            if interface {
                self.map_access(ctx, slot.id, |id, bounds| lay.access(id, bounds, slot.id));
            }
            self.hover = hover_report::describe(
                point.and_then(|point| picker_drawn.as_ref()?.control_at(point)),
                self.counter_view.hovered,
            );
            self.tooltip = None;
            self.tooltip_delay_ms = document
                .icons
                .combat
                .tooltip_defines
                .as_ref()
                .ok()
                .map(|defines| defines.timing[0] * 1000.0);
            let mut tooltip_refused = map_hit
                .as_ref()
                .map(|(text, _, _)| text.refused.clone())
                .unwrap_or_default();
            if let Some((text, _, province)) = &map_hit
                && (!text.title.is_empty() || !text.body.is_empty())
            {
                self.map_tooltip_target = province
                    .map(highlight::TooltipTarget::Province)
                    .or(tooltip_counter.map(highlight::TooltipTarget::Counter));
            }
            self.shown_tooltip = None;
            let mut additions = Batch::default();
            let tooltip_misses = document.icons.counters.gui.window_art_misses();
            let tooltip_time = Instant::now();
            if let Some((text, anchor)) = self.combat.tooltip(
                drawn.as_ref(),
                document.icons.combat.tooltip_defines.as_ref().ok(),
                ui_point,
                map_hit.as_ref().map(|(text, rect, province)| {
                    (
                        text.title.as_str(),
                        Some(text.body.as_str()),
                        *rect,
                        *province,
                    )
                }),
                tooltip_time,
            ) && self.graphics.tooltips && interface
            {
                self.tooltip = Some(
                    map_hit
                        .as_ref()
                        .filter(|(tip, _, _)| text.starts_with(tip.title.as_str()))
                        .and_then(|(_, _, province)| *province)
                        .map_or_else(
                            || "shown".to_owned(),
                            |province| format!("province:{province}"),
                        ),
                );
                let first = additions.quads.len();
                let view = self.text_scale.tooltip(anchor, extent);
                let refused = match self.prepared_overlay.as_ref() {
                    Some(prepared) => prepared.draw_tooltip(&now, &mut additions, text, view.position, view.extent, animation_time).map_err(|error| error.to_string())?,
                    None => [("the overlay is not laid out yet".to_owned(), 1)].into_iter().collect(),
                };
                if let Some(zoom) = view.zoom {
                    additions.quads[first..].iter_mut().for_each(|quad| quad.zoom = Some(zoom));
                }
                self.shown_tooltip = (refused.is_empty()
                    && interface
                    && self.combat.tooltip_from_map())
                    .then(|| self.map_tooltip_target.clone())
                    .flatten();
                for (reason, count) in refused {
                    *tooltip_refused.entry(reason).or_default() += count;
                }
            }
            if self
                .capture
                .as_ref()
                .is_some_and(|capture| capture.remaining == 0)
            {
                let inventory = |inputs: &hover_rows::Inputs, report: &CounterReport| {
                    let key = inputs.key(hover_rows::What::Capture, [report.land_hovers.as_ptr() as usize ^ report.land_hovers.len(), report.task_force_hovers.as_ptr() as usize ^ report.task_force_port_hovers.as_ptr() as usize]);
                    let task_forces: Vec<_> = report.task_force_hovers.iter().filter(|hover| hover.supported).cloned().collect();
                    let ports: Vec<_> = report.task_force_port_hovers.iter().filter(|hover| hover.supported && hover.has_tooltip()).cloned().collect();
                    let (inputs, land) = (inputs.clone(), report.land_hovers.clone());
                    (key, move |_: &hover_rows::Caches| inputs.capture(land.clone(), task_forces.clone(), ports.clone()))
                };
                let made = match (self.rows_head(), self.shown_vision()) {
                    (Some(views), Ok(vision)) => {
                        let (key, job) = inventory(&self.hover_inputs(document, &vision, ctx), &self.counter_report);
                        self.hover_rows.wait(hover_rows::Family::Capture, &views, key, job)
                    }
                    _ => None,
                };
                for (reason, &count) in made.iter().flat_map(|text| text.refused.iter()) {
                    let current = tooltip_refused.entry(reason.clone()).or_default();
                    *current = (*current).max(count);
                }
            }
            self.hover_rows.end_frame(self.capture.is_some());
            for (reason, count) in self.hover_rows.loading().into_iter().chain(self.combat_rows.loading()) {
                *tooltip_refused.entry(reason).or_default() += count;
            }
            if !self.overlay_missed.is_empty() {
                self.overlay_loading.push(format!("the overlay: loading: {:?}", self.overlay_missed));
            }
            for reason in self.overlay_loading.drain(..) {
                *tooltip_refused.entry(reason).or_default() += 1;
            }
            self.tooltip_refused = tooltip_refused;
            if let Some(delay) = self.combat.tooltip_repaint_after(
                document.icons.combat.tooltip_defines.as_ref().ok(),
                tooltip_time,
            ) {
                ctx.request_repaint_after(delay);
            }
            let combat_out = match &drawn {
                None => Some("its quads were not drawn into this frame".to_owned()),
                Some(drawn) => drawn.missing(),
            };
            if tooltip_misses != document.icons.counters.gui.window_art_misses() {
                additions.quads.clear();
            }
            if interface {
                additions.quads.extend(viewer_combat::picker::stacked_quads(picker_drawn, drawn));
                if let Some(confirmation) = confirmation_drawn {
                    additions.quads.extend(confirmation.drawn.batch.quads);
                }
            }
            laps.lap("combat_hover");
            (overlay_ms, additions, combat_out, Some(combat_art))
        };
        let held = self.overlay_frame.clone().zip(self.overlay_tables.clone()).or(held);
        let now = held.as_ref().map(|(rows, _)| crate::document::Hour::new(&document.content, rows, 0.0).with_air_rosters(Some(document.playback.air_rosters())).with_moved_hours(Arc::clone(&self.overlay_moved)));
        let _other_cost = replay_frame::cpu::scope("frame.scene-inputs", Some("other"));
        let warnings = if build_warnings {
            self.collect_warnings(document)
        } else {
            Vec::new()
        };
        laps.lap("diagnostics");
        let render_cpu = viewer_runtime::profiling::thread_span("render");
        self.update_faction_highlight(
            document,
            &state.device,
            &state.queue,
            ctx,
            point.filter(|_| !over_combat),
        )?;
        let radar_at = point
            .filter(|_| !over_combat)
            .and_then(|point| radar_province(self.map_hit(point), &self.counter_report))
            .and_then(|province| Some((province, self.counter_report.perspective.province_controller(province)?)));
        let base_at = point.filter(|_| !over_combat).and_then(|point| {
            let MapHit::Base(index) = self.map_hit(point)? else {
                return None;
            };
            self.counter_report.air_base_hits.get(&index).copied()
        });
        let state_of = |province: u32| {
            let provinces = now.as_ref()?.frame.complete::<replay_data::rows::tables::Provinces>().ok()?;
            provinces.binary_search_by_key(&province, |row| row.id).ok().map(|at| provinces[at].state)
        };
        let hovered_radar = radar_at.and_then(|(province, controller)| Some((state_of(province)?, controller)));
        let hovered_air_base = base_at.and_then(|(province, kind)| Some((state_of(province)?, kind)));
        let hovered_air_carriers = point.filter(|_| !over_combat).and_then(|point| {
            let MapHit::Unit(index) = self.map_hit(point)? else {
                return None;
            };
            let hit = &self.counter_report.unit_hits[index];
            (!hit.port
                && hit.kind == viewer_native_gui::counter_hovers::unit_hits::Kind::TaskForce)
                .then(|| Arc::clone(&hit.members))
        });
        let (_, shown_hour) = self.hour_on_screen(document);
        let (target_light, day_night) = self.frame_light(shown_hour, f64::from(animation_time), &document.game_speeds);
        if day_night.blending_to(target_light) && self.capture.is_none() {
            request_animation_frame(ctx, map_timer.elapsed());
        }
        let layered_radar = self.playhead_map.as_ref().and_then(|side| side.products().radar.clone());
        let layered = self.layered_orders(shown_hour);
        if self.buildings_owed() && !(pinned.is_none() && self.camera_can_present_base()) {
            if profiling() {
                profile_print(format!(
                    "PROFILE held_map frame {} mode={:?} height={} buildings=true",
                    self.profile_frame, self.camera_mode, camera.height,
                ));
            }
            self.rendered = None;
            let hour = self.playhead.map_or_else(|| document.playback.hour(), |head| head.hour);
            self.wait_to_draw(hour, || "the buildings' installation is still coming".to_owned(), ctx)?;
            ctx.request_repaint();
            let picture = self.kept_picture().map(Picture::Held);
            if picture.is_some() {
                self.place_picture();
            }
            return Ok(Shown::Map(Box::new(Frame { picture, corner: self.corner, ..Frame::empty(rect, self.overlay_style) })));
        }
        if self.camera_mode == CameraMode::Map && !self.buildings_owed() && !self.orders_owed() {
            self.camera_layers_return = None;
        }
        let saved_frame = self.saves_a_frame();
        let mut graphics = self.graphics;
        let suspend_buildings = self.live_map().is_some_and(|side| side.has_lagging_buildings() && !side.buildings_drawable(&self.layer_view(), shown_hour));
        if suspend_buildings {
            (graphics.buildings, graphics.city_sprawl) = (false, false);
        }
        let sync_scenery = pinned.is_some() || self.export_projection.is_some() || self.exported.is_some();
        if !sync_scenery {
            self.prepare_live_trees(ctx, &document.content, &state.device, &state.queue,
                self.camera_mode != CameraMode::Map || camera.height <= defines.tree_fade[1] * 1.5);
        }
        if self.shown_whole
            && !self.static_sprites_warmed
            && !saved_frame
            && pinned.is_none()
            && !self.for_export()
            && let Some((textures, pages)) = self.scene.as_ref().and_then(Scene::cold_static_sprite_pages)
        {
            if self.worker_pool().is_ok_and(|pool| {
                pool.try_submit(
                    Box::new(move || {
                        for page in pages {
                            let Some(textures) = textures.upgrade() else {
                                break;
                            };
                            if textures.failure().is_some() {
                                break;
                            }
                            textures.warm_pages(&[page]);
                        }
                    }),
                    || {},
                )
            }) {
                self.static_sprites_warmed = true;
            }
        }
        let scene = self.scene.as_mut().unwrap();
        scene.suspend_map_buildings(suspend_buildings);
        scene.track_paused_motion((paused_motion == PausedMotion::Live).then_some(shown_hour));
        let (device, queue) = (&state.device, &state.queue);
        if let Some(field) = layered_radar.as_deref().or(self.prepared_overlay.as_ref().map(|prepared| &*prepared.radar)) {
            scene
                .apply(device, queue, SceneInput::SetRadar { field, shown: self.picker.radar, hovered: hovered_radar })
                .map_err(|e| e.to_string())?;
        }
        let (plan, raids, routes) = layered.as_ref().map_or((None, None, None), |layered| (layered.plan.clone(), layered.raids.clone(), layered.routes));
        let mut air = None;
        if let Some(prepared) = &self.prepared_overlay {
            let carrier_ranges = hovered_air_carriers
                .as_deref()
                .map(|forces| prepared.air_ranges.carrier_ranges(forces));
            let ranges = carrier_ranges
                .as_ref()
                .unwrap_or_else(|| prepared.air_ranges.shown(hovered_air_base));
            scene
                .apply(device, queue, SceneInput::SetAirRanges(&ranges.ranges))
                .map_err(|e| e.to_string())?;
            scene
                .apply(
                    device,
                    queue,
                    SceneInput::SetAirTransfers(&prepared.air_orders.transfers.progress),
                )
                .map_err(|e| e.to_string())?;
            scene
                .apply(
                    device,
                    queue,
                    SceneInput::SetAirAssignment(prepared.province_stripes()),
                )
                .map_err(|e| e.to_string())?;
            scene
                .apply(
                    device,
                    queue,
                    SceneInput::SetStrategicStyles(&prepared.naval_selection.styles),
                )
                .map_err(|e| e.to_string())?;
            air = Some((Arc::clone(&prepared.air_orders), ranges.highlighted_bases.clone()));
        }
        let ambient_stride = if camera.height >= 800.0 { 4_u64 } else { 2_u64 };
        let can_reuse_full = (self.dashboard_map || self.tile_map)
            && self.shown_whole
            && self.playing
            && !saved_frame
            && !self.scrubbing
            && self.capture.is_none()
            && self.camera_mode == CameraMode::Map
            && point.is_none()
            && self.tooltip.is_none()
            && self.combat.selection.is_none()
            && !self.picker.find.typing()
            && !self.interacted
            && !self.scene_target.stale(scene.generation());
        let prev_matches_view = self.full_rendered.as_ref().is_some_and(|prev| {
            prev.pixels == pixels
                && prev.camera == camera
                && prev.graphics == graphics
                && prev.postfx == self.postfx
                && prev.interface == map_layers
        });
        let pace_full_render = can_reuse_full
            && prev_matches_view
            && ((full_map_upload_busy && self.full_paced_skips < 4)
                || (self.speed >= 120.0 && self.full_paced_skips < 2));
        let mut orders_changed = false;
        if !pace_full_render && (layered.is_some() || plan.is_some()) {
            let key = OrderKey { plan: order_at(plan.as_ref()), raids: order_at(raids.as_ref()), routes, air: air.as_ref().map(|(orders, bases)| (order_at(Some(orders)), bases.clone())) };
            if self.uploaded.order_key.as_ref() != Some(&key) {
                let air_field = match (&air, &key.air) {
                    (Some((orders, bases)), Some(held)) => {
                        if self.uploaded.air_field.as_ref().is_none_or(|(had, _)| had != held) {
                            self.uploaded.air_field = Some((held.clone(), Arc::new(orders.highlighted(bases))));
                        }
                        self.uploaded.air_field.as_ref().map(|(_, field)| Arc::clone(field))
                    }
                    _ => None,
                };
                let routes_field = routes.and(live_of(&self.playhead_map)).and_then(|side| side.products().routes.as_deref()).map(|(_, routes)| &routes.field);
                scene
                    .apply(device, queue, SceneInput::SetOrders { assets: &document.orders, parts: [plan.as_deref(), raids.as_deref(), routes_field, air_field.as_deref()] })
                    .map_err(|error| error.to_string())?;
                self.uploaded.order_key = Some(key);
                self.full_upload_seq = self.full_upload_seq.wrapping_add(1);
                orders_changed = true;
            }
        }
        let full_key = FullRenderedKey {
            pixels,
            camera,
            shown_hour,
            day_night,
            graphics,
            postfx: self.postfx,
            scene_generation: scene.generation(),
            upload_seq: self.full_upload_seq,
            overlay_written: self.overlay_written,
            overlay_installed: self.overlay_installed,
            overlay_moved_seq: self.overlay_moved_seq,
            name_fade_bits: name_fade.0.to_bits(),
            interface: map_layers,
            ui_scale_bits: ui_scale.to_bits(),
            ambient_bucket: u64::from(self.profile_frame) / ambient_stride,
        };
        let reuse_full = pace_full_render
            || (can_reuse_full && !orders_changed && self.full_rendered.as_ref() == Some(&full_key));
        let [animate, overlay_upload, encode, submit] = if reuse_full {
            if pace_full_render {
                self.full_paced_skips = self.full_paced_skips.saturating_add(1);
            }
            ctx.request_repaint();
            drop(_other_cost);
            [0.0_f64; 4]
        } else {
            self.full_paced_skips = 0;
            scene
                .apply(
                    &state.device,
                    &state.queue,
                    SceneInput::SetGraphics(graphics),
                )
                .map_err(|error| error.to_string())?;
            if !sync_scenery
                && (self.camera_mode != CameraMode::Map
                    || camera.height <= defines.tree_fade[1] * 1.5)
            {
                let wake = ctx.clone();
                document.trees.warm(move || wake.request_repaint());
                let wake = ctx.clone();
                document.sprawl.warm(move || wake.request_repaint());
                let wake = ctx.clone();
                document.content.map_buildings.warm(move || wake.request_repaint());
                let wake = ctx.clone();
                document.content.weather_effects.warm(move || wake.request_repaint());
                let wake = ctx.clone();
                document.content.trains.warm(move || wake.request_repaint());
                let wake = ctx.clone();
                document.content.aircraft.warm(move || wake.request_repaint());
            }
            if sync_scenery && !scene.has_trees() && camera.height <= defines.tree_fade[1]
                && let Ok(trees) = document.trees.try_load()
            {
                scene
                    .apply(
                        &state.device,
                        &state.queue,
                        SceneInput::SetTrees {
                            assets: &trees.assets,
                            geometry: trees.geometry.clone(),
                            field: &trees.field,
                        },
                    )
                    .map_err(|error| error.to_string())?;
            }
            if !scene.has_sprawl()
                && (self.camera_mode != CameraMode::Map
                    || camera.height - viewer_gpu::camera::WATER_HEIGHT
                        < defines.sprawl_cutoff * 1.5)
            {
                let loaded = if sync_scenery {
                    document.sprawl.try_load().ok()
                } else {
                    match document.sprawl.try_get() {
                        Some(Ok(sprawl)) => Some(sprawl),
                        Some(Err(_)) => None,
                        None => {
                            let wake = ctx.clone();
                            document.sprawl.warm(move || wake.request_repaint());
                            None
                        }
                    }
                };
                if let Some(sprawl) = loaded {
                    scene
                        .apply(&state.device, &state.queue, SceneInput::SetSprawl(sprawl))
                        .map_err(|error| error.to_string())?;
                }
            }
            let flying = self.flying.take();
            match self.camera_mode {
                CameraMode::Walk if free_mode => {
                    let library = document.unit_models.library();
                    let player = self.walk.player(&library);
                    scene
                        .apply(&state.device, &state.queue, SceneInput::SetPlayer(player))
                        .map_err(|error| error.to_string())?;
                }
                CameraMode::Fly => {
                    let aircraft = flying.as_ref().and_then(|_| document.aircraft.try_get()?.as_ref().ok());
                    let library = aircraft.map(|aircraft| aircraft.library());
                    let player = library.as_ref().and_then(|library| Self::fly_model(flying, library));
                    scene
                        .apply(&state.device, &state.queue, SceneInput::SetPlayer(player))
                        .map_err(|error| error.to_string())?;
                }
                _ => {
                    scene
                        .apply(&state.device, &state.queue, SceneInput::SetPlayer(None))
                        .map_err(|error| error.to_string())?;
                }
            }
            scene
                .apply(
                    &state.device,
                    &state.queue,
                    SceneInput::SetVisibility(self.counter_view.visibility),
                )
                .map_err(|error| error.to_string())?;
            let (head, selected) = (head_rows::head(live_of(&self.playhead_map)), self.unit_selection.units().as_ref());
            if let (Some((_, tables)), Some(now)) = (&held, &now) {
                let ours = tables.ours();
                let mut arrows = |frame: &replay_frame::frame::DecodedFrame| {
                    crate::document::select_movement(scene, &state.device, &state.queue, &document.content, frame, ours, selected)
                };
                let moved = if selected.is_empty() { Some(arrows(now.frame)) } else { self.head_rows.arrows(head, frame, arrows) };
                if let Some(Err(error)) = moved {
                    self.overlay_loading.push(format!("the selection's movement arrows: {error}"));
                }
            }
            scene
                .apply(
                    &state.device,
                    &state.queue,
                    SceneInput::LabelFrame(u64::from(self.profile_frame)),
                )
                .map_err(|error| error.to_string())?;
            scene
                .apply(
                    &state.device,
                    &state.queue,
                    SceneInput::CutProvinceFrame(ambient_time),
                )
                .map_err(|error| error.to_string())?;
            let overlay = if self.looks.is_some() {
                &mut self.free_overlay
            } else {
                self.overlay.get_or_insert_with(Batch::default)
            };
            let laid_out = overlay.quads.len();
            overlay.quads.extend(additions.quads);
            let timed = !self.dashboard_map;
            let perf_frame = timed.then(crate::perf_log::frame_id).flatten();
            if let Some(frame) = perf_frame {
                scene.time_frame(frame);
            } else if viewer_gpu::gpu_frame_time::requested() {
                self.gpu_time_seq = self.gpu_time_seq.wrapping_add(1);
                scene.time_frame(self.gpu_time_seq);
            }
            scene.set_deferred_submit(
                self.hosted.is_some() && !self.options.window_dump && self.capture.is_none(),
            );
            let rendered = {
                let _render = viewer_runtime::profiling::thread_span("scene_render_only");
                let _f1_render = initial_load.then(|| viewer_runtime::load_record::stage("frame1.render"));
                scene
                    .render(
                        &state.device,
                        &state.queue,
                        Request {
                            size: pixels,
                            camera,
                            day_night,
                            animation_time: ambient_time,
                            map_time: ambient_time,
                            transition_time: Some(animation_time),
                            postfx: self.postfx,
                            no_water: false,
                            no_shadows: false,
                            overlay: Overlay {
                                names: self.placements.as_deref(),
                                layer_alpha: name_fade.0,
                                strategic_names,
                                sprites: map_layers.then_some(&*overlay),
                                ui_scale,
                                interface: map_layers,
                                country_names: map_layers,
                                ground: camera.free().map(|_| free_icons::Ground {
                                    field: document.assets.height_field(),
                                    sight: document.assets.terrain_sight(),
                                }),
                            },
                            no_trees: false,
                        },
                    )
            };
            overlay.quads.truncate(laid_out);
            if perf_frame.is_some() {
                let _gpu_poll = viewer_runtime::profiling::thread_span("gpu_profile_poll");
                crate::perf_log::gpu_times(scene.gpu_frame_times(&state.device));
            }
            rendered.map_err(|e| e.to_string())?;
            schedule_after_render(
                ctx,
                map_timer.elapsed(),
                scene.needs_frame(),
                paused_motion,
                || {
                    let view = viewer_models::motion_view::MotionView::new(&camera, pixels);
                    let mut delay = scene.next_arrival(&camera, pixels, &view, ambient_time);
                    if sailing
                        && camera.height - viewer_models::WATER_HEIGHT < camera.defines.map_objects_cutoff
                        && let Some(prepared) = &posed
                    {
                        let heights = document.content.heights();
                        delay = delay.min(prepared.next_convoy_arrival(
                            &document.unit_models,
                            &view,
                            &|x, z| heights.surface_height(x, z),
                        ));
                    }
                    delay
                },
            );
            drop(_other_cost);
            let _other_cost = replay_frame::cpu::scope("frame.after-render", Some("other"));
            let silent = self.capture.is_some()
                && (self.campaign_tab || std::env::var_os("BATTLEPLAN_VIEWER_AUDIO_LOG").is_some());
            if silent {
                viewer_audio::System::silent();
            }
            if (self.capture.is_none() || silent) && self.audio_focus {
                let _other_cost = replay_frame::cpu::scope("frame.audio", Some("other"));
                present_audio(
                    &mut self.audio,
                    ctx,
                    document,
                    scene,
                    &camera,
                    paused_motion != PausedMotion::Held,
                    AudioInputs {
                        volumes: self.volumes,
                        muted: self.muted,
                        reset: std::mem::take(&mut self.audio_reset),
                        music: self.playhead_map.as_ref().and_then(|side| side.products().music.as_deref().cloned()).or_else(|| self.music.clone()),
                        battles: self.battles.clone(),
                        interface: std::mem::take(&mut self.interface_sounds),
                        interface_key: &mut self.interface_key,
                    },
                );
            } else if !self.audio_focus
                && let Some(audio) = &mut self.audio
            {
                self.interface_sounds.clear();
                audio.release();
            }
            if timed {
                let _count = viewer_runtime::profiling::thread_span("screen_count");
                crate::screen_count::readout::count(&state.device, &state.queue, scene);
            }
            let laps_render = scene.render_laps();
            if self.scene_target.stale(scene.generation()) {
                let view = scene.view().ok_or("Map target was not created")?;
                if let Some(host) = crate::renderer_host::local(state) {
                    let target = crate::renderer_host::Target {
                        view: view.clone(),
                        filter: PRESENTATION_FILTER,
                    };
                    if let Some(texture) = self.scene_target.texture {
                        host.rebind(texture, target);
                    } else {
                        self.scene_target.texture = Some(host.register(target));
                    }
                } else {
                    let mut egui_renderer = state.renderer.write();
                    if let Some(texture) = self.scene_target.texture {
                        egui_renderer.update_egui_texture_from_wgpu_texture(
                            &state.device,
                            view,
                            PRESENTATION_FILTER,
                            texture,
                        );
                    } else {
                        self.scene_target.texture = Some(egui_renderer.register_native_texture(
                            &state.device,
                            view,
                            PRESENTATION_FILTER,
                        ));
                    }
                }
                self.scene_target.bound = Some(scene.generation());
            }
            self.full_rendered = Some(FullRenderedKey { scene_generation: scene.generation(), ..full_key });
            laps_render
        };
        if !reuse_full {
            self.stamp_picture();
        }
        let shown_stamp = presentation::shown_stamp(profiling(), || {
            (document.playback.branch(), document.playback.hour())
        });
        let playback_stamp =
            profiling().then(|| self.profile_playback.stamp(self.playhead, self.playing));
        render_cpu.finish();
        laps.lap("render");
        if std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() {
            let total = laps.total();
            if total >= 14.0 {
                eprintln!(
                    "[PROF map-laps] {:.1}ms h={:.0} {} rl=[{:.1}/{:.1}/{:.1}/{:.1}]",
                    total,
                    camera.height,
                    laps.line(),
                    animate,
                    overlay_upload,
                    encode,
                    submit,
                );
            }
        }
        if profiling() {
            if let Some(cpu) = laps.frame_cpu.take() {
                cpu.finish();
            }
            let profile = format!(
                "PROFILE frame {} fraction {} height {} total {:.6} overlay {:.6} spline {:.6} hour {} frame_total {:.3} outside {:.3} scene {:.3}/{:.3}/{:.3}/{:.3} gpu {:.3} laps {} detail {} spans {} thread {} cpu_hz {} {} {} perf_frame={} commands={:?}",
                self.profile_frame,
                document.hour_fraction,
                camera.height,
                map_timer.elapsed().as_secs_f64() * 1000.0,
                overlay_ms,
                viewer_unit_reads::counter_move::take_profile(),
                document.playback.hour(),
                laps.total(),
                laps.outside,
                animate,
                overlay_upload,
                encode,
                submit,
                gpu_wait(&state.device),
                laps.line(),
                self.scene
                    .as_ref()
                    .map_or_else(String::new, |scene| scene.detail_laps()),
                viewer_runtime::profiling::take_spans(),
                viewer_runtime::profiling::take_thread_spans(),
                viewer_runtime::profiling::cpu_clock_hz()
                    .map_or_else(|| "unavailable".to_owned(), |hz| hz.to_string()),
                playback_stamp.expect("PROFILE frame sampled its playback stamp"),
                shown_stamp.expect("PROFILE frame sampled its shown stamp"),
                crate::perf_log::frame_id().map_or_else(|| "unavailable".to_owned(), |id| id.to_string()),
                shader_pipeline::gpu::stats::take(),
            );
            crate::perf_log::profile_frame(&profile);
            profile_print(profile);
        }
        let (shown_branch, shown_at) = self.hour_on_screen(document);
        if self.capture.as_ref().is_some_and(|capture| !capture.paced) {
            document.icons.lazy.settle();
            let (stale, waiting) = match (&held, &now) {
                (Some((rows, tables)), Some(now)) => {
                    let stale = self.prepared_overlay.as_ref().map(|prepared| prepared.is_stale(now));
                    let raids = &tables.raids().report;
                    let waiting = if let Some(missed) = missed_tables(&self.overlay_missed) {
                        Some(format!("its overlay was laid out without {missed}"))
                    } else if rows.hour != shown_at {
                        Some(format!("its overlay stood at hour {} while the map showed hour {shown_at}", rows.hour))
                    } else if let Some(why) = self.saved_overlay_camera_waiting(interface, overlay_camera, pixels, ui_scale) {
                        Some(why)
                    } else {
                        let raids_requested = self.dashboard_map || self.graphics.counter(self.graphics.raid_icons)
                            && !self.live_map().is_some_and(viewer_playback::side::SideThread::scripts_refused);
                        saved_raid_waiting(raids, raids_requested)
                    };
                    (stale, waiting)
                }
                _ => (Some(false), None),
            };
            let hour = held.as_ref().map_or(shown_at, |(rows, _)| rows.hour);
            let picture = self.picture_ready();
            let art_moved = combat_art.is_some_and(|art| art != document.icons.lazy.version()) || document.icons.lazy.has_pending();
            let (left_out, art_retry) = combat_left_out(interface, combat_out, art_moved);
            let stale = if art_retry { Some(true) } else { stale };
            let combat = match self.saved_combat(picture, left_out.as_deref()) {
                Ok(there) => there,
                Err(why) => {
                    self.refused_frame(format!("A saved frame draws the combat window of its own hour {hour}: {why}"), ctx)?;
                    true
                }
            };
            let waiting = waiting
                .or_else(|| document.icons.lazy.has_pending().then(|| "its window art, flags or portraits were still decoding".to_owned()))
                .or_else(|| {
                    (!combat).then(|| match &self.combat_rows.pending {
                        Some(selector) => format!("the combat it names ({selector:?}) was not found in its rows yet"),
                        None => "its combat window's read of the hour was still loading".to_owned(),
                    })
                })
                .or_else(|| art_retry.then(|| "its combat window was drawn again for art that arrived".to_owned()));
            self.hold_saved_frame(hour, stale, waiting, ctx)?;
        }
        self.save_capture(state, document, camera, pixels, &warnings, (shown_branch, shown_at), ctx);
        let mut warnings = warnings;
        if let Some(audio) = self.audio.as_ref().filter(|audio| audio.owns()) {
            let status = audio.status();
            if let Some(Err(error)) = &status.device {
                warnings.push(format!("Map audio is silent: {error}."));
            }
            warnings.extend(
                status
                    .notes
                    .iter()
                    .map(|note| format!("Map audio: {note}.")),
            );
            if let Some(scene) = &self.scene {
                warnings.extend(
                    scene.sound_refusals.iter().map(|(refusal, actors)| {
                        format!("Map audio: {refusal} (actors: {actors}).")
                    }),
                );
            }
            if let Some(source) = document.audio()
                && let Some(why) = viewer_audio::battle::silence(&source.content)
            {
                warnings.push(format!("Map battle ambience: {why}."));
            }
            if let Some(battles) = &self.battles
                && !battles.refusals.is_empty()
            {
                warnings.push(format!(
                    "Map battle ambience: {}.",
                    battles.refusals.join("; ")
                ));
            }
            let music = match &self.playhead_map {
                Some(side) => side.products().music.as_deref().cloned(),
                None => self.music.clone(),
            };
            if let Some(music) = &music
                && !music.refusals.is_empty()
            {
                warnings.push(format!(
                    "Map music keeps the base chance of songs whose conditions the recording cannot answer: {}.",
                    music.refusals.join("; ")
                ));
            }
        }
        warnings.extend(self.scene_part_refusals.iter().cloned());
        self.map_warnings = warnings;
        self.profile_frame += 1;
        let texture = self
            .scene_target
            .texture
            .ok_or("Map target was not registered")?;
        let first_picture = !(self.shown_whole || self.dashboard_map);
        if !first_picture {
            self.remember_map_request();
            self.place_picture();
        }
        if self.combat.loading_title() { ctx.request_repaint_after(Duration::from_millis(50)); }
        let loading_art = self.combat.loading_art()
            || self.combat.is_loading()
            || document.icons.counters.gui.loading_window_art()
            || window_misses != document.icons.combat.gui.window_art_misses();
        let diagnostics = self.diagnostics_shown();
        let notices = (!self.chrome_hidden && ((loading_art && self.shows_own_loading()) || diagnostics)).then(|| Notices {
            loading: loading_art && self.shows_own_loading(),
            diagnostics: diagnostics.then(|| self.diagnostics(document, is_software(&state.adapter))),
        });
        let mut hud = None;
        if pinned.is_none() && !self.chrome_hidden {
            let hud_now = self.started.elapsed().as_secs_f64();
            if self.start_pick.choosing() {
                hud = self.hud.marks(
                    ctx,
                    rect,
                    &hud::HudState::StartPick { mode: self.camera_mode, marker: placement_marker },
                    hud_now,
                    &self.overlay_style,
                );
            } else if free_mode {
                let active = match self.camera_mode {
                    CameraMode::Walk => self.walk.state().map(|walker| {
                        let field = viewer_gpu::province_map::HeightField {
                            width: document.map.width,
                            height: document.map.height,
                            values: document.assets.heightmap_texels(),
                        };
                        let local_floor = field
                            .surface_height(walker.feet[0], walker.feet[2])
                            .max(viewer_gpu::camera::WATER_HEIGHT);
                        hud::ActiveHud::Walk {
                            view: walker.view,
                            gait: walker.gait,
                            scale: walker.scale,
                            scale_limit: walker.at_scale_limit(
                                self.walk.figure_height(),
                                local_floor,
                                defines.heights[1],
                            ),
                            figure_missing: self.walk.figure_missing(),
                        }
                    }),
                    CameraMode::Fly => {
                        if let Some(free) = &self.free_cam {
                            let aircraft = match self.fly_aircraft.choice() {
                                None => hud::AircraftHud::Free,
                                Some(name) if self.fly_aircraft_source_failed || self.fly_aircraft.refusal().is_some() => {
                                    hud::AircraftHud::Refused(hud::model_label(name))
                                }
                                Some(name) => hud::AircraftHud::Loading(hud::model_label(name)),
                            };
                            Some(hud::ActiveHud::FlyFree {
                                speed: free.speed_multiplier(),
                                speed_limit: free.at_scale_limit(
                                    crate::controls::walker::FALLBACK_FIGURE,
                                    viewer_gpu::camera::WATER_HEIGHT,
                                    defines.heights[1],
                                ),
                                aircraft,
                            })
                        } else {
                            self.flight.as_ref().map(|flight| hud::ActiveHud::FlyAircraft {
                                title: self
                                    .fly_aircraft(document)
                                    .map(|aircraft| hud::model_label(&aircraft.name))
                                    .unwrap_or_else(|| "Aircraft".into()),
                                view: flight.view,
                            })
                        }
                    }
                    CameraMode::Map => None,
                };
                if let Some(active) = active {
                    self.hud.observe(&active, &controls, hud_now);
                    hud = self.hud.marks(
                        ctx,
                        rect,
                        &hud::HudState::Active {
                            active,
                            captured: controls.captured,
                        },
                        hud_now,
                        &self.overlay_style,
                    );
                }
            }
        }
        let over = Over {
            apart: self.chrome_apart.then(apart_layer),
            points: self.interface_points,
            notices,
            hud,
        };
        let mut frame = Frame { drag_box: box_stroke, over: Some(over), corner: self.corner, ..Frame::empty(rect, self.overlay_style) };
        if !self.dashboard_map && self.exported.is_none() {
            self.ask_live(document);
        }
        let overlay_fresh = match &now {
            Some(now) => self.prepared_overlay.as_ref().is_some_and(|prepared| !prepared.is_stale(now)),
            None => true,
        };
        let art_busy = document.icons.lazy.busy();
        if self.finish_first_picture(&mut document.playback, art_busy, overlay_fresh) {
            if let Some(scene) = &mut self.scene {
                scene.enable_deferred_sprite_builds();
            }
            document.content.finish_loading();
            shader_pipeline::gpu::flush_pipeline_cache();
        }
        if !self.shown_whole {
            frame.cover = Some(Cover::Loading { canvas: self.host_canvas, spinner: self.shows_own_loading() });
            if !self.dashboard_map {
                self.scene_target.request = None;
                self.rendered = None;
                return Ok(Shown::Map(Box::new(frame)));
            }
        } else if self.reveal_seconds > 0.0 && !self.chrome_hidden {
            let now = ctx.input(|input| input.time);
            let from = *self.revealed_at.get_or_insert(now);
            let gone = ((now - from) as f32 / self.reveal_seconds).min(1.0);
            if gone < 1.0 {
                frame.cover = Some(Cover::Revealing { canvas: self.host_canvas, left: 1.0 - gone });
                ctx.request_repaint();
            }
        }
        frame.picture = Some(Picture::Map(texture));
        if first_picture {
            self.place_picture();
            self.remember_map_request();
        }
        if pinned.is_none() {
            self.last_mode_camera = Some(self.full_rendered.as_ref().map_or(camera, |drawn| drawn.camera));
        }
        self.drew_frame = true;
        self.drawn_at = Some(crate::perf_log::epoch_ms());
        self.drawn_frame = crate::perf_log::frame_number();
        self.drawn_options.clone_from(&self.applying_options);
        self.map_hits.borrow_mut().end_frame();
        let (branch, layers_hour) = self.hour_on_screen(document);
        let (hour, fraction) = match shown_head {
            Some(head) => (head.hour, f64::from(head.fraction)),
            None => (layers_hour, f64::from(document.hour_fraction)),
        };
        self.rendered = Some(Playhead { branch, hour, fraction });
        Ok(Shown::Map(Box::new(frame)))
    }
}

impl Viewer {
    fn free_mode_ground(&self) -> Option<[f32; 2]> {
        match self.camera_mode {
            CameraMode::Map => None,
            CameraMode::Walk => self.walk.standing(),
            CameraMode::Fly => self
                .free_cam
                .as_ref()
                .map(|free| [free.feet[0], free.feet[2]])
                .or_else(|| {
                    self.flight
                        .as_ref()
                        .map(|flight| [flight.position[0], flight.position[2]])
                }),
        }
    }

    pub(crate) fn camera_mode(&self) -> (CameraMode, bool) {
        (self.camera_mode, self.free_overlays)
    }

    pub(crate) fn placed(&self) -> Option<Placement> {
        self.camera.filter(|_| self.camera_manual)
    }

    pub(crate) fn pointer_grabbed(&self) -> bool {
        self.pointer_grabbed
    }

    pub(crate) fn take_escape_kept(&mut self) -> bool {
        let closed_find = std::mem::take(&mut self.escape_find) && !self.picker.find.open;
        std::mem::take(&mut self.escape_kept) || closed_find
    }

    pub(crate) fn release_input(&mut self, ctx: &egui::Context) {
        let active = self.input.active() || self.pointer_grabbed;
        self.input.release();
        self.grab_pointer(ctx);
        if active {
            ctx.request_repaint();
        }
    }

    pub(crate) fn set_camera_mode(
        &mut self,
        mode: CameraMode,
        overlays: bool,
        ctx: &egui::Context,
    ) {
        if mode != CameraMode::Map && !overlays {
            self.combat.close();
            self.picker.find.field.focused = false;
        }
        self.free_overlays = overlays;
        if mode == self.camera_mode {
            return;
        }
        let standing = self.free_mode_ground().or_else(|| self.start_pick.at());
        self.camera_layers_return = if mode == CameraMode::Map {
            self.playhead.zip(self.live_map()).map(|(head, side)| (head.branch, head.hour, side.clock().epoch()))
        } else {
            None
        };
        self.mode_transition = if mode == CameraMode::Map || self.overlay_style.reduced {
            None
        } else {
            self.last_mode_camera.map(|from| (from, None))
        };
        let handover = if self.camera_mode == CameraMode::Walk && mode == CameraMode::Fly {
            self.walk.eye_pose()
        } else {
            None
        };
        self.camera_mode = mode;
        self.start_pick = match (mode, standing) {
            (CameraMode::Map, _) => drop::Pick::Idle,
            (_, Some(at)) => drop::Pick::At(at),
            (_, None) => drop::Pick::Choosing,
        };
        self.walk.leave();
        self.flight = None;
        self.free_cam = None;
        self.last_fly_eye = None;
        self.mode_handover = handover;
        ctx.request_repaint();
        if mode == CameraMode::Map {
            self.hud.leave();
        } else if standing.is_some() {
            self.hud.enter_mode();
        }
        self.input.release();
        self.grab_pointer(ctx);
    }

    fn click_units(&mut self, hit: Option<usize>, shift: bool, ctx: &egui::Context) {
        let hit = hit.map(|index| &self.counter_report.unit_hits[index]);
        let units_changed = self.unit_selection.click(hit, shift);
        if !shift {
            self.ground_selection = None;
        }
        let fleets_changed = if !shift {
            self.fleet_selection.clear()
        } else {
            false
        };
        let air_changed = if !shift || hit.is_some_and(|hit| hit.ours) {
            self.air_selection.clear()
        } else {
            false
        };
        if units_changed || air_changed || fleets_changed {
            self.counter_view.selected = Arc::clone(self.unit_selection.units());
            ctx.request_repaint();
        }
    }

    fn grab_pointer(&mut self, ctx: &egui::Context) {
        let captured = self.input.captured() && self.camera_mode != CameraMode::Map;
        if captured == self.pointer_grabbed {
            return;
        }
        self.pointer_grabbed = captured;
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorGrab(if captured {
            egui::CursorGrab::Confined
        } else {
            egui::CursorGrab::None
        }));
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(!captured));
    }
}

struct AudioInputs<'a> {
    volumes: dashboard_core::protocol::MapAudio,
    muted: bool,
    reset: bool,
    music: Option<Arc<viewer_audio::Chances>>,
    battles: Option<Arc<viewer_audio::Battles>>,
    interface: Vec<InterfaceSound>,
    interface_key: &'a mut u64,
}

fn audio_mix(
    document: &Document,
    volumes: dashboard_core::protocol::MapAudio,
    muted: bool,
) -> viewer_audio::Mix {
    let percent = |value: f32| value / 100.0;
    viewer_audio::Mix {
        master: percent(volumes.master),
        dev_master: document.game_dev_master,
        ambient: percent(volumes.ambient),
        units: percent(volumes.units),
        combat: percent(volumes.combat),
        interface: percent(volumes.interface),
        voice: percent(volumes.voice),
        music: percent(volumes.music),
        muted,
    }
}

enum Act {
    Picker(viewer_combat::picker::Control, bool),
    Keyed(String),
    Combat(usize),
    Dismiss,
    Confirmation(viewer_combat::confirmation::Control),
    AirOrder([f32; 2], Option<air_orders::Under>),
    Counter(Unit),
    Map([f32; 2]),
    Box([f32; 2], [f32; 2]),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Holder {
    Picker,
    Combat,
    Counters,
    Confirmation,
}

const INTERFACE_SOUND_KEYS: u64 = 1 << 63;
const INTERFACE_CLICK_KEYS: u64 = 3 << 62;

struct InterfaceSound {
    effect: Arc<str>,
    click: Option<u64>,
    order: usize,
}

impl InterfaceSound {
    fn new(producer: &str, played: &viewer_native_gui::native_gui::pointer::Played) -> Self {
        use std::hash::{Hash, Hasher};
        Self {
            effect: Arc::from(String::from_utf8_lossy(&played.effect)),
            click: played.click.as_ref().map(|control| {
                let mut hasher = std::hash::DefaultHasher::new();
                (producer, control).hash(&mut hasher);
                INTERFACE_CLICK_KEYS | (hasher.finish() >> 2)
            }),
            order: played.order,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PausedMotion {
    Off,
    Live,
    Held,
}

#[derive(Default)]
struct AmbientClock {
    last: Option<(f64, bool)>,
    value: Option<f64>,
}

impl AmbientClock {
    fn sample(&mut self, now: f64, hold: bool) -> f32 {
        let value = match (self.last, self.value) {
            (Some((last, false)), Some(value)) if !hold => {
                let next = value + (now - last).max(0.0);
                self.value = Some(next);
                next
            }
            (Some(_), Some(value)) => value,
            (_, None) if hold => {
                self.value = Some(now);
                now
            }
            _ => now,
        };
        self.last = Some((now, hold));
        value as f32
    }
}

impl Viewer {
    fn paused_motion(&self) -> PausedMotion {
        if self.playing || self.capture.is_some() {
            PausedMotion::Off
        } else if self.dashboard_map {
            PausedMotion::Held
        } else {
            PausedMotion::Live
        }
    }

    fn ambient_time_at(&mut self, presentation_time: f64) -> f32 {
        match self.capture.as_ref().and_then(|capture| capture.time) {
            Some(time) => time,
            None => self
                .ambient_clock
                .sample(presentation_time, !self.playing && self.dashboard_map),
        }
    }
}

fn schedule_after_render(
    ctx: &egui::Context,
    elapsed: Duration,
    needs_frame: bool,
    paused_motion: PausedMotion,
    next_arrival: impl FnOnce() -> f32,
) {
    if needs_frame {
        request_animation_frame(ctx, elapsed);
    } else if paused_motion == PausedMotion::Live
        && let Ok(delay) = Duration::try_from_secs_f32(next_arrival())
    {
        request_frame_after(ctx, delay, elapsed);
    }
}

const CAMERA_TRANSITION_SECONDS: f64 = 1.05;
const MAX_CAMERA_TRANSITION_STEP: f64 = 1.0 / 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ModeTransitionClock {
    last: f64,
    elapsed: f64,
}

type ModeTransition = Option<(Camera, Option<ModeTransitionClock>)>;

fn step_mode_transition(
    transition: ModeTransition,
    target: Camera,
    pixels: [u32; 2],
    now: f64,
    starting: bool,
    choosing: bool,
) -> (Camera, ModeTransition) {
    let Some((from, clock)) = transition else {
        return (target, None);
    };
    if starting {
        return (from, Some((from, Some(ModeTransitionClock { last: now, elapsed: 0.0 }))));
    }
    if choosing && from.free().is_none() {
        return (target, None);
    }
    let elapsed = clock.map_or(0.0, |clock| {
        clock.elapsed + (now - clock.last).clamp(0.0, MAX_CAMERA_TRANSITION_STEP)
    });
    let progress = elapsed / CAMERA_TRANSITION_SECONDS;
    if progress >= 1.0 {
        return (target, None);
    }
    (
        camera_between(from, target, pixels, progress as f32),
        Some((from, Some(ModeTransitionClock { last: now, elapsed }))),
    )
}

fn camera_between(from: Camera, to: Camera, pixels: [u32; 2], progress: f32) -> Camera {
    use viewer_gpu::camera::{Free, Lens};
    if progress <= 0.0 {
        return from;
    }
    if progress >= 1.0 {
        return to;
    }
    let remaining = 1.0 - progress;
    let t = progress * progress * (3.0 - 2.0 * progress) + 0.55 * progress * remaining * remaining;
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let shortest = |a: f32, b: f32, period: f32| (b - a + period * 0.5).rem_euclid(period) - period * 0.5;
    let pose = |camera: Camera| {
        camera.free().copied().unwrap_or_else(|| {
            let [x, y, z] = camera.look_direction();
            Free { yaw: x.atan2(z), pitch: y.atan2(x.hypot(z)), roll: 0.0, lens: camera.lens_for(pixels) }
        })
    };
    let [ax, ay, az] = from.eye();
    let [bx, by, bz] = to.eye();
    let a = pose(from);
    let b = pose(to);
    let turn = |a, b| a + shortest(a, b, std::f32::consts::TAU) * t;
    Camera {
        center: [ax + shortest(ax, bx, to.map.x()) * t, lerp(az, bz)],
        height: lerp(ay, by),
        pose: Pose::Free(Free {
            yaw: turn(a.yaw, b.yaw),
            pitch: lerp(a.pitch, b.pitch),
            roll: turn(a.roll, b.roll),
            lens: Lens {
                fov_y: lerp(a.lens.fov_y, b.lens.fov_y),
                near: lerp(a.lens.near, b.lens.near),
                far: lerp(a.lens.far, b.lens.far),
            },
        }),
        ..to
    }
}

fn request_animation_frame(ctx: &egui::Context, _elapsed: Duration) {
    ctx.request_repaint_after(Duration::from_micros(1));
}

fn request_frame_after(ctx: &egui::Context, delay: Duration, elapsed: Duration) {
    let interval = Duration::from_secs_f64(1.0 / viewer_runtime::display_refresh::rate());
    ctx.request_repaint_after(delay.max(interval).saturating_sub(elapsed));
}

fn build_audio_frame(
    document: &Document,
    scene: &Scene,
    camera: &Camera,
    inputs: AudioInputs<'_>,
) -> Option<viewer_audio::Frame> {
    let AudioInputs {
        volumes,
        muted,
        reset,
        music,
        battles,
        interface,
        interface_key,
    } = inputs;
    let source = document.audio()?;
    let mut emitters = scene
        .sound_events
        .iter()
        .map(|event| viewer_audio::Emitter {
            key: event.key,
            effect: Arc::clone(&event.effect),
            position: event.position,
            age: event.age,
            group: if event.combat {
                viewer_audio::Group::Combat
            } else {
                viewer_audio::Group::Units
            },
            restart: false,
        })
        .collect::<Vec<_>>();
    for (at, sound) in interface.iter().enumerate() {
        if sound.click.is_some()
            && interface[at + 1..]
                .iter()
                .any(|later| later.click == sound.click)
        {
            continue;
        }
        let key = sound.click.unwrap_or_else(|| {
            *interface_key = interface_key.wrapping_add(1);
            INTERFACE_SOUND_KEYS | (*interface_key & ((1 << 62) - 1))
        });
        emitters.push(viewer_audio::Emitter {
            key,
            effect: Arc::clone(&sound.effect),
            position: camera.eye(),
            age: 0.0,
            group: viewer_audio::Group::Interface,
            restart: false,
        });
    }
    if let Some(battles) = &battles {
        viewer_audio::battle::emitters(battles, &source.content, camera.eye(), &mut emitters);
    }
    let forward = camera.look_direction();
    let right = [forward[2], 0.0, -forward[0]];
    let length = (right[0] * right[0] + right[2] * right[2]).sqrt();
    let right = if length > 0.0 {
        [right[0] / length, 0.0, right[2] / length]
    } else {
        [1.0, 0.0, 0.0]
    };
    Some(viewer_audio::Frame {
        listener: viewer_audio::Listener {
            position: camera.eye(),
            right,
            altitude: camera.height,
        },
        emitters,
        mix: audio_mix(document, volumes, muted),
        reset,
        elapsed: 0.0,
        hour: Some(document.playback.hour()),
        music,
    })
}

fn present_audio(
    audio: &mut Option<viewer_audio::Owner>,
    ctx: &egui::Context,
    document: &Document,
    scene: &Scene,
    camera: &Camera,
    wake: bool,
    inputs: AudioInputs<'_>,
) {
    let Some(source) = document.audio() else {
        if let Some(owner) = audio {
            owner.release();
        }
        return;
    };
    let Some(frame) = build_audio_frame(document, scene, camera, inputs) else {
        return;
    };
    let owner = audio.get_or_insert_with(|| {
        let mut owner = viewer_audio::System::shared().owner();
        let ctx = ctx.clone();
        owner.set_wake(move || request_animation_frame(&ctx, Duration::ZERO));
        owner
    });
    owner.set_wake_enabled(wake);
    owner.claim();
    owner.frame(source, frame);
}

impl Viewer {
    pub(crate) fn take_teardown(&mut self) -> Box<dyn FnOnce() + Send> {
        if let Some(loading) = &self.loading {
            loading.request_stop();
        }
        if let Some(build) = &self.scene_build {
            build.request_stop();
        }
        if let Some(parts) = &self.scene_parts {
            parts.request_stop();
        }
        let scene_parts = self.scene_parts.take();
        let scene_build = self.scene_build.take();
        let trees_work = std::mem::take(&mut self.trees_work);
        self.close_playhead();
        self.forget_overlay_builds();
        let scene = self.scene.take();
        let document = self.document.take();
        let startup_content = self.startup_content.take();
        self.faction_highlight = Default::default();
        let looks = self.looks.take();
        let window_layout = self.window_layout.take();
        let placements = self.placements.take();
        let visual_check = self.visual_check.take();
        let overlay_frame = self.overlay_frame.take();
        let overlay_tables = self.overlay_tables.take();
        let overlay_lay_ins = self.overlay_lay_ins.take();
        let overlay_shown = self.overlay_shown.take();
        let loading = self.loading.take();
        let dropper = self.dropper.take();
        let worker_pool = self.worker_pool.take();
        let shared_pool = self.shared_pool.take();
        Box::new(move || {
            drop(scene_build);
            trees_work.shutdown();
            if let Some(document) = &document {
                document.content.release_loading();
            }
            drop((
                scene,
                document,
                startup_content,
                looks,
                window_layout,
                placements,
                visual_check,
                overlay_frame,
                overlay_tables,
                overlay_lay_ins,
                overlay_shown,
            ));
            if let Some(parts) = scene_parts {
                parts.shutdown();
            }
            if let Some(loading) = loading {
                loading.shutdown();
            }
            if let Some(dropper) = dropper {
                dropper.flush();
            }
            drop((worker_pool, shared_pool));
        })
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        if self.capture.as_ref().is_some_and(|capture| capture.exit) {
            self.refused("the window closed before its picture was saved");
        }
    }
}

impl Viewer {
    pub(crate) fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if self.options.window_dump {
            input.events.clear();
            input.events.push(egui::Event::PointerGone);
            input.hovered_files.clear();
            input.dropped_files.clear();
            input.focused = false;
            return;
        }
        crate::suite_input::apply(ctx, input);
    }

    pub(crate) fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Color32::from_rgba_unmultiplied(12, 12, 12, 180).to_normalized_gamma_f32()
    }

    pub(crate) fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        crate::perf_log::frame_start();
        let _other_cost = replay_frame::cpu::scope("frame.logic", Some("other"));
        if ctx.input(|input| input.viewport().visible()) == Some(false) {
            self.not_drawn();
        }
        {
            let _other_cost = replay_frame::cpu::scope("frame.load", Some("other"));
            self.poll(ctx);
        }
        self.follow_shown_maps(ctx, Some(frame));
    }

    pub(crate) fn run_turn(&mut self, ctx: &egui::Context, raw: egui::RawInput, frame: &mut eframe::Frame) -> egui::FullOutput {
        viewer_runtime::map_frame::run(ctx, raw, &mut Turn { viewer: self, frame, held: None })
    }

    pub(crate) fn tables(&self) -> Option<engine_executable::executable_tables::Tables> {
        self.document
            .as_ref()
            .and_then(|document| document.content.tables)
    }

    fn end_turn(&mut self, ended: Ended) {
        self.apart_shapes = ended.apart;
        if ended.limits {
            self.diagnostics_open = !self.diagnostics_open;
        }
    }
}

struct Turn<'a> {
    viewer: &'a mut Viewer,
    frame: &'a mut eframe::Frame,
    held: Option<TurnHeld>,
}

struct TurnHeld {
    pass: replay_frame::cpu::Scope,
    recording: Option<viewer_runtime::frame_writer::Pass<'static>>,
    drawn: bool,
}

impl viewer_runtime::map_frame::Surface for Turn<'_> {
    fn turn(&mut self, ctx: &egui::Context, room: egui::Rect, lay: &mut dyn Lay) -> Shown<'_> {
        self.viewer.logic(ctx, self.frame);
        crate::perf_log::frame_ui();
        self.viewer.placed = None;
        let tables = self.viewer.tables();
        let pass = replay_frame::cpu::scope("frame.ui", Some("other"));
        let recording = viewer_runtime::frame_writer::recorder().map(viewer_runtime::frame_writer::Recorder::pass);
        let (viewer, frame) = (&mut *self.viewer, &mut *self.frame);
        let (drawn, shown) = engine_executable::executable_tables::scope(tables, || viewer.update(ctx, room, lay, frame));
        self.held = Some(TurnHeld { pass, recording, drawn });
        shown
    }

    fn finish(&mut self, _ctx: &egui::Context, ended: Ended) {
        self.viewer.end_turn(ended);
        mark_frame_end();
        if let Some(TurnHeld { pass, recording, drawn }) = self.held.take() {
            if let Some(recording) = recording {
                recording.record(
                    self.viewer
                        .document
                        .as_ref()
                        .map(|document| (document.playback.hour(), document.hour_fraction)),
                    drawn,
                    "campaign",
                );
            }
            drop(pass);
        }
        self.viewer.trace_switch_frame();
        crate::perf_log::frame_end(self.viewer.presented_stamp().filter(|_| self.viewer.drawn_frame == crate::perf_log::frame_number()));
    }
}

impl Viewer {
    fn update(&mut self, ctx: &egui::Context, room: egui::Rect, lay: &mut dyn Lay, frame: &mut eframe::Frame) -> (bool, Shown<'_>) {
        let changes = self.take_view_events();
        self.changes.extend(changes);
        let waited = if profiling() && self.capture.is_some() {
            pace_profiled_frame()
        } else {
            Duration::ZERO
        };
        self.laps = Some(Laps::new(waited));
        {
            let _other_cost = replay_frame::cpu::scope("frame.load", Some("other"));
            self.poll(ctx);
        }
        self.follow_shown_maps(ctx, Some(frame));
        self.lap("poll");
        self.read_game_buttons();
        if !profiling() || self.capture.is_none() {
            self.profile_playback.configure(None, false);
        }
        if self.scene.is_some() && let Some(mut document) = self.document.take() {
            if profiling() && self.capture.is_some() {
                let mode = std::env::var("BATTLEPLAN_VIEWER_PROFILE").unwrap_or_default();
                let sweep_frames = profiling_sweep();
                let middle = sweep_frames.start + sweep_frames.len() as u32 / 2;
                let mut sought = false;
                if let Some(playhead) = &mut self.playhead {
                    if mode == "hours"
                        && (self.profile_frame == sweep_frames.start
                            || self.profile_frame == middle)
                    {
                        sought = true;
                        playhead.hour += if self.profile_frame == sweep_frames.start {
                            1
                        } else {
                            -1
                        };
                        playhead.fraction = 0.0;
                    }
                    if self.profile_frame == sweep_frames.start
                        && mode == "seek_end"
                        && let Some((_, last)) = document.playback.range(playhead.branch)
                    {
                        sought = true;
                        playhead.hour = last;
                        playhead.fraction = 0.0;
                    }
                }
                if sought {
                    self.animation_seek = true;
                }
                let playing = profile_playback::Mode::parse(&mode);
                self.playing = playing.is_some() && profiling_sweep().contains(&self.profile_frame);
                if let Some(mode) = playing {
                    self.speed = mode.speed();
                }
                self.profile_playback.configure(playing, self.playing);
                if self.playing
                    && !self.profile_playback.wall_active()
                    && let Some(head) = self.playhead
                {
                    let last = document
                        .playback
                        .range(head.branch)
                        .map_or(head.hour, |(_, last)| last);
                    self.tick_playhead(1.0 / hz(), last);
                }
                if playing.is_none()
                    && !mode.starts_with("pan:")
                    && !mode.starts_with("zoom:")
                    && let Some(playhead) = &mut self.playhead
                {
                    playhead.fraction = if !profiling_sweep().contains(&self.profile_frame) {
                        f64::from(self.options.hour_fraction)
                    } else {
                        f64::from((self.profile_frame - sweep_frames.start) % 120) / 120.0
                    };
                }
                let sweep = mode
                    .strip_prefix("pan:")
                    .and_then(|rate| {
                        rate.parse::<f32>()
                            .ok()
                            .map(|rate| (rate / hz() as f32, 1.0))
                    })
                    .or_else(|| {
                        mode.strip_prefix("zoom:").and_then(|factor| {
                            factor
                                .parse::<f32>()
                                .ok()
                                .filter(|factor| *factor > 0.0)
                                .map(|factor| (0.0, factor.powf(1.0 / hz() as f32)))
                        })
                    });
                if let Some((dx, zoom)) = sweep
                    && profiling_sweep().contains(&self.profile_frame)
                    && let Some(capture) = self.capture.as_mut()
                    && let Some((_, camera)) = capture.pinned.as_mut()
                    && let Some(camera) = camera.as_mut()
                {
                    camera.center[0] += dx;
                    camera.height = (camera.height * zoom).clamp(40.0, 900.0);
                }
                if self.profile_frame == sweep_frames.start
                    && let Some(next) = mode
                        .strip_prefix("mode:")
                        .and_then(viewer_map_modes::map_mode::MapMode::parse)
                {
                    self.choose_map_mode(next);
                }
                if mode == "fly"
                    && profiling_sweep().contains(&self.profile_frame)
                    && let Some(capture) = self.capture.as_mut()
                {
                    capture.time = capture.time.map(|time| time + (1.0 / hz()) as f32);
                }
            }
            self.lap("profile_sweep");
            let (drawn, shown) = self.window_frame(ctx, room, lay, frame.wgpu_render_state(), &mut document);
            self.document = Some(document);
            (drawn, shown)
        } else {
            self.release_audio();
            let pane = room.size();
            if pane.x > 0.0 && pane.y > 0.0 {
                self.known_pane_size = Some((pane, ctx.pixels_per_point()));
            }
            if self.loading.is_some() || self.building_scene() || !self.document_fallback_current() {
                ctx.request_repaint_after(Duration::from_millis(100));
                return (false, Shown::Opening { spinner: self.shows_own_loading(), look: &self.overlay_style });
            }
            match self.reported_error().map(str::to_owned) {
                Some(error) => {
                    let reduced = self.overlay_style.reduced;
                    let look = &**self.status_look.get_or_insert_with(|| Box::new(hud::default_look()));
                    (false, Shown::Failed { title: MAP_COULD_NOT_OPEN, error, look, reduced })
                }
                None => (false, Shown::Nothing),
            }
        }
    }

    fn presented_stamp(&self) -> Option<(replay_data::BranchId, replay_data::Hour, f64)> {
        let head = self.rendered.filter(|head| crate::playhead_host::whole_picture_drawn(self.shown_whole, Some(head.hour), ..))?;
        Some((head.branch, head.hour, self.drawn_at?))
    }
}

fn check_overlay() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BATTLEPLAN_VIEWER_CHECK_OVERLAY").is_some())
}

pub(crate) mod overlay_checks {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(crate) static LOOKED: AtomicU64 = AtomicU64::new(0);
    pub(crate) static COMPARED: AtomicU64 = AtomicU64::new(0);
    pub(crate) static NOTHING_NEW: AtomicU64 = AtomicU64::new(0);
    pub(crate) static ART_MOVED: AtomicU64 = AtomicU64::new(0);
    pub(crate) static ROWS_MISSED: AtomicU64 = AtomicU64::new(0);
    pub(crate) static LAYERS_MOVED: AtomicU64 = AtomicU64::new(0);
    pub(crate) static NO_OVERLAY: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn note(counter: &AtomicU64) {
        counter.fetch_add(1, Relaxed);
    }

    pub(crate) fn counted() -> [u64; 7] {
        [&LOOKED, &COMPARED, &NOTHING_NEW, &ART_MOVED, &ROWS_MISSED, &LAYERS_MOVED, &NO_OVERLAY].map(|counter| counter.load(Relaxed))
    }
}

fn check_anchor() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BATTLEPLAN_VIEWER_CHECK_ANCHOR").is_some())
}

fn placed_anchor(target: Playhead, moving: bool, speed: f64, age: Duration, last: i32) -> Playhead {
    let mut placed = target;
    if moving && speed > 0.0 {
        let fraction = placed.fraction + age.as_secs_f64() * speed;
        advance_clock(&mut placed, fraction, last);
    }
    placed
}

fn forward_only(current: Option<Playhead>, placed: Playhead, moving: bool) -> Playhead {
    match current {
        Some(current) if moving && current.branch == placed.branch => {
            let lead = f64::from(current.hour) - f64::from(placed.hour) + current.fraction
                - placed.fraction;
            if lead > 0.0 { current } else { placed }
        }
        _ => placed,
    }
}

fn tick_clock(head: &mut Playhead, speed: f64, seconds: f64, last: i32) -> bool {
    let step = seconds.max(0.0) * speed;
    advance_clock(head, head.fraction + step, last)
}

fn advance_clock(playhead: &mut Playhead, fraction: f64, last: i32) -> bool {
    if fraction >= f64::from(last) - f64::from(playhead.hour) {
        playhead.hour = last;
        playhead.fraction = 0.0;
        return false;
    }
    playhead.hour = (f64::from(playhead.hour) + fraction.floor()) as i32;
    playhead.fraction = fraction.fract();
    true
}

fn whole_picture(
    on: &crate::playhead_host::OnScreen,
    overlay: Option<replay_data::Hour>,
    hour: i32,
    playing: bool,
) -> bool {
    if !on.layers_show_at(hour, playing) {
        return false;
    }
    match playing {
        false => overlay == Some(hour),
        true => overlay.is_none_or(|shown| on.drawn.is_none_or(|drawn| shown <= drawn) && on.sought.is_none_or(|sought| sought <= shown)),
    }
}

fn refusal(error: &std::io::Error) -> String {
    format!("The map's playhead is refused: {error}")
}

pub(super) fn read_click<T>(lines: &mut Vec<String>, what: &str, read: Option<std::io::Result<T>>) -> Option<T> {
    match read.transpose() {
        Ok(value) => value,
        Err(error) => {
            lines.push(format!("{what}: {error}"));
            None
        }
    }
}

fn settle_models(side: &mut crate::playhead_host::MapSide, hour: replay_data::Hour, limit: Duration) -> Result<(), String> {
    let until = Instant::now() + limit;
    loop {
        let Some(units) = side.draws("units").then(|| viewer_layers_forces::units::of(side)).flatten() else { return Ok(()) };
        if units.figures_stand(hour) {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("The unit figures at hour {hour}: {} after {limit:?}", units.figures_state()));
        }
        side.settle_all().map_err(|error| format!("The unit figures at hour {hour}: {error}"))?;
    }
}

fn settle_plan(side: &mut crate::playhead_host::MapSide, hour: replay_data::Hour, limit: Duration) -> Result<(), String> {
    let until = Instant::now() + limit;
    let may_lag = side.orders_policy().may_lag();
    loop {
        let orders = side.draws("orders").then(|| side.parts().and_then(|(_, layers)| layers.iter().find_map(|layer| layer.any().downcast_ref::<viewer_layers_forces::orders::Orders>()))).flatten();
        let Some(orders) = orders.filter(|orders| may_lag || orders.perspective().is_some()) else { return Ok(()) };
        let made = orders.made_for();
        let ready = if may_lag { viewer_layer_core::layers::Layer::made_at(orders, hour) } else { made == Some(hour) };
        if ready {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("The battle plan at hour {hour}: the orders layer's plan stands for the rows at {made:?} after {limit:?} (none: a build or a table it learned is still coming)"));
        }
        side.settle_all().map_err(|error| format!("The battle plan at hour {hour}: {error}"))?;
        std::thread::sleep(Duration::from_micros(200));
    }
}

fn combat_left_out(interface: bool, out: Option<String>, art_moved: bool) -> (Option<String>, bool) {
    match (interface, out) {
        (false, _) => (Some("the map's interface is hidden in this camera mode, so the window's quads are not drawn".to_owned()), false),
        (true, Some(_)) if art_moved => (None, true),
        (true, out) => (out, false),
    }
}

fn saved_raid_waiting(raids: &viewer_raids::map::raids::RaidReport, requested: bool) -> Option<String> {
    if !requested {
        return None;
    }
    if raids.pending {
        return Some("its raid icons were still being built".to_owned());
    }
    (!raids.cycle_complete()).then(|| format!("its raid offers had evaluated {} of {} targets", raids.cycle.0, raids.cycle.1))
}

fn missed_tables(missed: &[replay_data::rows::TableId]) -> Option<String> {
    (!missed.is_empty()).then(|| missed.iter().map(|table| format!("{table:?}")).collect::<Vec<_>>().join(", "))
}

fn live_of(map: &Option<viewer_playback::side::SideThread>) -> Option<&viewer_playback::side::SideThread> {
    map.as_ref().filter(|side| side.failure().is_none())
}

fn head_wanted(capture: Option<bool>, hour: Option<replay_data::Hour>, window_dump: bool, drawing: bool, sample: Option<(replay_data::Hour, bool)>) -> crate::playhead_host::Head {
    use crate::playhead_host::Head;
    match (capture, hour) {
        (Some(paced), Some(hour)) if paced || !drawing => Head::Paced(hour),
        (Some(_), Some(hour)) => Head::Stepped(hour),
        (None, Some(hour)) if window_dump && drawing => Head::Stepped(hour),
        _ => sample.map_or(Head::Clock, |(hour, playing)| Head::Sample(hour, playing)),
    }
}

#[cfg(test)]
#[test]
fn a_frame_that_draws_no_map_waits_for_no_whole_picture() {
    use crate::playhead_host::Head;
    assert_eq!(head_wanted(Some(false), Some(7), false, true, None), Head::Stepped(7));
    assert_eq!(head_wanted(Some(false), Some(7), false, false, None), Head::Paced(7));
    assert_eq!(head_wanted(Some(true), Some(7), false, true, None), Head::Paced(7), "a paced capture waits for no picture");
    assert_eq!(head_wanted(None, Some(7), true, true, None), Head::Stepped(7));
    assert_eq!(head_wanted(None, Some(7), true, false, None), Head::Clock);
    assert_eq!(head_wanted(None, Some(7), false, true, None), Head::Clock, "a live window follows its clock");
    assert_eq!(head_wanted(None, None, true, true, None), Head::Clock);
    assert_eq!(head_wanted(None, Some(7), false, true, Some((7, true))), Head::Sample(7, true), "a hosted window shows the sample's hour");
}

fn builds_warnings(diagnostics: bool, capture: Option<&Capture>) -> bool {
    diagnostics || capture.is_some_and(|capture| capture.remaining == 0)
}

#[expect(clippy::too_many_arguments, reason = "the frame pacing flags read by the overlay loop")]
fn should_pace_moving(
    pacing_surface: bool,
    high_speed_or_busy: bool,
    shown_whole: bool,
    playing: bool,
    saved: bool,
    scrubbing: bool,
    camera_moved: bool,
    moved_now: bool,
    placed_now: bool,
    explicit_redraw: bool,
    clock_changed: bool,
    has_drawn_overlay: bool,
    paced_skips: u8,
) -> bool {
    pacing_surface
        && high_speed_or_busy
        && shown_whole
        && playing
        && !saved
        && !scrubbing
        && camera_moved
        && moved_now
        && !placed_now
        && !explicit_redraw
        && !clock_changed
        && has_drawn_overlay
        && paced_skips < 3
}

#[cfg(test)]
pub(crate) mod tests {
    pub(crate) fn origin() -> std::time::Instant {
        std::time::Instant::now()
    }

    #[test]
    fn playing_the_layers_are_the_pictures_hour_and_stopped_the_overlay_is_too() {
        let on = |drawn: Option<i32>, sought: Option<i32>| crate::playhead_host::OnScreen {
            head: 10,
            drawn,
            drawn_epoch: 0,
            sought,
            composing: false,
            settled: true,
            epoch: 0,
            lagging_layers_at: drawn,
            furthest: None,
            resets: 0,
            late_frames: 0,
        };
        let whole = |overlay: Option<i32>, hour: i32, playing: bool| super::whole_picture(&on(Some(8), None), overlay, hour, playing);
        assert!(whole(Some(8), 8, true), "the overlay of the layers' own hour");
        assert!(whole(Some(5), 8, true), "a layout a step behind: drawn over the layers, holding nothing");
        assert!(whole(None, 8, true), "before the first layout, the layers are the picture");
        assert!(!whole(Some(9), 8, true), "never an overlay of an hour the layers have not reached");
        assert!(!super::whole_picture(&on(Some(8), Some(7)), Some(6), 8, true));
        assert!(super::whole_picture(&on(Some(8), Some(7)), Some(7), 8, true));
        assert!(!super::whole_picture(&on(Some(8), Some(6)), None, 6, true), "a picture past the hour asked for");
        let composing = crate::playhead_host::OnScreen { composing: true, ..on(Some(6), Some(6)) };
        assert!(!super::whole_picture(&composing, None, 6, true), "a picture a reset is replacing");
        assert!(whole(Some(8), 8, false));
        assert!(!whole(Some(7), 8, false), "a paused picture is never left with an earlier overlay");
        assert!(!whole(None, 8, false));
    }

    #[test]
    fn window_dumps_discard_live_input_before_egui_sees_it() {
        for window_dump in [false, true] {
            let mut viewer = super::Viewer::create(
                super::Config::default(),
                super::Options {
                    window_dump,
                    ..Default::default()
                },
                None,
                std::sync::Arc::new(std::sync::Mutex::new(None)),
                None,
            );
            let ctx = egui::Context::default();
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
            for time in [0.0, 1.0] {
                let mut input = egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    focused: true,
                    events: vec![
                        egui::Event::PointerMoved(egui::pos2(639.0, 479.0)),
                        egui::Event::PointerButton {
                            pos: egui::pos2(639.0, 479.0),
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::CTRL,
                        },
                        egui::Event::Key {
                            key: egui::Key::F3,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::CTRL,
                        },
                        egui::Event::Text("live input".into()),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, 120.0),
                            phase: egui::TouchPhase::Move,
                            modifiers: egui::Modifiers::CTRL,
                        },
                    ],
                    hovered_files: vec![egui::HoveredFile::default()],
                    ..Default::default()
                };
                let events = input.events.clone();
                viewer.raw_input_hook(&ctx, &mut input);
                assert_eq!(input.screen_rect, Some(rect));
                assert_eq!(input.time, Some(time));
                assert_eq!(input.focused, !window_dump);
                assert_eq!(input.hovered_files.is_empty(), window_dump);
                if window_dump {
                    assert_eq!(input.events, vec![egui::Event::PointerGone]);
                } else {
                    assert_eq!(input.events, events);
                }
                let mut output = ctx.run_ui(input, |ui| {
                    ui.input(|input| {
                        assert_eq!(input.pointer.hover_pos().is_none(), window_dump);
                        assert_eq!(input.pointer.any_down(), !window_dump);
                        assert_eq!(input.key_down(egui::Key::F3), !window_dump);
                    });
                });
                output.textures_delta.clear();
            }
        }
    }

    #[test]
    fn profile_pointer_overrides_hover_only_for_profile_captures() {
        use super::profile_hover_point;
        let real = Some([30.0, 60.0]);
        let synthetic = Some([120.0, 240.0]);
        assert_eq!(
            profile_hover_point(real, synthetic, true, [640, 480], 1.5),
            Some([80.0, 160.0])
        );
        assert_eq!(
            profile_hover_point(real, synthetic, false, [640, 480], 1.5),
            Some([20.0, 40.0])
        );
        assert_eq!(
            profile_hover_point(real, None, true, [640, 480], 1.5),
            Some([20.0, 40.0])
        );
        assert_eq!(
            profile_hover_point(None, synthetic, false, [640, 480], 1.5),
            None
        );
        assert_eq!(
            profile_hover_point(None, synthetic, true, [640, 480], 1.5),
            Some([80.0, 160.0])
        );
        for point in [[640.0, 20.0], [20.0, 480.0], [-1.0, 20.0], [f32::NAN, 20.0]] {
            assert_eq!(
                profile_hover_point(real, Some(point), true, [640, 480], 1.0),
                None
            );
        }
    }

    use super::*;

    #[test]
    fn a_capture_builds_warnings_only_on_the_frames_that_can_save_them() {
        let capture = |remaining, frames| Capture {
            path: "capture.png".into(),
            remaining,
            pinned: None,
            exit: true,
            time: None,
            step: 0.25,
            frames,
            index: 0,
            paced: false,
            video: None,
        };
        assert!(!builds_warnings(false, None));
        for remaining in [0, 1, 3_321] {
            assert!(builds_warnings(true, Some(&capture(remaining, 1))));
        }
        assert!(builds_warnings(true, None));
        for (remaining, frames) in [(3_321, 1), (1, 1), (0, 1), (2, 3)] {
            let mut capture = capture(remaining, frames);
            let mut built = Vec::new();
            loop {
                built.push(builds_warnings(false, Some(&capture)));
                if capture.remaining > 0 {
                    capture.remaining -= 1;
                    continue;
                }
                if capture.frames == 1 {
                    break;
                }
                capture.frames -= 1;
                capture.index += 1;
                capture.remaining = 0;
            }
            let saved: Vec<_> = (0..built.len())
                .map(|frame| frame >= remaining as usize)
                .collect();
            assert_eq!(built, saved, "remaining {remaining}, frames {frames}");
            assert_eq!(
                built.iter().filter(|&&built| built).count(),
                frames as usize,
                "one build per saved frame"
            );
        }
    }

    #[test]
    fn occupation_controls_keep_independent_hits_and_follow_free_icon_visibility() {
        use viewer_gpu::icon_tracks::IconFamily;
        use viewer_native_gui::{
            free_icons::{Looks, Present},
            native_gui::HitGeometry,
            sprites::layer,
        };
        use viewer_map_icons::occupation_icons::{Hit, Hover};
        let parent = layer(5, 0, 0);
        let hits = [
            Hit {
                geometry: HitGeometry::test_rectangle([0, 0], [20, 10], [100, 100]),
                layer: parent,
                hover: Hover::Resistance { state: 7 },
            },
            Hit {
                geometry: HitGeometry::test_rectangle([10, 12], [10, 10], [100, 100]),
                layer: parent,
                hover: Hover::Modifier {
                    state: 7,
                    token: "synthetic_badge".into(),
                },
            },
        ];
        let mut report = CounterReport::default();
        assert_eq!(
            top_map_hit([5., 5.], &report, &[], &hits, None, None),
            Some(MapHit::Occupation(0))
        );
        assert_eq!(
            top_map_hit([15., 17.], &report, &[], &hits, None, None),
            Some(MapHit::Occupation(1))
        );
        assert_eq!(
            top_map_hit([5., 17.], &report, &[], &hits, None, None),
            None
        );
        let mut looks = Looks::default();
        let present = |alpha| Present {
            pivot: [10., 10.],
            scale: 2.,
            alpha,
            rank: 4,
        };
        looks.show(IconFamily::Occupation, parent, present(1.));
        assert_eq!(
            top_map_hit([20., 24.], &report, &[], &hits, Some(&looks), None),
            Some(MapHit::Occupation(1))
        );
        let absent = Looks::default();
        assert_eq!(
            top_map_hit([20., 24.], &report, &[], &hits, Some(&absent), None),
            None
        );
        let mut faint = Looks::default();
        faint.show(IconFamily::Occupation, parent, present(0.2));
        assert_eq!(
            top_map_hit([20., 24.], &report, &[], &hits, Some(&faint), None),
            None
        );
        let base_layer = layer(20, 0, 0);
        report
            .base_hits
            .push(viewer_native_gui::counter_hovers::unit_hits::Blocker {
                rect: [0., 0., 40., 40.],
                layer: base_layer,
            });
        looks.show(
            IconFamily::Bases,
            base_layer,
            Present {
                pivot: [10., 10.],
                scale: 1.,
                alpha: 1.,
                rank: 3,
            },
        );
        assert_eq!(
            top_map_hit([20., 24.], &report, &[], &hits, Some(&looks), None),
            Some(MapHit::Occupation(1))
        );
        looks.show(
            IconFamily::Occupation,
            parent,
            Present {
                rank: 2,
                ..present(1.)
            },
        );
        assert_eq!(
            top_map_hit([20., 24.], &report, &[], &hits, Some(&looks), None),
            Some(MapHit::Base(0))
        );
    }

    #[test]
    fn naval_regional_controls_own_hover_footprints_and_preserve_unsupported_blocking() {
        use viewer_counter_kit::{CounterReport, NavalRegionalControl, NavalRegionalHover};
        let mut report = CounterReport::default();
        report.naval_region_hovers.push(NavalRegionalHover {
            region: 7,
            control: NavalRegionalControl::Mines,
            rect: [0., 0., 10., 10.],
            layer: 8,
            hit: None,
            supported: true,
            text: None,
        });
        assert_eq!(
            top_map_hit([5., 5.], &report, &[], &[], None, None),
            Some(MapHit::NavalRegionHover(0))
        );
        assert_eq!(top_map_hit([15., 5.], &report, &[], &[], None, None), None);
        report.naval_region_hovers[0].supported = false;
        assert_eq!(
            top_map_hit([5., 5.], &report, &[], &[], None, None),
            Some(MapHit::Blocked)
        );
    }

    #[test]
    fn naval_mission_buttons_intercept_at_their_drawn_layer() {
        use viewer_counter_kit::{CounterReport, NavalMissionHit};
        use viewer_native_gui::counter_hovers::unit_hits::Blocker;
        let mut report = CounterReport::default();
        report.naval_mission_hits.push(NavalMissionHit {
            region: 7,
            mission: 2,
            rect: [0., 0., 10., 10.],
            layer: 8,
            text: None,
        });
        assert_eq!(
            top_map_hit([5., 5.], &report, &[], &[], None, None),
            Some(MapHit::NavalMission(0))
        );
        assert_eq!(top_map_hit([11., 5.], &report, &[], &[], None, None), None);
        report.base_hits.push(Blocker {
            rect: [0., 0., 10., 10.],
            layer: 9,
        });
        assert_eq!(
            top_map_hit([5., 5.], &report, &[], &[], None, None),
            Some(MapHit::Base(0))
        );
    }

    #[test]
    fn prepared_naval_mission_hover_keeps_exact_text_and_missions_footprint() {
        use viewer_counter_kit::NavalMissionHit;
        use viewer_gpu::icon_tracks::IconFamily;
        use viewer_native_gui::free_icons::{Looks, Present};
        let mut report = CounterReport::default();
        let text = Arc::new(Tooltip {
            title: "Fleet\n§YStatus§!".into(),
            body: "\u{15}active\nprepared mission detail".into(),
            refused: BTreeMap::from([("missing source".into(), 2)]),
        });
        let rect = [10., 10., 20., 20.];
        report.naval_mission_hits.push(NavalMissionHit {
            region: 7,
            mission: 0,
            rect,
            layer: 8,
            text: Some(Arc::clone(&text)),
        });
        let mut looks = Looks::default();
        looks.show(
            IconFamily::Missions,
            8,
            Present {
                pivot: [0., 0.],
                scale: 2.,
                alpha: 1.,
                rank: 0,
            },
        );
        let target = top_map_hit([50., 50.], &report, &[], &[], Some(&looks), None);
        assert_eq!(target, Some(MapHit::NavalMission(0)));
        let (shown, footprint) = prepared_naval_tooltip(&report, target).unwrap();
        assert!(Arc::ptr_eq(&shown, &text));
        assert_eq!(footprint, rect);
        assert_eq!(
            top_map_hit([65., 50.], &report, &[], &[], Some(&looks), None),
            None
        );
        report.naval_mission_hits[0].text = None;
        assert!(prepared_naval_tooltip(&report, target).is_none());
        assert_eq!(
            top_map_hit([50., 50.], &report, &[], &[], Some(&looks), None),
            target
        );
    }

    #[test]
    fn prepared_naval_convoy_hover_uses_its_own_text_and_footprint() {
        use viewer_counter_kit::{NavalRegionalControl, NavalRegionalHover};
        let text = Arc::new(Tooltip {
            title: "Convoys".into(),
            body: "recorded client operands".into(),
            refused: BTreeMap::new(),
        });
        let rect = [4., 6., 10., 12.];
        let mut report = CounterReport::default();
        report.naval_region_hovers.push(NavalRegionalHover {
            region: 7,
            control: NavalRegionalControl::Convoy(19),
            rect,
            layer: 8,
            hit: None,
            supported: true,
            text: Some(Arc::clone(&text)),
        });
        let target = top_map_hit([5., 7.], &report, &[], &[], None, None);
        assert_eq!(target, Some(MapHit::NavalRegionHover(0)));
        let (shown, footprint) = prepared_naval_tooltip(&report, target).unwrap();
        assert!(Arc::ptr_eq(&shown, &text));
        assert_eq!(footprint, rect);
        report.naval_region_hovers[0].supported = false;
        let target = top_map_hit([5., 7.], &report, &[], &[], None, None);
        assert_eq!(target, Some(MapHit::Blocked));
        assert!(prepared_naval_tooltip(&report, target).is_none());
    }

    #[test]
    fn regional_naval_grid_units_use_the_missions_transform() {
        use viewer_native_gui::{
            counter_hovers::unit_hits::{Hit, Kind},
            free_icons::{Looks, Present},
        };
        use viewer_gpu::icon_tracks::IconFamily;
        let mut report = CounterReport::default();
        report.unit_hits.push(Hit {
            ours: true,
            port: true,
            rect: [10., 10., 20., 20.],
            layer: 8,
            kind: Kind::TaskForce,
            members: Arc::from([19]),
            plate: None,
        });
        report.regional_naval_unit_hits.insert(0);
        let mut looks = Looks::default();
        looks.show(
            IconFamily::Missions,
            8,
            Present {
                pivot: [0., 0.],
                scale: 2.,
                alpha: 1.,
                rank: 0,
            },
        );
        assert_eq!(
            top_map_hit([50., 50.], &report, &[], &[], Some(&looks), None),
            Some(MapHit::Unit(0))
        );
        report.regional_naval_unit_hits.clear();
        assert_eq!(
            top_map_hit([50., 50.], &report, &[], &[], Some(&looks), None),
            None
        );
    }

    #[test]
    fn radar_toggle_hover_uses_the_top_base_and_never_a_covered_station() {
        use viewer_native_gui::counter_hovers::unit_hits::Blocker;
        let mut report = viewer_counter_kit::CounterReport::default();
        report.base_hits.push(Blocker {
            rect: [0., 0., 20., 20.],
            layer: 1,
        });
        report.radar_hits.insert(0, 7);
        assert_eq!(
            radar_province(
                top_map_hit([5., 5.], &report, &[], &[], None, None),
                &report
            ),
            Some(7)
        );
        report.base_hits.push(Blocker {
            rect: [0., 0., 20., 20.],
            layer: 2,
        });
        assert_eq!(
            radar_province(
                top_map_hit([5., 5.], &report, &[], &[], None, None),
                &report
            ),
            None
        );
        report.radar_hits.insert(1, 8);
        assert_eq!(
            radar_province(
                top_map_hit([5., 5.], &report, &[], &[], None, None),
                &report
            ),
            Some(8)
        );
    }

    #[test]
    fn task_force_children_outside_the_plate_keep_its_priority_and_block_unknown_hit_forms() {
        content_reader_script::test_game::enter();
        use viewer_native_gui::{
            counter_hovers::{task_force::{Control, Hover}, unit_hits::{Blocker, Hit, Kind}},
            sprites::layer,
        };
        let mut report = viewer_counter_kit::CounterReport::default();
        report.unit_hits.push(Hit {
            ours: true,
            port: false,
            rect: [20., 20., 66., 33.],
            kind: Kind::TaskForce,
            members: Arc::from([7]),
            layer: layer(10, 0, 0),
            plate: None,
        });
        report.task_force_hovers.push(Hover {
            control: Control::Carrier,
            unit_hit: 0,
            rect: [4., 20., 16., 16.],
            hit: None,
            authored: None,
            supported: true,
            ours: true,
            coarse: false,
            hidden: false,
            members: Arc::from([7]),
        });
        let point = [8., 24.];
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Unit(0))
        );
        report.base_hits.push(Blocker {
            rect: [0., 0., 40., 40.],
            layer: layer(11, 0, 0),
        });
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Base(0))
        );
        report.base_hits.clear();
        report.task_force_hovers[0].supported = false;
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Blocked)
        );
        report.unit_hits[0].kind = Kind::Division;
        assert_eq!(top_map_hit(point, &report, &[], &[], None, None), None);

        use viewer_native_gui::counter_hovers::task_force_port as port;
        report.unit_hits[0].kind = Kind::TaskForce;
        report.unit_hits[0].port = true;
        report.task_force_port_hovers.push(port::Hover {
            control: port::Control::Unbound,
            unit_hit: 0,
            rect: [4., 20., 16., 16.],
            hit: None,
            authored: None,
            supported: true,
            members: Arc::from([7]),
            metadata: port::Metadata {
                country: 1,
                visibility: 250,
                enemy: Ok(false),
                hold_fire: Some(false),
                idle: Some(false),
                no_regions: Some(false),
                pride: Some(false),
            },
        });
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Blocked)
        );
        let gui = content_reader_gui::gui::native::read(
            br#"guiTypes = { iconType = {
            name = unbound pdx_tooltip = TITLE
        } }"#,
        );
        report.task_force_port_hovers[0].authored =
            viewer_native_gui::counter_hovers::gui_authored::Authored::read(
                gui.template("unbound").unwrap(),
                false,
            );
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::PortTooltip(0))
        );
    }

    #[test]
    fn map_hits_follow_signed_layers_compose_order_and_actual_combat_attachment() {
        use viewer_native_gui::{counter_hovers::unit_hits::{Blocker, Hit, Kind}, sprites::layer};
        let rect = [0.0, 0.0, 20.0, 20.0];
        let point = [5.0, 5.0];
        let mut report = viewer_counter_kit::CounterReport::default();
        report.unit_hits.push(Hit {
            ours: true,
            port: false,
            rect,
            kind: Kind::Division,
            members: Arc::from([7]),
            layer: layer(-3, 0, 0),
            plate: None,
        });
        report.base_hits.push(Blocker {
            rect,
            layer: layer(-3, 0, 0),
        });
        report
            .faction_pin_hovers
            .push(viewer_counter_kit::PinHover {
                rect,
                theatre: (0, 0),
                regions: Arc::from([1]),
                layer: layer(-3, 0, 0),
            });
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Unit(0))
        );
        report.base_hits[0].layer = layer(4, 0, 0);
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Base(0))
        );
        report.faction_pin_hovers[0].layer = layer(5, 0, 0);
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Pin(0))
        );
        report.faction_pin_hovers.clear();
        let raid = viewer_raids::map::raids::tooltips::Hit {
            origin: [0.0, 0.0],
            size: [20.0, 20.0],
            key: viewer_raids::map::raids::tooltips::Key::Raid {
                id: 1,
                reference_type: 4,
                incoming: false,
            },
            province: 0,
            layer: layer(-2, 0, 0),
            supported: true,
        };
        assert_eq!(
            top_map_hit(point, &report, std::slice::from_ref(&raid), &[], None, None),
            Some(MapHit::Base(0))
        );
        report.base_hits.clear();
        assert_eq!(
            top_map_hit(point, &report, std::slice::from_ref(&raid), &[], None, None),
            Some(MapHit::Raid)
        );
        let mut same_layer_raid = raid.clone();
        same_layer_raid.layer = report.unit_hits[0].layer;
        assert_eq!(
            top_map_hit(
                point,
                &report,
                std::slice::from_ref(&same_layer_raid),
                &[],
                None,
                None
            ),
            Some(MapHit::Unit(0))
        );
        report.unit_hits[0].port = true;
        assert_eq!(
            top_map_hit(
                point,
                &report,
                std::slice::from_ref(&same_layer_raid),
                &[],
                None,
                None
            ),
            Some(MapHit::Raid)
        );
        report.unit_hits[0].port = false;
        report.combat_hits.push(CombatHit {
            selection: Selection::Land(1),
            rect,
            layer: layer(-1, 0, 0),
            order: 0,
            supported: true,
        });
        assert_eq!(
            top_map_hit(point, &report, std::slice::from_ref(&raid), &[], None, None),
            Some(MapHit::Combat(0))
        );
        report.combat_hits[0].layer = layer(-4, 0, 0);
        assert_eq!(
            top_map_hit(point, &report, std::slice::from_ref(&raid), &[], None, None),
            Some(MapHit::Raid)
        );
        report.combat_hits[0] = CombatHit {
            selection: Selection::Naval(1),
            rect,
            layer: layer(5, 0, 0),
            order: 1,
            supported: true,
        };
        let mut observer = report.combat_hits[0].clone();
        observer.order = 2;
        report.naval_marker_hovers.push(observer);
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::NavalObserver(0))
        );
        report.combat_hits[0].order = 2;
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Combat(0))
        );
        report.combat_hits[0].supported = false;
        report.naval_marker_hovers[0].supported = false;
        report
            .faction_pin_hovers
            .push(viewer_counter_kit::PinHover {
                rect,
                theatre: (0, 0),
                regions: Arc::from([1]),
                layer: layer(4, 0, 0),
            });
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Blocked)
        );
        report.combat_hits[0].supported = true;
        report.naval_marker_hovers[0].supported = true;
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Combat(0))
        );
        report.faction_pin_hovers.clear();
        report.combat_hits.clear();
        report.naval_marker_hovers.clear();
        let mut refused_raid = raid.clone();
        refused_raid.supported = false;
        assert_eq!(
            top_map_hit(
                point,
                &report,
                std::slice::from_ref(&refused_raid),
                &[],
                None,
                None
            ),
            Some(MapHit::Blocked)
        );
        assert_eq!(
            top_map_hit(
                [20.0, 5.0],
                &report,
                std::slice::from_ref(&raid),
                &[],
                None,
                None
            ),
            None
        );
        let viewport = [2048, 1152];
        let mut intel = viewer_raids::map::intel_icons::IntelHit {
            shapes: vec![
                viewer_native_gui::native_gui::HitGeometry::test_rectangle(
                    [0, 0],
                    [20, 20],
                    viewport,
                ),
            ],
            layer: layer(6, 0, 0),
            tooltip: Arc::new(Tooltip::default()),
        };
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, Some(&intel)),
            Some(MapHit::Intel)
        );
        intel.shapes[0].form = viewer_native_gui::native_gui::Hit::Alpha;
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, Some(&intel)),
            Some(MapHit::Intel)
        );
        assert_eq!(
            top_map_hit([30.0, 30.0], &report, &[], &[], None, Some(&intel)),
            None
        );
    }

    #[test]
    fn a_free_view_hits_the_nearest_shown_icon_in_its_own_layout() {
        use viewer_native_gui::{
            counter_hovers::unit_hits::{Blocker, Hit, Kind},
            free_icons::{Looks, Present},
            sprites::layer,
        };
        use viewer_gpu::icon_tracks::IconFamily;
        let mut report = viewer_counter_kit::CounterReport::default();
        report.unit_hits.push(Hit {
            ours: true,
            port: false,
            rect: [0.0, 0.0, 20.0, 20.0],
            kind: Kind::Division,
            members: Arc::from([7]),
            layer: layer(10, 0, 0),
            plate: None,
        });
        report.base_hits.push(Blocker {
            rect: [10.0, 0.0, 20.0, 20.0],
            layer: layer(3, 0, 0),
        });
        let point = [15.0, 5.0];
        assert_eq!(
            top_map_hit(point, &report, &[], &[], None, None),
            Some(MapHit::Unit(0))
        );
        let at = |rank, scale, alpha| Present {
            pivot: [10.0, 10.0],
            scale,
            alpha,
            rank,
        };
        let mut looks = Looks::default();
        looks.show(IconFamily::Columns, layer(10, 0, 0), at(0, 1.0, 1.0));
        looks.show(IconFamily::Bases, layer(3, 0, 0), at(1, 1.0, 1.0));
        assert_eq!(
            top_map_hit(point, &report, &[], &[], Some(&looks), None),
            Some(MapHit::Base(0))
        );
        let mut looks = Looks::default();
        looks.show(IconFamily::Columns, layer(10, 0, 0), at(0, 1.0, 1.0));
        looks.show(IconFamily::Bases, layer(3, 0, 0), at(1, 0.5, 1.0));
        assert_eq!(
            top_map_hit([18.0, 3.0], &report, &[], &[], Some(&looks), None),
            Some(MapHit::Unit(0))
        );
        let mut looks = Looks::default();
        looks.show(IconFamily::Bases, layer(3, 0, 0), at(1, 1.0, 0.2));
        assert_eq!(
            top_map_hit(point, &report, &[], &[], Some(&looks), None),
            None
        );
        let mut looks = Looks::default();
        looks.show(IconFamily::Combats, layer(10, 0, 0), at(0, 1.0, 1.0));
        assert_eq!(
            top_map_hit(point, &report, &[], &[], Some(&looks), None),
            None
        );
    }

    #[test]
    fn carrier_wing_controls_take_the_columns_transform_and_win_over_their_parent() {
        use viewer_native_gui::{
            counter_hovers::unit_hits::{Blocker, Hit, Kind},
            free_icons::{Looks, Present},
        };
        use viewer_gpu::icon_tracks::IconFamily;
        let mut report = viewer_counter_kit::CounterReport::default();
        report.base_hits.push(Blocker {
            rect: [10., 10., 20., 20.],
            layer: 7,
        });
        report.air_grid_hits.insert(
            0,
            viewer_counter_kit::AirGridHover {
                family: IconFamily::Columns,
                members: Some(Arc::new(vec![19])),
                text: Arc::default(),
            },
        );
        report.unit_hits.push(Hit {
            ours: true,
            port: false,
            rect: [0., 0., 40., 40.],
            kind: Kind::TaskForce,
            members: Arc::from([8]),
            layer: 7,
            plate: None,
        });
        let mut looks = Looks::default();
        looks.show(
            IconFamily::Columns,
            7,
            Present {
                pivot: [0., 0.],
                scale: 2.,
                alpha: 1.,
                rank: 0,
            },
        );
        assert_eq!(
            top_map_hit([50., 50.], &report, &[], &[], Some(&looks), None),
            Some(MapHit::Base(0))
        );
        report.air_grid_hits.get_mut(&0).unwrap().family = IconFamily::Bases;
        assert_eq!(
            top_map_hit([50., 50.], &report, &[], &[], Some(&looks), None),
            Some(MapHit::Unit(0))
        );
    }

    #[test]
    fn overlapping_land_and_naval_units_keep_separate_tooltip_namespaces() {
        use viewer_native_gui::counter_hovers::{
            land::{CounterControl, CounterHover},
            unit_hits::{Hit, Kind},
        };
        let members = Arc::from([7]);
        let hover = CounterHover {
            control: CounterControl::Normal,
            rect: [0.0, 0.0, 20.0, 20.0],
            authored: None,
            remaining: None,
            ours: true,
            coarse: false,
            hidden: false,
            railway_gun: false,
            members: Arc::clone(&members),
            timing: Arc::from([]),
        };
        let mut unit = Hit {
            ours: true,
            port: false,
            rect: hover.rect,
            kind: Kind::TaskForce,
            members,
            layer: 0,
            plate: None,
        };
        assert!(!land_hover_matches_unit(&hover, &unit));
        unit.kind = Kind::Division;
        assert!(land_hover_matches_unit(&hover, &unit));
        unit.kind = Kind::RailwayGun;
        assert!(!land_hover_matches_unit(&hover, &unit));
        let gun_hover = CounterHover {
            railway_gun: true,
            ..hover
        };
        assert!(land_hover_matches_unit(&gun_hover, &unit));
    }

    #[test]
    fn host_reanchors_keep_playback_forward_but_seeks_and_pauses_exact() {
        let current = Playhead {
            branch: 1,
            hour: 20,
            fraction: 0.75,
        };
        for target in [
            Playhead {
                hour: 19,
                ..current
            },
            Playhead {
                fraction: 0.25,
                ..current
            },
        ] {
            assert_eq!(forward_only(Some(current), target, true), current);
            assert_eq!(forward_only(Some(current), target, false), target);
        }
        let later = Playhead {
            hour: 21,
            fraction: 0.125,
            ..current
        };
        assert_eq!(forward_only(Some(current), later, true), later);
        let branch = Playhead {
            branch: 2,
            hour: 10,
            ..current
        };
        assert_eq!(forward_only(Some(current), branch, true), branch);
        assert_eq!(forward_only(None, current, true), current);
    }

    #[test]
    fn a_playing_anchor_is_placed_by_the_time_the_page_composed_it() {
        let target = Playhead {
            branch: 1,
            hour: 20,
            fraction: 0.5,
        };
        let placed = placed_anchor(target, true, 1_440.0, Duration::from_millis(250), 100_000);
        assert_eq!(placed.hour, 380);
        assert!((placed.fraction - 0.5).abs() < 1e-9, "{placed:?}");
        assert_eq!(
            placed_anchor(target, true, 1_440.0, Duration::ZERO, 100_000),
            target,
            "an anchor that arrived at once stands where it was composed"
        );
        assert_eq!(
            placed_anchor(target, false, 1_440.0, Duration::from_millis(250), 100_000),
            target,
            "a seek and a pause stand exactly where the page composed them"
        );
        assert_eq!(
            placed_anchor(target, true, 1_440.0, Duration::from_secs(10), 300).hour,
            300,
            "never past the branch's last hour"
        );
    }

    #[test]
    fn late_anchors_do_not_freeze_frames_and_controls_remain_exact() {
        let now = origin();
        let mut viewer = Viewer::create(
            Config::default(),
            Options::default(),
            None,
            Arc::new(Mutex::new(None)),
            None,
        );
        let host = Playhead {
            branch: 1,
            hour: 100,
            fraction: 0.0,
        };
        viewer.last_step = now;
        viewer.anchor_playback(host, true, 4.0, true, Duration::ZERO, now, 1_000);
        for frame in 1..=60 {
            let at = now + Duration::from_secs_f64(f64::from(frame) / 60.0);
            if frame % 3 == 0 {
                let delayed = Playhead {
                    fraction: 0.0,
                    hour: 100 + (frame - 3) / 15,
                    ..host
                };
                viewer.anchor_playback(delayed, true, 4.0, false, Duration::ZERO, at, 1_000);
            }
            viewer.tick_playhead(at.duration_since(viewer.last_step).as_secs_f64(), 1_000);
            viewer.last_step = at;
            let head = viewer.playhead.unwrap();
            let position = f64::from(head.hour) + head.fraction;
            assert!((position - (100.0 + f64::from(frame) / 15.0)).abs() < 1e-7);
        }
        viewer.anchor_playback(host, false, 4.0, false, Duration::ZERO, now + Duration::from_secs(1), 1_000);
        assert_eq!(viewer.playhead, Some(host));
        assert!(!viewer.playing);
        viewer.anchor_playback(host, true, 0.25, false, Duration::ZERO, now + Duration::from_secs(1), 1_000);
        assert_eq!(viewer.playhead, Some(host));
        viewer.tick_playhead(0.5, 1_000);
        assert_eq!(viewer.playhead.unwrap().fraction, 0.125);
        viewer.anchor_playback(host, true, 0.25, true, Duration::ZERO, now + Duration::from_secs(1), 1_000);
        assert_eq!(viewer.playhead, Some(host));
        assert!(!tick_clock(
            viewer.playhead.as_mut().unwrap(),
            1440.0,
            1.0,
            1_000
        ));
        assert_eq!(viewer.playhead.unwrap().hour, 1_000);
    }

    #[test]
    fn late_playing_anchors_cannot_rewind_a_clock_at_the_branch_end() {
        let now = Instant::now();
        let mut viewer = Viewer::create(
            Config::default(),
            Options::default(),
            None,
            Arc::new(Mutex::new(None)),
            None,
        );
        viewer.last_step = now;
        let head = Playhead {
            branch: 1,
            hour: 99,
            fraction: 0.0,
        };
        viewer.anchor_playback(head, true, 4.0, true, Duration::ZERO, now, 100);
        viewer.tick_playhead(0.5, 100);
        assert!(!viewer.playing);
        let delayed = Playhead {
            fraction: 0.5,
            ..head
        };
        viewer.anchor_playback(
            delayed,
            true,
            4.0,
            false,
            Duration::ZERO,
            now + Duration::from_millis(500),
            100,
        );
        assert_eq!(viewer.playhead.unwrap().hour, 100);
        assert!(!viewer.playing);
    }

    #[test]
    fn every_transport_action_places_its_late_anchor_without_moving_the_map_backwards() {
        const LAST: i32 = 100_000;
        let now = Instant::now();
        let mut viewer = Viewer::create(
            Config::default(),
            Options::default(),
            None,
            Arc::new(Mutex::new(None)),
            None,
        );
        viewer.last_step = now;
        let head = |position: f64| Playhead {
            branch: 1,
            hour: position.floor() as i32,
            fraction: position - position.floor(),
        };
        let position = |viewer: &Viewer| {
            let head = viewer.playhead.expect("a clock");
            f64::from(head.hour) + head.fraction
        };
        let tick_to = |viewer: &mut Viewer, ms: u64| {
            let at = now + Duration::from_millis(ms);
            viewer.tick_playhead(at.duration_since(viewer.last_step).as_secs_f64(), LAST);
            viewer.last_step = at;
        };
        let send = |viewer: &mut Viewer, at: f64, playing, speed, sought, composed: u64, arrived: u64| {
            viewer.anchor_playback(
                head(at),
                playing,
                speed,
                sought,
                Duration::from_millis(arrived - composed),
                now + Duration::from_millis(arrived),
                LAST,
            );
        };
        send(&mut viewer, 1_000.0, true, 1_440.0, true, 0, 0);
        assert_eq!(position(&viewer), 1_000.0);
        assert!(viewer.playing);
        tick_to(&mut viewer, 120);
        assert!((position(&viewer) - 1_172.8).abs() < 1e-6, "{}", position(&viewer));
        send(&mut viewer, 1_144.0, true, 24.0, false, 100, 120);
        assert!((position(&viewer) - 1_172.8).abs() < 1e-6, "a speed change never steps back: {}", position(&viewer));
        assert_eq!(viewer.speed, 24.0);
        tick_to(&mut viewer, 1_120);
        send(&mut viewer, 1_168.48, false, 24.0, false, 1_120, 1_140);
        assert_eq!(viewer.playhead, Some(head(1_168.48)), "a pause stands where it was composed");
        assert!(!viewer.playing);
        send(&mut viewer, 1_168.48, true, 1_440.0, false, 1_200, 1_240);
        assert!((position(&viewer) - 1_226.08).abs() < 1e-4, "{}", position(&viewer));
        assert!(viewer.playing);
        send(&mut viewer, 500.0, true, 1_440.0, true, 1_300, 1_400);
        assert_eq!(viewer.playhead, Some(head(500.0)), "a seek stands where it was composed");
        send(&mut viewer, 501.0, false, 1_440.0, true, 1_500, 1_560);
        assert_eq!(viewer.playhead, Some(head(501.0)));
        assert!(!viewer.playing);
    }

    #[test]
    fn fractional_host_rates_advance_every_frame_and_finish_exactly() {
        for speed in [0.25, 24.0, 720.0, 1440.25] {
            let mut head = Playhead {
                branch: 1,
                hour: 100,
                fraction: 0.375,
            };
            for _ in 0..240 {
                let fraction = head.fraction + speed / 240.0;
                assert!(advance_clock(&mut head, fraction, 10_000));
            }
            let position = f64::from(head.hour) + head.fraction;
            assert!(
                (position - (100.375 + speed)).abs() < 0.0001,
                "{speed}: {position}"
            );
            assert!(!advance_clock(&mut head, 10_000.0, 10_000));
            assert_eq!((head.hour, head.fraction), (10_000, 0.0));
        }
    }

    #[test]
    fn the_playback_clock_runs_without_the_builders_and_stops_at_the_end() {
        let mut head = Playhead {
            branch: 1,
            hour: 10,
            fraction: 0.0,
        };
        assert!(advance_clock(&mut head, 6.25, 30));
        assert_eq!((head.hour, head.fraction), (16, 0.25));
        assert!(!advance_clock(&mut head, 100.0, 30));
        assert_eq!((head.hour, head.fraction), (30, 0.0));
        head.hour = i32::MIN;
        assert!(advance_clock(&mut head, 3_000_000_000.25, i32::MAX));
        assert_eq!((head.hour, head.fraction), (852_516_352, 0.25));
    }

    fn closes(output: &egui::FullOutput) -> bool {
        output.viewport_output.values().any(|viewport| viewport.commands.iter().any(|command| matches!(command, egui::ViewportCommand::Close)))
    }

    #[test]
    fn failed_replay_load_ends_every_capture_by_name() {
        for disconnected in [false, true] {
            for window_dump in [false, true] {
                let failure = Arc::new(Mutex::new(None));
                let mut viewer = Viewer::create(
                    Config::default(),
                    Options { replay: Some("broken.battleplan".into()), out: Some("capture.png".into()), window_dump, ..Default::default() },
                    None,
                    Arc::clone(&failure),
                    None,
                );
                let (send, receive) = mpsc::channel();
                viewer.loading = Some(content_load::Load::of(receive));
                let expected = if disconnected {
                    "Replay loader stopped before returning a result"
                } else {
                    send.send(Err("unsupported replay format".into())).unwrap();
                    "unsupported replay format"
                };
                drop(send);
                let ctx = egui::Context::default();
                let mut output = ctx.run_ui(Default::default(), |ui| viewer.poll(ui.ctx()));
                output.textures_delta.clear();
                assert!(viewer.loading.is_none());
                assert!(viewer.capture.is_none(), "no capture stays armed");
                assert_eq!(viewer.error.as_deref(), Some(expected));
                assert_eq!(closes(&output), window_dump);
                let reported = failure.lock().unwrap().clone();
                if window_dump {
                    let message = reported.unwrap();
                    assert!(message.contains("capture.png") && message.contains("replay could not be loaded") && message.contains(expected), "{message}");
                } else {
                    assert!(reported.is_none(), "a map without a capture fails no process");
                }
            }
        }
    }

    #[test]
    fn a_capture_in_a_recorded_gap_is_refused_by_name() {
        for window_dump in [false, true] {
            let failure = Arc::new(Mutex::new(None));
            let mut viewer = Viewer::create(
                Config::default(),
                Options { out: Some("unavailable.png".into()), window_dump, ..Default::default() },
                None,
                Arc::clone(&failure),
                None,
            );
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(Default::default(), |ui| {
                viewer.hour_error(Some("hour 12 was not recorded".into()), ui.ctx());
            });
            output.textures_delta.clear();
            assert_eq!(closes(&output), window_dump);
            assert!(viewer.capture.is_none(), "no capture stays armed in the gap");
            assert_eq!(viewer.map_error.as_deref(), Some("hour 12 was not recorded"));
            let reported = failure.lock().unwrap().clone();
            if window_dump {
                assert_eq!(reported.as_deref(), Some("Capture unavailable.png failed: hour 12 was not recorded"));
            } else {
                assert!(reported.is_none(), "a map without a capture fails no process");
                assert!(viewer.error.is_none(), "nor becomes the map's error");
            }
        }
    }

    fn window_dump_viewer() -> Viewer {
        Viewer::create(
            Config::default(),
            Options { out: Some("frame.png".into()), window_dump: true, ..Default::default() },
            None,
            Arc::default(),
            None,
        )
    }

    fn remaining(viewer: &Viewer) -> Option<u32> {
        viewer.capture.as_ref().map(|capture| capture.remaining)
    }

    #[test]
    fn a_saved_frame_whose_overlay_the_art_moved_under_paints_it_again() {
        let mut viewer = window_dump_viewer();
        viewer.capture.as_mut().expect("a window dump captures").remaining = 0;
        viewer.overlay_fraction = Some(0.0);
        viewer.hold_saved_frame(10, Some(true), None, &egui::Context::default()).unwrap();
        assert_eq!(remaining(&viewer), Some(1), "not saved over a layout older than its art");
        assert_eq!(viewer.overlay_fraction, None, "the next frame paints the overlay");
        assert!(viewer.overlay_art_moved, "and lays its hour out again over the art");

        viewer.capture.as_mut().expect("still capturing").remaining = 0;
        viewer.overlay_fraction = Some(0.0);
        viewer.overlay_art_moved = false;
        viewer.hold_saved_frame(10, Some(false), None, &egui::Context::default()).unwrap();
        assert_eq!(remaining(&viewer), Some(0), "laid out over its art, the frame is saved");
        assert_eq!(viewer.overlay_fraction, Some(0.0), "and nothing is painted again");
        assert!(!viewer.overlay_art_moved);

        viewer.hold_saved_frame(10, None, None, &egui::Context::default()).unwrap();
        assert_eq!(remaining(&viewer), Some(1), "no overlay yet: it waits for one");
    }

    #[test]
    fn a_saved_frame_whose_art_never_stops_moving_is_refused_by_name() {
        let mut viewer = window_dump_viewer();
        viewer.capture.as_mut().expect("a window dump captures").remaining = 0;
        let refused = (0..=SETTLES).find_map(|_| viewer.hold_saved_frame(10, Some(true), None, &egui::Context::default()).err());
        let refused = refused.expect("refused within its frames");
        assert!(refused.contains("hour 10"), "{refused}");
        assert!(viewer.capture.is_none(), "and the dump ends unsaved");
        assert!(viewer.failure.lock().unwrap().as_deref().is_some_and(|failure| failure.contains("hour 10")), "reporting why");

        let mut viewer = window_dump_viewer();
        for _ in 0..SETTLES * 3 {
            viewer.hold_saved_frame(10, Some(true), None, &egui::Context::default()).unwrap();
            viewer.hold_saved_frame(10, Some(false), None, &egui::Context::default()).unwrap();
        }
        assert_eq!(viewer.overlay_art_retries, 0, "a layout that caught up ends the run of retries");
    }

    #[test]
    fn a_saved_frame_held_past_its_bound_is_refused_naming_what_it_waited_for() {
        let waiting = || Some("its raid offers had evaluated 100 of 616 targets".to_owned());
        let ctx = egui::Context::default();
        let mut viewer = window_dump_viewer();
        viewer.hold_saved_frame_within(10, Some(false), waiting(), HELD_GIVEN_UP, &ctx).unwrap();
        assert!(viewer.capture.is_some(), "held within its bound");
        let refused = viewer.hold_saved_frame_within(10, Some(false), waiting(), Duration::ZERO, &ctx).unwrap_err();
        assert!(refused.contains("hour 10") && refused.contains("100 of 616 targets"), "{refused}");
        assert!(viewer.capture.is_none(), "the dump ends unsaved");
        assert!(viewer.failure.lock().unwrap().as_deref().is_some_and(|failure| failure.contains("100 of 616 targets")));

        let mut viewer = window_dump_viewer();
        viewer.capture.as_mut().expect("a window dump captures").remaining = 1000;
        viewer.hold_saved_frame_within(10, Some(false), waiting(), Duration::ZERO, &ctx).unwrap();
        assert!(viewer.capture.is_some());
    }

    #[test]
    fn a_saved_frame_that_cannot_draw_its_hour_is_refused_by_name() {
        let ctx = egui::Context::default();
        let mut viewer = window_dump_viewer();
        let no_picture = || "no picture of it was composed".to_owned();
        viewer.wait_to_draw_within(10, no_picture, HELD_GIVEN_UP, &ctx).unwrap();
        assert!(viewer.capture.is_some(), "waited within its bound");
        let refused = viewer.wait_to_draw_within(10, no_picture, Duration::ZERO, &ctx).unwrap_err();
        assert!(refused.contains("hour 10") && refused.contains("no picture"), "{refused}");
        assert!(viewer.failure.lock().unwrap().as_deref().is_some_and(|failure| failure.contains("no picture")));
    }

    #[test]
    fn a_window_dump_closed_before_it_saved_fails_by_name() {
        let viewer = window_dump_viewer();
        let failure = Arc::clone(&viewer.failure);
        drop(viewer);
        assert!(failure.lock().unwrap().as_deref().is_some_and(|failure| failure.contains("frame.png") && failure.contains("window closed")));
        let viewer = Viewer::create(Config::default(), Options::default(), None, Arc::default(), None);
        let failure = Arc::clone(&viewer.failure);
        drop(viewer);
        assert!(failure.lock().unwrap().is_none(), "no capture, no failure");
    }

    #[test]
    fn a_saved_frame_waits_for_its_combat_window_and_refuses_one_that_cannot_open() {
        let mut viewer = window_dump_viewer();
        assert_eq!(viewer.saved_combat(true, None), Ok(true), "no window asked for");
        viewer.combat_rows.pending = Some(viewer_combat::Selector::Id(5));
        assert_eq!(viewer.saved_combat(true, None), Ok(false), "the combat named at load is not resolved yet");
        viewer.combat_rows.pending = None;
        viewer.combat_rows.selector_refused = Some("no recorded combat matches Id(5) at hour 10".into());
        assert!(viewer.saved_combat(true, None).is_err_and(|why| why.contains("Id(5)")), "it matched nothing: refused by name");
    }

    #[test]
    fn a_window_named_at_load_that_reads_no_rows_opens_without_them() {
        use viewer_combat::Selector;
        for selector in [Selector::AirRegion(8), Selector::State(362), Selector::NavalRegion(4)] {
            let mut viewer = window_dump_viewer();
            viewer.combat_rows.pending = Some(selector);
            let _ = viewer.combat_prepared();
            assert!(viewer.combat_rows.pending.is_none(), "{selector:?} is not left waiting for rows");
            assert_eq!(viewer.combat.selection, selector.direct(), "{selector:?} opens its window");
        }
    }

    #[test]
    fn a_combat_named_at_load_that_cannot_be_looked_up_is_refused_within_a_bound() {
        let mut viewer = window_dump_viewer();
        viewer.combat_rows.pending = Some(viewer_combat::Selector::Province(362));
        for _ in 0..100 {
            assert_eq!(viewer.saved_combat(false, None), Ok(false), "no picture yet: it waits");
        }
        let refused = (0..=SETTLES).find_map(|_| viewer.saved_combat(true, None).err());
        assert!(refused.is_some_and(|why| why.contains("Province(362)") && why.contains("LandCombats")), "refused by name within its frames");
    }

    #[test]
    fn a_named_window_drawn_empty_while_its_art_arrives_is_drawn_again() {
        let empty = || Some("the window drew no quads".to_owned());
        assert_eq!(combat_left_out(true, empty(), true), (None, true), "its art moved: drawn again");
        assert_eq!(combat_left_out(true, empty(), false), (empty(), false), "its art stands still: refused");
        assert_eq!(combat_left_out(true, None, true), (None, false), "drawn: nothing to wait for");
        assert!(combat_left_out(false, None, true).0.is_some(), "a hidden interface is refused whatever the art");
    }

    #[test]
    fn a_combat_named_at_load_that_is_not_drawn_is_refused() {
        let mut viewer = window_dump_viewer();
        viewer.combat.open(viewer_engagements::combat_selection::Selection::Naval(2));
        viewer.combat.close();
        assert_eq!(viewer.saved_combat(true, None), Ok(true), "not named at load: a closed window is no window");
        viewer.options.combat = Some(viewer_combat::Selector::Id(2));
        assert!(viewer.saved_combat(true, None).is_err(), "named at load and closed: refused");
    }

    #[test]
    fn a_capture_far_from_its_readback_lays_nothing_out_again() {
        let mut viewer = window_dump_viewer();
        viewer.capture.as_mut().expect("a window dump captures").remaining = 1000;
        viewer.overlay_fraction = Some(0.0);
        viewer.hold_saved_frame(10, Some(true), None, &egui::Context::default()).unwrap();
        assert_eq!(remaining(&viewer), Some(1000));
        assert_eq!(viewer.overlay_fraction, Some(0.0), "nothing painted again");
        assert!(!viewer.overlay_art_moved, "nor laid out again");
        assert_eq!(viewer.overlay_art_retries, 0);
    }

    #[test]
    fn place_painting_does_not_keep_prior_camera_placement_when_leaving_the_pad() {
        use viewer_gpu::{
            icon_tracks::{Head, IconAnchor, IconFamily},
            camera::{MapDefines, MapSize, Placement},
        };
        use viewer_native_gui::{anchored::Refused, sprites::{Batch, Quad}};
        let placed = Placement::map([1000.0, 500.0], 110.0).on(MapSize::TEST, MapDefines::test());
        let outside_pad = Placement::map([1020.0, 500.0], 110.0).on(MapSize::TEST, MapDefines::test());
        let zoomed = Placement::map([1000.0, 500.0], 140.0).on(MapSize::TEST, MapDefines::test());
        let make_batch = |x: f32| {
            let mut batch = Batch::default();
            batch.quads.push(Quad {
                texture: 0,
                rect: [x, 200.0, 4.0, 4.0],
                uv: [0.0; 4],
                color: [1.0; 4],
                rotation: None,
                layer: 0,
                shade: 0.0,
                exact: None,
                anchor: Some(IconAnchor {
                    world: [1000.0, 10.0, 500.0],
                    cutoff: f32::INFINITY,
                    family: IconFamily::Columns,
                    moves: None,
                }),
                zoom: None,
                present: None,
            });
            batch
        };
        let mut viewer = Viewer::create(
            Config::default(),
            Options::default(),
            None,
            Arc::default(),
            None,
        );
        viewer.overlay_placed = Some(placed);
        viewer.overlay_placed_view = Some(([1600, 900], 1.0f32.to_bits()));
        viewer.overlay = Some(make_batch(100.0));
        assert_eq!(
            viewer
                .place_painting(outside_pad, [1600, 900], 1.0, Head::default())
                .unwrap(),
            super::PaintingPlaced::Refused(Refused::PastThePad)
        );
        assert_eq!(
            viewer
                .place_painting(zoomed, [1600, 900], 1.0, Head::default())
                .unwrap(),
            super::PaintingPlaced::Refused(Refused::NotAMove)
        );
        let mut repainted = false;
        let withheld = viewer
            .finish_painting(
                outside_pad,
                [1600, 900],
                1.0,
                Head::default(),
                0.25,
                false,
                |viewer| {
                    repainted = true;
                    viewer.overlay_placed = Some(outside_pad);
                    viewer.overlay_placed_view = Some(([1600, 900], 1.0f32.to_bits()));
                    viewer.overlay = Some(make_batch(42.0));
                    Ok(true)
                },
            )
            .unwrap();
        assert!(repainted, "leaving the placement pad triggers relayout and repaint");
        assert_eq!(withheld, None);
        assert_eq!(viewer.overlay_placed, Some(outside_pad));
        assert!(!viewer.overlay_unpainted);
        assert_eq!(viewer.overlay_fraction, Some(0.25));
        assert_eq!(viewer.overlay.as_ref().unwrap().quads[0].rect[0], 42.0);
        assert_eq!(
            viewer.saved_overlay_camera_waiting(true, outside_pad, [1600, 900], 1.0),
            None
        );
        assert!(
            viewer
                .saved_overlay_camera_waiting(true, zoomed, [1600, 900], 1.0)
                .is_some(),
            "saved frames require overlay geometry for the requested camera"
        );
        viewer.overlay_placed = Some(placed);
        viewer.overlay = Some(make_batch(100.0));
        let withheld = viewer
            .finish_painting(
                zoomed,
                [1600, 900],
                1.0,
                Head::default(),
                0.5,
                false,
                |_| Ok(false),
            )
            .unwrap();
        assert_eq!(withheld, Some(Refused::NotAMove));
        assert!(viewer.overlay.is_none(), "refused painting is withheld, never kept at prior camera");
        assert!(viewer.overlay_unpainted);
        assert_eq!(viewer.overlay_fraction, None);
        assert_eq!(viewer.overlay_drawn_fraction, None);
        assert!(
            viewer
                .overlay_loading
                .iter()
                .any(|line| line.contains(Refused::NotAMove.why())),
            "{:?}",
            viewer.overlay_loading
        );
        assert!(
            viewer
                .saved_overlay_camera_waiting(true, zoomed, [1600, 900], 1.0)
                .is_some()
        );
    }

    #[test]
    fn an_export_frame_between_hours_is_taken_at_the_head_its_picture_and_overlay_were_painted_for() {
        use viewer_gpu::{
            camera::{MapDefines, MapSize, Placement},
            icon_tracks::Head,
        };
        let camera = Placement::map([1000.0, 500.0], 110.0).on(MapSize::TEST, MapDefines::test());
        let mut viewer = Viewer::create(Config::default(), Options::default(), None, Arc::default(), None);
        viewer.overlay_placed = Some(camera);
        viewer.overlay_placed_view = Some(([1600, 900], 1.0f32.to_bits()));
        viewer.overlay = Some(viewer_native_gui::sprites::Batch::default());
        let (branch, hour, fraction) = (7, 60_769_860, 0.4_f64 - 1.5e-9);
        let head = Head { hour, fraction: fraction as f32 };
        viewer.finish_painting(camera, [1600, 900], 1.0, head, 0.0, false, |_| Ok(false)).unwrap();
        viewer.rendered = Some(Playhead { branch, hour, fraction: f64::from(head.fraction) });
        assert!(viewer.export_shows(branch, hour, fraction, true), "the frame at {fraction} is the one painted at {head:?}, with its overlay");
        assert!(!viewer.export_shows(branch, hour, 0.8, true), "nor is it taken for a later fraction of the same hour");
    }

    #[test]
    fn failed_reprojection_on_resize_or_scale_withholds_overlay_without_stamping_view() {
        use viewer_gpu::{icon_tracks::Head, camera::{MapDefines, MapSize, Placement}};
        use viewer_native_gui::{anchored::Refused, sprites::{Batch, Quad}};
        let placed = Placement::map([1000.0, 500.0], 110.0).on(MapSize::TEST, MapDefines::test());
        let make_batch = || {
            let mut batch = Batch::default();
            batch.quads.push(Quad {
                texture: 0,
                rect: [100.0, 200.0, 4.0, 4.0],
                uv: [0.0; 4],
                color: [1.0; 4],
                rotation: None,
                layer: 0,
                shade: 0.0,
                exact: None,
                anchor: None,
                zoom: None,
                present: None,
            });
            batch
        };
        let mut viewer = Viewer::create(
            Config::default(),
            Options::default(),
            None,
            Arc::default(),
            None,
        );
        let original_view = ([1600, 900], 1.0f32.to_bits());
        for (pixels, ui_scale) in [([1280, 720], 1.0f32), ([1600, 900], 1.5f32)] {
            viewer.overlay_placed = Some(placed);
            viewer.overlay_placed_view = Some(original_view);
            viewer.overlay = Some(make_batch());
            viewer.overlay_unpainted = false;
            viewer.overlay_fraction = Some(0.25);
            viewer.overlay_drawn_fraction = Some(0.25);
            viewer.overlay_loading.clear();
            assert_eq!(
                viewer
                    .place_painting(placed, pixels, ui_scale, Head::default())
                    .unwrap(),
                super::PaintingPlaced::Refused(Refused::NotAMove),
                "resize or scale change at the same camera must not treat prior viewport geometry as placed"
            );
            let withheld = viewer
                .finish_painting(
                    placed,
                    pixels,
                    ui_scale,
                    Head::default(),
                    0.25,
                    false,
                    |_| Ok(false),
                )
                .unwrap();
            assert_eq!(withheld, Some(Refused::NotAMove));
            assert_eq!(
                viewer.overlay_placed_view,
                Some(original_view),
                "failed reprojection must never stamp the requested viewport or scale"
            );
            assert!(viewer.overlay.is_none(), "stale batch is dropped on failed reprojection");
            assert!(viewer.overlay_unpainted);
            assert_eq!(viewer.overlay_fraction, None);
            assert_eq!(viewer.overlay_drawn_fraction, None);
            assert!(
                viewer
                    .saved_overlay_camera_waiting(true, placed, pixels, ui_scale)
                    .is_some(),
                "saved frame must refuse geometry whose viewport or scale failed to reproject"
            );
        }
        viewer.overlay_placed = Some(placed);
        viewer.overlay_placed_view = Some(original_view);
        viewer.overlay = Some(make_batch());
        viewer.overlay_unpainted = false;
        viewer.overlay_fraction = Some(0.0);
        viewer.overlay_drawn_fraction = Some(0.0);
        viewer.overlay_loading.clear();
        viewer.withhold_overlay("injected projection failure");
        assert!(viewer.overlay.is_none(), "paused projection failure clears stale overlay batch");
        assert!(viewer.overlay_unpainted);
        assert_eq!(viewer.overlay_fraction, None);
        assert_eq!(viewer.overlay_drawn_fraction, None);
        assert!(
            viewer
                .overlay_loading
                .iter()
                .any(|line| line.contains("injected projection failure"))
        );
    }

    #[test]
    fn paused_dashboard_widget_holds_ambient_animation_while_full_map_stays_live() {
        let tables = content_reader_script::test_game::executable().build();
        engine_executable::executable_tables::scope(Some(tables), || {
        use content_reader_gui::pdxshader::program::Stage;
        use shader_pipeline::{Buffer, Compiled, ScalarKind, Shader, VertexInput, binding};
        use viewer_gpu::gpu_contract::{DEPTH_FORMAT, SCENE_FORMAT, SeaBed, Targets, read_texture};
        use viewer_terrain::water_shader::{Inputs as WaterInputs, Water};

        let (_guard, device, queue) = viewer_gpu::test_support::gpu::device();
        let source = content_reader_gui::pdxshader::program::read_with(b"water.shader", &|path| {
            Some(if path == b"water.shader" {
                b"Effect water { }".to_vec()
            } else {
                Vec::new()
            })
        })
        .unwrap();
        let time_binding = binding(3, Stage::Pixel);
        let vertex = Shader {
            wgsl: "@vertex fn main(@location(0) pos: vec2<i32>) -> @builtin(position) vec4<f32> {
                return vec4f(f32(pos.x) * 2.0 - 1.0, f32(pos.y) * 2.0 - 1.0, 0.0, 1.0);
            }"
            .into(),
            buffers: Vec::new(),
            clock: Default::default(),
            independent_draws: false,
            textures: Vec::new(),
            samplers: Vec::new(),
            inputs: vec![VertexInput {
                semantic: "POSITION0".into(),
                kind: ScalarKind::Sint,
                components: 2,
                location: 0,
            }],
            sampling_pairs: Vec::new(),
        };
        let pixel = Shader {
            wgsl: format!(
                "@group(0) @binding({time_binding}) var<uniform> clock: vec4<f32>;
                @fragment fn main() -> @location(0) vec4<f32> {{
                    let phase = fract(clock.x * 0.25);
                    return vec4f(phase, 0.25, 0.75, 1.0);
                }}"
            ),
            buffers: vec![Buffer {
                binding: time_binding,
                size: 16,
                reads: std::iter::once(0..4).collect(),
            }],
            clock: Default::default(),
            independent_draws: false,
            textures: Vec::new(),
            samplers: Vec::new(),
            inputs: Vec::new(),
            sampling_pairs: Vec::new(),
        };
        let effect = Arc::new(shader_pipeline::library::Effect::from_compiled(
            Arc::new(source),
            Vec::new(),
            vec![Ok(Arc::new(Compiled { vertex, pixel }))],
        ));
        let water = Water::new(&device, &effect, [1, 1], 1, SCENE_FORMAT, DEPTH_FORMAT, "water").unwrap();

        let mut train_assets = viewer_rail::trains::test_support::assets();
        train_assets.library.index.insert("car".into(), 0);
        let train_mesh_camera = Placement::map([200.0, 0.0], 80.0).on(
            MapSize { width: 1024, height: 512 },
            viewer_gpu::camera::MapDefines::test(),
        );
        let motion_view = viewer_models::motion_view::MotionView::new(&train_mesh_camera, [64, 64]);

        struct Harness<'a> {
            viewer: Viewer,
            ctx: egui::Context,
            targets: Targets,
            arena: shader_pipeline::gpu::Arena,
            plan: viewer_rail::trains::TrainPlan,
            rail_fade: viewer_rail::railways::RailFade,
            unit_history: viewer_unit_history::unit_history::History,
            building_history: viewer_buildings::map_buildings::BuildingHistory,
            standing: Vec<(usize, viewer_models::ModelInstance)>,
            last_transition_time: Option<f32>,
            water: &'a Water,
            train_assets: &'a viewer_rail::trains::TrainAssets,
            motion_view: &'a viewer_models::motion_view::MotionView,
            camera: Camera,
        }

        impl<'a> Harness<'a> {
            fn new(
                device: &wgpu::Device,
                dashboard_map: bool,
                water: &'a Water,
                train_assets: &'a viewer_rail::trains::TrainAssets,
                motion_view: &'a viewer_models::motion_view::MotionView,
                camera: Camera,
            ) -> Self {
                let mut viewer = Viewer::create(
                    Config::default(),
                    Options::default(),
                    None,
                    Arc::default(),
                    None,
                );
                viewer.dashboard_map = dashboard_map;
                viewer.playhead = Some(Playhead { branch: 1, hour: 10, fraction: 0.0 });
                let ctx = egui::Context::default();
                for step in 0..2 {
                    let mut warm = ctx.run_ui(
                        egui::RawInput {
                            time: Some(step as f64),
                            ..Default::default()
                        },
                        |_| {},
                    );
                    warm.textures_delta.clear();
                }
                let mut unit_history = viewer_unit_history::unit_history::History::default();
                let bounds = std::collections::BTreeMap::from([(1u32, [199.0, -1.0, 201.0, 1.0])]);
                unit_history.set(
                    vec![viewer_unit_history::unit_history::Target {
                        province: 1,
                        identity: 1,
                        part: 0,
                        order: 0,
                        occupant: 1,
                        kind: viewer_unit_history::unit_history::Kind::Land,
                        mesh: 0,
                        instance: viewer_models::ModelInstance {
                            position: [200.0, 0.0, 0.0],
                            scale: 1.0,
                            ..Default::default()
                        },
                        origin: [200.0, 0.0, 0.0],
                    }],
                    Arc::new(bounds),
                    false,
                );
                Self {
                    viewer,
                    ctx,
                    targets: Targets::new(device, [8, 8], [8, 8], 1, SeaBed::Full),
                    arena: shader_pipeline::gpu::Arena::new(device),
                    plan: viewer_rail::trains::test_support::plan(),
                    rail_fade: viewer_rail::railways::RailFade::default(),
                    unit_history,
                    building_history: Default::default(),
                    standing: Vec::new(),
                    last_transition_time: None,
                    water,
                    train_assets,
                    motion_view,
                    camera,
                }
            }

            fn present(
                &mut self,
                device: &wgpu::Device,
                queue: &wgpu::Queue,
                clock_s: f64,
            ) -> (Duration, Vec<u8>, [f32; 3], f32) {
                let paused_motion = self.viewer.paused_motion();
                let ambient_time = self.viewer.ambient_time_at(clock_s);
                let transition_time = clock_s as f32;
                let transition_delta = self
                    .last_transition_time
                    .map_or(0.0, |last| (transition_time - last).max(0.0));
                self.last_transition_time = Some(transition_time);
                let tracking = paused_motion == PausedMotion::Live;
                self.arena.reset();
                self.arena.track_motion(tracking);
                let rail_alpha = viewer_world::scene::step_rail_fade(
                    &mut self.rail_fade,
                    &self.camera,
                    true,
                    ambient_time,
                    Some(transition_time),
                    &self.arena,
                );
                let gates = viewer_unit_reads::model_admission::Gates {
                    units: self.camera.defines.railway_cutoff,
                    ships: self.camera.defines.railway_cutoff,
                    arrows: self.camera.defines.railway_cutoff,
                    scale_up: 4.0,
                    scale_down: 4.0,
                    ship_scale_down: 4.0,
                    ..viewer_unit_reads::model_admission::Gates::OFF
                };
                self.unit_history
                    .set_transition_step(Some(transition_delta), Some(transition_time));
                let models = self.unit_history.update_models(
                    self.camera,
                    [64, 64],
                    ambient_time,
                    gates,
                    i32::MAX,
                    &mut self.building_history,
                    true,
                );
                if let Some(standing) = models.units.standing {
                    self.standing = standing;
                }
                let field = self.plan.field(self.train_assets, ambient_time);
                assert!(!field.instances.is_empty(), "a recorded supply train is active on the route");
                let train_pos = field.instances[0].position;
                self.arena.check_motion(|| true);
                if tracking {
                    self.arena.request_frame();
                }

                self.targets.surface_motion.begin(device, false, 1, tracking);
                let mut encoder = device.create_command_encoder(&Default::default());
                let texture = &self.targets.refraction_view;
                self.water
                    .draw(
                        &self.arena,
                        &mut encoder,
                        &self.targets,
                        WaterInputs {
                            fog: false,
                            animated_sea_bed: false,
                            retained: None,
                            frames: &[&[0; 416]],
                            time: ambient_time,
                            size: [8, 8],
                            retained_pixel_b2:
                                viewer_scene_base::shader_constants::WorldPixelConstants::LightGrid(
                                    [0.0; 4],
                                ),
                            textures: [texture; 16],
                        },
                    )
                    .unwrap();
                self.targets.surface_motion.finish(&mut encoder);
                self.arena.flush(queue);
                queue.submit([encoder.finish()]);
                self.targets.surface_motion.submitted();
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                self.targets.surface_motion.begin(device, false, 1, tracking);

                let needs_frame = self.arena.needs_frame()
                    || self.unit_history.carrying_figures()
                    || self.unit_history.scaling_figures()
                    || self.building_history.growing()
                    || self.targets.surface_motion.live();
                let mut output = self.ctx.run_ui(
                    egui::RawInput {
                        time: Some(clock_s),
                        ..Default::default()
                    },
                    |ui| {
                        if self.viewer.playing {
                            ui.ctx().request_repaint();
                        }
                        super::schedule_after_render(
                            ui.ctx(),
                            Duration::ZERO,
                            needs_frame,
                            paused_motion,
                            || self.plan.next_arrival(self.train_assets, self.motion_view, ambient_time),
                        );
                    },
                );
                output.textures_delta.clear();
                let repaint_delay = output
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .expect("root viewport output")
                    .repaint_delay;
                let water_pixels =
                    read_texture(device, queue, self.targets.scene_texture(), 8).unwrap();
                (repaint_delay, water_pixels, train_pos, rail_alpha)
            }
        }

        let diagnostics_mentions_held = |viewer: &mut Viewer| -> bool {
            viewer.diagnostic_lines().iter().any(|line| line.contains("Ambient animation: held while paused"))
        };

        let far_camera = Placement::map(
            [200.0, 0.0],
            train_mesh_camera.defines.railway_cutoff + 20.0,
        )
        .on(
            MapSize { width: 1024, height: 512 },
            viewer_gpu::camera::MapDefines::test(),
        );
        let mut widget = Harness::new(&device, true, &water, &train_assets, &motion_view, far_camera);
        let mut full_map = Harness::new(&device, false, &water, &train_assets, &motion_view, train_mesh_camera);
        assert!(diagnostics_mentions_held(&mut widget.viewer));
        assert!(!diagnostics_mentions_held(&mut full_map.viewer));

        let (initial_delay, _, _, initial_alpha) = widget.present(&device, &queue, 45.0);
        assert_eq!(initial_alpha, 0.0);
        assert_eq!(initial_delay, Duration::MAX);

        widget.camera = train_mesh_camera;
        let (fade_start_delay, _, _, fade_start_alpha) = widget.present(&device, &queue, 45.1);
        assert!(fade_start_alpha > 0.0 && fade_start_alpha < 1.0, "{fade_start_alpha}");
        assert!(widget.arena.needs_frame(), "step_rail_fade itself requests a frame while rail fade is progressing");
        assert!(
            fade_start_delay < Duration::MAX,
            "a live rail fade still requests frames while paused"
        );
        let (paused_delay, paused_water, paused_train, settled_alpha) =
            widget.present(&device, &queue, 46.0);
        assert_eq!(settled_alpha, 1.0);
        assert_eq!(widget.standing.len(), 1);
        assert_eq!(widget.standing[0].1.scale, 1.0);
        assert_eq!(
            paused_delay,
            Duration::MAX,
            "a settled paused dashboard widget requests neither immediate nor delayed ambient repaints"
        );
        assert!(!widget.arena.needs_frame());
        assert!(!widget.unit_history.scaling_figures());
        assert!(!widget.targets.surface_motion.live());

        let (input_delay, hover_water, hover_train, _) = widget.present(&device, &queue, 47.0);
        assert_eq!(input_delay, Duration::MAX, "an input redraw at the same hour stays quiet after settling");
        assert_eq!(hover_water, paused_water, "redrawing for input preserves the frozen water phase");
        assert_eq!(hover_train, paused_train, "redrawing for input preserves the frozen train position");

        let seek_at = widget.viewer.started;
        widget.viewer.anchor_playback(
            Playhead { branch: 1, hour: 15, fraction: 0.0 },
            false,
            24.0,
            true,
            Duration::ZERO,
            seek_at,
            100,
        );
        assert_eq!(widget.viewer.playhead.map(|head| head.hour), Some(15));
        let (seek_delay, seek_water, seek_train, _) = widget.present(&device, &queue, 48.0);
        assert_eq!(seek_delay, Duration::MAX);
        assert_eq!(seek_water, paused_water, "seeking while paused preserves the frozen water phase");
        assert_eq!(seek_train, paused_train, "seeking while paused preserves the frozen train position");

        let untimed_capture = || Capture {
            path: PathBuf::new(),
            remaining: 0,
            pinned: None,
            exit: false,
            time: None,
            step: 0.0,
            frames: 1,
            index: 0,
            paced: false,
            video: None,
        };
        widget.viewer.capture = Some(untimed_capture());
        let (_, export_water_1, export_train_1, _) = widget.present(&device, &queue, 60.0);
        assert_eq!(export_water_1, paused_water);
        assert_eq!(export_train_1, paused_train);
        assert_eq!(widget.standing.len(), 1);
        assert_eq!(widget.standing[0].1.scale, 1.0);
        widget.viewer.capture = None;
        let (after_capture_delay_1, after_capture_water_1, after_capture_train_1, _) =
            widget.present(&device, &queue, 61.0);
        assert_eq!(after_capture_delay_1, Duration::MAX);
        assert_eq!(after_capture_water_1, paused_water);
        assert_eq!(after_capture_train_1, paused_train);
        assert_eq!(widget.standing.len(), 1);
        assert_eq!(widget.standing[0].1.scale, 1.0);
        assert!(!widget.unit_history.scaling_figures());

        widget.viewer.capture = Some(untimed_capture());
        let (_, export_water_2, export_train_2, _) = widget.present(&device, &queue, 75.0);
        assert_eq!(export_water_2, export_water_1);
        assert_eq!(export_train_2, export_train_1);
        assert_eq!(widget.standing.len(), 1);
        assert_eq!(widget.standing[0].1.scale, 1.0);
        widget.viewer.capture = None;
        let (after_capture_delay_2, after_capture_water_2, after_capture_train_2, _) =
            widget.present(&device, &queue, 76.0);
        assert_eq!(after_capture_delay_2, Duration::MAX);
        assert_eq!(after_capture_water_2, paused_water);
        assert_eq!(after_capture_train_2, paused_train);
        assert_eq!(widget.standing.len(), 1);
        assert_eq!(widget.standing[0].1.scale, 1.0);
        assert!(!widget.unit_history.scaling_figures());

        widget.viewer.playing = true;
        assert!(!diagnostics_mentions_held(&mut widget.viewer));
        let (play_start_delay, _, _, _) = widget.present(&device, &queue, 77.0);
        assert!(play_start_delay < Duration::MAX, "playing wakes the widget immediately");
        let (playing_delay, playing_water, playing_train, _) = widget.present(&device, &queue, 78.0);
        assert!(playing_delay < Duration::MAX, "playing keeps advancing frames");
        assert_ne!(playing_water, paused_water, "playing advances the water phase");
        assert_ne!(playing_train, paused_train, "playing advances the train position");

        widget.viewer.capture = Some(untimed_capture());
        let (_, play_export_water, play_export_train, _) = widget.present(&device, &queue, 79.0);
        assert_ne!(play_export_water, playing_water, "untimed export during playback keeps advancing water");
        assert_ne!(play_export_train, playing_train, "untimed export during playback keeps advancing trains");
        widget.viewer.capture = None;
        let (_, after_play_export_water, after_play_export_train, _) =
            widget.present(&device, &queue, 80.0);
        assert_ne!(after_play_export_water, play_export_water);
        assert_ne!(after_play_export_train, play_export_train);
        assert_eq!(widget.standing.len(), 1);
        assert_eq!(widget.standing[0].1.scale, 1.0);

        let (full_delay_1, full_water_1, full_train_1, _) = full_map.present(&device, &queue, 45.0);
        assert!(full_delay_1 < Duration::MAX, "the same paused scene on the full map keeps requesting frames");
        assert!(full_map.targets.surface_motion.live());
        let (full_delay_2, full_water_2, full_train_2, _) = full_map.present(&device, &queue, 46.0);
        assert!(full_delay_2 < Duration::MAX);
        assert_ne!(full_water_2, full_water_1, "paused full map keeps animating water");
        assert_ne!(full_train_2, full_train_1, "paused full map keeps moving trains");
        });
    }

    #[test]
    fn presented_kept_preserves_map_texture_for_zoom_in_load() {
        let texture = egui::TextureId::User(42);
        let mut presented = Presented::default();
        assert_eq!(presented.kept(Some(7)), None);
        presented.texture = Some(texture);
        presented.bound = Some(7);
        assert_eq!(presented.kept(Some(8)), None, "stale generation is not kept");
        assert_eq!(presented.kept(None), None, "missing scene generation is not kept");
        assert_eq!(presented.kept(Some(7)), Some(texture), "matching map texture prevents zoom-in blank frame");
    }

    #[test]
    fn export_forward_hours_keep_movement_continuity_while_interactive_paused_steps_seek() {
        let sample = |branch, hour| playback_clock::Sample {
            branch,
            position: f64::from(hour),
            playing: false,
            hours_per_second: 0.0,
            generation: 1,
        };
        assert!(
            !sample_jumped(Some((1, 100)), sample(1, 101), false, true),
            "consecutive forward export hours preserve movement continuity"
        );
        assert!(
            sample_jumped(Some((1, 100)), sample(1, 99), false, true),
            "backward export steps still reset continuity"
        );
        assert!(
            sample_jumped(Some((1, 100)), sample(2, 101), false, true),
            "export branch switches still reset continuity"
        );
        assert!(
            sample_jumped(Some((1, 100)), sample(1, 101), false, false),
            "interactive paused forward jumps seek directly"
        );
        assert!(
            !sample_jumped(Some((1, 100)), sample(1, 150), true, false),
            "short interactive forward scrubs stay continuous"
        );
        assert!(
            sample_jumped(Some((1, 100)), sample(1, 400), true, false),
            "large interactive forward scrubs seek"
        );
    }

    #[test]
    fn pace_moving_requires_camera_motion_speed_and_no_explicit_redraw() {
        assert!(should_pace_moving(
            true, true, true, true, false, false, true, true, false, false, false, true, 0
        ));
        assert!(
            !should_pace_moving(
                true, true, true, true, false, false, true, true, false, true, false, true, 0
            ),
            "pointer or explicit invalidation must never be paced"
        );
        assert!(
            !should_pace_moving(
                true, true, true, true, false, false, false, true, false, false, false, true, 0
            ),
            "head-only advance without camera motion must not pace"
        );
        assert!(
            !should_pace_moving(
                true, false, true, true, false, false, true, true, false, false, false, true, 0
            ),
            "slow dashboard or tile maps without busy uploads must not pace"
        );
        assert!(
            !should_pace_moving(
                true, true, true, true, false, false, true, true, false, false, false, true, 3
            ),
            "pacing caps consecutive skipped overlay redraws"
        );
    }
}
