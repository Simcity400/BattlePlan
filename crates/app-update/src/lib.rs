mod channel;
mod feed;
mod http;
mod label;
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows/mod.rs")]
mod os;
mod verify;

pub use channel::{Channel, load_from, load_in, path_from, path_in, save_in};
pub use feed::{Highlight, Pull, ReleaseNotes};
pub use os::restart_into_update;
#[cfg(windows)]
pub use os::{control, refused_during_setup, saving, session};

use feed::Release;
use serde::Serialize;
use std::{
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type Publish = Box<dyn Fn(UpdateState) + Send + Sync>;
type LoadChannel = Arc<dyn Fn() -> Result<Option<Channel>, String> + Send + Sync>;
type SaveChannel = Arc<dyn Fn(Channel, &dyn Host) -> Result<Option<String>, String> + Send + Sync>;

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
    fn app(self) -> &'static str {
        match self {
            Self::Dashboard => app_name(),
            Self::Recorder => recorder_name(),
        }
    }
}

pub type Launch = Box<dyn FnOnce() -> Result<(), String> + Send>;

struct TestFeed {
    releases: String,
    key: String,
}

fn test_feed() -> Option<&'static TestFeed> {
    static FEED: LazyLock<Option<TestFeed>> = LazyLock::new(|| {
        if RELEASES.is_some() {
            return None;
        }
        let releases = std::env::var(TEST_FEED).ok().filter(|url| url.starts_with("http://127.0.0.1:") || url.starts_with("http://[::1]:"))?;
        let key = std::env::var(TEST_KEY).ok().filter(|key| !key.trim().is_empty())?;
        Some(TestFeed { releases, key })
    });
    FEED.as_ref()
}

pub fn test_feed_active() -> bool {
    test_feed().is_some()
}

pub fn app_name() -> &'static str {
    static NAME: LazyLock<String> = LazyLock::new(|| format!("BattlePlan ({})", label::channel_label(VERSION)));
    &NAME
}

pub fn recorder_name() -> &'static str {
    static NAME: LazyLock<String> = LazyLock::new(|| format!("BattlePlan Recorder ({})", label::channel_label(VERSION)));
    &NAME
}

pub fn current_version() -> &'static str {
    VERSION
}

pub fn disabled() -> Option<String> {
    Build::current().disabled().map(str::to_owned).or_else(|| os::Target::current(None).package().err())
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
        } else if VERSION.contains("-nightly.") {
            Self::Nightly
        } else {
            Self::Stable
        }
    }

    pub fn disabled(self) -> Option<&'static str> {
        match self {
            Self::Preview => Some("Preview builds test the release pipeline and are never updated."),
            Self::Development => Some("Updates are off in builds made outside the release pipeline."),
            Self::Stable | Self::Nightly => None,
        }
    }

    pub fn channel(self) -> Channel {
        if self == Self::Nightly { Channel::Nightly } else { Channel::Stable }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Disabled,
    Idle,
    Checking,
    NoStableRelease,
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
    pub releases: Vec<ReleaseNotes>,
    pub unlisted: bool,
    pub download_percent: Option<f64>,
    pub checked_at: Option<u64>,
    pub message: Option<String>,
    pub error_context: Option<Action>,
    pub install_blocked: Option<String>,
    pub manual: Option<String>,
    pub channel_warning: Option<String>,
    pub downgrade: bool,
    pub revision: u64,
}

struct Inner {
    state: UpdateState,
    update: Option<Release>,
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
    asked: AtomicBool,
    client: http::Client,
    current: semver::Version,
    package: Result<feed::Package, String>,
    target: Arc<os::Target>,
    releases_base: Option<String>,
    public_key: String,
    allow_loopback_http: bool,
    ask_other_app: bool,
    load_channel: LoadChannel,
    save_channel: SaveChannel,
    publish: Publish,
    sent: AtomicU64,
    inner: Mutex<Inner>,
    wake: Condvar,
}

fn now_ms() -> Option<u64> {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|elapsed| elapsed.as_millis() as u64)
}

fn feed_url(releases: Option<&str>, channel: Channel, allow_loopback_http: bool) -> Result<String, String> {
    let releases = releases.ok_or("This build has no update feed.")?.trim_end_matches('/');
    let url = format!("{releases}/download/{}/{}", channel.name(), os::FEED);
    if !feed::allowed_url(&url, allow_loopback_http) {
        return Err(format!("The update feed {url} isn’t served over HTTPS."));
    }
    Ok(url)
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
    let control_error = os::serve(role, Arc::clone(&host));
    Service { role, host, control_error, unserved: false, data_dir: None, updates: OnceLock::new() }
}

pub fn prepare_unserved(role: Role, host: Arc<dyn Host>, data_dir: PathBuf) -> Service {
    Service { role, host, control_error: None, unserved: true, data_dir: Some(data_dir), updates: OnceLock::new() }
}

pub fn prepare_in(role: Role, host: Arc<dyn Host>, data_dir: PathBuf) -> Service {
    prepare(role, host).with_data_dir(data_dir)
}

