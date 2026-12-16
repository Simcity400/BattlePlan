use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, PoisonError, RwLock};

use widget_data::model::{Cell, CodecError, Reader, RowKey, Writer};

use crate::handover::{self, Kept};
use crate::state::FastHash;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NameKey {
    Code(u8),
    Hour(i32),
    Id(u64),
    Spelling(Arc<str>),
    Recorded(Arc<str>),
    List(Vec<NameKey>),
    Bytes(Arc<[u8]>),
}

const CODE: u8 = 0;
const HOUR: u8 = 1;
const ID: u8 = 2;
const SPELLING: u8 = 3;
const RECORDED: u8 = 4;
const LIST: u8 = 5;
const BYTES: u8 = 6;

impl NameKey {
    pub fn put(&self, w: &mut Writer) {
        match self {
            NameKey::Code(code) => {
                w.u8(CODE);
                w.u8(*code);
            }
            NameKey::Hour(hour) => {
                w.u8(HOUR);
                w.i64(i64::from(*hour));
            }
            NameKey::Id(id) => {
                w.u8(ID);
                w.u64(*id);
            }
            NameKey::Spelling(text) => {
                w.u8(SPELLING);
                w.str(text);
            }
            NameKey::Recorded(text) => {
                w.u8(RECORDED);
                w.str(text);
            }
            NameKey::List(keys) => {
                w.u8(LIST);
                w.list(keys, |w, key| key.put(w));
            }
            NameKey::Bytes(bytes) => {
                w.u8(BYTES);
                w.list(bytes, |w, byte| w.u8(*byte));
            }
        }
    }

