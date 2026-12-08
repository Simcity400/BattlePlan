#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod commands;
mod fault;
mod flags;
mod host;
mod kit;
mod model;
mod panel;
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
    window: window::PanelWindow,
    model: Model,
    drawn_revision: u64,
}

struct App {
    host: Host,
    proxy: EventLoopProxy<AppEvent>,
    tray: Option<tray::NotifyIcon>,
    panel: Option<Shown>,
    kept: Option<Model>,
    state: panel::State,
    service: Arc<app_update::Service>,
    started: bool,
    clock: Instant,
}

impl App {
    fn placement(&self, event_loop: &ActiveEventLoop, height: f64) -> Option<panel::Placement> {
        let anchor = self.state.anchor.or_else(|| self.tray.as_ref().and_then(tray::NotifyIcon::anchor));
        panel::placement(&window::screens(event_loop), anchor, self.state.at(), (panel::WIDTH, height.clamp(40.0, 4000.0)))
    }

    fn place(&mut self, event_loop: &ActiveEventLoop) {
        let Some(shown) = &self.panel else { return };
        let placed = self.placement(event_loop, shown.window.height());
        self.state.placed = placed.map(|placed| (placed.x, placed.y));
        shown.window.place(placed);
    }

    fn toggle(&mut self, event_loop: &ActiveEventLoop, anchor: Option<panel::Area>) {
        let exists = self.panel.is_some() && !self.state.closing;
        match panel::click(exists, self.state.closed_recently(self.clock.elapsed())) {
            Click::Close => {
                self.state.dismissed = true;
                self.dismiss();
            }
            Click::Open => self.open(event_loop, anchor, false),
            Click::Ignore => {}
        }
    }

    fn open(&mut self, event_loop: &ActiveEventLoop, anchor: Option<panel::Area>, prompted: bool) {
        let visible = self.panel.as_ref().is_some_and(|shown| shown.window.window.is_visible().unwrap_or(false));
        match panel::reopen(self.panel.is_some(), visible) {
            Reopen::Focus => {
                if let Some(shown) = &self.panel {
                    shown.window.window.focus_window();
                }
                return;
            }
            Reopen::Show => {
                self.state.closing = false;
                if let Some(shown) = &self.panel {
                    shown.window.show();
                    self.state.shown = true;
                }
                return;
            }
            Reopen::Build => {}
        }
        let instance = self.state.opened(anchor.or_else(|| self.tray.as_ref().and_then(tray::NotifyIcon::anchor)), prompted);
        let made = window::PanelWindow::open(event_loop, &self.proxy, instance);
        let window = match made {
            Ok(window) => window,
            Err(error) => {
                eprintln!("The recorder panel could not open: {error}");
                self.state.retire(self.clock.elapsed());
                tell("Panel Couldn’t Open", Some("The tray icon opens it again."), &error);
                return;
            }
        };
        let snapshot = self.host.recorder().snapshot();
        let update = self.host.updates().map(|updates| updates.map(|updates| updates.state()));
        let mut model = match self.kept.take() {
            Some(model) => model,
            None => Model::new(model::panel_name(instance), snapshot, prompted, update),
        };
        model.updating = self.host.updating();
        self.host.library().register_panel(&model.panel);
        let first = model.first();
        self.panel = Some(Shown { window, model, drawn_revision: 0 });
        self.place(event_loop);
        self.effects(first);
        if let Some(shown) = &self.panel {
            shown.window.show();
            self.state.shown = true;
        }
        self.host.recorder().panel_opened(&self.host);
        self.list();
    }

    fn dismiss(&mut self) {
        if self.state.dismissing() {
            if let Some(shown) = &self.panel {
                shown.window.window.set_visible(false);
            }
            return;
        }
        self.destroy();
    }

    fn destroy(&mut self) {
        let Some(shown) = self.panel.take() else { return };
        let dismissed = self.state.retire(self.clock.elapsed());
        let instance = shown.window.instance;
        drop(shown.window);
        self.host.library().close(&shown.model.panel);
        if self.state.requests > 0 {
            self.kept = Some(shown.model);
        }
        self.host.recorder().panel_closed(&self.host, instance, dismissed);
    }

