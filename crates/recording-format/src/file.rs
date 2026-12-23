use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::cell::{Cell, ColumnKind};
use crate::directory::{
    AmendEntry, DirectoryPage, EpochEntry, FactRef, LogBlockEntry, Revision, Root, RunDir, RunRef, TableDir, YearPage, decode_run_list,
};
use crate::envelope::{Extent, FOOTER_BYTES, ReadExtent, SectionKind, open_section, read_footer, recover_root, verified_root};
use crate::epoch::{ChunkRange, Epoch, EpochBuild, EpochCursor, EpochSink, decode_parts_streaming};
use crate::header::{HEADER_BYTES, check};
use crate::ids::{Hour, Ordinal, RunId, year_of};
use crate::keys::KeyMap;
use crate::lexicon::Lexicon;
use crate::log::{Amendments, LogRows};
use crate::read_at::ReadAt;
use crate::refused::Refused;

pub type FactLoader = Arc<dyn Fn() -> std::io::Result<Vec<u8>> + Send + Sync>;

const BUNDLE_CACHE_ENTRIES: usize = 2048;
const BUNDLE_CACHE_BYTES: usize = 128 << 20;

struct BundleFlight {
    done: Mutex<Option<Option<Arc<Vec<u8>>>>>,
    wake: Condvar,
}

#[derive(Default)]
struct BundleCache {
    entries: HashMap<Extent, (Arc<Vec<u8>>, AtomicU64)>,
    bytes: usize,
    tick: AtomicU64,
    in_flight: HashMap<Extent, Arc<BundleFlight>>,
}

impl BundleCache {
    fn get_ro(&self, extent: Extent) -> Option<Arc<Vec<u8>>> {
        let (raw, stamp) = self.entries.get(&extent)?;
        let now = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
        stamp.store(now, Ordering::Relaxed);
        Some(Arc::clone(raw))
    }

    fn insert(&mut self, extent: Extent, raw: Arc<Vec<u8>>) {
        let size = raw.len();
        if size > BUNDLE_CACHE_BYTES {
            return;
        }
        if let Some((old, _)) = self.entries.remove(&extent) {
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        while self.entries.len() >= BUNDLE_CACHE_ENTRIES || self.bytes.saturating_add(size) > BUNDLE_CACHE_BYTES {
            let Some(&victim) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, stamp))| stamp.load(Ordering::Relaxed))
                .map(|(ext, _)| ext)
            else {
                break;
            };
            if let Some((evicted, _)) = self.entries.remove(&victim) {
                self.bytes = self.bytes.saturating_sub(evicted.len());
            }
        }
        let now = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
        self.bytes = self.bytes.saturating_add(size);
        self.entries.insert(extent, (raw, AtomicU64::new(now)));
    }
}

struct FlightGuard<'a> {
    cache: &'a RwLock<BundleCache>,
    extent: Extent,
    flight: Arc<BundleFlight>,
    finished: bool,
}

impl Drop for FlightGuard<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.cache.write().unwrap_or_else(PoisonError::into_inner).in_flight.remove(&self.extent);
        *self.flight.done.lock().unwrap_or_else(PoisonError::into_inner) = Some(None);
        self.flight.wake.notify_all();
    }
}

pub struct RecordingFile {
    read: Arc<dyn ReadAt + Send + Sync>,
    format: u32,
    revision: Revision,
    damaged_roots: usize,
    root: Root,
    runs: Vec<RunRef>,
    superseded: AtomicBool,
    bundles: RwLock<BundleCache>,
    verified: [RwLock<HashSet<(u64, u32)>>; 16],
}

impl RecordingFile {
    pub fn open(read: Arc<dyn ReadAt + Send + Sync>) -> Result<RecordingFile, Refused> {
        let length = read.len()?;
        let mut header = vec![0; (length as usize).min(HEADER_BYTES)];
        read.read_at(0, &mut header)?;
        if header.len() < HEADER_BYTES && crate::header::header().starts_with(&header) {
            return Err(Refused::NoRevision);
        }
        let format = check(&header)?;
        let (footer, root, damaged_roots) = recover_root(&*read)?;
        let root = Root::decode(&root)?;
        let mut file = RecordingFile {
            read,
            format,
            revision: Revision { number: root.revision, length: footer.end, root: footer.digest },
            damaged_roots,
            root,
            runs: Vec::new(),
            superseded: AtomicBool::new(false),
            bundles: RwLock::new(BundleCache::default()),
            verified: std::array::from_fn(|_| RwLock::new(HashSet::new())),
        };
        let mut runs = match file.root.finished {
            Some(extent) => decode_run_list(&file.section(&extent)?)?,
            None => Vec::new(),
        };
        runs.extend(file.root.open.iter().copied());
        runs.sort_by_key(|run| run.run);
        file.runs = runs;
        Ok(file)
    }

