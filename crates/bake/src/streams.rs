use std::io;

use dataset::level::{LEVELS, LevelBuilder};
use dataset::{Instance, Level, Recording};
use timeline::{Cache, CacheKey, Error, Span, StreamWriter};

use crate::drive::{COMMIT_BYTES, Folding};
use crate::meter::timed;
use crate::{COMMIT_HOURS, Cost, Done, Skip};

pub fn stream_keys(recording: &Recording, instance: &Instance, chunk: Span) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, dataset::stream_key(recording, instance, chunk, level))).collect()
}

pub(crate) struct StreamLane {
    pub fold: usize,
    pub keys: Vec<(Level, CacheKey)>,
    writers: Vec<Option<StreamWriter>>,
    builder: LevelBuilder,
    refused: Option<String>,
    pub done: Option<io::Result<Done>>,
    pub cost: Cost,
    since: i32,
    pub commit: i32,
    bytes: Vec<u8>,
    scratch: Vec<u8>,
}

fn skip_of(error: &Error) -> Option<Skip> {
    match error {
        Error::WriterBusy => Some(Skip::WriterBusy),
        Error::InUse => Some(Skip::InUse),
        Error::ReadersPresent => Some(Skip::ReadersPresent),
        _ => None,
    }
}

impl StreamLane {
    pub(crate) fn new(fold: usize, keys: Vec<(Level, CacheKey)>, chunk: Span) -> Self {
        let writers = keys.iter().map(|_| None).collect();
        Self { fold, keys, writers, builder: LevelBuilder::new(chunk), refused: None, done: None, cost: Cost::default(), since: 0, commit: COMMIT_HOURS, bytes: Vec::new(), scratch: Vec::new() }
    }

    pub(crate) fn complete(&self) -> bool {
        self.writers.iter().all(|w| w.as_ref().is_some_and(|w| w.next_hour().is_none()))
    }

    fn open(&mut self, cache: &Cache, at: usize, span: Span, first: &[u8]) -> Result<bool, Error> {
        match cache.stream_writer(&self.keys[at].1, span, first) {
            Ok(writer) => {
                self.writers[at] = Some(writer);
                Ok(true)
            }
            Err(error) => match skip_of(&error) {
                Some(skip) => {
                    self.cost.damaged += u64::from(skip == Skip::ReadersPresent);
                    self.done = Some(Ok(Done::Skipped(skip)));
                    Ok(false)
                }
                None => Err(error),
            },
        }
    }

    fn append(&mut self, at: usize, slot: i32, bytes: &[u8]) -> Result<(), Error> {
        if let Some(writer) = self.writers[at].as_mut()
            && writer.next_hour() == Some(slot)
        {
            writer.append_hour(slot, bytes)?;
            self.cost.readings += u64::from(!bytes.is_empty());
        }
        Ok(())
    }

    pub(crate) fn emit(&mut self, cache: &Cache, chunk: Span, hour: i32, fold: &mut Folding) -> Result<(), Error> {
        self.bytes.clear();
        self.scratch.clear();
        if hour == chunk.first() {
            fold.stream_take(&mut self.scratch);
            fold.stream_seed(&mut self.bytes);
        } else {
            fold.stream_take(&mut self.bytes);
        }
        if let Err(refusal) = self.builder.hour(hour, &self.bytes) {
            let why = format!("the levels refuse hour {hour} of the stream: {refusal}");
            self.refused = Some(why.clone());
            return Err(Error::Io(io::Error::other(why)));
        }
        if hour == chunk.first() {
            let bytes = std::mem::take(&mut self.bytes);
            let opened = self.open(cache, 0, chunk, &bytes);
            self.bytes = bytes;
            if !opened? {
                return Ok(());
            }
        } else {
            let bytes = std::mem::take(&mut self.bytes);
            let appended = self.append(0, hour, &bytes);
            self.bytes = bytes;
            appended?;
        }
        for (l, &shift) in LEVELS.iter().enumerate() {
            let at = l + 1;
            let span = Level::Shift(shift).span(chunk);
            for (bucket, entry) in self.builder.ready(l, hour) {
                if self.writers[at].is_none() {
                    if bucket != span.first() || !self.open(cache, at, span, &entry)? {
                        return Ok(());
                    }
                } else {
                    self.append(at, bucket, &entry)?;
                }
            }
        }
        self.since += 1;
        let pending: u64 = self.writers.iter().flatten().map(StreamWriter::pending_bytes).sum();
        if self.since >= self.commit && (pending >= COMMIT_BYTES || self.since >= self.commit * 4) {
            self.since = 0;
            for writer in self.writers.iter_mut().flatten() {
                writer.commit()?;
            }
        }
        Ok(())
    }

    pub(crate) fn settle_outcome(&mut self, stopped: bool) {
        if self.done.is_none() {
            self.done = Some(match (self.complete(), stopped) {
                (true, _) => Ok(Done::Baked),
                (false, true) => Ok(Done::Stopped),
                (false, false) => Err(io::Error::other("the pass ended before the chunk's last hour")),
            });
        }
    }
}

pub(crate) enum Finished {
    Done(io::Result<Done>),
    Rebuild,
}

