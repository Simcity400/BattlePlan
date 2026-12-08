use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub const ACKNOWLEDGE_WITHIN: Duration = Duration::from_secs(10);
pub const NOT_ACKNOWLEDGED: &str = "The BattlePlan already running on this data folder didn’t say it took the recording, so nothing was opened";
pub const CLOSING: &str = "The BattlePlan already running on this data folder is closing, so it can’t take the recording; open it again once it has closed";
pub const GONE: &str = "The BattlePlan that was running on this data folder closed before it took the recording; open it again";
pub const TOO_LONG: &str = "The path handed to the running BattlePlan is longer than any path the system allows";
pub const GARBLED: &str = "The running BattlePlan was handed a message it doesn’t understand";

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

type Wake = Box<dyn Fn() + Send + Sync>;
type Closing = Box<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
struct Shared {
    wake: Mutex<Option<Wake>>,
    closing: Mutex<Option<Closing>>,
    closed: AtomicBool,
}

impl Shared {
    fn answer(&self, queue: &Mutex<Sender<Arrival>>, message: &[u8]) -> Vec<u8> {
        let refused = |why: &str| [&[REFUSED][..], why.as_bytes()].concat();
        let arrival = match decode(message) {
            Ok(arrival) => arrival,
            Err(why) => return refused(&why),
        };
        let closing = self.closing.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|closing| closing());
        if self.closed.load(Ordering::Acquire) || closing || queue.lock().unwrap_or_else(PoisonError::into_inner).send(arrival).is_err() {
            return refused(CLOSING);
        }
        if let Some(wake) = self.wake.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            wake();
        }
        vec![QUEUED]
    }
}

pub struct Control {
    pub request: serde_json::Value,
    pub back: Sender<serde_json::Value>,
}

pub struct Arrivals {
    queue: Receiver<Arrival>,
    shared: Arc<Shared>,
    _lock: Option<std::fs::File>,
    controls: Option<Receiver<Control>>,
}

impl Arrivals {
    fn new(lock: Option<std::fs::File>) -> (Self, Arc<Mutex<Sender<Arrival>>>) {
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

    pub fn take(&self) -> Vec<Arrival> {
        self.queue.try_iter().collect()
    }

    pub fn take_controls(&self) -> Vec<Control> {
        self.controls.as_ref().map(|controls| controls.try_iter().collect()).unwrap_or_default()
    }

    pub fn serve_controls(&mut self, name: &str) -> Result<(), String> {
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

fn answer_control(mut stream: app_agent::channel::Stream, sender: &Sender<Control>, shared: &Shared) {
    while let Ok(Some(request)) = app_agent::channel::read_frame(&mut stream) {
        if request["control"] == "ping" {
            let _ = app_agent::channel::write_frame(&mut stream, &serde_json::json!({ "pong": true }));
            continue;
        }
        let (back, answer) = mpsc::channel();
        let closing = shared.closed.load(Ordering::Acquire) || sender.send(Control { request, back }).is_err();
        if !closing && let Some(wake) = shared.wake.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            wake();
        }
        let reply = if closing { None } else { answer.recv().ok() };
        let reply = reply.unwrap_or_else(|| app_agent::Reply::failed(app_agent::Failure::unavailable("window.notOpen", CLOSING)).envelope("window"));
        if app_agent::channel::write_frame(&mut stream, &reply).is_err() {
            return;
        }
    }
}

pub fn control_name(config: &Path) -> Result<String, String> {
    Ok(Endpoint::for_profile(config)?.control())
}

fn reply(answer: &[u8]) -> Result<(), String> {
    match answer {
        [QUEUED] => Ok(()),
        [REFUSED, why @ ..] => Err(String::from_utf8_lossy(why).into_owned()),
        [] => Err(NOT_ACKNOWLEDGED.to_owned()),
        _ => Err(format!("{NOT_ACKNOWLEDGED}: it answered in a way this BattlePlan doesn’t understand")),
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
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW};
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    use super::{Arrival, Arrivals, Claimed, LONGEST_MESSAGE};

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

        pub fn for_profile(config: &Path) -> Result<Self, String> {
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
        pub fn hand_off(self, arrival: &Arrival, within: Duration) -> Result<(), String> {
            let message = super::encode(arrival)?;
            let open = || std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION).open(&self.endpoint.name);
            let busy = |error: &std::io::Error| error.raw_os_error().map(|code| code as u32) == Some(ERROR_PIPE_BUSY);
            let deadline = std::time::Instant::now() + within;
            let name = wide(&self.endpoint.name);
            let mut pipe = loop {
                match open() {
                    Err(error) if busy(&error) && std::time::Instant::now() < deadline => {
                        let limit = u32::try_from(deadline.saturating_duration_since(std::time::Instant::now()).as_millis()).unwrap_or(u32::MAX).max(1);
                        // SAFETY: the name is NUL-terminated and outlives the wait.
                        unsafe { WaitNamedPipeW(name.as_ptr(), limit) };
                    }
                    opened => break opened,
                }
            }
            .map_err(|error| if error.kind() == std::io::ErrorKind::NotFound { super::GONE.to_owned() } else { format!("{}: {error}", super::NOT_ACKNOWLEDGED) })?;
            let mut server = 0_u32;
            // SAFETY: the handle is the client end of the pipe just opened; the calls only read its server's id and let that process take the foreground.
            if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &raw mut server) } != 0 {
                unsafe { AllowSetForegroundWindow(server) };
            }
            pipe.write_all(&message).map_err(|error| format!("{}: {error}", super::NOT_ACKNOWLEDGED))?;
            let (sender, answer) = mpsc::channel();
            let mut reading = pipe.try_clone().map_err(|error| format!("{}: {error}", super::NOT_ACKNOWLEDGED))?;
            std::thread::spawn(move || {
                let mut reply = [0_u8; 1024];
                let _ = sender.send(reading.read(&mut reply).map(|read| reply[..read].to_vec()));
            });
            match answer.recv_timeout(within) {
                Ok(Ok(reply)) => super::reply(&reply),
                Ok(Err(_)) => Err(super::NOT_ACKNOWLEDGED.to_owned()),
                Err(_) => Err(format!("{} within {} seconds", super::NOT_ACKNOWLEDGED, within.as_secs())),
            }
        }
    }

    #[cfg(test)]
    pub(super) fn accept_once(owner: Owner) -> std::fs::File {
        assert!(connect(&owner.first), "a client connects");
        std::fs::File::from(owner.first)
    }
}

