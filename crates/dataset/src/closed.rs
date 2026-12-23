use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasher, Hasher};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use timeline::Span;
use widget_data::model::series::flag;

use crate::chart_read::Changes;
use crate::level::{Bucket, Held, RECORDED, Sum, bucket_of, bucket_start, unlike};
use crate::stream::Dark;

#[derive(Clone, Copy, Default)]
struct FastU64BuildHasher;

#[derive(Default)]
struct FastU64Hasher(u64);

impl Hasher for FastU64Hasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.wrapping_mul(0x517cc1b727220a95).wrapping_add(u64::from(b));
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value.wrapping_mul(0x9e3779b97f4a7c15);
    }

    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h
    }
}

impl BuildHasher for FastU64BuildHasher {
    type Hasher = FastU64Hasher;

    fn build_hasher(&self) -> FastU64Hasher {
        FastU64Hasher(0)
    }
}

type FastMap<V> = HashMap<u64, V, FastU64BuildHasher>;

pub const CHUNK_BUCKETS: usize = 64;
const COMPRESS_THRESHOLD_BYTES: usize = 4 << 10;
const MAX_DECOMPRESSED_CHUNKS: usize = 16;
const MAX_DECOMPRESSED_BYTES: usize = 8 << 20;

static NEXT_CHUNK_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct DecompressedCache {
    tick: u64,
    bytes: usize,
    entries: Vec<(u64, u64, usize, Arc<ChunkData>)>,
}

static DECOMPRESSED_CACHE: Mutex<DecompressedCache> = Mutex::new(DecompressedCache { tick: 0, bytes: 0, entries: Vec::new() });
static CLOSED_ZSTD: engine_allocation::zstd::Holder = engine_allocation::zstd::Holder::new("closed-series");

fn compress_with(compressor: &mut Option<engine_allocation::zstd::Compressor>, src: &[u8]) -> Option<Vec<u8>> {
    if compressor.is_none() {
        let mut made = engine_allocation::zstd::Compressor::new(&CLOSED_ZSTD, 1).ok()?;
        let _ = made.cap_window(1, 17);
        *compressor = Some(made);
    }
    let compressor = compressor.as_mut()?;
    let mut out = vec![0u8; engine_allocation::zstd::bound(src.len())];
    let len = compressor.compress(&mut out, src).ok()?;
    out.truncate(len);
    out.shrink_to_fit();
    Some(out)
}

fn decompress_bytes(src: &[u8], raw_len: usize) -> Option<Vec<u8>> {
    let mut decompressor = engine_allocation::zstd::Decompressor::new(&CLOSED_ZSTD).ok()?;
    let mut out = vec![0u8; raw_len];
    let len = decompressor.decompress(&mut out, src).ok()?;
    out.truncate(len);
    Some(out)
}

pub fn clear_decompressed_cache() {
    let mut cache = DECOMPRESSED_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.entries.clear();
    cache.bytes = 0;
}


fn has_content(sum: &Sum) -> bool {
    sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0
}