    pub(crate) fn for_open_read(read: Arc<dyn ReadAt + Send + Sync>, length: u64) -> RecordingFile {
        RecordingFile {
            read,
            format: crate::header::FORMAT,
            revision: Revision { number: 0, length, root: [0; 16] },
            damaged_roots: 0,
            root: Root {
                revision: 0,
                facts: Vec::new(),
                forms: Vec::new(),
                named: Vec::new(),
                finished: None,
                open: Vec::new(),
            },
            runs: Vec::new(),
            superseded: AtomicBool::new(false),
            bundles: RwLock::new(BundleCache::default()),
            verified: std::array::from_fn(|_| RwLock::new(HashSet::new())),
        }
    }

    pub fn format(&self) -> u32 {
        self.format
    }

    pub fn read_at(&self) -> Arc<dyn ReadAt + Send + Sync> {
        Arc::clone(&self.read)
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn damaged_roots(&self) -> usize {
        self.damaged_roots
    }

    pub fn root(&self) -> &Root {
        &self.root
    }

    pub fn runs(&self) -> &[RunRef] {
        &self.runs
    }

    pub fn reader(&self) -> &Arc<dyn ReadAt + Send + Sync> {
        &self.read
    }

    pub fn section(&self, extent: &Extent) -> Result<Vec<u8>, Refused> {
        let immutable = self.root.open.is_empty() && self.revision.number != 0;
        let key = (extent.offset, extent.stored);
        let shard = &self.verified[((extent.offset >> 6) as usize) & 15];
        let skip = immutable && shard.read().unwrap_or_else(PoisonError::into_inner).contains(&key);
        let out = self.held(extent.read_from_checked(&*self.read, self.revision.length, skip))?;
        if immutable && !skip {
            shard.write().unwrap_or_else(PoisonError::into_inner).insert(key);
        }
        Ok(out)
    }

    pub(crate) fn read_extent_into(&self, extent: &Extent, raw: &mut Vec<u8>) -> Result<(), Refused> {
        let immutable = self.root.open.is_empty() && self.revision.number != 0;
        let key = (extent.offset, extent.stored);
        let shard = &self.verified[((extent.offset >> 6) as usize) & 15];
        let skip = immutable && shard.read().unwrap_or_else(PoisonError::into_inner).contains(&key);
        self.held(extent.read_into_checked(&*self.read, self.revision.length, skip, raw))?;
        if immutable && !skip {
            shard.write().unwrap_or_else(PoisonError::into_inner).insert(key);
        }
        Ok(())
    }

    fn held<T>(&self, read: Result<T, Refused>) -> Result<T, Refused> {
        match read {
            Err(Refused::Damaged { .. } | Refused::Io { .. }) if self.revision.number != 0 && !self.still_holds() => {
                self.superseded.store(true, Ordering::Release);
                Err(Refused::Superseded { revision: self.revision.number })
            }
            read => read,
        }
    }

    pub fn clear_bundle_cache(&self) {
        let mut cache = self.bundles.write().unwrap_or_else(PoisonError::into_inner);
        cache.entries.clear();
        cache.entries.shrink_to_fit();
        cache.bytes = 0;
    }

    pub fn superseded(&self) -> bool {
        self.superseded.load(Ordering::Acquire)
    }

    pub fn still_holds(&self) -> bool {
        let end = self.revision.length;
        let Some(start) = end.checked_sub(FOOTER_BYTES as u64) else { return false };
        let mut bytes = [0u8; FOOTER_BYTES];
        if self.read.read_at(start, &mut bytes).is_err() {
            return false;
        }
        let Some(footer) = read_footer(&bytes, end) else { return false };
        footer.digest == self.revision.root && matches!(verified_root(&*self.read, &footer), Ok(Some(_)))
    }

    pub fn facts(&self) -> &[FactRef] {
        &self.root.facts
    }

    pub fn fact(&self, name: &str) -> Result<Option<(u32, Vec<u8>)>, Refused> {
        let Some(fact) = self.root.facts.iter().find(|fact| fact.name == name) else { return Ok(None) };
        let raw = self.section(&fact.extent)?;
        let body = open_section(SectionKind::Facts, &raw)?.raw(raw.len() - 1)?.to_vec();
        Ok(Some((fact.format, body)))
    }

    pub fn fact_extent(&self, name: &str) -> Result<Option<(u32, Arc<dyn ReadAt + Send + Sync>, u64, u64)>, Refused> {
        let Some(fact) = self.root.facts.iter().find(|fact| fact.name == name) else { return Ok(None) };
        if fact.extent.codec != crate::codec::Codec::Packed || fact.extent.stored < 1 || fact.extent.stored != fact.extent.raw {
            return Ok(None);
        }
        if fact.extent.end() > self.revision.length {
            return Err(Refused::damaged("a fact pack", "extent lies past the revision opened"));
        }
        let mut tag = [0u8; 1];
        self.held(self.read.read_at(fact.extent.offset, &mut tag).map_err(Refused::from))?;
        let _ = open_section(SectionKind::Facts, &tag)?;
        Ok(Some((fact.format, Arc::clone(&self.read), fact.extent.offset + 1, u64::from(fact.extent.stored - 1))))
    }

    pub fn fact_loader(&self, name: &str) -> Result<Option<(u32, u64, FactLoader)>, Refused> {
        let Some(fact) = self.root.facts.iter().find(|fact| fact.name == name) else { return Ok(None) };
        if fact.extent.raw < 1 {
            return Err(Refused::damaged("a fact pack", "section is empty"));
        }
        if fact.extent.end() > self.revision.length {
            return Err(Refused::damaged("a fact pack", "extent lies past the revision opened"));
        }
        let extent = fact.extent;
        let read = Arc::clone(&self.read);
        let limit = self.revision.length;
        let length = u64::from(extent.raw - 1);
        let load: Arc<dyn Fn() -> std::io::Result<Vec<u8>> + Send + Sync> = Arc::new(move || {
            let raw = extent.read_from(&*read, limit).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
            open_section(SectionKind::Facts, &raw)
                .and_then(|mut section| section.raw(raw.len() - 1).map(|slice| slice.to_vec()))
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))
        });
        Ok(Some((fact.format, length, load)))
    }

    pub fn named(&self, name: &str) -> Result<Option<Vec<u8>>, Refused> {
        let Some((_, extent)) = self.root.named.iter().find(|(held, _)| held == name) else { return Ok(None) };
        let raw = self.section(extent)?;
        Ok(Some(open_section(SectionKind::Named, &raw)?.raw(raw.len() - 1)?.to_vec()))
    }

    pub fn run_dir(&self, run: RunId) -> Result<RunDir, Refused> {
        let held = self.runs.iter().find(|held| held.run == run).ok_or_else(|| Refused::damaged("the root", format!("does not name run {}", run.0)))?;
        let directory = held.directory.ok_or_else(|| Refused::damaged("the root", format!("names run {} without its directory", run.0)))?;
        let mut dir = RunDir::decode(&self.section(&directory)?)?;
        let mut pages = Vec::new();
        let mut next = held.page;
        while let Some(extent) = next {
            let page = DirectoryPage::decode(&self.section(&extent)?)?;
            next = page.previous;
            pages.push(page);
        }
        for page in pages.iter().rev() {
            dir.apply(page)?;
        }
        if dir.run != run {
            return Err(Refused::damaged("a run directory", format!("names run {} where run {} was asked", dir.run.0, run.0)));
        }
        Ok(dir)
    }

    pub fn year_page(&self, extent: &Extent) -> Result<YearPage, Refused> {
        YearPage::decode(&self.section(extent)?)
    }

    pub fn epoch_entry(&self, dir: &RunDir, table: usize, column: usize, hour: Hour) -> Result<Option<EpochEntry>, Refused> {
        if hour < dir.start.first || hour > dir.through {
            return Ok(None);
        }
        let held = dir.tables.get(table).and_then(|table| table.columns.get(column)).ok_or_else(|| Refused::damaged("a run directory", "has no such column"))?;
        let after = held.recent.partition_point(|entry| entry.first <= hour);
        if let Some(entry) = after.checked_sub(1).map(|at| &held.recent[at])
            && hour <= entry.last
        {
            return Ok(Some(entry.clone()));
        }
        let year = year_of(dir.start.first, hour);
        let top = (year as usize).min(held.years.len().saturating_sub(1));
        if !held.years.is_empty() {
            for y in (0..=top).rev() {
                if let Some(extent) = held.years[y] {
                    let page = self.year_page(&extent)?;
                    if let Some(entry) = page.holding(hour) {
                        return Ok(Some(entry.clone()));
                    }
                    if page.epochs.last().is_some_and(|e| e.last < hour) {
                        break;
                    }
                }
            }
        }
        Ok(None)
    }

    pub fn epoch(&self, entry: &EpochEntry, chunks: ChunkRange) -> Result<Epoch, Refused> {
        let mut build = EpochBuild::default();
        self.epoch_into(entry, chunks, &mut build)?;
        Ok(build.finish())
    }

    pub(crate) fn parts_into(&self, entry: &EpochEntry, raws: &mut Vec<Vec<u8>>) -> Result<(), Refused> {
        Self::check_parts(entry)?;
        raws.resize_with(entry.parts.len(), Vec::new);
        for (at, raw) in raws.iter_mut().enumerate() {
            self.read_part_into(entry, at, raw)?;
        }
        Ok(())
    }

    pub fn cursor<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, sink: &mut S) -> Result<EpochCursor<Vec<u8>>, Refused> {
        let mut cursor = EpochCursor::default();
        self.reopen(entry, &mut cursor, sink)?;
        Ok(cursor)
    }

    pub fn reopen<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, cursor: &mut EpochCursor<Vec<u8>>, sink: &mut S) -> Result<(), Refused> {
        self.parts_into(entry, cursor.parts_mut())?;
        cursor.reopen(sink)?;
        let last_part = entry.parts.last().map_or(entry.first, |part| part.through);
        let fits = cursor.first() == entry.first && cursor.last() == last_part && last_part <= entry.last && cursor.keys() == entry.keys as usize && cursor.changes() == entry.changes as usize;
        if !fits {
            return Err(differs(entry));
        }
        Ok(())
    }

    fn read_bundle(&self, extent: &Extent) -> Result<Arc<Vec<u8>>, Refused> {
        let key = *extent;
        {
            let cache = self.bundles.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(hit) = cache.get_ro(key) {
                return Ok(hit);
            }
        }
        loop {
            let wait_on = {
                let mut cache = self.bundles.write().unwrap_or_else(PoisonError::into_inner);
                if let Some(hit) = cache.get_ro(key) {
                    return Ok(hit);
                }
                if let Some(existing) = cache.in_flight.get(&key) {
                    Some(Arc::clone(existing))
                } else {
                    let flight = Arc::new(BundleFlight { done: Mutex::new(None), wake: Condvar::new() });
                    cache.in_flight.insert(key, Arc::clone(&flight));
                    drop(cache);
                    let mut guard = FlightGuard { cache: &self.bundles, extent: key, flight: Arc::clone(&flight), finished: false };
                    let mut raw = Vec::new();
                    self.read_extent_into(extent, &mut raw)?;
                    let arc = Arc::new(raw);
                    {
                        let mut cache = self.bundles.write().unwrap_or_else(PoisonError::into_inner);
                        cache.in_flight.remove(&key);
                        cache.insert(key, Arc::clone(&arc));
                    }
                    *flight.done.lock().unwrap_or_else(PoisonError::into_inner) = Some(Some(Arc::clone(&arc)));
                    flight.wake.notify_all();
                    guard.finished = true;
                    return Ok(arc);
                }
            };
            if let Some(flight) = wait_on {
                let mut done = flight.done.lock().unwrap_or_else(PoisonError::into_inner);
                while done.is_none() {
                    done = flight.wake.wait(done).unwrap_or_else(PoisonError::into_inner);
                }
                if let Some(Some(arc)) = done.as_ref() {
                    return Ok(Arc::clone(arc));
                }
            }
        }
    }

    pub(crate) fn read_part_extent_into(&self, extent: &Extent, slot: Option<u16>, raw: &mut Vec<u8>) -> Result<(), Refused> {
        match slot {
            None => self.read_extent_into(extent, raw)?,
            Some(slot) => {
                let bundle = self.read_bundle(extent)?;
                crate::bundle::extract_slot(&bundle, slot, raw)?;
            }
        }
        if raw.capacity() > raw.len().max(4096).saturating_mul(4) {
            raw.shrink_to_fit();
        }
        Ok(())
    }

    fn read_part_into(&self, entry: &EpochEntry, index: usize, raw: &mut Vec<u8>) -> Result<(), Refused> {
        let part = entry.parts.get(index).ok_or_else(|| differs(entry))?;
        self.read_part_extent_into(&part.extent, part.slot, raw)
    }

    fn check_parts(entry: &EpochEntry) -> Result<Hour, Refused> {
        let mut after = entry.first;
        let mut total_changes = 0u64;
        for (at, part) in entry.parts.iter().enumerate() {
            if part.after != after || part.through < after || (at > 0 && part.changes == 0) {
                return Err(differs(entry));
            }
            total_changes = total_changes.saturating_add(u64::from(part.changes));
            after = part.through;
        }
        if after > entry.last || total_changes != u64::from(entry.changes) {
            return Err(differs(entry));
        }
        Ok(after)
    }

    pub fn reopen_streaming<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, cursor: &mut EpochCursor<Vec<u8>>, sink: &mut S) -> Result<(), Refused> {
        Self::check_parts(entry)?;
        cursor.reopen_streaming(entry.parts.len(), |at, raw| self.read_part_into(entry, at, raw), sink)?;
        let (p0_after, p0_through, p0_count) = cursor.current_part_bounds();
        let part0 = &entry.parts[0];
        let fits = cursor.first() == entry.first
            && cursor.keys() == entry.keys as usize
            && p0_after == part0.after
            && p0_through == part0.through
            && p0_count == part0.changes as usize;
        if !fits {
            return Err(differs(entry));
        }
        Ok(())
    }

    pub fn restart_streaming<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, cursor: &mut EpochCursor<Vec<u8>>, sink: &mut S) -> Result<(), Refused> {
        cursor.restart_streaming(|at, raw| self.read_part_into(entry, at, raw), sink)
    }

    pub fn advance_streaming<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, cursor: &mut EpochCursor<Vec<u8>>, upto: Hour, sink: &mut S) -> Result<(), Refused> {
        cursor.advance_streaming(
            upto,
            |at, raw| self.read_part_into(entry, at, raw),
            |at, after, through, count| {
                let part = entry.parts.get(at).ok_or_else(|| differs(entry))?;
                if after == part.after && through == part.through && count == part.changes as usize {
                    Ok(())
                } else {
                    Err(differs(entry))
                }
            },
            sink,
        )
    }

    pub fn seek_epoch_into<S: EpochSink + Send + Sync>(&self, entry: &EpochEntry, chunks: ChunkRange, upto: Hour, sink: &mut S) -> Result<(), Refused> {
        let _last_part = Self::check_parts(entry)?;
        let part0 = entry.parts.first().ok_or_else(|| differs(entry))?;
        let filter = (chunks != crate::epoch::ALL_CHUNKS).then_some(chunks);
        let (kind, first, through, keys, count, mut prior) = match part0.slot {
            Some(slot) => {
                let bundle = self.read_bundle(&part0.extent)?;
                crate::bundle::seek_slot_part0(&bundle, slot, filter.as_ref(), upto, sink)?
            }
            None if (4_096..=(4 << 20)).contains(&(part0.extent.raw as usize)) => {
                let raw = self.read_bundle(&part0.extent)?;
                crate::epoch::seek_epoch_part0(&raw, filter.as_ref(), upto, sink)?
            }
            None => {
                let mut raw = Vec::new();
                self.read_extent_into(&part0.extent, &mut raw)?;
                crate::epoch::seek_epoch_part0(&raw, filter.as_ref(), upto, sink)?
            }
        };
        if first != entry.first || keys != entry.keys as usize || through != part0.through || count != part0.changes as usize {
            return Err(differs(entry));
        }
        let mut prev_through = through;
        if upto > prev_through && entry.parts.len() > 1 {
            let mut raw = Vec::new();
            for part in &entry.parts[1..] {
                if part.after >= upto {
                    break;
                }
                let (part_through, part_count) = match part.slot {
                    Some(slot) => {
                        let bundle = self.read_bundle(&part.extent)?;
                        let item = crate::bundle::slice_pack(&bundle, slot)?;
                        crate::epoch::seek_epoch_part_n(item, kind, prev_through, filter.as_ref(), upto, &mut prior, sink)?
                    }
                    None if (4_096..=(4 << 20)).contains(&(part.extent.raw as usize)) => {
                        let cached = self.read_bundle(&part.extent)?;
                        crate::epoch::seek_epoch_part_n(&cached, kind, prev_through, filter.as_ref(), upto, &mut prior, sink)?
                    }
                    None => {
                        self.read_extent_into(&part.extent, &mut raw)?;
                        crate::epoch::seek_epoch_part_n(&raw, kind, prev_through, filter.as_ref(), upto, &mut prior, sink)?
                    }
                };
                if part_through != part.through || part_count != part.changes as usize {
                    return Err(differs(entry));
                }
                prev_through = part_through;
            }
        }
        sink.end(upto.min(entry.last))
    }

    pub fn seek_bundle_epochs_into<S: EpochSink + Send + Sync>(
        &self,
        requests: &[(&EpochEntry, ChunkRange, Hour)],
        sinks: &mut [S],
    ) -> Result<bool, Refused> {
        debug_assert_eq!(requests.len(), sinks.len());
        if requests.len() < 2 {
            return Ok(false);
        }
        let first_part0 = requests[0].0.parts.first().ok_or_else(|| differs(requests[0].0))?;
        let shared_extent = first_part0.extent;
        let mut targets: Vec<(u16, Option<ChunkRange>, Hour)> = Vec::with_capacity(requests.len());
        for &(entry, ref chunks, upto) in requests {
            let _last_part = Self::check_parts(entry)?;
            let part0 = entry.parts.first().ok_or_else(|| differs(entry))?;
            if part0.extent != shared_extent {
                return Ok(false);
            }
            let Some(slot) = part0.slot else {
                return Ok(false);
            };
            let filter = (*chunks != crate::epoch::ALL_CHUNKS).then(|| chunks.clone());
            targets.push((slot, filter, upto));
        }
        let bundle = self.read_bundle(&shared_extent)?;
        let Some(metas) = crate::bundle::seek_bundle_slots_part0(&bundle, &targets, sinks)? else {
            return Ok(false);
        };
        let extra_parts = requests
            .iter()
            .zip(&metas)
            .filter(|((entry, _, upto), (_, _, through, ..))| *upto > *through && entry.parts.len() > 1)
            .count();
        let finish_one = |entry: &EpochEntry,
                          upto: Hour,
                          filter: Option<&ChunkRange>,
                          (kind, first, through, keys, count, mut prior): (ColumnKind, Hour, Hour, usize, usize, Option<crate::epoch::Prior>),
                          sink: &mut S,
                          raw: &mut Vec<u8>|
         -> Result<(), Refused> {
            let part0 = &entry.parts[0];
            if first != entry.first || keys != entry.keys as usize || through != part0.through || count != part0.changes as usize {
                return Err(differs(entry));
            }
            let mut prev_through = through;
            if upto > prev_through && entry.parts.len() > 1 {
                for part in &entry.parts[1..] {
                    if part.after >= upto {
                        break;
                    }
                    let (part_through, part_count) = match part.slot {
                        Some(slot) => {
                            let bundle = self.read_bundle(&part.extent)?;
                            let item = crate::bundle::slice_pack(&bundle, slot)?;
                            crate::epoch::seek_epoch_part_n(item, kind, prev_through, filter, upto, &mut prior, sink)?
                        }
                        None if (4_096..=(4 << 20)).contains(&(part.extent.raw as usize)) => {
                            let cached = self.read_bundle(&part.extent)?;
                            crate::epoch::seek_epoch_part_n(&cached, kind, prev_through, filter, upto, &mut prior, sink)?
                        }
                        None => {
                            self.read_extent_into(&part.extent, raw)?;
                            crate::epoch::seek_epoch_part_n(raw, kind, prev_through, filter, upto, &mut prior, sink)?
                        }
                    };
                    if part_through != part.through || part_count != part.changes as usize {
                        return Err(differs(entry));
                    }
                    prev_through = part_through;
                }
            }
            sink.end(upto.min(entry.last))
        };
        if extra_parts >= 2 && crate::allow_inner_par(extra_parts * 10_000, 200_000) {
            use rayon::prelude::*;
            requests
                .par_iter()
                .zip(metas.into_par_iter())
                .zip(sinks.par_iter_mut())
                .zip(targets.par_iter())
                .try_for_each(|((((entry, _, upto), meta), sink), target)| {
                    let mut raw = Vec::new();
                    finish_one(entry, *upto, target.1.as_ref(), meta, sink, &mut raw)
                })?;
        } else {
            let mut raw = Vec::new();
            for (i, ((entry, _, upto), meta)) in requests.iter().zip(metas).enumerate() {
                finish_one(entry, *upto, targets[i].1.as_ref(), meta, &mut sinks[i], &mut raw)?;
            }
        }
        Ok(true)
    }

    fn finish_compact_builder(
        &self,
        entry: &EpochEntry,
        mut builder: crate::compact::CompactBuilder,
        raw_scratch: &mut Vec<u8>,
    ) -> Result<Option<crate::compact::RawCompactEpoch>, Refused> {
        let part0 = &entry.parts[0];
        if builder.first != entry.first
            || builder.snap_keys != entry.keys as usize
            || builder.through != part0.through
            || builder.part0_changes != part0.changes as usize
        {
            return Err(differs(entry));
        }
        for part in &entry.parts[1..] {
            let ok = match part.slot {
                Some(slot) => {
                    let bundle = self.read_bundle(&part.extent)?;
                    let item = crate::bundle::slice_pack(&bundle, slot)?;
                    builder.append_part_n(item, part.through, part.changes as usize)?
                }
                None if (4_096..=(4 << 20)).contains(&(part.extent.raw as usize)) => {
                    let cached = self.read_bundle(&part.extent)?;
                    builder.append_part_n(&cached, part.through, part.changes as usize)?
                }
                None => {
                    self.read_extent_into(&part.extent, raw_scratch)?;
                    builder.append_part_n(raw_scratch, part.through, part.changes as usize)?
                }
            };
            if !ok {
                return Ok(None);
            }
        }
        if builder.total_changes != entry.changes as usize {
            return Err(differs(entry));
        }
        Ok(Some(builder.finish(entry.last)?))
    }

    pub fn build_compact_epoch(&self, entry: &EpochEntry, map: crate::compact::CompactMap) -> Result<Option<crate::compact::RawCompactEpoch>, Refused> {
        let _last_part = Self::check_parts(entry)?;
        if entry.parts.is_empty()
            || entry.keys > u32::from(u16::MAX)
            || entry.last <= entry.first
            || (i64::from(entry.last) - i64::from(entry.first)) > i64::from(u16::MAX)
        {
            return Ok(None);
        }
        let need_end = entry.parts.len() > 1;
        let part0 = &entry.parts[0];
        let built = match part0.slot {
            Some(slot) => {
                let bundle = self.read_bundle(&part0.extent)?;
                if bundle.first().copied() == Some(SectionKind::Pack.tag()) {
                    let item = crate::bundle::slice_pack(&bundle, slot)?;
                    crate::compact::build_epoch_compact_part0(item, map, need_end)?
                } else {
                    match crate::compact::build_bundle_compact_part0(&bundle, &[(slot, map, need_end)])? {
                        Some(mut list) => list.pop().flatten(),
                        None => None,
                    }
                }
            }
            None if (4_096..=(4 << 20)).contains(&(part0.extent.raw as usize)) => {
                let raw = self.read_bundle(&part0.extent)?;
                crate::compact::build_epoch_compact_part0(&raw, map, need_end)?
            }
            None => {
                let mut raw = Vec::new();
                self.read_extent_into(&part0.extent, &mut raw)?;
                crate::compact::build_epoch_compact_part0(&raw, map, need_end)?
            }
        };
        let Some(builder) = built else {
            return Ok(None);
        };
        let mut raw_scratch = Vec::new();
        self.finish_compact_builder(entry, builder, &mut raw_scratch)
    }

    pub fn build_bundle_compact_epochs(&self, requests: &[(&EpochEntry, crate::compact::CompactMap)]) -> Result<Option<Vec<Option<crate::compact::RawCompactEpoch>>>, Refused> {
        if requests.len() < 2 {
            return Ok(None);
        }
        let first_part0 = requests[0].0.parts.first().ok_or_else(|| differs(requests[0].0))?;
        let shared_extent = first_part0.extent;
        let mut targets: Vec<(u16, crate::compact::CompactMap, bool)> = Vec::with_capacity(requests.len());
        let mut extra_parts = 0usize;
        for &(entry, map) in requests {
            let _last_part = Self::check_parts(entry)?;
            if entry.parts.is_empty()
                || entry.keys > u32::from(u16::MAX)
                || entry.last <= entry.first
                || (i64::from(entry.last) - i64::from(entry.first)) > i64::from(u16::MAX)
            {
                return Ok(None);
            }
            let part0 = &entry.parts[0];
            if part0.extent != shared_extent {
                return Ok(None);
            }
            let Some(slot) = part0.slot else {
                return Ok(None);
            };
            let need_end = entry.parts.len() > 1;
            if need_end {
                extra_parts += 1;
            }
            targets.push((slot, map, need_end));
        }
        let bundle = self.read_bundle(&shared_extent)?;
        let builders = if bundle.first().copied() == Some(SectionKind::Pack.tag()) {
            let mut out = Vec::with_capacity(targets.len());
            for &(slot, map, need_end) in &targets {
                let item = crate::bundle::slice_pack(&bundle, slot)?;
                out.push(crate::compact::build_epoch_compact_part0(item, map, need_end)?);
            }
            out
        } else {
            let Some(built) = crate::compact::build_bundle_compact_part0(&bundle, &targets)? else {
                return Ok(None);
            };
            built
        };
        let out: Vec<Option<crate::compact::RawCompactEpoch>> = if extra_parts >= 2 && crate::allow_inner_par(extra_parts * 10_000, 200_000) {
            use rayon::prelude::*;
            requests
                .par_iter()
                .zip(builders.into_par_iter())
                .map(|(&(entry, _), b_opt)| match b_opt {
                    Some(builder) => {
                        let mut scratch = Vec::new();
                        self.finish_compact_builder(entry, builder, &mut scratch)
                    }
                    None => Ok(None),
                })
                .collect::<Result<Vec<_>, Refused>>()?
        } else {
            let mut scratch = Vec::new();
            let mut out = Vec::with_capacity(builders.len());
            for (&(entry, _), b_opt) in requests.iter().zip(builders) {
                out.push(match b_opt {
                    Some(builder) => self.finish_compact_builder(entry, builder, &mut scratch)?,
                    None => None,
                });
            }
            out
        };
        Ok(Some(out))
    }

    pub fn epoch_into<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, chunks: ChunkRange, sink: &mut S) -> Result<(), Refused> {
        self.epoch_into_chunks_upto(entry, chunks, Hour::MAX, sink)
    }

    pub fn epoch_into_upto<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, upto: Hour, sink: &mut S) -> Result<(), Refused> {
        self.epoch_into_chunks_upto(entry, crate::epoch::ALL_CHUNKS, upto, sink)
    }

    pub(crate) fn epoch_into_chunks_upto<S: EpochSink + ?Sized>(&self, entry: &EpochEntry, chunks: ChunkRange, upto: Hour, sink: &mut S) -> Result<(), Refused> {
        let last_part = Self::check_parts(entry)?;
        let full = upto >= last_part;
        let filter = (chunks != crate::epoch::ALL_CHUNKS).then_some(chunks);
        let mut checked = Checked { sink, entry, first: None, keys: 0, changes: 0, full };
        decode_parts_streaming(
            entry.parts.len(),
            upto,
            filter,
            |at, raw| self.read_part_into(entry, at, raw),
            &mut checked,
        )?;
        let fits = checked.first == Some(entry.first)
            && checked.keys == entry.keys as usize
            && (!full || checked.changes == entry.changes as usize);
        if !fits {
            return Err(differs(entry));
        }
        checked.sink.end(if full { entry.last } else { upto.min(entry.last) })
    }

    pub fn keys(&self, table: &TableDir) -> Result<KeyMap, Refused> {
        let mut keys = KeyMap::new();
        let mut raw = Vec::new();
        for block in &table.key_blocks {
            self.read_part_extent_into(&block.extent, block.slot, &mut raw)?;
            keys.add_block(&raw)?;
        }
        Ok(keys)
    }

    pub fn lexicon(&self, dir: &RunDir) -> Result<Lexicon, Refused> {
        let mut lexicon = Lexicon::default();
        for extent in &dir.lexicon {
            lexicon.add_block(&self.section(extent)?)?;
        }
        Ok(lexicon)
    }

    pub fn log_rows(&self, entry: &LogBlockEntry) -> Result<LogRows, Refused> {
        let mut raw = Vec::new();
        self.read_part_extent_into(&entry.extent, entry.slot, &mut raw)?;
        let rows = LogRows::decode(&raw)?;
        if rows.first_row != entry.first_row || rows.rows() != entry.rows as usize {
            return Err(Refused::damaged("a log block", format!("differs from its directory entry at row {}", entry.first_row)));
        }
        Ok(rows)
    }

    pub fn amendments(&self, entry: &AmendEntry, kinds: &[ColumnKind]) -> Result<Amendments, Refused> {
        let amendments = Amendments::decode(&self.section(&entry.extent)?, kinds)?;
        if amendments.len() != entry.count as usize {
            return Err(Refused::damaged("a log's amendments", format!("differ from their directory entry at hour {}", entry.first)));
        }
        Ok(amendments)
    }
}

