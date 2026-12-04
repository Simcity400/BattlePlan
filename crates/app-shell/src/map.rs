use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use app_state::Token;
use app_state::map::{AircraftState, AircraftStatus, Camera, CameraMode, Kept, MapModeChoice, MapSetting, ObservedCountry, Place, ViewerChange, ViewerOptions};
use app_state::session::RecordingId;
use viewer::embed;

pub const IN_POPOUT: &str = "In the pop-out window";
pub const IN_BATTLE: &str = "In the battle window";
pub const IN_TILE: &str = "In another tile";
pub const BRING_BACK: &str = "Bring map back";
pub const SHOW_HERE: &str = "Show map here";
pub const POP_OUT: &str = "Pop out map";
pub const CLOSE_POP_OUT: &str = "Close pop-out map";
pub const NEXT_MONITOR: &str = "Move pop-out to next monitor";
pub const RESTART: &str = "Restart map";
pub const POPOUT_STOPPED: &str = "The pop-out window stopped";
pub const NOT_MOVED: &str = "Couldn’t move the pop-out map";
pub const POPOUT_TITLE: &str = "BattlePlan map";
pub const STOPPED: &str = "The map stopped";
pub const COULD_NOT_OPEN: &str = "The map couldn’t open this campaign";
pub const DEVICE_LOST: &str = "The graphics device was lost, so the map was closed. Try again to reopen it.";
pub const NO_MAP_OPEN: &str = "No map is open to export";
pub const NO_SELECTION: &str = "The map wasn’t given this campaign’s chosen history, so it shows none rather than another";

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
    loading: bool,
    followed: bool,
    sent: Option<dashboard_core::protocol::MapOptions>,
    moving: Option<Place>,
    placed: Option<Place>,
    missed: Option<String>,
    access: Option<(egui::accesskit::TreeUpdate, f32)>,
    settings: dashboard_core::protocol::ResolvedMapSettings,
    host: Host,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub muted: bool,
    pub diagnostics: bool,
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
    pub missed: Option<String>,
    pub cursor: egui::CursorIcon,
}

pub struct Given {
    pub showing: app_state::map::Showing,
    pieces: Pieces,
}

enum Pieces {
    Replay(Arc<replay::campaign::Replay>),
    Lines(Vec<(u64, Vec<(u64, i32, i32)>)>),
}

impl Given {
    fn of(showing: &app_state::map::Showing, held: &embed::on_reader::Held) -> Self {
        let pieces = match held {
            embed::on_reader::Held::Replay(replay) => Pieces::Replay(Arc::clone(replay)),
            embed::on_reader::Held::Reader(on) => Pieces::Lines(
                on.reader()
                    .branches()
                    .tips(on.choices())
                    .iter()
                    .filter_map(|branch| on.line(branch.id).map(|line| (branch.id, line.stretches.iter().map(|stretch| (u64::from(stretch.run.0), stretch.first, stretch.last)).collect())))
                    .collect(),
            ),
        };
        Self { showing: showing.clone(), pieces }
    }

    pub fn pieces(&self, branch: u64) -> Vec<(u64, i32, i32)> {
        match &self.pieces {
            Pieces::Replay(replay) => replay.pieces(branch).iter().map(|piece| (piece.segment, piece.first_hour, piece.last_hour)).collect(),
            Pieces::Lines(lines) => lines.iter().find(|(id, _)| *id == branch).map_or_else(Vec::new, |(_, pieces)| pieces.clone()),
        }
    }
}

