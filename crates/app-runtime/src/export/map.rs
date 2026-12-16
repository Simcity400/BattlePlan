use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use app_state::map::{Camera, Kept, ViewerOptions};
use scene_marks::{Fades, Rect, Scene};
use scene_render::{GlassTier, Placement, Renderer, RendererOptions, WidgetId};
use scene_style::{FamilyStyles, Scale, Tokens};
use scene_text::TextSystem;
use video_export::readiness::{Readiness, Waiting};
use video_export::schedule::frame_plan::{Absence, PlacementKey, PlannedFrame};
use viewer::embed::{self, Shot};
use widget_core::body::{Body, Span, Subject};

use super::{Control, Run, Stage, Stopped, Watch, OTHER_FRAME, POLL, UNSETTLED};
use crate::headless::draw::{DrawPasses, Layer};
use app_base::draw_pass::PixelClip;
use crate::map::{Folders, Host, MapView};

pub const MAP: PlacementKey = PlacementKey(0);
pub const CLOSING_SECONDS: f64 = 1.0;
pub const FINE_PIXELS: u64 = 2560 * 1440;

pub fn graphics(size: [u32; 2], chosen: dashboard_core::protocol::MapGraphics) -> dashboard_core::protocol::MapGraphics {
    if u64::from(size[0]) * u64::from(size[1]) > FINE_PIXELS {
        dashboard_core::protocol::MapGraphics { full_resolution: true, samples: 1, ..chosen }
    } else {
        chosen
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CameraPath {
    framings: Vec<video_export::camera::Framing>,
    closing: Option<f64>,
}

impl CameraPath {
    pub fn of(job: &app_state::export::Job, output_seconds: f64) -> Self {
        use app_state::export::{CameraMode, Output, Seam};
        let framings = match job.framed.camera.mode {
            CameraMode::Scripted => video_export::camera::sorted(
                job.framed.camera.framings.iter().map(|framing| video_export::camera::Framing { hour: framing.hour, view: video_export::camera::View { x: framing.place.x, z: framing.place.z, height: framing.place.height } }).collect(),
            ),
            CameraMode::Fixed | CameraMode::Follow => Vec::new(),
        };
        let closes = matches!(job.config.output, Output::Loop(_)) && job.config.seam == Seam::StartEqualsEnd && framings.len() > 1;
        CameraPath { framings, closing: closes.then_some(output_seconds) }
    }

    pub fn at(&self, position: f64, presentation: f64) -> Option<video_export::camera::View> {
        let view = video_export::camera::scripted(&self.framings, position)?;
        match self.closing {
            Some(total) if presentation > total - CLOSING_SECONDS => {
                let first = self.framings.first()?.view;
                Some(video_export::camera::closing(view, first, (presentation - (total - CLOSING_SECONDS)) / CLOSING_SECONDS))
            }
            _ => Some(view),
        }
    }
}

pub const FOLLOW_MARGIN: f32 = 0.12;
pub const FOLLOW_SMOOTH_SECONDS: f64 = 0.5;

pub(super) struct FollowCamera {
    spec: app_state::export::CameraSpec,
    hours: Vec<i32>,
    still: bool,
    frames: viewer::embed::reader_frames::Frames,
    branch: u64,
    radius: usize,
    views: Option<std::collections::BTreeMap<i32, video_export::camera::View>>,
    pub(super) followed: Option<super::follow::Followed>,
}

impl FollowCamera {
    fn of(run: &Run<'_>) -> Result<Option<Self>, String> {
        let job = &run.recipe.inputs.job;
        if job.framed.camera.mode != app_state::export::CameraMode::Follow {
            return Ok(None);
        }
        let plan = super::plan(run.recipe, run.reader)?;
        let still = plan.is_still();
        let mut cursor = if still { plan.still_cursor(run.work) } else { plan.video_cursor(run.work) }.map_err(|error| error.to_string())?;
        let mut hours = std::collections::BTreeSet::new();
        while let Some(frame) = cursor.next_if_active(&run.control.stop).map_err(|error| error.to_string())? {
            if let Some(position) = position(&frame) {
                hours.insert(position.floor() as i32);
            }
        }
        if cursor.is_cancelled() {
            return Err(super::CANCELLED.to_owned());
        }
        let (fps, hours_per_second) = match &run.recipe.media {
            super::Media::Video { schedule, .. } | super::Media::Loop { schedule, .. } => (f64::from(schedule.fps), schedule.hours_per_second),
            super::Media::Picture { .. } => (1.0, 1.0),
        };
        let radius = (FOLLOW_SMOOTH_SECONDS * fps.min(hours_per_second)).round().max(1.0) as usize;
        let native = run.reader.native();
        let frames = viewer::embed::reader_frames::Frames::new(native.reader(), native.choices().clone());
        Ok(Some(FollowCamera { spec: (*job.framed.camera).clone(), hours: hours.into_iter().collect(), still, frames, branch: job.branch, radius, views: None, followed: None }))
    }

    pub(super) fn sync_still_hour(&mut self, hour: i32) {
        if self.still && self.hours.as_slice() != [hour] {
            self.hours.clear();
            self.hours.push(hour);
            self.views = None;
            self.followed = None;
        }
    }

    fn prepare(&mut self, map: &MapView, size: [u32; 2], control: &Control) -> Result<(), Stopped> {
        control.check()?;
        let no_provinces = || control.stopped(super::follow::NO_PROVINCES);
        let provinces = map.follow_provinces().ok_or_else(no_provinces)?.map_err(|why| control.stopped(why))?;
        let followed = super::follow::followed(&self.frames, self.branch, &self.hours, &self.spec, &provinces, control)?;
        let [low, high] = map.camera_limits().ok_or_else(no_provinces)?;
        let limits = video_export::camera::Limits { min_height: low, max_height: high };
        let mut fitted: Vec<video_export::camera::View> = Vec::with_capacity(followed.targets.len());
        for bounds in &followed.targets {
            control.check()?;
            let place = map.fit_ground([bounds.min[0], bounds.min[1], bounds.max[0], bounds.max[1]], size, FOLLOW_MARGIN);
            let view = place.map(|place| video_export::camera::View { x: place.x, z: place.z, height: place.height }).or_else(|| fitted.last().copied());
            fitted.push(view.ok_or_else(no_provinces)?);
        }
        control.check()?;
        let smooth = video_export::camera::smoothed(&fitted, self.radius);
        control.check()?;
        self.views = Some(self.hours.iter().copied().zip(smooth.into_iter().map(|view| video_export::camera::zoomed(view, self.spec.zoom, limits))).collect());
        self.followed = Some(followed);
        Ok(())
    }

    fn at(&self, position: f64) -> Option<video_export::camera::View> {
        let views = self.views.as_ref()?;
        views.range(..=position.floor() as i32).next_back().or_else(|| views.iter().next()).map(|(_, view)| *view)
    }
}

fn position(frame: &PlannedFrame) -> Option<f64> {
    match frame.scheduled.kind {
        video_export::schedule::FrameKind::Recorded { hour, fraction, .. } => Some(f64::from(hour) + fraction),
        _ => None,
    }
}
pub const MAP_STALLED: &str = "The map stopped making progress before its picture was ready";
pub const QUIET_TURNS: u32 = 1200;

#[derive(Default)]
struct Woken {
    woken: Mutex<bool>,
    wake: Condvar,
}

const WAIT_STEP: Duration = Duration::from_millis(2);

impl Woken {
    fn wake(&self) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.wake.notify_all();
    }

    fn wait(&self) -> bool {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = self.wake.wait_timeout_while(woken, WAIT_STEP, |woken| !*woken).unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *woken)
    }
}

