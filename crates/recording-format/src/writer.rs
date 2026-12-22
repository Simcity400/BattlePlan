use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::sync::Arc;

use crate::bits::check;
use crate::cell::{Birth, Cell, ColumnKind, OwnedCell, State, Value, reason_of, reason_slot};
use crate::close::{CloseRule, CloseRules};
use crate::codec::{CHOSEN, Codec, Compression};
use crate::directory::{
    AmendEntry, ColumnDir, Continued, DirectoryPage, EpochEntry, EpochPart, EpochParts, FactRef, KeyBlockEntry, LogBlockEntry, Revision, Root, RunDir, RunRef, RunStart, Shape,
    TableDelta, TableDir, TableSpec, YearPage, encode_run_list,
};
use crate::envelope::{Extent, ReadExtent, SectionKind, footer, root_digest, section};
use crate::epoch::{CHUNK as SNAPSHOT_CHUNK, ChangeRun, EpochSink, SnapshotBuilder, decode_parts_streaming, encode_epoch, encode_epoch_owned, encode_part, head_snapshot_range, stored_run};
use crate::forms::{FormDecl, SPAN_BEGAN, SPAN_FROM, SPAN_VALUES};
use crate::header::header;
use crate::ids::{Field, FormId, Hour, Key, Ordinal, RunId, StringId, TableId, year_of};
use crate::keys::{decode_keys, encode_keys};
use crate::lexicon::LexiconWriter;
use crate::log::{AmendWriter, LogBlockWriter};
use crate::read_at::{ReadAt, Sink, SinkRead};
use crate::refused::Refused;
use crate::standing::Standing;

#[derive(Clone)]
pub(super) struct DiskReader(pub(super) Arc<dyn ReadAt + Send + Sync>);

impl std::fmt::Debug for DiskReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DiskReader")
    }
}

fn read_key_chunk_from_disk(disk: &dyn ReadAt, blocks: &[KeyBlockEntry], base: Ordinal, count: u32, wide: bool) -> Vec<u8> {
    let end = base.saturating_add(count);
    let mut raw = Vec::with_capacity(count as usize * if wide { 16 } else { 8 });
    let start_idx = blocks.partition_point(|b| b.first.saturating_add(b.count) <= base);
    let mut cur = base;
    let mut bytes = Vec::new();
    for block in &blocks[start_idx..] {
        if cur >= end || block.first >= end {
            break;
        }
        read_disk_part(disk, block.extent, block.slot, &mut bytes).expect("key block reads from disk");
        let (first, keys) = decode_keys(&bytes).expect("key block decodes");
        let lo = cur.saturating_sub(first) as usize;
        let hi = (end.saturating_sub(first) as usize).min(keys.len());
        if lo < hi {
            if wide {
                for &k in &keys[lo..hi] {
                    raw.extend_from_slice(&k.to_le_bytes());
                }
            } else {
                for &k in &keys[lo..hi] {
                    raw.extend_from_slice(&(k as u64).to_le_bytes());
                }
            }
            cur = cur.saturating_add((hi - lo) as u32);
        }
    }
    debug_assert_eq!(cur, end);
    raw
}

#[derive(Clone, Debug)]
pub(super) struct DiskEpoch {
    pub(super) parts: Box<[(Extent, Option<u16>)]>,
    pub(super) through: Hour,
}

impl DiskEpoch {
    pub(super) fn from_entry(entry: &EpochEntry, through: Hour) -> Self {
        let parts: Box<[(Extent, Option<u16>)]> = entry.parts.iter().map(|p| (p.extent, p.slot)).collect();
        Self { parts, through }
    }
}

fn read_disk_part(disk: &dyn ReadAt, extent: Extent, slot: Option<u16>, buf: &mut Vec<u8>) -> io::Result<()> {
    match slot {
        None => extent.read_into(disk, u64::MAX, buf).map_err(io::Error::from),
        Some(slot) => {
            let bundle = extent.read_from(disk, u64::MAX).map_err(io::Error::from)?;
            crate::bundle::extract_slot(&bundle, slot, buf).map_err(io::Error::from)
        }
    }
}

fn latest_epoch_entry(col: &ColumnDir, disk: &dyn ReadAt) -> Option<EpochEntry> {
    if let Some(entry) = col.recent.last() {
        return Some(entry.clone());
    }
    for extent in col.years.iter().rev().flatten() {
        let raw = extent.read_from(disk, u64::MAX).ok()?;
        let page = YearPage::decode(&raw).ok()?;
        if let Some(entry) = page.epochs.last() {
            return Some(entry.clone());
        }
    }
    None
}

struct MultiChunkSink<'a> {
    through: Hour,
    wanted: &'a [usize],
    chunks: Vec<DenseChunk>,
}

impl<'a> MultiChunkSink<'a> {
    fn new(kind: ColumnKind, through: Hour, wanted: &'a [usize]) -> Self {
        let chunks = (0..wanted.len()).map(|_| {
            let mut d = DenseChunk::new(kind);
            d.touches = 0;
            d.idle = 0;
            d
        }).collect();
        Self { through, wanted, chunks }
    }

    #[inline]
    fn slot_for(&self, ordinal: Ordinal) -> Option<(usize, u16)> {
        let cidx = (ordinal as usize) >> COL_CHUNK_SHIFT;
        let pos = self.wanted.binary_search(&cidx).ok()?;
        Some((pos, (ordinal as usize & COL_CHUNK_MASK) as u16))
    }
}

impl EpochSink for MultiChunkSink<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        if cell != Cell::Absent
            && let Some((pos, local)) = self.slot_for(ordinal)
        {
            self.chunks[pos].store(local, cell);
            self.chunks[pos].touches = 0;
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, _from: Ordinal, _count: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        if hour <= self.through
            && let Some((pos, local)) = self.slot_for(ordinal)
        {
            self.chunks[pos].store(local, cell);
            self.chunks[pos].touches = 0;
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

fn keep_frozen_over_disk(entry: &EpochEntry) -> bool {
    entry.parts.first().is_some_and(|p| p.extent.raw > (8 << 20) && p.extent.stored <= (4 << 20))
}

fn decode_disk_chunks_from_raws(raws: &[Vec<u8>], kind: ColumnKind, de: &DiskEpoch, wanted: &[usize]) -> Vec<DenseChunk> {
    let mut sink = MultiChunkSink::new(kind, de.through, wanted);
    let sub_per_chunk = (COL_CHUNK_LEN / SNAPSHOT_CHUNK) as u32;
    let chunks = if let (Some(&first), Some(&last)) = (wanted.first(), wanted.last()) {
        let lo = (first as u32).saturating_mul(sub_per_chunk);
        let hi = (last as u32).saturating_add(1).saturating_mul(sub_per_chunk);
        Some(lo..hi)
    } else {
        Some(0..0)
    };
    decode_parts_streaming(
        raws.len(),
        de.through,
        chunks,
        |idx, buf| {
            buf.clear();
            buf.extend_from_slice(&raws[idx]);
            Ok(())
        },
        &mut sink,
    )
    .expect("disk epoch decodes");
    sink.chunks
}

fn decode_disk_chunks(disk: &dyn ReadAt, kind: ColumnKind, de: &DiskEpoch, wanted: &[usize]) -> Vec<DenseChunk> {
    let mut sink = MultiChunkSink::new(kind, de.through, wanted);
    let sub_per_chunk = (COL_CHUNK_LEN / SNAPSHOT_CHUNK) as u32;
    let chunks = if let (Some(&first), Some(&last)) = (wanted.first(), wanted.last()) {
        let lo = (first as u32).saturating_mul(sub_per_chunk);
        let hi = (last as u32).saturating_add(1).saturating_mul(sub_per_chunk);
        Some(lo..hi)
    } else {
        Some(0..0)
    };
    decode_parts_streaming(
        de.parts.len(),
        de.through,
        chunks,
        |idx, buf| {
            let (extent, slot) = de.parts[idx];
            read_disk_part(disk, extent, slot, buf).expect("epoch part reads from disk");
            Ok(())
        },
        &mut sink,
    )
    .expect("disk epoch decodes");
    sink.chunks
}

pub mod cycle;
mod resume;
pub mod tighten;

pub const LOG_BLOCK_ROWS: usize = 16_384;

const VALUE: u8 = State::Value as u8;
const ABSENT: u8 = State::Absent as u8;

const UNTOLD: u8 = 0;
const BORN: u8 = 1;
const DIED: u8 = 2;

fn put<S: Sink>(sink: &mut S, codec: Codec, raw: Vec<u8>) -> io::Result<Extent> {
    let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
    let (codec, stored) = codec.compress(raw);
    let offset = sink.len();
    sink.append(&stored)?;
    Ok(Extent { offset, stored: stored.len() as u32, raw: raw_length, codec, check: check(&stored) })
}

fn close_before_last_hour<S: Sink>(entry: &mut EpochEntry, sink: &mut S, codec: Codec) -> io::Result<()> {
    let last = entry.last;
    entry.last -= 1;
    entry.closed = true;
    let tail = entry.parts.len() - 1;
    let Some(part) = entry.parts.last_mut().filter(|part| part.through == last) else { return Ok(()) };
    let mut raw = Vec::new();
    match part.slot {
        None => part.extent.read_into(&SinkRead(sink), sink.len(), &mut raw)?,
        Some(slot) => {
            let bundle = part.extent.read_from(&SinkRead(sink), sink.len())?;
            crate::bundle::extract_slot(&bundle, slot, &mut raw)?;
        }
    }
    let mut stored = stored_run(&raw)?;
    stored.run.discard_last_hour(last, stored.kind)?;
    entry.changes -= part.changes;
    let encoded = if tail == 0 {
        encode_epoch(stored.kind, entry.first, entry.last, entry.keys as usize, &raw[head_snapshot_range(&raw)?], &stored.run)
    } else if stored.run.is_empty() {
        entry.parts.split_off(tail);
        return Ok(());
    } else {
        encode_part(stored.kind, part.after, entry.last, &stored.run)
    };
    part.extent = put(sink, codec, encoded)?;
    part.slot = None;
    part.through = entry.last;
    part.changes = stored.run.len() as u32;
    entry.changes += part.changes;
    Ok(())
}

const KEY_CHUNK_SHIFT: u32 = 14;
pub(crate) const KEY_CHUNK_LEN: usize = 1 << KEY_CHUNK_SHIFT;

#[inline]
fn hash_key_u64(key: Key) -> u64 {
    let mut h = (key as u64) ^ ((key >> 64) as u64).wrapping_mul(0x9e3779b97f4a7c15);
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58476d1ce4e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d049bb133111eb);
    h ^ (h >> 31)
}

#[derive(Clone, Default, Debug)]
struct FastKeyHash;

struct FastKeyHasher(u64);

impl Hasher for FastKeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        let mut h = i;
        h ^= h >> 30;
        h = h.wrapping_mul(0xbf58476d1ce4e5b9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94d049bb133111eb);
        self.0 = h ^ (h >> 31);
    }

    #[inline]
    fn write_u128(&mut self, i: u128) {
        self.0 = hash_key_u64(i);
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = h.rotate_left(5).wrapping_mul(0x9e3779b97f4a7c15) ^ u64::from(b);
        }
        self.0 = h;
    }
}

impl BuildHasher for FastKeyHash {
    type Hasher = FastKeyHasher;

    #[inline]
    fn build_hasher(&self) -> FastKeyHasher {
        FastKeyHasher(0)
    }
}

#[inline]
fn bloom_probe(key: Key, blocks_mask: usize) -> (usize, [u64; 8]) {
    let h1 = hash_key_u64(key);
    let block = (h1 as usize) & blocks_mask;
    let mut h2 = h1.wrapping_mul(0x517c_c1b7_2722_0a95).rotate_left(17);
    let mut m = [0u64; 8];
    let mut i = 0;
    while i < 8 {
        m[i] = 1u64 << ((h2 as usize) & 63);
        h2 = h2.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(13) ^ (h1 >> (i * 7));
        i += 1;
    }
    (block, m)
}

#[derive(Debug, Default)]
struct ColdBloom {
    words: Box<[u64]>,
    blocks_mask: usize,
    inserted: usize,
}

impl ColdBloom {
    fn with_capacity(keys: usize) -> Self {
        if keys == 0 {
            return Self::default();
        }
        let blocks = keys.div_ceil(42).next_power_of_two().max(1);
        Self {
            words: vec![0u64; blocks << 3].into_boxed_slice(),
            blocks_mask: blocks - 1,
            inserted: 0,
        }
    }

    #[inline]
    fn needs_grow(&self, extra: usize) -> bool {
        if extra == 0 {
            return false;
        }
        self.words.is_empty() || self.inserted.saturating_add(extra) > (self.blocks_mask + 1).saturating_mul(48)
    }

    #[inline]
    fn insert(&mut self, key: Key) {
        let (block, m) = bloom_probe(key, self.blocks_mask);
        let b = block << 3;
        let words = &mut self.words;
        words[b] |= m[0];
        words[b + 1] |= m[1];
        words[b + 2] |= m[2];
        words[b + 3] |= m[3];
        words[b + 4] |= m[4];
        words[b + 5] |= m[5];
        words[b + 6] |= m[6];
        words[b + 7] |= m[7];
        self.inserted += 1;
    }

    #[inline]
    fn might_contain(&self, key: Key) -> bool {
        if self.words.is_empty() {
            return false;
        }
        let (block, m) = bloom_probe(key, self.blocks_mask);
        let b = block << 3;
        let words = &self.words;
        (words[b] & m[0]) == m[0]
            && (words[b + 1] & m[1]) == m[1]
            && (words[b + 2] & m[2]) == m[2]
            && (words[b + 3] & m[3]) == m[3]
            && (words[b + 4] & m[4]) == m[4]
            && (words[b + 5] & m[5]) == m[5]
            && (words[b + 6] & m[6]) == m[6]
            && (words[b + 7] & m[7]) == m[7]
    }

    fn memory_bytes(&self) -> usize {
        self.words.len() * size_of::<u64>()
    }
}

const HOT_TOUCHED: Ordinal = 1u32 << 31;
const HOT_KEYS_SWEPT: usize = 4_096;

#[derive(Debug)]
enum WarmIndex {
    U64 { keys: Box<[u64]>, locals: Box<[u16]> },
    U128 { keys: Box<[u128]>, locals: Box<[u16]> },
}

impl WarmIndex {
    fn from_raw(raw: &[u8], wide: bool) -> Self {
        if wide {
            let mut v: Vec<(u128, u16)> = raw
                .chunks_exact(16)
                .enumerate()
                .map(|(i, c)| (u128::from_le_bytes(c.try_into().expect("u128")), i as u16))
                .collect();
            v.sort_unstable_by_key(|&(k, _)| k);
            let mut keys = Vec::with_capacity(v.len());
            let mut locals = Vec::with_capacity(v.len());
            for (k, l) in v {
                keys.push(k);
                locals.push(l);
            }
            WarmIndex::U128 { keys: keys.into_boxed_slice(), locals: locals.into_boxed_slice() }
        } else {
            let mut v: Vec<(u64, u16)> = raw
                .chunks_exact(8)
                .enumerate()
                .map(|(i, c)| (u64::from_le_bytes(c.try_into().expect("u64")), i as u16))
                .collect();
            v.sort_unstable_by_key(|&(k, _)| k);
            let mut keys = Vec::with_capacity(v.len());
            let mut locals = Vec::with_capacity(v.len());
            for (k, l) in v {
                keys.push(k);
                locals.push(l);
            }
            WarmIndex::U64 { keys: keys.into_boxed_slice(), locals: locals.into_boxed_slice() }
        }
    }

    #[inline]
    fn find(&self, key: Key) -> Option<usize> {
        match self {
            WarmIndex::U64 { keys, locals } => {
                let k = u64::try_from(key).ok()?;
                let idx = keys.binary_search(&k).ok()?;
                Some(usize::from(locals[idx]))
            }
            WarmIndex::U128 { keys, locals } => {
                let idx = keys.binary_search(&key).ok()?;
                Some(usize::from(locals[idx]))
            }
        }
    }

    fn memory_bytes(&self) -> usize {
        match self {
            WarmIndex::U64 { keys, locals } => keys.len() * size_of::<u64>() + locals.len() * size_of::<u16>(),
            WarmIndex::U128 { keys, locals } => keys.len() * size_of::<u128>() + locals.len() * size_of::<u16>(),
        }
    }
}

#[derive(Debug)]
enum HotKeys {
    U64(HashMap<u64, Ordinal, FastKeyHash>),
    U128(HashMap<Key, Ordinal, FastKeyHash>),
}

impl Default for HotKeys {
    fn default() -> Self {
        HotKeys::U64(HashMap::with_hasher(FastKeyHash))
    }
}

impl HotKeys {
    #[inline]
    fn get_touch(&mut self, key: Key) -> Option<Ordinal> {
        match self {
            HotKeys::U64(m) => {
                let k = u64::try_from(key).ok()?;
                let slot = m.get_mut(&k)?;
                let ord = *slot & !HOT_TOUCHED;
                *slot = ord | HOT_TOUCHED;
                Some(ord)
            }
            HotKeys::U128(m) => {
                let slot = m.get_mut(&key)?;
                let ord = *slot & !HOT_TOUCHED;
                *slot = ord | HOT_TOUCHED;
                Some(ord)
            }
        }
    }

    #[inline]
    fn insert(&mut self, key: Key, slot: Ordinal) {
        match self {
            HotKeys::U64(m) => {
                if let Ok(k) = u64::try_from(key) {
                    m.insert(k, slot);
                } else {
                    let mut wide = HashMap::with_capacity_and_hasher(m.len() + 1, FastKeyHash);
                    for (k, v) in m.drain() {
                        wide.insert(u128::from(k), v);
                    }
                    wide.insert(key, slot);
                    *self = HotKeys::U128(wide);
                }
            }
            HotKeys::U128(m) => {
                m.insert(key, slot);
            }
        }
    }

    #[inline]
    fn remove_if_untouched_u64(&mut self, k: u64) {
        match self {
            HotKeys::U64(m) => {
                if m.get(&k).is_some_and(|&slot| (slot & HOT_TOUCHED) == 0) {
                    m.remove(&k);
                }
            }
            HotKeys::U128(m) => {
                let key = u128::from(k);
                if m.get(&key).is_some_and(|&slot| (slot & HOT_TOUCHED) == 0) {
                    m.remove(&key);
                }
            }
        }
    }

    #[inline]
    fn remove_if_untouched_u128(&mut self, key: Key) {
        match self {
            HotKeys::U64(m) => {
                if let Ok(k) = u64::try_from(key)
                    && m.get(&k).is_some_and(|&slot| (slot & HOT_TOUCHED) == 0)
                {
                    m.remove(&k);
                }
            }
            HotKeys::U128(m) => {
                if m.get(&key).is_some_and(|&slot| (slot & HOT_TOUCHED) == 0) {
                    m.remove(&key);
                }
            }
        }
    }

    fn sweep_touched(&mut self, chunks: &[KeyChunk], evict_cold: bool) {
        let keep = |ord: Ordinal, touched: bool| -> bool {
            touched || !matches!(chunks.get((ord as usize) >> KEY_CHUNK_SHIFT), Some(KeyChunk::Cold { .. }))
        };
        match self {
            HotKeys::U64(m) => {
                if evict_cold && !m.is_empty() {
                    m.retain(|_, slot| {
                        let ord = *slot & !HOT_TOUCHED;
                        let touched = (*slot & HOT_TOUCHED) != 0;
                        *slot = ord;
                        keep(ord, touched)
                    });
                } else {
                    for slot in m.values_mut() {
                        *slot &= !HOT_TOUCHED;
                    }
                }
                if m.is_empty() && m.capacity() > 0 {
                    *m = HashMap::with_hasher(FastKeyHash);
                } else if m.capacity() > m.len().saturating_mul(2).saturating_add(64) {
                    m.shrink_to_fit();
                }
            }
            HotKeys::U128(m) => {
                if evict_cold && !m.is_empty() {
                    m.retain(|_, slot| {
                        let ord = *slot & !HOT_TOUCHED;
                        let touched = (*slot & HOT_TOUCHED) != 0;
                        *slot = ord;
                        keep(ord, touched)
                    });
                } else {
                    for slot in m.values_mut() {
                        *slot &= !HOT_TOUCHED;
                    }
                }
                if m.is_empty() && m.capacity() > 0 {
                    *m = HashMap::with_hasher(FastKeyHash);
                } else if m.capacity() > m.len().saturating_mul(2).saturating_add(64) {
                    m.shrink_to_fit();
                }
            }
        }
    }

    fn len(&self) -> usize {
        match self {
            HotKeys::U64(m) => m.len(),
            HotKeys::U128(m) => m.len(),
        }
    }

    fn memory_bytes(&self) -> usize {
        match self {
            HotKeys::U64(m) => m.capacity() * (size_of::<(u64, Ordinal)>() + 1),
            HotKeys::U128(m) => m.capacity() * (size_of::<(Key, Ordinal)>() + 1),
        }
    }
}

#[derive(Debug)]
enum KeyChunk {
    U64(Vec<u64>),
    U128(Vec<u128>),
    Cold {
        count: u32,
        wide: bool,
        min_key: Key,
        max_key: Key,
        raw_len: u32,
        compressed: Vec<u8>,
        filter: Option<Box<[u64]>>,
        filter_touched: bool,
        warm: Option<WarmIndex>,
        hits: u16,
        warm_touched: bool,
    },
}

impl KeyChunk {
    #[inline]
    fn len(&self) -> usize {
        match self {
            KeyChunk::U64(v) => v.len(),
            KeyChunk::U128(v) => v.len(),
            KeyChunk::Cold { count, .. } => *count as usize,
        }
    }

    fn key_at(&self, local: usize, disk: Option<&DiskReader>, blocks: &[KeyBlockEntry], base: Ordinal) -> Option<Key> {
        match self {
            KeyChunk::U64(v) => v.get(local).map(|&k| u128::from(k)),
            KeyChunk::U128(v) => v.get(local).copied(),
            KeyChunk::Cold { count, wide, raw_len, compressed, .. } => {
                if local >= *count as usize {
                    return None;
                }
                let raw = if compressed.is_empty() {
                    read_key_chunk_from_disk(&*disk.expect("disk reader for spilled key chunk").0, blocks, base, *count, *wide)
                } else {
                    crate::codec::zstd_decompress_exact(compressed, *raw_len as usize).expect("valid cold key chunk")
                };
                if *wide {
                    let o = local * 16;
                    Some(u128::from_le_bytes(raw[o..o + 16].try_into().expect("u128")))
                } else {
                    let o = local * 8;
                    Some(u128::from(u64::from_le_bytes(raw[o..o + 8].try_into().expect("u64"))))
                }
            }
        }
    }

    fn push(&mut self, key: Key) {
        match self {
            KeyChunk::U64(v) => {
                if let Ok(k64) = u64::try_from(key) {
                    v.push(k64);
                } else {
                    let mut wide = Vec::with_capacity(v.len() + 1);
                    wide.extend(v.iter().map(|&k| u128::from(k)));
                    wide.push(key);
                    *self = KeyChunk::U128(wide);
                }
            }
            KeyChunk::U128(v) => v.push(key),
            KeyChunk::Cold { .. } => unreachable!("thaw partial chunk before push"),
        }
    }

    fn thaw_into_hot(&mut self, base: Ordinal, hot: &mut HotKeys, disk: Option<&DiskReader>, blocks: &[KeyBlockEntry]) {
        let KeyChunk::Cold { count, wide, raw_len, compressed, .. } = std::mem::replace(self, KeyChunk::U64(Vec::new())) else {
            return;
        };
        let raw = if compressed.is_empty() {
            read_key_chunk_from_disk(&*disk.expect("disk reader for spilled key chunk").0, blocks, base, count, wide)
        } else {
            crate::codec::zstd_decompress_exact(&compressed, raw_len as usize).expect("valid cold key chunk")
        };
        let len = count as usize;
        if wide {
            let mut v = Vec::with_capacity(len);
            for (i, chunk) in raw.chunks_exact(16).enumerate() {
                let k = u128::from_le_bytes(chunk.try_into().expect("u128"));
                v.push(k);
                hot.insert(k, base + i as Ordinal);
            }
            *self = KeyChunk::U128(v);
        } else {
            let mut v = Vec::with_capacity(len);
            for (i, chunk) in raw.chunks_exact(8).enumerate() {
                let k = u64::from_le_bytes(chunk.try_into().expect("u64"));
                v.push(k);
                hot.insert(u128::from(k), base + i as Ordinal);
            }
            *self = KeyChunk::U64(v);
        }
    }

    fn compress_slice(keys: &[Key]) -> KeyChunk {
        let mut min_key = Key::MAX;
        let mut max_key = 0u128;
        let mut wide = false;
        for &k in keys {
            if k < min_key {
                min_key = k;
            }
            if k > max_key {
                max_key = k;
            }
            if k > u128::from(u64::MAX) {
                wide = true;
            }
        }
        let mut raw = Vec::with_capacity(keys.len() * if wide { 16 } else { 8 });
        if wide {
            for &k in keys {
                raw.extend_from_slice(&k.to_le_bytes());
            }
        } else {
            for &k in keys {
                raw.extend_from_slice(&(k as u64).to_le_bytes());
            }
        }
        let raw_len = raw.len() as u32;
        if let Some(mut compressed) = crate::codec::zstd_compress_fast(&raw) {
            compressed.shrink_to_fit();
            KeyChunk::Cold { count: keys.len() as u32, wide, min_key, max_key, raw_len, compressed, filter: None, filter_touched: false, warm: None, hits: 0, warm_touched: false }
        } else if wide {
            KeyChunk::U128(keys.to_vec())
        } else {
            KeyChunk::U64(keys.iter().map(|&k| k as u64).collect())
        }
    }

    fn try_freeze(&mut self, hot: &mut HotKeys) -> Option<Key> {
        let (count, wide, min_key, max_key, raw) = match self {
            KeyChunk::Cold { .. } => return None,
            KeyChunk::U64(v) => {
                if v.is_empty() {
                    return None;
                }
                let mut min_k = u64::MAX;
                let mut max_k = 0u64;
                let mut raw = Vec::with_capacity(v.len() * 8);
                for &k in v.iter() {
                    if k < min_k {
                        min_k = k;
                    }
                    if k > max_k {
                        max_k = k;
                    }
                    raw.extend_from_slice(&k.to_le_bytes());
                }
                (v.len() as u32, false, u128::from(min_k), u128::from(max_k), raw)
            }
            KeyChunk::U128(v) => {
                if v.is_empty() {
                    return None;
                }
                let mut min_k = Key::MAX;
                let mut max_k = 0u128;
                let mut raw = Vec::with_capacity(v.len() * 16);
                for &k in v.iter() {
                    if k < min_k {
                        min_k = k;
                    }
                    if k > max_k {
                        max_k = k;
                    }
                    raw.extend_from_slice(&k.to_le_bytes());
                }
                (v.len() as u32, true, min_k, max_k, raw)
            }
        };
        let Some(mut compressed) = crate::codec::zstd_compress_fast(&raw) else { return None };
        compressed.shrink_to_fit();
        match self {
            KeyChunk::U64(v) => {
                for &k in v.iter() {
                    hot.remove_if_untouched_u64(k);
                }
            }
            KeyChunk::U128(v) => {
                for &k in v.iter() {
                    hot.remove_if_untouched_u128(k);
                }
            }
            KeyChunk::Cold { .. } => unreachable!(),
        }
        *self = KeyChunk::Cold { count, wide, min_key, max_key, raw_len: raw.len() as u32, compressed, filter: None, filter_touched: false, warm: None, hits: 0, warm_touched: false };
        Some(max_key)
    }

    fn find_in_cold(&mut self, key: Key, disk: Option<&DiskReader>, blocks: &[KeyBlockEntry], base: Ordinal) -> Option<usize> {
        let KeyChunk::Cold { count, wide, min_key, max_key, raw_len, compressed, filter, filter_touched, warm, hits, warm_touched } = self else {
            return None;
        };
        if key < *min_key || key > *max_key {
            return None;
        }
        if let Some(index) = warm.as_ref() {
            let found = index.find(key);
            if found.is_some() {
                *hits = hits.saturating_add(1);
                *warm_touched = true;
            }
            return found;
        }
        if let Some(words) = filter.as_ref() {
            *filter_touched = true;
            let blocks_mask = (words.len() >> 3) - 1;
            let (block, m) = bloom_probe(key, blocks_mask);
            let b = block << 3;
            if (words[b] & m[0]) == 0
                || (words[b + 1] & m[1]) == 0
                || (words[b + 2] & m[2]) == 0
                || (words[b + 3] & m[3]) == 0
                || (words[b + 4] & m[4]) == 0
                || (words[b + 5] & m[5]) == 0
                || (words[b + 6] & m[6]) == 0
                || (words[b + 7] & m[7]) == 0
            {
                return None;
            }
            let raw = if compressed.is_empty() {
                read_key_chunk_from_disk(&*disk.expect("disk reader for spilled key chunk").0, blocks, base, *count, *wide)
            } else {
                crate::codec::zstd_decompress_exact(compressed, *raw_len as usize).expect("valid cold key chunk")
            };
            let mut found = None;
            if *wide {
                for (i, chunk) in raw.chunks_exact(16).enumerate() {
                    if u128::from_le_bytes(chunk.try_into().expect("u128")) == key {
                        found = Some(i);
                        break;
                    }
                }
            } else if let Ok(k64) = u64::try_from(key) {
                for (i, chunk) in raw.chunks_exact(8).enumerate() {
                    if u64::from_le_bytes(chunk.try_into().expect("u64")) == k64 {
                        found = Some(i);
                        break;
                    }
                }
            }
            if found.is_some() {
                *hits = hits.saturating_add(1);
                if *hits >= 8 {
                    *warm = Some(WarmIndex::from_raw(&raw, *wide));
                    *filter = None;
                    *filter_touched = false;
                    *warm_touched = true;
                }
            }
            return found;
        }
        let blocks_cnt = ((*count as usize) / 32).next_power_of_two().max(1);
        let blocks_mask = blocks_cnt - 1;
        let mut words = vec![0u64; blocks_cnt << 3];
        let raw = if compressed.is_empty() {
            read_key_chunk_from_disk(&*disk.expect("disk reader for spilled key chunk").0, blocks, base, *count, *wide)
        } else {
            crate::codec::zstd_decompress_exact(compressed, *raw_len as usize).expect("valid cold key chunk")
        };
        let mut found = None;
        if *wide {
            for (i, chunk) in raw.chunks_exact(16).enumerate() {
                let k = u128::from_le_bytes(chunk.try_into().expect("u128"));
                let (block, m) = bloom_probe(k, blocks_mask);
                let b = block << 3;
                for j in 0..8 {
                    words[b + j] |= m[j];
                }
                if k == key {
                    found = Some(i);
                }
            }
        } else {
            for (i, chunk) in raw.chunks_exact(8).enumerate() {
                let k = u128::from(u64::from_le_bytes(chunk.try_into().expect("u64")));
                let (block, m) = bloom_probe(k, blocks_mask);
                let b = block << 3;
                for j in 0..8 {
                    words[b + j] |= m[j];
                }
                if k == key {
                    found = Some(i);
                }
            }
        }
        if found.is_some() {
            *hits = hits.saturating_add(1);
        }
        *filter = Some(words.into_boxed_slice());
        *filter_touched = true;
        found
    }

    fn shrink_if_excess(&mut self) {
        match self {
            KeyChunk::U64(v) => {
                if v.capacity() > v.len().saturating_add(v.len() / 4).saturating_add(64) {
                    v.shrink_to_fit();
                }
            }
            KeyChunk::U128(v) => {
                if v.capacity() > v.len().saturating_add(v.len() / 4).saturating_add(64) {
                    v.shrink_to_fit();
                }
            }
            KeyChunk::Cold { .. } => {}
        }
    }

