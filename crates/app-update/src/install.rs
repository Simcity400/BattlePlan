use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::Write,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::UI::{
    Shell::ShellExecuteW,
    WindowsAndMessaging::{SW_SHOW, SW_SHOWNORMAL},
};

const STAGE_DIR_NAME: &str = "update-stage";
static STAGE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

fn open(file: &OsStr, parameters: Option<&str>, show: i32) -> Result<(), String> {
    let file = wide(file);
    let parameters = parameters.map(|parameters| wide(OsStr::new(parameters)));
    let verb = wide(OsStr::new("open"));
    // SAFETY: wide buffers stay alive for the ShellExecuteW call and are NUL-terminated.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            parameters
                .as_ref()
                .map_or(std::ptr::null(), |parameters| parameters.as_ptr()),
            std::ptr::null(),
            show,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err(format!(
            "Windows refused to open it (code {})",
            result as isize
        ))
    }
}

pub(crate) fn validate_version(version: &str) -> Result<(), String> {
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

pub(crate) struct StagedInstaller {
    pub(crate) dir: PathBuf,
    pub(crate) path: PathBuf,
}

impl StagedInstaller {
    pub(crate) fn cleanup(self) {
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
        let owned = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("run-"));
        if owned && path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

pub(crate) fn stage_exclusive(
    profile_root: &Path,
    version: &str,
    package: &[u8],
) -> Result<StagedInstaller, String> {
    validate_version(version)?;
    let stage_root = profile_root.join(STAGE_DIR_NAME);
    fs::create_dir_all(&stage_root).map_err(|error| {
        format!(
            "The update staging folder {} couldn’t be prepared: {error}",
            stage_root.display()
        )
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
                return Err(format!(
                    "The private update folder {} couldn’t be created: {error}",
                    candidate.display()
                ));
            }
        }
    };
    let path = dir.join(format!("battleplan-{version}-setup.exe"));
    let written = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
        file.write_all(package)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
        return Err(format!(
            "The installer couldn’t be saved to {}: {error}",
            path.display()
        ));
    }
    Ok(StagedInstaller { dir, path })
}

pub(crate) fn launch_with(
    profile_root: &Path,
    version: &str,
    package: &[u8],
    arguments: &str,
    starter: impl FnOnce(&Path, &str) -> Result<(), String>,
) -> Result<(), String> {
    let staged = stage_exclusive(profile_root, version, package)?;
    if let Err(error) = starter(&staged.path, arguments) {
        staged.cleanup();
        return Err(error);
    }
    Ok(())
}

pub fn launch_in(
    profile_root: &Path,
    version: &str,
    package: &[u8],
    arguments: &str,
) -> Result<(), String> {
    launch_with(profile_root, version, package, arguments, start)
}

pub fn launch(version: &str, package: &[u8], arguments: &str) -> Result<(), String> {
    let root = platform::data_dir().unwrap_or_else(|_| std::env::temp_dir().join("BattlePlan"));
    launch_in(&root, version, package, arguments)
}

fn start(path: &Path, arguments: &str) -> Result<(), String> {
    open(path.as_os_str(), Some(arguments), SW_SHOW)
        .map_err(|error| format!("The installer couldn’t be started: {error}."))
}

pub fn browse(url: &str) -> Result<(), String> {
    open(OsStr::new(url), None, SW_SHOWNORMAL)
        .map_err(|error| format!("The release page couldn’t be opened: {error}."))
}

#[cfg(test)]
mod tests {
    use super::{STAGE_DIR_NAME, launch_with, stage_exclusive, validate_version};
    use std::{fs, path::PathBuf};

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
        let staged_path = staged.path.clone();
        let staged_dir = staged.dir.clone();
        staged.cleanup();
        assert!(!staged_path.exists());
        assert!(!staged_dir.exists());

        let mut observed = None;
        let failed = launch_with(&root, "0.2.0", b"payload", "/P /UPDATE /R", |path, args| {
            observed = Some((path.to_path_buf(), args.to_owned(), fs::read(path).unwrap()));
            Err("simulated launch failure".into())
        });
        assert_eq!(failed.unwrap_err(), "simulated launch failure");
        let (path, args, bytes) = observed.unwrap();
        assert_eq!(args, "/P /UPDATE /R");
        assert_eq!(bytes, b"payload");
        assert!(!path.exists(), "failed launch cleans up staged installer");
        assert!(!path.parent().unwrap().exists(), "failed launch cleans up private stage dir");
        let _ = fs::remove_dir_all(&root);
    }
}
