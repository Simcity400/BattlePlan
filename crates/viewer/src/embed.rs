use crate::{Config, Options, app, render, renderer_host};
use eframe::{egui, egui_wgpu, wgpu};
use shader_pipeline::gpu::stats::CountedPasses as _;
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub use viewer_playback::{on_reader, reader_frames};

pub const BATTLE_WAITS: &str = "The battle window waits for the campaign’s map to finish loading.";

pub fn game_map_scale(user: &Path, game: Option<&Path>) -> (f32, Option<String>) {
    let display = game
        .ok_or_else(|| std::io::Error::other(dashboard_core::map_settings::NO_GAME_FOLDER))
        .and_then(|game| engine_executable::executable_tables::or_installed(game, || content_reader_settings::settings::read_display(user)))
        .map_err(|error| error.to_string());
    let monitors = content_reader_settings::settings::desktops().map_err(|error| error.to_string());
    viewer_gpu::ui_scale::Setting::MatchGame.resolve(display.as_ref().map_err(String::as_str), monitors.as_deref().map_err(String::as_str))
}

pub fn map_target_bytes(size: [u32; 2], full_resolution: bool, samples: u32) -> u64 {
    viewer_world::scene::target_bytes(size, full_resolution, samples)
}

pub fn instance() -> wgpu::Instance {
    shader_pipeline::gpu::instance()
}

pub fn drop_device(device: &wgpu::Device) {
    viewer_runtime::device_shared::drop_device(device);
    shader_pipeline::gpu::drop_device(device);
    viewer_borders::border_pass::drop_device(device);
}

