use crate::{
    fault::{Cause, Fault},
    host::Host,
    recordings::{Live, Recordings},
    startup,
    worker::{Recorder, recordings_changed, shared_folders, shelves},
};
use replay_data::identity::is_campaign_uuid;
use replay_settings::{
    exit::What,
    recorder_settings::{NextLoad, RecorderSettings},
    shared_folders::Store,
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
    pub recordings_folder: String,
    pub folders_unread: Option<String>,
    pub proton: bool,
    pub start_with_windows: bool,
    pub warning: Option<String>,
}

fn view(settings: RecorderSettings) -> Result<SettingsView, Fault> {
    let (folders, default, folders_unread) = shared_folders();
    let proton = crate::worker::proton_library().is_some();
    Ok(SettingsView {
        settings,
        recordings_folder: folders.effective_recordings(&default).display().to_string(),
        folders_unread,
        proton,
        start_with_windows: !proton && startup::starts_with_windows().map_err(|error| Fault::new(Cause::Unknown, error))?,
        warning: None,
    })
}

fn update(change: impl FnOnce(&mut RecorderSettings)) -> Result<SettingsView, Fault> {
    change_settings(None, change)
}

fn settings_fault(error: &std::io::Error) -> Fault {
    Fault::io(error, format!("{}: {error}", RecorderSettings::path().display()))
}

fn change_settings(
    start_with_windows: Option<bool>,
    change: impl FnOnce(&mut RecorderSettings),
) -> Result<SettingsView, Fault> {
    let applied = RecorderSettings::hold_at(&RecorderSettings::path(), |held| {
        patched(start_with_windows, &Windows, || held.update(change))
    })
    .map_err(|error| settings_fault(&error))?;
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

pub fn recorder_settings() -> Result<SettingsView, Fault> {
    RecorderSettings::load()
        .map_err(|error| settings_fault(&error))
        .and_then(view)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsPatch {
    pub record_every_campaign: Option<bool>,
    pub auto_save: Option<bool>,
    pub show_after_save: Option<bool>,
    pub start_with_windows: Option<bool>,
    pub start_with_replay: Option<bool>,
}

pub fn update_recorder_settings(host: &Host, patch: SettingsPatch) -> Result<SettingsView, Fault> {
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
            set(&mut settings.show_after_save, patch.show_after_save);
            set(&mut settings.start_with_replay, patch.start_with_replay);
        })
    })?;
    recorder.settings_changed();
    Ok(view)
}

pub fn set_campaign_choice(host: &Host, campaign: &str, record: Option<bool>, next: Option<NextLoad>) -> Result<SettingsView, Fault> {
    if !is_campaign_uuid(campaign.as_bytes()) {
        return Err(Fault::new(Cause::Gone, format!("{campaign:?} isn’t a campaign identifier")));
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

pub fn choose_user_folder(host: &Host, pick: Pick<'_>) -> Result<Option<SettingsView>, Fault> {
    let (folders, _, _) = shared_folders();
    let current = folders.user.or_else(|| recorder::controller::resolve_user_directory().ok()).unwrap_or_default();
    let Some(folder) = pick("Choose the Hearts of Iron IV Paradox user folder", &current) else {
        return Ok(None);
    };
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Fault::new(Cause::Missing, folder.display().to_string()));
    }
    let store = Store::process().map_err(|error| Fault::new(Cause::Unknown, error.to_string()))?;
    let receipt = host.recorder().admit(What::Change)?;
    let applied = receipt.carry(|| store.change(|shared| {
        shared.user = Some(folder);
        Ok(())
    })).map_err(|error| path_fault(&error, &store.path))?;
    host.recorder().settings_changed();
    Ok(Some(SettingsView { warning: applied.warning, ..recorder_settings()? }))
}

pub fn choose_recordings_folder(host: &Host, pick: Pick<'_>) -> Result<Option<SettingsView>, Fault> {
    let (folders, default, _) = shared_folders();
    let current = folders.effective_recordings(&default);
    let Some(folder) = pick("Choose where recordings are saved", &current) else {
        return Ok(None);
    };
    let store = Store::process().map_err(|error| Fault::new(Cause::Unknown, error.to_string()))?;
    let receipt = host.recorder().admit(What::Change)?;
    let applied = receipt.carry(|| store.choose_recordings(folder)).map_err(|error| Fault::io(&error, format!("{}: {error}", store.path.display())))?;
    host.recorder().settings_changed();
    recordings_changed(host);
    let view = recorder_settings()?;
    Ok(Some(SettingsView { warning: applied.warning, ..view }))
}

fn path_fault(error: &std::io::Error, path: &Path) -> Fault {
    Fault::io(error, format!("{}: {error}", path.display()))
}

