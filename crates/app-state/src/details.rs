use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::layout::PlacementId;
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Token, Transition};
use crate::session::RecordingId;

pub const GAP: f32 = 4.0;
pub const CASCADE: f32 = 24.0;
pub const HEADER: f32 = 32.0;
pub const REACH: f32 = 48.0;
pub const NUDGE: f32 = 16.0;
pub const NOTHING_SHOWN: &str = "Open a campaign first: a detail shows facts from the campaign on screen.";
pub const NO_SUBJECT: &str = "That item names nothing to open.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DetailId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Area { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn meet(&self, other: &Area) -> Option<Area> {
        let (x0, y0) = (self.x.max(other.x), self.y.max(other.y));
        let (x1, y1) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        (x1 > x0 && y1 > y0).then(|| Area::new(x0, y0, x1 - x0, y1 - y0))
    }

    fn finite(&self) -> bool {
        [self.x, self.y, self.w, self.h].iter().all(|v| v.is_finite()) && self.w >= 0.0 && self.h >= 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Widget { placement: PlacementId, key: u64 },
    Detail { id: DetailId, key: u64 },
    Map,
    Chrome,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Shown {
    pub recording: RecordingId,
    pub revision: String,
    pub branch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    Anchored,
    Centred,
    Popup,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clock {
    #[default]
    Fixed,
    Playhead,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub endpoint: String,
    pub subject: String,
    pub title: String,
    pub from: Origin,
    pub source: Option<Area>,
    pub size: (f32, f32),
    pub fit: Fit,
    pub shown: Shown,
    pub hour: i32,
    pub stamp: u64,
    pub parent: Option<DetailId>,
    pub pauses: bool,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub clock: Clock,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: DetailId,
    pub endpoint: String,
    pub subject: String,
    pub title: String,
    pub from: Origin,
    pub rect: Area,
    pub home: Area,
    pub fit: Fit,
    pub hour: i32,
    pub stamp: u64,
    pub parent: Option<DetailId>,
    pub pauses: bool,
    #[serde(default)]
    pub clock: Clock,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    windows: Vec<Window>,
    next: u64,
    viewport: Option<Area>,
    shown: Option<Shown>,
    lease: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DetailsEvent {
    Open(Opening),
    Raise(DetailId),
    Drag { id: DetailId, dx: f32, dy: f32 },
    Resize { id: DetailId, rect: Area },
    Home(DetailId),
    Close(DetailId),
    Escape,
    Viewport(Area),
    #[serde(skip)]
    Playhead(i32),
    #[serde(skip)]
    Shown(Option<Shown>),
    #[serde(skip)]
    Transport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetailsEffect {
    Focus(DetailId),
    Closed { ids: Vec<DetailId>, back: Origin },
    Pause,
    Resume,
}

impl Kind for DetailsEvent {
    fn kind(&self) -> &'static str {
        match self {
            DetailsEvent::Open(_) => "open",
            DetailsEvent::Raise(_) => "raise",
            DetailsEvent::Drag { .. } => "drag",
            DetailsEvent::Resize { .. } => "resize",
            DetailsEvent::Home(_) => "home",
            DetailsEvent::Close(_) => "close",
            DetailsEvent::Escape => "escape",
            DetailsEvent::Viewport(_) => "viewport",
            DetailsEvent::Playhead(_) => "playhead",
            DetailsEvent::Shown(_) => "shown",
            DetailsEvent::Transport => "transport",
        }
    }
}

impl Event for DetailsEvent {}

impl Kind for DetailsEffect {
    fn kind(&self) -> &'static str {
        match self {
            DetailsEffect::Focus(_) => "focus",
            DetailsEffect::Closed { .. } => "closed",
            DetailsEffect::Pause => "pause",
            DetailsEffect::Resume => "resume",
        }
    }
}

fn fitted(a: Area, v: Area) -> Area {
    let (w, h) = (a.w.min(v.w), a.h.min(v.h));
    Area { x: a.x.clamp(v.x, (v.right() - w).max(v.x)), y: a.y.clamp(v.y, (v.bottom() - h).max(v.y)), w, h }
}

fn reachable(a: Area, v: Area) -> Area {
    let reach = REACH.min(a.w);
    Area { x: a.x.clamp(v.x - a.w + reach, (v.right() - reach).max(v.x - a.w + reach)), y: a.y.clamp(v.y, (v.bottom() - HEADER).max(v.y)), ..a }
}

pub fn place(size: (f32, f32), fit: Fit, source: Option<Area>, parent: Option<Area>, viewport: Area) -> Area {
    let (w, h) = (size.0.min(viewport.w).max(1.0), size.1.min(viewport.h).max(1.0));
    let centred = (viewport.x + (viewport.w - w) / 2.0, viewport.y + (viewport.h - h) / 2.0);
    let (x, y) = match (fit, source, parent) {
        (Fit::Centred, _, _) | (_, None, None) => centred,
        (_, None, Some(p)) => (p.x + CASCADE, p.y + CASCADE),
        (_, Some(s), _) => {
            let (below, above) = (s.bottom() + GAP, s.y - GAP - h);
            let y = if below + h <= viewport.bottom() || above < viewport.y { below } else { above };
            let x = if s.x + w <= viewport.right() { s.x } else { s.right() - w };
            (x, y)
        }
    };
    fitted(Area { x, y, w, h }, viewport)
}

impl Details {
    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    pub fn window(&self, id: DetailId) -> Option<&Window> {
        self.windows.iter().find(|window| window.id == id)
    }

    pub fn top(&self) -> Option<&Window> {
        self.windows.last()
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    pub fn leased(&self) -> bool {
        self.lease
    }

    pub fn viewport(&self) -> Option<Area> {
        self.viewport
    }

    fn at(&self, id: DetailId) -> Option<usize> {
        self.windows.iter().position(|window| window.id == id)
    }

    fn family(&self, id: DetailId) -> Vec<DetailId> {
        let mut ids = vec![id];
        let mut at = 0;
        while at < ids.len() {
            let parent = ids[at];
            ids.extend(self.windows.iter().filter(|window| window.parent == Some(parent)).map(|window| window.id));
            at += 1;
        }
        ids
    }

    fn close(&mut self, id: DetailId) -> Outcome<DetailsEffect> {
        let Some(at) = self.at(id) else { return Outcome::Ignored(Ignored::Stale) };
        let back = self.windows[at].from;
        let ids = self.family(id);
        let paused = self.windows.iter().any(|window| window.pauses);
        self.windows.retain(|window| !ids.contains(&window.id));
        let mut out = vec![DetailsEffect::Closed { ids, back }];
        if self.lease && paused && !self.windows.iter().any(|window| window.pauses) {
            self.lease = false;
            out.push(DetailsEffect::Resume);
        }
        Outcome::Applied(out)
    }

    fn open(&mut self, opening: Opening) -> Outcome<DetailsEffect> {
        if self.shown.as_ref() != Some(&opening.shown) {
            return match &self.shown {
                None => Outcome::refuse(NOTHING_SHOWN),
                Some(_) => Outcome::Ignored(Ignored::Stale),
            };
        }
        if opening.endpoint.is_empty() || opening.subject.is_empty() {
            return Outcome::refuse(NO_SUBJECT);
        }
        if opening.parent.is_some_and(|parent| self.at(parent).is_none()) {
            return Outcome::Ignored(Ignored::Stale);
        }
        let size_ok = opening.size.0.is_finite() && opening.size.1.is_finite() && opening.size.0 > 0.0 && opening.size.1 > 0.0;
        if !size_ok || opening.source.is_some_and(|source| !source.finite()) {
            return Outcome::refuse(NO_SUBJECT);
        }
        if let Some(at) = self.windows.iter().position(|window| window.endpoint == opening.endpoint && window.subject == opening.subject && window.hour == opening.hour) {
            let window = self.windows.remove(at);
            let id = window.id;
            self.windows.push(window);
            return Outcome::one(DetailsEffect::Focus(id));
        }
        let viewport = self.viewport.unwrap_or(Area::new(0.0, 0.0, opening.size.0, opening.size.1));
        let parent = opening.parent.and_then(|parent| self.window(parent)).map(|window| window.rect);
        let rect = place(opening.size, opening.fit, opening.source, parent, viewport);
        self.next += 1;
        let id = DetailId(self.next);
        let mut out = Vec::new();
        if opening.pauses && opening.playing && !self.lease {
            self.lease = true;
            out.push(DetailsEffect::Pause);
        }
        self.windows.push(Window {
            id,
            endpoint: opening.endpoint,
            subject: opening.subject,
            title: opening.title,
            from: opening.from,
            rect,
            home: rect,
            fit: opening.fit,
            hour: opening.hour,
            stamp: opening.stamp,
            parent: opening.parent,
            pauses: opening.pauses,
            clock: opening.clock,
        });
        out.push(DetailsEffect::Focus(id));
        Outcome::Applied(out)
    }
}

impl Machine for Details {
    type Event = DetailsEvent;
    type Effect = DetailsEffect;

    const TABLE: &'static [Transition] = table! {
        "closed", "open" => "open" ["focus"];
        "closed", "open" => "holding" ["pause", "focus"];
        "open", "open" => "open" ["focus"];
        "open", "open" => "holding" ["pause", "focus"];
        "holding", "open" => "holding" ["focus"];
        "open", "raise" => "open" ["focus"];
        "holding", "raise" => "holding" ["focus"];
        "open", "drag" => "open";
        "holding", "drag" => "holding";
        "open", "resize" => "open";
        "holding", "resize" => "holding";
        "open", "home" => "open";
        "holding", "home" => "holding";
        "open", "close" => "open" ["closed"];
        "open", "close" => "closed" ["closed"];
        "holding", "close" => "holding" ["closed"];
        "holding", "close" => "open" ["closed", "resume"];
        "holding", "close" => "closed" ["closed", "resume"];
        "open", "escape" => "open" ["closed"];
        "open", "escape" => "closed" ["closed"];
        "holding", "escape" => "holding" ["closed"];
        "holding", "escape" => "open" ["closed", "resume"];
        "holding", "escape" => "closed" ["closed", "resume"];
        "closed", "viewport" => "closed";
        "open", "viewport" => "open";
        "holding", "viewport" => "holding";
        "open", "playhead" => "open";
        "holding", "playhead" => "holding";
        "closed", "shown" => "closed";
        "open", "shown" => "closed" ["closed"];
        "holding", "shown" => "closed" ["closed"];
        "open", "shown" => "open";
        "holding", "shown" => "holding";
        "holding", "transport" => "open";
    };
    const RESTING: &'static [&'static str] = &["closed", "open", "holding"];

    fn step(&mut self, event: DetailsEvent) -> Outcome<DetailsEffect> {
        match event {
            DetailsEvent::Open(opening) => self.open(opening),
            DetailsEvent::Raise(id) => {
                let Some(at) = self.at(id) else { return Outcome::Ignored(Ignored::Stale) };
                let window = self.windows.remove(at);
                self.windows.push(window);
                Outcome::one(DetailsEffect::Focus(id))
            }
            DetailsEvent::Drag { id, dx, dy } => {
                let Some(at) = self.at(id) else { return Outcome::Ignored(Ignored::Stale) };
                if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let viewport = self.viewport.unwrap_or(self.windows[at].rect);
                let rect = &mut self.windows[at].rect;
                let moved = reachable(Area { x: rect.x + dx, y: rect.y + dy, ..*rect }, viewport);
                if moved == *rect {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *rect = moved;
                Outcome::none()
            }
            DetailsEvent::Resize { id, rect } => {
                let Some(at) = self.at(id) else { return Outcome::Ignored(Ignored::Stale) };
                if !rect.finite() || rect.w <= 0.0 || rect.h <= 0.0 {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                let viewport = self.viewport.unwrap_or(rect);
                let fitted = fitted(rect, viewport);
                let window = &mut self.windows[at];
                if window.rect == fitted {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                window.rect = fitted;
                window.home = fitted;
                Outcome::none()
            }
            DetailsEvent::Home(id) => {
                let Some(at) = self.at(id) else { return Outcome::Ignored(Ignored::Stale) };
                let window = &mut self.windows[at];
                if window.rect == window.home {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                window.rect = window.home;
                Outcome::none()
            }
            DetailsEvent::Close(id) => self.close(id),
            DetailsEvent::Escape => {
                let top = self.windows.iter().rev().find(|window| window.fit == Fit::Popup).or(self.windows.last()).map(|window| window.id);
                match top {
                    Some(id) => self.close(id),
                    None => Outcome::Ignored(Ignored::NotNow),
                }
            }
            DetailsEvent::Playhead(hour) => {
                let mut moved = false;
                for window in self.windows.iter_mut().filter(|window| window.clock == Clock::Playhead && window.hour != hour) {
                    window.hour = hour;
                    moved = true;
                }
                if moved { Outcome::none() } else { Outcome::Ignored(Ignored::Unchanged) }
            }
            DetailsEvent::Viewport(viewport) => {
                if !viewport.finite() || viewport.w <= 0.0 || viewport.h <= 0.0 {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                if self.viewport == Some(viewport) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.viewport = Some(viewport);
                for window in &mut self.windows {
                    window.home = fitted(window.home, viewport);
                    window.rect = reachable(Area { w: window.rect.w.min(viewport.w), h: window.rect.h.min(viewport.h), ..window.rect }, viewport);
                }
                Outcome::none()
            }
            DetailsEvent::Shown(shown) => {
                if self.shown == shown {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let followed = matches!((&self.shown, &shown), (Some(held), Some(next)) if held.recording == next.recording && held.branch == next.branch);
                self.shown = shown;
                if followed {
                    return Outcome::none();
                }
                self.lease = false;
                if self.windows.is_empty() {
                    return Outcome::none();
                }
                let back = self.windows.last().map_or(Origin::Chrome, |window| window.from);
                let ids = self.windows.drain(..).map(|window| window.id).collect();
                Outcome::one(DetailsEffect::Closed { ids, back })
            }
            DetailsEvent::Transport => {
                if !self.lease {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.lease = false;
                Outcome::none()
            }
        }
    }

    fn kind(&self) -> &'static str {
        match (self.windows.is_empty(), self.lease) {
            (true, _) => "closed",
            (false, false) => "open",
            (false, true) => "holding",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Detail(DetailId),
    Hover { placement: PlacementId, key: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReadKey {
    pub owner: Owner,
    pub descriptor: String,
    pub parameters: String,
    pub hours: (i32, i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read<V> {
    Loading,
    Missing(String),
    Empty,
    Unsupported(String),
    Failed(String),
    Ready(Arc<V>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticket(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reads<V> {
    entries: BTreeMap<ReadKey, (Ticket, Read<V>)>,
    next: u64,
}

impl<V> Default for Reads<V> {
    fn default() -> Self {
        Reads { entries: BTreeMap::new(), next: 0 }
    }
}

impl<V> Reads<V> {
    pub fn want(&mut self, key: ReadKey) -> Option<Ticket> {
        if let Some((_, read)) = self.entries.get(&key)
            && !matches!(read, Read::Failed(_))
        {
            return None;
        }
        self.entries.retain(|held, (_, read)| !(held.owner == key.owner && held.descriptor == key.descriptor && held.parameters == key.parameters && matches!(read, Read::Loading)));
        self.next += 1;
        let ticket = Ticket(self.next);
        self.entries.insert(key, (ticket, Read::Loading));
        Some(ticket)
    }

    pub fn arrived(&mut self, ticket: Ticket, read: Read<V>) -> bool {
        match self.entries.values_mut().find(|(held, current)| *held == ticket && matches!(current, Read::Loading)) {
            Some((_, current)) => {
                *current = read;
                true
            }
            None => false,
        }
    }

    pub fn get(&self, key: &ReadKey) -> Option<&Read<V>> {
        self.entries.get(key).map(|(_, read)| read)
    }

    pub fn release(&mut self, owner: &Owner) {
        self.entries.retain(|key, _| key.owner != *owner);
    }

    pub fn forget(&mut self, key: &ReadKey) {
        self.entries.remove(key);
    }

    pub fn hover(&mut self, now: Option<&Owner>) {
        self.entries.retain(|key, _| !matches!(key.owner, Owner::Hover { .. }) || Some(&key.owner) == now);
    }

    pub fn held(&self) -> usize {
        self.entries.len()
    }
}
