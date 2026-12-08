mod channel;
pub mod control;
mod feed;
mod install;
mod label;
pub mod saving;
pub mod session;
#[cfg(test)]
mod test_signer;

pub use channel::{Channel, load_from, load_in, path_from, path_in, save_in, save_to_folders};
pub use feed::{
    DEFAULT_MIN_NATIVE_WINDOWS_VERSION, Highlight, Pull, ReleaseNotes, min_native_windows_version,
    verify, verify_with_key,
};

use serde::Serialize;
use std::{
    future::Future,
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, atomic::AtomicU64},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type Publish = Box<dyn Fn(UpdateState) + Send + Sync>;
type LoadChannel = Arc<dyn Fn() -> Result<Option<Channel>, String> + Send + Sync>;
type SaveChannel = Arc<dyn Fn(Channel, &dyn Host) -> Result<Option<String>, String> + Send + Sync>;
type StageLaunch = Arc<dyn Fn(&str, &[u8], &str) -> Result<(), String> + Send + Sync>;

const RELEASES: Option<&str> = option_env!("BATTLEPLAN_RELEASES");
const VERSION: &str = match option_env!("BATTLEPLAN_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => env!("CARGO_PKG_VERSION"),
};
const TEST_FEED: &str = "BATTLEPLAN_TEST_UPDATE_FEED";
const TEST_KEY: &str = "BATTLEPLAN_TEST_UPDATE_KEY";
const FIRST_CHECK: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60);
const BLOCKED_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Dashboard,
    Recorder,
}

impl Role {
    fn pipe(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::Recorder => "recorder",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Dashboard => Self::Recorder,
            Self::Recorder => Self::Dashboard,
        }
    }

    fn app(self) -> &'static str {
        match self {
            Self::Dashboard => app_name(),
            Self::Recorder => recorder_name(),
        }
    }

    fn installer_arguments(self) -> &'static str {
        match self {
            Self::Dashboard => "/P /UPDATE /R",
            Self::Recorder => "/P /UPDATE /BATTLEPLANRECORDER",
        }
    }
}

pub type Launch = Box<dyn FnOnce() -> Result<(), String> + Send>;

struct TestFeed {
    releases: String,
    key: String,
}

fn loopback(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:") || url.starts_with("http://[::1]:")
}

fn test_feed() -> Option<&'static TestFeed> {
    static FEED: LazyLock<Option<TestFeed>> = LazyLock::new(|| {
        if RELEASES.is_some() {
            return None;
        }
        let releases = std::env::var(TEST_FEED).ok().filter(|url| loopback(url))?;
        let key = std::env::var(TEST_KEY).ok().filter(|key| !key.trim().is_empty())?;
        Some(TestFeed { releases, key })
    });
    FEED.as_ref()
}

pub fn test_feed_active() -> bool {
    test_feed().is_some()
}

fn nightly() -> bool {
    VERSION.contains("-nightly.")
}

pub fn app_name() -> &'static str {
    static NAME: LazyLock<String> =
        LazyLock::new(|| format!("BattlePlan ({})", label::channel_label(VERSION)));
    &NAME
}

pub fn recorder_name() -> &'static str {
    static NAME: LazyLock<String> =
        LazyLock::new(|| format!("BattlePlan Recorder ({})", label::channel_label(VERSION)));
    &NAME
}

pub fn current_version() -> &'static str {
    VERSION
}

pub trait Host: Send + Sync + 'static {
    fn install_blocked(&self) -> Option<String> {
        None
    }
    fn busy(&self) -> Option<String> {
        self.install_blocked()
    }
    fn install(&self, launch: Launch) -> Result<(), String>;
    fn close_for_update(&self) -> Result<(), String>;
    fn write_preference(&self, path: &Path, bytes: &[u8]) -> std::io::Result<Option<String>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Build {
    Stable,
    Nightly,
    Preview,
    Development,
}

impl Build {
    pub fn current() -> Self {
        if VERSION.contains("-preview.") {
            Self::Preview
        } else if RELEASES.is_none() && test_feed().is_none() {
            Self::Development
        } else if nightly() {
            Self::Nightly
        } else {
            Self::Stable
        }
    }

    pub fn disabled(self) -> Option<&'static str> {
        match self {
            Self::Preview => {
                Some("Preview builds test the release pipeline and are never updated.")
            }
            Self::Development => {
                Some("Updates are off in builds made outside the release pipeline.")
            }
            Self::Stable | Self::Nightly => None,
        }
    }

    pub fn channel(self) -> Channel {
        if self == Self::Nightly {
            Channel::Nightly
        } else {
            Channel::Stable
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Disabled,
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Downloaded,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Check,
    Download,
    Install,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    pub enabled: bool,
    pub status: Status,
    pub channel: Channel,
    pub build: Build,
    pub current_version: &'static str,
    pub available_version: Option<String>,
    pub downloaded_version: Option<String>,
    pub releases: Vec<feed::ReleaseNotes>,
    pub unlisted: bool,
    pub download_percent: Option<f64>,
    pub checked_at: Option<u64>,
    pub message: Option<String>,
    pub error_context: Option<Action>,
    pub install_blocked: Option<String>,
    pub channel_warning: Option<String>,
    pub downgrade: bool,
    pub revision: u64,
}

struct Inner {
    state: UpdateState,
    update: Option<feed::Release>,
    package: Option<Arc<Vec<u8>>>,
    busy: bool,
    checking: bool,
}

struct Slot<'a> {
    updates: &'a Updates,
    action: Action,
    held: bool,
}

