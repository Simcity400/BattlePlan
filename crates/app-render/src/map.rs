pub use app_base::map::*;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use app_state::Token;
use app_state::map::{AircraftState, AircraftStatus, Camera, CameraMode, Kept, MapModeChoice, MapSetting, ObservedCountry, Place, ViewerChange, ViewerOptions};
use app_state::session::RecordingId;
use app_base::draw_pass::{DrawLayout, PixelClip, PreparedPass};
use app_details::details::battle::{Cost, Ending, Local, Picture, Pointer};
use game_model::battle_link::{BattleKind, BattleSelection};
use viewer::embed;

fn shown_name(name: &str) -> &str {
    if name.is_empty() { "The open game window" } else { name }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

struct Held {
    token: Token,
    generation: u64,
    recording: RecordingId,
    map: Box<embed::Map>,
    camera: Camera,
    shown: Option<embed::Shown>,
    loading: Option<Vec<&'static str>>,
    pane_cut: Option<String>,
    followed: bool,
    sent: Option<dashboard_core::protocol::MapOptions>,
    moving: Option<Place>,
    placed: Option<Place>,
    projection_scale: Option<f32>,
    access: Option<(egui::accesskit::TreeUpdate, f32)>,
    ring: Option<egui::Rect>,
    settings: dashboard_core::protocol::ResolvedMapSettings,
    host: Host,
    made_with: (Option<PathBuf>, Option<PathBuf>, wgpu::TextureFormat),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Host {
    pub muted: bool,
    pub diagnostics: bool,
}

impl Default for Host {
    fn default() -> Self {
        Self { muted: true, diagnostics: false }
    }
}

#[derive(Default)]
pub struct Frame {
    pub failed: Option<(Token, String)>,
    pub repaint: Option<Duration>,
    pub token: Option<Token>,
    pub generation: u64,
    pub changes: Vec<ViewerChange>,
    pub grab: Option<bool>,
    pub captured: bool,
    pub close: bool,
    pub escape_kept: bool,
    pub cursor: egui::CursorIcon,
}

pub struct Given {
    pub showing: app_state::map::Showing,
    pub source: Weak<embed::on_reader::OnReader>,
}

impl Given {
    pub fn pieces(&self, branch: u64) -> Vec<(u64, i32, i32)> {
        let Some(source) = self.source.upgrade() else { return Vec::new() };
        source.line(branch).into_iter().flat_map(|line| line.stretches.iter())
            .map(|stretch| (u64::from(stretch.run.0), stretch.first, stretch.last)).collect()
    }
}

struct Parked {
    held: Held,
    given: Given,
}

impl Parked {
    fn fits(&self, showing: &app_state::map::Showing, folders: &Folders, format: wgpu::TextureFormat) -> bool {
        let (held, (game, user, made)) = (&self.given.showing, &self.held.made_with);
        (&held.recording, &held.path, &held.revision, &held.joins) == (&showing.recording, &showing.path, &showing.revision, &showing.joins)
            && (game, user) == (&folders.game, &folders.user)
            && *made == format
    }
}

pub type Teardown = Box<dyn FnOnce() + Send>;

pub struct MapView {
    held: Option<Held>,
    parked: Option<Parked>,
    teardowns: Vec<Teardown>,
    pub given: Option<Given>,
    wake: Arc<dyn Fn(Duration) + Send + Sync>,
    style: Option<(scene_style::Tokens, scene_style::FamilyStyles, bool)>,
    pub refused: Option<String>,
    pub layers_refused: Option<String>,
    pub opened: u64,
    pub revived: u64,
    pub destroyed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Showing {
    pub recording: RecordingId,
    pub shown: Option<(u64, i32, bool)>,
}

fn opened(gpu: &embed::Gpu, format: wgpu::TextureFormat, path: &Path, (held, revision): (Arc<embed::on_reader::OnReader>, String), place: Option<Place>, folders: &Folders, settings: &dashboard_core::protocol::ResolvedMapSettings, wake: &Arc<dyn Fn(Duration) + Send + Sync>) -> Result<embed::Map, String> {
    let setup = embed::Setup::open(path, replay::campaign::recorded::Recorded::open_for_playback).map_err(|error| error.to_string())?.settings(settings.clone());
    let setup = setup.reading(held, revision);
    let setup = match place {
        Some(place) => setup.camera(place.x, place.z, place.height),
        None => setup,
    };
    let setup = match (&folders.game, &folders.user) {
        (Some(game), Some(user)) => setup.folders(game, user),
        _ => setup,
    };
    let wake = Arc::clone(wake);
    Ok(embed::Map::open(gpu, format, setup, move |delay| wake(delay)))
}

impl Drop for MapView {
    fn drop(&mut self) {
        for teardown in self.teardowns.drain(..) {
            teardown();
        }
    }
}

impl MapView {
    pub fn new(wake: Arc<dyn Fn(Duration) + Send + Sync>) -> Self {
        Self { held: None, parked: None, teardowns: Vec::new(), given: None, wake, style: None, refused: None, layers_refused: None, opened: 0, revived: 0, destroyed: 0 }
    }

    pub fn restyle(&mut self, tokens: &scene_style::Tokens, styles: &scene_style::FamilyStyles, reduced: bool) {
        self.style = Some((tokens.clone(), styles.clone(), reduced));
        for held in self.held.iter_mut().chain(self.parked.as_mut().map(|parked| &mut parked.held)) {
            held.map.restyle(tokens, styles, reduced);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "one map's whole making: what it shows, from what, on which device")]
    pub fn create(&mut self, (token, generation): (Token, u64), (camera, kept): (Camera, &Kept), showing: &app_state::map::Showing, source: Option<(Arc<embed::on_reader::OnReader>, String)>, gpu: &embed::Gpu, format: wgpu::TextureFormat, (folders, settings, host): (&Folders, &dashboard_core::protocol::ResolvedMapSettings, Host)) -> Result<(), String> {
        self.drop_held();
        self.given = None;
        let (held, revision) = source.ok_or(NO_SELECTION)?;
        if self.revive((token, generation), (&camera, kept), showing, (folders, format)) {
            return Ok(());
        }
        self.given = Some(Given { showing: showing.clone(), source: Arc::downgrade(&held) });
        let recording = &showing.recording;
        let mut map = opened(gpu, format, &showing.path, (held, revision), kept.place, folders, settings, &self.wake)?;
        map.muted(host.muted);
        map.diagnostics(host.diagnostics);
        if let Some((tokens, styles, reduced)) = &self.style {
            map.restyle(tokens, styles, *reduced);
        }
        apply(&mut map, &camera);
        map.context().enable_accesskit();
        self.opened += 1;
        self.held = Some(Held { token, generation, recording: recording.clone(), map: Box::new(map), camera, shown: None, loading: None, pane_cut: None, followed: false, sent: None, moving: kept.place, placed: kept.place, projection_scale: kept.projection_scale, access: None, ring: None, settings: settings.clone(), host, made_with: (folders.game.clone(), folders.user.clone(), format) });
        Ok(())
    }

    pub fn take_engaged(&mut self, shows: impl Fn(&app_state::map::Showing) -> bool, read: impl FnOnce() -> Option<Arc<embed::on_reader::OnReader>>) {
        let parked = self.parked.as_mut().map(|parked| (&parked.given, &mut parked.held));
        let mut maps = self.given.as_ref().zip(self.held.as_mut()).into_iter().chain(parked).filter(|(given, _)| shows(&given.showing)).peekable();
        if maps.peek().is_some()
            && let Some(on) = read()
        {
            for (_, held) in maps {
                held.map.take_engaged(Arc::clone(&on));
            }
        }
    }

    fn end_parked(&mut self) {
        if let Some(parked) = self.parked.take() {
            self.destroyed += 1;
            self.teardowns.push(parked.held.map.into_teardown());
        }
    }

    fn revive(&mut self, (token, generation): (Token, u64), (camera, kept): (&Camera, &Kept), showing: &app_state::map::Showing, (folders, format): (&Folders, wgpu::TextureFormat)) -> bool {
        if !self.parked.as_ref().is_some_and(|parked| parked.fits(showing, folders, format)) {
            self.end_parked();
            return false;
        }
        let Some(parked) = self.parked.take() else { return false };
        let Parked { mut held, given } = parked;
        (held.token, held.generation) = (token, generation);
        if let Some(place) = kept.place.filter(|place| Some(*place) != held.placed) {
            held.map.place(place.x, place.z, place.height);
            (held.moving, held.placed) = (Some(place), Some(place));
        }
        apply(&mut held.map, camera);
        held.camera = camera.clone();
        held.sent = None;
        self.given = Some(Given { showing: showing.clone(), source: given.source });
        self.held = Some(held);
        self.revived += 1;
        true
    }

    pub fn park(&mut self, token: Token) {
        if !self.held.as_ref().is_some_and(|held| held.token == token) {
            return;
        }
        let (Some(mut held), Some(given)) = (self.held.take(), self.given.take()) else { return };
        self.refused = None;
        self.layers_refused = None;
        held.map.release_input();
        held.map.park();
        (held.access, held.ring) = (None, None);
        self.parked = Some(Parked { held, given });
    }

    pub fn take_teardowns(&mut self) -> Vec<Teardown> {
        std::mem::take(&mut self.teardowns)
    }

    pub fn holds_scene(&self) -> bool {
        self.held.is_some() || self.parked.is_some()
    }

    pub fn export(&mut self, view: embed::View, frame: &video_plan::frame_plan::PlannedFrame, placement: video_plan::frame_plan::PlacementKey) -> video_plan::Readiness<embed::Shot> {
        let (Some(held), Some(given)) = (self.held.as_mut(), self.given.as_ref()) else {
            return video_plan::Readiness::Failed(vec![video_plan::readiness::Failed { placement: Some(placement), name: NO_MAP_OPEN.to_owned() }]);
        };
        held.map.export(view, frame, placement, given.showing.branch)
    }

    pub fn place(&mut self, place: Place) {
        if let Some(held) = self.held.as_mut() {
            held.map.place(place.x, place.z, place.height);
        }
    }

    pub fn focus(&mut self, province: u32) -> bool {
        match self.held.as_mut() {
            Some(held) => {
                held.map.focus_province(None);
                held.map.focus_province(Some(province));
                true
            }
            None => false,
        }
    }

    pub fn follow_provinces(&self) -> Option<Result<video_export::follow::Provinces, String>> {
        self.held.as_ref()?.map.follow_provinces()
    }

    pub fn report(&self) -> Option<embed::Report> {
        self.held.as_ref()?.map.report()
    }

    pub fn mode_shown(&self) -> Option<String> {
        self.held.as_ref()?.map.mode_shown()
    }

    pub fn land_battles(&self) -> Option<(usize, bool)> {
        self.held.as_ref()?.map.land_battles().map(|battles| (battles.count, battles.indexed))
    }

    pub fn has_province(&self, id: u32) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.has_province(id))
    }

    pub fn card(&self) -> Option<(Vec<String>, bool)> {
        self.held.as_ref()?.map.card()
    }

    pub fn surface_waits(&self) -> Vec<&'static str> {
        self.held.as_ref().map_or_else(Vec::new, |held| held.map.surface_waits())
    }

    pub fn report_ready(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.report_ready())
    }

    pub fn visual_mod_notes(&self) -> Vec<String> {
        self.held.as_ref().and_then(|held| held.map.visual_mod_notes()).unwrap_or_default()
    }

    pub fn undrawn_parts(&self) -> Vec<String> {
        self.held.as_ref().map_or_else(Vec::new, |held| held.map.undrawn_parts())
    }

    pub fn fit_ground(&self, bounds: [f32; 4], viewport: [u32; 2], margin: f32) -> Option<Place> {
        let placed = self.held.as_ref()?.map.fit_ground(bounds, viewport, margin)?;
        Some(Place { x: placed.x, z: placed.z, height: placed.height })
    }

    pub fn reframed(&self, from: Place, frame: [u32; 2], drag: Option<([f32; 2], [f32; 2])>, notches: i32, at: [f32; 2], projection_scale: Option<f32>) -> Option<Place> {
        let placed = self.held.as_ref()?.map.reframed(viewer::embed::Place { x: from.x, z: from.z, height: from.height }, frame, drag, notches, at, projection_scale)?;
        Some(Place { x: placed.x, z: placed.z, height: placed.height })
    }

    pub fn crop_camera(&self, reference: Place, view: [u32; 2], crop: [f32; 4], projection_scale: Option<f32>) -> Option<Place> {
        let placed = self.held.as_ref()?.map.crop_camera(viewer::embed::Place { x: reference.x, z: reference.z, height: reference.height }, view, crop, projection_scale)?;
        Some(Place { x: placed.x, z: placed.z, height: placed.height })
    }

    pub fn camera_crop(&self, reference: Place, view: [u32; 2], framing: Place, output: [u32; 2], projection_scale: Option<f32>) -> Option<[f32; 4]> {
        let to = |place: Place| viewer::embed::Place { x: place.x, z: place.z, height: place.height };
        self.held.as_ref()?.map.camera_crop(to(reference), view, to(framing), output, projection_scale)
    }

    pub fn camera_limits(&self) -> Option<[f32; 2]> {
        self.held.as_ref()?.map.camera_limits()
    }

    pub fn interface_scale(&mut self, scale: Option<f32>) {
        if let Some(held) = self.held.as_mut() {
            held.map.interface_scale(scale);
        }
    }

    pub fn crop(&mut self, viewport: [u32; 2], crop: viewer::crop::CropRect) {
        if let Some(held) = self.held.as_mut() {
            held.map.crop(viewport, crop);
        }
    }

    pub fn configure(&mut self, token: Token, generation: u64, camera: Camera) {
        if let Some(held) = self.held.as_mut().filter(|held| held.token == token) {
            apply(&mut held.map, &camera);
            held.camera = camera;
            held.generation = generation;
        }
    }

    pub fn destroy_async(&mut self, token: Token) -> Option<Teardown> {
        if let Some(parked) = self.parked.take_if(|parked| parked.held.token == token) {
            self.destroyed += 1;
            return Some(parked.held.map.into_teardown());
        }
        if !self.held.as_ref().is_some_and(|held| held.token == token) {
            return None;
        }
        self.refused = None;
        self.layers_refused = None;
        self.given = None;
        let held = self.held.take()?;
        self.destroyed += 1;
        Some(held.map.into_teardown())
    }

    fn drop_held(&mut self) {
        self.refused = None;
        self.layers_refused = None;
        if let Some(held) = self.held.take() {
            self.destroyed += 1;
            self.teardowns.push(held.map.into_teardown());
        }
    }

    pub fn lose_device(&mut self) -> Option<Token> {
        self.end_parked();
        let token = self.held.as_ref().map(|held| held.token);
        self.drop_held();
        token
    }

    pub fn showing(&self) -> Option<Showing> {
        self.held.as_ref().map(|held| Showing { recording: held.recording.clone(), shown: held.shown.map(|shown| (shown.branch, shown.hour, shown.stale)) })
    }

    pub fn loading(&self) -> bool {
        self.loading_parts().is_some()
    }

    pub fn loading_parts(&self) -> Option<&[&'static str]> {
        self.held.as_ref().and_then(|held| held.loading.as_deref())
    }

    pub fn pane_cut(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.pane_cut.is_some())
    }

    pub fn pane_cut_note(&self) -> Option<String> {
        self.held.as_ref()?.pane_cut.as_deref().map(cut_note)
    }

    pub fn pane_cut_foot(&self) -> Option<widget_core::frame::Scope> {
        use widget_core::frame::{Phrase, Scope};
        self.held.as_ref()?.pane_cut.as_deref().map(|name| Scope::of([Phrase::said(shown_name(name)), Phrase::said(EXPAND_TO_INSPECT)]))
    }

    pub fn input(&mut self, event: egui::Event) {
        if let Some(held) = &mut self.held {
            held.map.input(event);
        }
    }

    #[must_use]
    pub fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> bool {
        self.held.as_mut().is_some_and(|held| held.map.key(key, modifiers))
    }

    pub fn enter(&mut self, back: bool) {
        if let Some(held) = &mut self.held {
            held.map.enter(back);
        }
    }

    pub fn holds_focus(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.holds_focus())
    }

    pub fn drew(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.drew())
    }

    pub fn settling(&self) -> Option<&'static str> {
        self.held.as_ref().and_then(|held| held.map.settling())
    }

    pub fn typing(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.typing())
    }

    pub fn holds_playback_keys(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.holds_playback_keys())
    }

    pub fn focus_ring(&self) -> Option<egui::Rect> {
        self.held.as_ref().and_then(|held| held.ring)
    }

    pub fn release_input(&mut self) {
        if let Some(held) = &mut self.held {
            held.map.release_input();
        }
    }

    pub fn take_gpu_ms(&mut self) -> Option<f64> {
        self.held.as_mut()?.map.take_gpu_ms()
    }

    pub fn frame(&mut self, view: embed::View) -> Frame {
        self.frame_with(view, |map| map.frame(view))
    }

    pub fn frame_at(&mut self, view: embed::View, time: f64) -> Frame {
        self.frame_with(view, |map| map.frame_at(view, time))
    }

    fn frame_with(&mut self, view: embed::View, draw: impl FnOnce(&mut embed::Map) -> embed::Output) -> Frame {
        let Some(held) = self.held.as_mut() else { return Frame::default() };
        let mut output = draw(&mut held.map);
        held.followed |= view.sample.is_some();
        if output.shown.is_some() {
            held.shown = output.shown;
        }
        held.loading = output.loading;
        held.pane_cut = output.pane_cut.take();
        held.ring = output.focus_ring;
        if let Some(tree) = output.platform.accesskit_update.take() {
            held.access = Some((tree, view.pixels_per_point));
        }
        let mut changes: Vec<ViewerChange> = output.changes.into_iter().map(change).chain(output.aircraft.map(aircraft)).collect();
        let place = output.place.map(|place| Place { x: place.x, z: place.z, height: place.height });
        if place.is_some() && place == held.moving && place != held.placed {
            held.placed = place;
            changes.extend(place.map(ViewerChange::Place));
        }
        held.moving = place;
        if output.projection_scale.is_some() && output.projection_scale != held.projection_scale {
            held.projection_scale = output.projection_scale;
            changes.push(ViewerChange::ProjectionScale(output.projection_scale));
        }
        let actual_mode = state_mode(output.camera.mode);
        if actual_mode != held.camera.mode || output.camera.overlays != held.camera.overlays {
            held.camera.mode = actual_mode;
            held.camera.overlays = output.camera.overlays;
            held.map.fly_aircraft(held.camera.active_aircraft().map(str::to_owned));
            changes.push(ViewerChange::Camera { mode: actual_mode, overlays: output.camera.overlays });
        }
        let mut frame = Frame {
            repaint: output.repaint,
            token: Some(held.token),
            generation: held.generation,
            changes,
            grab: output.grab,
            captured: output.captured,
            close: output.close,
            escape_kept: output.escape_kept,
            cursor: output.platform.cursor_icon,
            ..Frame::default()
        };
        self.refused = output.clock_refused;
        self.layers_refused = output.layers_refused;
        let Some(why) = held.map.failure() else { return frame };
        let (token, ever) = (held.token, held.shown.is_some());
        self.drop_held();
        frame.failed = Some((token, if ever { format!("{STOPPED}: {why}") } else { why }));
        frame
    }

    pub fn access(&self) -> Option<(&egui::accesskit::TreeUpdate, f32)> {
        self.held.as_ref().and_then(|held| held.access.as_ref()).map(|(tree, ppp)| (tree, *ppp))
    }

    pub fn prepare(&mut self, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) -> Vec<wgpu::CommandBuffer> {
        self.held.as_mut().map(|held| held.map.prepare(encoder, size)).unwrap_or_default()
    }

    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: Option<embed::Area>) {
        if let Some(held) = &mut self.held {
            held.map.render_within(encoder, target, clip);
        }
    }

    pub fn canvas(&mut self, colour: egui::Color32) {
        if let Some(held) = &mut self.held {
            held.map.canvas(colour);
        }
    }

    pub fn set_tile(&mut self, tile: bool) {
        if let Some(held) = &mut self.held {
            held.map.set_tile(tile);
        }
    }

    pub fn set_export(&mut self, projection: Option<f32>) {
        if let Some(held) = &mut self.held {
            held.map.set_export(projection);
        }
    }

    pub fn apart_bounds(&self) -> Option<egui::Rect> {
        self.held.as_ref().and_then(|held| held.map.apart_bounds())
    }

    pub fn prepare_apart(&mut self, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) -> Vec<wgpu::CommandBuffer> {
        self.held.as_mut().map(|held| held.map.prepare_apart(encoder, size)).unwrap_or_default()
    }

    pub fn render_apart(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        if let Some(held) = &mut self.held {
            held.map.render_apart(encoder, target);
        }
    }

    pub fn options(&mut self, options: &ViewerOptions) {
        let options = host_options(options);
        if let Some(held) = self.held.as_mut().filter(|held| held.sent.as_ref() != Some(&options)) {
            held.map.configure(&options);
            held.sent = Some(options);
        }
    }

    #[must_use]
    pub fn settings(&mut self, settings: &dashboard_core::protocol::ResolvedMapSettings, host: Host) -> Option<Token> {
        let held = self.held.as_mut()?;
        if held.host != host {
            held.map.muted(host.muted);
            held.map.diagnostics(host.diagnostics);
            held.host = host;
        }
        if held.settings == *settings {
            return None;
        }
        held.settings = settings.clone();
        held.map.settings(settings).then_some(held.token)
    }

    pub fn keys(&mut self, keys: &map_keys::Keys) {
        if let Some(held) = self.held.as_mut() {
            held.map.keys(keys);
        }
    }

    pub fn game_keybinds(&mut self) -> Option<app_base::input::GameKeybinds> {
        self.held.as_mut().and_then(|held| held.map.game_keybinds())
    }

    pub fn game_buttons(&mut self) -> Option<Result<Vec<(String, String)>, String>> {
        self.held.as_mut().and_then(|held| held.map.game_buttons())
    }

    pub fn keys_signature(&self) -> (Option<usize>, Option<bool>, usize) {
        self.held.as_ref().map_or((None, None, 0), |held| held.map.keys_signature())
    }

    pub fn received(&self) -> Option<(&dashboard_core::protocol::ResolvedMapSettings, Host)> {
        self.held.as_ref().map(|held| (&held.settings, held.host))
    }

    pub fn drawn_from(&self) -> Option<Place> {
        let drawn = self.held.as_ref()?.map.drawn_from()?;
        Some(Place { x: drawn.x, z: drawn.z, height: drawn.height })
    }

    pub fn camera(&self) -> Option<Place> {
        self.held.as_ref().and_then(|held| held.moving.or(held.placed))
    }

    pub fn is_open(&self) -> bool {
        self.held.is_some()
    }

    pub fn battle(&self, battle: viewer::battle::Battle, format: wgpu::TextureFormat, wake: impl Fn() + Send + Sync + 'static) -> Result<Box<dyn Picture>, String> {
        let view = self.held.as_ref().ok_or(embed::BATTLE_WAITS)?.map.battle(battle, format, wake)?;
        Ok(Box::new(BattlePicture(view)))
    }

    pub fn sea_anchor(&self, province: u32) -> Option<[f32; 2]> {
        self.held.as_ref()?.map.sea_anchor(province)
    }

    pub fn holds(&self, battle: &viewer::battle::View) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.holds(battle))
    }

    pub fn lend(&mut self, options: &dashboard_core::protocol::MapOptions, battle: Option<(u32, u64, bool)>) {
        if let Some(held) = &mut self.held {
            held.sent = None;
            held.map.configure(options);
            if battle.is_some() {
                held.map.focus_battle(battle);
            }
        }
    }

    pub fn take_back(&mut self) {
        if let Some(held) = &mut self.held {
            held.map.focus_battle(None);
        }
    }
}

