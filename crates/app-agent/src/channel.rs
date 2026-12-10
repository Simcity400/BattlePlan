use std::io::{self, Read, Write};
use std::time::Duration;

use serde_json::Value;

pub const LONGEST_FRAME: usize = 256 << 20;

pub fn write_frame(stream: &mut impl Write, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    let length = u32::try_from(bytes.len()).ok().filter(|length| (*length as usize) <= LONGEST_FRAME).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a reply larger than any frame"))?;
    stream.write_all(&length.to_le_bytes())?;
    stream.write_all(&bytes)?;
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
    let mut stream = connect(name, within)?;
    write_frame(&mut stream, request)?;
    loop {
        match read_frame(&mut stream)? {
            Some(reply) if reply.get("progress").is_some() => continue,
            Some(reply) => return Ok(reply),
            None => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the other end closed before it answered")),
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
