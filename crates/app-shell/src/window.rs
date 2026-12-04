use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app_harness::present::{Acquired, SurfaceAction, SurfaceState};
use app_state::app::AppEvent;
use app_state::leaving::Leave;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{CursorGrabMode, Window as Winit, WindowId};

use crate::shell::{FrameInput, Gpu, Shell, Turn, Window};

pub const FRAME_STACK: usize = 64 << 20;
pub const LONGEST_WAIT: f64 = 1.0;
pub const ZOOM_NOT_DRAWN: &str = "The drawn interface zoom did not reach the setting, so the native click was not sent";
pub const CLICK_LOST: &str = "A native click did not come back to the window";
pub const DRAWS_ALWAYS: &str = "A “draw” step is for the headless driver; a window draws and presents every frame it turns";
pub const MEASURES_HEADLESS: &str = "A measurement step runs only with --headless, where the script paces the frames it times.";
const DELIVERY_FRAMES: u64 = 120;

pub type Build = Box<dyn FnOnce(Gpu, [u32; 2], f32, Arc<dyn Fn() + Send + Sync>) -> Result<Shell, String> + Send>;

#[derive(Default)]
struct Driver {
    proxy: Option<EventLoopProxy<Back>>,
    actions: std::collections::VecDeque<crate::script::Action>,
    wait: f64,
    shot: Option<std::path::PathBuf>,
    pressing: Option<(String, Option<egui::Pos2>, u32)>,
    clicking: Option<(String, Option<egui::Pos2>, u64, u32)>,
    delivering: Option<(String, egui::Pos2, u64)>,
    pointer: egui::Pos2,
    until: Option<(u32, u64, u64)>,
    window: Option<Arc<Winit>>,
    writers: Vec<timeline::Writer<dataset::StateCodec>>,
}

impl Driver {
    fn delivering(&mut self, shell: &Shell, app: &mut Vec<AppEvent>, events: &[egui::Event]) -> Result<bool, String> {
        let Some((label, sent, since)) = &self.delivering else { return Ok(false) };
        let back = events.iter().find_map(|event| match event {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => Some(*pos),
            _ => None,
        });
        if let Some(back) = back {
            crate::script::say(&format!("os-click “{label}”: the release came back at {back:?} points"))?;
            self.delivering = None;
        } else if shell.frames_drawn() > since + DELIVERY_FRAMES {
            return Err(format!("{CLICK_LOST}: os-click “{label}” was posted at {sent:?} physical pixels and no release came back within {DELIVERY_FRAMES} drawn frames."));
        }
        self.wait = f64::MIN_POSITIVE;
        app.push(AppEvent::Tick(0.0));
        Ok(true)
    }

