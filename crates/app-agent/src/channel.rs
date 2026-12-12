use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const LONGEST_FRAME: usize = 256 << 20;

pub struct Frame {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl Frame {
    pub fn new(limit: usize) -> Self {
        Self { bytes: Vec::new(), limit, exceeded: false }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn exceeded(&self) -> bool {
        self.exceeded
    }
}

impl Write for Frame {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.exceeded || bytes.len() > self.limit - self.bytes.len() {
            self.exceeded = true;
            return Err(io::Error::new(io::ErrorKind::FileTooLarge, "a message larger than any frame"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn reply_too_large() -> crate::Failure {
    crate::Failure::failed("session.replyTooLarge", "The reply exceeds the session's 256 MiB message limit.").hint("Read smaller pages with --limit and --after, or use data export to write the full result to a file.")
}

pub fn write_frame(stream: &mut impl Write, value: &Value) -> io::Result<()> {
    write_bounded(stream, value, LONGEST_FRAME, false)
}

fn write_bounded(stream: &mut impl Write, value: &Value, limit: usize, reply: bool) -> io::Result<()> {
    let mut frame = Frame::new(limit);
    if let Err(error) = serde_json::to_writer(&mut frame, value) {
        if !reply || !frame.exceeded() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, error));
        }
        let mut failed = crate::Reply::failed(reply_too_large());
        failed.session = value["session"].as_str().map(str::to_owned);
        frame = Frame::new(limit);
        serde_json::to_writer(&mut frame, &failed.into_envelope(value["command"].as_str().unwrap_or("session"))).map_err(io::Error::other)?;
    }
    stream.write_all(&(frame.bytes.len() as u32).to_le_bytes())?;
    stream.write_all(&frame.bytes)?;
    stream.flush()
}

pub fn read_frame(stream: &mut impl Read) -> io::Result<Option<Value>> {
    let mut length = [0_u8; 4];
    match stream.read_exact(&mut length) {
        Ok(()) => {}
        Err(error) if matches!(error.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe) => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > LONGEST_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a frame longer than any BattlePlan sends"));
    }
    let mut bytes = vec![0_u8; length];
    stream.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map(Some).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn digest(parts: &[&[u8]]) -> String {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hasher.finalize().to_hex()[..32].to_owned()
}

#[cfg(windows)]
pub use pipe::{Listener, Stream, connect, endpoint, user_sid, windows_session};

#[cfg(target_os = "linux")]
pub use socket::{Listener, Stream, connect, endpoint};

#[cfg(windows)]
mod pipe {
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW};
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcessToken};

