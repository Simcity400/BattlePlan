use eframe::{egui, wgpu};
use std::{
    ffi::OsString,
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use viewer::embed;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

const MARGIN: wgpu::Color = wgpu::Color { r: 0.11, g: 0.16, b: 0.24, a: 1.0 };
const GAP: u32 = 24;

enum Request {
    Attach(egui::Context),
    Done,
}

enum Input {
    Event(egui::Event),
    Repaint,
    Close,
}

struct Shot {
    path: PathBuf,
    after: Duration,
}

struct Run {
    args: Vec<OsString>,
    shot: Option<Shot>,
    side_camera: Option<[f32; 3]>,
}

fn areas(size: [u32; 2]) -> [embed::Area; 2] {
    let [width, height] = size;
    let main = embed::Area { x: GAP * 2, y: GAP * 2, width: (width * 13 / 20).saturating_sub(GAP * 2), height: height.saturating_sub(GAP * 4) };
    let side_x = main.x + main.width + GAP;
    let side = embed::Area { x: side_x, y: main.y, width: width.saturating_sub(side_x + GAP * 2), height: main.height / 2 };
    [main, side]
}

fn contains(area: embed::Area, at: egui::Pos2, pixels_per_point: f32) -> bool {
    let (x, y) = (at.x * pixels_per_point, at.y * pixels_per_point);
    x >= area.x as f32 && y >= area.y as f32 && x < (area.x + area.width) as f32 && y < (area.y + area.height) as f32
}

fn pointer_at(event: &egui::Event) -> Option<egui::Pos2> {
    match event {
        egui::Event::PointerMoved(at) | egui::Event::PointerButton { pos: at, .. } => Some(*at),
        _ => None,
    }
}

fn save(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, path: &std::path::Path) -> Result<(), String> {
    let (width, height) = (texture.width(), texture.height());
    let row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("demo screenshot"),
        size: u64::from(row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("demo screenshot") });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(height) },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (sent, mapped) = mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| drop(sent.send(result)));
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| error.to_string())?;
    mapped.recv().map_err(|error| error.to_string())?.map_err(|error| error.to_string())?;
    let bgra = matches!(texture.format(), wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for line in buffer.slice(..).get_mapped_range().map_err(|error| error.to_string())?.chunks(row as usize) {
        for texel in line[..(width * 4) as usize].chunks(4) {
            let [b, g, r, a] = [texel[0], texel[1], texel[2], texel[3]];
            pixels.extend_from_slice(&if bgra { [r, g, b, a] } else { [b, g, r, a] });
        }
    }
    let file = std::io::BufWriter::new(std::fs::File::create(path).map_err(|error| error.to_string())?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut writer| writer.write_image_data(&pixels)).map_err(|error| error.to_string())
}

