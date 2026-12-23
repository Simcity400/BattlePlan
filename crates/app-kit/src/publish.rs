pub const UNCONFIRMED_BY_SCRIPT: &str = "the script withheld the confirmation";

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use platform::network::{Identity, identity, over_network};

use crate::folder_answers::{ANSWERS_WITHIN, Answer, FolderAnswers, unanswered};

pub const RECORDING_DESTINATION: &str = "BattlePlan never writes over a recording, the game install or the Paradox user folder";

pub const DATA_INSIDE: &str = "BattlePlan keeps its data folder outside the game install, the Paradox user folder and the recordings folder";
pub const STOPPED: &str = "it was stopped before it was written";
pub const FAILED_WRITE: &str = "the write failed part way (injected by the script)";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Protection {
    pub open: Vec<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub recordings: Vec<PathBuf>,
    pub asked: Option<Box<Asked>>,
    pub answers: FolderAnswers,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub protection: Protection,
    pub roots: Vec<PathBuf>,
}

impl Protection {
    pub fn of(open: Vec<PathBuf>, saved: &app_state::settings::Folders, session: &app_state::settings::Folders) -> Self {
        let both = |pick: fn(&app_state::settings::Folders) -> &Option<PathBuf>| [pick(saved), pick(session)].into_iter().flatten().cloned().collect::<Vec<_>>();
        let mut folders = both(|folders| &folders.game);
        folders.extend(both(|folders| &folders.user));
        Self { open, folders, recordings: both(|folders| &folders.recordings), ..Self::default() }
    }

    pub fn asking(self, asked: Option<&app_state::settings::Folders>, session: &app_state::settings::Folders, roots: &[PathBuf]) -> Self {
        let asked = asked.map(|asked| Box::new(Asked { protection: Self::of(Vec::new(), asked, session), roots: roots.to_vec() }));
        Self { asked, ..self }
    }

    pub fn knowing(mut self, answers: &FolderAnswers) -> Self {
        self.answers = answers.clone();
        if let Some(asked) = &mut self.asked {
            asked.protection.answers = answers.clone();
        }
        self
    }

    pub fn guarded(&self) -> Vec<PathBuf> {
        let taken = self.asked.as_deref().filter(|asked| holding(&asked.roots, &asked.protection).is_none());
        self.folders.iter().chain(taken.into_iter().flat_map(|asked| &asked.protection.folders)).cloned().collect()
    }

    pub fn can_refresh_in(&self, folder: &Path) -> bool {
        std::fs::canonicalize(folder).is_ok_and(|resolved| !self.guards(&resolved))
    }

    fn known(&self, path: &Path) -> Option<Identity> {
        if !over_network(path) {
            return identity(path).ok().flatten();
        }
        match self.answers.answer(path) {
            Answer::Reached(found) => found,
            Answer::Waiting | Answer::HoldsOwnData(_) | Answer::Unreached => None,
        }
    }

    fn await_answers(&self, destination: &Path) -> Result<(), String> {
        let kept: Vec<PathBuf> = self.folders.iter().chain(&self.open).chain(self.asked.iter().flat_map(|asked| &asked.protection.folders)).filter(|kept| over_network(kept)).cloned().collect();
        if kept.is_empty() || self.answers.own(destination) {
            return Ok(());
        }
        if !over_network(destination) {
            self.answers.settle(ANSWERS_WITHIN, |folder| kept.iter().any(|kept| kept == folder));
            return Ok(());
        }
        match self.answers.unknown_among(&kept) {
            Some(kept) => Err(format!("{} BattlePlan never writes there, so {} was not written.", unanswered(&kept), destination.display())),
            None => Ok(()),
        }
    }

    fn guards(&self, path: &Path) -> bool {
        let guarded = self.guarded();
        guarded.iter().any(|folder| over_network(folder) && named_within(path, folder)) || inside_one(path, &guarded.iter().filter_map(|folder| self.known(folder)).collect::<Vec<_>>())
    }
}

#[derive(Default)]
pub struct Published {
    protection: RwLock<Protection>,
    failing: AtomicU32,
    unconfirming: AtomicU32,
}

pub type Shared = Arc<Published>;

impl Published {
    pub fn set(&self, protection: Protection) {
        let mut held = self.protection.write().unwrap_or_else(PoisonError::into_inner);
        if *held != protection {
            *held = protection;
        }
    }

    pub fn now(&self) -> Protection {
        self.protection.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn fail_next(&self, writes: u32) {
        self.failing.store(writes, Ordering::Relaxed);
    }

    fn failing(&self) -> bool {
        self.failing.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1)).is_ok()
    }

    pub fn unconfirm_next(&self, writes: u32) {
        self.unconfirming.store(writes, Ordering::Relaxed);
    }

    fn unconfirming(&self) -> bool {
        self.unconfirming.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1)).is_ok()
    }
}

