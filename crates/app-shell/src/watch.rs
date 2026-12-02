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

pub fn changes_listing(kind: &notify::EventKind) -> bool {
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    fn arrives(watcher: &super::Watcher, what: &str) {
        let bound = std::time::Duration::from_secs(120);
        if watcher.changes.recv_timeout(bound).is_err() {
            panic!("no change was reported for {what} within {bound:?}");
        }
    }

    #[test]
    fn reading_an_unchanged_linux_library_returns_to_idle() {
        use notify::event::{AccessKind, AccessMode, CreateKind, DataChange, MetadataKind, ModifyKind, RemoveKind, RenameMode};
        use notify::EventKind;
        let wakes = [
            EventKind::Any,
            EventKind::Create(CreateKind::File),
            EventKind::Create(CreateKind::Folder),
            EventKind::Remove(RemoveKind::File),
            EventKind::Remove(RemoveKind::Folder),
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
            EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            EventKind::Modify(ModifyKind::Any),
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
        ];
        let quiet = [
            EventKind::Access(AccessKind::Open(AccessMode::Any)),
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            EventKind::Access(AccessKind::Read),
            EventKind::Access(AccessKind::Any),
            EventKind::Access(AccessKind::Close(AccessMode::Read)),
            EventKind::Access(AccessKind::Close(AccessMode::Execute)),
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            EventKind::Modify(ModifyKind::Data(DataChange::Size)),
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)),
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::WriteTime)),
            EventKind::Other,
        ];
        assert!(wakes.iter().all(super::changes_listing), "each of these can change the listing");
        assert!(!quiet.iter().any(super::changes_listing), "reading the library never wakes it");
    }


    #[test]
    fn changing_folder_returns_while_the_old_watcher_is_stopping() {
        let folder = std::env::temp_dir().join(format!("battleplan-watch-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (dropped, done) = mpsc::channel();
        let watcher = super::watch(&folder, std::sync::Arc::new(|| {})).unwrap();
        std::thread::spawn(move || {
            drop(watcher);
            let _ = dropped.send(());
        });
        done.recv().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_new_file_in_the_watched_folder_is_reported() {
        let folder = std::env::temp_dir().join(format!("battleplan-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("nested")).unwrap();
        let watcher = super::watch(&folder, std::sync::Arc::new(|| {})).unwrap();
        std::fs::write(folder.join("nested").join("new.battleplan"), b"x").unwrap();
        arrives(&watcher, "a recording written into a watched subfolder");
        drop(watcher);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_recording_added_later_to_a_new_subfolder_refreshes_the_library() {
        let folder = std::env::temp_dir().join(format!("battleplan-watch-later-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let watcher = super::watch(&folder, std::sync::Arc::new(|| {})).unwrap();
        std::fs::create_dir_all(folder.join("later")).unwrap();
        arrives(&watcher, "the creation of the subfolder");
        std::fs::write(folder.join("marker"), b"x").unwrap();
        arrives(&watcher, "a marker written beside the subfolder after its creation was reported");
        while watcher.changes.try_recv().is_ok() {}
        std::fs::write(folder.join("later").join("new.battleplan"), b"x").unwrap();
        arrives(&watcher, "a recording written into the subfolder once it was watched");
        drop(watcher);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn dropping_an_already_ended_watcher_cannot_write_to_an_unrelated_file() {
        let folder = std::env::temp_dir().join(format!("battleplan-watch-ended-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("watched")).unwrap();
        let watcher = super::watch(&folder.join("watched"), std::sync::Arc::new(|| {})).unwrap();
        std::fs::remove_dir_all(folder.join("watched")).unwrap();
        let unrelated: Vec<std::path::PathBuf> = (0..8).map(|at| folder.join(format!("unrelated-{at}.txt"))).collect();
        let files: Vec<std::fs::File> = unrelated.iter().map(|path| std::fs::File::create(path).unwrap()).collect();
        drop(watcher);
        drop(files);
        for path in &unrelated {
            assert_eq!(std::fs::metadata(path).unwrap().len(), 0, "{} was written to", path.display());
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
