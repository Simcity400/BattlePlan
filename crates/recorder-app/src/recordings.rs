use crate::flags::{BackgroundPriority, FlagImage};
use recorder::controller::{self, Waiting, WaitingCampaign, WaitingName, WaitingNames};
use replay::campaign::recorded::{Recorded, is_cancelled};
use replay_settings::{
    recorder_settings::{self, RecorderSettings},
    shared_folders::{SharedFolders, Store},
};
use replay_files::recording_files;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Recording,
    Waiting,
    Recovered,
    Saving,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unsaved {
    pub session: String,
    pub campaign: String,
    pub recording: Option<String>,
    pub name: Option<String>,
    pub first_hour: Option<i32>,
    pub last_hour: Option<i32>,
    pub spool_bytes: Option<u64>,
    pub status: Status,
    pub flag: Option<FlagImage>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: String,
    pub first_hour: Option<i32>,
    pub last_hour: Option<i32>,
    pub bytes: u64,
    pub flag: Option<FlagImage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub whole: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recordings {
    pub unsaved: Vec<Unsaved>,
    pub saved: Vec<Saved>,
    pub unreadable: Option<Unreadable>,
}

pub struct Live<'a> {
    pub session: Option<&'a Path>,
    pub target: Option<&'a Path>,
    pub campaign: Option<&'a str>,
    pub hour: Option<i32>,
    pub set_aside: &'a [Waiting],
    pub names: &'a BTreeMap<String, String>,
}

type Span = Option<(i32, i32)>;

pub type Namer = dyn Fn(&[(PathBuf, String)]) -> Vec<WaitingName> + Send + Sync;

