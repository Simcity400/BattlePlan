use std::sync::Arc;

use dataset::{Instance, State};
use timeline::Quality;
use widget_core::{Body, TimeChip};

use crate::cadence::{Cadence, Clock, cadence};

pub type SourceId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    Now,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub source: SourceId,
    pub which: Which,
    pub hour: i32,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub hourly: f32,
    pub daily: f32,
}

#[derive(Clone, Debug)]
pub enum Found {
    Reading { shows: i32, quality: Quality, state: Arc<State> },
    Nothing,
    Outside,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Delivery {
    pub request: Request,
    pub found: Found,
}

#[derive(Clone, Debug)]
pub struct Reading {
    pub hour: i32,
    pub shows: i32,
    pub quality: Quality,
    pub state: Arc<State>,
    pub generation: u64,
}

impl Reading {
    fn is_for(&self, hour: i32, generation: u64) -> bool {
        self.generation == generation && self.hour == hour && self.shows == hour && self.quality == Quality::Exact
    }
}

#[derive(Clone, Debug, Default)]
struct Slot {
    asked: Option<(i32, u64)>,
    delivered: bool,
    reading: Option<Reading>,
    nothing: bool,
    outside: bool,
    failed: Option<String>,
    moved: bool,
}

impl Slot {
    fn is_final(&self) -> bool {
        if self.delivered && self.outside {
            return true;
        }
        match (self.asked, &self.reading) {
            (Some((hour, generation)), Some(reading)) => self.delivered && self.failed.is_none() && reading.is_for(hour, generation),
            _ => self.delivered && self.outside,
        }
    }
}

struct Source {
    instance: Instance,
    now: Slot,
    next: Slot,
    progress: Progress,
}

impl Source {
    fn slot(&mut self, which: Which) -> &mut Slot {
        match which {
            Which::Now => &mut self.now,
            Which::Next => &mut self.next,
        }
    }
}

#[derive(Default)]
pub struct Engine {
    sources: Vec<Source>,
    generation: u64,
    cadence: Option<Cadence>,
    read_slot: Option<(i32, i32, u64)>,
    dropped: u64,
    extent: Option<timeline::Span>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub body: Body,
    pub chip: TimeChip,
    pub now: Option<Arc<State>>,
    pub next: Option<Arc<State>>,
    pub hour: i32,
    pub fraction: f32,
    pub progress: Option<Progress>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn source(&mut self, instance: Instance) -> SourceId {
        if let Some(at) = self.sources.iter().position(|s| s.instance == instance) {
            return at;
        }
        self.sources.push(Source { instance, now: Slot::default(), next: Slot::default(), progress: Progress::default() });
        self.sources.len() - 1
    }

    pub fn instance(&self, source: SourceId) -> &Instance {
        &self.sources[source].instance
    }

