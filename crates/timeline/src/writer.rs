use crate::{
    CacheKey, Codec, CodecError, Error, Frontier, Span,
    cache::{Removal, remove_locked},
    cursor::{Engine, Target, frontier, read_header},
    format::{
        Commit, DAY, DAY_BASE, DIR_SLOT, DirSlot, Entry, Header, KEY, KEYFRAME_EVERY, MAX_KEY_BYTES, NONE, Pass, READING, RecordHeader,
        Ref, SLOT_LEN, SLOT_OFFSETS, crc, encode_record,
    },
    sys::{self, Lock},
    view::View,
};
use std::{
    fs::{self, File, OpenOptions},
    hash::{BuildHasher, RandomState},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const FLUSH_BYTES: usize = 8 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriterStats {
    pub readings: u64,
    pub keyframes: u64,
    pub coarse_days: u64,
    pub payload_bytes: u64,
    pub record_bytes: u64,
    pub commits: u64,
}

#[derive(Clone, Copy, Debug)]
struct Chain {
    last_change: u32,
    key: u32,
    since_key: u32,
    since_bytes: u64,
    key_bytes: u64,
}

impl Chain {
    fn new(key_bytes: u64) -> Self {
        Self { last_change: NONE, key: NONE, since_key: 0, since_bytes: 0, key_bytes }
    }

    fn changed(&mut self, delta_bytes: u32) -> bool {
        self.since_key += 1;
        self.since_bytes += u64::from(delta_bytes);
        self.since_key >= KEYFRAME_EVERY || self.since_bytes >= self.key_bytes
    }

    fn keyed(&mut self, key_bytes: u32) {
        self.since_key = 0;
        self.since_bytes = 0;
        self.key_bytes = u64::from(key_bytes);
    }
}

struct Fine {
    next: i64,
    day: u32,
    entries: Vec<Entry>,
    chain: Chain,
    open: Option<(u64, u32)>,
    open_dirty: bool,
}

struct Coarse {
    days: u32,
    chain: Chain,
}

struct States<S> {
    base: S,
    latest: S,
    coarse: S,
}

enum Feed<'a, C: Codec> {
    States,
    Deltas(&'a mut dyn FnMut() -> C::State),
}

pub struct Writer<C: Codec> {
    path: PathBuf,
    file: File,
    codec: C,
    header: Header,
    commit: Commit,
    end: u64,
    flushed: u64,
    pending: Vec<u8>,
    directory: Vec<(u64, [u8; DIR_SLOT])>,
    fine: Fine,
    coarse: Coarse,
    states: Option<States<C::State>>,
    deltas: bool,
    hourly: Vec<u8>,
    scratch: Vec<u8>,
    stats: WriterStats,
    dirty: bool,
    poisoned: bool,
}

fn creation_value() -> u64 {
    RandomState::new().hash_one((std::process::id(), std::time::SystemTime::now()))
}

fn temp_name(path: &Path) -> Result<std::path::PathBuf, Error> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().and_then(|name| name.to_str()).ok_or(Error::Mismatch("timeline path"))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(path.with_file_name(format!("{name}.{}-{stamp:x}-{count}.tmp", std::process::id())))
}

