use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::chart_read::{self, Edge, level_for};
use dataset::level::{LEVELS, bucket_of, bucket_start, level_span};
use dataset::stream::Decoder;
use dataset::{Failure, Instance, Recording, Shape, StateCodec};
use timeline::{Cache, CacheKey, Cursor, Quality, Span, StreamCursor, ViewKey};
use views::{Base, Gain, Scope, Slice, Window};

use crate::core::{Content, Damage, Delivery, Found, Progress, Request};

const CURSORS: usize = 2;

pub trait Read {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery;

    fn progress(&mut self, instance: &Instance) -> Progress;
}

pub fn stream_key(recording: &Recording, instance: &Instance, chunk: Span, level: Option<u32>) -> CacheKey {
    let mut view = ViewKey::new(instance.name()).param("chunk", chunk.first().to_string()).param("level", level.map_or_else(|| "hour".to_owned(), |shift| shift.to_string()));
    for (name, value) in instance.params.iter() {
        view = view.param(name, value);
    }
    let mut bytes = recording.identity.clone();
    bytes.extend_from_slice(&recording.branch.to_le_bytes());
    bytes.extend_from_slice(&u64::try_from(recording.segments.len()).unwrap_or(u64::MAX).to_le_bytes());
    for &(run, first, last) in &recording.segments {
        bytes.extend_from_slice(&run.to_le_bytes());
        bytes.extend_from_slice(&first.to_le_bytes());
        bytes.extend_from_slice(&last.to_le_bytes());
    }
    let key = CacheKey::new(bytes, u32::try_from(recording.branch).unwrap_or(u32::MAX), view, instance.descriptor.version);
    match (&recording.content, instance.descriptor.content) {
        (Some((content, language)), true) => key.with_content(content.to_vec(), language.clone()),
        _ => key,
    }
}

pub fn shift_for(hours: i64, px: u32) -> u32 {
    if px == 0 {
        return 0;
    }
    let per = hours.max(1) as f64 / f64::from(px);
    (0..31).find(|&s| (1u64 << s) as f64 >= per).unwrap_or(31)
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

type Streams = HashMap<(Instance, usize, Option<u32>), StreamCursor>;

struct Files<'a> {
    cache: &'a Cache,
    recording: &'a Recording,
    instance: &'a Instance,
    chunks: &'a [Span],
    streams: &'a mut Streams,
    failed: Option<(usize, timeline::Error)>,
}

