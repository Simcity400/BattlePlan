use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dataset::{Instance, Recording, State, StateCodec};
use timeline::{Cache, Cursor, Quality, Span};

use crate::drive::{Feed, Readers};
use crate::{Cost, Opened, fold_of};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verified {
    pub compared: u32,
    pub equal: u32,
    pub not_exact: u32,
    pub first_difference: Option<(i32, String)>,
    pub stopped: bool,
    pub damaged: u32,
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
    Held(Cursor<StateCodec>),
}

fn stored(cache: &Cache, key: &timeline::CacheKey, chunk: Span) -> io::Result<Stored> {
    stored_at(&cache.path(key), key, chunk)
}

fn stored_at(path: &std::path::Path, key: &timeline::CacheKey, chunk: Span) -> io::Result<Stored> {
    match Cursor::open(path, key, chunk, StateCodec) {
        Ok(cursor) => Ok(Stored::Held(cursor)),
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

fn held(cache: &Cache, key: &timeline::CacheKey, chunk: Span, out: &mut Verified) -> io::Result<Option<Cursor<StateCodec>>> {
    Ok(match stored(cache, key, chunk)? {
        Stored::Held(cursor) => Some(cursor),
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

pub fn fresh(opened: &Opened, instance: &Instance, hours: &[i32]) -> io::Result<BTreeMap<i32, Arc<State>>> {
    let dataset = fold_of(instance)?;
    let mut wanted: Vec<i32> = hours.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    let mut out = BTreeMap::new();
    opened.source.in_scope(|| {
        for chunk in dataset::chunks(opened.span) {
            let inside: Vec<i32> = wanted.iter().copied().filter(|&h| chunk.contains(h)).collect();
            let Some(&last) = inside.last() else { continue };
            let mut folds = vec![crate::drive::Folding::Chain((dataset.open)(instance, &opened.facts))];
            let mut feed = Readers::new(opened.source.replay_ref().recording(), &opened.recording.segments, &[dataset], &opened.facts);
            let mut costs = [Cost::default()];
            let mut scratch = Vec::new();
            for hour in chunk.first()..=last {
                feed.hour(hour, &mut folds, &mut costs)?;
                folds[0].chain().take(&mut scratch);
                if let Some(why) = folds[0].chain().fault() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{why} (noticed at hour {hour})")));
                }
                scratch.clear();
                folds[0].stream_take(&mut scratch);
                scratch.clear();
                if inside.binary_search(&hour).is_ok() {
                    out.insert(hour, folds[0].chain().state());
                }
            }
        }
        Ok(out)
    })
}

pub fn verify(opened: &Opened, cache: &Cache, instance: &Instance, stop: &AtomicBool) -> io::Result<Verified> {
    let dataset = fold_of(instance)?;
    opened.source.in_scope(|| verify_with(&opened.recording, opened.span, cache, instance, stop, |chunk, cursor, out| against_fresh(opened, dataset, instance, chunk, cursor, stop, out)))
}

pub(crate) fn verify_with(recording: &Recording, span: Span, cache: &Cache, instance: &Instance, stop: &AtomicBool, mut fresh: impl FnMut(Span, &mut Cursor<StateCodec>, &mut Verified) -> io::Result<bool>) -> io::Result<Verified> {
    let mut out = Verified::default();
    for chunk in dataset::chunks(span) {
        if stop.load(Ordering::Relaxed) {
            out.stopped = true;
            return Ok(out);
        }
        let key = dataset::cache_key(recording, instance, chunk);
        let Some(mut cursor) = held(cache, &key, chunk, &mut out)? else { continue };
        if let Err(why) = cursor.verify_chain() {
            out.first_difference.get_or_insert((chunk.first(), format!("the stored chain does not check: {why}")));
            continue;
        }
        if fresh(chunk, &mut cursor, &mut out)? {
            out.stopped = true;
            return Ok(out);
        }
    }
    Ok(out)
}

fn against_fresh(opened: &Opened, dataset: &'static dataset::Dataset, instance: &Instance, chunk: Span, cursor: &mut Cursor<StateCodec>, stop: &AtomicBool, out: &mut Verified) -> io::Result<bool> {
    let mut folds = vec![crate::drive::Folding::Chain((dataset.open)(instance, &opened.facts))];
    let mut feed = Readers::new(opened.source.replay_ref().recording(), &opened.recording.segments, &[dataset], &opened.facts);
    let mut costs = [Cost::default()];
    let mut scratch = Vec::new();
    let frontier = cursor.frontier();
    let through = frontier.fine_through.max(frontier.coarse_through.unwrap_or(chunk.first()));
    for hour in chunk.first()..=through {
        if stop.load(Ordering::Relaxed) {
            return Ok(true);
        }
        feed.hour(hour, &mut folds, &mut costs)?;
        scratch.clear();
        folds[0].stream_take(&mut scratch);
        scratch.clear();
        let changed = folds[0].chain().take(&mut scratch);
        if let Some(why) = folds[0].chain().fault() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{why} (noticed at hour {hour})")));
        }
        let position = if hour == chunk.first() { cursor.seek(hour) } else { cursor.step_to(hour) }.map_err(error)?;
        let day_end = chunk.day_end(chunk.day_of(hour)) == hour;
        if !(changed || position.shows == hour || day_end || hour == chunk.first()) {
            continue;
        }
        if position.quality != Quality::Exact && !(day_end && position.shows == hour) {
            out.not_exact += 1;
            continue;
        }
        let Some(baked) = cursor.state() else { continue };
        out.compared += 1;
        if **baked == *folds[0].chain().shown() {
            out.equal += 1;
        } else if out.first_difference.is_none() {
            out.first_difference = Some((hour, describe(baked, folds[0].chain().shown())));
        }
    }
    Ok(false)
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
        let Some(mut cursor) = held(cache, &key, chunks[at], &mut out)? else { continue };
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

pub fn compare(opened: &Opened, cache: &Cache, other: &ReadOnly, instance: &Instance, stop: &AtomicBool) -> io::Result<Verified> {
    compare_in(&opened.recording, opened.span, cache, other, instance, stop)
}

pub(crate) fn compare_in(recording: &Recording, span: Span, cache: &Cache, other: &ReadOnly, instance: &Instance, stop: &AtomicBool) -> io::Result<Verified> {
    let mut out = Verified::default();
    for chunk in dataset::chunks(span) {
        let key = dataset::cache_key(recording, instance, chunk);
        if stop.load(Ordering::Relaxed) {
            out.stopped = true;
            return Ok(out);
        }
        let Some(mut a) = held(cache, &key, chunk, &mut out)? else { continue };
        let mut b = match stored_at(&other_path(other, &key), &key, chunk)? {
            Stored::Held(cursor) => cursor,
            Stored::Absent => {
                out.not_exact += 1;
                continue;
            }
            Stored::Damaged(why) => {
                out.damaged += 1;
                out.first_difference.get_or_insert((chunk.first(), format!("the stored file in the other cache is damaged: {why}")));
                continue;
            }
        };
        for (side, cursor) in [("this cache", &mut a), ("the other cache", &mut b)] {
            if let Err(why) = cursor.verify_chain() {
                out.first_difference.get_or_insert((chunk.first(), format!("the chain in {side} does not check: {why}")));
            }
        }
        for hour in chunk.first()..=chunk.last() {
            if stop.load(Ordering::Relaxed) {
                out.stopped = true;
                return Ok(out);
            }
            let (pa, pb) = (a.step_to(hour).map_err(|e| io::Error::other(e.to_string()))?, b.step_to(hour).map_err(|e| io::Error::other(e.to_string()))?);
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

pub fn read_only(other: &ReadOnly, key: &timeline::CacheKey, span: timeline::Span) -> io::Result<Option<timeline::Cursor<StateCodec>>> {
    Ok(match stored_at(&other_path(other, key), key, span)? {
        Stored::Held(cursor) => Some(cursor),
        Stored::Absent | Stored::Damaged(_) => None,
    })
}
