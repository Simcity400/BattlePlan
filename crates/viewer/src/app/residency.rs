use super::{MapPresented, ShownPart, Uploaded, Viewer, load_scene, load_scene_in_order};
use eframe::{egui, wgpu};
use job_priority::SpawnCarried as _;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use viewer_runtime::retirement::Dropper;
use viewer_world::scene::Scene;

struct RetiredGraphics<T> {
    resources: Option<T>,
    device: Option<wgpu::Device>,
}

impl<T> Drop for RetiredGraphics<T> {
    fn drop(&mut self) {
        drop(self.resources.take());
        if let Some(device) = &self.device {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
    }
}

fn retire_graphics<T: Send + 'static>(
    dropper: Option<&Dropper>,
    device: Option<&wgpu::Device>,
    resources: T,
) {
    let retired = RetiredGraphics {
        resources: Some(resources),
        device: device.cloned(),
    };
    match dropper {
        Some(dropper) => dropper.drop_later(retired),
        None => drop(retired),
    }
}

pub(super) struct PendingScene<C, S> {
    content: Weak<C>,
    samples: u32,
    result: mpsc::Receiver<Result<S, String>>,
    keep: Arc<AtomicBool>,
    stop: content_reader_layers::stop::Stop,
    was_hidden: bool,
}

impl<C, S> PendingScene<C, S> {
    fn matches(&self, content: &Arc<C>, samples: u32) -> bool {
        self.content
            .upgrade()
            .is_some_and(|built| Arc::ptr_eq(&built, content))
            && self.samples == samples
    }

    pub(super) fn request_stop(&self) {
        self.keep.store(false, Ordering::Release);
        self.stop.request();
    }
}

impl<C, S> Drop for PendingScene<C, S> {
    fn drop(&mut self) {
        self.keep.store(false, Ordering::Release);
        self.stop.request();
    }
}

pub(super) type SceneBuild = PendingScene<crate::document::Content, Scene>;

#[derive(Default)]
pub(super) enum TreesWork {
    #[default]
    Idle,
    Building(super::content_load::Load<viewer_world::scene::parts::Prepared>),
    Finished,
    Failed(String),
}

pub(super) fn note_undrawn(refusals: &mut Vec<String>, part: &str, why: impl std::fmt::Display) {
    let line = format!("Map {part} not drawn: {why}");
    if !refusals.contains(&line) {
        refusals.push(line);
    }
}

impl TreesWork {
    pub(super) fn failure(&self) -> Option<&str> {
        match self {
            Self::Failed(why) => Some(why),
            _ => None,
        }
    }

    pub(super) fn shutdown(self) {
        if let Self::Building(load) = self {
            load.shutdown();
        }
    }
}