    pub fn take(r: &mut Reader<'_>) -> Result<NameKey, CodecError> {
        Ok(match r.u8()? {
            CODE => NameKey::Code(r.u8()?),
            HOUR => NameKey::Hour(i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?),
            ID => NameKey::Id(r.u64()?),
            SPELLING => NameKey::Spelling(r.str()?),
            RECORDED => NameKey::Recorded(r.str()?),
            LIST => NameKey::List(r.list(NameKey::take)?),
            BYTES => NameKey::Bytes(r.list(|r| r.u8())?.into()),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        self.put(&mut w);
        w.bytes
    }

    pub fn of(bytes: &[u8]) -> Result<NameKey, CodecError> {
        let mut r = Reader::new(bytes);
        let key = NameKey::take(&mut r)?;
        if r.is_done() { Ok(key) } else { Err(CodecError::BadNumber) }
    }

    pub fn code(&self) -> Option<u8> {
        match self {
            NameKey::Code(code) => Some(*code),
            _ => None,
        }
    }

    pub fn hour(&self) -> Option<i32> {
        match self {
            NameKey::Hour(hour) => Some(*hour),
            _ => None,
        }
    }

    pub fn id(&self) -> Option<u64> {
        match self {
            NameKey::Id(id) => Some(*id),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            NameKey::Spelling(text) | NameKey::Recorded(text) => Some(text),
            _ => None,
        }
    }

    pub fn bytes_of(&self) -> Option<&[u8]> {
        match self {
            NameKey::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn list(&self) -> &[NameKey] {
        match self {
            NameKey::List(keys) => keys,
            other => std::slice::from_ref(other),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spelled<'k> {
    Spelling(&'k str),
    Unspelled(u64),
    Unread(&'k str),
}

const UNSPELLED: u8 = 0;
const UNREAD: u8 = 1;

impl<'k> Spelled<'k> {
    pub fn of(found: &'k Result<Option<&'k str>, String>, token: u32) -> Spelled<'k> {
        match found {
            Ok(Some(spelling)) => Spelled::Spelling(spelling),
            Ok(None) => Spelled::Unspelled(u64::from(token)),
            Err(why) => Spelled::Unread(why),
        }
    }

    pub fn key(&self) -> NameKey {
        match self {
            Spelled::Spelling(spelling) => NameKey::Spelling(Arc::from(*spelling)),
            Spelled::Unspelled(token) => NameKey::List(vec![NameKey::Code(UNSPELLED), NameKey::Id(*token)]),
            Spelled::Unread(why) => NameKey::List(vec![NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(*why))]),
        }
    }
}

impl NameKey {
    pub fn spelled(&self) -> Option<Spelled<'_>> {
        match self {
            NameKey::Spelling(spelling) => Some(Spelled::Spelling(spelling)),
            NameKey::List(keys) => match keys.as_slice() {
                [NameKey::Code(UNSPELLED), NameKey::Id(token)] => Some(Spelled::Unspelled(*token)),
                [NameKey::Code(UNREAD), NameKey::Recorded(why)] => Some(Spelled::Unread(why)),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    Cells(Vec<widget_data::model::Cell>),
    Country,
    CountryAt { part: String, hour: i32, cells: Vec<widget_data::model::Cell> },
}

#[derive(Debug, PartialEq, Eq)]
pub struct SharedKey {
    bytes: Arc<[u8]>,
}

impl SharedKey {
    pub fn new(key: NameKey) -> Arc<Self> {
        Arc::new(Self { bytes: Arc::from(key.bytes()) })
    }

    pub fn from_bytes(bytes: Box<[u8]>) -> Arc<Self> {
        Arc::new(Self { bytes: Arc::from(bytes) })
    }

    pub fn key(&self) -> NameKey {
        NameKey::of(&self.bytes).expect("encoded SharedKey is valid")
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

const HOT_BIT: u32 = 1 << 31;
const OFF_MASK: u32 = !HOT_BIT;
const COLD_VAL_OFF_BITS: u32 = 15;
const COLD_VAL_OFF_MASK: u32 = (1 << COLD_VAL_OFF_BITS) - 1;
const COLD_VAL_BLOCK_LIMIT: usize = 16_384;
const MAX_COLD_VAL_BLOCKS: usize = 65_535;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PackedKeyed {
    row_off: u32,
    row_len: u32,
    val_id: u32,
}

#[derive(Default)]
pub struct Keyed {
    keys: Kept<u128, PackedKeyed>,
    row_heap: Vec<u8>,
    cold_row_heap: Option<(u32, Box<[u8]>)>,
    row_dead: usize,
    val_heap: Vec<u8>,
    cold_val_blocks: Vec<(u32, Box<[u8]>)>,
    cold_val_cache: Option<(u32, Vec<u8>)>,
    val_spans: Vec<(u32, u32)>,
    val_idx: HashMap<u64, u32, FastHash>,
    val_overflow: Vec<(u64, u32)>,
    changed: BTreeSet<RowKey>,
}

fn val_hash(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for chunk in bytes.chunks_exact(8) {
        let v = u64::from_ne_bytes(chunk.try_into().expect("eight bytes"));
        h = (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    for &b in bytes.chunks_exact(8).remainder() {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h
}

fn val_bytes_hot_at<'a>(heap: &'a [u8], spans: &[(u32, u32)], id: u32) -> &'a [u8] {
    let (off, len) = spans[id as usize];
    debug_assert!((off & HOT_BIT) != 0);
    let start = (off & OFF_MASK) as usize;
    &heap[start..start + len as usize]
}

fn val_bytes_cached<'a>(
    val_heap: &'a [u8],
    cold_blocks: &[(u32, Box<[u8]>)],
    spans: &[(u32, u32)],
    cache: &'a mut Option<(u32, Vec<u8>)>,
    id: u32,
) -> &'a [u8] {
    let (off, len) = spans[id as usize];
    let len = len as usize;
    if (off & HOT_BIT) != 0 {
        let start = (off & OFF_MASK) as usize;
        return &val_heap[start..start + len];
    }
    let block_idx = off >> COLD_VAL_OFF_BITS;
    let local_off = (off & COLD_VAL_OFF_MASK) as usize;
    if cache.as_ref().is_none_or(|(b, _)| *b != block_idx) {
        let (raw_len, comp) = &cold_blocks[block_idx as usize];
        *cache = Some((block_idx, crate::compact::zstd_decompress_block(comp, *raw_len as usize)));
    }
    let raw = &cache.as_ref().expect("cached cold val block").1;
    &raw[local_off..local_off + len]
}

fn flush_cold_val_block(
    raw: &mut Vec<u8>,
    pending: &mut Vec<(usize, u32, u32)>,
    cold_blocks: &mut Vec<(u32, Box<[u8]>)>,
    new_hot: &mut Vec<u8>,
    val_spans: &mut [(u32, u32)],
) {
    if raw.is_empty() {
        return;
    }
    if cold_blocks.len() < MAX_COLD_VAL_BLOCKS
        && let Some(compressed) = crate::compact::zstd_compress_block(raw)
        && compressed.len() < raw.len()
    {
        let block_idx = cold_blocks.len() as u32;
        cold_blocks.push((raw.len() as u32, compressed.into_boxed_slice()));
        for &(span_idx, local_off, len) in pending.iter() {
            val_spans[span_idx] = ((block_idx << COLD_VAL_OFF_BITS) | local_off, len);
        }
    } else {
        for &(span_idx, local_off, len) in pending.iter() {
            let start = local_off as usize;
            let hot_off = u32::try_from(new_hot.len()).expect("hot val heap fits u32");
            assert!(hot_off < HOT_BIT, "hot val heap fits 31-bit offset");
            new_hot.extend_from_slice(&raw[start..start + len as usize]);
            val_spans[span_idx] = (HOT_BIT | hot_off, len);
        }
    }
    raw.clear();
    pending.clear();
}

fn intern_val_into(
    val_heap: &mut Vec<u8>,
    val_spans: &mut Vec<(u32, u32)>,
    val_idx: &mut HashMap<u64, u32, FastHash>,
    val_overflow: &mut Vec<(u64, u32)>,
    bytes: &[u8],
) -> u32 {
    let h = val_hash(bytes);
    if let Some(&first) = val_idx.get(&h) {
        if val_bytes_hot_at(val_heap, val_spans, first) == bytes {
            return first;
        }
        for &(oh, oid) in val_overflow.iter() {
            if oh == h && val_bytes_hot_at(val_heap, val_spans, oid) == bytes {
                return oid;
            }
        }
        let id = u32::try_from(val_spans.len()).expect("keyed value pool fits u32");
        let off = u32::try_from(val_heap.len()).expect("keyed value heap fits u32");
        assert!(off < HOT_BIT, "keyed value heap fits 31-bit offset");
        let len = u32::try_from(bytes.len()).expect("keyed value fits u32");
        val_heap.extend_from_slice(bytes);
        val_spans.push((HOT_BIT | off, len));
        val_overflow.push((h, id));
        return id;
    }
    let id = u32::try_from(val_spans.len()).expect("keyed value pool fits u32");
    let off = u32::try_from(val_heap.len()).expect("keyed value heap fits u32");
    assert!(off < HOT_BIT, "keyed value heap fits 31-bit offset");
    let len = u32::try_from(bytes.len()).expect("keyed value fits u32");
    val_heap.extend_from_slice(bytes);
    val_spans.push((HOT_BIT | off, len));
    val_idx.insert(h, id);
    id
}

fn row_hash_str(row: &str) -> u128 {
    let hash = blake3::hash(row.as_bytes());
    u128::from_le_bytes(hash.as_bytes()[..16].try_into().expect("sixteen bytes"))
}

fn row_hash(row: &RowKey) -> u128 {
    row_hash_str(row.as_str())
}

fn row_str_from<'a>(hot: &'a [u8], cold: Option<&'a [u8]>, entry: PackedKeyed) -> &'a str {
    let len = entry.row_len as usize;
    if (entry.row_off & HOT_BIT) != 0 {
        let start = (entry.row_off & OFF_MASK) as usize;
        std::str::from_utf8(&hot[start..start + len]).expect("keyed hot row is utf-8")
    } else {
        let start = entry.row_off as usize;
        let cold = cold.expect("cold row heap present");
        std::str::from_utf8(&cold[start..start + len]).expect("keyed cold row is utf-8")
    }
}

impl Keyed {
    fn intern_val(&mut self, bytes: &[u8]) -> u32 {
        intern_val_into(&mut self.val_heap, &mut self.val_spans, &mut self.val_idx, &mut self.val_overflow, bytes)
    }

    fn alloc_row_str(&mut self, row: &str) -> (u32, u32) {
        let bytes = row.as_bytes();
        let off = u32::try_from(self.row_heap.len()).expect("keyed row heap fits u32");
        assert!(off < HOT_BIT, "keyed row heap fits 31-bit offset");
        let len = u32::try_from(bytes.len()).expect("keyed row fits u32");
        self.row_heap.extend_from_slice(bytes);
        (HOT_BIT | off, len)
    }

    fn decompress_cold(&self) -> Option<Vec<u8>> {
        self.cold_row_heap
            .as_ref()
            .map(|(raw_len, bytes)| crate::compact::zstd_decompress_block(bytes, *raw_len as usize))
    }

    pub fn set(&mut self, row: &RowKey, key: NameKey) {
        let encoded = key.bytes();
        self.set_encoded(row, encoded);
    }

    pub fn set_encoded(&mut self, row: &RowKey, encoded: Vec<u8>) {
        self.set_bytes(row, &encoded);
    }

    pub fn set_shared(&mut self, row: &RowKey, key: &Arc<SharedKey>) {
        self.set_bytes(row, &key.bytes);
    }

    fn val_eq(&mut self, id: u32, bytes: &[u8]) -> bool {
        let (off, len) = self.val_spans[id as usize];
        if len as usize != bytes.len() {
            return false;
        }
        if (off & HOT_BIT) != 0 {
            let start = (off & OFF_MASK) as usize;
            return &self.val_heap[start..start + len as usize] == bytes;
        }
        let block_idx = off >> COLD_VAL_OFF_BITS;
        let local_off = (off & COLD_VAL_OFF_MASK) as usize;
        if self.cold_val_cache.as_ref().is_none_or(|(b, _)| *b != block_idx) {
            let (raw_len, comp) = &self.cold_val_blocks[block_idx as usize];
            self.cold_val_cache = Some((block_idx, crate::compact::zstd_decompress_block(comp, *raw_len as usize)));
        }
        let raw = &self.cold_val_cache.as_ref().expect("cached cold val block").1;
        &raw[local_off..local_off + len as usize] == bytes
    }

    fn set_bytes(&mut self, row: &RowKey, bytes: &[u8]) {
        let hash = row_hash(row);
        let rs = row.as_str();
        if let Some(&existing) = self.keys.get(&hash) {
            let matched = if (existing.row_off & HOT_BIT) != 0 {
                row_str_from(&self.row_heap, None, existing) == rs
            } else {
                existing.row_len as usize == rs.len()
            };
            if matched {
                if self.val_eq(existing.val_id, bytes) {
                    return;
                }
                let val_id = self.intern_val(bytes);
                let (row_off, row_len) = if (existing.row_off & HOT_BIT) != 0 {
                    (existing.row_off, existing.row_len)
                } else {
                    self.row_dead += existing.row_len as usize;
                    self.alloc_row_str(rs)
                };
                self.keys.insert(hash, PackedKeyed { row_off, row_len, val_id });
                self.changed.insert(row.clone());
                return;
            }
        }
        let (row_off, row_len) = self.alloc_row_str(rs);
        let val_id = self.intern_val(bytes);
        self.keys.insert(hash, PackedKeyed { row_off, row_len, val_id });
        self.changed.insert(row.clone());
    }

    pub fn get(&self, row: &RowKey) -> Option<NameKey> {
        self.get_str(row.as_str())
    }

    pub fn get_str(&self, row: &str) -> Option<NameKey> {
        self.get_bytes_str(row).map(|bytes| NameKey::of(&bytes).expect("encoded Keyed is valid"))
    }

    pub fn matches(&self, row: &RowKey, key: &NameKey) -> bool {
        self.get_bytes_str(row.as_str()).is_some_and(|was| was.as_ref() == key.bytes().as_slice())
    }

    pub fn get_bytes(&self, row: &RowKey) -> Option<Cow<'_, [u8]>> {
        self.get_bytes_str(row.as_str())
    }

    pub fn get_bytes_str(&self, row: &str) -> Option<Cow<'_, [u8]>> {
        let entry = *self.keys.get(&row_hash_str(row))?;
        let matched = if (entry.row_off & HOT_BIT) != 0 {
            row_str_from(&self.row_heap, None, entry) == row
        } else {
            entry.row_len as usize == row.len()
        };
        if !matched {
            return None;
        }
        let (off, len) = self.val_spans[entry.val_id as usize];
        let len = len as usize;
        if (off & HOT_BIT) != 0 {
            let start = (off & OFF_MASK) as usize;
            Some(Cow::Borrowed(&self.val_heap[start..start + len]))
        } else {
            let block_idx = off >> COLD_VAL_OFF_BITS;
            let local_off = (off & COLD_VAL_OFF_MASK) as usize;
            let (raw_len, comp) = &self.cold_val_blocks[block_idx as usize];
            let raw = crate::compact::zstd_decompress_block(comp, *raw_len as usize);
            Some(Cow::Owned(raw[local_off..local_off + len].to_vec()))
        }
    }

    pub fn take_changed(&mut self) -> Vec<RowKey> {
        std::mem::take(&mut self.changed).into_iter().collect()
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.changed.clear();
        self.cold_val_cache = None;
        if !self.keys.is_tracking() {
            self.row_heap.clear();
            self.cold_row_heap = None;
            self.row_dead = 0;
            self.val_heap.clear();
            self.cold_val_blocks.clear();
            self.val_spans.clear();
            self.val_idx.clear();
            self.val_overflow.clear();
        } else {
            self.row_dead = self.row_heap.len() + self.cold_row_heap.as_ref().map_or(0, |(n, _)| *n as usize);
        }
    }

    pub fn forget(&mut self, row: &RowKey) {
        let hash = row_hash(row);
        if let Some(&entry) = self.keys.get(&hash) {
            let matched = if (entry.row_off & HOT_BIT) != 0 {
                row_str_from(&self.row_heap, None, entry) == row.as_str()
            } else {
                entry.row_len as usize == row.as_str().len()
            };
            if matched {
                self.keys.remove(&hash);
                self.row_dead += entry.row_len as usize;
            }
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        let cold = self.decompress_cold();
        let hot = &self.row_heap;
        let mut dead = 0usize;
        self.keys.retain(|_, entry| {
            let kept = keep(row_str_from(hot, cold.as_deref(), *entry));
            if !kept {
                dead += entry.row_len as usize;
            }
            kept
        });
        self.row_dead += dead;
    }

    fn repack_row_heaps(&mut self, try_freeze: bool) {
        if self.keys.has_pending_told() {
            return;
        }
        let cold = self.decompress_cold();
        let old_hot = std::mem::take(&mut self.row_heap);
        let est = old_hot
            .len()
            .saturating_add(cold.as_ref().map_or(0, Vec::len))
            .saturating_sub(self.row_dead);
        let mut merged = Vec::with_capacity(est);
        self.keys.rewrite_values_in_place(|entry| {
            let s = row_str_from(&old_hot, cold.as_deref(), *entry).as_bytes();
            let off = u32::try_from(merged.len()).expect("compacted row heap fits u32");
            assert!(off < HOT_BIT, "compacted row heap fits 31-bit offset");
            entry.row_off = off;
            merged.extend_from_slice(s);
        });
        self.row_dead = 0;
        if try_freeze
            && merged.len() >= 2_048
            && let Some(compressed) = crate::compact::zstd_compress_block(&merged)
            && compressed.len().saturating_mul(10) < merged.len().saturating_mul(9)
        {
            self.cold_row_heap = Some((merged.len() as u32, compressed.into_boxed_slice()));
            self.row_heap = Vec::new();
            return;
        }
        self.keys.rewrite_values_in_place(|entry| {
            entry.row_off |= HOT_BIT;
        });
        self.cold_row_heap = None;
        merged.shrink_to_fit();
        self.row_heap = merged;
    }

    pub fn compact_row_heap(&mut self) {
        if self.keys.has_pending_told() {
            return;
        }
        let total = self.row_heap.len() + self.cold_row_heap.as_ref().map_or(0, |(n, _)| *n as usize);
        if self.row_dead < 4096 || self.row_dead.saturating_mul(2) < total {
            return;
        }
        let keep_frozen = self.cold_row_heap.is_some();
        self.repack_row_heaps(keep_frozen);
    }

    fn freeze_val_heap(&mut self) {
        self.cold_val_cache = None;
        if !self.val_idx.is_empty() || self.val_idx.capacity() > 0 {
            self.val_idx = HashMap::with_hasher(FastHash);
        }
        if !self.val_overflow.is_empty() || self.val_overflow.capacity() > 0 {
            self.val_overflow = Vec::new();
        }
        if !self.keys.has_pending_told() && self.val_spans.len() > self.keys.len().saturating_mul(2).saturating_add(1_024) {
            let mut remap = vec![u32::MAX; self.val_spans.len()];
            let mut live_ids = Vec::new();
            for (_, entry) in self.keys.iter() {
                let old_id = entry.val_id as usize;
                if remap[old_id] == u32::MAX {
                    let new_id = live_ids.len() as u32;
                    remap[old_id] = new_id;
                    live_ids.push(entry.val_id);
                }
            }
            let old_hot = std::mem::take(&mut self.val_heap);
            let old_cold = std::mem::take(&mut self.cold_val_blocks);
            let old_spans = std::mem::take(&mut self.val_spans);
            let mut new_spans = vec![(0u32, 0u32); live_ids.len()];
            let mut new_cold = Vec::new();
            let mut new_hot = Vec::new();
            let mut raw = Vec::new();
            let mut pending: Vec<(usize, u32, u32)> = Vec::new();
            let mut read_cache: Option<(u32, Vec<u8>)> = None;
            for (new_idx, old_id) in live_ids.into_iter().enumerate() {
                let bytes = val_bytes_cached(&old_hot, &old_cold, &old_spans, &mut read_cache, old_id);
                let len = bytes.len() as u32;
                if bytes.len() > COLD_VAL_BLOCK_LIMIT || new_cold.len() >= MAX_COLD_VAL_BLOCKS {
                    let hot_off = u32::try_from(new_hot.len()).expect("hot val heap fits u32");
                    assert!(hot_off < HOT_BIT, "hot val heap fits 31-bit offset");
                    new_hot.extend_from_slice(bytes);
                    new_spans[new_idx] = (HOT_BIT | hot_off, len);
                } else {
                    if !raw.is_empty() && raw.len() + bytes.len() > COLD_VAL_BLOCK_LIMIT {
                        flush_cold_val_block(&mut raw, &mut pending, &mut new_cold, &mut new_hot, &mut new_spans);
                    }
                    let local_off = raw.len() as u32;
                    raw.extend_from_slice(bytes);
                    pending.push((new_idx, local_off, len));
                }
            }
            flush_cold_val_block(&mut raw, &mut pending, &mut new_cold, &mut new_hot, &mut new_spans);
            self.keys.rewrite_values_in_place(|entry| {
                entry.val_id = remap[entry.val_id as usize];
            });
            new_hot.shrink_to_fit();
            new_cold.shrink_to_fit();
            new_spans.shrink_to_fit();
            self.val_heap = new_hot;
            self.cold_val_blocks = new_cold;
            self.val_spans = new_spans;
            return;
        }
        if self.val_heap.len() < 2_048 {
            return;
        }
        let old_hot = std::mem::take(&mut self.val_heap);
        let mut new_hot = Vec::new();
        let mut raw = Vec::new();
        let mut pending: Vec<(usize, u32, u32)> = Vec::new();
        for span_idx in 0..self.val_spans.len() {
            let (off, len) = self.val_spans[span_idx];
            if (off & HOT_BIT) == 0 {
                continue;
            }
            let start = (off & OFF_MASK) as usize;
            let bytes = &old_hot[start..start + len as usize];
            if bytes.len() > COLD_VAL_BLOCK_LIMIT || self.cold_val_blocks.len() >= MAX_COLD_VAL_BLOCKS {
                let hot_off = u32::try_from(new_hot.len()).expect("hot val heap fits u32");
                assert!(hot_off < HOT_BIT, "hot val heap fits 31-bit offset");
                new_hot.extend_from_slice(bytes);
                self.val_spans[span_idx] = (HOT_BIT | hot_off, len);
            } else {
                if !raw.is_empty() && raw.len() + bytes.len() > COLD_VAL_BLOCK_LIMIT {
                    flush_cold_val_block(&mut raw, &mut pending, &mut self.cold_val_blocks, &mut new_hot, &mut self.val_spans);
                }
                let local_off = raw.len() as u32;
                raw.extend_from_slice(bytes);
                pending.push((span_idx, local_off, len));
            }
        }
        flush_cold_val_block(&mut raw, &mut pending, &mut self.cold_val_blocks, &mut new_hot, &mut self.val_spans);
        new_hot.shrink_to_fit();
        self.val_heap = new_hot;
    }

    pub fn shrink_excess(&mut self) {
        if !self.keys.has_pending_told()
            && (!self.row_heap.is_empty() && (self.row_heap.len() >= 2_048 || self.cold_row_heap.is_some()) || self.row_dead >= 4096)
        {
            self.repack_row_heaps(true);
        } else {
            self.compact_row_heap();
        }
        self.freeze_val_heap();
        if self.row_heap.capacity() > self.row_heap.len().saturating_add(4096) {
            self.row_heap.shrink_to_fit();
        }
        if self.val_heap.capacity() > self.val_heap.len().saturating_add(4096) {
            self.val_heap.shrink_to_fit();
        }
        if self.val_spans.capacity() > self.val_spans.len().saturating_add(256) {
            self.val_spans.shrink_to_fit();
        }
        if self.cold_val_blocks.capacity() > self.cold_val_blocks.len().saturating_add(16) {
            self.cold_val_blocks.shrink_to_fit();
        }
    }

    pub fn settle(&mut self) {
        self.keys.settle();
    }

    pub fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let cold = self.decompress_cold();
        let heap = &self.row_heap;
        let vheap = &self.val_heap;
        let cold_vals = &self.cold_val_blocks;
        let vspans = &self.val_spans;
        let mut val_cache: Option<(u32, Vec<u8>)> = None;
        self.keys.export(handover::KEYS, out, |entry, w| {
            w.str(row_str_from(heap, cold.as_deref(), *entry));
            w.bytes.extend_from_slice(val_bytes_cached(vheap, cold_vals, vspans, &mut val_cache, entry.val_id));
        })
    }

    pub fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if handover::of(records, handover::KEYS).next().is_none() {
            return Ok(());
        }
        self.cold_row_heap = None;
        self.row_heap.clear();
        self.cold_val_blocks.clear();
        self.cold_val_cache = None;
        self.val_heap.clear();
        self.val_spans.clear();
        self.val_idx.clear();
        self.val_overflow.clear();
        let row_heap = &mut self.row_heap;
        let val_heap = &mut self.val_heap;
        let val_spans = &mut self.val_spans;
        let val_idx = &mut self.val_idx;
        let val_overflow = &mut self.val_overflow;
        self.keys.import(handover::KEYS, records, |r| {
            let row = r.str()?;
            let bytes = NameKey::take(r)?.bytes();
            let off = u32::try_from(row_heap.len()).map_err(|_| CodecError::BadNumber)?;
            if off >= HOT_BIT {
                return Err(CodecError::BadNumber);
            }
            let row_len = u32::try_from(row.len()).map_err(|_| CodecError::BadNumber)?;
            row_heap.extend_from_slice(row.as_bytes());
            let val_id = intern_val_into(val_heap, val_spans, val_idx, val_overflow, &bytes);
            Ok(PackedKeyed { row_off: HOT_BIT | off, row_len, val_id })
        })?;
        self.row_dead = 0;
        self.shrink_excess();
        Ok(())
    }

    pub fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let cold = if self.cold_row_heap.is_some() && self.keys.any_dirty_val(|e| (e.row_off & HOT_BIT) == 0) {
            self.decompress_cold()
        } else {
            None
        };
        let heap = &self.row_heap;
        let vheap = &self.val_heap;
        let cold_vals = &self.cold_val_blocks;
        let vspans = &self.val_spans;
        let mut val_cache = self.cold_val_cache.take();
        let ok = self.keys.changed(handover::KEYS, out, |entry, w| {
            w.str(row_str_from(heap, cold.as_deref(), *entry));
            w.bytes.extend_from_slice(val_bytes_cached(vheap, cold_vals, vspans, &mut val_cache, entry.val_id));
        });
        self.cold_val_cache = val_cache;
        if ok && self.row_dead >= 4096 {
            self.compact_row_heap();
        }
        ok
    }

    pub fn export_by_key(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let cold = self.decompress_cold();
        let heap = &self.row_heap;
        let vheap = &self.val_heap;
        let cold_vals = &self.cold_val_blocks;
        let vspans = &self.val_spans;
        let mut val_cache: Option<(u32, Vec<u8>)> = None;
        self.keys.export_by_key(handover::KEYS, out, |entry, w| {
            w.str(row_str_from(heap, cold.as_deref(), *entry));
            w.bytes.extend_from_slice(val_bytes_cached(vheap, cold_vals, vspans, &mut val_cache, entry.val_id));
        })
    }

    pub fn export_by_key_where(&self, out: &mut dyn FnMut(u128, &[u8]), keep: impl Fn(&str) -> bool) -> bool {
        let cold = self.decompress_cold();
        let heap = &self.row_heap;
        let vheap = &self.val_heap;
        let cold_vals = &self.cold_val_blocks;
        let vspans = &self.val_spans;
        let mut val_cache: Option<(u32, Vec<u8>)> = None;
        self.keys.export_by_key_where(
            handover::KEYS,
            out,
            |entry, w| {
                w.str(row_str_from(heap, cold.as_deref(), *entry));
                w.bytes.extend_from_slice(val_bytes_cached(vheap, cold_vals, vspans, &mut val_cache, entry.val_id));
            },
            |_, entry| keep(row_str_from(heap, cold.as_deref(), *entry)),
        )
    }

    pub fn import_by_key(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.cold_row_heap = None;
        self.row_heap.clear();
        self.cold_val_blocks.clear();
        self.cold_val_cache = None;
        self.val_heap.clear();
        self.val_spans.clear();
        self.val_idx.clear();
        self.val_overflow.clear();
        let row_heap = &mut self.row_heap;
        let val_heap = &mut self.val_heap;
        let val_spans = &mut self.val_spans;
        let val_idx = &mut self.val_idx;
        let val_overflow = &mut self.val_overflow;
        self.keys.import_by_key(handover::KEYS, records, |r| {
            let row = r.str()?;
            let bytes = NameKey::take(r)?.bytes();
            let off = u32::try_from(row_heap.len()).map_err(|_| CodecError::BadNumber)?;
            if off >= HOT_BIT {
                return Err(CodecError::BadNumber);
            }
            let row_len = u32::try_from(row.len()).map_err(|_| CodecError::BadNumber)?;
            row_heap.extend_from_slice(row.as_bytes());
            let val_id = intern_val_into(val_heap, val_spans, val_idx, val_overflow, &bytes);
            Ok(PackedKeyed { row_off: HOT_BIT | off, row_len, val_id })
        })?;
        self.row_dead = 0;
        self.shrink_excess();
        Ok(())
    }

    pub fn changed_by_key(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let cold = if self.cold_row_heap.is_some() && self.keys.any_dirty_val(|e| (e.row_off & HOT_BIT) == 0) {
            self.decompress_cold()
        } else {
            None
        };
        let heap = &self.row_heap;
        let vheap = &self.val_heap;
        let cold_vals = &self.cold_val_blocks;
        let vspans = &self.val_spans;
        let mut val_cache = self.cold_val_cache.take();
        let ok = self.keys.changed_by_key(handover::KEYS, out, |entry, w| {
            w.str(row_str_from(heap, cold.as_deref(), *entry));
            w.bytes.extend_from_slice(val_bytes_cached(vheap, cold_vals, vspans, &mut val_cache, entry.val_id));
        });
        self.cold_val_cache = val_cache;
        if ok && self.row_dead >= 4096 {
            self.compact_row_heap();
        }
        ok
    }

    pub fn changed_by_key_where(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>), keep: impl Fn(&str) -> bool) -> bool {
        let cold = if self.cold_row_heap.is_some() && self.keys.has_dirty() {
            self.decompress_cold()
        } else {
            None
        };
        let heap = &self.row_heap;
        let vheap = &self.val_heap;
        let cold_vals = &self.cold_val_blocks;
        let vspans = &self.val_spans;
        let mut val_cache = self.cold_val_cache.take();
        let ok = self.keys.changed_by_key_where(
            handover::KEYS,
            out,
            |entry, w| {
                w.str(row_str_from(heap, cold.as_deref(), *entry));
                w.bytes.extend_from_slice(val_bytes_cached(vheap, cold_vals, vspans, &mut val_cache, entry.val_id));
            },
            |_, entry| keep(row_str_from(heap, cold.as_deref(), *entry)),
        );
        self.cold_val_cache = val_cache;
        if ok && self.row_dead >= 4096 {
            self.compact_row_heap();
        }
        ok
    }
}

const RESOLVED_HALF_CAP: usize = 4_096;
#[cfg(test)]
const MAX_RESOLVED_PER_DATASET: usize = RESOLVED_HALF_CAP * 2;

#[derive(Debug)]
struct TwoGen<K, V> {
    current: HashMap<K, V>,
    previous: HashMap<K, V>,
}

impl<K, V> Default for TwoGen<K, V> {
    fn default() -> Self {
        Self { current: HashMap::new(), previous: HashMap::new() }
    }
}

impl<K: Eq + std::hash::Hash, V> TwoGen<K, V> {
    fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Eq + std::hash::Hash + ?Sized,
    {
        self.current.get(key).or_else(|| self.previous.get(key))
    }

    fn insert(&mut self, key: K, value: V) {
        if self.current.len() >= RESOLVED_HALF_CAP {
            self.previous = std::mem::take(&mut self.current);
        }
        self.current.insert(key, value);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.current.len() + self.previous.len()
    }
}

#[derive(Debug, Default)]
struct DatasetResolved {
    held: RwLock<TwoGen<NameKey, Option<Arc<[Cell]>>>>,
    raw: RwLock<TwoGen<Box<[u8]>, Option<Arc<[Cell]>>>>,
}

#[derive(Debug, Default)]
pub struct Resolved {
    datasets: RwLock<HashMap<&'static str, Arc<DatasetResolved>>>,
}

#[derive(Clone, Debug)]
pub struct RawShard {
    shard: Arc<DatasetResolved>,
}

pub struct RawResolved<'a> {
    guard: std::sync::RwLockReadGuard<'a, TwoGen<Box<[u8]>, Option<Arc<[Cell]>>>>,
}

impl RawShard {
    pub fn read(&self) -> RawResolved<'_> {
        RawResolved { guard: self.shard.raw.read().unwrap_or_else(PoisonError::into_inner) }
    }

    pub fn insert_batch(&self, entries: impl IntoIterator<Item = (Box<[u8]>, Option<Arc<[Cell]>>)>) {
        let mut iter = entries.into_iter().peekable();
        if iter.peek().is_none() {
            return;
        }
        let mut raw = self.shard.raw.write().unwrap_or_else(PoisonError::into_inner);
        for (bytes, value) in iter {
            raw.insert(bytes, value);
        }
    }
}

impl RawResolved<'_> {
    pub fn get(&self, bytes: &[u8]) -> Option<Option<&Arc<[Cell]>>> {
        self.guard.get(bytes).map(Option::as_ref)
    }
}

impl Resolved {
    fn shard(&self, dataset: &'static str) -> Arc<DatasetResolved> {
        if let Some(found) = self.datasets.read().unwrap_or_else(PoisonError::into_inner).get(dataset) {
            return Arc::clone(found);
        }
        let mut datasets = self.datasets.write().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(datasets.entry(dataset).or_default())
    }