#[derive(Clone)]
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub adapters: Vec<wgpu::Adapter>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    pub fn new(instance: &wgpu::Instance, compatible: Option<&wgpu::Surface<'_>>) -> Result<Self, String> {
        let egui_wgpu::WgpuSetup::CreateNew(setup) = render::configuration().wgpu_setup else {
            return Err("The map’s device setup isn’t its own".into());
        };
        let lifecycle = shader_pipeline::gpu::device_lifecycle();
        let adapters = dashboard_base::stamps::span("gpu: enumerate adapters", || {
            pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
        });
        let adapter = dashboard_base::stamps::span("gpu: select adapter", || match &setup.native_adapter_selector {
            Some(select) => select(&adapters, compatible),
            None => Err("The map names no adapter choice".to_owned()),
        })?;
        drop(adapters);
        let descriptor = dashboard_base::stamps::span("gpu: device descriptor", || (setup.device_descriptor)(&adapter));
        let (device, queue) = dashboard_base::stamps::span("gpu: request device", || {
            pollster::block_on(adapter.request_device(&descriptor))
        })
        .map_err(|error| format!("Couldn’t use the graphics device: {error}"))?;
        drop(lifecycle);
        let adapters = vec![adapter.clone()];
        Ok(Self { instance: instance.clone(), adapter, adapters, device, queue })
    }

    pub fn open_with<F>(make_surface: F) -> Result<(Self, Option<wgpu::Surface<'static>>), String>
    where
        F: FnMut(&wgpu::Instance) -> Result<Option<wgpu::Surface<'static>>, String>,
    {
        Self::open_inner(make_surface, true)
    }

    pub fn open_recycled() -> Result<Self, String> {
        let (gpu, _) = Self::open_inner(|_| Ok(None), false)?;
        Ok(gpu)
    }

    fn open_inner<F>(mut make_surface: F, share: bool) -> Result<(Self, Option<wgpu::Surface<'static>>), String>
    where
        F: FnMut(&wgpu::Instance) -> Result<Option<wgpu::Surface<'static>>, String>,
    {
        let egui_wgpu::WgpuSetup::CreateNew(setup) = render::configuration().wgpu_setup else {
            return Err("The map’s device setup isn’t its own".into());
        };
        let select = setup.native_adapter_selector.as_ref().ok_or_else(|| "The map names no adapter choice".to_owned())?;
        if !cfg!(windows) || shader_pipeline::gpu::backend_overridden() {
            let instance = dashboard_base::stamps::span("gpu: instance", || {
                if share {
                    instance()
                } else {
                    shader_pipeline::gpu::instance_for(wgpu::Backends::all())
                }
            });
            let surface = make_surface(&instance)?;
            let gpu = Self::new(&instance, surface.as_ref())?;
            return Ok((gpu, surface));
        }

        let probe = |backends: wgpu::Backends, make_surface: &mut F| -> Result<(wgpu::Instance, Option<wgpu::Surface<'static>>, wgpu::Adapter), String> {
            let instance = dashboard_base::stamps::span("gpu: instance", || shader_pipeline::gpu::instance_for(backends));
            let surface = make_surface(&instance)?;
            let adapters = dashboard_base::stamps::span("gpu: enumerate adapters", || {
                pollster::block_on(instance.enumerate_adapters(backends))
            });
            let adapter = dashboard_base::stamps::span("gpu: select adapter", || select(&adapters, surface.as_ref()))?;
            drop(adapters);
            Ok((instance, surface, adapter))
        };

        let lifecycle = shader_pipeline::gpu::device_lifecycle();
        let (instance, surface, adapter) = shader_pipeline::gpu::vulkan_then_dx12(
            |backends| probe(backends, &mut make_surface),
            |found| found.2.get_info().device_type == wgpu::DeviceType::Cpu,
        )?;
        let descriptor = dashboard_base::stamps::span("gpu: device descriptor", || (setup.device_descriptor)(&adapter));
        let (device, queue) = dashboard_base::stamps::span("gpu: request device", || {
            pollster::block_on(adapter.request_device(&descriptor))
        })
        .map_err(|error| format!("Couldn’t use the graphics device: {error}"))?;
        drop(lifecycle);
        if share {
            shader_pipeline::gpu::share_instance(instance.clone());
        }
        let adapters = vec![adapter.clone()];
        Ok((Self { instance, adapter, adapters, device, queue }, surface))
    }

    pub fn surface_format(&self, surface: &wgpu::Surface<'_>) -> Result<wgpu::TextureFormat, String> {
        egui_wgpu::preferred_framebuffer_format(&surface.get_capabilities(&self.adapter).formats)
            .map_err(|error| format!("Couldn’t draw in the window: {error}"))
    }

    pub(crate) fn render_state(&self, target_format: wgpu::TextureFormat) -> egui_wgpu::RenderState {
        let renderer = egui_wgpu::Renderer::new(&self.device, target_format, Default::default());
        egui_wgpu::RenderState {
            instance: self.instance.clone(),
            adapter: self.adapter.clone(),
            available_adapters: self.adapters.clone(),
            device: self.device.clone(),
            queue: self.queue.clone(),
            target_format,
            renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
            surface_config: render::configuration().surface,
        }
    }
}

pub struct Setup {
    config: Config,
    options: Options,
    error: Option<String>,
    replay: Option<(Arc<viewer_playback::on_reader::OnReader>, String)>,
    settings: Option<dashboard_core::protocol::ResolvedMapSettings>,
}

impl Setup {
    pub fn open(recording: &Path) -> io::Result<Self> {
        Self::parse([recording.as_os_str().to_owned()].into_iter())
    }

    pub fn parse(args: impl Iterator<Item = OsString>) -> io::Result<Self> {
        let options = Options::parse(args)?;
        if options.compare.is_some() || options.headless_dump || options.window_dump || options.replay.is_none() {
            return Err(io::Error::other("A map view opens one recording, without dump or compare options"));
        }
        Ok(Self::from_parts(Config::default(), options, None))
    }

    pub(crate) fn from_parts(mut config: Config, options: Options, error: Option<String>) -> Self {
        if let Some(path) = &options.game_dir {
            config.game_dir = path.clone();
        }
        if let Some(path) = &options.user_dir {
            config.user_dir = path.clone();
        }
        Self { config, options, error, replay: None, settings: None }
    }

    #[must_use]
    pub fn reading(mut self, on: Arc<viewer_playback::on_reader::OnReader>, revision: String) -> Self {
        self.replay = Some((on, revision));
        self
    }

    #[must_use]
    pub fn settings(mut self, settings: dashboard_core::protocol::ResolvedMapSettings) -> Self {
        self.settings = Some(settings);
        self
    }

    #[must_use]
    pub fn folders(mut self, game: &Path, user: &Path) -> Self {
        self.config.game_dir = game.to_path_buf();
        self.config.user_dir = user.to_path_buf();
        self
    }

    #[must_use]
    pub fn camera(mut self, x: f32, z: f32, height: f32) -> Self {
        self.options.camera = Some(viewer_gpu::camera::Placement {
            center: [x, z],
            height,
            pose: viewer_gpu::camera::Pose::Map,
        });
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    fn points(self, pixels_per_point: f32) -> egui::Rect {
        egui::Rect::from_min_size(
            egui::pos2(self.x as f32, self.y as f32) / pixels_per_point,
            egui::vec2(self.width as f32, self.height as f32) / pixels_per_point,
        )
    }
}

pub use playback_clock::{Clock, Extent, Sample};

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub area: Area,
    pub pixels_per_point: f32,
    pub focused: bool,
    pub sample: Option<Sample>,
    pub scrubbing: bool,
    pub apart: bool,
    pub reveal: f32,
    pub corner: f32,
    pub text: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub branch: u64,
    pub hour: i32,
    pub fraction: f64,
    pub playing: bool,
}

pub use crate::app::picker::ViewEvent as Change;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub branch: u64,
    pub hour: i32,
    pub stale: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f32,
    pub z: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Camera {
    pub mode: dashboard_core::protocol::CameraMode,
    pub overlays: bool,
}

#[derive(Default)]
pub struct Output {
    pub head: Option<Head>,
    pub extent: Option<Extent>,
    pub shown: Option<Shown>,
    pub loading: Option<Vec<&'static str>>,
    pub pane_cut: Option<String>,
    pub clock_refused: Option<String>,
    pub layers_refused: Option<String>,
    pub changes: Vec<Change>,
    pub camera: Camera,
    pub place: Option<Place>,
    pub projection_scale: Option<f32>,
    pub captured: bool,
    pub aircraft: Option<dashboard_core::protocol::FlyAircraftStatus>,
    pub repaint: Option<Duration>,
    pub grab: Option<bool>,
    pub close: bool,
    pub escape_kept: bool,
    pub focus_ring: Option<egui::Rect>,
    pub platform: egui::PlatformOutput,
}

struct Painting {
    primitives: Vec<egui::ClippedPrimitive>,
    pixels_per_point: f32,
    screen: Option<egui_wgpu::ScreenDescriptor>,
}

struct Held {
    ctx: egui::Context,
    viewer: app::Viewer,
    pending: Option<PathBuf>,
    frame: eframe::Frame,
    state: egui_wgpu::RenderState,
    failure: Arc<Mutex<Option<String>>>,
    started: Instant,
    events: Vec<egui::Event>,
    textures: Deltas,
    painting: Option<Painting>,
    apart: Option<Painting>,
    canvas: Option<egui::Color32>,
    loaded: Loaded,
}

impl Held {
    fn request_picture(&mut self) {
        if let Some(path) = self.pending.take() {
            self.viewer.open(path, &self.ctx, None);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Loaded {
    visual_mods: Vec<content_reader_layers::content::visual::Choice>,
    texture_quality: u8,
    samples: u32,
}

impl Loaded {
    fn of(settings: Option<&dashboard_core::protocol::ResolvedMapSettings>) -> Self {
        let settings = settings.cloned().unwrap_or_default();
        Self {
            visual_mods: settings.visual_mods.unwrap_or_default(),
            texture_quality: settings.graphics.texture_quality,
            samples: settings.graphics.samples,
        }
    }
}

#[derive(Default)]
struct Deltas(egui::TexturesDelta);

impl Drop for Deltas {
    fn drop(&mut self) {
        self.0.clear();
    }
}

pub struct Map(Option<Held>);

impl Drop for Map {
    fn drop(&mut self) {
        if self.0.is_some() {
            (Map(self.0.take()).into_teardown())();
        }
    }
}

impl Map {
    pub fn into_teardown(mut self) -> Box<dyn FnOnce() + Send> {
        let Some(Held { ctx, mut viewer, frame, state, .. }) = self.0.take() else {
            return Box::new(|| {});
        };
        let viewer_teardown = viewer.take_teardown();
        drop((viewer, frame, ctx));
        Box::new(move || {
            let device = state.device.clone();
            let queue = state.queue.clone();
            viewer_teardown();
            {
                let _held = shader_pipeline::gpu::device_lifecycle();
                drop(state);
            }
            viewer_runtime::device_shared::prune();
            shader_pipeline::gpu::prune_caches();
            viewer_borders::border_pass::prune_planned();
            queue.submit(std::iter::empty());
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            drop((queue, device));
        })
    }
    pub fn open(
        gpu: &Gpu,
        target_format: wgpu::TextureFormat,
        setup: Setup,
        wake: impl Fn(Duration) + Send + Sync + 'static,
    ) -> Self {
        let mut map = Self::with_failure(gpu.render_state(target_format), setup, Arc::default(), wake);
        map.drive_privately();
        map
    }

    pub(crate) fn with_failure(
        state: egui_wgpu::RenderState,
        setup: Setup,
        failure: Arc<Mutex<Option<String>>>,
        wake: impl Fn(Duration) + Send + Sync + 'static,
    ) -> Self {
        renderer_host::bind(&state);
        let ctx = context();
        ctx.set_request_repaint_callback(move |info| wake(info.delay));
        let mut frame = eframe::Frame::_new_kittest();
        frame.wgpu_render_state = Some(state.clone());
        let Setup { config, mut options, error, replay, settings } = setup;
        let pending = options.replay.take();
        let loaded = Loaded::of(settings.as_ref());
        let mut viewer = {
            let _generation = content_reader_layers::content::Generation::enter();
            app::Viewer::new_with_video_source(&ctx, Some(&state), config, options, error, Arc::clone(&failure), replay.map(|(replay, revision)| (replay, revision, settings)))
        };
        viewer.embedded = true;
        Self(Some(Held {
            ctx,
            viewer,
            pending,
            frame,
            state,
            failure,
            started: Instant::now(),
            events: Vec::new(),
            textures: Deltas::default(),
            painting: None,
            apart: None,
            canvas: None,
            loaded,
        }))
    }

    pub(crate) fn drive_privately(&mut self) {
        self.held().viewer.drive_privately();
    }

    fn held(&mut self) -> &mut Held {
        self.0.as_mut().expect("held until dropped")
    }

    pub fn context(&self) -> &egui::Context {
        &self.0.as_ref().expect("held until dropped").ctx
    }

    pub fn failure(&self) -> Option<String> {
        let held = self.0.as_ref()?;
        let captured = held.failure.lock().unwrap_or_else(|error| error.into_inner()).clone();
        captured.or_else(|| held.viewer.reported_error().map(str::to_owned))
    }

    pub fn input(&mut self, event: egui::Event) {
        self.held().events.push(event);
    }

    #[must_use]
    pub fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> bool {
        let held = self.held();
        let kept = held.viewer.map_key(key, modifiers);
        if kept {
            held.ctx.request_repaint();
        }
        kept
    }

    pub fn holds_focus(&self) -> bool {
        self.0.as_ref().is_some_and(|held| held.viewer.map_keys.holds())
    }

    pub fn holds_playback_keys(&self) -> bool {
        self.0.as_ref().is_some_and(|held| held.viewer.holds_playback_keys())
    }

    pub fn enter(&mut self, back: bool) {
        let held = self.held();
        held.viewer.map_enter(back);
        held.ctx.request_repaint();
    }

    #[must_use]
    pub fn settings(&mut self, settings: &dashboard_core::protocol::ResolvedMapSettings) -> bool {
        let held = self.held();
        held.viewer.set_embedded_graphics(settings);
        held.ctx.request_repaint();
        held.loaded != Loaded::of(Some(settings))
    }

    pub fn muted(&mut self, muted: bool) {
        let held = self.held();
        if held.viewer.muted != muted {
            held.viewer.muted = muted;
            held.viewer.apply_audio_mix();
        }
    }

    pub fn configure(&mut self, options: &dashboard_core::protocol::MapOptions) {
        let held = self.held();
        held.viewer.configure(options);
        held.ctx.request_repaint();
    }

    pub fn restyle(&mut self, tokens: &scene_style::Tokens, styles: &scene_style::FamilyStyles, reduced: bool) {
        let held = self.held();
        held.viewer.restyle(tokens, styles, reduced);
        held.ctx.request_repaint();
    }

    pub fn keys(&mut self, keys: &crate::keys::Keys) {
        let held = self.held();
        if held.viewer.keys != *keys {
            held.viewer.keys = keys.clone();
            held.ctx.request_repaint();
        }
    }

    pub fn game_buttons(&mut self) -> Option<Result<Vec<(String, String)>, String>> {
        self.held().viewer.game_buttons.clone()
    }

    pub fn game_keybinds(&mut self) -> Option<Result<content_reader_settings::keybinds::Keybinds, String>> {
        self.held().viewer.document.as_ref().map(|document| document.content.game_keybinds.clone())
    }

    pub fn keys_signature(&self) -> (Option<usize>, Option<bool>, usize) {
        let Some(held) = self.0.as_ref() else {
            return (None, None, 0);
        };
        let doc = held.viewer.document.as_ref().map(|document| std::sync::Arc::as_ptr(&document.content) as usize);
        let (buttons_ok, buttons_len) = match &held.viewer.game_buttons {
            None => (None, 0),
            Some(Ok(list)) => (Some(true), list.len()),
            Some(Err(err)) => (Some(false), err.len()),
        };
        (doc, buttons_ok, buttons_len)
    }

    pub fn diagnostics(&mut self, shown: bool) {
        let held = self.held();
        held.viewer.set_diagnostics(shown);
        held.ctx.request_repaint();
    }

    pub fn focus_province(&mut self, province: Option<u32>) {
        let held = self.held();
        held.viewer.focus_province(province);
        held.ctx.request_repaint();
    }

    pub fn focus_battle(&mut self, province: u32, combat: u64, naval: bool) {
        let held = self.held();
        held.viewer.focus_battle(Some(crate::app::find_view::Battle { province, combat, naval }));
        held.ctx.request_repaint();
    }

    pub fn fly_aircraft(&mut self, aircraft: Option<String>) {
        let held = self.held();
        held.viewer.choose_aircraft(aircraft);
        held.ctx.request_repaint();
    }

    pub fn place(&mut self, x: f32, z: f32, height: f32) {
        let held = self.held();
        held.viewer.place_camera(viewer_gpu::camera::Placement { center: [x, z], height, pose: viewer_gpu::camera::Pose::Map });
        held.ctx.request_repaint();
    }

    pub fn follow_provinces(&self) -> Option<Result<video_export::follow::Provinces, String>> {
        self.0.as_ref()?.viewer.follow_provinces()
    }

    pub fn fit_ground(&self, bounds: [f32; 4], viewport: [u32; 2], margin: f32) -> Option<Place> {
        let placed = self.0.as_ref()?.viewer.fit_ground(bounds, viewport, margin)?;
        Some(Place { x: placed.center[0], z: placed.center[1], height: placed.height })
    }

    pub fn reframed(&self, from: Place, frame: [u32; 2], drag: Option<([f32; 2], [f32; 2])>, notches: i32, at: [f32; 2], projection_scale: Option<f32>) -> Option<Place> {
        let placed = self.0.as_ref()?.viewer.reframed(viewer_gpu::camera::Placement::map([from.x, from.z], from.height), frame, drag, notches, at, projection_scale)?;
        Some(Place { x: placed.center[0], z: placed.center[1], height: placed.height })
    }

    pub fn crop_camera(&self, reference: Place, view: [u32; 2], crop: [f32; 4], projection_scale: Option<f32>) -> Option<Place> {
        let [x, y, width, height] = crop;
        let placed = self.0.as_ref()?.viewer.crop_camera(viewer_gpu::camera::Placement::map([reference.x, reference.z], reference.height), view, crate::video_export::CropRect { x, y, width, height }, projection_scale)?;
        Some(Place { x: placed.center[0], z: placed.center[1], height: placed.height })
    }

    pub fn camera_crop(&self, reference: Place, view: [u32; 2], framing: Place, output: [u32; 2], projection_scale: Option<f32>) -> Option<[f32; 4]> {
        let crop = self.0.as_ref()?.viewer.camera_crop(viewer_gpu::camera::Placement::map([reference.x, reference.z], reference.height), view, viewer_gpu::camera::Placement::map([framing.x, framing.z], framing.height), output, projection_scale)?;
        Some([crop.x, crop.y, crop.width, crop.height])
    }

    pub fn camera_limits(&self) -> Option<[f32; 2]> {
        self.0.as_ref()?.viewer.camera_limits()
    }

    pub fn interface_scale(&mut self, scale: Option<f32>) {
        let held = self.held();
        if held.viewer.set_interface_scale(scale) {
            held.ctx.request_repaint();
        }
    }

    pub fn crop(&mut self, viewport: [u32; 2], crop: crate::video_export::CropRect) {
        self.held().viewer.video_crop = (!crop.is_full()).then_some((Some(viewport), crop));
    }

    pub fn camera_mode(&mut self, mode: dashboard_core::protocol::CameraMode, overlays: bool) {
        let held = self.held();
        held.viewer.set_camera_mode(mode, overlays, &held.ctx);
        held.ctx.request_repaint();
    }

    pub fn release_input(&mut self) {
        let held = self.held();
        held.viewer.release_input(&held.ctx);
    }

    pub fn frame(&mut self, view: View) -> Output {
        let time = self.held().started.elapsed().as_secs_f64();
        self.frame_at(view, time)
    }

    pub fn frame_at(&mut self, view: View, time: f64) -> Output {
        let held = self.held();
        held.request_picture();
        let rect = view.area.points(view.pixels_per_point);
        let mut raw = egui::RawInput {
            screen_rect: Some(rect),
            max_texture_side: Some(held.state.device.limits().max_texture_dimension_2d as usize),
            time: Some(time),
            focused: view.focused,
            events: std::mem::take(&mut held.events),
            ..Default::default()
        };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(view.pixels_per_point);
        viewport.inner_rect = Some(rect);
        viewport.focused = Some(view.focused);
        held.viewer.set_scrubbing(view.scrubbing);
        held.viewer.chrome_apart = view.apart;
        held.viewer.host_canvas = held.canvas;
        held.viewer.reveal_seconds = view.reveal;
        held.viewer.corner = view.corner / view.pixels_per_point.max(f32::EPSILON);
        held.viewer.text_scale = viewer_combat::TextScale(view.text);
        if let Some(sample) = view.sample {
            held.viewer.follow_sample(sample);
        }
        let aircraft = held.viewer.poll_fly_aircraft(&held.ctx);
        held.viewer.raw_input_hook(&held.ctx, &mut raw);
        let output = held.viewer.run_turn(&held.ctx, raw, &mut held.frame);
        let playing = held.viewer.playing();
        let head = held.viewer.head().map(|head| Head { branch: head.branch, hour: head.hour, fraction: head.fraction, playing });
        let (camera_mode, overlays) = held.viewer.camera_mode();
        let captured = held.viewer.pointer_grabbed();
        let mut answer = Output {
            head,
            extent: held.viewer.extent(),
            shown: held.viewer.shown().map(|(branch, hour, stale)| Shown { branch, hour, stale }),
            loading: held.viewer.map_loading().then(|| held.viewer.loading_parts()),
            pane_cut: held.viewer.pane_cut().map(str::to_owned),
            clock_refused: held.viewer.clock_refused().map(str::to_owned),
            layers_refused: held.viewer.layers_refused().map(str::to_owned),
            changes: held.viewer.take_changes(),
            camera: Camera { mode: camera_mode, overlays },
            place: held.viewer.placed().filter(|placed| placed.pose == viewer_gpu::camera::Pose::Map).map(|placed| Place { x: placed.center[0], z: placed.center[1], height: placed.height }),
            projection_scale: held.viewer.projection_scale(),
            captured,
            aircraft,
            escape_kept: held.viewer.take_escape_kept(),
            focus_ring: held.viewer.map_keys.ring_rect(),
            platform: output.platform_output,
            ..Output::default()
        };
        if let Some(root) = output.viewport_output.get(&egui::ViewportId::ROOT) {
            for command in &root.commands {
                match command {
                    egui::ViewportCommand::Close => answer.close = true,
                    egui::ViewportCommand::CursorGrab(grab) => answer.grab = Some(*grab != egui::CursorGrab::None),
                    _ => {}
                }
            }
            answer.repaint = (root.repaint_delay < Duration::MAX).then_some(root.repaint_delay);
        }
        let clear = held.canvas.map_or_else(|| held.viewer.clear_color(&held.ctx.style_of(egui::Theme::Dark).visuals), |canvas| canvas.to_normalized_gamma_f32());
        let mut shapes = output.shapes;
        shapes.insert(0, egui::epaint::ClippedShape {
            clip_rect: rect,
            shape: egui::Shape::rect_filled(rect, viewer_runtime::map_frame::top_left(held.viewer.corner), opaque(clear)),
        });
        let mut primitives = held.ctx.tessellate(shapes, output.pixels_per_point);
        within(&mut primitives, rect);
        held.textures.0.append(output.textures_delta);
        held.painting = Some(Painting { primitives, pixels_per_point: output.pixels_per_point, screen: None });
        let apart = held.viewer.take_apart_shapes();
        held.apart = (!apart.is_empty()).then(|| Painting { primitives: held.ctx.tessellate(apart, output.pixels_per_point), pixels_per_point: output.pixels_per_point, screen: None });
        answer
    }

    pub fn prepare(&mut self, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) -> Vec<wgpu::CommandBuffer> {
        let held = self.held();
        held.viewer.flush_pending_submit();
        let state = &held.state;
        let mut renderer = state.renderer.write();
        for (id, deltas) in held.textures.0.set.drain() {
            for delta in deltas {
                renderer.update_texture(&state.device, &state.queue, id, &delta);
            }
        }
        let Some(painting) = &mut held.painting else { return Vec::new() };
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: painting.pixels_per_point };
        let user = renderer.update_buffers(&state.device, &state.queue, encoder, &painting.primitives, &screen);
        painting.screen = Some(screen);
        user
    }

    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        self.render_within(encoder, target, None);
    }

    pub fn canvas(&mut self, colour: egui::Color32) {
        self.held().canvas = Some(colour);
    }

    pub fn set_tile(&mut self, tile: bool) {
        self.held().viewer.set_tile(tile);
    }

    pub fn set_export(&mut self, projection: Option<f32>) {
        self.held().viewer.set_export(projection);
    }

    pub fn apart_bounds(&self) -> Option<egui::Rect> {
        let held = self.0.as_ref()?;
        held.apart.as_ref()?.primitives.iter().map(|primitive| primitive.clip_rect).reduce(egui::Rect::union)
    }

    pub fn prepare_apart(&mut self, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) -> Vec<wgpu::CommandBuffer> {
        let held = self.held();
        let state = &held.state;
        let Some(painting) = &mut held.apart else { return Vec::new() };
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: painting.pixels_per_point };
        let user = state.renderer.write().update_buffers(&state.device, &state.queue, encoder, &painting.primitives, &screen);
        painting.screen = Some(screen);
        user
    }

    pub fn render_apart(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let held = self.held();
        let renderer = held.state.renderer.read();
        let Some(Painting { primitives, screen: Some(screen), .. }) = held.apart.as_ref() else { return };
        let pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("map drawings apart"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }, depth_slice: None })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        renderer.render(&mut pass.forget_lifetime(), primitives, screen);
    }

    pub fn render_within(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, scissor: Option<Area>) {
        let held = self.held();
        let mut renderer = held.state.renderer.write();
        if let Some(Painting { primitives, screen: Some(screen), .. }) = held.painting.as_mut() {
            if let Some(cut) = scissor {
                let ppp = screen.pixels_per_point;
                let points = egui::Rect::from_min_max(egui::pos2(cut.x as f32 / ppp, cut.y as f32 / ppp), egui::pos2((cut.x + cut.width) as f32 / ppp, (cut.y + cut.height) as f32 / ppp));
                within(primitives, points);
            }
            let pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("map view"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.render(&mut pass.forget_lifetime(), primitives, screen);
        }
        for id in held.textures.0.free.drain() {
            renderer.free_texture(&id);
        }
    }

    pub fn battle(&self, battle: crate::battle::Battle, target_format: wgpu::TextureFormat, wake: impl Fn() + Send + Sync + 'static) -> Result<crate::battle::View, String> {
        let held = self.0.as_ref().expect("held until dropped");
        let (content, replay) = held.viewer.battle_source().ok_or(BATTLE_WAITS)?;
        Ok(crate::battle::View::open(content, replay, battle, (held.state.device.clone(), held.state.queue.clone()), target_format, Arc::new(wake)))
    }

    pub fn sea_anchor(&self, province: u32) -> Option<[f32; 2]> {
        let held = self.0.as_ref()?;
        let (content, _) = held.viewer.battle_source()?;
        content.counters.anchor(province, viewer_foundation::unit_rules::STANDSTILL).map(|at| [at[0], at[2]])
    }

    pub fn holds(&self, battle: &crate::battle::View) -> bool {
        self.0.as_ref().and_then(|held| held.viewer.battle_source()).is_some_and(|(content, _)| battle.same_content(&content))
    }

    pub fn sound(&mut self, on: bool) {
        self.held().viewer.audio_focus = on;
    }

    pub fn take_gpu_ms(&mut self) -> Option<f64> {
        let held = self.0.as_mut()?;
        held.viewer.take_gpu_frame_ms(&held.state.device)
    }
}