    fn memory_bytes(&self) -> usize {
        match self {
            KeyChunk::U64(v) => v.capacity() * size_of::<u64>(),
            KeyChunk::U128(v) => v.capacity() * size_of::<u128>(),
            KeyChunk::Cold { compressed, filter, warm, .. } => {
                compressed.capacity()
                    + filter.as_ref().map_or(0, |f| f.len() * size_of::<u64>())
                    + warm.as_ref().map_or(0, WarmIndex::memory_bytes)
            }
        }
    }
}

#[derive(Debug)]
struct KeyStore {
    len: usize,
    chunks: Vec<KeyChunk>,
    hot: HotKeys,
    hot_sweep_at: usize,
    cold_max_key: Key,
    has_cold: bool,
    cold_bloom: ColdBloom,
    disk: Option<DiskReader>,
    disk_blocks: Vec<KeyBlockEntry>,
}

impl Default for KeyStore {
    fn default() -> Self {
        Self {
            len: 0,
            chunks: Vec::new(),
            hot: HotKeys::default(),
            hot_sweep_at: HOT_KEYS_SWEPT,
            cold_max_key: 0,
            has_cold: false,
            cold_bloom: ColdBloom::default(),
            disk: None,
            disk_blocks: Vec::new(),
        }
    }
}

impl KeyStore {
    #[inline]
    fn len(&self) -> usize {
        self.len
    }

    fn rebuild_cold_bloom(&mut self, extra: usize) {
        let mut total = extra;
        for chunk in &self.chunks {
            if let KeyChunk::Cold { count, .. } = chunk {
                total = total.saturating_add(*count as usize);
            }
        }
        let mut bloom = ColdBloom::with_capacity(total);
        let disk = self.disk.as_ref();
        let blocks = &self.disk_blocks;
        for (cidx, chunk) in self.chunks.iter().enumerate() {
            let KeyChunk::Cold { count, wide, raw_len, compressed, .. } = chunk else {
                continue;
            };
            let base = (cidx << KEY_CHUNK_SHIFT) as Ordinal;
            let raw = if compressed.is_empty() {
                read_key_chunk_from_disk(&*disk.expect("disk reader for spilled key chunk").0, blocks, base, *count, *wide)
            } else {
                crate::codec::zstd_decompress_exact(compressed, *raw_len as usize).expect("valid cold key chunk")
            };
            if *wide {
                for bytes in raw.chunks_exact(16) {
                    bloom.insert(u128::from_le_bytes(bytes.try_into().expect("u128")));
                }
            } else {
                for bytes in raw.chunks_exact(8) {
                    bloom.insert(u128::from(u64::from_le_bytes(bytes.try_into().expect("u64"))));
                }
            }
        }
        self.cold_bloom = bloom;
    }

    fn get(&mut self, key: Key) -> Option<Ordinal> {
        if let Some(ord) = self.hot.get_touch(key) {
            return Some(ord);
        }
        if !self.has_cold || key > self.cold_max_key || !self.cold_bloom.might_contain(key) {
            return None;
        }
        let disk = self.disk.as_ref();
        let blocks = &self.disk_blocks;
        for (cidx, chunk) in self.chunks.iter_mut().enumerate() {
            let base = (cidx << KEY_CHUNK_SHIFT) as Ordinal;
            if let Some(local) = chunk.find_in_cold(key, disk, blocks, base) {
                let ord = base + local as Ordinal;
                if self.hot.len() >= self.hot_sweep_at {
                    self.sweep_hot(true);
                }
                self.hot.insert(key, ord | HOT_TOUCHED);
                return Some(ord);
            }
        }
        None
    }

    fn get_or_insert(&mut self, key: Key) -> (Ordinal, bool) {
        if let Some(ord) = self.get(key) {
            return (ord, false);
        }
        let ordinal = Ordinal::try_from(self.len).expect("fewer than 2^32 keys in one table of one run");
        let need_new = match self.chunks.last() {
            None => true,
            Some(last) => last.len() == KEY_CHUNK_LEN,
        };
        if need_new {
            let chunk = if let Ok(k64) = u64::try_from(key) {
                KeyChunk::U64(vec![k64])
            } else {
                KeyChunk::U128(vec![key])
            };
            self.chunks.push(chunk);
        } else {
            let base = ((self.chunks.len() - 1) << KEY_CHUNK_SHIFT) as Ordinal;
            let last = self.chunks.last_mut().expect("non-empty chunks");
            if matches!(last, KeyChunk::Cold { .. }) {
                last.thaw_into_hot(base, &mut self.hot, self.disk.as_ref(), &self.disk_blocks);
            }
            last.push(key);
        }
        self.hot.insert(key, ordinal | HOT_TOUCHED);
        self.len += 1;
        (ordinal, true)
    }

    fn key_at(&self, ordinal: Ordinal) -> Option<Key> {
        let idx = ordinal as usize;
        if idx >= self.len {
            return None;
        }
        let cidx = idx >> KEY_CHUNK_SHIFT;
        let local = idx & (KEY_CHUNK_LEN - 1);
        let base = (cidx << KEY_CHUNK_SHIFT) as Ordinal;
        self.chunks.get(cidx)?.key_at(local, self.disk.as_ref(), &self.disk_blocks, base)
    }

    fn encode_range(&self, first: Ordinal, end: Ordinal) -> Vec<u8> {
        let start = first as usize;
        let stop = (end as usize).min(self.len);
        let mut slice = Vec::with_capacity(stop.saturating_sub(start));
        let mut at = start;
        while at < stop {
            let cidx = at >> KEY_CHUNK_SHIFT;
            let local = at & (KEY_CHUNK_LEN - 1);
            let base = (cidx << KEY_CHUNK_SHIFT) as Ordinal;
            let want = (stop - at).min(KEY_CHUNK_LEN - local);
            match &self.chunks[cidx] {
                KeyChunk::U64(v) => {
                    let take = want.min(v.len() - local);
                    slice.extend(v[local..local + take].iter().map(|&k| u128::from(k)));
                    at += take;
                }
                KeyChunk::U128(v) => {
                    let take = want.min(v.len() - local);
                    slice.extend_from_slice(&v[local..local + take]);
                    at += take;
                }
                KeyChunk::Cold { count, wide, raw_len, compressed, .. } => {
                    let raw = if compressed.is_empty() {
                        read_key_chunk_from_disk(&*self.disk.as_ref().expect("disk reader for spilled key chunk").0, &self.disk_blocks, base, *count, *wide)
                    } else {
                        crate::codec::zstd_decompress_exact(compressed, *raw_len as usize).expect("valid cold key chunk")
                    };
                    let n = *count as usize;
                    let take = want.min(n - local);
                    if *wide {
                        for chunk in raw[local * 16..(local + take) * 16].chunks_exact(16) {
                            slice.push(u128::from_le_bytes(chunk.try_into().expect("u128")));
                        }
                    } else {
                        for chunk in raw[local * 8..(local + take) * 8].chunks_exact(8) {
                            slice.push(u128::from(u64::from_le_bytes(chunk.try_into().expect("u64"))));
                        }
                    }
                    at += take;
                }
            }
        }
        encode_keys(first, &slice)
    }

    pub(super) fn spill_cold_to_disk(&mut self) {
        if self.disk.is_none() || self.disk_blocks.is_empty() {
            return;
        }
        let covered = self.disk_blocks.last().map_or(0, |b| b.first.saturating_add(b.count)) as usize;
        for (cidx, chunk) in self.chunks.iter_mut().enumerate() {
            let base = (cidx << KEY_CHUNK_SHIFT) as Ordinal;
            if let KeyChunk::Cold { count, compressed, .. } = chunk
                && !compressed.is_empty()
                && (base as usize) + (*count as usize) <= covered
            {
                let end = base.saturating_add(*count);
                let start_idx = self.disk_blocks.partition_point(|b| b.first.saturating_add(b.count) <= base);
                let mut span_blocks = 0usize;
                let mut max_block_raw = 0u32;
                for block in &self.disk_blocks[start_idx..] {
                    if block.first >= end {
                        break;
                    }
                    span_blocks += 1;
                    max_block_raw = max_block_raw.max(block.extent.raw);
                    if span_blocks > 16 || max_block_raw > (4 << 20) {
                        break;
                    }
                }
                if span_blocks <= 16 && max_block_raw <= (4 << 20) {
                    *compressed = Vec::new();
                }
            }
        }
    }

    fn freeze_flushed(&mut self, flushed: u32, allow_partial: bool, drop_warm: bool) {
        let flushed = flushed as usize;
        let mut to_freeze = 0usize;
        let mut scan = 0usize;
        for chunk in &self.chunks {
            let clen = chunk.len();
            let end = scan + clen;
            if end > flushed {
                break;
            }
            if !matches!(chunk, KeyChunk::Cold { .. }) && (clen == KEY_CHUNK_LEN || (allow_partial && clen >= 64)) {
                to_freeze = to_freeze.saturating_add(clen);
            }
            scan = end;
        }
        if to_freeze > 0 && self.cold_bloom.needs_grow(to_freeze) {
            self.rebuild_cold_bloom(to_freeze);
        }
        let mut start = 0usize;
        for chunk in &mut self.chunks {
            let clen = chunk.len();
            let end = start + clen;
            if end > flushed {
                break;
            }
            match chunk {
                KeyChunk::Cold { filter, filter_touched, warm, warm_touched, hits, .. } => {
                    if warm.is_some() {
                        if !drop_warm && *warm_touched && *hits >= 256 {
                            *warm_touched = false;
                            *hits = 0;
                        } else {
                            *warm = None;
                            *warm_touched = false;
                            *hits = 0;
                        }
                    }
                    if filter.is_some() {
                        if *filter_touched {
                            *filter_touched = false;
                        } else if drop_warm {
                            *filter = None;
                        }
                    }
                }
                _ if clen == KEY_CHUNK_LEN || (allow_partial && clen >= 64) => {
                    match chunk {
                        KeyChunk::U64(v) => {
                            for &k in v.iter() {
                                self.cold_bloom.insert(u128::from(k));
                            }
                        }
                        KeyChunk::U128(v) => {
                            for &k in v.iter() {
                                self.cold_bloom.insert(k);
                            }
                        }
                        KeyChunk::Cold { .. } => {}
                    }
                    if let Some(max_k) = chunk.try_freeze(&mut self.hot) {
                        if !self.has_cold || max_k > self.cold_max_key {
                            self.cold_max_key = max_k;
                        }
                        self.has_cold = true;
                    }
                }
                _ => {}
            }
            start = end;
        }
        self.sweep_hot(self.has_cold);
    }

    fn sweep_hot(&mut self, evict_cold: bool) {
        self.hot.sweep_touched(&self.chunks, evict_cold);
        self.hot_sweep_at = self.hot.len().saturating_mul(2).max(HOT_KEYS_SWEPT);
    }

    fn load_resumed(&mut self, keys: &[Key]) {
        self.len = keys.len();
        self.chunks.clear();
        self.hot = HotKeys::default();
        self.hot_sweep_at = HOT_KEYS_SWEPT;
        self.cold_max_key = 0;
        self.has_cold = false;
        let cold_estimate = if keys.len() >= 64 { keys.len() } else { 0 };
        self.cold_bloom = ColdBloom::with_capacity(cold_estimate);
        let mut offset = 0usize;
        for slice in keys.chunks(KEY_CHUNK_LEN) {
            if slice.len() == KEY_CHUNK_LEN || slice.len() >= 64 {
                let chunk = KeyChunk::compress_slice(slice);
                if let KeyChunk::Cold { max_key, .. } = &chunk {
                    if !self.has_cold || *max_key > self.cold_max_key {
                        self.cold_max_key = *max_key;
                    }
                    self.has_cold = true;
                    for &k in slice {
                        self.cold_bloom.insert(k);
                    }
                } else {
                    for (i, &k) in slice.iter().enumerate() {
                        self.hot.insert(k, (offset + i) as Ordinal);
                    }
                }
                self.chunks.push(chunk);
            } else {
                let wide = slice.iter().any(|&k| k > u128::from(u64::MAX));
                for (i, &k) in slice.iter().enumerate() {
                    self.hot.insert(k, (offset + i) as Ordinal);
                }
                if wide {
                    self.chunks.push(KeyChunk::U128(slice.to_vec()));
                } else {
                    self.chunks.push(KeyChunk::U64(slice.iter().map(|&k| k as u64).collect()));
                }
            }
            offset += slice.len();
        }
        if !self.has_cold {
            self.cold_bloom = ColdBloom::default();
        }
    }

    fn shrink_if_excess(&mut self) {
        for chunk in &mut self.chunks {
            chunk.shrink_if_excess();
        }
        if self.chunks.capacity() > self.chunks.len().saturating_add(16) {
            self.chunks.shrink_to_fit();
        }
    }

    fn memory_bytes(&self) -> usize {
        let chunks: usize = self.chunks.iter().map(KeyChunk::memory_bytes).sum();
        let vec_meta = self.chunks.capacity() * size_of::<KeyChunk>();
        let hot = self.hot.memory_bytes();
        chunks + vec_meta + hot + self.cold_bloom.memory_bytes()
    }
}

#[derive(Debug)]
enum NarrowNumbers {
    Zero(usize),
    I8(Vec<i8>),
    I16(Vec<i16>),
    I32(Vec<i32>),
    I64(Vec<i64>),
}

impl NarrowNumbers {
    fn resize(&mut self, len: usize) {
        match self {
            NarrowNumbers::Zero(n) => *n = len,
            NarrowNumbers::I8(v) => v.resize(len, 0),
            NarrowNumbers::I16(v) => v.resize(len, 0),
            NarrowNumbers::I32(v) => v.resize(len, 0),
            NarrowNumbers::I64(v) => v.resize(len, 0),
        }
    }

    #[inline]
    fn get(&self, at: usize) -> i64 {
        match self {
            NarrowNumbers::Zero(_) => 0,
            NarrowNumbers::I8(v) => i64::from(v[at]),
            NarrowNumbers::I16(v) => i64::from(v[at]),
            NarrowNumbers::I32(v) => i64::from(v[at]),
            NarrowNumbers::I64(v) => v[at],
        }
    }

    fn set(&mut self, at: usize, value: i64) {
        match self {
            NarrowNumbers::Zero(n) => {
                if value == 0 {
                    return;
                }
                let len = *n;
                if let Ok(v8) = i8::try_from(value) {
                    let mut v = vec![0i8; len];
                    v[at] = v8;
                    *self = NarrowNumbers::I8(v);
                } else if let Ok(v16) = i16::try_from(value) {
                    let mut v = vec![0i16; len];
                    v[at] = v16;
                    *self = NarrowNumbers::I16(v);
                } else if let Ok(v32) = i32::try_from(value) {
                    let mut v = vec![0i32; len];
                    v[at] = v32;
                    *self = NarrowNumbers::I32(v);
                } else {
                    let mut v = vec![0i64; len];
                    v[at] = value;
                    *self = NarrowNumbers::I64(v);
                }
            }
            NarrowNumbers::I8(v) => {
                if let Ok(v8) = i8::try_from(value) {
                    v[at] = v8;
                } else if let Ok(v16) = i16::try_from(value) {
                    let mut next: Vec<i16> = v.iter().map(|&x| i16::from(x)).collect();
                    next[at] = v16;
                    *self = NarrowNumbers::I16(next);
                } else if let Ok(v32) = i32::try_from(value) {
                    let mut next: Vec<i32> = v.iter().map(|&x| i32::from(x)).collect();
                    next[at] = v32;
                    *self = NarrowNumbers::I32(next);
                } else {
                    let mut next: Vec<i64> = v.iter().map(|&x| i64::from(x)).collect();
                    next[at] = value;
                    *self = NarrowNumbers::I64(next);
                }
            }
            NarrowNumbers::I16(v) => {
                if let Ok(v16) = i16::try_from(value) {
                    v[at] = v16;
                } else if let Ok(v32) = i32::try_from(value) {
                    let mut next: Vec<i32> = v.iter().map(|&x| i32::from(x)).collect();
                    next[at] = v32;
                    *self = NarrowNumbers::I32(next);
                } else {
                    let mut next: Vec<i64> = v.iter().map(|&x| i64::from(x)).collect();
                    next[at] = value;
                    *self = NarrowNumbers::I64(next);
                }
            }
            NarrowNumbers::I32(v) => {
                if let Ok(v32) = i32::try_from(value) {
                    v[at] = v32;
                } else {
                    let mut next: Vec<i64> = v.iter().map(|&x| i64::from(x)).collect();
                    next[at] = value;
                    *self = NarrowNumbers::I64(next);
                }
            }
            NarrowNumbers::I64(v) => {
                v[at] = value;
            }
        }
    }
}

impl NarrowNumbers {
    fn shrink_if_excess(&mut self) {
        fn trim<T>(v: &mut Vec<T>) {
            if v.capacity() > v.len().saturating_add(v.len() / 4).saturating_add(64) {
                v.shrink_to_fit();
            }
        }
        match self {
            NarrowNumbers::Zero(_) => {}
            NarrowNumbers::I8(v) => trim(v),
            NarrowNumbers::I16(v) => trim(v),
            NarrowNumbers::I32(v) => trim(v),
            NarrowNumbers::I64(v) => trim(v),
        }
    }
}

#[derive(Debug, Default)]
struct BytesArena {
    spans: Vec<(u32, u32)>,
    heap: Vec<u8>,
    dead: usize,
    missing: HashMap<u16, StringId>,
}

impl BytesArena {
    fn get(&self, at: usize) -> &[u8] {
        let (offset, len) = self.spans[at];
        if len == 0 {
            return &[];
        }
        let start = offset as usize;
        &self.heap[start..start + len as usize]
    }

    fn set(&mut self, states: &[u8], at: usize, value: &[u8]) -> (u64, u64) {
        let (old_off, old_len) = self.spans[at];
        if old_len > 0 {
            if value.len() <= old_len as usize {
                let start = old_off as usize;
                self.heap[start..start + value.len()].copy_from_slice(value);
                self.spans[at] = (old_off, value.len() as u32);
                self.dead += old_len as usize - value.len();
                return (u64::from(old_len), value.len() as u64);
            }
            self.dead += old_len as usize;
        }
        if value.is_empty() {
            self.spans[at] = (0, 0);
            return (u64::from(old_len), 0);
        }
        if self.heap.len().saturating_add(value.len()) > u32::MAX as usize || (self.dead > 4_096 && self.dead * 2 > self.heap.len()) {
            self.spans[at] = (0, 0);
            self.compact(states);
        }
        let offset = u32::try_from(self.heap.len()).expect("column bytes arena under 4 GiB");
        self.heap.extend_from_slice(value);
        self.spans[at] = (offset, u32::try_from(value.len()).expect("cell bytes under 4 GiB"));
        (u64::from(old_len), value.len() as u64)
    }

    fn clear(&mut self, states: &[u8], at: usize) -> u64 {
        let (_, old_len) = self.spans[at];
        if old_len > 0 {
            self.dead += old_len as usize;
            self.spans[at] = (0, 0);
            if self.dead > 4_096 && self.dead * 2 > self.heap.len() {
                self.compact(states);
            }
        }
        u64::from(old_len)
    }

    fn compact(&mut self, states: &[u8]) {
        let live_bytes = self.heap.len().saturating_sub(self.dead);
        let mut next = Vec::with_capacity(live_bytes);
        for (at, span) in self.spans.iter_mut().enumerate() {
            if states.get(at).copied() == Some(VALUE) && span.1 > 0 {
                let start = span.0 as usize;
                let new_off = next.len() as u32;
                next.extend_from_slice(&self.heap[start..start + span.1 as usize]);
                span.0 = new_off;
            } else {
                *span = (0, 0);
            }
        }
        self.heap = next;
        self.dead = 0;
    }
}

#[derive(Debug)]
enum ColumnValues {
    Number(NarrowNumbers),
    Bytes(BytesArena),
}

#[derive(Debug)]
enum EpochSnapshot {
    Deferred,
    Held(Vec<u8>),
    HeldCompressed { raw_len: usize, compressed: Vec<u8> },
    Committed,
}

impl EpochSnapshot {
    fn is_uncommitted(&self) -> bool {
        !matches!(self, EpochSnapshot::Committed)
    }

    fn is_held(&self) -> bool {
        matches!(self, EpochSnapshot::Held(_) | EpochSnapshot::HeldCompressed { .. })
    }

    fn capacity(&self) -> usize {
        match self {
            EpochSnapshot::Held(bytes) => bytes.capacity(),
            EpochSnapshot::HeldCompressed { compressed, .. } => compressed.capacity(),
            EpochSnapshot::Deferred | EpochSnapshot::Committed => 0,
        }
    }
}

#[derive(Debug)]
struct OpenEpoch {
    first: Hour,
    keys: usize,
    snapshot: EpochSnapshot,
    run: ChangeRun,
    written: Hour,
    committed: u32,
    applied: u64,
}

#[derive(Clone, Copy, Debug)]
enum PendingValue {
    Number(i64),
    Bytes(u32, u32),
    Missing(StringId),
    Unrecorded,
    Absent,
}

impl PendingValue {
    #[inline]
    fn as_cell<'a>(self, bytes: &'a [u8]) -> Cell<'a> {
        match self {
            PendingValue::Number(v) => Cell::Value(Value::Number(v)),
            PendingValue::Bytes(off, len) => Cell::Value(Value::Bytes(&bytes[off as usize..(off + len) as usize])),
            PendingValue::Missing(r) => Cell::Missing(r),
            PendingValue::Unrecorded => Cell::Unrecorded,
            PendingValue::Absent => Cell::Absent,
        }
    }
}

const KEPT_PENDING_CELLS: usize = 64;
const KEPT_PENDING_BYTES: usize = 4096;
const SNAPSHOT_FLUSH_BYTES: usize = 256 << 10;
const PART_FLUSH_BYTES: usize = 2 * SNAPSHOT_FLUSH_BYTES;

#[derive(Clone, Copy, Debug)]
struct SparseNum {
    value: i64,
    local: u16,
    state: u8,
}

impl SparseNum {
    #[inline]
    fn as_cell(self) -> Cell<'static> {
        match State::from_bits(self.state) {
            State::Value => Cell::Value(Value::Number(self.value)),
            State::Missing => Cell::Missing(reason_of(self.value)),
            State::Unrecorded => Cell::Unrecorded,
            State::Absent => Cell::Absent,
        }
    }
}

#[derive(Debug)]
enum SparseBytes {
    Bytes(Box<[u8]>),
    Missing(StringId),
    Unrecorded,
}

impl SparseBytes {
    #[inline]
    fn as_cell(&self) -> Cell<'_> {
        match self {
            SparseBytes::Bytes(b) => Cell::Value(Value::Bytes(b)),
            SparseBytes::Missing(r) => Cell::Missing(*r),
            SparseBytes::Unrecorded => Cell::Unrecorded,
        }
    }
}

const COL_CHUNK_SHIFT: u32 = 10;
const COL_CHUNK_LEN: usize = 1 << COL_CHUNK_SHIFT;
const COL_CHUNK_MASK: usize = COL_CHUNK_LEN - 1;
const SPARSE_PROMOTE_LEN: usize = 64;
const SPARSE_DEMOTE_LEN: usize = 48;
const FREEZE_MIN_BYTES: usize = 1_024;

#[derive(Debug)]
struct DenseChunk {
    states: Vec<u8>,
    data: ColumnValues,
    non_absent: u16,
    touches: u8,
    idle: u8,
    last_hour: Hour,
}

impl DenseChunk {
    fn new(kind: ColumnKind) -> Self {
        let data = match kind {
            ColumnKind::Number => ColumnValues::Number(NarrowNumbers::Zero(0)),
            ColumnKind::Bytes => ColumnValues::Bytes(BytesArena::default()),
        };
        Self { states: Vec::new(), data, non_absent: 0, touches: 1, idle: 0, last_hour: Hour::MIN }
    }