impl Slot<'_> {
    fn release(&mut self, change: impl FnOnce(&mut Inner)) -> UpdateState {
        let state = {
            let mut inner = self.updates.lock();
            inner.busy = false;
            inner.checking = false;
            change(&mut inner);
            self.held = false;
            Updates::snapshot(&mut inner)
        };
        self.updates.wake.notify_all();
        state
    }

    fn finish(mut self, change: impl FnOnce(&mut Inner)) -> UpdateState {
        let state = self.release(change);
        self.updates.emit(state.clone());
        state
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if !self.held || !std::thread::panicking() {
            return;
        }
        let action = self.action;
        let state = self.release(|inner| {
            inner.state.download_percent = None;
            if action != Action::Check || inner.update.is_none() {
                inner.state.status = Status::Error;
            }
            inner.state.error_context = Some(action);
            inner.state.message = Some(
                match action {
                    Action::Check => "The update check stopped unexpectedly.",
                    Action::Download => "The update download stopped unexpectedly.",
                    Action::Install => "The update install stopped unexpectedly.",
                }
                .into(),
            );
        });
        let updates = self.updates;
        if std::panic::catch_unwind(AssertUnwindSafe(|| updates.emit(state))).is_err() {
            eprintln!("The window couldn’t be told that the update stopped unexpectedly.");
        }
    }
}

pub struct Updates {
    role: Role,
    host: Arc<dyn Host>,
    control_error: Option<String>,
    check_now: std::sync::atomic::AtomicBool,
    client: Option<reqwest::Client>,
    current: semver::Version,
    min_native: semver::Version,
    releases_base: Option<String>,
    public_key: String,
    allow_loopback_http: bool,
    check_other_pipe: bool,
    load_channel: LoadChannel,
    save_channel: SaveChannel,
    stage_launch: StageLaunch,
    publish: Publish,
    sent: AtomicU64,
    inner: Mutex<Inner>,
    wake: Condvar,
}

fn now_ms() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_millis() as u64)
}

fn feed_url(releases: Option<&str>, channel: Channel) -> Result<String, String> {
    let releases = releases.ok_or("This build has no update feed.")?;
    Ok(format!(
        "{releases}/download/{}/latest.json",
        channel.name()
    ))
}

const SETUP_GUARD: &str = "Local\\BattlePlan.Setup";

fn mutex_present(guard_name: &str) -> bool {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::OpenMutexW};
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let name: Vec<u16> = guard_name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `name` is a NUL-terminated UTF-16 string and any returned handle is closed before returning.
    let guard = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
    if guard.is_null() {
        return false;
    }
    // SAFETY: `guard` was returned non-null by `OpenMutexW`.
    unsafe { CloseHandle(guard) };
    true
}

pub fn setup_running() -> bool {
    mutex_present(SETUP_GUARD)
}

pub fn refused_during_setup(app: &str) -> bool {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if !setup_running() {
        return false;
    }
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; [void][System.Windows.Forms.MessageBox]::Show({}, {}, 'OK', 'Information')",
        quoted(&format!(
            "{app} is being installed or updated. Open it again once setup has finished."
        )),
        quoted(app),
    );
    let encoded = STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<u8>>(),
    );
    let shown = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(error) = shown {
        eprintln!("{app} did not start while setup runs, and could not say so: {error}");
    }
    true
}

pub struct Service {
    role: Role,
    host: Arc<dyn Host>,
    control_error: Option<String>,
    unserved: bool,
    data_dir: Option<PathBuf>,
    updates: OnceLock<Result<Arc<Updates>, String>>,
}

pub fn prepare(role: Role, host: Arc<dyn Host>) -> Service {
    let control_error = control::serve(role, Arc::clone(&host))
        .err()
        .map(|error| {
            format!(
                "Setup couldn’t ask {} to close, so it can’t be updated now: {error}",
                role.app()
            )
        });
    Service {
        role,
        host,
        control_error,
        unserved: false,
        data_dir: None,
        updates: OnceLock::new(),
    }
}

pub fn prepare_unserved(role: Role, host: Arc<dyn Host>, data_dir: PathBuf) -> Service {
    Service {
        role,
        host,
        control_error: None,
        unserved: true,
        data_dir: Some(data_dir),
        updates: OnceLock::new(),
    }
}

pub fn prepare_in(role: Role, host: Arc<dyn Host>, data_dir: PathBuf) -> Service {
    prepare(role, host).with_data_dir(data_dir)
}

fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RUNTIME: LazyLock<Result<tokio::runtime::Runtime, String>> = LazyLock::new(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("The update client didn’t start: {error}"))
    });
    RUNTIME.as_ref().map_err(Clone::clone)
}

fn block_on<F: Future>(future: F) -> Result<F::Output, String> {
    Ok(runtime()?.block_on(future))
}

impl Service {
    pub fn with_data_dir(mut self, data_dir: PathBuf) -> Self {
        self.data_dir = Some(data_dir);
        self
    }

    pub fn start(
        &self,
        publish: impl Fn(UpdateState) + Send + Sync + 'static,
    ) -> Result<Arc<Updates>, String> {
        self.init(Box::new(publish), true)
    }

