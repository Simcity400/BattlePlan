#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod fault;
mod flags;
mod host;
mod kit;
mod model;
mod panel;
mod popup;
mod recordings;
#[cfg(test)]
mod shots;
mod snapshot;
mod startup;
mod targets;
mod tray;
mod updates;
mod view;
mod window;
mod words;
mod worker;

use host::{AppEvent, Host};
use model::{Effect, Model, Work};
use panel::{Click, Reopen};
use snapshot::Snapshot;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::WindowId,
};

const SCREEN_CHECK: Duration = Duration::from_secs(2);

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

fn screen() -> popup::Screen {
    use windows_sys::Win32::UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    let mut state = 0;
    // SAFETY: the call writes one value into the local it is given.
    let read = unsafe { SHQueryUserNotificationState(&raw mut state) } >= 0;
    if read && [QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE, QUNS_BUSY].contains(&state) { popup::Screen::Fullscreen } else { popup::Screen::Clear }
}

struct Shown {
    model: Model,
    drawn_revision: u64,
    first: bool,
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
    launch: startup::Launch,
    clock: Instant,
    snapshot: Snapshot,
    update: Option<app_update::UpdateState>,
    popup: popup::Popup,
    alert: Option<popup::Alert>,
    minimised: bool,
}

impl App {
    fn placement(&self, event_loop: &ActiveEventLoop, height: f64) -> Option<panel::Placement> {
        let anchor = self.state.anchor.or_else(|| self.tray.as_ref().and_then(tray::NotifyIcon::anchor));
        panel::placement(&window::screens(event_loop), anchor, self.state.at(), (panel::WIDTH, height.clamp(40.0, 4000.0)))
    }

    fn place(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = &self.window else { return };
        let placed = self.placement(event_loop, window.height());
        self.state.placed = placed.map(|placed| (placed.x, placed.y));
        if let Some(window) = &self.window {
            window.place(placed);
        }
    }

    fn visible(&self) -> bool {
        self.panel.is_some() && self.window.as_ref().is_some_and(|window| window.window.is_visible().unwrap_or(false))
    }

    fn toggle(&mut self, event_loop: &ActiveEventLoop, anchor: Option<panel::Area>) {
        if self.minimised {
            self.restore();
            return;
        }
        let exists = self.panel.is_some() && !self.state.closing;
        match panel::click(exists, self.state.closed_recently(self.clock.elapsed())) {
            Click::Close => {
                self.state.dismissed = true;
                self.dismiss();
            }
            Click::Open => self.open(event_loop, anchor, false, false),
            Click::Ignore => {}
        }
    }

    fn restore(&mut self) {
        self.minimised = false;
        if let Some(window) = &self.window {
            window.restore();
        }
    }

    fn ensure_window(&mut self, event_loop: &ActiveEventLoop) -> bool {
        if self.window.is_some() {
            return true;
        }
        match window::PanelWindow::build(event_loop, &self.proxy) {
            Ok(window) => {
                self.window = Some(window);
                true
            }
            Err(error) => {
                eprintln!("The recorder panel could not be made: {error}");
                false
            }
        }
    }

    fn open(&mut self, event_loop: &ActiveEventLoop, anchor: Option<panel::Area>, prompted: bool, quiet: bool) {
        if self.minimised && !quiet {
            self.restore();
            return;
        }
        if !self.ensure_window(event_loop) {
            self.state.retire(self.clock.elapsed());
            tell("Panel Couldn’t Open", Some("The tray icon opens it again."), &"the window or its graphics couldn’t be made");
            return;
        }
        match panel::reopen(self.panel.is_some(), self.visible()) {
            Reopen::Focus => {
                if let (Some(window), false) = (&self.window, quiet) {
                    window.window.focus_window();
                }
                return;
            }
            Reopen::Show => {
                self.state.closing = false;
                if let Some(window) = &self.window {
                    if quiet { window.show_quietly() } else { window.show() }
                    self.state.shown = true;
                }
                return;
            }
            Reopen::Build => {}
        }
        let instance = self.state.opened(anchor.or_else(|| self.tray.as_ref().and_then(tray::NotifyIcon::anchor)), prompted);
        let mut model = match self.kept.take() {
            Some(mut model) if model.compact == prompted => {
                model.reopened();
                model
            }
            _ => Model::new(model::panel_name(instance), self.snapshot.clone(), prompted, self.update.clone().map(Ok)),
        };
        model.updating = self.host.updating();
        self.host.library().register_panel(&model.panel);
        self.panel = Some(Shown { model, drawn_revision: 0, first: true });
        self.place(event_loop);
        if let Some(window) = &self.window {
            if quiet { window.show_quietly() } else { window.show() }
            self.state.shown = true;
        }
    }