fn change(change: embed::Change) -> ViewerChange {
    use dashboard_core::protocol::MapSetting as Setting;
    match change {
        embed::Change::Options(options) => ViewerChange::Options(ViewerOptions {
            country: options.country,
            country_slot: options.country_slot,
            country_pinned: options.country_pinned,
            fog: options.fog,
            map_mode: options.map_mode,
            map_mode_slots: options.map_mode_slots,
            picker_hidden: options.picker_hidden,
            observed: options.observed,
        }),
        embed::Change::Toggle(toggle) => ViewerChange::Toggle(match toggle.setting {
            Setting::DayNight => MapSetting::DayNight,
            Setting::AlliedPlans => MapSetting::AlliedPlans,
            Setting::Fog => MapSetting::Fog,
        }),
        embed::Change::Modes(modes) => ViewerChange::Modes(modes.into_iter().map(|mode| MapModeChoice { token: mode.token, label: mode.label, unavailable: mode.unavailable }).collect()),
        embed::Change::Observe(country) => ViewerChange::Observe(ObservedCountry { slot: country.slot, tag: country.tag, sequence: country.sequence }),
    }
}

fn host_options(options: &ViewerOptions) -> dashboard_core::protocol::MapOptions {
    dashboard_core::protocol::MapOptions {
        country: options.country.clone(),
        country_slot: options.country_slot,
        country_pinned: options.country_pinned,
        fog: options.fog,
        map_mode: options.map_mode.clone(),
        map_mode_slots: options.map_mode_slots.clone(),
        picker_hidden: options.picker_hidden,
        observed: options.observed,
    }
}

