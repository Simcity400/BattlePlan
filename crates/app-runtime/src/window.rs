use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app_capture::present::{Acquired, Refused, SurfaceAction, SurfaceState};
use app_state::app::AppEvent;
use app_state::leaving::Leave;
use egui::accesskit::{ActivationHandler, Node, Role, Tree, TreeId, TreeUpdate};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{CursorGrabMode, Window as Winit, WindowId};

use crate::shell::{FrameInput, FullScreen, Gpu, Shell, Turn, Window};

pub use app_base::pool::FRAME_STACK;

#[derive(Clone)]
struct Drawable {
    window: Arc<Winit>,
    handle: winit::raw_window_handle::RawWindowHandle,
    display: winit::raw_window_handle::RawDisplayHandle,
}

impl Drawable {
    fn of(window: &Arc<Winit>) -> Result<Self, String> {
        use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
        let handle = window.window_handle().map_err(|error| error.to_string())?.as_raw();
        let display = window.display_handle().map_err(|error| error.to_string())?.as_raw();
        #[cfg(windows)]
        if let winit::raw_window_handle::RawWindowHandle::Win32(native) = handle {
            set_app_icon(native.hwnd.get());
        }
        Ok(Self { window: Arc::clone(window), handle, display })
    }
}

// SAFETY: the handles were read on the event-loop thread from the window this holds, which keeps it alive for as long as any surface made from them; the frame thread only makes and presents surfaces from them, as it did with surfaces made on the event-loop thread.
unsafe impl Send for Drawable {}
// SAFETY: as for Send; the handles are plain values only read.
unsafe impl Sync for Drawable {}

impl winit::raw_window_handle::HasWindowHandle for Drawable {
    fn window_handle(&self) -> Result<winit::raw_window_handle::WindowHandle<'_>, winit::raw_window_handle::HandleError> {
        // SAFETY: the window the handle names lives as long as self, which holds it.
        Ok(unsafe { winit::raw_window_handle::WindowHandle::borrow_raw(self.handle) })
    }
}

impl winit::raw_window_handle::HasDisplayHandle for Drawable {
    fn display_handle(&self) -> Result<winit::raw_window_handle::DisplayHandle<'_>, winit::raw_window_handle::HandleError> {
        // SAFETY: the display outlives the window self holds.
        Ok(unsafe { winit::raw_window_handle::DisplayHandle::borrow_raw(self.display) })
    }
}
pub const LONGEST_WAIT: f64 = 1.0;
const RAISE_AGAIN: Duration = Duration::from_secs(1);
pub const STOPPED: &str = "BattlePlan stopped unexpectedly, so it closed";
pub const ZOOM_NOT_DRAWN: &str = "The drawn interface zoom did not reach the setting, so the native click was not sent";
pub const CLICK_LOST: &str = "A native click did not come back to the window";
pub const DRAWS_ALWAYS: &str = "A “draw” step is for the headless driver; a window draws and presents every frame it turns";
const POPOUT_SHOT_HEADLESS: &str = "A pop-out shot is taken in a headless run, where the pop-out draws offscreen";
pub(crate) const POPOUT_HEADLESS: &str = "A “popout-lost” step is for the headless driver; a window’s pop-out is lost by the system";
pub(crate) const MEASURES_HEADLESS: &str = "A measurement step runs only with --headless, where the script paces the frames it times.";
const DELIVERY_FRAMES: u64 = 120;

pub type Build = Box<dyn FnOnce(Gpu, crate::gpu_startup::PreparedGpu, [u32; 2], f32) -> Result<Shell, String> + Send>;

pub(crate) struct DeferredWake {
    sender: Mutex<Option<Sender<Message>>>,
    pending: std::sync::atomic::AtomicBool,
}

impl DeferredWake {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { sender: Mutex::new(None), pending: std::sync::atomic::AtomicBool::new(false) })
    }

    pub fn wake(self: &Arc<Self>) -> Arc<dyn Fn() + Send + Sync> {
        let held = Arc::clone(self);
        Arc::new(move || {
            let sender = held.sender.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(tx) = sender.as_ref() {
                let _ = tx.send(Message::Wake);
            } else {
                held.pending.store(true, std::sync::atomic::Ordering::Release);
            }
        })
    }

    fn bind(&self, tx: Sender<Message>) {
        let mut sender = self.sender.lock().unwrap_or_else(PoisonError::into_inner);
        let had_pending = self.pending.swap(false, std::sync::atomic::Ordering::AcqRel);
        if had_pending {
            let _ = tx.send(Message::Wake);
        }
        *sender = Some(tx);
    }
}

#[derive(Default)]
struct Driver {
    proxy: Option<EventLoopProxy<Back>>,
    actions: std::collections::VecDeque<crate::script::Step>,
    wait: f64,
    shot: Option<std::path::PathBuf>,
    pressing: Option<(String, Option<egui::Pos2>, u32)>,
    clicking: Option<(String, Option<egui::Pos2>, u64, u32)>,
    delivering: Option<(String, egui::Pos2, u64)>,
    pointer: egui::Pos2,
    until: Option<(u32, u64, u64)>,
    line: Option<Receiver<Result<(), String>>>,
    window: Option<Arc<Winit>>,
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
        use crate::script::Step;
        let end = crate::input::turn_end(events);
        if self.delivering(shell, app, &events[..end])? || carried {
            return Ok(());
        }
        while self.wait <= 0.0 {
            let Some(step) = self.actions.pop_front() else { return Ok(()) };
            if matches!(step, Step::WaitInput) {
                let line = self.line.get_or_insert_with(|| {
                    let (told, hears) = std::sync::mpsc::channel();
                    std::thread::spawn(move || drop(told.send(crate::script::wait_input())));
                    hears
                });
                match line.try_recv() {
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        self.actions.push_front(step);
                        self.wait = f64::MIN_POSITIVE;
                        app.push(AppEvent::Tick(0.0));
                    }
                    read => {
                        self.line = None;
                        read.map_err(|error| error.to_string())??;
                    }
                }
                continue;
            }
            match crate::script::shared(step, shell, app, events, &mut self.pointer)? {
                Some(Step::Press(label)) => {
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
                    self.actions.push_front(Step::Press(label));
                    self.wait = f64::MIN_POSITIVE;
                    app.push(AppEvent::Tick(0.0));
                }
                Some(Step::A11yClick(label)) => {
                    let target_node = shell.find_node_id(&label).ok_or_else(|| format!("Nothing in the accessibility tree is labelled “{label}”."))?;
                    events.push(egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node,
                        data: None,
                    }));
                }
                Some(Step::OsClick(label)) => {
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
                            self.actions.push_front(Step::OsClick(label));
                            self.wait = f64::MIN_POSITIVE;
                            app.push(AppEvent::Tick(0.0));
                            continue;
                        }
                        _ => 0,
                    };
                    self.clicking = Some((label.clone(), now, drawn, tries));
                    self.actions.push_front(Step::OsClick(label));
                    self.wait = f64::MIN_POSITIVE;
                    app.push(AppEvent::Tick(0.0));
                }
                Some(Step::Timeout(_)) => {}
                Some(Step::Draw(_)) => return Err(DRAWS_ALWAYS.into()),
                Some(Step::PopoutShot(_)) => return Err(POPOUT_SHOT_HEADLESS.into()),
                Some(Step::Until { label, frames }) => {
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
                        self.actions.push_front(Step::Until { label, frames });
                        self.wait = f64::MIN_POSITIVE;
                        app.push(AppEvent::Tick(0.0));
                    } else {
                        self.until = None;
                    }
                }
                Some(Step::Resize(size)) => drop(self.proxy.as_ref().map(|proxy| proxy.send_event(Back::Resize(size)))),
                Some(Step::Frames { count, dt }) => self.wait = f64::from(count) * dt,
                Some(Step::Wait(millis)) => self.wait = millis as f64 / 1000.0,
                Some(Step::Settle | Step::Hide | Step::Unhide) | None => {}
                Some(Step::FullScreen(on)) => shell.ask_window(crate::chrome::WindowAsk::FullScreen(on)),
                Some(Step::PopoutLost) => return Err(POPOUT_HEADLESS.into()),
                Some(Step::Shot(path)) => {
                    self.shot = Some(path);
                    self.wait = f64::MIN_POSITIVE;
                    app.push(AppEvent::Tick(0.0));
                }
                Some(_) => return Err(MEASURES_HEADLESS.into()),
            }
        }
        Ok(())
    }
}