fn dark_of(held: &Held) -> Option<Dark> {
    match held {
        Held::Dark(dark) => Some(dark.clone()),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyRun {
    start: u8,
    end: u8,
    full: bool,
    value: i64,
}

impl KeyRun {
    fn to_sum(self, full_sums: &[Sum]) -> Sum {
        if self.full {
            full_sums[self.value as usize]
        } else {
            Sum {
                first: self.value,
                last: self.value,
                min: self.value,
                max: self.value,
                partial_min: 0,
                partial_max: 0,
                flags: flag::VALUE | flag::EXACT,
            }
        }
    }
}

fn is_flat(sum: &Sum) -> bool {
    sum.flags == (flag::VALUE | flag::EXACT)
        && sum.first == sum.last
        && sum.min == sum.first
        && sum.max == sum.first
        && sum.partial_min == 0
        && sum.partial_max == 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExtraRun {
    key: u64,
    start: u8,
    end: u8,
    end_held: Held,
    reason: Option<Arc<str>>,
    dark: Option<Dark>,
}

fn needs_extra(sum: &Sum, end: &Held, reason: &Option<Arc<str>>, dark: &Option<Dark>) -> bool {
    reason.is_some() || dark.is_some() || !matches!(end, Held::Value(v) if *v == sum.last && sum.has_value())
}

fn push_run(runs: &mut Vec<KeyRun>, full_sums: &mut Vec<Sum>, start: u8, end: u8, sum: Sum) {
    if start >= end {
        return;
    }
    if is_flat(&sum) {
        let value = sum.first;
        if let Some(last) = runs.last_mut()
            && last.end == start
            && !last.full
            && last.value == value
        {
            last.end = end;
            return;
        }
        runs.push(KeyRun { start, end, full: false, value });
    } else {
        if let Some(last) = runs.last_mut()
            && last.end == start
            && last.full
            && full_sums[last.value as usize] == sum
        {
            last.end = end;
            return;
        }
        let index = full_sums.len() as i64;
        full_sums.push(sum);
        runs.push(KeyRun { start, end, full: true, value: index });
    }
}

fn push_extra(extras: &mut Vec<ExtraRun>, key: u64, start: u8, end: u8, end_held: Held, reason: Option<Arc<str>>, dark: Option<Dark>) {
    if start >= end {
        return;
    }
    if let Some(last) = extras.last_mut()
        && last.key == key
        && last.end == start
        && last.end_held == end_held
        && last.reason == reason
        && last.dark == dark
    {
        last.end = end;
        return;
    }
    extras.push(ExtraRun { key, start, end, end_held, reason, dark });
}

fn push_recorded(recorded: &mut Vec<(u8, u8, Bucket)>, start: u8, end: u8, bucket: Bucket) {
    if start >= end {
        return;
    }
    if let Some(last) = recorded.last_mut()
        && last.1 == start
        && last.2 == bucket
    {
        last.1 = end;
        return;
    }
    recorded.push((start, end, bucket));
}

#[derive(Clone, Debug, Default)]
struct ChunkData {
    keys: Box<[u64]>,
    offsets: Box<[u32]>,
    runs: Box<[KeyRun]>,
    full_sums: Box<[Sum]>,
}

impl ChunkData {
    fn bytes(&self) -> usize {
        self.keys.len() * std::mem::size_of::<u64>()
            + self.offsets.len() * std::mem::size_of::<u32>()
            + self.runs.len() * std::mem::size_of::<KeyRun>()
            + self.full_sums.len() * std::mem::size_of::<Sum>()
    }

    fn sum_at(&self, local: u8, key: u64) -> Option<Sum> {
        let idx = self.keys.binary_search(&key).ok()?;
        let runs = &self.runs[self.offsets[idx] as usize..self.offsets[idx + 1] as usize];
        let pos = runs.partition_point(|r| r.end <= local);
        runs.get(pos).filter(|r| r.start <= local && local < r.end).map(|r| r.to_sum(&self.full_sums))
    }

    fn encode_keys(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.keys.len() * 8);
        let mut prev = 0u64;
        for &k in &self.keys {
            out.extend_from_slice(&k.wrapping_sub(prev).to_le_bytes());
            prev = k;
        }
        out
    }

    fn decode_keys(raw: &[u8], count: usize) -> Box<[u64]> {
        let mut keys = Vec::with_capacity(count);
        let mut prev = 0u64;
        for chunk in raw.chunks_exact(8).take(count) {
            let delta = u64::from_le_bytes(chunk.try_into().unwrap_or([0; 8]));
            prev = prev.wrapping_add(delta);
            keys.push(prev);
        }
        keys.into_boxed_slice()
    }

    fn encode_body(&self) -> Vec<u8> {
        let off_count = self.offsets.len();
        let run_count = self.runs.len();
        let full_count = self.full_sums.len();
        let cap = off_count * 4 + run_count * 11 + full_count * 49;
        let mut out = Vec::with_capacity(cap);
        let mut prev_off = 0u32;
        for &off in &self.offsets {
            out.extend_from_slice(&off.wrapping_sub(prev_off).to_le_bytes());
            prev_off = off;
        }
        for r in &self.runs {
            out.push(r.start);
        }
        for r in &self.runs {
            out.push(r.end);
        }
        for r in &self.runs {
            out.push(u8::from(r.full));
        }
        for r in &self.runs {
            out.extend_from_slice(&r.value.to_le_bytes());
        }
        for s in &self.full_sums {
            out.extend_from_slice(&s.first.to_le_bytes());
        }
        for s in &self.full_sums {
            out.extend_from_slice(&s.last.wrapping_sub(s.first).to_le_bytes());
        }
        for s in &self.full_sums {
            out.extend_from_slice(&s.min.wrapping_sub(s.first).to_le_bytes());
        }
        for s in &self.full_sums {
            out.extend_from_slice(&s.max.wrapping_sub(s.first).to_le_bytes());
        }
        for s in &self.full_sums {
            out.extend_from_slice(&s.partial_min.to_le_bytes());
        }
        for s in &self.full_sums {
            out.extend_from_slice(&s.partial_max.to_le_bytes());
        }
        for s in &self.full_sums {
            out.push(s.flags);
        }
        out
    }

    fn decode_body(keys: Box<[u64]>, raw: &[u8], key_count: usize, run_count: usize, full_count: usize) -> Self {
        let off_count = key_count + 1;
        let mut pos = 0usize;
        let mut offsets = Vec::with_capacity(off_count);
        let mut prev_off = 0u32;
        for _ in 0..off_count {
            let delta = u32::from_le_bytes(raw[pos..pos + 4].try_into().unwrap_or([0; 4]));
            prev_off = prev_off.wrapping_add(delta);
            offsets.push(prev_off);
            pos += 4;
        }
        let starts = &raw[pos..pos + run_count];
        pos += run_count;
        let ends = &raw[pos..pos + run_count];
        pos += run_count;
        let fulls = &raw[pos..pos + run_count];
        pos += run_count;
        let values = &raw[pos..pos + run_count * 8];
        pos += run_count * 8;
        let mut runs = Vec::with_capacity(run_count);
        for i in 0..run_count {
            let value = i64::from_le_bytes(values[i * 8..i * 8 + 8].try_into().unwrap_or([0; 8]));
            runs.push(KeyRun { start: starts[i], end: ends[i], full: fulls[i] != 0, value });
        }

        let read_i64s = |slice: &[u8], i: usize| i64::from_le_bytes(slice[i * 8..i * 8 + 8].try_into().unwrap_or([0; 8]));
        let firsts = &raw[pos..pos + full_count * 8];
        pos += full_count * 8;
        let lasts = &raw[pos..pos + full_count * 8];
        pos += full_count * 8;
        let mins = &raw[pos..pos + full_count * 8];
        pos += full_count * 8;
        let maxs = &raw[pos..pos + full_count * 8];
        pos += full_count * 8;
        let pmins = &raw[pos..pos + full_count * 8];
        pos += full_count * 8;
        let pmaxs = &raw[pos..pos + full_count * 8];
        pos += full_count * 8;
        let flags = &raw[pos..pos + full_count];
        let mut full_sums = Vec::with_capacity(full_count);
        for i in 0..full_count {
            let first = read_i64s(firsts, i);
            full_sums.push(Sum {
                first,
                last: first.wrapping_add(read_i64s(lasts, i)),
                min: first.wrapping_add(read_i64s(mins, i)),
                max: first.wrapping_add(read_i64s(maxs, i)),
                partial_min: read_i64s(pmins, i),
                partial_max: read_i64s(pmaxs, i),
                flags: flags[i],
            });
        }
        Self {
            keys,
            offsets: offsets.into_boxed_slice(),
            runs: runs.into_boxed_slice(),
            full_sums: full_sums.into_boxed_slice(),
        }
    }
}

#[derive(Clone, Debug)]
enum ChunkStorage {
    Inline(Arc<ChunkData>),
    Compressed {
        id: u64,
        key_count: u32,
        run_count: u32,
        full_count: u32,
        keys_raw_len: u32,
        body_raw_len: u32,
        keys_zstd: Box<[u8]>,
        body_zstd: Box<[u8]>,
    },
}

impl Default for ChunkStorage {
    fn default() -> Self {
        Self::Inline(Arc::new(ChunkData::default()))
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClosedChunk {
    len: u8,
    recorded: Box<[(u8, u8, Bucket)]>,
    storage: ChunkStorage,
    extras: Box<[ExtraRun]>,
}

impl ClosedChunk {
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn runs_count(&self) -> usize {
        let runs = match &self.storage {
            ChunkStorage::Inline(data) => data.runs.len(),
            ChunkStorage::Compressed { run_count, .. } => *run_count as usize,
        };
        runs + self.recorded.len()
    }

    pub fn bytes(&self) -> usize {
        let recorded = self.recorded.len() * std::mem::size_of::<(u8, u8, Bucket)>();
        let storage = match &self.storage {
            ChunkStorage::Inline(data) => data.bytes(),
            ChunkStorage::Compressed { keys_zstd, body_zstd, .. } => keys_zstd.len() + body_zstd.len(),
        };
        let extras = self.extras.len() * std::mem::size_of::<ExtraRun>();
        std::mem::size_of::<Self>() + recorded + storage + extras
    }

    pub fn encode_bytes(&self, out: &mut Vec<u8>) -> Option<()> {
        fn intern<'a>(text: &'a str, strings: &mut Vec<&'a str>, ids: &mut HashMap<&'a str, u32>) -> Option<u32> {
            if let Some(&id) = ids.get(text) {
                return Some(id);
            }
            let id = u32::try_from(strings.len()).ok()?;
            strings.push(text);
            ids.insert(text, id);
            Some(id)
        }
        fn collect_held<'a>(held: &'a Held, strings: &mut Vec<&'a str>, ids: &mut HashMap<&'a str, u32>) -> Option<()> {
            match held {
                Held::Absent | Held::Value(_) => Some(()),
                Held::Missing(s) | Held::AtLeast(_, s) => intern(s, strings, ids).map(|_| ()),
                Held::Dark(Dark::Gap(s) | Dark::Blind(s)) => intern(s, strings, ids).map(|_| ()),
            }
        }
        fn collect_dark<'a>(dark: &'a Option<Dark>, strings: &mut Vec<&'a str>, ids: &mut HashMap<&'a str, u32>) -> Option<()> {
            match dark {
                None => Some(()),
                Some(Dark::Gap(s) | Dark::Blind(s)) => intern(s, strings, ids).map(|_| ()),
            }
        }
        fn put_held(out: &mut Vec<u8>, held: &Held, ids: &HashMap<&str, u32>) {
            match held {
                Held::Absent => out.push(0),
                Held::Value(v) => {
                    out.push(1);
                    out.extend_from_slice(&v.to_le_bytes());
                }
                Held::Missing(s) => {
                    out.push(2);
                    out.extend_from_slice(&ids[s.as_ref()].to_le_bytes());
                }
                Held::Dark(Dark::Gap(s)) => {
                    out.push(3);
                    out.extend_from_slice(&ids[s.as_ref()].to_le_bytes());
                }
                Held::Dark(Dark::Blind(s)) => {
                    out.push(4);
                    out.extend_from_slice(&ids[s.as_ref()].to_le_bytes());
                }
                Held::AtLeast(v, s) => {
                    out.push(5);
                    out.extend_from_slice(&v.to_le_bytes());
                    out.extend_from_slice(&ids[s.as_ref()].to_le_bytes());
                }
            }
        }
        fn put_dark(out: &mut Vec<u8>, dark: &Option<Dark>, ids: &HashMap<&str, u32>) {
            match dark {
                None => out.push(0),
                Some(Dark::Gap(s)) => {
                    out.push(1);
                    out.extend_from_slice(&ids[s.as_ref()].to_le_bytes());
                }
                Some(Dark::Blind(s)) => {
                    out.push(2);
                    out.extend_from_slice(&ids[s.as_ref()].to_le_bytes());
                }
            }
        }
        fn put_sum(out: &mut Vec<u8>, sum: &Sum) {
            out.push(sum.flags);
            out.extend_from_slice(&sum.first.to_le_bytes());
            out.extend_from_slice(&sum.last.to_le_bytes());
            out.extend_from_slice(&sum.min.to_le_bytes());
            out.extend_from_slice(&sum.max.to_le_bytes());
            out.extend_from_slice(&sum.partial_min.to_le_bytes());
            out.extend_from_slice(&sum.partial_max.to_le_bytes());
        }

        let mut strings: Vec<&str> = Vec::new();
        let mut ids: HashMap<&str, u32> = HashMap::new();
        for (_, _, bucket) in self.recorded.iter() {
            collect_held(&bucket.end, &mut strings, &mut ids)?;
            if let Some(reason) = &bucket.reason {
                intern(reason, &mut strings, &mut ids)?;
            }
            collect_dark(&bucket.dark, &mut strings, &mut ids)?;
        }
        for extra in self.extras.iter() {
            collect_held(&extra.end_held, &mut strings, &mut ids)?;
            if let Some(reason) = &extra.reason {
                intern(reason, &mut strings, &mut ids)?;
            }
            collect_dark(&extra.dark, &mut strings, &mut ids)?;
        }

        out.push(self.len);
        out.extend_from_slice(&u32::try_from(strings.len()).ok()?.to_le_bytes());
        for text in &strings {
            out.extend_from_slice(&u32::try_from(text.len()).ok()?.to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        out.extend_from_slice(&u32::try_from(self.recorded.len()).ok()?.to_le_bytes());
        for (start, end, bucket) in self.recorded.iter() {
            out.push(*start);
            out.push(*end);
            put_sum(out, &bucket.sum);
            put_held(out, &bucket.end, &ids);
            match &bucket.reason {
                None => out.push(0),
                Some(reason) => {
                    out.push(1);
                    out.extend_from_slice(&ids[reason.as_ref()].to_le_bytes());
                }
            }
            put_dark(out, &bucket.dark, &ids);
        }
        match &self.storage {
            ChunkStorage::Inline(data) => {
                out.push(0);
                let keys_raw = data.encode_keys();
                let body_raw = data.encode_body();
                out.extend_from_slice(&u32::try_from(data.keys.len()).ok()?.to_le_bytes());
                out.extend_from_slice(&u32::try_from(data.runs.len()).ok()?.to_le_bytes());
                out.extend_from_slice(&u32::try_from(data.full_sums.len()).ok()?.to_le_bytes());
                out.extend_from_slice(&u32::try_from(keys_raw.len()).ok()?.to_le_bytes());
                out.extend_from_slice(&keys_raw);
                out.extend_from_slice(&u32::try_from(body_raw.len()).ok()?.to_le_bytes());
                out.extend_from_slice(&body_raw);
            }
            ChunkStorage::Compressed { key_count, run_count, full_count, keys_raw_len, body_raw_len, keys_zstd, body_zstd, .. } => {
                out.push(1);
                out.extend_from_slice(&key_count.to_le_bytes());
                out.extend_from_slice(&run_count.to_le_bytes());
                out.extend_from_slice(&full_count.to_le_bytes());
                out.extend_from_slice(&keys_raw_len.to_le_bytes());
                out.extend_from_slice(&body_raw_len.to_le_bytes());
                out.extend_from_slice(&u32::try_from(keys_zstd.len()).ok()?.to_le_bytes());
                out.extend_from_slice(keys_zstd);
                out.extend_from_slice(&u32::try_from(body_zstd.len()).ok()?.to_le_bytes());
                out.extend_from_slice(body_zstd);
            }
        }
        out.extend_from_slice(&u32::try_from(self.extras.len()).ok()?.to_le_bytes());
        for extra in self.extras.iter() {
            out.extend_from_slice(&extra.key.to_le_bytes());
            out.push(extra.start);
            out.push(extra.end);
            put_held(out, &extra.end_held, &ids);
            match &extra.reason {
                None => out.push(0),
                Some(reason) => {
                    out.push(1);
                    out.extend_from_slice(&ids[reason.as_ref()].to_le_bytes());
                }
            }
            put_dark(out, &extra.dark, &ids);
        }
        Some(())
    }

    pub fn decode_bytes(bytes: &[u8], pos: &mut usize) -> Option<Self> {
        fn take<'a>(bytes: &'a [u8], pos: &mut usize, len: usize) -> Option<&'a [u8]> {
            let end = pos.checked_add(len)?;
            let slice = bytes.get(*pos..end)?;
            *pos = end;
            Some(slice)
        }
        fn take_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
            Some(u32::from_le_bytes(take(bytes, pos, 4)?.try_into().ok()?))
        }
        fn take_i64(bytes: &[u8], pos: &mut usize) -> Option<i64> {
            Some(i64::from_le_bytes(take(bytes, pos, 8)?.try_into().ok()?))
        }
        fn take_held(bytes: &[u8], pos: &mut usize, strings: &[Arc<str>]) -> Option<Held> {
            match take(bytes, pos, 1)?[0] {
                0 => Some(Held::Absent),
                1 => Some(Held::Value(take_i64(bytes, pos)?)),
                2 => Some(Held::Missing(Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?))),
                3 => Some(Held::Dark(Dark::Gap(Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?)))),
                4 => Some(Held::Dark(Dark::Blind(Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?)))),
                5 => {
                    let v = take_i64(bytes, pos)?;
                    let s = Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?);
                    Some(Held::AtLeast(v, s))
                }
                _ => None,
            }
        }
        fn take_dark(bytes: &[u8], pos: &mut usize, strings: &[Arc<str>]) -> Option<Option<Dark>> {
            match take(bytes, pos, 1)?[0] {
                0 => Some(None),
                1 => Some(Some(Dark::Gap(Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?)))),
                2 => Some(Some(Dark::Blind(Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?)))),
                _ => None,
            }
        }
        fn take_sum(bytes: &[u8], pos: &mut usize) -> Option<Sum> {
            let flags = take(bytes, pos, 1)?[0];
            Some(Sum {
                first: take_i64(bytes, pos)?,
                last: take_i64(bytes, pos)?,
                min: take_i64(bytes, pos)?,
                max: take_i64(bytes, pos)?,
                partial_min: take_i64(bytes, pos)?,
                partial_max: take_i64(bytes, pos)?,
                flags,
            })
        }

        let len = take(bytes, pos, 1)?[0];
        let str_count = usize::try_from(take_u32(bytes, pos)?).ok()?;
        let mut strings = Vec::with_capacity(str_count.min(bytes.len() / 4));
        for _ in 0..str_count {
            let slen = usize::try_from(take_u32(bytes, pos)?).ok()?;
            let text = std::str::from_utf8(take(bytes, pos, slen)?).ok()?;
            strings.push(Arc::from(text));
        }
        let rec_count = usize::try_from(take_u32(bytes, pos)?).ok()?;
        let mut recorded = Vec::with_capacity(rec_count.min((bytes.len().saturating_sub(*pos)) / 50));
        for _ in 0..rec_count {
            let start = take(bytes, pos, 1)?[0];
            let end = take(bytes, pos, 1)?[0];
            let sum = take_sum(bytes, pos)?;
            let end_held = take_held(bytes, pos, &strings)?;
            let reason = match take(bytes, pos, 1)?[0] {
                0 => None,
                1 => Some(Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?)),
                _ => return None,
            };
            let dark = take_dark(bytes, pos, &strings)?;
            recorded.push((start, end, Bucket { sum, end: end_held, reason, dark }));
        }
        let storage = match take(bytes, pos, 1)?[0] {
            0 => {
                let key_count = usize::try_from(take_u32(bytes, pos)?).ok()?;
                let run_count = usize::try_from(take_u32(bytes, pos)?).ok()?;
                let full_count = usize::try_from(take_u32(bytes, pos)?).ok()?;
                let keys_len = usize::try_from(take_u32(bytes, pos)?).ok()?;
                let keys_raw = take(bytes, pos, keys_len)?;
                let body_len = usize::try_from(take_u32(bytes, pos)?).ok()?;
                let body_raw = take(bytes, pos, body_len)?;
                let expected_body = (key_count + 1).checked_mul(4)?.checked_add(run_count.checked_mul(11)?)?.checked_add(full_count.checked_mul(49)?)?;
                if keys_raw.len() != key_count.checked_mul(8)? || body_raw.len() != expected_body {
                    return None;
                }
                let keys = ChunkData::decode_keys(keys_raw, key_count);
                let data = ChunkData::decode_body(keys, body_raw, key_count, run_count, full_count);
                ChunkStorage::Inline(Arc::new(data))
            }
            1 => {
                let key_count = take_u32(bytes, pos)?;
                let run_count = take_u32(bytes, pos)?;
                let full_count = take_u32(bytes, pos)?;
                let keys_raw_len = take_u32(bytes, pos)?;
                let body_raw_len = take_u32(bytes, pos)?;
                let kc = usize::try_from(key_count).ok()?;
                let rc = usize::try_from(run_count).ok()?;
                let fc = usize::try_from(full_count).ok()?;
                let expected_keys = kc.checked_mul(8)?;
                let expected_body = kc
                    .checked_add(1)?
                    .checked_mul(4)?
                    .checked_add(rc.checked_mul(11)?)?
                    .checked_add(fc.checked_mul(49)?)?;
                if usize::try_from(keys_raw_len).ok()? != expected_keys
                    || usize::try_from(body_raw_len).ok()? != expected_body
                {
                    return None;
                }
                let kz_len = usize::try_from(take_u32(bytes, pos)?).ok()?;
                let keys_zstd = take(bytes, pos, kz_len)?.to_vec().into_boxed_slice();
                let bz_len = usize::try_from(take_u32(bytes, pos)?).ok()?;
                let body_zstd = take(bytes, pos, bz_len)?.to_vec().into_boxed_slice();
                ChunkStorage::Compressed {
                    id: NEXT_CHUNK_ID.fetch_add(1, Ordering::Relaxed),
                    key_count,
                    run_count,
                    full_count,
                    keys_raw_len,
                    body_raw_len,
                    keys_zstd,
                    body_zstd,
                }
            }
            _ => return None,
        };
        let extra_count = usize::try_from(take_u32(bytes, pos)?).ok()?;
        let mut extras = Vec::with_capacity(extra_count.min((bytes.len().saturating_sub(*pos)) / 12));
        for _ in 0..extra_count {
            let key = u64::from_le_bytes(take(bytes, pos, 8)?.try_into().ok()?);
            let start = take(bytes, pos, 1)?[0];
            let end = take(bytes, pos, 1)?[0];
            let end_held = take_held(bytes, pos, &strings)?;
            let reason = match take(bytes, pos, 1)?[0] {
                0 => None,
                1 => Some(Arc::clone(strings.get(usize::try_from(take_u32(bytes, pos)?).ok()?)?)),
                _ => return None,
            };
            let dark = take_dark(bytes, pos, &strings)?;
            extras.push(ExtraRun { key, start, end, end_held, reason, dark });
        }
        Some(Self {
            len,
            recorded: recorded.into_boxed_slice(),
            storage,
            extras: extras.into_boxed_slice(),
        })
    }

    fn data(&self) -> Arc<ChunkData> {
        match &self.storage {
            ChunkStorage::Inline(data) => Arc::clone(data),
            ChunkStorage::Compressed { id, key_count, run_count, full_count, keys_raw_len, body_raw_len, keys_zstd, body_zstd } => {
                {
                    let mut cache = DECOMPRESSED_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(pos) = cache.entries.iter().position(|(cid, ..)| *cid == *id) {
                        cache.tick = cache.tick.wrapping_add(1);
                        let tick = cache.tick;
                        cache.entries[pos].1 = tick;
                        return Arc::clone(&cache.entries[pos].3);
                    }
                }
                let kc = *key_count as usize;
                let rc = *run_count as usize;
                let fc = *full_count as usize;
                let expected_keys = kc.checked_mul(8);
                let expected_body = kc
                    .checked_add(1)
                    .and_then(|n| n.checked_mul(4))
                    .and_then(|a| rc.checked_mul(11).and_then(|b| a.checked_add(b)))
                    .and_then(|a| fc.checked_mul(49).and_then(|b| a.checked_add(b)));
                let decoded = match (expected_keys, expected_body) {
                    (Some(ek), Some(eb)) if ek == *keys_raw_len as usize && eb == *body_raw_len as usize => {
                        match (decompress_bytes(keys_zstd, ek), decompress_bytes(body_zstd, eb)) {
                            (Some(keys_raw), Some(body_raw)) if keys_raw.len() == ek && body_raw.len() == eb => {
                                let keys = ChunkData::decode_keys(&keys_raw, kc);
                                drop(keys_raw);
                                let data = ChunkData::decode_body(keys, &body_raw, kc, rc, fc);
                                drop(body_raw);
                                Arc::new(data)
                            }
                            _ => Arc::new(ChunkData {
                                keys: Box::new([]),
                                offsets: Box::new([0]),
                                runs: Box::new([]),
                                full_sums: Box::new([]),
                            }),
                        }
                    }
                    _ => Arc::new(ChunkData {
                        keys: Box::new([]),
                        offsets: Box::new([0]),
                        runs: Box::new([]),
                        full_sums: Box::new([]),
                    }),
                };
                let bytes = decoded.bytes();
                let mut cache = DECOMPRESSED_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(pos) = cache.entries.iter().position(|(cid, ..)| *cid == *id) {
                    cache.tick = cache.tick.wrapping_add(1);
                    let tick = cache.tick;
                    cache.entries[pos].1 = tick;
                    return Arc::clone(&cache.entries[pos].3);
                }
                cache.tick = cache.tick.wrapping_add(1);
                let tick = cache.tick;
                cache.bytes += bytes;
                cache.entries.push((*id, tick, bytes, Arc::clone(&decoded)));
                while cache.entries.len() > MAX_DECOMPRESSED_CHUNKS || (cache.entries.len() > 1 && cache.bytes > MAX_DECOMPRESSED_BYTES) {
                    if let Some(oldest) = cache.entries.iter().enumerate().min_by_key(|(_, (_, used, ..))| *used).map(|(at, _)| at) {
                        let (_, _, evicted, _) = cache.entries.swap_remove(oldest);
                        cache.bytes = cache.bytes.saturating_sub(evicted);
                    } else {
                        break;
                    }
                }
                decoded
            }
        }
    }

    fn freeze(len: u8, recorded: Vec<(u8, u8, Bucket)>, by_key: BTreeMap<u64, Vec<KeyRun>>, full_sums: Vec<Sum>, extras: Vec<ExtraRun>) -> Self {
        let mut compressor = None;
        let ordered: Vec<(u64, Vec<KeyRun>)> = by_key.into_iter().collect();
        Self::freeze_ordered(&mut compressor, len, recorded, ordered, full_sums, extras)
    }

    fn freeze_fast(
        compressor: &mut Option<engine_allocation::zstd::Compressor>,
        len: u8,
        recorded: Vec<(u8, u8, Bucket)>,
        by_key: FastMap<Vec<KeyRun>>,
        full_sums: Vec<Sum>,
        extras: Vec<ExtraRun>,
    ) -> Self {
        let mut ordered: Vec<(u64, Vec<KeyRun>)> = by_key.into_iter().collect();
        ordered.sort_unstable_by_key(|(k, _)| *k);
        Self::freeze_ordered(compressor, len, recorded, ordered, full_sums, extras)
    }

    fn freeze_ordered(
        compressor: &mut Option<engine_allocation::zstd::Compressor>,
        len: u8,
        recorded: Vec<(u8, u8, Bucket)>,
        ordered: Vec<(u64, Vec<KeyRun>)>,
        full_sums: Vec<Sum>,
        mut extras: Vec<ExtraRun>,
    ) -> Self {
        let mut keys = Vec::with_capacity(ordered.len());
        let mut offsets = Vec::with_capacity(ordered.len() + 1);
        let total_runs: usize = ordered.iter().map(|(_, runs)| runs.len()).sum();
        let mut runs = Vec::with_capacity(total_runs);
        offsets.push(0);
        for (key, key_runs) in ordered {
            if key_runs.is_empty() {
                continue;
            }
            keys.push(key);
            runs.extend(key_runs);
            offsets.push(u32::try_from(runs.len()).unwrap_or(u32::MAX));
        }
        extras.sort_by_key(|e| (e.key, e.start));
        let data = ChunkData {
            keys: keys.into_boxed_slice(),
            offsets: offsets.into_boxed_slice(),
            runs: runs.into_boxed_slice(),
            full_sums: full_sums.into_boxed_slice(),
        };
        let raw_bytes = data.bytes();
        let storage = if raw_bytes >= COMPRESS_THRESHOLD_BYTES
            && let Ok(key_count) = u32::try_from(data.keys.len())
            && let Ok(run_count) = u32::try_from(data.runs.len())
            && let Ok(full_count) = u32::try_from(data.full_sums.len())
        {
            let keys_raw = data.encode_keys();
            let body_raw = data.encode_body();
            let keys_zstd = compress_with(compressor, &keys_raw);
            let body_zstd = compress_with(compressor, &body_raw);
            match (keys_zstd, body_zstd, u32::try_from(keys_raw.len()), u32::try_from(body_raw.len())) {
                (Some(kz), Some(bz), Ok(keys_raw_len), Ok(body_raw_len)) if kz.len() + bz.len() < raw_bytes => {
                    ChunkStorage::Compressed {
                        id: NEXT_CHUNK_ID.fetch_add(1, Ordering::Relaxed),
                        key_count,
                        run_count,
                        full_count,
                        keys_raw_len,
                        body_raw_len,
                        keys_zstd: kz.into_boxed_slice(),
                        body_zstd: bz.into_boxed_slice(),
                    }
                }
                _ => ChunkStorage::Inline(Arc::new(data)),
            }
        } else {
            ChunkStorage::Inline(Arc::new(data))
        };
        Self {
            len,
            recorded: recorded.into_boxed_slice(),
            storage,
            extras: extras.into_boxed_slice(),
        }
    }

    pub fn from_maps(maps: &[BTreeMap<u64, Bucket>]) -> Self {
        debug_assert!(maps.len() <= CHUNK_BUCKETS);
        let len = u8::try_from(maps.len()).expect("chunk fits in u8");
        let mut recorded = Vec::new();
        let mut by_key: BTreeMap<u64, Vec<KeyRun>> = BTreeMap::new();
        let mut full_sums = Vec::new();
        let mut extras = Vec::new();
        for (i, map) in maps.iter().enumerate() {
            let local = i as u8;
            for (&key, bucket) in map {
                if key == RECORDED {
                    push_recorded(&mut recorded, local, local + 1, bucket.clone());
                    continue;
                }
                push_run(by_key.entry(key).or_default(), &mut full_sums, local, local + 1, bucket.sum);
                if needs_extra(&bucket.sum, &bucket.end, &bucket.reason, &bucket.dark) {
                    push_extra(&mut extras, key, local, local + 1, bucket.end.clone(), bucket.reason.clone(), bucket.dark.clone());
                }
            }
        }
        Self::freeze(len, recorded, by_key, full_sums, extras)
    }

    pub fn merge(chunks: &[Arc<ClosedChunk>]) -> Self {
        let total: usize = chunks.iter().map(|c| c.len()).sum();
        debug_assert!(total <= CHUNK_BUCKETS);
        let len = u8::try_from(total).expect("merged chunk fits in u8");
        let mut recorded = Vec::new();
        let mut by_key: BTreeMap<u64, Vec<KeyRun>> = BTreeMap::new();
        let mut full_sums = Vec::new();
        let mut extras = Vec::new();
        let mut base = 0u8;
        for chunk in chunks {
            for (s, e, b) in &chunk.recorded {
                push_recorded(&mut recorded, base + s, base + e, b.clone());
            }
            let data = chunk.data();
            for (idx, &key) in data.keys.iter().enumerate() {
                let start = data.offsets[idx] as usize;
                let end = data.offsets[idx + 1] as usize;
                let dst = by_key.entry(key).or_default();
                for &run in &data.runs[start..end] {
                    push_run(dst, &mut full_sums, base + run.start, base + run.end, run.to_sum(&data.full_sums));
                }
            }
            for extra in &chunk.extras {
                push_extra(&mut extras, extra.key, base + extra.start, base + extra.end, extra.end_held.clone(), extra.reason.clone(), extra.dark.clone());
            }
            base += chunk.len;
        }
        Self::freeze(len, recorded, by_key, full_sums, extras)
    }

    pub fn recorded_at(&self, local: u8) -> Option<&Bucket> {
        let pos = self.recorded.partition_point(|(_, end, _)| *end <= local);
        self.recorded.get(pos).filter(|(start, end, _)| *start <= local && local < *end).map(|(_, _, b)| b)
    }

    pub fn sum_at(&self, local: u8, key: u64) -> Option<Sum> {
        if key == RECORDED {
            return self.recorded_at(local).map(|b| b.sum);
        }
        self.data().sum_at(local, key)
    }

    pub fn sums_for_keys(&self, keys: &[u64], skip: u8, take: u8, mut emit: impl FnMut(u64, u8, Option<Sum>)) {
        let data = self.data();
        let end = skip + take;
        for &key in keys {
            if key == RECORDED {
                for local in skip..end {
                    emit(key, local - skip, self.recorded_at(local).map(|b| b.sum));
                }
                continue;
            }
            let Ok(idx) = data.keys.binary_search(&key) else {
                for local in skip..end {
                    emit(key, local - skip, None);
                }
                continue;
            };
            let runs = &data.runs[data.offsets[idx] as usize..data.offsets[idx + 1] as usize];
            let mut pos = runs.partition_point(|r| r.end <= skip);
            for local in skip..end {
                while pos < runs.len() && runs[pos].end <= local {
                    pos += 1;
                }
                let sum = runs.get(pos).filter(|r| r.start <= local && local < r.end).map(|r| r.to_sum(&data.full_sums));
                emit(key, local - skip, sum);
            }
        }
    }

    fn extra_at(&self, local: u8, key: u64) -> Option<&ExtraRun> {
        if self.extras.is_empty() {
            return None;
        }
        let start = self.extras.partition_point(|e| e.key < key || (e.key == key && e.end <= local));
        self.extras.get(start).filter(|e| e.key == key && e.start <= local && local < e.end)
    }

    pub fn bucket_at(&self, local: u8, key: u64) -> Option<Bucket> {
        if key == RECORDED {
            return self.recorded_at(local).cloned();
        }
        let sum = self.sum_at(local, key)?;
        if let Some(extra) = self.extra_at(local, key) {
            Some(Bucket { sum, end: extra.end_held.clone(), reason: extra.reason.clone(), dark: extra.dark.clone() })
        } else {
            Some(Bucket { sum, end: Held::Value(sum.last), reason: None, dark: None })
        }
    }

    pub fn keys_in_range(&self, skip: u8, end: u8, out: &mut BTreeSet<u64>) {
        if skip == 0 && end >= self.len {
            match &self.storage {
                ChunkStorage::Inline(data) => out.extend(data.keys.iter().copied()),
                ChunkStorage::Compressed { key_count, keys_raw_len, keys_zstd, .. } => {
                    if let Some(raw) = decompress_bytes(keys_zstd, *keys_raw_len as usize) {
                        let mut prev = 0u64;
                        for chunk in raw.chunks_exact(8).take(*key_count as usize) {
                            let delta = u64::from_le_bytes(chunk.try_into().unwrap_or([0; 8]));
                            prev = prev.wrapping_add(delta);
                            out.insert(prev);
                        }
                    }
                }
            }
            return;
        }
        let data = self.data();
        for (idx, &key) in data.keys.iter().enumerate() {
            let runs = &data.runs[data.offsets[idx] as usize..data.offsets[idx + 1] as usize];
            if runs.iter().any(|r| r.start < end && r.end > skip) {
                out.insert(key);
            }
        }
    }

    pub fn count_entries_in_range(&self, skip: u8, end: u8) -> u64 {
        let mut total = 0u64;
        for (s, e, _) in &self.recorded {
            let lo = (*s).max(skip);
            let hi = (*e).min(end);
            if lo < hi {
                total += u64::from(hi - lo);
            }
        }
        let data = self.data();
        for run in &data.runs {
            let lo = run.start.max(skip);
            let hi = run.end.min(end);
            if lo < hi {
                total += u64::from(hi - lo);
            }
        }
        total
    }

    pub fn to_map(&self, local: u8) -> BTreeMap<u64, Bucket> {
        let mut out = BTreeMap::new();
        if let Some(rec) = self.recorded_at(local) {
            out.insert(RECORDED, rec.clone());
        }
        let data = self.data();
        for (idx, &key) in data.keys.iter().enumerate() {
            let runs = &data.runs[data.offsets[idx] as usize..data.offsets[idx + 1] as usize];
            let pos = runs.partition_point(|r| r.end <= local);
            if let Some(run) = runs.get(pos).filter(|r| r.start <= local && local < r.end) {
                let sum = run.to_sum(&data.full_sums);
                let bucket = match self.extra_at(local, key) {
                    Some(extra) => Bucket { sum, end: extra.end_held.clone(), reason: extra.reason.clone(), dark: extra.dark.clone() },
                    None => Bucket { sum, end: Held::Value(sum.last), reason: None, dark: None },
                };
                out.insert(key, bucket);
            }
        }
        out
    }

    pub fn from_changes(branch: Span, from: i32, changes: &Changes, shift: u32, buckets: Range<i64>, shown_only: bool) -> Result<Vec<(i64, Arc<ClosedChunk>)>, String> {
        if buckets.is_empty() {
            return Ok(Vec::new());
        }
        let (a, b) = (buckets.start, buckets.end);
        let window_hour = i32::try_from(bucket_start(a, shift)).unwrap_or(i32::MIN).max(branch.first());
        if !branch.contains(window_hour) {
            return Err("the window starts outside the branch".to_owned());
        }
        if from > window_hour {
            return Err(format!("the change points start at hour {from}, after the window starts at {window_hour}"));
        }

        let mut next_change = 0usize;
        let mut state: FastMap<Held> = FastMap::default();
        let mut open_start: FastMap<u8> = FastMap::default();
        let mut active: FastMap<(Sum, Held, i32, Option<Arc<str>>, Option<Dark>, bool)> = FastMap::default();
        let mut compressor: Option<engine_allocation::zstd::Compressor> = None;
        let mut out = Vec::new();
        let mut chunk_start = a;

        while chunk_start < b {
            let chunk_end = (chunk_start + CHUNK_BUCKETS as i64).min(b);
            let chunk_len = (chunk_end - chunk_start) as u8;
            let mut recorded: Vec<(u8, u8, Bucket)> = Vec::new();
            let mut by_key: FastMap<Vec<KeyRun>> = FastMap::default();
            let mut full_sums: Vec<Sum> = Vec::new();
            let mut extras: Vec<ExtraRun> = Vec::new();
            open_start.clear();

            let first_lo = i32::try_from(bucket_start(chunk_start, shift)).unwrap_or(i32::MIN).max(branch.first());
            while let Some((at, list)) = changes.get(next_change).filter(|(at, _)| *at <= first_lo) {
                let _ = at;
                for (key, held) in list {
                    if *held == Held::Absent {
                        state.remove(key);
                    } else {
                        state.insert(*key, held.clone());
                    }
                }
                next_change += 1;
            }
            for &key in state.keys() {
                open_start.insert(key, 0);
            }

            let flush_constant = |key: u64, from_local: u8, to_local: u8, held: &Held, recorded: &mut Vec<(u8, u8, Bucket)>, by_key: &mut FastMap<Vec<KeyRun>>, full_sums: &mut Vec<Sum>, extras: &mut Vec<ExtraRun>| {
                if from_local >= to_local || *held == Held::Absent {
                    return;
                }
                let sum = Sum::held(held);
                if shown_only && !has_content(&sum) {
                    return;
                }
                let reason = held.missing().cloned();
                let dark = dark_of(held);
                if key == RECORDED {
                    push_recorded(recorded, from_local, to_local, Bucket { sum, end: held.clone(), reason, dark });
                } else {
                    push_run(by_key.entry(key).or_default(), full_sums, from_local, to_local, sum);
                    if needs_extra(&sum, held, &reason, &dark) {
                        push_extra(extras, key, from_local, to_local, held.clone(), reason, dark);
                    }
                }
            };

            for local in 0..chunk_len {
                let bucket = chunk_start + i64::from(local);
                let lo = i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MIN).max(branch.first());
                let hi = i32::try_from(bucket_start(bucket + 1, shift) - 1).unwrap_or(i32::MAX).min(branch.last());
                if lo > hi {
                    for (&key, held) in &state {
                        if let Some(&since) = open_start.get(&key) {
                            flush_constant(key, since, local, held, &mut recorded, &mut by_key, &mut full_sums, &mut extras);
                        }
                        open_start.insert(key, local + 1);
                    }
                    continue;
                }

                while let Some((at, list)) = changes.get(next_change).filter(|(at, _)| *at <= lo) {
                    let _ = at;
                    for (key, held) in list {
                        if let Some(prev) = state.get(key)
                            && let Some(&since) = open_start.get(key)
                        {
                            flush_constant(*key, since, local, prev, &mut recorded, &mut by_key, &mut full_sums, &mut extras);
                        }
                        if *held == Held::Absent {
                            state.remove(key);
                            open_start.remove(key);
                        } else {
                            state.insert(*key, held.clone());
                            open_start.insert(*key, local);
                        }
                    }
                    next_change += 1;
                }

                active.clear();
                while let Some((at, list)) = changes.get(next_change).filter(|(at, _)| *at <= hi) {
                    let h = *at;
                    for (key, next) in list {
                        let entry = active.entry(*key).or_insert_with(|| {
                            if let Some(prev) = state.get(key) {
                                if let Some(&since) = open_start.get(key) {
                                    flush_constant(*key, since, local, prev, &mut recorded, &mut by_key, &mut full_sums, &mut extras);
                                }
                                (Sum::EMPTY, prev.clone(), lo, prev.missing().cloned(), dark_of(prev), false)
                            } else {
                                (Sum::EMPTY, Held::Absent, lo, None, None, false)
                            }
                        });
                        if *next == Held::Absent {
                            state.remove(key);
                        } else {
                            state.insert(*key, next.clone());
                        }
                        if entry.1 == *next {
                            continue;
                        }
                        if h > entry.2 {
                            entry.0 = entry.0.then(Sum::held(&entry.1));
                        }
                        let next_reason = next.missing();
                        let next_dark = dark_of(next);
                        entry.5 |= unlike((entry.3.as_ref(), entry.4.as_ref()), (next_reason, next_dark.as_ref()));
                        if entry.3.is_none() {
                            entry.3 = next_reason.cloned();
                        }
                        if entry.4.is_none() {
                            entry.4 = next_dark;
                        }
                        entry.1 = next.clone();
                        entry.2 = h;
                    }
                    next_change += 1;
                }

                for (key, (sum, end_state, _, reason, dark, varied)) in active.drain() {
                    let sum = sum.then(Sum::held(&end_state)).vary(varied);
                    if !shown_only || has_content(&sum) {
                        if key == RECORDED {
                            push_recorded(&mut recorded, local, local + 1, Bucket { sum, end: end_state, reason, dark });
                        } else {
                            push_run(by_key.entry(key).or_default(), &mut full_sums, local, local + 1, sum);
                            if needs_extra(&sum, &end_state, &reason, &dark) {
                                push_extra(&mut extras, key, local, local + 1, end_state, reason, dark);
                            }
                        }
                    }
                    if state.contains_key(&key) {
                        open_start.insert(key, local + 1);
                    } else {
                        open_start.remove(&key);
                    }
                }
            }

            for (&key, held) in &state {
                if let Some(&since) = open_start.get(&key) {
                    flush_constant(key, since, chunk_len, held, &mut recorded, &mut by_key, &mut full_sums, &mut extras);
                }
            }

            out.push((chunk_start, Arc::new(Self::freeze_fast(&mut compressor, chunk_len, recorded, by_key, full_sums, extras))));
            chunk_start = chunk_end;
        }

        Ok(out)
    }

    pub fn coarsen(
        src: &[(i64, Arc<ClosedChunk>)],
        src_shift: u32,
        dst_shift: u32,
        branch_first: i32,
        coarse_range: Range<i64>,
        shown_only: bool,
    ) -> Vec<(i64, Arc<ClosedChunk>)> {
        if coarse_range.is_empty() || dst_shift <= src_shift {
            return Vec::new();
        }
        let d = dst_shift - src_shift;
        let fine_branch_first = bucket_of(branch_first, src_shift);
        let absent = Sum::held(&Held::Absent);
        let mut compressor: Option<engine_allocation::zstd::Compressor> = None;
        let mut out = Vec::new();
        let mut chunk_start = coarse_range.start;

        let fold_in = |acc: &mut (Sum, Held, Option<Arc<str>>, Option<Dark>, bool), sum: Sum, end: Held, reason: Option<&Arc<str>>, dark: Option<&Dark>| {
            let varied = acc.4 || sum.varied() || unlike((acc.2.as_ref(), acc.3.as_ref()), (reason, dark));
            if acc.2.is_none() {
                acc.2 = reason.cloned();
            }
            if acc.3.is_none() {
                acc.3 = dark.cloned();
            }
            acc.0 = acc.0.then(sum).vary(varied);
            acc.1 = end;
            acc.4 = varied;
        };

        while chunk_start < coarse_range.end {
            let chunk_end = (chunk_start + CHUNK_BUCKETS as i64).min(coarse_range.end);
            let chunk_len = (chunk_end - chunk_start) as u8;
            let span_fine_lo = (chunk_start << d).max(fine_branch_first);
            let span_fine_hi = chunk_end << d;

            let first_src = src.partition_point(|(first, chunk)| first + chunk.len() as i64 <= span_fine_lo);
            let mut covering: Vec<(i64, &Arc<ClosedChunk>, Arc<ChunkData>)> = Vec::new();
            for (first, chunk) in &src[first_src..] {
                if *first >= span_fine_hi {
                    break;
                }
                covering.push((*first, chunk, chunk.data()));
            }

            let mut recorded: Vec<(u8, u8, Bucket)> = Vec::new();
            for local in 0..chunk_len {
                let coarse = chunk_start + i64::from(local);
                let fine_lo = (coarse << d).max(fine_branch_first);
                let fine_hi = (coarse + 1) << d;
                let mut acc = (Sum::EMPTY, Held::Absent, None, None, false);
                let mut cursor = fine_lo;
                for &(src_first, chunk, _) in &covering {
                    let src_end = src_first + chunk.len() as i64;
                    if src_end <= fine_lo {
                        continue;
                    }
                    if src_first >= fine_hi {
                        break;
                    }
                    let lo = (fine_lo.max(src_first) - src_first) as u8;
                    let hi = (fine_hi.min(src_end) - src_first) as u8;
                    let start_pos = chunk.recorded.partition_point(|(_, end, _)| *end <= lo);
                    for (rs, re, bucket) in &chunk.recorded[start_pos..] {
                        if *rs >= hi {
                            break;
                        }
                        let seg_lo = src_first + i64::from((*rs).max(lo));
                        let seg_hi = src_first + i64::from((*re).min(hi));
                        if seg_lo > cursor {
                            fold_in(&mut acc, absent, Held::Absent, None, None);
                        }
                        fold_in(&mut acc, bucket.sum, bucket.end.clone(), bucket.reason.as_ref(), bucket.dark.as_ref());
                        cursor = seg_hi;
                    }
                }
                if cursor < fine_hi {
                    fold_in(&mut acc, absent, Held::Absent, None, None);
                }
                if !shown_only || has_content(&acc.0) {
                    push_recorded(&mut recorded, local, local + 1, Bucket { sum: acc.0, end: acc.1, reason: acc.2, dark: acc.3 });
                }
            }

            let mut all_keys: BTreeSet<u64> = BTreeSet::new();
            for &(_, _, ref data) in &covering {
                all_keys.extend(data.keys.iter().copied());
            }

            let mut ordered: Vec<(u64, Vec<KeyRun>)> = Vec::with_capacity(all_keys.len());
            let mut full_sums: Vec<Sum> = Vec::new();
            let mut extras: Vec<ExtraRun> = Vec::new();

            for key in all_keys {
                let mut key_runs: Vec<KeyRun> = Vec::new();
                let mut src_hits: Vec<(i64, &Arc<ClosedChunk>, &Arc<ChunkData>, &[KeyRun], &[ExtraRun])> = Vec::new();
                for &(src_first, chunk, ref data) in &covering {
                    if let Ok(idx) = data.keys.binary_search(&key) {
                        let runs = &data.runs[data.offsets[idx] as usize..data.offsets[idx + 1] as usize];
                        let ex_lo = chunk.extras.partition_point(|e| e.key < key);
                        let ex_hi = ex_lo + chunk.extras[ex_lo..].partition_point(|e| e.key == key);
                        src_hits.push((src_first, chunk, data, runs, &chunk.extras[ex_lo..ex_hi]));
                    }
                }
                if src_hits.is_empty() {
                    continue;
                }
                for local in 0..chunk_len {
                    let coarse = chunk_start + i64::from(local);
                    let fine_lo = (coarse << d).max(fine_branch_first);
                    let fine_hi = (coarse + 1) << d;
                    let mut acc = (Sum::EMPTY, Held::Absent, None, None, false);
                    let mut cursor = fine_lo;
                    let mut any_present = false;
                    for &(src_first, chunk, data, runs, key_extras) in &src_hits {
                        let src_end = src_first + chunk.len() as i64;
                        if src_end <= fine_lo {
                            continue;
                        }
                        if src_first >= fine_hi {
                            break;
                        }
                        let lo = (fine_lo.max(src_first) - src_first) as u8;
                        let hi = (fine_hi.min(src_end) - src_first) as u8;
                        if lo >= hi {
                            continue;
                        }
                        let mut rpos = runs.partition_point(|r| r.end <= lo);
                        let mut epos = key_extras.partition_point(|e| e.end <= lo);
                        while rpos < runs.len() {
                            let run = runs[rpos];
                            if run.start >= hi {
                                break;
                            }
                            let r_lo = run.start.max(lo);
                            let r_hi = run.end.min(hi);
                            let g_lo = src_first + i64::from(r_lo);
                            if g_lo > cursor {
                                fold_in(&mut acc, absent, Held::Absent, None, None);
                            }
                            any_present = true;
                            let run_sum = run.to_sum(&data.full_sums);
                            let mut sub = r_lo;
                            while sub < r_hi {
                                while epos < key_extras.len() && key_extras[epos].end <= sub {
                                    epos += 1;
                                }
                                if let Some(ex) = key_extras.get(epos).filter(|e| e.start < r_hi) {
                                    if ex.start > sub {
                                        fold_in(&mut acc, run_sum, Held::Value(run_sum.last), None, None);
                                    }
                                    let ex_end = ex.end.min(r_hi);
                                    fold_in(&mut acc, run_sum, ex.end_held.clone(), ex.reason.as_ref(), ex.dark.as_ref());
                                    sub = ex_end;
                                } else {
                                    fold_in(&mut acc, run_sum, Held::Value(run_sum.last), None, None);
                                    sub = r_hi;
                                }
                            }
                            cursor = src_first + i64::from(r_hi);
                            rpos += 1;
                        }
                    }
                    if !any_present {
                        continue;
                    }
                    if cursor < fine_hi {
                        fold_in(&mut acc, absent, Held::Absent, None, None);
                    }
                    if !shown_only || has_content(&acc.0) {
                        push_run(&mut key_runs, &mut full_sums, local, local + 1, acc.0);
                        if needs_extra(&acc.0, &acc.1, &acc.2, &acc.3) {
                            push_extra(&mut extras, key, local, local + 1, acc.1, acc.2, acc.3);
                        }
                    }
                }
                if !key_runs.is_empty() {
                    ordered.push((key, key_runs));
                }
            }

            out.push((chunk_start, Arc::new(Self::freeze_ordered(&mut compressor, chunk_len, recorded, ordered, full_sums, extras))));
            chunk_start = chunk_end;
        }
        out
    }
}

