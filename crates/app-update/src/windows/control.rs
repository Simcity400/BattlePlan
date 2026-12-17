use crate::{Host, Role};
use std::{
    io,
    sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, Weak},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED,
        ERROR_PIPE_NOT_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    },
    Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile},
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::{
            CallNamedPipeW, ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
            PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
            PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{CreateEventW, GetCurrentProcessId, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject},
    },
};

pub const CLOSE: u8 = b'C';
pub const QUERY: u8 = b'Q';
pub const CLOSING: u8 = b'Y';
pub const REFUSED: u8 = b'N';
pub const FREE: u8 = b'I';
pub const BUSY: u8 = b'B';
const WRITE_LIMIT: u32 = 2_000;
const READ_BACK_LIMIT: u32 = 5_000;
const RETRY_AFTER: u32 = 1_000;

fn close_reply(closing: Result<(), String>) -> (Vec<u8>, Option<Vec<u8>>) {
    match closing {
        Ok(()) => (vec![CLOSING], None),
        Err(reason) => (
            vec![REFUSED],
            (!reason.is_empty())
                .then(|| reason.encode_utf16().flat_map(u16::to_le_bytes).collect()),
        ),
    }
}

fn pipe_name(role: Role) -> io::Result<Vec<u16>> {
    let mut session = 0_u32;
    // SAFETY: GetCurrentProcessId and ProcessIdToSessionId write into `session`.
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &raw mut session) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(format!(r"\\.\pipe\BattlePlan.{session}.{}", role.pipe())
        .encode_utf16()
        .chain(Some(0))
        .collect())
}

#[derive(Default)]
struct Serving {
    stopping: bool,
    finished: bool,
}

pub struct Server {
    stop: HANDLE,
    serving: Mutex<Serving>,
    finished: Condvar,
}

// SAFETY: the stop event is a kernel handle, usable from any thread, and lives as long as the
// server: it is closed only when the server is dropped.
unsafe impl Send for Server {}
// SAFETY: as above; every other field is synchronised.
unsafe impl Sync for Server {}

impl Drop for Server {
    fn drop(&mut self) {
        // SAFETY: the server owns the stop event, and nothing waits on it once the last owner,
        // including the serving thread, has let go.
        unsafe { CloseHandle(self.stop) };
    }
}

static SERVED: OnceLock<Weak<Server>> = OnceLock::new();

impl Server {
    fn lock(&self) -> std::sync::MutexGuard<'_, Serving> {
        self.serving.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stop(&self) {
        self.lock().stopping = true;
        // SAFETY: the event lives as long as the server.
        unsafe { SetEvent(self.stop) };
        let serving = self.lock();
        drop(self.finished.wait_while(serving, |serving| !serving.finished).unwrap_or_else(PoisonError::into_inner));
    }

    fn accept(&self) -> bool {
        !self.lock().stopping
    }

    fn finish(&self) {
        self.lock().finished = true;
        self.finished.notify_all();
    }
}

pub fn stop() {
    if let Some(server) = SERVED.get().and_then(Weak::upgrade) {
        server.stop();
    }
}

pub fn serve_pipe(name: &str, host: Arc<dyn Host>) -> io::Result<Arc<Server>> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    serve_on(&wide, host, |_| {})
}

enum Ended {
    Stopped,
    TimedOut,
    Failed(u32),
}

struct Pipe {
    handle: HANDLE,
    io: HANDLE,
}

impl Pipe {
    fn wait(&self, overlapped: &mut OVERLAPPED, started: bool, stop: Option<HANDLE>, limit: u32) -> Result<u32, Ended> {
        let mut moved = 0_u32;
        // SAFETY: `overlapped` and the buffer it was started with outlive this call, which returns
        // only once the operation has completed, by success, failure or an observed cancellation.
        unsafe {
            if started {
                return if GetOverlappedResult(self.handle, overlapped, &raw mut moved, 0) != 0 { Ok(moved) } else { Err(Ended::Failed(GetLastError())) };
            }
            let error = GetLastError();
            if error == ERROR_PIPE_CONNECTED {
                return Ok(0);
            }
            if error != ERROR_IO_PENDING {
                return Err(Ended::Failed(error));
            }
            let waits = [self.io, stop.unwrap_or(self.io)];
            let count = if stop.is_some() { 2 } else { 1 };
            let waited = WaitForMultipleObjects(count, waits.as_ptr(), 0, limit);
            if waited == WAIT_OBJECT_0 {
                return if GetOverlappedResult(self.handle, overlapped, &raw mut moved, 0) != 0 { Ok(moved) } else { Err(Ended::Failed(GetLastError())) };
            }
            CancelIoEx(self.handle, overlapped);
            GetOverlappedResult(self.handle, overlapped, &raw mut moved, 1);
            Err(if count == 2 && waited == WAIT_OBJECT_0 + 1 { Ended::Stopped } else { Ended::TimedOut })
        }
    }

