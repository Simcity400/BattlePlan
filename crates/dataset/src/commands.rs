use std::collections::BTreeMap;
use std::mem::size_of;
use std::sync::Arc;

const NO_COUNTRY_LINKS: &str = "Countries were not recorded at this hour";
const ZERO_COUNTRY_REF: &str = "This order names no country";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub orders: u64,
    pub paused_orders: u64,
    pub unresolved: u64,
    pub unclassified: u64,
    pub paused_unresolved: u64,
}

impl Counts {
    pub fn add(&mut self, other: Self) {
        self.orders += other.orders;
        self.paused_orders += other.paused_orders;
        self.unresolved += other.unresolved;
        self.unclassified += other.unclassified;
        self.paused_unresolved += other.paused_unresolved;
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticks {
    pub ticks: u128,
    pub present: u128,
    pub frequency: u64,
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockReading {
    pub timeline: u32,
    pub session: u64,
    pub recorded_ticks: u128,
    pub playing_ticks: Option<u128>,
    pub frequency: u64,
    pub complete: bool,
    pub from_qpc: u64,
    pub to_qpc: u64,
    pub controls: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorCountry<'a> {
    Placed { slot: u32, tag: Option<&'a str> },
    Observer,
    Unplaced { raw: u32, tag: Option<&'a str>, reason: &'a str },
}

pub use replay_recording::command_packet::PlayerName;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorHour<'a> {
    pub timeline: u32,
    pub session: u64,
    pub actor: u64,
    pub player_id: &'a str,
    pub player: i32,
    pub player_name: &'a PlayerName,
    pub country: ActorCountry<'a>,
    pub counts: Counts,
    pub counts_incomplete: bool,
    pub unpaused: Option<Ticks>,
    pub pause_unknown: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountryKey<'a> {
    Placed { slot: u32, tag: Option<&'a str> },
    Unplaced { raw: u32, tag: Option<&'a str>, reason: &'a str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountryPlayer<'a> {
    pub player_id: &'a str,
    pub player: i32,
    pub player_name: &'a PlayerName,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountryHour<'a> {
    pub country: CountryKey<'a>,
    pub counts: Counts,
    pub counts_incomplete: bool,
    pub unpaused: Vec<Ticks>,
    pub pause_unknown: bool,
    pub players: Vec<CountryPlayer<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from_qpc: u64,
    pub to_qpc: u64,
    pub hour: i32,
    pub paused: bool,
    pub speed: Option<i32>,
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockControl {
    Pause,
    Speed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockPlayer {
    pub key: i32,
    pub name: Option<PlayerName>,
    pub country: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockChange {
    pub qpc: u64,
    pub hour: i32,
    pub control: ClockControl,
    pub paused: bool,
    pub speed: Option<i32>,
    pub complete: bool,
    pub by: Option<ClockPlayer>,
}

impl ClockChange {
    pub fn word(&self) -> String {
        match (self.control, self.speed) {
            (ClockControl::Pause, _) if self.paused => "Paused".to_owned(),
            (ClockControl::Pause, _) => "Unpaused".to_owned(),
            (ClockControl::Speed, Some(speed)) => format!("Speed {}", speed + 1),
            (ClockControl::Speed, None) => "Speed changed".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockChangeHour<'a> {
    pub timeline: u32,
    pub session: u64,
    pub change: &'a ClockChange,
    pub into_session: Ticks,
    pub country: Option<ActorCountry<'a>>,
    pub controls: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HourCounts {
    pub hour: i32,
    pub counts: Counts,
    pub incomplete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub at_qpc: u64,
    pub end_qpc: u64,
    pub country: u32,
    pub player: i32,
    pub tag: Option<String>,
    pub name: PlayerName,
    pub counts: Vec<HourCounts>,
}

impl Observation {
    fn counts_at(&self, hour: i32) -> (Counts, bool) {
        let (Some(first), Some(last)) = (self.counts.first(), self.counts.last()) else {
            return (Counts::default(), false);
        };
        if hour < first.hour || hour > last.hour {
            return (Counts::default(), false);
        }
        match self.counts.binary_search_by_key(&hour, |entry| entry.hour) {
            Ok(at) => (self.counts[at].counts, self.counts[at].incomplete),
            Err(_) => (Counts::default(), false),
        }
    }

    fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.tag.as_ref().map_or(0, String::capacity)
            + self.name.memory_bytes()
            + self.counts.capacity() * size_of::<HourCounts>()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorTimeline {
    pub actor: u64,
    pub player_id: String,
    pub observations: Vec<Observation>,
}

impl ActorTimeline {
    fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.player_id.capacity()
            + self.observations.capacity() * size_of::<Observation>()
            + self.observations.iter().map(|obs| obs.memory_bytes() - size_of::<Observation>()).sum::<usize>()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineInput {
    pub hours: (i32, i32),
    pub session: u64,
    pub capture: u64,
    pub world: u64,
    pub frequency: u64,
    pub spans: Vec<Span>,
    pub actors: Vec<ActorTimeline>,
    pub unknown_hours: Vec<i32>,
    pub paused_unknown_hours: Vec<i32>,
    pub clock: Vec<ClockChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    Placed(u32),
    Unplaced(String),
}

impl Placement {
    fn memory_bytes(&self) -> usize {
        match self {
            Placement::Placed(_) => 0,
            Placement::Unplaced(reason) => reason.capacity(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Timing {
    ticks: Vec<u128>,
    recorded: Vec<u128>,
    faults: Vec<u32>,
    gaps: Vec<u32>,
    missing_ticks: Vec<(u32, u128)>,
}

impl Timing {
    fn new(spans: &[Span]) -> Self {
        let len = spans.len().saturating_add(1);
        let mut ticks = Vec::with_capacity(len);
        let mut recorded = Vec::with_capacity(len);
        let mut faults = Vec::with_capacity(len);
        let mut gaps = Vec::with_capacity(len);
        let mut missing_ticks = Vec::new();
        ticks.push(0);
        recorded.push(0);
        faults.push(0);
        gaps.push(0);
        for (index, span) in spans.iter().enumerate() {
            let previous = index.checked_sub(1).map(|i| &spans[i]);
            let unpaused = if span.paused { 0 } else { span.to_qpc.saturating_sub(span.from_qpc) };
            ticks.push(ticks.last().copied().unwrap_or(0) + u128::from(unpaused));
            recorded.push(recorded.last().copied().unwrap_or(0) + u128::from(span.to_qpc.saturating_sub(span.from_qpc)));
            faults.push(faults.last().copied().unwrap_or(0) + u32::from(!span.complete));
            let gap = previous.is_some_and(|prev| prev.to_qpc < span.from_qpc || i64::from(prev.hour) + 1 < i64::from(span.hour));
            if let Some(prev) = previous.filter(|p| p.to_qpc < span.from_qpc) {
                let held = missing_ticks.last().map_or(0, |&(_, total)| total) + u128::from(span.from_qpc - prev.to_qpc);
                if let Ok(at) = u32::try_from(index) {
                    missing_ticks.push((at, held));
                }
            }
            gaps.push(gaps.last().copied().unwrap_or(0) + u32::from(gap));
        }
        Self { ticks, recorded, faults, gaps, missing_ticks }
    }

    fn memory_bytes(&self) -> usize {
        self.ticks.capacity() * size_of::<u128>()
            + self.recorded.capacity() * size_of::<u128>()
            + self.faults.capacity() * size_of::<u32>()
            + self.gaps.capacity() * size_of::<u32>()
            + self.missing_ticks.capacity() * size_of::<(u32, u128)>()
    }
}

#[derive(Clone, Copy)]
struct HourSpans {
    from: usize,
    to: usize,
    from_qpc: u64,
    to_qpc: u64,
    unknown_hour: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Timeline {
    hours: (i32, i32),
    session: u64,
    frequency: u64,
    spans: Vec<Span>,
    timing: Timing,
    actors: Vec<ActorTimeline>,
    unknown_hours: Vec<i32>,
    paused_unknown_hours: Vec<i32>,
    clock: Vec<ClockChange>,
    controls: bool,
}

impl Timeline {
    fn new(mut input: TimelineInput) -> Self {
        input.unknown_hours.sort_unstable();
        input.unknown_hours.dedup();
        input.paused_unknown_hours.sort_unstable();
        input.paused_unknown_hours.dedup();
        for actor in &mut input.actors {
            for obs in &mut actor.observations {
                obs.counts.sort_unstable_by_key(|entry| entry.hour);
            }
        }
        input.clock.sort_by_key(|change| (change.hour, change.qpc));
        let timing = Timing::new(&input.spans);
        let controls = input.spans.iter().all(|span| span.speed.is_some());
        Self {
            controls,
            hours: input.hours,
            session: input.session,
            frequency: input.frequency,
            spans: input.spans,
            timing,
            actors: input.actors,
            unknown_hours: input.unknown_hours,
            paused_unknown_hours: input.paused_unknown_hours,
            clock: input.clock,
        }
    }

    fn contains(&self, hour: i32) -> bool {
        self.hours.0 <= hour && hour <= self.hours.1
    }

    fn clock(&self, timeline: u32, hour: i32) -> Option<ClockReading> {
        let bounds = self.hour_spans(hour)?;
        let (from, to) = (bounds.from, bounds.to);
        let start = &self.spans[from];
        let end = &self.spans[to - 1];
        let missing = |at: usize| {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            let pos = self.timing.missing_ticks.partition_point(|&(index, _)| index < at);
            pos.checked_sub(1).map_or(0, |i| self.timing.missing_ticks[i].1)
        };
        let recorded_ticks = u128::from(end.to_qpc.saturating_sub(start.from_qpc)) - (missing(to) - missing(from + 1));
        let playing = self.timing.ticks[to] - self.timing.ticks[from];
        let classified = self.timing.faults[to] == self.timing.faults[from];
        Some(ClockReading {
            timeline,
            session: self.session,
            recorded_ticks,
            playing_ticks: classified.then_some(playing),
            frequency: self.frequency,
            complete: classified && self.timing.gaps[to] == self.timing.gaps[from + 1],
            from_qpc: start.from_qpc,
            to_qpc: end.to_qpc,
            controls: self.controls,
        })
    }

    fn hour_spans(&self, hour: i32) -> Option<HourSpans> {
        if !self.contains(hour) || self.frequency == 0 {
            return None;
        }
        let from = self.spans.partition_point(|span| span.hour < hour);
        let first = self.spans.get(from)?;
        if first.hour != hour {
            return None;
        }
        let mut to = from + 1;
        while to < self.spans.len() && self.spans[to].hour == hour && to - from < 8 {
            to += 1;
        }
        if to < self.spans.len() && self.spans[to].hour == hour {
            to += self.spans[to..].partition_point(|span| span.hour <= hour);
        }
        let unknown_hour = !self.unknown_hours.is_empty() && self.unknown_hours.binary_search(&hour).is_ok();
        Some(HourSpans {
            from,
            to,
            from_qpc: first.from_qpc,
            to_qpc: self.spans[to - 1].to_qpc,
            unknown_hour,
        })
    }

    fn measure_in(&self, bounds: &HourSpans, from_qpc: u64, to_qpc: u64) -> Option<Ticks> {
        if from_qpc >= to_qpc || to_qpc <= bounds.from_qpc || from_qpc >= bounds.to_qpc {
            return None;
        }
        let sub = &self.spans[bounds.from..bounds.to];
        let from = if from_qpc < bounds.from_qpc {
            bounds.from
        } else {
            bounds.from + sub.partition_point(|span| span.to_qpc <= from_qpc)
        };
        let to = if to_qpc > bounds.to_qpc {
            bounds.to
        } else {
            bounds.from + sub.partition_point(|span| span.from_qpc < to_qpc)
        };
        if from >= to {
            return None;
        }
        let start = &self.spans[from];
        let end = &self.spans[to - 1];
        let mut ticks = self.timing.ticks[to] - self.timing.ticks[from];
        let before = u128::from(from_qpc.saturating_sub(start.from_qpc));
        let after = u128::from(end.to_qpc.saturating_sub(to_qpc));
        if !start.paused {
            ticks -= before;
        }
        if !end.paused {
            ticks -= after;
        }
        let present = self.timing.recorded[to] - self.timing.recorded[from] - before - after;
        let complete = self.timing.faults[to] == self.timing.faults[from]
            && self.timing.gaps[to] == self.timing.gaps[from + 1]
            && !bounds.unknown_hour;
        Some(Ticks { ticks, present, frequency: self.frequency, complete })
    }

    fn paused_unknown(&self, hour: i32) -> bool {
        !self.paused_unknown_hours.is_empty() && self.paused_unknown_hours.binary_search(&hour).is_ok()
    }

    fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.spans.capacity() * size_of::<Span>()
            + self.timing.memory_bytes()
            + self.actors.capacity() * size_of::<ActorTimeline>()
            + self.actors.iter().map(|a| a.memory_bytes() - size_of::<ActorTimeline>()).sum::<usize>()
            + self.unknown_hours.capacity() * size_of::<i32>()
            + self.paused_unknown_hours.capacity() * size_of::<i32>()
            + self.clock.capacity() * size_of::<ClockChange>()
            + self.clock.iter().filter_map(|change| change.by.as_ref()?.name.as_ref()).map(PlayerName::memory_bytes).sum::<usize>()
    }
}

fn build_coverage(timelines: &[Timeline]) -> Vec<(i32, i32)> {
    let mut hours = Vec::new();
    let mut edges = Vec::new();
    for timeline in timelines {
        let (Some(start), Some(end)) = (timeline.spans.first(), timeline.spans.last()) else {
            continue;
        };
        let (lo, hi) = timeline.hours;
        let (start, end) = (start.hour.max(lo), end.hour.min(hi));
        if start > end {
            continue;
        }
        edges.extend([start, end]);
        let from = timeline.spans.partition_point(|span| span.hour < lo);
        let to = timeline.spans.partition_point(|span| span.hour <= hi);
        hours.extend(timeline.spans[from.min(to)..to].iter().map(|span| span.hour));
    }
    edges.sort_unstable();
    let mut seams = edges.get(1..edges.len().saturating_sub(1)).unwrap_or_default();
    hours.sort_unstable();
    let mut covered: Vec<(i32, i32)> = Vec::new();
    for hour in hours {
        while seams.first().is_some_and(|&seam| seam < hour) {
            seams = &seams[1..];
        }
        if seams.first() == Some(&hour) {
            continue;
        }
        match covered.last_mut() {
            Some((_, end)) if i64::from(hour) <= i64::from(*end) + 1 => *end = (*end).max(hour),
            _ => covered.push((hour, hour)),
        }
    }
    covered
}

fn merge_intervals<T: Ord + Copy>(intervals: &mut Vec<(T, T)>) {
    intervals.sort_unstable();
    let mut count = 0;
    for index in 0..intervals.len() {
        let (from, to) = intervals[index];
        if count != 0 && intervals[count - 1].1 >= from {
            intervals[count - 1].1 = intervals[count - 1].1.max(to);
        } else {
            intervals[count] = (from, to);
            count += 1;
        }
    }
    intervals.truncate(count);
}

pub type Placements = Vec<(u32, Vec<(i32, Placement)>)>;

type WindowLoader = dyn Fn(i32, i32) -> Placements + Send + Sync;

struct PlacementWindows {
    first: i64,
    windows: Vec<std::sync::OnceLock<Placements>>,
    load: Box<WindowLoader>,
}

impl PlacementWindows {
    fn new(first: i32, last: i32, load: Box<WindowLoader>) -> Self {
        let (from, to) = (i64::from(first.min(last)).div_euclid(i64::from(crate::CHUNK_HOURS)), i64::from(first.max(last)).div_euclid(i64::from(crate::CHUNK_HOURS)));
        let windows = (from..=to).map(|_| std::sync::OnceLock::new()).collect();
        Self { first: from, windows, load }
    }

    fn window(&self, index: usize) -> &Placements {
        self.windows[index].get_or_init(|| {
            let hours = i64::from(crate::CHUNK_HOURS);
            let from = (self.first + index as i64) * hours;
            let clamp = |hour: i64| i32::try_from(hour.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(i32::MAX);
            let mut held = (self.load)(clamp(from), clamp(from + hours - 1));
            held.sort_unstable_by_key(|(raw, _)| *raw);
            for (_, runs) in &mut held {
                runs.sort_unstable_by_key(|(hour, _)| *hour);
            }
            held
        })
    }

    fn at(&self, hour: i32) -> &Placements {
        let last = self.windows.len() - 1;
        let index = (i64::from(hour).div_euclid(i64::from(crate::CHUNK_HOURS)) - self.first).clamp(0, last as i64);
        self.window(usize::try_from(index).unwrap_or(last))
    }

    fn loaded(&self) -> impl Iterator<Item = &Placements> {
        self.windows.iter().filter_map(std::sync::OnceLock::get)
    }
}

#[derive(Clone)]
enum Placed {
    Whole(Placements),
    Windowed(Arc<PlacementWindows>),
}

impl Default for Placed {
    fn default() -> Self {
        Self::Whole(Vec::new())
    }
}

impl std::fmt::Debug for Placed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Whole(placements) => placements.fmt(f),
            Self::Windowed(windows) => write!(f, "PlacementWindows {{ first: {}, windows: {}, loaded: {} }}", windows.first, windows.windows.len(), windows.loaded().count()),
        }
    }
}

impl PartialEq for Placed {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Whole(a), Self::Whole(b)) => a == b,
            (Self::Windowed(a), Self::Windowed(b)) => Arc::ptr_eq(a, b) || (a.first == b.first && a.windows.len() == b.windows.len() && (0..a.windows.len()).all(|index| a.window(index) == b.window(index))),
            _ => false,
        }
    }
}

impl Eq for Placed {}

impl Placed {
    fn at(&self, hour: i32) -> &Placements {
        match self {
            Self::Whole(placements) => placements,
            Self::Windowed(windows) => windows.at(hour),
        }
    }

    fn memory_bytes(&self) -> usize {
        let one = |placements: &Placements| {
            placements.capacity() * size_of::<(u32, Vec<(i32, Placement)>)>()
                + placements.iter().map(|(_, runs)| runs.capacity() * size_of::<(i32, Placement)>() + runs.iter().map(|(_, p)| p.memory_bytes()).sum::<usize>()).sum::<usize>()
        };
        match self {
            Self::Whole(placements) => one(placements),
            Self::Windowed(windows) => windows.windows.capacity() * size_of::<std::sync::OnceLock<Placements>>() + windows.loaded().map(one).sum::<usize>(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CommandsInner {
    unavailable: Option<String>,
    recorded: bool,
    covered: Vec<(i32, i32)>,
    timelines: Vec<Timeline>,
    placements: Placed,
}

type CommandsLoader = dyn Fn() -> CommandsInner + Send + Sync;

enum CommandsBacking {
    Ready(CommandsInner),
    Lazy {
        cell: std::sync::OnceLock<CommandsInner>,
        load: std::sync::Arc<CommandsLoader>,
    },
}

pub struct Commands {
    backing: CommandsBacking,
}

impl Default for Commands {
    fn default() -> Self {
        Self { backing: CommandsBacking::Ready(CommandsInner::default()) }
    }
}

impl Clone for Commands {
    fn clone(&self) -> Self {
        match &self.backing {
            CommandsBacking::Ready(inner) => Self { backing: CommandsBacking::Ready(inner.clone()) },
            CommandsBacking::Lazy { cell, load } => match cell.get() {
                Some(inner) => Self { backing: CommandsBacking::Ready(inner.clone()) },
                None => Self { backing: CommandsBacking::Lazy { cell: std::sync::OnceLock::new(), load: std::sync::Arc::clone(load) } },
            },
        }
    }
}

impl std::fmt::Debug for Commands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.backing {
            CommandsBacking::Ready(inner) => inner.fmt(f),
            CommandsBacking::Lazy { cell, .. } => match cell.get() {
                Some(inner) => inner.fmt(f),
                None => f.write_str("Commands::Lazy(unloaded)"),
            },
        }
    }
}

impl PartialEq for Commands {
    fn eq(&self, other: &Self) -> bool {
        self.inner() == other.inner()
    }
}

impl Eq for Commands {}

impl Commands {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self { backing: CommandsBacking::Ready(CommandsInner { unavailable: Some(reason.into()), ..CommandsInner::default() }) }
    }

    pub fn new(recorded: bool, timelines: Vec<TimelineInput>, mut placements: Vec<(u32, Vec<(i32, Placement)>)>) -> Self {
        let timelines: Vec<Timeline> = timelines.into_iter().map(Timeline::new).collect();
        let covered = build_coverage(&timelines);
        placements.sort_unstable_by_key(|(raw, _)| *raw);
        for (_, runs) in &mut placements {
            runs.sort_unstable_by_key(|(hour, _)| *hour);
        }
        Self { backing: CommandsBacking::Ready(CommandsInner { unavailable: None, recorded, covered, timelines, placements: Placed::Whole(placements) }) }
    }

    pub fn windowed(recorded: bool, timelines: Vec<TimelineInput>, (first, last): (i32, i32), load: impl Fn(i32, i32) -> Placements + Send + Sync + 'static) -> Self {
        let timelines: Vec<Timeline> = timelines.into_iter().map(Timeline::new).collect();
        let covered = build_coverage(&timelines);
        let placements = Placed::Windowed(Arc::new(PlacementWindows::new(first, last, Box::new(load))));
        Self { backing: CommandsBacking::Ready(CommandsInner { unavailable: None, recorded, covered, timelines, placements }) }
    }

    pub fn lazy(load: impl Fn() -> Self + Send + Sync + 'static) -> Self {
        Self {
            backing: CommandsBacking::Lazy {
                cell: std::sync::OnceLock::new(),
                load: std::sync::Arc::new(move || load().into_inner()),
            },
        }
    }

    pub fn is_loaded(&self) -> bool {
        match &self.backing {
            CommandsBacking::Ready(_) => true,
            CommandsBacking::Lazy { cell, .. } => cell.get().is_some(),
        }
    }

    fn into_inner(self) -> CommandsInner {
        match self.backing {
            CommandsBacking::Ready(inner) => inner,
            CommandsBacking::Lazy { cell, load } => cell.into_inner().unwrap_or_else(|| load()),
        }
    }

    fn inner(&self) -> &CommandsInner {
        match &self.backing {
            CommandsBacking::Ready(inner) => inner,
            CommandsBacking::Lazy { cell, load } => cell.get_or_init(|| load()),
        }
    }

    pub fn unavailable_reason(&self) -> Option<&str> {
        self.inner().unavailable.as_deref()
    }

    pub fn recorded(&self) -> bool {
        self.inner().recorded
    }

    pub fn orders_recorded(&self, hour: i32) -> bool {
        if !self.recorded() {
            return false;
        }
        let mut clock_only = false;
        for timeline in &self.inner().timelines {
            let Some(spans) = timeline.hour_spans(hour) else { continue };
            if !timeline.actors.is_empty() || timeline.spans[spans.from..spans.to].iter().any(|span| span.complete) {
                return true;
            }
            clock_only = true;
        }
        // A gap in an order stream keeps the earlier partial totals.
        !clock_only
    }

    pub fn covered_through(&self) -> Option<i32> {
        self.inner().timelines.iter().filter_map(|timeline| timeline.spans.last().map(|span| span.hour.min(timeline.hours.1))).max()
    }

    pub fn observed(&self, hour: i32) -> bool {
        let inner = self.inner();
        let at = inner.covered.partition_point(|&(_, end)| end < hour);
        inner.covered.get(at).is_some_and(|&(start, end)| start <= hour && hour <= end)
    }

    fn placement_in<'a>(placements: &'a Placements, raw: u32, hour: i32) -> Result<u32, &'a str> {
        let Ok(entry) = placements.binary_search_by_key(&raw, |(id, _)| *id) else {
            return Err(NO_COUNTRY_LINKS);
        };
        let runs = &placements[entry].1;
        let at = runs.partition_point(|(first, _)| *first <= hour);
        match at.checked_sub(1).and_then(|i| runs.get(i)) {
            Some((_, Placement::Placed(slot))) => Ok(*slot),
            Some((_, Placement::Unplaced(reason))) => Err(reason.as_str()),
            None => Err(NO_COUNTRY_LINKS),
        }
    }

    pub fn placement(&self, raw: u32, hour: i32) -> Result<u32, &str> {
        Self::placement_in(self.inner().placements.at(hour), raw, hour)
    }

    fn country_in<'a>(placements: &'a Placements, raw: u32, tag: Option<&'a str>, hour: i32) -> ActorCountry<'a> {
        if raw == 0 {
            return match tag {
                Some(_) => ActorCountry::Unplaced { raw: 0, tag, reason: ZERO_COUNTRY_REF },
                None => ActorCountry::Observer,
            };
        }
        match Self::placement_in(placements, raw, hour) {
            Ok(slot) => ActorCountry::Placed { slot, tag },
            Err(reason) => ActorCountry::Unplaced { raw, tag, reason },
        }
    }

    fn actor_country<'a>(&'a self, obs: &'a Observation, hour: i32) -> ActorCountry<'a> {
        self.country_of(obs.country, obs.tag.as_deref(), hour)
    }

    pub fn for_each_clock(&self, hour: i32, mut f: impl FnMut(ClockReading)) {
        for (index, timeline) in self.inner().timelines.iter().enumerate() {
            if let Some(reading) = timeline.clock(u32::try_from(index).unwrap_or(u32::MAX), hour) {
                f(reading);
            }
        }
    }

    pub fn clock(&self, hour: i32) -> Vec<ClockReading> {
        let mut out = Vec::new();
        self.for_each_clock(hour, |reading| out.push(reading));
        out
    }

    pub fn for_each_clock_change<'a>(&'a self, hour: i32, mut f: impl FnMut(ClockChangeHour<'a>)) {
        let inner = self.inner();
        let mut placements: Option<&'a Placements> = None;
        for (index, timeline) in inner.timelines.iter().enumerate() {
            if !timeline.contains(hour) || timeline.frequency == 0 || timeline.clock.is_empty() {
                continue;
            }
            let from = timeline.clock.partition_point(|change| change.hour < hour);
            let to = from + timeline.clock[from..].partition_point(|change| change.hour <= hour);
            if from >= to {
                continue;
            }
            let start = timeline.spans.first().map_or(0, |span| span.from_qpc);
            let tl_id = u32::try_from(index).unwrap_or(u32::MAX);
            for change in &timeline.clock[from..to] {
                let country = change.by.as_ref().and_then(|by| by.country).map(|raw| {
                    let held = *placements.get_or_insert_with(|| inner.placements.at(hour));
                    Self::country_in(held, raw, None, hour)
                });
                f(ClockChangeHour {
                    timeline: tl_id,
                    session: timeline.session,
                    change,
                    into_session: Ticks { ticks: u128::from(change.qpc.saturating_sub(start)), present: u128::from(change.qpc.saturating_sub(start)), frequency: timeline.frequency, complete: change.complete },
                    country,
                    controls: timeline.controls,
                });
            }
        }
    }

    pub fn clock_changes(&self, hour: i32) -> Vec<ClockChangeHour<'_>> {
        let mut out = Vec::new();
        self.for_each_clock_change(hour, |change| out.push(change));
        out
    }

    fn country_of<'a>(&'a self, raw: u32, tag: Option<&'a str>, hour: i32) -> ActorCountry<'a> {
        if raw == 0 {
            return match tag {
                Some(_) => ActorCountry::Unplaced { raw: 0, tag, reason: ZERO_COUNTRY_REF },
                None => ActorCountry::Observer,
            };
        }
        match self.placement(raw, hour) {
            Ok(slot) => ActorCountry::Placed { slot, tag },
            Err(reason) => ActorCountry::Unplaced { raw, tag, reason },
        }
    }

    pub fn for_each_actor<'a>(&'a self, hour: i32, mut f: impl FnMut(ActorHour<'a>)) {
        let inner = self.inner();
        let mut placements: Option<&'a Placements> = None;
        for (index, timeline) in inner.timelines.iter().enumerate() {
            if !timeline.contains(hour) {
                continue;
            }
            let tl_id = u32::try_from(index).unwrap_or(u32::MAX);
            let pause_unknown_hour = timeline.paused_unknown(hour);
            let hour_spans = timeline.hour_spans(hour);
            for actor in &timeline.actors {
                for obs in &actor.observations {
                    let unpaused = hour_spans.as_ref().and_then(|b| timeline.measure_in(b, obs.at_qpc, obs.end_qpc));
                    let (counts, counts_incomplete) = obs.counts_at(hour);
                    if unpaused.is_none() && counts.is_empty() && !counts_incomplete {
                        continue;
                    }
                    let held = *placements.get_or_insert_with(|| inner.placements.at(hour));
                    f(ActorHour {
                        timeline: tl_id,
                        session: timeline.session,
                        actor: actor.actor,
                        player_id: actor.player_id.as_str(),
                        player: obs.player,
                        player_name: &obs.name,
                        country: Self::country_in(held, obs.country, obs.tag.as_deref(), hour),
                        counts,
                        counts_incomplete,
                        unpaused,
                        pause_unknown: unpaused.is_some() && pause_unknown_hour,
                    });
                }
            }
        }
    }

    pub fn actors(&self, hour: i32) -> Vec<ActorHour<'_>> {
        let mut out = Vec::new();
        self.for_each_actor(hour, |entry| out.push(entry));
        out
    }

    pub fn for_each_country_apm<'a>(&'a self, hour: i32, mut f: impl FnMut(CountryKey<'a>, Counts, bool, &[Ticks], bool)) {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        enum Key {
            Placed(u32),
            Unplaced(u32),
        }
        enum UnpausedAcc {
            Empty,
            One(Ticks),
            Many(Vec<Ticks>),
        }
        impl UnpausedAcc {
            fn push(&mut self, t: Ticks) {
                match self {
                    Self::Empty => *self = Self::One(t),
                    Self::One(first) => *self = Self::Many(vec![*first, t]),
                    Self::Many(v) => v.push(t),
                }
            }
            fn as_slice(&self) -> &[Ticks] {
                match self {
                    Self::Empty => &[],
                    Self::One(t) => std::slice::from_ref(t),
                    Self::Many(v) => v.as_slice(),
                }
            }
        }
        enum TlRanges {
            None,
            Single { range: (u64, u64), measured: Ticks },
            Multi(Vec<(u64, u64)>),
        }
        struct Acc<'a> {
            key: Key,
            country: CountryKey<'a>,
            counts: Counts,
            counts_incomplete: bool,
            unpaused: UnpausedAcc,
            pause_unknown: bool,
            tl: TlRanges,
        }
        let inner = self.inner();
        let mut placements: Option<&'a Placements> = None;
        let mut entries: Vec<Acc<'a>> = Vec::new();
        let mut index: Option<std::collections::HashMap<Key, usize>> = None;
        for timeline in &inner.timelines {
            if !timeline.contains(hour) {
                continue;
            }
            let pause_unknown_hour = timeline.paused_unknown(hour);
            let hour_spans = timeline.hour_spans(hour);
            let mut any_tl_ranges = false;
            for actor in &timeline.actors {
                for obs in &actor.observations {
                    let unpaused = hour_spans.as_ref().and_then(|b| timeline.measure_in(b, obs.at_qpc, obs.end_qpc));
                    let (counts, counts_incomplete) = obs.counts_at(hour);
                    if unpaused.is_none() && counts.is_empty() && !counts_incomplete {
                        continue;
                    }
                    let held = *placements.get_or_insert_with(|| inner.placements.at(hour));
                    let (group_key, country_key) = match Self::country_in(held, obs.country, obs.tag.as_deref(), hour) {
                        ActorCountry::Observer => continue,
                        ActorCountry::Placed { slot, tag } => (Key::Placed(slot), CountryKey::Placed { slot, tag }),
                        ActorCountry::Unplaced { raw, tag, reason } => (Key::Unplaced(raw), CountryKey::Unplaced { raw, tag, reason }),
                    };
                    let idx = if let Some(map) = index.as_mut() {
                        *map.entry(group_key).or_insert_with(|| {
                            let idx = entries.len();
                            entries.push(Acc {
                                key: group_key,
                                country: country_key,
                                counts: Counts::default(),
                                counts_incomplete: false,
                                unpaused: UnpausedAcc::Empty,
                                pause_unknown: false,
                                tl: TlRanges::None,
                            });
                            idx
                        })
                    } else if let Some(pos) = entries.iter().position(|e| e.key == group_key) {
                        pos
                    } else {
                        let idx = entries.len();
                        entries.push(Acc {
                            key: group_key,
                            country: country_key,
                            counts: Counts::default(),
                            counts_incomplete: false,
                            unpaused: UnpausedAcc::Empty,
                            pause_unknown: false,
                            tl: TlRanges::None,
                        });
                        if entries.len() == 32 {
                            let mut map = std::collections::HashMap::with_capacity(64);
                            for (i, e) in entries.iter().enumerate() {
                                map.insert(e.key, i);
                            }
                            index = Some(map);
                        }
                        idx
                    };
                    let entry = &mut entries[idx];
                    if let (CountryKey::Placed { tag: held, .. }, CountryKey::Placed { tag: Some(tag), .. }) = (&mut entry.country, country_key)
                        && held.is_none()
                    {
                        *held = Some(tag);
                    }
                    entry.counts.add(counts);
                    entry.counts_incomplete |= counts_incomplete;
                    if let Some(measured) = unpaused {
                        any_tl_ranges = true;
                        match &mut entry.tl {
                            TlRanges::None => {
                                entry.tl = TlRanges::Single { range: (obs.at_qpc, obs.end_qpc), measured };
                            }
                            TlRanges::Single { range, .. } => {
                                let first = *range;
                                entry.tl = TlRanges::Multi(vec![first, (obs.at_qpc, obs.end_qpc)]);
                            }
                            TlRanges::Multi(ranges) => {
                                ranges.push((obs.at_qpc, obs.end_qpc));
                            }
                        }
                    }
                }
            }
            if any_tl_ranges && let Some(bounds) = hour_spans.as_ref() {
                for entry in &mut entries {
                    match std::mem::replace(&mut entry.tl, TlRanges::None) {
                        TlRanges::None => {}
                        TlRanges::Single { measured, .. } => {
                            entry.unpaused.push(measured);
                            entry.pause_unknown |= pause_unknown_hour;
                        }
                        TlRanges::Multi(mut ranges) => {
                            merge_intervals(&mut ranges);
                            let mut total_ticks = 0u128;
                            let mut total_present = 0u128;
                            let mut complete = true;
                            let mut measured_any = false;
                            for (from, to) in ranges {
                                if let Some(measured) = timeline.measure_in(bounds, from, to) {
                                    total_ticks += measured.ticks;
                                    total_present += measured.present;
                                    complete &= measured.complete;
                                    measured_any = true;
                                }
                            }
                            if measured_any {
                                entry.unpaused.push(Ticks { ticks: total_ticks, present: total_present, frequency: timeline.frequency, complete });
                                entry.pause_unknown |= pause_unknown_hour;
                            }
                        }
                    }
                }
            }
        }
        if entries.len() > 1 {
            entries.sort_unstable_by_key(|e| e.key);
        }
        for entry in &entries {
            f(entry.country, entry.counts, entry.counts_incomplete, entry.unpaused.as_slice(), entry.pause_unknown);
        }
    }

    pub fn countries(&self, hour: i32) -> Vec<CountryHour<'_>> {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum Key {
            Placed(u32),
            Unplaced(u32),
        }
        struct Acc<'a> {
            key: CountryKey<'a>,
            counts: Counts,
            counts_incomplete: bool,
            unpaused: Vec<Ticks>,
            pause_unknown: bool,
            players: BTreeMap<&'a str, (i32, &'a PlayerName)>,
        }
        let mut by_country: BTreeMap<Key, Acc<'_>> = BTreeMap::new();
        for timeline in &self.inner().timelines {
            if !timeline.contains(hour) {
                continue;
            }
            let pause_unknown_hour = timeline.paused_unknown(hour);
            let hour_spans = timeline.hour_spans(hour);
            let mut intervals: BTreeMap<Key, Vec<(u64, u64)>> = BTreeMap::new();
            for actor in &timeline.actors {
                for obs in &actor.observations {
                    let unpaused = hour_spans.as_ref().and_then(|b| timeline.measure_in(b, obs.at_qpc, obs.end_qpc));
                    let (counts, counts_incomplete) = obs.counts_at(hour);
                    if unpaused.is_none() && counts.is_empty() && !counts_incomplete {
                        continue;
                    }
                    let (group_key, country_key) = match self.actor_country(obs, hour) {
                        ActorCountry::Observer => continue,
                        ActorCountry::Placed { slot, tag } => (Key::Placed(slot), CountryKey::Placed { slot, tag }),
                        ActorCountry::Unplaced { raw, tag, reason } => (Key::Unplaced(raw), CountryKey::Unplaced { raw, tag, reason }),
                    };
                    let entry = by_country.entry(group_key).or_insert_with(|| Acc {
                        key: country_key,
                        counts: Counts::default(),
                        counts_incomplete: false,
                        unpaused: Vec::new(),
                        pause_unknown: false,
                        players: BTreeMap::new(),
                    });
                    if let (CountryKey::Placed { tag: held, .. }, CountryKey::Placed { tag: Some(tag), .. }) = (&mut entry.key, country_key) {
                        if held.is_none() {
                            *held = Some(tag);
                        }
                    }
                    entry.counts.add(counts);
                    entry.counts_incomplete |= counts_incomplete;
                    entry.players.insert(actor.player_id.as_str(), (obs.player, &obs.name));
                    if unpaused.is_some() {
                        intervals.entry(group_key).or_default().push((obs.at_qpc, obs.end_qpc));
                    }
                }
            }
            if let Some(bounds) = hour_spans.as_ref() {
                for (group_key, mut ranges) in intervals {
                    merge_intervals(&mut ranges);
                    let mut total_ticks = 0u128;
                    let mut total_present = 0u128;
                    let mut complete = true;
                    let mut measured_any = false;
                    for (from, to) in ranges {
                        if let Some(measured) = timeline.measure_in(bounds, from, to) {
                            total_ticks += measured.ticks;
                            total_present += measured.present;
                            complete &= measured.complete;
                            measured_any = true;
                        }
                    }
                    if measured_any && let Some(entry) = by_country.get_mut(&group_key) {
                        entry.unpaused.push(Ticks { ticks: total_ticks, present: total_present, frequency: timeline.frequency, complete });
                        entry.pause_unknown |= pause_unknown_hour;
                    }
                }
            }
        }
        by_country
            .into_values()
            .map(|acc| CountryHour {
                country: acc.key,
                counts: acc.counts,
                counts_incomplete: acc.counts_incomplete,
                unpaused: acc.unpaused,
                pause_unknown: acc.pause_unknown,
                players: acc
                    .players
                    .into_iter()
                    .map(|(player_id, (player, player_name))| CountryPlayer { player_id, player, player_name })
                    .collect(),
            })
            .collect()
    }

    pub fn memory_bytes(&self) -> usize {
        let inner = self.inner();
        size_of::<Self>()
            + inner.unavailable.as_ref().map_or(0, String::capacity)
            + inner.covered.capacity() * size_of::<(i32, i32)>()
            + inner.timelines.capacity() * size_of::<Timeline>()
            + inner.timelines.iter().map(|t| t.memory_bytes() - size_of::<Timeline>()).sum::<usize>()
            + inner.placements.memory_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(from_qpc: u64, to_qpc: u64, hour: i32, paused: bool, complete: bool) -> Span {
        Span { from_qpc, to_qpc, hour, paused, speed: Some(0), complete }
    }

    #[test]
    fn commands_fact_covers_clock_seams_coop_merging_and_unplaced_actors() {
        let unavail = Commands::unavailable("corrupt command packet");
        assert_eq!(unavail.unavailable_reason(), Some("corrupt command packet"));
        assert!(!unavail.recorded());
        assert!(!unavail.observed(100));

        let t0 = TimelineInput {
            hours: (100, 102),
            session: 7,
            capture: 1,
            world: 2,
            frequency: 1,
            spans: vec![
                span(0, 60, 100, false, true),
                span(60, 120, 100, true, true),
                span(120, 180, 101, false, true),
                span(200, 260, 102, false, false),
            ],
            actors: vec![
                ActorTimeline {
                    actor: 1,
                    player_id: "name:566578".into(),
                    observations: vec![Observation {
                        at_qpc: 0,
                        end_qpc: u64::MAX,
                        country: 300,
                        player: 1,
                        tag: Some("KRR".into()),
                        name: PlayerName::Set("Vexil".into()),
                        counts: vec![HourCounts {
                            hour: 100,
                            counts: Counts { orders: 2, paused_orders: 1, ..Default::default() },
                            incomplete: false,
                        }],
                    }],
                },
                ActorTimeline {
                    actor: 2,
                    player_id: "lifetime:7:1:2:2".into(),
                    observations: vec![Observation {
                        at_qpc: 0,
                        end_qpc: u64::MAX,
                        country: 301,
                        player: 1,
                        tag: Some("KRR".into()),
                        name: PlayerName::NotSet,
                        counts: vec![HourCounts {
                            hour: 100,
                            counts: Counts { orders: 3, unresolved: 1, ..Default::default() },
                            incomplete: true,
                        }],
                    }],
                },
                ActorTimeline {
                    actor: 3,
                    player_id: "name:4d6972".into(),
                    observations: vec![Observation {
                        at_qpc: 0,
                        end_qpc: u64::MAX,
                        country: 400,
                        player: 1,
                        tag: Some("MNN".into()),
                        name: PlayerName::Set("Miral".into()),
                        counts: vec![],
                    }],
                },
                ActorTimeline {
                    actor: 4,
                    player_id: "name:536162".into(),
                    observations: vec![Observation {
                        at_qpc: 0,
                        end_qpc: u64::MAX,
                        country: 0,
                        player: 1,
                        tag: None,
                        name: PlayerName::Set("Sable".into()),
                        counts: vec![],
                    }],
                },
            ],
            unknown_hours: vec![],
            paused_unknown_hours: vec![101],
            clock: vec![ClockChange {
                qpc: 60,
                hour: 100,
                control: ClockControl::Pause,
                paused: true,
                speed: Some(0),
                complete: true,
                by: Some(ClockPlayer { key: 7, name: Some(PlayerName::Set("Vexil".into())), country: Some(300) }),
            }],
        };
        let t1 = TimelineInput {
            hours: (102, 103),
            session: 8,
            capture: 2,
            world: 3,
            frequency: 10,
            spans: vec![
                span(0, 600, 102, false, true),
                span(600, 1200, 103, false, true),
            ],
            actors: vec![],
            unknown_hours: vec![],
            paused_unknown_hours: vec![],
            clock: vec![],
        };
        let placements = vec![
            (300, vec![(100, Placement::Placed(5))]),
            (301, vec![(100, Placement::Placed(5))]),
            (400, vec![(100, Placement::Unplaced("Country 400 has no country link at this hour".into()))]),
        ];
        let commands = Commands::new(true, vec![t0, t1], placements);

        assert_eq!(commands.unavailable_reason(), None);
        assert!(commands.recorded());
        assert!(commands.observed(100));
        assert!(commands.observed(101));
        assert!(!commands.observed(102), "seam hour between two timelines is excluded from coverage");
        assert!(commands.observed(103));
        assert!(!commands.observed(104));

        assert_eq!(
            commands.clock(100),
            vec![ClockReading {
                timeline: 0,
                session: 7,
                recorded_ticks: 120,
                playing_ticks: Some(60),
                frequency: 1,
                complete: true,
                from_qpc: 0,
                to_qpc: 120,
                controls: true,
            }]
        );
        let h102 = commands.clock(102);
        assert_eq!(h102.len(), 2);
        assert_eq!(h102[0].playing_ticks, None);
        assert!(!h102[0].complete);
        assert_eq!(h102[1].session, 8);
        assert_eq!(h102[1].recorded_ticks, 600);
        assert_eq!(h102[1].frequency, 10);

        let actors_100 = commands.actors(100);
        assert_eq!(actors_100.len(), 4);
        assert_eq!(actors_100[0].country, ActorCountry::Placed { slot: 5, tag: Some("KRR") });
        assert_eq!(actors_100[1].player_name, &PlayerName::NotSet);
        assert_eq!(actors_100[1].player_name.label(actors_100[1].player), "Player 1 (name not set)");
        assert!(matches!(actors_100[2].country, ActorCountry::Unplaced { raw: 400, tag: Some("MNN"), reason } if reason.contains("400")));
        assert_eq!(actors_100[3].country, ActorCountry::Observer);

        let countries_100 = commands.countries(100);
        assert_eq!(countries_100.len(), 2, "observer omitted; two coop actors merge onto slot 5, unplaced 400 kept");
        assert_eq!(countries_100[0].country, CountryKey::Placed { slot: 5, tag: Some("KRR") });
        assert_eq!(countries_100[0].counts, Counts { orders: 5, paused_orders: 1, unresolved: 1, unclassified: 0, paused_unresolved: 0 });
        assert!(countries_100[0].counts_incomplete);
        assert_eq!(countries_100[0].unpaused, vec![Ticks { ticks: 60, present: 120, frequency: 1, complete: true }], "coop duration counted once, paused or not");
        assert_eq!(countries_100[0].players.len(), 2);
        assert!(matches!(countries_100[1].country, CountryKey::Unplaced { raw: 400, .. }));

        let clock = commands.clock_changes(100);
        assert_eq!(clock.len(), 1);
        assert_eq!((clock[0].change.word(), clock[0].into_session.ticks), ("Paused".to_owned(), 60));
        assert_eq!(clock[0].country, Some(ActorCountry::Placed { slot: 5, tag: None }));
        assert!(commands.clock_changes(101).is_empty());

        let countries_101 = commands.countries(101);
        assert!(countries_101[0].pause_unknown);
        assert!(commands.memory_bytes() > 0);
    }

    #[test]
    fn lazy_commands_builds_only_on_first_read() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let lazy = Commands::lazy(move || {
            seen.fetch_add(1, Ordering::SeqCst);
            Commands::new(true, Vec::new(), Vec::new())
        });
        assert!(!lazy.is_loaded());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let _ = format!("{lazy:?}");
        let cloned = lazy.clone();
        assert!(!lazy.is_loaded());
        assert!(!cloned.is_loaded());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(lazy.recorded());
        assert!(lazy.is_loaded());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(lazy.recorded());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn zero_duration_incomplete_span_at_boundary_does_not_contaminate_following_complete_span() {
        let t = TimelineInput {
            hours: (100, 100),
            session: 1,
            capture: 1,
            world: 1,
            frequency: 1,
            spans: vec![
                span(100, 100, 100, false, false),
                span(100, 200, 100, false, true),
            ],
            actors: vec![ActorTimeline {
                actor: 1,
                player_id: "p1".into(),
                observations: vec![Observation {
                    at_qpc: 100,
                    end_qpc: 200,
                    country: 300,
                    player: 1,
                    tag: Some("KRR".into()),
                    name: PlayerName::Set("Vexil".into()),
                    counts: vec![],
                }],
            }],
            unknown_hours: vec![],
            paused_unknown_hours: vec![],
            clock: vec![],
        };
        let commands = Commands::new(true, vec![t], vec![(300, vec![(100, Placement::Placed(5))])]);
        let countries = commands.countries(100);
        assert_eq!(countries.len(), 1);
        assert_eq!(countries[0].unpaused, vec![Ticks { ticks: 100, present: 100, frequency: 1, complete: true }]);
    }
}