    pub fn get_cells(&self, dataset: &'static str, key: &NameKey) -> Option<Option<Arc<[Cell]>>> {
        let shard = {
            let datasets = self.datasets.read().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(datasets.get(dataset)?)
        };
        shard.held.read().unwrap_or_else(PoisonError::into_inner).get(key).cloned()
    }

    pub fn cells(&self, dataset: &'static str, key: &NameKey, resolve: impl FnOnce() -> Option<Vec<Cell>>) -> Option<Arc<[Cell]>> {
        let shard = self.shard(dataset);
        if let Some(held) = shard.held.read().unwrap_or_else(PoisonError::into_inner).get(key) {
            return held.clone();
        }
        let made: Option<Arc<[Cell]>> = resolve().map(Arc::from);
        let mut held = shard.held.write().unwrap_or_else(PoisonError::into_inner);
        held.insert(key.clone(), made.clone());
        made
    }

    pub fn raw_shard(&self, dataset: &'static str) -> RawShard {
        RawShard { shard: self.shard(dataset) }
    }

    pub fn insert_raw(&self, dataset: &'static str, bytes: &[u8], value: Option<Arc<[Cell]>>) {
        let shard = self.shard(dataset);
        let mut raw = shard.raw.write().unwrap_or_else(PoisonError::into_inner);
        raw.insert(bytes.into(), value);
    }

