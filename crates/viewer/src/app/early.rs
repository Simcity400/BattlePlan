use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::time::Duration;

use eframe::{egui, wgpu};
use job_priority::SpawnCarried as _;
use recording::Generation;
use replay_data::{BranchId, Hour};
use viewer_borders::border_pass::ClassPlan;
use viewer_borders::demilitarized::ZonePlan;
use viewer_gpu::camera::{Camera, MapSize, Placement};
use viewer_gpu::frame::DayNight;
use viewer_layer_core::layers::{Inputs, Layer, Read, Settling, View};
use viewer_layer_core::playhead_host::at_hour::{HourTables, Moved};
use viewer_layers_political::political::{self, Political};
use map_display_data::landscape::Regions;
use viewer_native_gui::lazy_icons::LazyTextures;
use viewer_playback::document::EarlyMap;
use viewer_playback::on_reader::OnReader;
use viewer_runtime::retirement::Dropper;
use viewer_world::scene::{Overlay, Request, Scene, SceneInput};

use super::{Drawer, PRESENTATION_FILTER, Presented, Stamp};

struct EarlyBuild {
    receiver: mpsc::Receiver<Result<EarlyReady, String>>,
    stop: content_reader_layers::stop::Stop,
    handle: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
pub(super) struct EarlyState {
    pending: Option<mpsc::Receiver<EarlyMap>>,
    building: Option<EarlyBuild>,
    ready: Option<EarlyReady>,
}

struct StepRequest {
    target: Option<(BranchId, Hour)>,
    stop: bool,
}

struct EarlyStep {
    branch: BranchId,
    hour: Hour,
    regions: Arc<Regions>,
    plans: Option<(ClassPlan, ZonePlan)>,
    _warmed_borders: Vec<Arc<wgpu::Buffer>>,
}

struct EarlyStepper {
    req: Arc<(Mutex<StepRequest>, Condvar)>,
    latest: Arc<Mutex<Option<EarlyStep>>>,
}

impl Drop for EarlyStepper {
    fn drop(&mut self) {
        let mut req = self.req.0.lock().unwrap_or_else(PoisonError::into_inner);
        req.stop = true;
        self.req.1.notify_one();
    }
}

struct PendingEarlyBorders {
    branch: BranchId,
    hour: Hour,
    plans: Option<(ClassPlan, ZonePlan)>,
    _warmed_borders: Vec<Arc<wgpu::Buffer>>,
}

struct EarlyReady {
    map: EarlyMap,
    scene: Scene,
    stepper: EarlyStepper,
    requested: (BranchId, Hour),
    branch: BranchId,
    hour: Hour,
    gpu_time_seq: u64,
    political_released: bool,
    pending_borders: Option<PendingEarlyBorders>,
    last_rendered: Option<(BranchId, Hour, [u32; 2], Camera, bool, bool, u64)>,
}

impl Drop for EarlyState {
    fn drop(&mut self) {
        if let Some(build) = self.building.take() {
            build.stop.request();
        }
    }
}

impl EarlyState {
    pub(super) fn expect(&mut self, receiver: mpsc::Receiver<EarlyMap>, dropper: Option<&Dropper>) {
        self.clear(dropper);
        self.pending = Some(receiver);
    }

    pub(super) fn request_stop(&self) {
        if let Some(build) = &self.building {
            build.stop.request();
        }
    }

    pub(super) fn shutdown(&mut self) {
        self.pending = None;
        if let Some(mut build) = self.building.take() {
            build.stop.request();
            drop(build.receiver);
            if let Some(handle) = build.handle.take() {
                let _ = handle.join();
            }
        }
        self.ready = None;
    }

    pub(super) fn clear(&mut self, dropper: Option<&Dropper>) {
        self.pending = None;
        if let Some(build) = self.building.take() {
            build.stop.request();
            retire(dropper, build.receiver);
        }
        if let Some(mut ready) = self.ready.take() {
            ready.scene.release_political();
            retire(dropper, ready);
        }
    }

    pub(super) fn has_ready(&self) -> bool {
        self.ready.is_some()
    }

