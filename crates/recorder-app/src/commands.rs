use crate::{
    compress::Jobs,
    host::Host,
    recordings::{Live, Recordings},
    startup,
    worker::{Recorder, recordings_changed, save_folder},
};
use replay_data::{identity::is_campaign_uuid, scope::CaptureMode};
use replay_settings::{
    compression::Compression,
    exit::What,
    recorder_settings::{NextLoad, RecorderSettings},
};
use std::{
    ffi::OsString,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};

pub const REPLAY_EXECUTABLE: &str = "battleplan.exe";
pub const RECORDING_ARGUMENT: &str = "--recording";

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsView {
    pub settings: RecorderSettings,
    pub effective_save_folder: String,
    pub start_with_windows: bool,
    pub warning: Option<String>,
}

fn view(settings: RecorderSettings) -> Result<SettingsView, String> {
    let effective_save_folder = save_folder(&settings).display().to_string();
    Ok(SettingsView {
        settings,
        effective_save_folder,
        start_with_windows: startup::starts_with_windows()?,
        warning: None,
    })
}

fn update(change: impl FnOnce(&mut RecorderSettings)) -> Result<SettingsView, String> {
    change_settings(None, change)
}

fn change_settings(
    start_with_windows: Option<bool>,
    change: impl FnOnce(&mut RecorderSettings),
) -> Result<SettingsView, String> {
    let applied = RecorderSettings::hold_at(&RecorderSettings::path(), |held| {
        patched(start_with_windows, &Windows, || held.update(change))
    })
    .map_err(|error| format!("Recorder settings couldn’t be saved: {error}"))?;
    let warning = applied.warning;
    view(applied.value).map(|view| SettingsView { warning, ..view })
}

trait Startup {
    fn read(&self) -> Result<Option<startup::RunValue>, String>;
    fn set(&self, enabled: bool) -> Result<(), String>;
    fn put_back(&self, value: Option<&startup::RunValue>) -> Result<(), String>;
}

struct Windows;

impl Startup for Windows {
    fn read(&self) -> Result<Option<startup::RunValue>, String> {
        startup::run_value()
    }

    fn set(&self, enabled: bool) -> Result<(), String> {
        startup::set_start_with_windows(enabled)
    }

    fn put_back(&self, value: Option<&startup::RunValue>) -> Result<(), String> {
        startup::write_run_value(value)
    }
}

fn patched(
    start_with_windows: Option<bool>,
    startup: &dyn Startup,
    save: impl FnOnce() -> std::io::Result<replay_settings::exit::Applied<RecorderSettings>>,
) -> std::io::Result<replay_settings::exit::Applied<RecorderSettings>> {
    let before = start_with_windows.map(|_| startup.read()).transpose().map_err(std::io::Error::other)?;
    if let Some(enabled) = start_with_windows {
        startup.set(enabled).map_err(std::io::Error::other)?;
    }
    save().inspect_err(|_| {
        if let Some(before) = &before
            && let Err(error) = startup.put_back(before.as_ref())
        {
            eprintln!("Start with Windows couldn’t be put back after the settings failed to save: {error}");
        }
    })
}

