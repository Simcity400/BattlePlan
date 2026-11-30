use serde::Deserialize;

use crate::document::{known, Document, Stored};
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Token, Transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Version {
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreadable {
    UnknownVersion(u32),
    Damaged(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Restored<T> {
    Missing,
    Read(T),
    Unreadable(Unreadable),
}

pub fn restored<T: Document>(version: Result<Version, String>, stored: impl FnOnce() -> Result<Stored<T>, String>) -> Restored<T> {
    let version = match version {
        Ok(found) => found.version,
        Err(why) => return Restored::Unreadable(Unreadable::Damaged(why)),
    };
    if known::<T>(version).is_err() {
        return Restored::Unreadable(Unreadable::UnknownVersion(version));
    }
    match stored() {
        Ok(Stored(document)) => Restored::Read(document),
        Err(why) => Restored::Unreadable(Unreadable::Damaged(why)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartNotice {
    pub document: &'static str,
    pub problem: Unreadable,
}

impl StartNotice {
    pub fn text(&self) -> String {
        let why = match &self.problem {
            Unreadable::UnknownVersion(version) => format!("the file is version {version}, which this BattlePlan cannot read"),
            Unreadable::Damaged(why) => format!("the file could not be read ({why})"),
        };
        format!("Couldn’t restore your saved {}: {why}. Defaults are in use, and the file is kept until you change something.", self.document)
    }
}

pub fn restore<T: Document>(restored: Restored<T>, notices: &mut Vec<StartNotice>) -> Option<T> {
    let problem = match restored {
        Restored::Missing => return None,
        Restored::Read(document) => match document.check() {
            Ok(()) => return Some(document),
            Err(refusal) => Unreadable::Damaged(refusal.0),
        },
        Restored::Unreadable(problem) => problem,
    };
    notices.push(StartNotice { document: T::NAME, problem });
    None
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notices {
    shown: Vec<StartNotice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeEvent {
    Dismiss(&'static str),
}

impl Kind for NoticeEvent {
    fn kind(&self) -> &'static str {
        "dismiss"
    }
}

impl Event for NoticeEvent {}

impl Notices {
    pub fn new(shown: Vec<StartNotice>) -> Self {
        Notices { shown }
    }

    pub fn shown(&self) -> &[StartNotice] {
        &self.shown
    }
}

impl Machine for Notices {
    type Event = NoticeEvent;
    type Effect = crate::machine::Nothing;

    const TABLE: &'static [Transition] = table! {
        "showing", "dismiss" => "showing";
        "showing", "dismiss" => "clear";
    };
    const RESTING: &'static [&'static str] = &["clear", "showing"];

    fn step(&mut self, event: NoticeEvent) -> Outcome<crate::machine::Nothing> {
        let NoticeEvent::Dismiss(document) = event;
        let before = self.shown.len();
        self.shown.retain(|notice| notice.document != document);
        if self.shown.len() == before {
            return Outcome::Ignored(Ignored::NotNow);
        }
        Outcome::none()
    }

    fn kind(&self) -> &'static str {
        if self.shown.is_empty() { "clear" } else { "showing" }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}
