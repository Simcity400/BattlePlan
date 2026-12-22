use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};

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

fn told(folder: &Path, event: notify::Event) -> Vec<Change> {
    use notify::event::{AccessKind, AccessMode, ModifyKind};
    if event.need_rescan() || event.paths.iter().any(|path| path == folder) && !matches!(event.kind, notify::EventKind::Modify(ModifyKind::Any | ModifyKind::Metadata(_)) | notify::EventKind::Access(_)) {
        return vec![Change::Missed];
    }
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
        if changed.into_iter().fold(false, |heard, change| sent.send(change).is_ok() || heard) {
            wake();
        }
    })
    .map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    inner.watch(folder, notify::RecursiveMode::Recursive).map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    Ok(Watcher { folder: folder.to_owned(), changes, failure, lost, born: born(folder), _inner: inner })
}