    pub type Stream = std::fs::File;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub fn user_sid() -> Result<String, String> {
        let failed = |what: &str| format!("Couldn’t read which user runs BattlePlan ({what}): {}", io::Error::last_os_error());
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo handle of this process is always valid, and the token handle is written into `token`.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
            return Err(failed("token"));
        }
        // SAFETY: the token was just opened by this process and is owned here.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut length = 0_u32;
        // SAFETY: a null buffer of zero bytes asks only for the length needed.
        unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, std::ptr::null_mut(), 0, &raw mut length) };
        let mut buffer = vec![0_u64; (length as usize).div_ceil(8)];
        // SAFETY: the buffer holds at least `length` bytes and is aligned for TOKEN_USER.
        if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, buffer.as_mut_ptr().cast(), length, &raw mut length) } == 0 {
            return Err(failed("user"));
        }
        // SAFETY: GetTokenInformation filled the buffer with a TOKEN_USER whose SID points into the same buffer.
        let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: the SID is valid while the buffer lives, and the string is allocated by the call and freed below.
        if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
            return Err(failed("SID"));
        }
        // SAFETY: the string is NUL-terminated and stays allocated until LocalFree.
        let sid = unsafe {
            let length = (0..).take_while(|&at| *text.add(at) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            LocalFree(text.cast());
            sid
        };
        Ok(sid)
    }

    pub fn windows_session() -> Result<u32, String> {
        let mut session = 0_u32;
        // SAFETY: both calls only write into `session`.
        if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &raw mut session) } == 0 {
            return Err(format!("Couldn’t read which Windows session runs BattlePlan: {}", io::Error::last_os_error()));
        }
        Ok(session)
    }

    pub fn endpoint(kind: &str, parts: &[&[u8]]) -> Result<String, String> {
        let user = user_sid()?;
        let mut all: Vec<&[u8]> = vec![user.as_bytes()];
        all.extend_from_slice(parts);
        Ok(format!(r"\\.\pipe\BattlePlan.{}.{}.{kind}", windows_session()?, super::digest(&all)))
    }

    fn create(name: &str, first: bool) -> io::Result<OwnedHandle> {
        let user = user_sid().map_err(io::Error::other)?;
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let only_this_user = wide(&format!("D:P(A;;GA;;;{user})"));
        // SAFETY: the descriptor string is NUL-terminated, and the descriptor is allocated by the call and freed below.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(only_this_user.as_ptr(), SDDL_REVISION_1, &raw mut descriptor, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
        let name = wide(name);
        let first = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        // SAFETY: the name and attributes outlive the call, and the descriptor is freed once the pipe holds its own copy.
        let (handle, error) = unsafe {
            let handle = CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | first, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 1 << 16, 1 << 16, 0, &raw const attributes);
            let error = GetLastError();
            LocalFree(descriptor);
            (handle, error)
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        // SAFETY: the pipe handle was just created and is owned here.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    pub struct Listener {
        name: String,
        next: Option<OwnedHandle>,
    }

    impl Listener {
        pub fn bind(name: &str) -> io::Result<Self> {
            let first = create(name, true).map_err(|error| if error.raw_os_error() == Some(5) { io::Error::new(io::ErrorKind::AddrInUse, format!("{name} is already served")) } else { error })?;
            Ok(Listener { name: name.to_owned(), next: Some(first) })
        }

        pub fn accept(&mut self) -> io::Result<Stream> {
            let handle = match self.next.take() {
                Some(handle) => handle,
                None => create(&self.name, false)?,
            };
            loop {
                // SAFETY: the handle is a pipe instance this server owns; a synchronous connect waits for a client.
                if unsafe { ConnectNamedPipe(handle.as_raw_handle(), std::ptr::null_mut()) } != 0 {
                    break;
                }
                // SAFETY: GetLastError reads this thread's last error, set by the call above.
                match unsafe { GetLastError() } {
                    ERROR_PIPE_CONNECTED => break,
                    // SAFETY: a client opened this instance and closed it before the connect; disconnecting frees the instance for the next client.
                    ERROR_NO_DATA => unsafe {
                        DisconnectNamedPipe(handle.as_raw_handle());
                    },
                    error => return Err(io::Error::from_raw_os_error(error as i32)),
                }
            }
            self.next = create(&self.name, false).ok();
            Ok(std::fs::File::from(handle))
        }
    }

    pub fn connect(name: &str, within: Duration) -> io::Result<Stream> {
        let open = || std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION).open(name);
        let deadline = Instant::now() + within;
        let wide_name = wide(name);
        loop {
            match open() {
                Err(error) if error.raw_os_error().map(|code| code as u32) == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline => {
                    let limit = u32::try_from(deadline.saturating_duration_since(Instant::now()).as_millis()).unwrap_or(u32::MAX).max(1);
                    // SAFETY: the name is NUL-terminated and outlives the wait.
                    unsafe { WaitNamedPipeW(wide_name.as_ptr(), limit) };
                }
                opened => return opened,
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod socket {
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    pub type Stream = UnixStream;

    fn runtime() -> Result<PathBuf, String> {
        let folder = match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|folder| folder.is_absolute()) {
            Some(folder) => folder,
            None => {
                let folder = std::env::temp_dir().join(format!("battleplan-{}", unsafe { libc::geteuid() }));
                std::fs::DirBuilder::new().mode(0o700).recursive(true).create(&folder).map_err(|error| format!("Couldn’t prepare {}: {error}", folder.display()))?;
                folder
            }
        };
        let meta = std::fs::symlink_metadata(&folder).map_err(|error| format!("Couldn’t read {}: {error}", folder.display()))?;
        // SAFETY: geteuid has no preconditions and cannot fail.
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(format!("The runtime folder {} can be entered by other users, so BattlePlan won't serve agents there", folder.display()));
        }
        Ok(folder)
    }

    pub fn endpoint(kind: &str, parts: &[&[u8]]) -> Result<String, String> {
        let path = runtime()?.join(format!("battleplan-{}.{kind}", super::digest(parts)));
        if path.as_os_str().len() > 107 {
            return Err(format!("The socket path {} is longer than a socket path may be", path.display()));
        }
        Ok(path.display().to_string())
    }

    pub struct Listener {
        listener: UnixListener,
    }

    impl Listener {
        pub fn bind(name: &str) -> io::Result<Self> {
            let path = Path::new(name);
            if let Ok(meta) = std::fs::symlink_metadata(path) {
                // SAFETY: geteuid has no preconditions and cannot fail.
                if !meta.file_type().is_socket() || meta.uid() != unsafe { libc::geteuid() } {
                    return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{name} isn't a socket this user made")));
                }
                if UnixStream::connect(path).is_ok() {
                    return Err(io::Error::new(io::ErrorKind::AddrInUse, format!("{name} is already served")));
                }
                std::fs::remove_file(path)?;
            }
            let listener = UnixListener::bind(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            Ok(Listener { listener })
        }

        pub fn accept(&mut self) -> io::Result<Stream> {
            self.listener.accept().map(|(stream, _)| stream)
        }
    }

    pub fn connect(name: &str, _within: Duration) -> io::Result<Stream> {
        UnixStream::connect(name)
    }
}

pub fn ask(name: &str, request: &Value, within: Duration) -> io::Result<Value> {
    exchange(name, request, within, &|_| {}, None)
}

pub fn ask_cancellable(name: &str, request: &Value, within: Duration, progress: &(dyn Fn(Value) + Sync), cancel: &AtomicBool) -> io::Result<Value> {
    if cancel.load(Ordering::Acquire) {
        return Ok(cancelled(request["command"].as_str().unwrap_or("session")));
    }
    let mut wire = request.clone();
    wire["cancellable"] = json!(true);
    exchange(name, &wire, within, progress, Some(cancel))
}

fn cancelled(command: &str) -> Value {
    crate::Reply::failed(crate::Failure::failed("request.cancelled", "The request was cancelled.")).into_envelope(command)
}

fn exchange(name: &str, request: &Value, within: Duration, progress: &dyn Fn(Value), cancel: Option<&AtomicBool>) -> io::Result<Value> {
    let mut stream = connect(name, within)?;
    write_frame(&mut stream, request)?;
    loop {
        let mut reply = read_frame(&mut stream)?.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "the other end closed before it answered"))?;
        let check = cancel.filter(|_| reply["cancelCheck"] == true);
        if let Some(value) = reply.get_mut("progress") {
            progress(value.take());
        } else if check.is_none() {
            return Ok(reply);
        }
        if let Some(cancel) = check {
            write_frame(&mut stream, &json!({ "cancelled": cancel.load(Ordering::Acquire) }))?;
        }
    }
}

