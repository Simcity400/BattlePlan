use std::{fs::File, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    Writer,
    Presence,
}

pub(crate) type Identity = (u64, u64);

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
    use std::{fs::File, io, os::windows::fs::FileExt, os::windows::io::AsRawHandle, path::Path};
    use windows_sys::Win32::{
        Foundation::{ERROR_LOCK_VIOLATION, HANDLE},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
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

    pub(crate) fn identity(file: &File) -> io::Result<super::Identity> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is live for the borrow of `file`, and `info` outlives the call.
        let found = unsafe { GetFileInformationByHandle(file.as_raw_handle() as HANDLE, &raw mut info) };
        if found == 0 {
            return Err(io::Error::last_os_error());
        }
        let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        Ok((u64::from(info.dwVolumeSerialNumber), index))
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

    pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
        match path.parent() {
            Some(parent) => File::open(parent)?.sync_all(),
            None => Ok(()),
        }
    }

    pub(crate) fn identity(file: &File) -> io::Result<super::Identity> {
        let metadata = file.metadata()?;
        Ok((metadata.dev(), metadata.ino()))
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
    imp::sync_directory(path)
}

pub(crate) fn identity(file: &File) -> io::Result<Identity> {
    imp::identity(file)
}

pub(crate) fn named(path: &Path, file: &File) -> io::Result<bool> {
    let named = match File::open(path) {
        Ok(named) => named,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    Ok(imp::identity(&named)? == imp::identity(file)?)
}
