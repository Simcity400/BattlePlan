use std::io;
use std::process::Command;

pub struct Tied {
    pid: u32,
    end: imp::End,
}

pub struct Waiting {
    child: std::process::Child,
    gone: imp::Gone,
}

pub fn spawn(command: &mut Command, background: bool) -> io::Result<(Tied, Waiting)> {
    let (child, end, gone) = imp::spawn(command, background)?;
    Ok((Tied { pid: child.id(), end }, Waiting { child, gone }))
}

impl Tied {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn stop(&self) {
        self.end.stop(self.pid);
    }
}

impl Drop for Tied {
    fn drop(&mut self) {
        self.end.stop(self.pid);
    }
}

impl Waiting {
    pub fn wait(mut self) -> io::Result<Option<i32>> {
        self.gone.until_exited(self.child.id());
        self.child.wait().map(|status| status.code())
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME};

    pub struct End(OwnedHandle);
    pub struct Gone;

    const STOPPED: u32 = 1;

    impl End {
        pub fn stop(&self, _pid: u32) {
            // SAFETY: the job handle is owned by this value and open; terminating a job whose processes have already ended is harmless.
            unsafe {
                TerminateJobObject(self.0.as_raw_handle() as HANDLE, STOPPED);
            }
        }
    }

    impl Gone {
        pub fn until_exited(&self, _pid: u32) {}
    }

    fn job() -> io::Result<OwnedHandle> {
        // SAFETY: both pointers may be null: no security attributes (so the handle is not inherited) and no name.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was just created and is owned by nothing else.
        let job = unsafe { OwnedHandle::from_raw_handle(raw.cast()) };
        // SAFETY: the structure is plain data for which all zeroes is a valid value.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the job handle is open and the pointer and size describe the structure above.
        let set = unsafe { SetInformationJobObject(job.as_raw_handle() as HANDLE, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: a thread snapshot of the whole system takes no pointers.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the snapshot handle was just created and is owned by nothing else.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.cast()) };
        // SAFETY: the structure is plain data for which all zeroes is a valid value; its size field is set before use.
        let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut resumed = 0;
        // SAFETY: the snapshot handle is open and the entry is sized as the call requires.
        let mut more = unsafe { Thread32First(snapshot.as_raw_handle() as HANDLE, &raw mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: opening a thread by id takes no pointers; a null result is checked.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if !thread.is_null() {
                    // SAFETY: the thread handle was just opened with the right to resume it, and is closed once.
                    unsafe {
                        if ResumeThread(thread) != u32::MAX {
                            resumed += 1;
                        }
                        CloseHandle(thread);
                    }
                }
            }
            // SAFETY: as for the first entry.
            more = unsafe { Thread32Next(snapshot.as_raw_handle() as HANDLE, &raw mut entry) } != 0;
        }
        if resumed == 0 {
            return Err(io::Error::other(format!("the new process {pid} had no thread to resume")));
        }
        Ok(())
    }

    fn abandon(child: &mut Child, why: io::Error) -> io::Error {
        let _ = child.kill();
        let _ = child.wait();
        why
    }

