use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::machine::{Event, Ignored, Machine, Mint, Outcome, Token};
use crate::session::RecordingId;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: RecordingId,
    pub path: PathBuf,
    pub name: String,
    #[serde(default)]
    pub unread: Option<String>,
}

pub type Stamp = (u64, u128);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub entry: Entry,
    pub stamp: Option<Stamp>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    entries: Vec<Entry>,
    unread: Vec<Entry>,
    labels: Vec<String>,
    sought: Vec<String>,
    places: HashMap<PathBuf, usize>,
}

impl std::ops::Deref for Shelf {
    type Target = [Entry];

    fn deref(&self) -> &[Entry] {
        &self.entries
    }
}

impl Shelf {
    pub fn new(mut entries: Vec<Entry>, folder: &Path) -> Self {
        entries.sort_by_cached_key(|entry| entry.path.to_string_lossy().to_lowercase());
        let (entries, unread): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|entry| entry.unread.is_none());
        let labels = labels(&entries, folder);
        let lowered = |text: Option<&std::ffi::OsStr>| text.map(|text| text.to_string_lossy().to_lowercase()).unwrap_or_default();
        let sought = entries
            .iter()
            .zip(&labels)
            .map(|(entry, label)| [label.to_lowercase(), lowered(entry.path.file_name()), lowered(entry.path.parent().and_then(Path::file_name))].join("\n"))
            .collect();
        let places = entries.iter().enumerate().map(|(at, entry)| (entry.path.clone(), at)).collect();
        Self { entries, unread, labels, sought, places }
    }

    pub fn unread(&self) -> &[Entry] {
        &self.unread
    }

    pub fn knows(&self, path: &Path) -> bool {
        self.holding(path).is_some_and(|entry| !entry.id.0.is_empty())
    }

    pub fn label(&self, at: usize) -> &str {
        self.labels.get(at).map_or("", String::as_str)
    }

    pub fn place(&self, path: &Path) -> Option<usize> {
        self.places.get(path).copied()
    }

    pub fn holding(&self, path: &Path) -> Option<&Entry> {
        self.place(path).and_then(|at| self.entries.get(at))
    }

    pub fn pinned(&self, notes: &crate::session::CampaignNotes) -> Vec<usize> {
        let mut places: Vec<usize> = notes
            .campaigns
            .iter()
            .flat_map(|(id, notes)| notes.pins.iter().map(move |path| (id, path)))
            .filter_map(|(id, path)| self.place(path).filter(|at| self.entries[*at].id == *id))
            .collect();
        places.sort_unstable();
        places
    }
}

