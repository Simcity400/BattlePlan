use std::collections::HashSet;
use std::{fmt, io};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
use std::time::Duration;

#[derive(Debug)]
struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("recording update cancelled")
    }
}

impl std::error::Error for Cancelled {}

pub fn is_cancelled(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Cancelled>())
}

pub fn check_cancelled(cancel: Option<&AtomicBool>) -> io::Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, Cancelled));
    }
    Ok(())
}

static ACTIVE: LazyLock<(Mutex<HashSet<String>>, Condvar)> = LazyLock::new(|| (Mutex::new(HashSet::new()), Condvar::new()));

fn fnv1a_128(bytes: &[u8]) -> u128 {
    const OFFSET: u128 = 0x6c62272e07bb0142_62b821756295c58d;
    const PRIME: u128 = 0x0000000001000000_000000000000013b;
    let mut hash = OFFSET;
    for &byte in bytes {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

fn key_of(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = canonical.to_string_lossy();
    let normalised = if cfg!(windows) { text.to_lowercase() } else { text.into_owned() };
    format!("{:032x}", fnv1a_128(normalised.as_bytes()))
}

pub struct Guard {
    key: String,
    #[cfg(windows)]
    os: windows::OsGuard,
    #[cfg(not(windows))]
    _os: std::fs::File,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.os.release();
        let (lock, cv) = &*ACTIVE;
        lock.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.key);
        cv.notify_all();
    }
}

pub fn is_active(path: &Path) -> bool {
    let key = key_of(path);
    let (lock, _) = &*ACTIVE;
    if lock.lock().unwrap_or_else(PoisonError::into_inner).contains(&key) {
        return true;
    }
    #[cfg(windows)]
    {
        windows::is_locked(&key)
    }
    #[cfg(not(windows))]
    {
        unix::is_locked(&key)
    }
}

pub struct Waiting(String);

impl Waiting {
    pub fn on(path: &Path) -> Self {
        Self(key_of(path))
    }

    pub fn is_somebody(&self) -> bool {
        #[cfg(windows)]
        {
            windows::is_wanted(&self.0)
        }
        #[cfg(not(windows))]
        {
            unix::is_wanted(&self.0)
        }
    }
}