enum Message {
    Events(FullScreen, Vec<egui::Event>),
    Window(FullScreen, Window),
    Scale(FullScreen, f32),
    Focused(FullScreen, bool),
    Theme(bool),
    Close(FullScreen),
    Maximised(bool),
    FullScreen(Option<crate::shell::FullScreen>),
    Redraw,
    Read,
    Wake,
    Open(std::path::PathBuf),
    Arrived(crate::instance::Asked),
    PopOutMade(app_state::Token, Drawable),
    PopOutNotMade(app_state::Token, String),
    PopOutMoved(app_state::Token, Result<(), String>),
    Control(crate::instance::Control),
}

enum Back {
    Platform(Box<egui::PlatformOutput>),
    WholeTree(Box<TreeUpdate>),
    Access(egui_winit::accesskit_winit::Event),
    Resize([u32; 2]),
    Click(egui::Pos2),
    Grab(bool, bool),
    Arrived,
    Exit,
    PopOutMake(app_state::Token),
    PopOutNext(app_state::Token),
    PopOutDrop,
    PopOutPlatform(Box<egui::PlatformOutput>),
    Window(FullScreen, crate::chrome::WindowAsk),
    Show,
    Hide,
    OverlayPixels(crate::overlay_window::Pixels),
}

struct Popped {
    token: app_state::Token,
    window: Arc<Winit>,
    drawable: Drawable,
    surface: wgpu::Surface<'static>,
    state: Window,
    configured: Option<[u32; 2]>,
    scale: f32,
    focused: bool,
    events: Vec<egui::Event>,
    lost: SurfaceState,
}

pub(crate) fn next_monitor(count: usize, at: Option<usize>) -> Option<usize> {
    (count > 1).then(|| at.map_or(0, |at| (at + 1) % count))
}

fn placeable(window: &Winit) -> bool {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    !window.window_handle().is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)))
}

type Fit = ([u32; 2], bool);

fn fit(surface: &mut wgpu::Surface<'static>, drawable: &Drawable, gpu: &Gpu, config: &wgpu::SurfaceConfiguration, state: &mut SurfaceState) -> Result<bool, String> {
    let Err(why) = viewer::embed::configure(surface, gpu.device(), config) else {
        state.set_up();
        return started_anew(gpu, state).map(|()| true).map_err(str::to_owned);
    };
    match state.refused(dashboard_base::stamps::start().elapsed()) {
        Refused::Again => {}
        Refused::Anew => {
            *surface = gpu.instance().create_surface(drawable.clone()).map_err(|error| error.to_string())?;
            std::thread::sleep(crate::measure::FRAME);
        }
        Refused::End => return Err(crate::graphics_log::told(&why)),
    }
    Ok(false)
}

fn fit_main(surface: &mut wgpu::Surface<'static>, drawable: &Drawable, gpu: &Gpu, want: Fit, state: &mut SurfaceState) -> Result<Option<Fit>, String> {
    let config = main_config(surface, gpu, want)?;
    let ready = fit(surface, drawable, gpu, &config, state).map_err(|why| format!("The window can’t be drawn any more: {why}"))?;
    Ok(ready.then_some(want))
}

fn fit_popout(held: &mut Popped, gpu: &Gpu) -> Result<(), String> {
    let config = popout_config(&held.surface, gpu, held.state.size)?;
    let ready = fit(&mut held.surface, &held.drawable, gpu, &config, &mut held.lost).map_err(|why| format!("{}: {why}", crate::map::POPOUT_STOPPED))?;
    held.configured = ready.then_some(held.state.size);
    Ok(())
}

fn popout_config(surface: &wgpu::Surface<'_>, gpu: &Gpu, size: [u32; 2]) -> Result<wgpu::SurfaceConfiguration, String> {
    let caps = surface.get_capabilities(&gpu.map.adapter);
    if !caps.formats.contains(&gpu.format) {
        return Err(crate::popout::NO_FORMAT.into());
    }
    let default = surface.get_default_config(&gpu.map.adapter, size[0].max(1), size[1].max(1)).ok_or(crate::popout::NO_FORMAT)?;
    Ok(wgpu::SurfaceConfiguration { usage: wgpu::TextureUsages::RENDER_ATTACHMENT | (caps.usages & wgpu::TextureUsages::COPY_SRC), format: gpu.format, present_mode: wgpu::PresentMode::AutoNoVsync, view_formats: vec![], ..default })
}

fn started_anew(gpu: &Gpu, state: &mut SurfaceState) -> Result<(), &'static str> {
    if gpu.lost().is_some()
        && let SurfaceAction::End(why) = state.after(Acquired::Validation, true)
    {
        return Err(why);
    }
    Ok(())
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

struct Asking {
    whole: Arc<AtomicBool>,
    sender: Sender<Message>,
}

impl ActivationHandler for Asking {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.whole.store(true, Ordering::Release);
        drop(self.sender.send(Message::Read));
        None
    }
}

#[derive(Default)]
struct Reader {
    wants_whole: Arc<AtomicBool>,
}

impl Reader {
    fn of(state: &mut egui_winit::State, event_loop: &ActiveEventLoop, window: &Winit, sender: &Sender<Message>, proxy: &EventLoopProxy<Back>) -> Self {
        let reader = Self::default();
        let asking = Asking { whole: Arc::clone(&reader.wants_whole), sender: sender.clone() };
        state.accesskit = Some(egui_winit::accesskit_winit::Adapter::with_mixed_handlers(event_loop, window, asking, proxy.clone()));
        reader
    }

    fn tell(&self, state: &mut egui_winit::State, update: TreeUpdate, whole: bool) {
        let Some(adapter) = &mut state.accesskit else { return };
        if whole {
            self.wants_whole.store(false, Ordering::Release);
        } else if self.wants_whole.load(Ordering::Acquire) {
            return;
        }
        adapter.update_if_active(|| if whole || !self.wants_whole.load(Ordering::Acquire) { update } else { empty_window() });
    }
}

