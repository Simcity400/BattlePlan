use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, IDLE_PRIORITY_CLASS};

const WORK_AHEAD: &str = "work-ahead";
const UNPLUGGED: u8 = 0;
const LOOK: Duration = Duration::from_millis(100);

pub fn on_battery() -> bool {
    // SAFETY: the structure is plain data for which all zeroes is a valid value, and the call only fills it.
    unsafe {
        let mut power: SYSTEM_POWER_STATUS = std::mem::zeroed();
        GetSystemPowerStatus(&raw mut power) != 0 && power.ACLineStatus == UNPLUGGED
    }
}

fn ends_with_this_program(child: &Child) -> io::Result<OwnedHandle> {
    // SAFETY: no name and no security attributes are given; the new handle is owned by nothing else once it is known not to be null.
    let job = unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(raw.cast())
    };
    // SAFETY: the limits are plain data for which all zeroes is a valid value, their size is given, and both handles are open.
    let held = unsafe {
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job.as_raw_handle().cast(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32) != 0
            && AssignProcessToJobObject(job.as_raw_handle().cast(), child.as_raw_handle().cast()) != 0
    };
    if held { Ok(job) } else { Err(io::Error::last_os_error()) }
}

pub fn command(app: &Path, version: &str, recording: &Path) -> Command {
    let mut command = Command::new(app);
    command.args([WORK_AHEAD, version]).arg(recording).env("RAYON_NUM_THREADS", "1");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS);
    command
}

pub fn run_until(mut command: Command, ended: &dyn Fn() -> bool) -> io::Result<()> {
    if ended() {
        return Ok(());
    }
    let mut working = command.spawn()?;
    let _job = match ends_with_this_program(&working) {
        Ok(job) => job,
        Err(error) => {
            working.kill()?;
            return Err(error);
        }
    };
    loop {
        if let Some(status) = working.try_wait()? {
            return if status.success() { Ok(()) } else { Err(io::Error::other(format!("{} ended with {status}", command.get_program().display()))) };
        }
        if ended() {
            working.kill()?;
            return working.wait().map(drop);
        }
        std::thread::sleep(LOOK);
    }
}