pub struct MapView {
    held: Option<Held>,
    pub given: Option<Given>,
    wake: Arc<dyn Fn(Duration) + Send + Sync>,
    style: Option<(scene_style::Tokens, scene_style::FamilyStyles)>,
    pub refused: Option<String>,
    pub layers_refused: Option<String>,
    pub opened: u64,
    pub destroyed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Showing {
    pub recording: RecordingId,
    pub shown: Option<(u64, i32, bool)>,
}

fn opened(gpu: &embed::Gpu, format: wgpu::TextureFormat, path: &Path, (held, revision): (embed::on_reader::Held, String), place: Option<Place>, folders: &Folders, settings: &dashboard_core::protocol::ResolvedMapSettings, wake: &Arc<dyn Fn(Duration) + Send + Sync>) -> Result<embed::Map, String> {
    let setup = embed::Setup::open(path).map_err(|error| error.to_string())?.settings(settings.clone());
    let setup = match held {
        embed::on_reader::Held::Replay(replay) => setup.replay(replay, revision),
        embed::on_reader::Held::Reader(on) => setup.reading(on, revision),
    };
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

impl MapView {
    pub fn new(wake: Arc<dyn Fn(Duration) + Send + Sync>) -> Self {
        Self { held: None, given: None, wake, style: None, refused: None, layers_refused: None, opened: 0, destroyed: 0 }
    }

    pub fn restyle(&mut self, tokens: &scene_style::Tokens, styles: &scene_style::FamilyStyles) {
        self.style = Some((tokens.clone(), styles.clone()));
        if let Some(held) = &mut self.held {
            held.map.restyle(tokens, styles);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "one map's whole making: what it shows, from what, on which device")]
    pub fn create(&mut self, (token, generation): (Token, u64), (camera, kept): (Camera, &Kept), showing: &app_state::map::Showing, source: Option<(embed::on_reader::Held, String)>, gpu: &embed::Gpu, format: wgpu::TextureFormat, (folders, settings, host): (&Folders, &dashboard_core::protocol::ResolvedMapSettings, Host)) -> Result<(), String> {
        self.drop_held();
        self.given = None;
        let (held, revision) = source.ok_or(NO_SELECTION)?;
        self.given = Some(Given::of(showing, &held));
        let recording = &showing.recording;
        let mut map = opened(gpu, format, &showing.path, (held, revision), kept.place, folders, settings, &self.wake)?;
        map.muted(host.muted);
        map.diagnostics(host.diagnostics);
        if let Some((tokens, styles)) = &self.style {
            map.restyle(tokens, styles);
        }
        apply(&mut map, &camera);
        map.context().enable_accesskit();
        self.opened += 1;
        self.held = Some(Held { token, generation, recording: recording.clone(), map: Box::new(map), camera, shown: None, loading: false, followed: false, sent: None, moving: kept.place, placed: kept.place, missed: None, access: None, settings: settings.clone(), host });
        Ok(())
    }

    pub fn export(&mut self, view: embed::View, frame: &video_export::schedule::frame_plan::PlannedFrame, placement: video_export::schedule::frame_plan::PlacementKey) -> video_export::Readiness<embed::Shot> {
        let (Some(held), Some(given)) = (self.held.as_mut(), self.given.as_ref()) else {
            return video_export::Readiness::Failed(vec![video_export::readiness::Failed { placement: Some(placement), name: NO_MAP_OPEN.to_owned() }]);
        };
        held.map.export(view, frame, placement, given.showing.branch)
    }

    pub fn crop(&mut self, viewport: [u32; 2], crop: viewer::video_export::CropRect) {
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

    pub fn destroy(&mut self, token: Token) {
        if self.held.as_ref().is_some_and(|held| held.token == token) {
            self.drop_held();
            self.given = None;
        }
    }

    fn drop_held(&mut self) {
        self.refused = None;
        self.layers_refused = None;
        if self.held.take().is_some() {
            self.destroyed += 1;
        }
    }

    pub fn lose_device(&mut self) -> Option<Token> {
        let token = self.held.as_ref().map(|held| held.token);
        self.drop_held();
        token
    }

    pub fn showing(&self) -> Option<Showing> {
        self.held.as_ref().map(|held| Showing { recording: held.recording.clone(), shown: held.shown.map(|shown| (shown.branch, shown.hour, shown.stale)) })
    }

    pub fn loading(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.loading && held.shown.is_some())
    }

    pub fn input(&mut self, event: egui::Event) {
        if let Some(held) = &mut self.held {
            held.map.input(event);
        }
    }

    pub fn release_input(&mut self) {
        if let Some(held) = &mut self.held {
            held.map.release_input();
        }
    }

    pub fn frame(&mut self, view: embed::View) -> Frame {
        let Some(held) = self.held.as_mut() else { return Frame::default() };
        let mut output = held.map.frame(view);
        held.followed |= view.sample.is_some();
        if output.shown.is_some() {
            held.shown = output.shown;
        }
        held.loading = output.loading;
        if let Some(tree) = output.platform.accesskit_update.take() {
            held.access = Some((tree, view.pixels_per_point));
        }
        let missed = (output.focus_missed != held.missed).then(|| output.focus_missed.clone()).flatten();
        held.missed = output.focus_missed;
        let mut changes: Vec<ViewerChange> = output.changes.into_iter().map(change).chain(output.aircraft.map(aircraft)).collect();
        let place = output.place.map(|place| Place { x: place.x, z: place.z, height: place.height });
        if place.is_some() && place == held.moving && place != held.placed {
            held.placed = place;
            changes.extend(place.map(ViewerChange::Place));
        }
        held.moving = place;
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
            missed,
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

    pub fn received(&self) -> Option<(&dashboard_core::protocol::ResolvedMapSettings, Host)> {
        self.held.as_ref().map(|held| (&held.settings, held.host))
    }

    pub fn is_open(&self) -> bool {
        self.held.is_some()
    }

    pub fn battle(&self, battle: viewer::battle::Battle, format: wgpu::TextureFormat, wake: impl Fn() + Send + Sync + 'static) -> Result<viewer::battle::View, String> {
        self.held.as_ref().ok_or(embed::BATTLE_WAITS)?.map.battle(battle, format, wake)
    }

    pub fn holds(&self, battle: &viewer::battle::View) -> bool {
        self.held.as_ref().is_some_and(|held| held.map.holds(battle))
    }

    pub fn lend(&mut self, options: &dashboard_core::protocol::MapOptions, province: Option<u32>) {
        if let Some(held) = &mut self.held {
            held.sent = None;
            held.map.configure(options);
            if province.is_some() {
                held.map.focus_province(province);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_maps_reader_offers_and_opens_exactly_the_branches_the_apps_list_offers_when_the_user_chose_a_parent() {
        let folder = Folder(std::env::temp_dir().join(format!("bp-map-chosen-{}", std::process::id())));
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("chosen.battleplan");
        dashboard_base::test_fixtures::bakeable_native_sessions(&path, dashboard_core::test_fixtures::CAMPAIGN, &[(0..21, 0), (5..16, 1), (40..51, 2)]);
        let campaign = crate::native::campaign(&path).unwrap();
        let as_recorded = crate::native::Native::open(&path, campaign.clone(), &app_state::session::Joins::new()).unwrap();
        let joins = app_state::session::Joins::from([("2".to_owned(), "0".to_owned())]);
        let opened = crate::native::Native::open(&path, campaign.clone(), &joins).unwrap();
        let ids = |branches: &[app_state::session::Branch]| branches.iter().map(|branch| branch.id).collect::<std::collections::BTreeSet<_>>();
        let offered = ids(&opened.recording.branches);
        assert_ne!(offered, ids(&as_recorded.recording.branches), "the chosen parent changes the histories the app offers");
        let on = opened.native.on_reader().unwrap();
        let runs: Vec<u64> = on.reader().branches().runs.iter().map(|run| u64::from(run.id.0)).collect();
        assert_eq!(runs.iter().copied().filter(|&id| on.holds(id)).collect::<std::collections::BTreeSet<_>>(), offered, "the map holds exactly the app's histories");
        let showing = app_state::map::Showing { recording: campaign, path, branch: opened.recording.branches[0].id, revision: opened.recording.revision.clone(), joins };
        let given = Given::of(&showing, &embed::on_reader::Held::Reader(Arc::clone(&on)));
        for branch in &opened.recording.branches {
            assert_eq!(on.range(branch.id), Some((branch.extent.first, branch.extent.last)), "history {}: the map covers the hours the app lists", branch.id);
            let pieces = given.pieces(branch.id);
            assert_eq!((pieces.first().map(|piece| piece.1), pieces.last().map(|piece| piece.2)), (Some(branch.extent.first), Some(branch.extent.last)), "history {}: the map's pieces span the app's history", branch.id);
            let main = embed::on_reader::OnReader::new(Arc::clone(on.recorded()), on.choices().clone(), branch.id).unwrap_or_else(|why| panic!("history {}: the map opens on it: {why}", branch.id));
            assert_eq!(main.main(), branch.id);
        }
    }
}