fn empty_window() -> TreeUpdate {
    let root = egui::accesskit_root_id().accesskit_id();
    TreeUpdate { nodes: vec![(root, Node::new(Role::Window))], tree: Some(Tree::new(root)), tree_id: TreeId::ROOT, focus: root }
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
    prepared_gpu: Option<crate::gpu_startup::PreparedGpu>,
    wake: Arc<DeferredWake>,
    script: Vec<crate::script::Step>,
    title: String,
    size: [u32; 2],
    window: Option<Arc<Winit>>,
    state: Option<egui_winit::State>,
    reader: Reader,
    sender: Option<Sender<Message>>,
    failed: Arc<Mutex<Option<String>>>,
    proxy: EventLoopProxy<Back>,
    frame: Option<std::thread::JoinHandle<()>>,
    close: Arc<crate::update_host::CloseCoordinator>,
    grab: Grab,
    grab_popout: bool,
    popout: Option<(Arc<Winit>, egui_winit::State)>,
    overlay: Option<(crate::overlay_window::OverlayWindow, egui_winit::State)>,
    arrivals: Option<crate::instance::Arrivals>,
    asked_at: Option<Instant>,
}

impl Main {
    fn arrived(&mut self) {
        let (Some(arrivals), Some(sender), Some(window)) = (&self.arrivals, &self.sender, &self.window) else { return };
        for control in arrivals.take_controls() {
            drop(sender.send(Message::Control(control)));
        }
        let arrived = arrivals.take();
        if arrived.is_empty() || self.close.takes_no_more() {
            return;
        }
        for asked in arrived {
            drop(sender.send(Message::Arrived(asked)));
        }
        let now = Instant::now();
        if self.asked_at.replace(now).is_some_and(|last| now.duration_since(last) < RAISE_AGAIN) {
            return;
        }
        window.set_minimized(false);
        window.focus_window();
        #[cfg(not(windows))]
        window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
    }