    fn close_self(&mut self) {
        let Some(shown) = &self.panel else { return };
        let instance = shown.window.instance;
        if self.host.recorder().dismiss(instance, shown.model.snapshot.revision) {
            self.destroy();
        }
    }

    fn picker(&self) -> Option<Arc<winit::window::Window>> {
        self.panel.as_ref().map(|shown| Arc::clone(&shown.window.window))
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
                Effect::PromptSeen(prompt) => {
                    if let Some(shown) = &self.panel {
                        self.host.recorder().prompt_seen(shown.window.instance, prompt);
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
        if let Some(shown) = &self.panel {
            shown.window.window.request_redraw();
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let Some(shown) = &mut self.panel else { return };
        let (out, resized, delay) = shown.window.redraw(&shown.model, now_ms());
        shown.drawn_revision = shown.model.snapshot.revision;
        let revision = shown.drawn_revision;
        let escape = shown.window.escape_pressed();
        let acted = shown.window.acted();
        if out.focused {
            shown.model.focus = None;
        }
        if out.drag {
            let _ = shown.window.window.drag_window();
        }
        let mut effects = Vec::new();
        if acted {
            effects.extend(shown.model.act(model::Act::PromptSeen, revision));
        }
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
        if let Some(delay) = delay.filter(|delay| !delay.is_zero()) {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + delay));
        }
        let changed = !effects.is_empty();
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
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;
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
                if let Some(model) = self.model() {
                    let effects = model.status(*snapshot);
                    self.effects(effects);
                }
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
            AppEvent::Open { prompted } => self.open(event_loop, None, prompted),
            AppEvent::Toggle(anchor) => self.toggle(event_loop, anchor),
            AppEvent::Menu(item) => {
                let (recorder, host) = (Arc::clone(self.host.recorder()), self.host.clone());
                match item {
                    tray::Item::Open => self.open(event_loop, None, false),
                    tray::Item::Start => recorder.record(),
                    tray::Item::Save => recorder.save(&host),
                    tray::Item::Discard => recorder.ask_discard(&host),
                    tray::Item::Quit => recorder.quit(&host),
                }
            }
            AppEvent::Update(state) => {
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
                    if let Some(shown) = &self.panel {
                        shown.window.window.focus_window();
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
                if let Some(shown) = &mut self.panel
                    && shown.window.window.id() == event.window_id
                {
                    shown.window.access(event.window_event);
                }
            }
            AppEvent::Exit => {
                self.host.cancel_updates();
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(shown) = &mut self.panel else { return };
        if shown.window.window.id() != id {
            return;
        }
        shown.window.event(&event);
        match event {
            WindowEvent::RedrawRequested => self.frame(event_loop),
            WindowEvent::CloseRequested => {
                self.state.dismissed = true;
                self.dismiss();
            }
            WindowEvent::Focused(true) => self.state.focused = true,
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
            self.redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.panel.is_none() {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn main() {
    let first = std::env::args_os().nth(1);
    if first.is_some_and(|arg| arg == replay_settings::recorder_settings::STARTED_WITH_REPLAY) && startup::held_by_a_job() {
        return;
    }
    if app_update::refused_during_setup(app_update::recorder_name()) {
        return;
    }
    let Some(_instance) = startup::single_instance() else {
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
    agent::serve(host.clone());
    let mut app = App { host: host.clone(), proxy, tray: Some(tray), panel: None, kept: None, state: panel::State::default(), service, started: false, clock: Instant::now() };
    if let Err(error) = event_loop.run_app(&mut app) {
        eprintln!("BattlePlan Recorder’s window loop stopped: {error}");
    }
    app.panel = None;
    app.tray = None;
    recorder.exit_requested(&host);
    exiting.done.wait_serving_sent_messages();
}
