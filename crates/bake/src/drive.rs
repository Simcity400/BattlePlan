use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use dataset::{Dataset, Fold, Hour, Seed, StateCodec};
use replay_columnar::manifest::Status;
use replay_data::rows::TableId;
use replay_recording::cells::TableReader;
use replay_recording::columnar_frames::Recording;
use timeline::{Cache, CacheKey, Error, Span, Writer};

use crate::meter::timed;
use crate::{COMMIT_HOURS, Cost, Done, Skip};

pub(crate) const COMMIT_BYTES: u64 = 64 * 1024;
pub(crate) const GAP: &str = "No session of this branch was recorded at this hour";

pub(crate) trait Feed {
    fn hour(&mut self, hour: i32, folds: &mut [Box<dyn Fold>], costs: &mut [Cost]) -> io::Result<()>;
}

struct Held {
    stretch: usize,
    hour: i32,
    readers: Vec<TableReader>,
    before: Vec<Option<Status>>,
}

pub(crate) struct Readers<'a> {
    recording: &'a Recording,
    stretches: &'a [(u32, i32, i32)],
    tables: Vec<(TableId, Vec<usize>, bool)>,
    maps: Vec<Vec<usize>>,
    from_start: bool,
    held: Option<Held>,
}

impl<'a> Readers<'a> {
    pub(crate) fn new(recording: &'a Recording, stretches: &'a [(u32, i32, i32)], datasets: &[&'static Dataset]) -> Self {
        let mut tables: Vec<(TableId, Vec<usize>, bool)> = Vec::new();
        for input in datasets.iter().flat_map(|d| d.inputs) {
            let columns = input.columns.iter().map(|name| dataset::fold::column(input.table, name));
            match tables.iter_mut().find(|(table, ..)| *table == input.table) {
                Some((_, held, keyed)) => {
                    held.extend(columns);
                    *keyed |= input.keyed;
                }
                None => tables.push((input.table, columns.collect(), input.keyed)),
            }
        }
        for (_, columns, _) in &mut tables {
            columns.sort_unstable();
            columns.dedup();
        }
        let maps = datasets.iter().map(|d| d.inputs.iter().map(|input| tables.iter().position(|(table, ..)| *table == input.table).unwrap_or(0)).collect()).collect();
        let from_start = datasets.iter().any(|d| d.seed == Seed::RunStart);
        Self { recording, stretches, tables, maps, from_start, held: None }
    }

    #[cfg(test)]
    pub(crate) fn tables(&self) -> usize {
        self.tables.len()
    }

    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.held.as_ref().map_or(0, |held| held.readers.iter().map(TableReader::held_bytes).sum())
    }

    fn open(&self, run: u32, ordinal: u32) -> io::Result<Vec<TableReader>> {
        self.tables
            .iter()
            .map(|(table, columns, keyed)| {
                let mut reader = TableReader::new(self.recording, run, *table, Some(columns))?;
                if *keyed {
                    reader.index_keys();
                }
                reader.seek(self.recording, ordinal)?;
                Ok(reader)
            })
            .collect()
    }

    fn fold(&self, held: &Held, fresh: bool, folds: &mut [Box<dyn Fold>], costs: &mut [Cost]) {
        for ((fold, map), cost) in folds.iter_mut().zip(&self.maps).zip(costs.iter_mut()) {
            let ((), spent) = timed(|| fold.hour(&Hour::new(held.hour, fresh, &held.readers, map, &held.before)));
            cost.fold_ns += spent;
            cost.hours += 1;
        }
    }

    fn settle(held: &mut Held) {
        for (before, reader) in held.before.iter_mut().zip(&held.readers) {
            *before = Some(reader.status());
        }
    }

    fn step(&self, held: &mut Held) -> io::Result<()> {
        for reader in &mut held.readers {
            if !reader.step(self.recording)? {
                return Err(io::Error::other(format!("{:?} ended before hour {}", reader.table(), held.hour + 1)));
            }
        }
        held.hour += 1;
        Ok(())
    }
}

