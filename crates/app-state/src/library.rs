use std::path::PathBuf;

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