impl<C: Codec> Writer<C> {
    pub fn create(path: &Path, key: &CacheKey, span: Span, codec: C, initial: &C::State) -> Result<Self, Error> {
        if key.canonical().len() > MAX_KEY_BYTES {
            return Err(Error::Mismatch("cache key is too long"));
        }
        let path = &std::path::absolute(path)?;
        for _ in 0..4 {
            let temp = temp_name(path)?;
            let file = OpenOptions::new().read(true).write(true).create_new(true).open(&temp)?;
            #[cfg(test)]
            sys::pause(&temp);
            let file = match Self::claim(&temp, file) {
                Ok(Some(file)) => file,
                Ok(None) | Err(Error::WriterBusy | Error::InUse) => continue,
                Err(error) => {
                    let _ = fs::remove_file(&temp);
                    return Err(error);
                }
            };
            let result = Self::create_in(path, file, key, span, codec, initial).and_then(|writer| {
                match fs::hard_link(&temp, path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(Error::Exists),
                    Err(error) => return Err(error.into()),
                }
                match fs::remove_file(&temp) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                    _ => {}
                }
                sys::sync_directory(path)?;
                Ok(writer)
            });
            if result.is_err() {
                let _ = fs::remove_file(&temp);
            }
            return result;
        }
        Err(Error::InUse)
    }

    fn create_in(path: &Path, file: File, key: &CacheKey, span: Span, mut codec: C, initial: &C::State) -> Result<Self, Error> {
        let mut header = Header::new(span, key.canonical(), creation_value());
        let mut state = Vec::new();
        codec.encode_full(initial, &mut state);
        let len = u32::try_from(state.len()).map_err(|_| Error::Codec(CodecError("state exceeds 4 GiB")))?;
        header.initial = Ref { offset: header.data_start, len, crc: crc(&[&state]) };
        let mut bytes = header.encode();
        bytes.resize(header.data_start as usize, 0);
        bytes.extend_from_slice(&state);
        sys::write_all_at(&file, &bytes, 0)?;
        let end = header.initial_end();
        let commit = Commit { seq: 0, fine_frontier: span.first(), coarse_days: 0, data_end: end, open: None };
        let fine = Fine {
            next: i64::from(span.first()) + 1,
            day: 0,
            entries: Vec::new(),
            chain: Chain::new(u64::from(len)),
            open: None,
            open_dirty: false,
        };
        let coarse = Coarse { days: 0, chain: Chain::new(u64::from(len)) };
        let states = States { base: initial.clone(), latest: initial.clone(), coarse: initial.clone() };
        let mut writer = Self::assemble(path, file, codec, (header, commit, fine, coarse, states));
        if span.first() == span.day_end(0) {
            writer.finish_fine_day(&mut Feed::States)?;
        }
        writer.dirty = true;
        writer.commit()?;
        let older = Commit { seq: writer.commit.seq - 1, ..writer.commit };
        sys::write_all_at(&writer.file, &older.encode(writer.header.creation), older.slot() as u64)?;
        writer.file.sync_data()?;
        Ok(writer)
    }

    fn assemble(path: &Path, file: File, codec: C, (header, commit, fine, coarse, states): Loaded<C::State>) -> Self {
        Self {
            path: path.to_owned(),
            file,
            codec,
            header,
            commit,
            end: commit.data_end,
            flushed: commit.data_end,
            pending: Vec::new(),
            directory: Vec::new(),
            fine,
            coarse,
            states: Some(states),
            deltas: false,
            hourly: Vec::new(),
            scratch: Vec::new(),
            stats: WriterStats::default(),
            dirty: false,
            poisoned: false,
        }
    }

    pub fn resume(path: &Path, key: &CacheKey, codec: C) -> Result<Self, Error> {
        Self::resume_held(path, key, codec).map_err(|(error, _)| error)
    }

    pub(crate) fn resume_held(path: &Path, key: &CacheKey, mut codec: C) -> Result<Self, (Error, Option<File>)> {
        let path = &std::path::absolute(path).map_err(|error| (error.into(), None))?;
        let mut claimed = None;
        for _ in 0..4 {
            let file = OpenOptions::new().read(true).write(true).open(path).map_err(|error| (error.into(), None))?;
            claimed = Self::claim(path, file).map_err(|error| (error, None))?;
            if claimed.is_some() {
                break;
            }
        }
        let file = claimed.ok_or((Error::InUse, None))?;
        match read_claimed(&file, key, &mut codec) {
            Ok(loaded) => Ok(Self::assemble(path, file, codec, loaded)),
            Err(error) => Err((error, Some(file))),
        }
    }

    pub(crate) fn claim(path: &Path, file: File) -> Result<Option<File>, Error> {
        if !sys::try_lock(&file, Lock::Writer, true)? {
            return Err(Error::WriterBusy);
        }
        Ok(sys::named(path, &file)?.then_some(file))
    }

    pub(crate) fn into_file(self) -> File {
        self.file
    }

    pub fn remove_file(self) -> Result<(), Error> {
        match remove_locked(&self.path, self.file, None)? {
            Removal::Kept(busy) => Err(busy),
            _ => Ok(()),
        }
    }

    pub fn span(&self) -> Span {
        self.header.span
    }

    pub fn frontier(&self) -> Frontier {
        frontier(self.header.span, &self.commit)
    }

    pub fn next_hour(&self) -> Option<i32> {
        let next = i32::try_from(self.fine.next).ok()?;
        self.header.span.contains(next).then_some(next)
    }

    pub fn next_day(&self) -> Option<u32> {
        (self.coarse.days < self.header.span.day_count() && self.next_hour().is_some()).then_some(self.coarse.days)
    }

    pub fn stats(&self) -> WriterStats {
        self.stats
    }

    pub fn pending_bytes(&self) -> u64 {
        self.end - self.commit.data_end
    }

    pub fn append_hour(&mut self, hour: i32, state: Option<&C::State>) -> Result<(), Error> {
        self.ready_hour(hour)?;
        self.held_states()?;
        let result = self.state_hour(hour, state);
        self.poison(result)
    }

    pub fn append_day(&mut self, day: u32, state: Option<&C::State>) -> Result<(), Error> {
        self.ready_day(day)?;
        self.held_states()?;
        let result = self.state_day(day, state);
        self.poison(result)
    }

    pub fn append_hour_delta(&mut self, hour: i32, delta: Option<&[u8]>, state: impl FnOnce() -> C::State) -> Result<(), Error> {
        self.ready_hour(hour)?;
        self.feed_deltas();
        let mut state = Some(state);
        let result = self.shadow(Pass::Fine, hour, delta, || (state.take().expect("asked once"))()).and_then(|mut asked| {
            let mut ask = || asked.take().unwrap_or_else(|| (state.take().expect("asked once"))());
            self.hour(hour, delta, &mut Feed::Deltas(&mut ask))
        });
        self.poison(result)
    }

    pub fn append_day_delta(&mut self, day: u32, delta: Option<&[u8]>, state: impl FnOnce() -> C::State) -> Result<(), Error> {
        self.ready_day(day)?;
        self.feed_deltas();
        let hour = self.header.span.day_end(day);
        let mut state = Some(state);
        let result = self.shadow(Pass::Coarse, hour, delta, || (state.take().expect("asked once"))()).and_then(|mut asked| {
            let mut ask = || asked.take().unwrap_or_else(|| (state.take().expect("asked once"))());
            self.day(day, delta, &mut Feed::Deltas(&mut ask))
        });
        self.poison(result)
    }

    pub fn commit(&mut self) -> Result<Frontier, Error> {
        self.usable()?;
        if !self.dirty {
            return Ok(self.frontier());
        }
        let result = self.publish();
        self.poison(result)?;
        Ok(self.frontier())
    }

    pub fn close(mut self) -> Result<Frontier, Error> {
        let frontier = self.commit()?;
        self.file.sync_data()?;
        if self.file.metadata()?.len() > self.end && self.file.set_len(self.end).is_ok() {
            self.file.sync_data()?;
        }
        Ok(frontier)
    }

    fn usable(&self) -> Result<(), Error> {
        if self.poisoned { Err(Error::Corrupt("writer failed earlier; resume it")) } else { Ok(()) }
    }

    fn poison<T>(&mut self, result: Result<T, Error>) -> Result<T, Error> {
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }

    fn ready_hour(&self, hour: i32) -> Result<(), Error> {
        self.usable()?;
        let next = self.next_hour().ok_or(Error::Complete)?;
        if hour == next { Ok(()) } else { Err(Error::Order { expected: i64::from(next), got: i64::from(hour) }) }
    }

    fn ready_day(&self, day: u32) -> Result<(), Error> {
        self.usable()?;
        let next = self.next_day().ok_or(Error::Complete)?;
        if day == next { Ok(()) } else { Err(Error::Order { expected: i64::from(next), got: i64::from(day) }) }
    }

    fn held_states(&self) -> Result<(), Error> {
        if self.deltas { Err(Error::Mismatch("a writer that was handed deltas takes no states")) } else { Ok(()) }
    }

    fn feed_deltas(&mut self) {
        self.deltas = true;
        if !cfg!(debug_assertions) {
            self.states = None;
        }
    }

    fn shadow(&mut self, pass: Pass, hour: i32, delta: Option<&[u8]>, state: impl FnOnce() -> C::State) -> Result<Option<C::State>, Error> {
        let Some(states) = &mut self.states else { return Ok(None) };
        let held = if pass == Pass::Fine { &mut states.latest } else { &mut states.coarse };
        if let Some(delta) = delta {
            self.codec.apply_delta(held, delta).map_err(|_| Error::WrongDelta { hour })?;
        }
        let state = state();
        if state != *held {
            return Err(Error::WrongDelta { hour });
        }
        Ok(Some(state))
    }

    fn state_hour(&mut self, hour: i32, state: Option<&C::State>) -> Result<(), Error> {
        let states = self.states.as_mut().expect("the state path holds its states");
        let mut delta = std::mem::take(&mut self.hourly);
        delta.clear();
        let changed = state.filter(|state| **state != states.latest);
        if let Some(state) = changed {
            self.codec.encode_delta(&states.latest, state, &mut delta);
            states.latest.clone_from(state);
        }
        let result = self.hour(hour, changed.map(|_| delta.as_slice()), &mut Feed::States);
        self.hourly = delta;
        result
    }

    fn state_day(&mut self, day: u32, state: Option<&C::State>) -> Result<(), Error> {
        let states = self.states.as_mut().expect("the state path holds its states");
        let mut delta = std::mem::take(&mut self.hourly);
        delta.clear();
        let changed = state.filter(|state| **state != states.coarse);
        if let Some(state) = changed {
            self.codec.encode_delta(&states.coarse, state, &mut delta);
            states.coarse.clone_from(state);
        }
        let result = self.day(day, changed.map(|_| delta.as_slice()), &mut Feed::States);
        self.hourly = delta;
        result
    }

    fn hour(&mut self, hour: i32, delta: Option<&[u8]>, feed: &mut Feed<'_, C>) -> Result<(), Error> {
        if let Some(delta) = delta {
            let payload = self.put(delta)?;
            self.fine.entries.push(Entry { hour, role: READING, base: DAY_BASE, payload });
            self.fine.open_dirty = true;
            self.stats.readings += 1;
        }
        self.fine.next += 1;
        self.dirty = true;
        if hour == self.header.span.day_end(self.fine.day) {
            self.finish_fine_day(feed)?;
        }
        Ok(())
    }

    fn keyframe(&mut self, pass: Pass, feed: &mut Feed<'_, C>, out: &mut Vec<u8>) {
        match feed {
            Feed::States => {
                let states = self.states.as_ref().expect("the state path holds its states");
                self.codec.encode_full(if pass == Pass::Fine { &states.latest } else { &states.coarse }, out);
            }
            Feed::Deltas(state) => self.codec.encode_full(&state(), out),
        }
    }

    fn finish_fine_day(&mut self, feed: &mut Feed<'_, C>) -> Result<(), Error> {
        let day = self.fine.day;
        let day_end = self.header.span.day_end(day);
        let mut bytes = std::mem::take(&mut self.scratch);
        let result = self.close_fine_day(day, day_end, feed, &mut bytes);
        self.scratch = bytes;
        result
    }

    fn close_fine_day(&mut self, day: u32, day_end: i32, feed: &mut Feed<'_, C>, bytes: &mut Vec<u8>) -> Result<(), Error> {
        let changed = !self.fine.entries.is_empty();
        let day_bytes = self.fine.entries.iter().map(|entry| entry.payload.len).fold(0u32, u32::saturating_add);
        let mut keyed = false;
        if changed && self.fine.chain.changed(day_bytes) {
            bytes.clear();
            self.keyframe(Pass::Fine, feed, bytes);
            let payload = self.put(bytes)?;
            self.fine.entries.push(Entry { hour: day_end, role: KEY, base: DAY_BASE, payload });
            self.fine.chain.keyed(payload.len);
            self.stats.keyframes += 1;
            keyed = true;
        }
        let chain = self.fine.chain;
        let record = RecordHeader {
            pass: Pass::Fine,
            partial: false,
            count: self.fine.entries.len(),
            day,
            prev: chain.last_change,
            key: if keyed { day } else { chain.key },
            last_hour: day_end,
        };
        let entries = std::mem::take(&mut self.fine.entries);
        let at = if entries.is_empty() { None } else { Some(self.put_record(&record, &entries)?) };
        self.fine.entries = entries;
        self.fine.entries.clear();
        if changed {
            self.fine.chain.last_change = day;
        }
        if keyed {
            self.fine.chain.key = day;
        }
        self.slot(Pass::Fine, day, DirSlot { record: at, last_change: self.fine.chain.last_change });
        if let Some(states) = &mut self.states {
            states.base.clone_from(&states.latest);
        }
        let fine = &mut self.fine;
        fine.open = None;
        fine.open_dirty = false;
        fine.day += 1;
        Ok(())
    }

    fn day(&mut self, day: u32, delta: Option<&[u8]>, feed: &mut Feed<'_, C>) -> Result<(), Error> {
        let day_end = self.header.span.day_end(day);
        let mut entries = Vec::new();
        let mut keyed = false;
        if let Some(delta) = delta {
            let payload = self.put(delta)?;
            entries.push(Entry { hour: day_end, role: DAY, base: DAY_BASE, payload });
            if self.coarse.chain.changed(payload.len) {
                let mut full = std::mem::take(&mut self.scratch);
                full.clear();
                self.keyframe(Pass::Coarse, feed, &mut full);
                let result = self.put(&full);
                self.scratch = full;
                let payload = result?;
                entries.push(Entry { hour: day_end, role: KEY, base: DAY_BASE, payload });
                self.coarse.chain.keyed(payload.len);
                keyed = true;
            }
        }
        let chain = self.coarse.chain;
        let record = RecordHeader {
            pass: Pass::Coarse,
            partial: false,
            count: entries.len(),
            day,
            prev: chain.last_change,
            key: if keyed { day } else { chain.key },
            last_hour: day_end,
        };
        let at = if entries.is_empty() { None } else { Some(self.put_record(&record, &entries)?) };
        if !entries.is_empty() {
            self.coarse.chain.last_change = day;
        }
        if keyed {
            self.coarse.chain.key = day;
        }
        self.slot(Pass::Coarse, day, DirSlot { record: at, last_change: self.coarse.chain.last_change });
        self.coarse.days += 1;
        self.stats.coarse_days += 1;
        self.dirty = true;
        Ok(())
    }

    fn put(&mut self, bytes: &[u8]) -> Result<Ref, Error> {
        let len = u32::try_from(bytes.len()).map_err(|_| Error::Codec(CodecError("payload exceeds 4 GiB")))?;
        let payload = Ref { offset: self.end, len, crc: crc(&[bytes]) };
        self.pending.extend_from_slice(bytes);
        self.end += bytes.len() as u64;
        self.stats.payload_bytes += bytes.len() as u64;
        if self.pending.len() >= FLUSH_BYTES {
            self.flush()?;
        }
        Ok(payload)
    }

    fn put_record(&mut self, header: &RecordHeader, entries: &[Entry]) -> Result<(u64, u32), Error> {
        let at = self.end;
        let before = self.pending.len();
        encode_record(header, entries, &mut self.pending);
        let len = self.pending.len() - before;
        self.end += len as u64;
        self.stats.record_bytes += len as u64;
        Ok((at, len as u32))
    }

    fn slot(&mut self, pass: Pass, day: u32, slot: DirSlot) {
        self.directory.push((self.header.dir_offset(pass, day), slot.encode(pass, day, self.header.creation)));
    }

    fn flush(&mut self) -> Result<(), Error> {
        if !self.pending.is_empty() {
            sys::write_all_at(&self.file, &self.pending, self.flushed)?;
            self.flushed = self.end;
            self.pending.clear();
        }
        Ok(())
    }

    fn publish(&mut self) -> Result<(), Error> {
        if self.fine.entries.is_empty() {
            self.fine.open = None;
        } else if self.fine.open_dirty {
            let record = RecordHeader {
                pass: Pass::Fine,
                partial: true,
                count: self.fine.entries.len(),
                day: self.fine.day,
                prev: self.fine.chain.last_change,
                key: self.fine.chain.key,
                last_hour: (self.fine.next - 1) as i32,
            };
            let entries = std::mem::take(&mut self.fine.entries);
            let at = self.put_record(&record, &entries);
            self.fine.entries = entries;
            self.fine.open = Some(at?);
            self.fine.open_dirty = false;
        }
        self.flush()?;
        for (offset, bytes) in std::mem::take(&mut self.directory) {
            sys::write_all_at(&self.file, &bytes, offset)?;
        }
        self.file.sync_data()?;
        let commit = Commit {
            seq: self.commit.seq + 1,
            fine_frontier: (self.fine.next - 1) as i32,
            coarse_days: self.coarse.days,
            data_end: self.end,
            open: self.fine.open,
        };
        sys::write_all_at(&self.file, &commit.encode(self.header.creation), commit.slot() as u64)?;
        self.commit = commit;
        self.dirty = false;
        self.stats.commits += 1;
        Ok(())
    }
}

