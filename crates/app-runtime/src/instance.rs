use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app_agent::channel;
pub use app_agent::channel::Call as Control;

pub const ACKNOWLEDGE_WITHIN: Duration = Duration::from_secs(10);
pub const NOT_ACKNOWLEDGED: &str = "The BattlePlan already running on this data folder didn’t say it took the recording, so nothing was opened";
pub const NOT_SEEN_OPEN: &str = "The BattlePlan already running on this data folder took the recording, but didn’t say it opened";
pub const CLOSING: &str = "The BattlePlan already running on this data folder is closing, so it can’t take the recording; open it again once it has closed";
pub const GONE: &str = "The BattlePlan that was running on this data folder closed before it took the recording; open it again";
pub const TOO_LONG: &str = "The path handed to the running BattlePlan is longer than any path the system allows";
pub(crate) const GARBLED: &str = "The running BattlePlan was handed a message it doesn’t understand";

const OPEN: u8 = b'O';
const ACTIVATE: u8 = b'A';
const QUEUED: u8 = b'K';
const REFUSED: u8 = b'N';
const LONGEST_PATH: usize = 32_767;
const LONGEST_MESSAGE: usize = 1 + LONGEST_PATH * 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrival {
    Open(PathBuf),
    Activate,
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn bytes_path(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let (units, rest) = bytes.as_chunks::<2>();
    rest.is_empty().then(|| OsString::from_wide(&units.iter().map(|unit| u16::from_le_bytes(*unit)).collect::<Vec<_>>()).into())
}

#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn bytes_path(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(OsString::from_vec(bytes.to_vec()).into())
}

pub fn encode(arrival: &Arrival) -> Result<Vec<u8>, String> {
    match arrival {
        Arrival::Activate => Ok(vec![ACTIVATE]),
        Arrival::Open(path) => {
            let bytes = path_bytes(path);
            if bytes.is_empty() || bytes.len() > LONGEST_MESSAGE - 1 {
                return Err(format!("{TOO_LONG}: {}", path.display()));
            }
            Ok([&[OPEN][..], &bytes].concat())
        }
    }
}

