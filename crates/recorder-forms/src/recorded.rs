use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use recording_format::{RecordingFile, Revision};
use replay::campaign::file;
use replay::campaign::recorded::{Recorded, Threads, Which};
use replay_data::codec::invalid_static;

use crate::rebuild::{self, CacheBuildOptions, ProgressSink, RebuildOptions, RebuildReport, ShardReadySink, check_cancelled, is_cancelled};
use crate::{cache, local_cache};

const DAMAGED_SAVE: &str = "The recording has a damaged revision. Its saved analytics were left in place.";
const CHANGED_WHILE_UPDATING: &str = "The recording changed while its analytics were updating";

pub type CanWriteIn = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

#[derive(Clone, Default)]
pub struct OpenControl {
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<ProgressSink>,
    pub can_write_in: Option<CanWriteIn>,
    pub replaced_in_place: Option<Arc<AtomicBool>>,
    pub wanted_groups: Option<BTreeSet<String>>,
    pub priority_groups: BTreeSet<String>,
    pub on_shard_ready: Option<ShardReadySink>,
    pub cache_root: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Views {
    #[default]
    Current,
    Updating,
    Stale { stale_groups: usize, total_groups: usize },
    ThisSession,
    StillRecording,
    NotUpdated(String),
}

pub struct Viewed {
    pub recorded: Recorded,
    pub views: Views,
}

pub enum Refreshed {
    Updated { viewed: Box<Viewed>, replaced_in_place: bool },
    Kept(Views),
}

pub fn open_immediate(path: &Path, threads: Threads, cache_root: Option<&Path>) -> io::Result<Viewed> {
    open_saved(path, threads, None, cache_root)
}

pub fn open(path: &Path, threads: Threads, control: &OpenControl) -> io::Result<Viewed> {
    check_cancelled(control.cancel.as_deref())?;
    let views = match refresh_for_open(path, control)? {
        RefreshOutcome::Unchanged => None,
        RefreshOutcome::Kept(views) => Some(views),
    };
    open_saved(path, threads, views, control.cache_root.as_deref())
}

pub fn refresh(path: &Path, threads: Threads, control: &OpenControl, on_waiting: impl Fn(), opened: Option<&Recorded>) -> io::Result<Refreshed> {
    check_cancelled(control.cancel.as_deref())?;
    let _guard = refresh_lock::acquire(path, control.cancel.as_deref(), on_waiting)?;
    match refresh_locked(path, control, opened)? {
        RefreshOutcome::Unchanged => {
            let viewed = open_saved(path, threads, None, control.cache_root.as_deref())?;
            Ok(Refreshed::Updated { viewed: Box::new(viewed), replaced_in_place: false })
        }
        RefreshOutcome::Kept(views) => Ok(Refreshed::Kept(views)),
    }
}

pub fn attach_overlay_path_for_groups(recorded: &Recorded, path: &Path, groups: &[String]) -> Option<Viewed> {
    let primary = recorded.reader().primary_file()?;
    let overlay = local_cache::open_valid_overlay_for_groups(primary.recording_file(), path, groups)?;
    let updated = recorded.with_overlays(vec![overlay])?;
    let missing = local_cache::missing_groups(updated.reader());
    let views = if missing.is_empty() {
        Views::Current
    } else if updated.path().is_some_and(refresh_lock::is_active) {
        Views::Updating
    } else {
        Views::Stale { stale_groups: missing.len(), total_groups: cache::expected_groups().len() }
    };
    Some(Viewed { recorded: updated, views })
}

pub fn rebuild_forms_file(src_path: &Path, dst_path: &Path, options: &RebuildOptions) -> io::Result<RebuildReport> {
    let src = file::open_reading(src_path)?;
    if dst_path.try_exists()? && same_file::is_same_file(src_path, dst_path)? {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "A rebuild needs a different output file from its input recording"));
    }
    if src.damaged_roots() > 0 {
        return Err(invalid_static(DAMAGED_SAVE));
    }
    if file::saved_revision(&src)?.is_some_and(|saved| saved != src.revision()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "The recording has unsaved changes"));
    }
    let (tmp, report) = rebuild_temporary(&src, dst_path.parent().unwrap_or(Path::new(".")), options)?;
    if let Err(error) = std::fs::rename(&tmp, dst_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(report)
}