    pub fn spawn(command: &mut Command, background: bool) -> io::Result<(Child, End, Gone)> {
        let job = job()?;
        let quiet = if background { BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW } else { 0 };
        let mut child = command.creation_flags(CREATE_SUSPENDED | quiet).spawn()?;
        // SAFETY: both handles are open: the job is owned above and the process handle by the child.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle() as HANDLE, child.as_raw_handle() as HANDLE) } == 0 {
            return Err(abandon(&mut child, io::Error::last_os_error()));
        }
        if let Err(why) = resume(child.id()) {
            return Err(abandon(&mut child, why));
        }
        Ok((child, End(job), Gone))
    }
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::{Arc, Mutex, PoisonError};

    pub struct End(Arc<Mutex<bool>>);
    pub struct Gone(Arc<Mutex<bool>>);

    impl End {
        pub fn stop(&self, pid: u32) {
            let reaped = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if !*reaped {
                // SAFETY: the child has not been reaped (the flag is set, under this lock, before it is), so the id still names it.
                unsafe {
                    libc::kill(pid as libc::pid_t, libc::SIGKILL);
                }
            }
        }
    }

    impl Gone {
        pub fn until_exited(&self, pid: u32) {
            loop {
                // SAFETY: the structure is plain data for which all zeroes is a valid value.
                let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
                // SAFETY: waits for the child without reaping it, so its id stays reserved; the pointer is to the structure above.
                let waited = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &raw mut info, libc::WEXITED | libc::WNOWAIT) };
                if waited == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    break;
                }
            }
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        }
    }

    #[cfg(target_os = "linux")]
    fn tie(command: &mut Command) {
        let parent = std::process::id();
        // SAFETY: the closure runs in the forked child before exec and calls only async-signal-safe functions (prctl, getppid).
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong, 0, 0, 0) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn tie(_command: &mut Command) {}

    pub fn spawn(command: &mut Command, _background: bool) -> io::Result<(Child, End, Gone)> {
        tie(command);
        let child = command.spawn()?;
        let reaped = Arc::new(Mutex::new(false));
        Ok((child, End(Arc::clone(&reaped)), Gone(reaped)))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    use super::spawn;

    const OWNER: &str = "PLATFORM_CHILD_OWNER";
    const SAID: &str = "tied child ";
    const BOUND_MS: u32 = 20_000;

    fn lingering() -> Command {
        if cfg!(windows) {
            let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_default();
            let mut command = Command::new(root.join("System32").join("PING.EXE"));
            command.args(["-n", "120", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("/bin/sleep");
            command.arg("120");
            command
        }
    }

    fn quiet(mut command: Command) -> Command {
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command
    }

    #[cfg(windows)]
    fn gone_within(pid: u32, millis: u32) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        // SAFETY: opening a process by id takes no pointers; a null result means no such process.
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if process.is_null() {
            return true;
        }
        // SAFETY: the handle was just opened with the right to wait on it, and is closed once.
        unsafe {
            let waited = WaitForSingleObject(process, millis);
            CloseHandle(process);
            waited == WAIT_OBJECT_0
        }
    }

    #[cfg(target_os = "linux")]
    fn gone_within(pid: u32, millis: u32) -> bool {
        // SAFETY: pidfd_open takes an id and flags; a negative result is checked.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) } as libc::c_int;
        if fd < 0 {
            return std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        }
        let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd for an open descriptor, which is closed once afterwards.
        unsafe {
            let ready = libc::poll(&raw mut poll, 1, millis as libc::c_int);
            libc::close(fd);
            ready == 1
        }
    }

    #[test]
    fn stopping_a_tied_child_ends_it_and_its_wait_returns() {
        let (tied, waiting) = spawn(&mut quiet(lingering()), true).expect("the stand-in child starts");
        tied.stop();
        let code = waiting.wait().expect("the wait returns");
        assert_ne!(code, Some(0), "it was ended, it did not finish");
        assert!(gone_within(tied.pid(), BOUND_MS));
    }

    #[test]
    fn dropping_the_owner_ends_the_child() {
        let (tied, waiting) = spawn(&mut quiet(lingering()), true).expect("the stand-in child starts");
        let pid = tied.pid();
        drop(tied);
        waiting.wait().expect("the wait returns");
        assert!(gone_within(pid, BOUND_MS));
    }

    #[test]
    fn a_tied_child_ends_when_its_owner_is_killed() {
        if std::env::var_os(OWNER).is_some() {
            let (tied, _waiting) = spawn(&mut quiet(lingering()), true).expect("the stand-in child starts");
            println!("{SAID}{}", tied.pid());
            std::io::stdout().flush().unwrap();
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            std::mem::forget(tied);
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let mut owner = Command::new(exe)
            .args(["--exact", "child::tests::a_tied_child_ends_when_its_owner_is_killed", "--nocapture", "--test-threads", "1"])
            .env(OWNER, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let said = BufReader::new(owner.stdout.take().unwrap()).lines().map_while(Result::ok).find_map(|line| line.split_once(SAID).and_then(|(_, pid)| pid.split_whitespace().next()?.parse::<u32>().ok()));
        let Some(pid) = said else {
            let _ = owner.kill();
            panic!("the owner never said its child's id");
        };
        assert!(!gone_within(pid, 0), "the child {pid} is alive while its owner is");
        owner.kill().unwrap();
        owner.wait().unwrap();
        assert!(gone_within(pid, BOUND_MS), "the child {pid} ended when its owner was killed");
    }
}