pub fn decode(message: &[u8]) -> Result<Arrival, String> {
    match message {
        [ACTIVATE] => Ok(Arrival::Activate),
        [OPEN, path @ ..] if !path.is_empty() && path.len() < LONGEST_MESSAGE => bytes_path(path).map(Arrival::Open).ok_or_else(|| GARBLED.to_owned()),
        [OPEN, ..] => Err(TOO_LONG.to_owned()),
        _ => Err(GARBLED.to_owned()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Handed {
    Took,
    Ending(String),
    Refused(String),
    Unclear(String),
}

pub struct Asked {
    pub arrival: Arrival,
    answer: Sender<bool>,
}

impl Asked {
    pub fn answer(self, takes: bool) {
        let _ = self.answer.send(takes);
    }
}

fn remaining(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

fn unanswered() -> Handed {
    Handed::Unclear(format!("{NOT_ACKNOWLEDGED} within {} seconds", ACKNOWLEDGE_WITHIN.as_secs()))
}

fn unclear(error: &std::io::Error) -> Handed {
    Handed::Unclear(format!("{NOT_ACKNOWLEDGED}: {error}"))
}

type Wake = Box<dyn Fn() + Send + Sync>;
type Closing = Box<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
struct Shared {
    wake: Mutex<Option<Wake>>,
    closing: Mutex<Option<Closing>>,
    closed: AtomicBool,
}

impl Shared {
    fn refuses(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.closing.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|closing| closing())
    }

    fn answer(&self, queue: &Mutex<Sender<Asked>>, message: &[u8]) -> Vec<u8> {
        let refused = |why: &str| [&[REFUSED][..], why.as_bytes()].concat();
        let arrival = match decode(message) {
            Ok(arrival) => arrival,
            Err(why) => return refused(&why),
        };
        let (answer, answered) = mpsc::channel();
        if self.refuses() || queue.lock().unwrap_or_else(PoisonError::into_inner).send(Asked { arrival, answer }).is_err() {
            return refused(CLOSING);
        }
        if let Some(wake) = self.wake.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            wake();
        }
        if answered.recv() == Ok(true) { vec![QUEUED] } else { refused(CLOSING) }
    }
}

pub struct Arrivals {
    queue: Receiver<Asked>,
    shared: Arc<Shared>,
    _lock: Option<std::fs::File>,
    controls: Option<Receiver<Control>>,
}

impl Arrivals {
    fn new(lock: Option<std::fs::File>) -> (Self, Arc<Mutex<Sender<Asked>>>) {
        let (sender, queue) = mpsc::channel();
        (Self { queue, shared: Arc::default(), _lock: lock, controls: None }, Arc::new(Mutex::new(sender)))
    }

    pub fn wake_with(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.shared.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(wake));
    }

    pub fn refuse_when(&self, closing: impl Fn() -> bool + Send + Sync + 'static) {
        *self.shared.closing.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(closing));
    }

    pub fn close(&self) {
        self.shared.closed.store(true, Ordering::Release);
    }

    pub fn take(&self) -> Vec<Asked> {
        self.queue.try_iter().collect()
    }

    pub(crate) fn take_controls(&self) -> Vec<Control> {
        self.controls.as_ref().map(|controls| controls.try_iter().collect()).unwrap_or_default()
    }

    pub(crate) fn serve_controls(&mut self, name: &str) -> Result<(), String> {
        let mut listener = app_agent::channel::Listener::bind(name).map_err(|error| format!("BattlePlan can't take agent requests at {name}: {error}"))?;
        let (sender, controls) = mpsc::channel::<Control>();
        self.controls = Some(controls);
        let shared = Arc::clone(&self.shared);
        std::thread::Builder::new()
            .name("battleplan control".into())
            .spawn(move || {
                while let Ok(stream) = listener.accept() {
                    let (sender, shared) = (sender.clone(), Arc::clone(&shared));
                    let _ = std::thread::Builder::new().name("battleplan control reply".into()).spawn(move || answer_control(stream, &sender, &shared));
                }
            })
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

fn answer_control(mut stream: channel::Stream, sender: &Sender<Control>, shared: &Shared) {
    while let Ok(Some(request)) = channel::read_frame(&mut stream) {
        if request["control"] == "ping" {
            let _ = channel::write_frame(&mut stream, &serde_json::json!({ "pong": true }));
            continue;
        }
        let enqueue = |call| {
            if !shared.refuses() && sender.send(call).is_ok()
                && let Some(wake) = shared.wake.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
            {
                wake();
            }
        };
        if channel::relay(&mut stream, request, enqueue, closing_reply).is_err() {
            return;
        }
    }
}

pub fn closing_reply() -> serde_json::Value {
    app_agent::Reply::failed(app_agent::Failure::unavailable("window.notOpen", CLOSING)).into_envelope("window")
}

pub fn taken() -> serde_json::Value {
    serde_json::json!({ "handoff": "taken" })
}

pub fn ask_window(name: String, asked: serde_json::Value, deadline: Instant) -> Handed {
    enum Told {
        Taken,
        Done(std::io::Result<serde_json::Value>),
    }
    let (told, hears) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::clone(&cancel);
    std::thread::spawn(move || {
        let progress = |value: serde_json::Value| {
            if value == taken() {
                let _ = told.send(Told::Taken);
            }
        };
        let reply = channel::ask_cancellable(&name, &asked, remaining(deadline), &progress, &cancelled);
        let _ = told.send(Told::Done(reply));
    });
    let opens_within = crate::agent::open_reply_within();
    let mut opens = None;
    loop {
        match hears.recv_timeout(remaining(opens.unwrap_or(deadline))).ok() {
            Some(Told::Taken) => opens = Some(Instant::now() + opens_within),
            Some(Told::Done(Ok(reply))) => {
                return match app_agent::Reply::from_envelope(&reply).map(|reply| reply.result) {
                    Some(Ok(_)) => Handed::Took,
                    Some(Err(failure)) if failure.message == CLOSING => Handed::Ending(failure.message),
                    Some(Err(failure)) => Handed::Refused(failure.message),
                    None => Handed::Unclear(NOT_ACKNOWLEDGED.to_owned()),
                };
            }
            Some(Told::Done(Err(error))) if error.kind() == std::io::ErrorKind::NotFound => return Handed::Ending(GONE.to_owned()),
            Some(Told::Done(Err(error))) => return unclear(&error),
            None => {
                cancel.store(true, Ordering::Release);
                return if opens.is_some() { Handed::Refused(format!("{NOT_SEEN_OPEN} within {} seconds", opens_within.as_secs())) } else { unanswered() };
            }
        }
    }
}

pub fn control_name(config: &Path) -> Result<String, String> {
    Ok(Endpoint::for_profile(config)?.control())
}

fn reply(answer: &[u8]) -> Handed {
    match answer {
        [QUEUED] => Handed::Took,
        [REFUSED, why @ ..] if why == CLOSING.as_bytes() => Handed::Ending(CLOSING.to_owned()),
        [REFUSED, why @ ..] => Handed::Refused(String::from_utf8_lossy(why).into_owned()),
        [] => Handed::Unclear(NOT_ACKNOWLEDGED.to_owned()),
        _ => Handed::Refused(format!("{NOT_ACKNOWLEDGED}: it answered in a way this BattlePlan doesn’t understand")),
    }
}

fn identity_hash(parts: &[&[u8]]) -> String {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hasher.finalize().to_hex()[..32].to_owned()
}

fn profile_key(config: &Path) -> Result<Vec<u8>, String> {
    std::fs::create_dir_all(config).map_err(|error| format!("Couldn’t prepare the data folder {}: {error}", config.display()))?;
    let canonical = std::fs::canonicalize(config).map_err(|error| format!("Couldn’t read the data folder {}: {error}", config.display()))?;
    Ok(path_bytes(&canonical))
}

pub enum Claimed {
    Owner(Owner),
    Running(Running),
}

#[cfg(windows)]
pub use pipe::{Endpoint, Owner, Running};

#[cfg(target_os = "linux")]
pub use socket::{Endpoint, Owner, Running};

pub fn claim(config: &Path) -> Result<Claimed, String> {
    Endpoint::for_profile(config)?.claim(config)
}

#[cfg(windows)]
mod pipe {
    use std::io::{Read, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::sync::{Arc, mpsc};
    use std::time::Instant;

    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW};
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    use super::{Arrival, Arrivals, Claimed, Handed, LONGEST_MESSAGE};

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Endpoint {
        name: String,
        user: String,
    }

    pub struct Owner {
        endpoint: Endpoint,
        first: OwnedHandle,
        lock: Option<std::fs::File>,
    }

    pub struct Running {
        endpoint: Endpoint,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    use app_agent::channel::{user_sid, windows_session as session};

    impl Endpoint {
        pub fn named(app: &str, profile: &[u8], user: &str, session: u32) -> Self {
            Self { name: format!(r"\\.\pipe\{app}.{session}.{}.open", super::identity_hash(&[user.as_bytes(), profile])), user: user.to_owned() }
        }

        pub(crate) fn for_profile(config: &Path) -> Result<Self, String> {
            Ok(Self::named(crate::chrome::app_name(), &super::profile_key(config)?, &user_sid()?, session()?))
        }

        pub fn name(&self) -> &str {
            &self.name
        }

        pub fn control(&self) -> String {
            format!("{}.control", self.name.trim_end_matches(".open"))
        }

        fn create(&self, first: bool) -> std::io::Result<OwnedHandle> {
            let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let only_this_user = wide(&format!("D:P(A;;GA;;;{})", self.user));
            // SAFETY: the descriptor string is NUL-terminated, and the descriptor is allocated by the call and freed below.
            if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(only_this_user.as_ptr(), SDDL_REVISION_1, &raw mut descriptor, std::ptr::null_mut()) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
            let name = wide(&self.name);
            let first = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
            let limit = LONGEST_MESSAGE as u32 + 1;
            // SAFETY: the name and attributes outlive the call, and the descriptor is freed once the pipe holds its own copy.
            let (handle, error) = unsafe {
                let handle = CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | first, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 512, limit, 0, &raw const attributes);
                let error = GetLastError();
                LocalFree(descriptor);
                (handle, error)
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(std::io::Error::from_raw_os_error(error as i32));
            }
            // SAFETY: the pipe handle was just created and is owned here.
            Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
        }

        pub fn claim(self, config: &Path) -> Result<Claimed, String> {
            match self.claim_unlocked()? {
                None => Ok(Claimed::Running(Running { endpoint: self })),
                Some(mut owner) => {
                    owner.lock = Some(crate::io::lock_profile(config)?.ok_or_else(|| format!("{}: {}", crate::io::IN_USE, config.display()))?);
                    Ok(Claimed::Owner(owner))
                }
            }
        }

        fn claim_unlocked(&self) -> Result<Option<Owner>, String> {
            match self.create(true) {
                Ok(first) => Ok(Some(Owner { endpoint: self.clone(), first, lock: None })),
                Err(error) if matches!(error.raw_os_error().map(|code| code as u32), Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)) => Ok(None),
                Err(error) => Err(format!("Couldn’t open the way a second BattlePlan hands this one its recordings: {error}")),
            }
        }
    }

    fn connect(handle: &OwnedHandle) -> bool {
        // SAFETY: the handle is a pipe instance this server owns; a synchronous connect waits for a client.
        let connected = unsafe { ConnectNamedPipe(handle.as_raw_handle(), std::ptr::null_mut()) } != 0;
        // SAFETY: GetLastError reads this thread's last error, set by the call above.
        connected || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED
    }

    fn converse(handle: OwnedHandle, answer: impl FnOnce(&[u8]) -> Vec<u8>) {
        let mut pipe = std::fs::File::from(handle);
        let mut message = vec![0_u8; LONGEST_MESSAGE + 1];
        let answered = match pipe.read(&mut message) {
            Ok(read) => answer(&message[..read]),
            Err(_) => [&[super::REFUSED][..], super::TOO_LONG.as_bytes()].concat(),
        };
        if pipe.write_all(&answered).is_ok() {
            let _ = pipe.read(&mut [0_u8; 1]);
        }
    }

    impl Owner {
        pub fn serve(self) -> Arrivals {
            let (mut arrivals, queue) = Arrivals::new(self.lock);
            let shared = Arc::clone(&arrivals.shared);
            let endpoint = self.endpoint;
            if let Err(why) = arrivals.serve_controls(&endpoint.control()) {
                eprintln!("{why}");
            }
            let mut next = self.first;
            let serving = std::thread::Builder::new().name("battleplan handoff".into()).spawn(move || loop {
                if connect(&next) {
                    let (shared, queue) = (Arc::clone(&shared), Arc::clone(&queue));
                    let _ = std::thread::Builder::new().name("battleplan handoff reply".into()).spawn(move || converse(next, |message| shared.answer(&queue, message)));
                }
                next = match endpoint.create(false) {
                    Ok(next) => next,
                    Err(error) => {
                        eprintln!("BattlePlan stopped taking recordings from a second launch: {error}");
                        return;
                    }
                };
            });
            if let Err(error) = serving {
                eprintln!("BattlePlan can’t take recordings from a second launch: {error}");
            }
            arrivals
        }
    }

    impl Running {
        fn open(&self, deadline: Instant) -> std::io::Result<std::fs::File> {
            let name = wide(&self.endpoint.name);
            loop {
                match std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION).open(&self.endpoint.name) {
                    Err(error) if error.raw_os_error().map(|code| code as u32) == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline => {
                        let limit = u32::try_from(super::remaining(deadline).as_millis()).unwrap_or(u32::MAX).max(1);
                        // SAFETY: the name is NUL-terminated and outlives the wait.
                        unsafe { WaitNamedPipeW(name.as_ptr(), limit) };
                    }
                    opened => return opened,
                }
            }
        }

        pub fn owner(&self, deadline: Instant) -> Option<u32> {
            let pipe = self.open(deadline).ok()?;
            let mut server = 0_u32;
            // SAFETY: the handle is the client end of the pipe just opened, and the call only reads its server's id.
            (unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &raw mut server) } != 0).then_some(server)
        }

        pub fn hand_off(self, arrival: &Arrival, deadline: Instant) -> Handed {
            let message = match super::encode(arrival) {
                Ok(message) => message,
                Err(why) => return Handed::Refused(why),
            };
            let mut pipe = match self.open(deadline) {
                Ok(pipe) => pipe,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Handed::Ending(super::GONE.to_owned()),
                Err(error) => return super::unclear(&error),
            };
            let mut server = 0_u32;
            // SAFETY: the handle is the client end of the pipe just opened; the calls only read its server's id and let that process take the foreground.
            if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &raw mut server) } != 0 {
                unsafe { AllowSetForegroundWindow(server) };
            }
            let mut reading = match pipe.write_all(&message).and_then(|()| pipe.try_clone()) {
                Ok(reading) => reading,
                Err(error) => return super::unclear(&error),
            };
            let (sender, answer) = mpsc::channel();
            std::thread::spawn(move || {
                let mut reply = [0_u8; 1024];
                let _ = sender.send(reading.read(&mut reply).map(|read| reply[..read].to_vec()));
            });
            match answer.recv_timeout(super::remaining(deadline)) {
                Ok(Ok(reply)) => super::reply(&reply),
                Ok(Err(_)) => Handed::Unclear(super::NOT_ACKNOWLEDGED.to_owned()),
                Err(_) => super::unanswered(),
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod socket {
    use std::io::{Read, Write};
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{Arrival, Arrivals, Claimed, Handed, LONGEST_MESSAGE};

    pub(crate) const RUNTIME_SHARED: &str = "The runtime folder BattlePlan would hand recordings through can be entered by other users, so it is not used";
    pub(crate) const SOCKET_TOO_LONG: &str = "The path of the socket a second BattlePlan would hand recordings through is longer than a socket path may be";
    pub(crate) const NOT_OURS: &str = "Something that isn’t a socket this user made is where BattlePlan hands recordings, so it was left alone";
    const LONGEST_SOCKET: usize = 107;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Endpoint {
        path: PathBuf,
    }

    pub struct Owner {
        listener: UnixListener,
        lock: Option<std::fs::File>,
        control: Option<String>,
    }

    pub struct Running {
        stream: UnixStream,
    }

    fn user() -> u32 {
        // SAFETY: geteuid has no preconditions and cannot fail.
        unsafe { libc::geteuid() }
    }

    pub(crate) fn owner_only(folder: &Path) -> Result<(), String> {
        let meta = std::fs::symlink_metadata(folder).map_err(|error| format!("Couldn’t read the runtime folder {}: {error}", folder.display()))?;
        if !meta.is_dir() || meta.uid() != user() || meta.mode() & 0o077 != 0 {
            return Err(format!("{RUNTIME_SHARED}: {}", folder.display()));
        }
        Ok(())
    }

    impl Endpoint {
        pub fn named(runtime: &Path, profile: &[u8]) -> Result<Self, String> {
            owner_only(runtime)?;
            let path = runtime.join(format!("battleplan-{}.sock", super::identity_hash(&[profile])));
            if path.as_os_str().len() > LONGEST_SOCKET {
                return Err(format!("{SOCKET_TOO_LONG}: {}", path.display()));
            }
            Ok(Self { path })
        }

        pub(crate) fn for_profile(config: &Path) -> Result<Self, String> {
            let profile = super::profile_key(config)?;
            let runtime = match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|folder| folder.is_absolute()) {
                Some(folder) => folder,
                None => {
                    let folder = config.join("run");
                    std::fs::DirBuilder::new().mode(0o700).recursive(true).create(&folder).map_err(|error| format!("Couldn’t prepare {}: {error}", folder.display()))?;
                    folder
                }
            };
            Self::named(&runtime, &profile)
        }

        pub fn path(&self) -> &Path {
            &self.path
        }

        pub fn control(&self) -> String {
            self.path.with_extension("control").display().to_string()
        }

        pub fn claim(self, config: &Path) -> Result<Claimed, String> {
            match crate::io::lock_profile(config)? {
                Some(lock) => self.own(Some(lock)).map(Claimed::Owner),
                None => match self.running() {
                    Some(running) => Ok(Claimed::Running(running)),
                    None => Err(format!("{}: {}", crate::io::IN_USE, config.display())),
                },
            }
        }

        fn own(&self, lock: Option<std::fs::File>) -> Result<Owner, String> {
            match std::fs::symlink_metadata(&self.path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("Couldn’t read {}: {error}", self.path.display())),
                Ok(meta) if meta.file_type().is_socket() && meta.uid() == user() => std::fs::remove_file(&self.path).map_err(|error| format!("Couldn’t replace {}: {error}", self.path.display()))?,
                Ok(_) => return Err(format!("{NOT_OURS}: {}", self.path.display())),
            }
            let listener = UnixListener::bind(&self.path).map_err(|error| format!("Couldn’t open the way a second BattlePlan hands this one its recordings at {}: {error}", self.path.display()))?;
            std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600)).map_err(|error| format!("Couldn’t make {} private: {error}", self.path.display()))?;
            Ok(Owner { listener, lock, control: Some(self.control()) })
        }

        fn running(&self) -> Option<Running> {
            UnixStream::connect(&self.path).ok().map(|stream| Running { stream })
        }
    }

    fn converse(mut stream: UnixStream, answer: impl FnOnce(&[u8]) -> Vec<u8>) {
        let _ = stream.set_read_timeout(Some(super::ACKNOWLEDGE_WITHIN));
        let mut message = Vec::new();
        let answered = match (&mut stream).take(LONGEST_MESSAGE as u64 + 1).read_to_end(&mut message) {
            Ok(_) => answer(&message),
            Err(_) => [&[super::REFUSED][..], super::NOT_ACKNOWLEDGED.as_bytes()].concat(),
        };
        let _ = stream.write_all(&answered);
    }

    impl Owner {
        pub fn serve(self) -> Arrivals {
            let (mut arrivals, queue) = Arrivals::new(self.lock);
            let shared = Arc::clone(&arrivals.shared);
            if let Some(control) = self.control.as_deref()
                && let Err(why) = arrivals.serve_controls(control)
            {
                eprintln!("{why}");
            }
            let listener = self.listener;
            let serving = std::thread::Builder::new().name("battleplan handoff".into()).spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (shared, queue) = (Arc::clone(&shared), Arc::clone(&queue));
                    let _ = std::thread::Builder::new().name("battleplan handoff reply".into()).spawn(move || converse(stream, |message| shared.answer(&queue, message)));
                }
            });
            if let Err(error) = serving {
                eprintln!("BattlePlan can’t take recordings from a second launch: {error}");
            }
            arrivals
        }
    }

    impl Running {
        pub fn owner(&self, _deadline: Instant) -> Option<u32> {
            let mut peer = libc::ucred { pid: 0, uid: 0, gid: 0 };
            let mut size = size_of::<libc::ucred>() as libc::socklen_t;
            // SAFETY: the socket is open for as long as self, and peer has the size the call is told.
            let read = unsafe { libc::getsockopt(std::os::fd::AsRawFd::as_raw_fd(&self.stream), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut peer).cast(), &raw mut size) };
            (read == 0).then(|| u32::try_from(peer.pid).ok()).flatten()
        }

        pub fn hand_off(mut self, arrival: &Arrival, deadline: Instant) -> Handed {
            let message = match super::encode(arrival) {
                Ok(message) => message,
                Err(why) => return Handed::Refused(why),
            };
            let mut reply = Vec::new();
            let exchanged = self
                .stream
                .write_all(&message)
                .and_then(|()| self.stream.shutdown(std::net::Shutdown::Write))
                .and_then(|()| self.stream.set_read_timeout(Some(super::remaining(deadline).max(Duration::from_nanos(1)))))
                .and_then(|()| (&mut self.stream).take(1024).read_to_end(&mut reply));
            match exchanged {
                Ok(_) => super::reply(&reply),
                Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => super::unanswered(),
                Err(error) => super::unclear(&error),
            }
        }
    }
}