#[derive(Default)]
struct Quiet {
    turns: u32,
    last: Vec<Waiting>,
}

impl Quiet {
    fn turn(&mut self, woken: bool, waiting: Vec<Waiting>) -> bool {
        self.turns = if woken || waiting != self.last { 0 } else { self.turns + 1 };
        self.last = waiting;
        self.turns >= QUIET_TURNS
    }
}

#[derive(Clone, Copy)]
enum Shown {
    Map,
    Card,
}

pub(super) struct Surface {
    pub(super) placement: PlacementKey,
    map: MapView,
    woken: Arc<Woken>,
    view: embed::View,
}

pub(super) struct Map {
    surface: Surface,
    card: Renderer,
    widget: WidgetId,
    scene: Scene,
    pub(super) tokens: Tokens,
    styles: FamilyStyles,
    shown: Option<Shown>,
    path: CameraPath,
    pub(super) follow: Option<FollowCamera>,
    region: Option<Rect>,
    pending: Option<video_export::camera::View>,
}

fn named(failed: &[video_export::readiness::Failed]) -> String {
    failed.iter().map(|failed| failed.name.as_str()).collect::<Vec<_>>().join("; ")
}

impl Surface {
    pub(super) fn visual_mod_notes(&self) -> Vec<String> {
        self.map.visual_mod_notes()
    }