impl Feed for Readers<'_> {
    fn hour(&mut self, hour: i32, folds: &mut [Box<dyn Fold>], costs: &mut [Cost]) -> io::Result<()> {
        let at = self.stretches.partition_point(|&(_, _, last)| last < hour);
        let Some(&(run, first, _)) = self.stretches.get(at).filter(|&&(_, first, _)| first <= hour) else {
            self.held = None;
            for fold in folds.iter_mut() {
                fold.gap(GAP);
            }
            return Ok(());
        };
        let share = u64::try_from(folds.len().max(1)).unwrap_or(1);
        let mut held = match self.held.take() {
            Some(mut held) if held.stretch == at && held.hour + 1 == hour => {
                let (stepped, spent) = timed(|| self.step(&mut held));
                costs.iter_mut().for_each(|c| c.read_ns += spent / share);
                stepped?;
                self.fold(&held, false, folds, costs);
                held
            }
            _ => {
                let start = seed_hour(first, hour, self.from_start);
                let ordinal = |hour: i32| u32::try_from(i64::from(hour) - i64::from(self.recording.run(run).map_or(first, |r| r.first_hour))).map_err(io::Error::other);
                let (opened, spent) = timed(|| self.open(run, ordinal(start)?));
                costs.iter_mut().for_each(|c| c.read_ns += spent / share);
                let readers = opened?;
                let mut held = Held { stretch: at, hour: start, before: vec![None; readers.len()], readers };
                self.fold(&held, true, folds, costs);
                while held.hour < hour {
                    let mut scratch = Vec::new();
                    for fold in folds.iter_mut() {
                        fold.take(&mut scratch);
                        scratch.clear();
                    }
                    Self::settle(&mut held);
                    let (stepped, spent) = timed(|| self.step(&mut held));
                    costs.iter_mut().for_each(|c| c.read_ns += spent / share);
                    stepped?;
                    self.fold(&held, false, folds, costs);
                }
                held
            }
        };
        Self::settle(&mut held);
        self.held = Some(held);
        Ok(())
    }
}

pub(crate) fn seed_hour(first: i32, hour: i32, from_start: bool) -> i32 {
    if from_start { first } else { first.max(hour.saturating_sub(1)) }
}

pub(crate) struct Lane {
    pub key: CacheKey,
    pub writer: Option<Writer<StateCodec>>,
    pub cost: Cost,
    pub done: Option<io::Result<Done>>,
    since: i32,
    pub(crate) commit: i32,
    pub(crate) days: bool,
    pub(crate) hours: bool,
    wrote: bool,
    pub trusted: bool,
    bytes: Vec<u8>,
    day_bytes: Vec<u8>,
}

impl Lane {
    pub(crate) fn new(key: CacheKey) -> Self {
        Self { key, writer: None, cost: Cost::default(), done: None, since: 0, commit: COMMIT_HOURS, days: true, hours: true, wrote: false, trusted: false, bytes: Vec::new(), day_bytes: Vec::new() }
    }

    #[cfg(test)]
    pub(crate) fn for_pass(key: CacheKey, pass: crate::Pass) -> Self {
        Self { hours: pass == crate::Pass::Fine, ..Self::new(key) }
    }

    fn complete(&self) -> bool {
        self.writer.as_ref().is_some_and(|w| if self.hours { w.next_hour().is_none() } else { w.next_day().is_none() })
    }

    fn emit(&mut self, chunk: Span, hour: i32, fold: &mut dyn Fold) -> Result<(), Error> {
        let Some(writer) = self.writer.as_mut() else { return Ok(()) };
        let day = chunk.day_of(hour);
        self.bytes.clear();
        let changed = fold.take(&mut self.bytes);
        if chunk.day_end(day) == hour {
            self.day_bytes.clear();
            let day_changed = fold.take_day(&mut self.day_bytes);
            if self.days && writer.next_day() == Some(day) {
                writer.append_day_delta(day, day_changed.then_some(self.day_bytes.as_slice()), || fold.state())?;
                self.wrote = true;
            }
        }
        if self.hours && writer.next_hour() == Some(hour) {
            writer.append_hour_delta(hour, changed.then_some(self.bytes.as_slice()), || fold.state())?;
            self.wrote = true;
        }
        self.since += 1;
        if self.since >= self.commit && (writer.pending_bytes() >= COMMIT_BYTES || self.since >= self.commit * 4) {
            self.since = 0;
            writer.commit()?;
        }
        Ok(())
    }
}

