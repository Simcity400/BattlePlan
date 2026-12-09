use crate::{Host, Release, Role, feed::Package};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

pub(crate) const FEED: &str = "latest-linux.json";
const DEBIAN_EXECUTABLE: &str = "/usr/lib/battleplan/battleplan";
const APPIMAGE_RUNTIME_VARS: [&str; 4] = ["APPIMAGE", "APPDIR", "ARGV0", "OWD"];
static RELAUNCH: Mutex<Option<PathBuf>> = Mutex::new(None);

#[derive(Debug)]
pub(crate) enum Target {
    AppImage(Image),
    Debian,
    Manual(String),
}

impl Target {
    pub(crate) fn current(_data_dir: Option<&Path>) -> Self {
        match std::env::current_exe() {
            Ok(exe) => Self::from(std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"), &exe),
            Err(error) => Self::Manual(format!("BattlePlan couldn’t find its own program, so it can’t update itself: {error}")),
        }
    }

    fn from(appimage: Option<OsString>, appdir: Option<OsString>, exe: &Path) -> Self {
        let exe = fs::canonicalize(exe).unwrap_or_else(|_| exe.to_owned());
        let (Some(appimage), Some(appdir)) = (appimage, appdir) else {
            if exe == Path::new(DEBIAN_EXECUTABLE) {
                return Self::Debian;
            }
            return Self::Manual("BattlePlan isn’t running from an AppImage or from the Debian package, so it can’t update itself".into());
        };
        if !fs::canonicalize(&appdir).is_ok_and(|appdir| exe.starts_with(appdir)) {
            return Self::Manual(format!(
                "BattlePlan’s program {} isn’t inside the AppImage it was started from, so it can’t update itself",
                exe.display()
            ));
        }
        Image::at(PathBuf::from(appimage)).map_or_else(Self::Manual, Self::AppImage)
    }

    pub(crate) fn package(&self) -> Result<Package, String> {
        match self {
            Self::AppImage(_) => Ok(Package { key: "appimage-x86_64", named: "AppImage", digest: true, floor: None }),
            Self::Debian => Ok(Package { key: "deb-amd64", named: "Debian package", digest: true, floor: None }),
            Self::Manual(why) => Err(why.clone()),
        }
    }

    pub(crate) fn manual(&self, release: &Release) -> Option<String> {
        let Self::Debian = self else { return None };
        let file = release.url.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or("battleplan.deb");
        let digest: String = release.sha256.unwrap_or_default().iter().map(|byte| format!("{byte:02x}")).collect();
        Some(format!(
            "BattlePlan {} is installed from a Debian package, so it does not replace itself. \
             Close BattlePlan, download {} (SHA-256 {digest}), verify its detached .sig with minisign, \
             and install it with: sudo apt install ./{file}",
            release.version, release.url,
        ))
    }

    pub(crate) fn install(&self, _role: Role, _version: &str, package: &[u8]) -> Result<(), String> {
        match self {
            Self::AppImage(image) => {
                let replaced = image.replace_with(package)?;
                *RELAUNCH.lock().unwrap_or_else(PoisonError::into_inner) = Some(replaced);
                Ok(())
            }
            Self::Debian => Err("BattlePlan is installed from a Debian package, so it does not replace itself".into()),
            Self::Manual(why) => Err(why.clone()),
        }
    }
}

pub fn restart_into_update() -> Result<(), String> {
    let Some(path) = RELAUNCH.lock().unwrap_or_else(PoisonError::into_inner).take() else {
        return Ok(());
    };
    let mut command = Command::new(&path);
    command.stdin(Stdio::null());
    for variable in APPIMAGE_RUNTIME_VARS {
        command.env_remove(variable);
    }
    command.spawn().map(drop).map_err(|error| {
        format!("The new AppImage is in place at {}, but it couldn’t be started: {error}", path.display())
    })
}

pub(crate) fn serve(_role: Role, _host: Arc<dyn Host>) -> Option<String> {
    None
}

pub(crate) fn other_app_blocked(_role: Role) -> Option<String> {
    None
}

pub(crate) fn system_proxy() -> Option<ureq::Proxy> {
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    owner: u32,
    mode: u32,
}

impl Identity {
    fn of(metadata: &fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            owner: metadata.uid(),
            mode: metadata.mode(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Image {
    path: PathBuf,
    identity: Identity,
}

fn type_2(header: &[u8]) -> bool {
    header.len() >= 20
        && header[..4] == *b"\x7fELF"
        && header[4] == 2
        && header[5] == 1
        && header[8..11] == *b"AI\x02"
        && u16::from_le_bytes([header[18], header[19]]) == 0x3E
}

fn header_of(path: &Path) -> io::Result<[u8; 20]> {
    let mut header = [0; 20];
    File::open(path)?.read_exact(&mut header)?;
    Ok(header)
}

struct Stage {
    path: PathBuf,
    kept: bool,
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.kept {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Image {
    pub(crate) fn at(path: PathBuf) -> Result<Self, String> {
        let shown = path.display();
        if !path.is_absolute() {
            return Err(format!("the AppImage path {shown} isn’t a full path, so BattlePlan can’t update it"));
        }
        let metadata = fs::symlink_metadata(&path).map_err(|error| format!("the AppImage {shown} can’t be read: {error}"))?;
        if metadata.file_type().is_symlink() {
            return Err(format!("the AppImage {shown} is a symlink; update the file it points to by hand"));
        }
        if !metadata.is_file() {
            return Err(format!("the AppImage {shown} isn’t a regular file"));
        }
        if metadata.mode() & 0o100 == 0 {
            return Err(format!("the AppImage {shown} isn’t executable by its owner"));
        }
        if metadata.mode() & 0o6000 != 0 {
            return Err(format!("the AppImage {shown} is setuid or setgid, so BattlePlan won’t replace it"));
        }
        if !header_of(&path).is_ok_and(|header| type_2(&header)) {
            return Err(format!("{shown} isn’t an x86-64 Type 2 AppImage"));
        }
        Ok(Self { identity: Identity::of(&metadata), path })
    }

    fn stage(&self, package: &[u8]) -> Result<Stage, String> {
        if !type_2(package) {
            return Err("the downloaded file isn’t an x86-64 Type 2 AppImage".into());
        }
        let shown = self.path.display();
        let folder = self.path.parent().ok_or_else(|| format!("the AppImage {shown} has no folder"))?;
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let mut attempt = 0_u64;
        let (mut file, stage) = loop {
            let path = folder.join(format!(".{name}.update-{}-{attempt}", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(file) => break (file, Stage { path, kept: false }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
                Err(error) => {
                    return Err(format!(
                        "BattlePlan can’t write beside the AppImage in {}: {error}; download the update by hand",
                        folder.display()
                    ));
                }
            }
        };
        let staged = file.metadata().map_err(|error| format!("the update beside the AppImage can’t be read: {error}"))?;
        if staged.dev() != self.identity.device {
            return Err(format!("{shown} is on another filesystem from its own folder, so it can’t be replaced in one step"));
        }
        if staged.uid() != self.identity.owner {
            return Err(format!("the AppImage {shown} belongs to another user, so BattlePlan won’t replace it"));
        }
        let saved = |error: io::Error| format!("the downloaded AppImage couldn’t be saved: {error}");
        file.write_all(package).map_err(saved)?;
        let mode = (self.identity.mode & 0o777) | 0o700;
        file.set_permissions(Permissions::from_mode(mode))
            .map_err(|error| format!("the downloaded AppImage couldn’t be made executable: {error}"))?;
        file.sync_all().map_err(saved)?;
        Ok(stage)
    }

    fn replace_with(&self, package: &[u8]) -> Result<PathBuf, String> {
        let mut stage = self.stage(package)?;
        let shown = self.path.display();
        let unread = |error: io::Error| format!("the AppImage {shown} can’t be read: {error}; nothing was replaced");
        let changed = || format!("the AppImage {shown} changed since BattlePlan started; nothing was replaced");
        if Identity::of(&fs::symlink_metadata(&self.path).map_err(unread)?) != self.identity {
            return Err(changed());
        }
        let held = File::open(&self.path).map_err(|error| format!("the AppImage {shown} can’t be opened: {error}; nothing was replaced"))?;
        match held.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(format!("another BattlePlan is replacing {shown}; nothing was replaced")),
            Err(TryLockError::Error(error)) => return Err(format!("the AppImage {shown} can’t be locked: {error}; nothing was replaced")),
        }
        let locked = held.metadata().map_err(unread)?;
        let now = fs::symlink_metadata(&self.path).map_err(unread)?;
        if Identity::of(&locked) != self.identity || Identity::of(&now) != self.identity {
            return Err(changed());
        }
        fs::rename(&stage.path, &self.path).map_err(|error| format!("the AppImage {shown} couldn’t be replaced: {error}; it is unchanged"))?;
        stage.kept = true;
        let folder = self.path.parent().unwrap_or(Path::new("/"));
        if let Err(error) = File::open(folder).and_then(|folder| folder.sync_all()) {
            eprintln!("The new AppImage is in place at {shown}, but its folder couldn’t be flushed to disk: {error}");
        }
        Ok(self.path.clone())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Image, RELAUNCH, Target};
    use crate::Role;
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    pub(crate) struct Folder(pub(crate) PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("app-update-appimage-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn appimage(body: &[u8]) -> Vec<u8> {
        let mut bytes = b"\x7fELF\x02\x01\x01\x00AI\x02\x00\x00\x00\x00\x00\x02\x00\x3e\x00".to_vec();
        bytes.extend_from_slice(body);
        bytes
    }

    fn image(folder: &Folder, mode: u32, body: &[u8]) -> PathBuf {
        let path = folder.0.join("BattlePlan.AppImage");
        fs::write(&path, appimage(body)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    fn running(folder: &Folder, path: &Path) -> Target {
        let mount = folder.0.join("mount");
        fs::create_dir_all(mount.join("usr/lib/battleplan")).unwrap();
        let exe = mount.join("usr/lib/battleplan/battleplan");
        fs::write(&exe, b"").unwrap();
        Target::from(Some(path.into()), Some(mount.into()), &exe)
    }

    pub(crate) fn installed(folder: &Folder, body: &[u8]) -> (Target, PathBuf) {
        let path = image(folder, 0o755, body);
        (running(folder, &path), path)
    }

    pub(crate) fn take_relaunch() -> Option<PathBuf> {
        RELAUNCH.lock().unwrap().take()
    }

    #[test]
    fn an_appimage_is_updated_only_when_started_by_its_runtime_from_an_owned_regular_file() {
        let folder = Folder::new("mode");
        let path = image(&folder, 0o755, b"old");
        assert!(matches!(running(&folder, &path), Target::AppImage(found) if found.path == path));
        assert!(matches!(Target::from(None, None, Path::new("/usr/lib/battleplan/battleplan")), Target::Debian));
        assert!(matches!(Target::from(None, None, &folder.0), Target::Manual(why) if why.contains("isn’t running from an AppImage")));
        let elsewhere = Target::from(Some(path.clone().into()), Some(folder.0.join("mount").into()), &path);
        assert!(matches!(elsewhere, Target::Manual(why) if why.contains("isn’t inside the AppImage")));
        let link = folder.0.join("link.AppImage");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(matches!(running(&folder, &link), Target::Manual(why) if why.contains("is a symlink")));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(running(&folder, &path), Target::Manual(why) if why.contains("isn’t executable")));
        fs::write(&path, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(running(&folder, &path), Target::Manual(why) if why.contains("isn’t an x86-64 Type 2 AppImage")));
        assert_eq!(Target::Manual("not here".into()).package(), Err("not here".to_owned()), "an install that can’t update itself turns updates off by name");
    }

    #[test]
    fn an_update_replaces_the_same_pathname_keeps_its_mode_and_leaves_no_scratch() {
        let folder = Folder::new("replace");
        let path = image(&folder, 0o750, b"old");
        let Target::AppImage(found) = running(&folder, &path) else { panic!("not an AppImage") };
        assert_eq!(found.replace_with(&appimage(b"new")).unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), appimage(b"new"));
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o7777, 0o750);
        assert_eq!(folder.names(), ["BattlePlan.AppImage", "mount"]);
        let debian = Target::Debian.install(Role::Dashboard, "0.2.0", &appimage(b"new")).unwrap_err();
        assert!(debian.contains("Debian package"), "{debian}");
    }

    #[test]
    fn a_changed_image_or_a_bad_download_keeps_the_old_file_and_removes_the_stage() {
        let folder = Folder::new("refuse");
        let path = image(&folder, 0o755, b"old");
        let Target::AppImage(found) = running(&folder, &path) else { panic!("not an AppImage") };
        fs::write(&path, appimage(b"moved on")).unwrap();
        assert!(found.replace_with(&appimage(b"new")).unwrap_err().contains("changed since BattlePlan started; nothing was replaced"));
        assert_eq!(fs::read(&path).unwrap(), appimage(b"moved on"));
        assert_eq!(folder.names(), ["BattlePlan.AppImage", "mount"]);

        let Target::AppImage(found) = running(&folder, &path) else { panic!("not an AppImage") };
        assert_eq!(found.replace_with(b"#!/bin/sh\n").err(), Some("the downloaded file isn’t an x86-64 Type 2 AppImage".to_owned()));
        assert_eq!(folder.names(), ["BattlePlan.AppImage", "mount"]);
        assert_eq!(fs::read(&path).unwrap(), appimage(b"moved on"));

        let other = Folder::new("readonly");
        let locked_dir = other.0.join("dir");
        fs::create_dir(&locked_dir).unwrap();
        let locked_path = locked_dir.join("BattlePlan.AppImage");
        fs::write(&locked_path, appimage(b"old")).unwrap();
        fs::set_permissions(&locked_path, fs::Permissions::from_mode(0o755)).unwrap();
        let Target::AppImage(locked) = running(&other, &locked_path) else { panic!("not an AppImage") };
        if fs::metadata(&locked_path).unwrap().uid() != 0 {
            fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o555)).unwrap();
            let denied = locked.replace_with(&appimage(b"new")).unwrap_err();
            fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(denied.contains("can’t write beside the AppImage"), "{denied}");
        }
        assert!(Image::at(PathBuf::from("relative.AppImage")).unwrap_err().contains("isn’t a full path"));
    }
}
