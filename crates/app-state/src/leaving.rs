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
    pub filing: bool,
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
    pub const NONE: Unsaved = Unsaved { pages: Vec::new(), theme: None, writes: WriteStatus::Saved, exporting: false, filing: false };

    pub fn is_empty(&self) -> bool {
        *self == Unsaved::NONE
    }

    fn in_flight(&self) -> bool {
        self.writes == WriteStatus::Saving || self.filing
    }

    fn beyond(&self, accepted: &Unsaved) -> bool {
        let pages = self.pages.iter().any(|page| !accepted.pages.contains(page));
        let theme = self.theme.is_some() && self.theme != accepted.theme;
        let writes = self.writes == WriteStatus::Failed && accepted.writes != WriteStatus::Failed;
        pages || theme || writes || (self.exporting && !accepted.exporting)
    }

    pub fn savable(&self) -> bool {
        !self.pages.is_empty() || self.theme.is_some() || self.writes == WriteStatus::Failed
    }

    fn export_only(&self) -> bool {
        self.exporting && !self.savable()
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
        if self.filing {
            sentences.push("A file is still being imported or written.".into());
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
            (Leave::Close, false) => Prompt { title: "Close BattlePlan without saving?", detail, discard: "Discard and close", keep: "Cancel", save: self.savable() },
            (Leave::Restart, false) => Prompt { title: "Restart to update without saving?", detail, discard: "Discard and restart", keep: "Cancel", save: self.savable() },
        }
    }

    pub fn finishing(&self, kind: Leave) -> Prompt {
        let title = match kind {
            Leave::Close => "Finishing before BattlePlan closes…",
            Leave::Restart => "Finishing before BattlePlan restarts…",
        };
        Prompt { title, detail: self.detail(), discard: "", keep: "Cancel", save: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leaving {
    Staying,
    Asking { kind: Leave, unsaved: Unsaved },
    Finishing { kind: Leave, accepted: Unsaved, now: Unsaved },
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
    SaveAll,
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
            LeavingEffect::SaveAll => "save-all",
        }
    }
}

pub const LEAVING_NOW: &str = "The app is closing. Finish or cancel closing first.";
pub const CLOSING: &str = "Closing BattlePlan…";
pub const RESTARTING: &str = "Restarting BattlePlan to update…";

impl Leaving {
    fn decide(&mut self, kind: Leave, now: Unsaved, accepted: Unsaved, mut effects: Vec<LeavingEffect>) -> Outcome<LeavingEffect> {
        let next = if now.beyond(&accepted) {
            Leaving::Asking { kind, unsaved: now }
        } else if now.in_flight() {
            Leaving::Finishing { kind, accepted, now }
        } else {
            effects.push(match kind {
                Leave::Close => LeavingEffect::Exit,
                Leave::Restart => LeavingEffect::Restart,
            });
            Leaving::Going { kind }
        };
        if *self == next && effects.is_empty() {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        *self = next;
        Outcome::Applied(effects)
    }

    fn accepted(&self) -> Unsaved {
        match self {
            Leaving::Finishing { accepted, .. } => accepted.clone(),
            _ => Unsaved::NONE,
        }
    }
}

impl Machine for Leaving {
    type Event = LeavingEvent;
    type Effect = LeavingEffect;

    const TABLE: &'static [Transition] = table! {
        "staying", "request" => "asking";
        "staying", "request" => "finishing";
        "staying", "request" => "going" ["exit"];
        "staying", "request" => "going" ["restart"];
        "asking", "request" => "asking";
        "asking", "request" => "finishing";
        "asking", "request" => "going" ["exit"];
        "asking", "request" => "going" ["restart"];
        "finishing", "request" => "asking";
        "finishing", "request" => "finishing";
        "finishing", "request" => "going" ["exit"];
        "finishing", "request" => "going" ["restart"];
        "asking", "stay" => "staying";
        "finishing", "stay" => "staying";
        "asking", "discard" => "finishing";
        "asking", "discard" => "finishing" ["cancel-export"];
        "asking", "discard" => "going" ["exit"];
        "asking", "discard" => "going" ["restart"];
        "asking", "discard" => "going" ["cancel-export", "exit"];
        "asking", "discard" => "going" ["cancel-export", "restart"];
        "asking", "save" => "finishing" ["save-all"];
        "asking", "unsaved" => "asking";
        "asking", "unsaved" => "finishing";
        "asking", "unsaved" => "going" ["exit"];
        "asking", "unsaved" => "going" ["restart"];
        "finishing", "unsaved" => "asking";
        "finishing", "unsaved" => "finishing";
        "finishing", "unsaved" => "going" ["exit"];
        "finishing", "unsaved" => "going" ["restart"];
        "going", "restart-failed" => "staying";
    };
    const RESTING: &'static [&'static str] = &["staying", "going"];

    fn step(&mut self, event: LeavingEvent) -> Outcome<LeavingEffect> {
        match (self.clone(), event) {
            (Leaving::Going { .. }, LeavingEvent::Request { .. }) => Outcome::Ignored(Ignored::Unchanged),
            (_, LeavingEvent::Request { kind, unsaved }) => {
                let accepted = self.accepted();
                self.decide(kind, unsaved, accepted, Vec::new())
            }
            (Leaving::Asking { .. } | Leaving::Finishing { .. }, LeavingEvent::Stay) => {
                *self = Leaving::Staying;
                Outcome::none()
            }
            (Leaving::Asking { kind, unsaved }, LeavingEvent::Discard) => {
                let cancel = if unsaved.exporting { vec![LeavingEffect::CancelExport] } else { Vec::new() };
                let now = Unsaved { exporting: false, ..unsaved.clone() };
                self.decide(kind, now, unsaved, cancel)
            }
            (Leaving::Asking { kind, unsaved }, LeavingEvent::Save) if unsaved.savable() => {
                *self = Leaving::Finishing { kind, accepted: Unsaved::NONE, now: unsaved };
                Outcome::one(LeavingEffect::SaveAll)
            }
            (Leaving::Asking { kind, .. } | Leaving::Finishing { kind, .. }, LeavingEvent::Unsaved(unsaved)) => {
                let accepted = self.accepted();
                self.decide(kind, unsaved, accepted, Vec::new())
            }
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
            Leaving::Finishing { .. } => "finishing",
            Leaving::Going { .. } => "going",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}