impl Files<'_> {
    fn cursor(&mut self, chunk: usize, level: Option<u32>) -> Result<Option<&mut StreamCursor>, timeline::Error> {
        let key = (self.instance.clone(), chunk, level);
        if !self.streams.contains_key(&key) {
            let span = level.map_or(self.chunks[chunk], |shift| level_span(self.chunks[chunk], shift));
            let Some(cursor) = self.cache.open_stream(&stream_key(self.recording, self.instance, self.chunks[chunk], level), span)? else { return Ok(None) };
            self.streams.insert(key.clone(), cursor);
        }
        Ok(self.streams.get_mut(&key))
    }

    fn frontier(&mut self, chunk: usize, level: Option<u32>) -> Result<i32, timeline::Error> {
        let below = level.map_or(self.chunks[chunk], |shift| level_span(self.chunks[chunk], shift)).first() - 1;
        match self.cursor(chunk, level)? {
            Some(cursor) => Ok(cursor.refresh()?.fine_through.max(below)),
            None => Ok(below),
        }
    }

    fn covered(&mut self, chunk: usize, level: Option<u32>) -> Result<i32, String> {
        let at = self.frontier(chunk, level).map_err(|e| self.fail(chunk, e))?;
        Ok(match level {
            Some(shift) => i32::try_from(((i64::from(at) + 1) << shift) - 1).unwrap_or(i32::MAX).min(self.chunks[chunk].last()),
            None => at,
        })
    }

    fn fail(&mut self, chunk: usize, error: timeline::Error) -> String {
        let said = error.to_string();
        self.failed.get_or_insert((chunk, error));
        said
    }

    fn each(&mut self, chunk: usize, level: Option<u32>, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let read = match self.cursor(chunk, level) {
            Ok(Some(cursor)) => {
                let span = cursor.span();
                let (from, through) = (from.max(span.first()), through.min(span.last()));
                if from > through {
                    return Ok(from - 1);
                }
                cursor.each_hour(from, through, |hour, bytes| each(hour, bytes)).map(|p| p.shows)
            }
            Ok(None) => return Ok(from - 1),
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
    window: Arc<Window>,
    generation: u64,
    first: i32,
    shift: u32,
    edge: Option<Edge>,
    decoder: Decoder,
}

pub struct Store {
    cache: Cache,
    recording: Recording,
    chunks: Vec<Span>,
    cursors: HashMap<(Instance, usize), Vec<Cursor<StateCodec>>>,
    complete: HashMap<(Instance, usize), (u64, u64)>,
    damaged: HashSet<(Instance, usize)>,
    streams: Streams,
    windows: HashMap<(Instance, Scope), Held>,
    refreshes: u64,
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
    pub fn new(cache: Cache, recording: Recording, branch: Span) -> Self {
        Self {
            cache,
            recording,
            chunks: dataset::chunks(branch),
            cursors: HashMap::new(),
            complete: HashMap::new(),
            damaged: HashSet::new(),
            streams: HashMap::new(),
            windows: HashMap::new(),
            refreshes: 0,
            cost: chart_read::Cost::default(),
        }
    }

    pub fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    pub fn refreshes(&self) -> u64 {
        self.refreshes
    }

    pub fn cost(&self) -> chart_read::Cost {
        self.cost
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
            if self.damaged.contains(&(instance.clone(), at)) {
                return Found::Damaged(self.chunks[at]);
            }
            let hour = if at == chunk { request.hour } else { self.chunks[at].last() };
            match self.at(instance, at, hour) {
                Ok(Some(Found::Reading { shows, quality, content })) => {
                    let quality = if at == chunk { quality } else { Quality::Beyond };
                    return Found::Reading { shows, quality, content };
                }
                Ok(_) => {}
                Err(error) => {
                    return match Failure::of(&error, instance, self.chunks[at]) {
                        Failure::Damaged { chunk, .. } => {
                            self.lose(instance, at);
                            Found::Damaged(chunk)
                        }
                        Failure::Other(why) => Found::Failed(why),
                    };
                }
            }
        }
        Found::Nothing
    }

    fn lose(&mut self, instance: &Instance, chunk: usize) {
        self.cursors.remove(&(instance.clone(), chunk));
        self.complete.remove(&(instance.clone(), chunk));
        self.streams.retain(|(i, c, _), _| !(i == instance && *c == chunk));
        self.windows.retain(|(i, _), _| i != instance);
        self.damaged.insert((instance.clone(), chunk));
    }

    fn files<'a>(cache: &'a Cache, recording: &'a Recording, instance: &'a Instance, chunks: &'a [Span], streams: &'a mut Streams) -> Files<'a> {
        Files { cache, recording, instance, chunks, streams, failed: None }
    }

    fn shown(files: &mut Files<'_>, first: i32, hour: i32, shift: u32, levels: bool) -> Result<i32, String> {
        let chunks = files.chunks;
        let (Some(a), Some(z)) = (dataset::chunk_of(chunks, first), dataset::chunk_of(chunks, hour)) else { return Err("the window lies outside the branch".into()) };
        let level = if levels { level_for(shift).map(|l| LEVELS[l]) } else { None };
        let mut shows = hour;
        for chunk in a..=z {
            let span = chunks[chunk];
            let hours = files.covered(chunk, None)?;
            if hours < shows.min(span.last()) {
                shows = hours;
            }
            if let Some(unit) = level {
                let need = i64::from(span.last()).min(bucket_start(bucket_of(shows, shift), shift) - 1);
                let covered = files.covered(chunk, Some(unit))?;
                if i64::from(covered) < need {
                    shows = shows.min(covered);
                }
            }
            if shows < span.last() {
                break;
            }
        }
        Ok(shows)
    }

    fn failure(&mut self, instance: &Instance, failed: Option<(usize, timeline::Error)>, why: String) -> Found {
        match failed {
            Some((chunk, error)) => match Failure::of(&error, instance, self.chunks[chunk]) {
                Failure::Damaged { chunk: span, .. } => {
                    self.lose(instance, chunk);
                    Found::Damaged(span)
                }
                Failure::Other(why) => Found::Failed(why),
            },
            None => Found::Failed(why),
        }
    }

    fn window(&mut self, instance: &Instance, request: &Request, scope: Scope) -> Found {
        let (Some(head), Some(tail)) = (self.chunks.first(), self.chunks.last()) else { return Found::Outside };
        let Some(branch) = Span::new(head.first(), tail.last()) else { return Found::Outside };
        let asked = request.hour;
        let hour = last_at(scope, asked).max(branch.first());
        let series = instance.descriptor.shape == Shape::Series;
        let (first, shift) = window_at(branch, scope, hour);
        let (Some(a), Some(z)) = (dataset::chunk_of(&self.chunks, first), dataset::chunk_of(&self.chunks, hour)) else { return Found::Outside };
        if let Some(chunk) = (a..=z).find(|c| self.damaged.contains(&(instance.clone(), *c))) {
            return Found::Damaged(self.chunks[chunk]);
        }
        let key = (instance.clone(), scope);
        let reuse = self.windows.get(&key).is_some_and(|h| h.generation == request.generation && h.first == first && h.shift == shift && h.window.read <= hour);
        if !reuse {
            self.windows.remove(&key);
        }
        let mut files = Self::files(&self.cache, &self.recording, instance, &self.chunks, &mut self.streams);
        let result = if reuse {
            let held = self.windows.get_mut(&key).expect("a held window");
            Self::extend(&mut files, held, hour, series, &mut self.cost)
        } else {
            Self::open(&mut files, first, hour, shift, series, &mut self.cost).map(|held| {
                held.map(|mut held| {
                    held.generation = request.generation;
                    let window = Arc::clone(&held.window);
                    self.windows.insert(key.clone(), held);
                    window
                })
            })
        };
        let failed = files.failed.take();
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

    fn open(files: &mut Files<'_>, first: i32, hour: i32, shift: u32, series: bool, cost: &mut chart_read::Cost) -> Result<Option<Held>, String> {
        let shows = Self::shown(files, first, hour, shift, series)?;
        if shows < first {
            return Ok(None);
        }
        if series {
            let mut read = chart_read::read(files, None, first, shows, shift)?;
            add(cost, read.cost);
            let gains = tagged(std::mem::take(&mut read.gains), shift);
            let edge = read.edge.clone();
            let through = edge.through;
            return Ok(Some(Held { window: Window::new(Base::Series(read), first, through, gains), generation: 0, first, shift, edge: Some(edge), decoder: Decoder::default() }));
        }
        let chunks = files.chunks;
        let from = dataset::chunk_of(chunks, first).map_or(first, |c| chunks[c].first());
        let mut decoder = Decoder::default();
        let (gains, through) = Self::records(files, &mut decoder, from, shows, cost)?;
        Ok(Some(Held { window: Window::new(Base::History { from }, first, through, gains), generation: 0, first, shift, edge: None, decoder }))
    }

    fn records(files: &mut Files<'_>, decoder: &mut Decoder, from: i32, through: i32, cost: &mut chart_read::Cost) -> Result<(Vec<(i32, Gain)>, i32), String> {
        let chunks = files.chunks;
        let mut gains = Vec::new();
        let mut at = from;
        let mut shows = from - 1;
        while at <= through {
            let chunk = dataset::chunk_of(chunks, at).ok_or("an hour outside the branch")?;
            let last = through.min(chunks[chunk].last());
            let mut failed: Result<(), String> = Ok(());
            let read = files.each(chunk, None, at, last, &mut |hour, bytes| {
                cost.hour_entries += 1;
                cost.hour_bytes += bytes.len() as u64;
                if failed.is_err() {
                    return;
                }
                match decoder.hour(hour, bytes) {
                    Ok(records) if records.is_empty() => {}
                    Ok(records) => gains.push((hour, Gain::History { hour, records })),
                    Err(e) => failed = Err(format!("the stream does not decode at hour {hour}: {e}")),
                }
            })?;
            failed?;
            shows = read;
            if read < last {
                break;
            }
            at = last + 1;
        }
        Ok((gains, shows))
    }

    fn extend(files: &mut Files<'_>, held: &mut Held, hour: i32, series: bool, cost: &mut chart_read::Cost) -> Result<Option<Arc<Window>>, String> {
        let through = held.window.through();
        if hour <= through {
            return Ok(Some(Arc::clone(&held.window)));
        }
        let (gains, shows) = match held.edge.as_mut() {
            Some(edge) if series => {
                let (gains, spent) = edge.append(files, hour)?;
                add(cost, spent);
                (tagged(gains, held.shift), edge.through)
            }
            _ => Self::records(files, &mut held.decoder, through + 1, hour, cost)?,
        };
        if shows > through {
            held.window.extend(shows, gains);
        }
        Ok(Some(Arc::clone(&held.window)))
    }

    fn stream_progress(&mut self, instance: &Instance) -> Progress {
        let (mut hourly, mut daily, mut hours, mut days) = (0u64, 0u64, 0u64, 0u64);
        let series = instance.descriptor.shape == Shape::Series;
        let mut files = Self::files(&self.cache, &self.recording, instance, &self.chunks, &mut self.streams);
        for (chunk, span) in self.chunks.iter().enumerate() {
            hours += u64::try_from(dataset::hours(*span)).unwrap_or(0);
            days += u64::from(span.day_count());
            if self.damaged.contains(&(instance.clone(), chunk)) {
                continue;
            }
            let Ok(fine) = files.covered(chunk, None) else { continue };
            hourly += u64::try_from(fine - span.first() + 1).unwrap_or(0);
            let levels = !series || LEVELS.iter().all(|&shift| files.covered(chunk, Some(shift)).is_ok_and(|c| c >= fine));
            if levels && fine >= span.first() {
                daily += u64::from(span.day_of(fine) + 1);
            }
        }
        self.refreshes += 1;
        Progress { hours_baked: hourly, hours, days_baked: daily, days }
    }
}

