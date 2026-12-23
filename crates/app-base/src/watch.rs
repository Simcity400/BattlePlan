use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use notify::Watcher as _;

use crate::pool::off_frame;

#[derive(Debug)]
enum Change {
    Moved(PathBuf),
    Written(PathBuf),
    Missed,
}

#[derive(Debug, Default)]
pub struct Changes {
    pub moved: BTreeSet<PathBuf>,
    pub written: BTreeSet<PathBuf>,
    pub missed: bool,
}

pub struct Watcher {
    pub folder: PathBuf,
    changes: Receiver<Change>,
    failure: Arc<Mutex<Option<String>>>,
    lost: Arc<std::sync::atomic::AtomicBool>,
    born: Option<std::time::SystemTime>,
    _inner: notify::RecommendedWatcher,
}

pub fn born(folder: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(folder).and_then(|meta| meta.created()).ok()
}

pub const ROOT_GONE: &str = "The recordings folder was removed, so it is no longer watched; it is watched again after the next listing that finds it";

const PAUSE: Duration = Duration::from_secs(2);

#[cfg(windows)]
fn being_written(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::{Foundation::ERROR_SHARING_VIOLATION, Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ}};
    let opened = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).open(path);
    opened.is_err_and(|error| error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32))
}

#[cfg(not(windows))]
fn being_written(_: &Path) -> bool {
    false
}

fn let_go(path: &Path) -> bool {
    let folder = path.parent().unwrap_or(path);
    replay_files::recording_files::NamesLock::while_free(folder, || !being_written(path)).unwrap_or(Some(true)).unwrap_or(false)
}

fn follow_writing(written: &Receiver<PathBuf>, paused: impl Fn(PathBuf)) {
    let mut last: BTreeMap<PathBuf, Instant> = BTreeMap::new();
    loop {
        match written.recv_timeout(if last.is_empty() { Duration::MAX } else { PAUSE }) {
            Ok(path) => {
                last.insert(path, Instant::now());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        last.retain(|path, at| {
            let goes_on = at.elapsed() < PAUSE || !let_go(path);
            if !goes_on {
                paused(path.clone());
            }
            goes_on
        });
    }
}

fn left_out(folder: &Path, path: &Path) -> bool {
    path.strip_prefix(folder).is_ok_and(|rest| rest.iter().any(|part| part.as_encoded_bytes().starts_with(b".")))
}

fn told(folder: &Path, mut event: notify::Event) -> Vec<Change> {
    use notify::event::{AccessKind, AccessMode, ModifyKind};
    if event.need_rescan() || event.paths.iter().any(|path| path == folder) && !matches!(event.kind, notify::EventKind::Modify(ModifyKind::Any | ModifyKind::Metadata(_)) | notify::EventKind::Access(_)) {
        return vec![Change::Missed];
    }
    event.paths.retain(|path| !left_out(folder, path));
    match event.kind {
        notify::EventKind::Create(_) | notify::EventKind::Remove(_) | notify::EventKind::Any | notify::EventKind::Modify(ModifyKind::Name(_)) => event.paths.into_iter().map(Change::Moved).collect(),
        notify::EventKind::Modify(ModifyKind::Any | ModifyKind::Other) | notify::EventKind::Access(AccessKind::Close(AccessMode::Write)) => {
            event.paths.into_iter().filter(|path| crate::publish::is_recording_name(path)).map(Change::Written).collect()
        }
        notify::EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_)) | notify::EventKind::Access(_) | notify::EventKind::Other => Vec::new(),
    }
}

impl Watcher {
    pub fn changes(&self) -> Changes {
        let mut out = Changes::default();
        for change in self.changes.try_iter() {
            match change {
                Change::Moved(path) => {
                    out.moved.insert(path);
                }
                Change::Written(path) => {
                    out.written.insert(path);
                }
                Change::Missed => out.missed = true,
            }
        }
        out
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    pub fn born(&self) -> Option<std::time::SystemTime> {
        self.born
    }

    pub fn lost(&self) -> bool {
        self.lost.load(std::sync::atomic::Ordering::Acquire)
    }
}

pub fn watch(folder: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Watcher, String> {
    off_frame();
    let (sent, changes) = mpsc::channel();
    let failure = Arc::new(Mutex::new(None));
    let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (wrote, written) = mpsc::channel();
    let (paused, woken) = (sent.clone(), Arc::clone(&wake));
    let follows = move || follow_writing(&written, |path| if paused.send(Change::Moved(path)).is_ok() { woken() });
    std::thread::Builder::new().name("battleplan library writing".into()).spawn(follows).map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    let (failed, gone, root) = (Arc::clone(&failure), Arc::clone(&lost), folder.to_owned());
    let mut inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let changed = match event {
            Err(error) => {
                *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("The recordings folder is no longer fully watched: {error}"));
                gone.store(true, std::sync::atomic::Ordering::Release);
                vec![Change::Missed]
            }
            Ok(event) => {
                if matches!(event.kind, notify::EventKind::Remove(_)) && event.paths.iter().any(|path| path == &root) || !root.exists() {
                    gone.store(true, std::sync::atomic::Ordering::Release);
                }
                told(&root, event)
            }
        };
        for change in &changed {
            if let Change::Written(path) = change {
                let _ = wrote.send(path.clone());
            }
        }
        if changed.into_iter().fold(false, |heard, change| sent.send(change).is_ok() || heard) {
            wake();
        }
    })
    .map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    inner.watch(folder, notify::RecursiveMode::Recursive).map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    Ok(Watcher { folder: folder.to_owned(), changes, failure, lost, born: born(folder), _inner: inner })
}
