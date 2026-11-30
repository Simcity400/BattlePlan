use serde::{Deserialize, Serialize};

use crate::document::WriteStatus;
use crate::layout::PageId;
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Token, Transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leave {
    Close,
    Restart,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaved {
    pub pages: Vec<(PageId, String)>,
    pub theme: Option<String>,
    pub writes: WriteStatus,
    pub exporting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveTarget {
    Page(PageId),
    Theme,
    RetryWrites,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub title: &'static str,
    pub detail: String,
    pub discard: &'static str,
    pub keep: &'static str,
    pub save: bool,
}

fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

impl Unsaved {
    pub const NONE: Unsaved = Unsaved { pages: Vec::new(), theme: None, writes: WriteStatus::Saved, exporting: false };

    pub fn is_empty(&self) -> bool {
        *self == Unsaved::NONE
    }

    pub fn adds_to(&self, before: &Unsaved) -> bool {
        let pages = self.pages.iter().any(|page| !before.pages.contains(page));
        let theme = self.theme.is_some() && self.theme != before.theme;
        let writes = before.writes == WriteStatus::Saved && self.writes != WriteStatus::Saved;
        pages || theme || writes || (self.exporting && !before.exporting)
    }

    fn export_only(&self) -> bool {
        self.exporting && Unsaved { exporting: false, ..self.clone() }.is_empty()
    }

    pub fn first_save(&self) -> Option<SaveTarget> {
        if let Some((page, _)) = self.pages.first() {
            return Some(SaveTarget::Page(page.clone()));
        }
        if self.theme.is_some() {
            return Some(SaveTarget::Theme);
        }
        (self.writes == WriteStatus::Failed).then_some(SaveTarget::RetryWrites)
    }

    pub fn detail(&self) -> String {
        let labels: Vec<&str> = self.pages.iter().map(|(_, label)| label.as_str()).collect();
        let mut parts = Vec::new();
        if !labels.is_empty() {
            parts.push(format!("layout changes on {}", listed(&labels)));
        }
        if let Some(theme) = &self.theme {
            parts.push(if theme.is_empty() { "your new theme".to_owned() } else { format!("the theme “{theme}”") });
        }
        let mut sentences = Vec::new();
        if !parts.is_empty() {
            let joined = parts.join(" and ");
            let verb = if labels.is_empty() && parts.len() == 1 { "isn’t" } else { "aren’t" };
            let mut chars = joined.chars();
            let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
            sentences.push(format!("{first}{} {verb} saved.", chars.as_str()));
        }
        match self.writes {
            WriteStatus::Saving => sentences.push("A settings change is still being saved.".into()),
            WriteStatus::Failed => sentences.push("A settings change isn’t saved.".into()),
            WriteStatus::Saved => {}
        }
        if self.exporting {
            sentences.push("A video export is still running and will be cancelled if BattlePlan closes.".into());
        }
        sentences.join(" ")
    }

    pub fn prompt(&self, kind: Leave) -> Prompt {
        let detail = self.detail();
        match (kind, self.export_only()) {
            (Leave::Close, true) => Prompt { title: "Cancel video export and close?", detail, discard: "Cancel export and close", keep: "Keep exporting", save: false },
            (Leave::Restart, true) => Prompt { title: "Cancel video export and restart?", detail, discard: "Cancel export and restart", keep: "Keep exporting", save: false },
            (Leave::Close, false) => Prompt { title: "Close BattlePlan without saving?", detail, discard: "Discard and close", keep: "Cancel", save: self.first_save().is_some() },
            (Leave::Restart, false) => Prompt { title: "Restart to update without saving?", detail, discard: "Discard and restart", keep: "Cancel", save: self.first_save().is_some() },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leaving {
    Staying,
    Asking { kind: Leave, unsaved: Unsaved },
    SavingFirst { kind: Leave, unsaved: Unsaved },
    Going { kind: Leave },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeavingEvent {
    #[serde(skip)]
    Request { kind: Leave, unsaved: Unsaved },
    Stay,
    Discard,
    Save,
    #[serde(skip)]
    Unsaved(Unsaved),
    #[serde(skip)]
    RestartFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeavingEffect {
    Exit,
    Restart,
    CancelExport,
    Save(SaveTarget),
}

impl Kind for LeavingEvent {
    fn kind(&self) -> &'static str {
        match self {
            LeavingEvent::Request { .. } => "request",
            LeavingEvent::Stay => "stay",
            LeavingEvent::Discard => "discard",
            LeavingEvent::Save => "save",
            LeavingEvent::Unsaved(_) => "unsaved",
            LeavingEvent::RestartFailed => "restart-failed",
        }
    }
}

impl Event for LeavingEvent {}

impl Kind for LeavingEffect {
    fn kind(&self) -> &'static str {
        match self {
            LeavingEffect::Exit => "exit",
            LeavingEffect::Restart => "restart",
            LeavingEffect::CancelExport => "cancel-export",
            LeavingEffect::Save(_) => "save",
        }
    }
}

pub const LEAVING_NOW: &str = "The app is closing, so this change would be lost. It was not made.";
pub const CLOSING: &str = "Closing BattlePlan…";
pub const RESTARTING: &str = "Restarting BattlePlan to update…";

impl Leaving {
    fn go(&mut self, kind: Leave, cancel_export: bool) -> Outcome<LeavingEffect> {
        *self = Leaving::Going { kind };
        let leave = match kind {
            Leave::Close => LeavingEffect::Exit,
            Leave::Restart => LeavingEffect::Restart,
        };
        Outcome::Applied(if cancel_export { vec![LeavingEffect::CancelExport, leave] } else { vec![leave] })
    }

    fn ask(&mut self, kind: Leave, unsaved: Unsaved) -> Outcome<LeavingEffect> {
        if unsaved.is_empty() {
            return self.go(kind, false);
        }
        let next = Leaving::Asking { kind, unsaved };
        if *self == next {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        *self = next;
        Outcome::none()
    }
}

impl Machine for Leaving {
    type Event = LeavingEvent;
    type Effect = LeavingEffect;

    const TABLE: &'static [Transition] = table! {
        "staying", "request" => "going" ["exit"];
        "staying", "request" => "going" ["restart"];
        "staying", "request" => "asking";
        "asking", "request" => "asking";
        "asking", "request" => "going" ["exit"];
        "asking", "request" => "going" ["restart"];
        "saving-first", "request" => "asking";
        "saving-first", "request" => "going" ["exit"];
        "saving-first", "request" => "going" ["restart"];
        "going", "request" => "going" ["exit"];
        "going", "request" => "asking";
        "asking", "stay" => "staying";
        "saving-first", "stay" => "staying";
        "asking", "discard" => "going" ["exit"];
        "asking", "discard" => "going" ["restart"];
        "asking", "discard" => "going" ["cancel-export", "exit"];
        "asking", "discard" => "going" ["cancel-export", "restart"];
        "asking", "save" => "saving-first" ["save"];
        "asking", "unsaved" => "asking";
        "asking", "unsaved" => "going" ["exit"];
        "asking", "unsaved" => "going" ["restart"];
        "saving-first", "unsaved" => "asking";
        "saving-first", "unsaved" => "going" ["exit"];
        "saving-first", "unsaved" => "going" ["restart"];
        "going", "restart-failed" => "staying";
    };
    const RESTING: &'static [&'static str] = &["staying", "going"];

    fn step(&mut self, event: LeavingEvent) -> Outcome<LeavingEffect> {
        match (self.clone(), event) {
            (Leaving::Going { kind: Leave::Restart }, LeavingEvent::Request { kind: Leave::Close, unsaved }) => self.ask(Leave::Close, unsaved),
            (Leaving::Going { .. }, LeavingEvent::Request { .. }) => Outcome::Ignored(Ignored::Unchanged),
            (_, LeavingEvent::Request { kind, unsaved }) => self.ask(kind, unsaved),
            (Leaving::Asking { .. } | Leaving::SavingFirst { .. }, LeavingEvent::Stay) => {
                *self = Leaving::Staying;
                Outcome::none()
            }
            (Leaving::Asking { kind, unsaved }, LeavingEvent::Discard) => self.go(kind, unsaved.exporting),
            (Leaving::Asking { kind, unsaved }, LeavingEvent::Save) => match unsaved.first_save() {
                Some(target) => {
                    *self = Leaving::SavingFirst { kind, unsaved };
                    Outcome::one(LeavingEffect::Save(target))
                }
                None => Outcome::Ignored(Ignored::NotNow),
            },
            (Leaving::SavingFirst { unsaved: asked, .. }, LeavingEvent::Unsaved(unsaved)) if asked == unsaved => Outcome::Ignored(Ignored::Unchanged),
            (Leaving::Asking { kind, .. } | Leaving::SavingFirst { kind, .. }, LeavingEvent::Unsaved(unsaved)) => self.ask(kind, unsaved),
            (Leaving::Going { kind: Leave::Restart }, LeavingEvent::RestartFailed) => {
                *self = Leaving::Staying;
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Leaving::Staying => "staying",
            Leaving::Asking { .. } => "asking",
            Leaving::SavingFirst { .. } => "saving-first",
            Leaving::Going { .. } => "going",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}
