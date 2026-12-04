use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::{egui, wgpu};
use job_priority::SpawnCarried as _;
use recording::Generation;
use replay_data::{BranchId, Hour};
use viewer_gpu::camera::{Camera, MapSize, Placement};
use viewer_gpu::frame::DayNight;
use viewer_layer_core::layers::{Inputs, Layer, Read, Settling, View};
use viewer_layer_core::playhead_host::at_hour::{HourTables, Moved};
use viewer_layers_political::political::{self, Political};
use viewer_native_gui::lazy_icons::LazyTextures;
use viewer_playback::document::EarlyMap;
use viewer_runtime::retirement::Dropper;
use viewer_world::scene::{Overlay, Request, Scene, SceneInput};

use super::{PRESENTATION_FILTER, Presented, Stamp, hud};

#[derive(Default)]
pub(super) struct EarlyState {
    pending: Option<mpsc::Receiver<EarlyMap>>,
    building: Option<(mpsc::Receiver<Result<EarlyReady, String>>, content_reader_layers::stop::Stop)>,
    ready: Option<EarlyReady>,
}

struct EarlyReady {
    map: EarlyMap,
    scene: Scene,
    tables: HourTables,
    declared: BTreeMap<usize, Read>,
    political: Political,
    generation: Generation,
    branch: BranchId,
    hour: Hour,
}

impl Drop for EarlyState {
    fn drop(&mut self) {
        if let Some((_, stop)) = self.building.take() {
            stop.request();
        }
    }
}

impl EarlyState {
    pub(super) fn expect(&mut self, receiver: mpsc::Receiver<EarlyMap>, dropper: Option<&Dropper>) {
        self.clear(dropper);
        self.pending = Some(receiver);
    }

    pub(super) fn clear(&mut self, dropper: Option<&Dropper>) {
        self.pending = None;
        if let Some((receiver, stop)) = self.building.take() {
            stop.request();
            retire(dropper, receiver);
        }
        if let Some(ready) = self.ready.take() {
            retire(dropper, ready);
        }
    }

