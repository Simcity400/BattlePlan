use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use dataset::{Instance, State};
use timeline::Quality;
use views::{Scope, Slice};
use widget_core::{Body, TimeChip};

use crate::cadence::{Cadence, Clock, cadence};
use crate::live::Gap;

pub type SourceId = usize;

pub const AHEAD: usize = 16;
pub const PINNED_OUTSIDE: &str = "The pinned moment is not in this campaign";
const RANGE_ORDER: &str = "A date range ends after it starts.";
pub const UNPOSED: &str = "This widget was given no hour for the export frame";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeBind {
    #[default]
    Follow,
    Campaign,
    Pin(i32),
    Range { from: i32, to: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub hour: i32,
    pub next: Option<i32>,
    pub fraction: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Gap { first: i32, last: i32 },
    Outside { first: i32, last: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Posed {
    At(Pose),
    Absent { hour: i32, missing: Missing },
}

impl Posed {
    pub fn hour(&self) -> i32 {
        match self {
            Posed::At(pose) => pose.hour,
            Posed::Absent { hour, .. } => *hour,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exact {
    Waiting(i32),
    Failed(String),
    Settled { next: bool },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Request {
    pub source: SourceId,
    pub hour: i32,
    pub generation: u64,
    pub serial: u64,
    pub window: Option<Scope>,
}

#[derive(Clone, Debug, Default)]
pub struct Wanted(Arc<Mutex<HashSet<u64>>>);

impl Wanted {
    pub fn of(serials: impl IntoIterator<Item = u64>) -> Self {
        let wanted = Self::default();
        wanted.set(serials);
        wanted
    }

    pub fn wants(&self, request: &Request) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).contains(&request.serial)
    }

    fn set(&self, serials: impl IntoIterator<Item = u64>) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.clear();
        held.extend(serials);
    }

    fn drop_serial(&self, serial: u64) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&serial);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub hours_baked: u64,
    pub hours: u64,
    pub days_baked: u64,
    pub days: u64,
    pub revision: u64,
}

impl Progress {
    pub fn hourly(&self) -> f64 {
        share(self.hours_baked, self.hours)
    }

    pub fn daily(&self) -> f64 {
        share(self.days_baked, self.days)
    }

    pub fn complete(&self) -> bool {
        self.hours_baked >= self.hours && self.days_baked >= self.days
    }

    pub fn percents(&self) -> String {
        format!("{}% hourly, {}% daily", whole_percent(self.hours_baked, self.hours), whole_percent(self.days_baked, self.days))
    }
}

fn whole_percent(part: u64, whole: u64) -> u64 {
    if whole == 0 { 0 } else { u64::try_from(u128::from(part.min(whole)) * 100 / u128::from(whole)).unwrap_or(100) }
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
    Gap(Gap),
    Failed(String),
    NotOverTime(String),
    NotShown(String),
    Damaged { chunk: timeline::Span, why: String, bake: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    pub instance: Instance,
    pub chunk: timeline::Span,
}

impl Damage {
    fn blocks(&self, source: &Source, extent: Option<timeline::Span>, hour: i32) -> bool {
        let (first, last) = match (&source.scope, extent) {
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

#[derive(Clone, Debug)]
struct Broken {
    damage: Damage,
    why: String,
    bake: u64,
    settled: bool,
    asking: bool,
}

impl Broken {
    fn blocks(&self, source: &Source, extent: Option<timeline::Span>, hour: i32) -> bool {
        !self.asking && self.damage.blocks(source, extent, hour)
    }

    fn failure(&self) -> widget_core::body::Failure {
        let named = self.damage.named();
        let detail = if self.settled { format!("{named} It was baked again and reads with the same damage ({}), so it is not baked again until you retry.", self.why) } else { named.clone() };
        widget_core::body::Failure { reason: Some(named), detail }
    }
}

fn blocking<'a>(broken: &'a [Broken], source: &'a Source, extent: Option<timeline::Span>, hour: i32) -> impl Iterator<Item = &'a Broken> + 'a {
    broken.iter().filter(move |b| b.blocks(source, extent, hour))
}

fn gapped(gap: &Gap) -> Body {
    Body::NotRecorded { reason: Some(gap.reason.to_string()), span: Some(widget_core::body::Span { first: gap.first, last: gap.last }) }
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
    pub(crate) fn is_exact(&self) -> bool {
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
    Gap(Gap),
    Failed(String),
    NotOverTime(String),
    NotShown(String),
    Damaged(Damage),
    Retried,
}

#[derive(Clone, Debug)]
pub(crate) struct Answered {
    pub hour: i32,
    pub answer: Answer,
    pub issued: u64,
}

#[derive(Clone, Debug)]
pub(crate) enum Verdict {
    Outside,
    Gap(Gap),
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
    id: SourceId,
    instance: Instance,
    scope: Option<Scope>,
    bind: TimeBind,
    progress: Progress,
    waiting: Option<Arc<str>>,
    pub(crate) revision: u64,
    pub(crate) asked: Vec<Asked>,
    stale: Vec<(Asked, u64)>,
    taken: u64,
    took_late: Option<(u64, i32)>,
    pub(crate) answers: Vec<Answered>,
    pub(crate) picture: Option<Reading>,
    pub(crate) verdict: Option<Final>,
    ahead: Vec<Reading>,
    late: u64,
    quiet: bool,
    read: Option<(i32, i32, u64)>,
    posed: Option<Posed>,
}

impl Source {
    fn new(id: SourceId, instance: Instance, scope: Option<Scope>, bind: TimeBind, late: u64) -> Self {
        Source { id, instance, scope, bind, progress: Progress::default(), waiting: None, revision: 0, asked: Vec::new(), stale: Vec::new(), taken: 0, took_late: None, answers: Vec::new(), picture: None, verdict: None, ahead: Vec::new(), late, quiet: false, read: None, posed: None }
    }

    fn fixed_target(&self, extent: Option<timeline::Span>) -> Option<i32> {
        match self.bind {
            TimeBind::Follow => None,
            TimeBind::Campaign => extent.map(|e| e.last()),
            TimeBind::Pin(h) => match extent {
                Some(e) if !e.contains(h) => None,
                _ => Some(h),
            },
            TimeBind::Range { from, to } => {
                if from > to {
                    return None;
                }
                match extent {
                    Some(e) if to < e.first() || from > e.last() => None,
                    Some(e) => Some(to.min(e.last())),
                    None => Some(to),
                }
            }
        }
    }

    fn fixed_chip(&self, extent: Option<timeline::Span>) -> TimeChip {
        match self.bind {
            TimeBind::Follow => TimeChip::Live { playing: false },
            TimeBind::Campaign => TimeChip::Campaign,
            TimeBind::Pin(h) => {
                let valid = extent.is_none_or(|e| e.contains(h));
                TimeChip::Pinned { hour: valid.then_some(h) }
            }
            TimeBind::Range { from, to } => TimeChip::Range { span: (from <= to).then_some((from, to)) },
        }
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
        match answer.map(|a| &a.answer) {
            Some(Answer::Reading(r)) if r.is_exact() && !r.picture() => self.verdict = Some(Final { hour, generation, verdict: Verdict::NotRecorded(r.clone()) }),
            Some(Answer::Outside) => self.verdict = Some(Final { hour, generation, verdict: Verdict::Outside }),
            Some(Answer::Gap(gap)) => self.verdict = Some(Final { hour, generation, verdict: Verdict::Gap(gap.clone()) }),
            Some(_) => {
                self.verdict.take_if(|f| f.hour == hour && f.generation == generation);
            }
            None => {}
        }
        let failed = broken || answer.is_some_and(|a| matches!(a.answer, Answer::Failed(_) | Answer::NotOverTime(_) | Answer::NotShown(_) | Answer::Damaged(_)));
        if (failed || self.verdict_for(hour, generation).is_some())
            && let Some(old) = self.picture.take_if(|r| r.generation != generation)
        {
            crate::retire::drop_bg(old);
        }
        if let Some(later) = self.picture.take_if(|r| r.generation == generation && r.shows > clock) {
            self.ahead.push(later);
        }
        let (due, ahead): (Vec<Reading>, Vec<Reading>) = std::mem::take(&mut self.ahead).into_iter().partition(|r| r.shows <= clock);
        self.ahead = ahead;
        let Some(best) = due.iter().max_by_key(|r| r.rank()) else { return due };
        let better = match &self.picture {
            Some(r) if r.generation == generation => best.rank() > r.rank() || (best.rank() == r.rank() && best.hour == r.hour),
            _ => true,
        };
        if better
            && let Some(old) = self.picture.replace(best.clone())
        {
            crate::retire::drop_bg(old);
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

const STALE_KEPT: usize = 2 * (AHEAD + 1);

fn late(source: &mut Source, request: &Request, found: Found, generation: u64) -> bool {
    let Some(at) = source.stale.iter().position(|(a, _)| a.serial == request.serial && a.hour == request.hour) else {
        crate::retire::drop_bg(found);
        return false;
    };
    let (asked, left) = source.stale[at];
    source.stale.retain(|(a, _)| a.serial > asked.serial);
    let Found::Reading { shows, quality, content } = found else {
        return false;
    };
    let reading = Reading { hour: request.hour, shows, quality, content, generation: left };
    let current = source.picture.as_ref().is_some_and(|r| r.generation == generation);
    if current || asked.serial <= source.taken || !reading.is_exact() || !reading.picture() {
        crate::retire::drop_bg(reading);
        return false;
    }
    source.taken = asked.serial;
    source.took_late = Some((left, reading.shows));
    if let Some(old) = source.picture.replace(reading) {
        crate::retire::drop_bg(old);
    }
    true
}

fn settled(source: &mut Source, broken: &[Broken], extent: Option<timeline::Span>, cadence: Option<Cadence>, generation: u64) -> Vec<Reading> {
    if let Some(posed) = source.posed {
        let generation = if source.bind == TimeBind::Follow { generation } else { 0 };
        return source.settle(posed.hour(), posed.hour(), generation, false);
    }
    if source.bind != TimeBind::Follow {
        let Some(at) = source.fixed_target(extent) else { return Vec::new() };
        let failed = blocking(broken, source, extent, at).next().is_some();
        return source.settle(at, at, 0, failed);
    }
    let Some(c) = cadence else { return Vec::new() };
    let at = source.at(c.slot, c.hour);
    let failed = blocking(broken, source, extent, at).next().is_some();
    source.settle(at, c.hour, generation, failed)
}

#[derive(Default)]
pub struct Engine {
    pub(crate) sources: Vec<Source>,
    next: SourceId,
    generation: u64,
    cadence: Option<Cadence>,
    dropped: u64,
    shown: u64,
    reports: Vec<Damage>,
    broken: Vec<Broken>,
    extent: Option<timeline::Span>,
    pace: Option<(f64, f64, u64)>,
    step: f64,
    floor: u64,
    motion: Option<(f64, bool, f64)>,
    serials: u64,
    wanted: Wanted,
    outside: bool,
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
    pub waiting: Option<Arc<str>>,
    pub generation: Option<u64>,
    pub behind: bool,
    pub playback: Option<i32>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    fn index(&self, source: SourceId) -> Option<usize> {
        self.sources.binary_search_by_key(&source, |s| s.id).ok()
    }

    fn get(&self, source: SourceId) -> &Source {
        let at = self.index(source).unwrap_or_else(|| panic!("source {source} is not live"));
        &self.sources[at]
    }

    fn get_mut(&mut self, source: SourceId) -> &mut Source {
        let at = self.index(source).unwrap_or_else(|| panic!("source {source} is not live"));
        &mut self.sources[at]
    }

    fn publish(&self) {
        self.wanted.set(self.sources.iter().flat_map(|s| s.asked.iter().map(|a| a.serial)));
    }

    pub fn source(&mut self, instance: Instance, scope: Option<Scope>) -> SourceId {
        self.source_bound(instance, scope, TimeBind::Follow)
    }

    pub fn source_bound(&mut self, instance: Instance, scope: Option<Scope>, bind: TimeBind) -> SourceId {
        if let Some(live) = self.sources.iter().find(|s| s.instance == instance && s.scope == scope && s.bind == bind) {
            return live.id;
        }
        let id = self.next;
        self.next += 1;
        self.sources.push(Source::new(id, instance, scope, bind, self.floor));
        id
    }

    pub fn release(&mut self, source: SourceId) {
        if let Some(at) = self.index(source) {
            self.sources.remove(at);
            self.publish();
        }
    }

    pub(crate) fn quiet(&mut self, source: SourceId, quiet: bool) {
        self.get_mut(source).quiet = quiet;
    }

    #[cfg(test)]
    pub(crate) fn is_quiet(&self, source: SourceId) -> bool {
        self.get(source).quiet
    }

    pub(crate) fn held(&self, source: SourceId) -> Option<&Reading> {
        self.get(source).picture.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn damaged_units(&self) -> usize {
        self.broken.len()
    }

    pub fn is_live(&self, source: SourceId) -> bool {
        self.index(source).is_some()
    }

    pub fn live(&self) -> impl Iterator<Item = SourceId> + '_ {
        self.sources.iter().map(|s| s.id)
    }

    pub fn instance(&self, source: SourceId) -> &Instance {
        &self.get(source).instance
    }

    pub fn scope(&self, source: SourceId) -> Option<Scope> {
        self.get(source).scope.clone()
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

    pub fn set_outside(&mut self, outside: bool) {
        self.outside = outside;
    }

    pub fn outside(&self) -> bool {
        self.outside
    }

    pub fn set_extent(&mut self, extent: timeline::Span) {
        self.extent = Some(extent);
    }

    pub fn set_progress(&mut self, instance: &Instance, progress: Progress) {
        for source in self.sources.iter_mut().filter(|s| s.instance == *instance && s.progress != progress) {
            source.progress = progress;
            source.revision += 1;
        }
    }

    pub fn set_waiting(&mut self, instance: &Instance, why: Option<Arc<str>>) {
        for source in self.sources.iter_mut().filter(|s| s.instance == *instance && s.waiting != why) {
            source.waiting.clone_from(&why);
        }
    }

    pub fn frame(&mut self, clock: &Clock) -> Frame {
        if clock.generation != self.generation {
            let left = std::mem::replace(&mut self.generation, clock.generation);
            let mut retired_answers = Vec::new();
            let mut retired_ahead = Vec::new();
            for source in &mut self.sources {
                if source.bind != TimeBind::Follow {
                    continue;
                }
                source.stale.extend(source.asked.drain(..).map(|asked| (asked, left)));
                let over = source.stale.len().saturating_sub(STALE_KEPT);
                source.stale.drain(..over);
                retired_answers.append(&mut source.answers);
                retired_ahead.append(&mut source.ahead);
                source.late = self.floor;
            }
            if !retired_answers.is_empty() || !retired_ahead.is_empty() {
                crate::retire::drop_bg((retired_answers, retired_ahead));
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
        let mut retired_answers = Vec::new();
        let mut retired_ahead = Vec::new();
        let mut retired_verdicts = Vec::new();
        let (broken, extent) = (&self.broken, self.extent);
        for source in &mut self.sources {
            let id = source.id;
            if source.bind != TimeBind::Follow {
                let Some(at) = source.fixed_target(extent) else {
                    retired_answers.append(&mut source.answers);
                    source.asked.clear();
                    retired_ahead.append(&mut source.ahead);
                    continue;
                };
                let failed = blocking(broken, source, extent, at).next().is_some();
                out.due.extend(source.settle(at, at, 0, failed).into_iter().map(|r| (id, r)));
                let mut i = 0;
                while i < source.answers.len() {
                    if source.answers[i].hour != at {
                        retired_answers.push(source.answers.swap_remove(i));
                    } else {
                        i += 1;
                    }
                }
                if let Some(old) = source.verdict.take_if(|f| f.hour != at) {
                    retired_verdicts.push(old);
                }
                source.asked.retain(|a| a.hour == at);
                let mut j = 0;
                while j < source.ahead.len() {
                    if source.ahead[j].hour != at {
                        retired_ahead.push(source.ahead.swap_remove(j));
                    } else {
                        j += 1;
                    }
                }
                if source.quiet {
                    continue;
                }
                let wanted = !source.presentable(at, 0);
                if blocking(broken, source, extent, at).next().is_none() && source.needs(at, wanted) {
                    self.serials += 1;
                    source.asked.push(Asked { hour: at, serial: self.serials, issued: source.revision, shown });
                    out.requests.push(Request { source: id, hour: at, generation: 0, serial: self.serials, window: source.scope.clone() });
                }
                continue;
            }
            if self.outside {
                source.asked.clear();
                retired_ahead.append(&mut source.ahead);
                continue;
            }
            let at = source.at(cadence.slot, cadence.hour);
            let failed = blocking(broken, source, extent, at).next().is_some();
            if failed {
                source.stale.clear();
            }
            out.due.extend(source.settle(at, cadence.hour, generation, failed).into_iter().map(|r| (id, r)));
            let unanswered = source.asked.iter().filter(|a| a.hour < kept).map(|a| shown - a.shown + 1).max();
            source.late = source.late.max(unanswered.unwrap_or(0));
            let slot = Some((grid, cadence.stride, generation));
            let wanted = source.read != slot || !source.presentable(at, generation);
            let ahead = if clock.playing { lookahead(grid, cadence.stride, clock.position, per_frame, source.late, last, cadence.next) } else { Vec::new() };
            let held = |hour: i32| hour >= kept && (!changed || hour <= cadence.hour);
            let mut i = 0;
            while i < source.answers.len() {
                if !held(source.answers[i].hour) {
                    retired_answers.push(source.answers.swap_remove(i));
                } else {
                    i += 1;
                }
            }
            if let Some(old) = source.verdict.take_if(|f| !held(f.hour)) {
                retired_verdicts.push(old);
            }
            source.asked.retain(|a| held(a.hour));
            let mut j = 0;
            while j < source.ahead.len() {
                if !held(source.ahead[j].hour) {
                    retired_ahead.push(source.ahead.swap_remove(j));
                } else {
                    j += 1;
                }
            }
            if source.quiet {
                continue;
            }
            source.read = slot;
            let mut asking = Vec::new();
            for (hour, wanted) in std::iter::once((at, wanted)).chain(ahead.into_iter().map(|h| (h, true))) {
                if blocking(broken, source, extent, hour).next().is_none() && source.needs(hour, wanted) {
                    self.serials += 1;
                    source.asked.push(Asked { hour, serial: self.serials, issued: source.revision, shown });
                    asking.push(Request { source: id, hour, generation, serial: self.serials, window: source.scope.clone() });
                }
            }
            if source.asked.len() > AHEAD + 1 {
                source.asked.sort_unstable_by_key(|a| a.hour);
                source.asked.truncate(AHEAD + 1);
            }
            out.requests.extend(asking.into_iter().filter(|r| source.asked.iter().any(|a| a.serial == r.serial)));
        }
        if !retired_answers.is_empty() || !retired_ahead.is_empty() || !retired_verdicts.is_empty() {
            crate::retire::drop_bg((retired_answers, retired_ahead, retired_verdicts));
        }
        self.publish();
        out
    }

    pub fn exact(&mut self, posed: &[(SourceId, Posed)], generation: u64) -> Vec<Request> {
        let moved = generation != self.generation;
        self.generation = generation;
        self.cadence = None;
        let mut out = Vec::new();
        for source in &mut self.sources {
            source.stale.clear();
            if moved {
                source.asked.clear();
                source.answers.clear();
                source.ahead.clear();
                source.picture = None;
                source.verdict = None;
            }
            source.posed = posed.iter().find(|(id, _)| *id == source.id).map(|(_, posed)| *posed);
            let hours: Vec<i32> = match source.posed {
                Some(Posed::At(pose)) => std::iter::once(pose.hour).chain(pose.next).collect(),
                Some(Posed::Absent { .. }) | None => Vec::new(),
            };
            source.answers.retain(|a| hours.contains(&a.hour));
            source.asked.retain(|a| hours.contains(&a.hour));
            source.ahead.retain(|r| hours.contains(&r.hour));
            let Some(Posed::At(pose)) = source.posed else {
                source.picture = None;
                source.verdict = None;
                continue;
            };
            let at = if source.bind == TimeBind::Follow { generation } else { 0 };
            source.verdict.take_if(|f| f.hour != pose.hour || f.generation != at);
            source.picture.take_if(|r| r.hour != pose.hour || r.generation != at);
            source.settle(pose.hour, pose.hour, at, false);
            for hour in hours {
                if source.needs(hour, true) {
                    self.serials += 1;
                    source.asked.push(Asked { hour, serial: self.serials, issued: source.revision, shown: self.shown });
                    out.push(Request { source: source.id, hour, generation: at, serial: self.serials, window: source.scope.clone() });
                }
            }
        }
        self.publish();
        out
    }

    pub fn absent(&mut self, request: &Request, missing: Missing) -> bool {
        let Some(index) = self.index(request.source) else { return false };
        let source = &mut self.sources[index];
        let Some(at) = source.asked.iter().position(|a| a.serial == request.serial && a.hour == request.hour) else { return false };
        let asked = source.asked.swap_remove(at);
        self.wanted.drop_serial(asked.serial);
        source.answers.retain(|a| a.hour != request.hour);
        source.answers.push(Answered { hour: request.hour, answer: Answer::Outside, issued: asked.issued });
        if source.posed.is_some_and(|posed| posed.hour() == request.hour) {
            source.posed = Some(Posed::Absent { hour: request.hour, missing });
            source.picture = None;
        }
        true
    }

    pub fn exactly(&self, source: SourceId) -> Exact {
        let source = self.get(source);
        let generation = if source.bind == TimeBind::Follow { self.generation } else { 0 };
        let pose = match source.posed {
            Some(Posed::At(pose)) => pose,
            Some(Posed::Absent { .. }) => return Exact::Settled { next: false },
            None => return Exact::Failed(UNPOSED.to_owned()),
        };
        let read = |hour: i32| match source.answer(hour).map(|a| &a.answer) {
            None | Some(Answer::Retried | Answer::Nothing) => Err(Exact::Waiting(hour)),
            Some(Answer::Failed(why)) => Err(Exact::Failed(why.clone())),
            Some(Answer::Damaged(damage)) => Err(Exact::Failed(damage.named())),
            Some(Answer::Outside | Answer::Gap(_) | Answer::NotOverTime(_) | Answer::NotShown(_)) => Ok(false),
            Some(Answer::Reading(r)) if !r.is_exact() || r.generation != generation => Err(Exact::Waiting(hour)),
            Some(Answer::Reading(r)) => Ok(r.picture()),
        };
        let shown = match read(pose.hour) {
            Ok(shown) => shown,
            Err(state) => return state,
        };
        if shown && !source.picture.as_ref().is_some_and(|r| r.hour == pose.hour && r.generation == generation) {
            return Exact::Waiting(pose.hour);
        }
        match pose.next.filter(|_| shown).map(read) {
            None => Exact::Settled { next: false },
            Some(Ok(next)) => Exact::Settled { next },
            Some(Err(state)) => state,
        }
    }

    pub fn retry(&mut self, source: SourceId) -> bool {
        let at = self.index(source).unwrap_or_else(|| panic!("source {source} is not live"));
        let instance = self.sources[at].instance.clone();
        let settled: Vec<Damage> = self.broken.iter().filter(|b| b.settled && b.damage.instance == instance).map(|b| b.damage.clone()).collect();
        self.broken.retain(|b| !settled.contains(&b.damage));
        let unsettled = !settled.is_empty();
        let source = &mut self.sources[at];
        let mut cleared = false;
        for a in source.answers.iter_mut() {
            match &a.answer {
                Answer::Failed(_) => cleared = true,
                Answer::Damaged(damage) if settled.contains(damage) => {}
                _ => continue,
            }
            a.answer = Answer::Retried;
        }
        if cleared || unsettled {
            source.asked.clear();
            source.stale.clear();
            source.read = None;
            self.publish();
        }
        cleared || unsettled
    }

    pub fn repaired(&mut self, damage: &Damage) {
        self.ask_again(|d| d == damage);
    }

    pub fn bake_ended(&mut self) {
        self.ask_again(|_| true);
    }

    fn ask_again(&mut self, chosen: impl Fn(&Damage) -> bool) {
        for broken in self.broken.iter_mut().filter(|b| chosen(&b.damage)) {
            broken.asking = true;
        }
        for source in &mut self.sources {
            if !self.broken.iter().any(|b| b.damage.instance == source.instance && chosen(&b.damage)) {
                continue;
            }
            source.asked.clear();
            source.stale.clear();
            source.read = None;
            for a in source.answers.iter_mut().filter(|a| matches!(&a.answer, Answer::Damaged(d) if chosen(d))) {
                a.answer = Answer::Retried;
            }
        }
        self.publish();
    }

    pub fn deliver(&mut self, delivery: Delivery) -> Delivered {
        let Delivery { request, found } = delivery;
        let generation = self.generation;
        let cadence = self.cadence;
        let extent = self.extent;
        let Some(index) = self.index(request.source) else {
            self.dropped += 1;
            crate::retire::drop_bg(found);
            return Delivered::Dropped;
        };
        let source = &mut self.sources[index];
        let Some(at) = source.asked.iter().position(|a| a.serial == request.serial && a.hour == request.hour) else {
            let blocked = cadence.is_some_and(|c| blocking(&self.broken, source, extent, source.at(c.slot, c.hour)).next().is_some());
            if !blocked && late(source, &request, found, generation) {
                return Delivered::Taken(Vec::new());
            }
            self.dropped += 1;
            return Delivered::Dropped;
        };
        let asked = source.asked.swap_remove(at);
        source.taken = source.taken.max(asked.serial);
        self.wanted.drop_serial(asked.serial);
        source.late = source.late.max(self.shown - asked.shown);
        let source_gen = if source.bind == TimeBind::Follow { generation } else { 0 };
        let answer = match found {
            Found::Reading { shows, quality, content } => {
                let shown = |b: &Broken| shows >= b.damage.chunk.last() && if source.scope.is_some() { b.damage.blocks(source, extent, request.hour) } else { b.damage.chunk.contains(shows) };
                self.broken.retain(|b| !(b.asking && shown(b)));
                Answer::Reading(Reading { hour: request.hour, shows, quality, content, generation: source_gen })
            }
            Found::Nothing => Answer::Nothing,
            Found::Outside => Answer::Outside,
            Found::Gap(gap) => Answer::Gap(gap),
            Found::Failed(why) => Answer::Failed(why),
            Found::NotOverTime(detail) => Answer::NotOverTime(detail),
            Found::NotShown(detail) => Answer::NotShown(detail),
            Found::Damaged { chunk, why, bake } => {
                let damage = Damage { instance: source.instance.clone(), chunk };
                match self.broken.iter_mut().find(|b| b.damage == damage) {
                    None => {
                        self.broken.push(Broken { damage: damage.clone(), why, bake, settled: false, asking: false });
                        self.reports.push(damage.clone());
                    }
                    Some(b) if b.why != why => {
                        let asked = b.asking;
                        *b = Broken { damage: damage.clone(), why, bake: bake.max(b.bake), settled: false, asking: false };
                        if asked {
                            self.reports.push(damage.clone());
                        }
                    }
                    Some(b) => {
                        b.settled |= bake > b.bake;
                        b.bake = b.bake.max(bake);
                        b.asking = false;
                    }
                }
                if damage.blocks(source, extent, request.hour) {
                    return Delivered::Taken(settled(source, &self.broken, extent, cadence, generation));
                }
                Answer::Damaged(damage)
            }
        };
        if let Answer::Reading(r) = &answer
            && r.picture()
        {
            source.ahead.push(r.clone());
        }
        if source.answers.iter().any(|a| a.hour == request.hour) {
            let mut removed = Vec::new();
            let mut i = 0;
            while i < source.answers.len() {
                if source.answers[i].hour == request.hour {
                    removed.push(source.answers.swap_remove(i));
                } else {
                    i += 1;
                }
            }
            if !removed.is_empty() {
                crate::retire::drop_bg(removed);
            }
        }
        source.answers.push(Answered { hour: request.hour, answer, issued: asked.issued });
        Delivered::Taken(settled(source, &self.broken, extent, cadence, generation))
    }

    fn failure(&self, damage: &Damage) -> widget_core::body::Failure {
        self.broken.iter().find(|b| b.damage == *damage).map_or_else(|| widget_core::body::Failure { reason: Some(damage.named()), detail: damage.named() }, Broken::failure)
    }

    pub fn decide(&self, source: SourceId, playing: bool) -> Decision {
        let source = self.get(source);
        if let Some(posed) = source.posed {
            return self.decide_posed(source, posed, playing);
        }
        if source.bind != TimeBind::Follow {
            return self.decide_fixed(source);
        }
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
            waiting: source.waiting.clone(),
            generation: None,
            behind: false,
            playback: None,
        };
        if self.outside {
            return Decision { body: Body::Unavailable { message: widget_core::missing::DASH.to_owned() }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, waiting: None, generation: Some(generation), ..waiting };
        }
        let broken = |failure: widget_core::body::Failure, waiting: &Decision| Decision { body: Body::Failed { failure, retry: widget_core::body::Retry::Local }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, waiting: None, generation: Some(generation), ..waiting.clone() };
        if let Some(damage) = blocking(&self.broken, source, self.extent, hour).min_by_key(|b| b.damage.chunk.first()) {
            return broken(damage.failure(), &waiting);
        }
        match source.answer(hour).map(|a| &a.answer) {
            Some(Answer::Failed(why)) => return broken(failed(why.clone()), &waiting),
            Some(Answer::Damaged(damage)) => return broken(self.failure(damage), &waiting),
            Some(Answer::NotOverTime(detail)) => return Decision { body: Body::NotOverTime { detail: detail.clone() }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, waiting: None, generation: Some(generation), ..waiting },
            Some(Answer::NotShown(detail)) => return Decision { body: Body::NotShown { detail: detail.clone() }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, waiting: None, generation: Some(generation), ..waiting },
            _ => {}
        }
        match source.verdict_for(hour, generation) {
            Some(Verdict::Outside) => {
                return Decision { body: Body::OutsideRecording { covers: None }, chip: TimeChip::Reading { hour, spinner: false }, progress: None, waiting: None, generation: Some(generation), ..waiting };
            }
            Some(Verdict::Gap(gap)) => {
                return Decision { body: gapped(gap), chip: TimeChip::Live { playing }, progress: None, waiting: None, generation: Some(generation), ..waiting };
            }
            Some(Verdict::NotRecorded(r)) => {
                let body = Body::NotRecorded { reason: r.content.missing(), span: None };
                return Decision { body, chip: TimeChip::Live { playing }, progress: None, waiting: None, generation: Some(generation), ..waiting };
            }
            None => {}
        }
        match &source.picture {
            Some(r) if r.generation == generation && r.is_exact() && r.hour == hour && source.answer(hour).is_none_or(|a| matches!(&a.answer, Answer::Reading(cur) if cur.is_exact())) => {
                let next = cadence.next.and_then(|n| source.answer(n)).and_then(|a| match &a.answer {
                    Answer::Reading(n) if n.is_exact() && n.picture() => Some(n),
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
                    waiting: None,
                    generation: Some(generation),
                    ..waiting
                };
            }
            _ => {}
        }
        if let Some(r) = &source.picture {
            return Decision {
                body: Body::Held { since: r.shows },
                chip: TimeChip::Held { hour: r.shows },
                now: Some(r.content.clone()),
                hour: r.shows,
                generation: Some(r.generation),
                behind: source.took_late == Some((r.generation, r.shows)),
                ..waiting
            };
        }
        if source.answer(hour).is_some_and(|a| !matches!(a.answer, Answer::Retried)) {
            return waiting;
        }
        Decision { body: Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false }, progress: None, waiting: None, ..waiting }
    }

    fn decide_posed(&self, source: &Source, posed: Posed, playing: bool) -> Decision {
        let generation = if source.bind == TimeBind::Follow { self.generation } else { 0 };
        let chip = if source.bind == TimeBind::Follow { TimeChip::Live { playing } } else { source.fixed_chip(self.extent) };
        let hour = posed.hour();
        let base = Decision { body: Body::Waiting, chip, now: None, next: None, hour, next_hour: None, at: hour, fraction: 0.0, progress: None, waiting: None, generation: None, behind: false, playback: None };
        let settled = |body: Body| Decision { body, generation: Some(generation), ..base.clone() };
        let dash = || settled(Body::Unavailable { message: widget_core::missing::DASH.to_owned() });
        let pose = match posed {
            Posed::Absent { missing: Missing::Gap { first, last }, .. } => return settled(Body::NotRecorded { reason: None, span: Some(widget_core::body::Span { first, last }) }),
            Posed::Absent { missing: Missing::Outside { .. }, .. } => return dash(),
            Posed::At(pose) => pose,
        };
        let failed = |failure: widget_core::body::Failure| settled(Body::Failed { failure, retry: widget_core::body::Retry::Local });
        match source.answer(hour).map(|a| &a.answer) {
            Some(Answer::Failed(why)) => return failed(widget_core::body::Failure { reason: Some(why.clone()), detail: why.clone() }),
            Some(Answer::NotOverTime(detail)) => return settled(Body::NotOverTime { detail: detail.clone() }),
            Some(Answer::NotShown(detail)) => return settled(Body::NotShown { detail: detail.clone() }),
            Some(Answer::Damaged(damage)) => return failed(self.failure(damage)),
            Some(Answer::Outside) => return dash(),
            Some(Answer::Gap(gap)) => return settled(gapped(gap)),
            _ => {}
        }
        match source.verdict_for(hour, generation) {
            Some(Verdict::Outside) => return dash(),
            Some(Verdict::Gap(gap)) => return settled(gapped(gap)),
            Some(Verdict::NotRecorded(r)) => return settled(Body::NotRecorded { reason: r.content.missing(), span: None }),
            None => {}
        }
        let Some(r) = source.picture.as_ref().filter(|r| r.generation == generation && r.is_exact() && r.hour == hour) else { return base };
        let next = pose.next.and_then(|n| source.answer(n)).and_then(|a| match &a.answer {
            Answer::Reading(n) if n.is_exact() && n.picture() && n.generation == generation => Some(n),
            _ => None,
        });
        Decision {
            body: Body::Picture,
            now: Some(r.content.clone()),
            next: next.map(|n| n.content.clone()),
            next_hour: next.map(|n| n.hour),
            fraction: if next.is_some() { pose.fraction } else { 0.0 },
            generation: Some(generation),
            ..base
        }
    }

    fn decide_fixed(&self, source: &Source) -> Decision {
        let extent = self.extent;
        let fixed_chip = source.fixed_chip(extent);
        let base = |hour: i32, chip: TimeChip, body: Body, generation: Option<u64>| Decision {
            body,
            chip,
            now: None,
            next: None,
            hour,
            next_hour: None,
            at: hour,
            fraction: 0.0,
            progress: None,
            waiting: None,
            generation,
            behind: false,
            playback: None,
        };
        let covers = extent.map(|e| widget_core::body::Span { first: e.first(), last: e.last() });
        match source.bind {
            TimeBind::Pin(h) if extent.is_some_and(|e| !e.contains(h)) => {
                return base(h, TimeChip::Pinned { hour: None }, Body::NotRecorded { reason: Some(PINNED_OUTSIDE.into()), span: None }, Some(0));
            }
            TimeBind::Range { from, to } if from > to => {
                return base(from, TimeChip::Range { span: None }, Body::NotRecorded { reason: Some(RANGE_ORDER.into()), span: None }, Some(0));
            }
            TimeBind::Range { from, to } if extent.is_some_and(|e| to < e.first() || from > e.last()) => {
                return base(from, fixed_chip, Body::OutsideRecording { covers }, Some(0));
            }
            _ => {}
        }
        let Some(hour) = source.fixed_target(extent) else {
            return base(0, fixed_chip, Body::OutsideRecording { covers }, Some(0));
        };
        let playback = (source.bind == TimeBind::Campaign).then(|| self.cadence.map(|c| c.hour)).flatten();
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
            waiting: source.waiting.clone(),
            generation: None,
            behind: false,
            playback: None,
        };
        let broken = |failure: widget_core::body::Failure| Decision {
            body: Body::Failed { failure, retry: widget_core::body::Retry::Local },
            chip: fixed_chip,
            progress: None,
            waiting: None,
            generation: Some(0),
            ..waiting.clone()
        };
        if let Some(damage) = blocking(&self.broken, source, extent, hour).min_by_key(|b| b.damage.chunk.first()) {
            return broken(damage.failure());
        }
        match source.answer(hour).map(|a| &a.answer) {
            Some(Answer::Failed(why)) => return broken(failed(why.clone())),
            Some(Answer::Damaged(damage)) => return broken(self.failure(damage)),
            Some(Answer::NotOverTime(detail)) => return base(hour, fixed_chip, Body::NotOverTime { detail: detail.clone() }, Some(0)),
            Some(Answer::NotShown(detail)) => return base(hour, fixed_chip, Body::NotShown { detail: detail.clone() }, Some(0)),
            _ => {}
        }
        match source.verdict_for(hour, 0) {
            Some(Verdict::Outside) => {
                return base(hour, fixed_chip, Body::OutsideRecording { covers }, Some(0));
            }
            Some(Verdict::Gap(gap)) => {
                return base(hour, fixed_chip, gapped(gap), Some(0));
            }
            Some(Verdict::NotRecorded(r)) => {
                return base(hour, fixed_chip, Body::NotRecorded { reason: r.content.missing(), span: None }, Some(0));
            }
            None => {}
        }
        if let Some(r) = &source.picture
            && r.generation == 0
            && r.is_exact()
            && r.hour == hour
            && source.answer(hour).is_none_or(|a| matches!(&a.answer, Answer::Reading(cur) if cur.is_exact()))
        {
            return Decision {
                body: Body::Picture,
                chip: fixed_chip,
                now: Some(r.content.clone()),
                next: None,
                next_hour: None,
                hour,
                at: hour,
                fraction: 0.0,
                progress: None,
                waiting: None,
                generation: Some(0),
                behind: false,
                playback,
            };
        }
        if source.answer(hour).is_some_and(|a| !matches!(a.answer, Answer::Retried)) {
            return waiting;
        }
        Decision { body: Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false }, progress: None, waiting: None, ..waiting }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.wanted.set([]);
    }
}