pub fn nearest_existing(path: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(path).ok()?;
    absolute.ancestors().skip(1).find(|ancestor| ancestor.exists()).and_then(|ancestor| std::fs::canonicalize(ancestor).ok())
}

pub fn within(path: &Path, folders: &[PathBuf]) -> bool {
    inside_one(path, &folders.iter().filter_map(|folder| identity(folder).ok().flatten()).collect::<Vec<_>>())
}

fn inside_one(path: &Path, folders: &[Identity]) -> bool {
    !folders.is_empty() && path.ancestors().any(|ancestor| identity(ancestor).ok().flatten().is_some_and(|found| folders.contains(&found)))
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_owned()
    }
}

pub(crate) fn normalise(path: &Path) -> io::Result<PathBuf> {
    use std::path::Component;
    let absolute = strip_verbatim(&std::path::absolute(path)?);
    let mut out = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

fn component_eq(left: std::path::Component<'_>, right: std::path::Component<'_>) -> bool {
    if cfg!(windows) {
        left.as_os_str().to_string_lossy().to_lowercase() == right.as_os_str().to_string_lossy().to_lowercase()
    } else {
        left == right
    }
}

fn lexical_within(path: &Path, folder: &Path) -> bool {
    let mut path_parts = path.components();
    let mut any = false;
    for expected in folder.components() {
        any = true;
        let Some(actual) = path_parts.next() else { return false };
        if !component_eq(actual, expected) {
            return false;
        }
    }
    any
}

pub fn overlaps(left: &Path, right: &Path) -> bool {
    if normalise(left).ok().zip(normalise(right).ok()).is_some_and(|(a, b)| lexical_within(&a, &b) || lexical_within(&b, &a)) {
        return true;
    }
    let identity = |path: &Path, folder: &Path| {
        std::fs::canonicalize(path).ok().or_else(|| nearest_existing(path)).is_some_and(|found| within(&found, &[folder.to_owned()]))
    };
    identity(left, right) || identity(right, left)
}

pub fn is_recording_name(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("battleplan"))
}

pub const COORDINATION: &str = "BattlePlan never writes over its own lock files";

pub fn judge(protection: &Protection, destination: &Path) -> Result<(), String> {
    protection.await_answers(destination)?;
    judge_known(protection, destination)
}

fn judge_known(protection: &Protection, destination: &Path) -> Result<(), String> {
    let refused = || Err(format!("{RECORDING_DESTINATION}: {} was not written.", destination.display()));
    if destination.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lock")) {
        return Err(format!("{COORDINATION}: {} was not written.", destination.display()));
    }
    if is_recording_name(destination) {
        return refused();
    }
    if let Ok(Some(existing)) = identity(destination)
        && protection.open.iter().any(|open| protection.known(open) == Some(existing))
    {
        return refused();
    }
    match nearest_existing(destination) {
        Some(ancestor) if protection.guards(&ancestor) => refused(),
        Some(_) => Ok(()),
        None => Err(format!("{} names no folder that exists, so it was not written.", destination.display())),
    }
}

pub fn named_within(path: &Path, folder: &Path) -> bool {
    normalise(path).ok().zip(normalise(folder).ok()).is_some_and(|(path, folder)| lexical_within(&path, &folder))
}

pub struct Own {
    roots: Vec<(PathBuf, Vec<Identity>)>,
}

impl Own {
    pub fn of(roots: &[PathBuf]) -> Self {
        let above = |root: &PathBuf| {
            let resolved = std::fs::canonicalize(root).ok().or_else(|| nearest_existing(&root.join("_"))).unwrap_or_else(|| root.clone());
            resolved.ancestors().filter_map(|ancestor| identity(ancestor).ok().flatten()).collect()
        };
        Self { roots: roots.iter().map(|root| (root.clone(), above(root))).collect() }
    }

    pub fn named_inside(&self, folder: &Path) -> Option<String> {
        self.roots.iter().find(|(root, _)| named_within(root, folder)).map(|(root, _)| inside(root))
    }

    pub fn holding(&self, folder: Identity) -> Option<String> {
        self.roots.iter().find(|(_, above)| above.contains(&folder)).map(|(root, _)| inside(root))
    }

    pub fn inside(&self, folder: &Path) -> Option<String> {
        self.named_inside(folder).or_else(|| self.holding(identity(folder).ok().flatten()?))
    }
}

fn inside(root: &Path) -> String {
    format!("{DATA_INSIDE}: {} is inside one of them.", root.display())
}

pub fn holding(roots: &[PathBuf], protection: &Protection) -> Option<String> {
    let own = Own::of(roots);
    protection.folders.iter().chain(&protection.recordings).find_map(|folder| own.named_inside(folder).or_else(|| own.holding(protection.known(folder)?)).or_else(|| protection.answers.holding(folder)))
}

