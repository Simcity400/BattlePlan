use crate::Error;
use std::{fs::File, io, path::Path, time::SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    Writer,
    Presence,
}

impl Lock {
    fn offset(self) -> u64 {
        match self {
            Self::Writer => 1 << 62,
            Self::Presence => (1 << 62) + 1,
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Lock;
    use std::{
        fs::{File, OpenOptions},
        io,
        os::windows::{fs::FileExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_LOCK_VIOLATION, HANDLE},
        Storage::FileSystem::{
            FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS, FILE_READ_ATTRIBUTES, FILE_STANDARD_INFO, FileIdInfo, FileStandardInfo,
            GetFileInformationByHandleEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
        },
        System::IO::OVERLAPPED,
    };

    pub(crate) fn try_lock(file: &File, lock: Lock, exclusive: bool) -> io::Result<bool> {
        let offset = lock.offset();
        let mut overlapped = OVERLAPPED::default();
        overlapped.Anonymous.Anonymous.Offset = offset as u32;
        overlapped.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
        let flags = LOCKFILE_FAIL_IMMEDIATELY | if exclusive { LOCKFILE_EXCLUSIVE_LOCK } else { 0 };
        let handle = file.as_raw_handle() as HANDLE;
        // SAFETY: `handle` is a live file handle borrowed from `file`, and `overlapped` outlives the call;
        // with LOCKFILE_FAIL_IMMEDIATELY on a synchronous handle the call completes before returning.
        let locked = unsafe { LockFileEx(handle, flags, 0, 1, 0, &raw mut overlapped) };
        if locked != 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) { Ok(false) } else { Err(error) }
    }

    pub(crate) fn write_all_at(file: &File, mut bytes: &[u8], mut offset: u64) -> io::Result<()> {
        while !bytes.is_empty() {
            let written = file.seek_write(bytes, offset)?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            bytes = &bytes[written..];
            offset += written as u64;
        }
        Ok(())
    }

    pub(crate) fn read_exact_at(file: &File, mut buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
        while !buffer.is_empty() {
            let read = file.seek_read(buffer, offset)?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buffer = &mut buffer[read..];
            offset += read as u64;
        }
        Ok(())
    }

    pub(crate) fn sync_directory(_: &Path) -> io::Result<()> {
        Ok(())
    }

    fn information<T: Default>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS) -> io::Result<T> {
        let mut info = T::default();
        // SAFETY: the handle is live for the borrow of `file`, and `info` is a `T` of the size passed that
        // outlives the call; every caller pairs `class` with the structure Windows fills for it.
        let found = unsafe {
            GetFileInformationByHandleEx(file.as_raw_handle() as HANDLE, class, (&raw mut info).cast(), size_of::<T>() as u32)
        };
        if found == 0 { Err(io::Error::last_os_error()) } else { Ok(info) }
    }

    pub(crate) fn identity(file: &File) -> io::Result<(u64, u128)> {
        let info: FILE_ID_INFO = information(file, FileIdInfo)?;
        Ok((info.VolumeSerialNumber, u128::from_le_bytes(info.FileId.Identifier)))
    }

    pub(crate) fn delete_pending(file: &File) -> io::Result<bool> {
        Ok(information::<FILE_STANDARD_INFO>(file, FileStandardInfo)?.DeletePending)
    }

    pub(crate) fn open_attributes(path: &Path) -> io::Result<File> {
        OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).open(path)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Lock;
    use std::{fs::File, io, os::fd::AsRawFd, os::unix::fs::FileExt, os::unix::fs::MetadataExt, path::Path};

