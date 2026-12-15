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
pub const NOT_STARTED: &str = "BattlePlan Recorder couldn’t start";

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

fn beside_replay() -> Result<std::path::PathBuf, String> {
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

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject};
    use windows_sys::Win32::System::Threading::{CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject};

    use super::*;

    const ROLE: &str = "BATTLEPLAN_TEST_RECORDER_LAUNCH_ROLE";

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_recorder_starts_with_the_replay_only_when_its_setting_says_so() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-recorder-launch-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&root.0);
        let install = root.0.join("Programs with spaces").join("BattlePlan Ünïcødé");
        std::fs::create_dir_all(&install).unwrap();
        let recorder = install.join(RECORDER);
        let folders = platform::Folders::under(&root.0.join("profile"), &root.0.join("profile"));
        let instance = format!("Local\\BattlePlan.Test.{}.Recorder", std::process::id());
        assert_eq!(decide(&folders, &recorder, &instance), Decision::Off, "a new viewer has not opted into starting Recorder");
        std::fs::write(&recorder, b"stand-in").unwrap();
        assert_eq!(decide(&folders, &recorder, &instance), Decision::Off);
        let _ = RecorderSettings::update_in(&folders, |settings| settings.start_with_replay = false).unwrap();
        assert_eq!(decide(&folders, &recorder, &instance), Decision::Off, "the profile's own setting turns it off");
        let _ = RecorderSettings::update_in(&folders, |settings| settings.start_with_replay = true).unwrap();
        assert_eq!(decide(&folders, &install.join("absent.exe"), &instance), Decision::Absent);
        let name: Vec<u16> = instance.encode_utf16().chain([0]).collect();
        // SAFETY: the name is NUL-terminated; the mutex is closed below.
        let held = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        assert!(!held.is_null());
        assert_eq!(decide(&folders, &recorder, &instance), Decision::Running, "a recorder already running is left alone");
        // SAFETY: the handle was created above and is closed once.
        unsafe { CloseHandle(held) };
        assert_eq!(decide(&folders, &recorder, &instance), Decision::Start);
        let launched = command(&recorder);
        assert_eq!(launched.get_program(), recorder.as_os_str(), "the recorder beside the replay, by its full path and never through PATH");
        assert_eq!(launched.get_args().collect::<Vec<_>>(), [STARTED_WITH_REPLAY], "exactly one argument");
    }

    fn this_test(role: &str, test: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", test, "--nocapture", "--test-threads=1"]).env(ROLE, role);
        command
    }

    #[test]
    fn stand_in_recorder() {
        if std::env::var(ROLE).as_deref() == Ok("recorder") {
            loop {
                std::thread::park();
            }
        }
    }

    #[test]
    fn stand_in_replay() {
        if std::env::var(ROLE).as_deref() != Ok("replay") {
            return;
        }
        let mut input = std::io::stdin().lock();
        input.read_line(&mut String::new()).unwrap();
        let line = match launch(&mut this_test("recorder", "recorder_launch::tests::stand_in_recorder")) {
            Ok(child) => format!("launched {}", child.id()),
            Err(refusal) => format!("refused {refusal}"),
        };
        let mut out = std::io::stdout().lock();
        writeln!(out, "\n{line}").unwrap();
        out.flush().unwrap();
        input.read_line(&mut String::new()).unwrap();
    }

    fn job(breakaway: bool) -> HANDLE {
        // SAFETY: an unnamed job with default security; the limits structure outlives the call that reads it.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            assert!(!job.is_null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | if breakaway { JOB_OBJECT_LIMIT_BREAKAWAY_OK } else { 0 };
            assert_ne!(SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32), 0);
            job
        }
    }

    #[test]
    fn a_recorder_that_would_end_with_the_replay_is_refused_by_name() {
        if std::env::var_os(ROLE).is_some() {
            return;
        }
        // SAFETY: the pseudo handle of this process is always valid.
        let runner_held = in_a_job(unsafe { GetCurrentProcess() }) == Some(true);
        for (outer_breakaway, nested, frees) in [(true, false, true), (false, false, false), (false, true, false)] {
            let outer = job(outer_breakaway);
            let inner = nested.then(|| job(true));
            let mut replay = this_test("replay", "recorder_launch::tests::stand_in_replay").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
            for job in std::iter::once(outer).chain(inner) {
                // SAFETY: both handles are live: the job was made above and the replay stand-in was just spawned.
                assert_ne!(unsafe { AssignProcessToJobObject(job, replay.as_raw_handle()) }, 0);
            }
            writeln!(replay.stdin.take().unwrap()).unwrap();
            let line = BufReader::new(replay.stdout.take().unwrap()).lines().map(Result::unwrap).find(|line| line.starts_with("launched ") || line.starts_with("refused ")).expect("the replay stand-in reports its launch");
            let close = || {
                for job in std::iter::once(outer).chain(inner) {
                    // SAFETY: each job handle was made above and is closed once; closing ends the stand-ins it holds.
                    unsafe { CloseHandle(job) };
                }
            };
            if !frees || runner_held && line.starts_with("refused ") {
                assert_eq!(line, format!("refused {HELD}"), "breakaway allowed {outer_breakaway}, nested {nested}");
                close();
                replay.wait().unwrap();
                continue;
            }
            let pid: u32 = line.strip_prefix("launched ").unwrap().parse().unwrap();
            // SAFETY: the pid was just reported by the stand-in that spawned it; the handle is closed below.
            let recorder = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
            assert!(!recorder.is_null());
            close();
            replay.wait().unwrap();
            // SAFETY: the handle was opened above; the stand-in recorder this test caused to start is ended and the handle closed.
            let outlived = unsafe {
                let outlived = WaitForSingleObject(recorder, 0) == WAIT_TIMEOUT;
                TerminateProcess(recorder, 0);
                CloseHandle(recorder);
                outlived
            };
            assert!(outlived, "the recorder ended with the replay's job");
        }
    }
}