    fn dismiss(&mut self) {
        if self.state.dismissing() {
            if let Some(window) = &self.window {
                window.window.set_visible(false);
            }
            return;
        }
        self.destroy();
    }

    fn destroy(&mut self) {
        let Some(shown) = self.panel.take() else { return };
        let dismissed = self.state.retire(self.clock.elapsed());
        if let Some(window) = &self.window {
            window.window.set_visible(false);
            window.settle();
        }
        self.popup.closed();
        self.host.library().close(&shown.model.panel);
        self.kept = Some(shown.model);
        self.host.recorder().panel_closed(&self.host, self.state.instance, dismissed);
    }

    fn close_self(&mut self) {
        let Some(shown) = &self.panel else { return };
        if self.host.recorder().dismiss(self.state.instance, shown.model.snapshot.revision) {
            self.destroy();
        }
    }

    fn minimise(&mut self) {
        self.minimised = true;
        if let Some(window) = &self.window {
            window.minimise();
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
                Effect::Dismiss => {
                    self.state.dismissed = true;
                    self.close_self();
                }
                Effect::Minimise => self.minimise(),
                Effect::PromptSeen(prompt) => {
                    if self.panel.is_some() {
                        self.host.recorder().prompt_seen(self.state.instance, prompt);
                    }
                }
            }
        }
    }

    fn list(&mut self) {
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
        if let (Some(window), Some(_)) = (&self.window, &self.panel) {
            window.window.request_redraw();
        }
    }

    fn follow_alert(&mut self, event_loop: &ActiveEventLoop) {
        let open = self.visible();
        match self.popup.follow(self.alert.as_ref(), screen(), open) {
            Some(popup::Step::Open) => self.open(event_loop, None, false, true),
            Some(popup::Step::Toast) => {
                if let (Some(tray), Some(alert)) = (&self.tray, &self.alert) {
                    tray.notify(&alert.title, self.snapshot.name.as_deref().unwrap_or(app_update::recorder_name()));
                }
            }
            Some(popup::Step::Close) => {
                self.state.dismissed = false;
                self.dismiss();
            }
            None => {}
        }
    }

    fn open_battleplan(&self) {
        let spawned = std::thread::Builder::new().name("open battleplan".into()).spawn(|| {
            if let Err(fault) = commands::open_replay(None) {
                eprintln!("BattlePlan couldn’t open: {:?}", fault.details);
            }
        });
        if let Err(error) = spawned {
            eprintln!("BattlePlan couldn’t open: {error}");
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(window), Some(shown)) = (&mut self.window, &mut self.panel) else { return };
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
        let first = std::mem::take(&mut shown.first);
        if first {
            effects.extend(shown.model.first_drawn());
        }
        if acted {
            effects.extend(shown.model.act(model::Act::PromptSeen, revision));
            if self.popup.auto_opened() {
                self.popup.touched();
                window.settle();
                window.window.focus_window();
            }
        }
        for act in out.acts {
            effects.extend(shown.model.act(act, revision));
        }
        if escape {
            effects.extend(shown.model.act(model::Act::Escape, revision));
        }
        let closes = shown.model.closes_itself();
        let minute = shown.model.prompting().then(|| Duration::from_millis(words::until_next_minute(shown.model.snapshot.started_at, now_ms())));
        let delay = match (delay.filter(|delay| *delay < Duration::from_secs(3600)), minute) {
            (Some(delay), Some(minute)) => Some(delay.min(minute)),
            (delay, minute) => delay.or(minute),
        };
        if let Some(delay) = delay.filter(|delay| !delay.is_zero()) {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + delay));
        }
        let changed = !effects.is_empty();
        if first {
            self.host.recorder().panel_opened(&self.host);
        }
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
        self.ensure_window(event_loop);
        if let Err(error) = startup::keep_startup_quiet() {
            eprintln!("Start with Windows couldn’t be made quiet: {error}");
        }
        if self.launch == startup::Launch::User {
            self.open(event_loop, None, false, false);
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
                if snapshot.revision >= self.snapshot.revision {
                    self.snapshot = (*snapshot).clone();
                    self.alert = popup::alert(&self.snapshot);
                }
                if let Some(model) = self.model() {
                    let effects = model.status(*snapshot);
                    self.effects(effects);
                }
                self.follow_alert(event_loop);
                self.list();
                self.redraw();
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
            AppEvent::Open { prompted } => self.open(event_loop, None, prompted, false),
            AppEvent::Toggle(anchor) => self.toggle(event_loop, anchor),
            AppEvent::Menu(item) => {
                let (recorder, host) = (Arc::clone(self.host.recorder()), self.host.clone());
                match item {
                    tray::Item::Show => self.open(event_loop, None, false, false),
                    tray::Item::OpenBattlePlan => self.open_battleplan(),
                    tray::Item::Start => recorder.record(),
                    tray::Item::Save => recorder.save(&host),
                    tray::Item::Discard => recorder.ask_discard(&host),
                    tray::Item::Quit => recorder.quit(&host),
                }
            }
            AppEvent::Update(state) => {
                if self.update.as_ref().is_none_or(|known| known.revision <= state.revision) {
                    self.update = Some((*state).clone());
                }
                if let Some(model) = self.model() {
                    model.updated(*state);
                }
                self.redraw();
            }
            AppEvent::Updating(updating) => {
                if let Some(model) = self.model() {
                    model.updating = updating;
                }
                self.redraw();
            }
            AppEvent::Reply(owner, reply) => {
                let saved = matches!(*reply, model::Reply::Saved { .. });
                let picked = matches!(&*reply, model::Reply::Saved { save, .. } if save.picks());
                if picked {
                    self.state.dialog = false;
                    if let (Some(window), Some(_)) = (&self.window, &self.panel) {
                        window.window.focus_window();
                    }
                }
                if let Some(model) = self.model().filter(|model| model.panel == owner) {
                    let effects = model.reply(*reply);
                    self.effects(effects);
                }
                if saved && self.state.answered() {
                    self.destroy();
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
        window.event(&event);
        match event {
            WindowEvent::RedrawRequested => self.frame(event_loop),
            WindowEvent::CloseRequested => {
                self.state.dismissed = true;
                self.dismiss();
            }
            WindowEvent::Focused(true) => {
                if self.minimised && window.restored() {
                    self.minimised = false;
                }
                self.state.focused = true;
            }
            WindowEvent::Focused(false) => {
                if !self.minimised && !window.minimised() && self.state.focus_lost() {
                    self.dismiss();
                }
            }
            WindowEvent::Resized(size) if self.minimised && size.width > 0 && window.restored() => {
                self.minimised = false;
            }
            WindowEvent::Moved(position) => self.state.moved_to((position.x, position.y)),
            WindowEvent::ScaleFactorChanged { .. } => self.place(event_loop),
            _ => {}
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        if let winit::event::StartCause::ResumeTimeReached { .. } = cause {
            event_loop.set_control_flow(ControlFlow::Wait);
            self.follow_alert(event_loop);
            self.redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.popup.deferred() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + SCREEN_CHECK));
        } else if self.panel.is_none() {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn main() {
    let first = std::env::args_os().nth(1);
    if first.as_deref().is_some_and(|arg| arg == replay_settings::recorder_settings::STARTED_WITH_REPLAY) && startup::held_by_a_job() {
        return;
    }
    if app_update::refused_during_setup(app_update::recorder_name()) {
        return;
    }
    let launch = startup::launch(first.as_deref());
    let Some(_instance) = startup::single_instance() else {
        if launch == startup::Launch::User && !tray::show_running() {
            eprintln!("BattlePlan Recorder is already running, but its tray icon didn’t answer.");
        }
        return;
    };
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
    let snapshot = recorder.snapshot();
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
        launch,
        clock: Instant::now(),
        snapshot,
        update: None,
        popup: popup::Popup::default(),
        alert: None,
        minimised: false,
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
