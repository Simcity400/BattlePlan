use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use dataset::fold::Holders;
use dataset::{Facts, Fold, Hour, Identities, Registration, Seed, StateCodec, Stream};
use replay_columnar::manifest::Status;
use replay_data::rows::TableId;
use replay_recording::cells::TableReader;
use replay_recording::columnar_frames::Recording;
use timeline::{Cache, CacheKey, Error, Span, Writer};

use crate::meter::timed;
use crate::{COMMIT_HOURS, Cost, Done, Skip};

pub(crate) const COMMIT_BYTES: u64 = 1 << 20;
pub(crate) const GAP: &str = "No session of this branch was recorded at this hour";

pub(crate) enum Folding {
    Chain(Box<dyn Fold>),
    Stream(Box<dyn Stream>),
    Idle,
}

impl From<Box<dyn Fold>> for Folding {
    fn from(fold: Box<dyn Fold>) -> Self {
        Folding::Chain(fold)
    }
}

impl From<Box<dyn Stream>> for Folding {
    fn from(stream: Box<dyn Stream>) -> Self {
        Folding::Stream(stream)
    }
}

impl Folding {
    pub(crate) fn open(registration: Registration, instance: &dataset::Instance, facts: &dataset::Facts) -> Self {
        match registration {
            Registration::Chain(d) => Folding::Chain((d.open)(instance, facts)),
            Registration::Stream(d) => Folding::Stream((d.open)(instance, facts)),
        }
    }