fn open_saved(path: &Path, threads: Threads, views: Option<Views>, cache_root: Option<&Path>) -> io::Result<Viewed> {
    let (recorded, newest) = Recorded::open_revision(path, Which::Saved, threads, |primary| match cache_root {
        Some(root) => local_cache::load_overlays_in(root, primary),
        None => local_cache::load_overlays(primary),
    })?;
    let views = views.unwrap_or_else(|| classify_views(path, &recorded, newest.revision, newest.damaged_roots));
    Ok(Viewed { recorded, views })
}

fn classify_views(path: &Path, recorded: &Recorded, newest: Revision, damaged_roots: usize) -> Views {
    let Some(file) = recorded.reader().file() else {
        return Views::Current;
    };
    if file.runs().is_empty() {
        return Views::Current;
    }
    let missing = local_cache::missing_groups(recorded.reader());
    if missing.is_empty() {
        return Views::Current;
    }
    if damaged_roots > 0 {
        return Views::NotUpdated(DAMAGED_SAVE.to_owned());
    }
    if !file.root().open.is_empty() || recorded.revision() != newest {
        return Views::StillRecording;
    }
    if refresh_lock::is_active(path) {
        return Views::Updating;
    }
    Views::Stale { stale_groups: missing.len(), total_groups: cache::expected_groups().len() }
}

fn refresh_path(folder: &Path) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    folder.join(format!(".battleplan.{}.{seq}.refresh.tmp", std::process::id()))
}

fn facts_for_rebuild(src: &RecordingFile, opened: Option<&Recorded>) -> io::Result<rebuild::Facts> {
    let name = recording_facts::SESSION_FACTS;
    let pack = if let Some(current) = opened.filter(|current| current.revision() == src.revision()) {
        current.reader().facts().slice(name)
    } else if let Some((format, read, offset, length)) = src.fact_extent(name)? {
        Some((format, recording::FactSlice::File { read, offset, length }))
    } else {
        src.fact(name)?.map(|(format, bytes)| (format, recording::FactSlice::Bytes(Arc::new(bytes))))
    };
    let sessions = file::read_records(src)?.0.sessions;
    let identity = sessions.first().map(|first| first.identity.with_sessions_loaded(sessions.iter().map(|session| &session.identity)));
    let withheld = identity.as_ref().and_then(|first| recording_facts::unverified(first, sessions.iter().map(|session| &session.identity)));
    Ok(recording_facts::facts_from_slice(pack, identity.as_ref(), withheld.as_deref()))
}