    pub fn sources(&self) -> usize {
        self.sources.len()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn cadence(&self) -> Option<Cadence> {
        self.cadence
    }

    pub fn set_extent(&mut self, extent: timeline::Span) {
        self.extent = Some(extent);
    }

    pub fn set_progress(&mut self, source: SourceId, progress: Progress) {
        let source = &mut self.sources[source];
        if source.progress != progress {
            source.progress = progress;
            for slot in [&mut source.now, &mut source.next] {
                if slot.delivered && !slot.is_final() {
                    slot.asked = None;
                } else if slot.asked.is_some() && !slot.delivered {
                    slot.moved = true;
                }
            }
        }
    }

    pub fn frame(&mut self, clock: &Clock) -> Vec<Request> {
        if clock.generation != self.generation {
            self.generation = clock.generation;
            for source in &mut self.sources {
                source.now.asked = None;
                source.next = Slot::default();
            }
        }
        let mut cadence = cadence(clock);
        if let Some(extent) = self.extent
            && clock.playing
            && cadence.hour >= extent.last()
        {
            let hour = extent.last();
            cadence = Cadence { stride: 1, hour, slot: hour, next: None, fraction: 0.0 };
        }
        self.cadence = Some(cadence);
        let generation = self.generation;
        let reading_frame = self.read_slot != Some((cadence.slot, cadence.stride, generation));
        self.read_slot = Some((cadence.slot, cadence.stride, generation));
        let mut out = Vec::new();
        for (id, source) in self.sources.iter_mut().enumerate() {
            let want = (cadence.hour, generation);
            let promoted = source.next.asked == Some(want) && source.next.delivered && source.next.failed.is_none();
            if source.now.asked != Some(want) && (reading_frame || source.now.asked.is_none()) {
                if promoted {
                    source.now = std::mem::take(&mut source.next);
                } else {
                    source.now.asked = Some(want);
                    source.now.delivered = false;
                    out.push(Request { source: id, which: Which::Now, hour: cadence.hour, generation });
                }
            }
            match cadence.next {
                Some(hour) if source.next.asked != Some((hour, generation)) => {
                    source.next = Slot { asked: Some((hour, generation)), ..Slot::default() };
                    out.push(Request { source: id, which: Which::Next, hour, generation });
                }
                Some(_) | None => {}
            }
        }
        out
    }

    pub fn deliver(&mut self, delivery: Delivery) -> bool {
        let Delivery { request, found } = delivery;
        let current = self.generation;
        let Some(source) = self.sources.get_mut(request.source) else { return false };
        let slot = source.slot(request.which);
        if request.generation != current || slot.asked != Some((request.hour, request.generation)) {
            self.dropped += 1;
            return false;
        }
        slot.delivered = true;
        slot.nothing = false;
        slot.outside = false;
        slot.failed = None;
        match found {
            Found::Reading { shows, quality, state } => {
                slot.reading = Some(Reading { hour: request.hour, shows, quality, state, generation: request.generation });
            }
            Found::Nothing => slot.nothing = true,
            Found::Outside => slot.outside = true,
            Found::Failed(why) => slot.failed = Some(why),
        }
        if std::mem::take(&mut slot.moved) && !slot.is_final() {
            slot.asked = None;
        }
        true
    }

    pub fn decide(&self, source: SourceId, playing: bool) -> Decision {
        let source = &self.sources[source];
        let cadence = self.cadence.unwrap_or(Cadence { stride: 1, hour: 0, slot: 0, next: None, fraction: 0.0 });
        let hour = cadence.hour;
        let waiting = Decision { body: Body::Waiting, chip: TimeChip::Reading { hour, spinner: true }, now: None, next: None, hour, fraction: 0.0, progress: Some(source.progress) };
        let asked_now = source.now.asked == Some((hour, self.generation)) && source.now.delivered;
        if asked_now && source.now.outside {
            return Decision { body: Body::OutsideRecording { covers: None }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, ..waiting };
        }
        if asked_now && let Some(why) = &source.now.failed {
            let failure = widget_core::body::Failure { reason: Some(why.clone()), detail: why.clone() };
            return Decision { body: Body::Failed { failure, retry: widget_core::body::Retry::Local }, progress: None, chip: TimeChip::Reading { hour, spinner: false }, ..waiting };
        }
        let Some(now) = &source.now.reading else {
            if source.now.nothing {
                return waiting;
            }
            let loading = Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false };
            return Decision { body: loading, progress: None, ..waiting };
        };
        if now.is_for(hour, self.generation) {
            if let Some(missing) = &now.state.missing {
                let body = Body::NotRecorded { reason: Some(missing.to_string()), span: None };
                return Decision { body, chip: TimeChip::Live { playing }, progress: None, ..waiting };
            }
            let next = source.next.reading.as_ref().filter(|n| Some(n.hour) == cadence.next && n.is_for(n.hour, self.generation) && n.state.missing.is_none());
            return Decision {
                body: Body::Picture,
                chip: TimeChip::Live { playing },
                now: Some(Arc::clone(&now.state)),
                next: next.map(|n| Arc::clone(&n.state)),
                hour,
                fraction: if next.is_some() { cadence.fraction } else { 0.0 },
                progress: None,
            };
        }
        if now.state.missing.is_some() {
            return waiting;
        }
        Decision { body: Body::Held { since: now.shows }, chip: TimeChip::Held { hour: now.shows }, now: Some(Arc::clone(&now.state)), next: None, hour: now.shows, fraction: 0.0, progress: Some(source.progress) }
    }
}
