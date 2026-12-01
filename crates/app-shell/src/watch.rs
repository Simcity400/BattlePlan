use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};

use notify::Watcher as _;

use crate::pool::off_frame;

pub struct Watcher {
    pub folder: PathBuf,
    changes: Receiver<()>,
    failure: Arc<Mutex<Option<String>>>,
    _inner: notify::RecommendedWatcher,
}

impl Watcher {
    pub fn changed(&self) -> bool {
        self.changes.try_iter().count() > 0
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

pub fn watch(folder: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Watcher, String> {
    off_frame();
    let (sent, changes) = mpsc::channel();
    let failure = Arc::new(Mutex::new(None));
    let failed = Arc::clone(&failure);
    let mut inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Err(error) = event {
            *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("The recordings folder is no longer fully watched: {error}"));
        }
        if sent.send(()).is_ok() {
            wake();
        }
    })
    .map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    inner.watch(folder, notify::RecursiveMode::Recursive).map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    Ok(Watcher { folder: folder.to_owned(), changes, failure, _inner: inner })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;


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
        watcher.changes.recv().unwrap();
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
        watcher.changes.recv().unwrap();
        while watcher.changes.try_recv().is_ok() {}
        std::fs::write(folder.join("later").join("new.battleplan"), b"x").unwrap();
        watcher.changes.recv().unwrap();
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