    fn fresh(&self) -> OVERLAPPED {
        // SAFETY: a zeroed OVERLAPPED is valid, and the event is ours to reset.
        unsafe {
            ResetEvent(self.io);
            OVERLAPPED { hEvent: self.io, ..std::mem::zeroed() }
        }
    }

    fn connect(&self, stop: HANDLE) -> Result<(), Ended> {
        let mut overlapped = self.fresh();
        // SAFETY: the overlapped structure outlives the wait that completes it.
        let started = unsafe { ConnectNamedPipe(self.handle, &raw mut overlapped) } != 0;
        self.wait(&mut overlapped, started, Some(stop), INFINITE).map(drop)
    }

    fn read(&self, buffer: &mut [u8], stop: Option<HANDLE>, limit: u32) -> Result<u32, Ended> {
        let mut overlapped = self.fresh();
        // SAFETY: the buffer and the overlapped structure outlive the wait that completes them.
        let started = unsafe { ReadFile(self.handle, buffer.as_mut_ptr(), buffer.len() as u32, std::ptr::null_mut(), &raw mut overlapped) } != 0;
        self.wait(&mut overlapped, started, stop, limit)
    }

    fn write(&self, message: &[u8]) -> Result<u32, Ended> {
        let mut overlapped = self.fresh();
        // SAFETY: the message and the overlapped structure outlive the wait that completes them.
        let started = unsafe { WriteFile(self.handle, message.as_ptr(), message.len() as u32, std::ptr::null_mut(), &raw mut overlapped) } != 0;
        self.wait(&mut overlapped, started, None, WRITE_LIMIT)
    }

    fn answer(&self, reply: &[u8], reason: Option<&[u8]>) {
        let written = self.write(reply).and_then(|_| reason.map_or(Ok(0), |reason| self.write(reason)));
        let delivered = written.and_then(|_| match self.read(&mut [0_u8; 1], None, READ_BACK_LIMIT) {
            Err(Ended::Failed(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)) | Ok(_) => Ok(0),
            other => other,
        });
        match delivered {
            Ok(_) => {}
            Err(Ended::Failed(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)) => {
                eprintln!("The app control pipe’s client left before its answer was read, so whether it heard it is unknown.");
            }
            Err(Ended::TimedOut | Ended::Stopped) => {
                eprintln!("The app control pipe’s client didn’t read its answer in time, so whether it heard it is unknown.");
            }
            Err(Ended::Failed(error)) => {
                eprintln!("The app control pipe’s answer failed, so whether its client heard it is unknown: {}", io::Error::from_raw_os_error(error as i32));
            }
        }
    }
}

pub(crate) fn serve(role: Role, host: Arc<dyn Host>) -> io::Result<()> {
    serve_on(&pipe_name(role)?, host, |server| drop(SERVED.set(Arc::downgrade(server)))).map(drop)
}

