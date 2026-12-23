use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use app_state::map::{Camera, Kept, ViewerOptions};
use scene_marks::{Fades, Rect, Scene};
use scene_render::{GlassTier, Placement, Renderer, RendererOptions, WidgetId};
use scene_style::{FamilyStyles, Scale, Tokens};
use platform::wait::{Sleep, Waiter};
use scene_text::TextSystem;
use video_plan::readiness::{Readiness, Waiting};
use video_plan::frame_plan::{Absence, PlacementKey, PlannedFrame};
use viewer::embed::{self, Shot};
use widget_core::body::{Body, Span, Subject};

use super::{Control, Run, Stage, Stopped, Watch, OTHER_FRAME, POLL, UNSETTLED};
use app_base::draw_pass::{DrawPasses, Layer};
use app_base::draw_pass::PixelClip;
use crate::map::{Folders, Host, MapView};

pub const MAP: PlacementKey = PlacementKey(0);
pub(crate) const CLOSING_SECONDS: f64 = 1.0;
pub(crate) const FINE_PIXELS: u64 = 2560 * 1440;

pub fn graphics(size: [u32; 2], chosen: dashboard_core::protocol::MapGraphics) -> dashboard_core::protocol::MapGraphics {
    if u64::from(size[0]) * u64::from(size[1]) > FINE_PIXELS {
        dashboard_core::protocol::MapGraphics { full_resolution: true, samples: 1, ..chosen }
    } else {
        chosen
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CameraPath {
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
pub(crate) const FOLLOW_SMOOTH_SECONDS: f64 = 0.5;

pub(super) struct FollowCamera {
    spec: app_state::export::CameraSpec,
    hours: Vec<i32>,
    still: bool,
    frames: playback_frames::Frames,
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
        let frames = playback_frames::Frames::new(native.reader(), native.choices().clone());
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
pub(crate) const MAP_STALLED: &str = "The map stopped making progress before its picture was ready";
pub(crate) const QUIET_TURNS: u32 = 1200;

const WAIT_STEP: Duration = Duration::from_millis(2);

struct Bell {
    rung: Arc<AtomicBool>,
    waiter: Waiter,
}

impl Bell {
    fn new() -> Result<(Self, impl Fn() + Send + Sync), String> {
        let (waiter, ringer) = Waiter::new().map_err(|error| format!("The map's export could not wait for its pictures: {error}"))?;
        let rung = Arc::new(AtomicBool::new(false));
        let ring = Arc::clone(&rung);
        Ok((Self { rung, waiter }, move || {
            ring.store(true, Ordering::Release);
            ringer.ring();
        }))
    }

    fn wait(&mut self) -> bool {
        if self.rung.swap(false, Ordering::AcqRel) {
            return true;
        }
        self.waiter.sleep(WAIT_STEP);
        self.rung.swap(false, Ordering::AcqRel)
    }
}

struct Quiet {
    turns: u32,
    since: Instant,
    last: Vec<Waiting>,
}

impl Quiet {
    fn new() -> Self {
        Self { turns: 0, since: Instant::now(), last: Vec::new() }
    }

    fn turn(&mut self, woken: bool, waiting: Vec<Waiting>) -> bool {
        if woken || waiting != self.last {
            (self.turns, self.since, self.last) = (0, Instant::now(), waiting);
        } else if self.since.elapsed() >= POLL {
            self.turns += 1;
            self.since = Instant::now();
        }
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
    bell: Bell,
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

fn named(failed: &[video_plan::readiness::Failed]) -> String {
    failed.iter().map(|failed| failed.name.as_str()).collect::<Vec<_>>().join("; ")
}

impl Surface {
    pub(super) fn notes(&self) -> Vec<String> {
        self.map.visual_mod_notes().into_iter().chain(self.map.undrawn_parts()).collect()
    }

    fn new(run: &Run<'_>, placement: PlacementKey, rect: Rect, tokens: &Tokens, styles: &FamilyStyles) -> Result<Self, String> {
        let native = run.reader.native();
        let inputs = &run.recipe.inputs;
        let job = &inputs.job;
        let (bell, ring) = Bell::new()?;
        let mut map = MapView::new(Arc::new(move |delay: Duration| {
            if delay.is_zero() {
                ring();
            }
        }));
        map.restyle(tokens, styles, true);
        let showing = app_state::map::Showing { recording: job.recording.clone(), path: run.reader.path(), branch: job.branch, revision: run.reader.revision(), joins: app_state::session::Joins::new() };
        let source = (native.map_reader(job.branch)?, run.reader.revision());
        let token = app_state::machine::Mint::default().next();
        let kept = Kept { place: job.framed.place, projection_scale: job.framed.projection_scale, options: None };
        let settings = dashboard_core::protocol::ResolvedMapSettings { graphics: graphics(run.recipe.size, inputs.map.graphics), ..inputs.map.clone() };
        map.create((token, 1), (Camera::default(), &kept), &showing, Some(source), &run.device.map, run.device.format, (&Folders { game: inputs.game.clone(), user: inputs.user.clone() }, &settings, Host { muted: true, diagnostics: false }))?;
        let area = embed::Area { x: 0, y: 0, width: 1, height: 1 };
        let view = embed::View { area, pixels_per_point: 1.0, focused: false, sample: None, scrubbing: false, apart: true, reveal: 0.0, corner: 0.0, text: 1.0 };
        let mut surface = Self { placement, map, bell, view };
        surface.aim(run, rect);
        Ok(surface)
    }

    fn aim(&mut self, run: &Run<'_>, rect: Rect) {
        let job = &run.recipe.inputs.job;
        let projection = match job.framed.camera.mode {
            app_state::export::CameraMode::Follow => None,
            app_state::export::CameraMode::Fixed | app_state::export::CameraMode::Scripted => job.framed.projection_scale,
        };
        self.map.set_export(projection);
        self.map.options(&ViewerOptions { picker_hidden: true, ..(*job.framed.map).clone() });
        self.map.interface_scale(Some(app_state::export::map_interface_scale(run.recipe.size, job.config.interface)));
        self.view.area = embed::Area { x: rect.x0 as u32, y: rect.y0 as u32, width: rect.width() as u32, height: rect.height() as u32 };
    }

    fn again(mut self, run: &Run<'_>, rect: Rect, tokens: &Tokens, styles: &FamilyStyles) -> Self {
        self.map.restyle(tokens, styles, true);
        self.aim(run, rect);
        self
    }

    fn stand(&mut self, job: &app_state::export::Job) {
        let crop = opening_crop(job);
        let Some(place) = job.framed.place else { return self.map.crop(job.source(), crop) };
        match self.map.crop_camera(place, job.source(), [crop.x, crop.y, crop.width, crop.height], job.framed.projection_scale) {
            Some(_) if crop.is_full() => self.map.place(place),
            Some(cropped) => self.map.place(cropped),
            None => {
                self.map.crop(job.source(), crop);
                self.map.place(place);
            }
        }
    }

    pub(super) fn tile(run: &Run<'_>, placement: PlacementKey, rect: Rect, tokens: &Tokens, styles: &FamilyStyles) -> Result<Self, String> {
        let mut surface = Self::new(run, placement, rect, tokens, styles)?;
        surface.map.set_tile(true);
        Ok(surface)
    }

    pub(super) fn settle(&mut self, frame: &PlannedFrame, control: &Control) -> Result<Body, Stopped> {
        let mut quiet = Quiet::new();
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
                    if waiting.iter().any(|item| matches!(item.on, video_plan::readiness::Wait::Picture { .. }))
                        && let Some((_, why)) = self.map.frame_at(self.view, frame.virtual_time.elapsed_seconds).failed
                    {
                        return Err(control.stopped(why));
                    }
                    let draw_waits = waiting.iter().any(|item| matches!(item.on, video_plan::readiness::Wait::Draw { .. }));
                    let rung = control.spent.time(super::Part::Waiting, || self.bell.wait()) && !draw_waits;
                    if quiet.turn(rung, waiting) {
                        return Err(control.stopped(format!("{MAP_STALLED}: {:?}", quiet.last)));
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

fn opening_crop(job: &app_state::export::Job) -> viewer::video_export::CropRect {
    if job.framed.camera.mode == app_state::export::CameraMode::Scripted {
        return viewer::video_export::CropRect::default();
    }
    let crop = job.config.crop;
    viewer::video_export::CropRect { x: crop.x, y: crop.y, width: crop.width, height: crop.height }
}

impl Map {
    pub(super) fn notes(&self) -> Vec<String> {
        self.surface.notes()
    }

    pub(super) fn into_surface(self) -> Surface {
        self.surface
    }

    pub(super) fn new(run: &Run<'_>, region: Option<Rect>, loaded: Option<Surface>) -> Result<Self, String> {
        let inputs = &run.recipe.inputs;
        let job = &inputs.job;
        let tokens = Tokens::resolve(&inputs.theme, Scale::ONE);
        let styles = tokens.styles();
        let [width, height] = run.recipe.size;
        let rect = region.unwrap_or(Rect::new(0.0, 0.0, width as f32, height as f32));
        let mut surface = match loaded {
            Some(loaded) => loaded.again(run, rect, &tokens, &styles),
            None => Surface::new(run, MAP, rect, &tokens, &styles)?,
        };
        surface.stand(job);
        let device = run.device;
        let mut card = Renderer::new(&device.device, device.format, RendererOptions::default(), Arc::clone(&run.text)).map_err(|error| crate::gpu::unstarted(&error))?;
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

    pub(super) fn place(&self) -> Option<app_state::map::Place> {
        self.surface.map.drawn_from()
    }

    pub(super) fn sync_camera(&mut self, job: &app_state::export::Job, output_seconds: f64) {
        self.path = CameraPath::of(job, output_seconds);
        self.pending = job
            .framed
            .pending
            .filter(|_| job.framed.camera.mode == app_state::export::CameraMode::Scripted)
            .map(|place| video_export::camera::View { x: place.x, z: place.z, height: place.height });
        if job.framed.camera.mode != app_state::export::CameraMode::Follow {
            self.surface.stand(job);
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
            let mut quiet = Quiet::new();
            while self.surface.map.follow_provinces().is_none() {
                control.check()?;
                if let Some((_, why)) = self.surface.map.frame_at(self.surface.view, frame.virtual_time.elapsed_seconds).failed {
                    return Err(control.stopped(why));
                }
                if quiet.turn(self.surface.bell.wait(), Vec::new()) {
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
