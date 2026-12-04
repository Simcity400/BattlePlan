use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};
use crate::session::RecordingId;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: RecordingId,
    pub path: PathBuf,
    pub name: String,
    #[serde(default)]
    pub unread: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Done,
    Again,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    NoFolder,
    Reading { folder: PathBuf, entries: Vec<Entry>, token: Token, then: Then },
    Listed { folder: PathBuf, entries: Vec<Entry> },
    Failed { folder: PathBuf, entries: Vec<Entry>, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    state: Listing,
    unread: Vec<Entry>,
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
    Listed { token: Token, entries: Vec<Entry> },
    NotListed { token: Token, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryEffect {
    List { token: Token, folder: PathBuf },
}

impl Kind for LibraryEvent {
    fn kind(&self) -> &'static str {
        match self {
            LibraryEvent::SetFolder(_) => "set-folder",
            LibraryEvent::Clear => "clear",
            LibraryEvent::Refresh => "refresh",
            LibraryEvent::Retry => "retry",
            LibraryEvent::Listed { .. } => "listed",
            LibraryEvent::NotListed { .. } => "not-listed",
        }
    }
}

impl Event for LibraryEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            LibraryEvent::Listed { token, .. } | LibraryEvent::NotListed { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for LibraryEffect {
    fn kind(&self) -> &'static str {
        "list"
    }
}

pub const UNREAD: &str = "Couldn’t read the recordings folder.";

impl Default for Library {
    fn default() -> Self {
        Library { state: Listing::NoFolder, unread: Vec::new(), mint: Mint::default() }
    }
}

impl Library {
    pub fn state(&self) -> &Listing {
        &self.state
    }

    pub fn entries(&self) -> &[Entry] {
        match &self.state {
            Listing::NoFolder => &[],
            Listing::Reading { entries, .. } | Listing::Listed { entries, .. } | Listing::Failed { entries, .. } => entries,
        }
    }

    pub fn unread(&self) -> &[Entry] {
        &self.unread
    }

    pub fn read_once(&self) -> bool {
        !matches!(&self.state, Listing::Reading { entries, .. } if entries.is_empty())
    }

    fn folder(&self) -> Option<&PathBuf> {
        match &self.state {
            Listing::NoFolder => None,
            Listing::Reading { folder, .. } | Listing::Listed { folder, .. } | Listing::Failed { folder, .. } => Some(folder),
        }
    }

    fn read(&mut self, folder: PathBuf, entries: Vec<Entry>) -> Outcome<LibraryEffect> {
        let token = self.mint.next();
        self.state = Listing::Reading { folder: folder.clone(), entries, token, then: Then::Done };
        Outcome::one(LibraryEffect::List { token, folder })
    }

    fn reread(&mut self) -> Outcome<LibraryEffect> {
        let (folder, entries) = (self.folder().cloned(), self.entries().to_vec());
        match folder {
            Some(folder) => self.read(folder, entries),
            None => Outcome::Ignored(Ignored::NotNow),
        }
    }
}

impl Machine for Library {
    type Event = LibraryEvent;
    type Effect = LibraryEffect;

    const TABLE: &'static [Transition] = table! {
        "no-folder", "set-folder" => "reading" ["list"];
        "reading", "set-folder" => "reading" ["list"];
        "reading", "set-folder" => "reading";
        "listed", "set-folder" => "reading" ["list"];
        "failed", "set-folder" => "reading" ["list"];
        "reading", "refresh" => "reading";
        "listed", "refresh" => "reading" ["list"];
        "failed", "refresh" => "reading" ["list"];
        "failed", "retry" => "reading" ["list"];
        "reading", "listed" => "listed";
        "reading", "listed" => "reading" ["list"];
        "reading", "not-listed" => "failed";
        "reading", "not-listed" => "reading" ["list"];
        "reading", "clear" => "no-folder";
        "listed", "clear" => "no-folder";
        "failed", "clear" => "no-folder";
    };
    const RESTING: &'static [&'static str] = &["no-folder", "reading", "listed", "failed"];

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
                    self.entries().to_vec()
                } else {
                    self.unread.clear();
                    Vec::new()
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
                self.state = Listing::NoFolder;
                self.unread.clear();
                Outcome::none()
            }
            (_, LibraryEvent::Refresh) => self.reread(),
            (Listing::Failed { .. }, LibraryEvent::Retry) => self.reread(),
            (Listing::Reading { folder, then, .. }, LibraryEvent::Listed { entries, .. }) => {
                let (folder, then) = (folder.clone(), *then);
                let (entries, unread): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|entry| entry.unread.is_none());
                self.unread = unread;
                match then {
                    Then::Again => self.read(folder, entries),
                    Then::Done => {
                        self.state = Listing::Listed { folder, entries };
                        Outcome::none()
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
            _ => Vec::new(),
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
    pub fn failed(&self) -> &'static str {
        match self {
            Job::Rename { .. } => "Couldn’t rename the recording.",
            Job::Flag { .. } => "Couldn’t change the campaign flag.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    pub warning: Option<String>,
    pub flags: Option<Flags>,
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

impl Kind for EditsEvent {
    fn kind(&self) -> &'static str {
        match self {
            EditsEvent::Do(_) => "do",
            EditsEvent::Done { .. } => "done",
            EditsEvent::Retry => "retry",
            EditsEvent::Dismiss => "dismiss",
            EditsEvent::Loaded(_) => "loaded",
        }
    }
}

impl Event for EditsEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            EditsEvent::Done { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for EditsEffect {
    fn kind(&self) -> &'static str {
        match self {
            EditsEffect::Run { job: Job::Rename { .. }, .. } => "rename",
            EditsEffect::Run { job: Job::Flag { .. }, .. } => "flag",
        }
    }
}

impl Default for Edits {
    fn default() -> Self {
        Edits { task: Task::Idle, flags: Flags::new(), written: false, mint: Mint::default() }
    }
}

impl Edits {
    pub fn task(&self) -> &Task {
        &self.task
    }

    pub fn flag(&self, recording: &RecordingId) -> Option<&str> {
        self.flags.get(recording).map(String::as_str)
    }

    pub fn busy(&self) -> bool {
        matches!(self.task, Task::Running { .. })
    }

    fn run(&mut self, job: Job) -> Outcome<EditsEffect> {
        let token = self.mint.next();
        self.task = Task::Running { job: job.clone(), token };
        Outcome::one(EditsEffect::Run { token, job })
    }
}

impl Machine for Edits {
    type Event = EditsEvent;
    type Effect = EditsEffect;

    const TABLE: &'static [Transition] = table! {
        "idle", "do" => "running" ["rename"];
        "idle", "do" => "running" ["flag"];
        "failed", "do" => "running" ["rename"];
        "failed", "do" => "running" ["flag"];
        "warned", "do" => "running" ["rename"];
        "warned", "do" => "running" ["flag"];
        "running", "done" => "idle";
        "running", "done" => "warned";
        "running", "done" => "failed";
        "failed", "retry" => "running" ["rename"];
        "failed", "retry" => "running" ["flag"];
        "failed", "dismiss" => "idle";
        "warned", "dismiss" => "idle";
        "idle", "loaded" => "idle";
        "running", "loaded" => "running";
        "failed", "loaded" => "failed";
        "warned", "loaded" => "warned";
    };
    const RESTING: &'static [&'static str] = &["idle", "running", "failed", "warned"];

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
                    Ok(Finished { warning, flags }) => {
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

pub const FIRST_SHELF: usize = 10;
pub const MORE_SHELF: usize = 25;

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
    pub more: bool,
    pub sole: Option<Sole>,
}

fn matches(needle: &str, name: &str, path: Option<&Path>) -> bool {
    let has = |text: &std::ffi::OsStr| text.to_string_lossy().to_lowercase().contains(needle);
    name.to_lowercase().contains(needle) || path.is_some_and(|path| path.file_name().is_some_and(has) || path.parent().and_then(Path::file_name).is_some_and(has))
}

pub fn find(query: &str, open: &[(crate::session::Role, &str, Option<&Path>)], library: &[(&str, &Path)], settled: bool, shelf: usize) -> Found {
    let needle = query.trim().to_lowercase();
    let searching = !needle.is_empty();
    let unopened = library.iter().enumerate().filter(|(_, (_, path))| !open.iter().any(|(_, _, held)| *held == Some(*path)));
    if !searching {
        let unopened: Vec<usize> = unopened.map(|(at, _)| at).collect();
        let more = unopened.len() > shelf;
        return Found { searching, open: open.iter().map(|(role, ..)| *role).collect(), library: unopened.into_iter().take(shelf).collect(), more, sole: None };
    }
    let found_open: Vec<_> = open.iter().filter(|(_, name, path)| matches(&needle, name, *path)).collect();
    let found_library: Vec<_> = unopened.filter(|(_, (name, path))| matches(&needle, name, Some(path))).collect();
    let sole = match (found_open.as_slice(), found_library.as_slice()) {
        _ if !settled => None,
        ([(role, name, _)], []) => Some(Sole { enter: Enter::Show(*role), name: (*name).to_owned() }),
        ([], [(_, (name, path))]) => Some(Sole { enter: Enter::Open(path.to_path_buf()), name: (*name).to_owned() }),
        _ => None,
    };
    Found { searching, open: found_open.iter().map(|(role, ..)| *role).collect(), library: found_library.iter().map(|(at, _)| *at).collect(), more: false, sole }
}