fn differs(entry: &EpochEntry) -> Refused {
    Refused::damaged("an epoch", format!("differs from its directory entry at hour {}", entry.first))
}

struct Checked<'s, S: EpochSink + ?Sized> {
    sink: &'s mut S,
    entry: &'s EpochEntry,
    first: Option<Hour>,
    keys: usize,
    changes: usize,
    full: bool,
}

impl<S: EpochSink + ?Sized> EpochSink for Checked<'_, S> {
    fn begin(&mut self, kind: ColumnKind, first: Hour, through: Hour, keys: usize, changes: usize) -> Result<(), Refused> {
        self.first = Some(first);
        self.keys = keys;
        self.changes = changes;
        let total = (self.entry.changes as usize).max(changes);
        self.sink.begin(kind, first, through, keys, total)
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        self.sink.snapshot(ordinal, cell)
    }

    fn part(&mut self, after: Hour, through: Hour, changes: usize) -> Result<(), Refused> {
        self.changes += changes;
        self.sink.part(after, through, changes)
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        self.sink.change(hour, ordinal, cell)
    }

    fn snapshot_absent(&mut self, from: Ordinal, count: usize) -> Result<(), Refused> {
        self.sink.snapshot_absent(from, count)
    }

    fn snapshot_numbers(&mut self, states: &[u8], numbers: &[i64]) -> Result<(), Refused> {
        self.sink.snapshot_numbers(states, numbers)
    }

    fn numbers(&mut self, hour: Hour, ordinals: &[Ordinal], states: &[u8], values: &[i64]) -> Result<(), Refused> {
        self.sink.numbers(hour, ordinals, states, values)
    }

    fn number_run(&mut self, groups: &[(Hour, usize)], ordinals: &[Ordinal], states: &[u8], values: &[i64]) -> Result<(), Refused> {
        self.sink.number_run(groups, ordinals, states, values)
    }

    fn end(&mut self, last: Hour) -> Result<(), Refused> {
        if self.full {
            let last_part = self.entry.parts.last().map_or(self.entry.first, |part| part.through);
            if last != last_part {
                return Err(differs(self.entry));
            }
        }
        Ok(())
    }
}