    pub fn start_manual(
        &self,
        publish: impl Fn(UpdateState) + Send + Sync + 'static,
    ) -> Result<Arc<Updates>, String> {
        self.init(Box::new(publish), false)
    }

    fn init(&self, publish: Publish, spawn_poller: bool) -> Result<Arc<Updates>, String> {
        self.updates
            .get_or_init(|| {
                self.start_updates(publish, spawn_poller).map_err(|error| {
                    let reason = format!(
                        "{} couldn’t start its update checks: {error}",
                        self.role.app()
                    );
                    eprintln!("{reason}");
                    reason
                })
            })
            .clone()
    }

    pub fn updates(&self) -> Option<Result<Arc<Updates>, String>> {
        self.updates.get().cloned()
    }

    fn start_updates(&self, publish: Publish, spawn_poller: bool) -> std::io::Result<Arc<Updates>> {
        let build = Build::current();
        let data_dir = self.data_dir.clone();
        let load_channel: LoadChannel = match data_dir.clone() {
            Some(dir) => Arc::new(move || channel::load_in(&dir)),
            None => Arc::new(channel::load),
        };
        let save_channel: SaveChannel = match data_dir.clone() {
            Some(dir) => Arc::new(move |channel, host| {
                channel::save_in(&dir, channel, |path, bytes| host.write_preference(path, bytes))
            }),
            None => Arc::new(|channel, host| {
                channel::save(channel, |path, bytes| host.write_preference(path, bytes))
            }),
        };
        let stage_launch: StageLaunch = match data_dir {
            Some(dir) => Arc::new(move |version, package, arguments| {
                install::launch_in(&dir, version, package, arguments)
            }),
            None => Arc::new(install::launch),
        };
        let saved = load_channel();
        let client = feed::client(VERSION);
        let disabled = build
            .disabled()
            .map(str::to_owned)
            .or_else(|| client.as_ref().err().cloned());
        let state = UpdateState {
            enabled: disabled.is_none(),
            status: if disabled.is_some() {
                Status::Disabled
            } else {
                Status::Idle
            },
            channel: saved
                .as_ref()
                .ok()
                .copied()
                .flatten()
                .unwrap_or(build.channel()),
            build,
            current_version: VERSION,
            available_version: None,
            downloaded_version: None,
            releases: Vec::new(),
            unlisted: false,
            download_percent: None,
            checked_at: None,
            message: disabled.clone().or(saved.err()),
            error_context: None,
            install_blocked: None,
            channel_warning: None,
            downgrade: false,
            revision: 0,
        };
        let updates = Arc::new(Updates {
            role: self.role,
            host: Arc::clone(&self.host),
            control_error: self.control_error.clone(),
            check_now: std::sync::atomic::AtomicBool::new(false),
            client: client.ok(),
            current: semver::Version::parse(VERSION).expect("Cargo versions are semver"),
            min_native: feed::min_native_windows_version(),
            releases_base: test_feed().map(|feed| feed.releases.clone()).or(RELEASES.map(str::to_owned)),
            public_key: test_feed().map_or(feed::PUBLIC_KEY, |feed| feed.key.as_str()).to_owned(),
            allow_loopback_http: test_feed().is_some(),
            check_other_pipe: !self.unserved,
            load_channel,
            save_channel,
            stage_launch,
            publish,
            sent: AtomicU64::new(0),
            inner: Mutex::new(Inner {
                state,
                update: None,
                package: None,
                busy: false,
                checking: false,
            }),
            wake: Condvar::new(),
        });
        if disabled.is_none() && spawn_poller {
            let polling = Arc::clone(&updates);
            std::thread::Builder::new()
                .name("update checks".into())
                .spawn(move || polling.poll())?;
        }
        Ok(updates)
    }
}

impl Updates {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot(inner: &mut Inner) -> UpdateState {
        inner.state.revision += 1;
        inner.state.clone()
    }