fn rebuild_temporary(src: &RecordingFile, folder: &Path, options: &RebuildOptions) -> io::Result<(PathBuf, RebuildReport)> {
    let facts = facts_for_rebuild(src, None)?;
    let mut opts = options.clone();
    if opts.resume_caller.is_none() {
        opts.resume_caller = recording_writer::caller_state(src)?;
    }
    loop {
        let path = refresh_path(folder);
        match rebuild::rebuild_to_path(src, &path, &facts, &opts) {
            Ok(report) => return Ok((path, report)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

struct RefreshSource {
    original: same_file::Handle,
    file: RecordingFile,
}

impl RefreshSource {
    fn open(path: &Path) -> io::Result<Self> {
        let read = file::reading(path)?;
        let original = same_file::Handle::from_file(read.try_clone()?)?;
        let file = RecordingFile::open(Arc::new(read))?;
        Ok(Self { original, file })
    }

    fn still_recording(&self, path: &Path) -> io::Result<bool> {
        if !self.file.root().open.is_empty() || file::saved_revision(&self.file)? != Some(self.file.revision()) {
            return Ok(true);
        }
        if std::fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
            return Ok(false);
        }
        match file::open_for_writing(File::options().read(true), path) {
            Ok(_) => Ok(false),
            Err(error) if error.kind() == io::ErrorKind::ResourceBusy => Ok(true),
            Err(_) => Ok(false),
        }
    }

    fn still_same(&self, path: &Path) -> bool {
        let Ok(read) = file::reading(path) else { return false };
        let Ok(now) = same_file::Handle::from_file(read) else { return false };
        let Ok(meta) = now.as_file().metadata() else { return false };
        now == self.original && meta.len() == self.file.revision().length && self.file.still_holds()
    }
}

enum RefreshOutcome {
    Unchanged,
    Kept(Views),
}

fn cache_options_from(control: &OpenControl, wanted_groups: BTreeSet<String>) -> CacheBuildOptions {
    CacheBuildOptions {
        wanted_groups,
        priority_groups: control.priority_groups.clone(),
        codec: None,
        cancel: control.cancel.clone(),
        progress: control.progress.clone(),
        on_shard_ready: control.on_shard_ready.clone(),
        cache_root: control.cache_root.clone(),
    }
}

fn refresh_for_open(path: &Path, control: &OpenControl) -> io::Result<RefreshOutcome> {
    check_cancelled(control.cancel.as_deref())?;
    let _guard = refresh_lock::acquire(path, control.cancel.as_deref(), || {})?;
    refresh_locked(path, control, None)
}

fn refresh_locked(path: &Path, control: &OpenControl, opened: Option<&Recorded>) -> io::Result<RefreshOutcome> {
    check_cancelled(control.cancel.as_deref())?;
    let source = match RefreshSource::open(path) {
        Ok(src) => src,
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    };
    let src = &source.file;
    if let Some(opened) = opened
        && src.revision() != opened.revision()
    {
        return Ok(RefreshOutcome::Kept(Views::NotUpdated(CHANGED_WHILE_UPDATING.to_owned())));
    }
    if src.runs().is_empty() {
        return Ok(RefreshOutcome::Unchanged);
    }
    let wanted = control.wanted_groups.clone().unwrap_or_else(cache::all_group_names);
    let already = match control.cache_root.as_deref() {
        Some(root) => local_cache::cached_groups_on_disk_in(root, src),
        None => local_cache::cached_groups_on_disk(src),
    };
    if wanted.is_subset(&already) {
        return Ok(RefreshOutcome::Unchanged);
    }
    if src.damaged_roots() > 0 {
        return Ok(RefreshOutcome::Kept(Views::NotUpdated(DAMAGED_SAVE.to_owned())));
    }
    match source.still_recording(path) {
        Ok(true) => return Ok(RefreshOutcome::Kept(Views::StillRecording)),
        Ok(false) => {}
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    }
    let facts = match facts_for_rebuild(src, opened) {
        Ok(facts) => facts,
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    };
    let options = cache_options_from(control, wanted);
    let result = rebuild::build_groups_to_cache(src, &facts, &options);
    recording_format::codec::release_encoder();
    engine_allocation::collect();
    match result {
        Ok(_) => {
            check_cancelled(control.cancel.as_deref())?;
            if !source.still_same(path) {
                return Ok(RefreshOutcome::Kept(Views::NotUpdated(CHANGED_WHILE_UPDATING.to_owned())));
            }
            Ok(RefreshOutcome::Unchanged)
        }
        Err(error) if is_cancelled(&error) => Err(error),
        Err(error) => Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    }
}

mod refresh_lock {
    use std::collections::HashSet;
    use std::io;
    use std::marker::PhantomData;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
    use std::time::Duration;

    use crate::rebuild::check_cancelled;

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

    pub(super) struct Guard {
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

    pub(super) fn is_active(path: &Path) -> bool {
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

    pub(super) fn acquire(path: &Path, cancel: Option<&AtomicBool>, on_waiting: impl Fn()) -> io::Result<Guard> {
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
        use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW, ReleaseMutex, WaitForSingleObject};

        use crate::rebuild::check_cancelled;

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

        use crate::rebuild::check_cancelled;

        fn lock_path(key: &str) -> PathBuf {
            std::env::temp_dir().join(format!("battleplan-refresh-{key}.lock"))
        }

        pub(super) fn is_locked(key: &str) -> bool {
            let path = lock_path(key);
            let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) else {
                return false;
            };
            matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
        }

        pub(super) fn acquire(key: &str, cancel: Option<&AtomicBool>, notify: &mut impl FnMut()) -> io::Result<File> {
            let path = lock_path(key);
            let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path)?;
            loop {
                check_cancelled(cancel)?;
                match file.try_lock() {
                    Ok(()) => return Ok(file),
                    Err(std::fs::TryLockError::WouldBlock) => {
                        notify();
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(std::fs::TryLockError::Error(err)) => return Err(err),
                }
            }
        }
    }
}
