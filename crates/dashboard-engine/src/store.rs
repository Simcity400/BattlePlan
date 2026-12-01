use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use dataset::chart_read::{self, Edge};
use dataset::level::{LEVELS, bucket_of, bucket_start, level_span};
use dataset::stream::{Decoder, Record, segment_starts};
use dataset::{Failure, Instance, Level, Manifest, Recording, Registration, Reported, Shape, StateCodec};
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

pub fn window_at(branch: Span, scope: Scope, hour: i32) -> (i32, u32) {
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

fn last_at(scope: Scope, hour: i32) -> i32 {
    scope.zoom.map_or(hour, |(_, z)| hour.min(z.max(i32::MIN)))
}

pub(crate) fn reach(branch: Span, scope: Scope, hour: i32) -> (i32, i32) {
    let last = last_at(scope, hour).clamp(branch.first(), branch.last());
    (window_at(branch, scope, last).0, last)
}

type Streams = HashMap<(Instance, usize, Option<u32>), StreamCursor>;

fn seed_refusal(hour: i32, first: i32, records: &[Record]) -> Option<String> {
    let seeded = records.iter().any(|r| matches!(r, Record::Seed { .. }));
    if (hour == first || segment_starts(hour)) && !seeded {
        return Some(format!("the hour stream holds no seed at {hour}, where a read must start"));
    }
    let marked = records.iter().any(|r| matches!(r, Record::Sight { .. } | Record::Dark(_)));
    (seeded && !marked).then(|| format!("the seed at hour {hour} declares neither lit nor dark, so it does not say what was recorded"))
}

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

pub struct Store {
    cache: Cache,
    recording: Recording,
    span: Span,
    chunks: Vec<Span>,
    withheld: HashMap<String, String>,
    report: Option<Option<(u64, std::time::SystemTime)>>,
    unreadable: Option<String>,
    known: bool,
    cursors: HashMap<(Instance, usize), Vec<Cursor<StateCodec>>>,
    registered: fn(&str) -> Option<Registration>,
    whole: HashSet<(Instance, usize)>,
    damaged: HashMap<(Instance, usize), String>,
    streams: Streams,
    windows: HashMap<(Instance, Scope), Held>,
    refreshes: u64,
    bakes: u64,
    revisions: HashMap<String, u64>,
    epoch: u64,
    cost: chart_read::Cost,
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
            withheld: HashMap::new(),
            report: None,
            unreadable: None,
            known: false,
            cursors: HashMap::new(),
            registered,
            whole: HashSet::new(),
            damaged: HashMap::new(),
            streams: HashMap::new(),
            windows: HashMap::new(),
            refreshes: 0,
            bakes: 0,
            revisions: HashMap::new(),
            epoch: 0,
            cost: chart_read::Cost::default(),
        };
        store.reread_report();
        store
    }

    pub fn bake_ended(&mut self) {
        self.bakes += 1;
        self.epoch += 1;
        self.damaged.clear();
        self.report = None;
        self.reread_report();
    }

    fn reread_report(&mut self) {
        let manifest = Manifest { recording: self.recording.clone(), span: self.span };
        let seen = std::fs::metadata(dataset::report_path(&self.cache, &manifest)).ok().map(|m| (m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH)));
        if self.report == Some(seen) {
            return;
        }
        self.report = Some(seen);
        let registered = self.registered;
        let read = dataset::read_report(&self.cache, &manifest, |name| registered(name).map(|registration| registration.descriptor().version));
        let unreadable = read.as_ref().err().map(ToString::to_string);
        if unreadable != self.unreadable {
            self.epoch += 1;
        }
        self.unreadable = unreadable;
        let withheld: HashMap<String, String> = match read {
            Ok(Some(lines)) => lines.into_iter().filter_map(|(instance, reported)| if let Reported::Withheld(why) = reported { Some((instance, why)) } else { None }).collect(),
            Ok(None) => HashMap::new(),
            Err(_) => return,
        };
        self.known = true;
        let changed: Vec<String> = withheld.iter().filter(|(instance, why)| self.withheld.get(*instance) != Some(why)).chain(self.withheld.iter().filter(|(instance, _)| !withheld.contains_key(*instance))).map(|(instance, _)| instance.clone()).collect();
        for instance in changed {
            *self.revisions.entry(instance).or_default() += 1;
        }
        self.withheld = withheld;
    }

    fn raise(&mut self, instance: &Instance) {
        *self.revisions.entry(instance.to_string()).or_default() += 1;
    }

    fn revision(&self, instance: &Instance) -> u64 {
        self.epoch + self.revisions.get(&instance.to_string()).copied().unwrap_or(0)
    }

    fn withheld(&self, instance: &Instance) -> Option<Found> {
        if let Some(why) = self.withheld.get(&instance.to_string()) {
            return Some(Found::Failed(format!("The bake withheld {instance}: {why}")));
        }
        let why = self.unreadable.as_ref().filter(|_| !self.known)?;
        Some(Found::Failed(format!("The bake's report cannot be read, so whether {instance} was withheld is not known: {why}")))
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

    #[cfg(test)]
    pub(crate) fn windows(&self) -> usize {
        self.windows.len()
    }

    pub fn repaired(&mut self, damage: &Damage) {
        if let Some(at) = self.chunks.iter().position(|c| *c == damage.chunk) {
            self.damaged.remove(&(damage.instance.clone(), at));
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
                let Some(cursor) = self.cache.open(&cache_key, self.chunks[chunk], StateCodec)? else { return Ok(None) };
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
        let position = match cursor.position() {
            Some(held) if held.hour <= hour => cursor.step_to(hour)?,
            _ => cursor.seek(hour)?,
        };
        let state = cursor.state().map(Arc::clone).ok_or(timeline::Error::Corrupt("no state at a resolved position"))?;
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
            self.raise(instance);
        }
        stale
    }

    fn lose(&mut self, instance: &Instance, chunk: usize, why: String) {
        self.cursors.remove(&(instance.clone(), chunk));
        self.whole.remove(&(instance.clone(), chunk));
        self.streams.retain(|(i, c, _), _| !(i == instance && *c == chunk));
        self.windows.retain(|(i, _), _| i != instance);
        self.damaged.insert((instance.clone(), chunk), why);
        self.raise(instance);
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

    fn window(&mut self, instance: &Instance, request: &Request, scope: Scope, again: bool) -> Found {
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
        let key = (instance.clone(), scope);
        self.windows.retain(|_, held| held.window.strong_count() > 0);
        let reuse = self.windows.get(&key).and_then(|h| h.window.upgrade().filter(|w| h.generation == request.generation && h.first == first && h.shift == shift && w.read <= hour));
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
        let result = match reuse {
            Some(window) => {
                let held = self.windows.get_mut(&key).expect("a held window");
                Self::extend(&mut files, held, window, shows, series, &mut self.cost)
            }
            None => Self::open(&mut files, first, shows, shift, series, &mut self.cost).map(|opened| {
                opened.map(|(mut held, window)| {
                    held.generation = request.generation;
                    self.windows.insert(key.clone(), held);
                    window
                })
            }),
        };
        let failed = files.damage();
        let lacking = std::mem::take(&mut files.lacking);
        let delivered = files.delivered.filter(|&cap| result.is_err() && failed.is_none() && cap >= first);
        if let Some(cap) = delivered {
            let mut files = Self::files(&self.cache, &self.recording, instance, &self.chunks, &mut self.streams);
            let mut cost = chart_read::Cost::default();
            if let Err(why) = Self::open(&mut files, first, cap, shift, series, &mut cost)
                && files.lacking.is_empty()
                && let Some(damage) = files.damage()
            {
                add(&mut self.cost, cost);
                self.windows.remove(&key);
                return self.failure(instance, Some(damage), why);
            }
            add(&mut self.cost, cost);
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
                    Ok(records) if let Some(why) = seed_refusal(hour, first, &records) => failed = Err(why),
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
            return Delivery { request: *request, found: Found::Outside };
        };
        let found = match (request.window, instance.descriptor.shape) {
            _ if let Some(withheld) = self.withheld(instance) => withheld,
            (Some(scope), _) => self.window(instance, request, scope, true),
            (None, Shape::Table) => self.table(instance, request, chunk),
            (None, Shape::Series | Shape::History) => Found::Failed(format!("{instance} is read as a window, and the view asked for one hour of it")),
        };
        Delivery { request: *request, found }
    }

    fn progress(&mut self, instance: &Instance) -> Progress {
        self.reread_report();
        let registration = (self.registered)(instance.name());
        let (mut hourly, mut daily, mut hours, mut days) = (0u64, 0u64, 0u64, 0u64);
        for chunk in 0..self.chunks.len() {
            let span = self.chunks[chunk];
            hours += u64::try_from(dataset::hours(span)).unwrap_or(0);
            days += u64::from(span.day_count());
            let Some(registration) = registration.filter(|_| !self.damaged.contains_key(&(instance.clone(), chunk))) else { continue };
            let Ok(Some(frontier)) = self.supported(instance, registration, chunk) else { continue };
            hourly += u64::try_from(i64::from(frontier.fine_through) - i64::from(span.first()) + 1).unwrap_or(0);
            daily += frontier.coarse_through.filter(|&coarse| coarse >= span.first()).map_or(0, |coarse| u64::from(span.day_of(coarse) + 1));
        }
        Progress { hours_baked: hourly, hours, days_baked: daily, days, revision: self.revision(instance) }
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
        let scope = views::Scope { trailing: None, px: 256, zoom: None };
        assert_eq!(window_at(branch, scope, 3_000).1, shift, "the window is read from the 16-hour level");
        let chunks = dataset::chunks(branch);
        let (instance, mut streams) = (scores(), Streams::new());
        let mut files: Files<'_> = Store::files(&root.cache, &root.recording, &instance, &chunks, &mut streams);
        let last = i32::try_from(bucket_start(bucket_of(3_000, shift), shift)).unwrap() + 3;
        let refused = dataset::chart_read::read(&mut files, None, 0, last, shift).err().expect("a read past the level's frontier is refused");
        assert!(refused.contains("not stored that far yet"), "{refused}");
        assert!(files.damage().is_none(), "a level that lags its hour file while the bake runs is read again later, never rebaked");
    }
}
