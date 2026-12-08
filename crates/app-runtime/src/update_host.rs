use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use app_state::app::{App, AppEvent};
use app_state::leaving::{Leave, Leaving, LeavingEvent};
use app_state::settings::Channel as SettingsChannel;
use app_state::update::{Found, UpdateEffect, UpdateEvent};
#[cfg(windows)]
use app_state::update::Offer;
use replay_settings::exit::{Exit, What};

const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const DRAIN_LIMIT: Duration = Duration::from_secs(5);
const UNRESPONSIVE: &str = "BattlePlan isn’t responding, so it can’t say whether its changes are saved. Try again once it responds.";
const FINISHING_SAVE: &str = "BattlePlan is finishing saving before closing.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftStatus {
    Clean,
    Unsaved,
    Unknown,
}

enum CloseRequest {
    Query(mpsc::Sender<Option<String>>),
    CloseForUpdate(mpsc::Sender<Result<(), String>>),
    CheckDrafts { id: u64, answer: Box<dyn FnOnce(DraftStatus) + Send> },
    ForceExit,
}

#[cfg(not(windows))]
struct DoneSignal(AtomicBool);

#[cfg(not(windows))]
impl DoneSignal {
    fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    fn set(&self) {
        self.0.store(true, Ordering::Release);
    }

    fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

pub struct CloseCoordinator {
    exit: &'static Exit,
    interactive: bool,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    requests: Mutex<VecDeque<CloseRequest>>,
    committed: AtomicBool,
    finished: AtomicBool,
    draft_query: AtomicU64,
    #[cfg(windows)]
    done: app_update::session::Done,
    #[cfg(windows)]
    custom_server: Mutex<Option<Arc<app_update::control::Server>>>,
    #[cfg(windows)]
    serves_global_pipe: AtomicBool,
    #[cfg(not(windows))]
    done: DoneSignal,
}

impl CloseCoordinator {
    pub fn interactive() -> Self {
        Self::with_exit(&replay_settings::exit::EXIT, true)
    }

    pub fn headless() -> Self {
        Self::with_exit(&replay_settings::exit::EXIT, false)
    }

    pub fn with_exit(exit: &'static Exit, interactive: bool) -> Self {
        Self {
            exit,
            interactive,
            wake: Mutex::new(None),
            requests: Mutex::new(VecDeque::new()),
            committed: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            draft_query: AtomicU64::new(0),
            #[cfg(windows)]
            done: app_update::session::Done::new().expect("Windows session-end event creation failed"),
            #[cfg(windows)]
            custom_server: Mutex::new(None),
            #[cfg(windows)]
            serves_global_pipe: AtomicBool::new(false),
            #[cfg(not(windows))]
            done: DoneSignal::new(),
        }
    }

    pub fn exit(&self) -> &'static Exit {
        self.exit
    }