    fn grab(&mut self, wanted: bool, popout: bool) {
        if !wanted {
            let held = if self.grab_popout { self.popout.as_ref().map(|(window, _)| Arc::clone(window)) } else { self.window.clone() };
            if let Some(window) = held {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
                window.set_cursor_visible(true);
            }
            self.grab = Grab::Free;
            self.grab_popout = false;
            return;
        }
        let window = if popout { self.popout.as_ref().map(|(window, _)| Arc::clone(window)) } else { self.window.clone() };
        let Some(window) = window else { return };
        self.grab_popout = popout;
        window.set_cursor_visible(false);
        self.grab = if window.set_cursor_grab(CursorGrabMode::Confined).is_ok() && window.set_cursor_position(centre(&window)).is_ok() {
            Grab::Warped
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::Locked);
            Grab::Locked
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
        let attributes = Winit::default_attributes().with_visible(false).with_decorations(false).with_title(self.title.clone()).with_inner_size(winit::dpi::PhysicalSize::new(self.size[0], self.size[1]));
        #[cfg(windows)]
        let attributes = winit::platform::windows::WindowAttributesExtWindows::with_undecorated_shadow(attributes, true);
        let fail = |failed: &Arc<Mutex<Option<String>>>, why: String| *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
        let window = match dashboard_base::stamps::span("window: create", || event_loop.create_window(attributes)) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                fail(&self.failed, error.to_string());
                return event_loop.exit();
            }
        };
        let (sender, inputs) = mpsc::channel();
        self.wake.bind(sender.clone());
        let Some(build) = self.build.take() else { return };
        let Some(prepared_gpu) = self.prepared_gpu.take() else { return };
        let build = (build, std::mem::take(&mut self.script));
        let state = dashboard_base::stamps::span("window: egui_winit", || {
            let ctx = egui::Context::default();
            let mut state = egui_winit::State::new(ctx, egui::ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), window.theme(), None);
            self.reader = Reader::of(&mut state, event_loop, &window, &sender, &self.proxy);
            state
        });
        crate::update_host::follow_window(&window, Arc::clone(&self.close));
        self.state = Some(state);
        let drawn = match Drawable::of(&window) {
            Ok(drawn) => drawn,
            Err(why) => {
                fail(&self.failed, why);
                return event_loop.exit();
            }
        };
        #[cfg(windows)]
        if let winit::raw_window_handle::RawWindowHandle::Win32(native) = drawn.handle {
            let _ = NATIVE.set(native.hwnd.get());
        }
        let (proxy, failed, close) = (self.proxy.clone(), Arc::clone(&self.failed), Arc::clone(&self.close));
        let spawned = std::thread::Builder::new().name("battleplan frames".into()).stack_size(FRAME_STACK).spawn(move || {
            viewer_runtime::worker_priority::frame_priority();
            if let Some(error) = ended(|| frames(drawn, prepared_gpu, inputs, build, &proxy, close)) {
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
            Back::PopOutMake(token) => self.make_popout(event_loop, token),
            Back::PopOutNext(token) => self.move_popout(event_loop, token),
            Back::PopOutDrop => {
                if self.grab_popout && self.grab != Grab::Free {
                    self.grab(false, true);
                }
                if self.popout.as_ref().is_some_and(|(window, _)| window.fullscreen().is_some()) {
                    self.overlay = None;
                }
                self.popout = None;
            }
            Back::PopOutPlatform(mut output) => {
                if self.grab_popout && self.grab != Grab::Free {
                    output.cursor_icon = egui::CursorIcon::None;
                }
                if let Some((window, state)) = &mut self.popout {
                    if let (Some(adapter), Some(update)) = (&mut state.accesskit, output.accesskit_update.take()) {
                        adapter.update_if_active(|| focused_within(update));
                    }
                    state.handle_platform_output(window, *output);
                }
            }
            Back::Window(target, ask) => {
                let window = match target {
                    FullScreen::Main => self.window.as_ref(),
                    FullScreen::PopOut => self.popout.as_ref().map(|(window, _)| window),
                };
                if let Some(window) = window.cloned() {
                    use crate::chrome::WindowAsk;
                    match ask {
                        WindowAsk::Minimise => window.set_minimized(true),
                        WindowAsk::Maximise => window.set_maximized(true),
                        WindowAsk::Restore => window.set_maximized(false),
                        WindowAsk::Drag => drop(window.drag_window()),
                        WindowAsk::Resize(direction) => drop(window.drag_resize_window(direction)),
                        WindowAsk::FullScreen(on) => {
                            window.set_fullscreen(on.then(|| winit::window::Fullscreen::Borderless(window.current_monitor())));
                            self.full_screen(event_loop, &window, target, on);
                        }
                    }
                    if let Some(sender) = &self.sender {
                        let state = match target {
                            FullScreen::Main => Message::Maximised(window.is_maximized()),
                            FullScreen::PopOut => Message::Window(FullScreen::PopOut, window_state(&window, false)),
                        };
                        drop(sender.send(state));
                    }
                }
            }
            Back::Show => {
                if let Some(window) = &self.window {
                    window.set_visible(true);
                }
            }
            Back::Hide => {
                self.overlay = None;
                for window in self.window.iter().chain(self.popout.as_ref().map(|(window, _)| window)) {
                    window.set_visible(false);
                }
            }
            Back::OverlayPixels(pixels) => {
                if let Some((overlay, _)) = &mut self.overlay
                    && let Err(why) = overlay.paint(&pixels)
                {
                    eprintln!("The full-screen controls couldn’t be drawn: {why}");
                }
            }
            Back::Platform(mut output) => {
                if self.grab != Grab::Free {
                    output.cursor_icon = egui::CursorIcon::None;
                }
                if let Some((overlay, state)) = &mut self.overlay {
                    state.handle_platform_output(&overlay.window, egui::PlatformOutput { cursor_icon: output.cursor_icon, ..Default::default() });
                }
                if let (Some(state), Some(window)) = (&mut self.state, &self.window) {
                    if let Some(update) = output.accesskit_update.take() {
                        self.reader.tell(state, update, false);
                    }
                    state.handle_platform_output(window, *output);
                }
            }
            Back::WholeTree(tree) => {
                if let Some(state) = &mut self.state {
                    self.reader.tell(state, *tree, true);
                }
            }
            Back::Access(event) => {
                use egui_winit::accesskit_winit::WindowEvent as Access;
                let which = if self.popout.as_ref().is_some_and(|(window, _)| window.id() == event.window_id) { FullScreen::PopOut } else { FullScreen::Main };
                let state = if which == FullScreen::PopOut { self.popout.as_mut().map(|(_, state)| state) } else { self.state.as_mut() };
                let (Some(state), Some(sender)) = (state, &self.sender) else { return };
                match event.window_event {
                    Access::InitialTreeRequested => drop(sender.send(Message::Redraw)),
                    Access::ActionRequested(request) => {
                        state.on_accesskit_action_request(request);
                        let events = std::mem::take(&mut state.egui_input_mut().events);
                        drop(sender.send(Message::Events(which, events)));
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
            Back::Grab(on, popout) => {
                if on != (self.grab != Grab::Free) || (on && popout != self.grab_popout) {
                    if self.grab != Grab::Free {
                        self.grab(false, self.grab_popout);
                    }
                    if on {
                        self.grab(true, popout);
                    }
                }
            }
            Back::Arrived => self.arrived(),
            Back::Exit => {
                self.grab(false, self.grab_popout);
                self.overlay = None;
                self.popout = None;
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.overlay.as_ref().is_some_and(|(overlay, _)| overlay.window.id() == id) {
            return self.overlay_event(event);
        }
        if self.popout.as_ref().is_some_and(|(window, _)| window.id() == id) {
            return self.each_window_event(FullScreen::PopOut, event);
        }
        if self.window.as_ref().is_some_and(|window| window.id() != id) {
            return;
        }
        self.each_window_event(FullScreen::Main, event);
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        if self.grab == Grab::Locked
            && let DeviceEvent::MouseMotion { delta: (x, y) } = event
            && let Some(sender) = &self.sender
        {
            let moved = vec![egui::Event::MouseMoved(egui::vec2(x as f32, y as f32))];
            let _ = sender.send(Message::Events(if self.grab_popout { FullScreen::PopOut } else { FullScreen::Main }, moved));
        }
    }
}

fn mark_keypad(event: &WindowEvent, events: &mut [egui::Event]) {
    if let WindowEvent::KeyboardInput { event: key, .. } = event
        && let Some(last) = events.iter_mut().rev().find(|event| matches!(event, egui::Event::Key { .. }))
    {
        if let egui::Event::Key { repeat, .. } = last {
            *repeat = key.repeat;
        }
        if let winit::keyboard::PhysicalKey::Code(code) = key.physical_key {
            crate::input::keypad(last, code);
        }
    }
}

impl Main {
    fn full_screen(&mut self, event_loop: &ActiveEventLoop, window: &Arc<Winit>, which: FullScreen, on: bool) {
        self.overlay = None;
        if on && crate::overlay_window::NATIVE {
            match crate::overlay_window::OverlayWindow::make(event_loop, window) {
                Ok(overlay) => {
                    let state = egui_winit::State::new(egui::Context::default(), egui::ViewportId::from_hash_of("full-screen controls"), event_loop, Some(overlay.window.scale_factor() as f32), overlay.window.theme(), None);
                    self.overlay = Some((overlay, state));
                }
                Err(why) => eprintln!("The full-screen controls window couldn’t open: {why}"),
            }
        }
        if let Some(sender) = &self.sender {
            let at = (on && window.fullscreen().is_some()).then_some(which);
            if at.is_none() {
                drop(sender.send(Message::Window(which, window_state(window, false))));
            }
            drop(sender.send(Message::FullScreen(at)));
        }
        window.focus_window();
    }

    fn overlay_event(&mut self, event: WindowEvent) {
        let (Some((overlay, state)), Some(sender)) = (&mut self.overlay, &self.sender) else { return };
        if matches!(event, WindowEvent::RedrawRequested | WindowEvent::CloseRequested) {
            return;
        }
        let _ = state.on_window_event(&overlay.window, &event);
        let mut events: Vec<egui::Event> = std::mem::take(&mut state.egui_input_mut().events).into_iter().filter(|event| !matches!(event, egui::Event::PointerGone | egui::Event::WindowFocused(_))).collect();
        mark_keypad(&event, &mut events);
        if events.is_empty() {
            return;
        }
        let into = if self.grab_popout || self.popout.as_ref().is_some_and(|(window, _)| window.fullscreen().is_some()) { FullScreen::PopOut } else { FullScreen::Main };
        drop(sender.send(Message::Events(into, events)));
    }

    fn make_popout(&mut self, event_loop: &ActiveEventLoop, token: app_state::Token) {
        let Some(sender) = self.sender.clone() else { return };
        let attributes = Winit::default_attributes().with_visible(false).with_title(crate::map::POPOUT_TITLE).with_decorations(crate::popout::DECORATED);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => return drop(sender.send(Message::PopOutNotMade(token, error.to_string()))),
        };
        let drawable = match Drawable::of(&window) {
            Ok(drawable) => drawable,
            Err(why) => return drop(sender.send(Message::PopOutNotMade(token, why))),
        };
        let monitors: Vec<_> = event_loop.available_monitors().collect();
        let at = self.window.as_ref().and_then(|main| main.current_monitor()).and_then(|current| monitors.iter().position(|monitor| *monitor == current));
        if placeable(&window)
            && let Some(next) = next_monitor(monitors.len(), at).and_then(|index| monitors.get(index))
        {
            window.set_outer_position(next.position());
        }
        window.set_maximized(true);
        let mut state = egui_winit::State::new(egui::Context::default(), egui::ViewportId::from_hash_of("pop-out map"), event_loop, Some(window.scale_factor() as f32), window.theme(), None);
        state.init_accesskit(event_loop, &window, self.proxy.clone());
        window.set_visible(true);
        window.focus_window();
        self.popout = Some((Arc::clone(&window), state));
        drop(sender.send(Message::PopOutMade(token, drawable)));
    }

    fn move_popout(&mut self, event_loop: &ActiveEventLoop, token: app_state::Token) {
        let (Some((window, _)), Some(sender)) = (&self.popout, &self.sender) else { return };
        let moved = if placeable(window) {
            let monitors: Vec<_> = event_loop.available_monitors().collect();
            let at = window.current_monitor().and_then(|current| monitors.iter().position(|monitor| *monitor == current));
            match next_monitor(monitors.len(), at).and_then(|index| monitors.get(index)) {
                Some(next) => {
                    window.set_maximized(false);
                    window.set_outer_position(next.position());
                    window.set_maximized(true);
                    Ok(())
                }
                None => Err(crate::popout::ONE_MONITOR.to_owned()),
            }
        } else {
            Err(crate::popout::NO_PLACING.to_owned())
        };
        drop(sender.send(Message::PopOutMoved(token, moved)));
    }

    fn each_window_event(&mut self, which: FullScreen, event: WindowEvent) {
        let popout = which == FullScreen::PopOut;
        let window = if popout { self.popout.as_ref().map(|(window, _)| window) } else { self.window.as_ref() };
        let (Some(window), Some(sender)) = (window, &self.sender) else { return };
        let (window, sender) = (Arc::clone(window), sender.clone());
        let send = |message| drop(sender.send(message));
        if !popout
            && let WindowEvent::KeyboardInput { event: key, .. } = &event
            && let Some(menu) = crate::input::menu_key(&key.logical_key, key.state.is_pressed())
        {
            return send(Message::Events(which, vec![menu]));
        }
        match &event {
            WindowEvent::CloseRequested => return send(Message::Close(which)),
            WindowEvent::Destroyed if popout => return send(Message::Close(which)),
            WindowEvent::RedrawRequested => send(Message::Redraw),
            WindowEvent::Resized(_) => {
                if !popout {
                    send(Message::Maximised(window.is_maximized()));
                }
                if let Some((overlay, _)) = &mut self.overlay
                    && window.fullscreen().is_some()
                {
                    overlay.follow(&window);
                }
                send(Message::Window(which, window_state(&window, false)));
            }
            WindowEvent::Occluded(occluded) => send(Message::Window(which, window_state(&window, *occluded))),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => send(Message::Scale(which, *scale_factor as f32)),
            WindowEvent::Focused(on) => {
                if !*on && self.grab != Grab::Free && self.grab_popout == popout {
                    self.grab(false, popout);
                }
                send(Message::Focused(which, *on));
            }
            WindowEvent::ThemeChanged(theme) if !popout => send(Message::Theme(*theme == winit::window::Theme::Dark)),
            WindowEvent::DroppedFile(path) if !popout => return send(Message::Open(path.clone())),
            WindowEvent::CursorMoved { position, .. } if self.grab == Grab::Warped && self.grab_popout == popout => {
                let middle = centre(&window);
                if let Some(delta) = warped_delta(*position, middle) {
                    send(Message::Events(which, vec![egui::Event::MouseMoved(delta)]));
                    let _ = window.set_cursor_position(middle);
                }
                return;
            }
            _ => {}
        }
        let state = if popout { self.popout.as_mut().map(|(_, state)| state) } else { self.state.as_mut() };
        if let Some(state) = state {
            let _ = state.on_window_event(&window, &event);
            let mut events = std::mem::take(&mut state.egui_input_mut().events);
            mark_keypad(&event, &mut events);
            if !events.is_empty() {
                send(Message::Events(which, events));
            }
        }
    }
}

pub fn ended(run: impl FnOnce() -> Result<(), String>) -> Option<String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(ran) => ran.err(),
        Err(payload) => {
            let said = payload.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
            Some(format!("{STOPPED}: {}", crate::graphics_log::told(&said)))
        }
    }
}

fn answer_arrived(arrived: &mut Vec<crate::instance::Asked>, shell: &mut Shell) -> bool {
    let any = !arrived.is_empty();
    for asked in arrived.drain(..) {
        let takes = shell.takes_recordings();
        if takes && let crate::instance::Arrival::Open(path) = &asked.arrival {
            shell.take_recording(opening(path.clone()));
        }
        asked.answer(takes);
    }
    any
}

fn opening(path: std::path::PathBuf) -> AppEvent {
    if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("json")) {
        AppEvent::Files(app_state::files::FilesEvent::Start(app_state::files::Job::ImportTheme { from: path }))
    } else {
        AppEvent::Open(path)
    }
}

fn refresh_rate(window: &Winit) -> Option<f64> {
    window.current_monitor()?.refresh_rate_millihertz().map(|millihertz| f64::from(millihertz) / 1000.0)
}

fn main_config(surface: &wgpu::Surface<'_>, gpu: &Gpu, (size, vsync): Fit) -> Result<wgpu::SurfaceConfiguration, String> {
    let caps = surface.get_capabilities(&gpu.map.adapter);
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | (caps.usages & (wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST));
    let default = surface.get_default_config(&gpu.map.adapter, size[0].max(1), size[1].max(1)).ok_or("The graphics adapter cannot draw in this window.")?;
    Ok(wgpu::SurfaceConfiguration { usage, format: gpu.format, present_mode: crate::shell::present_mode(vsync), view_formats: vec![], ..default })
}

fn frames(drawable: Drawable, prepared_gpu: crate::gpu_startup::PreparedGpu, inputs: Receiver<Message>, (build, script): (Build, Vec<crate::script::Step>), proxy: &EventLoopProxy<Back>, close: Arc<crate::update_host::CloseCoordinator>) -> Result<(), String> {
    let window = Arc::clone(&drawable.window);
    let mut driver = Driver { proxy: Some(proxy.clone()), actions: script.into(), window: Some(Arc::clone(&window)), ..Driver::default() };
    let (gpu, mut surface) = Gpu::open_for_window(drawable.clone())?;
    let mut instance = gpu.instance().clone();
    dashboard_base::stamps::mark("device ready");
    let mut state = window_state(&window, false);
    let scale = window.scale_factor() as f32;
    let mut shell = build(gpu, prepared_gpu, state.size, scale)?;
    dashboard_base::stamps::mark("shell ready");
    shell.bind_close_coordinator(Arc::clone(&close));
    if !driver.actions.is_empty() {
        shell.enable_trace();
    }
    shell.system_theme(window.theme().is_none_or(|theme| theme == winit::window::Theme::Dark));
    shell.display_rate(refresh_rate(&window));
    let mut turned = Turn::Drawn;
    let mut shown_window = false;
    let mut lost = SurfaceState::default();
    let mut configured = fit_main(&mut surface, &drawable, shell.gpu(), (state.size, shell.vsync()), &mut lost)?;
    let mut last = Instant::now();
    let mut pending = FrameInput { dt: 0.0, clock_held: false, redraw: false, pixels_per_point: scale, events: Vec::new(), app: Vec::new(), focused: true };
    let mut popped: Option<Popped> = None;
    let mut controls = std::collections::VecDeque::new();
    let mut arrived = Vec::new();
    let mut whole_due = false;
    let last_user = std::cell::Cell::new(Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now));
    let mut agents = crate::agent::window::Agents::default();
    let mut turns = || -> Result<(), String> {
    loop {
        let receive = |message: Message, shell: &mut Shell, state: &mut Window, popped: &mut Option<Popped>, controls: &mut std::collections::VecDeque<crate::instance::Control>, arrived: &mut Vec<crate::instance::Asked>, whole_due: &mut bool, pending: &mut FrameInput| match message {
            Message::Events(FullScreen::Main, more) => {
                if more.iter().any(crate::agent::window::user_input) {
                    last_user.set(Instant::now());
                }
                let zoom = shell.interface_zoom();
                pending.events.extend(more.into_iter().map(|event| unzoomed(event, zoom)));
            }
            Message::Control(control) => controls.push_back(control),
            Message::Window(FullScreen::Main, next) => {
                *state = next;
                shell.display_rate(refresh_rate(&window));
            }
            Message::Scale(FullScreen::Main, next) => {
                pending.pixels_per_point = next;
                shell.display_rate(refresh_rate(&window));
            }
            Message::Focused(FullScreen::Main, on) => pending.focused = on,
            Message::Theme(dark) => shell.system_theme(dark),
            Message::Close(FullScreen::Main) => pending.app.push(AppEvent::Leave(Leave::Close)),
            Message::Maximised(on) => shell.window_maximised(on),
            Message::FullScreen(at) => shell.set_full_screen(at),
            Message::Redraw | Message::Wake => pending.redraw = true,
            Message::Read => *whole_due = true,
            Message::Open(path) => pending.app.push(opening(path)),
            Message::Arrived(asked) => arrived.push(asked),
            Message::PopOutMade(token, _) if !shell.popout_awaits(token) => {}
            Message::PopOutMade(token, drawable) => {
                let window = Arc::clone(&drawable.window);
                let made = instance.create_surface(drawable.clone()).map_err(|error| error.to_string()).and_then(|surface| {
                    let (state, scale) = (window_state(&window, false), window.scale_factor() as f32);
                    let mut held = Popped { token, window, drawable, surface, configured: None, state, scale, focused: true, events: Vec::new(), lost: SurfaceState::default() };
                    fit_popout(&mut held, shell.gpu()).map(|()| held)
                });
                match made {
                    Ok(held) => {
                        *popped = Some(held);
                        pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::Made { token }));
                    }
                    Err(why) => {
                        let _ = proxy.send_event(Back::PopOutDrop);
                        pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::NotMade { token, why }));
                    }
                }
                pending.redraw = true;
            }
            Message::PopOutNotMade(token, why) => pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::NotMade { token, why })),
            Message::PopOutMoved(token, Ok(())) => pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::Moved { token })),
            Message::PopOutMoved(token, Err(why)) => pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::NotMoved { token, why })),
            Message::Close(FullScreen::PopOut) => pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::Close)),
            Message::Events(FullScreen::PopOut, more) => {
                if more.iter().any(crate::agent::window::user_input) {
                    last_user.set(Instant::now());
                }
                if let Some(held) = popped.as_mut() {
                    held.events.extend(more);
                }
                pending.redraw = true;
            }
            Message::Window(FullScreen::PopOut, next) => {
                if let Some(held) = popped.as_mut() {
                    held.state = next;
                }
                pending.redraw = true;
            }
            Message::Scale(FullScreen::PopOut, next) => {
                if let Some(held) = popped.as_mut() {
                    held.scale = next;
                }
                pending.redraw = true;
            }
            Message::Focused(FullScreen::PopOut, on) => {
                if let Some(held) = popped.as_mut() {
                    held.focused = on;
                }
            }
        };
        let carried = !pending.events.is_empty() || popped.as_ref().is_some_and(|held| !held.events.is_empty());
        if !carried {
            let answered = answer_arrived(&mut arrived, &mut shell);
            let unfitted = (state.visible() && configured.is_none()) || popped.as_ref().is_some_and(|held| held.state.visible() && held.configured.is_none());
            let waiting = shell.gpu().lost().is_none() && !unfitted && ((!state.visible() && !popped.as_ref().is_some_and(|held| held.state.visible())) || turned == Turn::Idle);
            let longest = shell.next_due().into_iter().chain((driver.wait > 0.0 || !driver.actions.is_empty()).then_some(driver.wait.max(0.0))).fold(LONGEST_WAIT, f64::min);
            let timeout = if !waiting || answered {
                Duration::ZERO
            } else if agents.busy() {
                Duration::from_secs_f64(longest.min(0.05))
            } else if !controls.is_empty() {
                Duration::ZERO
            } else {
                Duration::from_secs_f64(longest)
            };
            let mut take = |message| receive(message, &mut shell, &mut state, &mut popped, &mut controls, &mut arrived, &mut whole_due, &mut pending);
            match inputs.recv_timeout(timeout) {
                Ok(message) => take(message),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            for message in inputs.try_iter() {
                take(message);
            }
        }
        driver.before(&mut shell, &mut pending.app, &mut pending.events, carried)?;
        if pending.app.iter().any(|event| matches!(event, AppEvent::Leave(Leave::Close))) {
            agents.cancel_job();
            controls.clear();
        }
        if !agents.busy() && pending.events.is_empty() && pending.app.is_empty() && let Some(control) = controls.pop_front() {
            if control.request["command"] == "app open" && !shell.takes_recordings() {
                control.finish(crate::instance::closing_reply());
                continue;
            }
            if control.request["handoff"] == true {
                control.progress(crate::instance::taken());
            }
            let (size, ppp, held_focus) = (state.size, pending.pixels_per_point, pending.focused);
            let user_active = || last_user.get().elapsed() < crate::agent::window::USER_QUIET;
            let cancel = Arc::clone(&control.cancel);
            let popout_of = |popped: &Option<Popped>| popped.as_ref().map(|held| crate::popout::PopOutFrame { size: held.state.size, pixels_per_point: held.scale, focused: held.focused, visible: true, maximised: held.window.is_maximized(), events: Vec::new() });
            let popout = std::cell::RefCell::new(popout_of(&popped));
            let mut step = |shell: &mut Shell, _: f64, actions: Vec<AppEvent>, events: Vec<egui::Event>| -> Result<(), String> {
                answer_arrived(&mut arrived, shell);
                for message in inputs.try_iter() {
                    let closing = matches!(message, Message::Close(FullScreen::Main));
                    receive(message, shell, &mut state, &mut popped, &mut controls, &mut arrived, &mut whole_due, &mut pending);
                    if closing {
                        controls.clear();
                        cancel.store(true, std::sync::atomic::Ordering::Release);
                        return Ok(());
                    }
                }
                pending.events.extend(events);
                pending.app.extend(actions);
                let since = last.elapsed();
                if since < crate::measure::FRAME {
                    std::thread::sleep(crate::measure::FRAME - since);
                }
                let dt = frame_elapsed(&mut last, Instant::now());
                driver.wait -= dt;
                let want = (state.size, shell.vsync());
                if state.visible() && configured != Some(want) {
                    configured = fit_main(&mut surface, &drawable, shell.gpu(), want, &mut lost)?;
                }
                let visible = state.visible() && configured.is_some();
                let shown = drawing_state(&state, popped.as_ref());
                let input = pending_frame(&mut pending, dt, true);
                let (stepped, output, texture) = shell.turn(input, &shown, |_| {
                    if !visible {
                        return None;
                    }
                    match surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(texture) | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Some(texture),
                        _ => None,
                    }
                });
                if let Some(texture) = texture {
                    window.pre_present_notify();
                    shell.gpu().queue().present(texture);
                }
                if stepped == Turn::DeviceLost {
                    return Err("the graphics device was lost".to_owned());
                }
                after_frame(shell, output.platform, &mut popped, &mut whole_due, &instance, proxy, &mut pending.app)?;
                popout.replace(popout_of(&popped));
                if output.exit {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                Ok(())
            };
            let mut shoot = |shell: &mut Shell| -> Result<app_capture::Shot, String> {
                let target = crate::headless::Offscreen::new(shell.gpu(), size);
                let shown = Window { minimised: false, occluded: false, size };
                let input = FrameInput { dt: 0.0, clock_held: false, redraw: true, pixels_per_point: ppp, events: Vec::new(), app: Vec::new(), focused: held_focus };
                shell.turn_offscreen(input, &shown, &target.texture);
                target.shot(shell.gpu())
            };
            let mut shoot_popout = |shell: &mut Shell| -> Result<Option<(app_capture::Shot, f32)>, String> {
                let Some(frame) = popout.take() else { return Ok(None) };
                let (target, scale) = (crate::headless::Offscreen::new(shell.gpu(), frame.size), frame.pixels_per_point * shell.interface_zoom());
                if !shell.popout_turn(frame, Some(&target.texture)).drawn {
                    return Err("the popped-out map wasn't drawn".to_owned());
                }
                target.shot(shell.gpu()).map(|shot| Some((shot, scale)))
            };
            let live = crate::agent::window::Live { shell: &mut shell, step: &mut step, shoot: &mut shoot, shoot_popout: &mut shoot_popout, size, scale: ppp, user_active: &user_active, lease: false };
            crate::agent::window::answer(&mut agents, live, control);
            if std::mem::take(&mut shell.agent_stop) {
                agents.stop();
            }
            if shell.exiting() {
                return Ok(());
            }
        }
        shell.agent = agents.active().map(str::to_owned);
        let dt = if carried { 0.0 } else { frame_elapsed(&mut last, Instant::now()) };
        driver.wait -= dt;
        let input = pending_frame(&mut pending, dt, false);
        let want = (state.size, shell.vsync());
        if state.visible() && configured != Some(want) {
            configured = fit_main(&mut surface, &drawable, shell.gpu(), want, &mut lost)?;
        }
        let mut action = SurfaceAction::Draw;
        let main_visible = state.visible() && configured.is_some();
        let shown = drawing_state(&state, popped.as_ref());
        let mut acquired: Option<Acquired> = None;
        let (now_turned, output, texture) = shell.turn(input, &shown, |gpu| {
            if !main_visible {
                return None;
            }
            let (got, then, texture) = acquire(&surface, &mut lost, gpu);
            (acquired, action) = (Some(got), then);
            texture
        });
        turned = now_turned;
        if std::mem::take(&mut shell.agent_stop) {
            agents.stop();
            shell.agent = None;
        }
        if let Some(texture) = texture {
            if let Some(path) = driver.shot.take() {
                crate::headless::write_shot(&shell, &crate::headless::read(shell.gpu(), &texture.texture)?, &path)?;
            }
            window.pre_present_notify();
            shell.gpu().queue().present(texture);
            if !shown_window {
                shown_window = true;
                let _ = proxy.send_event(Back::Show);
            }
        } else if !shown_window && matches!(acquired, Some(Acquired::Occluded)) {
            shown_window = true;
            let _ = proxy.send_event(Back::Show);
        }
        let recycled = if turned != Turn::DeviceLost { shell.take_recycled_gpu() } else { None };
        match turned {
            Turn::DeviceLost => {
                let gpu = Gpu::open_after(shell.gpu())?;
                let (old, prev_shared) = shell.replace_gpu(gpu, None)?;
                let _ = old.device().poll(wgpu::PollType::wait_indefinitely());
                let next_instance = shell.gpu().instance().clone();
                surface = next_instance.create_surface(drawable.clone()).map_err(|error| error.to_string())?;
                configured = fit_main(&mut surface, &drawable, shell.gpu(), (state.size, shell.vsync()), &mut lost)?;
                if let Some(held) = popped.as_mut()
                    && let Err(why) = next_instance.create_surface(held.drawable.clone()).map_err(|error| error.to_string()).and_then(|surface| {
                        held.surface = surface;
                        fit_popout(held, shell.gpu())
                    })
                {
                    pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::Lost { token: held.token, why }));
                    popped = None;
                }
                let old_instance = std::mem::replace(&mut instance, next_instance);
                shell.retire_gpu_async(old, Some(old_instance), prev_shared);
            }
            Turn::Drawn | Turn::Hidden | Turn::Idle if recycled.is_some() => {
                if let SurfaceAction::End(why) = action {
                    return Err(format!("The window can’t be drawn any more: {why}"));
                }
                if let Some((gpu, cache)) = recycled {
                    let (old, prev_shared) = shell.replace_gpu(gpu, cache.as_deref())?;
                    let next_instance = shell.gpu().instance().clone();
                    if matches!(action, SurfaceAction::Recreate) {
                        surface = next_instance.create_surface(drawable.clone()).map_err(|error| error.to_string())?;
                    }
                    configured = fit_main(&mut surface, &drawable, shell.gpu(), (state.size, shell.vsync()), &mut lost)?;
                    if let Some(held) = popped.as_mut()
                        && let Err(why) = fit_popout(held, shell.gpu())
                    {
                        pending.app.push(AppEvent::PopOut(app_state::map::PopOutEvent::Lost { token: held.token, why }));
                        popped = None;
                    }
                    let old_instance = std::mem::replace(&mut instance, next_instance);
                    shell.retire_gpu_async(old, Some(old_instance), prev_shared);
                }
            }
            Turn::Drawn | Turn::Hidden | Turn::Idle => match action {
                SurfaceAction::Draw | SurfaceAction::Skip => {}
                SurfaceAction::DrawThenReconfigure | SurfaceAction::Reconfigure => configured = None,
                SurfaceAction::Recreate => {
                    surface = instance.create_surface(drawable.clone()).map_err(|error| error.to_string())?;
                    configured = None;
                }
                SurfaceAction::End(why) => return Err(format!("The window can’t be drawn any more: {why}")),
            },
        }
        after_frame(&mut shell, output.platform, &mut popped, &mut whole_due, &instance, proxy, &mut pending.app)?;
        if output.exit {
            return Ok(());
        }
    }
    };
    let turned = turns();
    close.leave();
    drop((inputs, controls, arrived, agents));
    std::mem::forget((surface, popped));
    let end = move || {
        let ended = shell.end(pending.app, pending.events);
        shell.leave();
        ended
    };
    #[cfg(windows)]
    let ended = {
        let _ = proxy.send_event(Back::Hide);
        app_update::saving::shown_if_slow(crate::chrome::app_name(), app_state::leaving::CLOSING, end)
    };
    #[cfg(not(windows))]
    let ended = {
        let ended = end();
        let _ = proxy.send_event(Back::Hide);
        ended
    };
    let failures: Vec<String> = [turned, ended].into_iter().filter_map(Result::err).collect();
    if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
}