    fn emit(&self, state: UpdateState) {
        if self
            .sent
            .fetch_max(state.revision, std::sync::atomic::Ordering::AcqRel)
            < state.revision
        {
            (self.publish)(state);
        }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Inner) -> T) -> T {
        let (result, snapshot) = {
            let mut inner = self.lock();
            let result = change(&mut inner);
            (result, Self::snapshot(&mut inner))
        };
        self.emit(snapshot);
        result
    }

    fn start<T>(
        &self,
        action: Action,
        start: impl FnOnce(&mut Inner) -> Result<T, String>,
    ) -> Result<(T, Slot<'_>), String> {
        let (found, snapshot) = {
            let mut inner = self.lock();
            while inner.checking {
                inner = self
                    .wake
                    .wait(inner)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            Self::available(&inner)?;
            let found = start(&mut inner);
            if found.is_ok() {
                inner.busy = true;
                inner.checking = action == Action::Check;
            }
            (found, Self::snapshot(&mut inner))
        };
        let found = found.map(|found| {
            (
                found,
                Slot {
                    updates: self,
                    action,
                    held: true,
                },
            )
        });
        self.emit(snapshot);
        found
    }

    fn available(inner: &Inner) -> Result<(), String> {
        if !inner.state.enabled {
            return Err(inner.state.message.clone().unwrap_or_default());
        }
        if inner.busy {
            return Err(match inner.state.status {
                Status::Downloading => "An update is downloading.".into(),
                _ => "The update is being installed.".into(),
            });
        }
        Ok(())
    }

    pub fn state(&self) -> UpdateState {
        self.lock().state.clone()
    }

    fn poll(self: Arc<Self>) {
        let mut next_check = Instant::now() + FIRST_CHECK;
        loop {
            let now = Instant::now();
            let asked = self
                .check_now
                .swap(false, std::sync::atomic::Ordering::AcqRel);
            let due = now >= next_check || asked;
            if due {
                next_check = now + CHECK_EVERY;
            }
            self.scheduled(due);
            let until = next_check.saturating_duration_since(Instant::now());
            let inner = self.lock();
            if self.check_now.load(std::sync::atomic::Ordering::Acquire) {
                continue;
            }
            let limit = if inner.package.is_some() {
                until.min(BLOCKED_EVERY)
            } else {
                until
            };
            let _ = self
                .wake
                .wait_timeout(inner, limit)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn scheduled(&self, due: bool) {
        let contained = |what: &str, work: &dyn Fn()| {
            if std::panic::catch_unwind(AssertUnwindSafe(work)).is_err() {
                eprintln!(
                    "The automatic {what} stopped unexpectedly, and runs again at its next turn."
                );
            }
        };
        if due {
            contained("update check", &|| {
                if let Err(error) = block_on(self.check()) {
                    eprintln!("{error}");
                }
            });
        }
        if self.lock().package.is_some() {
            contained("install-block refresh", &|| self.refresh_blocked());
        }
    }

    fn refresh_blocked(&self) {
        let blocked = self.blocked();
        let changed = {
            let mut inner = self.lock();
            if inner.package.is_none() || inner.state.install_blocked == blocked {
                return;
            }
            inner.state.install_blocked = blocked;
            Self::snapshot(&mut inner)
        };
        self.emit(changed);
    }

    pub async fn check(&self) -> Result<UpdateState, String> {
        let ((saved, channel, build_channel), slot) = self.start(Action::Check, |inner| {
            let saved = (self.load_channel)();
            let channel = match &saved {
                Ok(saved) => saved.unwrap_or(inner.state.build.channel()),
                Err(_) => inner.state.channel,
            };
            if channel != inner.state.channel {
                inner.state.channel = channel;
                Self::forget_offer(inner);
            }
            if inner.update.is_none() {
                inner.state.status = Status::Checking;
                inner.state.error_context = None;
                inner.state.message = None;
            }
            Ok((saved, channel, inner.state.build.channel()))
        })?;
        let switching = channel != build_channel;
        let result = match (
            saved,
            feed_url(self.releases_base.as_deref(), channel),
            &self.client,
        ) {
            (Err(error), _, _) | (_, Err(error), _) => Err(feed::OfferError::Feed(error)),
            (_, _, None) => Err(feed::OfferError::Feed(
                "The update client didn’t start.".to_owned(),
            )),
            (Ok(_), Ok(url), Some(client)) => feed::offer(
                client,
                &url,
                &self.current,
                switching,
                &self.min_native,
                self.allow_loopback_http,
            )
            .await,
        };
        let state = slot.finish(|inner| {
            if inner.state.channel != channel {
                return;
            }
            inner.state.checked_at = now_ms();
            match result {
                Ok(Some(update)) => {
                    let kept = inner.package.is_some()
                        && inner.state.downloaded_version.as_deref()
                            == Some(update.version.as_str());
                    if kept {
                        inner.state.status = Status::Downloaded;
                    } else {
                        inner.package = None;
                        inner.state.downloaded_version = None;
                        inner.state.install_blocked = None;
                        inner.state.status = Status::Available;
                    }
                    inner.state.available_version = Some(update.version.clone());
                    inner.state.releases = update.releases.clone();
                    inner.state.unlisted = update.unlisted;
                    inner.state.downgrade = update.older;
                    inner.state.error_context = None;
                    inner.state.message = None;
                    inner.update = Some(update);
                }
                Ok(None) => {
                    Self::forget_offer(inner);
                    inner.state.status = Status::UpToDate;
                    inner.state.error_context = None;
                    inner.state.message = None;
                }
                Err(feed::OfferError::Incompatible {
                    version,
                    min_native,
                }) => {
                    Self::forget_offer(inner);
                    inner.state.status = Status::Error;
                    inner.state.error_context = Some(Action::Check);
                    inner.state.message = Some(format!(
                        "The {} channel has no compatible installer yet (it offers {version}, while the native Windows setup requires {min_native} or newer). Your current installation was kept.",
                        channel.name()
                    ));
                }
                Err(feed::OfferError::Feed(error)) => {
                    if inner.update.is_none() {
                        inner.state.status = Status::Error;
                    }
                    inner.state.error_context = Some(Action::Check);
                    inner.state.message = Some(if error.ends_with('.') {
                        error
                    } else {
                        format!(
                            "The {} update feed couldn’t be read: {error}.",
                            channel.name()
                        )
                    });
                }
            }
        });
        match state.error_context {
            Some(Action::Check) => Err(state.message.unwrap_or_default()),
            _ => Ok(state),
        }
    }

    fn blocked(&self) -> Option<String> {
        self.control_error
            .clone()
            .or_else(|| self.host.install_blocked())
            .or_else(|| {
                self.check_other_pipe
                    .then(|| control::install_blocked(self.role.other()))
                    .flatten()
            })
    }

    fn reconcile_channel(&self, inner: &mut Inner) -> Result<(), String> {
        let channel = (self.load_channel)()?.unwrap_or(inner.state.build.channel());
        if channel == inner.state.channel {
            return Ok(());
        }
        inner.state.channel = channel;
        Self::forget_offer(inner);
        inner.state.status = Status::Idle;
        inner.state.error_context = None;
        inner.state.message = None;
        self.check_now
            .store(true, std::sync::atomic::Ordering::Release);
        self.wake.notify_all();
        Err(format!(
            "The update channel was changed to {} in the other app, so this update was dropped. \
             The {} feed is being checked now.",
            channel.name(),
            channel.name()
        ))
    }

    fn forget_offer(inner: &mut Inner) {
        inner.update = None;
        inner.package = None;
        inner.state.available_version = None;
        inner.state.downloaded_version = None;
        inner.state.releases.clear();
        inner.state.unlisted = false;
        inner.state.download_percent = None;
        inner.state.install_blocked = None;
        inner.state.downgrade = false;
    }

    pub async fn download(self: &Arc<Self>) -> Result<UpdateState, String> {
        let (update, slot) = self.start(Action::Download, |inner| {
            self.reconcile_channel(inner)?;
            let update = inner
                .update
                .clone()
                .filter(|_| inner.package.is_none())
                .ok_or("No update is waiting to be downloaded.")?;
            inner.state.status = Status::Downloading;
            inner.state.download_percent = None;
            inner.state.error_context = None;
            inner.state.message = None;
            Ok(update)
        })?;
        let progress = {
            let updates = Arc::clone(self);
            move |received: u64, total: Option<u64>| {
                let Some(total) = total.filter(|&total| total > 0) else {
                    return;
                };
                let percent = (received as f64 * 100.0 / total as f64).min(100.0);
                let shown = updates.lock().state.download_percent;
                if shown.is_none_or(|shown| percent.floor() > shown.floor()) {
                    updates.change(|inner| inner.state.download_percent = Some(percent));
                }
            }
        };
        let result = match &self.client {
            Some(client) => feed::download(client, &update, &self.public_key, progress).await,
            None => Err("the update client didn’t start".to_owned()),
        };
        let blocked = result.as_ref().ok().and_then(|_| self.blocked());
        let state = slot.finish(|inner| {
            inner.state.download_percent = None;
            match result {
                Ok(package) => {
                    inner.package = Some(Arc::new(package));
                    inner.state.status = Status::Downloaded;
                    inner.state.downloaded_version = Some(update.version.clone());
                    inner.state.install_blocked = blocked;
                }
                Err(error) => {
                    inner.state.status = Status::Error;
                    inner.state.error_context = Some(Action::Download);
                    inner.state.message = Some(format!(
                        "Update {} couldn’t be downloaded: {error}.",
                        update.version
                    ));
                }
            }
        });
        match state.error_context {
            Some(Action::Download) => Err(state.message.unwrap_or_default()),
            _ => Ok(state),
        }
    }

    pub fn install(&self) -> Result<(), String> {
        let ((package, version, signature), slot) = self.start(Action::Install, |inner| {
            self.reconcile_channel(inner)?;
            let package = inner
                .package
                .clone()
                .ok_or("No update has been downloaded.")?;
            let version = inner
                .state
                .downloaded_version
                .clone()
                .ok_or("No update has been downloaded.")?;
            let signature = inner
                .update
                .as_ref()
                .map(|release| release.signature.clone())
                .ok_or("No verified update signature is waiting to be installed.")?;
            inner.state.error_context = None;
            inner.state.message = None;
            Ok((package, version, signature))
        })?;
        if let Some(reason) = self.blocked() {
            slot.finish(|inner| inner.state.install_blocked = Some(reason.clone()));
            return Err(reason);
        }
        let verified = semver::Version::parse(&version)
            .map_err(|error| format!("Update {version} isn’t a valid version: {error}"))
            .and_then(|parsed| {
                if parsed < self.min_native {
                    Err(format!(
                        "Update {version} predates the native Windows installer (requires {} or newer).",
                        self.min_native
                    ))
                } else {
                    feed::verify_with_key(&self.public_key, &package, &signature, &version)
                        .map_err(|error| format!("Update {version} failed pre-install verification: {error}."))
                }
            });
        if let Err(error) = verified {
            slot.finish(|inner| {
                inner.state.status = Status::Error;
                inner.state.error_context = Some(Action::Install);
                inner.state.message = Some(error.clone());
            });
            return Err(error);
        }
        let arguments = self.role.installer_arguments();
        let stage_launch = Arc::clone(&self.stage_launch);
        let launch: Launch = Box::new(move || stage_launch(&version, &package, arguments));
        let result = self.host.install(launch);
        if let Err(error) = &result {
            slot.finish(|inner| {
                inner.state.status = Status::Error;
                inner.state.error_context = Some(Action::Install);
                inner.state.message = Some(error.clone());
            });
        }
        result
    }

    pub fn check_now(&self) -> Result<UpdateState, String> {
        block_on(self.check())?
    }

    pub fn download_now(self: &Arc<Self>) -> Result<UpdateState, String> {
        block_on(self.download())?
    }

    pub fn choose_channel(&self, channel: Channel) -> Result<UpdateState, String> {
        self.set_channel(channel)?;
        let _ = self.check_now();
        Ok(self.state())
    }

    pub fn set_channel(&self, channel: Channel) -> Result<UpdateState, String> {
        self.change(|inner| {
            if !inner.state.enabled {
                return Err(inner.state.message.clone().unwrap_or_default());
            }
            if inner.busy && !inner.checking {
                return Err("Wait for the update to finish before changing the channel.".into());
            }
            inner.state.channel_warning = (self.save_channel)(channel, &*self.host)?;
            if inner.state.channel != channel {
                inner.state.channel = channel;
                Self::forget_offer(inner);
                inner.state.status = Status::Idle;
                inner.state.error_context = None;
                inner.state.message = None;
            }
            Ok(inner.state.clone())
        })
    }
}

pub fn open_release(version: &str) -> Result<(), String> {
    let releases = RELEASES.ok_or("This build has no release page.")?;
    let version_like = |byte: u8| byte.is_ascii_alphanumeric() || b".-".contains(&byte);
    if version.is_empty() || !version.bytes().all(version_like) {
        return Err("That isn’t a release version.".into());
    }
    install::browse(&format!("{releases}/tag/v{version}"))
}

#[cfg(test)]
mod tests {
    use super::{
        Action, Arc, Build, Channel, Condvar, Host, Inner, Launch, Mutex, Role, Status,
        UpdateState, Updates, VERSION, block_on, channel, feed, install, mutex_present,
    };
    use crate::test_signer::EphemeralKey;
    use std::{
        collections::HashMap,
        io::{Read, Write},
        net::TcpListener,
        panic::AssertUnwindSafe,
        path::{Path, PathBuf},
        sync::{
            OnceLock, Weak,
            atomic::{AtomicU64, AtomicUsize, Ordering},
            mpsc,
        },
    };

    const RECORDING: &str = "BattlePlan Recorder is recording.";

    #[derive(Default)]
    struct App {
        while_blocked: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        blocked: Mutex<Option<String>>,
        launched: Mutex<Vec<PathBuf>>,
    }

    impl Host for App {
        fn install_blocked(&self) -> Option<String> {
            let meanwhile = self.while_blocked.lock().unwrap().take();
            if let Some(meanwhile) = meanwhile {
                meanwhile();
            }
            self.blocked.lock().unwrap().clone()
        }

        fn install(&self, launch: Launch) -> Result<(), String> {
            launch()
        }

        fn close_for_update(&self) -> Result<(), String> {
            unreachable!("no close in these tests")
        }

        fn write_preference(&self, path: &Path, bytes: &[u8]) -> std::io::Result<Option<String>> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, bytes)?;
            Ok(None)
        }
    }

    fn first(call: impl FnOnce() + Send + 'static) -> impl Fn(UpdateState) + Send + Sync + 'static {
        let call = Mutex::new(Some(call));
        move |_| {
            let call = call.lock().unwrap().take();
            if let Some(call) = call {
                call();
            }
        }
    }

    fn updates(host: Arc<App>, publish: impl Fn(UpdateState) + Send + Sync + 'static) -> Updates {
        let state = UpdateState {
            enabled: true,
            status: Status::Idle,
            channel: Channel::Stable,
            build: Build::Stable,
            current_version: VERSION,
            available_version: None,
            downloaded_version: None,
            releases: Vec::new(),
            unlisted: false,
            download_percent: None,
            checked_at: None,
            message: None,
            error_context: None,
            install_blocked: None,
            channel_warning: None,
            downgrade: false,
            revision: 0,
        };
        Updates {
            role: Role::Dashboard,
            host,
            control_error: None,
            check_now: std::sync::atomic::AtomicBool::new(false),
            client: None,
            current: semver::Version::parse(VERSION).unwrap(),
            min_native: feed::min_native_windows_version(),
            releases_base: None,
            public_key: feed::PUBLIC_KEY.to_owned(),
            allow_loopback_http: false,
            check_other_pipe: false,
            load_channel: Arc::new(|| Ok(Some(Channel::Stable))),
            save_channel: Arc::new(|_, _| Ok(None)),
            stage_launch: Arc::new(|_, _, _| unreachable!("no launch in these tests")),
            publish: Box::new(publish),
            sent: AtomicU64::new(0),
            inner: Mutex::new(Inner {
                state,
                update: None,
                package: None,
                busy: false,
                checking: false,
            }),
            wake: Condvar::new(),
        }
    }

    fn serve_http_once(routes: HashMap<String, Vec<u8>>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for _ in 0..routes.len() {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0_u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("");
                let (status, body) = match routes.get(path) {
                    Some(body) => ("200 OK", body.as_slice()),
                    None => ("404 Not Found", b"".as_slice()),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(body);
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn a_channel_chosen_during_a_background_check_is_kept_and_the_old_feeds_answer_is_dropped() {
        let (entered, checking) = mpsc::channel();
        let (go, held) = mpsc::channel::<()>();
        let updates = updates(
            Arc::default(),
            first(move || {
                entered.send(()).unwrap();
                held.recv().unwrap();
            }),
        );
        std::thread::scope(|scope| {
            let check = scope.spawn(|| block_on(updates.check()).unwrap());
            checking.recv().unwrap();
            let chosen = updates.set_channel(Channel::Nightly);
            go.send(()).unwrap();
            assert!(chosen.is_ok(), "a background check doesn’t refuse a channel change");
            let _ = check.join().unwrap();
        });
        let state = updates.state();
        assert_eq!(state.channel, Channel::Nightly, "the check doesn’t put back the channel it started on");
        assert_eq!((state.status, state.message), (Status::Idle, None), "the stable feed’s answer isn’t shown as nightly’s");
    }

    #[test]
    fn an_older_state_published_after_a_newer_one_isnt_delivered() {
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let updates = updates(Arc::default(), {
            let delivered = Arc::clone(&delivered);
            move |state: UpdateState| delivered.lock().unwrap().push(state.revision)
        });
        let (older, newer) = {
            let mut inner = updates.lock();
            (Updates::snapshot(&mut inner), Updates::snapshot(&mut inner))
        };
        let revision = newer.revision;
        updates.emit(newer);
        updates.emit(older);
        assert_eq!(*delivered.lock().unwrap(), [revision]);
    }

    #[test]
    fn an_install_block_read_while_the_download_was_dropped_isnt_written_back() {
        let host = Arc::new(App {
            blocked: Mutex::new(Some(RECORDING.to_owned())),
            ..App::default()
        });
        let updates = Arc::new(updates(Arc::clone(&host), |_| {}));
        {
            let mut inner = updates.lock();
            inner.package = Some(Arc::new(vec![0]));
            inner.state.downloaded_version = Some("9.0.0".into());
            inner.state.status = Status::Downloaded;
        }
        let dropping = Arc::downgrade(&updates);
        *host.while_blocked.lock().unwrap() = Some(Box::new(move || {
            dropping.upgrade().unwrap().set_channel(Channel::Nightly).unwrap();
        }));
        updates.refresh_blocked();
        let state = updates.state();
        assert_eq!(state.downloaded_version, None, "changing the channel dropped the download");
        assert_eq!(state.install_blocked, None, "no install is blocked once nothing is waiting to install");
    }

    #[test]
    fn a_failed_automatic_check_publishes_its_error_without_an_update_window() {
        let published = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::clone(&published);
        let mut updates = updates(Arc::default(), move |state| events.lock().unwrap().push(state));
        updates.load_channel = Arc::new(|| Err("Synthetic channel read failure.".into()));
        updates.scheduled(true);
        let events = published.lock().unwrap();
        let failed = events.last().unwrap();
        assert_eq!((failed.status, failed.error_context), (Status::Error, Some(Action::Check)));
        assert_eq!(failed.message.as_deref(), Some("Synthetic channel read failure."));
    }

    #[test]
    fn a_scheduled_check_whose_window_panics_says_it_stopped_and_install_blocks_are_still_refreshed() {
        let host = Arc::new(App {
            blocked: Mutex::new(Some(RECORDING.to_owned())),
            ..App::default()
        });
        let updates = updates(host, |_| panic!("the window went away mid-update"));
        {
            let mut inner = updates.lock();
            inner.package = Some(Arc::new(vec![0]));
            inner.state.downloaded_version = Some("9.0.0".into());
        }
        updates.scheduled(true);
        let state = updates.state();
        assert_eq!(
            (state.status, state.error_context),
            (Status::Error, Some(Action::Check)),
            "the check is shown as stopped, not still checking"
        );
        assert_eq!(
            state.install_blocked.as_deref(),
            Some(RECORDING),
            "polling carries on after the panic"
        );
        let inner = updates.lock();
        assert!(
            !inner.busy && !inner.checking,
            "a later check, download or install isn’t refused or left waiting"
        );
    }

    #[test]
    fn a_window_that_panics_on_a_checks_answer_doesnt_free_a_slot_taken_since() {
        let taken = Arc::new(OnceLock::<Weak<Updates>>::new());
        let publishes = AtomicUsize::new(0);
        let updates = Arc::new(updates(Arc::default(), {
            let taken = Arc::clone(&taken);
            move |_| {
                if publishes.fetch_add(1, Ordering::SeqCst) == 1 {
                    taken.get().unwrap().upgrade().unwrap().lock().busy = true;
                    panic!("the window went away mid-update");
                }
            }
        }));
        taken.set(Arc::downgrade(&updates)).unwrap();
        let panicked = std::panic::catch_unwind(AssertUnwindSafe(|| block_on(updates.check())));
        assert!(panicked.is_err());
        assert!(updates.lock().busy, "the action that took the freed slot keeps it");
    }

    #[test]
    fn ephemeral_feed_refuses_legacy_stable_then_supports_native_stable_downgrade_and_exclusive_staging() {
        let profile = std::env::temp_dir().join(format!("battleplan-update-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        std::fs::create_dir_all(&profile).unwrap();

        let signer = EphemeralKey::from_seed([0x37; 32], [0xaa, 0xbb, 0xcc, 0xdd, 0x11, 0x22, 0x33, 0x44]);
        let payload = b"MZ-synthetic-native-setup-0.1.1".to_vec();
        let sig_native = signer.sign_prehashed(&payload, "timestamp:1733120000\tversion:0.1.1");

        let legacy_manifest = br#"{"version":"0.1.0","platforms":{"windows-x86_64":{"url":"https://example.invalid/old.exe","signature":"c2ln"}}}"#.to_vec();
        let (legacy_base, legacy_srv) = serve_http_once(HashMap::from([(
            "/download/stable/latest.json".to_owned(),
            legacy_manifest,
        )]));

        let host = Arc::new(App::default());
        let profile_for_load = profile.clone();
        let profile_for_save = profile.clone();
        let profile_for_stage = profile.clone();
        let host_for_launch = Arc::clone(&host);

        let build_updates = |base: String, host: Arc<App>, role: Role| -> Arc<Updates> {
            let p_load = profile_for_load.clone();
            let p_save = profile_for_save.clone();
            let p_stage = profile_for_stage.clone();
            let h_launch = Arc::clone(&host_for_launch);
            let state = UpdateState {
                enabled: true,
                status: Status::Idle,
                channel: Channel::Nightly,
                build: Build::Nightly,
                current_version: "0.2.0-nightly.20261210.1",
                available_version: None,
                downloaded_version: None,
                releases: Vec::new(),
                unlisted: false,
                download_percent: None,
                checked_at: None,
                message: None,
                error_context: None,
                install_blocked: None,
                channel_warning: None,
                downgrade: false,
                revision: 0,
            };
            Arc::new(Updates {
                role,
                host,
                control_error: None,
                check_now: std::sync::atomic::AtomicBool::new(false),
                client: Some(feed::client("0.2.0-nightly.20261210.1").unwrap()),
                current: semver::Version::parse("0.2.0-nightly.20261210.1").unwrap(),
                min_native: feed::min_native_windows_version(),
                releases_base: Some(base),
                public_key: signer.public_key_b64(),
                allow_loopback_http: true,
                check_other_pipe: false,
                load_channel: Arc::new(move || channel::load_in(&p_load)),
                save_channel: Arc::new(move |ch, h| {
                    channel::save_in(&p_save, ch, |p, b| h.write_preference(p, b))
                }),
                stage_launch: Arc::new(move |ver, bytes, args| {
                    assert_eq!(args, "/P /UPDATE /R");
                    install::launch_with(&p_stage, ver, bytes, args, |staged_path, _| {
                        assert_eq!(std::fs::read(staged_path).unwrap(), bytes);
                        h_launch.launched.lock().unwrap().push(staged_path.to_path_buf());
                        Ok(())
                    })
                }),
                publish: Box::new(|_| {}),
                sent: AtomicU64::new(0),
                inner: Mutex::new(Inner {
                    state,
                    update: None,
                    package: None,
                    busy: false,
                    checking: false,
                }),
                wake: Condvar::new(),
            })
        };

        let legacy_client = build_updates(legacy_base, Arc::clone(&host), Role::Dashboard);
        legacy_client.set_channel(Channel::Stable).unwrap();
        assert_eq!(channel::load_in(&profile).unwrap(), Some(Channel::Stable));
        let refused = legacy_client.check_now().unwrap_err();
        assert!(refused.contains("no compatible installer"), "{refused}");
        assert!(refused.contains("0.1.0"), "{refused}");
        assert_eq!(legacy_client.state().available_version, None);
        legacy_srv.join().unwrap();

        let (native_base, native_srv) = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://{addr}");
            let manifest = format!(
                r#"{{"version":"0.1.1","platforms":{{"windows-x86_64":{{"url":"{base}/download/battleplan-0.1.1-x64-setup.exe","signature":"{sig_native}"}}}}}}"#
            )
            .into_bytes();
            let routes = HashMap::from([
                ("/download/stable/latest.json".to_owned(), manifest),
                ("/download/battleplan-0.1.1-x64-setup.exe".to_owned(), payload),
            ]);
            let handle = std::thread::spawn(move || {
                for _ in 0..2 {
                    let Ok((mut stream, _)) = listener.accept() else {
                        break;
                    };
                    let mut buf = [0_u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let path = head
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("");
                    let (status, body) = match routes.get(path) {
                        Some(body) => ("200 OK", body.as_slice()),
                        None => ("404 Not Found", b"".as_slice()),
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.write_all(body);
                    let _ = stream.flush();
                }
            });
            (base, handle)
        };

        let native_client = build_updates(native_base, Arc::clone(&host), Role::Dashboard);
        let offered = native_client.check_now().unwrap();
        assert_eq!(offered.channel, Channel::Stable, "shared updates.json channel carried over");
        assert_eq!(offered.available_version.as_deref(), Some("0.1.1"));
        assert!(offered.downgrade, "native Nightly to native Stable is marked as downgrade");
        let downloaded = native_client.download_now().unwrap();
        assert_eq!(downloaded.status, Status::Downloaded);
        assert_eq!(downloaded.downloaded_version.as_deref(), Some("0.1.1"));
        native_client.install().unwrap();
        let launched = host.launched.lock().unwrap();
        assert_eq!(launched.len(), 1);
        assert!(launched[0].starts_with(profile.join("update-stage")));
        native_srv.join().unwrap();
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn setup_guard_is_observable_while_held_and_cleared_once_released() {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::CreateMutexW};
        let guard_name = format!("Local\\BattlePlan.Setup.Test.{}", std::process::id());
        let wide: Vec<u16> = guard_name.encode_utf16().chain(Some(0)).collect();
        assert!(!mutex_present(&guard_name));
        // SAFETY: creates a named test mutex and closes its handle before returning.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, wide.as_ptr()) };
        assert!(!handle.is_null());
        assert!(mutex_present(&guard_name));
        // SAFETY: `handle` was created non-null above.
        unsafe { CloseHandle(handle) };
        assert!(!mutex_present(&guard_name));
    }
}
