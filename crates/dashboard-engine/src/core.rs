use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dataset::{Instance, State};
use timeline::Quality;
use views::{Scope, Slice};
use widget_core::{Body, TimeChip};

use crate::cadence::{Cadence, Clock, cadence};

pub type SourceId = usize;

pub const AHEAD: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Request {
    pub source: SourceId,
    pub hour: i32,
    pub generation: u64,
    pub serial: u64,
    pub window: Option<Scope>,
}

#[derive(Clone, Debug, Default)]
pub struct Wanted(Arc<AtomicU64>);

impl Wanted {
    pub fn wants(&self, request: &Request) -> bool {
        self.0.load(Ordering::Acquire) == request.generation
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub hours_baked: u64,
    pub hours: u64,
    pub days_baked: u64,
    pub days: u64,
}

impl Progress {
    pub fn hourly(&self) -> f64 {
        share(self.hours_baked, self.hours)
    }

    pub fn daily(&self) -> f64 {
        share(self.days_baked, self.days)
    }
}

fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 { 0.0 } else { part as f64 / whole as f64 }
}

#[derive(Clone, Debug)]
pub enum Content {
    Table(Arc<State>),
    Window(Slice),
}

impl Content {
    pub fn same(&self, other: &Content) -> bool {
        match (self, other) {
            (Content::Table(a), Content::Table(b)) => Arc::ptr_eq(a, b),
            (Content::Window(a), Content::Window(b)) => a.same(b),
            _ => false,
        }
    }

    pub fn table(&self) -> Option<&Arc<State>> {
        match self {
            Content::Table(state) => Some(state),
            Content::Window(_) => None,
        }
    }

    pub fn slice(&self) -> Option<&Slice> {
        match self {
            Content::Window(slice) => Some(slice),
            Content::Table(_) => None,
        }
    }

    pub fn missing(&self) -> Option<String> {
        self.table().and_then(|state| state.missing.as_ref().map(ToString::to_string))
    }
}

impl PartialEq for Content {
    fn eq(&self, other: &Content) -> bool {
        self.same(other)
    }
}

#[derive(Clone, Debug)]
pub enum Found {
    Reading { shows: i32, quality: Quality, content: Content },
    Nothing,
    Outside,
    Failed(String),
    Damaged(timeline::Span),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    pub instance: Instance,
    pub chunk: timeline::Span,
}

impl Damage {
    fn blocks(&self, source: &Source, extent: Option<timeline::Span>, hour: i32) -> bool {
        let (first, last) = match (source.scope, extent) {
            (None, _) => (hour, hour),
            (Some(scope), Some(branch)) => crate::store::reach(branch, scope, hour),
            (Some(_), None) => (i32::MIN, hour),
        };
        self.instance == source.instance && self.chunk.first() <= last && self.chunk.last() >= first
    }

    fn named(&self) -> String {
        dataset::Failure::Damaged { instance: self.instance.clone(), chunk: self.chunk }.to_string()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub requests: Vec<Request>,
    pub due: Vec<(SourceId, Reading)>,
    pub damaged: Vec<Damage>,
}

#[derive(Clone, Debug)]
pub enum Delivered {
    Dropped,
    Taken(Vec<Reading>),
}

impl Delivered {
    pub fn accepted(&self) -> bool {
        matches!(self, Delivered::Taken(_))
    }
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
    pub content: Content,
    pub generation: u64,
}

impl Reading {
    pub(crate) fn is_final(&self) -> bool {
        self.quality == Quality::Exact && self.shows == self.hour
    }

    pub(crate) fn rank(&self) -> (i32, u8) {
        let quality = match self.quality {
            Quality::Exact => 2,
            Quality::Coarse => 1,
            Quality::Beyond => 0,
        };
        (self.shows, quality)
    }