    fn new(run: &Run<'_>, placement: PlacementKey, rect: Rect, tokens: &Tokens, styles: &FamilyStyles) -> Result<Self, String> {
        let native = run.reader.native();
        let inputs = &run.recipe.inputs;
        let job = &inputs.job;
        let woken = Arc::new(Woken::default());
        let wakes = Arc::clone(&woken);
        let mut map = MapView::new(Arc::new(move |delay: Duration| {
            if delay.is_zero() {
                wakes.wake();
            }
        }));
        map.restyle(tokens, styles, true);
        let showing = app_state::map::Showing { recording: job.recording.clone(), path: run.reader.path(), branch: job.branch, revision: run.reader.revision(), joins: app_state::session::Joins::new() };
        let source = (native.map_reader(job.branch)?, run.reader.revision());
        let token = app_state::machine::Mint::default().next();
        let kept = Kept { place: job.framed.place, projection_scale: job.framed.projection_scale, options: None };
        let settings = dashboard_core::protocol::ResolvedMapSettings { graphics: graphics(run.recipe.size, inputs.map.graphics), ..inputs.map.clone() };
        map.create((token, 1), (Camera::default(), &kept), &showing, Some(source), &run.device.map, run.device.format, (&Folders { game: inputs.game.clone(), user: inputs.user.clone() }, &settings, Host { muted: true, diagnostics: false }))?;
        let projection = match job.framed.camera.mode {
            app_state::export::CameraMode::Follow => None,
            app_state::export::CameraMode::Fixed | app_state::export::CameraMode::Scripted => job.framed.projection_scale,
        };
        map.set_export(projection);
        map.options(&ViewerOptions { picker_hidden: true, ..(*job.framed.map).clone() });
        map.interface_scale(Some(app_state::export::map_interface_scale(run.recipe.size, job.config.interface)));
        let area = embed::Area { x: rect.x0 as u32, y: rect.y0 as u32, width: rect.width() as u32, height: rect.height() as u32 };
        let view = embed::View { area, pixels_per_point: 1.0, focused: false, sample: None, scrubbing: false, apart: true, reveal: 0.0, corner: 0.0, text: 1.0 };
        Ok(Self { placement, map, woken, view })
    }

    pub(super) fn tile(run: &Run<'_>, placement: PlacementKey, rect: Rect, tokens: &Tokens, styles: &FamilyStyles) -> Result<Self, String> {
        let mut surface = Self::new(run, placement, rect, tokens, styles)?;
        surface.map.set_tile(true);
        Ok(surface)
    }