    fn before(&mut self, shell: &mut Shell, app: &mut Vec<AppEvent>, events: &mut Vec<egui::Event>, carried: bool) -> Result<(), String> {
        use crate::script::Action;
        let end = crate::input::turn_end(events);
        if self.delivering(shell, app, &events[..end])? || carried {
            return Ok(());
        }
        while self.wait <= 0.0 {
            let Some(action) = self.actions.pop_front() else { return Ok(()) };
            crate::script::allow(&action, shell.explicit_data())?;
            match action {
                Action::App(event) => app.push(*event),
                Action::DownOn(label) => {
                    let at = shell.pressable(&label, shell.find(&label))?;
                    self.pointer = at;
                    events.extend(crate::script::down(at));
                }
                Action::MoveBy { dx, dy } => {
                    self.pointer += egui::vec2(dx, dy);
                    events.push(egui::Event::PointerMoved(self.pointer));
                }
                Action::UpHere => events.extend(crate::script::up(self.pointer)),
                Action::Press(label) => {
                    let now = shell.find(&label);
                    let tries = match self.pressing.take() {
                        Some((pressed, at, tries)) if pressed == label => {
                            if now.is_some() && now == at || tries >= crate::headless::PRESS_FRAMES {
                                let at = shell.pressable(&label, now)?;
                                events.extend(crate::script::click(at, egui::PointerButton::Primary));
                                continue;
                            }
                            tries + 1
                        }
                        _ => 0,
                    };
                    self.pressing = Some((label.clone(), now, tries));
                    self.actions.push_front(Action::Press(label));
                    self.wait = f64::MIN_POSITIVE;
                    app.push(AppEvent::Tick(0.0));
                }
                Action::A11yClick(label) => {
                    let target_node = shell.find_node_id(&label).ok_or_else(|| format!("Nothing in the accessibility tree is labelled “{label}”."))?;
                    events.push(egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node,
                        data: None,
                    }));
                }
                Action::HoldFiles(held) => shell.hold_files(held),
                Action::HoldPool(held) => shell.hold_pool(held),
                Action::OsClick(label) => {
                    let (drawn, now) = (shell.frames_drawn(), shell.find(&label));
                    let settled = shell.drawn_zoom() == shell.interface_zoom();
                    let tries = match self.clicking.take() {
                        Some((clicked, at, seen, tries)) if clicked == label && drawn > seen => {
                            if settled && (now.is_some() && now == at || tries >= crate::headless::PRESS_FRAMES) {
                                let window = self.window.as_ref().ok_or("os-click needs the window")?;
                                let (point, factor, zoom) = (shell.pressable(&label, now)?, window.scale_factor() as f32, shell.drawn_zoom());
                                let sent = point * (factor * zoom);
                                crate::script::say(&format!("os-click “{label}”: drawn zoom {zoom}, scale factor {factor}, {point:?} points sent as {sent:?} physical pixels"))?;
                                let proxy = self.proxy.as_ref().ok_or("os-click needs the event loop")?;
                                proxy.send_event(Back::Click(sent)).map_err(|error| error.to_string())?;
                                self.delivering = Some((label, sent, drawn));
                                self.wait = f64::MIN_POSITIVE;
                                app.push(AppEvent::Tick(0.0));
                                return Ok(());
                            }
                            if !settled && tries >= crate::headless::PRESS_FRAMES {
                                return Err(format!("{ZOOM_NOT_DRAWN}: os-click “{label}” waited {tries} drawn frames with the drawn zoom at {} and the setting at {}.", shell.drawn_zoom(), shell.interface_zoom()));
                            }
                            tries + 1
                        }
                        Some((clicked, at, seen, tries)) if clicked == label => {
                            self.clicking = Some((clicked, at, seen, tries));
                            self.actions.push_front(Action::OsClick(label));
                            self.wait = f64::MIN_POSITIVE;
                            app.push(AppEvent::Tick(0.0));
                            continue;
                        }
                        _ => 0,
                    };
                    self.clicking = Some((label.clone(), now, drawn, tries));
                    self.actions.push_front(Action::OsClick(label));
                    self.wait = f64::MIN_POSITIVE;
                    app.push(AppEvent::Tick(0.0));
                }
                Action::Rename([from, to]) => shell.rename(&from, &to)?,
                Action::ReplaceOnOpen(from) => shell.replace_on_open(from)?,
            Action::Scratch(folder) => shell.set_scratch(folder),
                Action::FinishBudget(millis) => shell.finish_within(std::time::Duration::from_millis(millis)),
                Action::AnswerWait(millis) => shell.answer_within(std::time::Duration::from_millis(millis)),
                Action::Say(text) => crate::script::say(&text)?,
                Action::WaitInput => crate::script::wait_input()?,
                Action::FailWrites(writes) => shell.fail_writes(writes),
                Action::UnconfirmWrites(writes) => shell.unconfirm_writes(writes),
                Action::FailJobs(jobs) => shell.fail_jobs(jobs),
                Action::Scramble(seed) => shell.scramble(seed),
                Action::Timeout(_) => {}
                Action::Draw(_) => return Err(DRAWS_ALWAYS.into()),
                Action::Measure(_) => return Err(MEASURES_HEADLESS.into()),
                Action::Damage(recording) => drop(shell.damage_unit(&recording)?),
                Action::HoldWriter(recording) => self.writers.push(shell.hold_writer(&recording)?),
                Action::Until { label, frames } => {
                    if shell.find(&label).is_none() {
                        let drawn = shell.frames_drawn();
                        let (left, seen, first) = self.until.get_or_insert((frames, drawn, drawn));
                        if drawn > *seen {
                            *left = left.saturating_sub(u32::try_from(drawn - *seen).unwrap_or(u32::MAX));
                            *seen = drawn;
                        }
                        if *left == 0 {
                            let spent = drawn - *first;
                            self.until = None;
                            return Err(format!("“{label}” did not appear within {frames} frames (waited through {spent} drawn frames)."));
                        }
                        self.actions.push_front(Action::Until { label, frames });
                        self.wait = f64::MIN_POSITIVE;
                        app.push(AppEvent::Tick(0.0));
                    } else {
                        self.until = None;
                    }
                }
                Action::Resize(size) => drop(self.proxy.as_ref().map(|proxy| proxy.send_event(Back::Resize(size)))),
                Action::Input(more) => events.extend(more),
                Action::RetryWidget(index) => {
                    shell.retry_widget(index);
                }
                Action::Frames { count, dt } => self.wait = f64::from(count) * dt,
                Action::Settle | Action::WaitBakes | Action::Visible(_) => {}
                Action::DeviceLost => shell.mark_device_lost("the script reported the device lost"),
                Action::Shot(path) => {
                    self.shot = Some(path);
                    self.wait = f64::MIN_POSITIVE;
                    app.push(AppEvent::Tick(0.0));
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
    Theme(bool),
    Close,
    Redraw,
    Wake,
    Open(std::path::PathBuf),
}

enum Back {
    Platform(Box<egui::PlatformOutput>),
    Access(egui_winit::accesskit_winit::Event),
    Resize([u32; 2]),
    Click(egui::Pos2),
    Grab(bool),
    Arrived,
    Exit,
}

impl From<egui_winit::accesskit_winit::Event> for Back {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        Back::Access(event)
    }
}

pub struct Stats {
    pub frames: u64,
    pub frame_cpu_ns: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Free,
    Warped,
    Locked,
}

fn centre(window: &Winit) -> PhysicalPosition<f64> {
    let size = window.inner_size();
    PhysicalPosition::new(f64::from(size.width / 2), f64::from(size.height / 2))
}

fn warped_delta(at: PhysicalPosition<f64>, middle: PhysicalPosition<f64>) -> Option<egui::Vec2> {
    let delta = egui::vec2((at.x - middle.x) as f32, (at.y - middle.y) as f32);
    (delta != egui::Vec2::ZERO).then_some(delta)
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
    close: Arc<crate::update_host::CloseCoordinator>,
    grab: Grab,
    arrivals: Option<crate::instance::Arrivals>,
}

impl Main {
    fn arrived(&self) {
        let (Some(arrivals), Some(sender), Some(window)) = (&self.arrivals, &self.sender, &self.window) else { return };
        let arrived = arrivals.take();
        if arrived.is_empty() {
            return;
        }
        for arrival in arrived {
            if let crate::instance::Arrival::Open(path) = arrival {
                drop(sender.send(Message::Open(path)));
            }
        }
        window.set_minimized(false);
        window.focus_window();
        #[cfg(not(windows))]
        window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
    }