fn pending_frame(pending: &mut FrameInput, dt: f64, stepped: bool) -> FrameInput {
    let end = if stepped { pending.events.len() } else { crate::input::turn_end(&pending.events) };
    FrameInput {
        dt,
        clock_held: false,
        redraw: std::mem::take(&mut pending.redraw) || stepped,
        pixels_per_point: pending.pixels_per_point,
        events: pending.events.drain(..end).collect(),
        app: std::mem::take(&mut pending.app),
        focused: pending.focused,
    }
}

fn drawing_state(main: &Window, popped: Option<&Popped>) -> Window {
    let popout = popped.filter(|held| held.state.visible());
    let popout_visible = popout.is_some();
    let size = if main.size[0] > 0 && main.size[1] > 0 { main.size } else { popout.map_or(main.size, |held| held.state.size) };
    Window { minimised: main.minimised && !popout_visible, occluded: main.occluded && !popout_visible, size }
}

fn after_frame(shell: &mut Shell, platform: Option<egui::PlatformOutput>, popped: &mut Option<Popped>, whole_due: &mut bool, instance: &wgpu::Instance, proxy: &EventLoopProxy<Back>, app: &mut Vec<AppEvent>) -> Result<(), String> {
    if let Some(platform) = platform {
        let _ = proxy.send_event(Back::Platform(Box::new(platform)));
    }
    if *whole_due
        && let Some(tree) = shell.whole_tree()
    {
        *whole_due = false;
        let _ = proxy.send_event(Back::WholeTree(Box::new(tree)));
    }
    if let Some(held) = popped.as_mut()
        && shell.gpu().lost().is_none()
    {
        popout_turn(shell, held, instance, proxy, app)?;
    }
    for ask in shell.take_window_asks() {
        let _ = proxy.send_event(Back::Window(FullScreen::Main, ask));
    }
    for ask in shell.take_popout_window_asks() {
        let _ = proxy.send_event(Back::Window(FullScreen::PopOut, ask));
    }
    if let Some(pixels) = shell.take_overlay() {
        let _ = proxy.send_event(Back::OverlayPixels(pixels));
    }
    for ask in shell.take_popout() {
        match ask {
            app_state::map::PopOutEffect::Make { token } => drop(proxy.send_event(Back::PopOutMake(token))),
            app_state::map::PopOutEffect::NextMonitor { token } => drop(proxy.send_event(Back::PopOutNext(token))),
            app_state::map::PopOutEffect::Drop { token } => {
                if popped.as_ref().is_some_and(|held| held.token == token) {
                    *popped = None;
                }
                let _ = proxy.send_event(Back::PopOutDrop);
            }
        }
    }
    if let Some(on) = shell.take_grab() {
        let _ = proxy.send_event(Back::Grab(on, shell.grab_in_popout()));
    }
    Ok(())
}

