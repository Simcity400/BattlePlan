use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

pub const STDERR_TAIL_BYTES: usize = 4096;

pub fn hidden_command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub struct Killer {
    #[cfg(windows)]
    job: JobHandle,
    #[cfg(unix)]
    pid: libc::pid_t,
    #[cfg(unix)]
    exited: Mutex<bool>,
}

impl Killer {
    fn attach(child: &Child) -> io::Result<Self> {
        #[cfg(windows)]
        {
            Ok(Self { job: JobHandle::attach(child)? })
        }
        #[cfg(unix)]
        {
            let pid = libc::pid_t::try_from(child.id()).map_err(|_| io::Error::other("child process id out of range"))?;
            Ok(Self { pid, exited: Mutex::new(false) })
        }
    }

    pub fn kill(&self) {
        #[cfg(windows)]
        self.job.terminate();
        #[cfg(unix)]
        {
            let exited = self.exited.lock().unwrap_or_else(PoisonError::into_inner);
            if !*exited {
                // SAFETY: the child is not yet reaped (the waiter marks `exited` before reaping while holding this lock), so the pid still names our child.
                unsafe { libc::kill(self.pid, libc::SIGKILL) };
            }
        }
    }

    #[cfg(unix)]
    fn wait_exit_unreaped(&self) {
        loop {
            // SAFETY: an all-zero siginfo_t is a valid out-parameter for waitid.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: waitid with WNOWAIT only observes our own child's exit and leaves it unreaped.
            let rc = unsafe { libc::waitid(libc::P_PID, self.pid as libc::id_t, &raw mut info, libc::WEXITED | libc::WNOWAIT) };
            if rc == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
        *self.exited.lock().unwrap_or_else(PoisonError::into_inner) = true;
    }
}

#[cfg(windows)]
struct JobHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
// SAFETY: a job object handle is an opaque kernel handle usable from any thread.
unsafe impl Send for JobHandle {}
#[cfg(windows)]
// SAFETY: TerminateJobObject and CloseHandle are thread-safe on a valid job handle.
unsafe impl Sync for JobHandle {}

#[cfg(windows)]
impl JobHandle {
    fn attach(child: &Child) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::{CloseHandle, HANDLE},
            System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
        };
        // SAFETY: null security attributes and name create an anonymous job object.
        let job = unsafe { CreateJobObjectW(None, None) }.map_err(io::Error::other)?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: info is a properly sized JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        // SAFETY: job and the child's process handle are both live.
        let assigned = configured.and_then(|()| unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())) });
        if let Err(error) = assigned {
            // SAFETY: job is a valid handle returned by CreateJobObjectW and closed once here.
            let _ = unsafe { CloseHandle(job) };
            return Err(io::Error::other(error));
        }
        Ok(Self(job))
    }

    fn terminate(&self) {
        // SAFETY: self.0 is a live job handle owned by this value.
        let _ = unsafe { windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
    }
}

