use std::{io, path::Path};
#[cfg(windows)]
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Prefix},
};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::GENERIC_WRITE,
    Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_HIDDEN, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FileDispositionInfoEx, FileRenameInfoEx, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        MoveFileExW, SetFileAttributesW, SetFileInformationByHandle,
    },
};

#[cfg(windows)]
const RENAME_REPLACE_POSIX: u32 = 0x1 | 0x2;

pub fn temporary_beside(path: &Path, purpose: &str) -> std::path::PathBuf {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let digest = blake3::hash(name.as_bytes());
    let hex: String = digest.as_bytes()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    path.with_file_name(format!("{hex}.{purpose}.tmp"))
}

pub fn unsaved_folder(folder: &Path) -> std::path::PathBuf {
    folder.join(".unsaved")
}

pub fn unsaved_path(folder: &Path, campaign: &str) -> std::path::PathBuf {
    unsaved_folder(folder).join(format!("{campaign}.battleplan"))
}

pub fn create_unsaved_folder(folder: &Path) -> io::Result<std::path::PathBuf> {
    let unsaved = unsaved_folder(folder);
    std::fs::create_dir_all(&unsaved)?;
    #[cfg(windows)]
    {
        let wide = wide(&unsaved)?;
        // SAFETY: a NUL-terminated path to the folder just made.
        if unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(unsaved)
}

#[cfg(windows)]
pub fn posix_delete(path: &Path) -> io::Result<()> {
    delete_with(path, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, || Ok(()))
}

#[cfg(windows)]
pub fn discard_recording(path: &Path, verify: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    delete_with(path, FILE_SHARE_READ, verify)
}

#[cfg(target_os = "linux")]
pub fn posix_delete(path: &Path) -> io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let directory = std::fs::File::open(parent)?;
    std::fs::remove_file(path)?;
    directory.sync_all()
}

#[cfg(target_os = "linux")]
pub fn discard_recording(path: &Path, verify: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    file.try_lock()?;
    let held = file.metadata()?;
    verify()?;
    let current = std::fs::symlink_metadata(path)?;
    if !held.is_file() || (held.dev(), held.ino()) != (current.dev(), current.ino()) {
        return Err(io::Error::other("the recording changed; nothing discarded"));
    }
    posix_delete(path)
}

#[cfg(windows)]
fn delete_with(path: &Path, share: u32, verify: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let directory = publication_directory(&std::path::absolute(path)?)?;
    let file = OpenOptions::new()
        .access_mode(DELETE)
        .share_mode(share)
        .open(path)?;
    verify()?;
    let info = FILE_DISPOSITION_INFO_EX { Flags: 0x1 | 0x2 };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfoEx,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    drop(file);
    directory.sync_all()
}

#[cfg(windows)]
pub fn posix_replace(source: &File, target: &[u16]) -> io::Result<bool> {
    posix_replace_with(target, |info, size| {
        rename_by_handle(source, FileRenameInfoEx, info, size)
    })
}

#[cfg(windows)]
fn rename_by_handle(
    source: &File,
    class: windows_sys::Win32::Storage::FileSystem::FILE_INFO_BY_HANDLE_CLASS,
    info: *const c_void,
    size: u32,
) -> io::Result<()> {
    if unsafe { SetFileInformationByHandle(source.as_raw_handle(), class, info, size) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) fn posix_replace_with(
    target: &[u16],
    rename: impl FnOnce(*const c_void, u32) -> io::Result<()>,
) -> io::Result<bool> {
    let name = target
        .strip_suffix(&[0])
        .filter(|name| !name.is_empty() && !name.contains(&0))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid rename target"))?;
    let name_bytes = std::mem::size_of_val(name);
    let size = std::mem::offset_of!(FILE_RENAME_INFO, FileName) + name_bytes + 2;
    let size_u32 = u32::try_from(size).map_err(|_| io::Error::other("rename name too long"))?;
    let mut buffer = vec![0u64; size.div_ceil(8)];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        (*info).Anonymous.Flags = RENAME_REPLACE_POSIX;
        (*info).RootDirectory = std::ptr::null_mut();
        (*info).FileNameLength = name_bytes as u32;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(),
            name.len(),
        );
    }
    match rename(info.cast(), size_u32) {
        Err(error) if matches!(error.raw_os_error(), Some(1 | 50 | 87)) => Ok(false),
        Ok(()) => Ok(true),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
#[derive(Debug)]
pub enum ReplaceError {
    Unrenamed(io::Error),
    Unflushed(io::Error),
}

#[cfg(windows)]
impl From<ReplaceError> for io::Error {
    fn from(error: ReplaceError) -> Self {
        match error {
            ReplaceError::Unrenamed(error) | ReplaceError::Unflushed(error) => error,
        }
    }
}

#[cfg(windows)]
impl std::fmt::Display for ReplaceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unrenamed(error) | Self::Unflushed(error) => {
                std::fmt::Display::fmt(error, formatter)
            }
        }
    }
}

