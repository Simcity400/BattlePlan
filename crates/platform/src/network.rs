use std::io;
use std::path::{Component, Path, Prefix};

pub type Identity = (u64, u64);

pub fn over_network(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
    match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => mapped_from_network(letter),
        Prefix::Verbatim(_) | Prefix::DeviceNS(_) => false,
    }
}

#[cfg(windows)]
fn mapped_from_network(letter: u8) -> bool {
    let name = [u16::from(letter), u16::from(b':'), 0];
    let mut device = [0u16; 1024];
    // SAFETY: the name is zero-terminated, the length passed is the buffer's own, and both outlive the call.
    let written = unsafe { windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW(name.as_ptr(), device.as_mut_ptr(), device.len() as u32) };
    let device = String::from_utf16_lossy(&device[..device.len().min(written as usize)]);
    device.contains(r"\;") || device.starts_with(r"\??\UNC\")
}

#[cfg(not(windows))]
fn mapped_from_network(_: u8) -> bool {
    false
}

pub fn identity(path: &Path) -> io::Result<Option<Identity>> {
    match opened(path) {
        Ok(identity) => Ok(Some(identity)),
        Err(error) if missing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn missing(error: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    error.raw_os_error().is_some_and(|code| [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].contains(&(code as u32)))
}

#[cfg(not(windows))]
fn missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

#[cfg(windows)]
fn opened(path: &Path) -> io::Result<Identity> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle};
    let file = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle belongs to the open file and the structure is this call's own, and both outlive it.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((u64::from(information.dwVolumeSerialNumber), u64::from(information.nFileIndexHigh) << 32 | u64::from(information.nFileIndexLow)))
}

#[cfg(not(windows))]
fn opened(path: &Path) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map(|found| (found.dev(), found.ino()))
}