type Loaded<S> = (Header, Commit, Fine, Coarse, States<S>);

fn read_claimed<C: Codec>(file: &File, key: &CacheKey, codec: &mut C) -> Result<Loaded<C::State>, Error> {
    let header = read_header(file)?;
    if header.key != key.canonical() {
        return Err(Error::ForeignKey);
    }
    let mut slots = [0u8; 2 * SLOT_LEN];
    sys::read_exact_at(file, &mut slots, SLOT_OFFSETS[0] as u64)?;
    let newest = match [0, SLOT_LEN].map(|at| Commit::decode(slots[at..at + SLOT_LEN].try_into().expect("a slot is SLOT_LEN bytes"), header.creation)) {
        [Some(even), Some(odd)] if even.seq % 2 == 0 && even.seq.abs_diff(odd.seq) == 1 => {
            if even.seq > odd.seq { even } else { odd }
        }
        _ => return Err(Error::Corrupt("the commit slots are not two consecutive commits in their own slots")),
    };
    if !newest.fits(&header, file.metadata()?.len()) {
        return Err(Error::Corrupt("the newest commit does not fit the file"));
    }
    let (fine, coarse, states) = match load(file, &header, codec, &newest) {
        Err(Error::Codec(_)) => return Err(Error::Corrupt("the newest commit does not load")),
        loaded => loaded?,
    };
    if file.metadata()?.len() > newest.data_end {
        let _ = file.set_len(newest.data_end);
    }
    Ok((header, newest, fine, coarse, states))
}