    pub(super) fn settle(&mut self, frame: &PlannedFrame, control: &Control) -> Result<Body, Stopped> {
        let mut quiet = Quiet::default();
        let mut quiet_since = std::time::Instant::now();
        loop {
            control.check()?;
            match self.map.export(self.view, frame, self.placement) {
                Readiness::Ready(Shot::Picture(shot)) if shot.key == frame.key => return Ok(Body::Picture),
                Readiness::Ready(Shot::Picture(_)) => return Err(Stopped::failed(OTHER_FRAME)),
                Readiness::Ready(Shot::Absent(missing)) => return Ok(match missing.absence {
                    Absence::Gap { first, last } => Body::NotRecorded { reason: None, span: Some(Span { first, last }) },
                    Absence::Outside { .. } => Body::Unavailable { message: widget_core::missing::BLANK_VALUE.to_owned() },
                }),
                Readiness::Failed(failed) => return Err(control.stopped(named(&failed))),
                Readiness::Cancelled => return Err(Stopped::Cancelled),
                Readiness::Waiting(waiting) => {
                    if waiting.iter().any(|item| matches!(item.on, video_export::readiness::Wait::Picture { .. }))
                        && let Some((_, why)) = self.map.frame(self.view).failed
                    {
                        return Err(control.stopped(why));
                    }
                    let woken = self.woken.wait();
                    if woken || waiting != quiet.last {
                        quiet_since = std::time::Instant::now();
                        let _ = quiet.turn(true, waiting);
                    } else if quiet_since.elapsed() >= POLL {
                        quiet_since = std::time::Instant::now();
                        if quiet.turn(false, waiting) {
                            return Err(control.stopped(format!("{MAP_STALLED}: {:?}", quiet.last)));
                        }
                    }
                }
            }
        }
    }

    pub(super) fn layer(&mut self) -> Layer<'_> {
        let area = self.view.area;
        let clip = PixelClip { x: area.x, y: area.y, width: area.width, height: area.height };
        Layer::Map { pass: &mut self.map, clip: Some(clip) }
    }
}

impl Map {
    pub(super) fn visual_mod_notes(&self) -> Vec<String> {
        self.surface.visual_mod_notes()
    }

    pub(super) fn new(run: &Run<'_>, region: Option<Rect>) -> Result<Self, String> {
        let inputs = &run.recipe.inputs;
        let job = &inputs.job;
        let tokens = Tokens::resolve(&inputs.theme, Scale::ONE);
        let styles = tokens.styles();
        let [width, height] = run.recipe.size;
        let rect = region.unwrap_or(Rect::new(0.0, 0.0, width as f32, height as f32));
        let mut surface = Surface::new(run, MAP, rect, &tokens, &styles)?;
        let crop = job.config.crop;
        if !crop.is_full() {
            surface.map.crop(job.source(), viewer::video_export::CropRect { x: crop.x, y: crop.y, width: crop.width, height: crop.height });
        }
        let device = run.device;
        let mut card = Renderer::new(&device.device, device.format, RendererOptions::default(), Arc::clone(&run.text)).map_err(|error| crate::shell::unstarted(&error))?;
        card.set_backdrop(inputs.backdrop.spec(&tokens, 1.0));
        card.set_tier(GlassTier::Full);
        let widget = card.add_widget(Placement { rect, layer: scene_render::Layer::Page }).map_err(|error| error.to_string())?;
        let output_seconds = match &run.recipe.media {
            super::Media::Loop { schedule, .. } | super::Media::Video { schedule, .. } => f64::from(schedule.to_hour - schedule.from_hour) / schedule.hours_per_second.max(f64::MIN_POSITIVE),
            super::Media::Picture { .. } => 0.0,
        };
        let path = CameraPath::of(job, output_seconds);
        let follow = FollowCamera::of(run)?;
        let pending = job.framed.pending.filter(|_| job.framed.camera.mode == app_state::export::CameraMode::Scripted).map(|place| video_export::camera::View { x: place.x, z: place.z, height: place.height });
        Ok(Map { surface, card, widget, scene: Scene::new(), tokens, styles, shown: None, path, follow, region, pending })
    }

    pub(super) fn sync_camera(&mut self, job: &app_state::export::Job, output_seconds: f64) {
        self.path = CameraPath::of(job, output_seconds);
        self.pending = job
            .framed
            .pending
            .filter(|_| job.framed.camera.mode == app_state::export::CameraMode::Scripted)
            .map(|place| video_export::camera::View { x: place.x, z: place.z, height: place.height });
        let crop = job.config.crop;
        self.surface.map.crop(job.source(), viewer::video_export::CropRect { x: crop.x, y: crop.y, width: crop.width, height: crop.height });
        if job.framed.camera.mode == app_state::export::CameraMode::Fixed
            && let Some(place) = job.framed.place
        {
            self.surface.map.place(place);
        }
        if job.config.output == app_state::export::Output::Picture
            && let Some(follow) = self.follow.as_mut()
        {
            follow.sync_still_hour(job.preview_hour());
        }
    }