    #[inline]
    fn get(&self, local: u16) -> Cell<'_> {
        let at = usize::from(local);
        match self.states.get(at).map(|&state| State::from_bits(state)) {
            None | Some(State::Absent) => Cell::Absent,
            Some(State::Value) => match &self.data {
                ColumnValues::Number(numbers) => Cell::Value(Value::Number(numbers.get(at))),
                ColumnValues::Bytes(arena) => Cell::Value(Value::Bytes(arena.get(at))),
            },
            Some(State::Missing) => match &self.data {
                ColumnValues::Number(numbers) => Cell::Missing(reason_of(numbers.get(at))),
                ColumnValues::Bytes(arena) => Cell::Missing(arena.missing.get(&local).copied().unwrap_or(StringId(0))),
            },
            Some(State::Unrecorded) => Cell::Unrecorded,
        }
    }

    fn grow(&mut self, len: usize) {
        if self.states.len() < len {
            self.states.resize(len, ABSENT);
            match &mut self.data {
                ColumnValues::Number(numbers) => numbers.resize(len),
                ColumnValues::Bytes(arena) => arena.spans.resize(len, (0, 0)),
            }
        }
    }

    fn store(&mut self, local: u16, cell: Cell<'_>) -> (bool, bool, u64, u64) {
        self.touches = self.touches.saturating_add(1);
        self.idle = 0;
        let at = usize::from(local);
        self.grow(at + 1);
        let was_state = self.states[at];
        let was_value = was_state == VALUE;
        let (old_bytes, new_bytes, state) = match (&mut self.data, cell) {
            (ColumnValues::Number(numbers), Cell::Value(Value::Number(value))) => {
                numbers.set(at, value);
                (0, 0, VALUE)
            }
            (ColumnValues::Number(numbers), Cell::Missing(reason)) => {
                numbers.set(at, reason_slot(reason));
                (0, 0, State::Missing as u8)
            }
            (ColumnValues::Number(numbers), Cell::Unrecorded) => {
                numbers.set(at, 0);
                (0, 0, State::Unrecorded as u8)
            }
            (ColumnValues::Number(numbers), Cell::Absent) => {
                numbers.set(at, 0);
                (0, 0, ABSENT)
            }
            (ColumnValues::Bytes(arena), Cell::Value(Value::Bytes(value))) => {
                let (old_len, new_len) = arena.set(&self.states, at, value);
                arena.missing.remove(&local);
                (old_len, new_len, VALUE)
            }
            (ColumnValues::Bytes(arena), Cell::Missing(reason)) => {
                let old_len = arena.clear(&self.states, at);
                arena.missing.insert(local, reason);
                (old_len, 0, State::Missing as u8)
            }
            (ColumnValues::Bytes(arena), Cell::Unrecorded) => {
                let old_len = arena.clear(&self.states, at);
                arena.missing.remove(&local);
                (old_len, 0, State::Unrecorded as u8)
            }
            (ColumnValues::Bytes(arena), Cell::Absent) => {
                let old_len = arena.clear(&self.states, at);
                arena.missing.remove(&local);
                (old_len, 0, ABSENT)
            }
            _ => unreachable!("cell kind matches column kind"),
        };
        self.states[at] = state;
        match (was_state != ABSENT, state != ABSENT) {
            (false, true) => self.non_absent = self.non_absent.saturating_add(1),
            (true, false) => self.non_absent = self.non_absent.saturating_sub(1),
            _ => {}
        }
        (was_value, state == VALUE, old_bytes, new_bytes)
    }

    fn raw_memory_bytes(&self) -> usize {
        let data = match &self.data {
            ColumnValues::Number(NarrowNumbers::Zero(_)) => 0,
            ColumnValues::Number(NarrowNumbers::I8(v)) => v.len(),
            ColumnValues::Number(NarrowNumbers::I16(v)) => v.len() * 2,
            ColumnValues::Number(NarrowNumbers::I32(v)) => v.len() * 4,
            ColumnValues::Number(NarrowNumbers::I64(v)) => v.len() * 8,
            ColumnValues::Bytes(arena) => arena.spans.len() * 8 + arena.heap.len() + arena.missing.len() * 6,
        };
        self.states.len() + data
    }

    fn to_sparse_chunk(&self) -> ColumnChunk {
        match &self.data {
            ColumnValues::Number(nums) => {
                let mut entries = Vec::with_capacity(usize::from(self.non_absent));
                for (at, &state) in self.states.iter().enumerate() {
                    if state == ABSENT {
                        continue;
                    }
                    let local = at as u16;
                    let value = match State::from_bits(state) {
                        State::Value | State::Missing => nums.get(at),
                        State::Unrecorded => 0,
                        State::Absent => continue,
                    };
                    entries.push(SparseNum { value, local, state });
                }
                ColumnChunk::SparseNum(entries)
            }
            ColumnValues::Bytes(arena) => {
                let mut entries = Vec::with_capacity(usize::from(self.non_absent));
                for (at, &state) in self.states.iter().enumerate() {
                    if state == ABSENT {
                        continue;
                    }
                    let local = at as u16;
                    let cell = match State::from_bits(state) {
                        State::Value => SparseBytes::Bytes(arena.get(at).into()),
                        State::Missing => SparseBytes::Missing(arena.missing.get(&local).copied().unwrap_or(StringId(0))),
                        State::Unrecorded => SparseBytes::Unrecorded,
                        State::Absent => continue,
                    };
                    entries.push((local, cell));
                }
                ColumnChunk::SparseBytes(entries)
            }
        }
    }

    fn from_sparse_num(entries: Vec<SparseNum>) -> Box<DenseChunk> {
        let len = entries.last().map_or(0, |e| usize::from(e.local) + 1);
        let mut dense = Box::new(DenseChunk::new(ColumnKind::Number));
        dense.grow(len);
        let ColumnValues::Number(nums) = &mut dense.data else { unreachable!() };
        for entry in entries {
            let at = usize::from(entry.local);
            if entry.state == VALUE || entry.state == State::Missing as u8 {
                nums.set(at, entry.value);
            }
            dense.states[at] = entry.state;
            dense.non_absent = dense.non_absent.saturating_add(1);
        }
        dense
    }

    fn from_sparse_bytes(entries: Vec<(u16, SparseBytes)>) -> Box<DenseChunk> {
        let len = entries.last().map_or(0, |&(local, _)| usize::from(local) + 1);
        let mut dense = Box::new(DenseChunk::new(ColumnKind::Bytes));
        dense.grow(len);
        let ColumnValues::Bytes(arena) = &mut dense.data else { unreachable!() };
        for (local, cell) in entries {
            let at = usize::from(local);
            let st = match cell {
                SparseBytes::Bytes(b) => {
                    let _ = arena.set(&dense.states, at, &b);
                    VALUE
                }
                SparseBytes::Missing(r) => {
                    arena.missing.insert(local, r);
                    State::Missing as u8
                }
                SparseBytes::Unrecorded => State::Unrecorded as u8,
            };
            dense.states[at] = st;
            dense.non_absent = dense.non_absent.saturating_add(1);
        }
        dense
    }

    fn freeze(&mut self, min_bytes: usize, tight: bool) -> Option<Box<FrozenChunk>> {
        if let ColumnValues::Bytes(arena) = &mut self.data
            && arena.dead > 0
        {
            arena.compact(&self.states);
        }
        let raw_est = self.raw_memory_bytes();
        if raw_est < min_bytes {
            return None;
        }
        let mut raw = Vec::with_capacity(raw_est + 32);
        raw.extend_from_slice(&(self.states.len() as u16).to_le_bytes());
        raw.extend_from_slice(&self.states);
        match &self.data {
            ColumnValues::Number(NarrowNumbers::Zero(n)) => {
                raw.push(0);
                raw.extend_from_slice(&(*n as u16).to_le_bytes());
            }
            ColumnValues::Number(NarrowNumbers::I8(v)) => {
                raw.push(1);
                raw.extend_from_slice(&(v.len() as u16).to_le_bytes());
                raw.extend(v.iter().map(|&x| x as u8));
            }
            ColumnValues::Number(NarrowNumbers::I16(v)) => {
                raw.push(2);
                raw.extend_from_slice(&(v.len() as u16).to_le_bytes());
                for &x in v {
                    raw.extend_from_slice(&x.to_le_bytes());
                }
            }
            ColumnValues::Number(NarrowNumbers::I32(v)) => {
                raw.push(3);
                raw.extend_from_slice(&(v.len() as u16).to_le_bytes());
                for &x in v {
                    raw.extend_from_slice(&x.to_le_bytes());
                }
            }
            ColumnValues::Number(NarrowNumbers::I64(v)) => {
                raw.push(4);
                raw.extend_from_slice(&(v.len() as u16).to_le_bytes());
                for &x in v {
                    raw.extend_from_slice(&x.to_le_bytes());
                }
            }
            ColumnValues::Bytes(arena) => {
                raw.push(5);
                raw.extend_from_slice(&(arena.spans.len() as u16).to_le_bytes());
                for &(off, len) in &arena.spans {
                    raw.extend_from_slice(&off.to_le_bytes());
                    raw.extend_from_slice(&len.to_le_bytes());
                }
                raw.extend_from_slice(&(arena.heap.len() as u32).to_le_bytes());
                raw.extend_from_slice(&arena.heap);
                raw.extend_from_slice(&(arena.missing.len() as u16).to_le_bytes());
                for (&local, &sid) in &arena.missing {
                    raw.extend_from_slice(&local.to_le_bytes());
                    raw.extend_from_slice(&sid.0.to_le_bytes());
                }
            }
        }
        let mut compressed = crate::codec::zstd_compress_fast(&raw)?;
        let rejected = if tight {
            compressed.len().saturating_mul(10) >= raw.len().saturating_mul(9)
        } else {
            compressed.len().saturating_mul(5) >= raw.len().saturating_mul(4)
        };
        if rejected {
            return None;
        }
        compressed.shrink_to_fit();
        Some(Box::new(FrozenChunk {
            non_absent: self.non_absent,
            idle: self.idle,
            last_hour: self.last_hour,
            raw_len: raw.len() as u32,
            compressed,
        }))
    }

    fn thaw(frozen: &FrozenChunk) -> Box<DenseChunk> {
        let raw = crate::codec::zstd_decompress_exact(&frozen.compressed, frozen.raw_len as usize).expect("valid frozen chunk");
        let mut at = 0usize;
        let read_u16 = |raw: &[u8], at: &mut usize| -> u16 {
            let v = u16::from_le_bytes([raw[*at], raw[*at + 1]]);
            *at += 2;
            v
        };
        let read_u32 = |raw: &[u8], at: &mut usize| -> u32 {
            let v = u32::from_le_bytes(raw[*at..*at + 4].try_into().expect("u32"));
            *at += 4;
            v
        };
        let states_len = usize::from(read_u16(&raw, &mut at));
        let states = raw[at..at + states_len].to_vec();
        at += states_len;
        let tag = raw[at];
        at += 1;
        let data = match tag {
            0 => {
                let n = usize::from(read_u16(&raw, &mut at));
                ColumnValues::Number(NarrowNumbers::Zero(n))
            }
            1 => {
                let n = usize::from(read_u16(&raw, &mut at));
                let v: Vec<i8> = raw[at..at + n].iter().map(|&b| b as i8).collect();
                at += n;
                ColumnValues::Number(NarrowNumbers::I8(v))
            }
            2 => {
                let n = usize::from(read_u16(&raw, &mut at));
                let mut v = Vec::with_capacity(n);
                for chunk in raw[at..at + n * 2].chunks_exact(2) {
                    v.push(i16::from_le_bytes([chunk[0], chunk[1]]));
                }
                at += n * 2;
                ColumnValues::Number(NarrowNumbers::I16(v))
            }
            3 => {
                let n = usize::from(read_u16(&raw, &mut at));
                let mut v = Vec::with_capacity(n);
                for chunk in raw[at..at + n * 4].chunks_exact(4) {
                    v.push(i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                at += n * 4;
                ColumnValues::Number(NarrowNumbers::I32(v))
            }
            4 => {
                let n = usize::from(read_u16(&raw, &mut at));
                let mut v = Vec::with_capacity(n);
                for chunk in raw[at..at + n * 8].chunks_exact(8) {
                    v.push(i64::from_le_bytes(chunk.try_into().expect("i64")));
                }
                at += n * 8;
                ColumnValues::Number(NarrowNumbers::I64(v))
            }
            5 => {
                let spans_len = usize::from(read_u16(&raw, &mut at));
                let mut spans = Vec::with_capacity(spans_len);
                for chunk in raw[at..at + spans_len * 8].chunks_exact(8) {
                    let off = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    let len = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                    spans.push((off, len));
                }
                at += spans_len * 8;
                let heap_len = read_u32(&raw, &mut at) as usize;
                let heap = raw[at..at + heap_len].to_vec();
                at += heap_len;
                let missing_len = usize::from(read_u16(&raw, &mut at));
                let mut missing = HashMap::with_capacity(missing_len);
                for chunk in raw[at..at + missing_len * 6].chunks_exact(6) {
                    let local = u16::from_le_bytes([chunk[0], chunk[1]]);
                    let sid = u32::from_le_bytes([chunk[2], chunk[3], chunk[4], chunk[5]]);
                    missing.insert(local, StringId(sid));
                }
                at += missing_len * 6;
                ColumnValues::Bytes(BytesArena { spans, heap, dead: 0, missing })
            }
            other => unreachable!("unknown frozen chunk tag {other}"),
        };
        debug_assert_eq!(at, raw.len());
        Box::new(DenseChunk { states, data, non_absent: frozen.non_absent, touches: 0, idle: 0, last_hour: frozen.last_hour })
    }

    fn emit_snapshot(&self, chunk_len: usize, builder: &mut SnapshotBuilder) {
        let sub_chunks = chunk_len.div_ceil(SNAPSHOT_CHUNK);
        let mut padded_states = [ABSENT; SNAPSHOT_CHUNK];
        let mut padded_spans = [(0u32, 0u32); SNAPSHOT_CHUNK];
        for sub in 0..sub_chunks {
            let start = sub * SNAPSHOT_CHUNK;
            let end = (start + SNAPSHOT_CHUNK).min(chunk_len);
            let sub_len = end - start;
            if start >= self.states.len() {
                builder.push_absent();
                continue;
            }
            let avail = end.min(self.states.len());
            let states_slice = if avail == end {
                &self.states[start..end]
            } else {
                let copy_len = avail - start;
                padded_states[..copy_len].copy_from_slice(&self.states[start..avail]);
                padded_states[copy_len..sub_len].fill(ABSENT);
                &padded_states[..sub_len]
            };
            match &self.data {
                ColumnValues::Number(nums) => {
                    let nlen = self.states.len();
                    builder.push_dense_numbers(states_slice, |rel| {
                        let idx = start + rel;
                        if idx < nlen { nums.get(idx) } else { 0 }
                    });
                }
                ColumnValues::Bytes(arena) => {
                    let spans_slice = if avail == end && arena.spans.len() >= end {
                        &arena.spans[start..end]
                    } else {
                        let copy_len = arena.spans.len().min(end).saturating_sub(start);
                        if copy_len > 0 {
                            padded_spans[..copy_len].copy_from_slice(&arena.spans[start..start + copy_len]);
                        }
                        padded_spans[copy_len..sub_len].fill((0, 0));
                        &padded_spans[..sub_len]
                    };
                    builder.push_dense_bytes(states_slice, spans_slice, &arena.heap, &arena.missing, start as u16);
                }
            }
        }
    }
}

#[derive(Debug)]
struct FrozenChunk {
    non_absent: u16,
    idle: u8,
    last_hour: Hour,
    raw_len: u32,
    compressed: Vec<u8>,
}

#[derive(Debug)]
enum ColumnChunk {
    Empty,
    SparseNum(Vec<SparseNum>),
    SparseBytes(Vec<(u16, SparseBytes)>),
    Dense(Box<DenseChunk>),
    Frozen(Box<FrozenChunk>),
    OnDisk,
}

impl ColumnChunk {
    #[inline]
    fn get(&self, local: u16) -> Cell<'_> {
        match self {
            ColumnChunk::Empty => Cell::Absent,
            ColumnChunk::SparseNum(entries) => match entries.binary_search_by_key(&local, |e| e.local) {
                Ok(idx) => entries[idx].as_cell(),
                Err(_) => Cell::Absent,
            },
            ColumnChunk::SparseBytes(entries) => match entries.binary_search_by_key(&local, |&(k, _)| k) {
                Ok(idx) => entries[idx].1.as_cell(),
                Err(_) => Cell::Absent,
            },
            ColumnChunk::Dense(dense) => dense.get(local),
            ColumnChunk::Frozen(_) | ColumnChunk::OnDisk => unreachable!("get() called on frozen/disk chunk"),
        }
    }

    #[inline]
    fn is_absent(&self, local: u16) -> bool {
        match self {
            ColumnChunk::Empty => true,
            ColumnChunk::SparseNum(entries) => entries.binary_search_by_key(&local, |e| e.local).is_err(),
            ColumnChunk::SparseBytes(entries) => entries.binary_search_by_key(&local, |&(k, _)| k).is_err(),
            ColumnChunk::Dense(dense) => dense.states.get(usize::from(local)).copied().unwrap_or(ABSENT) == ABSENT,
            ColumnChunk::Frozen(_) | ColumnChunk::OnDisk => false,
        }
    }

    #[inline]
    fn ensure_thawed(&mut self) {
        if let ColumnChunk::Frozen(frozen) = self {
            let dense = DenseChunk::thaw(frozen);
            *self = ColumnChunk::Dense(dense);
        }
    }

    fn store(&mut self, kind: ColumnKind, local: u16, cell: Cell<'_>) -> (bool, bool, u64, u64) {
        self.ensure_thawed();
        match self {
            ColumnChunk::Empty => {
                if matches!(cell, Cell::Absent) {
                    return (false, false, 0, 0);
                }
                match kind {
                    ColumnKind::Number => {
                        let (entry, is_val) = match cell {
                            Cell::Value(Value::Number(v)) => (SparseNum { value: v, local, state: VALUE }, true),
                            Cell::Missing(r) => (SparseNum { value: reason_slot(r), local, state: State::Missing as u8 }, false),
                            Cell::Unrecorded => (SparseNum { value: 0, local, state: State::Unrecorded as u8 }, false),
                            _ => unreachable!("number cell matches column kind"),
                        };
                        *self = ColumnChunk::SparseNum(vec![entry]);
                        (false, is_val, 0, 0)
                    }
                    ColumnKind::Bytes => {
                        let (sc, is_val, new_b) = match cell {
                            Cell::Value(Value::Bytes(b)) => (SparseBytes::Bytes(b.into()), true, b.len() as u64),
                            Cell::Missing(r) => (SparseBytes::Missing(r), false, 0),
                            Cell::Unrecorded => (SparseBytes::Unrecorded, false, 0),
                            _ => unreachable!("bytes cell matches column kind"),
                        };
                        *self = ColumnChunk::SparseBytes(vec![(local, sc)]);
                        (false, is_val, 0, new_b)
                    }
                }
            }
            ColumnChunk::SparseNum(entries) => {
                let res = entries.binary_search_by_key(&local, |e| e.local);
                match cell {
                    Cell::Absent => match res {
                        Err(_) => (false, false, 0, 0),
                        Ok(idx) => {
                            let old = entries.remove(idx);
                            let was_val = old.state == VALUE;
                            if entries.is_empty() {
                                *self = ColumnChunk::Empty;
                            }
                            (was_val, false, 0, 0)
                        }
                    },
                    other => {
                        let (entry, is_val) = match other {
                            Cell::Value(Value::Number(v)) => (SparseNum { value: v, local, state: VALUE }, true),
                            Cell::Missing(r) => (SparseNum { value: reason_slot(r), local, state: State::Missing as u8 }, false),
                            Cell::Unrecorded => (SparseNum { value: 0, local, state: State::Unrecorded as u8 }, false),
                            _ => unreachable!("number cell matches column kind"),
                        };
                        let was_val = match res {
                            Ok(idx) => {
                                let old = std::mem::replace(&mut entries[idx], entry);
                                old.state == VALUE
                            }
                            Err(idx) => {
                                entries.insert(idx, entry);
                                false
                            }
                        };
                        if entries.len() > SPARSE_PROMOTE_LEN {
                            let taken = std::mem::take(entries);
                            *self = ColumnChunk::Dense(DenseChunk::from_sparse_num(taken));
                        }
                        (was_val, is_val, 0, 0)
                    }
                }
            }
            ColumnChunk::SparseBytes(entries) => {
                let res = entries.binary_search_by_key(&local, |&(k, _)| k);
                match cell {
                    Cell::Absent => match res {
                        Err(_) => (false, false, 0, 0),
                        Ok(idx) => {
                            let (_, old) = entries.remove(idx);
                            let (was_val, old_b) = match old {
                                SparseBytes::Bytes(b) => (true, b.len() as u64),
                                _ => (false, 0),
                            };
                            if entries.is_empty() {
                                *self = ColumnChunk::Empty;
                            }
                            (was_val, false, old_b, 0)
                        }
                    },
                    other => {
                        let (sc, is_val, new_b) = match other {
                            Cell::Value(Value::Bytes(b)) => (SparseBytes::Bytes(b.into()), true, b.len() as u64),
                            Cell::Missing(r) => (SparseBytes::Missing(r), false, 0),
                            Cell::Unrecorded => (SparseBytes::Unrecorded, false, 0),
                            _ => unreachable!("bytes cell matches column kind"),
                        };
                        let (was_val, old_b) = match res {
                            Ok(idx) => {
                                let old = std::mem::replace(&mut entries[idx].1, sc);
                                match old {
                                    SparseBytes::Bytes(b) => (true, b.len() as u64),
                                    _ => (false, 0),
                                }
                            }
                            Err(idx) => {
                                entries.insert(idx, (local, sc));
                                (false, 0)
                            }
                        };
                        if entries.len() > SPARSE_PROMOTE_LEN {
                            let taken = std::mem::take(entries);
                            *self = ColumnChunk::Dense(DenseChunk::from_sparse_bytes(taken));
                        }
                        (was_val, is_val, old_b, new_b)
                    }
                }
            }
            ColumnChunk::Dense(dense) => {
                let delta = dense.store(local, cell);
                if dense.non_absent == 0 {
                    *self = ColumnChunk::Empty;
                }
                delta
            }
            ColumnChunk::Frozen(_) | ColumnChunk::OnDisk => unreachable!("chunk thawed"),
        }
    }

    fn emit_snapshot(&self, _kind: ColumnKind, chunk_len: usize, builder: &mut SnapshotBuilder) {
        let sub_chunks = chunk_len.div_ceil(SNAPSHOT_CHUNK);
        match self {
            ColumnChunk::Empty => builder.push_absent_many(sub_chunks),
            ColumnChunk::SparseNum(entries) => {
                let mut pos = 0usize;
                let mut sub_entries: Vec<(u16, u8, i64)> = Vec::new();
                for sub in 0..sub_chunks {
                    let base = sub * SNAPSHOT_CHUNK;
                    let end = (base + SNAPSHOT_CHUNK).min(chunk_len);
                    sub_entries.clear();
                    while pos < entries.len() && usize::from(entries[pos].local) < end {
                        let off = (usize::from(entries[pos].local) - base) as u16;
                        sub_entries.push((off, entries[pos].state, entries[pos].value));
                        pos += 1;
                    }
                    builder.push_sparse_numbers(end - base, &sub_entries);
                }
            }
            ColumnChunk::SparseBytes(entries) => {
                let mut pos = 0usize;
                let mut sub_entries: Vec<(u16, u8, i64, &[u8])> = Vec::new();
                for sub in 0..sub_chunks {
                    let base = sub * SNAPSHOT_CHUNK;
                    let end = (base + SNAPSHOT_CHUNK).min(chunk_len);
                    sub_entries.clear();
                    while pos < entries.len() && usize::from(entries[pos].0) < end {
                        let off = (usize::from(entries[pos].0) - base) as u16;
                        match &entries[pos].1 {
                            SparseBytes::Bytes(b) => sub_entries.push((off, VALUE, b.len() as i64, b.as_ref())),
                            SparseBytes::Missing(r) => sub_entries.push((off, State::Missing as u8, reason_slot(*r), &[][..])),
                            SparseBytes::Unrecorded => sub_entries.push((off, State::Unrecorded as u8, 0, &[][..])),
                        }
                        pos += 1;
                    }
                    builder.push_sparse_bytes(end - base, &sub_entries);
                }
            }
            ColumnChunk::Dense(dense) => dense.emit_snapshot(chunk_len, builder),
            ColumnChunk::Frozen(frozen) => {
                let dense = DenseChunk::thaw(frozen);
                dense.emit_snapshot(chunk_len, builder);
            }
            ColumnChunk::OnDisk => unreachable!("disk chunk decoded before emit_snapshot"),
        }
    }

    fn trim(&mut self, may_freeze: bool, tight: bool, current_hour: Option<Hour>) {
        match self {
            ColumnChunk::Empty | ColumnChunk::OnDisk => {}
            ColumnChunk::Frozen(frozen) => {
                if may_freeze {
                    frozen.idle = frozen.idle.saturating_add(1);
                }
            }
            ColumnChunk::SparseNum(entries) => {
                if entries.is_empty() {
                    *self = ColumnChunk::Empty;
                } else if entries.capacity() > entries.len().saturating_mul(2).saturating_add(16) {
                    entries.shrink_to_fit();
                }
            }
            ColumnChunk::SparseBytes(entries) => {
                if entries.is_empty() {
                    *self = ColumnChunk::Empty;
                } else {
                    let bytes_total: usize = entries
                        .iter()
                        .map(|(_, sc)| match sc {
                            SparseBytes::Bytes(b) => b.len(),
                            _ => 0,
                        })
                        .sum();
                    if may_freeze && tight && bytes_total >= 2_048 {
                        let taken = std::mem::take(entries);
                        let mut dense = DenseChunk::from_sparse_bytes(taken);
                        if let Some(frozen) = dense.freeze(1_024, true) {
                            *self = ColumnChunk::Frozen(frozen);
                        } else {
                            *self = ColumnChunk::Dense(dense);
                        }
                    } else if entries.capacity() > entries.len().saturating_mul(2).saturating_add(16) {
                        entries.shrink_to_fit();
                    }
                }
            }
            ColumnChunk::Dense(dense) => {
                if dense.non_absent == 0 {
                    *self = ColumnChunk::Empty;
                    return;
                }
                let demote_ok = match &dense.data {
                    ColumnValues::Number(_) => true,
                    ColumnValues::Bytes(arena) => arena.heap.len().saturating_sub(arena.dead) < 2_048,
                };
                if usize::from(dense.non_absent) <= SPARSE_DEMOTE_LEN && demote_ok {
                    *self = dense.to_sparse_chunk();
                    return;
                }
                let touches = dense.touches;
                if may_freeze {
                    if touches == 0 {
                        dense.idle = dense.idle.saturating_add(1);
                    } else {
                        dense.idle = 0;
                        dense.touches = 0;
                    }
                }
                if dense.states.capacity() > dense.states.len().saturating_add(dense.states.len() / 4).saturating_add(64) {
                    dense.states.shrink_to_fit();
                }
                match &mut dense.data {
                    ColumnValues::Number(nums) => nums.shrink_if_excess(),
                    ColumnValues::Bytes(arena) => {
                        let dead_limit = if tight { 1_024 } else { 4_096 };
                        if arena.dead > dead_limit {
                            arena.compact(&dense.states);
                        }
                        if arena.spans.capacity() > arena.spans.len().saturating_add(arena.spans.len() / 4).saturating_add(64) {
                            arena.spans.shrink_to_fit();
                        }
                        if arena.heap.capacity() > arena.heap.len().saturating_add(arena.heap.len() / 4).saturating_add(1_024) {
                            arena.heap.shrink_to_fit();
                        }
                    }
                }
                let raw_bytes = dense.raw_memory_bytes();
                let is_bytes = matches!(dense.data, ColumnValues::Bytes(_));
                let quiet_now = current_hour.is_some_and(|now| dense.last_hour != Hour::MIN && now.saturating_sub(dense.last_hour) >= 2);
                let cold_enough = touches == 0
                    || (tight && quiet_now && raw_bytes >= 2_048)
                    || (tight
                        && if is_bytes {
                            (touches <= 16 && raw_bytes >= 4_096) || (touches <= 32 && raw_bytes >= 16_384)
                        } else {
                            (touches <= 16 && raw_bytes >= 4_096) || (touches <= 64 && raw_bytes >= 16_384)
                        });
                let min_bytes = if tight { 1_024 } else { FREEZE_MIN_BYTES };
                if may_freeze && cold_enough
                    && let Some(frozen) = dense.freeze(min_bytes, tight)
                {
                    *self = ColumnChunk::Frozen(frozen);
                }
            }
        }
    }

    fn memory_bytes(&self, kind: ColumnKind) -> (usize, usize) {
        match self {
            ColumnChunk::Empty | ColumnChunk::OnDisk => (0, 0),
            ColumnChunk::SparseNum(entries) => (entries.capacity() * size_of::<SparseNum>(), 0),
            ColumnChunk::SparseBytes(entries) => {
                let mut base = entries.capacity() * size_of::<(u16, SparseBytes)>();
                for (_, sc) in entries {
                    if let SparseBytes::Bytes(b) = sc {
                        base += b.len();
                    }
                }
                (0, base)
            }
            ColumnChunk::Dense(dense) => {
                let mut sn = size_of::<DenseChunk>() + dense.states.capacity();
                let mut ba = 0usize;
                match &dense.data {
                    ColumnValues::Number(nums) => {
                        sn += match nums {
                            NarrowNumbers::Zero(_) => 0,
                            NarrowNumbers::I8(v) => v.capacity(),
                            NarrowNumbers::I16(v) => v.capacity() * 2,
                            NarrowNumbers::I32(v) => v.capacity() * 4,
                            NarrowNumbers::I64(v) => v.capacity() * 8,
                        };
                    }
                    ColumnValues::Bytes(arena) => {
                        ba += arena.spans.capacity() * size_of::<(u32, u32)>()
                            + arena.heap.capacity()
                            + arena.missing.capacity() * 12;
                    }
                }
                (sn, ba)
            }
            ColumnChunk::Frozen(frozen) => {
                let b = size_of::<FrozenChunk>() + frozen.compressed.capacity();
                match kind {
                    ColumnKind::Number => (b, 0),
                    ColumnKind::Bytes => (0, b),
                }
            }
        }
    }
}

#[derive(Debug)]
struct ColumnWriter {
    kind: ColumnKind,
    rule: CloseRule,
    len: usize,
    chunks: Vec<ColumnChunk>,
    changes_since_commit: u32,
    hours_touched_since_commit: u16,
    last_touched: Hour,
    consecutive_hours: u16,
    values: u64,
    pending: Vec<(Ordinal, PendingValue)>,
    pending_bytes: Vec<u8>,
    pending_max: Ordinal,
    pending_sorted: bool,
    open: Option<OpenEpoch>,
    held: u64,
    disk: Option<DiskReader>,
    disk_epoch: Option<DiskEpoch>,
    disk_synced: (u8, u64, Hour, u32),
    disk_dirty: Vec<u64>,
}

enum Piece {
    Head { first: Hour, through: Hour, keys: u32, changes: u32, closed: bool, raw: Vec<u8> },
    Part { first: Hour, after: Hour, through: Hour, changes: u32, closed: bool, raw: Option<Vec<u8>> },
}

impl ColumnWriter {
    fn new(kind: ColumnKind, rule: CloseRule) -> ColumnWriter {
        ColumnWriter {
            kind,
            rule,
            len: 0,
            chunks: Vec::new(),
            changes_since_commit: 1,
            hours_touched_since_commit: 1,
            last_touched: Hour::MIN,
            consecutive_hours: 0,
            values: 0,
            pending: Vec::new(),
            pending_bytes: Vec::new(),
            pending_max: 0,
            pending_sorted: true,
            open: None,
            held: 0,
            disk: None,
            disk_epoch: None,
            disk_synced: (0, 0, 0, 0),
            disk_dirty: Vec::new(),
        }
    }

    #[inline]
    fn mark_disk_dirty(&mut self, cidx: usize) {
        let word = cidx >> 6;
        if self.disk_dirty.len() <= word {
            self.disk_dirty.resize(word + 1, 0);
        }
        self.disk_dirty[word] |= 1u64 << (cidx & 63);
    }

    #[inline]
    fn is_disk_dirty(&self, cidx: usize) -> bool {
        self.disk_dirty.get(cidx >> 6).is_some_and(|w| (w & (1u64 << (cidx & 63))) != 0)
    }

    #[inline]
    fn ensure_chunk_thawed(&mut self, ordinal: Ordinal) {
        let cidx = (ordinal as usize) >> COL_CHUNK_SHIFT;
        match self.chunks.get_mut(cidx) {
            Some(ColumnChunk::Frozen(frozen)) => {
                let dense = DenseChunk::thaw(frozen);
                self.chunks[cidx] = ColumnChunk::Dense(dense);
            }
            Some(ColumnChunk::OnDisk) => {
                let disk = self.disk.as_ref().expect("disk reader for OnDisk chunk");
                let de = self.disk_epoch.as_ref().expect("disk epoch for OnDisk chunk");
                let mut decoded = decode_disk_chunks(&*disk.0, self.kind, de, &[cidx]);
                let dense = decoded.pop().expect("decoded single chunk");
                self.chunks[cidx] = if dense.non_absent == 0 { ColumnChunk::Empty } else { ColumnChunk::Dense(Box::new(dense)) };
            }
            _ => {}
        }
    }

