pub mod control;
pub mod saving;
pub mod session;

use crate::{Host, Release, Role, feed::Package};
use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::Write,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_SHARING_VIOLATION, ERROR_SUCCESS},
    System::{
        Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
        Threading::OpenMutexW,
    },
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW},
};

pub(crate) const FEED: &str = "latest.json";
const DEFAULT_MIN_NATIVE_WINDOWS_VERSION: &str = "0.1.1-nightly.20261202.0";
const STAGE_DIR_NAME: &str = "update-stage";
const SETUP_GUARD: &str = "Local\\BattlePlan.Setup";
const INTERNET_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
static STAGE_COUNTER: AtomicU64 = AtomicU64::new(0);

type Start = Arc<dyn Fn(&Path, &str) -> Result<(), String> + Send + Sync>;

impl Role {
    pub(crate) fn pipe(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::Recorder => "recorder",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Dashboard => Self::Recorder,
            Self::Recorder => Self::Dashboard,
        }
    }

    fn installer_arguments(self) -> &'static str {
        match self {
            Self::Dashboard => "/P /R",
            Self::Recorder => "/P /BATTLEPLANRECORDER",
        }
    }
}

fn min_native() -> semver::Version {
    let raw = match option_env!("BATTLEPLAN_MIN_NATIVE_WINDOWS_VERSION") {
        Some(version) if !version.is_empty() => version,
        _ => DEFAULT_MIN_NATIVE_WINDOWS_VERSION,
    };
    semver::Version::parse(raw).expect("minimum native Windows version is valid semver")
}

pub(crate) struct Target {
    stage_root: PathBuf,
    start: Start,
}

impl Target {
    pub(crate) fn current(data_dir: Option<&Path>) -> Self {
        let stage_root = data_dir.map_or_else(
            || platform::data_dir().unwrap_or_else(|_| std::env::temp_dir().join("BattlePlan")),
            Path::to_owned,
        );
        Self { stage_root, start: Arc::new(start) }
    }

    pub(crate) fn package(&self) -> Result<Package, String> {
        Ok(Package { key: "windows-x86_64", named: "Windows build", digest: false, floor: Some(min_native()) })
    }

    pub(crate) fn manual(&self, _release: &Release) -> Option<String> {
        None
    }

    pub(crate) fn install(&self, role: Role, version: &str, package: &[u8]) -> Result<(), String> {
        let staged = stage_exclusive(&self.stage_root, version, package)?;
        if let Err(error) = (self.start)(&staged.path, role.installer_arguments()) {
            staged.cleanup();
            return Err(error);
        }
        Ok(())
    }
}

pub fn restart_into_update() -> Result<(), String> {
    Ok(())
}

pub(crate) fn serve(role: Role, host: Arc<dyn Host>) -> Option<String> {
    control::serve(role, host).err().map(|error| {
        format!("Setup couldn’t ask {} to close, so it can’t be updated now: {error}", role.app())
    })
}

pub(crate) fn other_app_blocked(role: Role) -> Option<String> {
    control::install_blocked(role.other())
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

fn start(path: &Path, arguments: &str) -> Result<(), String> {
    let (file, parameters, verb) = (wide(path.as_os_str()), wide(OsStr::new(arguments)), wide(OsStr::new("open")));
    // SAFETY: wide buffers stay alive for the ShellExecuteW call and are NUL-terminated.
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), parameters.as_ptr(), std::ptr::null(), SW_SHOW)
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err(format!("The installer couldn’t be started: Windows refused to open it (code {}).", result as isize))
    }
}

fn validate_version(version: &str) -> Result<(), String> {
    let valid_byte = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-');
    if version.is_empty()
        || version.contains("..")
        || version.starts_with('.')
        || version.ends_with('.')
        || !version.bytes().all(valid_byte)
    {
        return Err(format!("The release version {version:?} isn’t a safe installer version."));
    }
    Ok(())
}

struct StagedInstaller {
    dir: PathBuf,
    path: PathBuf,
    _lock: fs::File,
}

impl StagedInstaller {
    fn cleanup(self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.dir);
    }
}