    pub(super) fn settle(&mut self, frame: &PlannedFrame, text: &TextSystem, control: &Control, watch: &mut dyn Watch) -> Result<(), Stopped> {
        watch.at(Stage::Read, frame.key.frame_index);
        self.shown = None;
        if let Some(follow) = self.follow.as_mut()
            && let Some(pos) = position(frame)
        {
            follow.sync_still_hour(pos.floor() as i32);
        }
        if self.follow.as_ref().is_some_and(|follow| follow.views.is_none()) {
            let mut quiet = Quiet::default();
            while self.surface.map.follow_provinces().is_none() {
                control.check()?;
                if let Some((_, why)) = self.surface.map.frame(self.surface.view).failed {
                    return Err(control.stopped(why));
                }
                if quiet.turn(self.surface.woken.wait(), Vec::new()) {
                    return Err(control.stopped(super::follow::NO_PROVINCES.to_owned()));
                }
            }
            let size = [self.surface.view.area.width, self.surface.view.area.height];
            if let Some(follow) = self.follow.as_mut() {
                follow.prepare(&self.surface.map, size, control)?;
            }
        }
        let followed = self.follow.as_ref().and_then(|follow| position(frame).and_then(|position| follow.at(position))).or(self.pending);
        if let Some(view) = followed.or_else(|| position(frame).and_then(|position| self.path.at(position, frame.scheduled.presentation_time))) {
            self.surface.map.place(app_state::map::Place { x: view.x, z: view.z, height: view.height });
        }
        self.shown = Some(match self.surface.settle(frame, control)? {
            Body::Picture => Shown::Map,
            body => {
                self.card(&body, text).map_err(Stopped::failed)?;
                Shown::Card
            }
        });
        Ok(())
    }