    #[inline]
    fn current(&self, ordinal: Ordinal) -> Cell<'_> {
        let cidx = (ordinal as usize) >> COL_CHUNK_SHIFT;
        let Some(chunk) = self.chunks.get(cidx) else { return Cell::Absent };
        chunk.get((ordinal as usize & COL_CHUNK_MASK) as u16)
    }

    #[inline]
    fn is_absent(&self, ordinal: Ordinal) -> bool {
        let cidx = (ordinal as usize) >> COL_CHUNK_SHIFT;
        let Some(chunk) = self.chunks.get(cidx) else { return true };
        chunk.is_absent((ordinal as usize & COL_CHUNK_MASK) as u16)
    }

    #[inline]
    fn is_chunk_frozen(&self, ordinal: Ordinal) -> bool {
        let cidx = (ordinal as usize) >> COL_CHUNK_SHIFT;
        matches!(self.chunks.get(cidx), Some(ColumnChunk::Frozen(_) | ColumnChunk::OnDisk))
    }

    #[inline]
    fn stage_cell(&mut self, cell: Cell<'_>) -> PendingValue {
        match cell {
            Cell::Value(Value::Number(v)) => PendingValue::Number(v),
            Cell::Value(Value::Bytes(src)) => {
                let off = u32::try_from(self.pending_bytes.len()).expect("pending bytes fit u32");
                let len = u32::try_from(src.len()).expect("cell bytes fit u32");
                self.pending_bytes.extend_from_slice(src);
                PendingValue::Bytes(off, len)
            }
            Cell::Missing(r) => PendingValue::Missing(r),
            Cell::Unrecorded => PendingValue::Unrecorded,
            Cell::Absent => PendingValue::Absent,
        }
    }

    fn set(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> bool {
        let cell = crate::cell::fit(self.kind, cell);
        let fits = match cell {
            Cell::Value(Value::Number(_)) => self.kind == ColumnKind::Number,
            Cell::Value(Value::Bytes(_)) => self.kind == ColumnKind::Bytes,
            Cell::Missing(_) | Cell::Unrecorded | Cell::Absent => true,
        };
        assert!(fits, "a {:?} value written to a {:?} column", cell, self.kind);
        if self.open.is_none() {
            self.ensure_chunk_thawed(ordinal);
            if cell == self.current(ordinal) {
                return false;
            }
            self.store(ordinal, cell);
            return true;
        }
        let deferred_chunk = self.is_chunk_frozen(ordinal);
        if self.pending.is_empty() {
            if !deferred_chunk && cell == self.current(ordinal) {
                return false;
            }
            self.changes_since_commit = self.changes_since_commit.saturating_add(1);
            let staged = self.stage_cell(cell);
            self.pending.push((ordinal, staged));
            self.pending_max = ordinal;
            self.pending_sorted = true;
            return true;
        }
        if let Some(last) = self.pending.last_mut()
            && last.0 == ordinal
        {
            if let PendingValue::Bytes(off, len) = last.1
                && (off + len) as usize == self.pending_bytes.len()
            {
                self.pending_bytes.truncate(off as usize);
            }
            let staged = self.stage_cell(cell);
            self.pending.last_mut().expect("non-empty pending").1 = staged;
            return true;
        }
        if ordinal > self.pending_max {
            if !deferred_chunk && cell == self.current(ordinal) {
                return false;
            }
            self.changes_since_commit = self.changes_since_commit.saturating_add(1);
            let staged = self.stage_cell(cell);
            self.pending.push((ordinal, staged));
            self.pending_max = ordinal;
            return true;
        }
        self.changes_since_commit = self.changes_since_commit.saturating_add(1);
        self.pending_sorted = false;
        let staged = self.stage_cell(cell);
        self.pending.push((ordinal, staged));
        true
    }

    #[inline]
    fn grow(&mut self, keys: usize) {
        if self.len < keys {
            self.len = keys;
        }
    }

    fn store(&mut self, ordinal: Ordinal, cell: Cell<'_>) {
        self.changes_since_commit = self.changes_since_commit.saturating_add(1);
        let at = ordinal as usize;
        if self.len <= at {
            self.len = at + 1;
        }
        let cidx = at >> COL_CHUNK_SHIFT;
        let local = (at & COL_CHUNK_MASK) as u16;
        if matches!(cell, Cell::Absent) && cidx >= self.chunks.len() {
            return;
        }
        if self.chunks.len() <= cidx {
            self.chunks.resize_with(cidx + 1, || ColumnChunk::Empty);
        }
        if matches!(self.chunks[cidx], ColumnChunk::OnDisk) {
            self.ensure_chunk_thawed(ordinal);
        }
        self.mark_disk_dirty(cidx);
        let (was_val, is_val, old_b, new_b) = self.chunks[cidx].store(self.kind, local, cell);
        match (was_val, is_val) {
            (false, true) => self.values += 1,
            (true, false) => self.values -= 1,
            _ => {}
        }
        if old_b != new_b {
            self.held = self.held.saturating_sub(old_b) + new_b;
        }
    }

    pub(super) fn freeze_chunk_if_dense(&mut self, cidx: usize) {
        if let Some(chunk) = self.chunks.get_mut(cidx)
            && let ColumnChunk::Dense(dense) = chunk
            && dense.raw_memory_bytes() >= 4_096
            && let Some(frozen) = dense.freeze(1_024, true)
        {
            *chunk = ColumnChunk::Frozen(frozen);
        }
    }

    fn encode_current_snapshot(&self, keys: usize, predecoded: Option<&HashMap<usize, DenseChunk>>) -> Vec<u8> {
        let decode_batch = if self.kind == ColumnKind::Number { 256 } else { 64 };
        let mut builder = SnapshotBuilder::new(keys);
        let total_chunks = keys.div_ceil(COL_CHUNK_LEN);
        let has_disk_chunks = (0..total_chunks).any(|idx| {
            matches!(self.chunks.get(idx), Some(ColumnChunk::OnDisk))
                && !predecoded.is_some_and(|m| m.contains_key(&idx))
        });
        let cached_raws: Option<Vec<Vec<u8>>> = if has_disk_chunks {
            let disk = self.disk.as_ref().expect("disk reader for OnDisk snapshot");
            let de = self.disk_epoch.as_ref().expect("disk epoch for OnDisk snapshot");
            let total_raw: u64 = de.parts.iter().map(|(p, _)| u64::from(p.raw)).sum();
            if total_raw <= (32 << 20) {
                let mut raws = Vec::with_capacity(de.parts.len());
                for &(part, slot) in &de.parts {
                    let mut buf = Vec::new();
                    read_disk_part(&*disk.0, part, slot, &mut buf).expect("epoch part reads from disk");
                    raws.push(buf);
                }
                Some(raws)
            } else {
                None
            }
        } else {
            None
        };
        let mut cidx = 0usize;
        while cidx < total_chunks {
            let batch_end = (cidx + decode_batch).min(total_chunks);
            let mut batch_wanted: Vec<usize> = Vec::new();
            for idx in cidx..batch_end {
                if matches!(self.chunks.get(idx), Some(ColumnChunk::OnDisk))
                    && !predecoded.is_some_and(|m| m.contains_key(&idx))
                {
                    batch_wanted.push(idx);
                }
            }
            let disk_chunks: Vec<DenseChunk> = if batch_wanted.is_empty() {
                Vec::new()
            } else {
                let de = self.disk_epoch.as_ref().expect("disk epoch for OnDisk snapshot");
                if let Some(raws) = cached_raws.as_deref() {
                    decode_disk_chunks_from_raws(raws, self.kind, de, &batch_wanted)
                } else {
                    let disk = self.disk.as_ref().expect("disk reader for OnDisk snapshot");
                    decode_disk_chunks(&*disk.0, self.kind, de, &batch_wanted)
                }
            };
            let mut disk_pos = 0usize;
            for idx in cidx..batch_end {
                let base = idx * COL_CHUNK_LEN;
                let chunk_len = (keys - base).min(COL_CHUNK_LEN);
                match self.chunks.get(idx) {
                    Some(ColumnChunk::OnDisk) => {
                        if let Some(dense) = predecoded.and_then(|m| m.get(&idx)) {
                            dense.emit_snapshot(chunk_len, &mut builder);
                        } else {
                            disk_chunks[disk_pos].emit_snapshot(chunk_len, &mut builder);
                            disk_pos += 1;
                        }
                    }
                    Some(chunk) => chunk.emit_snapshot(self.kind, chunk_len, &mut builder),
                    None => builder.push_absent_many(chunk_len.div_ceil(SNAPSHOT_CHUNK)),
                }
            }
            cidx = batch_end;
        }
        builder.finish()
    }

    fn apply(&mut self, hour: Hour, keys: usize, _tight: bool) {
        if self.pending.is_empty() {
            return;
        }
        self.grow(keys);
        let sorted = self.pending_sorted;
        self.pending_max = 0;
        self.pending_sorted = true;
        let mut pending = std::mem::take(&mut self.pending);
        let mut pending_bytes = std::mem::take(&mut self.pending_bytes);
        if !sorted && pending.len() > 1 {
            pending.sort_by_key(|&(ordinal, _)| ordinal);
        }
        let mut disk_wanted: Vec<usize> = Vec::new();
        for &(ordinal, _) in &pending {
            let cidx = (ordinal as usize) >> COL_CHUNK_SHIFT;
            if matches!(self.chunks.get(cidx), Some(ColumnChunk::OnDisk)) && disk_wanted.last() != Some(&cidx) {
                disk_wanted.push(cidx);
            }
        }
        let mut disk_decoded: HashMap<usize, DenseChunk> = if disk_wanted.is_empty() {
            HashMap::new()
        } else {
            let disk = self.disk.as_ref().expect("disk reader for OnDisk apply");
            let de = self.disk_epoch.as_ref().expect("disk epoch for OnDisk apply");
            let decoded = decode_disk_chunks(&*disk.0, self.kind, de, &disk_wanted);
            disk_wanted.into_iter().zip(decoded).collect()
        };
        let mut at = 0;
        let mut any_changed = false;
        while at < pending.len() {
            let first_cidx = (pending[at].0 as usize) >> COL_CHUNK_SHIFT;
            let mut chunk_end = at + 1;
            while chunk_end < pending.len() && ((pending[chunk_end].0 as usize) >> COL_CHUNK_SHIFT) == first_cidx {
                chunk_end += 1;
            }
            let (from_disk, maybe_thawed): (bool, Option<Box<DenseChunk>>) = match self.chunks.get(first_cidx) {
                Some(ColumnChunk::Frozen(frozen)) => (false, Some(DenseChunk::thaw(frozen))),
                Some(ColumnChunk::OnDisk) => (true, Some(Box::new(disk_decoded.remove(&first_cidx).expect("decoded OnDisk chunk")))),
                _ => (false, None),
            };
            if let Some(mut dense) = maybe_thawed {
                let mut chunk_has_change = false;
                let mut probe = at;
                while probe < chunk_end {
                    let mut end = probe + 1;
                    while end < chunk_end && pending[end].0 == pending[probe].0 {
                        end += 1;
                    }
                    let (ordinal, val) = pending[end - 1];
                    let local = (ordinal as usize & COL_CHUNK_MASK) as u16;
                    if dense.get(local) != val.as_cell(&pending_bytes) {
                        chunk_has_change = true;
                        break;
                    }
                    probe = end;
                }
                if !chunk_has_change {
                    if from_disk {
                        dense.touches = 1;
                        dense.idle = 0;
                        dense.last_hour = hour;
                        if dense.non_absent == 0 {
                            self.chunks[first_cidx] = ColumnChunk::Empty;
                        } else if let Some(frozen) = dense.freeze(FREEZE_MIN_BYTES, true) {
                            self.chunks[first_cidx] = ColumnChunk::Frozen(frozen);
                        } else {
                            self.chunks[first_cidx] = ColumnChunk::Dense(dense);
                        }
                    }
                    at = chunk_end;
                    continue;
                }
                self.chunks[first_cidx] = if dense.non_absent == 0 { ColumnChunk::Empty } else { ColumnChunk::Dense(dense) };
            }
            let mut chunk_changed = false;
            while at < chunk_end {
                let mut end = at + 1;
                while end < chunk_end && pending[end].0 == pending[at].0 {
                    end += 1;
                }
                let (ordinal, val) = pending[end - 1];
                let cell = val.as_cell(&pending_bytes);
                let prior = self.current(ordinal);
                if prior != cell {
                    any_changed = true;
                    chunk_changed = true;
                    if let Some(open) = &self.open
                        && matches!(open.snapshot, EpochSnapshot::Deferred)
                    {
                        let encoded = self.encode_current_snapshot(open.keys, Some(&disk_decoded));
                        let snapshot = if encoded.len() >= 4_096
                            && let Some(mut compressed) = crate::codec::zstd_compress_fast(&encoded)
                            && compressed.len().saturating_mul(2) < encoded.len()
                        {
                            compressed.shrink_to_fit();
                            EpochSnapshot::HeldCompressed { raw_len: encoded.len(), compressed }
                        } else {
                            EpochSnapshot::Held(encoded)
                        };
                        if let Some(open) = &mut self.open {
                            open.snapshot = snapshot;
                        }
                    }
                    if let Some(open) = &mut self.open {
                        let cidx = (ordinal as usize) >> COL_CHUNK_SHIFT;
                        let prior = self.chunks.get(cidx).map_or(Cell::Absent, |c| c.get((ordinal as usize & COL_CHUNK_MASK) as u16));
                        open.applied += open.run.push(hour, ordinal, cell, prior);
                    }
                    self.store(ordinal, cell);
                }
                at = end;
            }
            if chunk_changed
                && let Some(ColumnChunk::Dense(dense)) = self.chunks.get_mut(first_cidx)
            {
                dense.last_hour = hour;
            }
        }
        if any_changed {
            self.hours_touched_since_commit = self.hours_touched_since_commit.saturating_add(1);
            if self.last_touched != Hour::MIN && hour == self.last_touched.saturating_add(1) {
                self.consecutive_hours = self.consecutive_hours.saturating_add(1);
            } else {
                self.consecutive_hours = 1;
            }
            self.last_touched = hour;
        }
        let applied = pending.len();
        let applied_bytes = pending_bytes.len();
        if self.open.is_none() {
            pending = Vec::new();
            pending_bytes = Vec::new();
        } else {
            pending.clear();
            if pending.capacity() > 64 && pending.capacity() > applied.saturating_mul(4).max(64) {
                pending.shrink_to(applied.saturating_mul(2).max(16));
            }
            pending_bytes.clear();
            if pending_bytes.capacity() > 4096 && pending_bytes.capacity() > applied_bytes.saturating_mul(4).max(4096) {
                pending_bytes.shrink_to(applied_bytes.saturating_mul(2).max(256));
            }
        }
        pending.clear();
        pending_bytes.clear();
        if pending.capacity() < KEPT_PENDING_CELLS {
            self.pending = pending;
        }
        if pending_bytes.capacity() < KEPT_PENDING_BYTES {
            self.pending_bytes = pending_bytes;
        }
    }

    fn next_settle_hour(&self, live: u64) -> Hour {
        let Some(open) = self.open.as_ref() else {
            return Hour::MIN;
        };
        let held = match self.kind {
            ColumnKind::Number => live.saturating_mul(CloseRule::NUMBER_BYTES),
            ColumnKind::Bytes => self.held,
        };
        self.rule.next_close_hour(open.first, open.applied, CloseRule::held_for(held))
    }

    fn open_at(&mut self, hour: Hour, keys: usize) {
        self.changes_since_commit = 0;
        self.hours_touched_since_commit = 0;
        self.grow(keys);
        let open_keys = self.len;
        self.open = Some(OpenEpoch { first: hour, keys: open_keys, snapshot: EpochSnapshot::Deferred, run: ChangeRun::new(hour), written: hour, committed: 0, applied: 0 });
    }

    fn settle(&mut self, hour: Hour, live: u64, keys: usize) -> Option<Piece> {
        let Some(open) = self.open.as_ref() else {
            self.open_at(hour, keys);
            return None;
        };
        let held = match self.kind {
            ColumnKind::Number => live.saturating_mul(CloseRule::NUMBER_BYTES),
            ColumnKind::Bytes => self.held,
        };
        if !(open.first < hour && self.rule.closes(open.first, hour, open.applied, CloseRule::held_for(held))) {
            return None;
        }
        let closed = self.close(hour);
        self.open_at(hour, keys);
        closed
    }

    fn close(&mut self, last: Hour) -> Option<Piece> {
        let mut open = self.open.take()?;
        Some(self.piece(&mut open, last, true))
    }

    fn commit(&mut self, through: Hour) -> Option<Piece> {
        let mut open = self.open.take()?;
        let piece = (open.snapshot.is_uncommitted() || !open.run.is_empty()).then(|| self.piece(&mut open, through, false));
        self.open = Some(open);
        piece
    }

    fn maybe_flush_part(&mut self, hour: Hour) -> Option<Piece> {
        let open = self.open.as_ref()?;
        let snap_bytes = open.snapshot.capacity();
        let run_bytes = open.run.buffered_bytes();
        if snap_bytes >= SNAPSHOT_FLUSH_BYTES || (snap_bytes + run_bytes >= PART_FLUSH_BYTES && (snap_bytes > 0 || !open.run.is_empty())) {
            self.commit(hour)
        } else {
            None
        }
    }

    fn flush_run_only(&mut self, through: Hour, min_run_bytes: usize) -> Option<Piece> {
        let should_flush = self.open.as_ref().is_some_and(|open| {
            if min_run_bytes == 0 {
                open.snapshot.is_held() || !open.run.is_empty()
            } else {
                open.snapshot.capacity() >= min_run_bytes.max(1 << 20)
                    || (!open.run.is_empty() && open.run.memory_bytes() >= min_run_bytes)
            }
        });
        if should_flush {
            self.commit(through)
        } else {
            None
        }
    }

    fn trim_chunks(&mut self, may_freeze: bool, tight: bool, current_hour: Option<Hour>) {
        if !self.pending.is_empty() {
            return;
        }
        for chunk in &mut self.chunks {
            chunk.trim(may_freeze, tight, current_hour);
        }
        while matches!(self.chunks.last(), Some(ColumnChunk::Empty)) {
            self.chunks.pop();
        }
        if self.chunks.capacity() > self.chunks.len().saturating_add(16) {
            self.chunks.shrink_to_fit();
        }
    }

    fn sync_disk(&mut self, col_dir: &ColumnDir, current_hour: Option<Hour>, spill_all_cold: bool, tight: bool) {
        let Some(disk) = self.disk.as_ref() else { return };
        if !self.pending.is_empty() {
            return;
        }
        let clean_on_disk = self
            .open
            .as_ref()
            .is_none_or(|o| o.run.is_empty() && matches!(o.snapshot, EpochSnapshot::Committed | EpochSnapshot::Deferred));
        let has_on_disk = self.chunks.iter().any(|c| matches!(c, ColumnChunk::OnDisk));
        let idle_hours = 48;
        let old_enough = |last_hour: Hour| -> bool {
            last_hour == Hour::MIN || current_hour.is_none_or(|now| now.saturating_sub(last_hour) >= idle_hours)
        };
        let is_bytes = self.kind == ColumnKind::Bytes;
        let max_parts = if tight && is_bytes { 24 } else { 16 };
        let chunk_is_idle = |c: &ColumnChunk, parts: usize| match c {
            ColumnChunk::Frozen(f) => old_enough(f.last_hour) && (parts <= max_parts && (f.idle >= 1 || is_bytes)),
            ColumnChunk::Dense(d) => old_enough(d.last_hour) && ((parts <= 4 && d.idle >= 1) || (parts <= 8 && d.idle >= 2)),
            _ => false,
        };
        let will_spill = spill_all_cold
            && self
                .chunks
                .iter()
                .enumerate()
                .any(|(cidx, c)| (clean_on_disk || !self.is_disk_dirty(cidx)) && chunk_is_idle(c, 1));
        let dir_sig = if let Some(e) = col_dir.recent.last() {
            let head_off = e.parts.first().map_or(0, |p| p.extent.offset);
            let tail_off = e.parts.last().map_or(0, |p| p.extent.offset);
            (1u8, head_off ^ tail_off.rotate_left(17), e.last, e.parts.len() as u32)
        } else if let Some(ext) = col_dir.years.iter().rev().flatten().next() {
            (2u8, ext.offset, 0, col_dir.years.len() as u32)
        } else {
            (0u8, 0, 0, 0)
        };
        if clean_on_disk && (has_on_disk || will_spill) {
            if self.disk_epoch.is_none() || self.disk_synced != dir_sig {
                if let Some(entry) = latest_epoch_entry(col_dir, &*disk.0)
                    && (has_on_disk || (entry.parts.len() <= max_parts && !keep_frozen_over_disk(&entry)))
                {
                    self.disk_epoch = Some(DiskEpoch::from_entry(&entry, entry.last));
                    self.disk_synced = dir_sig;
                    self.disk_dirty = Vec::new();
                } else if !has_on_disk {
                    self.disk_epoch = None;
                    self.disk_synced = (0, 0, 0, 0);
                    return;
                }
            } else {
                self.disk_dirty = Vec::new();
            }
        } else if !has_on_disk {
            if !will_spill || self.disk_epoch.as_ref().is_none_or(|de| de.parts.len() > max_parts) {
                self.disk_epoch = None;
                self.disk_synced = (0, 0, 0, 0);
                return;
            }
        }
        let Some(parts_len) = self.disk_epoch.as_ref().map(|de| de.parts.len()) else {
            return;
        };
        if parts_len > max_parts || !spill_all_cold {
            return;
        }
        for cidx in 0..self.chunks.len() {
            if self.is_disk_dirty(cidx) {
                continue;
            }
            if chunk_is_idle(&self.chunks[cidx], parts_len) {
                self.chunks[cidx] = ColumnChunk::OnDisk;
            }
        }
        if !self.chunks.iter().any(|c| matches!(c, ColumnChunk::OnDisk)) {
            self.disk_epoch = None;
            self.disk_synced = (0, 0, 0, 0);
        }
    }

    pub(super) fn spill_all_on_resume(&mut self, entry: &EpochEntry, through: Hour) {
        if self.disk.is_none() || entry.parts.len() > 24 || keep_frozen_over_disk(entry) {
            self.trim_chunks(true, true, Some(through));
            return;
        }
        self.disk_dirty.clear();
        let mut any = false;
        for chunk in &mut self.chunks {
            if !matches!(chunk, ColumnChunk::Empty) {
                *chunk = ColumnChunk::OnDisk;
                any = true;
            }
        }
        self.disk_epoch = any.then(|| DiskEpoch::from_entry(entry, through));
    }

    pub(super) fn spill_for_batch(&mut self, col_dir: &ColumnDir, through: Hour, keep_hot: bool) {
        if self.pending.is_empty() && self.pending.capacity() > 0 {
            self.pending = Vec::new();
        }
        if self.pending_bytes.is_empty() && self.pending_bytes.capacity() > 0 {
            self.pending_bytes = Vec::new();
        }
        self.changes_since_commit = 0;
        self.hours_touched_since_commit = 0;
        let clean_on_disk = self.pending.is_empty()
            && self
                .open
                .as_ref()
                .is_none_or(|o| o.run.is_empty() && matches!(o.snapshot, EpochSnapshot::Committed));
        if clean_on_disk
            && let Some(disk) = self.disk.as_ref()
            && let Some(entry) = latest_epoch_entry(col_dir, &*disk.0)
            && entry.parts.len() <= 24
            && !keep_frozen_over_disk(&entry)
        {
            let dir_sig = if let Some(e) = col_dir.recent.last() {
                let head_off = e.parts.first().map_or(0, |p| p.extent.offset);
                let tail_off = e.parts.last().map_or(0, |p| p.extent.offset);
                (1u8, head_off ^ tail_off.rotate_left(17), e.last, e.parts.len() as u32)
            } else if let Some(ext) = col_dir.years.iter().rev().flatten().next() {
                (2u8, ext.offset, 0, col_dir.years.len() as u32)
            } else {
                (0, 0, 0, 0)
            };
            self.disk_dirty = Vec::new();
            let mut any = false;
            for chunk in &mut self.chunks {
                if keep_hot {
                    let is_hot = match chunk {
                        ColumnChunk::Dense(d) => d.last_hour != Hour::MIN && through.saturating_sub(d.last_hour) <= 720,
                        ColumnChunk::Frozen(f) => f.last_hour != Hour::MIN && through.saturating_sub(f.last_hour) <= 720,
                        _ => false,
                    };
                    if is_hot {
                        continue;
                    }
                }
                if !matches!(chunk, ColumnChunk::Empty) {
                    *chunk = ColumnChunk::OnDisk;
                    any = true;
                }
            }
            if any {
                self.disk_epoch = Some(DiskEpoch::from_entry(&entry, entry.last));
                self.disk_synced = dir_sig;
            } else {
                self.disk_epoch = None;
                self.disk_synced = (0, 0, 0, 0);
            }
            while matches!(self.chunks.last(), Some(ColumnChunk::Empty)) {
                self.chunks.pop();
            }
            if self.chunks.capacity() > self.chunks.len().saturating_add(16) {
                self.chunks.shrink_to_fit();
            }
            return;
        }
        for chunk in &mut self.chunks {
            if let ColumnChunk::Dense(d) = chunk {
                d.touches = 0;
                d.idle = d.idle.max(1);
            }
        }
        self.trim_chunks(true, true, Some(through));
    }

    fn flush_run_and_scratch(&mut self, through: Hour, min_run_bytes: usize) -> Option<Piece> {
        let piece = self.flush_run_only(through, min_run_bytes);
        if self.pending.is_empty() && self.pending.capacity() > 0 {
            self.pending = Vec::new();
        }
        if self.pending_bytes.is_empty() && self.pending_bytes.capacity() > 0 {
            self.pending_bytes = Vec::new();
        }
        piece
    }

    fn flush_if_large(&mut self, through: Hour, min_run_bytes: usize) -> Option<Piece> {
        let piece = self.flush_run_only(through, min_run_bytes);
        if self.pending.is_empty() && self.pending.capacity() > 0 {
            self.pending = Vec::new();
        }
        if self.pending_bytes.is_empty() && self.pending_bytes.capacity() > 0 {
            self.pending_bytes = Vec::new();
        }
        self.trim_chunks(true, true, Some(through));
        piece
    }

    fn freeze_if_idle(&mut self, hour: Hour, _min_idle_hours: i32) {
        self.trim_chunks(true, true, Some(hour));
    }

    fn freeze_after_first_hour(&mut self) {
        if self.pending.is_empty() && self.pending.capacity() > 0 {
            self.pending = Vec::new();
        }
        if self.pending_bytes.is_empty() && self.pending_bytes.capacity() > 0 {
            self.pending_bytes = Vec::new();
        }
        self.changes_since_commit = 0;
        self.hours_touched_since_commit = 0;
        for chunk in &mut self.chunks {
            if let ColumnChunk::Dense(d) = chunk {
                d.touches = 0;
            }
        }
        self.trim_chunks(true, true, None);
    }

    fn piece(&mut self, open: &mut OpenEpoch, through: Hour, closed: bool) -> Piece {
        let changes = open.run.len() as u32;
        let piece = match std::mem::replace(&mut open.snapshot, EpochSnapshot::Committed) {
            EpochSnapshot::Deferred => {
                self.grow(open.keys);
                let snapshot = self.encode_current_snapshot(open.keys, None);
                Piece::Head {
                    first: open.first,
                    through,
                    keys: open.keys as u32,
                    changes,
                    closed,
                    raw: encode_epoch_owned(self.kind, open.first, through, open.keys, snapshot, &open.run),
                }
            }
            EpochSnapshot::Held(snapshot) => Piece::Head {
                first: open.first,
                through,
                keys: open.keys as u32,
                changes,
                closed,
                raw: encode_epoch_owned(self.kind, open.first, through, open.keys, snapshot, &open.run),
            },
            EpochSnapshot::HeldCompressed { raw_len, compressed } => {
                let snapshot = crate::codec::zstd_decompress_exact(&compressed, raw_len).expect("valid held epoch snapshot");
                drop(compressed);
                Piece::Head {
                    first: open.first,
                    through,
                    keys: open.keys as u32,
                    changes,
                    closed,
                    raw: encode_epoch_owned(self.kind, open.first, through, open.keys, snapshot, &open.run),
                }
            }
            EpochSnapshot::Committed => Piece::Part {
                first: open.first,
                after: open.written,
                through,
                changes,
                closed,
                raw: (changes > 0).then(|| encode_part(self.kind, open.written, through, &open.run)),
            },
        };
        open.committed += changes;
        open.written = through;
        open.run = ChangeRun::new(through);
        piece
    }

    fn trim_after_commit(&mut self, may_freeze: bool, tight: bool, current_hour: Option<Hour>) {
        if self.pending.is_empty() && self.pending.capacity() > if tight { 0 } else { 256 } {
            self.pending = Vec::new();
        }
        if self.pending_bytes.is_empty() && self.pending_bytes.capacity() > if tight { 0 } else { 4096 } {
            self.pending_bytes = Vec::new();
        }
        self.changes_since_commit = 0;
        self.hours_touched_since_commit = 0;
        self.trim_chunks(may_freeze, tight, current_hour);
    }

    fn open_first(&self) -> Option<Hour> {
        self.open.as_ref().map(|open| open.first)
    }

    fn memory_bytes(&self) -> (usize, usize) {
        let mut sn = self.chunks.capacity() * size_of::<ColumnChunk>();
        let mut ba = 0usize;
        for chunk in &self.chunks {
            let (csn, cba) = chunk.memory_bytes(self.kind);
            sn += csn;
            ba += cba;
        }
        (sn, ba)
    }
}

enum Pending {
    Epoch { table: u32, column: u32, piece: Piece },
    Keys { table: u32, first: Ordinal, count: u32, raw: Vec<u8> },
    Rows { table: u32, first_row: u64, rows: u32, first: Hour, last: Hour, raw: Vec<u8> },
    Amend { table: u32, first: Hour, last: Hour, low: u64, high: u64, count: u32, raw: Vec<u8> },
    Lexicon { raw: Vec<u8> },
}

fn pending_raw_len(item: &Pending) -> usize {
    match item {
        Pending::Epoch { piece: Piece::Head { raw, .. }, .. } => raw.len(),
        Pending::Epoch { piece: Piece::Part { raw: Some(raw), .. }, .. } => raw.len(),
        Pending::Epoch { piece: Piece::Part { raw: None, .. }, .. } => 0,
        Pending::Keys { raw, .. } | Pending::Rows { raw, .. } | Pending::Amend { raw, .. } | Pending::Lexicon { raw } => raw.len(),
    }
}

#[derive(Debug)]
pub struct StateTable {
    index: u32,
    spec: TableSpec,
    keys: KeyStore,
    flushed: u32,
    columns: Vec<ColumnWriter>,
    alive: Vec<u64>,
    value_columns: Vec<Option<usize>>,
    read: Option<usize>,
    slot: Option<usize>,
    standing: Option<Standing>,
    next_standing: Option<Standing>,
    standings: Vec<(Hour, Standing)>,
    seen: Vec<u32>,
    stamp: u32,
    births: Vec<Ordinal>,
    fate: Vec<u8>,
    fate_sparse: HashMap<Ordinal, u8>,
    fated: Vec<Ordinal>,
    first: Option<Hour>,
    dirty: bool,
    keys_grown: bool,
    live_shrank: bool,
    col_dirty: Vec<bool>,
    dirty_cols: Vec<usize>,
    col_next_settle: Vec<Hour>,
    next_settle: Hour,
    flush_parts: bool,
    lookups_since_commit: u32,
    hours_dirty_since_commit: u16,
    last_touched: Hour,
    consecutive_hours: u16,
    ended_hour: Option<Hour>,
    trimmed_at: Option<Hour>,
}

impl StateTable {
    fn new(index: u32, spec: TableSpec, rules: &CloseRules, flush_parts: bool) -> StateTable {
        let columns: Vec<ColumnWriter> = spec.columns.iter().map(|column| ColumnWriter::new(column.kind, rules.of(column.class))).collect();
        let col_count = columns.len();
        let read = spec.column(Field::Read);
        let slot = spec.column(Field::Slot);
        let max_field = spec.columns.iter().filter_map(|c| match c.field { Field::Value(f) => Some(usize::from(f)), _ => None }).max();
        let mut value_columns = vec![None; max_field.map_or(0, |m| m + 1)];
        for (at, column) in spec.columns.iter().enumerate() {
            if let Field::Value(field) = column.field {
                value_columns[usize::from(field)] = Some(at);
            }
        }
        StateTable {
            index,
            spec,
            keys: KeyStore::default(),
            flushed: 0,
            columns,
            alive: Vec::new(),
            value_columns,
            read,
            slot,
            standing: None,
            next_standing: None,
            standings: Vec::new(),
            seen: Vec::new(),
            stamp: 0,
            births: Vec::new(),
            fate: Vec::new(),
            fate_sparse: HashMap::new(),
            fated: Vec::new(),
            first: None,
            dirty: true,
            keys_grown: true,
            live_shrank: false,
            col_dirty: vec![false; col_count],
            dirty_cols: Vec::with_capacity(col_count),
            col_next_settle: vec![Hour::MIN; col_count],
            next_settle: Hour::MIN,
            flush_parts,
            lookups_since_commit: 1,
            hours_dirty_since_commit: 0,
            last_touched: Hour::MIN,
            consecutive_hours: 0,
            ended_hour: None,
            trimmed_at: None,
        }
    }

    pub(super) fn set_disk(&mut self, disk: Option<DiskReader>) {
        self.keys.disk = disk.clone();
        for col in &mut self.columns {
            col.disk = disk.clone();
        }
    }

    pub(super) fn sync_disk(&mut self, dir: &TableDir, current_hour: Option<Hour>, spill_all_cold: bool, tight: bool) {
        if self.keys.disk.is_some() {
            let has_cold = self.keys.chunks.iter().any(|c| matches!(c, KeyChunk::Cold { .. }));
            if has_cold {
                let same = self.keys.disk_blocks.len() == dir.key_blocks.len()
                    && self.keys.disk_blocks.last().map(|b| (b.first, b.count, b.extent.offset))
                        == dir.key_blocks.last().map(|b| (b.first, b.count, b.extent.offset));
                if !same {
                    self.keys.disk_blocks.clone_from(&dir.key_blocks);
                }
                if spill_all_cold {
                    self.keys.spill_cold_to_disk();
                }
            }
        }
        for (col, col_dir) in self.columns.iter_mut().zip(&dir.columns) {
            col.sync_disk(col_dir, current_hour, spill_all_cold, tight);
        }
    }

    #[inline]
    fn mark_col_dirty(&mut self, column: usize) {
        self.dirty = true;
        if !self.col_dirty[column] {
            self.col_dirty[column] = true;
            self.dirty_cols.push(column);
        }
    }

    fn mark(&mut self, ordinal: Ordinal, fate: u8) {
        if self.fate.is_empty() && self.keys.len() >= 16_384 {
            if !self.fate_sparse.contains_key(&ordinal) {
                self.fated.push(ordinal);
            }
            self.fate_sparse.insert(ordinal, fate);
            return;
        }
        let at = ordinal as usize;
        if self.fate.len() <= at {
            self.fate.resize(at + 1, UNTOLD);
        }
        if self.fate[at] == UNTOLD {
            self.fated.push(ordinal);
        }
        self.fate[at] = fate;
    }