pub(super) struct LateParts {
    parts: mpsc::Receiver<ShownPart>,
    stop: content_reader_layers::stop::Stop,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LateParts {
    pub(super) fn request_stop(&self) {
        self.stop.request();
    }

    pub(super) fn shutdown(mut self) {
        self.stop.request();
        let handle = self.handle.take();
        drop(self);
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

impl Drop for LateParts {
    fn drop(&mut self) {
        self.stop.request();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wanted {
    Release,
    Keep,
    Build,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    campaign: bool,
    widgets: bool,
    exporting: bool,
}

impl Shown {
    fn wanted(self, built: bool) -> Wanted {
        let drawn_here = self.campaign || self.exporting;
        if !drawn_here && !self.widgets {
            Wanted::Release
        } else if built || !drawn_here {
            Wanted::Keep
        } else {
            Wanted::Build
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action<S> {
    Idle,
    Release,
    Start,
    RefuseCapture,
    Install(S),
    Fail(String),
}

struct Inputs<'a, C> {
    content: Option<&'a Arc<C>>,
    loading_document: bool,
    fallback_current: bool,
    has_scene_error: bool,
    has_capture: bool,
    samples: u32,
    shown: Shown,
    has_scene: bool,
}

fn cancel<C, S>(
    build: &mut Option<PendingScene<C, S>>,
    retire: &mut impl FnMut(PendingScene<C, S>),
) {
    if let Some(pending) = build.take() {
        pending.keep.store(false, Ordering::Release);
        retire(pending);
    }
}

fn reconcile<C, S>(
    inputs: Inputs<'_, C>,
    build: &mut Option<PendingScene<C, S>>,
    retire_build: &mut impl FnMut(PendingScene<C, S>),
    retire_scene: &mut impl FnMut(S),
) -> Action<S> {
    let wanted = inputs.shown.wanted(inputs.has_scene);
    if inputs.loading_document {
        cancel(build, retire_build);
        return if wanted == Wanted::Release {
            Action::Release
        } else {
            Action::Idle
        };
    }
    let Some(content) = inputs.content else {
        cancel(build, retire_build);
        return if wanted == Wanted::Release {
            Action::Release
        } else {
            Action::Idle
        };
    };
    if build
        .as_ref()
        .is_some_and(|pending| !pending.matches(content, inputs.samples))
    {
        cancel(build, retire_build);
    }
    match wanted {
        Wanted::Release | Wanted::Keep => {
            if let Some(pending) = build.as_mut() {
                pending.keep.store(false, Ordering::Release);
                pending.was_hidden = true;
                match pending.result.try_recv() {
                    Ok(Ok(scene)) => {
                        *build = None;
                        retire_scene(scene);
                    }
                    Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                        *build = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if wanted == Wanted::Release {
                Action::Release
            } else {
                Action::Idle
            }
        }
        Wanted::Build => {
            if let Some(pending) = build.as_mut() {
                pending.keep.store(true, Ordering::Release);
                match pending.result.try_recv() {
                    Ok(Ok(scene)) => {
                        *build = None;
                        return Action::Install(scene);
                    }
                    Ok(Err(error)) => {
                        *build = None;
                        return Action::Fail(error);
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let was_hidden = pending.was_hidden;
                        *build = None;
                        if !was_hidden {
                            return Action::Fail("Native map scene builder stopped".into());
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => return Action::Idle,
                }
            }
            if !inputs.fallback_current {
                Action::Idle
            } else if !inputs.has_scene_error {
                Action::Start
            } else if inputs.has_capture {
                Action::RefuseCapture
            } else {
                Action::Idle
            }
        }
    }
}

impl Viewer {
    pub(super) fn prepare_live_trees(
        &mut self,
        ctx: &egui::Context,
        content: &Arc<crate::document::Content>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        wanted: bool,
    ) {
        let Some(scene) = &mut self.scene else { return };
        if scene.has_trees() || scene.awaits(super::Part::Trees) {
            return;
        }
        let resolved = match &self.trees_work {
            TreesWork::Finished | TreesWork::Failed(_) => return,
            TreesWork::Building(load) => match load.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("Tree preparation ended without a result".into()),
            },
            TreesWork::Idle if !wanted => return,
            TreesWork::Idle => {
                let content = Arc::clone(content);
                let (device, queue) = (device.clone(), queue.clone());
                let maker = scene.maker();
                let wake = ctx.clone();
                match super::content_load::start(&super::content_load::LANE, move || wake.request_repaint(), move || {
                    viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Worker);
                    super::late_input(&content, super::Part::Trees)
                        .and_then(|late| maker.prepare(&device, &queue, late))
                        .map_err(|error| error.to_string())
                }) {
                    Ok(load) => {
                        self.trees_work = TreesWork::Building(load);
                        return;
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
        };
        self.trees_work = TreesWork::Finished;
        match resolved {
            Ok(prepared) => {
                scene.install(prepared);
                self.full_rendered = None;
                crate::perf_log::mark("scene_part", serde_json::json!({ "part": "trees" }));
            }
            Err(error) => self.trees_work = TreesWork::Failed(error),
        }
    }

    pub(super) fn shown_maps(&self) -> Shown {
        Shown { campaign: true, widgets: false, exporting: false }
    }

    pub(super) fn document_fallback_current(&self) -> bool {
        if self.source.is_none() {
            return true;
        }
        self.document
            .as_ref()
            .and_then(|document| document.content.fallback.as_ref())
            .is_none_or(|built| crate::visual_fallback::lock(&self.visual_fallbacks).current(built))
    }

    pub(super) fn cancel_scene_build(&mut self) {
        let device = self.gpu.as_ref()
            .filter(|_| self.shown_maps().wanted(false) == Wanted::Release)
            .map(|(device, _)| device);
        let dropper = self.dropper.as_deref();
        cancel(&mut self.scene_build, &mut |build| {
            retire_graphics(dropper, device, build);
        });
    }

    pub(super) fn follow_shown_maps(&mut self, ctx: &egui::Context, frame: Option<&eframe::Frame>) {
        let shown = self.shown_maps();
        let fallback_current = self.document_fallback_current();
        let dropper = self.dropper.as_deref();
        let hidden_device = self.gpu.as_ref()
            .filter(|_| shown.wanted(false) == Wanted::Release)
            .map(|(device, _)| device);
        let action = reconcile(
            Inputs {
                content: self.document.as_ref().map(|document| &document.content),
                loading_document: self.loading.is_some(),
                fallback_current,
                has_scene_error: self.scene_error.is_some(),
                has_capture: self.capture.is_some(),
                samples: self.graphics.samples,
                shown,
                has_scene: self.scene.is_some(),
            },
            &mut self.scene_build,
            &mut |build| retire_graphics(dropper, hidden_device, build),
            &mut |scene| retire_graphics(dropper, hidden_device, scene),
        );
        match action {
            Action::Idle => {}
            Action::Release => self.release_scene(frame),
            Action::Start => self.build_scene(ctx),
            Action::RefuseCapture => {
                if let Some(error) = self.scene_error.clone() {
                    self.refuse_capture(&error, ctx);
                }
            }
            Action::Install(scene) => {
                self.scene = Some(scene);
                self.scene_part_refusals.clear();
                self.trees_work = TreesWork::Idle;
                self.static_sprites_warmed = false;
                self.scene_error = None;
                self.rendered = None;
                self.uploaded = Uploaded::default();
                self.settled_poses = false;
                self.settled_capture = (false, false);
                if let Some(opened) = self.opened.take()
                    && super::profiling()
                {
                    super::profile_print(format!(
                        "PROFILE open document_and_scene {:.1} ms",
                        opened.elapsed().as_secs_f64() * 1000.0
                    ));
                }
            }
            Action::Fail(error) => {
                self.scene_parts = None;
                let fallback = self.source.as_ref().and_then(|_| {
                    self.document
                        .as_ref()
                        .and_then(|document| document.content.fallback.clone())
                        .filter(|built| {
                            matches!(built.under, crate::visual_fallback::Under::Mods { .. })
                        })
                });
                if let Some(built) = fallback
                    && !crate::visual_fallback::lock(&self.visual_fallbacks)
                        .reduce(vec![crate::visual_fallback::Report {
                            built,
                            refusals: [format!("scene: {error}")].into(),
                            settled: false,
                        }])
                        .is_empty()
                {
                    ctx.request_repaint();
                } else {
                    self.scene_error = Some(error.clone());
                    self.refuse_capture(&error, ctx);
                }
            }
        }
        self.install_scene_part();
    }

    fn release_scene(&mut self, frame: Option<&eframe::Frame>) {
        if let Some(frame) = frame {
            self.free_scene_target(frame);
        }
        let Some(mut scene) = self.scene.take() else {
            return;
        };
        if let Some(document) = &self.document {
            document.content.release_loading();
        }
        crate::perf_log::gpu_times(scene.retire_gpu_frame_times());
        self.scene_parts = None;
        self.trees_work = TreesWork::Idle;
        self.scene_part_refusals.clear();
        self.close_playhead();
        self.forget_overlay_builds();
        self.rendered = None;
        self.uploaded = Uploaded::default();
        self.presented = MapPresented::default();
        self.shown_whole = false;
        self.static_sprites_warmed = false;
        let retired = (scene, std::mem::take(&mut self.faction_highlight));
        retire_graphics(self.dropper.as_deref(), self.gpu.as_ref().map(|(device, _)| device), retired);
    }

    fn build_scene(&mut self, ctx: &egui::Context) {
        let Some(document) = &self.document else {
            return;
        };
        let Some((device, queue)) = self.gpu.clone() else {
            let error = "The native graphics device is unavailable".to_owned();
            self.scene_error = Some(error.clone());
            self.refuse_capture(&error, ctx);
            return;
        };
        let content = Arc::clone(&document.content);
        let graphics = self.graphics;
        let workers = self
            .shared_pool
            .as_ref()
            .map_or_else(Default::default, |pool| pool.workers());
        let keep = Arc::new(AtomicBool::new(true));
        let job_keep = Arc::clone(&keep);
        let stop = content_reader_layers::stop::Stop::default();
        let job_stop = stop.clone();
        let (sender, result) = mpsc::sync_channel(1);
        let (part_sender, parts) = mpsc::channel::<ShownPart>();
        let parts_stop = content_reader_layers::stop::Stop::default();
        let job_parts_stop = parts_stop.clone();
        let whole = self.capture.is_some() || self.options.window_dump;
        let wake = ctx.clone();
        let build = SceneBuild {
            content: Arc::downgrade(&content),
            samples: graphics.samples,
            result,
            keep,
            stop,
            was_hidden: false,
        };
        let spawned = std::thread::Builder::new()
            .name("native map scene".into())
            .stack_size(crate::host::STACK_BYTES)
            .spawn_carried(move || {
                if !job_keep.load(Ordering::Acquire) {
                    return;
                }
                let turn = super::content_load::LANE.turn();
                if !job_stop.requested() {
                    let entered = job_stop.enter();
                    let _stage = viewer_runtime::load_record::stage("load.scene");
                    let shown = std::cell::Cell::new(false);
                    let show_first = |scene: Scene| {
                        let refused = if job_keep.load(Ordering::Acquire) {
                            sender.send(Ok(scene)).err().map(|error| error.0)
                        } else {
                            Some(Ok(scene))
                        };
                        shown.set(refused.is_none());
                        if let Some(refused) = refused {
                            retire_graphics(None, Some(&device), refused);
                        }
                        wake.request_repaint();
                        if shown.get() {
                            viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Refining);
                        }
                        shown.get()
                    };
                    let show = |part: ShownPart| match part_sender.send(part) {
                        Ok(()) => {
                            wake.request_repaint();
                            true
                        }
                        Err(refused) => {
                            retire_graphics(None, Some(&device), refused.0);
                            false
                        }
                    };
                    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if whole {
                            load_scene(&device, &queue, &content, graphics, &workers).map(|scene| {
                                show_first(scene);
                            })
                        } else {
                            load_scene_in_order(&device, &queue, &content, graphics, &workers, (show_first, show), &job_parts_stop)
                        }
                        .map_err(|error| error.to_string())
                    }))
                    .unwrap_or_else(|_| Err("Native map scene creation panicked".into()));
                    drop(entered);
                    if let Err(error) = built
                        && !shown.get()
                        && job_keep.load(Ordering::Acquire)
                    {
                        let _ = sender.send(Err(error));
                    }
                }
                drop(content);
                drop(turn);
                wake.request_repaint();
            });
        match spawned {
            Ok(handle) => {
                self.scene_build = Some(build);
                self.scene_parts = Some(LateParts { parts, stop: parts_stop, handle: Some(handle) });
            }
            Err(error) => {
                let error = error.to_string();
                self.scene_error = Some(error.clone());
                self.refuse_capture(&error, ctx);
            }
        }
    }

    pub(super) fn install_scene_part(&mut self) {
        let (Some(scene), Some(parts)) = (self.scene.as_mut(), self.scene_parts.as_ref()) else {
            return;
        };
        match parts.parts.try_recv() {
            Ok((part, Ok(prepared))) => {
                scene.install(prepared);
                if part == super::Part::Orders {
                    self.uploaded = Uploaded::default();
                }
                if part == super::Part::Trains && !self.shown_whole {
                    scene.show_trains_with_the_rails();
                }
                crate::perf_log::mark("scene_part", serde_json::json!({ "part": part.name() }));
            }
            Ok((part, Err(error))) => {
                scene.refuse(part);
                note_undrawn(&mut self.scene_part_refusals, part.name(), error);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.scene_parts = None;
                let unmade: Vec<_> = scene.pending_parts().collect();
                for part in unmade {
                    scene.refuse(part);
                    note_undrawn(&mut self.scene_part_refusals, part.name(), "the work on it ended early");
                }
            }
        }
    }

    pub(super) fn building_scene(&self) -> bool {
        self.scene_build.is_some()
    }
}
