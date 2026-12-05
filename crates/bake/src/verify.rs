use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dataset::{Instance, Level, Recording, Registration, State, StateCodec};
use timeline::{Cache, CacheKey, Cursor, Quality, Span, StreamCursor};

use crate::drive::{Feed, Folding, Outputs, Readers, Took};
use crate::{Cost, Opened, chain_of};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verified {
    pub compared: u32,
    pub equal: u32,
    pub not_exact: u32,
    pub first_difference: Option<(i32, String)>,
    pub stopped: bool,
    pub damaged: u32,
}

impl Verified {
    pub fn passed(&self) -> bool {
        self.compared > 0 && self.not_exact == 0 && self.damaged == 0 && self.first_difference.is_none() && !self.stopped
    }

    pub fn failures(&self) -> String {
        let mut out = Vec::new();
        if self.compared == 0 {
            out.push("nothing was compared".to_owned());
        }
        if self.not_exact > 0 {
            out.push(format!("{} requested units or hours are missing or short", self.not_exact));
        }
        if self.damaged > 0 {
            out.push(format!("{} stored files are damaged", self.damaged));
        }
        if let Some((hour, why)) = &self.first_difference {
            out.push(format!("the first difference is at hour {hour}: {why}"));
        }
        out.join("; ")
    }
}

pub fn sample_hours(first: i32, last: i32, count: u32, seed: u64) -> Vec<i32> {
    let mut state = seed | 1;
    let span = u64::try_from(i64::from(last) - i64::from(first) + 1).unwrap_or(1);
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            i32::try_from(i64::from(first) + i64::try_from(state % span).unwrap_or(0)).unwrap_or(last)
        })
        .collect()
}

pub(crate) fn describe(baked: &State, fresh: &State) -> String {
    if baked.missing != fresh.missing {
        return format!("missing: baked {:?}, fresh {:?}", baked.missing, fresh.missing);
    }
    if baked.table.columns() != fresh.table.columns() {
        return format!("columns: baked {}, fresh {}", baked.table.columns().len(), fresh.table.columns().len());
    }
    for row in fresh.table.rows() {
        match baked.table.row(&row.key) {
            None => return format!("row {:?} only fresh", row.key),
            Some(held) if held != row => {
                let at = held.cells.iter().zip(&row.cells).position(|(a, b)| a != b).unwrap_or(0);
                return format!("row {:?} column {}: baked {:?}, fresh {:?}", row.key, fresh.table.columns()[at].key, held.cells.get(at), row.cells.get(at));
            }
            Some(_) => {}
        }
    }
    format!("rows: baked {}, fresh {} (order or extra rows)", baked.table.len(), fresh.table.len())
}

enum Stored {
    Absent,
    Damaged(String),
    Held(Box<Cursor<StateCodec>>),
}

fn stored(cache: &Cache, key: &timeline::CacheKey, chunk: Span, codec: StateCodec) -> io::Result<Stored> {
    stored_at(&cache.path(key), key, chunk, codec)
}