    pub fn spec(&self) -> &TableSpec {
        &self.spec
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn ordinal(&mut self, key: Key) -> Option<Ordinal> {
        self.lookups_since_commit = self.lookups_since_commit.saturating_add(1);
        self.keys.get(key)
    }

    pub fn key(&mut self, ordinal: Ordinal) -> Option<Key> {
        self.lookups_since_commit = self.lookups_since_commit.saturating_add(1);
        self.keys.key_at(ordinal)
    }

    pub fn keys(&self) -> usize {
        self.keys.len()
    }

    pub fn live(&self) -> u64 {
        self.columns[0].values
    }

    #[inline]
    fn fate_of(&self, ordinal: Ordinal) -> u8 {
        if !self.fate_sparse.is_empty() {
            self.fate_sparse.get(&ordinal).copied().unwrap_or(UNTOLD)
        } else {
            self.fate.get(ordinal as usize).copied().unwrap_or(UNTOLD)
        }
    }

    pub fn is_alive(&self, ordinal: Ordinal) -> bool {
        match self.fate_of(ordinal) {
            BORN => true,
            DIED => false,
            _ => self.was_alive(ordinal),
        }
    }

    pub fn was_alive(&self, ordinal: Ordinal) -> bool {
        let at = ordinal as usize;
        self.alive.get(at >> 6).is_some_and(|word| (word & (1u64 << (at & 63))) != 0)
    }

    fn set_alive_bit(&mut self, ordinal: Ordinal, live: bool) {
        let at = ordinal as usize;
        let word = at >> 6;
        let bit = 1u64 << (at & 63);
        if live {
            if self.alive.len() <= word {
                self.alive.resize(word + 1, 0);
            }
            self.alive[word] |= bit;
        } else if let Some(slot) = self.alive.get_mut(word) {
            *slot &= !bit;
        }
    }

    pub(crate) fn sync_alive_from_col0(&mut self) {
        self.alive.clear();
        let len = self.columns[0].len;
        if len == 0 {
            return;
        }
        self.alive.resize(len.div_ceil(64), 0);
        for (cidx, chunk) in self.columns[0].chunks.iter().enumerate() {
            let base = cidx << COL_CHUNK_SHIFT;
            match chunk {
                ColumnChunk::Empty => {}
                ColumnChunk::SparseNum(entries) => {
                    for entry in entries {
                        if entry.state == VALUE {
                            let at = base + usize::from(entry.local);
                            if at < len {
                                self.alive[at >> 6] |= 1u64 << (at & 63);
                            }
                        }
                    }
                }
                ColumnChunk::SparseBytes(entries) => {
                    for &(local, ref cell) in entries {
                        if matches!(cell, SparseBytes::Bytes(_)) {
                            let at = base + usize::from(local);
                            if at < len {
                                self.alive[at >> 6] |= 1u64 << (at & 63);
                            }
                        }
                    }
                }
                ColumnChunk::Dense(dense) => {
                    for (local, &state) in dense.states.iter().enumerate() {
                        if state == VALUE {
                            let at = base + local;
                            if at < len {
                                self.alive[at >> 6] |= 1u64 << (at & 63);
                            }
                        }
                    }
                }
                ColumnChunk::Frozen(frozen) => {
                    let dense = DenseChunk::thaw(frozen);
                    for (local, &state) in dense.states.iter().enumerate() {
                        if state == VALUE {
                            let at = base + local;
                            if at < len {
                                self.alive[at >> 6] |= 1u64 << (at & 63);
                            }
                        }
                    }
                }
                ColumnChunk::OnDisk => unreachable!("sync_alive_from_col0 runs before spilling col0 to disk"),
            }
        }
    }

    pub fn current(&mut self, ordinal: Ordinal, field: u16) -> Option<Cell<'_>> {
        let column = self.value_columns.get(usize::from(field)).copied().flatten()?;
        let values = &mut self.columns[column];
        values.ensure_chunk_thawed(ordinal);
        Some(values.current(ordinal))
    }

    pub fn assign(&mut self, keys: &[Key]) {
        if !keys.is_empty() {
            self.dirty = true;
        }
        for &key in keys {
            self.ordinal_of(key);
        }
    }

    fn ordinal_of(&mut self, key: Key) -> Ordinal {
        self.lookups_since_commit = self.lookups_since_commit.saturating_add(1);
        let (ordinal, is_new) = self.keys.get_or_insert(key);
        if is_new {
            self.dirty = true;
            self.keys_grown = true;
        }
        ordinal
    }

    pub fn born(&mut self, key: Key) -> Ordinal {
        let ordinal = self.ordinal_of(key);
        if self.is_alive(ordinal) {
            return ordinal;
        }
        self.dirty = true;
        self.mark(ordinal, BORN);
        self.births.push(ordinal);
        for at in 1..self.columns.len() {
            let cell = match self.spec.columns[at].field {
                Field::Read => Cell::number(0),
                _ => Cell::Unrecorded,
            };
            if self.columns[at].set(ordinal, cell) {
                self.mark_col_dirty(at);
            }
        }
        ordinal
    }

    pub fn born_for_fill(&mut self, key: Key) -> Ordinal {
        let ordinal = self.ordinal_of(key);
        if self.is_alive(ordinal) {
            return ordinal;
        }
        self.dirty = true;
        self.mark(ordinal, BORN);
        self.births.push(ordinal);
        if let Some(read_col) = self.read
            && self.columns[read_col].set(ordinal, Cell::number(0))
        {
            self.mark_col_dirty(read_col);
        }
        ordinal
    }

    pub fn died(&mut self, ordinal: Ordinal) {
        self.dirty = true;
        self.live_shrank = true;
        self.mark(ordinal, DIED);
        for at in 0..self.columns.len() {
            let col = &mut self.columns[at];
            if !col.is_chunk_frozen(ordinal) && col.pending.is_empty() && col.is_absent(ordinal) {
                continue;
            }
            if col.set(ordinal, Cell::Absent) {
                self.mark_col_dirty(at);
            }
        }
    }

    pub fn set(&mut self, ordinal: Ordinal, field: u16, cell: Cell<'_>) {
        let column = self
            .value_columns
            .get(usize::from(field))
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("field {field} is not declared for {:?}", self.spec.table));
        if self.columns[column].set(ordinal, cell) {
            self.mark_col_dirty(column);
        }
    }

    pub fn read(&mut self, ordinal: Ordinal, read: bool) {
        let column = self.read.unwrap_or_else(|| panic!("{:?} is not declared truncatable", self.spec.table));
        if self.columns[column].set(ordinal, Cell::number(i64::from(read))) {
            self.mark_col_dirty(column);
        }
    }

    pub fn slot(&mut self, ordinal: Ordinal, slot: u32) {
        let column = self.slot.unwrap_or_else(|| panic!("{:?} is not declared with a row slot", self.spec.table));
        if self.columns[column].set(ordinal, Cell::number(i64::from(slot))) {
            self.mark_col_dirty(column);
        }
    }

    pub fn standing(&mut self, standing: Standing) {
        self.dirty = true;
        self.next_standing = Some(standing);
    }

    pub fn hour_rows<'c>(&mut self, rows: impl IntoIterator<Item = (Key, &'c [Cell<'c>])>) {
        self.stamp = self.stamp.wrapping_add(1).max(1);
        let stamp = self.stamp;
        for (key, cells) in rows {
            let ordinal = self.born(key);
            if self.seen.len() <= ordinal as usize {
                self.seen.resize(ordinal as usize + 1, 0);
            }
            self.seen[ordinal as usize] = stamp;
            for (field, cell) in cells.iter().enumerate() {
                self.set(ordinal, field as u16, *cell);
            }
        }
        for ordinal in 0..self.keys.len() as Ordinal {
            if self.is_alive(ordinal) && self.seen.get(ordinal as usize) != Some(&stamp) {
                self.died(ordinal);
            }
        }
    }

    pub fn spans<'c>(&mut self, hour: Hour, open: impl IntoIterator<Item = (Key, &'c [Cell<'c>], bool)>) {
        self.stamp = self.stamp.wrapping_add(1).max(1);
        let stamp = self.stamp;
        for (key, values, began) in open {
            let held = self.ordinal(key).filter(|&ordinal| self.is_alive(ordinal));
            let same = held.is_some_and(|ordinal| {
                values.iter().enumerate().all(|(at, value)| self.current(ordinal, SPAN_VALUES + at as u16) == Some(*value))
            });
            let ordinal = match held {
                Some(ordinal) if same && !began => ordinal,
                _ => {
                    let ordinal = self.born(key);
                    self.set(ordinal, SPAN_FROM, Cell::number(i64::from(hour)));
                    self.set(ordinal, SPAN_BEGAN, Cell::number(i64::from(began)));
                    for (at, value) in values.iter().enumerate() {
                        self.set(ordinal, SPAN_VALUES + at as u16, *value);
                    }
                    ordinal
                }
            };
            if self.seen.len() <= ordinal as usize {
                self.seen.resize(ordinal as usize + 1, 0);
            }
            self.seen[ordinal as usize] = stamp;
        }
        for ordinal in 0..self.keys.len() as Ordinal {
            if self.is_alive(ordinal) && self.seen.get(ordinal as usize) != Some(&stamp) {
                self.died(ordinal);
            }
        }
    }

    fn prepare_end_hour(&mut self, hour: Hour, run_first: Hour) -> Option<(usize, bool, bool)> {
        if !self.dirty && hour < self.next_settle {
            return None;
        }
        if self.dirty {
            self.hours_dirty_since_commit = self.hours_dirty_since_commit.saturating_add(1);
            if self.last_touched != Hour::MIN && hour == self.last_touched.saturating_add(1) {
                self.consecutive_hours = self.consecutive_hours.saturating_add(1);
            } else {
                self.consecutive_hours = 1;
            }
            self.last_touched = hour;
        }
        self.dirty = false;
        let first = *self.first.get_or_insert(hour);
        if let Some(standing) = self.next_standing.take()
            && self.standing != Some(standing)
        {
            self.standing = Some(standing);
            self.standings.push((hour, standing));
        }
        let birth = if hour == first { Birth::BeforeStretch } else { Birth::At(hour) };
        let mut births = std::mem::take(&mut self.births);
        let birth_len = births.len();
        for ordinal in births.drain(..) {
            if self.fate_of(ordinal) == BORN
                && self.columns[0].set(ordinal, Cell::number(birth.alive_value(run_first)))
            {
                self.mark_col_dirty(0);
            }
        }
        if hour == first {
            births = Vec::new();
        } else if births.capacity() > 64 && births.capacity() > birth_len.saturating_mul(4).max(64) {
            births.shrink_to(birth_len.saturating_mul(2).max(16));
        }
        self.births = births;
        let mut fated = std::mem::take(&mut self.fated);
        let fated_len = fated.len();
        if !self.fate_sparse.is_empty() {
            for ordinal in fated.drain(..) {
                if let Some(fate) = self.fate_sparse.remove(&ordinal) {
                    if fate == BORN {
                        self.set_alive_bit(ordinal, true);
                    } else if fate == DIED {
                        self.set_alive_bit(ordinal, false);
                    }
                }
            }
            if self.fate_sparse.capacity() > 256 {
                self.fate_sparse.shrink_to_fit();
            }
        } else {
            for ordinal in fated.drain(..) {
                let fate = self.fate[ordinal as usize];
                if fate == BORN {
                    self.set_alive_bit(ordinal, true);
                } else if fate == DIED {
                    self.set_alive_bit(ordinal, false);
                }
                self.fate[ordinal as usize] = UNTOLD;
            }
        }
        if hour == first {
            fated = Vec::new();
        } else if fated.capacity() > 64 && fated.capacity() > fated_len.saturating_mul(4).max(64) {
            fated.shrink_to(fated_len.saturating_mul(2).max(16));
        }
        self.fated = fated;
        let keys = self.keys.len();
        self.keys_grown = false;
        let live_shrank = std::mem::take(&mut self.live_shrank);
        let sweep_all = live_shrank || hour >= self.next_settle;
        Some((keys, live_shrank, sweep_all))
    }

    fn end_hour(&mut self, hour: Hour, run_first: Hour, tight: bool, out: &mut Vec<Pending>) {
        let Some((keys, live_shrank, sweep_all)) = self.prepare_end_hour(hour, run_first) else {
            return;
        };
        if !sweep_all {
            if self.dirty_cols.is_empty() {
                return;
            }
            let live = self.live();
            for col in self.dirty_cols.drain(..) {
                self.col_dirty[col] = false;
                self.columns[col].apply(hour, keys, tight);
                if let Some(piece) = self.columns[col].settle(hour, live, keys) {
                    out.push(Pending::Epoch { table: self.index, column: col as u32, piece });
                }
                if self.flush_parts
                    && let Some(piece) = self.columns[col].maybe_flush_part(hour)
                {
                    out.push(Pending::Epoch { table: self.index, column: col as u32, piece });
                }
                let col_next = self.columns[col].next_settle_hour(live);
                self.col_next_settle[col] = col_next;
                self.next_settle = self.next_settle.min(col_next);
            }
            return;
        }
        for &col in &self.dirty_cols {
            self.columns[col].apply(hour, keys, tight);
        }
        let live = self.live();
        let mut next_settle = Hour::MAX;
        for (at, column) in self.columns.iter_mut().enumerate() {
            if std::mem::take(&mut self.col_dirty[at])
                || hour >= self.col_next_settle[at]
                || (live_shrank
                    && column.kind == ColumnKind::Number
                    && column.open.as_ref().is_none_or(|o| o.applied != 0))
            {
                if let Some(piece) = column.settle(hour, live, keys) {
                    out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
                }
                if self.flush_parts
                    && let Some(piece) = column.maybe_flush_part(hour)
                {
                    out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
                }
                let col_next = column.next_settle_hour(live);
                self.col_next_settle[at] = col_next;
            }
            next_settle = next_settle.min(self.col_next_settle[at]);
        }
        self.dirty_cols.clear();
        self.next_settle = next_settle;
    }

    fn finish_changes<S: Sink>(&mut self, first: Hour, last: Hour, dir: &mut TableDir, sink: &mut S, codec: Codec, out: &mut Vec<Pending>) -> io::Result<()> {
        let Some((keys, ..)) = self.prepare_end_hour(last, first) else { return Ok(()) };
        for at in self.dirty_cols.drain(..) {
            let column = &mut self.columns[at];
            let held = &mut dir.columns[at];
            if let Some(open) = &mut column.open && open.written < last {
                if !open.run.discard_last_hour(last, column.kind)? {
                    column.apply(last, keys, false);
                    continue;
                }
                if let Some(piece) = column.close(last - 1) {
                    out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
                }
            } else {
                column.open = None;
                if held.recent.last().is_some_and(|entry| entry.first == last) {
                    held.recent.pop();
                }
                if held.recent.is_empty() && let Some(extent) = held.years.iter_mut().rev().find_map(Option::take) {
                    held.recent = YearPage::decode(&extent.read_from(&SinkRead(sink), sink.len())?)?.epochs;
                }
            }
            if let Some(entry) = held.recent.last_mut().filter(|entry| entry.last == last) {
                close_before_last_hour(entry, sink, codec)?;
            }
            column.apply(last, keys, false);
            column.open_at(last, keys);
        }
        Ok(())
    }

    fn close_all(&mut self, last: Hour, out: &mut Vec<Pending>) {
        for (at, column) in self.columns.iter_mut().enumerate() {
            if let Some(piece) = column.close(last) {
                out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
            }
        }
    }

    fn commit_all(&mut self, through: Hour, out: &mut Vec<Pending>) {
        for (at, column) in self.columns.iter_mut().enumerate() {
            if let Some(piece) = column.commit(through) {
                out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
            }
        }
    }

    fn flush_full_key_chunks(&mut self, out: &mut Vec<Pending>) {
        if self.keys.len() as u32 - self.flushed >= KEY_CHUNK_LEN as u32 {
            self.flush(out);
        }
    }

    fn flush_large_runs_only(&mut self, through: Hour, min_run_bytes: usize, out: &mut Vec<Pending>) {
        for (at, column) in self.columns.iter_mut().enumerate() {
            if let Some(piece) = column.flush_run_only(through, min_run_bytes) {
                out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
            }
        }
        self.flush_full_key_chunks(out);
    }

    fn flush_runs_and_scratch(&mut self, through: Hour, min_run_bytes: usize, out: &mut Vec<Pending>) {
        for (at, column) in self.columns.iter_mut().enumerate() {
            if let Some(piece) = column.flush_run_and_scratch(through, min_run_bytes) {
                out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
            }
        }
        self.flush_full_key_chunks(out);
        if !self.seen.is_empty() {
            self.seen = Vec::new();
            self.stamp = 0;
        }
        if !self.fate.is_empty() && self.fated.is_empty() {
            self.fate = Vec::new();
        }
    }

    fn flush_open_runs(&mut self, through: Hour, min_run_bytes: usize, out: &mut Vec<Pending>) {
        for (at, column) in self.columns.iter_mut().enumerate() {
            if let Some(piece) = column.flush_if_large(through, min_run_bytes) {
                out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
            }
        }
        self.flush(out);
        if !self.seen.is_empty() {
            self.seen = Vec::new();
            self.stamp = 0;
        }
        if !self.fate.is_empty() && self.fated.is_empty() {
            self.fate = Vec::new();
        }
    }

    fn freeze_if_idle(&mut self, hour: Hour, min_idle_hours: i32) {
        let table_idle = self.last_touched == Hour::MIN || hour.saturating_sub(self.last_touched) >= min_idle_hours;
        self.keys.freeze_flushed(self.flushed, table_idle, table_idle);
        if table_idle {
            if !self.seen.is_empty() {
                self.seen = Vec::new();
                self.stamp = 0;
            }
            if !self.fate.is_empty() && self.fated.is_empty() {
                self.fate = Vec::new();
            }
        }
        for col in &mut self.columns {
            col.freeze_if_idle(hour, min_idle_hours);
        }
    }

    fn flush(&mut self, out: &mut Vec<Pending>) {
        let total = self.keys.len() as u32;
        let chunk = KEY_CHUNK_LEN as u32;
        while self.flushed < total {
            let first = self.flushed;
            let next_boundary = ((first / chunk) + 1).saturating_mul(chunk);
            let end = next_boundary.min(total);
            let count = end - first;
            out.push(Pending::Keys { table: self.index, first, count, raw: self.keys.encode_range(first, end) });
            self.flushed = end;
        }
    }

    fn trim_after_first_hour(&mut self, out: &mut Vec<Pending>) {
        self.flush(out);
        self.keys.shrink_if_excess();
        self.lookups_since_commit = 0;
        self.hours_dirty_since_commit = 0;
        self.keys.freeze_flushed(self.flushed, true, true);
        if !self.seen.is_empty() {
            self.seen = Vec::new();
            self.stamp = 0;
        }
        if !self.fate.is_empty() && self.fated.is_empty() {
            self.fate = Vec::new();
        }
        for col in &mut self.columns {
            col.freeze_after_first_hour();
        }
    }

    fn trim_after_commit(&mut self, tight: bool, current_hour: Option<Hour>) {
        if current_hour.is_some() && self.trimmed_at == current_hour {
            return;
        }
        self.trimmed_at = current_hour;
        self.keys.shrink_if_excess();
        let lookups = self.lookups_since_commit;
        let hours_dirty = self.hours_dirty_since_commit;
        self.lookups_since_commit = 0;
        self.hours_dirty_since_commit = 0;
        let allow_partial = if tight {
            lookups == 0 || (self.keys.len() >= 256 && hours_dirty <= 12)
        } else {
            lookups == 0 && hours_dirty == 0
        };
        let drop_warm = tight && hours_dirty <= 8;
        self.keys.freeze_flushed(self.flushed, allow_partial, drop_warm);
        if !self.seen.is_empty() && (tight || self.seen.capacity() > 4_096) {
            self.seen = Vec::new();
            self.stamp = 0;
        }
        if !self.fate.is_empty() && self.fated.is_empty() && (tight || self.fate.capacity() > 4_096) {
            self.fate = Vec::new();
        }
        for col in &mut self.columns {
            col.trim_after_commit(true, tight, current_hour);
        }
    }

    fn spill_for_batch(&mut self, dir: &TableDir, through: Hour, keep_hot: bool) {
        self.trimmed_at = Some(through);
        self.keys.shrink_if_excess();
        self.lookups_since_commit = 0;
        self.hours_dirty_since_commit = 0;
        self.keys.freeze_flushed(self.flushed, true, !keep_hot);
        if self.keys.disk.is_some() && !dir.key_blocks.is_empty() {
            let same = self.keys.disk_blocks.len() == dir.key_blocks.len()
                && self.keys.disk_blocks.last().map(|b| (b.first, b.count, b.extent.offset))
                    == dir.key_blocks.last().map(|b| (b.first, b.count, b.extent.offset));
            if !same {
                self.keys.disk_blocks.clone_from(&dir.key_blocks);
            }
            self.keys.spill_cold_to_disk();
        }
        if !self.seen.is_empty() {
            self.seen = Vec::new();
            self.stamp = 0;
        }
        if !self.fate.is_empty() && self.fated.is_empty() {
            self.fate = Vec::new();
        }
        if self.births.is_empty() && self.births.capacity() > 0 {
            self.births = Vec::new();
        }
        if self.fated.is_empty() && self.fated.capacity() > 0 {
            self.fated = Vec::new();
        }
        if self.fate_sparse.is_empty() && self.fate_sparse.capacity() > 0 {
            self.fate_sparse = HashMap::new();
        }
        for (col, col_dir) in self.columns.iter_mut().zip(&dir.columns) {
            col.spill_for_batch(col_dir, through, keep_hot);
        }
    }

}

#[derive(Debug)]
pub struct LogTable {
    index: u32,
    spec: TableSpec,
    kinds: Vec<ColumnKind>,
    rows: u64,
    block: LogBlockWriter,
    amend: AmendWriter,
    births: Vec<(Key, Vec<OwnedCell>)>,
    amends: Vec<(u64, u16, OwnedCell)>,
    standing: Option<Standing>,
    next_standing: Option<Standing>,
    standings: Vec<(Hour, Standing)>,
    dirty: bool,
    ended_hour: Option<Hour>,
}

impl LogTable {
    fn new(index: u32, spec: TableSpec) -> LogTable {
        let kinds: Vec<ColumnKind> = spec.columns.iter().map(|column| column.kind).collect();
        LogTable {
            index,
            block: LogBlockWriter::new(0, kinds.clone()),
            kinds,
            spec,
            rows: 0,
            amend: AmendWriter::default(),
            births: Vec::new(),
            amends: Vec::new(),
            standing: None,
            next_standing: None,
            standings: Vec::new(),
            dirty: false,
            ended_hour: None,
        }
    }

    pub fn spec(&self) -> &TableSpec {
        &self.spec
    }

    pub fn rows(&self) -> u64 {
        self.rows
    }

    pub fn born(&mut self, key: Key, cells: &[Cell<'_>]) -> u64 {
        let row = self.rows;
        self.rows += 1;
        let cells = (0..self.kinds.len()).map(|field| cells.get(field).map_or(OwnedCell::Unrecorded, |&cell| crate::cell::fit(self.kinds[field], cell).owned())).collect();
        self.births.push((key, cells));
        self.dirty = true;
        row
    }

    pub fn amend(&mut self, row: u64, field: u16, cell: Cell<'_>) {
        assert!(row < self.rows, "an amendment of row {row}, which was never born");
        assert!((field as usize) < self.kinds.len(), "an amendment of field {field}, which is not declared");
        self.amends.push((row, field, crate::cell::fit(self.kinds[field as usize], cell).owned()));
        self.dirty = true;
    }

    pub fn standing(&mut self, standing: Standing) {
        self.next_standing = Some(standing);
        self.dirty = true;
    }

    fn end_hour(&mut self, hour: Hour, out: &mut Vec<Pending>) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let Some(standing) = self.next_standing.take()
            && self.standing != Some(standing)
        {
            self.standing = Some(standing);
            self.standings.push((hour, standing));
        }
        let mut births = std::mem::take(&mut self.births);
        let mut borrowed: Vec<Cell<'_>> = Vec::with_capacity(self.kinds.len());
        for (key, cells) in &births {
            borrowed.clear();
            borrowed.extend(cells.iter().map(OwnedCell::as_cell));
            self.block.push(hour, *key, &borrowed);
            if self.block.rows() >= LOG_BLOCK_ROWS {
                self.close_block(out);
            }
        }
        drop(borrowed);
        births.clear();
        self.births = births;
        let mut amends = std::mem::take(&mut self.amends);
        for (row, field, cell) in amends.drain(..) {
            self.amend.push(hour, row, field, cell.as_cell());
        }
        self.amends = amends;
        if self.amend.len() >= 16_384 {
            self.flush_amend(out);
        }
    }

    fn close_block(&mut self, out: &mut Vec<Pending>) {
        let (Some(first), Some(last)) = (self.block.first_hour(), self.block.last_hour()) else { return };
        let next = self.block.first_row() + self.block.rows() as u64;
        let block = std::mem::replace(&mut self.block, LogBlockWriter::new(next, self.kinds.clone()));
        out.push(Pending::Rows { table: self.index, first_row: block.first_row(), rows: block.rows() as u32, first, last, raw: block.encode() });
    }

    fn flush_amend(&mut self, out: &mut Vec<Pending>) {
        self.amend.settle();
        if let Some((first, last, low, high)) = self.amend.span() {
            let count = self.amend.len() as u32;
            let raw = self.amend.encode(&self.kinds);
            out.push(Pending::Amend { table: self.index, first, last, low, high, count, raw });
            self.amend = AmendWriter::default();
        }
    }

    fn flush(&mut self, out: &mut Vec<Pending>) {
        self.close_block(out);
        self.flush_amend(out);
    }
}

#[derive(Debug)]
pub enum TableWriter {
    State(Box<StateTable>),
    Log(Box<LogTable>),
}

impl TableWriter {
    fn take_standings(&mut self) -> Vec<(Hour, Standing)> {
        match self {
            TableWriter::State(table) => std::mem::take(&mut table.standings),
            TableWriter::Log(table) => std::mem::take(&mut table.standings),
        }
    }
}

#[derive(Debug)]
pub struct RunWriter {
    rules: CloseRules,
    dir: RunDir,
    page: DirectoryPage,
    delta_idx: Vec<Option<usize>>,
    tables: Vec<TableWriter>,
    lexicon: LexiconWriter,
    ended: Option<Hour>,
    directory: Option<Extent>,
    last_page: Option<Extent>,
    directory_year: u32,
    streaming: bool,
    disk: Option<DiskReader>,
}

impl RunWriter {
    fn new(run: RunId, start: RunStart, rules: CloseRules, disk: Option<DiskReader>) -> RunWriter {
        RunWriter {
            rules,
            dir: RunDir::new(run, start),
            page: DirectoryPage::default(),
            delta_idx: Vec::new(),
            tables: Vec::new(),
            lexicon: LexiconWriter::new(),
            ended: None,
            directory: None,
            last_page: None,
            directory_year: 0,
            streaming: false,
            disk,
        }
    }

    pub(super) fn sync_disk(&mut self, spill_all_cold: bool, tight: bool) {
        if self.disk.is_none() {
            return;
        }
        let current_hour = self.ended;
        for (table, dir) in self.tables.iter_mut().zip(&self.dir.tables) {
            if let TableWriter::State(st) = table {
                st.sync_disk(dir, current_hour, spill_all_cold, tight);
            }
        }
    }

    pub fn run(&self) -> RunId {
        self.dir.run
    }

    pub fn start(&self) -> &RunStart {
        &self.dir.start
    }

    pub fn ended(&self) -> Option<Hour> {
        self.ended
    }

    pub fn declare(&mut self, spec: TableSpec) -> u32 {
        if let Some(at) = self.table_index(spec.table) {
            assert!(self.dir.tables[at as usize].spec == spec, "{:?} declared twice with different columns", spec.table);
            return at;
        }
        let index = self.tables.len() as u32;
        self.tables.push(match spec.shape {
            Shape::State => {
                let mut st = StateTable::new(index, spec.clone(), &self.rules, self.streaming);
                st.set_disk(self.disk.clone());
                TableWriter::State(Box::new(st))
            }
            Shape::Log => TableWriter::Log(Box::new(LogTable::new(index, spec.clone()))),
        });
        self.dir.tables.push(TableDir::new(spec.clone()));
        self.track_delta(index, |delta| delta.spec = Some(spec));
        index
    }

    pub fn declared(&self, table: TableId) -> Option<&TableSpec> {
        self.dir.tables.iter().find(|held| held.spec.table == table).map(|held| &held.spec)
    }

    pub fn table_index(&self, table: TableId) -> Option<u32> {
        self.dir.tables.iter().position(|held| held.spec.table == table).map(|at| at as u32)
    }

    pub fn state(&mut self, index: u32) -> Option<&mut StateTable> {
        match self.tables.get_mut(index as usize)? {
            TableWriter::State(table) => Some(table),
            TableWriter::Log(_) => None,
        }
    }

    pub fn log(&mut self, index: u32) -> Option<&mut LogTable> {
        match self.tables.get_mut(index as usize)? {
            TableWriter::Log(table) => Some(table),
            TableWriter::State(_) => None,
        }
    }

    pub fn lexicon(&mut self) -> &mut LexiconWriter {
        &mut self.lexicon
    }

    fn track_delta(&mut self, table: u32, update: impl FnOnce(&mut TableDelta)) {
        if !self.streaming {
            update(self.delta(table));
        }
    }

    fn delta(&mut self, table: u32) -> &mut TableDelta {
        let idx = table as usize;
        if self.delta_idx.len() <= idx {
            self.delta_idx.resize(idx + 1, None);
        }
        let at = match self.delta_idx[idx] {
            Some(at) => at,
            None => {
                let at = self.page.tables.len();
                self.page.tables.push(TableDelta { table, ..TableDelta::default() });
                self.delta_idx[idx] = Some(at);
                at
            }
        };
        &mut self.page.tables[at]
    }

    fn end_hour(&mut self, hour: Hour, out: &mut Vec<Pending>) {
        if let Some(ended) = self.ended {
            assert!(hour > ended, "hour {hour} ended after hour {ended}");
            assert!(hour == ended + 1, "a run's hours are continuous: {hour} follows {ended}; a gap starts a new run");
        } else {
            assert!(hour == self.dir.start.first, "a run's first hour is {}, not {hour}", self.dir.start.first);
        }
        let first = self.dir.start.first;
        for table in &mut self.tables {
            match table {
                TableWriter::State(table) => table.end_hour(hour, first, false, out),
                TableWriter::Log(table) => table.end_hour(hour, out),
            }
        }
        self.ended = Some(hour);
    }

    fn flush(&mut self, out: &mut Vec<Pending>, finish: bool) {
        let last = self.ended;
        for table in &mut self.tables {
            match table {
                TableWriter::State(table) => {
                    match (finish, last) {
                        (true, Some(last)) => table.close_all(last, out),
                        (false, Some(last)) => table.commit_all(last, out),
                        (_, None) => {}
                    }
                    table.flush(out);
                }
                TableWriter::Log(table) => table.flush(out),
            }
        }
        if let Some(raw) = self.lexicon.take_block() {
            out.push(Pending::Lexicon { raw });
        }
    }

    fn place(&mut self, pending: Pending, placed: Option<Extent>) {
        self.place_slotted(pending, placed, None);
    }

    fn place_slotted(&mut self, pending: Pending, placed: Option<Extent>, slot: Option<u16>) {
        let extent = placed.unwrap_or(Extent::EMPTY);
        match pending {
            Pending::Epoch { table, column, piece: Piece::Head { first, through, keys, changes, closed, .. } } => {
                let part = EpochPart { after: first, through, changes, extent, slot };
                let entry = EpochEntry { first, last: through, closed, keys, changes, parts: EpochParts::from_one(part) };
                self.track_delta(table, |delta| delta.epochs.push((column, entry.clone())));
                self.dir.tables[table as usize].columns[column as usize].recent.push(entry);
            }
            Pending::Epoch { table, column, piece: Piece::Part { first, after, through, changes, closed, .. } } => {
                let part = placed.map(|extent| EpochPart { after, through, changes, extent, slot });
                let held = &mut self.dir.tables[table as usize].columns[column as usize].recent;
                if let Some(entry) = held.iter_mut().rev().find(|entry| entry.first == first) {
                    entry.continue_with(part, through, closed);
                    if closed {
                        entry.parts.shrink_to_fit();
                    }
                }
                self.track_delta(table, |delta| delta.continued.push(Continued { column, first, part, through, closed }));
            }
            Pending::Keys { table, first, count, .. } => {
                let entry = KeyBlockEntry { first, count, extent, slot };
                let held = &mut self.dir.tables[table as usize];
                held.key_blocks.push(entry);
                held.keys = first + count;
                self.track_delta(table, |delta| {
                    delta.key_blocks.push(entry);
                    delta.keys = first + count;
                });
            }
            Pending::Rows { table, first_row, rows, first, last, .. } => {
                let entry = LogBlockEntry { first_row, rows, first, last, extent, slot };
                self.dir.tables[table as usize].log_blocks.push(entry);
                self.track_delta(table, |delta| delta.log_blocks.push(entry));
            }
            Pending::Amend { table, first, last, low, high, count, .. } => {
                let entry = AmendEntry { first, last, low, high, count, extent };
                self.dir.tables[table as usize].amendments.push(entry);
                self.track_delta(table, |delta| delta.amendments.push(entry));
            }
            Pending::Lexicon { .. } => {
                if self.page.lexicon.replace(extent).is_some() {
                    self.dir.lexicon.pop();
                }
                self.dir.lexicon.push(extent);
            }
        }
    }