#[cfg(windows)]
pub fn replace_file(source: &Path, destination: &Path) -> Result<(), ReplaceError> {
    replace_file_with(source, destination, posix_replace, || Ok(()))
}

#[cfg(windows)]
pub(crate) fn replace_file_with(
    source: &Path,
    destination: &Path,
    rename: impl FnOnce(&File, &[u16]) -> io::Result<bool>,
    after_rename: impl FnOnce() -> io::Result<()>,
) -> Result<(), ReplaceError> {
    let unrenamed = ReplaceError::Unrenamed;
    let destination = std::path::absolute(destination).map_err(unrenamed)?;
    let directory = publication_directory(&destination).map_err(unrenamed)?;
    let file = OpenOptions::new()
        .access_mode(DELETE | GENERIC_WRITE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(source)
        .map_err(unrenamed)?;
    if !rename(&file, &wide(&destination).map_err(unrenamed)?).map_err(unrenamed)? {
        drop(file);
        drop(directory);
        return classic_replace(source, &destination).map_err(unrenamed);
    }
    let unflushed = ReplaceError::Unflushed;
    after_rename().map_err(unflushed)?;
    file.sync_all().map_err(unflushed)?;
    directory.sync_all().map_err(unflushed)
}

#[cfg(windows)]
pub fn replace_held(source: &File, destination: &Path, held: File) -> Result<(), ReplaceError> {
    let unrenamed = ReplaceError::Unrenamed;
    let destination = std::path::absolute(destination).map_err(unrenamed)?;
    let directory = publication_directory(&destination).map_err(unrenamed)?;
    if !posix_replace(source, &wide(&destination).map_err(unrenamed)?).map_err(unrenamed)? {
        return Err(unrenamed(io::Error::new(
            io::ErrorKind::Unsupported,
            "this drive cannot replace a file while it is held",
        )));
    }
    drop(held);
    let unflushed = ReplaceError::Unflushed;
    source.sync_all().map_err(unflushed)?;
    directory.sync_all().map_err(unflushed)
}

#[cfg(windows)]
pub fn sync_file(destination: &Path) -> io::Result<()> {
    let destination = std::path::absolute(destination)?;
    let directory = publication_directory(&destination)?;
    let file = OpenOptions::new()
        .access_mode(GENERIC_WRITE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(&destination)?;
    file.sync_all()?;
    directory.sync_all()
}

#[cfg(windows)]
pub fn rename_new(source: &Path, target: &Path) -> io::Result<Option<io::Error>> {
    let (from, to) = (wide(source)?, wide(target)?);
    // SAFETY: both paths are NUL-terminated.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(None)
    }
}

#[cfg(target_os = "linux")]
pub fn rename_new(source: &Path, target: &Path) -> io::Result<Option<io::Error>> {
    rename_in_folders(source, target, libc::RENAME_NOREPLACE)
}

#[cfg(target_os = "linux")]
pub fn rename_replacing(source: &Path, target: &Path) -> io::Result<Option<io::Error>> {
    rename_in_folders(source, target, 0)
}

#[cfg(windows)]
pub fn rename_replacing(source: &Path, target: &Path) -> io::Result<Option<io::Error>> {
    classic_replace(source, target).map(|()| None)
}

#[cfg(target_os = "linux")]
pub fn replace_in_folder(path: &Path, stage: &std::ffi::OsStr, write: impl FnOnce(&std::fs::File) -> io::Result<()>) -> io::Result<Option<io::Error>> {
    use std::{ffi::CString, fs::File, os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt}};
    let text = |name: &std::ffi::OsStr| CString::new(name.as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"));
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("{} names no file", path.display())))?;
    let (name, stage) = (text(name)?, text(stage)?);
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let directory = File::open(folder)?;
    let at = directory.as_raw_fd();
    // SAFETY: `at` is a folder held open for this call and `stage` is NUL-terminated.
    let opened = unsafe { libc::openat(at, stage.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC, 0o666) };
    if opened < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a descriptor this call just opened, which nothing else owns.
    let file = unsafe { File::from_raw_fd(opened) };
    let written = write(&file).and_then(|()| file.sync_all());
    drop(file);
    // SAFETY: as the open above: the same folder and NUL-terminated names.
    let renamed = written.and_then(|()| match unsafe { libc::renameat(at, stage.as_ptr(), at, name.as_ptr()) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    });
    if let Err(error) = renamed {
        // SAFETY: as the open above; only the stage this call made is removed.
        unsafe { libc::unlinkat(at, stage.as_ptr(), 0) };
        return Err(error);
    }
    Ok(directory.sync_all().err())
}

