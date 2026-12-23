use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use read_threads::Threads;

use crate::cell::{Cell, ColumnKind};
use crate::directory::{
    AmendEntry, DirectoryPage, EpochEntry, EpochPart, FactRef, LogBlockEntry, Revision, Root, RunDir, RunRef, TableDir, YearPage, decode_run_list,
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
use crate::window::Window;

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
        self.held(extent.read_from(&*self.read, self.revision.length))
    }

    pub(crate) fn read_extent_into(&self, extent: &Extent, raw: &mut Vec<u8>) -> Result<(), Refused> {
        self.held(extent.read_into(&*self.read, self.revision.length, raw))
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
        self.window_into(entry, &Window::at((chunks != crate::epoch::ALL_CHUNKS).then_some(chunks), upto), sink)
    }

    pub fn window_into<S: EpochSink + Send + Sync>(&self, entry: &EpochEntry, window: &Window<'_>, sink: &mut S) -> Result<(), Refused> {
        window.check()?;
        Self::check_parts(entry)?;
        let part = entry.parts.first().ok_or_else(|| differs(entry))?;
        let more = Self::reads_past(entry, 0, window);
        let meta = self.with_part(part, window, |raw| match part.slot {
            Some(slot) => crate::bundle::window_slot_part0(raw, slot, entry, window, more, sink),
            None => crate::epoch::window_part0(raw, entry, window, more, sink),
        })?;
        self.window_rest(entry, window, meta, sink)
    }

    pub fn window_bundle_into<S: EpochSink + Send + Sync>(&self, entries: &[&EpochEntry], window: &Window<'_>, sinks: &mut [S]) -> Result<bool, Refused> {
        debug_assert_eq!(entries.len(), sinks.len());
        window.check()?;
        let Some(shared) = entries.first().and_then(|entry| entry.parts.first()).map(|part| part.extent) else { return Ok(false) };
        let mut slots = Vec::with_capacity(entries.len());
        for entry in entries {
            Self::check_parts(entry)?;
            match entry.parts.first() {
                Some(part) if part.extent == shared && part.slot.is_some() => slots.extend(part.slot),
                _ => return Ok(false),
            }
        }
        let bundle = self.read_bundle(&shared)?;
        let more: Vec<bool> = entries.iter().map(|entry| Self::reads_past(entry, 0, window)).collect();
        let Some(metas) = crate::bundle::window_slots_part0(&bundle, &slots, entries, window, &more, sinks)? else { return Ok(false) };
        let later = more.iter().filter(|&&more| more).count();
        let rest = entries.iter().zip(metas).zip(sinks);
        let read = |((entry, meta), sink): ((&&EpochEntry, crate::bundle::BundlePart0Meta), &mut S)| self.window_rest(entry, window, meta, sink);
        if later >= 2 && Threads::Global.spread_within(later * 10_000, 200_000) {
            Threads::Global.map(rest.collect::<Vec<_>>(), 1, read).into_iter().collect::<Result<(), Refused>>()?;
        } else {
            rest.map(read).collect::<Result<(), Refused>>()?;
        }
        Ok(true)
    }

    fn reads_past(entry: &EpochEntry, part: usize, window: &Window<'_>) -> bool {
        entry.parts.get(part + 1).is_some_and(|next| next.after < window.through)
    }

    fn with_part<R>(&self, part: &EpochPart, window: &Window<'_>, read: impl FnOnce(&[u8]) -> Result<R, Refused>) -> Result<R, Refused> {
        let scanned = window.only.is_none() && window.after <= part.after && part.through <= window.through;
        if part.slot.is_some() || (!scanned && (4_096..=(4 << 20)).contains(&(part.extent.raw as usize))) {
            return read(&self.read_bundle(&part.extent)?);
        }
        let held = self.bundles.read().unwrap_or_else(PoisonError::into_inner).get_ro(part.extent);
        if let Some(held) = held {
            return read(&held);
        }
        let mut raw = Vec::new();
        self.read_extent_into(&part.extent, &mut raw)?;
        read(&raw)
    }

    fn window_rest<S: EpochSink + Sync>(&self, entry: &EpochEntry, window: &Window<'_>, meta: crate::bundle::BundlePart0Meta, sink: &mut S) -> Result<(), Refused> {
        let (kind, first, mut through, keys, count, mut prior) = meta;
        let part = &entry.parts[0];
        if first != entry.first || keys != entry.keys as usize || through != part.through || count != part.changes as usize {
            return Err(differs(entry));
        }
        for (at, part) in entry.parts.iter().enumerate().skip(1).take_while(|(_, part)| part.after < window.through) {
            let more = Self::reads_past(entry, at, window);
            let held = self.with_part(part, window, |raw| {
                let raw = match part.slot {
                    Some(slot) => crate::bundle::slice_pack(raw, slot)?,
                    None => raw,
                };
                crate::epoch::window_part_n(raw, kind, through, window, more, &mut prior, sink)
            })?;
            if held != (part.through, part.changes as usize) {
                return Err(differs(entry));
            }
            through = part.through;
        }
        prior.spare();
        sink.end(window.through.min(entry.last))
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

pub(crate) fn differs(entry: &EpochEntry) -> Refused {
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

    fn snapshot_run(&mut self, from: Ordinal, states: &[u8], numbers: &[i64]) -> Result<(), Refused> {
        self.sink.snapshot_run(from, states, numbers)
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