    fn through(&self) -> Hour {
        self.ended.unwrap_or(self.dir.start.first - 1)
    }

    fn take_standings(&mut self) {
        for at in 0..self.tables.len() {
            let standings = self.tables[at].take_standings();
            if !standings.is_empty() {
                self.dir.tables[at].standings.extend(&standings);
                self.track_delta(at as u32, |delta| delta.standings.extend(standings));
            }
        }
    }

    fn complete_years(&self, finish: bool, drop_tables: &[u32]) -> Vec<(u32, u32, u32)> {
        let first = self.dir.start.first;
        let next = self.ended.map_or(first, |ended| ended + 1);
        let mut complete = Vec::new();
        for (at, table) in self.tables.iter().enumerate() {
            if finish && drop_tables.contains(&(at as u32)) {
                continue;
            }
            let TableWriter::State(writer) = table else { continue };
            for (column, held) in self.dir.tables[at].columns.iter().enumerate() {
                if finish && held.years.iter().all(Option::is_none) && held.recent.len() <= 2 {
                    continue;
                }
                let current = if finish { u32::MAX } else { year_of(first, writer.columns[column].open_first().unwrap_or(next)) };
                let mut years: Vec<u32> = held.recent.iter().map(|entry| year_of(first, entry.first)).filter(|&year| year < current).collect();
                years.dedup();
                complete.extend(years.into_iter().map(|year| (at as u32, column as u32, year)));
            }
        }
        complete
    }
}

pub trait SharedShardSink: Sync {
    fn append_extent(&self, bytes: &[u8]) -> io::Result<u64>;
}

struct LockedSink<'a, S: Sink + Send>(std::sync::Mutex<&'a mut S>);

impl<S: Sink + Send> SharedShardSink for LockedSink<'_, S> {
    fn append_extent(&self, bytes: &[u8]) -> io::Result<u64> {
        let mut guard = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let offset = guard.len();
        guard.append(bytes)?;
        Ok(offset)
    }
}

pub struct FormShard {
    pub bytes: Vec<u8>,
    pub placed: bool,
    pub forms: Vec<FormDecl>,
    pub tables: Vec<TableDir>,
}

enum ShardSink<'a> {
    Memory(Vec<u8>),
    Shared(&'a (dyn SharedShardSink + 'a)),
}

impl ShardSink<'_> {
    fn write(&mut self, codec: Codec, raw: Vec<u8>) -> io::Result<Extent> {
        self.write_with(codec, raw, false)
    }

    fn write_final(&mut self, codec: Codec, raw: Vec<u8>) -> io::Result<Extent> {
        self.write_with(codec, raw, true)
    }

    fn write_with(&mut self, codec: Codec, raw: Vec<u8>, final_level: bool) -> io::Result<Extent> {
        let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
        let (codec, stored) = if final_level {
            crate::codec::compress_zstd_final(codec, raw)
        } else {
            codec.compress(raw)
        };
        let offset = match self {
            Self::Memory(buf) => {
                let offset = buf.len() as u64;
                buf.extend_from_slice(&stored);
                offset
            }
            Self::Shared(shared) => shared.append_extent(&stored)?,
        };
        Ok(Extent { offset, stored: stored.len() as u32, raw: raw_length, codec, check: check(&stored) })
    }
}

fn place_year_pages(table: &mut TableDir, first: Hour, mut place: impl FnMut(usize, usize, Vec<u8>) -> io::Result<Option<Extent>>) -> io::Result<()> {
    for (col_idx, col) in table.columns.iter_mut().enumerate() {
        if col.years.iter().all(Option::is_none) && col.recent.len() <= 2 {
            continue;
        }
        let mut by_year: std::collections::BTreeMap<usize, Vec<EpochEntry>> = std::collections::BTreeMap::new();
        for entry in std::mem::take(&mut col.recent) {
            by_year.entry(year_of(first, entry.first) as usize).or_default().push(entry);
        }
        for (year, epochs) in by_year {
            if col.years.len() <= year {
                col.years.resize(year + 1, None);
            }
            col.years[year] = place(col_idx, year, YearPage { epochs }.encode())?;
        }
    }
    Ok(())
}

pub struct ShardWriter<'a> {
    sink: ShardSink<'a>,
    codec: Codec,
    packed: bool,
    pack_buf: Vec<(Pending, Vec<u8>)>,
    pack_raw: usize,
    pack_aux: Vec<(Pending, Vec<u8>)>,
    pack_aux_raw: usize,
    forms: Vec<FormDecl>,
    run: RunWriter,
}

impl<'a> ShardWriter<'a> {
    pub fn new(run_id: RunId, start: RunStart, shared_lexicon: std::sync::Arc<std::sync::Mutex<LexiconWriter>>) -> ShardWriter<'a> {
        let mut run = RunWriter::new(run_id, start, CloseRules::LIVE, None);
        run.lexicon = LexiconWriter::shared_view(shared_lexicon);
        ShardWriter {
            sink: ShardSink::Memory(Vec::new()),
            codec: CHOSEN,
            packed: false,
            pack_buf: Vec::new(),
            pack_raw: 0,
            pack_aux: Vec::new(),
            pack_aux_raw: 0,
            forms: Vec::new(),
            run,
        }
    }

    pub fn streaming(
        run_id: RunId,
        start: RunStart,
        shared_lexicon: std::sync::Arc<std::sync::Mutex<LexiconWriter>>,
        sink: &'a (dyn SharedShardSink + 'a),
    ) -> ShardWriter<'a> {
        let mut run = RunWriter::new(run_id, start, CloseRules::LIVE, None);
        run.streaming = true;
        run.lexicon = LexiconWriter::shared_view(shared_lexicon);
        ShardWriter {
            sink: ShardSink::Shared(sink),
            codec: CHOSEN,
            packed: false,
            pack_buf: Vec::new(),
            pack_raw: 0,
            pack_aux: Vec::new(),
            pack_aux_raw: 0,
            forms: Vec::new(),
            run,
        }
    }

    pub fn with_codec(mut self, codec: Codec) -> ShardWriter<'a> {
        self.codec = codec;
        self
    }

    pub fn with_packed(mut self, packed: bool) -> ShardWriter<'a> {
        self.packed = packed;
        self
    }

    pub fn run_with_forms(&mut self) -> (FormRegistry<'_>, &mut RunWriter) {
        (FormRegistry(&mut self.forms), &mut self.run)
    }

    pub fn end_hour(&mut self, hour: Hour) -> io::Result<()> {
        let mut pending = Vec::new();
        self.run.end_hour(hour, &mut pending);
        self.place(pending)
    }

    fn flush_pack_items(sink: &mut ShardSink<'a>, run: &mut RunWriter, codec: Codec, items: Vec<(Pending, Vec<u8>)>) -> io::Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        if items.len() == 1 {
            let (item, bytes) = items.into_iter().next().expect("single item");
            let extent = sink.write_final(codec, bytes)?;
            run.place(item, Some(extent));
            return Ok(());
        }
        let slices: Vec<&[u8]> = items.iter().map(|(_, b)| b.as_slice()).collect();
        let encoded = crate::bundle::encode_pack(&slices);
        let extent = sink.write_final(codec, encoded)?;
        for (slot_idx, (item, _)) in items.into_iter().enumerate() {
            run.place_slotted(item, Some(extent), Some(slot_idx as u16));
        }
        Ok(())
    }

    fn flush_pack(&mut self) -> io::Result<()> {
        let items = std::mem::take(&mut self.pack_buf);
        self.pack_raw = 0;
        Self::flush_pack_items(&mut self.sink, &mut self.run, self.codec, items)
    }

    fn flush_aux_pack(&mut self) -> io::Result<()> {
        let items = std::mem::take(&mut self.pack_aux);
        self.pack_aux_raw = 0;
        Self::flush_pack_items(&mut self.sink, &mut self.run, self.codec, items)
    }

    fn place(&mut self, pending: Vec<Pending>) -> io::Result<()> {
        let codec = self.codec;
        let pack_epochs = self.packed && codec == Codec::Zstd;
        for mut item in pending {
            let is_epoch = matches!(item, Pending::Epoch { .. });
            let is_aux = matches!(item, Pending::Keys { .. } | Pending::Rows { .. });
            let raw = match &mut item {
                Pending::Epoch { piece: Piece::Head { raw, .. }, .. } => Some(std::mem::take(raw)),
                Pending::Epoch { piece: Piece::Part { raw, .. }, .. } => raw.take(),
                Pending::Keys { raw, .. } | Pending::Rows { raw, .. } | Pending::Amend { raw, .. } | Pending::Lexicon { raw } => Some(std::mem::take(raw)),
            };
            if pack_epochs && is_epoch {
                match raw {
                    Some(bytes) if bytes.len() <= (256 << 10) => {
                        if !self.pack_buf.is_empty()
                            && (self.pack_buf.len() >= crate::bundle::MAX_PACK_SLOTS || self.pack_raw + bytes.len() > (512 << 10))
                        {
                            self.flush_pack()?;
                        }
                        self.pack_raw += bytes.len();
                        self.pack_buf.push((item, bytes));
                    }
                    Some(bytes) => {
                        self.flush_pack()?;
                        let extent = self.sink.write_final(codec, bytes)?;
                        self.run.place(item, Some(extent));
                    }
                    None => {
                        self.flush_pack()?;
                        self.run.place(item, None);
                    }
                }
            } else if pack_epochs && is_aux {
                match raw {
                    Some(bytes) if bytes.len() <= (256 << 10) => {
                        if !self.pack_aux.is_empty()
                            && (self.pack_aux.len() >= crate::bundle::MAX_PACK_SLOTS || self.pack_aux_raw + bytes.len() > (512 << 10))
                        {
                            self.flush_aux_pack()?;
                        }
                        self.pack_aux_raw += bytes.len();
                        self.pack_aux.push((item, bytes));
                    }
                    Some(bytes) => {
                        self.flush_aux_pack()?;
                        let extent = self.sink.write_final(codec, bytes)?;
                        self.run.place(item, Some(extent));
                    }
                    None => {
                        self.flush_aux_pack()?;
                        self.run.place(item, None);
                    }
                }
            } else {
                let extent = raw
                    .map(|bytes| {
                        if pack_epochs {
                            self.sink.write_final(codec, bytes)
                        } else {
                            self.sink.write(codec, bytes)
                        }
                    })
                    .transpose()?;
                self.run.place(item, extent);
            }
        }
        Ok(())
    }

    pub fn finish(mut self, through: Hour) -> io::Result<FormShard> {
        let mut pending = Vec::new();
        self.run.flush(&mut pending, true);
        self.place(pending)?;
        self.flush_pack()?;
        self.flush_aux_pack()?;
        self.run.take_standings();
        self.run.dir.through = through;
        self.run.dir.extend_open(through);
        let mut dir = self.run.dir;
        drop(self.run.tables);
        if self.run.streaming {
            let pack_final = self.packed && self.codec == Codec::Zstd;
            for table in &mut dir.tables {
                place_year_pages(table, dir.start.first, |_, _, raw| {
                    if pack_final {
                        self.sink.write_final(self.codec, raw).map(Some)
                    } else {
                        self.sink.write(self.codec, raw).map(Some)
                    }
                })?;
            }
        }
        let (bytes, placed) = match self.sink {
            ShardSink::Memory(bytes) => (bytes, false),
            ShardSink::Shared(_) => (Vec::new(), true),
        };
        Ok(FormShard { bytes, placed, forms: self.forms, tables: dir.tables })
    }
}

fn shift_extent(extent: &mut Extent, delta: u64) {
    extent.offset += delta;
}

fn shift_table_dir(table: &mut TableDir, delta: u64) {
    for block in &mut table.key_blocks {
        shift_extent(&mut block.extent, delta);
    }
    for col in &mut table.columns {
        for entry in &mut col.recent {
            for part in &mut entry.parts {
                shift_extent(&mut part.extent, delta);
            }
        }
    }
    for block in &mut table.log_blocks {
        shift_extent(&mut block.extent, delta);
    }
    for amend in &mut table.amendments {
        shift_extent(&mut amend.extent, delta);
    }
}

pub struct TableLane {
    run: RunId,
    first: Hour,
    tables: Vec<(u32, TableWriter)>,
    lexicon: Arc<std::sync::Mutex<LexiconWriter>>,
    string_turn: Option<std::sync::mpsc::Receiver<()>>,
    pending: Vec<Pending>,
}

impl TableLane {
    pub fn run(&self) -> RunId {
        self.run
    }

    pub fn state(&mut self, index: u32) -> Option<&mut StateTable> {
        self.tables.iter_mut().find(|(i, _)| *i == index).and_then(|(_, tw)| match tw {
            TableWriter::State(st) => Some(&mut **st),
            TableWriter::Log(_) => None,
        })
    }

    pub fn log(&mut self, index: u32) -> Option<&mut LogTable> {
        self.tables.iter_mut().find(|(i, _)| *i == index).and_then(|(_, tw)| match tw {
            TableWriter::Log(lt) => Some(&mut **lt),
            TableWriter::State(_) => None,
        })
    }

    pub fn order_new_strings(&mut self, turn: std::sync::mpsc::Receiver<()>) {
        self.string_turn = Some(turn);
    }

    pub fn intern(&mut self, text: &str) -> StringId {
        if let Some(turn) = &self.string_turn {
            if let Some(id) = self.lexicon.lock().unwrap_or_else(std::sync::PoisonError::into_inner).known_id(text) {
                return id;
            }
            let _ = turn.recv();
            self.string_turn = None;
        }
        self.lexicon.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id(text)
    }

    pub fn end_hour(&mut self, hour: Hour) {
        let first = self.first;
        for (_, tw) in &mut self.tables {
            match tw {
                TableWriter::State(table) => {
                    if table.ended_hour == Some(hour) && !table.dirty {
                        continue;
                    }
                    let was_dirty = table.dirty;
                    table.end_hour(hour, first, false, &mut self.pending);
                    table.ended_hour = Some(hour);
                    if hour == first {
                        table.trim_after_first_hour(&mut self.pending);
                    } else if was_dirty {
                        table.flush_large_runs_only(hour, 256 << 10, &mut self.pending);
                    }
                }
                TableWriter::Log(table) => {
                    if table.ended_hour == Some(hour) && !table.dirty {
                        continue;
                    }
                    let was_dirty = table.dirty;
                    table.end_hour(hour, &mut self.pending);
                    table.ended_hour = Some(hour);
                    if was_dirty && (table.block.rows() >= 256 || table.amend.len() >= 256) {
                        table.flush(&mut self.pending);
                    }
                }
            }
        }
    }

    pub fn finish_batch(&mut self, through: Hour) {
        for (_, tw) in &mut self.tables {
            match tw {
                TableWriter::State(table) => {
                    table.commit_all(through, &mut self.pending);
                    table.flush(&mut self.pending);
                }
                TableWriter::Log(table) => {
                    table.flush(&mut self.pending);
                }
            }
        }
    }
}

pub struct FormRegistry<'a>(&'a mut Vec<FormDecl>);

impl FormRegistry<'_> {
    pub fn form(&mut self, decl: FormDecl) -> FormId {
        if let Some(at) = self.0.iter().position(|held| held.name == decl.name) {
            let held = &mut self.0[at];
            if held.derived && decl.derived && held.version != decl.version {
                held.version = 0;
            } else {
                held.version = decl.version;
                held.derived = decl.derived;
            }
            return FormId(at as u16);
        }
        self.0.push(decl);
        FormId(u16::try_from(self.0.len() - 1).expect("fewer than 65,536 forms"))
    }

    pub fn declared(&self) -> &[FormDecl] {
        self.0
    }

    pub fn retain_versions(&mut self, keep: impl Fn(&FormDecl) -> bool) {
        for decl in self.0.iter_mut() {
            if decl.derived && !keep(decl) {
                decl.version = 0;
            }
        }
    }
}

pub struct FileWriter<S: Sink> {
    sink: S,
    reader: Option<DiskReader>,
    codec: Codec,
    rules: CloseRules,
    revision: u64,
    facts: Vec<FactRef>,
    forms: Vec<FormDecl>,
    named: Vec<(String, Extent)>,
    finished: Vec<RunRef>,
    finished_list: Option<Extent>,
    finished_dirty: bool,
    parallel_compression: bool,
    tight_memory: bool,
    facts_floor: u64,
    runs: Vec<RunWriter>,
}

#[derive(Clone, Debug, Default)]
pub struct WriterMemoryBytes {
    pub tables: usize,
    pub keys_ordinals: usize,
    pub states_numbers: usize,
    pub bytes_arena: usize,
    pub open_epochs: usize,
    pub pending: usize,
    pub log_tables: usize,
    pub top_tables: Vec<(String, usize)>,
}

impl WriterMemoryBytes {
    pub fn total(&self) -> usize {
        self.keys_ordinals + self.states_numbers + self.bytes_arena + self.open_epochs + self.pending + self.log_tables
    }
}

impl<S: Sink> FileWriter<S> {
    pub fn memory_bytes(&self) -> WriterMemoryBytes {
        let mut out = WriterMemoryBytes::default();
        let mut per_table: Vec<(String, usize)> = Vec::new();
        for run in &self.runs {
            for table in &run.tables {
                out.tables += 1;
                match table {
                    TableWriter::State(st) => {
                        let aux = st.seen.capacity() * size_of::<u32>()
                            + st.fate.capacity()
                            + st.births.capacity() * size_of::<Ordinal>()
                            + st.fated.capacity() * size_of::<Ordinal>();
                        let ko = st.keys.memory_bytes() + aux;
                        let mut sn = 0usize;
                        let mut ba = 0usize;
                        let mut oe = 0usize;
                        let mut pend = 0usize;
                        for col in &st.columns {
                            let (csn, cba) = col.memory_bytes();
                            sn += csn;
                            ba += cba;
                            pend += col.pending.capacity() * size_of::<(Ordinal, PendingValue)>() + col.pending_bytes.capacity();
                            if let Some(open) = &col.open {
                                oe += open.snapshot.capacity() + open.run.memory_bytes();
                            }
                        }
                        out.keys_ordinals += ko;
                        out.states_numbers += sn;
                        out.bytes_arena += ba;
                        out.open_epochs += oe;
                        out.pending += pend;
                        let total = ko + sn + ba + oe + pend;
                        if total > 512 * 1024 {
                            let label = match st.spec.table {
                                TableId::Form(id) => self.forms.get(usize::from(id.0)).map_or_else(|| format!("Form({})", id.0), |f| format!("Form({})", f.name)),
                                TableId::Carry(id) => self.forms.get(usize::from(id.0)).map_or_else(|| format!("Carry({})", id.0), |f| format!("Carry({})", f.name)),
                                other => format!("{other:?}"),
                            };
                            per_table.push((label, total));
                        }
                    }
                    TableWriter::Log(lt) => {
                        let b = lt.births.capacity() * 32 + lt.amends.capacity() * 32;
                        out.log_tables += b;
                    }
                }
            }
        }
        per_table.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
        per_table.truncate(12);
        out.top_tables = per_table;
        out
    }

    pub fn create(mut sink: S) -> io::Result<FileWriter<S>> {
        if sink.len() != 0 {
            return Err(io::Error::other("a new recording is written to an empty file"));
        }
        sink.append(&header())?;
        sink.sync()?;
        let reader = sink.reader().map(DiskReader);
        Ok(FileWriter {
            sink,
            reader,
            codec: CHOSEN,
            rules: CloseRules::START,
            revision: 0,
            facts: Vec::new(),
            forms: Vec::new(),
            named: Vec::new(),
            finished: Vec::new(),
            finished_list: None,
            finished_dirty: false,
            parallel_compression: true,
            tight_memory: false,
            facts_floor: 0,
            runs: Vec::new(),
        })
    }

    pub fn has_disk_reader(&self) -> bool {
        self.reader.is_some()
    }

    pub fn set_parallel_compression(&mut self, parallel: bool) {
        self.parallel_compression = parallel;
    }

    pub fn set_tight_memory(&mut self, tight: bool) {
        self.tight_memory = tight;
    }

    pub fn facts_floor(&self) -> u64 {
        self.facts_floor
    }

    pub fn with_codec(mut self, codec: Codec) -> FileWriter<S> {
        self.codec = codec;
        self
    }