fn clean_stale_stages(stage_root: &Path) {
    let Ok(entries) = fs::read_dir(stage_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let owned = entry.file_name().to_str().is_some_and(|name| name.starts_with("run-"));
        if owned && path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn stage_exclusive(profile_root: &Path, version: &str, package: &[u8]) -> Result<StagedInstaller, String> {
    validate_version(version)?;
    let stage_root = profile_root.join(STAGE_DIR_NAME);
    fs::create_dir_all(&stage_root).map_err(|error| {
        format!("The update staging folder {} couldn’t be prepared: {error}", stage_root.display())
    })?;
    let lock = OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(stage_root.join("stage.lock")).map_err(|error| {
        if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
            "Another BattlePlan update is starting.".to_owned()
        } else {
            format!("The update staging folder {} couldn’t be locked: {error}", stage_root.display())
        }
    })?;
    clean_stale_stages(&stage_root);
    let pid = std::process::id();
    let dir = loop {
        let seq = STAGE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = stage_root.join(format!("run-{pid}-{seq}"));
        match fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!("The private update folder {} couldn’t be created: {error}", candidate.display()));
            }
        }
    };
    let path = dir.join(format!("battleplan-{version}-setup.exe"));
    let written = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
        file.write_all(package)?;
        file.sync_all()
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
        return Err(format!("The installer couldn’t be saved to {}: {error}", path.display()));
    }
    Ok(StagedInstaller { dir, path, _lock: lock })
}

fn mutex_present(guard_name: &str) -> bool {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let name = wide(OsStr::new(guard_name));
    // SAFETY: `name` is a NUL-terminated UTF-16 string and any returned handle is closed before returning.
    let guard = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
    if guard.is_null() {
        return false;
    }
    // SAFETY: `guard` was returned non-null by `OpenMutexW`.
    unsafe { CloseHandle(guard) };
    true
}

pub fn refused_during_setup(app: &str) -> bool {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if !mutex_present(SETUP_GUARD) {
        return false;
    }
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; [void][System.Windows.Forms.MessageBox]::Show({}, {}, 'OK', 'Information')",
        quoted(&format!("{app} is being installed or updated. Open it again once setup has finished.")),
        quoted(app),
    );
    let encoded = STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
    let shown = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(error) = shown {
        eprintln!("{app} did not start while setup runs, and could not say so: {error}");
    }
    true
}

fn internet_setting_dword(name: &str) -> Option<u32> {
    let (key, value) = (wide(OsStr::new(INTERNET_SETTINGS)), wide(OsStr::new(name)));
    let (mut data, mut size) = (0_u32, 4_u32);
    // SAFETY: both names are NUL-terminated, and `data` holds the `size` bytes a DWORD needs.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut data).cast(), &raw mut size)
    };
    (status == ERROR_SUCCESS).then_some(data)
}

fn internet_setting_text(name: &str) -> Option<String> {
    let (key, value) = (wide(OsStr::new(INTERNET_SETTINGS)), wide(OsStr::new(name)));
    let mut size = 0_u32;
    // SAFETY: both names are NUL-terminated; a null buffer asks only for the size.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &raw mut size)
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let mut data = vec![0_u16; (size as usize).div_ceil(2)];
    // SAFETY: `data` holds the `size` bytes the first call asked for.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), data.as_mut_ptr().cast(), &raw mut size)
    };
    let end = data.iter().position(|&unit| unit == 0).unwrap_or(data.len());
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&data[..end]))
}

pub(crate) fn system_proxy() -> Option<ureq::Proxy> {
    if internet_setting_dword("ProxyEnable")? == 0 {
        return None;
    }
    proxy_from(&internet_setting_text("ProxyServer")?, &internet_setting_text("ProxyOverride").unwrap_or_default())
}

fn proxy_from(server: &str, bypass: &str) -> Option<ureq::Proxy> {
    let scheme = |wanted: &str| {
        server.split(';').find_map(|part| part.trim().strip_prefix(wanted).and_then(|rest| rest.strip_prefix('=')))
    };
    let address = if server.contains('=') { scheme("https").or_else(|| scheme("http"))? } else { server.trim() };
    let (protocol, address) = match address.split_once("://") {
        Some(("https", rest)) => (ureq::ProxyProtocol::Https, rest),
        Some(("http", rest)) | Some(("", rest)) => (ureq::ProxyProtocol::Http, rest),
        Some(_) => return None,
        None => (ureq::ProxyProtocol::Http, address),
    };
    let address = address.trim_end_matches('/');
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && !port.contains(']') => (host, Some(port.parse().ok()?)),
        _ => (address, None),
    };
    let mut proxy = ureq::Proxy::builder(protocol).host(host.trim_start_matches('[').trim_end_matches(']'));
    if let Some(port) = port {
        proxy = proxy.port(port);
    }
    for entry in ["localhost", "127.0.0.1", "::1"].into_iter().chain(bypass.split(';').map(str::trim).filter(|entry| !entry.is_empty() && *entry != "<local>")) {
        proxy = proxy.no_proxy(entry);
    }
    proxy.build().ok()
}