enum Update {
    Progress(Value, Option<Sender<()>>),
    Done(Value),
}

pub struct Call {
    pub request: Value,
    pub at: Instant,
    pub cancel: Arc<AtomicBool>,
    cancellable: bool,
    back: Sender<Update>,
}

impl Call {
    pub fn progress(&self, value: Value) {
        if self.cancel.load(Ordering::Acquire) {
            return;
        }
        if !self.cancellable {
            let _ = self.back.send(Update::Progress(value, None));
            return;
        }
        let (sent, checked) = mpsc::channel();
        if self.back.send(Update::Progress(value, Some(sent))).is_err() || checked.recv_timeout(Duration::from_secs(2)).is_err() {
            self.cancel.store(true, Ordering::Release);
        }
    }

    pub fn finish(&self, reply: Value) {
        let _ = self.back.send(Update::Done(reply));
    }
}

fn check_cancel(stream: &mut Stream, progress: Option<Value>, cancel: &AtomicBool) -> io::Result<()> {
    let mut frame = json!({ "cancelCheck": true });
    if let Some(value) = progress {
        frame["progress"] = value;
    }
    write_frame(stream, &frame)?;
    let response = read_frame(stream)?;
    match response.as_ref().and_then(|value| value["cancelled"].as_bool()) {
        Some(true) => cancel.store(true, Ordering::Release),
        Some(false) => {}
        None => return Err(io::Error::new(io::ErrorKind::InvalidData, "the client didn't answer the cancellation check")),
    }
    Ok(())
}