fn aircraft(status: dashboard_core::protocol::FlyAircraftStatus) -> ViewerChange {
    use dashboard_core::protocol::FlyAircraftState as State;
    ViewerChange::Aircraft(AircraftStatus {
        aircraft: status.aircraft,
        state: match status.state {
            State::Loading => AircraftState::Loading,
            State::Ready => AircraftState::Ready,
            State::Refused { reason } => AircraftState::Refused(reason),
        },
    })
}

fn protocol_mode(mode: CameraMode) -> dashboard_core::protocol::CameraMode {
    match mode {
        CameraMode::Map => dashboard_core::protocol::CameraMode::Map,
        CameraMode::Fly => dashboard_core::protocol::CameraMode::Fly,
        CameraMode::Walk => dashboard_core::protocol::CameraMode::Walk,
    }
}

fn state_mode(mode: dashboard_core::protocol::CameraMode) -> CameraMode {
    match mode {
        dashboard_core::protocol::CameraMode::Map => CameraMode::Map,
        dashboard_core::protocol::CameraMode::Fly => CameraMode::Fly,
        dashboard_core::protocol::CameraMode::Walk => CameraMode::Walk,
    }
}

fn apply(map: &mut embed::Map, camera: &Camera) {
    map.camera_mode(protocol_mode(camera.mode), camera.overlays);
    map.fly_aircraft(camera.active_aircraft().map(str::to_owned));
}