fn serve_on(name: &[u16], host: Arc<dyn Host>, publish: impl FnOnce(&Arc<Server>)) -> io::Result<Arc<Server>> {
    // SAFETY: plain handle creation; every handle is closed by the server thread, or here if it
    // never starts.
    let (handle, io, stop) = unsafe {
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            2048,
            16,
            0,
            std::ptr::null(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let event = || {
            let made = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
            if made.is_null() { Err(io::Error::last_os_error()) } else { Ok(made) }
        };
        let io = event().inspect_err(|_| {
            CloseHandle(handle);
        })?;
        let stop = event().inspect_err(|_| {
            CloseHandle(handle);
            CloseHandle(io);
        })?;
        (handle, io, stop)
    };
    let server = Arc::new(Server { stop, serving: Mutex::default(), finished: Condvar::new() });
    publish(&server);
    let serving = Arc::clone(&server);
    let (raw, event) = (handle as usize, io as usize);
    std::thread::Builder::new()
        .name("update control".into())
        .spawn(move || {
            let pipe = Pipe { handle: raw as HANDLE, io: event as HANDLE };
            serve_until_stopped(&pipe, &serving, &*host);
            // SAFETY: no I/O is outstanding on either handle once the loop has returned.
            unsafe {
                CloseHandle(pipe.handle);
                CloseHandle(pipe.io);
            }
            serving.finish();
        })
        .map_err(|error| {
            // SAFETY: the thread never started, so nothing else holds the handles.
            unsafe {
                CloseHandle(handle);
                CloseHandle(io);
            }
            server.finish();
            error
        })?;
    Ok(server)
}

fn serve_until_stopped(pipe: &Pipe, server: &Server, host: &dyn Host) {
    loop {
        match pipe.connect(server.stop) {
            Ok(()) => {}
            Err(Ended::Stopped) => return,
            Err(Ended::TimedOut) => continue,
            Err(Ended::Failed(ERROR_NO_DATA)) => {
                // SAFETY: no I/O is outstanding on the handle here.
                unsafe { DisconnectNamedPipe(pipe.handle) };
                continue;
            }
            Err(Ended::Failed(error)) => {
                eprintln!("The update control pipe failed, and is tried again: {}", io::Error::from_raw_os_error(error as i32));
                // SAFETY: no I/O is outstanding on the handle here, and the stop event lives as long
                // as the server.
                unsafe {
                    DisconnectNamedPipe(pipe.handle);
                    if WaitForSingleObject(server.stop, RETRY_AFTER) == WAIT_OBJECT_0 {
                        return;
                    }
                }
                continue;
            }
        }
        let mut request = [0_u8; 16];
        let read = pipe.read(&mut request, Some(server.stop), INFINITE);
        let stopped = matches!(read, Err(Ended::Stopped));
        if let Ok(1) = read
            && server.accept()
        {
            let (reply, reason) = match request[0] {
                CLOSE => close_reply(host.close_for_update()),
                QUERY => match host.busy() {
                    None => (vec![FREE], None),
                    Some(reason) => ([&[BUSY], reason.as_bytes()].concat(), None),
                },
                _ => (Vec::new(), None),
            };
            if !reply.is_empty() {
                pipe.answer(&reply, reason.as_deref());
            }
        }
        // SAFETY: no I/O is outstanding on the handle here.
        unsafe { DisconnectNamedPipe(pipe.handle) };
        if stopped || !server.accept() {
            return;
        }
    }
}

pub(crate) fn query_pipe(name: &[u16], app: &str) -> Option<String> {
    let mut reply = [0_u8; 512];
    let mut read = 0_u32;
    let request = QUERY;
    // SAFETY: `name` is NUL-terminated UTF-16 and `reply` is a valid writable buffer for `CallNamedPipeW`.
    let answered = unsafe {
        CallNamedPipeW(
            name.as_ptr(),
            (&raw const request).cast(),
            1,
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            &raw mut read,
            2000,
        )
    } != 0;
    if !answered {
        // SAFETY: reading last OS error right after a failed Win32 call.
        let error = unsafe { GetLastError() };
        if error == ERROR_FILE_NOT_FOUND {
            return None;
        }
        return Some(format!(
            "{app} isn’t responding, so the update can’t start yet. Try again in a moment: {}",
            io::Error::from_raw_os_error(error as i32)
        ));
    }
    match reply[..read as usize].split_first() {
        Some((&FREE, &[])) => None,
        Some((&BUSY, reason)) if !reason.is_empty() => {
            Some(String::from_utf8_lossy(reason).into_owned())
        }
        Some((&BUSY, _)) => Some(format!("{app} is busy, so the update can’t start yet.")),
        _ => Some(format!(
            "{app} gave an answer this version doesn’t understand."
        )),
    }
}

pub(crate) fn install_blocked(role: Role) -> Option<String> {
    let name = match pipe_name(role) {
        Ok(name) => name,
        Err(error) => {
            return Some(format!(
                "{} isn’t responding, so the update can’t start yet. Try again in a moment: {error}",
                role.app()
            ));
        }
    };
    query_pipe(&name, role.app())
}