    pub(super) fn release_political(&mut self) {
        if let Some(ready) = self.ready.as_mut()
            && !ready.political_released
        {
            ready.scene.release_political();
            ready.political_released = true;
            ready.last_rendered = None;
        }
    }

    pub(super) fn flush_pending_submit(&mut self) {
        if let Some(ready) = self.ready.as_mut() {
            ready.scene.flush_pending_submit();
        }
    }

    pub(super) fn take_gpu_frame_ms(&mut self, device: &wgpu::Device) -> Option<f64> {
        let ready = self.ready.as_mut()?;
        ready.scene.gpu_frame_times(device).into_iter().filter_map(|(_, r)| r.ok()).next_back()
    }

    pub(super) fn poll(
        &mut self,
        ctx: &egui::Context,
        gpu: Option<&(wgpu::Device, wgpu::Queue)>,
        graphics: dashboard_core::protocol::MapGraphics,
        workers: viewer_runtime::parallel::Workers,
        sample: Option<playback_clock::Sample>,
    ) {
        if let Some(receiver) = &self.pending {
            match receiver.try_recv() {
                Ok(early) => {
                    self.pending = None;
                    if let Some((device, queue)) = gpu.cloned() {
                        let stop = content_reader_layers::stop::Stop::default();
                        let job_stop = stop.clone();
                        let (sender, result) = mpsc::sync_channel(1);
                        let wake = ctx.clone();
                        let target = sample.map(|sample| (sample.branch, sample.hour()));
                        let spawned = std::thread::Builder::new()
                            .name("native map early scene".into())
                            .spawn_carried(move || {
                                let _entered = job_stop.enter();
                                let _stage = viewer_runtime::load_record::stage("load.early_scene");
                                let built = build_early(early, &device, &queue, graphics, &workers, target, wake.clone())
                                    .map_err(|error| error.to_string());
                                let _ = sender.send(built);
                                viewer_runtime::worker_priority::at_least(Some(0), || wake.request_repaint());
                            });
                        if let Ok(handle) = spawned {
                            self.building = Some(EarlyBuild { receiver: result, stop, handle: Some(handle) });
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(build) = &self.building {
            match build.receiver.try_recv() {
                Ok(Ok(ready)) => {
                    self.building = None;
                    self.ready = Some(ready);
                }
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.building = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "paints the progressive terrain-and-borders scene using Viewer's own target and stamp handles")]
    pub(super) fn paint(
        &mut self,
        ui: &mut egui::Ui,
        state: &eframe::egui_wgpu::RenderState,
        saved_camera: Option<Placement>,
        sample: Option<playback_clock::Sample>,
        graphics: dashboard_core::protocol::MapGraphics,
        postfx: bool,
        deferred_submit: bool,
        defer_step: bool,
        scene_target: &mut Presented,
        placed: &mut Option<Stamp>,
    ) -> bool {
        let Some(ready) = self.ready.as_mut() else {
            return false;
        };
        let rect = ui.available_rect_before_wrap();
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return false;
        }
        let ppp = ui.ctx().pixels_per_point();
        let pixels = [
            (rect.width() * ppp).round().max(1.0) as u32,
            (rect.height() * ppp).round().max(1.0) as u32,
        ];
        let playing = sample.is_some_and(|sample| sample.playing);
        let has_bound_texture = scene_target.texture.is_some()
            && !scene_target.stale(Drawer::Early, ready.scene.generation());
        let mut hold_render_for_phase2 = false;
        if defer_step && has_bound_texture {
            hold_render_for_phase2 = true;
        } else if let Some(pending) = ready.pending_borders.take() {
            if let Some((classes, zone)) = pending.plans.as_ref() {
                let _ = ready.scene.set_border_plans(&state.device, classes, zone);
            }
            ready.branch = pending.branch;
            ready.hour = pending.hour;
            ready.last_rendered = None;
        } else if let Some(step) = ready.stepper.latest.lock().unwrap_or_else(PoisonError::into_inner).take() {
            if playing && has_bound_texture && step.plans.is_some() {
                let _ = ready.scene.set_political(&state.device, &state.queue, &step.regions);
                ready.pending_borders = Some(PendingEarlyBorders {
                    branch: step.branch,
                    hour: step.hour,
                    plans: step.plans,
                    _warmed_borders: step._warmed_borders,
                });
                hold_render_for_phase2 = true;
            } else {
                let _ = apply_snapshot(&step.regions, step.plans.as_ref(), &state.device, &state.queue, &mut ready.scene);
                ready.branch = step.branch;
                ready.hour = step.hour;
                ready.last_rendered = None;
            }
        }
        if let Some(sample) = sample {
            let target = (sample.branch, sample.hour());
            if target != ready.requested && ready.map.on.records(target.0, target.1) {
                ready.requested = target;
                let mut req = ready.stepper.req.0.lock().unwrap_or_else(PoisonError::into_inner);
                req.target = Some(target);
                ready.stepper.req.1.notify_one();
            }
        }
        let time_gpu = viewer_gpu::gpu_frame_time::requested();
        let map_size = MapSize::of(&ready.map.map);
        let mut camera = Camera::opening(map_size, ready.map.map_defines, pixels, None);
        if let Some(saved) = saved_camera {
            camera.center = saved.center;
            camera.height = saved.height;
        }
        let render_key = (
            ready.branch,
            ready.hour,
            pixels,
            camera,
            graphics.day_night,
            postfx,
            ready.scene.generation(),
        );
        let reuse = hold_render_for_phase2
            || (ready.last_rendered == Some(render_key)
                && scene_target.texture.is_some()
                && !scene_target.stale(Drawer::Early, ready.scene.generation()));
        if !reuse {
            if time_gpu {
                ready.gpu_time_seq = ready.gpu_time_seq.wrapping_add(1);
                ready.scene.time_frame(ready.gpu_time_seq);
            }
            let mut day_night = DayNight::at_hour(ready.hour);
            if !graphics.day_night {
                day_night.strength = 0.0;
            }
            ready.scene.set_deferred_submit(deferred_submit);
            let rendered = engine_executable::executable_tables::scope(ready.map.tables, || {
                ready.scene.render(
                    &state.device,
                    &state.queue,
                    Request {
                        size: pixels,
                        camera,
                        day_night,
                        animation_time: 0.0,
                        map_time: 0.0,
                        transition_time: None,
                        postfx,
                        no_water: false,
                        no_shadows: false,
                        overlay: Overlay::default(),
                        no_trees: true,
                    },
                )
            });
            if rendered.is_err() {
                ready.last_rendered = None;
                return false;
            }
            ready.last_rendered = Some((
                ready.branch,
                ready.hour,
                pixels,
                camera,
                graphics.day_night,
                postfx,
                ready.scene.generation(),
            ));
        }
        if scene_target.stale(Drawer::Early, ready.scene.generation()) {
            let Some(view) = ready.scene.view() else {
                return false;
            };
            if let Some(host) = crate::renderer_host::local(state) {
                let target = crate::renderer_host::Target {
                    view: view.clone(),
                    filter: PRESENTATION_FILTER,
                };
                if let Some(texture) = scene_target.texture {
                    host.rebind(texture, target);
                } else {
                    scene_target.texture = Some(host.register(target));
                }
            } else {
                let mut egui_renderer = state.renderer.write();
                if let Some(texture) = scene_target.texture {
                    egui_renderer.update_egui_texture_from_wgpu_texture(
                        &state.device,
                        view,
                        PRESENTATION_FILTER,
                        texture,
                    );
                } else {
                    scene_target.texture = Some(egui_renderer.register_native_texture(
                        &state.device,
                        view,
                        PRESENTATION_FILTER,
                    ));
                }
            }
            scene_target.bound = Some((Drawer::Early, ready.scene.generation()));
        }
        let Some(texture) = scene_target.texture else {
            return false;
        };
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter().image(texture, rect, uv, egui::Color32::WHITE);
        let stamp = Stamp {
            branch: ready.branch,
            hour: ready.hour,
            generation: sample.map(|sample| sample.generation),
        };
        scene_target.stamp = Some(stamp);
        *placed = Some(stamp);
        if ready.pending_borders.is_some() || sample.is_some_and(|sample| sample.playing || sample.hour() != ready.hour) {
            ui.ctx().request_repaint();
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        true
    }
}

struct StepWorker {
    on: Arc<OnReader>,
    device: wgpu::Device,
    tables: HourTables,
    declared: BTreeMap<usize, Read>,
    political: Political,
    generation: Generation,
    branch: BranchId,
    hour: Hour,
    prev_classes: Option<ClassPlan>,
}

impl StepWorker {
    fn advance(&mut self, branch: BranchId, hour: Hour) -> io::Result<Option<EarlyStep>> {
        if branch != self.branch {
            let mut tables = viewer_playback::map_open::reading_of(&self.on, branch)?.tables();
            tables.declare(&self.declared);
            tables.declare_interest();
            let generation = Generation::new(0);
            let Ok(moved) = tables.advance(hour, &generation, None, &mut ()) else {
                return Ok(None);
            };
            if !matches!(moved, Moved::Whole { ref behind } if behind.is_empty()) {
                return Ok(None);
            }
            self.tables = tables;
            self.generation = generation;
            self.branch = branch;
            self.hour = hour;
            self.political.compose(self.tables.mirrors())?;
            self.political.settle(self.tables.mirrors(), Settling::Whole)?;
            return Ok(Some(self.snapshot()));
        }
        if hour == self.hour {
            return Ok(None);
        }
        let Ok(moved) = self.tables.advance(hour, &self.generation, None, &mut ()) else {
            return Ok(None);
        };
        match moved {
            Moved::Same => {
                self.hour = hour;
                Ok(None)
            }
            Moved::Whole { behind } if behind.is_empty() => {
                self.political.compose(self.tables.mirrors())?;
                self.political.settle(self.tables.mirrors(), Settling::Whole)?;
                self.hour = hour;
                Ok(Some(self.snapshot()))
            }
            Moved::Step { step, reset, behind, .. } if behind.is_empty() => {
                if reset.is_empty() {
                    self.political.apply(&step, self.tables.mirrors());
                } else {
                    self.political.compose(self.tables.mirrors())?;
                }
                self.political.settle(self.tables.mirrors(), Settling::Whole)?;
                self.hour = hour;
                Ok(Some(self.snapshot()))
            }
            Moved::Whole { .. } | Moved::Step { .. } => Ok(None),
        }
    }

    fn snapshot(&mut self) -> EarlyStep {
        let (regions, mut plans) = self.political.snapshot_for_scene();
        let mut warmed_borders = Vec::new();
        if let Some((classes, _)) = plans.as_mut() {
            if let Some(prev) = &self.prev_classes {
                classes.share(prev);
            }
            if let Ok(buffers) = viewer_borders::border_pass::warm_plan(&self.device, classes) {
                warmed_borders = buffers;
            }
            self.prev_classes = Some(classes.clone());
        }
        EarlyStep {
            branch: self.branch,
            hour: self.hour,
            regions,
            plans,
            _warmed_borders: warmed_borders,
        }
    }
}

fn spawn_stepper(mut worker: StepWorker, wake: egui::Context) -> EarlyStepper {
    let req = Arc::new((Mutex::new(StepRequest { target: None, stop: false }), Condvar::new()));
    let latest = Arc::new(Mutex::new(None));
    let worker_req = Arc::clone(&req);
    let worker_latest = Arc::clone(&latest);
    let _ = std::thread::Builder::new()
        .name("native map early step".into())
        .spawn_carried(move || {
            loop {
                let target = {
                    let mut guard = worker_req.0.lock().unwrap_or_else(PoisonError::into_inner);
                    while !guard.stop && guard.target.is_none() {
                        guard = worker_req.1.wait(guard).unwrap_or_else(PoisonError::into_inner);
                    }
                    if guard.stop {
                        return;
                    }
                    guard.target.take()
                };
                if let Some((branch, hour)) = target
                    && let Ok(Some(step)) = worker.advance(branch, hour)
                {
                    *worker_latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(step);
                    viewer_runtime::worker_priority::at_least(Some(0), || wake.request_repaint());
                }
            }
        });
    EarlyStepper { req, latest }
}

fn build_early(
    early: EarlyMap,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    graphics: dashboard_core::protocol::MapGraphics,
    workers: &viewer_runtime::parallel::Workers,
    target: Option<(BranchId, Hour)>,
    wake: egui::Context,
) -> io::Result<EarlyReady> {
    content_reader_layers::stop::check()?;
    engine_executable::executable_tables::scope(early.tables, || {
        let textures = early.scene_textures.warm(device, queue, &early.assets)?;
        content_reader_layers::stop::check()?;
        let lazy = LazyTextures::new();
        let mut scene = Scene::with_textures(device, queue, textures, &early.assets, &lazy, graphics, workers)?;
        content_reader_layers::stop::check()?;
        scene.apply(
            device,
            queue,
            SceneInput::SetBorders {
                assets: &early.border_assets,
                meshes: &early.border_meshes,
                straits: &early.straits,
            },
        )?;
        content_reader_layers::stop::check()?;
        scene.apply(
            device,
            queue,
            SceneInput::WarmPolitical {
                map: &early.map,
                strategic_regions: &early.strategic_regions,
                field: &early.map_defines.gradient_field,
                cache: &early.political_gpu,
            },
        )?;
        content_reader_layers::stop::check()?;
        scene.apply(device, queue, SceneInput::WarmPipelines)?;
        content_reader_layers::stop::check()?;
        let (branch, hour) = target
            .filter(|&(branch, hour)| early.on.records(branch, hour))
            .unwrap_or((early.branch, early.hour));
        let content = Arc::new(political::Content::new(
            Arc::clone(&early.map),
            Arc::clone(&early.border_meshes),
        ));
        let mut political = Political::new(content);
        let kinds: Vec<Vec<replay_columnar::state::Kind>> = replay_data::rows::TableId::ALL
            .iter()
            .map(|table| replay_recording::column_kind::columns(table.schema()).unwrap_or_default())
            .collect();
        let mut inputs = Inputs::new(&kinds, political.name());
        political.inputs(&View::default(), &mut inputs)?;
        let declared = inputs.into_tables();
        let mut tables = viewer_playback::map_open::reading_of(&early.on, branch)?.tables();
        tables.declare(&declared);
        tables.declare_interest();
        let generation = Generation::new(0);
        tables
            .read(hour, &generation, None)
            .map_err(|unread| io::Error::other(format!("early political read failed: {unread:?}")))?;
        political.compose(tables.mirrors())?;
        political.settle(tables.mirrors(), Settling::Whole)?;
        let (regions, plans) = political.snapshot_for_scene();
        let prev_classes = plans.as_ref().map(|(classes, _)| classes.clone());
        apply_snapshot(&regions, plans.as_ref(), device, queue, &mut scene)?;
        content_reader_layers::stop::check()?;
        let warm_camera = Camera::opening(MapSize::of(&early.map), early.map_defines, [64, 64], None);
        let mut warm_day_night = DayNight::at_hour(hour);
        if !graphics.day_night {
            warm_day_night.strength = 0.0;
        }
        let _ = scene.render(
            device,
            queue,
            Request {
                size: [64, 64],
                camera: warm_camera,
                day_night: warm_day_night,
                animation_time: 0.0,
                map_time: 0.0,
                transition_time: None,
                postfx: true,
                no_water: false,
                no_shadows: false,
                overlay: Overlay::default(),
                no_trees: true,
            },
        );
        let stepper = spawn_stepper(
            StepWorker {
                on: Arc::clone(&early.on),
                device: device.clone(),
                tables,
                declared,
                political,
                generation,
                branch,
                hour,
                prev_classes,
            },
            wake,
        );
        Ok(EarlyReady {
            map: early,
            scene,
            stepper,
            requested: (branch, hour),
            branch,
            hour,
            gpu_time_seq: 0,
            political_released: false,
            pending_borders: None,
            last_rendered: None,
        })
    })
}

fn apply_snapshot(
    regions: &Arc<Regions>,
    plans: Option<&(ClassPlan, ZonePlan)>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &mut Scene,
) -> io::Result<()> {
    scene.set_political(device, queue, regions)?;
    if let Some((classes, zone)) = plans {
        scene.set_border_plans(device, classes, zone)?;
    }
    Ok(())
}

fn retire<T: Send + 'static>(dropper: Option<&Dropper>, value: T) {
    match dropper {
        Some(dropper) => dropper.drop_later(value),
        None => drop(value),
    }
}
