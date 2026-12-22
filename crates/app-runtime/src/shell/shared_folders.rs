use super::*;
use replay_settings::shared_folders::{Read, Stamp, Store};

const CHECK: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Clone, Debug, Default)]
pub(super) struct SharedKnown {
    pub user: Option<PathBuf>,
    pub recordings: Option<PathBuf>,
    pub detected_user: Option<PathBuf>,
    stamp: Stamp,
    checked: Option<std::time::Instant>,
    checking: Arc<std::sync::atomic::AtomicBool>,
    saving: usize,
    saves: u64,
}

pub struct Seen {
    saves: u64,
    stamp: Stamp,
    folders: Option<(Option<PathBuf>, PathBuf)>,
}

pub(super) type Save = Box<dyn FnOnce() -> Result<Stamp, String> + Send>;

struct Checking(Arc<std::sync::atomic::AtomicBool>);

impl Drop for Checking {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

impl SharedKnown {
    pub fn of(store: &Store, read: &Read) -> Self {
        Self { user: read.folders.user.clone(), recordings: Some(store.effective_recordings(&read.folders)), stamp: store.stamp(), ..Self::default() }
    }

    pub fn unread(store: &Store) -> Self {
        Self { recordings: Some(store.default_recordings.clone()), ..Self::default() }
    }

    pub fn folders(&self) -> app_state::settings::Folders {
        app_state::settings::Folders { game: None, user: self.user.clone(), recordings: self.recordings.clone() }
    }
}

impl Shell {
    pub(super) fn follow_shared_folders(&mut self) {
        let known = &mut self.shared_known;
        let now = std::time::Instant::now();
        if known.saving > 0
            || known.checked.is_some_and(|checked| now.saturating_duration_since(checked) < CHECK)
            || known.checking.swap(true, std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        known.checked = Some(now);
        let (store, saves, held, checking) = (self.folders.shared.clone(), known.saves, known.stamp, Checking(Arc::clone(&known.checking)));
        self.pool.run_quietly(move || {
            let _checking = checking;
            crate::pool::off_frame();
            let stamp = store.stamp();
            (stamp != held).then(|| {
                let folders = store.read().ok().map(|read| (read.folders.user.clone(), store.effective_recordings(&read.folders)));
                Done::SharedFolders(Box::new(Seen { saves, stamp, folders }))
            })
        });
    }

    pub(super) fn shared_folders_seen(&mut self, seen: Seen, queue: &mut VecDeque<AppEvent>) {
        let known = &mut self.shared_known;
        if known.saving > 0 || known.saves != seen.saves {
            return;
        }
        known.stamp = seen.stamp;
        let Some((user, recordings)) = seen.folders.map(|(user, recordings)| (user, Some(recordings))) else { return };
        if (&user, &recordings) == (&known.user, &known.recordings) {
            return;
        }
        (known.user, known.recordings) = (user, recordings);
        let mut shared = known.folders();
        if shared.user.is_none() {
            shared.user.clone_from(&known.detected_user);
        }
        queue.push_back(AppEvent::FoldersShared(shared));
    }

    pub(super) fn folders_to_share(&mut self, folders: &app_state::settings::Folders) -> Option<Save> {
        let known = &mut self.shared_known;
        let recordings = folders.recordings.clone().filter(|chosen| known.recordings.as_ref().is_none_or(|known| !replay_settings::recorder_settings::same_path(known, chosen)));
        let user = (folders.user != known.user && folders.user != known.detected_user).then(|| folders.user.clone());
        if recordings.is_none() && user.is_none() {
            return None;
        }
        if let Some(chosen) = &recordings {
            known.recordings = Some(chosen.clone());
        }
        if let Some(user) = &user {
            known.user.clone_from(user);
        }
        known.saving += 1;
        known.saves += 1;
        let store = self.folders.shared.clone();
        Some(Box::new(move || {
            crate::pool::off_frame();
            let written = store.change(|shared| {
                if let Some(chosen) = recordings {
                    shared.choose_recordings(chosen, &store.default_recordings)?;
                }
                if let Some(user) = user {
                    shared.user = user;
                }
                Ok(())
            });
            written.map(|_| store.stamp()).map_err(|error| error.to_string())
        }))
    }

    pub(super) fn folders_shared(&mut self, written: Result<Stamp, String>) {
        self.shared_known.saving -= 1;
        match written {
            Ok(stamp) => self.shared_known.stamp = stamp,
            Err(error) => self.post(About::Fact(SHARED_FOLDERS.into()), format!("Folders Not Shared: BattlePlan Recorder keeps its earlier folders until this saves. {error}"), Dismissal::ByUser),
        }
    }
}