    pub(crate) fn try_lock(file: &File, lock: Lock, exclusive: bool) -> io::Result<bool> {
        // SAFETY: `flock` is a plain C struct for which all-zero bytes are a valid value.
        let mut region: libc::flock = unsafe { std::mem::zeroed() };
        region.l_type = if exclusive { libc::F_WRLCK } else { libc::F_RDLCK } as libc::c_short;
        region.l_whence = libc::SEEK_SET as libc::c_short;
        region.l_start = lock.offset() as libc::off_t;
        region.l_len = 1;
        // SAFETY: the descriptor is live for the borrow of `file`, and `region` is a valid `flock`
        // that the kernel only reads for F_OFD_SETLK.
        let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &region) };
        if result == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EAGAIN | libc::EACCES) => Ok(false),
            _ => Err(error),
        }
    }

    pub(crate) fn write_all_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<()> {
        file.write_all_at(bytes, offset)
    }

    pub(crate) fn read_exact_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        file.read_exact_at(buffer, offset)
    }

    pub(crate) fn sync_directory(directory: &Path) -> io::Result<()> {
        File::open(directory)?.sync_all()
    }

    pub(crate) fn identity(file: &File) -> io::Result<(u64, u128)> {
        let metadata = file.metadata()?;
        Ok((metadata.dev(), u128::from(metadata.ino())))
    }

    pub(crate) fn delete_pending(_: &File) -> io::Result<bool> {
        Ok(false)
    }

    pub(crate) fn open_attributes(path: &Path) -> io::Result<File> {
        File::open(path)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("the timeline store supports Windows and Linux");

pub(crate) fn try_lock(file: &File, lock: Lock, exclusive: bool) -> io::Result<bool> {
    imp::try_lock(file, lock, exclusive)
}

pub(crate) fn write_all_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<()> {
    imp::write_all_at(file, bytes, offset)
}

pub(crate) fn read_exact_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    imp::read_exact_at(file, buffer, offset)
}

pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
    imp::sync_directory(path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new(".")))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stat {
    pub identity: (u64, u128),
    pub len: u64,
    pub modified: SystemTime,
}

pub(crate) fn stat(file: &File) -> io::Result<Stat> {
    let metadata = file.metadata()?;
    Ok(Stat { identity: identity(file)?, len: metadata.len(), modified: metadata.modified()? })
}

pub(crate) fn stat_path(path: &Path) -> io::Result<Stat> {
    stat(&imp::open_attributes(path)?)
}

#[cfg(test)]
thread_local! {
    pub(crate) static REUSED_IDENTITY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static PAUSE: std::cell::RefCell<Option<Box<dyn FnOnce(&Path)>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn pause(path: &Path) {
    if let Some(hook) = PAUSE.take() {
        hook(path);
    }
}

fn identity(file: &File) -> io::Result<(u64, u128)> {
    #[cfg(test)]
    if REUSED_IDENTITY.get() {
        return Ok((0, 0));
    }
    imp::identity(file)
}

pub(crate) fn named(path: &Path, file: &File) -> Result<bool, Error> {
    let named = match imp::open_attributes(path) {
        Ok(named) => named,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied && imp::delete_pending(file)? => return Err(Error::InUse),
        Err(error) => return Err(error.into()),
    };
    Ok(identity(&named)? == identity(file)?)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::testing::Dir;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{DELETE, FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle},
    };

    #[test]
    fn a_held_file_marked_for_deletion_is_contention_not_an_io_failure() {
        let dir = Dir::new("delete-pending");
        let path = dir.file("t.bptl");
        std::fs::write(&path, b"timeline").expect("write");
        let held = File::open(&path).expect("open");
        let deleter = std::fs::OpenOptions::new().access_mode(DELETE).open(&path).expect("open for deletion");
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: the handle is live for the borrow of `deleter`, and `info` is a valid FILE_DISPOSITION_INFO of the size passed.
        let marked = unsafe {
            SetFileInformationByHandle(
                deleter.as_raw_handle() as HANDLE,
                FileDispositionInfo,
                (&raw const info).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        assert_ne!(marked, 0, "{}", io::Error::last_os_error());
        drop(deleter);
        let result = named(&path, &held).map_err(Error::from);
        assert!(matches!(result, Err(Error::InUse)), "{result:?}");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;

    #[test]
    fn a_bare_file_name_syncs_the_current_directory() {
        sync_directory(Path::new("t.bptl")).expect("the current directory");
    }
}
