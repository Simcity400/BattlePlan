use crate::{Key, Offer};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const DEBIAN_EXECUTABLE: &str = "/usr/lib/battleplan/battleplan";

#[derive(Debug)]
pub enum Install {
    AppImage(Image),
    Debian,
    Manual(String),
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
pub struct Image {
    path: PathBuf,
    identity: Identity,
}

pub fn install() -> Install {
    match std::env::current_exe() {
        Ok(exe) => install_from(std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"), &exe),
        Err(error) => Install::Manual(format!("BattlePlan couldn’t find its own program, so it can’t update itself: {error}")),
    }
}

pub fn install_from(appimage: Option<OsString>, appdir: Option<OsString>, exe: &Path) -> Install {
    let exe = fs::canonicalize(exe).unwrap_or_else(|_| exe.to_owned());
    let (Some(appimage), Some(appdir)) = (appimage, appdir) else {
        if exe == Path::new(DEBIAN_EXECUTABLE) {
            return Install::Debian;
        }
        return Install::Manual("BattlePlan isn’t running from an AppImage or from the Debian package, so it can’t update itself".into());
    };
    let inside = fs::canonicalize(&appdir).is_ok_and(|appdir| exe.starts_with(appdir));
    if !inside {
        return Install::Manual(format!(
            "BattlePlan’s program {} isn’t inside the AppImage it was started from, so it can’t update itself",
            exe.display()
        ));
    }
    Image::at(PathBuf::from(appimage)).map_or_else(Install::Manual, Install::AppImage)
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

impl Image {
    fn at(path: PathBuf) -> Result<Self, String> {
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

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn stage(&self) -> Result<Stage, String> {
        let folder = self.path.parent().ok_or_else(|| format!("the AppImage {} has no folder", self.path.display()))?;
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let mut attempt = 0_u64;
        loop {
            let path = folder.join(format!(".{name}.update-{}-{attempt}", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(file) => {
                    let stage = Stage { file, path, image: self.clone(), kept: false };
                    let staged = stage.file.metadata().map_err(|error| format!("the update beside the AppImage can’t be read: {error}"))?;
                    if staged.dev() != self.identity.device {
                        return Err(format!("{} is on another filesystem from its own folder, so it can’t be replaced in one step", self.path.display()));
                    }
                    if staged.uid() != self.identity.owner {
                        return Err(format!("the AppImage {} belongs to another user, so BattlePlan won’t replace it", self.path.display()));
                    }
                    return Ok(stage);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
                Err(error) => {
                    return Err(format!(
                        "BattlePlan can’t write beside the AppImage in {}: {error}; download the update by hand",
                        folder.display()
                    ));
                }
            }
        }
    }
}

pub struct Stage {
    file: File,
    path: PathBuf,
    image: Image,
    kept: bool,
}

impl Write for Stage {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.kept {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Stage {
    pub fn verify(self, key: &Key, offer: &Offer) -> Result<Ready, String> {
        self.file.sync_all().map_err(|error| format!("the downloaded AppImage couldn’t be saved: {error}"))?;
        let payload = File::open(&self.path).map_err(|error| format!("the downloaded AppImage couldn’t be read: {error}"))?;
        crate::verify(key, offer, io::BufReader::new(payload))?;
        self.ready()
    }

    fn ready(self) -> Result<Ready, String> {
        if !header_of(&self.path).is_ok_and(|header| type_2(&header)) {
            return Err("the downloaded file isn’t an x86-64 Type 2 AppImage".into());
        }
        let mode = (self.image.identity.mode & 0o777) | 0o700;
        fs::set_permissions(&self.path, Permissions::from_mode(mode)).map_err(|error| format!("the downloaded AppImage couldn’t be made executable: {error}"))?;
        self.file.sync_all().map_err(|error| format!("the downloaded AppImage couldn’t be saved: {error}"))?;
        Ok(Ready { stage: self })
    }
}

pub struct Ready {
    stage: Stage,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Replaced {
    pub path: PathBuf,
    pub unsettled: Option<String>,
}

impl Ready {
    pub fn replace(mut self) -> Result<Replaced, String> {
        let image = self.stage.image.clone();
        let shown = image.path.display();
        let held = File::open(&image.path).map_err(|error| format!("the AppImage {shown} can’t be opened: {error}; nothing was replaced"))?;
        match held.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(format!("another BattlePlan is replacing {shown}; nothing was replaced")),
            Err(TryLockError::Error(error)) => return Err(format!("the AppImage {shown} can’t be locked: {error}; nothing was replaced")),
        }
        let now = fs::symlink_metadata(&image.path).map_err(|error| format!("the AppImage {shown} can’t be read: {error}; nothing was replaced"))?;
        if Identity::of(&now) != image.identity {
            return Err(format!("the AppImage {shown} changed since BattlePlan started; nothing was replaced"));
        }
        fs::rename(&self.stage.path, &image.path).map_err(|error| format!("the AppImage {shown} couldn’t be replaced: {error}; it is unchanged"))?;
        self.stage.kept = true;
        let folder = image.path.parent().unwrap_or(Path::new("/"));
        let unsettled = File::open(folder)
            .and_then(|folder| folder.sync_all())
            .err()
            .map(|error| format!("the new AppImage is in place at {shown}, but its folder couldn’t be flushed to disk: {error}"));
        drop(held);
        Ok(Replaced { path: image.path, unsettled })
    }
}

#[cfg(test)]
mod tests {
    use super::{Image, Install, Stage, install_from};
    use crate::{Key, Offer, Package};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("app-update-linux-{}-{name}", std::process::id()));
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

    fn appimage(body: &[u8]) -> Vec<u8> {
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

    fn running(folder: &Folder, path: &Path) -> Install {
        let mount = folder.0.join("mount");
        fs::create_dir_all(mount.join("usr/lib/battleplan")).unwrap();
        let exe = mount.join("usr/lib/battleplan/battleplan");
        fs::write(&exe, b"").unwrap();
        install_from(Some(path.into()), Some(mount.into()), &exe)
    }

    fn staged(image: &Image, bytes: &[u8]) -> Stage {
        use std::io::Write;
        let mut stage = image.stage().unwrap();
        stage.write_all(bytes).unwrap();
        stage
    }

    #[test]
    fn an_appimage_is_updated_only_when_started_by_its_runtime_from_an_owned_regular_file() {
        let folder = Folder::new("mode");
        let path = image(&folder, 0o755, b"old");
        assert!(matches!(running(&folder, &path), Install::AppImage(found) if found.path() == path));
        assert!(matches!(install_from(None, None, Path::new("/usr/lib/battleplan/battleplan")), Install::Debian));
        assert!(matches!(install_from(None, None, &folder.0), Install::Manual(why) if why.contains("isn’t running from an AppImage")));
        let elsewhere = install_from(Some(path.clone().into()), Some(folder.0.join("mount").into()), &path);
        assert!(matches!(elsewhere, Install::Manual(why) if why.contains("isn’t inside the AppImage")));
        let link = folder.0.join("link.AppImage");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(matches!(running(&folder, &link), Install::Manual(why) if why.contains("is a symlink")));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(running(&folder, &path), Install::Manual(why) if why.contains("isn’t executable")));
        fs::write(&path, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(running(&folder, &path), Install::Manual(why) if why.contains("isn’t an x86-64 Type 2 AppImage")));
    }

    #[test]
    fn a_ready_update_replaces_the_same_pathname_and_leaves_no_scratch() {
        let folder = Folder::new("replace");
        let path = image(&folder, 0o750, b"old");
        let Install::AppImage(found) = running(&folder, &path) else { panic!("not an AppImage") };
        let replaced = staged(&found, &appimage(b"new")).ready().unwrap().replace().unwrap();
        assert_eq!((replaced.path.as_path(), replaced.unsettled), (path.as_path(), None));
        assert_eq!(fs::read(&path).unwrap(), appimage(b"new"));
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o7777, 0o750);
        assert_eq!(folder.names(), ["BattlePlan.AppImage", "mount"]);
    }

    #[test]
    fn a_changed_image_or_a_bad_download_keeps_the_old_file_and_removes_the_stage() {
        let folder = Folder::new("refuse");
        let path = image(&folder, 0o755, b"old");
        let Install::AppImage(found) = running(&folder, &path) else { panic!("not an AppImage") };
        let ready = staged(&found, &appimage(b"new")).ready().unwrap();
        fs::write(&path, appimage(b"moved on")).unwrap();
        assert!(ready.replace().unwrap_err().contains("changed since BattlePlan started; nothing was replaced"));
        assert_eq!(fs::read(&path).unwrap(), appimage(b"moved on"));
        assert_eq!(folder.names(), ["BattlePlan.AppImage", "mount"]);

        let Install::AppImage(found) = running(&folder, &path) else { panic!("not an AppImage") };
        assert_eq!(staged(&found, b"#!/bin/sh\n").ready().err(), Some("the downloaded file isn’t an x86-64 Type 2 AppImage".to_owned()));
        let offer = Offer { package: Package::AppImage, version: semver::Version::new(0, 2, 0), url: "https://example.invalid".into(), bytes: 3, sha256: [0; 32], signature: String::new() };
        let key = Key::release().unwrap();
        assert!(staged(&found, b"new").verify(&key, &offer).err().unwrap().contains("signature"));
        assert_eq!(folder.names(), ["BattlePlan.AppImage", "mount"]);
        assert_eq!(fs::read(&path).unwrap(), appimage(b"moved on"));
    }
}