    pub fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        *self.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake);
    }

    #[cfg(windows)]
    pub fn set_custom_server(&self, server: Arc<app_update::control::Server>) {
        *self.custom_server.lock().unwrap_or_else(PoisonError::into_inner) = Some(server);
    }

    #[cfg(windows)]
    pub fn mark_global_pipe(&self) {
        self.serves_global_pipe.store(true, Ordering::Release);
    }

    fn notify_frame(&self) {
        if let Some(wake) = self.wake.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            wake();
        }
    }

    fn push(&self, request: CloseRequest) {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner).push_back(request);
        self.notify_frame();
    }

    pub fn has_pending(&self) -> bool {
        !self.requests.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    pub fn committed(&self) -> bool {
        self.committed.load(Ordering::Acquire)
    }

    pub fn is_done(&self) -> bool {
        self.done.is_set()
    }

    pub fn query(&self) -> Option<String> {
        if self.committed.load(Ordering::Acquire) {
            return self.exit.held().map(|_| FINISHING_SAVE.to_owned());
        }
        let (tx, rx) = mpsc::channel();
        self.push(CloseRequest::Query(tx));
        match rx.recv_timeout(QUERY_TIMEOUT) {
            Ok(reason) => reason,
            Err(_) if self.committed.load(Ordering::Acquire) => {
                self.exit.held().map(|_| FINISHING_SAVE.to_owned())
            }
            Err(_) => Some(UNRESPONSIVE.to_owned()),
        }
    }

    pub fn close_for_update(&self) -> Result<(), String> {
        if self.committed.load(Ordering::Acquire) && self.exit.sealed() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel();
        self.push(CloseRequest::CloseForUpdate(tx));
        match rx.recv_timeout(CLOSE_TIMEOUT) {
            Ok(result) => result,
            Err(_) if self.committed.load(Ordering::Acquire) && self.exit.sealed() => Ok(()),
            Err(_) => Err(UNRESPONSIVE.to_owned()),
        }
    }

    pub fn install(&self, launch: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let receipt = self.exit.admit(What::Install).map_err(|error| error.to_string())?;
        let result = launch();
        if result.is_ok() {
            self.exit.seal();
            drop(receipt);
            self.committed.store(true, Ordering::Release);
            self.push(CloseRequest::ForceExit);
        }
        result
    }

    pub fn write_preference(&self, path: &Path, bytes: &[u8]) -> io::Result<Option<String>> {
        let receipt = self.exit.admit(What::Change)?;
        Ok(receipt.replace(path, |out| io::Write::write_all(out, bytes))?.warning)
    }

    pub fn request_draft_check(&self, answer: Box<dyn FnOnce(DraftStatus) + Send>) {
        let id = self.draft_query.fetch_add(1, Ordering::AcqRel) + 1;
        self.push(CloseRequest::CheckDrafts { id, answer });
    }

    pub fn retire_draft_checks(&self) {
        self.draft_query.fetch_add(1, Ordering::AcqRel);
    }

    pub fn commit_session_end(&self) {
        self.exit.seal();
        self.committed.store(true, Ordering::Release);
        self.push(CloseRequest::ForceExit);
    }

    pub fn poll(&self, app: &mut App, shell_exit: &mut bool) {
        loop {
            let next = self.requests.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
            let Some(request) = next else { break };
            match request {
                CloseRequest::ForceExit => {
                    self.exit.seal();
                    self.committed.store(true, Ordering::Release);
                    *shell_exit = true;
                }
                CloseRequest::Query(tx) => {
                    let busy = busy_reason(app, self.exit, *shell_exit || self.committed.load(Ordering::Acquire));
                    let _ = tx.send(busy);
                }
                CloseRequest::CloseForUpdate(tx) => {
                    let answer = evaluate_close(app, self.exit, &self.committed, shell_exit);
                    let _ = tx.send(answer);
                }
                CloseRequest::CheckDrafts { id, answer } => {
                    if id == self.draft_query.load(Ordering::Acquire) {
                        let status = if !app.unsaved().is_empty() || app.prompt().is_some() {
                            DraftStatus::Unsaved
                        } else {
                            DraftStatus::Clean
                        };
                        answer(status);
                    }
                }
            }
        }
    }

    pub fn finish_shutdown(&self) {
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        self.exit.seal();
        self.committed.store(true, Ordering::Release);
        #[cfg(windows)]
        {
            if self.interactive {
                app_update::saving::wait_until_empty(
                    app_update::app_name(),
                    &self.exit.notices(),
                    &|limit| self.exit.empty_within(limit),
                    &|| self.exit.held().map(saving_reason),
                    &|| self.done.awaited(),
                );
            } else {
                let _ = self.exit.empty_within(DRAIN_LIMIT);
            }
            if let Some(server) = self.custom_server.lock().unwrap_or_else(PoisonError::into_inner).take() {
                server.stop();
            }
            if self.serves_global_pipe.load(Ordering::Acquire) {
                app_update::control::stop();
            }
        }
        #[cfg(not(windows))]
        {
            let _ = self.interactive;
            let _ = self.exit.empty_within(DRAIN_LIMIT);
        }
        self.done.set();
    }
}

#[cfg(windows)]
fn saving_reason(held: What) -> &'static str {
    match held {
        What::Install => "Starting the update before BattlePlan closes…",
        What::Export => "Saving the export before BattlePlan closes…",
        _ => "Saving your changes before BattlePlan closes…",
    }
}