pub const NO_MAP_IN_FRAME: &str = "The frame places no map";
pub const ANOTHER_LINE: &str = "The map reads another line or revision than the frame's";
pub const LINES_DISAGREE: &str = "The frame and the map's line disagree on what the hour holds";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapShot {
    pub key: video_export::FrameKey,
    pub branch: u64,
    pub hour: i32,
    pub next: Option<i32>,
    pub fraction_bits: u64,
    pub epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shot {
    Picture(MapShot),
    Absent(video_export::readiness::Missing),
}

fn waits(placement: video_export::schedule::frame_plan::PlacementKey, hour: i32, waits: Vec<crate::playhead_host::fixed_turn::ExportWait>) -> Vec<video_export::readiness::Waiting> {
    use crate::playhead_host::fixed_turn::ExportWait;
    use video_export::readiness::{Wait, Waiting};
    waits
        .into_iter()
        .map(|wait| Waiting {
            placement,
            on: match wait {
                ExportWait::Read { hour } => Wait::Answer { hour },
                ExportWait::Layer { name, hour } => Wait::Layer { name: Arc::from(name), hour },
                ExportWait::Overlay { hour } => Wait::Overlay { hour },
                ExportWait::Painted { .. } => Wait::Picture { hour },
            },
        })
        .collect()
}

impl Map {
    pub fn export(&mut self, view: View, frame: &video_export::schedule::frame_plan::PlannedFrame, placement: video_export::schedule::frame_plan::PlacementKey, branch: u64) -> video_export::Readiness<Shot> {
        use crate::playhead_host::fixed_turn::{ExportAsk, Exported};
        use video_export::Readiness;
        use video_export::readiness::{Failed, Missing, Wait, Waiting};
        use video_export::schedule::frame_plan::ParticipantState;
        let refused = |name: &str| Readiness::Failed(vec![Failed { placement: Some(placement), name: name.to_owned() }]);
        let Some(participant) = frame.participant(placement) else { return Readiness::Failed(vec![Failed { placement: None, name: NO_MAP_IN_FRAME.to_owned() }]) };
        let sample = match &participant.state {
            ParticipantState::Absent(absent) => return Readiness::Ready(Shot::Absent(Missing { placement, hour: absent.source_hour, absence: absent.absence })),
            ParticipantState::Ready(sample) => sample,
        };
        let hour = sample.source_hour;
        let picture = || Readiness::Waiting(vec![Waiting { placement, on: Wait::Picture { hour } }]);
        if let Some(failure) = self.failure() {
            self.held().painting = None;
            return refused(&failure);
        }
        let held = self.held();
        held.request_picture();
        held.painting = None;
        match held.viewer.export_line(branch) {
            None => return picture(),
            Some((revision, line)) if revision != participant.revision || line != Some(participant.line) => return refused(ANOTHER_LINE),
            Some(_) => {}
        }
        let fraction = sample.pose_fraction;
        let generation = frame.key.generation;
        held.viewer.follow_sample(Sample { branch, position: f64::from(hour) + fraction, playing: false, hours_per_second: 0.0, generation });
        let prof = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
        let t_export = std::time::Instant::now();
        let next = sample.next_pose_hour.filter(|_| fraction > 0.0);
        let ask = ExportAsk { generation, hour, next, reset: sample.motion.reset_continuity };
        let side = held.viewer.export_side(ask);
        let t_side_ms = t_export.elapsed().as_secs_f64() * 1000.0;
        let mut painted_now = false;
        let mut t_frame_ms = 0.0;
        let stamp = match side {
            None => return picture(),
            Some(Exported::Ready(stamp)) => stamp,
            Some(Exported::Waiting(outstanding))
                if !outstanding.is_empty() && outstanding.iter().all(|item| matches!(item, crate::playhead_host::fixed_turn::ExportWait::Painted { .. })) =>
            {
                let t_f = std::time::Instant::now();
                let held = self.held();
                held.viewer.chrome_hidden = true;
                held.viewer.exported = Some((fraction, sample.motion));
                self.frame_at(View { sample: None, ..view }, frame.virtual_time.elapsed_seconds);
                let held = self.held();
                held.viewer.chrome_hidden = false;
                held.viewer.exported = None;
                t_frame_ms = t_f.elapsed().as_secs_f64() * 1000.0;
                let after_paint = match held.viewer.export_check(ask) {
                    ready @ Some(Exported::Ready(_)) => ready,
                    _ => held.viewer.export_side(ask),
                };
                painted_now = held.viewer.export_painted(branch, hour, generation, fraction);
                match after_paint {
                    None => return picture(),
                    Some(Exported::Ready(stamp)) => stamp,
                    Some(Exported::Waiting(outstanding)) => {
                        if prof {
                            eprintln!("[PROF export-wait] after_paint h={} total={:.1}ms side={:.1}ms frame={:.1}ms wait={:?}", hour, t_export.elapsed().as_secs_f64() * 1000.0, t_side_ms, t_frame_ms, outstanding);
                        }
                        return Readiness::Waiting(waits(placement, hour, outstanding));
                    }
                    Some(Exported::Absent(_)) => return refused(LINES_DISAGREE),
                    Some(Exported::Failed(names)) => return Readiness::Failed(names.into_iter().map(|name| Failed { placement: Some(placement), name }).collect()),
                    Some(Exported::Cancelled) => return Readiness::Cancelled,
                }
            }
            Some(Exported::Waiting(outstanding)) => {
                if prof {
                    eprintln!("[PROF export-wait] first_side h={} side={:.1}ms wait={:?}", hour, t_side_ms, outstanding);
                }
                return Readiness::Waiting(waits(placement, hour, outstanding));
            }
            Some(Exported::Absent(_)) => return refused(LINES_DISAGREE),
            Some(Exported::Failed(names)) => return Readiness::Failed(names.into_iter().map(|name| Failed { placement: Some(placement), name }).collect()),
            Some(Exported::Cancelled) => return Readiness::Cancelled,
        };
        if !painted_now {
            let t_f = std::time::Instant::now();
            let held = self.held();
            held.viewer.chrome_hidden = true;
            held.viewer.exported = Some((fraction, sample.motion));
            self.frame_at(View { sample: None, ..view }, frame.virtual_time.elapsed_seconds);
            let held = self.held();
            held.viewer.chrome_hidden = false;
            held.viewer.exported = None;
            t_frame_ms = t_f.elapsed().as_secs_f64() * 1000.0;
        }
        if prof {
            let total_ms = t_export.elapsed().as_secs_f64() * 1000.0;
            if total_ms >= 5.0 {
                eprintln!("[PROF export-map] h={} total={:.1}ms side={:.1}ms frame={:.1}ms painted_first={}", hour, total_ms, t_side_ms, t_frame_ms, painted_now);
            }
        }
        let held = self.held();
        if !held.viewer.export_painted(branch, hour, generation, fraction) {
            if prof {
                eprintln!("[PROF export-map-not-painted] h={} why={}", hour, held.viewer.export_painted_diag(branch, hour, generation, fraction));
            }
            held.painting = None;
            return picture();
        }
        Readiness::Ready(Shot::Picture(MapShot { key: frame.key, branch, hour, next, fraction_bits: fraction.to_bits(), epoch: stamp.epoch }))
    }
}

fn context() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    ctx
}

