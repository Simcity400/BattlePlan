use serde::{Deserialize, Serialize};

use crate::layout::{Change, LayoutId, PageId, Placement, PlacementId, TimeMode};
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Token, Transition};

pub const UNDO_SECONDS: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Popover {
    Settings,
    Countries,
    Time,
    View,
    Measure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Expand {
    Toggle(PlacementId),
    Restore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub page: PageId,
    pub layout: LayoutId,
    pub era: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Frames {
    Resting { on: Place },
    Open { on: Place, placement: PlacementId, popover: Popover },
    Undoable { on: Place, placement: PlacementId, before: Box<Placement>, left: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[expect(clippy::large_enum_variant, reason = "a reset carries two whole placements in one short-lived step; one step is in flight at a time, so boxing them saves nothing")]
pub enum FramesEvent {
    Open(PlacementId, Popover),
    Close,
    Set(PlacementId, Change),
    #[serde(skip)]
    Chosen(PlacementId, Change),
    #[serde(skip)]
    Reset { current: Placement, default: Placement },
    Undo,
    Tick(f64),
    #[serde(skip)]
    Gone(PlacementId),
    #[serde(skip)]
    Shown(Place),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FramesEffect {
    Change(PlacementId, Change),
}

impl Kind for FramesEvent {
    fn kind(&self) -> &'static str {
        match self {
            FramesEvent::Open(..) => "open",
            FramesEvent::Close => "close",
            FramesEvent::Set(..) => "set",
            FramesEvent::Chosen(..) => "chosen",
            FramesEvent::Reset { .. } => "reset",
            FramesEvent::Undo => "undo",
            FramesEvent::Tick(_) => "tick",
            FramesEvent::Gone(_) => "gone",
            FramesEvent::Shown(_) => "shown",
        }
    }
}

impl Event for FramesEvent {}

impl Kind for FramesEffect {
    fn kind(&self) -> &'static str {
        "change"
    }
}

fn settings_of(placement: &Placement) -> Placement {
    Placement { id: PlacementId(0), cell: crate::layout::Cell { x: crate::layout::Share::ZERO, y: 0, w: crate::layout::Share::WHOLE, h: 1 }, ..placement.clone() }
}

impl Frames {
    pub fn new(on: Place) -> Self {
        Frames::Resting { on }
    }

    pub fn on(&self) -> &Place {
        match self {
            Frames::Resting { on } | Frames::Open { on, .. } | Frames::Undoable { on, .. } => on,
        }
    }

    fn rest(&mut self) {
        *self = Frames::Resting { on: self.on().clone() };
    }

    fn set(&mut self, placement: PlacementId, change: Change, single: bool) -> Outcome<FramesEffect> {
        let open = |popover: Popover| matches!(&*self, Frames::Open { placement: at, popover: open, .. } if *at == placement && *open == popover);
        let closes = (open(Popover::Time) && matches!(change, Change::Time(TimeMode::Follow | TimeMode::Campaign))) || (open(Popover::Countries) && single);
        if closes || matches!(self, Frames::Undoable { .. }) {
            self.rest();
        }
        Outcome::one(FramesEffect::Change(placement, change))
    }

    pub fn about(&self) -> Option<PlacementId> {
        match self {
            Frames::Resting { .. } => None,
            Frames::Open { placement, .. } | Frames::Undoable { placement, .. } => Some(*placement),
        }
    }
}

impl Machine for Frames {
    type Event = FramesEvent;
    type Effect = FramesEffect;

    const TABLE: &'static [Transition] = table! {
        "resting", "open" => "open";
        "open", "open" => "open";
        "undoable", "open" => "open";
        "open", "close" => "resting";
        "resting", "set" => "resting" ["change"];
        "open", "set" => "open" ["change"];
        "open", "set" => "resting" ["change"];
        "undoable", "set" => "resting" ["change"];
        "resting", "chosen" => "resting" ["change"];
        "open", "chosen" => "open" ["change"];
        "open", "chosen" => "resting" ["change"];
        "undoable", "chosen" => "resting" ["change"];
        "resting", "reset" => "undoable" ["change"];
        "open", "reset" => "undoable" ["change"];
        "undoable", "reset" => "undoable" ["change"];
        "undoable", "undo" => "resting" ["change"];
        "undoable", "tick" => "undoable";
        "undoable", "tick" => "resting";
        "open", "gone" => "resting";
        "undoable", "gone" => "resting";
        "resting", "shown" => "resting";
        "open", "shown" => "resting";
        "undoable", "shown" => "resting";
    };
    const RESTING: &'static [&'static str] = &["resting", "open", "undoable"];

    fn step(&mut self, event: FramesEvent) -> Outcome<FramesEffect> {
        match (&*self, event) {
            (_, FramesEvent::Shown(on)) if *self.on() == on => Outcome::Ignored(Ignored::Unchanged),
            (_, FramesEvent::Shown(on)) => {
                *self = Frames::Resting { on };
                Outcome::none()
            }
            (Frames::Open { placement, popover, .. }, FramesEvent::Open(at, chosen)) if *placement == at && *popover == chosen => Outcome::Ignored(Ignored::Unchanged),
            (_, FramesEvent::Open(placement, popover)) => {
                *self = Frames::Open { on: self.on().clone(), placement, popover };
                Outcome::none()
            }
            (Frames::Open { .. }, FramesEvent::Close) => {
                self.rest();
                Outcome::none()
            }
            (_, FramesEvent::Set(placement, change)) => self.set(placement, change, false),
            (_, FramesEvent::Chosen(placement, change)) => self.set(placement, change, true),
            (_, FramesEvent::Reset { current, default }) => {
                if settings_of(&current) == settings_of(&default) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let placement = current.id;
                *self = Frames::Undoable { on: self.on().clone(), placement, before: Box::new(current), left: UNDO_SECONDS };
                Outcome::one(FramesEffect::Change(placement, Change::Settings(Box::new(default))))
            }
            (Frames::Undoable { placement, before, .. }, FramesEvent::Undo) => {
                let effect = FramesEffect::Change(*placement, Change::Settings(before.clone()));
                self.rest();
                Outcome::one(effect)
            }
            (_, FramesEvent::Tick(seconds)) if !(seconds.is_finite() && seconds > 0.0) => Outcome::Ignored(Ignored::NotNow),
            (Frames::Undoable { on, placement, before, left }, FramesEvent::Tick(seconds)) => {
                let left = left - seconds;
                *self = if left > 0.0 { Frames::Undoable { on: on.clone(), placement: *placement, before: before.clone(), left } } else { Frames::Resting { on: on.clone() } };
                Outcome::none()
            }
            (state, FramesEvent::Gone(placement)) if state.about() == Some(placement) => {
                self.rest();
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Frames::Resting { .. } => "resting",
            Frames::Open { .. } => "open",
            Frames::Undoable { .. } => "undoable",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}
