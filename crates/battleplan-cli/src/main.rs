use std::path::{Path, PathBuf};
use std::process::Command;

const SHIM_ENV: &str = "BATTLEPLAN_CLI_SHIM";

fn sibling_app(current: &Path) -> Option<PathBuf> {
    let dir = current.parent()?;
    let name = if cfg!(windows) { "battleplan.exe" } else { "battleplan" };
    Some(dir.join(name))
}

#[cfg(windows)]
mod platform {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation};
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, GetConsoleCP, GetStdHandle, STD_ERROR_HANDLE,
        STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    pub struct ChildGuard(HANDLE);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned job object handle from `CreateJobObjectW`.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub fn prepare_console() -> std::io::Result<()> {
        unsafe extern "system" fn wait_for_child(kind: u32) -> i32 {
            i32::from(matches!(kind, CTRL_C_EVENT | CTRL_BREAK_EVENT))
        }
        // SAFETY: the callback lives for the process lifetime and only handles interrupts in this shim.
        if unsafe { GetConsoleCP() != 0 && SetConsoleCtrlHandler(Some(wait_for_child), 1) == 0 } {
            return Err(std::io::Error::last_os_error());
        }
        for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: only clear inheritance on our own handles. Command forwards duplicates to the app.
            unsafe {
                let handle = GetStdHandle(stream);
                if !handle.is_null() && handle != INVALID_HANDLE_VALUE && SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) == 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
        }
        Ok(())
    }

    pub fn bind_lifetime(child: &Child) -> Option<ChildGuard> {
        // SAFETY: creating an anonymous job object and configuring `KILL_ON_JOB_CLOSE` only
        // affects processes assigned to that job; any failure is ignored so nested job limits
        // never block launching the app.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).ok()?,
            );
            if ok == 0 || AssignProcessToJobObject(job, child.as_raw_handle()) == 0 {
                CloseHandle(job);
                return None;
            }
            Some(ChildGuard(job))
        }
    }
}

fn main() {
    let target = std::env::current_exe()
        .ok()
        .and_then(|exe| sibling_app(&exe))
        .unwrap_or_else(|| {
            eprintln!("battleplan-cli: could not locate battleplan beside this executable.");
            std::process::exit(4);
        });
    if !target.is_file() {
        eprintln!("battleplan-cli: {} was not found beside this executable.", target.display());
        std::process::exit(4);
    }

    let mut command = Command::new(&target);
    command.args(std::env::args_os().skip(1));
    command.env(SHIM_ENV, "1");

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        eprintln!("battleplan-cli: could not start {}: {error}", target.display());
        std::process::exit(4);
    }

    #[cfg(windows)]
    {
        let mut child = match platform::prepare_console().and_then(|()| command.spawn()) {
            Ok(child) => child,
            Err(error) => {
                eprintln!("battleplan-cli: could not start {}: {error}", target.display());
                std::process::exit(4);
            }
        };
        let _guard = platform::bind_lifetime(&child);
        match child.wait() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(error) => {
                eprintln!("battleplan-cli: failed waiting for {}: {error}", target.display());
                std::process::exit(1);
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("battleplan-cli: could not start {}: {error}", target.display());
            std::process::exit(4);
        }
    }
}