    pub fn with_rules(mut self, rules: CloseRules) -> FileWriter<S> {
        self.rules = rules;
        self
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn into_sink(self) -> S {
        self.sink
    }

    pub fn fact(&mut self, name: &str, format: u32, raw: &[u8]) -> io::Result<()> {
        let codec = if name == "session facts" { Codec::Packed } else { self.codec };
        let extent = put(&mut self.sink, codec, section(SectionKind::Facts, raw))?;
        match self.facts.iter_mut().find(|held| held.name == name) {
            Some(held) => {
                held.format = format;
                held.extent = extent;
            }
            None => self.facts.push(FactRef { name: name.to_owned(), format, extent }),
        }
        if self.runs.is_empty() && self.finished.is_empty() {
            self.facts_floor = self.facts_floor.max(self.sink.len());
        }
        Ok(())
    }

    pub fn named(&mut self, name: &str, raw: &[u8]) -> io::Result<()> {
        self.named_with(name, |out| {
            out.extend_from_slice(raw);
            Ok(())
        })
    }

    pub fn named_with(&mut self, name: &str, write: impl FnOnce(&mut Vec<u8>) -> io::Result<()>) -> io::Result<()> {
        let mut buf = Vec::new();
        buf.push(SectionKind::Named.tag());
        write(&mut buf)?;
        let extent = put(&mut self.sink, self.codec, buf)?;
        match self.named.iter_mut().find(|(held, _)| held == name) {
            Some((_, held)) => *held = extent,
            None => self.named.push((name.to_owned(), extent)),
        }
        Ok(())
    }

    pub fn named_extent(&self, name: &str) -> Option<Extent> {
        self.named.iter().find(|(held, _)| held == name).map(|&(_, extent)| extent)
    }

    pub fn form(&mut self, decl: FormDecl) -> FormId {
        FormRegistry(&mut self.forms).form(decl)
    }

    pub fn run_with_forms(&mut self, run: RunId) -> Option<(FormRegistry<'_>, &mut RunWriter)> {
        let FileWriter { forms, runs, .. } = self;
        let held = runs.iter_mut().find(|held| held.run() == run)?;
        Some((FormRegistry(forms), held))
    }

    pub fn begin_run(&mut self, run: RunId, start: RunStart) -> io::Result<&mut RunWriter> {
        if self.runs.iter().any(|held| held.run() == run) || self.finished.iter().any(|held| held.run == run) {
            return Err(io::Error::other(format!("run {} is already in the recording", run.0)));
        }
        self.runs.push(RunWriter::new(run, start, self.rules, self.reader.clone()));
        Ok(self.runs.last_mut().expect("the run just added"))
    }

    #[cfg(test)]
    pub(crate) fn pending_room(&self) -> usize {
        let columns = self.runs.iter().flat_map(|run| &run.tables).filter_map(|table| match table {
            TableWriter::State(table) => Some(&table.columns),
            TableWriter::Log(_) => None,
        });
        columns.flatten().map(|column| column.pending.capacity()).sum()
    }

    pub fn run(&mut self, run: RunId) -> Option<&mut RunWriter> {
        self.runs.iter_mut().find(|held| held.run() == run)
    }

    fn at(&self, run: RunId) -> io::Result<usize> {
        self.runs.iter().position(|held| held.run() == run).ok_or_else(|| io::Error::other(format!("run {} is not open", run.0)))
    }

    pub fn settle_whole_table(&mut self, run: RunId, table_index: u32, hour: Hour) -> io::Result<()> {
        let at = self.at(run)?;
        let first = self.runs[at].dir.start.first;
        let tidx = table_index as usize;
        if tidx >= self.runs[at].tables.len() {
            return Ok(());
        }
        let mut pending = Vec::new();
        match &mut self.runs[at].tables[tidx] {
            TableWriter::State(table) => {
                table.end_hour(hour, first, true, &mut pending);
                table.ended_hour = Some(hour);
                table.trim_after_first_hour(&mut pending);
            }
            TableWriter::Log(table) => {
                table.end_hour(hour, &mut pending);
                table.ended_hour = Some(hour);
                table.flush(&mut pending);
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        Ok(())
    }

    fn enforce_memory_budget(&mut self, at: usize, hour: Hour, inline_tables: Option<&[u32]>, open_budget: usize, open_target: usize, dense_budget: usize, dense_target: usize) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let mut open_total = 0usize;
        let mut dense_total = 0usize;
        let mut open_candidates: Vec<(usize, usize, usize)> = Vec::new();
        let mut dense_candidates: Vec<(usize, usize, usize, bool, usize)> = Vec::new();
        for (tidx, table) in self.runs[at].tables.iter().enumerate() {
            let TableWriter::State(st) = table else {
                continue;
            };
            if let Some(inline) = inline_tables
                && !(matches!(st.spec.table, TableId::Recorded(_)) || inline.contains(&(tidx as u32)))
            {
                continue;
            }
            for (cidx, col) in st.columns.iter().enumerate() {
                if let Some(open) = &col.open {
                    let bytes = open.snapshot.capacity() + open.run.memory_bytes();
                    open_total = open_total.saturating_add(bytes);
                    if bytes >= 4_096 && (!open.run.is_empty() || open.snapshot.is_held()) {
                        open_candidates.push((tidx, cidx, bytes));
                    }
                }
                for (chidx, chunk) in col.chunks.iter().enumerate() {
                    if let ColumnChunk::Dense(dense) = chunk {
                        let bytes = dense.raw_memory_bytes();
                        dense_total = dense_total.saturating_add(bytes);
                        if bytes >= 4_096 {
                            dense_candidates.push((tidx, cidx, chidx, dense.last_hour.saturating_add(8) >= hour, bytes));
                        }
                    }
                }
            }
        }
        if open_total > open_budget && !open_candidates.is_empty() {
            open_candidates.sort_unstable_by_key(|&(_, _, bytes)| std::cmp::Reverse(bytes));
            let mut pending = Vec::new();
            let mut pending_raw = 0usize;
            for (tidx, cidx, bytes) in open_candidates {
                if open_total <= open_target {
                    break;
                }
                if let TableWriter::State(st) = &mut self.runs[at].tables[tidx]
                    && let Some(piece) = st.columns[cidx].commit(hour)
                {
                    let item = Pending::Epoch { table: st.index, column: cidx as u32, piece };
                    pending_raw += pending_raw_len(&item);
                    pending.push(item);
                    open_total = open_total.saturating_sub(bytes);
                    if pending_raw >= FLUSH_BATCH_RAW {
                        let batch = std::mem::take(&mut pending);
                        pending_raw = 0;
                        self.place(at, batch)?;
                    }
                }
            }
            if !pending.is_empty() {
                self.place(at, pending)?;
            }
        }
        if dense_total > dense_budget && !dense_candidates.is_empty() {
            let hard_cap = dense_budget.saturating_mul(2);
            dense_candidates.sort_unstable_by_key(|&(_, _, _, hot_now, bytes)| (hot_now, std::cmp::Reverse(bytes)));
            for (tidx, cidx, chidx, hot_now, bytes) in dense_candidates {
                if dense_total <= dense_target {
                    break;
                }
                if hot_now && dense_total <= hard_cap {
                    continue;
                }
                if let TableWriter::State(st) = &mut self.runs[at].tables[tidx]
                    && let Some(chunk) = st.columns[cidx].chunks.get_mut(chidx)
                    && let ColumnChunk::Dense(dense) = chunk
                {
                    if let Some(frozen) = dense.freeze(1_024, true) {
                        let saved = bytes.saturating_sub(frozen.compressed.len());
                        *chunk = ColumnChunk::Frozen(frozen);
                        dense_total = dense_total.saturating_sub(saved);
                    }
                }
            }
        }
        Ok(())
    }

    fn push_pending_batched(&mut self, at: usize, pending: &mut Vec<Pending>, pending_raw: &mut usize, placed_any: &mut bool, item: Pending) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        *pending_raw += pending_raw_len(&item);
        pending.push(item);
        if *pending_raw >= FLUSH_BATCH_RAW {
            let batch = std::mem::take(pending);
            *pending_raw = 0;
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_place"), engine_allocation::labels::Kind::Seal);
            self.place(at, batch)?;
            *placed_any = true;
        }
        Ok(())
    }

    fn end_state_table_streaming(
        &mut self,
        at: usize,
        tidx: usize,
        hour: Hour,
        first: Hour,
        pending: &mut Vec<Pending>,
        pending_raw: &mut usize,
        placed_any: &mut bool,
    ) -> io::Result<()> {
        let tight = self.tight_memory;
        let (was_dirty, table_index, prep) = {
            let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else {
                return Ok(());
            };
            if table.ended_hour == Some(hour) && !table.dirty {
                return Ok(());
            }
            let was_dirty = table.dirty;
            let table_index = table.index;
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_end_hour"), engine_allocation::labels::Kind::Seal);
            let prep = table.prepare_end_hour(hour, first);
            (was_dirty, table_index, prep)
        };
        if let Some((keys, live_shrank, sweep_all)) = prep {
            if !sweep_all {
                let dirty_cols = {
                    let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
                    std::mem::take(&mut table.dirty_cols)
                };
                if !dirty_cols.is_empty() {
                    let live = {
                        let TableWriter::State(table) = &self.runs[at].tables[tidx] else { unreachable!() };
                        table.live()
                    };
                    for col in dirty_cols {
                        let piece = {
                            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_end_hour"), engine_allocation::labels::Kind::Seal);
                            let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
                            table.col_dirty[col] = false;
                            table.columns[col].apply(hour, keys, tight);
                            let piece = table.columns[col].settle(hour, live, keys);
                            let col_next = table.columns[col].next_settle_hour(live);
                            table.col_next_settle[col] = col_next;
                            table.next_settle = table.next_settle.min(col_next);
                            piece
                        };
                        if let Some(piece) = piece {
                            self.push_pending_batched(at, pending, pending_raw, placed_any, Pending::Epoch { table: table_index, column: col as u32, piece })?;
                        }
                    }
                }
            } else {
                let (col_count, live) = {
                    let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_end_hour"), engine_allocation::labels::Kind::Seal);
                    let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
                    for &col in &table.dirty_cols {
                        table.columns[col].apply(hour, keys, tight);
                    }
                    (table.columns.len(), table.live())
                };
                let mut next_settle = Hour::MAX;
                for col in 0..col_count {
                    let piece = {
                        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_end_hour"), engine_allocation::labels::Kind::Seal);
                        let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
                        let was_col_dirty = std::mem::take(&mut table.col_dirty[col]);
                        let column = &mut table.columns[col];
                        let should = was_col_dirty
                            || hour >= table.col_next_settle[col]
                            || (live_shrank && column.kind == ColumnKind::Number && column.open.as_ref().is_none_or(|o| o.applied != 0));
                        let piece = if should {
                            let p = column.settle(hour, live, keys);
                            let col_next = column.next_settle_hour(live);
                            table.col_next_settle[col] = col_next;
                            p
                        } else {
                            None
                        };
                        next_settle = next_settle.min(table.col_next_settle[col]);
                        piece
                    };
                    if let Some(piece) = piece {
                        self.push_pending_batched(at, pending, pending_raw, placed_any, Pending::Epoch { table: table_index, column: col as u32, piece })?;
                    }
                }
                if let TableWriter::State(table) = &mut self.runs[at].tables[tidx] {
                    table.dirty_cols.clear();
                    table.next_settle = next_settle;
                }
            }
        }
        let col_count = {
            let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
            table.ended_hour = Some(hour);
            table.columns.len()
        };
        if hour == first {
            let before = pending.len();
            {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_first_trim"), engine_allocation::labels::Kind::Seal);
                let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
                table.trim_after_first_hour(pending);
            }
            for item in &pending[before..] {
                *pending_raw += pending_raw_len(item);
            }
        } else if was_dirty {
            let min_run_bytes = if tight { 2 << 20 } else { 4 << 20 };
            for col in 0..col_count {
                let piece = {
                    let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_flush"), engine_allocation::labels::Kind::Seal);
                    let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
                    table.columns[col].flush_run_only(hour, min_run_bytes)
                };
                if let Some(piece) = piece {
                    self.push_pending_batched(at, pending, pending_raw, placed_any, Pending::Epoch { table: table_index, column: col as u32, piece })?;
                }
            }
            let before = pending.len();
            {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_flush"), engine_allocation::labels::Kind::Seal);
                let TableWriter::State(table) = &mut self.runs[at].tables[tidx] else { unreachable!() };
                table.flush_full_key_chunks(pending);
            }
            for item in &pending[before..] {
                *pending_raw += pending_raw_len(item);
            }
            if tight {
                let mut open_total = 0usize;
                let mut open_cands: Vec<(usize, usize)> = Vec::new();
                if let TableWriter::State(table) = &self.runs[at].tables[tidx] {
                    for (cidx, col) in table.columns.iter().enumerate() {
                        if let Some(open) = &col.open {
                            let bytes = open.snapshot.capacity() + open.run.memory_bytes();
                            open_total = open_total.saturating_add(bytes);
                            if bytes >= 4_096 && (!open.run.is_empty() || open.snapshot.is_held()) {
                                open_cands.push((cidx, bytes));
                            }
                        }
                    }
                }
                if open_total > (8 << 20) && !open_cands.is_empty() {
                    open_cands.sort_unstable_by_key(|&(_, bytes)| std::cmp::Reverse(bytes));
                    for (cidx, bytes) in open_cands {
                        if open_total <= (4 << 20) {
                            break;
                        }
                        let piece = {
                            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_budget"), engine_allocation::labels::Kind::Seal);
                            if let TableWriter::State(table) = &mut self.runs[at].tables[tidx] {
                                table.columns[cidx].commit(hour)
                            } else {
                                None
                            }
                        };
                        if let Some(piece) = piece {
                            open_total = open_total.saturating_sub(bytes);
                            self.push_pending_batched(at, pending, pending_raw, placed_any, Pending::Epoch { table: table_index, column: cidx as u32, piece })?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn end_recorded_and_inline_hour(&mut self, run: RunId, hour: Hour, inline_tables: &[u32]) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let first = self.runs[at].dir.start.first;
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        let mut placed_any = false;
        for tidx in 0..table_count {
            let (is_target, is_state) = match &self.runs[at].tables[tidx] {
                TableWriter::State(t) => (matches!(t.spec.table, TableId::Recorded(_)) || inline_tables.contains(&(tidx as u32)), true),
                TableWriter::Log(t) => (matches!(t.spec.table, TableId::Recorded(_)) || inline_tables.contains(&(tidx as u32)), false),
            };
            if !is_target {
                continue;
            }
            if is_state {
                self.end_state_table_streaming(at, tidx, hour, first, &mut pending, &mut pending_raw, &mut placed_any)?;
            } else {
                let before = pending.len();
                if let TableWriter::Log(table) = &mut self.runs[at].tables[tidx] {
                    if table.ended_hour == Some(hour) && !table.dirty {
                        continue;
                    }
                    let was_dirty = table.dirty;
                    let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_log"), engine_allocation::labels::Kind::Seal);
                    table.end_hour(hour, &mut pending);
                    table.ended_hour = Some(hour);
                    if was_dirty && (table.block.rows() >= 256 || table.amend.len() >= 256) {
                        table.flush(&mut pending);
                    }
                }
                for item in &pending[before..] {
                    pending_raw += pending_raw_len(item);
                }
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_place"), engine_allocation::labels::Kind::Seal);
                self.place(at, batch)?;
                placed_any = true;
            }
        }
        if !pending.is_empty() {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_place"), engine_allocation::labels::Kind::Seal);
            self.place(at, pending)?;
            placed_any = true;
        }
        let check_step = if self.tight_memory { 16 } else { 64 };
        if hour > first && (hour == first + 1 || (hour - first) % check_step == 0) {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_budget"), engine_allocation::labels::Kind::Seal);
            let (open_b, open_t, dense_b, dense_t) = if self.tight_memory {
                (24 << 20, 12 << 20, 48 << 20, 32 << 20)
            } else {
                (48 << 20, 24 << 20, 80 << 20, 48 << 20)
            };
            self.enforce_memory_budget(at, hour, Some(inline_tables), open_b, open_t, dense_b, dense_t)?;
        }
        if placed_any && hour == first {
            self.sink.flush_sink()?;
        }
        if hour == first && self.runs[at].disk.is_some() {
            let run_w = &mut self.runs[at];
            for (tidx, (table, dir)) in run_w.tables.iter_mut().zip(&run_w.dir.tables).enumerate() {
                if let TableWriter::State(st) = table
                    && (matches!(st.spec.table, TableId::Recorded(_)) || inline_tables.contains(&(tidx as u32)))
                {
                    st.sync_disk(dir, Some(first), true, true);
                }
            }
        }
        Ok(())
    }

    pub fn flush_recorded_for_read(&mut self, run: RunId, from: Hour, through: Hour) -> io::Result<Option<(RunDir, crate::file::RecordingFile)>> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("flush_rec"), engine_allocation::labels::Kind::Seal);
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let Some(disk) = self.reader.as_ref().map(|d| Arc::clone(&d.0)) else {
            return Ok(None);
        };
        let at = self.at(run)?;
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        let tight = self.tight_memory;
        let mut flushed_tables: Vec<usize> = Vec::new();
        for tidx in 0..table_count {
            let is_recorded = match &self.runs[at].tables[tidx] {
                TableWriter::State(t) => matches!(t.spec.table, TableId::Recorded(_)),
                TableWriter::Log(t) => matches!(t.spec.table, TableId::Recorded(_)),
            };
            if !is_recorded {
                continue;
            }
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    table.commit_all(through, &mut pending);
                    table.flush(&mut pending);
                    table.trim_after_commit(tight, Some(through));
                }
                TableWriter::Log(table) => {
                    table.flush(&mut pending);
                }
            }
            flushed_tables.push(tidx);
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
                self.sink.flush_sink()?;
                let run_w = &mut self.runs[at];
                for ftidx in flushed_tables.drain(..) {
                    let standings = run_w.tables[ftidx].take_standings();
                    if !standings.is_empty() {
                        run_w.dir.tables[ftidx].standings.extend(&standings);
                        run_w.delta(ftidx as u32).standings.extend(standings);
                    }
                    if let TableWriter::State(st) = &mut run_w.tables[ftidx] {
                        if tight {
                            st.spill_for_batch(&run_w.dir.tables[ftidx], through, true);
                        } else {
                            st.sync_disk(&run_w.dir.tables[ftidx], Some(through), true, tight);
                        }
                    }
                }
            }
        }
        if let Some(raw) = self.runs[at].lexicon.take_block() {
            pending.push(Pending::Lexicon { raw });
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        self.sink.flush_sink()?;
        let run_w = &mut self.runs[at];
        for ftidx in flushed_tables {
            let standings = run_w.tables[ftidx].take_standings();
            if !standings.is_empty() {
                run_w.dir.tables[ftidx].standings.extend(&standings);
                run_w.delta(ftidx as u32).standings.extend(standings);
            }
            if let TableWriter::State(st) = &mut run_w.tables[ftidx] {
                if tight {
                    st.spill_for_batch(&run_w.dir.tables[ftidx], through, true);
                } else {
                    st.sync_disk(&run_w.dir.tables[ftidx], Some(through), true, tight);
                }
            }
        }
        let min_hour = from.saturating_sub(1);
        let mut snap = RunDir {
            run: run_w.dir.run,
            start: run_w.dir.start.clone(),
            through,
            finished: false,
            lexicon: run_w.dir.lexicon.clone(),
            tables: run_w
                .dir
                .tables
                .iter()
                .filter(|t| matches!(t.spec.table, TableId::Recorded(_)))
                .map(|t| {
                    let mut cloned = t.clone();
                    for col in &mut cloned.columns {
                        col.recent.retain(|e| !e.closed || e.last >= min_hour);
                        col.recent.shrink_to_fit();
                    }
                    cloned
                })
                .collect(),
        };
        snap.extend_open(through);
        let file = crate::file::RecordingFile::for_open_read(disk, self.sink.len());
        Ok(Some((snap, file)))
    }

    pub fn end_form_tables_hour(&mut self, run: RunId, hour: Hour, indices: &[u32]) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let first = self.runs[at].dir.start.first;
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        for &idx in indices {
            let tidx = idx as usize;
            if tidx >= self.runs[at].tables.len() {
                continue;
            }
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    if table.ended_hour == Some(hour) && !table.dirty {
                        continue;
                    }
                    let was_dirty = table.dirty;
                    table.end_hour(hour, first, false, &mut pending);
                    table.ended_hour = Some(hour);
                    if hour == first {
                        table.trim_after_first_hour(&mut pending);
                    } else if was_dirty {
                        table.flush_large_runs_only(hour, 256 << 10, &mut pending);
                    }
                }
                TableWriter::Log(table) => {
                    if table.ended_hour == Some(hour) && !table.dirty {
                        continue;
                    }
                    let was_dirty = table.dirty;
                    table.end_hour(hour, &mut pending);
                    table.ended_hour = Some(hour);
                    if was_dirty && (table.block.rows() >= 256 || table.amend.len() >= 256) {
                        table.flush(&mut pending);
                    }
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        Ok(())
    }

    pub fn begin_lanes(&mut self, run: RunId) -> io::Result<Arc<std::sync::Mutex<LexiconWriter>>> {
        let at = self.at(run)?;
        let lex = std::mem::replace(&mut self.runs[at].lexicon, LexiconWriter::new());
        Ok(Arc::new(std::sync::Mutex::new(lex)))
    }

    pub fn checkout_lane(
        &mut self,
        run: RunId,
        indices: &[u32],
        shared_lex: Arc<std::sync::Mutex<LexiconWriter>>,
    ) -> io::Result<TableLane> {
        let at = self.at(run)?;
        let run_w = &mut self.runs[at];
        let first = run_w.dir.start.first;
        let mut tables = Vec::with_capacity(indices.len());
        for &idx in indices {
            let tidx = idx as usize;
            if tidx < run_w.tables.len() {
                let placeholder = TableWriter::Log(Box::new(LogTable::new(idx, TableSpec::log(TableId::Recorded(0), &[]))));
                let tw = std::mem::replace(&mut run_w.tables[tidx], placeholder);
                tables.push((idx, tw));
            }
        }
        Ok(TableLane { run, first, tables, lexicon: shared_lex, string_turn: None, pending: Vec::new() })
    }

    pub fn checkin_lane(
        &mut self,
        run: RunId,
        through: Hour,
        mut lane: TableLane,
    ) -> io::Result<()> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_checkin"), engine_allocation::labels::Kind::Seal);
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let mut returned_indices: Vec<u32> = Vec::with_capacity(lane.tables.len());
        let mut pending: Vec<Pending> = Vec::new();
        let mut pending_raw = 0usize;
        for (idx, tw) in lane.tables.drain(..) {
            let tidx = idx as usize;
            if tidx < self.runs[at].tables.len() {
                self.runs[at].tables[tidx] = tw;
                returned_indices.push(idx);
            }
        }
        for item in lane.pending.drain(..) {
            pending_raw += pending_raw_len(&item);
            pending.push(item);
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        self.sink.flush_sink()?;
        let run_w = &mut self.runs[at];
        for idx in returned_indices {
            let tidx = idx as usize;
            if let Some(TableWriter::State(st)) = run_w.tables.get_mut(tidx) {
                st.spill_for_batch(&run_w.dir.tables[tidx], through, false);
            }
        }
        Ok(())
    }

    pub fn end_lanes(
        &mut self,
        run: RunId,
        shared_lex: Arc<std::sync::Mutex<LexiconWriter>>,
    ) -> io::Result<()> {
        let at = self.at(run)?;
        let lex = Arc::try_unwrap(shared_lex)
            .map(|m| m.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner))
            .unwrap_or_else(|arc| {
                let mut g = arc.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::replace(&mut *g, LexiconWriter::new())
            });
        self.runs[at].lexicon = lex;
        self.sink.flush_sink()?;
        Ok(())
    }

    pub fn finish_form_tables_batch(&mut self, run: RunId, through: Hour, indices: &[u32]) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        for &idx in indices {
            let tidx = idx as usize;
            if tidx >= self.runs[at].tables.len() {
                continue;
            }
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    table.commit_all(through, &mut pending);
                    table.flush(&mut pending);
                }
                TableWriter::Log(table) => {
                    table.flush(&mut pending);
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        self.sink.flush_sink()?;
        let run_w = &mut self.runs[at];
        for &idx in indices {
            let tidx = idx as usize;
            if let Some(TableWriter::State(st)) = run_w.tables.get_mut(tidx) {
                st.spill_for_batch(&run_w.dir.tables[tidx], through, false);
            }
        }
        Ok(())
    }

    pub fn mark_ended(&mut self, run: RunId, through: Hour) -> io::Result<()> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_mark_ended"), engine_allocation::labels::Kind::Seal);
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let first = self.runs[at].dir.start.first;
        let prev_ended = self.runs[at].ended;
        let default_hour = prev_ended.map_or(first, |e| (e + 1).min(through));
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        for tidx in 0..table_count {
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    if table.dirty && table.ended_hour.is_none_or(|h| h < through) {
                        let hour = table.ended_hour.map_or(default_hour, |h| (h + 1).min(through));
                        table.end_hour(hour, first, true, &mut pending);
                        table.ended_hour = Some(through);
                        table.commit_all(through, &mut pending);
                        table.flush(&mut pending);
                    }
                }
                TableWriter::Log(table) => {
                    if table.dirty && table.ended_hour.is_none_or(|h| h < through) {
                        let hour = table.ended_hour.map_or(default_hour, |h| (h + 1).min(through));
                        table.end_hour(hour, &mut pending);
                        table.ended_hour = Some(through);
                        table.flush(&mut pending);
                    }
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
            self.sink.flush_sink()?;
        }
        self.runs[at].ended = Some(through);
        Ok(())
    }

    pub fn trim_deferred_recorded(&mut self, run: RunId, through: Hour, inline_tables: &[u32]) -> io::Result<()> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_trim"), engine_allocation::labels::Kind::Seal);
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        for tidx in 0..table_count {
            let is_target = match &self.runs[at].tables[tidx] {
                TableWriter::State(t) => matches!(t.spec.table, TableId::Recorded(_)) || inline_tables.contains(&(tidx as u32)),
                TableWriter::Log(t) => matches!(t.spec.table, TableId::Recorded(_)) || inline_tables.contains(&(tidx as u32)),
            };
            if !is_target {
                continue;
            }
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    table.flush_runs_and_scratch(through, 2 << 20, &mut pending);
                    if table.keys.len() as u32 - table.flushed >= 64 {
                        table.flush(&mut pending);
                    }
                    table.trim_after_commit(true, Some(through));
                }
                TableWriter::Log(table) => {
                    if table.block.rows() >= 64 || table.amend.len() >= 64 {
                        table.flush(&mut pending);
                    }
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        self.sink.flush_sink()?;
        let run_w = &mut self.runs[at];
        if run_w.disk.is_some() {
            for (tidx, (table, dir)) in run_w.tables.iter_mut().zip(&run_w.dir.tables).enumerate() {
                if let TableWriter::State(st) = table
                    && (matches!(st.spec.table, TableId::Recorded(_)) || inline_tables.contains(&(tidx as u32)))
                {
                    st.sync_disk(dir, Some(through), true, true);
                }
            }
        }
        Ok(())
    }