fn load<C: Codec>(file: &File, header: &Header, codec: &mut C, commit: &Commit) -> Result<(Fine, Coarse, States<C::State>), Error> {
    let view = View { file, image: None, header, commit };
    view.initial()?;
    let span = header.span;
    let frontier = commit.fine_frontier;
    let day = span.day_of(frontier);
    let mut engine = Engine::new();
    let (fine, base, latest) = if span.day_end(day) == frontier {
        engine.end_of(&view, codec, Pass::Fine, i64::from(day))?;
        let state = engine.end_state().ok_or(Error::Corrupt("fine state"))?.clone();
        let fine = Fine {
            next: i64::from(frontier) + 1,
            day: day + 1,
            entries: Vec::new(),
            chain: chain_of(&view, Pass::Fine, day + 1)?,
            open: None,
            open_dirty: false,
        };
        (fine, state.clone(), state)
    } else {
        engine.materialize(&view, codec, Target::Fine(frontier))?;
        let latest = engine.state().ok_or(Error::Corrupt("fine state"))?.clone();
        let base = engine.end_state().ok_or(Error::Corrupt("fine day base"))?.clone();
        let entries: Vec<Entry> = view.fine_record(day)?.map(|record| record.entries().collect()).unwrap_or_default();
        let fine = Fine {
            next: i64::from(frontier) + 1,
            day,
            entries,
            chain: chain_of(&view, Pass::Fine, day)?,
            open: commit.open,
            open_dirty: false,
        };
        (fine, base, latest)
    };
    let coarse_end = match commit.coarse_days.checked_sub(1) {
        Some(last) => {
            engine.end_of(&view, codec, Pass::Coarse, i64::from(last))?;
            engine.end_state().ok_or(Error::Corrupt("coarse state"))?.clone()
        }
        None => codec.decode_full(&view.initial()?)?,
    };
    let coarse = Coarse { days: commit.coarse_days, chain: chain_of(&view, Pass::Coarse, commit.coarse_days)? };
    Ok((fine, coarse, States { base, latest, coarse: coarse_end }))
}