fn busy_reason(app: &App, exit: &Exit, committed: bool) -> Option<String> {
    if committed || matches!(app.leaving(), Leaving::Going { .. }) {
        return exit.held().map(|_| FINISHING_SAVE.to_owned());
    }
    if let Some(prompt) = app.prompt() {
        return Some(if prompt.detail.is_empty() { prompt.title.to_owned() } else { prompt.detail });
    }
    if !matches!(app.leaving(), Leaving::Staying) {
        return Some(app_state::leaving::LEAVING_NOW.to_owned());
    }
    let unsaved = app.unsaved();
    if !unsaved.is_empty() {
        return Some(unsaved.detail());
    }
    if exit.held().is_some() {
        return Some(replay_settings::exit::BUSY.to_owned());
    }
    None
}

fn evaluate_close(app: &mut App, exit: &'static Exit, committed: &AtomicBool, shell_exit: &mut bool) -> Result<(), String> {
    if (*shell_exit || matches!(app.leaving(), Leaving::Going { kind: Leave::Close, .. })) && exit.sealed() {
        committed.store(true, Ordering::Release);
        *shell_exit = true;
        return Ok(());
    }
    if let Some(prompt) = app.prompt() {
        let detail = if prompt.detail.is_empty() { prompt.title.to_owned() } else { prompt.detail };
        return Err(detail);
    }
    if !matches!(app.leaving(), Leaving::Staying) {
        return Err(app_state::leaving::LEAVING_NOW.to_owned());
    }
    let unsaved = app.unsaved();
    if !unsaved.is_empty() {
        return Err(format!("{} Save or discard them in BattlePlan, then run setup again.", unsaved.detail()));
    }
    let receipt = exit.admit(What::Install).map_err(|error| error.to_string())?;
    let _ = app.step(AppEvent::Leave(Leave::Close));
    if matches!(app.leaving(), Leaving::Going { kind: Leave::Close, .. }) {
        exit.seal();
        drop(receipt);
        committed.store(true, Ordering::Release);
        *shell_exit = true;
        Ok(())
    } else {
        drop(receipt);
        let reason = app.prompt().map(|prompt| prompt.detail).filter(|detail| !detail.is_empty()).unwrap_or_else(|| {
            let unsaved = app.unsaved();
            if unsaved.is_empty() {
                "BattlePlan has unsaved changes. Save or discard them in BattlePlan, then run setup again.".to_owned()
            } else {
                format!("{} Save or discard them in BattlePlan, then run setup again.", unsaved.detail())
            }
        });
        let _ = app.step(AppEvent::Leaving(LeavingEvent::Stay));
        Err(reason)
    }
}

#[cfg(windows)]
pub struct PipeHost(pub Arc<CloseCoordinator>);

#[cfg(windows)]
impl app_update::Host for PipeHost {
    fn busy(&self) -> Option<String> {
        self.0.query()
    }

    fn install(&self, launch: app_update::Launch) -> Result<(), String> {
        self.0.install(launch)
    }

    fn close_for_update(&self) -> Result<(), String> {
        self.0.close_for_update()
    }

    fn write_preference(&self, path: &Path, bytes: &[u8]) -> io::Result<Option<String>> {
        self.0.write_preference(path, bytes)
    }
}

#[cfg(windows)]
pub struct SessionEnding(pub Arc<CloseCoordinator>);

#[cfg(windows)]
impl app_update::session::Ending for SessionEnding {
    fn commit(&self) {
        self.0.commit_session_end();
    }

    fn done(&self) -> &app_update::session::Done {
        &self.0.done
    }

    fn saving(&self) -> Option<&'static str> {
        self.0.exit.held().map(saving_reason)
    }

    fn check_drafts(&self, answer: Box<dyn FnOnce(app_update::session::Drafts) + Send>) {
        self.0.request_draft_check(Box::new(move |status| {
            let drafts = match status {
                DraftStatus::Clean => app_update::session::Drafts::Clean,
                DraftStatus::Unsaved => app_update::session::Drafts::Unsaved,
                DraftStatus::Unknown => app_update::session::Drafts::Unknown,
            };
            answer(drafts);
        }));
    }

    fn retire_drafts(&self) {
        self.0.retire_draft_checks();
    }
}