#[cfg(target_os = "linux")]
fn rename_in_folders(source: &Path, target: &Path, flags: libc::c_uint) -> io::Result<Option<io::Error>> {
    use std::{ffi::CString, fs::File, os::{fd::AsRawFd, unix::ffi::OsStrExt}};
    let split = |path: &Path| -> io::Result<(std::path::PathBuf, CString)> {
        let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("{} names no file", path.display())))?;
        let name = CString::new(name.as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
        let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Ok((folder.to_owned(), name))
    };
    let ((from_folder, from), (to_folder, to)) = (split(source)?, split(target)?);
    let to_directory = File::open(&to_folder)?;
    let from_directory = if from_folder == to_folder { None } else { Some(File::open(&from_folder)?) };
    let from_fd = from_directory.as_ref().unwrap_or(&to_directory).as_raw_fd();
    // SAFETY: both descriptors are folders held open across the call, and both names are NUL-terminated.
    if unsafe { libc::renameat2(from_fd, from.as_ptr(), to_directory.as_raw_fd(), to.as_ptr(), flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let synced: Vec<io::Result<()>> = [Some(&to_directory), from_directory.as_ref()].into_iter().flatten().map(File::sync_all).collect();
    Ok(synced.into_iter().find_map(Result::err))
}

#[cfg(windows)]
fn publication_directory(destination: &Path) -> io::Result<File> {
    let parent = destination.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "missing publication directory")
    })?;
    OpenOptions::new()
        .access_mode(GENERIC_WRITE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(parent)
}

#[cfg(windows)]
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let path = std::path::absolute(path)?;
    let (prefix, skip) = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => (r"\\?\", 0),
            Prefix::UNC(..) => (r"\\?\UNC\", 2),
            _ => ("", 0),
        },
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing path prefix",
            ));
        }
    };
    let mut wide: Vec<u16> = prefix
        .encode_utf16()
        .chain(path.as_os_str().encode_wide().skip(skip))
        .collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains NUL",
        ));
    }
    wide.push(0);
    Ok(wide)
}

#[cfg(windows)]
fn classic_replace(source: &Path, destination: &Path) -> io::Result<()> {
    let source = wide(source)?;
    let destination = wide(destination)?;
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};

    #[test]
    fn win32_paths_are_absolute_and_verbatim_without_resolving_the_file() {
        for (input, expected) in [
            (
                r"C:\recordings\old\..\new.battleplan",
                r"\\?\C:\recordings\new.battleplan",
            ),
            (
                r"\\server\share\new.battleplan",
                r"\\?\UNC\server\share\new.battleplan",
            ),
            (
                r"\\?\C:\recordings\new.battleplan",
                r"\\?\C:\recordings\new.battleplan",
            ),
            (
                r"\\?\UNC\server\share\new.battleplan",
                r"\\?\UNC\server\share\new.battleplan",
            ),
        ] {
            assert_eq!(
                wide(Path::new(input)).unwrap(),
                expected.encode_utf16().chain([0]).collect::<Vec<_>>()
            );
        }
        let relative = Path::new("new.battleplan");
        assert_eq!(
            wide(relative).unwrap(),
            wide(&std::env::current_dir().unwrap().join(relative)).unwrap()
        );
        let invalid = OsString::from_wide(&[b'C' as u16, b':' as u16, b'\\' as u16, 0, 65]);
        assert_eq!(
            wide(Path::new(&invalid)).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_rename_reports_where_the_file_is_when_its_folder_cannot_be_synced() {
        let folder = std::env::temp_dir().join(format!("battleplan-rename-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("staged.tmp"), folder.join("published.battleplan"));
        std::fs::write(&from, b"recording").unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o300)).unwrap();
        let renamed = rename_new(&from, &to);
        let (moved, left) = (to.exists(), from.exists());
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(renamed.is_ok(), moved, "{renamed:?}");
        assert_eq!(renamed.is_err(), left, "{renamed:?}");
    }
}
