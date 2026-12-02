use crate::transport::Transport;
use crate::{Build, Channel, Key, Offer, Package, debian_manual_guidance};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetMode {
    AppImage,
    Debian,
    Manual(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplacedPath {
    pub path: PathBuf,
    pub unsettled: Option<String>,
}

pub trait Staged: Write + Send {
    fn verify(self: Box<Self>, key: &Key, offer: &Offer) -> Result<Box<dyn Verified>, String>;
}

pub trait Verified: Send {
    fn replace(self: Box<Self>) -> Result<ReplacedPath, String>;
}

pub trait Target: Send + Sync {
    fn mode(&self) -> TargetMode;
    fn stage(&self) -> Result<Box<dyn Staged>, String>;
    fn relaunch(&self, replaced: &ReplacedPath) -> Result<(), String>;
}

#[cfg(unix)]
mod unix_target {
    use super::{ReplacedPath, Staged, Target, TargetMode, Verified};
    use crate::appimage::{Install, Ready, Replaced, Stage};
    use crate::{Key, Offer};
    use std::ffi::OsString;
    use std::io::{self, Write};

    struct UnixStaged(Stage);

    impl Write for UnixStaged {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    impl Staged for UnixStaged {
        fn verify(self: Box<Self>, key: &Key, offer: &Offer) -> Result<Box<dyn Verified>, String> {
            self.0.verify(key, offer).map(|ready| Box::new(UnixVerified(ready)) as Box<dyn Verified>)
        }
    }

    struct UnixVerified(Ready);

    impl Verified for UnixVerified {
        fn replace(self: Box<Self>) -> Result<ReplacedPath, String> {
            let Replaced { path, unsettled } = self.0.replace()?;
            Ok(ReplacedPath { path, unsettled })
        }
    }

    pub struct AppImageTarget {
        install: Install,
        relaunch_args: Vec<OsString>,
    }

    impl AppImageTarget {
        pub fn current(relaunch_args: Vec<OsString>) -> Self {
            Self { install: crate::appimage::install(), relaunch_args }
        }

        pub fn from_install(install: Install, relaunch_args: Vec<OsString>) -> Self {
            Self { install, relaunch_args }
        }
    }

    impl Target for AppImageTarget {
        fn mode(&self) -> TargetMode {
            match &self.install {
                Install::AppImage(_) => TargetMode::AppImage,
                Install::Debian => TargetMode::Debian,
                Install::Manual(reason) => TargetMode::Manual(reason.clone()),
            }
        }

        fn stage(&self) -> Result<Box<dyn Staged>, String> {
            match &self.install {
                Install::AppImage(image) => image.stage().map(|stage| Box::new(UnixStaged(stage)) as Box<dyn Staged>),
                Install::Debian => Err("BattlePlan is installed from a Debian package and does not stage AppImage replacements".into()),
                Install::Manual(reason) => Err(reason.clone()),
            }
        }

        fn relaunch(&self, replaced: &ReplacedPath) -> Result<(), String> {
            Replaced { path: replaced.path.clone(), unsettled: replaced.unsettled.clone() }.relaunch(&self.relaunch_args)
        }
    }
}

#[cfg(unix)]
pub use unix_target::AppImageTarget;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    UpToDate { version: String },
    Available(Offer),
    Disabled(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    Ready { version: String },
    Blocked { version: String, why: String },
}

pub struct LinuxUpdater {
    build: Build,
    current: semver::Version,
    releases_base: Option<String>,
    key: Key,
    transport: Arc<dyn Transport>,
    target: Arc<dyn Target>,
    channel: Channel,
    offer: Option<Offer>,
    ready: Option<Box<dyn Verified>>,
}

impl LinuxUpdater {
    pub fn new(
        build: Build,
        current: semver::Version,
        releases_base: Option<String>,
        key: Key,
        transport: Arc<dyn Transport>,
        target: Arc<dyn Target>,
    ) -> Self {
        Self { build, current, releases_base, key, transport, target, channel: build.channel(), offer: None, ready: None }
    }

    #[cfg(unix)]
    pub fn for_current_process(relaunch_args: Vec<std::ffi::OsString>) -> Result<Self, String> {
        let version = crate::current_version();
        let current = semver::Version::parse(version).map_err(|error| format!("this build’s version {version} isn’t valid: {error}"))?;
        let key = Key::release()?;
        let transport = Arc::new(crate::transport::CurlTransport::new(version));
        let target = Arc::new(AppImageTarget::current(relaunch_args));
        Ok(Self::new(Build::current(), current, crate::releases_base().map(str::to_owned), key, transport, target))
    }

    pub fn disabled_reason(&self) -> Option<String> {
        if let Some(why) = self.build.disabled() {
            return Some(why.to_owned());
        }
        if let TargetMode::Manual(why) = self.target.mode() {
            return Some(why);
        }
        None
    }

    pub fn offer(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }

    pub fn check(&mut self, channel: Channel) -> Result<CheckOutcome, String> {
        if let Some(why) = self.disabled_reason() {
            self.offer = None;
            self.ready = None;
            return Ok(CheckOutcome::Disabled(why));
        }
        if self.channel != channel {
            self.channel = channel;
            self.offer = None;
            self.ready = None;
        }
        let package = match self.target.mode() {
            TargetMode::AppImage => Package::AppImage,
            TargetMode::Debian => Package::Deb,
            TargetMode::Manual(why) => return Ok(CheckOutcome::Disabled(why)),
        };
        let base = self.releases_base.as_deref().ok_or("This build has no update feed.")?;
        let url = channel.feed_url(base)?;
        let feed_bytes = self.transport.get_feed(&url)?;
        let switching = channel != self.build.channel();
        match crate::offer(&feed_bytes, package, &self.current, switching)? {
            Some(found) => {
                if self.offer.as_ref().is_none_or(|kept| kept.version != found.version || kept.url != found.url) {
                    self.ready = None;
                }
                self.offer = Some(found.clone());
                Ok(CheckOutcome::Available(found))
            }
            None => {
                self.offer = None;
                self.ready = None;
                Ok(CheckOutcome::UpToDate { version: self.current.to_string() })
            }
        }
    }

    pub fn download(&mut self, mut on_progress: impl FnMut(u8)) -> Result<DownloadOutcome, String> {
        let offer = self.offer.clone().ok_or("No update is waiting to be downloaded.")?;
        match self.target.mode() {
            TargetMode::Debian => Ok(DownloadOutcome::Blocked { version: offer.version.to_string(), why: debian_manual_guidance(&offer) }),
            TargetMode::Manual(why) => Err(why),
            TargetMode::AppImage => {
                self.ready = None;
                let mut stage = self.target.stage()?;
                let mut last_percent = None;
                self.transport.download_into(&offer.url, offer.bytes, stage.as_mut(), &mut |received, total| {
                    if total == 0 {
                        return;
                    }
                    let percent = ((received.saturating_mul(100)) / total).min(100) as u8;
                    if last_percent.is_none_or(|prev| percent > prev) {
                        last_percent = Some(percent);
                        on_progress(percent);
                    }
                })?;
                let verified = stage.verify(&self.key, &offer)?;
                let version = offer.version.to_string();
                self.ready = Some(verified);
                Ok(DownloadOutcome::Ready { version })
            }
        }
    }

    pub fn install(&mut self, drain: impl FnOnce()) -> Result<ReplacedPath, String> {
        let ready = self.ready.take().ok_or("No update has been downloaded.")?;
        let replaced = ready.replace()?;
        drain();
        self.target.relaunch(&replaced)?;
        Ok(replaced)
    }

    pub fn is_ready(&self) -> bool {
        self.ready.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{CheckOutcome, DownloadOutcome, LinuxUpdater, ReplacedPath, Staged, Target, TargetMode, Verified};
    use crate::transport::Transport;
    use crate::{Build, Channel, Key, Offer, test_vectors};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};
    use std::io::{self, Write};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    struct FixtureTransport {
        feed: Vec<u8>,
        payload: Vec<u8>,
        interrupt_after: Option<usize>,
    }

    impl Transport for FixtureTransport {
        fn get_feed(&self, _url: &str) -> Result<Vec<u8>, String> {
            Ok(self.feed.clone())
        }

        fn download_into(&self, _url: &str, expected_bytes: u64, dest: &mut dyn Write, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
            if let Some(cut) = self.interrupt_after {
                let part = &self.payload[..cut.min(self.payload.len())];
                dest.write_all(part).map_err(|error| error.to_string())?;
                progress(part.len() as u64, expected_bytes);
                return Err("the update download was interrupted: connection reset".into());
            }
            let half = self.payload.len() / 2;
            dest.write_all(&self.payload[..half]).map_err(|error| error.to_string())?;
            progress(half as u64, expected_bytes);
            dest.write_all(&self.payload[half..]).map_err(|error| error.to_string())?;
            progress(self.payload.len() as u64, expected_bytes);
            dest.flush().map_err(|error| error.to_string())
        }
    }

    #[derive(Default)]
    struct TargetState {
        live: Vec<u8>,
        stage_exists: bool,
        replaced: bool,
        relaunched: Option<PathBuf>,
        stage_error: Option<String>,
        replace_error: Option<String>,
        unsettled: Option<String>,
    }

    struct MemoryTarget {
        mode: TargetMode,
        state: Arc<Mutex<TargetState>>,
    }

    struct MemoryStaged {
        buffer: Vec<u8>,
        state: Arc<Mutex<TargetState>>,
        kept: bool,
    }

    impl Write for MemoryStaged {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.buffer.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for MemoryStaged {
        fn drop(&mut self) {
            if !self.kept {
                self.state.lock().unwrap().stage_exists = false;
            }
        }
    }

    impl Staged for MemoryStaged {
        fn verify(mut self: Box<Self>, key: &Key, offer: &Offer) -> Result<Box<dyn Verified>, String> {
            crate::verify(key, offer, self.buffer.as_slice())?;
            self.kept = true;
            Ok(Box::new(MemoryVerified { buffer: std::mem::take(&mut self.buffer), state: Arc::clone(&self.state), kept: false }))
        }
    }

    struct MemoryVerified {
        buffer: Vec<u8>,
        state: Arc<Mutex<TargetState>>,
        kept: bool,
    }

    impl Drop for MemoryVerified {
        fn drop(&mut self) {
            if !self.kept {
                self.state.lock().unwrap().stage_exists = false;
            }
        }
    }

    impl Verified for MemoryVerified {
        fn replace(mut self: Box<Self>) -> Result<ReplacedPath, String> {
            let mut state = self.state.lock().unwrap();
            if let Some(error) = state.replace_error.clone() {
                return Err(error);
            }
            state.live = std::mem::take(&mut self.buffer);
            state.replaced = true;
            state.stage_exists = false;
            self.kept = true;
            Ok(ReplacedPath { path: PathBuf::from("/opt/user/BattlePlan.AppImage"), unsettled: state.unsettled.clone() })
        }
    }

    impl Target for MemoryTarget {
        fn mode(&self) -> TargetMode {
            self.mode.clone()
        }

        fn stage(&self) -> Result<Box<dyn Staged>, String> {
            let mut state = self.state.lock().unwrap();
            if let Some(error) = state.stage_error.clone() {
                return Err(error);
            }
            state.stage_exists = true;
            Ok(Box::new(MemoryStaged { buffer: Vec::new(), state: Arc::clone(&self.state), kept: false }))
        }

        fn relaunch(&self, replaced: &ReplacedPath) -> Result<(), String> {
            self.state.lock().unwrap().relaunched = Some(replaced.path.clone());
            Ok(())
        }
    }

    fn feed_json(version: &str, payload: &[u8], sig: &str) -> Vec<u8> {
        let sha: String = Sha256::digest(payload).iter().map(|b| format!("{b:02x}")).collect();
        let encoded = STANDARD.encode(sig);
        format!(
            r#"{{"version":"{version}","platforms":{{"appimage-x86_64":{{"url":"https://example.invalid/battleplan-{version}-x86_64.AppImage","signature":"{encoded}","sha256":"{sha}","bytes":{}}},"deb-amd64":{{"url":"https://example.invalid/battleplan_0.2.0~nightly.20261202.5_amd64.deb","signature":"{encoded}","sha256":"{sha}","bytes":{}}}}}}}"#,
            payload.len(),
            payload.len()
        )
        .into_bytes()
    }

    #[test]
    fn appimage_flow_verifies_stages_replaces_drains_and_relaunches() {
        let state = Arc::new(Mutex::new(TargetState { live: b"old".to_vec(), ..TargetState::default() }));
        let target = Arc::new(MemoryTarget { mode: TargetMode::AppImage, state: Arc::clone(&state) });
        let transport = Arc::new(FixtureTransport {
            feed: feed_json(test_vectors::VERSION, test_vectors::PAYLOAD, test_vectors::SIG_VALID),
            payload: test_vectors::PAYLOAD.to_vec(),
            interrupt_after: None,
        });
        let key = Key::decode(&STANDARD.encode(test_vectors::KEY)).unwrap();
        let mut updater = LinuxUpdater::new(Build::Nightly, semver::Version::parse("0.1.9").unwrap(), Some("https://example.invalid/releases".into()), key, transport, target);

        let CheckOutcome::Available(offer) = updater.check(Channel::Nightly).unwrap() else { panic!("expected offer") };
        assert_eq!(offer.version.to_string(), test_vectors::VERSION);
        let mut percents = Vec::new();
        let DownloadOutcome::Ready { version } = updater.download(|p| percents.push(p)).unwrap() else { panic!("expected ready") };
        assert_eq!(version, test_vectors::VERSION);
        assert_eq!(*percents.last().unwrap(), 100);
        assert!(updater.is_ready());
        assert_eq!(state.lock().unwrap().live, b"old", "download does not touch the live image before commit");

        let mut drained = false;
        let replaced = updater.install(|| drained = true).unwrap();
        assert!(drained);
        assert_eq!(replaced.path, PathBuf::from("/opt/user/BattlePlan.AppImage"));
        let guard = state.lock().unwrap();
        assert_eq!(guard.live, test_vectors::PAYLOAD);
        assert!(!guard.stage_exists);
        assert_eq!(guard.relaunched, Some(PathBuf::from("/opt/user/BattlePlan.AppImage")));
    }

    #[test]
    fn failure_modes_keep_existing_image_intact_and_remove_stage() {
        let key = Key::decode(&STANDARD.encode(test_vectors::KEY)).unwrap();
        let cases: [(&str, Option<usize>, &str, Option<&str>, Option<&str>); 4] = [
            ("interrupted", Some(5), test_vectors::SIG_VALID, None, None),
            ("wrong-version", None, test_vectors::SIG_OTHER_VERSION, None, None),
            ("denied-write", None, test_vectors::SIG_VALID, Some("BattlePlan can’t write beside the AppImage"), None),
            ("changed-on-disk", None, test_vectors::SIG_VALID, None, Some("changed since BattlePlan started; nothing was replaced")),
        ];
        for (name, cut, sig, stage_err, replace_err) in cases {
            let state = Arc::new(Mutex::new(TargetState {
                live: b"original".to_vec(),
                stage_error: stage_err.map(str::to_owned),
                replace_error: replace_err.map(str::to_owned),
                ..TargetState::default()
            }));
            let target = Arc::new(MemoryTarget { mode: TargetMode::AppImage, state: Arc::clone(&state) });
            let transport = Arc::new(FixtureTransport {
                feed: feed_json(test_vectors::VERSION, test_vectors::PAYLOAD, sig),
                payload: test_vectors::PAYLOAD.to_vec(),
                interrupt_after: cut,
            });
            let mut updater = LinuxUpdater::new(Build::Nightly, semver::Version::parse("0.1.9").unwrap(), Some("https://example.invalid/releases".into()), key.clone(), transport, target);
            updater.check(Channel::Nightly).unwrap();
            let downloaded = updater.download(|_| {});
            if replace_err.is_some() {
                assert!(downloaded.is_ok(), "{name}: download should succeed before replace fails");
                let mut drained = false;
                assert!(updater.install(|| drained = true).is_err(), "{name}: replace must fail");
                assert!(!drained, "{name}: drain must not run when replace fails");
            } else {
                assert!(downloaded.is_err(), "{name}: download/verify must fail");
            }
            let guard = state.lock().unwrap();
            assert_eq!(guard.live, b"original", "{name}: live image must stay intact");
            assert!(!guard.stage_exists, "{name}: stage scratch must be removed");
            assert_eq!(guard.relaunched, None, "{name}: must not relaunch on failure");
        }
    }

    #[test]
    fn debian_target_routes_to_manual_package_manager_without_staging() {
        let state = Arc::new(Mutex::new(TargetState::default()));
        let target = Arc::new(MemoryTarget { mode: TargetMode::Debian, state: Arc::clone(&state) });
        let transport = Arc::new(FixtureTransport {
            feed: feed_json(test_vectors::VERSION, test_vectors::PAYLOAD, test_vectors::SIG_VALID),
            payload: test_vectors::PAYLOAD.to_vec(),
            interrupt_after: None,
        });
        let key = Key::decode(&STANDARD.encode(test_vectors::KEY)).unwrap();
        let mut updater = LinuxUpdater::new(Build::Nightly, semver::Version::parse("0.1.9").unwrap(), Some("https://example.invalid/releases".into()), key, transport, target);
        assert!(matches!(updater.check(Channel::Nightly).unwrap(), CheckOutcome::Available(_)));
        let DownloadOutcome::Blocked { why, .. } = updater.download(|_| {}).unwrap() else { panic!("Debian must block self-replace") };
        assert!(why.contains("sudo apt install"));
        assert!(!state.lock().unwrap().stage_exists);
    }
}
