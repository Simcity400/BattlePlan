use std::path::PathBuf;

use app_state::settings::Channel as StateChannel;
use app_state::update::{Found, Offer as StateOffer, UpdateEvent};
use app_state::Token;
use app_update_linux::flow::{CheckOutcome, DownloadOutcome, LinuxUpdater, ReplacedPath};
use app_update_linux::{Channel, Offer};

pub fn channel(channel: StateChannel) -> Channel {
    match channel {
        StateChannel::Stable => Channel::Stable,
        StateChannel::Nightly => Channel::Nightly,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallDone {
    pub path: PathBuf,
    pub durability_warning: Option<String>,
}

pub struct LinuxUpdateHost {
    updater: LinuxUpdater,
}

impl LinuxUpdateHost {
    #[cfg(unix)]
    pub fn for_current_process(relaunch_args: Vec<std::ffi::OsString>) -> Result<Self, String> {
        Ok(Self { updater: LinuxUpdater::for_current_process(relaunch_args)? })
    }

    pub fn with_updater(updater: LinuxUpdater) -> Self {
        Self { updater }
    }

    pub fn startup_disabled(&self) -> Option<String> {
        self.updater.disabled_reason()
    }

    pub fn offer(&self) -> Option<&Offer> {
        self.updater.offer()
    }

    pub fn check(&mut self, token: Token, selected: StateChannel) -> UpdateEvent {
        match self.updater.check(channel(selected)) {
            Ok(CheckOutcome::UpToDate { version }) => UpdateEvent::Checked { token, found: Found::UpToDate { version } },
            Ok(CheckOutcome::Available(offer)) => UpdateEvent::Checked {
                token,
                found: Found::Available {
                    version: offer.version.to_string(),
                    offer: if offer.older { StateOffer::Downgrade } else { StateOffer::Update },
                },
            },
            Ok(CheckOutcome::Disabled(why)) => UpdateEvent::Checked { token, found: Found::Disabled { why } },
            Err(why) => UpdateEvent::NotChecked { token, why },
        }
    }

    pub fn download(&mut self, token: Token, mut on_progress: impl FnMut(UpdateEvent)) -> UpdateEvent {
        match self.updater.download(|percent| on_progress(UpdateEvent::Progress { token, percent })) {
            Ok(DownloadOutcome::Ready { .. }) => UpdateEvent::Downloaded { token, blocked: None },
            Ok(DownloadOutcome::Blocked { why, .. }) => UpdateEvent::Downloaded { token, blocked: Some(why) },
            Err(why) => UpdateEvent::NotDownloaded { token, why },
        }
    }

    pub fn install(&mut self, token: Token, drain: impl FnOnce()) -> Result<InstallDone, UpdateEvent> {
        match self.updater.install(drain) {
            Ok(ReplacedPath { path, unsettled }) => Ok(InstallDone { path, durability_warning: unsettled }),
            Err(why) => Err(UpdateEvent::NotInstalled { token, why }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InstallDone, LinuxUpdateHost};
    use app_state::app::{App, AppEffect, AppEvent, Start};
    use app_state::layout::GridMetrics;
    use app_state::leaving::{Leave, Leaving, LeavingEvent};
    use app_state::notice::Restored;
    use app_state::settings::{Channel as StateChannel, Folders, PathSyntax};
    use app_state::update::{Offer as StateOffer, UpdateEffect, UpdateEvent, Updating};
    use app_update_linux::flow::{LinuxUpdater, ReplacedPath, Staged, Target, TargetMode, Verified};
    use app_update_linux::transport::Transport;
    use app_update_linux::{Build, Key, Offer, Version};
    use std::io::{self, Write};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    const KEY_B64: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXkgMTM0RkEzN0I3RkNCQ0Q2NApSV1JremN0L2U2TlBFNk1nZno5M2VwVjViQU1wN3RPWjRvQUFwN05PMm12NkxDM25MRzZ0VTNUaQo=";
    const SIG_OK_B64: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIG1pbmlzaWduIHNlY3JldCBrZXkKUlVSa3pjdC9lNk5QRXg4N1E0d1lERkJqTDdCdjJZWEhzK1ZWQjBiZkZrWkVmY1dEUENmQ015ZmlEdnJUUll2VkVsZmxJaERIK3RPVVpuSDVmbkFkcDVGTmdRWm91N2NJUVFNPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzY0NjMzNjAwCXZlcnNpb246MC4yLjAtbmlnaHRseS4yMDI2MTIwMi41CkFvRm9JZTNpd2pDUEZKS2szZmNrZGU4N1UyRzgvL2x2dGNzVS9aYlRST1FWOGdvWFkva1RSZE9JZXFSSDJtQzNyZWoyQjluclArcy8xYWNla0pWYUNRPT0K";
    const SIG_VER_B64: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIG1pbmlzaWduIHNlY3JldCBrZXkKUlVSa3pjdC9lNk5QRXg4N1E0d1lERkJqTDdCdjJZWEhzK1ZWQjBiZkZrWkVmY1dEUENmQ015ZmlEdnJUUll2VkVsZmxJaERIK3RPVVpuSDVmbkFkcDVGTmdRWm91N2NJUVFNPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzY0NjMzNjAwCXZlcnNpb246MC4yLjEKZjNML0FvU1MxUHZHVDEwVDc4N1dOZUpmalBldmIxOE1ZTzZ4dWR4ejFJc2VzZ0EvQVJRUFhMRE5kTWdqc0hzbXZ1endBWi9Uamxwd2tzK3FJaTN2QWc9PQo=";
    const PAYLOAD: &[u8] = b"\x7fELF\x02\x01\x01\x00AI\x02\x00\x00\x00\x00\x00\x02\x00\x3e\x00new";
    const PAYLOAD_SHA256: &str = "25501e028c579a54e7963ad20c7889226c1aa461be9b9ebe884cf3fe8142c607";
    const OFFERED_VERSION: &str = "0.2.0-nightly.20261202.5";

    struct FakeTransport {
        feed: Vec<u8>,
        payload: Vec<u8>,
        interrupt_after: Option<usize>,
    }

    impl Transport for FakeTransport {
        fn get_feed(&self, _url: &str) -> Result<Vec<u8>, String> {
            Ok(self.feed.clone())
        }

        fn download_into(&self, _url: &str, expected_bytes: u64, dest: &mut dyn Write, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
            if let Some(cut) = self.interrupt_after {
                let part = &self.payload[..cut.min(self.payload.len())];
                dest.write_all(part).map_err(|error| error.to_string())?;
                progress(part.len() as u64, expected_bytes);
                return Err("the update download was interrupted".into());
            }
            dest.write_all(&self.payload).map_err(|error| error.to_string())?;
            progress(self.payload.len() as u64, expected_bytes);
            dest.flush().map_err(|error| error.to_string())
        }
    }

    #[derive(Default)]
    struct TargetState {
        live: Vec<u8>,
        stage_exists: bool,
        relaunched: Option<PathBuf>,
        stage_error: Option<String>,
        replace_error: Option<String>,
        unsettled: Option<String>,
    }

    struct FakeTarget {
        mode: TargetMode,
        state: Arc<Mutex<TargetState>>,
    }

    struct FakeStaged {
        bytes: Vec<u8>,
        state: Arc<Mutex<TargetState>>,
        kept: bool,
    }

    impl Write for FakeStaged {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for FakeStaged {
        fn drop(&mut self) {
            if !self.kept {
                self.state.lock().unwrap().stage_exists = false;
            }
        }
    }

    impl Staged for FakeStaged {
        fn verify(mut self: Box<Self>, key: &Key, offer: &Offer) -> Result<Box<dyn Verified>, String> {
            app_update_linux::verify(key, offer, self.bytes.as_slice())?;
            self.kept = true;
            Ok(Box::new(FakeVerified { bytes: std::mem::take(&mut self.bytes), state: Arc::clone(&self.state), kept: false }))
        }
    }

    struct FakeVerified {
        bytes: Vec<u8>,
        state: Arc<Mutex<TargetState>>,
        kept: bool,
    }

    impl Drop for FakeVerified {
        fn drop(&mut self) {
            if !self.kept {
                self.state.lock().unwrap().stage_exists = false;
            }
        }
    }

    impl Verified for FakeVerified {
        fn replace(mut self: Box<Self>) -> Result<ReplacedPath, String> {
            let mut state = self.state.lock().unwrap();
            if let Some(error) = state.replace_error.clone() {
                return Err(error);
            }
            state.live = std::mem::take(&mut self.bytes);
            state.stage_exists = false;
            self.kept = true;
            Ok(ReplacedPath { path: PathBuf::from("/home/user/BattlePlan.AppImage"), unsettled: state.unsettled.clone() })
        }
    }

    impl Target for FakeTarget {
        fn mode(&self) -> TargetMode {
            self.mode.clone()
        }

        fn stage(&self) -> Result<Box<dyn Staged>, String> {
            let mut state = self.state.lock().unwrap();
            if let Some(error) = state.stage_error.clone() {
                return Err(error);
            }
            state.stage_exists = true;
            Ok(Box::new(FakeStaged { bytes: Vec::new(), state: Arc::clone(&self.state), kept: false }))
        }

        fn relaunch(&self, replaced: &ReplacedPath) -> Result<(), String> {
            self.state.lock().unwrap().relaunched = Some(replaced.path.clone());
            Ok(())
        }
    }

    fn feed_json(sig_b64: &str) -> Vec<u8> {
        format!(
            r#"{{"version":"{OFFERED_VERSION}","platforms":{{"appimage-x86_64":{{"url":"https://example.invalid/battleplan-{OFFERED_VERSION}-x86_64.AppImage","signature":"{sig_b64}","sha256":"{PAYLOAD_SHA256}","bytes":{}}},"deb-amd64":{{"url":"https://example.invalid/battleplan_0.2.0~nightly.20261202.5_amd64.deb","signature":"{sig_b64}","sha256":"{PAYLOAD_SHA256}","bytes":{}}}}}}}"#,
            PAYLOAD.len(),
            PAYLOAD.len()
        )
        .into_bytes()
    }

    fn app_for(host: &LinuxUpdateHost) -> App {
        let (app, _) = App::new(Start {
            catalogue: crate::catalogue::build(),
            pages: Restored::Missing,
            settings: Restored::Missing,
            notes: Restored::Missing,
            updates_off: host.startup_disabled(),
            content_ready: true,
            launch: None,
            session: Folders::default(),
            set_aside: Folders::default(),
            paths: PathSyntax::Unix,
            grid: GridMetrics { row: 16.0, gap: 8.0 },
        });
        app
    }

    fn make_host(build: Build, current: &str, mode: TargetMode, sig_b64: &str, interrupt_after: Option<usize>, state: Arc<Mutex<TargetState>>) -> LinuxUpdateHost {
        let key = Key::decode(KEY_B64).unwrap();
        let transport = Arc::new(FakeTransport { feed: feed_json(sig_b64), payload: PAYLOAD.to_vec(), interrupt_after });
        let target = Arc::new(FakeTarget { mode, state });
        let releases = (build != Build::Development).then(|| "https://example.invalid/releases".to_owned());
        LinuxUpdateHost::with_updater(LinuxUpdater::new(build, Version::parse(current).unwrap(), releases, key, transport, target))
    }

    fn confirmed_restart(app: &mut App) -> Vec<AppEffect> {
        assert_eq!(app.step(AppEvent::Leave(Leave::Restart)).effects(), Vec::new(), "a restart asks first");
        app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()
    }

    fn update_effect(effects: Vec<AppEffect>) -> UpdateEffect {
        effects
            .into_iter()
            .find_map(|effect| match effect {
                AppEffect::Update(effect) => Some(effect),
                _ => None,
            })
            .expect("expected an UpdateEffect")
    }

    #[test]
    fn appimage_update_drives_app_state_through_leaving_commit_replace_and_relaunch() {
        let state = Arc::new(Mutex::new(TargetState { live: b"old-image".to_vec(), ..TargetState::default() }));
        let mut host = make_host(Build::Nightly, "0.1.9", TargetMode::AppImage, SIG_OK_B64, None, Arc::clone(&state));
        assert_eq!(host.startup_disabled(), None);
        let mut app = app_for(&host);

        let UpdateEffect::Check { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Check)).effects()) else { panic!("expected Check") };
        let checked = host.check(token, StateChannel::Nightly);
        app.step(AppEvent::Update(checked));
        assert_eq!(app.update().state(), &Updating::Available { version: OFFERED_VERSION.into(), offer: StateOffer::Update });

        let UpdateEffect::Download { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Download)).effects()) else { panic!("expected Download") };
        let mut progress_events = Vec::new();
        let downloaded = host.download(token, |event| progress_events.push(event));
        for event in progress_events {
            app.step(AppEvent::Update(event));
        }
        app.step(AppEvent::Update(downloaded));
        assert_eq!(app.update().state(), &Updating::Downloaded { version: OFFERED_VERSION.into(), offer: StateOffer::Update });
        assert_eq!(state.lock().unwrap().live, b"old-image");

        let UpdateEffect::Install { token } = update_effect(confirmed_restart(&mut app)) else { panic!("expected Install after leaving commit") };
        let mut drained = false;
        let done = host.install(token, || drained = true).unwrap();
        assert!(drained);
        assert_eq!(done, InstallDone { path: PathBuf::from("/home/user/BattlePlan.AppImage"), durability_warning: None });
        let guard = state.lock().unwrap();
        assert_eq!(guard.live, PAYLOAD);
        assert_eq!(guard.relaunched, Some(PathBuf::from("/home/user/BattlePlan.AppImage")));
    }

    #[test]
    fn failed_replace_returns_to_staying_and_keeps_old_image_intact() {
        let state = Arc::new(Mutex::new(TargetState {
            live: b"old-image".to_vec(),
            replace_error: Some("the AppImage changed since BattlePlan started; nothing was replaced".into()),
            ..TargetState::default()
        }));
        let mut host = make_host(Build::Nightly, "0.1.9", TargetMode::AppImage, SIG_OK_B64, None, Arc::clone(&state));
        let mut app = app_for(&host);

        let UpdateEffect::Check { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Check)).effects()) else { panic!() };
        let checked = host.check(token, StateChannel::Nightly);
        app.step(AppEvent::Update(checked));
        let UpdateEffect::Download { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Download)).effects()) else { panic!() };
        let downloaded = host.download(token, |_| {});
        app.step(AppEvent::Update(downloaded));

        let UpdateEffect::Install { token } = update_effect(confirmed_restart(&mut app)) else { panic!() };
        let mut drained = false;
        let failed = host.install(token, || drained = true).unwrap_err();
        assert!(!drained);
        app.step(AppEvent::Update(failed));
        assert_eq!(app.leaving(), &Leaving::Staying);
        assert!(matches!(app.update().state(), Updating::InstallFailed { why, .. } if why.contains("nothing was replaced")));
        assert_eq!(state.lock().unwrap().live, b"old-image");
    }

    #[test]
    fn debian_install_blocks_self_replace_with_manual_package_manager_guidance() {
        let state = Arc::new(Mutex::new(TargetState::default()));
        let mut host = make_host(Build::Nightly, "0.1.9", TargetMode::Debian, SIG_OK_B64, None, Arc::clone(&state));
        let mut app = app_for(&host);

        let UpdateEffect::Check { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Check)).effects()) else { panic!() };
        let checked = host.check(token, StateChannel::Nightly);
        app.step(AppEvent::Update(checked));
        let UpdateEffect::Download { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Download)).effects()) else { panic!() };
        let downloaded = host.download(token, |_| {});
        app.step(AppEvent::Update(downloaded));
        assert!(matches!(app.update().state(), Updating::Blocked { why, .. } if why.contains("sudo apt install")));
        assert!(!app.update().installable());
        assert!(!state.lock().unwrap().stage_exists);
    }

    #[test]
    fn bad_signature_wrong_version_interruption_and_denied_write_refuse_cleanly() {
        let cases: [(&str, &str, Option<usize>, Option<&str>); 4] = [
            ("bad-sig", "bm90LWEtc2ln", None, None),
            ("wrong-ver", SIG_VER_B64, None, None),
            ("interrupted", SIG_OK_B64, Some(4), None),
            ("denied-write", SIG_OK_B64, None, Some("BattlePlan can’t write beside the AppImage")),
        ];
        for (name, sig, cut, stage_err) in cases {
            let state = Arc::new(Mutex::new(TargetState {
                live: b"old-image".to_vec(),
                stage_error: stage_err.map(str::to_owned),
                ..TargetState::default()
            }));
            let mut host = make_host(Build::Nightly, "0.1.9", TargetMode::AppImage, sig, cut, Arc::clone(&state));
            let mut app = app_for(&host);
            let UpdateEffect::Check { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Check)).effects()) else { panic!("{name}") };
            let checked = host.check(token, StateChannel::Nightly);
            app.step(AppEvent::Update(checked));
            let UpdateEffect::Download { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Download)).effects()) else { panic!("{name}") };
            let downloaded = host.download(token, |_| {});
            app.step(AppEvent::Update(downloaded));
            assert!(matches!(app.update().state(), Updating::DownloadFailed { .. }), "{name}: expected DownloadFailed");
            assert_eq!(state.lock().unwrap().live, b"old-image", "{name}: live image unchanged");
            assert!(!state.lock().unwrap().stage_exists, "{name}: no leftover stage");
        }
    }

    #[test]
    fn channel_switch_downgrade_and_disabled_builds_map_cleanly() {
        let state = Arc::new(Mutex::new(TargetState::default()));
        let mut host = make_host(Build::Stable, "0.2.0", TargetMode::AppImage, SIG_OK_B64, None, Arc::clone(&state));
        let mut app = app_for(&host);
        let UpdateEffect::Check { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Check)).effects()) else { panic!() };
        let checked = host.check(token, StateChannel::Nightly);
        app.step(AppEvent::Update(checked));
        assert_eq!(app.update().state(), &Updating::Available { version: OFFERED_VERSION.into(), offer: StateOffer::Downgrade });

        let preview = make_host(Build::Preview, "0.2.0-preview.1", TargetMode::AppImage, SIG_OK_B64, None, Arc::clone(&state));
        assert!(preview.startup_disabled().unwrap().contains("Preview"));
        let manual = make_host(Build::Nightly, "0.1.9", TargetMode::Manual("not running from an AppImage".into()), SIG_OK_B64, None, Arc::clone(&state));
        assert!(manual.startup_disabled().unwrap().contains("not running from an AppImage"));
        let dev_app = app_for(&preview);
        assert!(matches!(dev_app.update().state(), Updating::Disabled { .. }));
        assert_eq!(dev_app.leaving(), &Leaving::Staying);
    }

    #[test]
    fn dirty_leaving_state_blocks_appimage_replace_until_committed() {
        let state = Arc::new(Mutex::new(TargetState { live: b"old-image".to_vec(), ..TargetState::default() }));
        let mut host = make_host(Build::Nightly, "0.1.9", TargetMode::AppImage, SIG_OK_B64, None, Arc::clone(&state));
        let mut app = app_for(&host);

        let UpdateEffect::Check { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Check)).effects()) else { panic!() };
        let checked = host.check(token, StateChannel::Nightly);
        app.step(AppEvent::Update(checked));
        let UpdateEffect::Download { token } = update_effect(app.step(AppEvent::Update(UpdateEvent::Download)).effects()) else { panic!() };
        let downloaded = host.download(token, |_| {});
        app.step(AppEvent::Update(downloaded));

        let mut next = app.settings().value().clone();
        next.appearance.scheme = if next.appearance.scheme == app_state::settings::Scheme::Dark {
            app_state::settings::Scheme::Light
        } else {
            app_state::settings::Scheme::Dark
        };
        app.step(AppEvent::Settings(next));
        let effects = app.step(AppEvent::Leave(Leave::Restart)).effects();
        assert!(!effects.iter().any(|effect| matches!(effect, AppEffect::Update(UpdateEffect::Install { .. }))));
        assert!(matches!(app.leaving(), Leaving::Finishing { .. } | Leaving::Asking { .. }));
        assert_eq!(state.lock().unwrap().live, b"old-image");

        app.step(AppEvent::Leaving(LeavingEvent::Stay));
        assert_eq!(app.leaving(), &Leaving::Staying);
        assert_eq!(state.lock().unwrap().live, b"old-image");
    }
}
