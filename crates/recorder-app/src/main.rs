#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static ALLOCATOR: engine_heap::SegmentHeap = engine_heap::SegmentHeap;

mod agent;
mod commands;
mod dev;
mod fault;
mod flags;
mod host;
mod kit;
mod model;
mod panel;
mod reach;
mod recordings;
mod snapshot;
mod startup;
mod targets;
mod tightening;
mod tray;
mod updates;
mod view;
mod window;
mod words;
mod worker;

use host::{AppEvent, Host};
use model::{Effect, Model, Work};
use panel::{Click, Reopen};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::WindowId,
};

struct Exiting {
    done: app_update::session::Done,
    proxy: OnceLock<Mutex<EventLoopProxy<AppEvent>>>,
}

fn start_exit_worker() -> std::io::Result<&'static Exiting> {
    static EXITING: OnceLock<Exiting> = OnceLock::new();
    let done = app_update::session::Done::new()?;
    let exiting: &'static Exiting = EXITING.get_or_init(|| Exiting { done, proxy: OnceLock::new() });
    std::thread::Builder::new().name("quitting".into()).spawn(move || {
        let exit = &replay_settings::exit::EXIT;
        exit.wait_sealed();
        tightening::leave();
        app_update::saving::wait_until_empty(app_update::recorder_name(), &exit.notices(), &|limit| exit.empty_within(limit), &|| exit.held().map(worker::saving), &|| exiting.done.awaited());
        app_update::control::stop();
        exiting.done.set();
        let Some(proxy) = exiting.proxy.get() else { std::process::exit(0) };
        if proxy.lock().unwrap_or_else(PoisonError::into_inner).send_event(AppEvent::Exit).is_err() {
            std::process::exit(0);
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
        std::process::exit(0);
    })?;
    Ok(exiting)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as u64).unwrap_or(0)
}

fn tell(title: &str, recovery: Option<&str>, details: &dyn std::fmt::Display) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW};
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let text = match recovery {
        Some(recovery) => format!("{title}\n\n{recovery}\n\nDetails: {details}"),
        None => format!("{title}\n\nDetails: {details}"),
    };
    let (text, caption) = (wide(&text), wide(app_update::recorder_name()));
    // SAFETY: both strings are valid and outlive the modal call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONWARNING) };
}

struct Shown {
    model: Model,
    drawn_revision: u64,
}

struct App {
    host: Host,
    proxy: EventLoopProxy<AppEvent>,
    tray: Option<tray::NotifyIcon>,
    window: Option<window::PanelWindow>,
    panel: Option<Shown>,
    kept: Option<Model>,
    state: panel::State,
    service: Arc<app_update::Service>,
    started: bool,
    clock: Instant,
    launch: panel::Launch,
    latest: snapshot::Snapshot,
    alerts: panel::Alerts,
    clicked: Option<u32>,
}

const FULLSCREEN_CHECK: std::time::Duration = std::time::Duration::from_secs(1);
const ANIMATION_FRAME: std::time::Duration = std::time::Duration::from_micros(16_667);

fn ticks() -> u32 {
    // SAFETY: reads the system tick count; no arguments.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }
}

impl App {
    fn placement(&self, event_loop: &ActiveEventLoop, (width, height): (f64, f64)) -> Option<panel::Placement> {
        let anchor = self.state.anchor.or_else(|| self.tray.as_ref().and_then(tray::NotifyIcon::anchor));
        panel::placement(&window::screens(event_loop), anchor, self.state.at(), (width, height.clamp(40.0, 4000.0)))
    }

    fn place(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.as_ref().filter(|_| self.panel.is_some()) else { return };
        let placed = self.placement(event_loop, (window.width(), window.height()));
        self.state.placed = placed.map(|placed| (placed.x, placed.y));
        window.place(placed);
    }

    fn visible(&self) -> bool {
        self.panel.is_some() && self.window.as_ref().is_some_and(window::PanelWindow::visible)
    }

    fn built(&mut self, event_loop: &ActiveEventLoop) -> Result<&mut window::PanelWindow, String> {
        if self.window.is_none() {
            let began = Instant::now();
            self.window = Some(window::PanelWindow::open(event_loop, &self.proxy, self.state.instance)?);
            eprintln!("The recorder panel’s window was built in {} ms.", began.elapsed().as_millis());
        }
        self.window.as_mut().ok_or_else(|| "The recorder panel’s window wasn’t built.".to_owned())
    }