    pub fn settle_written_before_forms(&mut self, run: RunId, hour: Hour) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let first = self.runs[at].dir.start.first;
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        let mut placed_any = false;
        for tidx in 0..table_count {
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    if !matches!(table.spec.table, TableId::Recorded(_)) {
                        continue;
                    }
                    if !table.dirty && hour != first {
                        continue;
                    }
                    table.end_hour(hour, first, self.tight_memory, &mut pending);
                    table.ended_hour = Some(hour);
                    if hour == first {
                        table.trim_after_first_hour(&mut pending);
                    } else if self.tight_memory {
                        table.flush_runs_and_scratch(hour, 2 << 20, &mut pending);
                    } else {
                        table.flush_large_runs_only(hour, 4 << 20, &mut pending);
                    }
                }
                TableWriter::Log(table) => {
                    if !matches!(table.spec.table, TableId::Recorded(_)) {
                        continue;
                    }
                    if !table.dirty {
                        continue;
                    }
                    table.end_hour(hour, &mut pending);
                    table.ended_hour = Some(hour);
                    if table.block.rows() >= 256 || table.amend.len() >= 256 {
                        table.flush(&mut pending);
                    }
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
                placed_any = true;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
            placed_any = true;
        }
        if placed_any && hour == first {
            self.sink.flush_sink()?;
        }
        Ok(())
    }

    pub fn end_hour(&mut self, run: RunId, hour: Hour) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        {
            let held = &self.runs[at];
            if let Some(ended) = held.ended {
                assert!(hour > ended, "hour {hour} ended after hour {ended}");
                assert!(hour == ended + 1, "a run's hours are continuous: {hour} follows {ended}; a gap starts a new run");
            } else {
                assert!(hour == held.dir.start.first, "a run's first hour is {}, not {hour}", held.dir.start.first);
            }
        }
        let first = self.runs[at].dir.start.first;
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        let mut placed_any = false;
        for tidx in 0..table_count {
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    if table.ended_hour == Some(hour) && !table.dirty {
                        continue;
                    }
                    let was_dirty = table.dirty;
                    table.end_hour(hour, first, self.tight_memory, &mut pending);
                    table.ended_hour = Some(hour);
                    if hour == first {
                        table.trim_after_first_hour(&mut pending);
                    } else if was_dirty {
                        if self.tight_memory {
                            table.flush_runs_and_scratch(hour, 2 << 20, &mut pending);
                        } else {
                            table.flush_large_runs_only(hour, 4 << 20, &mut pending);
                        }
                    }
                }
                TableWriter::Log(table) => {
                    if table.ended_hour == Some(hour) && !table.dirty {
                        continue;
                    }
                    let was_dirty = table.dirty;
                    table.end_hour(hour, &mut pending);
                    table.ended_hour = Some(hour);
                    if was_dirty && (table.block.rows() >= 256 || table.amend.len() >= 256) {
                        table.flush(&mut pending);
                    }
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
                placed_any = true;
            }
        }
        self.runs[at].ended = Some(hour);
        if !pending.is_empty() {
            self.place(at, pending)?;
            placed_any = true;
        }
        let check_step = if self.tight_memory { 16 } else { 64 };
        if hour > first && (hour == first + 1 || (hour - first) % check_step == 0) {
            let (open_b, open_t, dense_b, dense_t) = if self.tight_memory {
                (24 << 20, 12 << 20, 48 << 20, 32 << 20)
            } else {
                (48 << 20, 24 << 20, 80 << 20, 48 << 20)
            };
            self.enforce_memory_budget(at, hour, None, open_b, open_t, dense_b, dense_t)?;
        }
        if placed_any && hour == first {
            self.sink.flush_sink()?;
        }
        if hour == first {
            self.runs[at].sync_disk(true, true);
        }
        Ok(())
    }

    pub fn trim_keys(&mut self, run: RunId) -> io::Result<()> {
        let at = self.at(run)?;
        for table in &mut self.runs[at].tables {
            if let TableWriter::State(st) = table {
                st.keys.freeze_flushed(st.flushed, true, true);
                st.keys.spill_cold_to_disk();
            }
        }
        Ok(())
    }

    pub fn freeze_idle(&mut self, run: RunId, hour: Hour, min_idle_hours: i32) -> io::Result<()> {
        let at = self.at(run)?;
        for table in &mut self.runs[at].tables {
            if let TableWriter::State(st) = table {
                st.freeze_if_idle(hour, min_idle_hours);
            }
        }
        Ok(())
    }

    pub fn flush_open_runs(&mut self, run: RunId, min_run_bytes: usize) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let Some(last) = self.runs[at].ended else {
            return Ok(());
        };
        let tight = self.tight_memory;
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        for tidx in 0..table_count {
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    if tight {
                        table.flush_open_runs(last, min_run_bytes, &mut pending);
                    } else {
                        table.flush_large_runs_only(last, min_run_bytes, &mut pending);
                    }
                }
                TableWriter::Log(table) => {
                    if table.block.rows() >= 64 || !table.amend.is_empty() {
                        table.flush(&mut pending);
                    }
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        self.sink.flush_sink()?;
        self.runs[at].sync_disk(true, true);
        Ok(())
    }

    pub fn trim_deferred(&mut self, run: RunId) -> io::Result<()> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let at = self.at(run)?;
        let Some(last) = self.runs[at].ended else {
            return Ok(());
        };
        let table_count = self.runs[at].tables.len();
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        for tidx in 0..table_count {
            let before = pending.len();
            match &mut self.runs[at].tables[tidx] {
                TableWriter::State(table) => {
                    table.flush_runs_and_scratch(last, 2 << 20, &mut pending);
                    if table.keys.len() as u32 - table.flushed >= 64 {
                        table.flush(&mut pending);
                    }
                    table.trim_after_commit(true, Some(last));
                }
                TableWriter::Log(table) => {
                    if table.block.rows() >= 64 || table.amend.len() >= 64 {
                        table.flush(&mut pending);
                    }
                }
            }
            for item in &pending[before..] {
                pending_raw += pending_raw_len(item);
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        self.sink.flush_sink()?;
        self.runs[at].sync_disk(true, true);
        Ok(())
    }

    fn place(&mut self, at: usize, mut pending: Vec<Pending>) -> io::Result<()> {
        if let Some(earlier) = self.runs[at].page.lexicon {
            for item in &mut pending {
                if let Pending::Lexicon { raw } = item {
                    let held = earlier.read_from(&SinkRead(&self.sink), self.sink.len())?;
                    *raw = crate::lexicon::merged_block(&held, raw)?;
                }
            }
        }
        let codec = self.codec;
        if !self.parallel_compression || codec == Codec::Packed || pending.len() < 8 {
            for mut item in pending {
                let raw = match &mut item {
                    Pending::Epoch { piece: Piece::Head { raw, .. }, .. } => Some(std::mem::take(raw)),
                    Pending::Epoch { piece: Piece::Part { raw, .. }, .. } => raw.take(),
                    Pending::Keys { raw, .. } | Pending::Rows { raw, .. } | Pending::Amend { raw, .. } | Pending::Lexicon { raw } => {
                        Some(std::mem::take(raw))
                    }
                };
                let extent = match raw {
                    Some(raw) => {
                        let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                        let (used, stored) = codec.compress(raw);
                        let checksum = check(&stored);
                        let offset = self.sink.len();
                        self.sink.append(&stored)?;
                        Some(Extent { offset, stored: stored.len() as u32, raw: raw_length, codec: used, check: checksum })
                    }
                    None => None,
                };
                self.runs[at].place(item, extent);
            }
            return Ok(());
        }
        let raws: Vec<Option<Vec<u8>>> = pending
            .iter_mut()
            .map(|item| match item {
                Pending::Epoch { piece: Piece::Head { raw, .. }, .. } => Some(std::mem::take(raw)),
                Pending::Epoch { piece: Piece::Part { raw, .. }, .. } => raw.take(),
                Pending::Keys { raw, .. } | Pending::Rows { raw, .. } | Pending::Amend { raw, .. } | Pending::Lexicon { raw } => {
                    Some(std::mem::take(raw))
                }
            })
            .collect();
        let compressed = compress_batch(codec, raws)?;
        for (item, ready) in pending.into_iter().zip(compressed) {
            let extent = match ready {
                Some((raw_length, used, stored, checksum)) => {
                    let offset = self.sink.len();
                    self.sink.append(&stored)?;
                    Some(Extent { offset, stored: stored.len() as u32, raw: raw_length, codec: used, check: checksum })
                }
                None => None,
            };
            self.runs[at].place(item, extent);
        }
        Ok(())
    }

    fn settle_run(&mut self, at: usize, finish: bool, drop_tables: &[u32]) -> io::Result<RunRef> {
        const FLUSH_BATCH_RAW: usize = 2 << 20;
        let last = self.runs[at].ended;
        let table_count = self.runs[at].tables.len();
        let mut replaced_committed_hour = false;
        let mut pending = Vec::new();
        let mut pending_raw = 0usize;
        for tidx in 0..table_count {
            if finish && drop_tables.contains(&(tidx as u32)) {
                continue;
            }
            let before = pending.len();
            let run = &mut self.runs[at];
            match &mut run.tables[tidx] {
                TableWriter::State(table) => {
                    match (finish, last) {
                        (true, Some(last)) => {
                            if table.dirty {
                                table.finish_changes(run.dir.start.first, last, &mut run.dir.tables[tidx], &mut self.sink, self.codec, &mut pending)?;
                                replaced_committed_hour |= run.dir.through == last;
                            }
                            table.close_all(last, &mut pending);
                        }
                        (false, Some(last)) => table.commit_all(last, &mut pending),
                        (_, None) => {}
                    }
                    table.flush(&mut pending);
                    if !finish {
                        table.trim_after_commit(self.tight_memory, last);
                    }
                }
                TableWriter::Log(table) => {
                    if finish && let Some(last) = last {
                        table.end_hour(last, &mut pending);
                    }
                    table.flush(&mut pending);
                }
            }
            for item in &pending[before..] {
                pending_raw += match item {
                    Pending::Epoch { piece: Piece::Head { raw, .. }, .. } => raw.len(),
                    Pending::Epoch { piece: Piece::Part { raw: Some(raw), .. }, .. } => raw.len(),
                    Pending::Epoch { piece: Piece::Part { raw: None, .. }, .. } => 0,
                    Pending::Keys { raw, .. } | Pending::Rows { raw, .. } | Pending::Amend { raw, .. } | Pending::Lexicon { raw } => raw.len(),
                };
            }
            if pending_raw >= FLUSH_BATCH_RAW {
                let batch = std::mem::take(&mut pending);
                pending_raw = 0;
                self.place(at, batch)?;
            }
        }
        if replaced_committed_hour {
            self.unlay();
        }
        if let Some(raw) = self.runs[at].lexicon.take_block() {
            pending.push(Pending::Lexicon { raw });
        }
        if !pending.is_empty() {
            self.place(at, pending)?;
        }
        self.runs[at].take_standings();
        let completed = self.runs[at].complete_years(finish, drop_tables);
        for chunk in completed.chunks(64) {
            let raws: Vec<Option<Vec<u8>>> = chunk
                .iter()
                .map(|&(table, column, year)| {
                    let run = &self.runs[at];
                    let first = run.dir.start.first;
                    let held = &run.dir.tables[table as usize].columns[column as usize];
                    let epochs: Vec<EpochEntry> = held
                        .recent
                        .iter()
                        .filter(|entry| year_of(first, entry.first) == year)
                        .cloned()
                        .collect();
                    Some(YearPage { epochs }.encode())
                })
                .collect();
            let codec = self.codec;
            let compressed: Vec<Option<(u32, Codec, Vec<u8>, u64)>> =
                if self.parallel_compression && codec != Codec::Packed && raws.len() >= 8 {
                    compress_batch(codec, raws)?
                } else {
                    raws.into_iter()
                        .map(|raw| {
                            raw.map(|raw| {
                                let raw_length = u32::try_from(raw.len()).map_err(|_| {
                                    io::Error::other("a recording section of 4 GiB or more")
                                })?;
                                let (used, stored) = codec.compress(raw);
                                let checksum = check(&stored);
                                Ok((raw_length, used, stored, checksum))
                            })
                            .transpose()
                        })
                        .collect::<io::Result<Vec<_>>>()?
                };
            for (&(table, column, year), ready) in chunk.iter().zip(compressed) {
                let (raw_length, used, stored, checksum) = ready.expect("encoded year page");
                let offset = self.sink.len();
                self.sink.append(&stored)?;
                let extent = Extent {
                    offset,
                    stored: stored.len() as u32,
                    raw: raw_length,
                    codec: used,
                    check: checksum,
                };
                let run = &mut self.runs[at];
                let first = run.dir.start.first;
                let held = &mut run.dir.tables[table as usize].columns[column as usize];
                if held.years.len() <= year as usize {
                    held.years.resize(year as usize + 1, None);
                }
                held.years[year as usize] = Some(extent);
                held.recent.retain(|entry| year_of(first, entry.first) != year);
                held.recent.shrink_to_fit();
                run.delta(table).years.push((column, year, extent));
            }
        }
        let run = &mut self.runs[at];
        let through = run.through();
        run.dir.through = through;
        run.dir.extend_open(through);
        if finish && !drop_tables.is_empty() {
            let mut idx = 0u32;
            run.dir.tables.retain(|_| {
                let keep = !drop_tables.contains(&idx);
                idx += 1;
                keep
            });
        }
        run.dir.finished = finish;
        let year = run.dir.year(run.ended.unwrap_or(run.dir.start.first));
        let consolidate = finish || run.directory.is_none() || year > run.directory_year;
        if consolidate {
            let extent = put(&mut self.sink, self.codec, run.dir.encode())?;
            run.directory = Some(extent);
            run.directory_year = year;
            run.last_page = None;
        } else if !run.page.tables.is_empty() || run.page.lexicon.is_some() || run.page.through != through {
            run.page.previous = run.last_page;
            run.page.through = through;
            run.page.tables.sort_by_key(|delta| delta.table);
            let extent = put(&mut self.sink, self.codec, run.page.encode())?;
            run.last_page = Some(extent);
        }
        run.page = DirectoryPage { through, ..DirectoryPage::default() };
        run.delta_idx.clear();
        Ok(RunRef { run: run.run(), first: run.dir.start.first, through, directory: run.directory, page: run.last_page })
    }

    pub fn commit(&mut self) -> io::Result<Revision> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("commit_writer"), engine_allocation::labels::Kind::Seal);
        let mut open = Vec::with_capacity(self.runs.len());
        for at in 0..self.runs.len() {
            open.push(self.settle_run(at, false, &[])?);
        }
        let rev = self.publish(open)?;
        let tight = self.tight_memory;
        for run in &mut self.runs {
            run.sync_disk(true, tight);
        }
        Ok(rev)
    }

    fn copy_extent_buf(&mut self, src: &crate::file::RecordingFile, extent: &Extent, buf: &mut Vec<u8>) -> io::Result<Extent> {
        if extent.codec == Codec::ZstdOn {
            return self.write_whole(extent.read_from(&**src.reader(), src.revision().length)?);
        }
        buf.resize(extent.stored as usize, 0);
        extent.read_stored(&**src.reader(), src.revision().length, buf)?;
        let offset = self.sink.len();
        self.sink.append(buf)?;
        Ok(Extent { offset, stored: extent.stored, raw: extent.raw, codec: extent.codec, check: extent.check })
    }

    fn write_whole(&mut self, raw: Vec<u8>) -> io::Result<Extent> {
        let size = raw.len() as u32;
        let (codec, stored) = Codec::Zstd.compress_settled(raw);
        let offset = self.sink.len();
        self.sink.append(&stored)?;
        Ok(Extent { offset, stored: stored.len() as u32, raw: size, codec, check: check(&stored) })
    }

    pub fn copy_extent_raw(&mut self, src: &crate::file::RecordingFile, extent: &Extent) -> io::Result<Extent> {
        let mut buf = Vec::new();
        self.copy_extent_buf(src, extent, &mut buf)
    }

    pub fn copy_facts(&mut self, src: &crate::file::RecordingFile) -> io::Result<()> {
        for fact in src.facts() {
            let extent = self.copy_extent_raw(src, &fact.extent)?;
            self.facts.push(FactRef { name: fact.name.clone(), format: fact.format, extent });
        }
        if self.runs.is_empty() && self.finished.is_empty() {
            self.facts_floor = self.facts_floor.max(self.sink.len());
        }
        Ok(())
    }

    pub fn copy_named_raw(&mut self, src: &crate::file::RecordingFile, name: &str, extent: &Extent) -> io::Result<()> {
        let copied = self.copy_extent_raw(src, extent)?;
        match self.named.iter_mut().find(|(held, _)| held == name) {
            Some((_, held)) => *held = copied,
            None => self.named.push((name.to_owned(), copied)),
        }
        Ok(())
    }

    fn copy_table_dir_buf(
        &mut self,
        src: &crate::file::RecordingFile,
        table: &TableDir,
        remapped_table: TableId,
        buf: &mut Vec<u8>,
        pending_pages: &mut Vec<(usize, usize, usize, Vec<u8>)>,
        table_idx: usize,
    ) -> io::Result<TableDir> {
        let mut spec = table.spec.clone();
        spec.table = remapped_table;
        let mut out = TableDir {
            spec,
            keys: table.keys,
            key_blocks: Vec::with_capacity(table.key_blocks.len()),
            standings: table.standings.clone(),
            columns: Vec::with_capacity(table.columns.len()),
            log_blocks: Vec::with_capacity(table.log_blocks.len()),
            amendments: Vec::with_capacity(table.amendments.len()),
        };
        let mut copied_extents: HashMap<Extent, Extent> = HashMap::new();
        for block in &table.key_blocks {
            let extent = match copied_extents.get(&block.extent) {
                Some(&copied) => copied,
                None => {
                    let copied = self.copy_extent_buf(src, &block.extent, buf)?;
                    copied_extents.insert(block.extent, copied);
                    copied
                }
            };
            out.key_blocks.push(KeyBlockEntry { first: block.first, count: block.count, extent, slot: block.slot });
        }
        for (col_idx, col) in table.columns.iter().enumerate() {
            let years = vec![None; col.years.len()];
            for (year_idx, year) in col.years.iter().enumerate() {
                if let Some(extent) = year {
                    let mut page = src.year_page(extent).map_err(io::Error::from)?;
                    for entry in &mut page.epochs {
                        for part in &mut entry.parts {
                            part.extent = match copied_extents.get(&part.extent) {
                                Some(&copied) => copied,
                                None => {
                                    let copied = self.copy_extent_buf(src, &part.extent, buf)?;
                                    copied_extents.insert(part.extent, copied);
                                    copied
                                }
                            };
                        }
                    }
                    pending_pages.push((table_idx, col_idx, year_idx, page.encode()));
                }
            }
            let mut recent = Vec::with_capacity(col.recent.len());
            for entry in &col.recent {
                let mut copied = entry.clone();
                for part in &mut copied.parts {
                    part.extent = match copied_extents.get(&part.extent) {
                        Some(&existing) => existing,
                        None => {
                            let new_ext = self.copy_extent_buf(src, &part.extent, buf)?;
                            copied_extents.insert(part.extent, new_ext);
                            new_ext
                        }
                    };
                }
                recent.push(copied);
            }
            out.columns.push(crate::directory::ColumnDir { years, recent });
        }
        for block in &table.log_blocks {
            let extent = match copied_extents.get(&block.extent) {
                Some(&copied) => copied,
                None => {
                    let copied = self.copy_extent_buf(src, &block.extent, buf)?;
                    copied_extents.insert(block.extent, copied);
                    copied
                }
            };
            out.log_blocks.push(LogBlockEntry {
                first_row: block.first_row,
                rows: block.rows,
                first: block.first,
                last: block.last,
                extent,
                slot: block.slot,
            });
        }
        for amend in &table.amendments {
            out.amendments.push(AmendEntry {
                first: amend.first,
                last: amend.last,
                low: amend.low,
                high: amend.high,
                count: amend.count,
                extent: self.copy_extent_buf(src, &amend.extent, buf)?,
            });
        }
        Ok(out)
    }

    pub fn copy_table_dir(&mut self, src: &crate::file::RecordingFile, table: &TableDir, remapped_table: TableId) -> io::Result<TableDir> {
        let mut buf = Vec::new();
        let mut pages = Vec::new();
        let mut out = self.copy_table_dir_buf(src, table, remapped_table, &mut buf, &mut pages, 0)?;
        for (_, col_idx, year_idx, raw) in pages {
            out.columns[col_idx].years[year_idx] = Some(put(&mut self.sink, self.codec, raw)?);
        }
        Ok(out)
    }

    pub fn write_rebuilt_run(
        &mut self,
        src: &crate::file::RecordingFile,
        src_dir: &RunDir,
        keep_form: impl Fn(&FormDecl) -> bool,
        shards: Vec<FormShard>,
        extra_lexicon: Option<Vec<u8>>,
    ) -> io::Result<Revision> {
        self.append_rebuilt_run(src, src_dir, keep_form, shards, extra_lexicon)?;
        self.finish_rebuilt()
    }

    pub fn with_shared_sink<R>(&mut self, f: impl FnOnce(&dyn SharedShardSink) -> R) -> R
    where
        S: Send,
    {
        let locked = LockedSink(std::sync::Mutex::new(&mut self.sink));
        f(&locked)
    }

    pub fn append_rebuilt_run(
        &mut self,
        src: &crate::file::RecordingFile,
        src_dir: &RunDir,
        keep_form: impl Fn(&FormDecl) -> bool,
        shards: Vec<FormShard>,
        extra_lexicon: Option<Vec<u8>>,
    ) -> io::Result<()> {
        self.append_run(src, src_dir, keep_form, shards, extra_lexicon, None)
    }

    pub fn append_tightened_run(&mut self, src: &crate::file::RecordingFile, src_dir: &RunDir, tightener: &mut tighten::Tightener<'_>) -> io::Result<()> {
        for decl in &src.root().forms {
            self.form(decl.clone());
        }
        self.append_run(src, src_dir, |_| true, Vec::new(), None, Some(tightener))
    }

    fn append_run(
        &mut self,
        src: &crate::file::RecordingFile,
        src_dir: &RunDir,
        keep_form: impl Fn(&FormDecl) -> bool,
        shards: Vec<FormShard>,
        extra_lexicon: Option<Vec<u8>>,
        mut tightener: Option<&mut tighten::Tightener<'_>>,
    ) -> io::Result<()> {
        enum CopyTarget {
            Lexicon(usize),
            KeyBlock(usize, usize),
            YearEpochPart(usize, usize, usize),
            RecentPart(usize, usize, usize, usize),
            LogBlock(usize, usize),
            Amend(usize, usize),
        }

        let committed = src.revision().length;
        let reader = src.reader();
        let header_floor = crate::header::HEADER_BYTES as u64;
        let mut jobs: Vec<(Extent, CopyTarget)> = Vec::new();
        let mut lexicon: Vec<Extent> = Vec::with_capacity(src_dir.lexicon.len() + usize::from(extra_lexicon.is_some()));
        for (i, extent) in src_dir.lexicon.iter().copied().enumerate() {
            lexicon.push(extent);
            jobs.push((extent, CopyTarget::Lexicon(i)));
        }

        let src_forms = &src.root().forms;
        let mut tables: Vec<TableDir> = Vec::with_capacity(src_dir.tables.len());
        let mut kept_year_extents: Vec<(usize, usize, usize, Extent)> = Vec::new();
        for table in &src_dir.tables {
            let remapped = match table.spec.table {
                TableId::Recorded(id) => Some(TableId::Recorded(id)),
                TableId::Form(id) => src_forms.get(usize::from(id.0)).filter(|decl| keep_form(decl)).map(|decl| TableId::Form(self.form(decl.clone()))),
                TableId::Carry(id) => src_forms.get(usize::from(id.0)).filter(|decl| keep_form(decl)).map(|decl| TableId::Carry(self.form(decl.clone()))),
            };
            let Some(target_id) = remapped else { continue };
            let tidx = tables.len();
            let mut spec = table.spec.clone();
            spec.table = target_id;
            let mut out = TableDir {
                spec,
                keys: table.keys,
                key_blocks: table.key_blocks.clone(),
                standings: table.standings.clone(),
                columns: Vec::with_capacity(table.columns.len()),
                log_blocks: table.log_blocks.clone(),
                amendments: table.amendments.clone(),
            };
            for (i, block) in out.key_blocks.iter().enumerate() {
                jobs.push((block.extent, CopyTarget::KeyBlock(tidx, i)));
            }
            for (col_idx, col) in table.columns.iter().enumerate() {
                for (year_idx, year) in col.years.iter().enumerate() {
                    if let Some(extent) = year {
                        kept_year_extents.push((tidx, col_idx, year_idx, *extent));
                    }
                }
                let recent = col.recent.clone();
                for (eidx, entry) in recent.iter().enumerate() {
                    for (pidx, part) in entry.parts.iter().enumerate() {
                        jobs.push((part.extent, CopyTarget::RecentPart(tidx, col_idx, eidx, pidx)));
                    }
                }
                out.columns.push(crate::directory::ColumnDir { years: vec![None; col.years.len()], recent });
            }
            for (i, block) in out.log_blocks.iter().enumerate() {
                jobs.push((block.extent, CopyTarget::LogBlock(tidx, i)));
            }
            for (i, amend) in out.amendments.iter().enumerate() {
                jobs.push((amend.extent, CopyTarget::Amend(tidx, i)));
            }
            tables.push(out);
        }

        let mut kept_pages: Vec<(usize, usize, usize, YearPage)> = Vec::with_capacity(kept_year_extents.len());
        if !kept_year_extents.is_empty() {
            kept_year_extents.sort_unstable_by_key(|&(_, _, _, ext)| ext.offset);
            const MAX_WIN: usize = 8 << 20;
            const MAX_GAP: u64 = 128 << 10;
            let mut buf = Vec::new();
            let mut i = 0;
            while i < kept_year_extents.len() {
                let first_ext = kept_year_extents[i].3;
                if first_ext.offset < header_floor || first_ext.end() > committed {
                    return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", first_ext.offset))));
                }
                let win_start = first_ext.offset;
                let mut win_end = first_ext.end();
                let mut j = i + 1;
                if (win_end - win_start) as usize <= MAX_WIN {
                    while j < kept_year_extents.len() {
                        let ext = kept_year_extents[j].3;
                        if ext.offset < header_floor || ext.end() > committed {
                            return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", ext.offset))));
                        }
                        if ext.offset > win_end + MAX_GAP {
                            break;
                        }
                        let new_end = win_end.max(ext.end());
                        if (new_end - win_start) as usize > MAX_WIN {
                            break;
                        }
                        win_end = new_end;
                        j += 1;
                    }
                }
                buf.resize((win_end - win_start) as usize, 0);
                reader.read_at(win_start, &mut buf)?;
                let mut raw = Vec::new();
                for &(tidx, col_idx, year_idx, ext) in &kept_year_extents[i..j] {
                    let rel = (ext.offset - win_start) as usize;
                    let slice = &buf[rel..rel + ext.stored as usize];
                    if check(slice) != ext.check {
                        return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} differs from its check", ext.offset))));
                    }
                    ext.codec.decompress_into(slice, ext.raw as usize, &mut raw).map_err(io::Error::from)?;
                    let page = YearPage::decode(&raw).map_err(io::Error::from)?;
                    let pidx = kept_pages.len();
                    for (eidx, entry) in page.epochs.iter().enumerate() {
                        for (part_idx, part) in entry.parts.iter().enumerate() {
                            jobs.push((part.extent, CopyTarget::YearEpochPart(pidx, eidx, part_idx)));
                        }
                    }
                    kept_pages.push((tidx, col_idx, year_idx, page));
                }
                i = j;
            }
        }

        if !jobs.is_empty() {
            jobs.sort_unstable_by_key(|(ext, _)| ext.offset);
            const MAX_WIN: usize = 8 << 20;
            const MAX_GAP: u64 = 128 << 10;
            let mut buf = Vec::new();
            let mut i = 0;
            while i < jobs.len() {
                let first_ext = jobs[i].0;
                if first_ext.offset < header_floor || first_ext.end() > committed {
                    return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", first_ext.offset))));
                }
                let win_start = first_ext.offset;
                let mut win_end = first_ext.end();
                let mut j = i + 1;
                if (win_end - win_start) as usize <= MAX_WIN {
                    while j < jobs.len() {
                        let ext = jobs[j].0;
                        if ext.offset < header_floor || ext.end() > committed {
                            return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", ext.offset))));
                        }
                        if ext.offset > win_end + MAX_GAP {
                            break;
                        }
                        let new_end = win_end.max(ext.end());
                        if (new_end - win_start) as usize > MAX_WIN {
                            break;
                        }
                        win_end = new_end;
                        j += 1;
                    }
                }
                buf.resize((win_end - win_start) as usize, 0);
                reader.read_at(win_start, &mut buf)?;
                let mut last_src: Option<(Extent, Extent)> = None;
                for (at, (ext, target)) in (i..j).zip(&jobs[i..j]) {
                    let copied = match last_src {
                        Some((prev_ext, prev_copied)) if prev_ext == *ext => prev_copied,
                        _ => {
                            let rel = (ext.offset - win_start) as usize;
                            let slice = &buf[rel..rel + ext.stored as usize];
                            if check(slice) != ext.check {
                                return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} differs from its check", ext.offset))));
                            }
                            let c = if let Some(tightener) = tightener.as_deref_mut() {
                                let shared = jobs[at..].iter().take_while(|(held, _)| held == ext);
                                let column = |tidx: usize, col: usize, entry: &EpochEntry, part: usize| {
                                    (part == 0 && entry.first == src_dir.start.first).then(|| tighten::Held::Column(tables[tidx].spec.table, tables[tidx].spec.columns[col].field))
                                };
                                let opening = shared.filter_map(|(_, target)| match *target {
                                    CopyTarget::Lexicon(idx) => Some(tighten::Held::Lexicon(idx)),
                                    CopyTarget::KeyBlock(tidx, idx) => Some(tighten::Held::Keys(tables[tidx].spec.table, idx)),
                                    CopyTarget::YearEpochPart(pidx, eidx, part) => column(kept_pages[pidx].0, kept_pages[pidx].1, &kept_pages[pidx].3.epochs[eidx], part),
                                    CopyTarget::RecentPart(tidx, cidx, eidx, part) => column(tidx, cidx, &tables[tidx].columns[cidx].recent[eidx], part),
                                    CopyTarget::LogBlock(..) | CopyTarget::Amend(..) => None,
                                });
                                let opening = opening.collect();
                                tightener.place(&mut self.sink, src, ext, slice, opening)?
                            } else if ext.codec == Codec::ZstdOn {
                                self.write_whole(ext.read_from(&**reader, committed)?)?
                            } else {
                                let offset = self.sink.len();
                                self.sink.append(slice)?;
                                Extent { offset, ..*ext }
                            };
                            last_src = Some((*ext, c));
                            c
                        }
                    };
                    match *target {
                        CopyTarget::Lexicon(idx) => lexicon[idx] = copied,
                        CopyTarget::KeyBlock(tidx, idx) => tables[tidx].key_blocks[idx].extent = copied,
                        CopyTarget::YearEpochPart(pidx, eidx, part_idx) => kept_pages[pidx].3.epochs[eidx].parts[part_idx].extent = copied,
                        CopyTarget::RecentPart(tidx, cidx, eidx, part_idx) => tables[tidx].columns[cidx].recent[eidx].parts[part_idx].extent = copied,
                        CopyTarget::LogBlock(tidx, idx) => tables[tidx].log_blocks[idx].extent = copied,
                        CopyTarget::Amend(tidx, idx) => tables[tidx].amendments[idx].extent = copied,
                    }
                }
                i = j;
            }
        }

        if let Some(raw) = extra_lexicon {
            lexicon.push(put(&mut self.sink, self.codec, raw)?);
        }

        let mut pending_pages: Vec<(usize, usize, usize, Vec<u8>)> = Vec::with_capacity(kept_pages.len());
        for (tidx, col_idx, year_idx, page) in kept_pages {
            pending_pages.push((tidx, col_idx, year_idx, page.encode()));
        }

        let first = src_dir.start.first;
        for shard in shards {
            let base = if shard.placed {
                0
            } else {
                let base = self.sink.len();
                self.sink.append(&shard.bytes)?;
                base
            };
            let form_map: Vec<FormId> = shard.forms.into_iter().map(|decl| self.form(decl)).collect();
            for mut table in shard.tables {
                table.spec.table = match table.spec.table {
                    TableId::Form(id) => TableId::Form(form_map[usize::from(id.0)]),
                    TableId::Carry(id) => TableId::Carry(form_map[usize::from(id.0)]),
                    TableId::Recorded(id) => TableId::Recorded(id),
                };
                if !shard.placed {
                    shift_table_dir(&mut table, base);
                }
                let tidx = tables.len();
                place_year_pages(&mut table, first, |column, year, raw| {
                    pending_pages.push((tidx, column, year, raw));
                    Ok(None)
                })?;
                tables.push(table);
            }
        }
        if !pending_pages.is_empty() {
            let mut coords = Vec::with_capacity(pending_pages.len());
            let mut raws = Vec::with_capacity(pending_pages.len());
            for (tidx, col_idx, year_idx, raw) in pending_pages {
                coords.push((tidx, col_idx, year_idx));
                raws.push(Some(raw));
            }
            let compressed = if self.parallel_compression && self.codec != Codec::Packed && raws.len() >= 8 {
                compress_batch(self.codec, raws)?
            } else {
                raws.into_iter()
                    .map(|raw| {
                        raw.map(|raw| {
                            let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                            let (used, stored) = self.codec.compress(raw);
                            let checksum = check(&stored);
                            Ok((raw_length, used, stored, checksum))
                        })
                        .transpose()
                    })
                    .collect::<io::Result<Vec<_>>>()?
            };
            for ((tidx, col_idx, year_idx), ready) in coords.into_iter().zip(compressed) {
                let (raw_length, used, stored, checksum) = ready.expect("encoded year page");
                let offset = self.sink.len();
                self.sink.append(&stored)?;
                tables[tidx].columns[col_idx].years[year_idx] = Some(Extent {
                    offset,
                    stored: stored.len() as u32,
                    raw: raw_length,
                    codec: used,
                    check: checksum,
                });
            }
        }
        let dir = RunDir {
            run: src_dir.run,
            start: src_dir.start.clone(),
            through: src_dir.through,
            finished: true,
            lexicon,
            tables,
        };
        let directory = put(&mut self.sink, self.codec, dir.encode())?;
        let finished = RunRef { run: dir.run, first: dir.start.first, through: dir.through, directory: Some(directory), page: None };
        self.finished.push(finished);
        self.finished_dirty = true;
        Ok(())
    }

    pub fn append_form_shard_run(&mut self, src_dir: &RunDir, shards: Vec<FormShard>, extra_lexicon: Option<Vec<u8>>) -> io::Result<()> {
        let mut lexicon: Vec<Extent> = Vec::new();
        if let Some(raw) = extra_lexicon {
            lexicon.push(put(&mut self.sink, self.codec, raw)?);
        }
        let mut tables: Vec<TableDir> = Vec::new();
        let mut pending_pages: Vec<(usize, usize, usize, Vec<u8>)> = Vec::new();
        let first = src_dir.start.first;
        for shard in shards {
            let base = if shard.placed {
                0
            } else {
                let base = self.sink.len();
                self.sink.append(&shard.bytes)?;
                base
            };
            let form_map: Vec<FormId> = shard.forms.into_iter().map(|decl| self.form(decl)).collect();
            for mut table in shard.tables {
                table.spec.table = match table.spec.table {
                    TableId::Form(id) => TableId::Form(form_map[usize::from(id.0)]),
                    TableId::Carry(id) => TableId::Carry(form_map[usize::from(id.0)]),
                    TableId::Recorded(id) => TableId::Recorded(id),
                };
                if !shard.placed {
                    shift_table_dir(&mut table, base);
                }
                let tidx = tables.len();
                place_year_pages(&mut table, first, |column, year, raw| {
                    pending_pages.push((tidx, column, year, raw));
                    Ok(None)
                })?;
                tables.push(table);
            }
        }
        if !pending_pages.is_empty() {
            let mut coords = Vec::with_capacity(pending_pages.len());
            let mut raws = Vec::with_capacity(pending_pages.len());
            for (tidx, col_idx, year_idx, raw) in pending_pages {
                coords.push((tidx, col_idx, year_idx));
                raws.push(Some(raw));
            }
            let compressed = if self.parallel_compression && self.codec != Codec::Packed && raws.len() >= 8 {
                compress_batch(self.codec, raws)?
            } else {
                raws.into_iter()
                    .map(|raw| {
                        raw.map(|raw| {
                            let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                            let (used, stored) = self.codec.compress(raw);
                            let checksum = check(&stored);
                            Ok((raw_length, used, stored, checksum))
                        })
                        .transpose()
                    })
                    .collect::<io::Result<Vec<_>>>()?
            };
            for ((tidx, col_idx, year_idx), ready) in coords.into_iter().zip(compressed) {
                let (raw_length, used, stored, checksum) = ready.expect("encoded year page");
                let offset = self.sink.len();
                self.sink.append(&stored)?;
                tables[tidx].columns[col_idx].years[year_idx] = Some(Extent {
                    offset,
                    stored: stored.len() as u32,
                    raw: raw_length,
                    codec: used,
                    check: checksum,
                });
            }
        }
        let dir = RunDir {
            run: src_dir.run,
            start: src_dir.start.clone(),
            through: src_dir.through,
            finished: true,
            lexicon,
            tables,
        };
        let directory = put(&mut self.sink, self.codec, dir.encode())?;
        let finished = RunRef { run: dir.run, first: dir.start.first, through: dir.through, directory: Some(directory), page: None };
        self.finished.push(finished);
        self.finished_dirty = true;
        Ok(())
    }

    pub fn finish_rebuilt(&mut self) -> io::Result<Revision> {
        let mut open = Vec::with_capacity(self.runs.len());
        for at in 0..self.runs.len() {
            open.push(self.settle_run(at, false, &[])?);
        }
        self.publish(open)
    }

    pub fn find_carry_tables(&self, run: RunId, names: &[&str]) -> Vec<u32> {
        let Some(at) = self.runs.iter().position(|held| held.run() == run) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (idx, table) in self.runs[at].dir.tables.iter().enumerate() {
            if let TableId::Carry(id) = table.spec.table
                && self.forms.get(usize::from(id.0)).is_some_and(|decl| names.contains(&decl.name.as_str()))
            {
                found.push(idx as u32);
            }
        }
        found
    }

    pub fn finish_run(&mut self, run: RunId) -> io::Result<Revision> {
        self.finish_run_dropping(run, &[])
    }

    pub fn finish_run_dropping(&mut self, run: RunId, drop_tables: &[u32]) -> io::Result<Revision> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fw_finish"), engine_allocation::labels::Kind::Seal);
        self.close_run_dropping(run, drop_tables)?;
        let mut open = Vec::with_capacity(self.runs.len());
        for at in 0..self.runs.len() {
            open.push(self.settle_run(at, false, &[])?);
        }
        self.publish(open)
    }

    pub fn close_run(&mut self, run: RunId) -> io::Result<()> {
        self.close_run_dropping(run, &[])
    }

    pub fn close_run_dropping(&mut self, run: RunId, drop_tables: &[u32]) -> io::Result<()> {
        let at = self.at(run)?;
        let floor = self.settled()?.from(true).max(self.facts_floor());
        let droppable: Vec<u32> = if drop_tables.is_empty() {
            Vec::new()
        } else {
            drop_tables
                .iter()
                .copied()
                .filter(|&idx| {
                    self.runs[at]
                        .dir
                        .tables
                        .get(idx as usize)
                        .is_some_and(|table| table_droppable_above(table, floor))
                })
                .collect()
        };
        let finished = self.settle_run(at, true, &droppable)?;
        self.runs.remove(at);
        self.finished.push(finished);
        self.finished_dirty = true;
        Ok(())
    }

    fn publish(&mut self, open: Vec<RunRef>) -> io::Result<Revision> {
        if self.finished_dirty {
            self.finished_list = Some(put(&mut self.sink, self.codec, encode_run_list(&self.finished))?);
            self.finished_dirty = false;
        }
        let root = Root {
            revision: self.revision + 1,
            facts: self.facts.clone(),
            forms: self.forms.clone(),
            finished: self.finished_list,
            open,
            named: self.named.clone(),
        }
        .encode();
        self.sink.sync()?;
        let offset = self.sink.len();
        let digest = root_digest(&root);
        let foot = footer(offset, root.len() as u64, &digest);
        let mut tail = Vec::with_capacity(root.len() + foot.len());
        tail.extend_from_slice(&root);
        tail.extend_from_slice(&foot);
        self.sink.append(&tail)?;
        self.sink.sync()?;
        self.revision += 1;
        Ok(Revision { number: self.revision, length: self.sink.len(), root: digest })
    }
}

fn column_droppable_above(column: &ColumnDir, floor: u64) -> bool {
    !column.years.iter().flatten().any(|extent| extent.offset < floor)
        && !column.recent.iter().any(|entry| entry.parts.iter().any(|part| part.extent.offset < floor))
}

fn table_droppable_above(table: &TableDir, floor: u64) -> bool {
    if table.key_blocks.iter().any(|entry| entry.extent.offset < floor)
        || table.log_blocks.iter().any(|entry| entry.extent.offset < floor)
        || table.amendments.iter().any(|entry| entry.extent.offset < floor)
    {
        return false;
    }
    table.columns.iter().all(|column| column_droppable_above(column, floor))
}

struct CompressJob {
    generation: u64,
    codec: Codec,
    raws: Vec<std::cell::UnsafeCell<Option<Vec<u8>>>>,
    out: Vec<std::cell::UnsafeCell<Option<(u32, Codec, Vec<u8>, u64)>>>,
    next: std::sync::atomic::AtomicUsize,
    error: std::sync::Mutex<Option<io::Error>>,
}

// SAFETY: Every index in `raws` and `out` is claimed exclusively by at most one worker via atomic `next.fetch_add`.
unsafe impl Sync for CompressJob {}

struct CompressState {
    job: Option<std::sync::Arc<CompressJob>>,
    remaining: usize,
}

struct CompressPool {
    workers: std::sync::atomic::AtomicUsize,
    generation: std::sync::atomic::AtomicU64,
    state: std::sync::Mutex<CompressState>,
    work_ready: std::sync::Condvar,
    done: std::sync::Condvar,
    serial: std::sync::Mutex<()>,
}

fn compress_pool() -> &'static CompressPool {
    static POOL: std::sync::OnceLock<std::sync::Arc<CompressPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let wanted = std::thread::available_parallelism().map_or(1, usize::from).min(6).saturating_sub(1);
        let pool = std::sync::Arc::new(CompressPool {
            workers: std::sync::atomic::AtomicUsize::new(0),
            generation: std::sync::atomic::AtomicU64::new(0),
            state: std::sync::Mutex::new(CompressState { job: None, remaining: 0 }),
            work_ready: std::sync::Condvar::new(),
            done: std::sync::Condvar::new(),
            serial: std::sync::Mutex::new(()),
        });
        let mut started = 0usize;
        for index in 0..wanted {
            let worker_pool = std::sync::Arc::clone(&pool);
            if std::thread::Builder::new()
                .name(format!("recording compress {index}"))
                .spawn(move || {
                    let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("compress_pool"), engine_allocation::labels::Kind::Seal);
                    let pool = worker_pool;
                    let mut last = 0u64;
                    let mut idle_released = true;
                    loop {
                        let job = {
                            let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            loop {
                                if let Some(job) = guard.job.as_ref()
                                    && job.generation != last
                                {
                                    break std::sync::Arc::clone(job);
                                }
                                if idle_released {
                                    guard = pool.work_ready.wait(guard).unwrap_or_else(std::sync::PoisonError::into_inner);
                                } else {
                                    let (next, waited) = pool
                                        .work_ready
                                        .wait_timeout(guard, std::time::Duration::from_secs(1))
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    guard = next;
                                    if waited.timed_out() && guard.job.as_ref().is_none_or(|job| job.generation == last) {
                                        drop(guard);
                                        crate::codec::release_encoder();
                                        engine_allocation::collect();
                                        idle_released = true;
                                        guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                    }
                                }
                            }
                        };
                        idle_released = false;
                        last = job.generation;
                        run_compress_job(&job);
                        drop(job);
                        if last.is_multiple_of(4) {
                            engine_allocation::collect_now();
                        }
                        let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.remaining -= 1;
                        if guard.remaining == 0 {
                            pool.done.notify_all();
                        }
                    }
                })
                .is_ok()
            {
                started += 1;
            }
        }
        pool.workers.store(started, std::sync::atomic::Ordering::Release);
        pool
    })
}

fn run_compress_job(job: &CompressJob) {
    use std::sync::atomic::Ordering;
    let len = job.raws.len();
    loop {
        let index = job.next.fetch_add(1, Ordering::Relaxed);
        if index >= len {
            return;
        }
        // SAFETY: each `index` is claimed by at most one thread via atomic `fetch_add`.
        let raw = unsafe { &mut *job.raws[index].get() }.take();
        let Some(raw) = raw else { continue };
        let Ok(raw_length) = u32::try_from(raw.len()) else {
            let mut err = job.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if err.is_none() {
                *err = Some(io::Error::other("a recording section of 4 GiB or more"));
            }
            continue;
        };
        let (used, stored) = job.codec.compress(raw);
        let checksum = check(&stored);
        // SAFETY: each `index` is claimed by at most one thread via atomic `fetch_add`.
        unsafe {
            *job.out[index].get() = Some((raw_length, used, stored, checksum));
        }
    }
}

fn compress_batch(codec: Codec, raws: Vec<Option<Vec<u8>>>) -> io::Result<Vec<Option<(u32, Codec, Vec<u8>, u64)>>> {
    let pool = compress_pool();
    let workers = pool.workers.load(std::sync::atomic::Ordering::Acquire);
    if workers == 0 {
        return raws
            .into_iter()
            .map(|raw| {
                raw.map(|raw| {
                    let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                    let (used, stored) = codec.compress(raw);
                    let checksum = check(&stored);
                    Ok((raw_length, used, stored, checksum))
                })
                .transpose()
            })
            .collect();
    }
    let _serial = pool.serial.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let len = raws.len();
    let generation = pool.generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let job = std::sync::Arc::new(CompressJob {
        generation,
        codec,
        raws: raws.into_iter().map(std::cell::UnsafeCell::new).collect(),
        out: (0..len).map(|_| std::cell::UnsafeCell::new(None)).collect(),
        next: std::sync::atomic::AtomicUsize::new(0),
        error: std::sync::Mutex::new(None),
    });
    {
        let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.job = Some(std::sync::Arc::clone(&job));
        guard.remaining = workers + 1;
        pool.work_ready.notify_all();
    }
    run_compress_job(&job);
    {
        let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remaining -= 1;
        while guard.remaining != 0 {
            guard = pool.done.wait(guard).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        guard.job = None;
    }
    let mut job = std::sync::Arc::try_unwrap(job).ok().expect("all compression workers finished");
    if let Some(error) = job.error.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
        return Err(error);
    }
    Ok(job.out.into_iter().map(std::cell::UnsafeCell::into_inner).collect())
}