fn opaque(clear: [f32; 4]) -> egui::Color32 {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    egui::Color32::from_rgb(byte(clear[0]), byte(clear[1]), byte(clear[2]))
}

fn within(primitives: &mut [egui::ClippedPrimitive], area: egui::Rect) {
    for primitive in primitives {
        primitive.clip_rect = primitive.clip_rect.intersect(area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_map_reloads_for_a_new_sample_count() {
        let mut settings = dashboard_core::protocol::ResolvedMapSettings::default();
        let loaded = Loaded::of(Some(&settings));
        assert_eq!(loaded, Loaded::of(None));
        settings.graphics.shadows = !settings.graphics.shadows;
        assert_eq!(loaded, Loaded::of(Some(&settings)));
        settings.graphics.samples = 1;
        assert_ne!(loaded, Loaded::of(Some(&settings)));
    }

    #[test]
    fn the_host_alone_sets_an_embedded_map_s_scale() {
        let ctx = context();
        let zoom = egui::Event::Key { key: egui::Key::Plus, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        for events in [vec![zoom], Vec::new()] {
            let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |_| {});
            output.textures_delta.clear();
        }
        assert_eq!(ctx.zoom_factor(), 1.0);
    }

    #[test]
    fn a_map_setup_holds_the_folders_it_is_given_and_reads_no_preferences() {
        const CHILD: &str = "BATTLEPLAN_EMBED_SETUP_CHILD";
        let name = "embed::tests::a_map_setup_holds_the_folders_it_is_given_and_reads_no_preferences";
        let Some(root) = std::env::var_os(CHILD).map(std::path::PathBuf::from) else {
            let root = std::env::temp_dir().join(format!("battleplan-embed-setup-{}", std::process::id()));
            std::fs::create_dir_all(&root).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture", "--test-threads=1"])
                .env(CHILD, &root)
                .output()
                .unwrap();
            std::fs::remove_dir_all(&root).unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
            return;
        };
        let folders = platform::enter(platform::Folders::under(&root.join("roaming"), &root.join("local"))).unwrap();
        let saved = Config::path_in(folders).unwrap();
        std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
        std::fs::write(&saved, serde_json::json!({ "game_dir": root.join("saved game"), "user_dir": root.join("saved user") }).to_string()).unwrap();
        let recording = root.join("campaign.battleplan");
        let bare = Setup::open(&recording).unwrap();
        assert_eq!((bare.config, bare.error), (Config::default(), None));
        let (game, user) = (root.join("given game"), root.join("given user"));
        let given = Setup::open(&recording).unwrap().folders(&game, &user);
        assert_eq!((given.config.game_dir, given.config.user_dir, given.error), (game, user, None));
        let parsed = Setup::parse([recording.into_os_string(), "--game-dir".into(), root.join("argued").into_os_string()].into_iter()).unwrap();
        assert_eq!((parsed.config.game_dir, parsed.config.user_dir, parsed.error), (root.join("argued"), std::path::PathBuf::new(), None));
    }

    #[test]
    fn deltas_a_map_holds_between_frame_and_prepare_are_discarded_when_it_is_dropped() {
        let mut output = context().run_ui(egui::RawInput::default(), |_| {});
        let mut held = Deltas::default();
        held.0.append(std::mem::take(&mut output.textures_delta));
        assert!(!held.0.is_empty(), "a first frame uploads the font atlas");
        drop(held);
    }

    #[test]
    fn a_view_paints_nothing_outside_its_area() {
        let area = Area { x: 100, y: 50, width: 300, height: 200 }.points(2.0);
        assert_eq!(area, egui::Rect::from_min_max(egui::pos2(50.0, 25.0), egui::pos2(200.0, 125.0)));
        let primitive = |clip_rect| egui::ClippedPrimitive {
            clip_rect,
            primitive: egui::epaint::Primitive::Mesh(egui::Mesh::default()),
        };
        let mut primitives = [primitive(egui::Rect::EVERYTHING), primitive(egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(60.0, 30.0)))];
        within(&mut primitives, area);
        assert_eq!(primitives[0].clip_rect, area, "a tooltip or window clipped to the screen stays in the view");
        assert_eq!(primitives[1].clip_rect, egui::Rect::from_min_max(egui::pos2(50.0, 25.0), egui::pos2(60.0, 30.0)));
    }
}