fn labels(entries: &[Entry], folder: &Path) -> Vec<String> {
    let lowered: Vec<String> = entries.iter().map(|entry| entry.name.to_lowercase()).collect();
    let mut names: HashMap<&str, usize> = HashMap::with_capacity(entries.len());
    for name in &lowered {
        *names.entry(name.as_str()).or_default() += 1;
    }
    entries
        .iter()
        .zip(&lowered)
        .map(|(entry, lowered)| {
            if names.get(lowered.as_str()).is_none_or(|twins| *twins <= 1) {
                return entry.name.clone();
            }
            let parent = entry.path.parent();
            let within = parent.and_then(|parent| parent.strip_prefix(folder).ok()).filter(|within| !within.as_os_str().is_empty());
            match within.or_else(|| parent.and_then(Path::file_name).map(Path::new)) {
                Some(place) => format!("{} · {}", entry.name, place.display()),
                None => entry.path.display().to_string(),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Done,
    Again,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    NoFolder,
    Reading { folder: PathBuf, entries: Arc<Shelf>, token: Token, then: Then },
    Listed { folder: PathBuf, entries: Arc<Shelf> },
    Failed { folder: PathBuf, entries: Arc<Shelf>, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    state: Listing,
    looking: Option<Token>,
    moved: BTreeMap<PathBuf, Option<Read>>,
    reading: BTreeSet<PathBuf>,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibraryEvent {
    #[serde(skip)]
    SetFolder(PathBuf),
    #[serde(skip)]
    Clear,
    Refresh,
    Retry,
    #[serde(skip)]
    Moved(BTreeSet<PathBuf>),
    #[serde(skip)]
    Read { folder: PathBuf, read: Vec<Read> },
    #[serde(skip)]
    Reading { token: Token, shelf: Arc<Shelf> },
    #[serde(skip)]
    Listed { token: Token, shelf: Arc<Shelf>, reading: BTreeSet<PathBuf> },
    #[serde(skip)]
    Looked { token: Token, shelf: Arc<Shelf>, reading: BTreeSet<PathBuf> },
    NotListed { token: Token, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryEffect {
    List { token: Token, folder: PathBuf, remembered: bool, elsewhere: BTreeSet<PathBuf> },
    Look { token: Token, folder: PathBuf, shelf: Arc<Shelf>, moved: BTreeMap<PathBuf, Option<Read>> },
}

impl Event for LibraryEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            LibraryEvent::Reading { token, .. } | LibraryEvent::Listed { token, .. } | LibraryEvent::Looked { token, .. } | LibraryEvent::NotListed { token, .. } => Some(*token),
            _ => None,
        }
    }
}

pub const UNREAD: &str = "Couldn’t read the recordings folder.";

impl Default for Library {
    fn default() -> Self {
        Library { state: Listing::NoFolder, looking: None, moved: BTreeMap::new(), reading: BTreeSet::new(), mint: Mint::default() }
    }
}

impl Library {
    pub fn state(&self) -> &Listing {
        &self.state
    }

    pub fn shelf(&self) -> Option<&Arc<Shelf>> {
        match &self.state {
            Listing::NoFolder => None,
            Listing::Reading { entries, .. } | Listing::Listed { entries, .. } | Listing::Failed { entries, .. } => Some(entries),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        self.shelf().map_or(&[], |shelf| shelf)
    }

    pub fn unread(&self) -> &[Entry] {
        self.shelf().map_or(&[], |shelf| shelf.unread())
    }

    pub fn read_once(&self) -> bool {
        !matches!(&self.state, Listing::Reading { entries, .. } if entries.is_empty())
    }

    pub fn folder(&self) -> Option<&PathBuf> {
        match &self.state {
            Listing::NoFolder => None,
            Listing::Reading { folder, .. } | Listing::Listed { folder, .. } | Listing::Failed { folder, .. } => Some(folder),
        }
    }

    fn read(&mut self, folder: PathBuf, entries: Arc<Shelf>) -> Outcome<LibraryEffect> {
        let token = self.mint.next();
        let remembered = entries.is_empty();
        if self.folder() != Some(&folder) {
            self.reading.clear();
        }
        self.looking = None;
        self.moved.clear();
        self.state = Listing::Reading { folder: folder.clone(), entries, token, then: Then::Done };
        Outcome::one(LibraryEffect::List { token, folder, remembered, elsewhere: self.reading.clone() })
    }

    fn look(&mut self) -> Outcome<LibraryEffect> {
        if self.moved.is_empty() || self.looking.is_some() {
            return Outcome::none();
        }
        let Listing::Listed { folder, entries } = &self.state else { return Outcome::none() };
        let (folder, shelf) = (folder.clone(), Arc::clone(entries));
        let token = self.mint.next();
        self.looking = Some(token);
        Outcome::one(LibraryEffect::Look { token, folder, shelf, moved: std::mem::take(&mut self.moved) })
    }

    fn reread(&mut self) -> Outcome<LibraryEffect> {
        let (folder, entries) = (self.folder().cloned(), self.shelf().cloned().unwrap_or_default());
        match folder {
            Some(folder) => self.read(folder, entries),
            None => Outcome::Ignored(Ignored::NotNow),
        }
    }
}

impl Machine for Library {
    type Event = LibraryEvent;
    type Effect = LibraryEffect;

    fn step(&mut self, event: LibraryEvent) -> Outcome<LibraryEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&mut self.state, event) {
            (Listing::Reading { folder, then, .. }, LibraryEvent::SetFolder(chosen)) if *folder == chosen => match then {
                Then::Again => Outcome::Ignored(Ignored::Unchanged),
                Then::Done => {
                    *then = Then::Again;
                    Outcome::none()
                }
            },
            (_, LibraryEvent::SetFolder(chosen)) => {
                let entries = if self.folder() == Some(&chosen) {
                    self.shelf().cloned().unwrap_or_default()
                } else {
                    Arc::default()
                };
                self.read(chosen, entries)
            }
            (Listing::Reading { then, .. }, LibraryEvent::Refresh) => match then {
                Then::Again => Outcome::Ignored(Ignored::Unchanged),
                Then::Done => {
                    *then = Then::Again;
                    Outcome::none()
                }
            },
            (Listing::NoFolder, LibraryEvent::Refresh | LibraryEvent::Clear) => Outcome::Ignored(Ignored::NotNow),
            (_, LibraryEvent::Clear) => {
                (self.state, self.looking) = (Listing::NoFolder, None);
                self.moved.clear();
                Outcome::none()
            }
            (Listing::NoFolder, LibraryEvent::Moved(_)) => Outcome::Ignored(Ignored::NotNow),
            (Listing::Failed { .. }, LibraryEvent::Moved(_)) => self.reread(),
            (_, LibraryEvent::Moved(moved)) => {
                self.moved.extend(moved.into_iter().map(|path| (path, None)));
                self.look()
            }
            (_, LibraryEvent::Read { folder, read }) => {
                if self.folder() != Some(&folder) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                for read in read {
                    self.reading.remove(&read.entry.path);
                    self.moved.entry(read.entry.path.clone()).or_insert(Some(read));
                }
                self.look()
            }
            (Listing::Listed { entries, .. }, LibraryEvent::Looked { shelf, reading, .. }) => {
                *entries = shelf;
                self.looking = None;
                self.reading.extend(reading);
                self.look()
            }
            (Listing::Reading { entries, .. }, LibraryEvent::Reading { shelf, .. }) => {
                *entries = shelf;
                Outcome::none()
            }
            (_, LibraryEvent::Refresh) => self.reread(),
            (Listing::Failed { .. }, LibraryEvent::Retry) => self.reread(),
            (Listing::Reading { folder, then, .. }, LibraryEvent::Listed { shelf, reading, .. }) => {
                let (folder, then) = (folder.clone(), *then);
                self.reading = reading.into_iter().filter(|path| !matches!(self.moved.get(path), Some(Some(_)))).collect();
                match then {
                    Then::Again => self.read(folder, shelf),
                    Then::Done => {
                        self.state = Listing::Listed { folder, entries: shelf };
                        self.look()
                    }
                }
            }
            (Listing::Reading { folder, entries, then, .. }, LibraryEvent::NotListed { why, .. }) => {
                let (folder, entries, then) = (folder.clone(), std::mem::take(entries), *then);
                match then {
                    Then::Again => self.read(folder, entries),
                    Then::Done => {
                        self.state = Listing::Failed { folder, entries, why };
                        Outcome::none()
                    }
                }
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            Listing::NoFolder => "no-folder",
            Listing::Reading { .. } => "reading",
            Listing::Listed { .. } => "listed",
            Listing::Failed { .. } => "failed",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Listing::Reading { token, .. } => vec![*token],
            _ => self.looking.into_iter().collect(),
        }
    }
}

pub type Flags = std::collections::BTreeMap<RecordingId, String>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    Rename { recording: RecordingId, path: PathBuf, name: String },
    Flag { recording: RecordingId, tag: Option<String> },
}

impl Job {
    pub fn named(&self) -> &'static str {
        match self {
            Job::Rename { .. } => "recording rename",
            Job::Flag { .. } => "campaign flag",
        }
    }

    pub fn failed(&self) -> &'static str {
        match self {
            Job::Rename { .. } => "Recording Not Renamed",
            Job::Flag { .. } => "Campaign Flag Not Changed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    pub warning: Option<String>,
    pub flags: Option<Flags>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    Idle,
    Running { job: Job, token: Token },
    Failed { job: Job, why: String },
    Warned { why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edits {
    task: Task,
    flags: Flags,
    written: bool,
    renamed: Option<PathBuf>,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditsEvent {
    Do(Job),
    Done { token: Token, result: Result<Finished, String> },
    Retry,
    Dismiss,
    #[serde(skip)]
    Loaded(Flags),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditsEffect {
    Run { token: Token, job: Job },
}

impl Event for EditsEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            EditsEvent::Done { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Default for Edits {
    fn default() -> Self {
        Edits { task: Task::Idle, flags: Flags::new(), written: false, renamed: None, mint: Mint::default() }
    }
}

impl Edits {
    pub fn task(&self) -> &Task {
        &self.task
    }

    pub fn flag(&self, recording: &RecordingId) -> Option<&str> {
        self.flags.get(recording).map(String::as_str)
    }

    pub fn renamed(&self) -> Option<&PathBuf> {
        self.renamed.as_ref()
    }

    pub fn busy(&self) -> bool {
        matches!(self.task, Task::Running { .. })
    }

    fn run(&mut self, job: Job) -> Outcome<EditsEffect> {
        let token = self.mint.next();
        self.task = Task::Running { job: job.clone(), token };
        self.renamed = None;
        Outcome::one(EditsEffect::Run { token, job })
    }
}

impl Machine for Edits {
    type Event = EditsEvent;
    type Effect = EditsEffect;

    fn step(&mut self, event: EditsEvent) -> Outcome<EditsEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&self.task, event) {
            (Task::Running { .. }, EditsEvent::Do(_)) => Outcome::Ignored(Ignored::NotNow),
            (_, EditsEvent::Do(job)) => self.run(job),
            (Task::Running { job, .. }, EditsEvent::Done { result, .. }) => {
                self.task = match result {
                    Ok(Finished { warning, flags, renamed }) => {
                        self.renamed = renamed;
                        if let Some(flags) = flags {
                            self.flags = flags;
                            self.written = true;
                        }
                        warning.map_or(Task::Idle, |why| Task::Warned { why })
                    }
                    Err(why) => Task::Failed { job: job.clone(), why },
                };
                Outcome::none()
            }
            (Task::Failed { job, .. }, EditsEvent::Retry) => {
                let job = job.clone();
                self.run(job)
            }
            (Task::Failed { .. } | Task::Warned { .. }, EditsEvent::Dismiss) => {
                self.task = Task::Idle;
                Outcome::none()
            }
            (_, EditsEvent::Loaded(_)) if self.written => Outcome::Ignored(Ignored::Unchanged),
            (_, EditsEvent::Loaded(flags)) if flags == self.flags => Outcome::Ignored(Ignored::Unchanged),
            (_, EditsEvent::Loaded(flags)) => {
                self.flags = flags;
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.task {
            Task::Idle => "idle",
            Task::Running { .. } => "running",
            Task::Failed { .. } => "failed",
            Task::Warned { .. } => "warned",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.task {
            Task::Running { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Enter {
    Show(crate::session::Role),
    Open(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sole {
    pub enter: Enter,
    pub name: String,
}

impl Sole {
    pub fn spoken(&self) -> String {
        match self.enter {
            Enter::Show(_) => format!("Press Enter to show {}.", self.name),
            Enter::Open(_) => format!("Press Enter to open {}.", self.name),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub searching: bool,
    pub open: Vec<crate::session::Role>,
    pub library: Vec<usize>,
    pub sole: Option<Sole>,
}

fn matches(needle: &str, name: &str, path: Option<&Path>) -> bool {
    let has = |text: &std::ffi::OsStr| text.to_string_lossy().to_lowercase().contains(needle);
    name.to_lowercase().contains(needle) || path.is_some_and(|path| path.file_name().is_some_and(has) || path.parent().and_then(Path::file_name).is_some_and(has))
}

pub fn find(query: &str, open: &[(crate::session::Role, &str, Option<&Path>)], shelf: &Shelf, offered: Option<Vec<usize>>, settled: bool) -> Found {
    let needle = query.trim().to_lowercase();
    let searching = !needle.is_empty();
    let taken: Vec<usize> = open.iter().filter_map(|(_, _, path)| shelf.place((*path)?)).collect();
    let mut library = offered.unwrap_or_else(|| (0..shelf.len()).collect());
    library.retain(|at| !taken.contains(at) && (!searching || shelf.sought[*at].contains(&needle)));
    let found_open: Vec<_> = open.iter().filter(|(_, name, path)| !searching || matches(&needle, name, *path)).collect();
    let sole = match (found_open.as_slice(), library.as_slice()) {
        _ if !settled || !searching => None,
        ([(role, name, _)], []) => Some(Sole { enter: Enter::Show(*role), name: (*name).to_owned() }),
        ([], [at]) => Some(Sole { enter: Enter::Open(shelf.entries[*at].path.clone()), name: shelf.label(*at).to_owned() }),
        _ => None,
    };
    Found { searching, open: found_open.iter().map(|(role, ..)| *role).collect(), library, sole }
}