#[derive(Clone, Debug)]
struct ChunkSlice {
    chunk: Arc<ClosedChunk>,
    skip: u8,
    take: u8,
}

#[derive(Clone, Debug, Default)]
pub struct ClosedBuckets {
    len: usize,
    slices: Vec<ChunkSlice>,
}

impl ClosedBuckets {
    pub fn from_slices(slices: Vec<(Arc<ClosedChunk>, u8, u8)>) -> Self {
        let mut len = 0usize;
        let mut kept = Vec::with_capacity(slices.len());
        for (chunk, skip, take) in slices {
            if take == 0 {
                continue;
            }
            debug_assert!(usize::from(skip) + usize::from(take) <= chunk.len());
            len += usize::from(take);
            kept.push(ChunkSlice { chunk, skip, take });
        }
        Self { len, slices: kept }
    }

    pub fn from_maps(maps: Vec<BTreeMap<u64, Bucket>>) -> Self {
        let mut slices = Vec::new();
        for piece in maps.chunks(CHUNK_BUCKETS) {
            let chunk = Arc::new(ClosedChunk::from_maps(piece));
            let take = chunk.len;
            slices.push((chunk, 0, take));
        }
        Self::from_slices(slices)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn locate(&self, index: usize) -> Option<(&ClosedChunk, u8)> {
        if index >= self.len {
            return None;
        }
        let mut offset = index;
        for slice in &self.slices {
            let take = usize::from(slice.take);
            if offset < take {
                return Some((&slice.chunk, slice.skip + offset as u8));
            }
            offset -= take;
        }
        None
    }

    pub fn sum_at(&self, index: usize, key: u64) -> Option<Sum> {
        let (chunk, local) = self.locate(index)?;
        chunk.sum_at(local, key)
    }

    pub fn recorded_at(&self, index: usize) -> Option<&Bucket> {
        let (chunk, local) = self.locate(index)?;
        chunk.recorded_at(local)
    }

    pub fn bucket_at(&self, index: usize, key: u64) -> Option<Bucket> {
        let (chunk, local) = self.locate(index)?;
        chunk.bucket_at(local, key)
    }

    pub fn to_map(&self, index: usize) -> BTreeMap<u64, Bucket> {
        match self.locate(index) {
            Some((chunk, local)) => chunk.to_map(local),
            None => BTreeMap::new(),
        }
    }

    pub fn for_each_in_bucket(&self, index: usize, mut f: impl FnMut(u64, Bucket)) {
        let Some((chunk, local)) = self.locate(index) else {
            return;
        };
        if let Some(rec) = chunk.recorded_at(local) {
            f(RECORDED, rec.clone());
        }
        let data = chunk.data();
        for (idx, &key) in data.keys.iter().enumerate() {
            let runs = &data.runs[data.offsets[idx] as usize..data.offsets[idx + 1] as usize];
            let pos = runs.partition_point(|r| r.end <= local);
            if let Some(run) = runs.get(pos).filter(|r| r.start <= local && local < r.end) {
                let sum = run.to_sum(&data.full_sums);
                let bucket = match chunk.extra_at(local, key) {
                    Some(extra) => Bucket { sum, end: extra.end_held.clone(), reason: extra.reason.clone(), dark: extra.dark.clone() },
                    None => Bucket { sum, end: Held::Value(sum.last), reason: None, dark: None },
                };
                f(key, bucket);
            }
        }
    }

    pub fn for_each_slice(&self, mut f: impl FnMut(usize, &ClosedChunk, u8, u8)) {
        let mut base = 0usize;
        for slice in &self.slices {
            f(base, &slice.chunk, slice.skip, slice.take);
            base += usize::from(slice.take);
        }
    }

    pub fn keys_in(&self, out: &mut BTreeSet<u64>) {
        for slice in &self.slices {
            slice.chunk.keys_in_range(slice.skip, slice.skip + slice.take, out);
        }
    }

    pub fn total_entries(&self) -> u64 {
        self.slices.iter().map(|s| s.chunk.count_entries_in_range(s.skip, s.skip + s.take)).sum()
    }

    pub fn bytes(&self) -> usize {
        self.slices.capacity() * std::mem::size_of::<ChunkSlice>() + self.slices.iter().map(|s| s.chunk.bytes()).sum::<usize>()
    }
}