pub struct MapApart<'a>(pub &'a mut MapView);

impl PreparedPass for MapApart<'_> {
    fn prepare(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target_size: [u32; 2], _layout: &DrawLayout) -> Vec<wgpu::CommandBuffer> {
        self.0.prepare_apart(encoder, target_size)
    }

    fn render(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, _target_size: [u32; 2], _clip: Option<PixelClip>) {
        self.0.render_apart(encoder, target);
    }
}

impl PreparedPass for MapView {
    fn prepare(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_size: [u32; 2],
        _layout: &DrawLayout,
    ) -> Vec<wgpu::CommandBuffer> {
        MapView::prepare(self, encoder, target_size)
    }

    fn render(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        _target_size: [u32; 2],
        clip: Option<PixelClip>,
    ) {
        MapView::render(self, encoder, target, clip.map(|clip| viewer::embed::Area { x: clip.x, y: clip.y, width: clip.width, height: clip.height }));
    }
}

struct BattlePicture(viewer::battle::View);

impl Picture for BattlePicture {
    fn cost(&self) -> Cost {
        let cost = self.0.cost();
        Cost { targets: cost.targets, gpu_bytes: cost.gpu_bytes }
    }

    fn prepare(&mut self, encoder: &mut wgpu::CommandEncoder, target: [u32; 2], origin: [f32; 2], scale: f32) -> Vec<wgpu::CommandBuffer> {
        self.0.prepare(encoder, target, origin, scale)
    }

    fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: [u32; 4]) {
        self.0.render(encoder, target, clip);
    }
}

pub fn battle_view<'a>(picture: &'a mut (dyn Picture + 'static)) -> Option<&'a mut viewer::battle::View> {
    (picture as &mut dyn std::any::Any).downcast_mut::<BattlePicture>().map(|picture| &mut picture.0)
}

pub fn battle_pointer(pointer: Pointer) -> viewer::battle::Pointer {
    viewer::battle::Pointer { at: pointer.at, presses: pointer.presses, held: pointer.held, wheel: pointer.wheel, shift: pointer.shift, ctrl: pointer.ctrl }
}

pub fn battle_request(selection: &BattleSelection, clock: &Local, ending: Option<&Ending>) -> Result<viewer::battle::Request, String> {
    let observer = selection.observer().map_err(str::to_owned)?;
    let hour = match ending {
        Some(ending) if clock.hour() >= ending.from => clock.hour().min(ending.until),
        _ => clock.hour(),
    };
    Ok(viewer::battle::Request {
        branch: selection.scope.branch,
        hour,
        jump: clock.jumps(),
        sequence: clock.sequence(),
        played_from: clock.resume_from(),
        lead_slot: observer.slot,
        lead_tag: observer.tag,
        live: selection.live_spans.iter().map(|span| [span.first, span.last]).collect(),
    })
}

pub fn battle_of(selection: &BattleSelection) -> Option<viewer::battle::Battle> {
    match selection.kind {
        BattleKind::Land => selection.combat.map(viewer::battle::Battle::land),
        BattleKind::Naval => viewer::battle::Battle::naval(selection.combat, selection.result.map(|result| (result.id, result.from_hour))),
    }
}