pub(crate) fn verify_unit(cache: &Cache, keys: &[(Level, CacheKey)], chunk: Span) -> Result<Vec<bool>, Error> {
    keys.iter()
        .map(|(level, key)| match cache.open_stream(key, level.span(chunk)) {
            Ok(Some(mut cursor)) => match cursor.verify() {
                Ok(None) => Ok(cursor.frontier().fine_through == level.span(chunk).last()),
                Ok(Some(_)) | Err(Error::Corrupt(_)) => Ok(false),
                Err(error) => Err(error),
            },
            Ok(None) | Err(Error::Corrupt(_) | Error::Codec(_)) => Ok(false),
            Err(error) => Err(error),
        })
        .collect()
}

pub(crate) fn finish(cache: &Cache, chunk: Span, lane: &mut StreamLane) -> Finished {
    let done = lane.done.take().unwrap_or_else(|| Err(io::Error::other("a stream lane ended without an outcome")));
    let writers: Vec<StreamWriter> = lane.writers.iter_mut().filter_map(Option::take).collect();
    if let Some(why) = lane.refused.take() {
        drop(writers);
        return Finished::Done(Err(match discard(cache, &lane.keys) {
            Ok(true) => io::Error::other(why),
            Ok(false) => io::Error::other(format!("{why}; a reader holds the unit's files, so they were not removed")),
            Err(error) => io::Error::other(format!("{why}; removing the unit's files failed: {error}")),
        }));
    }
    if writers.is_empty() {
        return Finished::Done(done);
    }
    let corrupt = matches!(done, Ok(Done::Skipped(Skip::Corrupt)));
    if !corrupt && !matches!(done, Ok(Done::Baked)) {
        let (closed, spent) = timed(|| writers.into_iter().try_for_each(|w| w.close().map(drop)));
        lane.cost.store_ns += spent;
        return Finished::Done(closed.map_err(io).and(done));
    }
    let (checked, spent) = timed(|| -> Result<bool, Error> {
        if corrupt {
            return Ok(false);
        }
        let mut writers = writers;
        for writer in &mut writers {
            writer.commit()?;
        }
        let whole = verify_unit(cache, &lane.keys, chunk)?.into_iter().all(|ok| ok);
        for writer in writers {
            writer.close()?;
        }
        Ok(whole)
    });
    lane.cost.verify_ns += spent;
    lane.cost.payload_bytes += lane.keys.iter().filter_map(|(_, key)| std::fs::metadata(cache.stream_path(key)).ok()).map(|m| m.len()).sum::<u64>();
    match checked {
        Ok(true) => Finished::Done(Ok(Done::Baked)),
        Ok(false) => match discard(cache, &lane.keys) {
            Ok(true) => Finished::Rebuild,
            Ok(false) => {
                lane.cost.damaged += 1;
                Finished::Done(Ok(Done::Skipped(Skip::ReadersPresent)))
            }
            Err(error) => Finished::Done(Err(error)),
        },
        Err(error) => Finished::Done(Err(io(error))),
    }
}

fn io(error: Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn discard(cache: &Cache, keys: &[(Level, CacheKey)]) -> io::Result<bool> {
    let mut all = true;
    for (_, key) in keys {
        all &= cache.discard_stream(key)?;
    }
    Ok(all)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Levels {
    Rebuilt,
    Held,
    Unusable,
}

pub(crate) fn rebuild_levels(cache: &Cache, keys: &[(Level, CacheKey)], chunk: Span) -> io::Result<Levels> {
    let Some(mut cursor) = cache.open_stream(&keys[0].1, chunk).map_err(io)? else { return Ok(Levels::Unusable) };
    if cursor.verify().map_err(io)?.is_some() || cursor.frontier().fine_through != chunk.last() {
        return Ok(Levels::Unusable);
    }
    let mut hours: Vec<(i32, Vec<u8>)> = Vec::new();
    cursor.each_hour(chunk.first(), chunk.last(), |hour, bytes| hours.push((hour, bytes.to_vec()))).map_err(io)?;
    drop(cursor);
    let levels = dataset::level::build(chunk, &hours).map_err(|e| io::Error::other(e.to_string()))?;
    for (l, entries) in levels.iter().enumerate() {
        let (level, key) = &keys[l + 1];
        let span = level.span(chunk);
        if !cache.discard_stream(key)? {
            return Ok(Levels::Held);
        }
        let Some((first, rest)) = entries.split_first() else { return Ok(Levels::Unusable) };
        let mut writer = cache.stream_writer(key, span, &first.1).map_err(io)?;
        for (bucket, entry) in rest {
            writer.append_hour(*bucket, entry).map_err(io)?;
        }
        writer.close().map_err(io)?;
    }
    Ok(if verify_unit(cache, keys, chunk).map_err(io)?.into_iter().all(|ok| ok) { Levels::Rebuilt } else { Levels::Unusable })
}

pub fn stream_frontier(cache: &Cache, keys: &[(Level, CacheKey)], chunk: Span) -> Option<i32> {
    let mut through = chunk.last();
    for (level, key) in keys {
        let span = level.span(chunk);
        let cursor = cache.open_stream(key, span).ok()??;
        let at = cursor.frontier().fine_through;
        let hour = match level {
            Level::Hour => at,
            Level::Shift(shift) => i32::try_from(((i64::from(at) + 1) << shift) - 1).unwrap_or(i32::MAX).min(chunk.last()),
        };
        through = through.min(hour);
    }
    (through >= chunk.first()).then_some(through)
}