    pub(crate) fn hour(&mut self, at: &Hour<'_>) {
        match self {
            Folding::Chain(fold) => fold.hour(at),
            Folding::Stream(stream) => stream.hour(at),
            Folding::Idle => {}
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        match self {
            Folding::Chain(fold) => fold.gap_at(hour, why),
            Folding::Stream(stream) => stream.gap(hour, why),
            Folding::Idle => {}
        }
    }

    pub(crate) fn take_hour(&mut self, chunk: Span, hour: i32, out: &mut Outputs) -> io::Result<Took> {
        out.series.clear();
        match self {
            Folding::Chain(fold) => {
                if let Some(series) = fold.series() {
                    series.take(&mut out.series);
                }
                take_chain(fold.as_mut(), chunk, hour, &mut out.hour, &mut out.day)
            }
            Folding::Stream(stream) => {
                stream.take(&mut out.series);
                Ok(Took::default())
            }
            Folding::Idle => Ok(Took::default()),
        }
    }

    pub(crate) fn chain(&mut self) -> &mut dyn Fold {
        match self {
            Folding::Chain(fold) => fold.as_mut(),
            Folding::Stream(_) => panic!("a stream has no chain output"),
            Folding::Idle => panic!("a fold no lane wants has no output"),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn stream_take(&mut self, out: &mut Vec<u8>) -> bool {
        match self {
            Folding::Chain(fold) => fold.series().is_some_and(|s| s.take(out)),
            Folding::Stream(stream) => stream.take(out),
            Folding::Idle => false,
        }
    }

    pub(crate) fn stream_seed(&mut self, out: &mut Vec<u8>) {
        match self {
            Folding::Chain(fold) => {
                if let Some(series) = fold.series() {
                    series.seed(out);
                }
            }
            Folding::Stream(stream) => stream.seed(out),
            Folding::Idle => {}
        }
    }
}

#[derive(Default)]
pub(crate) struct Outputs {
    pub hour: Vec<u8>,
    pub day: Vec<u8>,
    pub series: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Took {
    pub changed: bool,
    pub day: Option<bool>,
}

pub(crate) fn takes_day(chunk: Span, hour: i32) -> bool {
    hour == chunk.first() || hour == chunk.last() || hour.rem_euclid(24) == 23
}

pub(crate) fn take_chain(fold: &mut dyn Fold, chunk: Span, hour: i32, bytes: &mut Vec<u8>, day: &mut Vec<u8>) -> io::Result<Took> {
    bytes.clear();
    let changed = fold.take(bytes);
    let day = takes_day(chunk, hour).then(|| {
        day.clear();
        fold.take_day(day)
    });
    match fold.fault() {
        Some(why) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("{why} (noticed at hour {hour})"))),
        None => Ok(Took { changed, day }),
    }
}

pub(crate) trait Feed {
    fn hour(&mut self, hour: i32, folds: &mut [Folding], costs: &mut [Cost]) -> io::Result<()>;

    fn faults(&mut self) -> Vec<(usize, String)> {
        Vec::new()
    }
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
    branch: bool,
    fed: Option<i32>,
    held: Option<Held>,
    identities: std::sync::Arc<Identities>,
    holder_tables: Option<[usize; 2]>,
    holder_fields: Vec<Vec<usize>>,
    holders: Holders,
    fields: Vec<Vec<Vec<usize>>>,
    lends: Vec<bool>,
    warmed: Vec<(usize, String)>,
}

impl<'a> Readers<'a> {
    pub(crate) fn new<R: Into<Registration> + Copy>(recording: &'a Recording, stretches: &'a [(u32, i32, i32)], registered: &[R], facts: &Facts) -> Self {
        let datasets: Vec<Registration> = registered.iter().map(|&r| r.into()).collect();
        let mut tables: Vec<(TableId, Vec<usize>, bool)> = Vec::new();
        for input in datasets.iter().flat_map(|d| d.inputs()) {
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
        let maps = datasets.iter().map(|d| d.inputs().iter().map(|input| tables.iter().position(|(table, ..)| *table == input.table).unwrap_or(0)).collect()).collect();
        let declared = |input: &dataset::fold::Input| {
            let mut fields: Vec<usize> = input.columns.iter().map(|name| dataset::fold::column(input.table, name)).collect();
            fields.sort_unstable();
            fields
        };
        let fields = datasets.iter().map(|d| d.inputs().iter().map(declared).collect()).collect();
        let holder_fields = dataset::fold::HOLDER_TABLES.iter().map(declared).collect();
        let declares = |d: &Registration, holder: &dataset::fold::Input| d.inputs().iter().any(|input| input.table == holder.table && (input.keyed || !holder.keyed) && holder.columns.iter().all(|column| input.columns.contains(column)));
        let lends: Vec<bool> = datasets.iter().map(|d| dataset::fold::HOLDER_TABLES.iter().all(|holder| declares(d, holder))).collect();
        let from_start = datasets.iter().any(|d| d.seed() != Seed::HourBefore);
        let branch = datasets.iter().any(|d| d.seed() == Seed::BranchStart);
        let at = |table: TableId| tables.iter().position(|(t, ..)| *t == table);
        let holder_tables = at(TableId::TagHolders).zip(at(TableId::TagNames)).map(|(tags, names)| [tags, names]).filter(|_| lends.contains(&true));
        Self { recording, stretches, tables, maps, from_start, branch, fed: None, held: None, identities: std::sync::Arc::clone(&facts.identities), holder_tables, holder_fields, holders: Holders::default(), fields, lends, warmed: Vec::new() }
    }

    #[cfg(test)]
    pub(crate) fn tables(&self) -> usize {
        self.tables.len()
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

    fn fold(&mut self, held: &Held, fresh: bool, folds: &mut [Folding], costs: &mut [Cost]) {
        let (tables, share) = (held.readers.len() as u64, costs.len().max(1) as u64);
        costs.iter_mut().for_each(|c| c.table_hours += tables / share);
        if let Some(first) = costs.first_mut() {
            first.table_hours += tables % share;
        }
        if let Some(map) = self.holder_tables {
            let at = Hour::new(held.hour, fresh, &held.readers, &map, &held.before).projecting(&self.holder_fields);
            let ((), spent) = timed(|| self.holders.update(&at.input(0), &at.input(1), held.hour, &self.identities));
            let share = u64::try_from(folds.len().max(1)).unwrap_or(1);
            costs.iter_mut().for_each(|c| c.fold_ns += spent / share);
        }
        for ((((fold, map), fields), &lends), cost) in folds.iter_mut().zip(&self.maps).zip(&self.fields).zip(&self.lends).zip(costs.iter_mut()) {
            let at = Hour::new(held.hour, fresh, &held.readers, map, &held.before).projecting(fields);
            let at = if lends { at.lending(&self.holders) } else { at };
            let ((), spent) = timed(|| fold.hour(&at));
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
    fn faults(&mut self) -> Vec<(usize, String)> {
        std::mem::take(&mut self.warmed)
    }

    fn hour(&mut self, hour: i32, folds: &mut [Folding], costs: &mut [Cost]) -> io::Result<()> {
        if self.branch {
            let from = match self.fed {
                Some(fed) if fed >= hour => return Err(io::Error::other(format!("a fold seeded from its branch's start has folded through hour {fed} and cannot go back to hour {hour}"))),
                Some(fed) => fed + 1,
                None => self.stretches.first().map_or(hour, |&(_, first, _)| first.min(hour)),
            };
            let ahead = Span::new(hour, hour).ok_or_else(|| io::Error::other("an hour is a span of one hour"))?;
            let mut outputs = Outputs::default();
            for passed in from..hour {
                self.fold_hour(passed, folds, costs)?;
                for (index, fold) in folds.iter_mut().enumerate() {
                    if let Err(fault) = fold.take_hour(ahead, passed, &mut outputs)
                        && !self.warmed.iter().any(|(at, _)| *at == index)
                    {
                        self.warmed.push((index, fault.to_string()));
                    }
                }
            }
            self.fed = Some(hour);
        }
        self.fold_hour(hour, folds, costs)
    }
}

impl Readers<'_> {
    fn fold_hour(&mut self, hour: i32, folds: &mut [Folding], costs: &mut [Cost]) -> io::Result<()> {
        let at = self.stretches.partition_point(|&(_, _, last)| last < hour);
        let Some(&(run, first, _)) = self.stretches.get(at).filter(|&&(_, first, _)| first <= hour) else {
            self.held = None;
            self.holders.gap();
            for fold in folds.iter_mut() {
                fold.gap(hour, GAP);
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
            Some(held) if self.from_start && held.stretch == at && held.hour < hour => self.warm(held, hour, false, folds, costs)?,
            _ => {
                let start = seed_hour(first, hour, self.from_start);
                let ordinal = |hour: i32| u32::try_from(i64::from(hour) - i64::from(self.recording.run(run).map_or(first, |r| r.first_hour))).map_err(io::Error::other);
                let (opened, spent) = timed(|| self.open(run, ordinal(start)?));
                costs.iter_mut().for_each(|c| c.read_ns += spent / share);
                let readers = opened?;
                let held = Held { stretch: at, hour: start, before: vec![None; readers.len()], readers };
                self.fold(&held, true, folds, costs);
                self.warm(held, hour, true, folds, costs)?
            }
        };
        Self::settle(&mut held);
        self.held = Some(held);
        Ok(())
    }
}

impl Readers<'_> {
    fn warm(&mut self, mut held: Held, hour: i32, mut untaken: bool, folds: &mut [Folding], costs: &mut [Cost]) -> io::Result<Held> {
        let share = u64::try_from(folds.len().max(1)).unwrap_or(1);
        let ahead = Span::new(hour, hour).ok_or_else(|| io::Error::other("an hour is a span of one hour"))?;
        let mut outputs = Outputs::default();
        while held.hour < hour {
            if untaken {
                for (index, fold) in folds.iter_mut().enumerate() {
                    if let Err(fault) = fold.take_hour(ahead, held.hour, &mut outputs)
                        && !self.warmed.iter().any(|(at, _)| *at == index)
                    {
                        self.warmed.push((index, fault.to_string()));
                    }
                }
                Self::settle(&mut held);
            }
            untaken = true;
            let (stepped, spent) = timed(|| self.step(&mut held));
            costs.iter_mut().for_each(|c| c.read_ns += spent / share);
            stepped?;
            self.fold(&held, false, folds, costs);
        }
        Ok(held)
    }
}

pub(crate) fn seed_hour(first: i32, hour: i32, from_start: bool) -> i32 {
    if from_start { first } else { first.max(hour.saturating_sub(1)) }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Carry {
    pub keep: bool,
    pub owed: Cost,
}

pub(crate) struct Lane {
    pub fold: Option<usize>,
    pub key: CacheKey,
    pub writer: Option<Writer<StateCodec>>,
    codec: StateCodec,
    pub cost: Cost,
    pub done: Option<io::Result<Done>>,
    since: i32,
    pub(crate) commit: i32,
}

impl Lane {
    pub(crate) fn new(key: CacheKey, codec: StateCodec) -> Self {
        Self { fold: None, key, writer: None, codec, cost: Cost::default(), done: None, since: 0, commit: COMMIT_HOURS }
    }

    fn complete(&self) -> bool {
        self.writer.as_ref().is_some_and(|w| w.next_hour().is_none())
    }

    fn write(&mut self, cache: &Cache, chunk: Span, hour: i32, fold: &mut dyn Fold, out: &Outputs, took: Took) -> Result<(), Error> {
        if hour == chunk.first() {
            match acquire(cache, &self.key, chunk, self.codec, || fold.state())? {
                Ok(mut writer) => {
                    if chunk.day_end(0) == hour && writer.next_day() == Some(0) {
                        writer.append_day_delta(0, None, || fold.state())?;
                    }
                    self.writer = Some(writer);
                }
                Err(skip) => {
                    self.cost.damaged += u64::from(skip == Skip::ReadersPresent);
                    self.done = Some(Ok(Done::Skipped(skip)));
                }
            }
            return Ok(());
        }
        let Some(writer) = self.writer.as_mut() else { return Ok(()) };
        let day = chunk.day_of(hour);
        if let Some(day_changed) = took.day
            && writer.next_day() == Some(day)
        {
            let bytes = self.codec.settled(fold.shown(), &out.day);
            writer.append_day_delta(day, day_changed.then_some(&*bytes), || fold.state())?;
        }
        if writer.next_hour() == Some(hour) {
            let bytes = self.codec.settled(fold.shown(), &out.hour);
            writer.append_hour_delta(hour, took.changed.then_some(&*bytes), || fold.state())?;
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

pub fn acquire(cache: &Cache, key: &CacheKey, chunk: Span, codec: StateCodec, initial: impl FnOnce() -> std::sync::Arc<dataset::State>) -> Result<Result<Writer<StateCodec>, Skip>, Error> {
    match cache.writer(key, chunk, || codec, initial) {
        Ok(writer) => Ok(Ok(writer)),
        Err(Error::WriterBusy) => Ok(Err(Skip::WriterBusy)),
        Err(Error::InUse) => Ok(Err(Skip::InUse)),
        Err(Error::ReadersPresent) => Ok(Err(Skip::ReadersPresent)),
        Err(error) => Err(error),
    }
}

fn outcome(result: Result<(), Error>) -> Option<io::Result<Done>> {
    match result {
        Ok(()) => None,
        Err(Error::Corrupt(_) | Error::WrongDelta { .. } | Error::Codec(_)) => Some(Ok(Done::Skipped(Skip::Corrupt))),
        Err(error) => Some(Err(io(error))),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn produce(cache: &Cache, chunk: Span, lanes: &mut [Lane], streams: &mut [crate::streams::StreamLane], folds: &mut [Folding], feed: &mut dyn Feed, stop: &AtomicBool) {
    run_lanes(cache, chunk, (lanes, streams), folds, feed, stop, &|_, _| {}, &mut []);
}

#[expect(clippy::too_many_arguments, reason = "the lanes of one chunk, their folds and feed, the stop flag, who hears of a fold's fault, and the folds a later chunk carries on")]
pub(crate) fn run_lanes(cache: &Cache, chunk: Span, (lanes, streams): (&mut [Lane], &mut [crate::streams::StreamLane]), folds: &mut [Folding], feed: &mut dyn Feed, stop: &AtomicBool, faulted: &dyn Fn(usize, &str), carried: &mut [Carry]) {
    let mut costs: Vec<Cost> = (0..folds.len()).map(|index| carried.get_mut(index).map(|carry| std::mem::take(&mut carry.owed)).unwrap_or_default()).collect();
    let mut outputs: Vec<Outputs> = folds.iter().map(|_| Outputs::default()).collect();
    let mut taken: Vec<Result<Took, String>> = vec![Ok(Took::default()); folds.len()];
    for hour in chunk.first()..=chunk.last() {
        let settled = lanes.iter().all(|lane| lane.done.is_some() || lane.complete()) && streams.iter().all(|lane| lane.done.is_some() || lane.complete());
        if stop.load(Ordering::Relaxed) || settled && hour > chunk.first() {
            break;
        }
        if let Err(error) = feed.hour(hour, folds, &mut costs) {
            for lane in lanes.iter_mut().filter(|lane| lane.done.is_none()) {
                lane.done = Some(Err(io::Error::other(error.to_string())));
            }
            for lane in streams.iter_mut().filter(|lane| lane.done.is_none()) {
                lane.done = Some(Err(io::Error::other(error.to_string())));
            }
            break;
        }
        let warmed = feed.faults();
        for (index, fold) in folds.iter_mut().enumerate() {
            if let Some((_, why)) = warmed.iter().find(|(at, _)| *at == index) {
                taken[index] = Err(why.clone());
                continue;
            }
            let (took, spent) = timed(|| fold.take_hour(chunk, hour, &mut outputs[index]));
            costs[index].fold_ns += spent;
            taken[index] = took.map_err(|fault| fault.to_string());
        }
        for lane in streams.iter_mut().filter(|lane| !matches!(lane.done, Some(Err(_)))) {
            if taken[lane.fold].is_err() || matches!(folds[lane.fold], Folding::Idle) {
                continue;
            }
            let (refusal, spent) = timed(|| lane.take(chunk, hour, &mut outputs[lane.fold].series, &mut folds[lane.fold]));
            lane.cost.store_ns += spent;
            if let Some(why) = refusal {
                taken[lane.fold] = Err(why);
            }
        }
        for (index, took) in taken.iter().enumerate() {
            let Err(why) = took else { continue };
            let mut ended = false;
            for (_, lane) in lanes.iter_mut().enumerate().filter(|(at, lane)| lane.fold.unwrap_or(*at) == index && lane.done.is_none()) {
                lane.done = Some(Err(crate::fault(why.clone())));
                ended = true;
            }
            for lane in streams.iter_mut().filter(|lane| lane.fold == index && lane.done.is_none()) {
                lane.done = Some(Err(crate::fault(why.clone())));
                ended = true;
            }
            if ended {
                faulted(index, why);
            }
        }
        for (at, lane) in lanes.iter_mut().enumerate().filter(|(_, lane)| lane.done.is_none()) {
            let index = lane.fold.unwrap_or(at);
            let Ok(took) = taken[index] else { continue };
            let (result, spent) = timed(|| lane.write(cache, chunk, hour, folds[index].chain(), &outputs[index], took));
            lane.cost.store_ns += spent;
            if let Some(done) = outcome(result) {
                lane.done = Some(done);
            }
        }
        for lane in streams.iter_mut().filter(|lane| lane.done.is_none()) {
            let (result, spent) = timed(|| lane.write(cache, chunk, hour));
            lane.cost.store_ns += spent;
            if let Some(done) = outcome(result) {
                lane.done = Some(done);
            }
        }
        for (index, fold) in folds.iter_mut().enumerate().filter(|(index, _)| !carried.get(*index).is_some_and(|carry| carry.keep)) {
            let chain = lanes.iter().enumerate().any(|(at, lane)| lane.fold.unwrap_or(at) == index && lane.done.is_none());
            if !chain && !streams.iter().any(|lane| lane.fold == index && lane.done.is_none()) {
                *fold = Folding::Idle;
            }
        }
    }
    let stopped = stop.load(Ordering::Relaxed);
    let mut charged = vec![false; folds.len()];
    for lane in streams.iter_mut() {
        if let Some(cost) = costs.get(lane.fold) {
            lane.cost.read_ns += cost.read_ns;
            lane.cost.table_hours += cost.table_hours;
            lane.cost.fold_ns += cost.fold_ns;
            lane.cost.hours += cost.hours;
            charged[lane.fold] = true;
        }
        lane.settle_outcome(stopped);
    }
    for (at, lane) in lanes.iter_mut().enumerate() {
        let index = lane.fold.unwrap_or(at);
        if let Some(cost) = costs.get(index).filter(|_| !charged[index]) {
            lane.cost.read_ns += cost.read_ns;
            lane.cost.table_hours += cost.table_hours;
            lane.cost.fold_ns += cost.fold_ns;
            lane.cost.hours += cost.hours;
            charged[index] = true;
        }
        if lane.done.is_none() {
            lane.done = Some(match (lane.complete(), stopped) {
                (true, _) => Ok(Done::Baked),
                (false, true) => Ok(Done::Stopped),
                (false, false) => Err(io::Error::other("the pass ended before the chunk's last hour")),
            });
        }
    }
    for ((carry, cost), charged) in carried.iter_mut().zip(costs).zip(charged) {
        if !charged {
            carry.owed = cost;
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
    if !corrupt && !matches!(done, Ok(Done::Baked)) {
        let (closed, spent) = timed(|| writer.close());
        lane.cost.store_ns += spent;
        return Finished::Done(closed.map_err(io).and(done));
    }
    let (checked, spent) = timed(|| {
        if corrupt {
            return Err(Error::Corrupt("the writer refused what it was handed"));
        }
        let written = writer.commit()?;
        let mut cursor = cache.open(&lane.key, chunk, lane.codec)?.ok_or(Error::Corrupt("the committed timeline does not open"))?;
        if cursor.scan_chain()? == written { Ok(()) } else { Err(Error::Corrupt("the stored chain is not the one written")) }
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

#[cfg(test)]
pub(crate) fn produce_chains(cache: &Cache, chunk: Span, lanes: &mut [Lane], folds: &mut Vec<Box<dyn Fold>>, feed: &mut dyn Feed, stop: &AtomicBool) {
    let mut wrapped: Vec<Folding> = folds.drain(..).map(Folding::Chain).collect();
    produce(cache, chunk, lanes, &mut [], &mut wrapped, feed, stop);
    folds.extend(wrapped.into_iter().filter_map(|f| match f {
        Folding::Chain(fold) => Some(fold),
        Folding::Stream(_) | Folding::Idle => None,
    }));
}

#[cfg(test)]
pub(crate) fn rebuild<'a>(cache: &Cache, key: &CacheKey, chunk: Span, stop: &AtomicBool, mut make: impl FnMut() -> io::Result<(Box<dyn Fold>, Box<dyn Feed + 'a>)>) -> (Cost, io::Result<Done>) {
    let mut cost = Cost::default();
    let (fold, mut feed) = match make() {
        Ok(made) => made,
        Err(error) => return (cost, Err(error)),
    };
    let mut folds = [Folding::Chain(fold)];
    let mut lanes = [Lane::new(key.clone(), StateCodec::default())];
    produce(cache, chunk, &mut lanes, &mut [], &mut folds, feed.as_mut(), stop);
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
    into.table_hours += from.table_hours;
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