pub fn publish(published: &Published, destination: &Path, lock: Option<&Path>, stopped: &AtomicBool, write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> Result<Option<String>, String> {
    use replay_settings::exit::{EXIT, Receipt, What};
    judge(&published.now(), destination)?;
    let failing = published.failing();
    let stage = |receipt: &Receipt<'_>| {
        receipt.replace(destination, |out| {
            write(out)?;
            out.flush()?;
            if failing {
                return Err(io::Error::new(io::ErrorKind::StorageFull, FAILED_WRITE));
            }
            if stopped.load(Ordering::Acquire) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, STOPPED));
            }
            judge_known(&published.now(), destination).map_err(io::Error::other)
        })
    };
    let applied = match lock {
        Some(lock) => EXIT.under_lock(lock, What::Change, stage),
        None => EXIT.admit(What::Change).and_then(|receipt| stage(&receipt)),
    };
    let applied = applied.map_err(|error| chrome_controls::status::explained(&error))?;
    if published.unconfirming() {
        return Ok(replay_settings::exit::Applied::unconfirmed(&io::Error::other(UNCONFIRMED_BY_SCRIPT)).warning);
    }
    Ok(applied.warning)
}

pub fn never() -> AtomicBool {
    AtomicBool::new(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    Confirmed,
    CreateOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaPublished {
    pub path: PathBuf,
    pub warning: Option<String>,
}

pub struct MediaStage {
    destination: PathBuf,
    stage: PathBuf,
    held: bool,
}

impl MediaStage {
    pub fn create(published: &Published, destination: &Path) -> Result<Self, String> {
        judge(&published.now(), destination)?;
        let stage = replay_settings::exit::stage_path(destination).map_err(|error| format!("{} could not be prepared: {error}", destination.display()))?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stage)
            .map_err(|error| format!("{} could not be prepared beside {}: {error}", stage.display(), destination.display()))?;
        Ok(Self { destination: destination.to_owned(), stage, held: true })
    }

    pub fn path(&self) -> &Path {
        &self.stage
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }

    fn ready(&self, published: &Published, target: &Path, stopped: &AtomicBool, verify: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
        if stopped.load(Ordering::Acquire) {
            return Err(format!("{}: {STOPPED}.", target.display()));
        }
        verify(&self.stage)?;
        judge(&published.now(), target)?;
        if published.failing() {
            return Err(format!("{}: {FAILED_WRITE}.", target.display()));
        }
        std::fs::OpenOptions::new()
            .write(true)
            .open(&self.stage)
            .and_then(|file| file.sync_all())
            .map_err(|error| format!("{} could not be flushed: {error}", self.stage.display()))
    }

    pub fn publish(mut self, published: &Published, overwrite: Overwrite, stopped: &AtomicBool, verify: impl FnOnce(&Path) -> Result<(), String>) -> Result<MediaPublished, String> {
        use replay_settings::exit::{Applied, EXIT, What};
        let destination = self.destination.clone();
        self.ready(published, &destination, stopped, verify)?;
        let receipt = EXIT.admit(What::Export).map_err(|error| error.to_string())?;
        if stopped.load(Ordering::Acquire) {
            return Err(format!("{}: {STOPPED}.", destination.display()));
        }
        let warning = match overwrite {
            Overwrite::Confirmed => receipt.replace_staged(&self.stage, &destination).map_err(|error| format!("{} was not saved: {error}", destination.display()))?.warning,
            Overwrite::CreateOnly => match replay_settings::publication::rename_new(&self.stage, &destination) {
                Ok(unsynced) => unsynced.and_then(|error| Applied::unconfirmed(&error).warning),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists || matches!(error.raw_os_error(), Some(80 | 183)) => {
                    return Err(format!("{} already exists, so the export was not saved there.", destination.display()));
                }
                Err(error) => return Err(format!("{} was not saved: {error}", destination.display())),
            },
        };
        self.held = false;
        Ok(MediaPublished { path: destination, warning })
    }

    pub fn publish_partial(mut self, published: &Published, preferred: &Path, verify: impl FnOnce(&Path) -> Result<(), String>) -> Result<MediaPublished, String> {
        use replay_settings::exit::{EXIT, What};
        self.ready(published, preferred, &never(), verify)?;
        let receipt = EXIT.admit(What::Export).map_err(|error| error.to_string())?;
        let applied = receipt.publish_distinct(&self.stage, preferred).map_err(|error| format!("{} was not saved: {error}", preferred.display()))?;
        self.held = false;
        Ok(MediaPublished { path: applied.value, warning: applied.warning })
    }

    pub fn discard(self) {}
}

impl Drop for MediaStage {
    fn drop(&mut self) {
        if self.held {
            video_export::remove_stage(&self.stage);
        }
    }
}