    fn card(&mut self, body: &Body, text: &TextSystem) -> Result<(), String> {
        let said = body.text(&Subject { subject: String::new(), things: String::new(), loading_label: None, pinned: false });
        let area = self.surface.view.area;
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, text, 1);
        let mut out = widget_core::out::Out::<()>::new();
        widget_core::states::marks(body, &said, self.region.unwrap_or(Rect::new(0.0, 0.0, area.width as f32, area.height as f32)), &cx, &mut out);
        self.scene.reconcile(out.finish().0, Fades::NONE);
        self.card.apply(self.widget, &self.scene.patch()).map_err(|error| error.to_string())
    }

    pub(super) fn layers<'a>(&'a mut self, passes: &mut DrawPasses<'a>) -> Result<(), String> {
        let clip = self.region.map(|region| PixelClip { x: region.x0 as u32, y: region.y0 as u32, width: region.width() as u32, height: region.height() as u32 });
        match self.shown {
            Some(Shown::Map) => passes.layers.push(self.surface.layer()),
            Some(Shown::Card) => {
                passes.layers.push(Layer::Scene { renderer: passes.renderers.len(), backdrop: true, only: None, clip });
                passes.renderers.push(&mut self.card);
            }
            None => return Err(UNSETTLED.to_owned()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use video_export::readiness::Wait;

    #[test]
    fn a_scripted_loop_that_starts_where_it_ends_brings_the_camera_back_over_its_last_second_and_a_video_does_not() {
        use app_state::export::{CameraMode, CameraSpec, ExportConfig, Framed, Job, KeyFraming, LoopFormat, Output, Target};
        use app_state::map::Place;
        let extent = playback_clock::Extent { first: 0, last: 100 };
        let camera = CameraSpec {
            mode: CameraMode::Scripted,
            framings: vec![KeyFraming { hour: 0, place: Place { x: 100.0, z: 100.0, height: 200.0 } }, KeyFraming { hour: 100, place: Place { x: 900.0, z: 500.0, height: 800.0 } }],
            ..CameraSpec::default()
        };
        let job = |output| Job {
            recording: app_state::session::RecordingId("r".into()),
            branch: 0,
            extent,
            target: Target::Map,
            config: ExportConfig { output, ..ExportConfig::new(extent) },
            destination: None,
            framed: Framed { camera: Box::new(camera.clone()), ..Framed::default() },
        };
        let looped = CameraPath::of(&job(Output::Loop(LoopFormat::Gif)), 6.0);
        let first = video_export::camera::View { x: 100.0, z: 100.0, height: 200.0 };
        assert_eq!(looped.at(100.0, 6.0), Some(first), "the loop's last frame is its first framing again");
        assert_eq!(looped.at(60.0, 3.6), video_export::camera::scripted(&looped.framings, 60.0), "before the last second it follows the path");
        let video = CameraPath::of(&job(Output::Video), 6.0);
        assert_eq!(video.at(100.0, 6.0).map(|view| view.x), Some(900.0), "a video ends where its path ends");
        assert_eq!(CameraPath::of(&Job { framed: Framed::default(), ..job(Output::Video) }, 6.0).at(10.0, 0.1), None, "Fixed keeps the camera it opened with");
    }

    #[test]
    fn a_map_that_neither_wakes_nor_changes_its_waits_stalls_by_name_after_its_quiet_turns_and_any_progress_restarts_the_count() {
        let waits = |hour| vec![Waiting { placement: MAP, on: Wait::Picture { hour } }];
        let mut quiet = Quiet::default();
        assert!(!quiet.turn(false, waits(10)), "a first wait is a change");
        for turn in 1..QUIET_TURNS {
            assert!(!quiet.turn(false, waits(10)), "turn {turn} is still inside the bound");
        }
        assert!(quiet.turn(false, waits(10)), "the bound's last quiet turn stalls the map");
        let mut quiet = Quiet::default();
        for turn in 0..QUIET_TURNS * 3 {
            assert!(!quiet.turn(turn % (QUIET_TURNS - 1) == 0, waits(10)), "a wake inside every bound keeps the map going");
        }
        let mut quiet = Quiet::default();
        for turn in 0..QUIET_TURNS * 3 {
            assert!(!quiet.turn(false, waits(i32::try_from(turn / (QUIET_TURNS - 1)).unwrap())), "a changed wait inside every bound keeps the map going");
        }
    }

    #[test]
    fn picture_follow_camera_rebuilds_views_when_its_date_changes_and_video_keeps_them() {
        let root = std::env::temp_dir().join(format!("battleplan-follow-still-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let recording = root.join("campaign.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&recording, b"follow-still", 4);
        let bytes = std::fs::read(&recording).unwrap();
        let reader = recording::Reader::open(Arc::new(bytes), recording::Limits::ASSIGNED).unwrap();
        let make = |still, hours: Vec<i32>| FollowCamera {
            spec: app_state::export::CameraSpec::default(),
            hours: hours.clone(),
            still,
            frames: viewer::embed::reader_frames::Frames::new(&reader, recording::Choices::default()),
            branch: 0,
            radius: 1,
            views: Some(hours.into_iter().map(|h| (h, video_export::camera::View { x: h as f32, z: 0.0, height: 100.0 })).collect()),
            followed: Some(super::super::follow::Followed { targets: Vec::new(), held: Vec::new(), fronts: Vec::new() }),
        };

        let mut picture = make(true, vec![10]);
        picture.sync_still_hour(10);
        assert!(picture.views.is_some() && picture.followed.is_some(), "same picture date reuses its Follow views");
        picture.sync_still_hour(25);
        assert_eq!(picture.hours, vec![25], "changing the picture date retargets Follow to the new hour");
        assert!(picture.views.is_none() && picture.followed.is_none(), "changing the picture date drops the previous date's Follow camera and bands");

        let mut video = make(false, vec![10, 25]);
        video.sync_still_hour(25);
        assert!(video.views.is_some() && video.followed.is_some(), "moving exports keep their full-range Follow views across scrubbed hours");
        let _ = std::fs::remove_dir_all(&root);
    }
}