fn open_in_explorer(folder: &Path) -> Result<(), Fault> {
    Command::new("explorer")
        .arg(folder)
        .spawn()
        .map(|_| ())
        .map_err(|error| path_fault(&error, folder))
}

pub fn open_recordings_folder() -> Result<(), Fault> {
    let (folders, default, _) = shared_folders();
    let folder = folders.effective_recordings(&default);
    std::fs::create_dir_all(&folder).map_err(|error| path_fault(&error, &folder))?;
    open_in_explorer(&folder)
}

pub fn recordings(host: &Host, panel: &str, visit: u64, open: bool) -> Result<Recordings, Fault> {
    let library = host.library();
    let view = library.view(panel, visit, open);
    let shelves = shelves();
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
    let listed = library.list_with_open(&shelves, view, &live, &recorder.flags(), move || recordings_changed(&named), |path| host.open_recorded(path));
    Ok(listed)
}

fn waiting_part(
    recorder: &Recorder,
    session: &str,
    campaign: &str,
) -> Result<(PathBuf, Option<PathBuf>), Fault> {
    let session = PathBuf::from(session)
        .canonicalize()
        .map_err(|error| path_fault(&error, Path::new(session)))?;
    if !is_campaign_uuid(campaign.as_bytes()) {
        return Err(Fault::new(Cause::Gone, format!("{campaign:?} isn’t a campaign identifier")));
    }
    if let Some(target) = recorder.live_target(&session) {
        return Ok((session, Some(target)));
    }
    let (folders, default, _) = shared_folders();
    let known = folders.session_roots(&default).iter().any(|root| {
        root.join("sessions")
            .canonicalize()
            .is_ok_and(|sessions| session.parent() == Some(sessions.as_path()))
    });
    if !known {
        return Err(Fault::new(Cause::Gone, format!("{} isn’t in a recordings folder", session.display())));
    }
    Ok((session, None))
}

pub fn act_on_waiting(host: &Host, session: &str, campaign: &str, discard: bool) -> Result<Option<String>, Fault> {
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
        receipt.carry(|| finish_waiting(&waiting, discard))
    });
    recordings_changed(host);
    result.map_err(Fault::from)
}

fn finish_waiting(waiting: &recorder::controller::WaitingLock, discard: bool) -> Result<Option<String>, String> {
    if discard {
        return waiting.discard().map(|()| None);
    }
    waiting.save().map(|saved| saved.by_tag)
}

pub fn reveal_recording(path: &str) -> Result<(), Fault> {
    let path = recording_file(path)?;
    Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|error| path_fault(&error, &path))
}

fn recording_file(path: &str) -> Result<PathBuf, Fault> {
    let path = PathBuf::from(path)
        .canonicalize()
        .map_err(|error| path_fault(&error, Path::new(path)))?;
    if !path.is_file() || !replay_files::recording_files::is_recording(&path) {
        return Err(Fault::new(Cause::NotRecording, path.display().to_string()));
    }
    Ok(plain_path(path))
}

fn plain_path(path: PathBuf) -> PathBuf {
    let text = path.display().to_string();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    text.strip_prefix(r"\\?\").map_or(path, PathBuf::from)
}

pub fn show_session_files(host: &Host) -> Result<(), Fault> {
    match host.recorder().snapshot().session {
        Some(session) if Path::new(&session).is_dir() => open_in_explorer(Path::new(&session)),
        Some(session) => Err(Fault::new(Cause::Gone, session)),
        None => Err(Fault::bare(Cause::Gone)),
    }
}

pub fn replay_arguments(recording: Option<&Path>) -> Vec<OsString> {
    recording.map_or_else(Vec::new, |recording| vec![RECORDING_ARGUMENT.into(), recording.as_os_str().to_owned()])
}

pub fn launch_replay_from(executable: &Path, recording: Option<&Path>) -> Result<(), Fault> {
    if !executable.is_file() {
        return Err(Fault::new(Cause::Missing, format!("{} is missing", executable.display())));
    }
    Command::new(executable)
        .args(replay_arguments(recording))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(|_| ())
        .map_err(|error| path_fault(&error, executable))
}

pub fn launch_replay(recording: Option<&Path>) -> Result<(), Fault> {
    let executable = std::env::current_exe().map_err(|error| Fault::io(&error, error.to_string()))?.with_file_name(REPLAY_EXECUTABLE);
    launch_replay_from(&executable, recording)
}

pub fn open_replay(path: Option<&str>) -> Result<(), Fault> {
    let recording = path.map(recording_file).transpose()?;
    launch_replay(recording.as_deref())
}