#[cfg(windows)]
impl Drop for JobHandle {
    fn drop(&mut self) {
        // SAFETY: self.0 is owned exclusively by this value and closed once.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[derive(Clone, Default)]
pub struct EncoderControl {
    inner: Arc<ControlState>,
}

#[derive(Default)]
struct ControlState {
    terminated: AtomicBool,
    current: Mutex<Option<Arc<Killer>>>,
}

impl EncoderControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn terminate(&self) {
        self.inner.terminated.store(true, Ordering::Release);
        let current = self.inner.current.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(killer) = current {
            killer.kill();
        }
    }

    pub fn is_terminated(&self) -> bool {
        self.inner.terminated.load(Ordering::Acquire)
    }

    pub fn adopt(&self, killer: Arc<Killer>) -> io::Result<()> {
        let mut current = self.inner.current.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_terminated() {
            killer.kill();
            return Err(cancelled());
        }
        *current = Some(killer);
        Ok(())
    }

    pub fn release(&self) {
        self.inner.current.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    pub(crate) fn probe_output(&self, command: Command, timeout: std::time::Duration) -> io::Result<Vec<u8>> {
        if self.is_terminated() {
            return Err(cancelled());
        }
        let mut child = OwnedChild::spawn(command, ChildOptions { stdout: true, stderr_lines: None })?;
        child.close_input();
        let mut stdout = child.take_stdout().ok_or_else(|| io::Error::other("FFmpeg probe has no output pipe"))?;
        self.adopt(child.killer())?;
        let mut output = Vec::new();
        let (read, exit, timed_out) = thread::scope(|scope| {
            let killer = child.killer();
            let (done, finished) = mpsc::channel::<()>();
            let watchdog = scope.spawn(move || {
                let timed_out = matches!(finished.recv_timeout(timeout), Err(mpsc::RecvTimeoutError::Timeout));
                if timed_out {
                    killer.kill();
                }
                timed_out
            });
            let read = stdout.read_to_end(&mut output);
            let exit = if read.is_err() { child.kill_and_wait() } else { child.wait() };
            drop(done);
            (read, exit, watchdog.join().unwrap_or(false))
        });
        self.release();
        if self.is_terminated() {
            return Err(cancelled());
        }
        if timed_out {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "FFmpeg probe timed out"));
        }
        read?;
        if !exit.success() {
            return Err(io::Error::other(exit.describe("FFmpeg probe")));
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stalled_encoder_probes_stop_on_cancel_and_timeout() {
        const STALL: &str = "BATTLEPLAN_TEST_STALL_PROBE";
        if std::env::var_os(STALL).is_some() {
            loop {
                thread::park();
            }
        }
        let stalled = || {
            let mut command = hidden_command(&std::env::current_exe().unwrap());
            command.args(["--exact", "transport::tests::stalled_encoder_probes_stop_on_cancel_and_timeout"]).env(STALL, "1");
            command
        };
        let control = EncoderControl::new();
        let error = control.probe_output(stalled(), Duration::ZERO).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(!control.is_terminated(), "a timeout permits trying another encoder");
        thread::scope(|scope| {
            let probe = scope.spawn(|| control.probe_output(stalled(), Duration::MAX));
            while !probe.is_finished() && control.inner.current.lock().unwrap().is_none() {
                thread::yield_now();
            }
            control.terminate();
            assert_eq!(probe.join().unwrap().unwrap_err().kind(), io::ErrorKind::Interrupted);
            assert!(control.inner.current.lock().unwrap().is_none());
        });
    }
}

pub fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "cancelled")
}

pub fn terminate_when<T>(flag: &AtomicBool, control: &EncoderControl, work: impl FnOnce() -> T) -> T {
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            while !done.load(Ordering::Acquire) {
                if flag.load(Ordering::Acquire) {
                    control.terminate();
                    return;
                }
                thread::park_timeout(std::time::Duration::from_millis(25));
            }
        });
        let out = work();
        done.store(true, Ordering::Release);
        watcher.thread().unpark();
        out
    })
}

#[derive(Default)]
pub struct ChildOptions {
    pub stdout: bool,
    pub stderr_lines: Option<mpsc::Sender<String>>,
}

#[derive(Debug)]
pub struct ChildExit {
    pub status: Option<ExitStatus>,
    pub stderr: String,
    pub write_error: Option<io::Error>,
}

impl ChildExit {
    pub fn success(&self) -> bool {
        self.write_error.is_none() && self.status.is_some_and(|status| status.success())
    }

    pub fn describe(&self, what: &str) -> String {
        if !self.stderr.is_empty() {
            return format!("{what} failed: {}", self.stderr);
        }
        match (&self.status, &self.write_error) {
            (Some(status), _) if !status.success() => format!("{what} exited with status {status}"),
            (_, Some(error)) => format!("{what} stopped taking input: {error}"),
            (None, None) => format!("{what} did not report how it exited"),
            (Some(status), None) => format!("{what} exited with status {status}"),
        }
    }
}

pub struct OwnedChild {
    pid: u32,
    killer: Arc<Killer>,
    input: Option<mpsc::SyncSender<Vec<u8>>>,
    recycled: mpsc::Receiver<Vec<u8>>,
    writer: Option<JoinHandle<Option<io::Error>>>,
    stderr: Option<JoinHandle<String>>,
    waiter: Option<JoinHandle<io::Result<ExitStatus>>>,
    stdout: Option<ChildStdout>,
    written: Arc<AtomicU64>,
    writing: Arc<AtomicBool>,
}