impl Read for Store {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery {
        let Some(chunk) = dataset::chunk_of(&self.chunks, request.hour) else {
            return Delivery { request: *request, found: Found::Outside };
        };
        let found = match (instance.descriptor.shape, request.window) {
            (Shape::Table, _) => self.table(instance, request, chunk),
            (Shape::Series | Shape::History, Some(scope)) => self.window(instance, request, scope),
            (Shape::Series | Shape::History, None) => Found::Failed(format!("{instance} is read as a window, and the view asked for one hour of it")),
        };
        Delivery { request: *request, found }
    }

    fn progress(&mut self, instance: &Instance) -> Progress {
        if instance.descriptor.shape != Shape::Table {
            return self.stream_progress(instance);
        }
        let (mut hourly, mut daily, mut hours, mut days) = (0u64, 0u64, 0u64, 0u64);
        for chunk in 0..self.chunks.len() {
            let span = self.chunks[chunk];
            hours += u64::try_from(span.last() - span.first() + 1).unwrap_or(0);
            days += u64::from(span.day_count());
            if self.damaged.contains(&(instance.clone(), chunk)) {
                continue;
            }
            if let Some(&(h, d)) = self.complete.get(&(instance.clone(), chunk)) {
                hourly += h;
                daily += d;
                continue;
            }
            self.refreshes += 1;
            let Ok(Some(cursor)) = self.cursor(instance, chunk, i32::MAX) else { continue };
            let Ok(frontier) = cursor.refresh() else { continue };
            let h = u64::try_from(frontier.fine_through - span.first() + 1).unwrap_or(0);
            let d = frontier.coarse_through.map_or(0, |coarse| u64::from(span.day_of(coarse) + 1));
            if frontier.fine_through == span.last() && frontier.coarse_through == Some(span.last()) {
                self.complete.insert((instance.clone(), chunk), (h, d));
            }
            hourly += h;
            daily += d;
        }
        Progress { hours_baked: hourly, hours, days_baked: daily, days }
    }
}
