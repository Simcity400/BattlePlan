use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app_harness::present::{Acquired, SurfaceAction, SurfaceState};
use app_state::app::AppEvent;
use app_state::leaving::Leave;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window as Winit, WindowId};

use crate::shell::{FrameInput, Gpu, Shell, Turn, Window};

pub const FRAME_STACK: usize = 64 << 20;

pub type Build = Box<dyn FnOnce(Gpu, [u32; 2], f32, Arc<dyn Fn() + Send + Sync>) -> Result<Shell, String> + Send>;

#[derive(Default)]
struct Driver {
    actions: std::collections::VecDeque<crate::script::Action>,
    wait: u32,
    shot: Option<std::path::PathBuf>,
}

impl Driver {
    fn before(&mut self, shell: &mut Shell, app: &mut Vec<AppEvent>, events: &mut Vec<egui::Event>) -> Result<(), String> {
        use crate::script::Action;
        while self.wait == 0 {
            let Some(action) = self.actions.pop_front() else { return Ok(()) };
            match action {
                Action::App(event) => app.push(event),
                Action::Input(more) => events.extend(more),
                Action::RetryWidget(index) => {
                    shell.retry_widget(index);
                }
                Action::Frames { count, .. } => self.wait = count,
                Action::Settle | Action::Visible(_) => {}
                Action::DeviceLost => shell.mark_device_lost("the script reported the device lost"),
                Action::Shot(path) => {
                    self.shot = Some(path);
                    self.wait = 1;
                }
                Action::Snapshot(path) => crate::headless::write_snapshot(shell, &path)?,
            }
        }
        Ok(())
    }
}

enum Message {
    Events(Vec<egui::Event>),
    Window(Window),
    Scale(f32),
    Focused(bool),
    Close,
    Redraw,
    Wake,
}

enum Back {
    Platform(egui::PlatformOutput),
    Exit,
}

pub struct Stats {
    pub frames: u64,
    pub frame_cpu_ns: u64,
}

struct Main {
    build: Option<Build>,
    script: Vec<crate::script::Action>,
    title: String,
    size: [u32; 2],
    window: Option<Arc<Winit>>,
    state: Option<egui_winit::State>,
    sender: Option<Sender<Message>>,
    failed: Arc<Mutex<Option<String>>>,
    proxy: EventLoopProxy<Back>,
    frame: Option<std::thread::JoinHandle<()>>,
}

fn window_state(window: &Winit, occluded: bool) -> Window {
    let size = window.inner_size();
    Window { minimised: window.is_minimized().unwrap_or(false), occluded, size: [size.width, size.height] }
}

impl ApplicationHandler<Back> for Main {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Winit::default_attributes().with_title(self.title.clone()).with_inner_size(winit::dpi::PhysicalSize::new(self.size[0], self.size[1]));
        let fail = |failed: &Arc<Mutex<Option<String>>>, why: String| *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                fail(&self.failed, error.to_string());
                return event_loop.exit();
            }
        };
        let instance = viewer::embed::instance();
        let surface = match instance.create_surface(Arc::clone(&window)) {
            Ok(surface) => surface,
            Err(error) => {
                fail(&self.failed, error.to_string());
                return event_loop.exit();
            }
        };
        let (sender, inputs) = mpsc::channel();
        let Some(build) = self.build.take() else { return };
        let build = (build, std::mem::take(&mut self.script));
        let ctx = egui::Context::default();
        self.state = Some(egui_winit::State::new(ctx, egui::ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), window.theme(), None));
        let (drawn, proxy, failed, wake) = (Arc::clone(&window), self.proxy.clone(), Arc::clone(&self.failed), sender.clone());
        let spawned = std::thread::Builder::new().name("battleplan frames".into()).stack_size(FRAME_STACK).spawn(move || {
            if let Err(error) = frames(drawn, instance, surface, inputs, wake, build, &proxy) {
                *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
            }
            let _ = proxy.send_event(Back::Exit);
        });
        match spawned {
            Ok(handle) => self.frame = Some(handle),
            Err(error) => {
                fail(&self.failed, error.to_string());
                return event_loop.exit();
            }
        }
        self.window = Some(window);
        self.sender = Some(sender);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, back: Back) {
        match back {
            Back::Platform(output) => {
                if let (Some(state), Some(window)) = (&mut self.state, &self.window) {
                    state.handle_platform_output(window, output);
                }
            }
            Back::Exit => event_loop.exit(),
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (Some(window), Some(sender)) = (&self.window, &self.sender) else { return };
        let send = |message| drop(sender.send(message));
        match &event {
            WindowEvent::CloseRequested => return send(Message::Close),
            WindowEvent::RedrawRequested => send(Message::Redraw),
            WindowEvent::Resized(_) => send(Message::Window(window_state(window, false))),
            WindowEvent::Occluded(occluded) => send(Message::Window(window_state(window, *occluded))),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => send(Message::Scale(*scale_factor as f32)),
            WindowEvent::Focused(on) => send(Message::Focused(*on)),
            _ => {}
        }
        if let Some(state) = &mut self.state {
            let _ = state.on_window_event(window, &event);
            let events = std::mem::take(&mut state.egui_input_mut().events);
            if !events.is_empty() {
                send(Message::Events(events));
            }
        }
    }
}