fn render(
    window: Arc<Window>,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    proxy: EventLoopProxy<Request>,
    inputs: mpsc::Receiver<Input>,
    wake: mpsc::Sender<Input>,
    run: Run,
) -> Result<(), String> {
    let Run { args, shot, side_camera } = run;
    let gpu = embed::Gpu::new(&instance, Some(&surface))?;
    let format = gpu.surface_format(&surface)?;
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | (surface.get_capabilities(&gpu.adapter).usages & wgpu::TextureUsages::COPY_SRC);
    let open = |camera: Option<[f32; 3]>| -> Result<embed::Map, String> {
        let mut setup = embed::Setup::parse(args.iter().cloned()).map_err(|error| error.to_string())?;
        if let Some([x, z, height]) = camera {
            setup = setup.camera(x, z, height);
        }
        let wake = wake.clone();
        Ok(embed::Map::open(&gpu, format, setup, move |_| drop(wake.send(Input::Repaint))))
    };
    let mut maps = [open(None)?, open(side_camera)?];
    maps[1].sound(false);
    maps[1].configure(&dashboard_core::protocol::MapOptions { map_mode: Some("terrain".into()), fog: true, ..Default::default() });
    let _ = proxy.send_event(Request::Attach(maps[0].context().clone()));
    let mut configured = None;
    let mut clock = embed::Clock::new(6.0).map_err(|refused| refused.to_string())?;
    let mut ticked = None::<Instant>;
    let (mut focus, mut hovered) = (0, None::<usize>);
    let mut reported = None::<String>;
    let mut playing_since = None::<Instant>;
    loop {
        let mut events = Vec::new();
        match inputs.recv_timeout(Duration::from_millis(16)) {
            Ok(Input::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Input::Event(event)) => events.push(event),
            Ok(Input::Repaint) | Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        for input in inputs.try_iter() {
            match input {
                Input::Close => return Ok(()),
                Input::Event(event) => events.push(event),
                Input::Repaint => {}
            }
        }
        let size = window.inner_size();
        let size = [size.width.max(1), size.height.max(1)];
        let pixels_per_point = window.scale_factor() as f32;
        let placed = areas(size);
        for event in events {
            if let Some(at) = pointer_at(&event) {
                let over = placed.iter().position(|area| contains(*area, at, pixels_per_point));
                if over != hovered {
                    if let Some(left) = hovered {
                        maps[left].input(egui::Event::PointerGone);
                    }
                    hovered = over;
                }
            }
            let target = match &event {
                egui::Event::ModifiersChanged(_) | egui::Event::WindowFocused(_) => {
                    for map in &mut maps {
                        map.input(event.clone());
                    }
                    continue;
                }
                egui::Event::PointerGone => hovered.take(),
                egui::Event::Key { .. } => Some(focus),
                egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. } => hovered,
                _ => None,
            };
            let Some(target) = target else { continue };
            if matches!(event, egui::Event::PointerButton { pressed: true, .. }) {
                focus = target;
            }
            maps[target].input(event);
        }
        if configured != Some(size) {
            let default = surface.get_default_config(&gpu.adapter, size[0], size[1]).ok_or("the adapter cannot draw in this window")?;
            surface.configure(&gpu.device, &wgpu::SurfaceConfiguration {
                usage,
                format,
                present_mode: wgpu::PresentMode::AutoVsync,
                view_formats: vec![],
                ..default
            });
            configured = Some(size);
        }
        let now = Instant::now();
        if let Some(before) = ticked.replace(now) {
            clock.advance(now.saturating_duration_since(before).as_secs_f64());
        }
        let sample = clock.sample();
        for (index, map) in maps.iter_mut().enumerate() {
            let output = map.frame(embed::View { area: placed[index], pixels_per_point, focused: index == focus, sample, scrubbing: false, apart: false, reveal: 0.0, corner: 0.0, text: 1.0 });
            if sample.is_none()
                && index == 0
                && let (Some(head), Some(extent)) = (output.head, output.extent)
            {
                clock.open(head.branch, extent, f64::from(head.hour) + head.fraction).map_err(|refused| refused.to_string())?;
                clock.play();
            }
            if let Some(refused) = output.clock_refused {
                return Err(format!("map {index} refused the clock: {refused}"));
            }
            if let Some(failure) = map.failure()
                && reported.as_ref() != Some(&failure)
            {
                eprintln!("map {index}: {failure}");
                reported = Some(failure);
            }
        }
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("demo frame") });
        let mut buffers = Vec::new();
        for map in &mut maps {
            buffers.extend(map.prepare(&mut encoder, size));
        }
        let texture = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Lost => return Err("The demo window's surface was lost".into()),
            _ => {
                configured = None;
                continue;
            }
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("demo margin"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(MARGIN), store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        for map in &mut maps {
            map.render(&mut encoder, &view);
        }
        gpu.queue.submit(buffers.into_iter().chain([encoder.finish()]));
        if sample.is_some() {
            playing_since.get_or_insert(now);
        }
        if let (Some(shot), Some(since)) = (&shot, playing_since)
            && since.elapsed() >= shot.after
        {
            save(&gpu.device, &gpu.queue, &texture.texture, &shot.path)?;
            println!("Saved {}", shot.path.display());
            gpu.queue.present(texture);
            return Ok(());
        }
        gpu.queue.present(texture);
    }
}

struct Demo {
    proxy: EventLoopProxy<Request>,
    run: Option<Run>,
    window: Option<Arc<Window>>,
    state: Option<egui_winit::State>,
    sender: Option<mpsc::Sender<Input>>,
    failed: Arc<std::sync::Mutex<Option<String>>>,
}

