use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::layout::PageId;
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Token, Transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leave {
    Close,
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Pending {
    InFlight,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Item {
    Page { page: PageId, label: String },
    Theme { name: String },
    Write { document: &'static str, state: Pending },
    File { job: &'static str, state: Pending },
    Export { failed: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaved {
    pub items: BTreeSet<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub title: &'static str,
    pub detail: String,
    pub discard: &'static str,
    pub keep: &'static str,
    pub save: bool,
    pub loses: bool,
}

fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

impl Unsaved {
    pub const NONE: Unsaved = Unsaved { items: BTreeSet::new() };

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn in_flight(&self) -> bool {
        self.items.iter().any(|item| matches!(item, Item::Write { state: Pending::InFlight, .. } | Item::File { state: Pending::InFlight, .. }))
    }

    fn within(&self, accepted: &Unsaved) -> bool {
        self.items.is_subset(&accepted.items)
    }

    fn settled_within(&self, accepted: &Unsaved) -> bool {
        self.items.iter().all(|item| accepted.items.contains(item) || matches!(item, Item::Write { state: Pending::InFlight, .. } | Item::File { state: Pending::InFlight, .. }))
    }

    pub fn savable(&self) -> bool {
        self.items.iter().any(|item| matches!(item, Item::Page { .. } | Item::Theme { .. } | Item::Write { state: Pending::Failed, .. }))
    }

    fn exporting(&self) -> bool {
        self.items.contains(&Item::Export { failed: false })
    }

    pub fn detail(&self) -> String {
        let labels: Vec<&str> = self.items.iter().filter_map(|item| if let Item::Page { label, .. } = item { Some(label.as_str()) } else { None }).collect();
        let mut parts = Vec::new();
        if !labels.is_empty() {
            parts.push(format!("layout changes on {}", listed(&labels)));
        }
        for item in &self.items {
            if let Item::Theme { name } = item {
                parts.push(if name.is_empty() { "your new theme".to_owned() } else { format!("the theme “{name}”") });
            }
        }
        let mut sentences = Vec::new();
        if !parts.is_empty() {
            let joined = parts.join(" and ");
            let verb = if labels.is_empty() && parts.len() == 1 { "isn’t" } else { "aren’t" };
            let mut chars = joined.chars();
            let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
            sentences.push(format!("{first}{} {verb} saved.", chars.as_str()));
        }
        for item in &self.items {
            sentences.push(match item {
                Item::Page { .. } | Item::Theme { .. } => continue,
                Item::Write { document, state: Pending::InFlight } => format!("Your {document} are still being saved."),
                Item::Write { document, state: Pending::Failed } => format!("Your {document} couldn’t be saved."),
                Item::File { job, state: Pending::InFlight } => format!("The {job} is still running."),
                Item::File { job, state: Pending::Failed } => format!("The {job} failed."),
                Item::Export { failed: false } => "A video export is still running and will be cancelled if BattlePlan closes.".into(),
                Item::Export { failed: true } => "A video export failed; its partial file and its retry are lost if BattlePlan closes.".into(),
            });
        }
        sentences.join(" ")
    }

    pub fn prompt(&self, kind: Leave) -> Prompt {
        let detail = self.detail();
        let export_only = self.items.iter().all(|item| *item == Item::Export { failed: false }) && self.exporting();
        if kind == Leave::Restart && self.is_empty() {
            return Prompt { title: RESTART_QUESTION, detail: RESTART_DETAIL.into(), discard: RESTART, keep: "Cancel", save: false, loses: false };
        }
        match (kind, export_only) {
            (Leave::Close, true) => Prompt { title: "Cancel video export and close?", detail, discard: "Cancel Export And Close", keep: "Keep Exporting", save: false, loses: true },
            (Leave::Restart, true) => Prompt { title: "Cancel video export and restart?", detail, discard: "Cancel Export And Restart", keep: "Keep Exporting", save: false, loses: true },
            (Leave::Close, false) => Prompt { title: "Close BattlePlan without saving?", detail, discard: "Discard And Close", keep: "Cancel", save: self.savable(), loses: true },
            (Leave::Restart, false) => Prompt { title: "Restart to update without saving?", detail, discard: "Discard And Restart", keep: "Cancel", save: self.savable(), loses: true },
        }
    }

    pub fn unfinished(&self) -> String {
        let names: Vec<String> = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Write { document, state: Pending::InFlight } => Some(format!("the save of the {document}")),
                Item::File { job, state: Pending::InFlight } => Some(format!("the {job}")),
                _ => None,
            })
            .collect();
        listed(&names.iter().map(String::as_str).collect::<Vec<_>>())
    }

    pub fn finishing(&self, kind: Leave) -> Prompt {
        let title = match kind {
            Leave::Close => "Finishing before BattlePlan closes…",
            Leave::Restart => "Finishing before BattlePlan restarts…",
        };
        Prompt { title, detail: self.detail(), discard: "", keep: "Cancel", save: false, loses: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Leaving {
    Staying,
    Asking { kind: Leave, unsaved: Unsaved },
    Finishing { kind: Leave, accepted: Unsaved, now: Unsaved, waited: f64 },
    Going { kind: Leave, unfinished: Unsaved },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    #[serde(skip)]
    Tick(f64),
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
            LeavingEvent::Tick(_) => "tick",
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
pub const FINISH_SECONDS: f64 = 10.0;
pub const RESTART_QUESTION: &str = "Restart to update?";
pub const RESTART_DETAIL: &str = "BattlePlan and BattlePlan Recorder close, update and reopen.";
pub const RESTART: &str = "Restart";

impl Leaving {
    fn decide(&mut self, kind: Leave, now: Unsaved, accepted: Unsaved, mut effects: Vec<LeavingEffect>) -> Outcome<LeavingEffect> {
        let next = if now.in_flight() {
            Leaving::Finishing { kind, accepted, now, waited: self.waited() }
        } else if !now.within(&accepted) {
            Leaving::Asking { kind, unsaved: now }
        } else {
            effects.push(Self::going(kind));
            Leaving::Going { kind, unfinished: Unsaved::NONE }
        };
        if *self == next && effects.is_empty() {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        *self = next;
        Outcome::Applied(effects)
    }

    fn going(kind: Leave) -> LeavingEffect {
        match kind {
            Leave::Close => LeavingEffect::Exit,
            Leave::Restart => LeavingEffect::Restart,
        }
    }

    fn waited(&self) -> f64 {
        match self {
            Leaving::Finishing { waited, .. } => *waited,
            _ => 0.0,
        }
    }

    pub fn due(&self) -> Option<f64> {
        match self {
            Leaving::Finishing { waited, .. } => Some((FINISH_SECONDS - waited).max(0.0)),
            _ => None,
        }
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
        "asking", "request" => "asking";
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
        "finishing", "unsaved" => "asking";
        "finishing", "unsaved" => "finishing";
        "finishing", "unsaved" => "going" ["exit"];
        "finishing", "unsaved" => "going" ["restart"];
        "finishing", "tick" => "finishing";
        "finishing", "tick" => "going" ["exit"];
        "finishing", "tick" => "going" ["restart"];
        "going", "restart-failed" => "staying";
    };
    const RESTING: &'static [&'static str] = &["staying", "going"];

    fn step(&mut self, event: LeavingEvent) -> Outcome<LeavingEffect> {
        match (self.clone(), event) {
            (Leaving::Going { .. }, LeavingEvent::Request { .. }) => Outcome::Ignored(Ignored::Unchanged),
            (Leaving::Staying, LeavingEvent::Request { kind: Leave::Restart, unsaved }) if unsaved.is_empty() => {
                *self = Leaving::Asking { kind: Leave::Restart, unsaved };
                Outcome::none()
            }
            (Leaving::Asking { .. }, LeavingEvent::Request { kind, unsaved }) | (Leaving::Asking { kind, .. }, LeavingEvent::Unsaved(unsaved)) => {
                let next = Leaving::Asking { kind, unsaved };
                if *self == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *self = next;
                Outcome::none()
            }
            (_, LeavingEvent::Request { kind, unsaved }) if !unsaved.settled_within(&self.accepted()) => {
                *self = Leaving::Asking { kind, unsaved };
                Outcome::none()
            }
            (_, LeavingEvent::Request { kind, unsaved }) => {
                let accepted = self.accepted();
                self.decide(kind, unsaved, accepted, Vec::new())
            }
            (Leaving::Asking { .. } | Leaving::Finishing { .. }, LeavingEvent::Stay) => {
                *self = Leaving::Staying;
                Outcome::none()
            }
            (Leaving::Asking { kind, unsaved }, LeavingEvent::Discard) => {
                let cancel = if unsaved.exporting() { vec![LeavingEffect::CancelExport] } else { Vec::new() };
                let mut now = unsaved.clone();
                now.items.remove(&Item::Export { failed: false });
                self.decide(kind, now, unsaved, cancel)
            }
            (Leaving::Asking { kind, unsaved }, LeavingEvent::Save) if unsaved.savable() => {
                *self = Leaving::Finishing { kind, accepted: Unsaved::NONE, now: unsaved, waited: 0.0 };
                Outcome::one(LeavingEffect::SaveAll)
            }
            (Leaving::Finishing { kind, accepted, now, waited }, LeavingEvent::Tick(seconds)) if seconds > 0.0 => {
                let waited = waited + seconds;
                if waited < FINISH_SECONDS {
                    *self = Leaving::Finishing { kind, accepted, now, waited };
                    return Outcome::none();
                }
                *self = Leaving::Going { kind, unfinished: now };
                Outcome::one(Self::going(kind))
            }
            (_, LeavingEvent::Tick(_)) => Outcome::Ignored(Ignored::Unchanged),
            (Leaving::Finishing { kind, .. }, LeavingEvent::Unsaved(unsaved)) => {
                let accepted = self.accepted();
                self.decide(kind, unsaved, accepted, Vec::new())
            }
            (Leaving::Going { kind: Leave::Restart, .. }, LeavingEvent::RestartFailed) => {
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