impl OwnedChild {
    pub fn spawn(mut command: Command, options: ChildOptions) -> io::Result<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(if options.stdout { Stdio::piped() } else { Stdio::null() })
            .stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let killer = match Killer::attach(&child) {
            Ok(killer) => Arc::new(killer),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let pid = child.id();
        let stdin = child.stdin.take().ok_or_else(|| io::Error::other("child has no input pipe"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take().map(|pipe| drain_stderr(pipe, options.stderr_lines));
        let (input, frames) = mpsc::sync_channel::<Vec<u8>>(0);
        let (recycle, recycled) = mpsc::sync_channel::<Vec<u8>>(1);
        let written = Arc::new(AtomicU64::new(0));
        let writing = Arc::new(AtomicBool::new(false));
        let writer = spawn_writer(stdin, frames, recycle, Arc::clone(&written), Arc::clone(&writing))?;
        let waiter_killer = Arc::clone(&killer);
        let waiter = thread::Builder::new().name("encoder-child-wait".to_owned()).spawn(move || {
            #[cfg(unix)]
            waiter_killer.wait_exit_unreaped();
            #[cfg(windows)]
            let _ = &waiter_killer;
            child.wait()
        });
        let waiter = match waiter {
            Ok(handle) => handle,
            Err(error) => {
                killer.kill();
                return Err(error);
            }
        };
        Ok(Self { pid, killer, input: Some(input), recycled, writer: Some(writer), stderr, waiter: Some(waiter), stdout, written, writing })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn killer(&self) -> Arc<Killer> {
        Arc::clone(&self.killer)
    }

    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.stdout.take()
    }

    pub fn buffer(&self) -> Vec<u8> {
        let mut buffer = self.recycled.try_recv().unwrap_or_default();
        buffer.clear();
        buffer
    }

    pub fn send(&mut self, message: Vec<u8>) -> io::Result<()> {
        let input = self.input.as_ref().ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "the encoder's input is closed"))?;
        input.send(message).map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the encoder stopped taking input"))
    }

    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    pub fn is_writing(&self) -> bool {
        self.writing.load(Ordering::Acquire)
    }

    pub fn close_input(&mut self) {
        self.input.take();
    }

    pub fn kill(&self) {
        self.killer.kill();
    }

    pub fn wait(mut self) -> ChildExit {
        self.collect()
    }

    pub fn kill_and_wait(mut self) -> ChildExit {
        self.killer.kill();
        self.collect()
    }

    fn collect(&mut self) -> ChildExit {
        self.input.take();
        let status = self.waiter.take().and_then(|handle| handle.join().ok()).and_then(Result::ok);
        let write_error = self.writer.take().and_then(|handle| handle.join().ok()).flatten();
        let stderr = self.stderr.take().and_then(|handle| handle.join().ok()).unwrap_or_default();
        self.stdout.take();
        ChildExit { status, stderr, write_error }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.waiter.is_some() {
            self.killer.kill();
            let _ = self.collect();
        }
    }
}

fn spawn_writer(
    mut stdin: ChildStdin,
    frames: mpsc::Receiver<Vec<u8>>,
    recycle: mpsc::SyncSender<Vec<u8>>,
    written: Arc<AtomicU64>,
    writing: Arc<AtomicBool>,
) -> io::Result<JoinHandle<Option<io::Error>>> {
    thread::Builder::new().name("encoder-child-input".to_owned()).spawn(move || {
        for frame in frames {
            writing.store(true, Ordering::Release);
            let result = stdin.write_all(&frame);
            writing.store(false, Ordering::Release);
            if let Err(error) = result {
                return Some(error);
            }
            written.fetch_add(1, Ordering::AcqRel);
            let _ = recycle.try_send(frame);
        }
        stdin.flush().err()
    })
}

fn drain_stderr(pipe: std::process::ChildStderr, lines: Option<mpsc::Sender<String>>) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut tail = String::new();
        let mut reader = BufReader::new(pipe);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
            let text = String::from_utf8_lossy(&line).trim_end().to_owned();
            line.clear();
            if text.is_empty() {
                continue;
            }
            if let Some(lines) = &lines {
                let _ = lines.send(text.clone());
            }
            if !tail.is_empty() {
                tail.push('\n');
            }
            tail.push_str(&text);
            if tail.len() > STDERR_TAIL_BYTES {
                let mut cut = tail.len() - STDERR_TAIL_BYTES;
                while !tail.is_char_boundary(cut) {
                    cut += 1;
                }
                tail.drain(..cut);
            }
        }
        tail
    })
}