impl ApplicationHandler<Request> for Demo {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes().with_title("BattlePlan embedding demo").with_inner_size(PhysicalSize::new(1600, 900));
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                *self.failed.lock().unwrap_or_else(|error| error.into_inner()) = Some(error.to_string());
                return event_loop.exit();
            }
        };
        let instance = embed::instance();
        let surface = match instance.create_surface(Arc::clone(&window)) {
            Ok(surface) => surface,
            Err(error) => {
                *self.failed.lock().unwrap_or_else(|error| error.into_inner()) = Some(error.to_string());
                return event_loop.exit();
            }
        };
        let (sender, inputs) = mpsc::channel();
        let Some(run) = self.run.take() else { return };
        let (drawn, proxy, failed) = (Arc::clone(&window), self.proxy.clone(), Arc::clone(&self.failed));
        let wake = sender.clone();
        let spawned = std::thread::Builder::new().name("demo frames".into()).stack_size(64 << 20).spawn(move || {
            if let Err(error) = render(drawn, instance, surface, proxy.clone(), inputs, wake, run) {
                *failed.lock().unwrap_or_else(|error| error.into_inner()) = Some(error);
            }
            let _ = proxy.send_event(Request::Done);
        });
        if let Err(error) = spawned {
            *self.failed.lock().unwrap_or_else(|error| error.into_inner()) = Some(error.to_string());
            return event_loop.exit();
        }
        self.window = Some(window);
        self.sender = Some(sender);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, request: Request) {
        match (request, &self.window) {
            (Request::Attach(ctx), Some(window)) => {
                self.state = Some(egui_winit::State::new(ctx, egui::ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), window.theme(), None));
            }
            (Request::Done, _) => event_loop.exit(),
            _ => {}
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (Some(window), Some(sender)) = (&self.window, &self.sender) else { return };
        if matches!(event, WindowEvent::CloseRequested) {
            let _ = sender.send(Input::Close);
            return;
        }
        if let Some(state) = &mut self.state {
            let _ = state.on_window_event(window, &event);
            for event in std::mem::take(&mut state.egui_input_mut().events) {
                let _ = sender.send(Input::Event(event));
            }
        }
    }
}

fn main() -> std::process::ExitCode {
    viewer_chrome::install();
    viewer_tooltip::install();
    shader_pipeline::cache::persist_in(platform::process());
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut shot = None;
    if let Some(at) = args.iter().position(|arg| arg == "--screenshot") {
        let taken: Vec<_> = args.drain(at..(at + 3).min(args.len())).collect();
        let (Some(path), Some(after)) = (taken.get(1), taken.get(2).and_then(|seconds| seconds.to_str()?.parse().ok())) else {
            eprintln!("--screenshot takes a PNG path and a number of seconds");
            return std::process::ExitCode::FAILURE;
        };
        shot = Some(Shot { path: path.into(), after: Duration::from_secs_f64(after) });
    }
    let mut side_camera = None;
    if let Some(at) = args.iter().position(|arg| arg == "--side-camera") {
        let taken: Vec<_> = args.drain(at..(at + 2).min(args.len())).collect();
        let parsed: Option<Vec<f32>> = taken.get(1).and_then(|value| value.to_str()).map(|value| value.split(',').filter_map(|part| part.parse().ok()).collect());
        let Some(&[x, z, height]) = parsed.as_deref() else {
            eprintln!("--side-camera takes x,z,height");
            return std::process::ExitCode::FAILURE;
        };
        side_camera = Some([x, z, height]);
    }
    if args.is_empty() {
        eprintln!("embed_two_views <replay.battleplan> [--game-dir <dir> --user-dir <dir>] [--side-camera x,z,height] [--screenshot <png> <seconds>]");
        return std::process::ExitCode::FAILURE;
    }
    viewer_runtime::parallel::name_shared_pool();
    let event_loop = match EventLoop::<Request>::with_user_event().build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            eprintln!("{error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let failed = Arc::default();
    let mut demo = Demo { proxy: event_loop.create_proxy(), run: Some(Run { args, shot, side_camera }), window: None, state: None, sender: None, failed: Arc::clone(&failed) };
    if let Err(error) = event_loop.run_app(&mut demo) {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    match failed.lock().unwrap_or_else(|error| error.into_inner()).take() {
        Some(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
        None => std::process::ExitCode::SUCCESS,
    }
}