pub fn acquire(path: &Path, cancel: Option<&AtomicBool>, on_waiting: impl Fn()) -> io::Result<Guard> {
    let key = key_of(path);
    let mut notified = false;
    let mut notify = || {
        if !notified {
            notified = true;
            on_waiting();
        }
    };

    let (lock, cv) = &*ACTIVE;
    loop {
        check_cancelled(cancel)?;
        let mut active = lock.lock().unwrap_or_else(PoisonError::into_inner);
        if active.insert(key.clone()) {
            drop(active);
            break;
        }
        notify();
        let _ = cv.wait_timeout(active, Duration::from_millis(50));
    }

    let release_local = || {
        let mut active = lock.lock().unwrap_or_else(PoisonError::into_inner);
        active.remove(&key);
        cv.notify_all();
    };

    #[cfg(windows)]
    let os = match windows::acquire(&key, cancel, &mut notify) {
        Ok(guard) => guard,
        Err(err) => {
            release_local();
            return Err(err);
        }
    };

    #[cfg(not(windows))]
    let _os = match unix::acquire(&key, cancel, &mut notify) {
        Ok(file) => file,
        Err(err) => {
            release_local();
            return Err(err);
        }
    };

    Ok(Guard {
        key,
        #[cfg(windows)]
        os,
        #[cfg(not(windows))]
        _os,
        _not_send: PhantomData,
    })
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::sync::atomic::AtomicBool;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, OpenMutexW, ReleaseMutex, WaitForSingleObject};

    use super::check_cancelled;

    pub(super) struct OsGuard {
        handle: HANDLE,
        released: bool,
    }

    impl OsGuard {
        pub(super) fn release(&mut self) {
            if !self.released && !self.handle.is_null() {
                self.released = true;
                // SAFETY: `self.handle` is a valid mutex handle owned and held by this thread.
                unsafe {
                    ReleaseMutex(self.handle);
                    CloseHandle(self.handle);
                }
            }
        }
    }

    impl Drop for OsGuard {
        fn drop(&mut self) {
            self.release();
        }
    }

    fn mutex_name(key: &str) -> Vec<u16> {
        format!("Local\\BattlePlan.Refresh.{key}").encode_utf16().chain([0]).collect()
    }

    struct Wanting(HANDLE);

    impl Wanting {
        fn say(key: &str) -> Self {
            let name = wanting_name(key);
            // SAFETY: `name` is a NUL-terminated UTF-16 string and no security attributes are given; a null handle is never used.
            Self(unsafe { CreateEventW(std::ptr::null(), 1, 1, name.as_ptr()) })
        }
    }

    impl Drop for Wanting {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle was made above and is closed once.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn wanting_name(key: &str) -> Vec<u16> {
        format!("Local\\BattlePlan.Refresh.{key}.Wanted").encode_utf16().chain([0]).collect()
    }

    pub(super) fn is_wanted(key: &str) -> bool {
        let name = wanting_name(key);
        // SAFETY: `name` is a NUL-terminated UTF-16 string; the returned handle is closed below when non-null.
        let handle = unsafe { OpenEventW(SYNCHRONIZE, 0, name.as_ptr()) };
        if handle.is_null() {
            return false;
        }
        // SAFETY: the handle was opened above and is closed once.
        unsafe { CloseHandle(handle) };
        true
    }

    pub(super) fn is_locked(key: &str) -> bool {
        let name = mutex_name(key);
        // SAFETY: `name` is a NUL-terminated UTF-16 string; the returned handle is closed below when non-null.
        let handle = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
        if handle.is_null() {
            return false;
        }
        // SAFETY: `handle` is a valid mutex handle opened with `SYNCHRONIZE`; zero-timeout wait only probes ownership.
        let wait = unsafe { WaitForSingleObject(handle, 0) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            // SAFETY: this thread acquired the mutex above and immediately releases and closes it.
            unsafe {
                ReleaseMutex(handle);
                CloseHandle(handle);
            }
            false
        } else {
            // SAFETY: `handle` is not owned by this thread and is closed here.
            unsafe { CloseHandle(handle) };
            wait == WAIT_TIMEOUT
        }
    }

    pub(super) fn acquire(key: &str, cancel: Option<&AtomicBool>, notify: &mut impl FnMut()) -> io::Result<OsGuard> {
        let name = mutex_name(key);
        // SAFETY: `name` is a NUL-terminated UTF-16 string; `bInitialOwner` is 0 so ownership is acquired via wait below.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` is a valid mutex handle created above.
        let first = unsafe { WaitForSingleObject(handle, 0) };
        if first == WAIT_OBJECT_0 || first == WAIT_ABANDONED {
            return Ok(OsGuard { handle, released: false });
        }
        notify();
        let _wanting = Wanting::say(key);
        loop {
            if let Err(err) = check_cancelled(cancel) {
                // SAFETY: this thread does not own the mutex and closes the handle before returning.
                unsafe { CloseHandle(handle) };
                return Err(err);
            }
            // SAFETY: `handle` is a valid mutex handle created above.
            let wait = unsafe { WaitForSingleObject(handle, 50) };
            if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
                return Ok(OsGuard { handle, released: false });
            }
            if wait != WAIT_TIMEOUT {
                let err = io::Error::last_os_error();
                // SAFETY: this thread does not own the mutex and closes the handle before returning.
                unsafe { CloseHandle(handle) };
                return Err(err);
            }
        }
    }
}

#[cfg(not(windows))]
mod unix {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use super::check_cancelled;

    fn lock_path(key: &str) -> PathBuf {
        std::env::temp_dir().join(format!("battleplan-refresh-{key}.lock"))
    }

    fn wanting_path(key: &str) -> PathBuf {
        std::env::temp_dir().join(format!("battleplan-refresh-{key}.wanted"))
    }

    fn held(path: &std::path::Path) -> bool {
        OpenOptions::new().read(true).write(true).open(path).is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    }

    pub(super) fn is_wanted(key: &str) -> bool {
        held(&wanting_path(key))
    }

    pub(super) fn is_locked(key: &str) -> bool {
        held(&lock_path(key))
    }

    pub(super) fn acquire(key: &str, cancel: Option<&AtomicBool>, notify: &mut impl FnMut()) -> io::Result<File> {
        let path = lock_path(key);
        let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path)?;
        let mut wanting = None;
        loop {
            check_cancelled(cancel)?;
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) => {
                    notify();
                    if wanting.is_none() {
                        let said = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(wanting_path(key))?;
                        wanting = said.try_lock_shared().is_ok().then_some(said);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(std::fs::TryLockError::Error(err)) => return Err(err),
            }
        }
    }
}
