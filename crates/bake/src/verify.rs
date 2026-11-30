use std::io;

use dataset::{Instance, State, StateCodec};
use timeline::{Cache, Quality};

use crate::{Opened, evaluator};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verified {
    pub compared: u32,
    pub equal: u32,
    pub not_exact: u32,
    pub first_difference: Option<(i32, String)>,
}

pub fn sample_hours(first: i32, last: i32, count: u32, seed: u64) -> Vec<i32> {
    let mut state = seed | 1;
    let span = u64::try_from(i64::from(last) - i64::from(first) + 1).unwrap_or(1);
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            first + i32::try_from(state % span).unwrap_or(0)
        })
        .collect()
}

fn describe(baked: &State, fresh: &State) -> String {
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

pub fn verify(opened: &Opened, cache: &Cache, instance: &Instance, samples: u32, seed: u64) -> io::Result<Verified> {
    opened.source.in_scope(|| verify_in(opened, cache, instance, samples, seed))
}

fn verify_in(opened: &Opened, cache: &Cache, instance: &Instance, samples: u32, seed: u64) -> io::Result<Verified> {
    let evaluator = evaluator(opened, instance)?;
    let chunks = dataset::chunks(opened.span);
    let mut out = Verified::default();
    let mut hours = sample_hours(opened.span.first(), opened.span.last(), samples, seed);
    hours.sort_unstable();
    for hour in hours {
        let Some(at) = dataset::chunk_of(&chunks, hour) else { continue };
        let key = dataset::cache_key(&opened.recording, instance, chunks[at]);
        let Some(mut cursor) = cache.open(&key, chunks[at], StateCodec).map_err(|e| io::Error::other(e.to_string()))? else {
            out.not_exact += 1;
            continue;
        };
        let position = cursor.seek(hour).map_err(|e| io::Error::other(e.to_string()))?;
        if position.quality != Quality::Exact {
            out.not_exact += 1;
            continue;
        }
        let Some(baked) = cursor.state().cloned() else { continue };
        let fresh = evaluator.cold(hour);
        out.compared += 1;
        if *baked == *fresh {
            out.equal += 1;
        } else if out.first_difference.is_none() {
            out.first_difference = Some((hour, describe(&baked, &fresh)));
        }
    }
    Ok(out)
}

pub fn compare(opened: &Opened, cache: &Cache, other: &ReadOnly, instance: &Instance) -> io::Result<Verified> {
    let mut out = Verified::default();
    for chunk in dataset::chunks(opened.span) {
        let key = dataset::cache_key(&opened.recording, instance, chunk);
        let mine = cache.open(&key, chunk, StateCodec).map_err(|e| io::Error::other(e.to_string()))?;
        let (Some(mut a), Some(mut b)) = (mine, read_only(other, &key, chunk)?) else {
            out.not_exact += 1;
            continue;
        };
        for hour in chunk.first()..=chunk.last() {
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
    let path = other.root.join("timelines").join(format!("v{}", timeline::FORMAT_VERSION)).join(key.recording_dir()).join(key.file_name());
    match timeline::Cursor::open(&path, key, span, StateCodec) {
        Ok(cursor) => Ok(Some(cursor)),
        Err(timeline::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(timeline::Error::Mismatch(_) | timeline::Error::Corrupt(_) | timeline::Error::Codec(_) | timeline::Error::InUse) => Ok(None),
        Err(error) => Err(io::Error::other(error.to_string())),
    }
}