pub fn recorder_settings() -> Result<SettingsView, String> {
    RecorderSettings::load()
        .map_err(|error| format!("Recorder settings couldn’t be read: {error}"))
        .and_then(view)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsPatch {
    pub record_every_campaign: Option<bool>,
    pub auto_save: Option<bool>,
    pub start_with_windows: Option<bool>,
    pub start_with_replay: Option<bool>,
    pub capture_mode: Option<CaptureMode>,
    pub compression: Option<Compression>,
    pub auto_compress: Option<bool>,
}

pub fn update_recorder_settings(host: &Host, patch: SettingsPatch) -> Result<SettingsView, String> {
    let recorder = host.recorder();
    let receipt = recorder.admit(What::Change)?;
    let view = receipt.carry(|| {
        change_settings(patch.start_with_windows, move |settings| {
            let set = |field: &mut bool, value: Option<bool>| {
                if let Some(value) = value {
                    *field = value;
                }
            };
            set(&mut settings.record_every_campaign, patch.record_every_campaign);
            set(&mut settings.auto_save, patch.auto_save);
            set(&mut settings.start_with_replay, patch.start_with_replay);
            set(&mut settings.auto_compress, patch.auto_compress);
            if let Some(compression) = patch.compression {
                settings.choose_compression(compression);
            }
            if let Some(mode) = patch.capture_mode {
                settings.capture_mode = mode;
            }
        })
    })?;
    recorder.settings_changed();
    Ok(view)
}

pub fn set_campaign_choice(host: &Host, campaign: &str, record: Option<bool>, next: Option<NextLoad>) -> Result<SettingsView, String> {
    if !is_campaign_uuid(campaign.as_bytes()) {
        return Err("Unknown campaign".into());
    }
    let recorder = host.recorder();
    let receipt = recorder.admit(What::Change)?;
    let campaign = campaign.to_owned();
    let view = receipt.carry(|| {
        update(move |settings| {
            let choice = settings.campaigns.entry(campaign).or_default();
            if let Some(record) = record {
                choice.record = Some(record);
            }
            if let Some(next) = next {
                choice.next = next;
            }
        })
    })?;
    recorder.settings_changed();
    Ok(view)
}

pub type Pick<'a> = &'a dyn Fn(&str, &Path) -> Option<PathBuf>;

pub fn choose_save_folder(host: &Host, pick: Pick<'_>) -> Result<Option<SettingsView>, String> {
    let current = save_folder(&RecorderSettings::load().unwrap_or_default());
    let Some(folder) = pick("Choose where recordings are saved", &current) else {
        return Ok(None);
    };
    let receipt = host.recorder().admit(What::Change)?;
    let mut refused = None;
    let view = receipt.carry(|| update(|settings| refused = settings.choose_save_folder(folder).err()))?;
    refused.map_or(Ok(Some(view)), |error| Err(error.to_string()))
}

pub fn set_user_folder(host: &Host, pick: Option<Pick<'_>>) -> Result<Option<SettingsView>, String> {
    let Some(pick) = pick else {
        let receipt = host.recorder().admit(What::Change)?;
        return receipt.carry(|| update(|settings| settings.user_folder = None)).map(Some);
    };
    let current = RecorderSettings::load()
        .ok()
        .and_then(|settings| settings.user_folder)
        .or_else(|| recorder::controller::resolve_user_directory().ok())
        .unwrap_or_default();
    let Some(folder) = pick("Choose your Paradox user folder", &current) else {
        return Ok(None);
    };
    let receipt = host.recorder().admit(What::Change)?;
    receipt.carry(|| update(move |settings| settings.user_folder = Some(folder))).map(Some)
}

fn open_in_explorer(folder: &Path, what: &str) -> Result<(), String> {
    Command::new("explorer")
        .arg(folder)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Couldn’t open {what}: {}: {error}", folder.display()))
}

pub fn open_recordings_folder() -> Result<(), String> {
    let folder = save_folder(&RecorderSettings::load().unwrap_or_default());
    std::fs::create_dir_all(&folder).map_err(|error| format!("Couldn’t open the recordings folder: {}: {error}", folder.display()))?;
    open_in_explorer(&folder, "the recordings folder")
}

pub fn recordings(host: &Host, panel: &str, visit: u64, open: bool) -> Result<Recordings, String> {
    let library = host.library();
    let view = library.view(panel, visit, open);
    let settings = RecorderSettings::load().map_err(|error| format!("Recorder settings couldn’t be read: {error}"))?;
    let recorder = host.recorder();
    let snapshot = recorder.snapshot();
    let (session, set_aside, names) = recorder.set_aside();
    let live = Live {
        session: session.as_ref().map(|(session, _)| session.as_path()),
        target: session.as_ref().map(|(_, target)| target.as_path()),
        campaign: snapshot.campaign.as_deref().filter(|_| snapshot.phase == crate::snapshot::Phase::Recording),
        hour: snapshot.hour,
        set_aside: &set_aside,
        names: &names,
    };
    let named = host.clone();
    let mut listed = library.list(&settings, view, &live, &recorder.flags(), move || recordings_changed(&named));
    let jobs = host.jobs();
    for row in &mut listed.saved {
        row.job = jobs.job(Path::new(&row.path));
    }
    Ok(listed)
}

pub fn compress_recording(host: &Host, path: &str) -> Result<(), String> {
    host.jobs().request(Path::new(path))?;
    recordings_changed(host);
    Ok(())
}

fn waiting_part(
    recorder: &Recorder,
    session: &str,
    campaign: &str,
) -> Result<(PathBuf, Option<PathBuf>), String> {
    let session = PathBuf::from(session)
        .canonicalize()
        .map_err(|error| format!("Couldn’t find that recording: {error}"))?;
    if !is_campaign_uuid(campaign.as_bytes()) {
        return Err("Couldn’t find that recording.".into());
    }
    if let Some(target) = recorder.live_target(&session) {
        return Ok((session, Some(target)));
    }
    let settings = RecorderSettings::load().unwrap_or_default();
    let known = settings.session_roots().iter().any(|root| {
        root.join("sessions")
            .canonicalize()
            .is_ok_and(|sessions| session.parent() == Some(sessions.as_path()))
    });
    if !known {
        return Err("Couldn’t find that recording.".into());
    }
    Ok((session, None))
}

pub fn act_on_waiting(host: &Host, session: &str, campaign: &str, discard: bool) -> Result<Option<String>, String> {
    let recorder = host.recorder();
    let (session, live) = waiting_part(recorder, session, campaign)?;
    let target = live.or_else(|| recorder::controller::waiting_folder(&session, campaign).ok());
    if let Some(target) = target {
        let _admitted = recorder.admit(What::WaitingRecording)?;
        if recorder.act_on_recording(&target, campaign, discard) {
            return Ok(None);
        }
    }
    let result = recorder::controller::lock_waiting(&session, campaign).and_then(|waiting| {
        let receipt = recorder.admit(What::WaitingRecording)?;
        receipt.carry(|| finish_waiting(&waiting, discard, host.jobs()))
    });
    recordings_changed(host);
    result
}

fn finish_waiting(waiting: &recorder::controller::WaitingLock, discard: bool, jobs: &Jobs) -> Result<Option<String>, String> {
    if discard {
        return waiting.discard().map(|()| None);
    }
    waiting.save().map(|saved| {
        if let Some(path) = &saved.recording {
            jobs.saved(path);
        }
        saved.by_tag.map(|why| format!("Saved. Country names couldn’t be read, so countries show by tag: {why}"))
    })
}

pub fn reveal_recording(path: &str) -> Result<(), String> {
    let path = recording_file(path)?;
    Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Couldn’t show {} in its folder: {}: {error}", recording_name(&path), path.display()))
}

fn recording_file(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path)
        .canonicalize()
        .map_err(|error| format!("Couldn’t find that recording: {path}: {error}"))?;
    if !path.is_file() || !replay_files::recording_files::is_recording(&path) {
        return Err("Choose a BattlePlan recording.".into());
    }
    Ok(plain_path(path))
}

