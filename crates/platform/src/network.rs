use std::io;
use std::path::{Component, Path, Prefix};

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

pub fn reached(path: &Path) -> bool {
    std::fs::metadata(path).map_or_else(|error| missing(&error), |_| true)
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
