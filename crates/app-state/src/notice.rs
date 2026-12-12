use serde::{Deserialize, Serialize};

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

impl<T: Document> Restored<T> {
    fn checked(self) -> Self {
        if let Self::Read(document) = &self
            && let Err(refusal) = document.check()
        {
            return Self::Unreadable(Unreadable::Damaged(refusal.0));
        }
        self
    }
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
        Ok(Stored(document)) => Restored::Read(document).checked(),
        Err(why) => Restored::Unreadable(Unreadable::Damaged(why)),
    }
}

pub fn unreadable(document: &str, problem: &Unreadable) -> String {
    let why = match problem {
        Unreadable::UnknownVersion(version) => format!("the file is version {version}, which this BattlePlan cannot read"),
        Unreadable::Damaged(why) => format!("the file could not be read ({why})"),
    };
    format!("Couldn’t restore your saved {document}: {why}. Defaults are in use, and the file is kept until you change something.")
}

pub fn restore<T: Document>(restored: Restored<T>, notices: &mut Vec<Notice>) -> Option<T> {
    let problem = match restored.checked() {
        Restored::Missing => return None,
        Restored::Read(document) => return Some(document),
        Restored::Unreadable(problem) => problem,
    };
    notices.push(Notice { about: About::Document(T::NAME.into()), text: unreadable(T::NAME, &problem), dismissal: Dismissal::ByUser });
    None
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum About {
    Document(String),
    Refusal(String),
    NotBuilt(String),
    Fact(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dismissal {
    ByUser,
    ByUserOrNext,
    BySender,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub about: About,
    pub text: String,
    pub dismissal: Dismissal,
}

impl Notice {
    pub fn refusal(area: &str, text: impl Into<String>) -> Notice {
        Notice { about: About::Refusal(area.into()), text: text.into(), dismissal: Dismissal::ByUserOrNext }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notices {
    shown: Vec<Notice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeEvent {
    Dismiss(About),
    Post { about: About, text: String, dismissal: Dismissal },
    End(About),
    #[serde(skip)]
    Raise(Notice),
    #[serde(skip)]
    Applied(String),
}

impl Kind for NoticeEvent {
    fn kind(&self) -> &'static str {
        match self {
            NoticeEvent::Dismiss(_) => "dismiss",
            NoticeEvent::Post { .. } => "post",
            NoticeEvent::End(_) => "end",
            NoticeEvent::Raise(_) => "raise",
            NoticeEvent::Applied(_) => "applied",
        }
    }
}

impl Event for NoticeEvent {}

impl Notices {
    pub fn new(shown: Vec<Notice>) -> Self {
        let mut notices = Notices::default();
        for notice in shown {
            notices.raise(notice);
        }
        notices
    }

    pub fn shown(&self) -> &[Notice] {
        &self.shown
    }

    pub fn about(&self, about: &About) -> Option<&Notice> {
        self.shown.iter().find(|notice| notice.about == *about)
    }

    fn raise(&mut self, notice: Notice) -> Outcome<crate::machine::Nothing> {
        if self.shown.last() == Some(&notice) {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        self.shown.retain(|held| held.about != notice.about);
        self.shown.push(notice);
        Outcome::none()
    }

    fn remove(&mut self, about: &About, allowed: impl Fn(&Notice) -> bool) -> Outcome<crate::machine::Nothing> {
        let Some(at) = self.shown.iter().position(|notice| notice.about == *about && allowed(notice)) else { return Outcome::Ignored(Ignored::NotNow) };
        self.shown.remove(at);
        Outcome::none()
    }
}

impl Machine for Notices {
    type Event = NoticeEvent;
    type Effect = crate::machine::Nothing;

    const TABLE: &'static [Transition] = table! {
        "clear", "post" => "showing";
        "showing", "post" => "showing";
        "clear", "raise" => "showing";
        "showing", "raise" => "showing";
        "showing", "dismiss" => "showing";
        "showing", "dismiss" => "clear";
        "showing", "end" => "showing";
        "showing", "end" => "clear";
        "showing", "applied" => "showing";
        "showing", "applied" => "clear";
    };
    const RESTING: &'static [&'static str] = &["clear", "showing"];

    fn step(&mut self, event: NoticeEvent) -> Outcome<crate::machine::Nothing> {
        match event {
            NoticeEvent::Post { about: about @ (About::NotBuilt(_) | About::Fact(_)), text, dismissal: dismissal @ (Dismissal::ByUser | Dismissal::BySender) } => self.raise(Notice { about, text, dismissal }),
            NoticeEvent::Post { .. } => Outcome::Ignored(Ignored::NotNow),
            NoticeEvent::Raise(notice) => self.raise(notice),
            NoticeEvent::Dismiss(about) => self.remove(&about, |notice| notice.dismissal != Dismissal::BySender),
            NoticeEvent::End(about) => self.remove(&about, |notice| matches!(notice.about, About::NotBuilt(_) | About::Fact(_))),
            NoticeEvent::Applied(area) => self.remove(&About::Refusal(area), |notice| notice.dismissal == Dismissal::ByUserOrNext),
        }
    }

    fn kind(&self) -> &'static str {
        if self.shown.is_empty() { "clear" } else { "showing" }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}
