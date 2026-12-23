use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use replay_settings::recorder_settings::{RECORDER_INSTANCE, RecorderSettings, STARTED_WITH_REPLAY};
use windows_sys::Win32::System::JobObjects::IsProcessInJob;
use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, GetCurrentProcess};

pub const RECORDER: &str = "battleplan-recorder.exe";
pub const HELD: &str = "BattlePlan Recorder wasn’t started with BattlePlan: whatever opened BattlePlan would close the recorder with it, ending a recording. Start BattlePlan Recorder from the Start menu, or turn on Start with Windows in its settings.";
pub(crate) const NOT_STARTED: &str = "BattlePlan Recorder couldn’t start";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Start,
    Off,
    Running,
    Absent,
}

pub fn decide(folders: &platform::Folders, recorder: &Path, instance: &str) -> Decision {
    if !RecorderSettings::load_in(folders).is_ok_and(|settings| settings.start_with_replay) {
        Decision::Off
    } else if !recorder.is_file() {
        Decision::Absent
    } else if running(instance) {
        Decision::Running
    } else {
        Decision::Start
    }
}

fn running(instance: &str) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let name: Vec<u16> = instance.encode_utf16().chain([0]).collect();
    // SAFETY: the name is NUL-terminated and outlives the call; a handle that opens is closed at once.
    unsafe {
        let held = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if held.is_null() {
            return false;
        }
        CloseHandle(held);
    }
    true
}

pub fn command(recorder: &Path) -> Command {
    let mut command = Command::new(recorder);
    command.arg(STARTED_WITH_REPLAY);
    command
}

fn in_a_job(process: std::os::windows::io::RawHandle) -> Option<bool> {
    let mut held = 1;
    // SAFETY: the handle names a live process this one may query, and the call only writes `held`.
    (unsafe { IsProcessInJob(process, std::ptr::null_mut(), &raw mut held) } != 0).then_some(held != 0)
}

pub fn launch(command: &mut Command) -> Result<Child, String> {
    let spawned = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB).spawn();
    let mut child = match spawned {
        Ok(child) => child,
        // SAFETY: the pseudo handle of this process is always valid.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied && in_a_job(unsafe { GetCurrentProcess() }) == Some(true) => return Err(HELD.to_owned()),
        Err(error) => return Err(format!("{NOT_STARTED}: {error}")),
    };
    let refused = match in_a_job(child.as_raw_handle()) {
        Some(false) => return Ok(child),
        Some(true) => HELD.to_owned(),
        None => format!("{NOT_STARTED}: {}", io::Error::last_os_error()),
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(refused)
}

pub fn beside_replay() -> Result<std::path::PathBuf, String> {
    std::env::current_exe().map(|path| path.with_file_name(RECORDER)).map_err(|error| format!("{NOT_STARTED}: {error}"))
}

pub fn open_panel() -> Result<(), String> {
    let recorder = beside_replay()?;
    if !recorder.is_file() {
        return Err(format!("BattlePlan Recorder not found: {}", recorder.display()));
    }
    launch(&mut Command::new(recorder)).map(drop)
}

pub fn start_with_replay(folders: &platform::Folders) -> Result<Option<Child>, String> {
    let recorder = beside_replay()?;
    match decide(folders, &recorder, RECORDER_INSTANCE) {
        Decision::Start => launch(&mut command(&recorder)).map(Some),
        Decision::Off | Decision::Running | Decision::Absent => Ok(None),
    }
}