impl Service {
    pub fn with_data_dir(mut self, data_dir: PathBuf) -> Self {
        self.data_dir = Some(data_dir);
        self
    }

    pub fn start(&self, publish: impl Fn(UpdateState) + Send + Sync + 'static) -> Result<Arc<Updates>, String> {
        self.init(Box::new(publish), true)
    }

    pub fn start_manual(&self, publish: impl Fn(UpdateState) + Send + Sync + 'static) -> Result<Arc<Updates>, String> {
        self.init(Box::new(publish), false)
    }

    fn init(&self, publish: Publish, spawn_poller: bool) -> Result<Arc<Updates>, String> {
        self.updates
            .get_or_init(|| {
                self.start_updates(publish, spawn_poller).map_err(|error| {
                    let reason = format!("{} couldn’t start its update checks: {error}", self.role.app());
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
            Some(dir) => Arc::new(move |channel, host| channel::save_in(&dir, channel, |path, bytes| host.write_preference(path, bytes))),
            None => Arc::new(|channel, host| channel::save(channel, |path, bytes| host.write_preference(path, bytes))),
        };
        let target = os::Target::current(data_dir.as_deref());
        let package = target.package();
        let saved = load_channel();
        let disabled = build.disabled().map(str::to_owned).or_else(|| package.as_ref().err().cloned());
        let state = UpdateState {
            enabled: disabled.is_none(),
            status: if disabled.is_some() { Status::Disabled } else { Status::Idle },
            channel: saved.as_ref().ok().copied().flatten().unwrap_or(build.channel()),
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
            manual: None,
            channel_warning: None,
            downgrade: false,
            revision: 0,
        };
        let allow_loopback_http = test_feed().is_some();
        let updates = Arc::new(Updates {
            role: self.role,
            host: Arc::clone(&self.host),
            control_error: self.control_error.clone(),
            asked: AtomicBool::new(false),
            client: http::Client::new(VERSION, allow_loopback_http),
            current: semver::Version::parse(VERSION).expect("Cargo versions are semver"),
            package,
            target: Arc::new(target),
            releases_base: test_feed().map(|feed| feed.releases.clone()).or(RELEASES.map(str::to_owned)),
            public_key: test_feed().map_or(feed::PUBLIC_KEY, |feed| feed.key.as_str()).to_owned(),
            allow_loopback_http,
            ask_other_app: !self.unserved,
            load_channel,
            save_channel,
            publish,
            sent: AtomicU64::new(0),
            inner: Mutex::new(Inner { state, update: None, package: None, busy: false, checking: false }),
            wake: Condvar::new(),
        });
        if disabled.is_none() && spawn_poller {
            let polling = Arc::clone(&updates);
            std::thread::Builder::new().name("update checks".into()).spawn(move || polling.poll())?;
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
        if self.sent.fetch_max(state.revision, Ordering::AcqRel) < state.revision {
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

    fn start<T>(&self, action: Action, start: impl FnOnce(&mut Inner) -> Result<T, String>) -> Result<(T, Slot<'_>), String> {
        let (found, snapshot) = {
            let mut inner = self.lock();
            while inner.checking {
                inner = self.wake.wait(inner).unwrap_or_else(PoisonError::into_inner);
            }
            Self::available(&inner)?;
            let found = start(&mut inner);
            if found.is_ok() {
                inner.busy = true;
                inner.checking = action == Action::Check;
            }
            (found, Self::snapshot(&mut inner))
        };
        let found = found.map(|found| (found, Slot { updates: self, action, held: true }));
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
            let due = now >= next_check || self.asked.swap(false, Ordering::AcqRel);
            if due {
                next_check = now + CHECK_EVERY;
            }
            self.scheduled(due);
            let until = next_check.saturating_duration_since(Instant::now());
            let inner = self.lock();
            if self.asked.load(Ordering::Acquire) {
                continue;
            }
            let limit = if inner.package.is_some() { until.min(BLOCKED_EVERY) } else { until };
            let _ = self.wake.wait_timeout(inner, limit).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn scheduled(&self, due: bool) {
        let contained = |what: &str, work: &dyn Fn()| {
            if std::panic::catch_unwind(AssertUnwindSafe(work)).is_err() {
                eprintln!("The automatic {what} stopped unexpectedly, and runs again at its next turn.");
            }
        };
        if due {
            contained("update check", &|| {
                if let Err(error) = self.check() {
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

    fn offer(&self, saved: Result<Option<Channel>, String>, channel: Channel, switching: bool) -> Result<Option<Release>, feed::OfferError> {
        saved.map_err(feed::OfferError::Feed)?;
        let url = feed_url(self.releases_base.as_deref(), channel, self.allow_loopback_http).map_err(feed::OfferError::Feed)?;
        let package = self.package.as_ref().map_err(|why| feed::OfferError::Feed(why.clone()))?;
        let Some(body) = self.client.feed(&url).map_err(feed::OfferError::Feed)? else {
            return Err(if switching && channel == Channel::Stable {
                feed::OfferError::NoStableRelease
            } else {
                feed::OfferError::Feed("it answered HTTP 404 Not Found".into())
            });
        };
        feed::parse_offer(&body, package, &self.current, switching, self.allow_loopback_http)
    }

    pub fn check(&self) -> Result<UpdateState, String> {
        let (request, slot) = self.start(Action::Check, |inner| {
            let saved = (self.load_channel)();
            let channel = match &saved {
                Ok(saved) => saved.unwrap_or(inner.state.build.channel()),
                Err(_) => inner.state.channel,
            };
            if channel != inner.state.channel {
                inner.state.channel = channel;
                Self::forget_offer(inner);
            } else if inner.package.is_some() && saved.is_ok() {
                return Ok(None);
            }
            if inner.update.is_none() {
                inner.state.status = Status::Checking;
                inner.state.error_context = None;
                inner.state.message = None;
            }
            Ok(Some((saved, channel, inner.state.build.channel())))
        })?;
        let Some((saved, channel, build_channel)) = request else {
            return Ok(slot.finish(|_| {}));
        };
        let result = self.offer(saved, channel, channel != build_channel);
        let manual = result.as_ref().ok().and_then(Option::as_ref).and_then(|update| self.target.manual(update));
        let state = slot.finish(|inner| {
            if inner.state.channel != channel {
                return;
            }
            inner.state.checked_at = now_ms();
            match result {
                Ok(Some(update)) => {
                    inner.state.status = Status::Available;
                    inner.state.available_version = Some(update.version.clone());
                    inner.state.releases = update.releases.clone();
                    inner.state.unlisted = update.unlisted;
                    inner.state.downgrade = update.older;
                    inner.state.manual = manual;
                    inner.state.error_context = None;
                    inner.state.message = None;
                    inner.update = Some(update);
                }
                Ok(None) | Err(feed::OfferError::NoStableRelease) => {
                    Self::forget_offer(inner);
                    inner.state.status = if result.is_ok() { Status::UpToDate } else { Status::NoStableRelease };
                    inner.state.error_context = None;
                    inner.state.message = None;
                }
                Err(feed::OfferError::Incompatible { version, min_native }) => {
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
                        format!("The {} update feed couldn’t be read: {error}.", channel.name())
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
            .or_else(|| self.ask_other_app.then(|| os::other_app_blocked(self.role)).flatten())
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
        self.asked.store(true, Ordering::Release);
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
        inner.state.manual = None;
        inner.state.downgrade = false;
    }

    pub fn download(self: &Arc<Self>) -> Result<UpdateState, String> {
        let ((update, manual), slot) = self.start(Action::Download, |inner| {
            self.reconcile_channel(inner)?;
            let update = inner.update.clone().filter(|_| inner.package.is_none()).ok_or("No update is waiting to be downloaded.")?;
            let manual = inner.state.manual.is_some();
            if !manual {
                inner.state.status = Status::Downloading;
                inner.state.download_percent = None;
            }
            inner.state.error_context = None;
            inner.state.message = None;
            Ok((update, manual))
        })?;
        if manual {
            return Ok(slot.finish(|_| {}));
        }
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
        let result = self.client.package(&update, progress).and_then(|package| {
            verify::package(&self.public_key, &update, &package)?;
            Ok(package)
        });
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
                    inner.state.message = Some(format!("Update {} couldn’t be downloaded: {error}.", update.version));
                }
            }
        });
        match state.error_context {
            Some(Action::Download) => Err(state.message.unwrap_or_default()),
            _ => Ok(state),
        }
    }

    pub fn install(&self) -> Result<(), String> {
        let ((package, release), slot) = self.start(Action::Install, |inner| {
            self.reconcile_channel(inner)?;
            let package = inner.package.clone().ok_or("No update has been downloaded.")?;
            let release = inner
                .update
                .clone()
                .filter(|release| inner.state.downloaded_version.as_deref() == Some(release.version.as_str()))
                .ok_or("No verified update is waiting to be installed.")?;
            inner.state.error_context = None;
            inner.state.message = None;
            Ok((package, release))
        })?;
        if let Some(reason) = self.blocked() {
            slot.finish(|inner| inner.state.install_blocked = Some(reason.clone()));
            return Err(reason);
        }
        let version = release.version.clone();
        let floor = self.package.as_ref().ok().and_then(|package| package.floor.as_ref());
        let verified = semver::Version::parse(&version)
            .map_err(|error| format!("Update {version} isn’t a valid version: {error}"))
            .and_then(|parsed| match floor {
                Some(floor) if parsed < *floor => {
                    Err(format!("Update {version} predates the native Windows installer (requires {floor} or newer)."))
                }
                _ => verify::package(&self.public_key, &release, &package)
                    .map_err(|error| format!("Update {version} failed pre-install verification: {error}.")),
            });
        if let Err(error) = verified {
            slot.finish(|inner| {
                inner.state.status = Status::Error;
                inner.state.error_context = Some(Action::Install);
                inner.state.message = Some(error.clone());
            });
            return Err(error);
        }
        let (target, role) = (Arc::clone(&self.target), self.role);
        let launch: Launch = Box::new(move || target.install(role, &version, &package));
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