#[cfg(windows)]
pub fn follow_window(window: &winit::window::Window, coordinator: Arc<CloseCoordinator>) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
        && let Err(error) = app_update::session::follow(handle.hwnd.get(), Arc::new(SessionEnding(coordinator)))
    {
        eprintln!("BattlePlan can’t hear Windows end the session, so sign-out or shutdown may not wait for saves: {error}");
    }
}

#[cfg(not(windows))]
pub fn follow_window(_window: &winit::window::Window, _coordinator: Arc<CloseCoordinator>) {}

pub trait UpdateBackend: Send + Sync + 'static {
    fn disabled(&self) -> Option<String>;
    fn load_channel(&self) -> Result<Option<SettingsChannel>, String>;
    fn save_channel(&self, channel: SettingsChannel) -> Result<Option<String>, String>;
    fn check(&self, channel: SettingsChannel) -> Result<Found, String>;
    fn download(&self, progress: Box<dyn Fn(u8) + Send + Sync>) -> Result<Option<String>, String>;
    fn install(&self) -> Result<(), String>;
}

#[cfg(not(windows))]
struct DisabledBackend(String);

#[cfg(not(windows))]
impl UpdateBackend for DisabledBackend {
    fn disabled(&self) -> Option<String> {
        Some(self.0.clone())
    }

    fn load_channel(&self) -> Result<Option<SettingsChannel>, String> {
        Ok(None)
    }

    fn save_channel(&self, _channel: SettingsChannel) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn check(&self, _channel: SettingsChannel) -> Result<Found, String> {
        Ok(Found::Disabled { why: self.0.clone() })
    }

    fn download(&self, _progress: Box<dyn Fn(u8) + Send + Sync>) -> Result<Option<String>, String> {
        Err(self.0.clone())
    }

    fn install(&self) -> Result<(), String> {
        Err(self.0.clone())
    }
}

#[cfg(windows)]
fn to_update_channel(channel: SettingsChannel) -> app_update::Channel {
    match channel {
        SettingsChannel::Stable => app_update::Channel::Stable,
        SettingsChannel::Nightly => app_update::Channel::Nightly,
    }
}

#[cfg(windows)]
fn from_update_channel(channel: app_update::Channel) -> SettingsChannel {
    match channel {
        app_update::Channel::Stable => SettingsChannel::Stable,
        app_update::Channel::Nightly => SettingsChannel::Nightly,
    }
}

#[cfg(windows)]
struct WindowsBackend {
    data_dir: PathBuf,
    coordinator: Arc<CloseCoordinator>,
    updates: Option<Arc<app_update::Updates>>,
    progress_sink: Arc<Mutex<Option<Box<dyn Fn(u8) + Send + Sync>>>>,
    disabled_reason: Option<String>,
}

#[cfg(windows)]
impl WindowsBackend {
    fn new(data_dir: PathBuf, coordinator: Arc<CloseCoordinator>, serve_pipe: bool) -> Self {
        let disabled_reason = app_update::Build::current().disabled().map(str::to_owned);
        let progress_sink: Arc<Mutex<Option<Box<dyn Fn(u8) + Send + Sync>>>> = Arc::new(Mutex::new(None));
        let host: Arc<dyn app_update::Host> = Arc::new(PipeHost(Arc::clone(&coordinator)));
        let service = if serve_pipe {
            coordinator.mark_global_pipe();
            Some(app_update::prepare_in(app_update::Role::Dashboard, host, data_dir.clone()))
        } else {
            app_update::test_feed_active().then(|| app_update::prepare_unserved(app_update::Role::Dashboard, host, data_dir.clone()))
        };
        let updates = if let Some(service) = service {
            let sink = Arc::clone(&progress_sink);
            service
                .start_manual(move |state| {
                    if let Some(percent) = state.download_percent {
                        let clamped = percent.floor().clamp(0.0, 100.0) as u8;
                        if let Some(callback) = sink.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                            callback(clamped);
                        }
                    }
                })
                .ok()
        } else {
            None
        };
        Self { data_dir, coordinator, updates, progress_sink, disabled_reason }
    }
}

#[cfg(windows)]
impl UpdateBackend for WindowsBackend {
    fn disabled(&self) -> Option<String> {
        self.disabled_reason.clone()
    }

