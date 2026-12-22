use std::{
    io,
    path::{Path, PathBuf},
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[cfg(windows)]
mod windows;

const PERMANENT: u64 = 1 << 63;

struct State {
    dirty: AtomicU64,
    named: Mutex<BTreeSet<PathBuf>>,
    unnamed: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    stopping: std::sync::atomic::AtomicBool,
}

impl State {
    fn changed(&self) {
        let _ = self
            .dirty
            .try_update(Ordering::Release, Ordering::Relaxed, |value| {
                Some(value.saturating_add(1))
            });
    }

    fn failed(&self) {
        self.dirty.fetch_or(PERMANENT, Ordering::Release);
    }

    #[cfg(windows)]
    fn told(&self, paths: impl IntoIterator<Item = PathBuf>) {
        self.named.lock().unwrap_or_else(|error| error.into_inner()).extend(paths);
        self.changed();
    }

    #[cfg(windows)]
    fn told_too_much(&self) {
        self.unnamed.store(true, Ordering::Release);
        self.changed();
    }
}

pub(super) struct Changes {
    state: Arc<State>,
    sweep: Mutex<()>,
    pub(super) validations: AtomicU64,
    #[cfg(windows)]
    owner: Mutex<Option<windows::Owner>>,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            state: Arc::new(State {
                dirty: AtomicU64::new(if cfg!(windows) { 1 } else { PERMANENT }),
                named: Mutex::default(),
                unnamed: std::sync::atomic::AtomicBool::new(false),
                #[cfg(windows)]
                stopping: std::sync::atomic::AtomicBool::new(false),
            }),
            sweep: Mutex::new(()),
            validations: AtomicU64::new(0),
            #[cfg(windows)]
            owner: Mutex::new(None),
        }
    }
}

impl Changes {
    pub(super) fn changed(&self) {
        self.state.changed();
    }

    pub(super) fn watch(&self, path: &Path, subtree: bool) {
        if self.failed() {
            return;
        }
        #[cfg(windows)]
        {
            let mut owner = self.owner.lock().unwrap_or_else(|error| error.into_inner());
            let result = (|| {
                if owner.is_none() {
                    *owner = Some(windows::Owner::new(Arc::clone(&self.state))?);
                }
                owner
                    .as_mut()
                    .expect("watch owner created")
                    .watch(path, subtree)
            })();
            if let Err(error) = result {
                self.unwatchable(path, &error);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (path, subtree);
            self.state.failed();
        }
    }

    pub(super) fn unwatchable(&self, path: &Path, error: &io::Error) {
        self.state.failed();
        eprintln!("Content change watch {}: {error}; validating witnesses on every admission", path.display());
    }

    pub(super) fn watch_root(&self, root: &Path, subtree: bool) {
        self.watch(root, subtree);
        if let Some(parent) = root.parent() {
            self.watch(parent, false);
        }
    }

    pub(super) fn watch_listing(&self, path: &Path) {
        let mut ancestor = path;
        loop {
            match ancestor.canonicalize() {
                Ok(root) => {
                    self.watch_root(&root, true);
                    return;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if let Some(parent) = ancestor.parent() {
                        ancestor = parent;
                        continue;
                    }
                }
                Err(_) => {}
            }
            self.watch_root(ancestor, true);
            return;
        }
    }

    pub(super) fn validate(
        &self,
        force: bool,
        work: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        if !force && self.state.dirty.load(Ordering::Acquire) == 0 {
            return Ok(());
        }
        let _sweep = self.sweep.lock().unwrap_or_else(|error| error.into_inner());
        let ticket = self.state.dirty.load(Ordering::Acquire);
        if !force && ticket == 0 {
            return Ok(());
        }
        self.validations.fetch_add(1, Ordering::Relaxed);
        work()?;
        if ticket & PERMANENT == 0 {
            let _ =
                self.state
                    .dirty
                    .compare_exchange(ticket, 0, Ordering::AcqRel, Ordering::Acquire);
        }
        Ok(())
    }

    pub(super) fn named(&self) -> BTreeSet<PathBuf> {
        self.state.named.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    pub(super) fn has_unnamed(&self) -> bool {
        self.state.unnamed.load(Ordering::Acquire)
    }

    pub(super) fn seen(&self) -> u64 {
        self.state.dirty.load(Ordering::Acquire)
    }

    pub(super) fn may_have_changed_since(&self, seen: u64) -> bool {
        let now = self.seen();
        now & PERMANENT != 0 || (now != 0 && now != seen)
    }

    pub(super) fn failed(&self) -> bool {
        self.state.dirty.load(Ordering::Acquire) & PERMANENT != 0
    }
}
