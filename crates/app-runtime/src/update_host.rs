use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, mpsc};
use std::time::Duration;

use app_state::app::{App, AppEffect, AppEvent};
use app_state::document::{Persisted, Save};
use app_state::leaving::{Leave, Leaving, LeavingEvent};
use app_state::settings::{Channel as SettingsChannel, Settings};
use app_state::update::{Found, Offer, UpdateEffect, UpdateEvent};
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
    CloseForUpdate { decision: Arc<OnceLock<Result<(), String>>>, ready: mpsc::Sender<()> },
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
        self.close_for_update_within(CLOSE_TIMEOUT)
    }

    pub fn close_for_update_within(&self, timeout: Duration) -> Result<(), String> {
        if self.committed.load(Ordering::Acquire) && self.exit.sealed() {
            return Ok(());
        }
        let decision = Arc::new(OnceLock::new());
        let (ready, wait) = mpsc::channel();
        self.push(CloseRequest::CloseForUpdate { decision: Arc::clone(&decision), ready });
        let _ = wait.recv_timeout(timeout);
        decision.get_or_init(|| {
            if self.committed() && self.exit.sealed() { Ok(()) } else { Err(UNRESPONSIVE.to_owned()) }
        }).clone()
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

    #[must_use = "a refused close can still request a campaign notes save"]
    pub fn poll(&self, app: &mut App, shell_exit: &mut bool) -> Vec<AppEffect> {
        let mut effects = Vec::new();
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
                CloseRequest::CloseForUpdate { decision, ready } => {
                    let _ = decision.get_or_init(|| evaluate_close(app, self.exit, &self.committed, shell_exit, &mut effects));
                    let _ = ready.send(());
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
        effects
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

fn evaluate_close(app: &mut App, exit: &'static Exit, committed: &AtomicBool, shell_exit: &mut bool, effects: &mut Vec<AppEffect>) -> Result<(), String> {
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
    effects.extend(app.step(AppEvent::Leave(Leave::Close)).effects());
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
        effects.extend(app.step(AppEvent::Leaving(LeavingEvent::Stay)).effects());
        Err(reason)
    }
}

pub struct PipeHost(pub Arc<CloseCoordinator>);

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
    fn save_channel(&self, channel: SettingsChannel) -> Result<Option<String>, String>;
    fn check(&self) -> Result<Found, String>;
    fn download(&self, progress: Box<dyn Fn(u8) + Send + Sync>) -> Result<Option<String>, String>;
    fn install(&self) -> Result<(), String>;
}

fn to_update_channel(channel: SettingsChannel) -> app_update::Channel {
    match channel {
        SettingsChannel::Stable => app_update::Channel::Stable,
        SettingsChannel::Nightly => app_update::Channel::Nightly,
    }
}

fn from_update_channel(channel: app_update::Channel) -> SettingsChannel {
    match channel {
        app_update::Channel::Stable => SettingsChannel::Stable,
        app_update::Channel::Nightly => SettingsChannel::Nightly,
    }
}

type ProgressSink = Arc<Mutex<Option<Box<dyn Fn(u8) + Send + Sync>>>>;

struct ServiceBackend {
    data_dir: PathBuf,
    coordinator: Arc<CloseCoordinator>,
    updates: Option<Arc<app_update::Updates>>,
    progress_sink: ProgressSink,
    disabled_reason: Option<String>,
}

impl ServiceBackend {
    fn new(data_dir: PathBuf, coordinator: Arc<CloseCoordinator>, serve_pipe: bool) -> Self {
        let disabled_reason = app_update::disabled();
        let progress_sink: ProgressSink = Arc::new(Mutex::new(None));
        let host: Arc<dyn app_update::Host> = Arc::new(PipeHost(Arc::clone(&coordinator)));
        let service = if serve_pipe {
            #[cfg(windows)]
            coordinator.mark_global_pipe();
            Some(app_update::prepare_in(app_update::Role::Dashboard, host, data_dir.clone()))
        } else {
            app_update::test_feed_active().then(|| app_update::prepare_unserved(app_update::Role::Dashboard, host, data_dir.clone()))
        };
        let updates = service.and_then(|service| {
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
        });
        Self { data_dir, coordinator, updates, progress_sink, disabled_reason }
    }

    fn running(&self) -> Result<&Arc<app_update::Updates>, String> {
        if let Some(why) = &self.disabled_reason {
            return Err(why.clone());
        }
        self.updates.as_ref().ok_or_else(|| "The update service didn’t start.".to_owned())
    }
}

impl UpdateBackend for ServiceBackend {
    fn disabled(&self) -> Option<String> {
        self.disabled_reason.clone()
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

    fn check(&self) -> Result<Found, String> {
        if let Some(why) = &self.disabled_reason {
            return Ok(Found::Disabled { why: why.clone() });
        }
        let state = self.running()?.check()?;
        match state.status {
            app_update::Status::NoStableRelease => Ok(Found::NoStableRelease),
            app_update::Status::Disabled => Ok(Found::Disabled {
                why: state.message.unwrap_or_else(|| "Updates are disabled in this build.".to_owned()),
            }),
            app_update::Status::Available | app_update::Status::Downloaded => {
                let version = state.available_version.or(state.downloaded_version).unwrap_or_else(|| state.current_version.to_owned());
                let offer = if state.downgrade { Offer::Downgrade } else { Offer::Update };
                let notes = state.releases.into_iter().map(|release| app_state::update::ReleaseNote {
                    version: release.version,
                    date: release.date,
                    changes: release.changes,
                    more: release.more,
                    highlights: release.highlights.map(|highlights| highlights.into_iter().map(|highlight| app_state::update::ReleaseHighlight {
                        label: highlight.label,
                        detail: highlight.detail,
                    }).collect()),
                    pulls: release.pulls.into_iter().map(|pull| (pull.number, pull.title)).collect(),
                }).collect();
                Ok(Found::AvailableWithNotes { version, offer, notes })
            }
            _ => Ok(Found::UpToDate { version: state.current_version.to_owned() }),
        }
    }

    fn download(&self, progress: Box<dyn Fn(u8) + Send + Sync>) -> Result<Option<String>, String> {
        let updates = self.running()?;
        *self.progress_sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
        let result = updates.download();
        *self.progress_sink.lock().unwrap_or_else(PoisonError::into_inner) = None;
        result.map(|state| state.manual)
    }

    fn install(&self) -> Result<(), String> {
        self.running()?.install()
    }
}

pub fn initial_disabled() -> Option<String> {
    app_update::disabled()
}

const REOPEN: &str = "reopen-after-update.json";

fn remember_replay(coordinator: &CloseCoordinator, dir: &Path, version: &str, path: &Path) -> io::Result<()> {
    let absolute = std::path::absolute(path)?;
    let bytes = serde_json::to_vec(&(version, absolute))?;
    if let Some(warning) = coordinator.write_preference(&dir.join(REOPEN), &bytes)? {
        eprintln!("Reopen after update: {warning}");
    }
    Ok(())
}

pub(crate) fn take_replay(dir: &Path, version: &str) -> Option<PathBuf> {
    let marker = dir.join(REOPEN);
    let bytes = std::fs::read(&marker).ok()?;
    std::fs::remove_file(marker).ok()?;
    let (target, recording): (String, PathBuf) = serde_json::from_slice(&bytes).ok()?;
    (target == version && recording.is_absolute()).then_some(recording)
}

#[cfg(test)]
#[test]
fn reopen_only_once_on_the_requested_update() {
    let dir = std::env::temp_dir().join(format!("battleplan-reopen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("campaign.battleplan");
    let coordinator = CloseCoordinator::headless();
    remember_replay(&coordinator, &dir, "2.0.0", &path).unwrap();
    assert_eq!(take_replay(&dir, "1.0.0"), None);
    assert_eq!(take_replay(&dir, "2.0.0"), None);
    remember_replay(&coordinator, &dir, "2.0.0", &path).unwrap();
    assert_eq!(take_replay(&dir, "2.0.0"), Some(path));
    assert_eq!(take_replay(&dir, "2.0.0"), None);
    std::fs::remove_dir(dir).unwrap();
}

pub fn initial_channel(data_dir: &Path, build: app_update::Build) -> SettingsChannel {
    let saved = app_update::load_in(data_dir).unwrap_or_else(|why| {
        eprintln!("{why}");
        None
    });
    from_update_channel(saved.unwrap_or_else(|| build.channel()))
}

pub struct UpdateHost {
    data_dir: PathBuf,
    wake: Arc<dyn Fn() + Send + Sync>,
    coordinator: Arc<CloseCoordinator>,
    backend: Arc<dyn UpdateBackend>,
    events: Arc<Mutex<VecDeque<UpdateEvent>>>,
    deferred_check: Option<app_state::Token>,
    pub(crate) reopen: Option<(String, PathBuf)>,
}

impl UpdateHost {
    pub fn headless(data_dir: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let coordinator = Arc::new(CloseCoordinator::headless());
        let backend: Arc<dyn UpdateBackend> = Arc::new(ServiceBackend::new(data_dir.clone(), Arc::clone(&coordinator), false));
        Self::with_backend(data_dir, wake, coordinator, backend)
    }

    pub fn with_backend(
        data_dir: PathBuf,
        wake: Arc<dyn Fn() + Send + Sync>,
        coordinator: Arc<CloseCoordinator>,
        backend: Arc<dyn UpdateBackend>,
    ) -> Self {
        coordinator.set_wake(Arc::clone(&wake));
        Self { data_dir, wake, coordinator, backend, events: Arc::new(Mutex::new(VecDeque::new())), deferred_check: None, reopen: None }
    }

    pub fn bind_interactive(&mut self, coordinator: Arc<CloseCoordinator>) {
        coordinator.set_wake(Arc::clone(&self.wake));
        self.coordinator = Arc::clone(&coordinator);
        self.backend = Arc::new(ServiceBackend::new(self.data_dir.clone(), coordinator, true));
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

    pub(crate) fn channel_write(&self, channel: SettingsChannel) -> impl FnOnce() -> Result<Option<String>, String> + use<> {
        let backend = Arc::clone(&self.backend);
        move || backend.save_channel(channel)
    }

    pub(crate) fn settings_written(&mut self, settings: &Persisted<Settings>) {
        if let Some(token) = self.deferred_check.take() {
            self.handle(UpdateEffect::Check { token }, settings);
        }
    }

    pub fn handle(&mut self, effect: UpdateEffect, settings: &Persisted<Settings>) {
        if let UpdateEffect::Check { token } = effect {
            match settings.state() {
                Save::Saving { writing, newest, disk, .. } if writing.channel != disk.channel || newest.channel != disk.channel => {
                    self.deferred_check = Some(token);
                    return;
                }
                Save::Failed { value, disk, why } if value.channel != disk.channel => {
                    self.events.lock().unwrap_or_else(PoisonError::into_inner).push_back(UpdateEvent::NotChecked { token, why: why.clone() });
                    (self.wake)();
                    return;
                }
                _ => {}
            }
        }
        let backend = Arc::clone(&self.backend);
        let events = Arc::clone(&self.events);
        let wake = Arc::clone(&self.wake);
        let push_events = Arc::clone(&events);
        let push_wake = Arc::clone(&wake);
        let push = move |event: UpdateEvent| {
            push_events.lock().unwrap_or_else(PoisonError::into_inner).push_back(event);
            push_wake();
        };
        let reopen = if matches!(effect, UpdateEffect::Install { .. }) {
            self.reopen.take().map(|request| (self.data_dir.clone(), Arc::clone(&self.coordinator), request))
        } else {
            None
        };
        let spawned = std::thread::Builder::new().name("update worker".into()).spawn(move || match effect {
            UpdateEffect::Check { token } => {
                let reply = match backend.check() {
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
                if let Some((dir, coordinator, (version, path))) = &reopen
                    && let Err(error) = remember_replay(coordinator, dir, version, path)
                {
                    push(UpdateEvent::NotInstalled { token, why: format!("Couldn’t save the replay path for restart. {error}") });
                    return;
                }
                if let Err(why) = backend.install() {
                    if let Some((dir, _, _)) = reopen {
                        let _ = std::fs::remove_file(dir.join(REOPEN));
                    }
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

    #[must_use = "a refused close can still request a campaign notes save"]
    pub fn poll_close_requests(&self, app: &mut App, shell_exit: &mut bool) -> Vec<AppEffect> {
        self.coordinator.poll(app, shell_exit)
    }

    pub fn shutdown(&self) {
        self.coordinator.finish_shutdown();
    }
}