fn acquire(surface: &wgpu::Surface<'_>, state: &mut SurfaceState, gpu: &Gpu) -> (Acquired, SurfaceAction, Option<wgpu::SurfaceTexture>) {
    let current = surface.get_current_texture();
    fetched(current, state, gpu.lost().is_some())
}

pub fn fetched(current: wgpu::CurrentSurfaceTexture, state: &mut SurfaceState, device_lost: bool) -> (Acquired, SurfaceAction, Option<wgpu::SurfaceTexture>) {
    let got = Acquired::of(&current);
    let action = state.after(got, device_lost);
    let texture = match current {
        wgpu::CurrentSurfaceTexture::Success(texture) | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Some(texture),
        _ => None,
    };
    (got, action, texture)
}

fn frame_elapsed(last: &mut Instant, now: Instant) -> f64 {
    now.saturating_duration_since(std::mem::replace(last, now)).as_secs_f64()
}

fn popout_turn(shell: &mut Shell, held: &mut Popped, instance: &wgpu::Instance, proxy: &EventLoopProxy<Back>, app: &mut Vec<AppEvent>) -> Result<(), String> {
    let visible = held.state.visible();
    if visible
        && held.configured != Some(held.state.size)
        && let Err(why) = fit_popout(held, shell.gpu())
    {
        app.push(AppEvent::PopOut(app_state::map::PopOutEvent::Lost { token: held.token, why }));
        return Ok(());
    }
    let (action, texture) = if visible && held.configured.is_some() {
        let (_, action, texture) = acquire(&held.surface, &mut held.lost, shell.gpu());
        (action, texture)
    } else {
        (SurfaceAction::Draw, None)
    };
    let mut out = crate::popout::PopOutOutput::default();
    if shell.gpu().lost().is_none() {
        let end = crate::input::turn_end(&held.events);
        let frame = crate::popout::PopOutFrame { size: held.state.size, pixels_per_point: held.scale, focused: held.focused, visible, maximised: held.window.is_maximized(), events: held.events.drain(..end).collect() };
        out = shell.popout_turn(frame, texture.as_ref().map(|texture| &texture.texture));
        if let Some(texture) = texture
            && out.drawn
        {
            held.window.pre_present_notify();
            shell.gpu().queue().present(texture);
        }
    }
    match action {
        SurfaceAction::Draw | SurfaceAction::Skip => {}
        SurfaceAction::DrawThenReconfigure | SurfaceAction::Reconfigure => held.configured = None,
        SurfaceAction::Recreate => {
            held.surface = instance.create_surface(held.drawable.clone()).map_err(|error| error.to_string())?;
            held.configured = None;
        }
        SurfaceAction::End(why) => app.push(AppEvent::PopOut(app_state::map::PopOutEvent::Lost { token: held.token, why: format!("{}: {why}", crate::map::POPOUT_STOPPED) })),
    }
    if let Some(platform) = out.platform {
        let _ = proxy.send_event(Back::PopOutPlatform(Box::new(platform)));
    }
    Ok(())
}