fn io(error: Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub(crate) fn acquire(cache: &Cache, key: &CacheKey, chunk: Span, initial: impl FnOnce() -> std::sync::Arc<dataset::State>) -> Result<Result<Writer<StateCodec>, Skip>, Error> {
    match cache.writer(key, chunk, || StateCodec, initial) {
        Ok(writer) => Ok(Ok(writer)),
        Err(Error::WriterBusy) => Ok(Err(Skip::WriterBusy)),
        Err(Error::InUse) => Ok(Err(Skip::InUse)),
        Err(Error::ReadersPresent) => Ok(Err(Skip::ReadersPresent)),
        Err(error) => Err(error),
    }
}

pub(crate) fn produce(cache: &Cache, chunk: Span, lanes: &mut [Lane], folds: &mut [Box<dyn Fold>], feed: &mut dyn Feed, stop: &AtomicBool) {
    let mut costs = vec![Cost::default(); lanes.len()];
    for hour in chunk.first()..=chunk.last() {
        if stop.load(Ordering::Relaxed) || lanes.iter().all(|lane| lane.done.is_some() || lane.complete()) && hour > chunk.first() {
            break;
        }
        if let Err(error) = feed.hour(hour, folds, &mut costs) {
            for lane in lanes.iter_mut().filter(|lane| lane.done.is_none()) {
                lane.done = Some(Err(io::Error::other(error.to_string())));
            }
            break;
        }
        for (lane, fold) in lanes.iter_mut().zip(folds.iter_mut()) {
            if lane.done.is_some() {
                continue;
            }
            let (result, spent) = timed(|| {
                if hour != chunk.first() {
                    return lane.emit(chunk, hour, fold.as_mut());
                }
                fold.take(&mut lane.bytes);
                fold.take_day(&mut lane.day_bytes);
                match acquire(cache, &lane.key, chunk, || fold.state())? {
                    Ok(mut writer) => {
                        if lane.days && chunk.day_end(0) == hour && writer.next_day() == Some(0) {
                            writer.append_day_delta(0, None, || fold.state())?;
                            lane.wrote = true;
                        }
                        lane.writer = Some(writer);
                    }
                    Err(skip) => {
                        lane.cost.damaged += u64::from(skip == Skip::ReadersPresent);
                        lane.done = Some(Ok(Done::Skipped(skip)));
                    }
                }
                Ok(())
            });
            lane.cost.store_ns += spent;
            match result {
                Ok(()) => {}
                Err(Error::Corrupt(_) | Error::WrongDelta { .. } | Error::Codec(_)) => lane.done = Some(Ok(Done::Skipped(Skip::Corrupt))),
                Err(error) => lane.done = Some(Err(io(error))),
            }
        }
    }
    for (lane, cost) in lanes.iter_mut().zip(costs) {
        lane.cost.read_ns += cost.read_ns;
        lane.cost.fold_ns += cost.fold_ns;
        lane.cost.hours += cost.hours;
        if lane.done.is_none() {
            lane.done = Some(match (lane.complete(), stop.load(Ordering::Relaxed)) {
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

pub(crate) fn finish(cache: &Cache, chunk: Span, lane: &mut Lane) -> Finished {
    let done = lane.done.take().unwrap_or_else(|| Err(io::Error::other("a lane ended without an outcome")));
    let Some(mut writer) = lane.writer.take() else {
        return Finished::Done(done);
    };
    lane.cost.readings(&writer.stats());
    let corrupt = matches!(done, Ok(Done::Skipped(Skip::Corrupt)));
    if !corrupt && (!matches!(done, Ok(Done::Baked)) || (!lane.wrote && lane.trusted)) {
        let (closed, spent) = timed(|| writer.close());
        lane.cost.store_ns += spent;
        return Finished::Done(closed.map_err(io).and(done));
    }
    let (checked, spent) = timed(|| {
        if corrupt {
            return Err(Error::Corrupt("the writer refused what it was handed"));
        }
        writer.commit()?;
        let mut cursor = cache.open(&lane.key, chunk, StateCodec)?.ok_or(Error::Corrupt("the committed timeline does not open"))?;
        cursor.verify_chain().map(drop)
    });
    lane.cost.verify_ns += spent;
    match checked {
        Ok(()) => Finished::Done(writer.close().map_err(io).map(|_| Done::Baked)),
        Err(Error::Corrupt(_) | Error::WrongDelta { .. } | Error::Codec(_)) => match writer.remove_file() {
            Ok(()) => Finished::Rebuild,
            Err(Error::ReadersPresent) => {
                lane.cost.damaged += 1;
                Finished::Done(Ok(Done::Skipped(Skip::ReadersPresent)))
            }
            Err(error) => Finished::Done(Err(io(error))),
        },
        Err(error) => Finished::Done(Err(io(error))),
    }
}

pub(crate) fn rebuild<'a>(cache: &Cache, key: &CacheKey, chunk: Span, stop: &AtomicBool, mut make: impl FnMut() -> io::Result<(Box<dyn Fold>, Box<dyn Feed + 'a>)>) -> (Cost, io::Result<Done>) {
    let mut cost = Cost::default();
    let (mut fold, mut feed) = match make() {
        Ok(made) => made,
        Err(error) => return (cost, Err(error)),
    };
    let mut lanes = [Lane::new(key.clone())];
    produce(cache, chunk, &mut lanes, std::slice::from_mut(&mut fold), feed.as_mut(), stop);
    let [mut lane] = lanes;
    let done = match finish(cache, chunk, &mut lane) {
        Finished::Done(done) => done,
        Finished::Rebuild => Ok(Done::Skipped(Skip::Corrupt)),
    };
    add(&mut cost, &lane.cost);
    cost.rebuilt += u64::from(matches!(done, Ok(Done::Baked)));
    (cost, done)
}

pub(crate) fn add(into: &mut Cost, from: &Cost) {
    into.hours += from.hours;
    into.read_ns += from.read_ns;
    into.fold_ns += from.fold_ns;
    into.store_ns += from.store_ns;
    into.verify_ns += from.verify_ns;
    into.readings += from.readings;
    into.keyframes += from.keyframes;
    into.payload_bytes += from.payload_bytes;
    into.rebuilt += from.rebuilt;
    into.damaged += from.damaged;
}