    fn picture(&self) -> bool {
        self.content.table().is_none_or(|state| state.missing.is_none())
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Answer {
    Reading(Reading),
    Nothing,
    Outside,
    Failed(String),
    Retried,
}

#[derive(Clone, Debug)]
pub(crate) struct Answered {
    pub hour: i32,
    pub answer: Answer,
    pub issued: u64,
}

impl Answered {
    pub(crate) fn is_final(&self) -> bool {
        match &self.answer {
            Answer::Reading(r) => r.is_final(),
            Answer::Outside => true,
            Answer::Nothing | Answer::Failed(_) | Answer::Retried => false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Verdict {
    Outside,
    NotRecorded(Reading),
}

#[derive(Clone, Debug)]
pub(crate) struct Final {
    pub hour: i32,
    pub generation: u64,
    pub verdict: Verdict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    pub hour: i32,
    pub serial: u64,
    pub issued: u64,
    pub shown: u64,
}

pub(crate) struct Source {
    instance: Instance,
    scope: Option<Scope>,
    progress: Progress,
    pub(crate) revision: u64,
    pub(crate) asked: Vec<Asked>,
    pub(crate) answers: Vec<Answered>,
    pub(crate) picture: Option<Reading>,
    pub(crate) verdict: Option<Final>,
    ahead: Vec<Reading>,
    late: u64,
    live: bool,
    quiet: bool,
    read: Option<(i32, i32, u64)>,
}

impl Source {
    fn new(instance: Instance, scope: Option<Scope>, late: u64) -> Self {
        Source { instance, scope, progress: Progress::default(), revision: 0, asked: Vec::new(), answers: Vec::new(), picture: None, verdict: None, ahead: Vec::new(), late, live: true, quiet: false, read: None }
    }

    #[cfg(test)]
    pub(crate) fn ahead(&self) -> &[Reading] {
        &self.ahead
    }

    fn answer(&self, hour: i32) -> Option<&Answered> {
        self.answers.iter().find(|a| a.hour == hour)
    }

    fn at(&self, slot: i32, hour: i32) -> i32 {
        let within = |h: &i32| (slot..=hour).contains(h);
        let answered = self.answers.iter().map(|a| a.hour).filter(within).max();
        answered.or_else(|| self.asked.iter().map(|a| a.hour).filter(within).max()).unwrap_or(hour)
    }

    fn needs(&self, hour: i32, wanted: bool) -> bool {
        if self.asked.iter().any(|a| a.hour == hour) {
            return false;
        }
        match self.answer(hour) {
            Some(a) if a.is_final() => false,
            Some(Answered { answer: Answer::Retried, .. }) => true,
            Some(a) => self.revision > a.issued,
            None => wanted,
        }
    }

    pub(crate) fn verdict_for(&self, hour: i32, generation: u64) -> Option<&Verdict> {
        self.verdict.as_ref().filter(|f| f.hour == hour && f.generation == generation).map(|f| &f.verdict)
    }

    fn presentable(&self, hour: i32, generation: u64) -> bool {
        self.verdict_for(hour, generation).is_some() || self.picture.as_ref().is_some_and(|r| r.generation == generation)
    }

    fn settle(&mut self, hour: i32, clock: i32, generation: u64, broken: bool) -> Vec<Reading> {
        let answer = self.answers.iter().find(|a| a.hour == hour);
        match answer.filter(|a| a.is_final()).map(|a| &a.answer) {
            Some(Answer::Reading(r)) if !r.picture() => self.verdict = Some(Final { hour, generation, verdict: Verdict::NotRecorded(r.clone()) }),
            Some(Answer::Outside) => self.verdict = Some(Final { hour, generation, verdict: Verdict::Outside }),
            _ => {}
        }
        let failed = broken || answer.is_some_and(|a| matches!(a.answer, Answer::Failed(_)));
        if failed || self.verdict_for(hour, generation).is_some() {
            self.picture.take_if(|r| r.generation != generation);
        }
        let (due, ahead): (Vec<Reading>, Vec<Reading>) = std::mem::take(&mut self.ahead).into_iter().partition(|r| r.shows <= clock);
        self.ahead = ahead;
        let Some(best) = due.iter().max_by_key(|r| r.rank()) else { return due };
        let better = match &self.picture {
            Some(r) if r.generation == generation => best.rank() > r.rank(),
            _ => true,
        };
        if better {
            self.picture = Some(best.clone());
        }
        due
    }
}

fn lookahead(grid: i32, stride: i32, position: f64, per_frame: f64, late: u64, last: i32, next: Option<i32>) -> Vec<i32> {
    let stride = i64::from(stride.max(1));
    let window = |hour: f64| i64::from(crate::cadence::on_grid(hour.min(f64::from(last)).floor() as i32, stride as i32));
    let (grid, last) = (i64::from(grid), i64::from(last));
    let farthest = position + late as f64 * per_frame;
    let count = (window(farthest) - grid) / stride;
    let mut out: Vec<i64> = next.map(i64::from).filter(|&n| n > grid && n <= last).into_iter().collect();
    if count <= AHEAD as i64 {
        out.extend((1..=count).map(|j| grid + j * stride));
    } else {
        let landings: Vec<i64> = (1..=late.min(AHEAD as u64)).map(|j| window(position + j as f64 * per_frame)).collect();
        for k in 0..AHEAD as i64 {
            for &landing in &landings {
                for hour in [landing - k * stride, landing + k * stride] {
                    if hour > grid && hour <= window(farthest) && !out.contains(&hour) && out.len() < AHEAD {
                        out.push(hour);
                    }
                }
            }
        }
    }
    if farthest >= last as f64 && last > grid && !out.contains(&last) {
        out.push(last);
    }
    out.sort_unstable();
    out.dedup();
    out.truncate(AHEAD);
    out.into_iter().filter_map(|h| i32::try_from(h).ok()).collect()
}

fn settled(source: &mut Source, damaged: &[Damage], extent: Option<timeline::Span>, cadence: Option<Cadence>, generation: u64) -> Vec<Reading> {
    let Some(c) = cadence else { return Vec::new() };
    let at = source.at(c.slot, c.hour);
    let broken = damaged.iter().any(|d| d.blocks(source, extent, at));
    source.settle(at, c.hour, generation, broken)
}

#[derive(Default)]
pub struct Engine {
    pub(crate) sources: Vec<Source>,
    generation: u64,
    cadence: Option<Cadence>,
    dropped: u64,
    shown: u64,
    reports: Vec<Damage>,
    damaged: Vec<Damage>,
    extent: Option<timeline::Span>,
    pace: Option<(f64, f64, u64)>,
    step: f64,
    floor: u64,
    motion: Option<(f64, bool, f64)>,
    serials: u64,
    wanted: Wanted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub body: Body,
    pub chip: TimeChip,
    pub now: Option<Content>,
    pub next: Option<Content>,
    pub hour: i32,
    pub next_hour: Option<i32>,
    pub at: i32,
    pub fraction: f32,
    pub progress: Option<Progress>,
    pub generation: Option<u64>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn source(&mut self, instance: Instance, scope: Option<Scope>) -> SourceId {
        if let Some(at) = self.sources.iter().position(|s| s.live && s.instance == instance && s.scope == scope) {
            return at;
        }
        let fresh = Source::new(instance, scope, self.floor);
        match self.sources.iter().position(|s| !s.live) {
            Some(at) => {
                self.sources[at] = fresh;
                at
            }
            None => {
                self.sources.push(fresh);
                self.sources.len() - 1
            }
        }
    }

    pub fn release(&mut self, source: SourceId) {
        let floor = self.floor;
        let source = &mut self.sources[source];
        source.live = false;
        source.asked.clear();
        source.answers.clear();
        source.ahead.clear();
        source.picture = None;
        source.verdict = None;
        source.late = floor;
    }

    pub(crate) fn quiet(&mut self, source: SourceId, quiet: bool) {
        self.sources[source].quiet = quiet;
    }

    pub(crate) fn held(&self, source: SourceId) -> Option<&Reading> {
        self.sources[source].picture.as_ref()
    }

    pub fn is_live(&self, source: SourceId) -> bool {
        self.sources[source].live
    }

    pub fn instance(&self, source: SourceId) -> &Instance {
        &self.sources[source].instance
    }

    pub fn scope(&self, source: SourceId) -> Option<Scope> {
        self.sources[source].scope
    }

    pub fn sources(&self) -> usize {
        self.sources.len()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn wanted(&self) -> Wanted {
        self.wanted.clone()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn cadence(&self) -> Option<Cadence> {
        self.cadence
    }

    pub fn presented(&mut self) {
        self.shown += 1;
    }

    pub fn set_late(&mut self, frames: u64) {
        self.floor = frames;
        for source in &mut self.sources {
            source.late = source.late.max(frames);
        }
    }

    pub fn set_extent(&mut self, extent: timeline::Span) {
        self.extent = Some(extent);
    }

    pub fn set_progress(&mut self, instance: &Instance, progress: Progress) {
        for source in self.sources.iter_mut().filter(|s| s.live && s.instance == *instance && s.progress != progress) {
            source.progress = progress;
            source.revision += 1;
        }
    }

    pub fn frame(&mut self, clock: &Clock) -> Frame {
        if clock.generation != self.generation {
            self.generation = clock.generation;
            self.wanted.0.store(clock.generation, Ordering::Release);
            for source in &mut self.sources {
                source.asked.clear();
                source.answers.clear();
                source.ahead.clear();
                source.late = self.floor;
            }
        }
        let moved = match self.pace {
            Some((position, speed, generation)) if speed == clock.speed && generation == clock.generation => clock.position - position,
            _ => {
                self.step = 0.0;
                0.0
            }
        };
        self.step = self.step.max(moved);
        self.pace = clock.playing.then_some((clock.position, clock.speed, clock.generation));
        let motion = (clock.speed, clock.playing, clock.frame_rate);
        let changed = self.motion.replace(motion).is_some_and(|m| m != motion);
        let per_frame = if clock.playing && clock.frame_rate > 0.0 { (clock.speed / clock.frame_rate).max(self.step) } else { 0.0 };
        let mut cadence = cadence(clock);
        if let Some(extent) = self.extent
            && clock.playing
            && cadence.hour >= extent.last()
        {
            let hour = extent.last();
            cadence = Cadence { stride: 1, hour, slot: hour, next: None, fraction: 0.0 };
        }
        if let Some(extent) = self.extent {
            cadence.slot = cadence.slot.max(extent.first()).min(cadence.hour);
        }
        self.cadence = Some(cadence);
        let generation = self.generation;
        let grid = crate::cadence::on_grid(cadence.hour, cadence.stride);
        let last = self.extent.map_or(i32::MAX, |e| e.last());
        let kept = cadence.slot.min(last);
        let shown = self.shown;
        let mut out = Frame { damaged: std::mem::take(&mut self.reports), ..Frame::default() };
        let (damaged, extent) = (&self.damaged, self.extent);
        for (id, source) in self.sources.iter_mut().enumerate().filter(|(_, s)| s.live) {
            let at = source.at(cadence.slot, cadence.hour);
            let failed = damaged.iter().any(|d| d.blocks(source, extent, at));
            out.due.extend(source.settle(at, cadence.hour, generation, failed).into_iter().map(|r| (id, r)));
            let unanswered = source.asked.iter().filter(|a| a.hour < kept).map(|a| shown - a.shown + 1).max();
            source.late = source.late.max(unanswered.unwrap_or(0));
            let slot = Some((grid, cadence.stride, generation));
            let wanted = source.read != slot || !source.presentable(at, generation);
            let ahead = if clock.playing { lookahead(grid, cadence.stride, clock.position, per_frame, source.late, last, cadence.next) } else { Vec::new() };
            let held = |hour: i32| hour >= kept && (!changed || hour <= cadence.hour);
            source.answers.retain(|a| held(a.hour));
            source.verdict.take_if(|f| !held(f.hour));
            source.asked.retain(|a| held(a.hour));
            source.ahead.retain(|r| held(r.hour));
            if source.quiet {
                continue;
            }
            source.read = slot;
            let mut asking = Vec::new();
            for (hour, wanted) in std::iter::once((at, wanted)).chain(ahead.into_iter().map(|h| (h, true))) {
                if !damaged.iter().any(|d| d.blocks(source, extent, hour)) && source.needs(hour, wanted) {
                    self.serials += 1;
                    source.asked.push(Asked { hour, serial: self.serials, issued: source.revision, shown });
                    asking.push(Request { source: id, hour, generation, serial: self.serials, window: source.scope });
                }
            }
            if source.asked.len() > AHEAD + 1 {
                source.asked.sort_unstable_by_key(|a| a.hour);
                source.asked.truncate(AHEAD + 1);
            }
            out.requests.extend(asking.into_iter().filter(|r| source.asked.iter().any(|a| a.serial == r.serial)));
        }
        out
    }

    pub fn retry(&mut self, source: SourceId) -> bool {
        let source = &mut self.sources[source];
        let mut cleared = false;
        for a in source.answers.iter_mut().filter(|a| matches!(a.answer, Answer::Failed(_))) {
            a.answer = Answer::Retried;
            cleared = true;
        }
        if cleared {
            source.asked.clear();
        }
        cleared
    }

    pub fn repaired(&mut self, damage: &Damage) {
        self.damaged.retain(|d| d != damage);
        for source in self.sources.iter_mut().filter(|s| s.live && s.instance == damage.instance) {
            source.asked.clear();
            source.read = None;
        }
    }

    pub fn deliver(&mut self, delivery: Delivery) -> Delivered {
        let Delivery { request, found } = delivery;
        let generation = self.generation;
        let cadence = self.cadence;
        let Some(source) = self.sources.get_mut(request.source) else {
            self.dropped += 1;
            return Delivered::Dropped;
        };
        let Some(at) = source.asked.iter().position(|a| a.serial == request.serial && a.hour == request.hour) else {
            self.dropped += 1;
            return Delivered::Dropped;
        };
        let asked = source.asked.swap_remove(at);
        source.late = source.late.max(self.shown - asked.shown);
        let answer = match found {
            Found::Reading { shows, quality, content } => Answer::Reading(Reading { hour: request.hour, shows, quality, content, generation }),
            Found::Nothing => Answer::Nothing,
            Found::Outside => Answer::Outside,
            Found::Failed(why) => Answer::Failed(why),
            Found::Damaged(chunk) => {
                let damage = Damage { instance: source.instance.clone(), chunk };
                if !self.damaged.contains(&damage) {
                    self.damaged.push(damage.clone());
                    self.reports.push(damage);
                }
                return Delivered::Taken(settled(source, &self.damaged, self.extent, cadence, generation));
            }
        };
        if let Answer::Reading(r) = &answer
            && r.picture()
        {
            source.ahead.push(r.clone());
        }
        source.answers.retain(|a| a.hour != request.hour);
        source.answers.push(Answered { hour: request.hour, answer, issued: asked.issued });
        Delivered::Taken(settled(source, &self.damaged, self.extent, cadence, generation))
    }

    pub fn decide(&self, source: SourceId, playing: bool) -> Decision {
        let source = &self.sources[source];
        let cadence = self.cadence.unwrap_or(Cadence { stride: 1, hour: 0, slot: 0, next: None, fraction: 0.0 });
        let (hour, generation) = (source.at(cadence.slot, cadence.hour), self.generation);
        let failed = |why: String| widget_core::body::Failure { reason: Some(why.clone()), detail: why };
        let waiting = Decision {
            body: Body::Waiting,
            chip: TimeChip::Reading { hour, spinner: true },
            now: None,
            next: None,
            hour,
            next_hour: None,
            at: hour,
            fraction: 0.0,
            progress: Some(source.progress),
            generation: None,
        };
        if let Some(damage) = self.damaged.iter().filter(|d| d.blocks(source, self.extent, hour)).min_by_key(|d| d.chunk.first()) {
            return Decision { body: Body::Failed { failure: failed(damage.named()), retry: widget_core::body::Retry::Local }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, generation: Some(generation), ..waiting };
        }
        match source.verdict_for(hour, generation) {
            Some(Verdict::Outside) => {
                return Decision { body: Body::OutsideRecording { covers: None }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, generation: Some(generation), ..waiting };
            }
            Some(Verdict::NotRecorded(r)) => {
                let body = Body::NotRecorded { reason: r.content.missing(), span: None };
                return Decision { body, chip: TimeChip::Live { playing }, progress: None, generation: Some(generation), ..waiting };
            }
            None => {}
        }
        match &source.picture {
            Some(r) if r.generation == generation && r.is_final() && r.hour == hour => {
                let next = cadence.next.and_then(|n| source.answer(n)).and_then(|a| match &a.answer {
                    Answer::Reading(n) if n.is_final() && n.picture() => Some(n),
                    _ => None,
                });
                return Decision {
                    body: Body::Picture,
                    chip: TimeChip::Live { playing },
                    now: Some(r.content.clone()),
                    next: next.map(|n| n.content.clone()),
                    next_hour: next.map(|n| n.hour),
                    fraction: if next.is_some() { cadence.fraction } else { 0.0 },
                    progress: None,
                    generation: Some(generation),
                    ..waiting
                };
            }
            _ => {}
        }
        if let Some(Answered { answer: Answer::Failed(why), .. }) = source.answer(hour) {
            return Decision { body: Body::Failed { failure: failed(why.clone()), retry: widget_core::body::Retry::Local }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, generation: Some(generation), ..waiting };
        }
        if let Some(r) = &source.picture {
            return Decision {
                body: Body::Held { since: r.shows },
                chip: TimeChip::Held { hour: r.shows },
                now: Some(r.content.clone()),
                hour: r.shows,
                generation: Some(r.generation),
                ..waiting
            };
        }
        if source.answer(hour).is_some_and(|a| !matches!(a.answer, Answer::Retried)) {
            return waiting;
        }
        Decision { body: Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false }, progress: None, ..waiting }
    }
}