fn chain_of(view: &View<'_>, pass: Pass, days: u32) -> Result<Chain, Error> {
    let mut chain = Chain::new(u64::from(view.header.initial.len));
    let last = view.last_change(pass, i64::from(days) - 1)?;
    if last < 0 {
        return Ok(chain);
    }
    chain.last_change = last as u32;
    let mut at = last as u32;
    loop {
        let record = view.change_record(pass, at)?;
        if let Some(key) = record.find(KEY) {
            chain.key = at;
            chain.key_bytes = u64::from(key.payload.len);
            break;
        }
        chain.since_key += 1;
        chain.since_bytes += record.entries().filter(|entry| entry.is(READING) || entry.is(DAY)).map(|entry| u64::from(entry.payload.len)).sum::<u64>();
        if chain.since_key > 4 * KEYFRAME_EVERY {
            return Err(Error::Corrupt("day chain without a keyframe"));
        }
        if record.header.prev == NONE {
            break;
        }
        at = record.header.prev;
    }
    Ok(chain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Cursor,
        format::{ENTRY, RECORD_HEADER, decode_record},
        testing::{Dir, Raw, key},
    };

    fn record_at(file: &File, header: &Header, pass: Pass, day: u32) -> (u64, Vec<u8>) {
        let mut slot = [0u8; DIR_SLOT];
        sys::read_exact_at(file, &mut slot, header.dir_offset(pass, day)).expect("slot");
        let (offset, len) = DirSlot::decode(&slot, pass, day, header.creation).expect("slot").record.expect("a record");
        let mut bytes = vec![0; len as usize];
        sys::read_exact_at(file, &mut bytes, offset).expect("record");
        (offset, bytes)
    }

    fn write_at(path: &Path, offset: u64, bytes: &[u8]) {
        let file = OpenOptions::new().write(true).open(path).expect("open for write");
        sys::write_all_at(&file, bytes, offset).expect("write");
    }

    fn two_coarse_days(dir: &Dir) -> (std::path::PathBuf, Span) {
        let path = dir.file("t.bptl");
        let span = Span::new(0, 47).expect("span");
        let mut writer = Writer::create(&path, &key(), span, Raw, &vec![0; 4]).expect("create");
        writer.append_day(0, Some(&b"first day state".to_vec())).expect("day 0");
        writer.append_day(1, Some(&b"second day state".to_vec())).expect("day 1");
        writer.close().expect("close");
        (path, span)
    }

    #[test]
    fn an_entry_whose_range_overflows_is_corrupt_without_panicking() {
        let dir = Dir::new("overflow-entry");
        let path = dir.file("t.bptl");
        let span = Span::new(0, 47).expect("span");
        let mut writer = Writer::create(&path, &key(), span, Raw, &vec![0; 4]).expect("create");
        for hour in 1..=24 {
            writer.append_hour(hour, Some(&vec![hour as u8; 8])).expect("append");
        }
        writer.close().expect("close");
        let file = File::open(&path).expect("open");
        let header = read_header(&file).expect("header");
        let (offset, bytes) = record_at(&file, &header, Pass::Fine, 0);
        drop(file);
        let record = decode_record(&bytes).expect("record");
        let mut entries: Vec<Entry> = (0..record.count).map(|index| Entry::decode(&bytes[RECORD_HEADER + index * ENTRY..])).collect();
        entries[0].payload.offset = u64::MAX - 4;
        let mut rewritten = Vec::new();
        encode_record(&record, &entries, &mut rewritten);
        write_at(&path, offset, &rewritten);
        let mut cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        assert!(matches!(cursor.seek(1), Err(Error::Corrupt(_))));
        assert!(matches!(Writer::resume(&path, &key(), Raw), Err(Error::Corrupt(_))));
    }

    #[test]
    fn a_record_longer_than_the_format_allows_is_corrupt_before_it_is_read() {
        let dir = Dir::new("long-record");
        let (path, span) = two_coarse_days(&dir);
        let file = File::open(&path).expect("open");
        let header = read_header(&file).expect("header");
        let (offset, _) = record_at(&file, &header, Pass::Coarse, 0);
        drop(file);
        let absurd = DirSlot { record: Some((offset, 64 << 20)), last_change: 0 };
        write_at(&path, header.dir_offset(Pass::Coarse, 0), &absurd.encode(Pass::Coarse, 0, header.creation));
        drop(Writer::resume(&path, &key(), Raw).expect("resume does not read day 0's record"));
        let mut cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        let result = cursor.seek(23);
        assert!(matches!(result, Err(Error::Corrupt("record longer than the format allows"))), "{result:?}");
        let overflowing = DirSlot { record: Some((u64::MAX - 8, 64)), last_change: 0 };
        write_at(&path, header.dir_offset(Pass::Coarse, 0), &overflowing.encode(Pass::Coarse, 0, header.creation));
        let mut cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        assert!(matches!(cursor.seek(23), Err(Error::Corrupt(_))));
    }

    #[test]
    fn a_creator_whose_temporary_file_is_evicted_starts_again() {
        let dir = Dir::new("temp-race");
        let path = dir.file("t.bptl");
        sys::PAUSE.set(Some(Box::new(|temp: &Path| std::fs::remove_file(temp).expect("evict the temporary file"))));
        let created = Writer::create(&path, &key(), Span::new(0, 47).expect("span"), Raw, &vec![0; 4]).map(|writer| writer.frontier());
        assert!(created.is_ok(), "{created:?}");
        Writer::resume(&path, &key(), Raw).expect("the created file resumes");
    }

}