#[cfg(target_os = "linux")]
mod socket {
    use std::io::{Read, Write};
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use super::{Arrival, Arrivals, Claimed, LONGEST_MESSAGE};

    pub const RUNTIME_SHARED: &str = "The runtime folder BattlePlan would hand recordings through can be entered by other users, so it is not used";
    pub const SOCKET_TOO_LONG: &str = "The path of the socket a second BattlePlan would hand recordings through is longer than a socket path may be";
    pub const NOT_OURS: &str = "Something that isn’t a socket this user made is where BattlePlan hands recordings, so it was left alone";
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

    pub fn owner_only(folder: &Path) -> Result<(), String> {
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

        pub fn for_profile(config: &Path) -> Result<Self, String> {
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

    #[cfg(test)]
    pub(super) fn accept_once(owner: Owner) -> UnixStream {
        owner.listener.accept().expect("a client connects").0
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
        pub fn hand_off(mut self, arrival: &Arrival, within: Duration) -> Result<(), String> {
            let message = super::encode(arrival)?;
            let failed = |error: std::io::Error| format!("{}: {error}", super::NOT_ACKNOWLEDGED);
            self.stream.write_all(&message).map_err(failed)?;
            self.stream.shutdown(std::net::Shutdown::Write).map_err(failed)?;
            self.stream.set_read_timeout(Some(within.max(Duration::from_nanos(1)))).map_err(failed)?;
            let mut reply = Vec::new();
            match (&mut self.stream).take(1024).read_to_end(&mut reply) {
                Ok(_) => super::reply(&reply),
                Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Err(format!("{} within {} seconds", super::NOT_ACKNOWLEDGED, within.as_secs())),
                Err(error) => Err(failed(error)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Barrier;

    use super::*;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let root = std::env::temp_dir().join(format!("battleplan-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Scratch(root)
    }

    fn owner(config: &Path) -> Owner {
        match claim(config) {
            Ok(Claimed::Owner(owner)) => owner,
            Ok(Claimed::Running(_)) => panic!("nothing else holds {}", config.display()),
            Err(why) => panic!("{why}"),
        }
    }

    fn running(config: &Path) -> Running {
        match claim(config) {
            Ok(Claimed::Running(running)) => running,
            Ok(Claimed::Owner(_)) => panic!("{} is already held", config.display()),
            Err(why) => panic!("{why}"),
        }
    }

    #[cfg(windows)]
    fn not_unicode(text: &str) -> OsString {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&text.encode_utf16().chain([0xDC00]).collect::<Vec<_>>())
    }

    #[cfg(unix)]
    fn not_unicode(text: &str) -> OsString {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(text.bytes().chain([0xFE]).collect())
    }

    #[cfg(windows)]
    use pipe as pipe_or_socket;
    #[cfg(target_os = "linux")]
    use socket as pipe_or_socket;

    #[test]
    fn a_second_launch_hands_its_path_or_an_activation_to_the_first() {
        let root = scratch("handoff");
        let config = root.0.join("config");
        let arrivals = owner(&config).serve();
        let (woke, waking) = mpsc::channel();
        arrivals.wake_with(move || {
            let _ = woke.send(());
        });
        let long = root.0.join(format!("{} 戦役 Ünïcødé", "a folder with spaces ".repeat(16))).join(not_unicode("campaign ")).with_extension("battleplan");
        assert!(long.as_os_str().len() > 260);
        running(&config).hand_off(&Arrival::Open(long.clone()), ACKNOWLEDGE_WITHIN).expect("the first instance takes the path");
        assert_eq!(arrivals.take(), [Arrival::Open(long)], "an acknowledged path is already queued, unit for unit");
        waking.recv().expect("the first instance is woken for it");
        running(&config).hand_off(&Arrival::Activate, ACKNOWLEDGE_WITHIN).expect("a launch without a recording raises the first");
        waking.recv().unwrap();
        assert_eq!(arrivals.take(), [Arrival::Activate]);
    }

    #[test]
    fn a_closing_first_instance_refuses_by_name() {
        let root = scratch("closing");
        let config = root.0.join("config");
        let arrivals = owner(&config).serve();
        let path = root.0.join("left.battleplan");
        arrivals.refuse_when(|| true);
        assert_eq!(running(&config).hand_off(&Arrival::Open(path.clone()), ACKNOWLEDGE_WITHIN), Err(CLOSING.to_owned()), "leaving that is committed refuses");
        arrivals.refuse_when(|| false);
        arrivals.close();
        assert_eq!(running(&config).hand_off(&Arrival::Open(path), ACKNOWLEDGE_WITHIN), Err(CLOSING.to_owned()), "a window that has closed refuses");
        assert!(arrivals.take().is_empty(), "nothing refused is queued");
    }

    #[test]
    fn an_unacknowledged_handoff_is_named() {
        let root = scratch("unacknowledged");
        let path = Arrival::Open(root.0.join("lost.battleplan"));
        let hanging_up = root.0.join("hangs-up");
        let first = owner(&hanging_up);
        let second = running(&hanging_up);
        let server = std::thread::spawn(move || {
            let mut stream = pipe_or_socket::accept_once(first);
            let _ = stream.read(&mut vec![0; LONGEST_MESSAGE + 1]);
        });
        let why = second.hand_off(&path, ACKNOWLEDGE_WITHIN).expect_err("a first instance that hangs up took nothing");
        assert!(why.starts_with(NOT_ACKNOWLEDGED), "{why}");
        server.join().unwrap();

        let silent = root.0.join("silent");
        let first = owner(&silent);
        let second = running(&silent);
        let (release, released) = mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let mut stream = pipe_or_socket::accept_once(first);
            let _ = stream.read(&mut vec![0; LONGEST_MESSAGE + 1]);
            let _ = released.recv();
        });
        let why = second.hand_off(&path, Duration::ZERO).expect_err("a first instance that never answers took nothing");
        assert!(why.starts_with(NOT_ACKNOWLEDGED) && why.contains("within"), "{why}");
        release.send(()).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn one_of_two_claims_owns_the_endpoint_and_every_simultaneous_handoff_arrives() {
        let root = scratch("race");
        let config = root.0.join("config");
        let start = Arc::new(Barrier::new(2));
        let claiming: Vec<_> = (0..2)
            .map(|_| {
                let (start, config) = (Arc::clone(&start), config.clone());
                std::thread::spawn(move || {
                    start.wait();
                    claim(&config)
                })
            })
            .collect();
        let mut owners: Vec<Owner> = Vec::new();
        for claimed in claiming.into_iter().map(|claiming| claiming.join().unwrap()) {
            match claimed {
                Ok(Claimed::Owner(owner)) => owners.push(owner),
                Ok(Claimed::Running(_)) => {}
                Err(why) if cfg!(target_os = "linux") && why.starts_with(crate::io::IN_USE) => {}
                Err(why) => panic!("{why}"),
            }
        }
        assert_eq!(owners.len(), 1, "exactly one launch owns the profile's endpoint");
        let arrivals = owners.remove(0).serve();
        let many = 8;
        let start = Arc::new(Barrier::new(many));
        let sent: std::collections::BTreeSet<PathBuf> = (0..many).map(|at| root.0.join(format!("campaign {at}.battleplan"))).collect();
        let handing: Vec<_> = sent
            .iter()
            .cloned()
            .map(|path| {
                let (start, config) = (Arc::clone(&start), config.clone());
                std::thread::spawn(move || {
                    let second = running(&config);
                    start.wait();
                    second.hand_off(&Arrival::Open(path), ACKNOWLEDGE_WITHIN)
                })
            })
            .collect();
        for handed in handing {
            handed.join().unwrap().expect("every simultaneous handoff is acknowledged");
        }
        let arrived: std::collections::BTreeSet<PathBuf> = arrivals
            .take()
            .into_iter()
            .map(|arrival| match arrival {
                Arrival::Open(path) => path,
                Arrival::Activate => panic!("only paths were sent"),
            })
            .collect();
        assert_eq!(arrived, sent, "every acknowledged path arrived once");
    }

    #[cfg(windows)]
    #[test]
    fn endpoints_differ_by_profile_session_and_user() {
        let named = |profile: &str, user: &str, session| Endpoint::named("BattlePlan", profile.as_bytes(), user, session).name().to_owned();
        let one = named("profile-a", "S-1-5-21-1", 1);
        assert_eq!(one, named("profile-a", "S-1-5-21-1", 1), "the same profile, user and session meet at one endpoint");
        for other in [named("profile-b", "S-1-5-21-1", 1), named("profile-a", "S-1-5-21-2", 1), named("profile-a", "S-1-5-21-1", 2)] {
            assert_ne!(one, other, "another profile, user or session has its own endpoint");
        }
        assert!(one.starts_with(r"\\.\pipe\BattlePlan.1.") && !one.contains("profile") && !one.contains("S-1-5"), "the name carries the session and a digest, never the folder or the user: {one}");
        let root = scratch("names");
        let config = root.0.join("Profile");
        let respelled = PathBuf::from(config.to_string_lossy().to_uppercase()).join(".");
        assert_eq!(Endpoint::for_profile(&config), Endpoint::for_profile(&respelled), "a data folder spelled another way is the same profile");
        assert_ne!(Endpoint::for_profile(&config), Endpoint::for_profile(&root.0.join("other")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn endpoints_differ_by_profile_session_and_user() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("names");
        let runtime = root.0.join("run");
        std::fs::create_dir(&runtime).unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        let one = Endpoint::named(&runtime, b"profile-a").unwrap();
        assert_eq!(one, Endpoint::named(&runtime, b"profile-a").unwrap());
        assert_ne!(one, Endpoint::named(&runtime, b"profile-b").unwrap(), "another profile has its own socket");
        assert!(!one.path().to_string_lossy().contains("profile"), "the name is a digest of the profile, never the folder");
        let config = root.0.join("config");
        assert_eq!(Endpoint::for_profile(&config), Endpoint::for_profile(&config.join(".")), "a data folder spelled another way is the same profile");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_runtime_folder_others_can_enter_or_an_overlong_socket_path_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("runtime");
        let shared = root.0.join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
        let why = Endpoint::named(&shared, b"profile").expect_err("a folder others can enter is refused");
        assert!(why.starts_with(socket::RUNTIME_SHARED), "{why}");
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(Endpoint::named(&shared, b"profile").is_ok());
        let deep = root.0.join("d".repeat(120));
        std::fs::create_dir(&deep).unwrap();
        std::fs::set_permissions(&deep, std::fs::Permissions::from_mode(0o700)).unwrap();
        let why = Endpoint::named(&deep, b"profile").expect_err("a socket path past the limit is refused");
        assert!(why.starts_with(socket::SOCKET_TOO_LONG), "{why}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_lock_owner_replaces_a_stale_socket_and_never_through_a_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("stale");
        let runtime = root.0.join("run");
        std::fs::create_dir(&runtime).unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        let config = root.0.join("config");
        let endpoint = Endpoint::named(&runtime, b"stale-profile").unwrap();
        drop(std::os::unix::net::UnixListener::bind(endpoint.path()).unwrap());
        assert!(endpoint.path().exists(), "a socket left by an instance that ended stays behind");
        let held = crate::io::lock_profile(&config).unwrap().expect("the test holds the profile");
        let why = endpoint.clone().claim(&config).err().expect("a held profile without a listener refuses");
        assert!(why.starts_with(crate::io::IN_USE), "{why}");
        assert!(endpoint.path().exists(), "only the lock owner removes the stale socket");
        drop(held);
        let Ok(Claimed::Owner(owner)) = endpoint.clone().claim(&config) else { panic!("the lock owner replaces the stale socket") };
        let arrivals = owner.serve();
        let Ok(Claimed::Running(second)) = endpoint.claim(&config) else { panic!("the replaced socket listens") };
        second.hand_off(&Arrival::Activate, ACKNOWLEDGE_WITHIN).unwrap();
        assert_eq!(arrivals.take(), [Arrival::Activate]);
        drop(arrivals);

        let other = Endpoint::named(&runtime, b"linked-profile").unwrap();
        let target = root.0.join("another file");
        std::fs::write(&target, b"kept").unwrap();
        std::os::unix::fs::symlink(&target, other.path()).unwrap();
        let why = other.clone().claim(&root.0.join("linked")).err().expect("a symlink is never replaced");
        assert!(why.starts_with(socket::NOT_OURS), "{why}");
        assert!(std::fs::symlink_metadata(other.path()).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&target).unwrap(), b"kept");
    }
}