    fn grab(&mut self, wanted: bool) {
        let Some(window) = &self.window else { return };
        self.grab = if wanted {
            window.set_cursor_visible(false);
            if window.set_cursor_grab(CursorGrabMode::Confined).is_ok()
                && window.set_cursor_position(centre(window)).is_ok()
            {
                Grab::Warped
            } else {
                let _ = window.set_cursor_grab(CursorGrabMode::Locked);
                Grab::Locked
            }
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
            Grab::Free
        };
    }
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
        let attributes = Winit::default_attributes().with_visible(false).with_title(self.title.clone()).with_inner_size(winit::dpi::PhysicalSize::new(self.size[0], self.size[1]));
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
        let mut state = egui_winit::State::new(ctx, egui::ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), window.theme(), None);
        state.init_accesskit(event_loop, &window, self.proxy.clone());
        remember_native(&window);
        crate::update_host::follow_window(&window, Arc::clone(&self.close));
        window.set_visible(true);
        self.state = Some(state);
        let (drawn, proxy, failed, wake, close) = (Arc::clone(&window), self.proxy.clone(), Arc::clone(&self.failed), sender.clone(), Arc::clone(&self.close));
        let spawned = std::thread::Builder::new().name("battleplan frames".into()).stack_size(FRAME_STACK).spawn(move || {
            if let Err(error) = frames(drawn, instance, surface, inputs, wake, build, &proxy, close) {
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
        self.arrived();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, back: Back) {
        match back {
            Back::Platform(mut output) => {
                if self.grab != Grab::Free {
                    output.cursor_icon = egui::CursorIcon::None;
                }
                if let (Some(state), Some(window)) = (&mut self.state, &self.window) {
                    state.handle_platform_output(window, *output);
                }
            }
            Back::Access(event) => {
                use egui_winit::accesskit_winit::WindowEvent as Access;
                let (Some(state), Some(sender)) = (&mut self.state, &self.sender) else { return };
                match event.window_event {
                    Access::InitialTreeRequested => drop(sender.send(Message::Redraw)),
                    Access::ActionRequested(request) => {
                        state.on_accesskit_action_request(request);
                        let events = std::mem::take(&mut state.egui_input_mut().events);
                        drop(sender.send(Message::Events(events)));
                    }
                    Access::AccessibilityDeactivated => {}
                }
            }
            Back::Resize([width, height]) => {
                if let Some(window) = &self.window {
                    let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(width, height));
                }
            }
            Back::Click(at) => {
                if let Some(window) = &self.window
                    && let Err(error) = native_click(window, at)
                {
                    *self.failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
                    event_loop.exit();
                }
            }
            Back::Grab(on) => {
                if on != (self.grab != Grab::Free) {
                    self.grab(on);
                }
            }
            Back::Arrived => self.arrived(),
            Back::Exit => {
                self.grab(false);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (Some(window), Some(sender)) = (&self.window, &self.sender) else { return };
        let window = Arc::clone(window);
        let sender = sender.clone();
        let send = |message| drop(sender.send(message));
        match &event {
            WindowEvent::CloseRequested => return send(Message::Close),
            WindowEvent::RedrawRequested => send(Message::Redraw),
            WindowEvent::Resized(_) => send(Message::Window(window_state(&window, false))),
            WindowEvent::Occluded(occluded) => send(Message::Window(window_state(&window, *occluded))),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => send(Message::Scale(*scale_factor as f32)),
            WindowEvent::Focused(on) => {
                if !*on && self.grab != Grab::Free {
                    self.grab(false);
                }
                send(Message::Focused(*on));
            }
            WindowEvent::ThemeChanged(theme) => send(Message::Theme(*theme == winit::window::Theme::Dark)),
            WindowEvent::CursorMoved { position, .. } if self.grab == Grab::Warped => {
                let middle = centre(&window);
                if let Some(delta) = warped_delta(*position, middle) {
                    send(Message::Events(vec![egui::Event::MouseMoved(delta)]));
                    let _ = window.set_cursor_position(middle);
                }
                return;
            }
            _ => {}
        }
        if let Some(state) = &mut self.state {
            let _ = state.on_window_event(&window, &event);
            let events = std::mem::take(&mut state.egui_input_mut().events);
            if !events.is_empty() {
                send(Message::Events(events));
            }
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        if self.grab == Grab::Locked
            && let DeviceEvent::MouseMotion { delta: (x, y) } = event
            && let Some(sender) = &self.sender
        {
            let _ = sender.send(Message::Events(vec![egui::Event::MouseMoved(egui::vec2(x as f32, y as f32))]));
        }
    }
}

fn refresh_rate(window: &Winit) -> Option<f64> {
    window.current_monitor()?.refresh_rate_millihertz().map(|millihertz| f64::from(millihertz) / 1000.0)
}

fn configure(surface: &wgpu::Surface<'_>, gpu: &Gpu, size: [u32; 2], vsync: bool) -> Result<(), String> {
    let caps = surface.get_capabilities(&gpu.map.adapter);
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | (caps.usages & wgpu::TextureUsages::COPY_SRC);
    let default = surface.get_default_config(&gpu.map.adapter, size[0].max(1), size[1].max(1)).ok_or("The graphics adapter cannot draw in this window.")?;
    surface.configure(gpu.device(), &wgpu::SurfaceConfiguration { usage, format: gpu.format, present_mode: crate::shell::present_mode(vsync), view_formats: vec![], ..default });
    Ok(())
}

fn frames(window: Arc<Winit>, instance: wgpu::Instance, mut surface: wgpu::Surface<'static>, inputs: Receiver<Message>, wake: Sender<Message>, (build, script): (Build, Vec<crate::script::Action>), proxy: &EventLoopProxy<Back>, close: Arc<crate::update_host::CloseCoordinator>) -> Result<(), String> {
    let mut driver = Driver { proxy: Some(proxy.clone()), actions: script.into(), window: Some(Arc::clone(&window)), ..Driver::default() };
    let _ = platform::meter::precise_thread_ns();
    let gpu = Gpu::new(&instance, Some(&surface), None)?;
    let mut state = window_state(&window, false);
    let mut scale = window.scale_factor() as f32;
    let woken = wake;
    let mut shell = build(gpu, state.size, scale, Arc::new(move || drop(woken.send(Message::Wake))))?;
    shell.bind_close_coordinator(Arc::clone(&close));
    if !driver.actions.is_empty() {
        shell.enable_trace();
    }
    shell.system_theme(window.theme().is_none_or(|theme| theme == winit::window::Theme::Dark));
    shell.display_rate(refresh_rate(&window));
    let mut turned = Turn::Drawn;
    configure(&surface, shell.gpu(), state.size, shell.vsync())?;
    let mut configured = (state.size, shell.vsync());
    let mut lost = SurfaceState::default();
    let (mut events, mut focused, mut last) = (Vec::new(), true, Instant::now());
    let mut app = Vec::new();
    let mut turns = || -> Result<(), String> {
    loop {
        let zoom = shell.interface_zoom();
        let carried = !events.is_empty();
        let mut redraw = false;
        if !carried {
            let waiting = !state.visible() || turned == Turn::Idle;
            let longest = shell.next_due().into_iter().chain((driver.wait > 0.0 || !driver.actions.is_empty()).then_some(driver.wait.max(0.0))).fold(LONGEST_WAIT, f64::min);
            let first = inputs.recv_timeout(if waiting { Duration::from_secs_f64(longest) } else { Duration::ZERO });
            let mut take = |message: Message, events: &mut Vec<egui::Event>, app: &mut Vec<AppEvent>, redraw: &mut bool| match message {
                Message::Events(more) => events.extend(more.into_iter().map(|event| unzoomed(event, zoom))),
                Message::Window(next) => {
                    state = next;
                    shell.display_rate(refresh_rate(&window));
                }
                Message::Scale(next) => {
                    scale = next;
                    shell.display_rate(refresh_rate(&window));
                }
                Message::Focused(on) => focused = on,
                Message::Theme(dark) => shell.system_theme(dark),
                Message::Close => app.push(AppEvent::Leave(Leave::Close)),
                Message::Redraw | Message::Wake => *redraw = true,
                Message::Open(path) => app.push(AppEvent::Open(path)),
            };
            match first {
                Ok(message) => take(message, &mut events, &mut app, &mut redraw),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            for message in inputs.try_iter() {
                take(message, &mut events, &mut app, &mut redraw);
            }
        }
        driver.before(&mut shell, &mut app, &mut events, carried)?;
        let now = Instant::now();
        let dt = if carried { 0.0 } else { now.saturating_duration_since(last).as_secs_f64() };
        if !carried {
            last = now;
        }
        driver.wait -= dt;
        let end = crate::input::turn_end(&events);
        let input = FrameInput { dt, redraw, pixels_per_point: scale, events: events.drain(..end).collect(), app: std::mem::take(&mut app), focused };
        if state.visible() && configured != (state.size, shell.vsync()) {
            configure(&surface, shell.gpu(), state.size, shell.vsync())?;
            configured = (state.size, shell.vsync());
        }
        let mut action = SurfaceAction::Draw;
        let (now_turned, output, texture) = shell.turn(input, &state, |gpu| match surface.get_current_texture() {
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
        turned = now_turned;
        if let Some(texture) = texture {
            if let Some(path) = driver.shot.take() {
                crate::headless::write_shot(&shell, &crate::headless::read(shell.gpu(), &texture.texture)?, &path)?;
            }
            window.pre_present_notify();
            shell.gpu().queue().present(texture);
        }
        match turned {
            Turn::DeviceLost => {
                let gpu = Gpu::new(&instance, None, Some(shell.gpu().format))?;
                shell.replace_gpu(gpu)?;
                surface = instance.create_surface(Arc::clone(&window)).map_err(|error| error.to_string())?;
                configure(&surface, shell.gpu(), state.size, shell.vsync())?;
            }
            Turn::Drawn | Turn::Hidden | Turn::Idle => match action {
                SurfaceAction::Draw | SurfaceAction::Skip => {}
                SurfaceAction::DrawThenReconfigure | SurfaceAction::Reconfigure => configure(&surface, shell.gpu(), state.size, shell.vsync())?,
                SurfaceAction::Recreate => {
                    surface = instance.create_surface(Arc::clone(&window)).map_err(|error| error.to_string())?;
                    configure(&surface, shell.gpu(), state.size, shell.vsync())?;
                }
                SurfaceAction::End(why) => return Err(format!("The window can’t be drawn any more: {why}")),
            },
        }
        if let Some(platform) = output.platform {
            let _ = proxy.send_event(Back::Platform(Box::new(platform)));
        }
        if let Some(on) = shell.take_grab() {
            let _ = proxy.send_event(Back::Grab(on));
        }
        if output.exit {
            return Ok(());
        }
    }
    };
    let turned = turns();
    let ended = shell.end(std::mem::take(&mut app), std::mem::take(&mut events));
    shell.shutdown();
    let failures: Vec<String> = [turned, ended].into_iter().filter_map(Result::err).collect();
    if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
}

pub fn run(title: String, size: [u32; 2], build: Build, script: Vec<crate::script::Action>, arrivals: Option<crate::instance::Arrivals>) -> Result<(), String> {
    let event_loop = EventLoop::<Back>::with_user_event().build().map_err(|error| error.to_string())?;
    let failed = Arc::new(Mutex::new(None));
    let close = Arc::new(crate::update_host::CloseCoordinator::interactive());
    if let Some(arrivals) = &arrivals {
        let (proxy, leaving) = (event_loop.create_proxy(), Arc::clone(&close));
        arrivals.wake_with(move || drop(proxy.send_event(Back::Arrived)));
        arrivals.refuse_when(move || leaving.committed());
    }
    let mut main = Main { build: Some(build), script, title, size, window: None, state: None, sender: None, failed: Arc::clone(&failed), proxy: event_loop.create_proxy(), frame: None, close: Arc::clone(&close), grab: Grab::Free, arrivals };
    let ran = event_loop.run_app(&mut main).map_err(|error| error.to_string());
    if let Some(arrivals) = &main.arrivals {
        arrivals.close();
        for arrival in arrivals.take() {
            if let crate::instance::Arrival::Open(path) = arrival {
                eprintln!("BattlePlan closed before it could open {}, which a second launch handed it; open it again.", path.display());
            }
        }
    }
    ran?;
    drop(main.sender.take());
    if let Some(frame) = main.frame.take() {
        let _ = frame.join();
    }
    close.finish_shutdown();
    match failed.lock().unwrap_or_else(PoisonError::into_inner).take() {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

#[cfg(windows)]
static NATIVE: std::sync::OnceLock<isize> = std::sync::OnceLock::new();

#[cfg(windows)]
fn remember_native(window: &Winit) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        let _ = NATIVE.set(handle.hwnd.get());
    }
}

#[cfg(not(windows))]
fn remember_native(_: &Winit) {}

#[cfg(windows)]
fn native_click(_: &Winit, at: egui::Pos2) -> Result<(), String> {
    use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE};
    let hwnd = *NATIVE.get().ok_or("the window has no Win32 handle")?;
    let (x, y) = (at.x.round() as u16, at.y.round() as u16);
    let place = ((u32::from(y) << 16) | u32::from(x)) as isize;
    for (message, held) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, MK_LBUTTON), (WM_LBUTTONUP, 0)] {
        // SAFETY: the handle is this process's live window, and PostMessageW only queues the message for it.
        let posted = unsafe { PostMessageW(hwnd as _, message, held as usize, place) };
        if posted == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn native_click(window: &Winit, at: egui::Pos2) -> Result<(), String> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::connection::{Connection, RequestConnection};
    use x11rb::protocol::xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, MOTION_NOTIFY_EVENT};
    use x11rb::protocol::xtest::{self, ConnectionExt as _};
    use x11rb::wrapper::ConnectionExt as _;
    let target = match window.window_handle().map_err(|error| error.to_string())?.as_raw() {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).map_err(|_| "the X11 window id does not fit the protocol".to_owned())?,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        RawWindowHandle::Wayland(_) => return Err(OS_CLICK_WAYLAND.into()),
        other => return Err(format!("os-click has no native driver for a {other:?} window")),
    };
    let failed = |error: &dyn std::fmt::Display| format!("os-click through the X server failed: {error}");
    let (connection, screen) = x11rb::connect(None).map_err(|error| failed(&error))?;
    if connection.extension_information(xtest::X11_EXTENSION_NAME).map_err(|error| failed(&error))?.is_none() {
        return Err(OS_CLICK_NO_XTEST.into());
    }
    let root = connection.setup().roots.get(screen).ok_or_else(|| failed(&"the display names no such screen"))?.root;
    let point = |value: f32| i16::try_from(value.round() as i32).map_err(|_| failed(&format!("{value} is outside the X11 coordinate range")));
    let placed = connection.translate_coordinates(target, root, point(at.x)?, point(at.y)?).map_err(|error| failed(&error))?.reply().map_err(|error| failed(&error))?;
    for (kind, detail) in [(MOTION_NOTIFY_EVENT, 0), (BUTTON_PRESS_EVENT, 1), (BUTTON_RELEASE_EVENT, 1)] {
        connection.xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, root, placed.dst_x, placed.dst_y, 0).map_err(|error| failed(&error))?;
    }
    connection.sync().map_err(|error| failed(&error))
}

#[cfg(target_os = "linux")]
pub const OS_CLICK_WAYLAND: &str = "os-click has no native driver on Wayland, which gives a client no way to post input to its own window; run the windowed script under X11 (DISPLAY set, WAYLAND_DISPLAY unset)";
#[cfg(target_os = "linux")]
pub const OS_CLICK_NO_XTEST: &str = "os-click needs the X server's XTEST extension, which this display does not offer";

#[cfg(not(any(windows, target_os = "linux")))]
fn native_click(_: &Winit, _: egui::Pos2) -> Result<(), String> {
    Err("os-click has no native driver on this platform".into())
}

fn unzoomed(event: egui::Event, zoom: f32) -> egui::Event {
    match event {
        egui::Event::PointerMoved(at) => egui::Event::PointerMoved((at.to_vec2() / zoom).to_pos2()),
        egui::Event::PointerButton { pos, button, pressed, modifiers } => egui::Event::PointerButton { pos: (pos.to_vec2() / zoom).to_pos2(), button, pressed, modifiers },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grabbed_pointer_reports_movement_from_the_centre_and_ignores_the_warp_back() {
        let middle = PhysicalPosition::new(640.0, 400.0);
        assert_eq!(warped_delta(PhysicalPosition::new(652.0, 391.0), middle), Some(egui::vec2(12.0, -9.0)));
        assert_eq!(warped_delta(middle, middle), None);
    }
}