    pub fn clear(&self) {
        self.datasets.write().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn resolved_cells_cache_stays_bounded_and_clears() {
        let cache = Resolved::default();
        let calls = AtomicUsize::new(0);
        for i in 0..(MAX_RESOLVED_PER_DATASET + 32) {
            let key = NameKey::Id(i as u64);
            let got = cache.cells("test", &key, || {
                calls.fetch_add(1, Ordering::Relaxed);
                Some(vec![Cell::Int(i as i64)])
            });
            assert_eq!(got.as_deref(), Some(&[Cell::Int(i as i64)][..]));
        }
        let held_len = cache
            .datasets
            .read()
            .unwrap()
            .get("test")
            .map_or(0, |shard| shard.held.read().unwrap().len());
        assert!(held_len <= MAX_RESOLVED_PER_DATASET, "resolved cache exceeded bound: {held_len}");
        let last = NameKey::Id((MAX_RESOLVED_PER_DATASET + 31) as u64);
        let before = calls.load(Ordering::Relaxed);
        let _ = cache.cells("test", &last, || {
            calls.fetch_add(1, Ordering::Relaxed);
            Some(vec![Cell::Int(-1)])
        });
        assert_eq!(calls.load(Ordering::Relaxed), before, "recent key is served from cache");
        cache.clear();
        assert!(cache.datasets.read().unwrap().is_empty());
    }
}
