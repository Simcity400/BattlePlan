use crate::{
    CacheKey, Codec, Error, Frontier, Span,
    cursor::{Engine, Mode, Target, frontier, latest_commit, read_header, read_slots},
    format::{
        Commit, DAY, DAY_BASE, DIR_SLOT, DirSlot, Entry, Header, KEY, KEYFRAME_EVERY, MAX_ENTRIES, NONE, Pass,
        MAX_KEY_BYTES, READING, RecordHeader, Ref, SLOT_LEN, SLOT_OFFSETS, SUB, SUB_BASE_MIN_BYTES, SUB_BASE_RATIO, crc, decode_record,
        encode_record,
    },
    image::Image,
    sys::{self, Lock},
    view::View,
};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const FLUSH_BYTES: usize = 8 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Clean,
    Rollback,
    Salvage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriterStats {
    pub readings: u64,
    pub sub_bases: u64,
    pub day_deltas: u64,
    pub keyframes: u64,
    pub coarse_days: u64,
    pub shared_payloads: u64,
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

struct Fine<S> {
    next: i64,
    day: u32,
    base: S,
    sub: Option<(u8, S)>,
    latest: S,
    entries: Vec<Entry>,
    chain: Chain,
    open: Option<(u64, u32)>,
    open_dirty: bool,
}

struct Coarse<S> {
    days: u32,
    end: S,
    chain: Chain,
}

#[derive(Clone, Copy, Default)]
struct CoarseRefs {
    day: Option<Ref>,
    key: Option<Ref>,
}

pub struct Writer<C: Codec> {
    file: File,
    codec: C,
    header: Header,
    commit: Commit,
    end: u64,
    flushed: u64,
    pending: Vec<u8>,
    directory: Vec<(u64, [u8; DIR_SLOT])>,
    fine: Fine<C::State>,
    coarse: Coarse<C::State>,
    coarse_refs: Vec<Option<CoarseRefs>>,
    delta: Vec<u8>,
    probe: Vec<u8>,
    stats: WriterStats,
    dirty: bool,
    poisoned: bool,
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
        let temp = temp_name(path)?;
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(&temp)?;
        let result = Self::create_in(file, key, span, codec, initial).and_then(|writer| {
            match fs::hard_link(&temp, path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(Error::Exists),
                Err(error) => return Err(error.into()),
            }
            fs::remove_file(&temp)?;
            sys::sync_directory(path)?;
            Ok(writer)
        });
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn create_in(file: File, key: &CacheKey, span: Span, mut codec: C, initial: &C::State) -> Result<Self, Error> {
        if !sys::try_lock(&file, Lock::Writer, true)? {
            return Err(Error::InUse);
        }
        let mut header = Header::new(span, key.canonical());
        let mut state = Vec::new();
        codec.encode_full(initial, &mut state);
        let len = u32::try_from(state.len()).map_err(|_| Error::Codec(crate::CodecError("state exceeds 4 GiB")))?;
        header.initial = Ref { offset: header.data_start, len, crc: crc(&[&state]) };
        let mut bytes = header.encode();
        bytes.resize(header.data_start as usize, 0);
        bytes.extend_from_slice(&state);
        sys::write_all_at(&file, &bytes, 0)?;
        let end = header.initial.end();
        let commit = Commit { seq: 0, fine_frontier: span.first(), coarse_days: 0, data_end: end, open: None };
        let fine = Fine {
            next: i64::from(span.first()) + 1,
            day: 0,
            base: initial.clone(),
            sub: None,
            latest: initial.clone(),
            entries: Vec::new(),
            chain: Chain::new(u64::from(len)),
            open: None,
            open_dirty: false,
        };
        let coarse = Coarse { days: 0, end: initial.clone(), chain: Chain::new(u64::from(len)) };
        let mut writer = Self::assemble(file, codec, header, commit, fine, coarse);
        if span.first() == span.day_end(0) {
            writer.finish_fine_day()?;
        }
        writer.dirty = true;
        writer.commit()?;
        writer.file.sync_data()?;
        Ok(writer)
    }

    fn assemble(file: File, codec: C, header: Header, commit: Commit, fine: Fine<C::State>, coarse: Coarse<C::State>) -> Self {
        let days = header.span.day_count() as usize;
        Self {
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
            coarse_refs: vec![None; days],
            delta: Vec::new(),
            probe: Vec::new(),
            stats: WriterStats::default(),
            dirty: false,
            poisoned: false,
        }
    }

    pub fn resume(path: &Path, key: &CacheKey, mut codec: C) -> Result<Self, Error> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        if !sys::try_lock(&file, Lock::Writer, true)? {
            return Err(Error::WriterBusy);
        }
        let header = read_header(&file)?;
        if header.key != key.canonical() {
            return Err(Error::ForeignKey);
        }
        let mut image = Image::map(&file)?;
        let newest = read_slots(&file)?.into_iter().max_by_key(|commit| commit.seq);
        let loaded = match latest_commit(&file, &mut image, &header, None)? {
            Some(commit) => match load(&file, &image, &header, &mut codec, commit) {
                Ok(loaded) => Some(loaded),
                Err(Error::Corrupt(_) | Error::Codec(_)) => None,
                Err(error) => return Err(error),
            },
            None => None,
        };
        let (recovery, (commit, fine, coarse)) = match loaded {
            Some(loaded) if Some(loaded.0) == newest => (Recovery::Clean, loaded),
            Some(loaded) => (Recovery::Rollback, loaded),
            None => {
                let commit = salvage(&file, &image, &header)?;
                (Recovery::Salvage, load(&file, &image, &header, &mut codec, commit)?)
            }
        };
        drop(image);
        let exclusive = match recovery {
            Recovery::Clean => None,
            Recovery::Rollback | Recovery::Salvage => Some(OpenOptions::new().read(true).write(true).open(path)?),
        };
        if let Some(guard) = &exclusive
            && !sys::try_lock(guard, Lock::Presence, true)?
        {
            return Err(Error::ReadersPresent);
        }
        let mut writer = Self::assemble(file, codec, header, commit, fine, coarse);
        if recovery == Recovery::Clean {
            if writer.file.metadata()?.len() > commit.data_end {
                let _ = writer.file.set_len(commit.data_end);
            }
            return Ok(writer);
        }
        writer.roll_back(recovery == Recovery::Salvage)?;
        drop(exclusive);
        Ok(writer)
    }

    fn roll_back(&mut self, publish: bool) -> Result<(), Error> {
        if self.file.metadata()?.len() > self.commit.data_end {
            self.file.set_len(self.commit.data_end)?;
        }
        if publish {
            self.dirty = true;
            self.commit()?;
        } else {
            self.file.sync_data()?;
        }
        let other = SLOT_OFFSETS[usize::from(self.commit.slot() == SLOT_OFFSETS[0])];
        sys::write_all_at(&self.file, &[0; SLOT_LEN], other as u64)?;
        self.file.sync_data()?;
        Ok(())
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
        self.usable()?;
        let next = self.next_hour().ok_or(Error::Complete)?;
        if hour != next {
            return Err(Error::Order { expected: i64::from(next), got: i64::from(hour) });
        }
        let result = self.hour(hour, state);
        self.poison(result)
    }

    pub fn append_day(&mut self, day: u32, state: Option<&C::State>) -> Result<(), Error> {
        self.usable()?;
        let next = self.next_day().ok_or(Error::Complete)?;
        if day != next {
            return Err(Error::Order { expected: i64::from(next), got: i64::from(day) });
        }
        let result = self.day(day, state);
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

    fn hour(&mut self, hour: i32, state: Option<&C::State>) -> Result<(), Error> {
        if let Some(state) = state
            && *state != self.fine.latest
        {
            self.reading(hour, state)?;
        }
        self.fine.next += 1;
        self.dirty = true;
        if hour == self.header.span.day_end(self.fine.day) {
            self.finish_fine_day()?;
        }
        Ok(())
    }

    fn reading(&mut self, hour: i32, state: &C::State) -> Result<(), Error> {
        let fine = &mut self.fine;
        let mut delta = std::mem::take(&mut self.delta);
        delta.clear();
        let mut base = DAY_BASE;
        match &fine.sub {
            Some((index, sub)) => {
                base = *index;
                self.codec.encode_delta(sub, state, &mut delta);
            }
            None => self.codec.encode_delta(&fine.base, state, &mut delta),
        }
        let mut role = READING;
        if delta.len() > SUB_BASE_MIN_BYTES && fine.entries.len() + 3 < MAX_ENTRIES {
            self.probe.clear();
            self.codec.encode_delta(&fine.latest, state, &mut self.probe);
            if delta.len() > SUB_BASE_RATIO * self.probe.len().max(1) {
                if base != DAY_BASE {
                    delta.clear();
                    self.codec.encode_delta(&fine.base, state, &mut delta);
                }
                base = DAY_BASE;
                role |= SUB;
            }
        }
        let day = self.fine.day;
        let payload = match base {
            DAY_BASE => self.shared(day, DAY, &delta)?,
            _ => None,
        };
        let payload = match payload {
            Some(payload) => payload,
            None => self.put(&delta)?,
        };
        self.delta = delta;
        let fine = &mut self.fine;
        if role & SUB != 0 {
            let index = fine.entries.len() as u8;
            match &mut fine.sub {
                Some((at, sub)) => {
                    *at = index;
                    sub.clone_from(state);
                }
                None => fine.sub = Some((index, state.clone())),
            }
            self.stats.sub_bases += 1;
        }
        fine.entries.push(Entry { hour, role, base, payload });
        fine.latest.clone_from(state);
        fine.open_dirty = true;
        self.stats.readings += 1;
        Ok(())
    }

    fn finish_fine_day(&mut self) -> Result<(), Error> {
        let day = self.fine.day;
        let day_end = self.header.span.day_end(day);
        let changed = self.fine.latest != self.fine.base;
        let mut keyed = false;
        if changed {
            let last = self.fine.entries.iter().rposition(|entry| entry.is(READING));
            let day_bytes = match last {
                Some(index) if self.fine.entries[index].base == DAY_BASE => {
                    self.fine.entries[index].role |= DAY;
                    self.fine.entries[index].payload.len
                }
                _ => {
                    let mut delta = std::mem::take(&mut self.delta);
                    delta.clear();
                    self.codec.encode_delta(&self.fine.base, &self.fine.latest, &mut delta);
                    let payload = self.payload(day, DAY, &delta)?;
                    self.delta = delta;
                    self.fine.entries.push(Entry { hour: day_end, role: DAY, base: DAY_BASE, payload });
                    self.stats.day_deltas += 1;
                    payload.len
                }
            };
            if self.fine.chain.changed(day_bytes) {
                let mut full = std::mem::take(&mut self.delta);
                full.clear();
                self.codec.encode_full(&self.fine.latest, &mut full);
                let payload = self.payload(day, KEY, &full)?;
                self.delta = full;
                self.fine.entries.push(Entry { hour: day_end, role: KEY, base: DAY_BASE, payload });
                self.fine.chain.keyed(payload.len);
                self.stats.keyframes += 1;
                keyed = true;
            }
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
        let fine = &mut self.fine;
        fine.base.clone_from(&fine.latest);
        fine.sub = None;
        fine.open = None;
        fine.open_dirty = false;
        fine.day += 1;
        Ok(())
    }

    fn day(&mut self, day: u32, state: Option<&C::State>) -> Result<(), Error> {
        let day_end = self.header.span.day_end(day);
        let mut entries = Vec::new();
        let mut keyed = false;
        let mut refs = CoarseRefs::default();
        if let Some(state) = state
            && *state != self.coarse.end
        {
            let mut delta = std::mem::take(&mut self.delta);
            delta.clear();
            self.codec.encode_delta(&self.coarse.end, state, &mut delta);
            let payload = self.put(&delta)?;
            entries.push(Entry { hour: day_end, role: DAY, base: DAY_BASE, payload });
            refs.day = Some(payload);
            if self.coarse.chain.changed(payload.len) {
                delta.clear();
                self.codec.encode_full(state, &mut delta);
                let payload = self.put(&delta)?;
                entries.push(Entry { hour: day_end, role: KEY, base: DAY_BASE, payload });
                refs.key = Some(payload);
                self.coarse.chain.keyed(payload.len);
                keyed = true;
            }
            self.delta = delta;
            self.coarse.end.clone_from(state);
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
        self.coarse_refs[day as usize] = Some(refs);
        self.coarse.days += 1;
        self.stats.coarse_days += 1;
        self.dirty = true;
        Ok(())
    }

    fn payload(&mut self, day: u32, role: u8, bytes: &[u8]) -> Result<Ref, Error> {
        match self.shared(day, role, bytes)? {
            Some(payload) => Ok(payload),
            None => self.put(bytes),
        }
    }

    fn shared(&mut self, day: u32, role: u8, bytes: &[u8]) -> Result<Option<Ref>, Error> {
        if day >= self.coarse.days {
            return Ok(None);
        }
        let refs = self.coarse_refs(day)?;
        let Some(found) = (if role == KEY { refs.key } else { refs.day }) else {
            return Ok(None);
        };
        if found.len as usize != bytes.len() || found.crc != crc(&[bytes]) {
            return Ok(None);
        }
        let mut stored = vec![0; bytes.len()];
        self.read_at(found.offset, &mut stored)?;
        if stored != bytes {
            return Ok(None);
        }
        self.stats.shared_payloads += 1;
        Ok(Some(found))
    }

    fn coarse_refs(&mut self, day: u32) -> Result<CoarseRefs, Error> {
        if let Some(refs) = self.coarse_refs[day as usize] {
            return Ok(refs);
        }
        let mut slot = [0u8; DIR_SLOT];
        sys::read_exact_at(&self.file, &mut slot, self.header.dir_offset(Pass::Coarse, day))?;
        let slot = DirSlot::decode(&slot).ok_or(Error::Corrupt("coarse directory slot"))?;
        let mut refs = CoarseRefs::default();
        if let Some((offset, len)) = slot.record {
            let mut bytes = vec![0; len as usize];
            self.read_at(offset, &mut bytes)?;
            let (header, entries) = decode_record(&bytes)?;
            if header.pass != Pass::Coarse || header.day != day {
                return Err(Error::Corrupt("coarse record does not belong here"));
            }
            for index in 0..header.count {
                let entry = Entry::decode(&entries[index * crate::format::ENTRY..]);
                if entry.is(DAY) {
                    refs.day = Some(entry.payload);
                }
                if entry.is(KEY) {
                    refs.key = Some(entry.payload);
                }
            }
        }
        self.coarse_refs[day as usize] = Some(refs);
        Ok(refs)
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<(), Error> {
        let end = offset + buffer.len() as u64;
        if end > self.end {
            return Err(Error::Corrupt("read past the written data"));
        }
        let split = self.flushed.clamp(offset, end);
        let (on_disk, in_memory) = buffer.split_at_mut((split - offset) as usize);
        if !on_disk.is_empty() {
            sys::read_exact_at(&self.file, on_disk, offset)?;
        }
        if !in_memory.is_empty() {
            let from = (split - self.flushed) as usize;
            in_memory.copy_from_slice(&self.pending[from..from + in_memory.len()]);
        }
        Ok(())
    }

    fn put(&mut self, bytes: &[u8]) -> Result<Ref, Error> {
        let len = u32::try_from(bytes.len()).map_err(|_| Error::Codec(crate::CodecError("payload exceeds 4 GiB")))?;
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
        self.directory.push((self.header.dir_offset(pass, day), slot.encode()));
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
        sys::write_all_at(&self.file, &commit.encode(), commit.slot() as u64)?;
        self.commit = commit;
        self.dirty = false;
        self.stats.commits += 1;
        Ok(())
    }
}

type Loaded<S> = (Commit, Fine<S>, Coarse<S>);

fn load<C: Codec>(file: &File, image: &Image, header: &Header, codec: &mut C, commit: Commit) -> Result<Loaded<C::State>, Error> {
    let view = View { file, image, header, commit: &commit, mode: Mode::Following };
    view.initial()?;
    let span = header.span;
    let frontier = commit.fine_frontier;
    let day = span.day_of(frontier);
    let mut engine = Engine::new();
    let fine = if span.day_end(day) == frontier {
        engine.end_of(&view, codec, Pass::Fine, i64::from(day))?;
        let state = engine.end_state().ok_or(Error::Corrupt("fine state"))?.clone();
        Fine {
            next: i64::from(frontier) + 1,
            day: day + 1,
            base: state.clone(),
            sub: None,
            latest: state,
            entries: Vec::new(),
            chain: chain_of(&view, Pass::Fine, day + 1)?,
            open: None,
            open_dirty: false,
        }
    } else {
        engine.materialize(&view, codec, Target::Fine(frontier))?;
        let latest = engine.state().ok_or(Error::Corrupt("fine state"))?.clone();
        let base = engine.end_state().ok_or(Error::Corrupt("fine day base"))?.clone();
        let entries: Vec<Entry> = view.fine_record(day)?.map(|record| record.entries().collect()).unwrap_or_default();
        let last = entries.iter().rposition(|entry| entry.is(READING));
        let sub = match entries.iter().rposition(|entry| entry.is(SUB)) {
            None => None,
            Some(index) if Some(index) == last => Some((index as u8, latest.clone())),
            Some(index) => {
                let uses = last.is_some_and(|last| usize::from(entries[last].base) == index);
                let state = engine.sub_state().filter(|_| uses).ok_or(Error::Corrupt("sub-base is not in use"))?;
                Some((index as u8, state.clone()))
            }
        };
        Fine {
            next: i64::from(frontier) + 1,
            day,
            base,
            sub,
            latest,
            entries,
            chain: chain_of(&view, Pass::Fine, day)?,
            open: commit.open,
            open_dirty: false,
        }
    };
    let end = match commit.coarse_days.checked_sub(1) {
        Some(last) => {
            engine.end_of(&view, codec, Pass::Coarse, i64::from(last))?;
            engine.end_state().ok_or(Error::Corrupt("coarse state"))?.clone()
        }
        None => codec.decode_full(&view.initial()?)?,
    };
    let coarse = Coarse { days: commit.coarse_days, end, chain: chain_of(&view, Pass::Coarse, commit.coarse_days)? };
    Ok((commit, fine, coarse))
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
        chain.since_bytes += u64::from(record.find(DAY).map_or(0, |day| day.payload.len));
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

fn salvage(file: &File, image: &Image, header: &Header) -> Result<Commit, Error> {
    let len = image.len();
    let span = header.span;
    let initial_end = header.initial.end();
    if len < initial_end {
        return Err(Error::Corrupt("initial state is truncated"));
    }
    let newest = read_slots(file)?
        .into_iter()
        .filter(|commit| span.contains(commit.fine_frontier) && commit.coarse_days <= span.day_count())
        .max_by_key(|commit| commit.seq);
    let probe = Commit {
        seq: newest.map_or(0, |commit| commit.seq),
        fine_frontier: newest.map_or(span.first(), |commit| commit.fine_frontier),
        coarse_days: newest.map_or(0, |commit| commit.coarse_days),
        data_end: len,
        open: None,
    };
    let view = View { file, image, header, commit: &probe, mode: Mode::Following };
    view.initial()?;
    let fine_days = intact_days(&view, Pass::Fine, span.complete_days(probe.fine_frontier));
    let coarse_days = intact_days(&view, Pass::Coarse, probe.coarse_days);
    if fine_days == 0 && span.day_end(0) == span.first() {
        return Err(Error::Corrupt("first day is lost"));
    }
    let fine_frontier = fine_days.checked_sub(1).map_or(span.first(), |day| span.day_end(day));
    Ok(Commit { seq: probe.seq, fine_frontier, coarse_days, data_end: len, open: None })
}

fn intact_days(view: &View<'_>, pass: Pass, days: u32) -> u32 {
    let mut last_change = NONE;
    for day in 0..days {
        let intact = (|| -> Result<bool, Error> {
            let slot = view.dir_slot(pass, day)?;
            let record = view.day_record(pass, day)?;
            let changes = record.as_ref().is_some_and(|record| record.find(DAY).is_some());
            if let Some(record) = &record {
                if record.header.prev != last_change {
                    return Ok(false);
                }
                for entry in record.entries() {
                    view.payload(entry.payload)?;
                }
            }
            let expected = if changes { day } else { last_change };
            Ok(slot.last_change == expected)
        })();
        match intact {
            Ok(true) => {
                if view.dir_slot(pass, day).is_ok_and(|slot| slot.last_change == day) {
                    last_change = day;
                }
            }
            _ => return day,
        }
    }
    days
}