fn configure(surface: &wgpu::Surface<'_>, gpu: &Gpu, size: [u32; 2]) -> Result<(), String> {
    let caps = surface.get_capabilities(&gpu.map.adapter);
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | (caps.usages & wgpu::TextureUsages::COPY_SRC);
    let default = surface.get_default_config(&gpu.map.adapter, size[0].max(1), size[1].max(1)).ok_or("The graphics adapter cannot draw in this window.")?;
    surface.configure(gpu.device(), &wgpu::SurfaceConfiguration { usage, format: gpu.format, present_mode: wgpu::PresentMode::AutoVsync, view_formats: vec![], ..default });
    Ok(())
}

fn frames(window: Arc<Winit>, instance: wgpu::Instance, mut surface: wgpu::Surface<'static>, inputs: Receiver<Message>, wake: Sender<Message>, (build, script): (Build, Vec<crate::script::Action>), proxy: &EventLoopProxy<Back>) -> Result<(), String> {
    let mut driver = Driver { actions: script.into(), ..Driver::default() };
    let _ = platform::meter::precise_thread_ns();
    let gpu = Gpu::new(&instance, Some(&surface), None)?;
    let mut state = window_state(&window, false);
    let mut scale = window.scale_factor() as f32;
    let woken = wake.clone();
    let mut shell = build(gpu, state.size, scale, Arc::new(move || drop(woken.send(Message::Wake))))?;
    configure(&surface, shell.gpu(), state.size)?;
    let mut configured = state.size;
    let mut lost = SurfaceState::default();
    let (mut events, mut focused, mut last) = (Vec::new(), true, Instant::now());
    let mut app = Vec::new();
    loop {
        let visible = state.visible();
        let first = if visible { inputs.recv_timeout(Duration::ZERO) } else { inputs.recv_timeout(Duration::from_secs(1)) };
        let mut take = |message: Message, events: &mut Vec<egui::Event>, app: &mut Vec<AppEvent>| match message {
            Message::Events(more) => events.extend(more),
            Message::Window(next) => state = next,
            Message::Scale(next) => scale = next,
            Message::Focused(on) => focused = on,
            Message::Close => app.push(AppEvent::Leave(Leave::Close)),
            Message::Redraw | Message::Wake => {}
        };
        match first {
            Ok(message) => take(message, &mut events, &mut app),
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        for message in inputs.try_iter() {
            take(message, &mut events, &mut app);
        }
        driver.before(&mut shell, &mut app, &mut events)?;
        let now = Instant::now();
        let dt = now.saturating_duration_since(last).as_secs_f64();
        last = now;
        let input = FrameInput { dt, pixels_per_point: scale, events: std::mem::take(&mut events), app: std::mem::take(&mut app), focused };
        if state.visible() && configured != state.size {
            configure(&surface, shell.gpu(), state.size)?;
            configured = state.size;
        }
        let mut action = SurfaceAction::Draw;
        let (turned, output, texture) = shell.turn(input, &state, |gpu| match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) => Some(texture),
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                action = SurfaceAction::DrawThenReconfigure;
                Some(texture)
            }
            other => {
                action = lost.after(Acquired::of(&other));
                let _ = gpu;
                None
            }
        });
        if turned == Turn::Drawn {
            driver.wait = driver.wait.saturating_sub(1);
        }
        if let Some(texture) = texture {
            if let Some(path) = driver.shot.take() {
                crate::headless::read(shell.gpu(), &texture.texture)?.write_png(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            }
            window.pre_present_notify();
            shell.gpu().queue().present(texture);
        }
        match turned {
            Turn::DeviceLost => {
                let gpu = Gpu::new(&instance, None, Some(shell.gpu().format))?;
                shell.replace_gpu(gpu)?;
                surface = instance.create_surface(Arc::clone(&window)).map_err(|error| error.to_string())?;
                configure(&surface, shell.gpu(), state.size)?;
            }
            Turn::Drawn | Turn::Hidden => match action {
                SurfaceAction::Draw | SurfaceAction::Skip => {}
                SurfaceAction::DrawThenReconfigure | SurfaceAction::Reconfigure => configure(&surface, shell.gpu(), state.size)?,
                SurfaceAction::Recreate => {
                    surface = instance.create_surface(Arc::clone(&window)).map_err(|error| error.to_string())?;
                    configure(&surface, shell.gpu(), state.size)?;
                }
                SurfaceAction::End(why) => return Err(format!("The window can’t be drawn any more: {why}")),
            },
        }
        if let Some(platform) = output.platform {
            let _ = proxy.send_event(Back::Platform(platform));
        }
        if output.exit {
            shell.shutdown();
            return Ok(());
        }
    }
}

pub fn run(title: String, size: [u32; 2], build: Build, script: Vec<crate::script::Action>) -> Result<(), String> {
    let event_loop = EventLoop::<Back>::with_user_event().build().map_err(|error| error.to_string())?;
    let failed = Arc::new(Mutex::new(None));
    let mut main = Main { build: Some(build), script, title, size, window: None, state: None, sender: None, failed: Arc::clone(&failed), proxy: event_loop.create_proxy(), frame: None };
    event_loop.run_app(&mut main).map_err(|error| error.to_string())?;
    drop(main.sender.take());
    if let Some(frame) = main.frame.take() {
        let _ = frame.join();
    }
    match failed.lock().unwrap_or_else(PoisonError::into_inner).take() {
        Some(why) => Err(why),
        None => Ok(()),
    }
}