pub struct Library {
    cache: Mutex<Cache>,
    names: Arc<Mutex<Names>>,
    namer: Option<Arc<Namer>>,
    installation: Arc<dyn Fn() -> Result<(PathBuf, PathBuf), String> + Send + Sync>,
    clock: Arc<dyn Fn() -> Instant + Send + Sync>,
    store: Option<Store>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelves {
    pub settings: RecorderSettings,
    pub folders: SharedFolders,
    pub default: PathBuf,
    pub unread: Option<String>,
}

impl Shelves {
    pub fn root(&self) -> PathBuf {
        self.folders.effective_recordings(&self.default)
    }
}

impl Default for Library {
    fn default() -> Self {
        Self {
            cache: Mutex::default(),
            names: Arc::default(),
            namer: None,
            installation: Arc::new(WaitingNames::installation_key),
            clock: Arc::new(Instant::now),
            store: Store::process().ok(),
        }
    }
}

#[derive(Default)]
struct Cache {
    spans: HashMap<PathBuf, (u64, Option<SystemTime>, Span)>,
    sessions: HashMap<PathBuf, (Option<(SystemTime, u64)>, Vec<WaitingCampaign>)>,
    folders: HashMap<PathBuf, (Listing, recording_files::Found)>,
}

type Listing = Vec<(PathBuf, u64, SystemTime)>;

type Version = Option<(SystemTime, u64)>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct WaitingRevision {
    session: PathBuf,
    files: Vec<(PathBuf, Version)>,
}

fn waiting_revision(session: &Path) -> WaitingRevision {
    WaitingRevision {
        session: session.to_owned(),
        files: [
            "completed.json",
            "admitted.json",
            "bin/recorder.json",
            "bin/collector.json",
        ]
        .into_iter()
        .map(|path| {
            let path = session.join(path);
            let stamp = version(&path);
            (path, stamp)
        })
        .collect(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NameKey {
    recordings: Listing,
    unsaved: Option<Listing>,
    sessions: Vec<WaitingRevision>,
    chosen: bool,
    user_folder: Option<PathBuf>,
    installation: Result<(PathBuf, PathBuf), String>,
    settings: Version,
}

const NAME_RETRY: Duration = Duration::from_secs(30);
const NAME_RETRY_MAX: Duration = Duration::from_secs(600);

struct KnownName {
    key: NameKey,
    name: Option<String>,
    checked: Instant,
    retry: Option<Duration>,
}

impl KnownName {
    fn current(&self, key: &NameKey, now: Instant) -> bool {
        self.key == *key
            && self
                .retry
                .is_none_or(|delay| now.saturating_duration_since(self.checked) < delay)
    }

    fn new(key: NameKey, named: WaitingName, previous: Option<&Self>, now: Instant) -> Self {
        if let Some(previous) = previous
            && previous.current(&key, now)
            && previous.name == named.name
            && previous.retry.is_some() == named.retry
        {
            return Self {
                key,
                name: named.name,
                checked: previous.checked,
                retry: previous.retry,
            };
        }
        let retry = named.retry.then(|| {
            previous
                .filter(|known| known.key == key)
                .and_then(|known| known.retry)
                .map_or(NAME_RETRY, |delay| (delay * 2).min(NAME_RETRY_MAX))
        });
        Self {
            key,
            name: named.name,
            checked: now,
            retry,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct NameScope {
    user_folder: Option<PathBuf>,
    settings: Version,
}

#[derive(Clone, Copy)]
pub struct ViewToken(u64);

#[derive(Default)]
struct PanelVisit {
    visit: u64,
    open: bool,
}

#[derive(Default)]
struct Names {
    panels: HashMap<String, PanelVisit>,
    request: u64,
    scope: Option<NameScope>,
    generation: u64,
    content: Arc<Mutex<Option<WaitingNames>>>,
    known: HashMap<(PathBuf, String), KnownName>,
    waiting: Vec<(PathBuf, String)>,
    busy: bool,
}

impl Names {
    fn view(&mut self, scope: Option<NameScope>) {
        if self.scope != scope {
            self.scope = scope;
            self.generation += 1;
            self.content = Arc::default();
            self.known.clear();
            self.waiting.clear();
        }
    }
}

impl Cache {
    fn recordings(&mut self, folder: &Path) -> &(Listing, recording_files::Found) {
        let listing = recording_files::listing(folder).unwrap_or_default();
        let known = self.folders.entry(folder.to_path_buf()).or_default();
        if known.0 != listing {
            *known = (
                listing,
                recording_files::recordings(folder).unwrap_or_default(),
            );
        }
        known
    }

    fn continued(&mut self, folder: &Path, campaign: &str) -> Option<PathBuf> {
        match self
            .recordings(folder)
            .1
            .get(&campaign.as_bytes().to_ascii_lowercase())
            .map(Vec::as_slice)
        {
            Some([path]) => Some(path.clone()),
            _ => None,
        }
    }
}

fn settled(root: &Path) -> bool {
    if !root.is_dir() {
        return false;
    }
    let entries = match fs::read_dir(root.join("sessions")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
        Err(_) => return false,
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => {}
            Ok(_) => continue,
            Err(_) => return false,
        }
        let record = fs::read(entry.path().join("completed.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        let none_waiting = record
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .is_some_and(|record| match record.get("waiting") {
                None => true,
                Some(waiting) => waiting.as_array().is_some_and(Vec::is_empty),
            });
        if !none_waiting {
            return false;
        }
    }
    true
}

fn forget_settled(store: &Store, folders: &[PathBuf]) -> std::io::Result<()> {
    store
        .change(|shared| {
            for folder in folders {
                let root = folder.canonicalize().unwrap_or_else(|_| folder.clone());
                if settled(&root) {
                    shared.forget_recordings(folder);
                }
            }
            Ok(())
        })
        .map(|applied| drop(applied.logged("Earlier recordings folders")))
}

fn version(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

impl Library {
    pub fn register_panel(&self, panel: &str) {
        let mut names = self.names.lock().unwrap_or_else(|error| error.into_inner());
        names.panels.entry(panel.to_owned()).or_default();
    }

    pub fn view(&self, panel: &str, visit: u64, open: bool) -> Option<ViewToken> {
        let mut names = self.names.lock().unwrap_or_else(|error| error.into_inner());
        let previous = names.panels.get_mut(panel)?;
        if visit < previous.visit || (visit == previous.visit && !previous.open) {
            return None;
        }
        let newer = visit > previous.visit;
        *previous = PanelVisit { visit, open };
        if newer || !open {
            names.request += 1;
            names.view(None);
        }
        open.then_some(ViewToken(names.request))
    }

    pub fn close(&self, panel: &str) {
        let mut names = self.names.lock().unwrap_or_else(|error| error.into_inner());
        if names.panels.remove(panel).is_some() {
            names.request += 1;
            names.view(None);
        }
    }

    pub fn list_with_open(
        &self,
        shelves: &Shelves,
        view: Option<ViewToken>,
        live: &Live<'_>,
        flags: &BTreeMap<String, FlagImage>,
        changed: impl FnOnce() + Send + 'static,
        open: impl Fn(&Path) -> io::Result<Recorded>,
    ) -> Recordings {
        let settings = &shelves.settings;
        let root = shelves.root();
        let made_when_needed = recorder_settings::same_path(&root, &shelves.default);
        let root = root.canonicalize().unwrap_or(root);
        let flag = |campaign: &str| {
            flags
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(campaign))
                .map(|(_, flag)| flag.clone())
        };
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        let mut unsaved: Vec<(PathBuf, Vec<PathBuf>, Unsaved)> = Vec::new();
        let mut add = |target: &Path, session: &Path, row: Unsaved| match unsaved
            .iter_mut()
            .find(|(known, _, known_row)| known == target && known_row.campaign == row.campaign)
        {
            Some((_, sessions, known)) => {
                known.first_hour = match (known.first_hour, row.first_hour) {
                    (Some(known), Some(first)) => Some(known.min(first)),
                    (known, first) => known.or(first),
                };
                known.last_hour = known.last_hour.max(row.last_hour);
                if known.session != row.session {
                    known.spool_bytes = known.spool_bytes.zip(row.spool_bytes).map(|(a, b)| a + b);
                    sessions.push(session.to_owned());
                }
            }
            None => unsaved.push((target.to_owned(), vec![session.to_owned()], row)),
        };
        if let (Some(session), Some(target)) = (live.session, live.target) {
            if let Some(campaign) = live.campaign
                && !live
                    .set_aside
                    .iter()
                    .any(|waiting| waiting.campaign == campaign)
            {
                add(
                    target,
                    session,
                    Unsaved {
                        session: session.display().to_string(),
                        campaign: campaign.to_owned(),
                        recording: None,
                        name: None,
                        first_hour: None,
                        last_hour: live.hour,
                        spool_bytes: controller::unsaved_bytes(session, target, campaign),
                        status: Status::Recording,
                        flag: flag(campaign),
                    },
                );
            }
            for waiting in live.set_aside {
                add(
                    target,
                    session,
                    Unsaved {
                        session: session.display().to_string(),
                        campaign: waiting.campaign.clone(),
                        recording: None,
                        name: None,
                        first_hour: waiting.unsaved.first_hour,
                        last_hour: waiting.unsaved.last_hour,
                        spool_bytes: controller::unsaved_bytes(session, target, &waiting.campaign),
                        status: if waiting.saving {
                            Status::Saving
                        } else {
                            Status::Waiting
                        },
                        flag: flag(&waiting.campaign),
                    },
                );
            }
        }
        let roots: Vec<(PathBuf, PathBuf)> = shelves
            .folders
            .session_roots(&shelves.default)
            .into_iter()
            .map(|root| (root.canonicalize().unwrap_or_else(|_| root.clone()), root))
            .collect();
        let mut sessions: Vec<PathBuf> = roots
            .iter()
            .flat_map(|(root, _)| controller::session_folders(root))
            .collect();
        sessions.sort_by(|left, right| {
            right
                .file_name()
                .cmp(&left.file_name())
                .then_with(|| right.cmp(left))
        });
        cache
            .sessions
            .retain(|session, _| sessions.contains(session));
        for session in &sessions {
            if Some(session.as_path()) == live.session {
                continue;
            }
            let stamp = version(&session.join("completed.json"));
            let entry = cache
                .sessions
                .entry(session.clone())
                .or_insert_with(|| (None, Vec::new()));
            if entry.0 != stamp || stamp.is_none() {
                *entry = (stamp, controller::waiting_campaigns(session));
            }
            for waiting in entry.1.clone() {
                add(
                    &waiting.target,
                    session,
                    Unsaved {
                        session: session.display().to_string(),
                        campaign: waiting.campaign.clone(),
                        recording: None,
                        name: None,
                        first_hour: waiting.first_hour,
                        last_hour: waiting.last_hour,
                        spool_bytes: controller::unsaved_bytes(
                            session,
                            &waiting.target,
                            &waiting.campaign,
                        ),
                        status: if waiting.recovered { Status::Recovered } else { Status::Waiting },
                        flag: flag(&waiting.campaign),
                    },
                );
            }
        }
        let forgotten: Vec<PathBuf> = roots
            .iter()
            .skip(1)
            .filter(|(root, _)| {
                live.session.is_none_or(|live| !live.starts_with(root)) && settled(root)
            })
            .map(|(_, chosen)| chosen.clone())
            .collect();
        if !forgotten.is_empty()
            && let Some(store) = &self.store
            && let Err(error) = forget_settled(store, &forgotten)
        {
            eprintln!("Earlier recordings folders could not be forgotten: {error}");
        }
        let settings_stamp = version(&RecorderSettings::path());
        let installation = (self.installation)();
        let keys: Vec<Option<NameKey>> = unsaved
            .iter_mut()
            .map(|(target, sessions, row)| {
                row.recording = cache
                    .continued(target, &row.campaign)
                    .map(|path| path.display().to_string());
                if live.target == Some(target.as_path()) {
                    row.name = live.names.get(&row.campaign).cloned();
                    return None;
                }
                view.as_ref()?;
                sessions.sort();
                Some(NameKey {
                    recordings: cache.recordings(target).0.clone(),
                    unsaved: recording_files::listing(&replay_settings::publication::unsaved_folder(target))
                        .ok(),
                    sessions: sessions
                        .iter()
                        .map(|session| waiting_revision(session))
                        .collect(),
                    chosen: target
                        .canonicalize()
                        .is_ok_and(|folder| settings.name_chosen(&folder, row.campaign.as_bytes())),
                    user_folder: shelves.folders.user.clone(),
                    installation: installation.clone(),
                    settings: settings_stamp,
                })
            })
            .collect();
        let mut names = self.names.lock().unwrap_or_else(|error| error.into_inner());
        let view_open = view.is_some_and(|view| view.0 == names.request);
        if view_open {
            names.view(Some(NameScope {
                user_folder: shelves.folders.user.clone(),
                settings: settings_stamp,
            }));
        }
        let mut wanted = Vec::new();
        let mut refresh = false;
        let now = (self.clock)();
        for ((target, _, row), key) in unsaved.iter_mut().zip(keys) {
            let Some(key) = key.filter(|_| view_open) else {
                continue;
            };
            let id = (target.clone(), row.campaign.clone());
            match names.known.get(&id) {
                Some(known) if known.current(&key, now) => row.name = known.name.clone(),
                _ => refresh = true,
            }
            wanted.push((id, key, PathBuf::from(&row.session)));
        }
        if view_open {
            names.known.retain(|(target, campaign), _| {
                unsaved
                    .iter()
                    .any(|(known, _, row)| known == target && row.campaign == *campaign)
            });
        }
        let asked: Vec<_> = wanted
            .iter()
            .map(|((_, campaign), _, session)| (session.clone(), campaign.clone()))
            .collect();
        if view_open && (refresh || names.waiting != asked) && !names.busy {
            names.busy = true;
            let previous_waiting = std::mem::replace(&mut names.waiting, asked.clone());
            let (shared, namer) = (Arc::clone(&self.names), self.namer.clone());
            let clock = Arc::clone(&self.clock);
            let (content, generation) = (Arc::clone(&names.content), names.generation);
            let spawned = std::thread::Builder::new()
                .name("recording-names".into())
                .spawn(move || {
                    let named = match namer {
                        Some(namer) => namer(&asked),
                        None => {
                            let _priority = BackgroundPriority::enter();
                            let mut content = content
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            content
                                .get_or_insert_with(WaitingNames::installed)
                                .predictions(&asked)
                        }
                    };
                    let mut names = shared.lock().unwrap_or_else(|error| error.into_inner());
                    if names.generation == generation {
                        for ((id, key, _), name) in wanted.into_iter().zip(named) {
                            let known =
                                KnownName::new(key, name, names.known.get(&id), clock());
                            names.known.insert(id, known);
                        }
                    }
                    names.busy = false;
                    drop(names);
                    changed();
                });
            if let Err(error) = spawned {
                names.busy = false;
                names.waiting = previous_waiting;
                eprintln!("Waiting recordings' names could not be worked out: {error}");
            }
        }
        drop(names);
        let mut folders: BTreeSet<PathBuf> = unsaved
            .iter()
            .map(|(target, _, _)| target.clone())
            .collect();
        let unsaved = unsaved.into_iter().map(|(_, _, row)| row).collect();
        let mut saved = Vec::new();
        let (files, unreadable) = saved_files(&root, made_when_needed);
        for path in files {
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            let version = (metadata.len(), metadata.modified().ok());
            let span = match cache.spans.get(&path) {
                Some((bytes, time, span)) if (*bytes, *time) == version => *span,
                _ => match open(&path) {
                    Ok(recorded) => {
                        let span = recorded.hour_span();
                        let updated = fs::metadata(&path)
                            .ok()
                            .map_or(version, |m| (m.len(), m.modified().ok()));
                        cache.spans.insert(path.clone(), (updated.0, updated.1, span));
                        span
                    }
                    Err(error) if is_cancelled(&error) => None,
                    Err(_) => {
                        cache.spans.insert(path.clone(), (version.0, version.1, None));
                        None
                    }
                },
            };
            let campaign = path.parent().and_then(|folder| {
                folders.insert(folder.to_path_buf());
                cache
                    .recordings(folder)
                    .1
                    .iter()
                    .find(|(_, paths)| paths.contains(&path))
                    .map(|(campaign, _)| String::from_utf8_lossy(campaign).into_owned())
            });
            saved.push((
                version.1,
                Saved {
                    path: path.display().to_string(),
                    first_hour: span.map(|(first, _)| first),
                    last_hour: span.map(|(_, last)| last),
                    bytes: metadata.len(),
                    flag: campaign.as_deref().and_then(flag),
                },
            ));
        }
        let listed: Vec<_> = saved
            .iter()
            .map(|(_, saved)| PathBuf::from(&saved.path))
            .collect();
        cache.spans.retain(|path, _| listed.contains(path));
        cache.folders.retain(|folder, _| folders.contains(folder));
        saved.sort_by(|left, right| right.0.cmp(&left.0));
        Recordings {
            unsaved,
            saved: saved.into_iter().map(|(_, saved)| saved).collect(),
            unreadable,
        }
    }
}

fn hidden(entry: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    entry
        .metadata()
        .is_ok_and(|metadata| metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
}

fn recording_folder(entry: &fs::DirEntry) -> bool {
    let name = entry.file_name();
    name != "sessions" && !name.to_string_lossy().starts_with('.') && !hidden(entry)
}

fn recordings_in(folder: &Path, files: &mut Vec<PathBuf>) -> Option<std::io::Error> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return Some(error),
    };
    let mut failed = None;
    for entry in entries {
        match entry.and_then(|entry| Ok((entry.file_type()?, entry.path()))) {
            Ok((kind, path)) if kind.is_file() && recording_files::is_recording(&path) => files.push(path),
            Ok(_) => {}
            Err(error) => {
                failed.get_or_insert(error);
            }
        }
    }
    failed
}

pub(crate) fn saved_files(root: &Path, made_when_needed: bool) -> (Vec<PathBuf>, Option<Unreadable>) {
    let mut files = Vec::new();
    let failure = |whole: bool, folder: &Path, error: std::io::Error| Unreadable {
        whole,
        detail: format!("{}: {error}", folder.display()),
    };
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if made_when_needed && error.kind() == std::io::ErrorKind::NotFound => {
            return (files, None);
        }
        Err(error) => return (files, Some(failure(true, root, error))),
    };
    let mut unreadable = None;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                unreadable.get_or_insert_with(|| failure(false, root, error));
                continue;
            }
        };
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_file() && recording_files::is_recording(&path) => files.push(path),
            Ok(kind) if kind.is_dir() && recording_folder(&entry) => {
                if let Some(error) = recordings_in(&path, &mut files) {
                    unreadable.get_or_insert_with(|| failure(false, &path, error));
                }
            }
            Ok(_) => {}
            Err(error) => {
                unreadable.get_or_insert_with(|| failure(false, &path, error));
            }
        }
    }
    (files, unreadable)
}