fn recording_name(path: &Path) -> String {
    path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

fn plain_path(path: PathBuf) -> PathBuf {
    let text = path.display().to_string();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    text.strip_prefix(r"\\?\").map_or(path, PathBuf::from)
}

pub fn show_session_files(host: &Host) -> Result<(), String> {
    match host.recorder().snapshot().session {
        Some(session) if Path::new(&session).is_dir() => open_in_explorer(Path::new(&session), "the session’s files"),
        _ => Err("This session’s files are no longer on disk.".into()),
    }
}

pub fn replay_arguments(recording: Option<&Path>) -> Vec<OsString> {
    recording.map_or_else(Vec::new, |recording| vec![RECORDING_ARGUMENT.into(), recording.as_os_str().to_owned()])
}

pub fn launch_replay_from(executable: &Path, recording: Option<&Path>) -> Result<(), String> {
    if !executable.is_file() {
        return Err(format!("Couldn’t find BattlePlan: {} is missing.", executable.display()));
    }
    Command::new(executable)
        .args(replay_arguments(recording))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Couldn’t start BattlePlan: {}: {error}", executable.display()))
}

pub fn launch_replay(recording: Option<&Path>) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?.with_file_name(REPLAY_EXECUTABLE);
    launch_replay_from(&executable, recording)
}

pub fn open_replay(path: Option<&str>) -> Result<(), String> {
    let recording = path.map(recording_file).transpose()?;
    launch_replay(recording.as_deref())
}

#[cfg(test)]
mod tests {
    use super::{Startup, launch_replay_from, patched, plain_path, replay_arguments};
    use crate::startup::RunValue;
    use replay_settings::{exit::Exit, recorder_settings::RecorderSettings};
    use std::{cell::RefCell, ffi::OsStr, path::PathBuf};

    const OURS: &str = "\"C:\\this\\recorder.exe\"";

    struct Registry(RefCell<Vec<Option<RunValue>>>);

    impl Registry {
        fn holding(value: Option<RunValue>) -> Self {
            Self(RefCell::new(vec![value]))
        }

        fn now(&self) -> Option<RunValue> {
            self.0.borrow().last().cloned().flatten()
        }
    }

    impl Startup for Registry {
        fn read(&self) -> Result<Option<RunValue>, String> {
            Ok(self.now())
        }

        fn set(&self, enabled: bool) -> Result<(), String> {
            self.0.borrow_mut().push(enabled.then(|| RunValue::command(OsStr::new(OURS))));
            Ok(())
        }

        fn put_back(&self, value: Option<&RunValue>) -> Result<(), String> {
            self.0.borrow_mut().push(value.cloned());
            Ok(())
        }
    }

    #[test]
    fn a_settings_change_and_its_windows_startup_value_are_one_admission_so_a_quit_refuses_both_or_neither() {
        let folder = std::env::temp_dir().join(format!("battleplan-recorder-patch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("recorder.json");
        let exit = Exit::new();
        let registry = Registry::holding(None);
        let saved = RecorderSettings::hold_under(&exit, &path, |held| {
            patched(Some(true), &registry, || held.update(|settings| settings.auto_save = true))
        })
        .unwrap();
        assert!(saved.value.auto_save);
        assert_eq!(registry.now(), Some(RunValue::command(OsStr::new(OURS))));

        exit.seal();
        let refused = RecorderSettings::hold_under(&exit, &path, |held| {
            patched(Some(false), &registry, || held.update(|settings| settings.auto_save = false))
        });
        assert!(refused.is_err(), "a patch asked for once Quit commits is refused whole");
        assert_eq!(registry.0.borrow().len(), 2, "With Windows isn’t changed by a patch whose settings were refused");
        assert!(RecorderSettings::load_from(&path).unwrap().auto_save);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_failed_save_puts_back_the_startup_value_windows_held_with_its_type_and_an_unconfirmed_one_keeps_the_new_value() {
        let expanding = "\"%LOCALAPPDATA%\\older install\\battleplan-recorder.exe\" --tray";
        let earlier = RunValue {
            kind: windows_sys::Win32::System::Registry::REG_EXPAND_SZ,
            data: expanding.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect(),
        };
        let registry = Registry::holding(Some(earlier.clone()));
        let failed = patched(Some(true), &registry, || Err(std::io::Error::other("the rename was refused")));
        assert!(failed.is_err());
        assert_eq!(registry.now(), Some(earlier), "the value put back is the one Windows held, bytes and type, not this recorder’s path");

        let registry = Registry::holding(None);
        let unconfirmed = patched(Some(true), &registry, || {
            Ok(replay_settings::exit::Applied::unconfirmed(&std::io::Error::other("the disk didn’t answer")).with(RecorderSettings::default(), ()))
        });
        assert!(unconfirmed.is_ok_and(|applied| applied.warning.is_some()), "an unconfirmed save is applied, and says so");
        assert_eq!(
            registry.now(),
            Some(RunValue::command(OsStr::new(OURS))),
            "the new settings are already the file, so With Windows keeps the value they name"
        );
    }

    #[test]
    fn a_settings_change_admitted_on_arrival_is_saved_though_quit_seals_while_it_waits_on_the_settings_lock() {
        use replay_settings::exit::What;
        let folder = std::env::temp_dir().join(format!("battleplan-recorder-arrival-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("recorder.json");
        let exit: &'static Exit = Box::leak(Box::new(Exit::new()));
        let mut lock = path.as_os_str().to_owned();
        lock.push(".lock");
        let another_writer = replay_settings::exit::lock_file(std::path::Path::new(&lock)).unwrap();
        let receipt = exit.admit(What::Change).unwrap();
        let (started, waiting) = std::sync::mpsc::channel();
        let writer = {
            std::thread::spawn(move || {
                receipt.carry(|| {
                    started.send(()).unwrap();
                    RecorderSettings::hold_under(exit, &path, |held| held.update(|settings| settings.auto_save = true))
                })
            })
        };
        waiting.recv().unwrap();
        assert!(exit.seal(), "Quit seals while the change waits for the settings lock");
        assert!(!exit.empty_within(std::time::Duration::ZERO), "and waits for the change it admitted when it arrived");
        drop(another_writer);
        assert!(writer.join().unwrap().is_ok_and(|applied| applied.value.auto_save), "the change is saved, not refused by the seal");
        assert!(exit.empty_within(std::time::Duration::ZERO));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn plain_paths_keep_the_network_root() {
        let plain = |text: &str| plain_path(PathBuf::from(text)).display().to_string();
        assert_eq!(
            plain(r"\\?\C:\saves\a.battleplan"),
            r"C:\saves\a.battleplan"
        );
        assert_eq!(
            plain(r"\\?\UNC\server\share\a.battleplan"),
            r"\\server\share\a.battleplan"
        );
        assert_eq!(plain(r"D:\a.battleplan"), r"D:\a.battleplan");
    }

    #[test]
    fn battleplan_opens_a_recording_by_its_own_flag_with_the_path_untouched_and_a_missing_app_is_named_in_full() {
        let path = std::path::Path::new(r"C:\Records of mine\Ünïcode – first.battleplan");
        let arguments = replay_arguments(Some(path));
        assert_eq!(arguments, [std::ffi::OsString::from("--recording"), path.as_os_str().to_owned()], "one argument for the path, spaces and all");
        assert!(replay_arguments(None).is_empty(), "Open BattlePlan passes nothing");
        let missing = std::env::temp_dir().join(format!("battleplan-recorder-missing-{}", std::process::id())).join("battleplan.exe");
        assert_eq!(launch_replay_from(&missing, Some(path)), Err(format!("Couldn’t find BattlePlan: {} is missing.", missing.display())));
    }
}
