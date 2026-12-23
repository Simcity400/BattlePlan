use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};

use notify::Watcher as _;

use crate::pool::off_frame;

pub struct Watcher {
    pub folder: PathBuf,
    changes: Receiver<()>,
    failure: Arc<Mutex<Option<String>>>,
    lost: Arc<std::sync::atomic::AtomicBool>,
    born: Option<std::time::SystemTime>,
    _inner: notify::RecommendedWatcher,
}

pub fn born(folder: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(folder).and_then(|meta| meta.created()).ok()
}

pub const ROOT_GONE: &str = "The recordings folder was removed, so it is no longer watched; it is watched again after the next listing that finds it";

pub(crate) fn changes_listing(kind: &notify::EventKind) -> bool {
    use notify::event::{AccessKind, AccessMode, ModifyKind};
    match kind {
        notify::EventKind::Create(_) | notify::EventKind::Remove(_) | notify::EventKind::Any => true,
        notify::EventKind::Modify(ModifyKind::Name(_) | ModifyKind::Any | ModifyKind::Other) => true,
        notify::EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_)) => false,
        notify::EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        notify::EventKind::Access(_) | notify::EventKind::Other => false,
    }
}

impl Watcher {
    pub fn changed(&self) -> bool {
        self.changes.try_iter().count() > 0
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
        let wakes = match &event {
            Err(error) => {
                *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("The recordings folder is no longer fully watched: {error}"));
                gone.store(true, std::sync::atomic::Ordering::Release);
                true
            }
            Ok(event) => {
                if matches!(event.kind, notify::EventKind::Remove(_)) && event.paths.iter().any(|path| path == &root) || !root.exists() {
                    gone.store(true, std::sync::atomic::Ordering::Release);
                }
                changes_listing(&event.kind)
            }
        };
        if wakes && sent.send(()).is_ok() {
            wake();
        }
    })
    .map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    inner.watch(folder, notify::RecursiveMode::Recursive).map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    Ok(Watcher { folder: folder.to_owned(), changes, failure, lost, born: born(folder), _inner: inner })
}