    fn toggle(&mut self, event_loop: &ActiveEventLoop, anchor: Option<panel::Area>, clicked: u32) {
        let exists = self.visible() && !self.state.closing;
        match panel::click(exists, self.state.closed_recently(self.clock.elapsed())) {
            Click::Close => {
                self.state.dismissed = true;
                self.dismiss();
            }
            Click::Open => {
                self.clicked = Some(clicked);
                self.open(event_loop, anchor, false, true);
            }
            Click::Ignore => {}
        }
    }

    fn open(&mut self, event_loop: &ActiveEventLoop, anchor: Option<panel::Area>, prompted: bool, activate: bool) {
        if activate {
            self.alerts.touched();
        }
        match panel::reopen(self.panel.is_some(), self.visible()) {
            Reopen::Focus => {
                if activate && let Some(window) = &self.window {
                    window.focus();
                }
                return;
            }
            Reopen::Show => {
                self.state.closing = false;
                self.reveal(event_loop, activate);
                return;
            }
            Reopen::Build => {}
        }
        let instance = self.state.opened(anchor.or_else(|| self.tray.as_ref().and_then(tray::NotifyIcon::anchor)), prompted);
        match self.built(event_loop) {
            Ok(window) => window.instance = instance,
            Err(error) => {
                eprintln!("The recorder panel could not open: {error}");
                self.state.retire(self.clock.elapsed());
                tell("Panel Couldn’t Open", Some("The tray icon opens it again."), &error);
                return;
            }
        }
        let update = self.host.updates().map(|updates| updates.map(|updates| updates.state()));
        let model = match self.kept.take() {
            Some(mut model) => {
                model.status(self.latest.clone());
                model
            }
            None => Model::new(model::panel_name(instance), self.latest.clone(), prompted, update),
        };
        self.host.library().register_panel(&model.panel);
        let first = model.first();
        self.panel = Some(Shown { model, drawn_revision: 0 });
        self.reveal(event_loop, activate);
        self.effects(first);
        self.host.recorder().panel_opened(&self.host);
        self.list();
    }

    fn alert_open(&mut self, event_loop: &ActiveEventLoop) {
        if !self.visible() {
            if self.latest.phase == snapshot::Phase::Saved && let Some(model) = &mut self.kept {
                model.view = model::View::Main;
            }
            self.open(event_loop, None, false, false);
            self.alerts.opened_by_alert();
        }
    }

    fn reveal(&mut self, event_loop: &ActiveEventLoop, activate: bool) {
        self.place(event_loop);
        self.frame(event_loop);
        if let Some(window) = &self.window {
            window.show(activate);
            self.state.shown = true;
        }
        self.frame(event_loop);
        if let Some(clicked) = self.clicked.take() {
            eprintln!("The recorder panel was on screen {} ms after the tray click.", ticks().wrapping_sub(clicked));
        }
    }

