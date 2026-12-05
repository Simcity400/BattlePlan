use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use dataset::chart_read::{self, Edge};
use dataset::level::{Held as SeriesHeld, LEVELS, Population, bucket_of, bucket_start, level_span};
use dataset::stream::{Decoder, Record, SEGMENT_SHIFT, segment_starts};
use dataset::{Failure, Instance, Level, Manifest, Recording, Registration, Reported, Shape, State, StateCodec};
use timeline::{Cache, Cursor, Frontier, Quality, Span, StreamCursor};
use views::{Base, Gain, Scope, Slice, Window};

use crate::core::{Content, Damage, Delivery, Found, Progress, Request};

const CURSORS: usize = 2;
const MALFORMED: &str = "a stored stream record does not decode";

pub trait Read {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery;

    fn progress(&mut self, instance: &Instance) -> Progress;
}

pub fn shift_for(hours: i64, px: u32) -> u32 {
    if px == 0 {
        return 0;
    }
    let per = hours.max(1) as f64 / f64::from(px);
    let ideal = (0..31).find(|&s| (1u64 << s) as f64 >= per).unwrap_or(31);
    if LEVELS.contains(&(ideal + 1)) { ideal + 1 } else { ideal }
}

pub fn window_at(branch: Span, scope: &Scope, hour: i32) -> (i32, u32) {
    let hour = hour.clamp(branch.first(), branch.last());
    if let Some((a, z)) = scope.zoom {
        let (a, z) = (a.clamp(branch.first(), hour), z.clamp(branch.first(), hour));
        let shift = shift_for(i64::from(z) - i64::from(a.min(z)) + 1, scope.px);
        return (i32::try_from(bucket_start(bucket_of(a.min(z), shift), shift)).unwrap_or(a).max(branch.first()), shift);
    }
    let first = scope.trailing.map_or(branch.first(), |hours| i32::try_from(i64::from(hour) - i64::from(hours) + 1).unwrap_or(i32::MIN).max(branch.first()));
    let shift = shift_for(i64::from(hour) - i64::from(first) + 1, scope.px);
    let first = if scope.trailing.is_some() { i32::try_from(bucket_start(bucket_of(first, shift), shift)).unwrap_or(first).max(branch.first()) } else { first };
    (first, shift)
}

fn last_at(scope: &Scope, hour: i32) -> i32 {
    scope.zoom.map_or(hour, |(_, z)| hour.min(z.max(i32::MIN)))
}

pub(crate) fn reach(branch: Span, scope: &Scope, hour: i32) -> (i32, i32) {
    let last = last_at(scope, hour).clamp(branch.first(), branch.last());
    (window_at(branch, scope, last).0, last)
}

type Streams = HashMap<(Instance, usize, Option<u32>), StreamCursor>;

fn before(from: i32) -> Result<i32, String> {
    from.checked_sub(1).ok_or_else(|| "nothing is stored before the first representable hour".to_owned())
}

struct Files<'a> {
    cache: &'a Cache,
    recording: &'a Recording,
    instance: &'a Instance,
    chunks: &'a [Span],
    streams: &'a mut Streams,
    failed: Option<(usize, timeline::Error)>,
    reading: Option<usize>,
    lacking: Vec<usize>,
    delivered: Option<i32>,
    malformed: Option<usize>,
}

impl Files<'_> {
    fn cursor(&mut self, chunk: usize, level: Option<u32>) -> Result<Option<&mut StreamCursor>, timeline::Error> {
        let key = (self.instance.clone(), chunk, level);
        if !self.streams.contains_key(&key) {
            let span = level.map_or(self.chunks[chunk], |shift| level_span(self.chunks[chunk], shift));
            let stored = level.map_or(Level::Hour, Level::Shift);
            let Some(cursor) = self.cache.open_stream(&dataset::stream_key(self.recording, self.instance, self.chunks[chunk], stored), span)? else { return Ok(None) };
            self.streams.insert(key.clone(), cursor);
        }
        Ok(self.streams.get_mut(&key))
    }

    fn damage(&mut self) -> Option<(usize, timeline::Error)> {
        let failed = self.failed.take();
        if failed.is_some() {
            return failed;
        }
        let read = self.malformed.take().or(self.reading.filter(|_| self.lacking.is_empty()));
        read.map(|chunk| (chunk, timeline::Error::Corrupt(MALFORMED)))
    }

    fn lacks(&mut self, chunk: usize, level: Option<u32>, delivered: i32) {
        if !self.lacking.contains(&chunk) {
            self.lacking.push(chunk);
        }
        if level.is_none() {
            self.delivered = Some(self.delivered.map_or(delivered, |held| held.min(delivered)));
        }
    }

    fn fail(&mut self, chunk: usize, error: timeline::Error) -> String {
        let said = error.to_string();
        self.failed.get_or_insert((chunk, error));
        said
    }

    fn each(&mut self, chunk: usize, level: Option<u32>, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        self.reading = Some(chunk);
        let read = match self.cursor(chunk, level) {
            Ok(Some(cursor)) => {
                let span = cursor.span();
                let (from, through) = (from.max(span.first()), through.min(span.last()));
                if from > through {
                    return before(from);
                }
                let read = cursor.each_hour(from, through, |hour, bytes| each(hour, bytes)).map(|p| p.shows);
                if let Ok(shows) = read.as_ref().copied()
                    && shows < through
                {
                    self.lacks(chunk, level, shows);
                }
                read
            }
            Ok(None) => {
                self.lacks(chunk, level, from.saturating_sub(1));
                return before(from);
            }
            Err(error) => Err(error),
        };
        read.map_err(|error| self.fail(chunk, error))
    }
}

impl chart_read::Source for Files<'_> {
    fn chunks(&self) -> &[Span] {
        self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        self.each(chunk, None, from, through, each)
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        self.each(chunk, Some(LEVELS[level]), from, through, each)
    }
}

struct Held {
    window: Weak<Window>,
    generation: u64,
    first: i32,
    shift: u32,
    edge: Option<Edge>,
    decoder: Decoder,
}

struct SeriesStepper {
    chunk: usize,
    hour: i32,
    seen_at: i32,
    decoder: Decoder,
    population: Population,
    state: Option<Arc<State>>,
}