fn focused_within(mut tree: TreeUpdate) -> TreeUpdate {
    if let Some(top) = &tree.tree
        && !tree.nodes.iter().any(|(id, _)| *id == tree.focus)
    {
        tree.focus = top.root;
    }
    tree
}

pub(crate) fn run(title: String, size: [u32; 2], prepared_gpu: crate::gpu_startup::PreparedGpu, wake: Arc<DeferredWake>, build: Build, script: Vec<crate::script::Step>, arrivals: Option<crate::instance::Arrivals>) -> Result<(), String> {
    let event_loop = EventLoop::<Back>::with_user_event().build().map_err(|error| error.to_string())?;
    let failed = Arc::new(Mutex::new(None));
    let close = Arc::new(crate::update_host::CloseCoordinator::interactive());
    if let Some(arrivals) = &arrivals {
        let (proxy, leaving) = (event_loop.create_proxy(), Arc::clone(&close));
        arrivals.wake_with(move || drop(proxy.send_event(Back::Arrived)));
        arrivals.refuse_when(move || leaving.takes_no_more());
    }
    let mut main = Main { build: Some(build), prepared_gpu: Some(prepared_gpu), wake, script, title, size, window: None, state: None, reader: Reader::default(), sender: None, failed: Arc::clone(&failed), proxy: event_loop.create_proxy(), frame: None, close: Arc::clone(&close), grab: Grab::Free, grab_popout: false, popout: None, overlay: None, arrivals, asked_at: None };
    let ran = event_loop.run_app(&mut main).map_err(|error| error.to_string());
    if let Some(arrivals) = &main.arrivals {
        arrivals.close();
        drop((arrivals.take(), arrivals.take_controls()));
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
fn set_app_icon(hwnd: isize) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ICON_BIG, ICON_SMALL, LoadIconW, SendMessageW, WM_SETICON};
    // SAFETY: a null module name selects our executable even in the dev DLL. Its shared
    // icon resource 1 outlives both windows. The live winit handle belongs to this thread.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let icon = LoadIconW(module, std::ptr::without_provenance(1));
        if !icon.is_null() {
            for size in [ICON_BIG, ICON_SMALL] {
                SendMessageW(hwnd as _, WM_SETICON, size as usize, icon as isize);
            }
        }
    }
}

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
pub(crate) const OS_CLICK_WAYLAND: &str = "os-click has no native driver on Wayland, which gives a client no way to post input to its own window; run the windowed script under X11 (DISPLAY set, WAYLAND_DISPLAY unset)";
#[cfg(target_os = "linux")]
pub(crate) const OS_CLICK_NO_XTEST: &str = "os-click needs the X server's XTEST extension, which this display does not offer";

#[cfg(not(any(windows, target_os = "linux")))]
fn native_click(_: &Winit, _: egui::Pos2) -> Result<(), String> {
    Err("os-click has no native driver on this platform".into())
}

fn unzoomed(event: egui::Event, zoom: f32) -> egui::Event {
    match event {
        egui::Event::PointerMoved(at) => egui::Event::PointerMoved((at.to_vec2() / zoom).to_pos2()),
        egui::Event::PointerButton { pos, button, pressed, modifiers } => egui::Event::PointerButton { pos: (pos.to_vec2() / zoom).to_pos2(), button, pressed, modifiers },
        egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase, modifiers } => egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: delta / zoom,
            phase,
            modifiers,
        },
        other => other,
    }
}
