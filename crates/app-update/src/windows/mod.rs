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

    #[cfg(test)]
    pub(crate) fn starting(stage_root: &Path, start: impl Fn(&Path, &str) -> Result<(), String> + Send + Sync + 'static) -> Self {
        Self { stage_root: stage_root.to_owned(), start: Arc::new(start) }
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

#[cfg(test)]
mod tests {
    use super::{STAGE_DIR_NAME, Target, mutex_present, proxy_from, stage_exclusive, validate_version};
    use crate::Role;
    use std::{fs, path::PathBuf, sync::Mutex};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("battleplan-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unsafe_versions_are_refused_before_staging() {
        for bad in ["", "..", "../evil", "0.2.0\\setup", "0.2.0/setup", "0.2.0 setup", ".0.2.0", "0.2.0."] {
            assert!(validate_version(bad).is_err(), "{bad:?}");
        }
        assert!(validate_version("0.2.0-nightly.20261202.1").is_ok());
        assert!(validate_version("0.2.0").is_ok());
    }

    #[test]
    fn staging_uses_exclusive_private_scratch_and_cleans_up_on_launch_failure() {
        let root = scratch("exclusive");
        let staged = stage_exclusive(&root, "0.2.0", b"setup-bytes").unwrap();
        assert!(staged.path.starts_with(root.join(STAGE_DIR_NAME)));
        assert_eq!(fs::read(&staged.path).unwrap(), b"setup-bytes");
        let competing = stage_exclusive(&root, "0.2.1", b"another-setup");
        assert_eq!(fs::read(&staged.path).unwrap(), b"setup-bytes", "a second launch preserves the pending installer");
        assert_eq!(competing.err().as_deref(), Some("Another BattlePlan update is starting."));
        let (staged_path, staged_dir) = (staged.path.clone(), staged.dir.clone());
        staged.cleanup();
        assert!(!staged_path.exists());
        assert!(!staged_dir.exists());

        let observed = std::sync::Arc::new(Mutex::new(None));
        let seen = std::sync::Arc::clone(&observed);
        let target = Target::starting(&root, move |path, args| {
            *seen.lock().unwrap() = Some((path.to_path_buf(), args.to_owned(), fs::read(path).unwrap()));
            Err("simulated launch failure".into())
        });
        assert_eq!(target.install(Role::Recorder, "0.2.0", b"payload").unwrap_err(), "simulated launch failure");
        let (path, args, bytes) = observed.lock().unwrap().take().unwrap();
        assert_eq!(args, "/P /BATTLEPLANRECORDER");
        assert_eq!(bytes, b"payload");
        assert!(!path.exists(), "failed launch cleans up staged installer");
        assert!(!path.parent().unwrap().exists(), "failed launch cleans up private stage dir");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn setup_guard_is_observable_while_held_and_cleared_once_released() {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::CreateMutexW};
        let guard_name = format!("Local\\BattlePlan.Setup.Test.{}", std::process::id());
        let wide: Vec<u16> = guard_name.encode_utf16().chain(Some(0)).collect();
        assert!(!mutex_present(&guard_name));
        // SAFETY: creates a named test mutex and closes its handle before returning.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, wide.as_ptr()) };
        assert!(!handle.is_null());
        assert!(mutex_present(&guard_name));
        // SAFETY: `handle` was created non-null above.
        unsafe { CloseHandle(handle) };
        assert!(!mutex_present(&guard_name));
    }

    #[test]
    fn the_windows_proxy_setting_is_read_in_both_its_forms_and_its_bypass_list_kept() {
        let at = |server: &str| proxy_from(server, "").map(|proxy| (proxy.host().to_owned(), proxy.port()));
        assert_eq!(at("proxy.corp:8080"), Some(("proxy.corp".to_owned(), 8080)));
        assert_eq!(at("http://proxy.corp"), Some(("proxy.corp".to_owned(), 80)));
        assert_eq!(at("http=web.corp:80;https=secure.corp:8443"), Some(("secure.corp".to_owned(), 8443)));
        assert_eq!(at("ftp=files.corp:21;http=web.corp:3128"), Some(("web.corp".to_owned(), 3128)));
        assert_eq!(at("ftp=files.corp:21"), None, "a proxy only for other schemes isn’t used");
        let proxy = proxy_from("proxy.corp:8080", "*.corp.example;<local>;10.*").unwrap();
        let bypassed = |url: &str| proxy.is_no_proxy(&url.parse().unwrap());
        assert!(bypassed("https://intranet.corp.example/latest.json"));
        assert!(bypassed("https://10.1.2.3/latest.json"));
        assert!(bypassed("http://127.0.0.1:9000/latest.json"), "a loopback test feed is never proxied");
        assert!(!bypassed("https://github.com/latest.json"));
    }
}
