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
        // Command forwards duplicates. Inheriting the originals too keeps the caller's
        // pipes open in a detached session even after it redirects its own streams.
        for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: only change the inheritance flag on this process's standard handles.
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

#[cfg(test)]
mod tests {
    use super::sibling_app;
    use std::path::Path;

    #[cfg(windows)]
    #[test]
    fn the_guarded_app_can_start_a_detached_session() {
        use std::io::{Read, Write};
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};
        use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
        use windows_sys::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;

        const ROLE: &str = "BATTLEPLAN_TEST_GUARDED_APP";
        const TEST: &str = "tests::the_guarded_app_can_start_a_detached_session";
        let mut command = Command::new(std::env::current_exe().unwrap());
        if std::env::var_os(ROLE).is_some() {
            super::platform::prepare_console().unwrap();
            std::io::stdin().read_exact(&mut [0]).unwrap();
            for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                let mut flags = 0;
                // SAFETY: all three streams are pipes supplied by this test's parent.
                assert_ne!(unsafe { GetHandleInformation(GetStdHandle(stream), &raw mut flags) }, 0);
                assert_eq!(flags & HANDLE_FLAG_INHERIT, 0, "a detached session would keep the caller's original pipe open");
            }
            let session = command
                .arg("--list")
                .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
                .status()
                .expect("the session can leave the CLI job");
            assert!(session.success());
            return;
        }

        let mut app = command
            .args(["--exact", TEST])
            .env(ROLE, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _guard = super::platform::bind_lifetime(&app).expect("guard the app before it launches a session");
        app.stdin.take().unwrap().write_all(&[1]).unwrap();
        let output = app.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
        assert!(stdout.contains(&format!("{TEST}: test")), "the child must still receive stdout");
    }

    #[test]
    fn locates_battleplan_beside_shim() {
        let exe = Path::new("/opt/battleplan/battleplan-cli.exe");
        let expected = if cfg!(windows) {
            Path::new("/opt/battleplan/battleplan.exe")
        } else {
            Path::new("/opt/battleplan/battleplan")
        };
        assert_eq!(sibling_app(exe).as_deref(), Some(expected));
    }
}
