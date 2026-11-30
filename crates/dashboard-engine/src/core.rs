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

#[derive(Clone, Debug, Default)]
struct Slot {
    asked: Option<(i32, u64)>,
    reading: Option<Reading>,
    nothing: bool,
    failed: Option<String>,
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
    dropped: u64,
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

    pub fn set_progress(&mut self, source: SourceId, progress: Progress) {
        self.sources[source].progress = progress;
    }

    pub fn frame(&mut self, clock: &Clock) -> Vec<Request> {
        if clock.generation != self.generation {
            self.generation = clock.generation;
            for source in &mut self.sources {
                source.now.asked = None;
                source.next.asked = None;
            }
        }
        let cadence = cadence(clock);
        self.cadence = Some(cadence);
        let generation = self.generation;
        let mut out = Vec::new();
        for (id, source) in self.sources.iter_mut().enumerate() {
            for (which, hour) in [(Which::Now, Some(cadence.shown)), (Which::Next, cadence.next)] {
                let slot = source.slot(which);
                match hour {
                    Some(hour) if slot.asked != Some((hour, generation)) => {
                        slot.asked = Some((hour, generation));
                        out.push(Request { source: id, which, hour, generation });
                    }
                    Some(_) => {}
                    None => *slot = Slot::default(),
                }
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
        match found {
            Found::Reading { shows, quality, state } => {
                slot.reading = Some(Reading { hour: request.hour, shows, quality, state, generation: request.generation });
                slot.nothing = false;
                slot.failed = None;
            }
            Found::Nothing => {
                slot.reading = None;
                slot.nothing = true;
                slot.failed = None;
            }
            Found::Failed(why) => slot.failed = Some(why),
        }
        true
    }

    pub fn decide(&self, source: SourceId, playing: bool) -> Decision {
        let source = &self.sources[source];
        let cadence = self.cadence.unwrap_or(Cadence { stride: 1, shown: 0, next: None, fraction: 0.0 });
        let fresh = |r: &Reading| r.generation == self.generation && r.hour == cadence.shown;
        let waiting = Decision { body: Body::Waiting, chip: TimeChip::Reading { hour: cadence.shown, spinner: true }, now: None, next: None, hour: cadence.shown, fraction: 0.0, progress: Some(source.progress) };
        if let Some(why) = &source.now.failed {
            let failure = widget_core::body::Failure { reason: Some(why.clone()), detail: why.clone() };
            return Decision { body: Body::Failed { failure, retry: widget_core::body::Retry::Local }, progress: None, chip: TimeChip::Held { hour: cadence.shown }, ..waiting };
        }
        let Some(now) = &source.now.reading else {
            if source.now.nothing {
                return waiting;
            }
            let loading = Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false };
            return Decision { body: loading, progress: None, ..waiting };
        };
        if let Some(missing) = &now.state.missing {
            let body = Body::NotRecorded { reason: Some(missing.to_string()), span: None };
            return Decision { body, chip: TimeChip::Live { playing }, now: Some(Arc::clone(&now.state)), next: None, hour: now.shows, fraction: 0.0, progress: None };
        }
        if fresh(now) && now.quality == Quality::Exact {
            let next = source.next.reading.as_ref().filter(|n| n.generation == self.generation && Some(n.hour) == cadence.next && n.quality == Quality::Exact && n.state.missing.is_none());
            return Decision {
                body: Body::Picture,
                chip: TimeChip::Live { playing },
                now: Some(Arc::clone(&now.state)),
                next: next.map(|n| Arc::clone(&n.state)),
                hour: now.shows,
                fraction: if next.is_some() { cadence.fraction } else { 0.0 },
                progress: None,
            };
        }
        let progress = (now.quality == Quality::Beyond || !fresh(now)).then_some(source.progress);
        Decision { body: Body::Held { since: now.shows }, chip: TimeChip::Held { hour: now.shows }, now: Some(Arc::clone(&now.state)), next: None, hour: now.shows, fraction: 0.0, progress }
    }
}