pub fn relay(stream: &mut Stream, request: Value, enqueue: impl FnOnce(Call), unavailable: impl FnOnce() -> Value) -> io::Result<()> {
    let cancellable = request["cancellable"] == true;
    let command = request["command"].as_str().unwrap_or("session");
    let cancel = Arc::new(AtomicBool::new(false));
    if cancellable {
        check_cancel(stream, None, &cancel)?;
        if cancel.load(Ordering::Acquire) {
            return write_frame(stream, &cancelled(command));
        }
    }
    let app = crate::registry::find(command).filter(|command| command.runs == crate::registry::Runs::App);
    let (back, answers) = mpsc::channel();
    enqueue(Call { request, at: Instant::now(), cancel: Arc::clone(&cancel), cancellable, back });
    loop {
        let update = if cancellable && !cancel.load(Ordering::Acquire) {
            match answers.recv_timeout(Duration::from_millis(100)) {
                Ok(update) => Some(update),
                Err(RecvTimeoutError::Disconnected) => None,
                Err(RecvTimeoutError::Timeout) => {
                    check_cancel(stream, None, &cancel).inspect_err(|_| cancel.store(true, Ordering::Release))?;
                    if let Some(command) = app && cancel.load(Ordering::Acquire) {
                        return write_frame(stream, &cancelled(command.name));
                    }
                    continue;
                }
            }
        } else {
            answers.recv().ok()
        };
        match update {
            Some(Update::Progress(value, Some(sent))) => {
                check_cancel(stream, Some(value), &cancel).inspect_err(|_| cancel.store(true, Ordering::Release))?;
                let _ = sent.send(());
            }
            Some(Update::Progress(value, None)) => write_frame(stream, &json!({ "progress": value }))?,
            Some(Update::Done(reply)) => return write_bounded(stream, &reply, LONGEST_FRAME, true),
            None => return write_frame(stream, &unavailable()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_round_trip_and_a_clean_close_reads_as_none() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &json!({ "id": 7, "command": "app ui" })).unwrap();
        write_frame(&mut bytes, &json!("second")).unwrap();
        let mut reading = bytes.as_slice();
        assert_eq!(read_frame(&mut reading).unwrap(), Some(json!({ "id": 7, "command": "app ui" })));
        assert_eq!(read_frame(&mut reading).unwrap(), Some(json!("second")));
        assert_eq!(read_frame(&mut reading).unwrap(), None);
        let mut oversized = ((LONGEST_FRAME + 1) as u32).to_le_bytes().to_vec();
        oversized.extend_from_slice(b"{}");
        assert!(read_frame(&mut oversized.as_slice()).is_err(), "a frame past the limit is refused before it is read");
        let mut reply = crate::Reply::ok(json!("x".repeat(1024)));
        reply.session = Some("warm".into());
        let mut sent = Vec::new();
        let envelope = reply.into_envelope("data read");
        assert!(write_bounded(&mut sent, &envelope, 512, false).is_err());
        assert!(sent.is_empty());
        write_bounded(&mut sent, &envelope, 512, true).unwrap();
        let failure = read_frame(&mut sent.as_slice()).unwrap().unwrap();
        assert_eq!(failure["command"], "data read");
        assert_eq!(failure["session"], "warm");
        assert_eq!(failure["error"]["code"], "session.replyTooLarge");
        assert!(failure["error"]["hint"].as_str().unwrap().contains("data export"));
    }

    #[test]
    fn cancelling_from_session_progress_reaches_only_that_request() {
        let name = endpoint("test", &[format!("cancel-{}", std::process::id()).as_bytes()]).unwrap();
        let mut listener = Listener::bind(&name).unwrap();
        let (send, calls) = mpsc::channel();
        let served = std::thread::spawn(move || {
            for _ in 0..2 {
                let mut stream = listener.accept().unwrap();
                let request = read_frame(&mut stream).unwrap().unwrap();
                relay(&mut stream, request, |call| send.send(call).unwrap(), || unreachable!()).unwrap();
            }
        });
        let worker = std::thread::spawn(move || {
            for expected in [true, false] {
                let call = calls.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(!call.cancel.load(Ordering::Acquire));
                call.progress(json!(1));
                let cancelled = call.cancel.load(Ordering::Acquire);
                call.finish(json!({ "cancelled": cancelled }));
                assert_eq!(cancelled, expected);
            }
        });
        let request = json!({ "command": "data export" });
        let cancel = AtomicBool::new(false);
        let progress = |value: Value| {
            assert_eq!(value, 1);
            cancel.store(true, Ordering::Release);
        };
        let reply = ask_cancellable(&name, &request, Duration::from_secs(5), &progress, &cancel).unwrap();
        assert_eq!(reply["cancelled"], true);
        let reply = ask(&name, &request, Duration::from_secs(5)).unwrap();
        assert_eq!(reply["cancelled"], false);
        served.join().unwrap();
        worker.join().unwrap();
        let stopped = ask_cancellable(&name, &request, Duration::ZERO, &progress, &cancel).unwrap();
        assert_eq!(stopped["error"]["code"], "request.cancelled");
    }

    #[test]
    fn a_cancelled_app_request_replies_while_still_in_the_queue() {
        let name = endpoint("test", &[format!("queued-app-{}", std::process::id()).as_bytes()]).unwrap();
        let mut listener = Listener::bind(&name).unwrap();
        let (send, queued) = mpsc::channel();
        let (answer, replies) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut stream = listener.accept().unwrap();
                let request = read_frame(&mut stream).unwrap().unwrap();
                relay(&mut stream, request, |call| send.send(call).unwrap(), || unreachable!()).unwrap();
            });
            scope.spawn(|| {
                let request = json!({ "command": "app show" });
                let reply = ask_cancellable(&name, &request, Duration::from_secs(5), &|_| {}, &cancel).unwrap();
                answer.send(reply).unwrap();
            });
            let call = queued.recv_timeout(Duration::from_secs(5)).unwrap();
            cancel.store(true, Ordering::Release);
            let reply = replies.recv_timeout(Duration::from_secs(5));
            let flag = Arc::clone(&call.cancel);
            call.finish(json!({ "late": true }));
            let reply = reply.expect("a queued app command must not wait for admission after cancellation");
            assert_eq!(reply["command"], "app show");
            assert_eq!(reply["error"]["code"], "request.cancelled");
            assert!(flag.load(Ordering::Acquire));
        });
    }

    #[test]
    fn a_queued_export_observes_a_cancellation_or_disconnect_even_without_progress() {
        let name = endpoint("test", &[format!("queue-{}", std::process::id()).as_bytes()]).unwrap();
        let mut listener = Listener::bind(&name).unwrap();
        for disconnect in [false, true] {
            let (send, queued) = mpsc::channel();
            std::thread::scope(|scope| {
                let server = scope.spawn(|| {
                    let mut stream = listener.accept().unwrap();
                    let request = read_frame(&mut stream).unwrap().unwrap();
                    relay(&mut stream, request, |call| send.send(call).unwrap(), || unreachable!())
                });
                let mut client = connect(&name, Duration::from_secs(5)).unwrap();
                write_frame(&mut client, &json!({ "command": "data export", "cancellable": true })).unwrap();
                assert_eq!(read_frame(&mut client).unwrap().unwrap()["cancelCheck"], true);
                write_frame(&mut client, &json!({ "cancelled": false })).unwrap();
                let call = queued.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(!call.cancel.load(Ordering::Acquire));
                if disconnect {
                    drop(client);
                    assert!(server.join().unwrap().is_err());
                    assert!(call.cancel.load(Ordering::Acquire));
                } else {
                    assert_eq!(read_frame(&mut client).unwrap().unwrap()["cancelCheck"], true);
                    write_frame(&mut client, &json!({ "cancelled": true })).unwrap();
                    let flag = Arc::clone(&call.cancel);
                    call.finish(json!({ "done": true }));
                    assert_eq!(read_frame(&mut client).unwrap().unwrap()["done"], true);
                    server.join().unwrap().unwrap();
                    assert!(flag.load(Ordering::Acquire));
                }
            });
        }
    }

    #[test]
    fn a_listener_answers_frames_past_a_client_that_left_early_and_a_second_bind_is_refused() {
        let name = endpoint("test", &[format!("frames-{}", std::process::id()).as_bytes()]).unwrap();
        let mut listener = Listener::bind(&name).unwrap();
        assert_eq!(Listener::bind(&name).err().map(|error| error.kind()), Some(io::ErrorKind::AddrInUse), "one server per endpoint");
        drop(connect(&name, Duration::ZERO).expect("a readiness probe connects"));
        let served = std::thread::spawn(move || {
            let (mut stream, asked) = loop {
                let mut stream = listener.accept().unwrap();
                if let Ok(Some(asked)) = read_frame(&mut stream) {
                    break (stream, asked);
                }
            };
            write_frame(&mut stream, &json!({ "progress": 0.5 })).unwrap();
            write_frame(&mut stream, &json!({ "echo": asked })).unwrap();
        });
        let reply = ask(&name, &json!({ "n": 1 }), Duration::from_secs(5)).unwrap();
        assert_eq!(reply, json!({ "echo": { "n": 1 } }), "progress frames are skipped and the reply returned");
        served.join().unwrap();
    }
}