    pub(super) fn has_ready(&self) -> bool {
        self.ready.is_some()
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
                                let built = build_early(early, &device, &queue, graphics, &workers, target)
                                    .map_err(|error| error.to_string());
                                let _ = sender.send(built);
                                viewer_runtime::worker_priority::at_least(Some(0), || wake.request_repaint());
                            });
                        if spawned.is_ok() {
                            self.building = Some((result, stop));
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some((receiver, _)) = &self.building {
            match receiver.try_recv() {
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

    #[expect(clippy::too_many_arguments, reason = "paints the progressive terrain-and-borders scene using Viewer's own target, stamp and style handles")]
    pub(super) fn paint(
        &mut self,
        ui: &mut egui::Ui,
        state: &eframe::egui_wgpu::RenderState,
        saved_camera: Option<Placement>,
        sample: Option<playback_clock::Sample>,
        graphics: dashboard_core::protocol::MapGraphics,
        postfx: bool,
        scene_target: &mut Presented,
        placed: &mut Option<Stamp>,
        style: &hud::OverlayStyle,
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
        if let Some(sample) = sample {
            let target_hour = sample.hour();
            if sample.branch != ready.branch && ready.map.on.records(sample.branch, target_hour) {
                let _ = ready.switch_branch(sample.branch, target_hour, &state.device, &state.queue, Some(Instant::now() + Duration::from_millis(8)));
            } else if sample.branch == ready.branch && target_hour != ready.hour && ready.map.on.records(ready.branch, target_hour) {
                let _ = ready.step_to(target_hour, &state.device, &state.queue, Some(Instant::now() + Duration::from_millis(8)));
            }
        }
        let map_size = MapSize::of(&ready.map.map);
        let mut camera = Camera::fit(map_size, ready.map.map_defines, pixels);
        if let Some(saved) = saved_camera {
            camera.center = saved.center;
            camera.height = saved.height;
        }
        let mut day_night = DayNight::at_hour(ready.hour);
        if !graphics.day_night {
            day_night.strength = 0.0;
        }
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
            return false;
        }
        if scene_target.stale(ready.scene.generation()) {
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
            scene_target.generation = ready.scene.generation();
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
        paint_pending_notice(ui, rect, ready.map.pending, style);
        if sample.is_some_and(|sample| sample.playing || sample.hour() != ready.hour) {
            ui.ctx().request_repaint();
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        true
    }
}

impl EarlyReady {
    fn switch_branch(
        &mut self,
        branch: BranchId,
        hour: Hour,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        deadline: Option<Instant>,
    ) -> io::Result<()> {
        let mut tables = viewer_playback::map_open::reading_of(&self.map.on, branch)?.tables();
        tables.declare(&self.declared);
        tables.declare_interest();
        let generation = Generation::new(0);
        let Ok(moved) = tables.advance(hour, &generation, deadline, &mut ()) else {
            return Ok(());
        };
        if !matches!(moved, Moved::Whole { ref behind } if behind.is_empty()) {
            return Ok(());
        }
        self.tables = tables;
        self.generation = generation;
        self.branch = branch;
        self.hour = hour;
        self.political.compose(self.tables.mirrors())?;
        self.political.settle(self.tables.mirrors(), Settling::Whole)?;
        apply_political(&self.political, device, queue, &mut self.scene)
    }

    fn step_to(
        &mut self,
        hour: Hour,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        deadline: Option<Instant>,
    ) -> io::Result<()> {
        let Ok(moved) = self.tables.advance(hour, &self.generation, deadline, &mut ()) else {
            return Ok(());
        };
        match moved {
            Moved::Same => {
                self.hour = hour;
                Ok(())
            }
            Moved::Whole { behind } if behind.is_empty() => {
                self.political.compose(self.tables.mirrors())?;
                self.political.settle(self.tables.mirrors(), Settling::Whole)?;
                self.hour = hour;
                apply_political(&self.political, device, queue, &mut self.scene)
            }
            Moved::Step { step, reset, behind, .. } if behind.is_empty() => {
                if reset.is_empty() {
                    self.political.apply(&step, self.tables.mirrors());
                } else {
                    self.political.compose(self.tables.mirrors())?;
                }
                self.political.settle(self.tables.mirrors(), Settling::Whole)?;
                self.hour = hour;
                apply_political(&self.political, device, queue, &mut self.scene)
            }
            Moved::Whole { .. } | Moved::Step { .. } => Ok(()),
        }
    }
}

fn build_early(
    early: EarlyMap,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    graphics: dashboard_core::protocol::MapGraphics,
    workers: &viewer_runtime::parallel::Workers,
    target: Option<(BranchId, Hour)>,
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
        apply_political(&political, device, queue, &mut scene)?;
        Ok(EarlyReady {
            map: early,
            scene,
            tables,
            declared,
            political,
            generation,
            branch,
            hour,
        })
    })
}

fn apply_political(
    political: &Political,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &mut Scene,
) -> io::Result<()> {
    let (regions, plans) = political.snapshot_for_scene();
    scene.set_political(device, queue, &regions)?;
    if let Some((classes, zone)) = plans {
        scene.set_border_plans(device, &classes, &zone)?;
    }
    Ok(())
}

fn paint_pending_notice(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    pending: &[&str],
    style: &hud::OverlayStyle,
) {
    if pending.is_empty() {
        return;
    }
    let margin = 12.0;
    let max_width = (rect.width() - margin * 2.0).clamp(180.0, 420.0);
    let anchor = egui::pos2(rect.left() + margin, rect.bottom() - margin);
    let text = format!("Loading: {}", pending.join(", "));
    let area = egui::Rect::from_min_size(
        egui::pos2(anchor.x, (anchor.y - 180.0).max(rect.top() + margin)),
        egui::vec2(max_width, 180.0),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            egui::Frame::NONE
                .fill(style.plate)
                .stroke(egui::Stroke::new(1.0, style.border))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_max_width(max_width - 20.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::Spinner::new().size(12.0));
                        ui.label(egui::RichText::new(text).size(style.label_size).color(style.ink));
                    });
                });
        });
    });
}

fn retire<T: Send + 'static>(dropper: Option<&Dropper>, value: T) {
    match dropper {
        Some(dropper) => dropper.drop_later(value),
        None => drop(value),
    }
}