    fn load_channel(&self) -> Result<Option<SettingsChannel>, String> {
        app_update::load_in(&self.data_dir).map(|found| found.map(from_update_channel))
    }

    fn save_channel(&self, channel: SettingsChannel) -> Result<Option<String>, String> {
        if let Some(updates) = &self.updates
            && updates.state().enabled
        {
            return updates.set_channel(to_update_channel(channel)).map(|state| state.channel_warning);
        }
        app_update::save_in(&self.data_dir, to_update_channel(channel), |path, bytes| {
            self.coordinator.write_preference(path, bytes)
        })
    }

    fn check(&self, channel: SettingsChannel) -> Result<Found, String> {
        if let Some(why) = &self.disabled_reason {
            return Ok(Found::Disabled { why: why.clone() });
        }
        let Some(updates) = &self.updates else {
            return Err("The update service didn’t start.".to_owned());
        };
        let target = to_update_channel(channel);
        if updates.state().channel != target {
            updates.set_channel(target)?;
        }
        let state = updates.check_now()?;
        match state.status {
            app_update::Status::Disabled => Ok(Found::Disabled {
                why: state.message.unwrap_or_else(|| "Updates are disabled in this build.".to_owned()),
            }),
            app_update::Status::Available | app_update::Status::Downloaded => {
                let version = state.available_version.or(state.downloaded_version).unwrap_or_else(|| state.current_version.to_owned());
                let offer = if state.downgrade { Offer::Downgrade } else { Offer::Update };
                Ok(Found::Available { version, offer })
            }
            _ => Ok(Found::UpToDate { version: state.current_version.to_owned() }),
        }
    }

    fn download(&self, progress: Box<dyn Fn(u8) + Send + Sync>) -> Result<Option<String>, String> {
        if let Some(why) = &self.disabled_reason {
            return Err(why.clone());
        }
        let Some(updates) = &self.updates else {
            return Err("The update service didn’t start.".to_owned());
        };
        *self.progress_sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
        let result = updates.download_now();
        *self.progress_sink.lock().unwrap_or_else(PoisonError::into_inner) = None;
        result.map(|_| None)
    }

    fn install(&self) -> Result<(), String> {
        if let Some(why) = &self.disabled_reason {
            return Err(why.clone());
        }
        let Some(updates) = &self.updates else {
            return Err("The update service didn’t start.".to_owned());
        };
        updates.install()
    }
}

pub fn initial_disabled() -> Option<String> {
    #[cfg(windows)]
    {
        app_update::Build::current().disabled().map(str::to_owned)
    }
    #[cfg(not(windows))]
    {
        Some(crate::shell::UPDATES_NOT_BUILT.to_owned())
    }
}

pub fn load_shared_channel(data_dir: &Path) -> Option<SettingsChannel> {
    #[cfg(windows)]
    {
        app_update::load_in(data_dir).ok().flatten().map(from_update_channel)
    }
    #[cfg(not(windows))]
    {
        let _ = data_dir;
        None
    }
}

pub struct UpdateHost {
    data_dir: PathBuf,
    wake: Arc<dyn Fn() + Send + Sync>,
    coordinator: Arc<CloseCoordinator>,
    backend: Arc<dyn UpdateBackend>,
    events: Arc<Mutex<VecDeque<UpdateEvent>>>,
}

impl UpdateHost {
    pub fn headless(data_dir: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let coordinator = Arc::new(CloseCoordinator::headless());
        coordinator.set_wake(Arc::clone(&wake));
        #[cfg(windows)]
        let backend: Arc<dyn UpdateBackend> = Arc::new(WindowsBackend::new(data_dir.clone(), Arc::clone(&coordinator), false));
        #[cfg(not(windows))]
        let backend: Arc<dyn UpdateBackend> = Arc::new(DisabledBackend(crate::shell::UPDATES_NOT_BUILT.to_owned()));
        Self { data_dir, wake, coordinator, backend, events: Arc::new(Mutex::new(VecDeque::new())) }
    }