fn segment_start(hour: i32, chunk_first: i32) -> i32 {
    i32::try_from((i64::from(hour) >> SEGMENT_SHIFT) << SEGMENT_SHIFT).unwrap_or(chunk_first).max(chunk_first)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReportFile {
    Absent,
    Readable,
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReportStatus {
    Listed(Reported),
    Unlisted,
    Absent,
    Unreadable { why: String, last: Option<Reported> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FileFrontier {
    Absent,
    At(i32, Option<i32>),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChunkObserved {
    Damaged(String),
    Whole,
    Invalidated,
    Files { chain: Option<FileFrontier>, streams: Vec<FileFrontier> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Observed {
    report: ReportStatus,
    bakes: u64,
    chunks: Vec<ChunkObserved>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadMeters {
    pub chain_payloads: u64,
    pub chain_bytes: u64,
    pub series_hour_entries: u64,
    pub series_hour_bytes: u64,
    pub chart_level_entries: u64,
    pub chart_level_bytes: u64,
    pub chart_hour_entries: u64,
    pub chart_hour_bytes: u64,
    pub history_hour_entries: u64,
    pub history_hour_bytes: u64,
    pub log_level_entries: u64,
    pub log_level_bytes: u64,
    pub log_hour_entries: u64,
    pub log_hour_bytes: u64,
    pub log_occurrences: u64,
    pub series_rows_built: u64,
    pub series_seeks: u64,
    pub refreshes: u64,
}

impl ReadMeters {
    pub fn payload_bytes(self) -> u64 {
        self.chain_bytes
            + self.series_hour_bytes
            + self.chart_level_bytes
            + self.chart_hour_bytes
            + self.history_hour_bytes
            + self.log_level_bytes
            + self.log_hour_bytes
    }

    pub fn decoded_entries(self) -> u64 {
        self.chain_payloads
            + self.series_hour_entries
            + self.chart_level_entries
            + self.chart_hour_entries
            + self.history_hour_entries
            + self.log_level_entries
            + self.log_hour_entries
    }

    pub fn delta(self, before: Self) -> Self {
        Self {
            chain_payloads: self.chain_payloads - before.chain_payloads,
            chain_bytes: self.chain_bytes - before.chain_bytes,
            series_hour_entries: self.series_hour_entries - before.series_hour_entries,
            series_hour_bytes: self.series_hour_bytes - before.series_hour_bytes,
            chart_level_entries: self.chart_level_entries - before.chart_level_entries,
            chart_level_bytes: self.chart_level_bytes - before.chart_level_bytes,
            chart_hour_entries: self.chart_hour_entries - before.chart_hour_entries,
            chart_hour_bytes: self.chart_hour_bytes - before.chart_hour_bytes,
            history_hour_entries: self.history_hour_entries - before.history_hour_entries,
            history_hour_bytes: self.history_hour_bytes - before.history_hour_bytes,
            log_level_entries: self.log_level_entries - before.log_level_entries,
            log_level_bytes: self.log_level_bytes - before.log_level_bytes,
            log_hour_entries: self.log_hour_entries - before.log_hour_entries,
            log_hour_bytes: self.log_hour_bytes - before.log_hour_bytes,
            log_occurrences: self.log_occurrences - before.log_occurrences,
            series_rows_built: self.series_rows_built - before.series_rows_built,
            series_seeks: self.series_seeks - before.series_seeks,
            refreshes: self.refreshes - before.refreshes,
        }
    }
}

pub struct Store {
    cache: Cache,
    recording: Recording,
    span: Span,
    chunks: Vec<Span>,
    dispositions: HashMap<String, Reported>,
    report_stamp: Option<Option<(u64, std::time::SystemTime)>>,
    report_file: ReportFile,
    cursors: HashMap<(Instance, usize), Vec<Cursor<StateCodec>>>,
    registered: fn(&str) -> Option<Registration>,
    whole: HashSet<(Instance, usize)>,
    damaged: HashMap<(Instance, usize), String>,
    streams: Streams,
    windows: HashMap<(Instance, Scope), Held>,
    series_steppers: HashMap<Instance, SeriesStepper>,
    last_series_hours: (Option<i32>, Option<i32>),
    reopened_at: Option<i32>,
    refreshes: u64,
    bakes: u64,
    observed: HashMap<String, (Observed, u64)>,
    cost: chart_read::Cost,
    log_cost: dataset::log_read::Cost,
    meters: ReadMeters,
    series_rows_built: u64,
    series_seeks: u64,
}

fn tagged(gains: Vec<chart_read::Gain>, shift: u32) -> Vec<(i32, Gain)> {
    gains
        .into_iter()
        .map(|gain| {
            let hour = match &gain {
                chart_read::Gain::Hour { hour, .. } => *hour,
                chart_read::Gain::Closed { bucket } => i32::try_from(bucket_start(bucket + 1, shift)).unwrap_or(i32::MAX),
            };
            (hour, Gain::Series(gain))
        })
        .collect()
}

fn add(total: &mut chart_read::Cost, cost: chart_read::Cost) {
    total.level_entries += cost.level_entries;
    total.level_bytes += cost.level_bytes;
    total.window_records += cost.window_records;
    total.warm_records += cost.warm_records;
    total.hour_entries += cost.hour_entries;
    total.hour_bytes += cost.hour_bytes;
}

impl Store {
    pub fn new(cache: Cache, recording: Recording, branch: Span, registered: fn(&str) -> Option<Registration>) -> Self {
        let mut store = Self {
            cache,
            recording,
            span: branch,
            chunks: dataset::chunks(branch),
            dispositions: HashMap::new(),
            report_stamp: None,
            report_file: ReportFile::Absent,
            cursors: HashMap::new(),
            registered,
            whole: HashSet::new(),
            damaged: HashMap::new(),
            streams: HashMap::new(),
            windows: HashMap::new(),
            series_steppers: HashMap::new(),
            last_series_hours: (None, None),
            reopened_at: None,
            refreshes: 0,
            bakes: 0,
            observed: HashMap::new(),
            cost: chart_read::Cost::default(),
            log_cost: dataset::log_read::Cost::default(),
            meters: ReadMeters::default(),
            series_rows_built: 0,
            series_seeks: 0,
        };
        store.reread_report();
        store
    }

    pub fn bake_ended(&mut self) {
        self.bakes += 1;
        self.damaged.clear();
        self.series_steppers.clear();
        self.last_series_hours = (None, None);
        self.reopened_at = None;
        self.report_stamp = None;
        self.reread_report();
    }

    fn reread_report(&mut self) {
        let manifest = Manifest { recording: self.recording.clone(), span: self.span };
        let seen = std::fs::metadata(dataset::report_path(&self.cache, &manifest)).ok().map(|m| (m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH)));
        if self.report_stamp == Some(seen) {
            return;
        }
        let registered = self.registered;
        match dataset::read_report(&self.cache, &manifest, |name| registered(name).map(|registration| registration.descriptor().version)) {
            Ok(Some(lines)) => {
                self.report_stamp = Some(seen);
                self.report_file = ReportFile::Readable;
                self.dispositions = lines.into_iter().collect();
            }
            Ok(None) => {
                self.report_stamp = Some(seen);
                self.report_file = ReportFile::Absent;
                self.dispositions.clear();
            }
            Err(error) => {
                self.report_stamp = None;
                self.report_file = ReportFile::Unreadable(error.to_string());
            }
        }
    }

    fn report_status(&self, instance: &Instance) -> ReportStatus {
        let name = instance.to_string();
        match &self.report_file {
            ReportFile::Absent => ReportStatus::Absent,
            ReportFile::Readable => match self.dispositions.get(&name) {
                Some(reported) => ReportStatus::Listed(reported.clone()),
                None => ReportStatus::Unlisted,
            },
            ReportFile::Unreadable(why) => ReportStatus::Unreadable { why: why.clone(), last: self.dispositions.get(&name).cloned() },
        }
    }

    fn derive_revision(&mut self, instance: &Instance, current: Observed) -> u64 {
        match self.observed.entry(instance.to_string()) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert((current, 0));
                0
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                let (last, revision) = slot.get_mut();
                if *last != current {
                    *last = current;
                    *revision += 1;
                }
                *revision
            }
        }
    }

    fn withheld(&self, instance: &Instance) -> Option<Found> {
        match self.report_status(instance) {
            ReportStatus::Listed(Reported::Withheld(why)) | ReportStatus::Unreadable { last: Some(Reported::Withheld(why)), .. } => {
                Some(Found::Failed(format!("The bake withheld {instance}: {why}")))
            }
            ReportStatus::Unreadable { why, last: None } => {
                Some(Found::Failed(format!("The bake's report cannot be read, so whether {instance} was withheld is not known: {why}")))
            }
            ReportStatus::Absent | ReportStatus::Unlisted | ReportStatus::Listed(_) | ReportStatus::Unreadable { last: Some(_), .. } => None,
        }
    }

    pub fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    pub fn refreshes(&self) -> u64 {
        self.refreshes
    }

    pub fn cost(&self) -> chart_read::Cost {
        self.cost
    }

    pub fn log_cost(&self) -> dataset::log_read::Cost {
        self.log_cost
    }

    pub fn series_rows_built(&self) -> u64 {
        self.series_rows_built
    }

    pub fn series_seeks(&self) -> u64 {
        self.series_seeks
    }

    pub fn read_meters(&self) -> ReadMeters {
        ReadMeters {
            refreshes: self.refreshes,
            series_rows_built: self.series_rows_built,
            series_seeks: self.series_seeks,
            ..self.meters
        }
    }

    fn record_window_cost(&mut self, series: bool, cost: chart_read::Cost) {
        add(&mut self.cost, cost);
        if series {
            self.meters.chart_level_entries += cost.level_entries;
            self.meters.chart_level_bytes += cost.level_bytes;
            self.meters.chart_hour_entries += cost.hour_entries;
            self.meters.chart_hour_bytes += cost.hour_bytes;
        } else {
            self.meters.history_hour_entries += cost.hour_entries;
            self.meters.history_hour_bytes += cost.hour_bytes;
        }
    }

    #[cfg(test)]
    pub(crate) fn windows(&self) -> usize {
        self.windows.len()
    }

    #[cfg(test)]
    pub(crate) fn series_steppers(&self) -> usize {
        self.series_steppers.len()
    }

    pub fn repaired(&mut self, damage: &Damage) {
        if let Some(at) = self.chunks.iter().position(|c| *c == damage.chunk) {
            self.damaged.remove(&(damage.instance.clone(), at));
            self.series_steppers.retain(|i, s| !(i == &damage.instance && s.chunk == at));
        }
    }

    fn cursor(&mut self, instance: &Instance, chunk: usize, hour: i32) -> Result<Option<&mut Cursor<StateCodec>>, timeline::Error> {
        let key = (instance.clone(), chunk);
        let pool = self.cursors.get(&key).map_or(&[][..], Vec::as_slice);
        let behind = pool.iter().enumerate().filter_map(|(i, c)| c.position().filter(|p| p.hour <= hour).map(|p| (p.hour, i))).max().map(|(_, i)| i);
        let nearest = pool.iter().enumerate().min_by_key(|(_, c)| c.position().map_or(i32::MAX, |p| p.hour)).map(|(i, _)| i);
        let at = match (behind, nearest) {
            (Some(i), _) => i,
            (None, Some(i)) if pool.len() >= CURSORS => i,
            _ => {
                let cache_key = dataset::cache_key(&self.recording, instance, self.chunks[chunk]);
                let Some(cursor) = self.cache.open(&cache_key, self.chunks[chunk], StateCodec::of(instance.descriptor))? else { return Ok(None) };
                let pool = self.cursors.entry(key.clone()).or_default();
                pool.push(cursor);
                pool.len() - 1
            }
        };
        Ok(self.cursors.get_mut(&key).and_then(|pool| pool.get_mut(at)))
    }

    fn at(&mut self, instance: &Instance, chunk: usize, hour: i32) -> Result<Option<Found>, timeline::Error> {
        self.refreshes += 1;
        let Some(cursor) = self.cursor(instance, chunk, hour)? else { return Ok(None) };
        let outcome = match cursor.position() {
            Some(held) if held.hour <= hour => cursor.step_to(hour),
            _ => cursor.seek(hour),
        };
        let stats = cursor.take_read_stats();
        let state = outcome.as_ref().ok().and_then(|_| cursor.state().map(Arc::clone));
        self.meters.chain_payloads += stats.payloads;
        self.meters.chain_bytes += stats.payload_bytes;
        let position = outcome?;
        let state = state.ok_or(timeline::Error::Corrupt("no state at a resolved position"))?;
        Ok(Some(Found::Reading { shows: position.shows, quality: position.quality, content: Content::Table(state) }))
    }

    fn table(&mut self, instance: &Instance, request: &Request, chunk: usize) -> Found {
        for at in (0..=chunk).rev() {
            if let Some(why) = self.damaged.get(&(instance.clone(), at)) {
                return Found::Damaged { chunk: self.chunks[at], why: why.clone(), bake: self.bakes };
            }
            let hour = if at == chunk { request.hour } else { self.chunks[at].last() };
            match self.at(instance, at, hour) {
                Ok(Some(Found::Reading { shows, quality, content })) => {
                    if shows < hour {
                        self.forget(instance, at);
                    }
                    let quality = if at == chunk { quality } else { Quality::Beyond };
                    return Found::Reading { shows, quality, content };
                }
                Ok(_) => {
                    self.forget(instance, at);
                }
                Err(error) => {
                    return match Failure::of(&error, instance, self.chunks[at]) {
                        Failure::Damaged { chunk, .. } => {
                            let why = error.to_string();
                            self.lose(instance, at, why.clone());
                            Found::Damaged { chunk, why, bake: self.bakes }
                        }
                        Failure::Other(why) => Found::Failed(why),
                    };
                }
            }
        }
        Found::Nothing
    }

    fn forget(&mut self, instance: &Instance, chunk: usize) -> bool {
        let key = (instance.clone(), chunk);
        let stale = self.whole.remove(&key);
        if stale {
            self.cursors.remove(&key);
            self.streams.retain(|(i, c, _), _| !(i == instance && *c == chunk));
            self.series_steppers.retain(|i, s| !(i == instance && s.chunk == chunk));
            if let Some((last, _)) = self.observed.get_mut(&instance.to_string())
                && let Some(slot) = last.chunks.get_mut(chunk)
            {
                *slot = ChunkObserved::Invalidated;
            }
        }
        stale
    }

    fn lose(&mut self, instance: &Instance, chunk: usize, why: String) {
        self.cursors.remove(&(instance.clone(), chunk));
        self.whole.remove(&(instance.clone(), chunk));
        self.streams.retain(|(i, c, _), _| !(i == instance && *c == chunk));
        self.windows.retain(|(i, _), _| i != instance);
        self.series_steppers.remove(instance);
        self.damaged.insert((instance.clone(), chunk), why);
    }

    fn take_stepper(&mut self, instance: &Instance) -> Option<SeriesStepper> {
        self.series_steppers.remove(instance)
    }

    fn put_stepper(&mut self, instance: Instance, stepper: SeriesStepper) {
        let (cur, prev) = self.last_series_hours;
        self.series_steppers.retain(|_, s| {
            s.state.as_ref().is_some_and(|st| {
                Arc::strong_count(st) > 1 || (st.missing.is_some() && (Some(s.seen_at) == cur || Some(s.seen_at) == prev))
            })
        });
        self.series_steppers.insert(instance, stepper);
    }

    fn hour_cursor(&mut self, instance: &Instance, chunk: usize) -> Result<Option<&mut StreamCursor>, timeline::Error> {
        let key = (instance.clone(), chunk, None);
        if !self.streams.contains_key(&key) {
            let span = self.chunks[chunk];
            let Some(cursor) = self.cache.open_stream(&dataset::stream_key(&self.recording, instance, span, Level::Hour), span)? else {
                return Ok(None);
            };
            self.streams.insert(key.clone(), cursor);
        }
        Ok(self.streams.get_mut(&key))
    }

    fn series_at(&mut self, instance: &Instance, request: &Request, chunk: usize, again: bool) -> Found {
        if Some(request.hour) != self.last_series_hours.0 {
            self.last_series_hours = (Some(request.hour), self.last_series_hours.0);
        }
        for at in (0..=chunk).rev() {
            if let Some(why) = self.damaged.get(&(instance.clone(), at)) {
                return Found::Damaged { chunk: self.chunks[at], why: why.clone(), bake: self.bakes };
            }
            let span = self.chunks[at];
            let want = if at == chunk { request.hour } else { span.last() };
            let fine = {
                self.refreshes += 1;
                match self.hour_cursor(instance, at).and_then(|c| c.map(StreamCursor::refresh).transpose()) {
                    Ok(Some(frontier)) => frontier.fine_through,
                    Ok(None) => {
                        let stale = self.forget(instance, at);
                        if stale && again {
                            return self.series_at(instance, request, chunk, false);
                        }
                        continue;
                    }
                    Err(error) => return self.failure(instance, Some((at, error)), String::new()),
                }
            };
            if fine < span.first() {
                let stale = self.forget(instance, at);
                if stale && again {
                    return self.series_at(instance, request, chunk, false);
                }
                continue;
            }
            let target = want.min(fine);
            if target < want {
                self.forget(instance, at);
            }
            let segment = segment_start(target, span.first());
            let existing = self.take_stepper(instance);
            let (mut stepper, from, seeked) = match existing {
                Some(mut s) if (s.chunk == at && s.hour <= target) || s.chunk < at => {
                    let next = if s.chunk == at { s.hour.saturating_add(1) } else { segment };
                    let from = next.max(segment);
                    if s.chunk != at || from > next {
                        s.chunk = at;
                        s.decoder = Decoder::default();
                    }
                    (s, from, false)
                }
                _ => (
                    SeriesStepper {
                        chunk: at,
                        hour: segment,
                        seen_at: request.hour,
                        decoder: Decoder::default(),
                        population: Population::default(),
                        state: None,
                    },
                    segment,
                    true,
                ),
            };
            let state = if !seeked && stepper.hour == target && let Some(cached) = stepper.state.as_ref() {
                Arc::clone(cached)
            } else {
                if seeked {
                    self.series_seeks += 1;
                }
                let mut failed: Result<(), String> = Ok(());
                let mut changed = seeked;
                let mut last_read: Option<i32> = None;
                let first = span.first();
                let cursor = self.streams.get_mut(&(instance.clone(), at, None)).expect("hour stream cursor opened");
                let read = cursor.each_hour(from, target, |hour, bytes| {
                    self.cost.hour_entries += 1;
                    self.cost.hour_bytes += bytes.len() as u64;
                    self.meters.series_hour_entries += 1;
                    self.meters.series_hour_bytes += bytes.len() as u64;
                    if failed.is_err() {
                        return;
                    }
                    let need_seed = (seeked && hour == from) || hour == first || segment_starts(hour);
                    match stepper.decoder.hour(hour, bytes) {
                        Ok(records) if need_seed && !records.iter().any(|r| matches!(r, Record::Seed { .. })) => {
                            failed = Err(format!("the hour stream holds no seed at {hour}, where a read must start"));
                        }
                        Ok(records) => {
                            let delta = stepper.population.hour(hour, &records);
                            if !delta.is_empty() {
                                changed = true;
                                stepper.population.state.retain(|_, h| *h != SeriesHeld::Absent);
                            }
                            last_read = Some(hour);
                        }
                        Err(error) => failed = Err(format!("the stream does not decode at hour {hour}: {error}")),
                    }
                });
                match read {
                    Err(error) => return self.failure(instance, Some((at, error)), String::new()),
                    Ok(_) if let Err(why) = failed => {
                        return self.failure(instance, Some((at, timeline::Error::Corrupt(MALFORMED))), why);
                    }
                    Ok(position) if position.shows < target || last_read != Some(target) => {
                        let stale = self.forget(instance, at);
                        if stale && again {
                            return self.series_at(instance, request, chunk, false);
                        }
                        return self.failure(
                            instance,
                            Some((at, timeline::Error::Corrupt(MALFORMED))),
                            format!("the hour stream ended at {} before the requested hour {target}", position.shows),
                        );
                    }
                    Ok(_) => {}
                }
                stepper.hour = target;
                if !changed && let Some(cached) = stepper.state.as_ref() {
                    Arc::clone(cached)
                } else {
                    let built = views::series::state(instance.descriptor, &stepper.population.state);
                    self.series_rows_built += built.table.len() as u64;
                    stepper.state = Some(Arc::clone(&built));
                    built
                }
            };
            stepper.seen_at = request.hour;
            self.put_stepper(instance.clone(), stepper);
            let quality = if at == chunk && target == request.hour { Quality::Exact } else { Quality::Beyond };
            return Found::Reading { shows: target, quality, content: Content::Table(state) };
        }
        Found::Nothing
    }

    fn observe_chunk(&mut self, instance: &Instance, registration: Option<Registration>, chunk: usize) -> (Option<Frontier>, ChunkObserved) {
        let span = self.chunks[chunk];
        let key = (instance.clone(), chunk);
        if let Some(why) = self.damaged.get(&key) {
            return (None, ChunkObserved::Damaged(why.clone()));
        }
        if self.whole.contains(&key) {
            return (Some(Frontier { fine_through: span.last(), coarse_through: Some(span.last()) }), ChunkObserved::Whole);
        }
        let Some(registration) = registration else {
            return (None, ChunkObserved::Files { chain: None, streams: Vec::new() });
        };
        self.refreshes += 1;
        let keys = dataset::unit_keys(&self.recording, registration, instance, span);
        let mut fine = span.last();
        let mut coarse = Some(span.last());
        let mut complete = true;
        let chain = keys.chain.as_ref().map(|chain_key| match self.cache.open(chain_key, span, StateCodec::of(instance.descriptor)) {
            Ok(Some(cursor)) => {
                let f = cursor.frontier();
                fine = f.fine_through;
                coarse = f.coarse_through;
                FileFrontier::At(f.fine_through, f.coarse_through)
            }
            Ok(None) => {
                complete = false;
                FileFrontier::Absent
            }
            Err(error) => {
                complete = false;
                FileFrontier::Error(error.to_string())
            }
        });
        let mut streams = Vec::with_capacity(keys.streams.len());
        for (level, stream_key) in &keys.streams {
            match self.cache.open_stream(stream_key, level.span(span)) {
                Ok(Some(cursor)) => {
                    let f = cursor.frontier();
                    let hour = match level {
                        Level::Hour => f.fine_through,
                        Level::Shift(shift) => i32::try_from(((i64::from(f.fine_through) + 1) << shift) - 1).unwrap_or(i32::MAX).min(span.last()),
                    };
                    fine = fine.min(hour);
                    coarse = coarse.map(|c| c.min(hour));
                    streams.push(FileFrontier::At(f.fine_through, f.coarse_through));
                }
                Ok(None) => {
                    complete = false;
                    streams.push(FileFrontier::Absent);
                }
                Err(error) => {
                    complete = false;
                    streams.push(FileFrontier::Error(error.to_string()));
                }
            }
        }
        let frontier = (complete && fine >= span.first()).then_some(Frontier { fine_through: fine, coarse_through: coarse });
        if frontier.is_some_and(|f| f.fine_through == span.last() && f.coarse_through == Some(span.last())) {
            self.whole.insert(key);
            return (frontier, ChunkObserved::Whole);
        }
        (frontier, ChunkObserved::Files { chain, streams })
    }

    fn files<'a>(cache: &'a Cache, recording: &'a Recording, instance: &'a Instance, chunks: &'a [Span], streams: &'a mut Streams) -> Files<'a> {
        Files { cache, recording, instance, chunks, streams, failed: None, reading: None, lacking: Vec::new(), delivered: None, malformed: None }
    }

    fn supported(&mut self, instance: &Instance, registration: Registration, chunk: usize) -> Result<Option<Frontier>, timeline::Error> {
        let span = self.chunks[chunk];
        let key = (instance.clone(), chunk);
        if self.whole.contains(&key) {
            return Ok(Some(Frontier { fine_through: span.last(), coarse_through: Some(span.last()) }));
        }
        self.refreshes += 1;
        let frontier = dataset::frontier(&self.cache, &self.recording, registration, instance, span)?;
        if frontier.is_some_and(|f| f.fine_through == span.last() && f.coarse_through == Some(span.last())) {
            self.whole.insert(key);
        }
        Ok(frontier)
    }

    fn shown(&mut self, instance: &Instance, registration: Registration, from: i32, hour: i32) -> Result<Option<i32>, (usize, timeline::Error)> {
        let (Some(a), Some(z)) = (dataset::chunk_of(&self.chunks, from), dataset::chunk_of(&self.chunks, hour)) else { return Ok(None) };
        for chunk in a..=z {
            let span = self.chunks[chunk];
            let through = self.supported(instance, registration, chunk).map_err(|error| (chunk, error))?.map(|f| f.fine_through).filter(|&t| t >= span.first().max(from));
            match through {
                Some(t) if t >= span.last() => {}
                Some(t) => return Ok(Some(t.min(hour))),
                None if chunk == a => return Ok(None),
                None => return Ok(Some((span.first() - 1).min(hour))),
            }
        }
        Ok(Some(hour))
    }

    fn failure(&mut self, instance: &Instance, failed: Option<(usize, timeline::Error)>, why: String) -> Found {
        match failed {
            Some((chunk, error)) => match Failure::of(&error, instance, self.chunks[chunk]) {
                Failure::Damaged { chunk: span, .. } => {
                    let why = if why.is_empty() { error.to_string() } else { why };
                    self.lose(instance, chunk, why.clone());
                    Found::Damaged { chunk: span, why, bake: self.bakes }
                }
                Failure::Other(why) => Found::Failed(why),
            },
            None => Found::Failed(why),
        }
    }

    fn window(&mut self, instance: &Instance, request: &Request, scope: &Scope, again: bool) -> Found {
        let (Some(head), Some(tail)) = (self.chunks.first(), self.chunks.last()) else { return Found::Outside };
        let Some(branch) = Span::new(head.first(), tail.last()) else { return Found::Outside };
        let asked = request.hour;
        let hour = last_at(scope, asked).max(branch.first());
        let series = instance.descriptor.shape != Shape::History;
        let (first, shift) = window_at(branch, scope, hour);
        let (Some(a), Some(z)) = (dataset::chunk_of(&self.chunks, first), dataset::chunk_of(&self.chunks, hour)) else { return Found::Outside };
        if let Some((chunk, why)) = (a..=z).find_map(|c| self.damaged.get(&(instance.clone(), c)).map(|why| (c, why))) {
            return Found::Damaged { chunk: self.chunks[chunk], why: why.clone(), bake: self.bakes };
        }
        let Some(registration) = (self.registered)(instance.name()) else {
            return Found::Failed(format!("{instance} is not a registered dataset, so the files it is baked into are not known"));
        };
        let key = (instance.clone(), scope.clone());
        self.windows.retain(|_, held| held.window.strong_count() > 0);
        let reuse = self.windows.get(&key).and_then(|h| {
            let w = h.window.upgrade()?;
            if (h.generation != request.generation && hour > w.through()) || h.first != first || w.read > hour {
                return None;
            }
            if !series || h.shift == shift {
                return Some((w, false));
            }
            if h.shift > shift {
                return None;
            }
            let upgrade = chart_read::level_for(shift) > chart_read::level_for(h.shift)
                && hour > w.through()
                && self.reopened_at != Some(request.hour);
            Some((w, upgrade))
        });
        if reuse.is_none() {
            self.windows.remove(&key);
        }
        let from = reuse.as_ref().map_or(first, |(window, _)| window.through() + 1);
        let shows = if from > hour {
            Some(hour)
        } else {
            match self.shown(instance, registration, from, hour) {
                Ok(shows) => shows,
                Err((chunk, error)) => {
                    self.windows.remove(&key);
                    return self.failure(instance, Some((chunk, error)), String::new());
                }
            }
        };
        let Some(shows) = shows.or_else(|| reuse.as_ref().map(|(window, _)| window.through())) else {
            self.windows.remove(&key);
            return Found::Nothing;
        };
        let mut files = Self::files(&self.cache, &self.recording, instance, &self.chunks, &mut self.streams);
        let mut cost = chart_read::Cost::default();
        let mut upgraded = false;
        let result = match reuse {
            Some((window, upgrade)) => {
                let held = self.windows.get_mut(&key).expect("a held window");
                held.generation = request.generation;
                let extended = Self::extend(&mut files, held, window, shows, series, &mut cost);
                if upgrade && cost.hour_bytes > 0 && matches!(extended, Ok(Some(_))) {
                    match Self::open(&mut files, first, shows, shift, series, &mut cost) {
                        Ok(Some((mut opened, next))) => {
                            opened.generation = request.generation;
                            self.windows.insert(key.clone(), opened);
                            upgraded = true;
                            Ok(Some(next))
                        }
                        other => other.map(|o| o.map(|(_, w)| w)),
                    }
                } else {
                    extended
                }
            }
            None => Self::open(&mut files, first, shows, shift, series, &mut cost).map(|opened| {
                opened.map(|(mut held, window)| {
                    held.generation = request.generation;
                    self.windows.insert(key.clone(), held);
                    window
                })
            }),
        };
        if upgraded {
            self.reopened_at = Some(request.hour);
        }
        let failed = files.damage();
        let lacking = std::mem::take(&mut files.lacking);
        let delivered = files.delivered.filter(|&cap| result.is_err() && failed.is_none() && cap >= first);
        self.record_window_cost(series, cost);
        if let Some(cap) = delivered {
            let mut files = Self::files(&self.cache, &self.recording, instance, &self.chunks, &mut self.streams);
            let mut cost = chart_read::Cost::default();
            if let Err(why) = Self::open(&mut files, first, cap, shift, series, &mut cost)
                && files.lacking.is_empty()
                && let Some(damage) = files.damage()
            {
                self.record_window_cost(series, cost);
                self.windows.remove(&key);
                return self.failure(instance, Some(damage), why);
            }
            self.record_window_cost(series, cost);
        }
        let stale = lacking.into_iter().fold(false, |stale, chunk| self.forget(instance, chunk) | stale);
        if stale && again && failed.is_none() {
            self.windows.remove(&key);
            return self.window(instance, request, scope, false);
        }
        match result {
            Ok(Some(window)) => {
                let through = window.through().min(hour);
                if through < window.read || through < first {
                    return Found::Nothing;
                }
                let (shows, quality) = if through == hour { (asked, Quality::Exact) } else { (through, Quality::Beyond) };
                Found::Reading { shows, quality, content: Content::Window(Slice { window, through }) }
            }
            Ok(None) => Found::Nothing,
            Err(why) => {
                self.windows.remove(&key);
                self.failure(instance, failed, why)
            }
        }
    }

    fn log(&mut self, instance: &Instance, request: &Request, scope: &Scope, ask: &views::LogAsk, again: bool) -> Found {
        let hour = request.hour;
        let (Some(last), Some(head)) = (dataset::chunk_of(&self.chunks, hour), self.chunks.first()) else { return Found::Outside };
        let first = head.first();
        if let Some((chunk, why)) = (0..=last).find_map(|c| self.damaged.get(&(instance.clone(), c)).map(|why| (c, why))) {
            return Found::Damaged { chunk: self.chunks[chunk], why: why.clone(), bake: self.bakes };
        }
        let Some(registration) = (self.registered)(instance.name()) else {
            return Found::Failed(format!("{instance} is not a registered dataset, so the files it is baked into are not known"));
        };
        let key = (instance.clone(), scope.clone());
        self.windows.retain(|_, held| held.window.strong_count() > 0);
        let reuse = self.windows.get(&key).and_then(|h| h.window.upgrade().filter(|w| (h.generation == request.generation || hour <= w.through()) && w.read <= hour));
        if reuse.is_none() {
            self.windows.remove(&key);
        }
        let from = reuse.as_ref().map_or(first, |window| window.through() + 1);
        let shows = if from > hour {
            Some(hour)
        } else {
            match self.shown(instance, registration, from, hour) {
                Ok(shows) => shows,
                Err((chunk, error)) => {
                    self.windows.remove(&key);
                    return self.failure(instance, Some((chunk, error)), String::new());
                }
            }
        };
        let Some(shows) = shows.or_else(|| reuse.as_ref().map(|window| window.through())) else {
            self.windows.remove(&key);
            return Found::Nothing;
        };
        let mut files = Self::files(&self.cache, &self.recording, instance, &self.chunks, &mut self.streams);
        let mut cost = dataset::log_read::Cost::default();
        let fresh = |files: &mut Files<'_>, cost: &mut dataset::log_read::Cost, windows: &mut HashMap<(Instance, Scope), Held>| {
            dataset::log_read::page(files, shows, ask.ask()).map(|page| {
                cost.add(page.cost);
                let window = Window::new(Base::Log(Box::new(page)), first, shows, Vec::new());
                windows.insert(key.clone(), Held { window: Arc::downgrade(&window), generation: request.generation, first, shift: 0, edge: None, decoder: Decoder::default() });
                Some(window)
            })
        };
        let result = match reuse {
            Some(window) => {
                if let Some(held) = self.windows.get_mut(&key) {
                    held.generation = request.generation;
                }
                match Self::log_extend(&mut files, window, shows, ask.filter.as_ref(), &mut cost) {
                    Ok(Some(window)) => Ok(Some(window)),
                    Ok(None) => fresh(&mut files, &mut cost, &mut self.windows),
                    Err(why) => Err(why),
                }
            }
            None => fresh(&mut files, &mut cost, &mut self.windows),
        };
        self.log_cost.add(cost);
        self.meters.log_level_entries += cost.level_entries;
        self.meters.log_level_bytes += cost.level_bytes;
        self.meters.log_hour_entries += cost.hour_entries;
        self.meters.log_hour_bytes += cost.hour_bytes;
        self.meters.log_occurrences += cost.occurrences;
        let failed = files.damage();
        let lacking = std::mem::take(&mut files.lacking);
        let stale = lacking.into_iter().fold(false, |stale, chunk| self.forget(instance, chunk) | stale);
        if stale && again && failed.is_none() {
            self.windows.remove(&key);
            return self.log(instance, request, scope, ask, false);
        }
        match result {
            Ok(Some(window)) => {
                let through = window.through().min(hour);
                let (shows, quality) = if through == hour { (hour, Quality::Exact) } else { (through, Quality::Beyond) };
                Found::Reading { shows, quality, content: Content::Window(Slice { window, through }) }
            }
            Ok(None) => Found::Nothing,
            Err(why) => {
                self.windows.remove(&key);
                self.failure(instance, failed, why)
            }
        }
    }

    fn log_extend(files: &mut Files<'_>, window: Arc<Window>, hour: i32, filter: Option<&dataset::log::Filter>, cost: &mut dataset::log_read::Cost) -> Result<Option<Arc<Window>>, String> {
        let through = window.through();
        if hour <= through {
            return Ok(Some(window));
        }
        let chunks = files.chunks;
        let mut gains = Vec::new();
        let mut promoted = false;
        let mut at = through + 1;
        let mut shows = through;
        while at <= hour {
            let chunk = dataset::chunk_of(chunks, at).ok_or("an hour outside the branch")?;
            let last = hour.min(chunks[chunk].last());
            let mut failed: Result<(), String> = Ok(());
            let read = files.each(chunk, None, at, last, &mut |hour, bytes| {
                cost.hour_entries += 1;
                cost.hour_bytes += bytes.len() as u64;
                if failed.is_err() {
                    return;
                }
                match dataset::log::decode(hour, bytes) {
                    Ok(entries) if entries.is_empty() => {}
                    Ok(entries) => {
                        cost.occurrences += entries.iter().filter(|e| matches!(e, dataset::log::Entry::Born(_) | dataset::log::Entry::Amend(_))).count() as u64;
                        if entries.iter().any(|e| matches!(e, dataset::log::Entry::Amend(a) if a.promotes(filter))) {
                            promoted = true;
                        }
                        if !promoted {
                            gains.push((hour, Gain::Log { hour, entries }));
                        }
                    }
                    Err(e) => failed = Err(format!("the log does not decode at hour {hour}: {e}")),
                }
            })?;
            if failed.is_err() {
                files.malformed = Some(chunk);
            }
            failed?;
            if promoted {
                return Ok(None);
            }
            shows = read;
            if read < last {
                break;
            }
            at = last + 1;
        }
        if shows > through {
            window.extend(shows, gains);
        }
        Ok(Some(window))
    }

    fn open(files: &mut Files<'_>, first: i32, shows: i32, shift: u32, series: bool, cost: &mut chart_read::Cost) -> Result<Option<(Held, Arc<Window>)>, String> {
        if shows < first {
            return Ok(None);
        }
        if series {
            let mut read = chart_read::read(files, None, first, shows, shift)?;
            add(cost, read.cost);
            let gains = tagged(std::mem::take(&mut read.gains), shift);
            let edge = read.edge.clone();
            let through = edge.through.unwrap_or(edge.from.saturating_sub(1));
            let window = Window::new(Base::Series(Box::new(read)), first, through, gains);
            return Ok(Some((Held { window: Arc::downgrade(&window), generation: 0, first, shift, edge: Some(edge), decoder: Decoder::default() }, window)));
        }
        let chunks = files.chunks;
        let from = dataset::chunk_of(chunks, first).map_or(first, |c| chunks[c].first());
        let mut decoder = Decoder::default();
        let (gains, through) = Self::records(files, &mut decoder, from, shows, cost)?;
        let window = Window::new(Base::History { from }, first, through, gains);
        Ok(Some((Held { window: Arc::downgrade(&window), generation: 0, first, shift, edge: None, decoder }, window)))
    }

    fn records(files: &mut Files<'_>, decoder: &mut Decoder, from: i32, through: i32, cost: &mut chart_read::Cost) -> Result<(Vec<(i32, Gain)>, i32), String> {
        let chunks = files.chunks;
        let mut gains = Vec::new();
        if from > through {
            return Ok((gains, through));
        }
        let mut at = from;
        let mut shows = through;
        while at <= through {
            let chunk = dataset::chunk_of(chunks, at).ok_or("an hour outside the branch")?;
            let last = through.min(chunks[chunk].last());
            let first = chunks[chunk].first();
            let mut failed: Result<(), String> = Ok(());
            let read = files.each(chunk, None, at, last, &mut |hour, bytes| {
                cost.hour_entries += 1;
                cost.hour_bytes += bytes.len() as u64;
                if failed.is_err() {
                    return;
                }
                match decoder.hour(hour, bytes) {
                    Ok(records) if (hour == first || segment_starts(hour)) && !records.iter().any(|r| matches!(r, Record::Seed { .. })) => {
                        failed = Err(format!("the hour stream holds no seed at {hour}, where a read must start"));
                    }
                    Ok(records) if records.is_empty() => {}
                    Ok(records) => gains.push((hour, Gain::History { hour, records })),
                    Err(e) => failed = Err(format!("the stream does not decode at hour {hour}: {e}")),
                }
            })?;
            if failed.is_err() {
                files.malformed = Some(chunk);
            }
            failed?;
            shows = read;
            if read < last {
                break;
            }
            at = last + 1;
        }
        Ok((gains, shows))
    }

    fn extend(files: &mut Files<'_>, held: &mut Held, window: Arc<Window>, hour: i32, series: bool, cost: &mut chart_read::Cost) -> Result<Option<Arc<Window>>, String> {
        let through = window.through();
        if hour <= through {
            return Ok(Some(window));
        }
        let (gains, shows) = match held.edge.as_mut() {
            Some(edge) if series => {
                let appended = edge.append(files, hour);
                add(cost, appended.cost);
                if let Some(why) = appended.failed {
                    return Err(why);
                }
                (tagged(appended.gains, held.shift), edge.through.unwrap_or(edge.from.saturating_sub(1)))
            }
            _ => Self::records(files, &mut held.decoder, through + 1, hour, cost)?,
        };
        if shows > through {
            window.extend(shows, gains);
        }
        Ok(Some(window))
    }
}

impl Read for Store {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery {
        let Some(chunk) = dataset::chunk_of(&self.chunks, request.hour) else {
            return Delivery { request: request.clone(), found: Found::Outside };
        };
        if matches!(self.report_file, ReportFile::Unreadable(_)) {
            self.reread_report();
        }
        let found = match (&request.window, instance.descriptor.shape) {
            _ if let Some(withheld) = self.withheld(instance) => withheld,
            (Some(scope), Shape::Log) => match &scope.log {
                Some(ask) => self.log(instance, request, scope, ask, true),
                None => Found::Failed(format!("{instance} is a log, read as a window of its occurrences, and the view asked for no window")),
            },
            (Some(scope), _) => self.window(instance, request, scope, true),
            (None, Shape::Table) => self.table(instance, request, chunk),
            (None, Shape::Series) => self.series_at(instance, request, chunk, true),
            (None, Shape::History | Shape::Log) => Found::Failed(format!("{instance} is read as a window, and the view asked for one hour of it")),
        };
        Delivery { request: request.clone(), found }
    }

    fn progress(&mut self, instance: &Instance) -> Progress {
        self.reread_report();
        let registration = (self.registered)(instance.name());
        let (mut hourly, mut daily, mut hours, mut days) = (0u64, 0u64, 0u64, 0u64);
        let mut chunks = Vec::with_capacity(self.chunks.len());
        for chunk in 0..self.chunks.len() {
            let span = self.chunks[chunk];
            hours += u64::try_from(dataset::hours(span)).unwrap_or(0);
            days += u64::from(span.day_count());
            let (frontier, observed) = self.observe_chunk(instance, registration, chunk);
            chunks.push(observed);
            if let Some(frontier) = frontier {
                hourly += u64::try_from(i64::from(frontier.fine_through) - i64::from(span.first()) + 1).unwrap_or(0);
                daily += frontier.coarse_through.filter(|&coarse| coarse >= span.first()).map_or(0, |coarse| u64::from(span.day_of(coarse) + 1));
            }
        }
        let current = Observed { report: self.report_status(instance), bakes: self.bakes, chunks };
        let revision = self.derive_revision(instance, current);
        Progress { hours_baked: hourly, hours, days_baked: daily, days, revision }
    }
}

#[cfg(test)]
mod refusal_tests {
    use dataset::level::{LEVELS, bucket_of, bucket_start};
    use timeline::Span;

    use super::{Files, Store, Streams, window_at};
    use crate::stream_tests::{Root, rewrite_hours, scores, series};

    #[test]
    fn a_read_refused_because_a_level_lags_its_hour_file_is_not_damage() {
        let branch = Span::new(0, 4_000).unwrap();
        let root = Root::new("lagging", branch);
        let hours = series(branch, 4, &[]);
        root.write(&scores(), &hours, 1_000, true);
        let chunk = dataset::chunks(branch)[0];
        rewrite_hours(&root, &scores(), chunk, &hours);
        let shift = LEVELS[0];
        let scope = views::Scope { trailing: None, px: 256, zoom: None, log: None };
        assert_eq!(window_at(branch, &scope, 3_000).1, shift, "the window is read from the 16-hour level");
        let chunks = dataset::chunks(branch);
        let (instance, mut streams) = (scores(), Streams::new());
        let mut files: Files<'_> = Store::files(&root.cache, &root.recording, &instance, &chunks, &mut streams);
        let last = i32::try_from(bucket_start(bucket_of(3_000, shift), shift)).unwrap() + 3;
        let refused = dataset::chart_read::read(&mut files, None, 0, last, shift).err().expect("a read past the level's frontier is refused");
        assert!(refused.contains("not stored that far yet"), "{refused}");
        assert!(files.damage().is_none(), "a level that lags its hour file while the bake runs is read again later, never rebaked");
    }
}