    fn off_thread(&self, name: &str, work: impl FnOnce() + Send + 'static) {
        if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
            eprintln!("BattlePlan Recorder couldn’t start {name}: {error}");
        }
    }

    fn dismiss(&mut self) {
        if self.state.dismissing() {
            if let Some(window) = &self.window {
                window.hide();
            }
            return;
        }
        self.destroy();
    }

    fn hide(&mut self, keep: bool) {
        self.state.dismissed = true;
        if keep
            && self.state.requests == 0
            && let Some(shown) = self.panel.take()
        {
            self.retire(shown, true);
            return;
        }
        self.dismiss();
    }

    fn destroy(&mut self) {
        let Some(shown) = self.panel.take() else { return };
        let keep = self.state.requests > 0;
        self.retire(shown, keep);
    }

    fn retire(&mut self, shown: Shown, keep: bool) {
        let instance = self.state.instance;
        let dismissed = self.state.retire(self.clock.elapsed());
        if let Some(window) = &self.window {
            window.hide();
        }
        self.host.library().close(&shown.model.panel);
        if keep {
            self.kept = Some(shown.model);
        }
        self.host.recorder().panel_closed(&self.host, instance, dismissed);
    }

    fn close_self(&mut self) {
        let Some(shown) = &self.panel else { return };
        if self.host.recorder().dismiss(self.state.instance, shown.model.snapshot.revision) {
            self.destroy();
        }
    }

    fn picker(&self) -> Option<Arc<winit::window::Window>> {
        self.window.as_ref().filter(|_| self.panel.is_some()).map(|window| Arc::clone(&window.window))
    }

    fn run(&mut self, work: Work) {
        let Some(owner) = self.panel.as_ref().map(|shown| shown.model.panel.clone()).or_else(|| self.kept.as_ref().map(|model| model.panel.clone())) else { return };
        let picks = matches!(&work, Work::Save(save) if save.picks());
        let counted = matches!(work, Work::Save(_));
        if counted {
            self.state.requests += 1;
        }
        if picks {
            self.state.dialog = true;
        }
        let parent = if picks { self.picker() } else { None };
        let host = self.host.clone();
        let spawned = std::thread::Builder::new().name("recorder-panel-action".into()).spawn(move || {
            let pick = |title: &str, start: &Path| -> Option<PathBuf> {
                let mut dialog = rfd::FileDialog::new().set_title(title);
                if let Some(parent) = &parent {
                    dialog = dialog.set_parent(&**parent);
                }
                if let Ok(directory) = start.canonicalize()
                    && directory.is_dir()
                {
                    dialog = dialog.set_directory(directory);
                }
                dialog.pick_folder()
            };
            let reply = model::run(work, &host, Some(&pick));
            host.send(AppEvent::Reply(owner, Box::new(reply)));
        });
        if let Err(error) = spawned {
            eprintln!("A panel action couldn’t start: {error}");
            if counted {
                self.state.requests -= 1;
            }
            self.state.dialog &= !picks;
        }
    }

    fn effects(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Run(work) => self.run(work),
                Effect::Close => self.close_self(),
                Effect::Hide { keep } => self.hide(keep),
                Effect::PromptSeen(prompt) => {
                    if self.panel.is_some() {
                        self.host.recorder().prompt_seen(self.state.instance, prompt);
                    }
                }
            }
        }
    }

    fn list(&mut self) {
        if !self.state.shown {
            return;
        }
        let work = self.panel.as_mut().and_then(|shown| shown.model.take_listing());
        if let Some(work) = work {
            self.run(work);
        }
    }

    fn model(&mut self) -> Option<&mut Model> {
        match &mut self.panel {
            Some(shown) => Some(&mut shown.model),
            None => self.kept.as_mut(),
        }
    }

    fn redraw(&mut self) {
        if let Some(window) = self.window.as_ref().filter(|_| self.panel.is_some()) {
            window.window.request_redraw();
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(shown), Some(window)) = (&mut self.panel, &mut self.window) else { return };
        let (out, resized, delay) = window.redraw(&shown.model, now_ms());
        shown.drawn_revision = shown.model.snapshot.revision;
        let revision = shown.drawn_revision;
        let escape = window.escape_pressed();
        let acted = window.acted();
        if out.focused {
            shown.model.focus = None;
        }
        if out.drag {
            let _ = window.window.drag_window();
        }
        let mut effects = Vec::new();
        if acted {
            effects.extend(shown.model.act(model::Act::PromptSeen, revision));
            self.alerts.touched();
        }
        let view_changed = escape || !out.acts.is_empty();
        for act in out.acts {
            effects.extend(shown.model.act(act, revision));
        }
        if escape {
            effects.extend(shown.model.act(model::Act::Escape, revision));
        }
        let closes = shown.model.closes_itself();
        let minute = shown.model.prompting().then(|| std::time::Duration::from_millis(words::until_next_minute(shown.model.snapshot.started_at, now_ms())));
        let delay = match (delay.filter(|delay| *delay < std::time::Duration::from_secs(3600)), minute) {
            (Some(delay), Some(minute)) => Some(delay.min(minute)),
            (delay, minute) => delay.or(minute),
        };
        if let Some(delay) = delay {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + delay.max(ANIMATION_FRAME)));
        }
        let changed = view_changed || !effects.is_empty();
        if resized.is_some() {
            self.place(event_loop);
        }
        self.effects(effects);
        self.list();
        if closes {
            self.close_self();
        } else if changed || resized.is_some() {
            self.redraw();
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;
        match self.launch {
            panel::Launch::Shown => self.open(event_loop, None, false, true),
            panel::Launch::Quiet => {
                if let Err(error) = self.built(event_loop) {
                    eprintln!("The recorder panel’s window will be built when it first opens: {error}");
                }
            }
        }
        let (service, host) = (Arc::clone(&self.service), self.host.clone());
        let spawned = std::thread::Builder::new().name("update start".into()).spawn(move || {
            let publisher = host.clone();
            let started = service.start(move |state| publisher.send(AppEvent::Update(Box::new(state))));
            let state = started.as_ref().ok().map(|updates| updates.state());
            host.updates_started(started);
            if let Some(state) = state {
                host.send(AppEvent::Update(Box::new(state)));
            }
        });
        if let Err(error) = spawned {
            eprintln!("BattlePlan Recorder couldn’t start its update checks: {error}");
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Status(snapshot) => {
                let alert = self.alerts.raise(&snapshot, panel::exclusive_fullscreen());
                self.latest.clone_from(&snapshot);
                if let Some(model) = self.model() {
                    let effects = model.status(*snapshot);
                    self.effects(effects);
                }
                match alert {
                    Some(panel::Alert::Panel) => self.alert_open(event_loop),
                    Some(panel::Alert::Notification(problem)) => {
                        if let Some(tray) = &self.tray {
                            tray.notify(&match &problem.reason {
                                Some(reason) => format!("{}. {reason}", problem.title),
                                None => problem.title.clone(),
                            });
                        }
                        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + FULLSCREEN_CHECK));
                    }
                    None if self.alerts.resolved(&self.latest) && self.visible() => self.destroy(),
                    None => {}
                }
                self.list();
                self.redraw();
            }
            AppEvent::ShowSaved(path) => {
                if !self.visible() && !self.state.closing && self.alerts.saved(&self.latest, path, panel::exclusive_fullscreen()) {
                    self.alert_open(event_loop);
                }
            }
            AppEvent::Recordings => {
                if let Some(model) = self.model() {
                    model.recordings_changed();
                }
                self.list();
            }
            AppEvent::Settings => {
                if let Some(model) = self.model() {
                    let effects = model.settings_used();
                    self.effects(effects);
                }
            }
            AppEvent::Tray => {
                let wanted = self.host.tray().clone();
                if let Some(tray) = &self.tray {
                    tray.follow(&wanted);
                }
            }
            AppEvent::Open { prompted } => self.open(event_loop, None, prompted, true),
            AppEvent::Toggle(anchor, clicked) => self.toggle(event_loop, anchor, clicked),
            AppEvent::Menu(tray::Item::Show) => self.open(event_loop, None, false, true),
            AppEvent::Menu(item) => {
                let (recorder, host) = (Arc::clone(self.host.recorder()), self.host.clone());
                self.off_thread("recorder-tray-menu", move || match item {
                    tray::Item::Start => recorder.record(),
                    tray::Item::Save => recorder.save(&host),
                    tray::Item::Discard => recorder.ask_discard(&host),
                    tray::Item::Quit => recorder.quit(&host),
                    tray::Item::OpenBattlePlan => {
                        if let Err(fault) = commands::open_replay(None) {
                            eprintln!("BattlePlan couldn’t open: {:?}", fault.details);
                        }
                    }
                    tray::Item::Show => {}
                });
            }
            AppEvent::Update(state) => {
                if let Some(model) = self.model() {
                    model.updated(*state);
                }
                self.redraw();
            }
            AppEvent::Reply(owner, reply) => {
                let saved = matches!(*reply, model::Reply::Saved { .. });
                let picked = matches!(&*reply, model::Reply::Saved { save, .. } if save.picks());
                if picked {
                    self.state.dialog = false;
                    if let Some(window) = self.window.as_ref().filter(|_| self.panel.is_some()) {
                        window.focus();
                    }
                }
                if let Some(model) = self.model().filter(|model| model.panel == owner) {
                    let effects = model.reply(*reply);
                    self.effects(effects);
                }
                if saved && self.state.answered() {
                    self.destroy();
                }
                if saved && self.state.requests == 0 && self.panel.is_none() {
                    self.kept = None;
                }
                self.list();
                self.redraw();
            }
            AppEvent::Access(event) => {
                if let Some(window) = &mut self.window
                    && window.window.id() == event.window_id
                {
                    window.access(event.window_event);
                }
            }
            AppEvent::Fonts => {
                if let Some(window) = &self.window {
                    window.refont();
                }
            }
            AppEvent::Exit => {
                self.host.cancel_updates();
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = &mut self.window else { return };
        if window.window.id() != id {
            return;
        }
        if !matches!(event, WindowEvent::RedrawRequested) {
            window.event(&event);
        }
        if self.panel.is_none() {
            return;
        }
        match event {
            WindowEvent::RedrawRequested => self.frame(event_loop),
            WindowEvent::CloseRequested => {
                self.state.dismissed = true;
                self.dismiss();
            }
            WindowEvent::Focused(true) => {
                self.state.focused = true;
                self.alerts.touched();
            }
            WindowEvent::Focused(false) => {
                if self.state.focus_lost() {
                    self.dismiss();
                }
            }
            WindowEvent::Moved(position) => self.state.moved_to((position.x, position.y)),
            WindowEvent::ScaleFactorChanged { .. } => self.place(event_loop),
            _ => {}
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        if let winit::event::StartCause::ResumeTimeReached { .. } = cause {
            event_loop.set_control_flow(ControlFlow::Wait);
            if self.alerts.waiting() && self.alerts.released(panel::exclusive_fullscreen()) {
                self.alert_open(event_loop);
            }
            self.redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.panel.is_none() {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
        if self.alerts.waiting() {
            let check = Instant::now() + FULLSCREEN_CHECK;
            match event_loop.control_flow() {
                ControlFlow::WaitUntil(at) if at <= check => {}
                _ => event_loop.set_control_flow(ControlFlow::WaitUntil(check)),
            }
        }
    }
}

fn main() {
    content_reader_layers::disk_cache::clear_after_ended_programs(platform::meter::ended);
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|first| first == "dev") {
        std::process::exit(i32::from(dev::run(args.collect())));
    }
    engine_heap::return_freed_memory_promptly();
    let _ = rayon::ThreadPoolBuilder::new().num_threads(2).build_global();
    let first = std::env::args_os().nth(1);
    if first.as_ref().is_some_and(|arg| arg == replay_settings::recorder_settings::STARTED_WITH_REPLAY) && startup::held_by_a_job() {
        return;
    }
    let launch = panel::launch(first.as_deref());
    if app_update::refused_during_setup(app_update::recorder_name()) {
        return;
    }
    let Some(_instance) = startup::single_instance() else {
        if launch == panel::Launch::Shown && !tray::show_running() {
            eprintln!("BattlePlan Recorder is already running, but its tray icon didn’t answer.");
        }
        return;
    };
    startup::mark_start_with_windows();
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
    // SAFETY: raises only this thread, which owns the tray icon and the panel and otherwise sleeps.
    if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } == 0 {
        eprintln!("The tray’s thread keeps normal priority: {}", std::io::Error::last_os_error());
    }
    let exiting = match start_exit_worker() {
        Ok(exiting) => exiting,
        Err(error) => {
            eprintln!("BattlePlan Recorder couldn’t start, because the thread that quits it in order didn’t start: {error}");
            std::process::exit(2);
        }
    };
    let event_loop = match EventLoop::<AppEvent>::with_user_event().build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            tell("BattlePlan Recorder Couldn’t Start", None, &error);
            std::process::exit(2);
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let _ = exiting.proxy.set(Mutex::new(proxy.clone()));
    let recorder = Arc::new(worker::Recorder::default());
    let sender = Mutex::new(proxy.clone());
    let host = Host::new(Box::new(move |event| drop(sender.lock().unwrap_or_else(PoisonError::into_inner).send_event(event))), Arc::clone(&recorder));
    let tray_sender = proxy.clone();
    let tray = match tray::NotifyIcon::create(Box::new(move |event| drop(tray_sender.send_event(event)))) {
        Ok(tray) => tray,
        Err(error) => {
            tell("Tray Icon Unavailable", None, &error);
            std::process::exit(2);
        }
    };
    let service = Arc::new(app_update::prepare(app_update::Role::Recorder, Arc::new(updates::Host(Arc::clone(&recorder)))));
    if let Err(error) = app_update::session::watch(Arc::new(worker::SessionEnding(host.clone(), &exiting.done)), app_update::recorder_name()) {
        eprintln!("BattlePlan Recorder can’t hear Windows end the session, so a sign-out or shutdown may not wait for its recording to be saved: {error}");
    }
    if let Err(error) = recorder.start(host.clone()) {
        tell("Recording Couldn’t Start", None, &error);
        std::process::exit(2);
    }
    agent::serve(host.clone());
    let mut app = App {
        host: host.clone(),
        proxy,
        tray: Some(tray),
        window: None,
        panel: None,
        kept: None,
        state: panel::State::default(),
        service,
        started: false,
        clock: Instant::now(),
        launch,
        latest: recorder.snapshot(),
        alerts: panel::Alerts::default(),
        clicked: None,
    };
    if let Err(error) = event_loop.run_app(&mut app) {
        eprintln!("BattlePlan Recorder’s window loop stopped: {error}");
    }
    app.panel = None;
    app.window = None;
    app.tray = None;
    recorder.exit_requested(&host);
    exiting.done.wait_serving_sent_messages();
}