    pub fn with_backend(
        data_dir: PathBuf,
        wake: Arc<dyn Fn() + Send + Sync>,
        coordinator: Arc<CloseCoordinator>,
        backend: Arc<dyn UpdateBackend>,
    ) -> Self {
        coordinator.set_wake(Arc::clone(&wake));
        Self { data_dir, wake, coordinator, backend, events: Arc::new(Mutex::new(VecDeque::new())) }
    }

    pub fn bind_interactive(&mut self, coordinator: Arc<CloseCoordinator>) {
        coordinator.set_wake(Arc::clone(&self.wake));
        self.coordinator = Arc::clone(&coordinator);
        #[cfg(windows)]
        {
            self.backend = Arc::new(WindowsBackend::new(self.data_dir.clone(), coordinator, true));
        }
        #[cfg(not(windows))]
        {
            let _ = &self.data_dir;
            self.backend = Arc::new(DisabledBackend(crate::shell::UPDATES_NOT_BUILT.to_owned()));
        }
    }

    pub fn disabled(&self) -> Option<String> {
        self.backend.disabled()
    }

    pub fn coordinator(&self) -> &Arc<CloseCoordinator> {
        &self.coordinator
    }

    pub fn has_pending(&self) -> bool {
        !self.events.lock().unwrap_or_else(PoisonError::into_inner).is_empty() || self.coordinator.has_pending()
    }

    pub fn take_events(&self) -> Vec<UpdateEvent> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect()
    }

    pub fn sync_channel(&self, channel: SettingsChannel) {
        let backend = Arc::clone(&self.backend);
        let _ = std::thread::Builder::new().name("update channel".into()).spawn(move || {
            if let Err(error) = backend.save_channel(channel) {
                eprintln!("The shared update channel couldn’t be saved: {error}");
            }
        });
    }

    pub fn handle(&self, effect: UpdateEffect, channel: SettingsChannel) {
        let backend = Arc::clone(&self.backend);
        let events = Arc::clone(&self.events);
        let wake = Arc::clone(&self.wake);
        let push_events = Arc::clone(&events);
        let push_wake = Arc::clone(&wake);
        let push = move |event: UpdateEvent| {
            push_events.lock().unwrap_or_else(PoisonError::into_inner).push_back(event);
            push_wake();
        };
        let spawned = std::thread::Builder::new().name("update worker".into()).spawn(move || match effect {
            UpdateEffect::Check { token } => {
                let effective = backend.load_channel().ok().flatten().unwrap_or(channel);
                let reply = match backend.check(effective) {
                    Ok(found) => UpdateEvent::Checked { token, found },
                    Err(why) => UpdateEvent::NotChecked { token, why },
                };
                push(reply);
            }
            UpdateEffect::Download { token } => {
                let progress_events = Arc::clone(&events);
                let progress_wake = Arc::clone(&wake);
                let progress = Box::new(move |percent: u8| {
                    progress_events.lock().unwrap_or_else(PoisonError::into_inner).push_back(UpdateEvent::Progress { token, percent });
                    progress_wake();
                });
                let reply = match backend.download(progress) {
                    Ok(blocked) => UpdateEvent::Downloaded { token, blocked },
                    Err(why) => UpdateEvent::NotDownloaded { token, why },
                };
                push(reply);
            }
            UpdateEffect::Install { token } => {
                if let Err(why) = backend.install() {
                    push(UpdateEvent::NotInstalled { token, why });
                }
            }
        });
        if let Err(error) = spawned {
            let reply = match effect {
                UpdateEffect::Check { token } => UpdateEvent::NotChecked { token, why: format!("The update worker didn’t start: {error}") },
                UpdateEffect::Download { token } => UpdateEvent::NotDownloaded { token, why: format!("The update worker didn’t start: {error}") },
                UpdateEffect::Install { token } => UpdateEvent::NotInstalled { token, why: format!("The update worker didn’t start: {error}") },
            };
            self.events.lock().unwrap_or_else(PoisonError::into_inner).push_back(reply);
            (self.wake)();
        }
    }

    pub fn poll_close_requests(&self, app: &mut App, shell_exit: &mut bool) {
        self.coordinator.poll(app, shell_exit);
    }

    pub fn shutdown(&self) {
        self.coordinator.finish_shutdown();
    }
}