fn stored_at(path: &std::path::Path, key: &timeline::CacheKey, chunk: Span, codec: StateCodec) -> io::Result<Stored> {
    match Cursor::open(path, key, chunk, codec) {
        Ok(cursor) => Ok(Stored::Held(Box::new(cursor))),
        Err(timeline::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(Stored::Absent),
        Err(timeline::Error::InUse) => Ok(Stored::Absent),
        Err(timeline::Error::Corrupt(why) | timeline::Error::Mismatch(why)) => Ok(Stored::Damaged(why.to_owned())),
        Err(timeline::Error::Codec(why)) => Ok(Stored::Damaged(why.to_string())),
        Err(timeline::Error::ForeignKey) => Ok(Stored::Damaged("the file holds another unit's timeline".to_owned())),
        Err(other) => Err(error(other)),
    }
}

fn other_path(other: &ReadOnly, key: &timeline::CacheKey) -> std::path::PathBuf {
    other.root.join("timelines").join(format!("v{}", timeline::FORMAT_VERSION)).join(key.recording_dir()).join(key.file_name())
}

fn held(cache: &Cache, key: &timeline::CacheKey, chunk: Span, codec: StateCodec, out: &mut Verified) -> io::Result<Option<Cursor<StateCodec>>> {
    Ok(match stored(cache, key, chunk, codec)? {
        Stored::Held(cursor) => Some(*cursor),
        Stored::Absent => {
            out.not_exact += 1;
            None
        }
        Stored::Damaged(why) => {
            out.damaged += 1;
            out.first_difference.get_or_insert((chunk.first(), format!("the stored file is damaged: {why}")));
            None
        }
    })
}

fn error(error: timeline::Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn fresh(opened: &Opened, registered: &[Registration], instance: &Instance, hours: &[i32]) -> io::Result<BTreeMap<i32, Arc<State>>> {
    let dataset = chain_of(registered, instance)?;
    let mut wanted: Vec<i32> = hours.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    let mut out = BTreeMap::new();
    let never = AtomicBool::new(false);
    opened.in_scope(|| {
        for chunk in dataset::chunks(opened.span) {
            let inside: Vec<i32> = wanted.iter().copied().filter(|&h| chunk.contains(h)).collect();
            let Some(&last) = inside.last() else { continue };
            replay(Recorded::of(opened), Registration::Chain(dataset), instance, chunk, last, &never, |hour, _, _, fold| {
                if inside.binary_search(&hour).is_ok() {
                    out.insert(hour, fold.chain().state());
                }
                Ok(())
            })?;
        }
        Ok(out)
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Recorded<'a> {
    pub frames: &'a replay_recording::columnar_frames::Recording,
    pub segments: &'a [(u32, i32, i32)],
    pub facts: &'a dataset::Facts,
}

impl<'a> Recorded<'a> {
    fn of(opened: &'a Opened) -> Self {
        Self { frames: opened.replay_ref().recording(), segments: &opened.recording.segments, facts: &opened.facts }
    }
}

fn replay(read: Recorded<'_>, registration: Registration, instance: &Instance, chunk: Span, through: i32, stop: &AtomicBool, mut each: impl FnMut(i32, Took, &Outputs, &mut Folding) -> io::Result<()>) -> io::Result<bool> {
    let mut folds = vec![Folding::open(registration, instance, read.facts)];
    let mut feed = Readers::new(read.frames, read.segments, &[registration], read.facts);
    let mut costs = [Cost::default()];
    let mut outputs = Outputs::default();
    for hour in chunk.first()..=through {
        if stop.load(Ordering::Relaxed) {
            return Ok(true);
        }
        feed.hour(hour, &mut folds, &mut costs)?;
        if let Some((_, why)) = feed.faults().into_iter().next() {
            return Err(crate::fault(why));
        }
        let took = folds[0].take_hour(chunk, hour, &mut outputs)?;
        each(hour, took, &outputs, &mut folds[0])?;
    }
    Ok(false)
}

fn registration(registered: &[Registration], instance: &Instance) -> io::Result<Registration> {
    registered.iter().copied().find(|r| r.name() == instance.name()).ok_or_else(|| io::Error::other(format!("{instance} cannot be verified or compared: no fold is registered for it")))
}

pub fn verify(opened: &Opened, cache: &Cache, registered: &[Registration], instance: &Instance, span: Span, stop: &AtomicBool) -> io::Result<Verified> {
    let registration = registration(registered, instance)?;
    let mut out = match registration {
        Registration::Chain(dataset) => opened.in_scope(|| verify_with(&opened.recording, span, cache, instance, stop, |chunk, cursor, out| against_fresh(Recorded::of(opened), dataset, instance, chunk, cursor, stop, out)))?,
        Registration::Stream(_) => Verified::default(),
    };
    if registration.streams().is_some() && !out.stopped {
        opened.in_scope(|| verify_streams(opened, cache, registration, instance, span, stop, &mut out))?;
    }
    Ok(out)
}

fn level_name(level: Level) -> String {
    match level {
        Level::Hour => "hour stream".to_owned(),
        Level::Shift(shift) => format!("level of {} hours", 1u64 << shift),
    }
}

fn first_hour(level: Level, entry: i32) -> i32 {
    match level {
        Level::Hour => entry,
        Level::Shift(shift) => i32::try_from(i64::from(entry) << shift).unwrap_or(entry),
    }
}

fn whereabouts(instance: &Instance, chunk: Span, level: Level) -> String {
    format!("{instance} hours {}..{}, {}", chunk.first(), chunk.last(), level_name(level))
}

enum Stream {
    Absent,
    Damaged(String),
    Held { entries: Vec<(i32, Vec<u8>)>, whole: bool },
}

fn read_stream(path: &std::path::Path, key: &CacheKey, span: Span) -> io::Result<Stream> {
    let mut cursor = match StreamCursor::open(path, key, span) {
        Ok(cursor) => cursor,
        Err(timeline::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => return Ok(Stream::Absent),
        Err(timeline::Error::InUse) => return Ok(Stream::Absent),
        Err(timeline::Error::Corrupt(why) | timeline::Error::Mismatch(why)) => return Ok(Stream::Damaged(why.to_owned())),
        Err(timeline::Error::Codec(why)) => return Ok(Stream::Damaged(why.to_string())),
        Err(timeline::Error::ForeignKey) => return Ok(Stream::Damaged("the file holds another unit's stream".to_owned())),
        Err(other) => return Err(error(other)),
    };
    match cursor.verify() {
        Ok(None) => {}
        Ok(Some(hour)) => return Ok(Stream::Damaged(format!("its checksums fail at entry {hour}"))),
        Err(timeline::Error::Corrupt(why)) => return Ok(Stream::Damaged(why.to_owned())),
        Err(other) => return Err(error(other)),
    }
    let through = cursor.frontier().fine_through;
    let mut entries = Vec::new();
    if through >= span.first() {
        cursor.each_hour(span.first(), through, |entry, bytes| entries.push((entry, bytes.to_vec()))).map_err(error)?;
    }
    Ok(Stream::Held { entries, whole: through == span.last() })
}

fn held_stream(read: Stream, at: impl Fn() -> String, side: &str, hour: i32, out: &mut Verified) -> Option<(Vec<(i32, Vec<u8>)>, bool)> {
    match read {
        Stream::Held { entries, whole } => Some((entries, whole)),
        Stream::Absent => {
            out.not_exact += 1;
            None
        }
        Stream::Damaged(why) => {
            out.damaged += 1;
            out.first_difference.get_or_insert((hour, format!("{}: the stored file{side} is damaged: {why}", at())));
            None
        }
    }
}

fn verify_streams(opened: &Opened, cache: &Cache, registration: Registration, instance: &Instance, span: Span, stop: &AtomicBool, out: &mut Verified) -> io::Result<()> {
    for chunk in dataset::chunks(span) {
        let keys = crate::streams::stream_keys(&opened.recording, instance, chunk);
        let Some((hours, whole)) = held_stream(read_stream(&cache.stream_path(&keys[0].1), &keys[0].1, chunk)?, || whereabouts(instance, chunk, Level::Hour), "", chunk.first(), out) else { continue };
        if let Some(&(last, _)) = hours.last() {
            let mut stored = hours.iter().peekable();
            let mut seed = Vec::new();
            let stopped = replay(Recorded::of(opened), registration, instance, chunk, last, stop, |hour, _, outputs, fold| {
                let fresh = if hour == chunk.first() {
                    seed.clear();
                    fold.stream_seed(&mut seed);
                    &seed
                } else {
                    &outputs.series
                };
                while let Some((at, bytes)) = stored.next_if(|(at, _)| *at <= hour) {
                    if *at != hour {
                        continue;
                    }
                    out.compared += 1;
                    if fresh == bytes {
                        out.equal += 1;
                    } else if out.first_difference.is_none() {
                        out.first_difference = Some((hour, format!("{}: the stored hour is not what a fresh fold of the recording writes", whereabouts(instance, chunk, Level::Hour))));
                    }
                }
                Ok(())
            })?;
            if stopped {
                out.stopped = true;
                return Ok(());
            }
        }
        if !whole {
            out.not_exact += 1;
            continue;
        }
        let built = match registration.streams() {
            Some(dataset::Kind::Log) => dataset::log::build(chunk, &hours),
            _ => dataset::level::build(chunk, &hours),
        };
        let levels = match built {
            Ok(levels) => levels,
            Err(why) => {
                out.first_difference.get_or_insert((chunk.first(), format!("{}: the stored hours do not build levels: {why}", whereabouts(instance, chunk, Level::Hour))));
                continue;
            }
        };
        for ((level, key), expected) in keys.iter().skip(1).zip(&levels) {
            let at = || whereabouts(instance, chunk, *level);
            let Some((stored, _)) = held_stream(read_stream(&cache.stream_path(key), key, level.span(chunk))?, at, "", chunk.first(), out) else { continue };
            entries_agree(&stored, expected, *level, || format!("{}: the stored level is not the levels rebuilt from the hour stream", at()), out);
        }
    }
    Ok(())
}

fn entries_agree(stored: &[(i32, Vec<u8>)], expected: &[(i32, Vec<u8>)], level: Level, why: impl Fn() -> String, out: &mut Verified) {
    for at in 0..stored.len().max(expected.len()) {
        out.compared += 1;
        match (stored.get(at), expected.get(at)) {
            (Some(a), Some(b)) if a == b => out.equal += 1,
            (a, b) => {
                if out.first_difference.is_none() {
                    let entry = a.or(b).map_or(0, |(entry, _)| *entry);
                    out.first_difference = Some((first_hour(level, entry), why()));
                }
            }
        }
    }
}

pub(crate) fn verify_with(recording: &Recording, span: Span, cache: &Cache, instance: &Instance, stop: &AtomicBool, mut fresh: impl FnMut(Span, &mut Cursor<StateCodec>, &mut Verified) -> io::Result<bool>) -> io::Result<Verified> {
    let mut out = Verified::default();
    for chunk in dataset::chunks(span) {
        if stop.load(Ordering::Relaxed) {
            out.stopped = true;
            return Ok(out);
        }
        let key = dataset::cache_key(recording, instance, chunk);
        let Some(mut cursor) = held(cache, &key, chunk, StateCodec::of(instance.descriptor), &mut out)? else { continue };
        if let Err(why) = cursor.verify_chain() {
            out.first_difference.get_or_insert((chunk.first(), format!("the stored chain does not check: {why}")));
            continue;
        }
        if fresh(chunk, &mut cursor, &mut out)? {
            out.stopped = true;
            return Ok(out);
        }
        if !crate::whole(cursor.frontier(), chunk) {
            out.not_exact += 1;
        }
    }
    Ok(out)
}

pub(crate) fn against_fresh(read: Recorded<'_>, dataset: &'static dataset::Dataset, instance: &Instance, chunk: Span, cursor: &mut Cursor<StateCodec>, stop: &AtomicBool, out: &mut Verified) -> io::Result<bool> {
    let frontier = cursor.frontier();
    let through = frontier.fine_through.max(frontier.coarse_through.unwrap_or(chunk.first()));
    replay(read, Registration::Chain(dataset), instance, chunk, through, stop, |hour, took, _, fold| {
        let position = if hour == chunk.first() { cursor.seek(hour) } else { cursor.step_to(hour) }.map_err(error)?;
        let day_end = chunk.day_end(chunk.day_of(hour)) == hour;
        if !(took.changed || position.shows == hour || day_end || hour == chunk.first()) {
            return Ok(());
        }
        if position.quality != Quality::Exact && !(day_end && position.shows == hour) {
            out.not_exact += 1;
            return Ok(());
        }
        let Some(baked) = cursor.state() else { return Ok(()) };
        out.compared += 1;
        let shown = fold.chain().shown();
        if **baked == *shown {
            out.equal += 1;
        } else if out.first_difference.is_none() {
            out.first_difference = Some((hour, describe(baked, shown)));
        }
        Ok(())
    })
}

pub fn sampled(recording: &Recording, span: Span, cache: &Cache, instance: &Instance, mut hours: Vec<i32>, cold: impl Fn(i32) -> Arc<State>, stop: &AtomicBool) -> io::Result<Verified> {
    let chunks = dataset::chunks(span);
    let mut out = Verified::default();
    hours.sort_unstable();
    for hour in hours {
        if stop.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let Some(at) = dataset::chunk_of(&chunks, hour) else { continue };
        let key = dataset::cache_key(recording, instance, chunks[at]);
        let Some(mut cursor) = held(cache, &key, chunks[at], StateCodec::of(instance.descriptor), &mut out)? else { continue };
        let position = cursor.seek(hour).map_err(|e| io::Error::other(e.to_string()))?;
        if position.quality != Quality::Exact {
            out.not_exact += 1;
            continue;
        }
        let Some(baked) = cursor.state().cloned() else { continue };
        let fresh = cold(hour);
        out.compared += 1;
        if *baked == *fresh {
            out.equal += 1;
        } else if out.first_difference.is_none() {
            out.first_difference = Some((hour, describe(&baked, &fresh)));
        }
    }
    Ok(out)
}

pub fn compare(opened: &Opened, cache: &Cache, registered: &[Registration], other: &ReadOnly, instance: &Instance, span: Span, stop: &AtomicBool) -> io::Result<Verified> {
    compare_in(&opened.recording, span, cache, registered, other, instance, stop)
}

pub(crate) fn compare_in(recording: &Recording, span: Span, cache: &Cache, registered: &[Registration], other: &ReadOnly, instance: &Instance, stop: &AtomicBool) -> io::Result<Verified> {
    let registration = registration(registered, instance)?;
    let mut out = if registration.chain() { compare_chains(recording, span, cache, other, instance, stop)? } else { Verified::default() };
    if registration.streams().is_some() && !out.stopped {
        compare_streams(recording, span, cache, other, instance, stop, &mut out)?;
    }
    Ok(out)
}

fn other_stream_path(other: &ReadOnly, cache: &Cache, key: &CacheKey) -> std::path::PathBuf {
    let name = cache.stream_path(key).file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    other.root.join("timelines").join(format!("v{}", timeline::FORMAT_VERSION)).join(key.recording_dir()).join(name)
}

fn compare_streams(recording: &Recording, span: Span, cache: &Cache, other: &ReadOnly, instance: &Instance, stop: &AtomicBool, out: &mut Verified) -> io::Result<()> {
    for chunk in dataset::chunks(span) {
        for (level, key) in crate::streams::stream_keys(recording, instance, chunk) {
            if stop.load(Ordering::Relaxed) {
                out.stopped = true;
                return Ok(());
            }
            let at = || whereabouts(instance, chunk, level);
            let a = held_stream(read_stream(&cache.stream_path(&key), &key, level.span(chunk))?, at, "", chunk.first(), out);
            let b = held_stream(read_stream(&other_stream_path(other, cache, &key), &key, level.span(chunk))?, at, " in the other cache", chunk.first(), out);
            let (Some((a, whole_a)), Some((b, whole_b))) = (a, b) else { continue };
            out.not_exact += u32::from(!whole_a) + u32::from(!whole_b);
            entries_agree(&a, &b, level, || format!("{}: this cache and the other differ", at()), out);
        }
    }
    Ok(())
}

pub(crate) fn compare_chains(recording: &Recording, span: Span, cache: &Cache, other: &ReadOnly, instance: &Instance, stop: &AtomicBool) -> io::Result<Verified> {
    let mut out = Verified::default();
    for chunk in dataset::chunks(span) {
        let key = dataset::cache_key(recording, instance, chunk);
        if stop.load(Ordering::Relaxed) {
            out.stopped = true;
            return Ok(out);
        }
        let a = held(cache, &key, chunk, StateCodec::of(instance.descriptor), &mut out)?;
        let b = match stored_at(&other_path(other, &key), &key, chunk, StateCodec::of(instance.descriptor))? {
            Stored::Held(cursor) => Some(*cursor),
            Stored::Absent => {
                out.not_exact += 1;
                None
            }
            Stored::Damaged(why) => {
                out.damaged += 1;
                out.first_difference.get_or_insert((chunk.first(), format!("the stored file in the other cache is damaged: {why}")));
                None
            }
        };
        let (Some(mut a), Some(mut b)) = (a, b) else { continue };
        for (side, cursor) in [("this cache", &mut a), ("the other cache", &mut b)] {
            if let Err(why) = cursor.verify_chain() {
                out.first_difference.get_or_insert((chunk.first(), format!("the chain in {side} does not check: {why}")));
            }
            out.not_exact += u32::from(!crate::whole(cursor.frontier(), chunk));
        }
        for hour in chunk.first()..=chunk.last() {
            if stop.load(Ordering::Relaxed) {
                out.stopped = true;
                return Ok(out);
            }
            let (pa, pb) = (a.step_to(hour).map_err(|e| io::Error::other(e.to_string()))?, b.step_to(hour).map_err(|e| io::Error::other(e.to_string()))?);
            if pa.quality != Quality::Exact || pb.quality != Quality::Exact {
                out.not_exact += 1;
                continue;
            }
            out.compared += 1;
            if pa == pb && a.state() == b.state() {
                out.equal += 1;
            } else if out.first_difference.is_none() {
                out.first_difference = Some((hour, format!("positions {pa:?} and {pb:?}")));
            }
        }
    }
    Ok(out)
}

pub struct ReadOnly {
    root: std::path::PathBuf,
}

pub fn other_cache_root(path: &std::path::Path) -> ReadOnly {
    ReadOnly { root: path.to_path_buf() }
}

pub fn read_only(other: &ReadOnly, key: &timeline::CacheKey, span: timeline::Span, codec: StateCodec) -> io::Result<Option<timeline::Cursor<StateCodec>>> {
    Ok(match stored_at(&other_path(other, key), key, span, codec)? {
        Stored::Held(cursor) => Some(*cursor),
        Stored::Absent | Stored::Damaged(_) => None,
    })
}
