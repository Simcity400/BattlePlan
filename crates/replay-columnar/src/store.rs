
use crate::{
    invalid,
    manifest::Status,
    state::{Cell, Kind},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    io,
    sync::{Arc, atomic::Ordering},
};

static ZSTD_STORE: engine_allocation::zstd::Holder = engine_allocation::zstd::Holder::new("zstd: columnar store");

thread_local! {
    static ZSTD_COMP: RefCell<Option<engine_allocation::zstd::Compressor>> = const { RefCell::new(None) };
    static ZSTD_DECOMP: RefCell<Option<engine_allocation::zstd::Decompressor>> = const { RefCell::new(None) };
}

fn new_store_compressor() -> Option<engine_allocation::zstd::Compressor> {
    let mut c = engine_allocation::zstd::Compressor::new(&ZSTD_STORE, 1).ok()?;
    let _ = c.cap_window(1, 15);
    Some(c)
}

fn compress_store_with(c: &mut engine_allocation::zstd::Compressor, raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() > (256 << 10) {
        let mut out = Vec::with_capacity((raw.len() / 8).clamp(16 << 10, 256 << 10));
        c.compress_stream(raw, &mut out).ok()?;
        return Some(out);
    }
    let mut out = Vec::with_capacity(engine_allocation::zstd::bound(raw.len()));
    c.compress_append(raw, &mut out).ok()?;
    Some(out)
}

fn store_zstd_compress(raw: &[u8]) -> Option<Vec<u8>> {
    let kept = ZSTD_COMP.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = new_store_compressor();
        }
        compress_store_with(held.as_mut()?, raw)
    });
    match kept.ok().flatten() {
        Some(done) => Some(done),
        None => compress_store_with(&mut new_store_compressor()?, raw),
    }
}

fn store_zstd_decompress(stored: &[u8], raw_len: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    store_zstd_decompress_into(stored, raw_len, &mut out)?;
    Some(out)
}

fn store_zstd_decompress_into(stored: &[u8], raw_len: usize, out: &mut Vec<u8>) -> Option<()> {
    out.clear();
    out.reserve(raw_len);
    let kept = ZSTD_DECOMP.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = engine_allocation::zstd::Decompressor::new(&ZSTD_STORE).ok();
        }
        held.as_mut()?.decompress_append(stored, out).ok()?;
        Some(())
    });
    match kept.ok().flatten() {
        Some(()) => Some(()),
        None => {
            let mut d = engine_allocation::zstd::Decompressor::new(&ZSTD_STORE).ok()?;
            d.decompress_append(stored, out).ok()?;
            Some(())
        }
    }
}

pub mod journal;
pub mod lent;

pub const PAGE: usize = 1024;

pub const SLOTS: u32 = u32::MAX;

pub const STRINGS: u32 = u32::MAX;

pub fn past_slots(table: impl std::fmt::Display) -> io::Error {
    invalid(format!("{table}: more than 4,294,967,295 rows, the format's slot width"))
}

const fn valid_slot(slot: u32) -> bool {
    slot < SLOTS
}

fn slot_at(word: usize, bit: u32) -> Option<u32> {
    word.checked_mul(64).and_then(|first| first.checked_add(bit as usize)).and_then(|slot| u32::try_from(slot).ok()).filter(|&slot| valid_slot(slot))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flags(Vec<u64>);

impl Flags {
    #[inline]
    pub fn get(&self, slot: u32) -> bool {
        self.0.get(slot as usize / 64).is_some_and(|word| word >> (slot % 64) & 1 == 1)
    }

    #[inline]
    pub(crate) fn set(&mut self, slot: u32) {
        let word = slot as usize / 64;
        if word >= self.0.len() {
            reserve_tight(&mut self.0, word + 1, "store: bits grown");
            self.0.resize(word + 1, 0);
        }
        self.0[word] |= 1 << (slot % 64);
    }

    #[inline]
    pub(crate) fn clear(&mut self, slot: u32) {
        if let Some(word) = self.0.get_mut(slot as usize / 64) {
            *word &= !(1 << (slot % 64));
        }
    }

    #[inline]
    pub(crate) fn put(&mut self, slot: u32, value: bool) {
        if value { self.set(slot) } else { self.clear(slot) }
    }

    pub fn words(&self) -> &[u64] {
        &self.0
    }

    fn all(&self, from: u32, to: u32) -> bool {
        (from..to).step_by(64).all(|start| {
            let index = start as usize / 64;
            let base = index as u32 * 64;
            let mut wanted = u64::MAX << (start - base);
            if to - base < 64 {
                wanted &= (1_u64 << (to - base)) - 1;
            }
            self.0.get(index).is_some_and(|word| word & wanted == wanted)
        })
    }

    fn clear_range(&mut self, from: u32, to: u32) {
        let last = (to as usize).div_ceil(64).min(self.0.len());
        for index in from as usize / 64..last {
            let base = index as u32 * 64;
            let mut cleared = u64::MAX;
            if base < from {
                cleared &= u64::MAX << (from - base);
            }
            if to - base < 64 {
                cleared &= (1_u64 << (to - base)) - 1;
            }
            self.0[index] &= !cleared;
        }
    }

    pub(crate) fn include(&mut self, other: &Self, from: u32, to: u32) {
        let last = (to as usize).div_ceil(64).min(other.0.len());
        if last > self.0.len() {
            reserve_tight(&mut self.0, last, "store: bits grown");
            self.0.resize(last, 0);
        }
        for index in from as usize / 64..last {
            let base = index as u32 * 64;
            let mut word = other.0[index];
            if base < from {
                word &= u64::MAX << (from - base);
            }
            if to - base < 64 {
                word &= (1_u64 << (to - base)) - 1;
            }
            self.0[index] |= word;
        }
    }

    pub fn ones(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().enumerate().flat_map(|(index, &word)| {
            let mut rest = word;
            std::iter::from_fn(move || {
                (rest != 0).then(|| {
                    let bit = rest.trailing_zeros();
                    rest &= rest - 1;
                    index as u32 * 64 + bit
                })
            })
        })
    }

    pub fn count(&self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    fn bytes(&self) -> usize {
        self.0.capacity() * 8
    }

    fn truncate(&mut self, slots: usize) {
        let words = slots.div_ceil(64);
        if self.0.len() >= words {
            self.0.truncate(words);
            shrink_loose(&mut self.0);
            if slots % 64 != 0
                && let Some(last) = self.0.last_mut()
            {
                *last &= (1 << (slots % 64)) - 1;
            }
        }
    }

    fn trim_zeros(&mut self) {
        let words = self.0.iter().rposition(|&word| word != 0).map_or(0, |last| last + 1);
        self.0.truncate(words);
        shrink_loose(&mut self.0);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    base: u64,
    words: std::collections::VecDeque<u64>,
}

impl Listed {
    #[inline]
    pub fn get(&self, ordinal: u64) -> bool {
        ordinal >= self.base && usize::try_from((ordinal - self.base) / 64).ok().and_then(|word| self.words.get(word)).is_some_and(|word| word >> (ordinal % 64) & 1 == 1)
    }

    pub fn append(&mut self, ordinal: u64) {
        if self.words.is_empty() {
            self.base = ordinal / 64 * 64;
        }
        assert!(ordinal >= self.base, "a log's rows are listed in ordinal order");
        let word = ((ordinal - self.base) / 64) as usize;
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        self.words[word] |= 1 << (ordinal % 64);
    }

    fn end(&self) -> u64 {
        self.base.saturating_add(self.words.len() as u64 * 64)
    }

    pub fn clear(&mut self, ordinal: u64) {
        self.clear_range(ordinal, ordinal.saturating_add(1));
    }

    pub fn clear_range(&mut self, from: u64, to: u64) {
        let (from, to) = (from.max(self.base), to.min(self.end()));
        let mut at = from;
        while at < to {
            let word = ((at - self.base) / 64) as usize;
            let start = at % 64;
            let end = (to - (at - start)).min(64);
            let mask = if end == 64 { u64::MAX << start } else { (u64::MAX << start) & ((1 << end) - 1) };
            self.words[word] &= !mask;
            at += end - start;
        }
        while self.words.front() == Some(&0) {
            self.words.pop_front();
            self.base = self.base.saturating_add(64);
        }
        while self.words.back() == Some(&0) {
            self.words.pop_back();
        }
        if self.words.is_empty() {
            self.base = 0;
        }
        if self.words.len() * 4 < self.words.capacity() && self.words.capacity() > 64 {
            self.words.shrink_to_fit();
        }
    }

    pub fn all(&self, from: u64, to: u64) -> bool {
        from >= to || from >= self.base && to <= self.end() && {
            let mut at = from;
            let mut every = true;
            while at < to && every {
                let word = self.words[((at - self.base) / 64) as usize];
                let start = at % 64;
                let end = (to - (at - start)).min(64);
                let mask = if end == 64 { u64::MAX << start } else { (u64::MAX << start) & ((1 << end) - 1) };
                every = word & mask == mask;
                at += end - start;
            }
            every
        }
    }

    pub fn lowest(&self) -> Option<u64> {
        self.words.front().map(|word| self.base + u64::from(word.trailing_zeros()))
    }

    pub fn ones(&self) -> impl Iterator<Item = u64> + '_ {
        self.words.iter().enumerate().flat_map(|(index, &word)| {
            let base = self.base + index as u64 * 64;
            let mut rest = word;
            std::iter::from_fn(move || {
                (rest != 0).then(|| {
                    let bit = rest.trailing_zeros();
                    rest &= rest - 1;
                    base + u64::from(bit)
                })
            })
        })
    }

    pub fn len(&self) -> usize {
        self.words.iter().map(|word| word.count_ones() as usize).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.words.capacity() * 8
    }
}

const GIVEN_HOT_LIMIT: usize = 4_096;
const GIVEN_CHUNK_RANGES: usize = 4_096;

fn put_u128_varint(out: &mut Vec<u8>, mut value: u128) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn get_u128_varint(bytes: &[u8], at: &mut usize) -> io::Result<u128> {
    let mut value = 0u128;
    let mut shift = 0u32;
    loop {
        let byte = *bytes.get(*at).ok_or_else(|| invalid("Given range ends inside a varint"))?;
        *at += 1;
        let part = u128::from(byte & 0x7f);
        if shift >= 128 || (shift == 126 && part > 3) {
            return Err(invalid("Given range varint overflows u128"));
        }
        value |= part << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
}

const FILTERED_KEYS: u64 = 8 * GIVEN_CHUNK_RANGES as u64;
const KEYS_A_FILTER_WORD: u64 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyFilter(Vec<u64>);

impl KeyFilter {
    fn of(ranges: &[(u128, u128)]) -> Option<Self> {
        let keys = ranges.iter().try_fold(0_u64, |keys, &(start, end)| keys.checked_add(u64::try_from(end - start).ok()?)?.checked_add(1)).filter(|&keys| keys <= FILTERED_KEYS)?;
        let mut filter = Self(vec![0; (keys / KEYS_A_FILTER_WORD + 1) as usize]);
        for &(start, end) in ranges {
            for key in start..=end {
                let (word, bits) = filter.place(key);
                filter.0[word] |= bits;
            }
        }
        Some(filter)
    }

    fn place(&self, key: u128) -> (usize, u64) {
        let mixed = u128::from(key as u64 ^ 0x9e37_79b9_7f4a_7c15) * u128::from((key >> 64) as u64 ^ 0xd6e8_feb8_6659_fd93);
        let hash = (mixed as u64 ^ (mixed >> 64) as u64).wrapping_mul(0xff51_afd7_ed55_8ccd);
        let word = ((hash >> 32) * self.0.len() as u64) >> 32;
        let bits = (0..4).fold(0, |bits, at| bits | 1 << (hash >> (6 * at) & 63));
        (word as usize, bits)
    }

    fn may_hold(&self, key: u128) -> bool {
        let (word, bits) = self.place(key);
        self.0[word] & bits == bits
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GivenChunk {
    min: u128,
    max: u128,
    count: u32,
    raw_len: u32,
    compressed: Vec<u8>,
    filter: Option<KeyFilter>,
}

impl GivenChunk {
    fn from_sorted(ranges: &[(u128, u128)]) -> Self {
        debug_assert!(!ranges.is_empty());
        let mut raw = Vec::with_capacity(ranges.len() * 4);
        let mut prev_end = 0u128;
        for (i, &(start, end)) in ranges.iter().enumerate() {
            if i == 0 {
                put_u128_varint(&mut raw, start);
            } else {
                put_u128_varint(&mut raw, start - prev_end - 1);
            }
            put_u128_varint(&mut raw, end - start);
            prev_end = end;
        }
        let raw_len = u32::try_from(raw.len()).expect("given chunk fits u32");
        let mut compressed = match store_zstd_compress(&raw) {
            Some(c) if c.len() < raw.len() => c,
            _ => raw,
        };
        compressed.shrink_to_fit();
        Self {
            min: ranges[0].0,
            max: ranges[ranges.len() - 1].1,
            count: u32::try_from(ranges.len()).expect("given chunk count fits u32"),
            raw_len,
            compressed,
            filter: KeyFilter::of(ranges),
        }
    }

    fn decompress(&self) -> io::Result<Vec<u8>> {
        let raw_len = self.raw_len as usize;
        if self.compressed.len() == raw_len {
            return Ok(self.compressed.clone());
        }
        store_zstd_decompress(&self.compressed, raw_len).ok_or_else(|| invalid("Given chunk failed to decompress"))
    }

    fn decode_into(&self, out: &mut Vec<(u128, u128)>) -> io::Result<()> {
        let raw = self.decompress()?;
        let mut at = 0usize;
        let mut prev_end = 0u128;
        out.reserve(self.count as usize);
        for i in 0..self.count {
            let delta = get_u128_varint(&raw, &mut at)?;
            let start = if i == 0 { delta } else { prev_end.checked_add(1).and_then(|v| v.checked_add(delta)).ok_or_else(|| invalid("Given chunk start overflows"))? };
            let span = get_u128_varint(&raw, &mut at)?;
            let end = start.checked_add(span).ok_or_else(|| invalid("Given chunk end overflows"))?;
            out.push((start, end));
            prev_end = end;
        }
        Ok(())
    }

    fn holds(&self, key: u128) -> bool {
        if key < self.min || key > self.max || self.filter.as_ref().is_some_and(|filter| !filter.may_hold(key)) {
            return false;
        }
        let Ok(raw) = self.decompress() else { return false };
        let mut at = 0usize;
        let mut prev_end = 0u128;
        for i in 0..self.count {
            let Ok(delta) = get_u128_varint(&raw, &mut at) else { return false };
            let start = if i == 0 { delta } else { prev_end.saturating_add(1).saturating_add(delta) };
            let Ok(span) = get_u128_varint(&raw, &mut at) else { return false };
            let end = start.saturating_add(span);
            if key < start {
                return false;
            }
            if key <= end {
                return true;
            }
            prev_end = end;
        }
        false
    }
}

fn coalesce_sorted(ranges: &mut Vec<(u128, u128)>) {
    if ranges.len() <= 1 {
        return;
    }
    ranges.sort_unstable_by_key(|&(start, _)| start);
    let mut write = 0usize;
    for read in 1..ranges.len() {
        let (start, end) = ranges[read];
        if start <= ranges[write].1.saturating_add(1) {
            if end > ranges[write].1 {
                ranges[write].1 = end;
            }
        } else {
            write += 1;
            ranges[write] = (start, end);
        }
    }
    ranges.truncate(write + 1);
}

#[derive(Clone, Debug, Default, Eq)]
pub struct Given {
    hot: BTreeMap<u128, u128>,
    cold: Vec<GivenChunk>,
}

impl PartialEq for Given {
    fn eq(&self, other: &Self) -> bool {
        if self.cold.is_empty() && other.cold.is_empty() {
            return self.hot == other.hot;
        }
        self.ranges() == other.ranges()
    }
}

impl Given {
    pub fn bytes(&self) -> usize {
        let cold: usize = self.cold.iter().map(|chunk| chunk.compressed.capacity() + chunk.filter.as_ref().map_or(0, |filter| filter.0.capacity() * size_of::<u64>())).sum();
        self.hot.len() * size_of::<(u128, u128)>() + self.cold.capacity() * size_of::<GivenChunk>() + cold
    }

    pub fn holds(&self, key: u128) -> bool {
        if self.hot.range(..=key).next_back().is_some_and(|(_, &end)| key <= end) {
            return true;
        }
        if self.cold.is_empty() || key < self.cold[0].min || key > self.cold[self.cold.len() - 1].max {
            return false;
        }
        let idx = self.cold.partition_point(|chunk| chunk.min <= key);
        if idx == 0 {
            return false;
        }
        self.cold[idx - 1].holds(key)
    }

    pub fn add(&mut self, key: u128) {
        let before = self.hot.range(..=key).next_back().map(|(&start, &end)| (start, end)).filter(|&(_, end)| end.checked_add(1) == Some(key) || key <= end);
        if let Some((_, end)) = before
            && key <= end
        {
            return;
        }
        let after = key.checked_add(1).and_then(|next| self.hot.get(&next).map(|&end| (next, end)));
        match (before, after) {
            (Some((start, _)), Some((next, end))) => {
                self.hot.remove(&next);
                self.hot.insert(start, end);
            }
            (Some((start, _)), None) => {
                self.hot.insert(start, key);
            }
            (None, Some((next, end))) => {
                self.hot.remove(&next);
                self.hot.insert(key, end);
            }
            (None, None) => {
                self.hot.insert(key, key);
            }
        }
        if self.hot.len() >= GIVEN_HOT_LIMIT {
            self.compact_hot();
        }
    }

    fn compact_hot(&mut self) {
        if self.hot.is_empty() {
            return;
        }
        let hot_min = *self.hot.first_key_value().expect("non-empty").0;
        let hot_max = *self.hot.last_key_value().expect("non-empty").1;
        if self.cold.is_empty() || self.cold[self.cold.len() - 1].max.saturating_add(1) < hot_min {
            let drained: Vec<(u128, u128)> = std::mem::take(&mut self.hot).into_iter().collect();
            for chunk in drained.chunks(GIVEN_CHUNK_RANGES) {
                self.cold.push(GivenChunk::from_sorted(chunk));
            }
            return;
        }
        let lo = self.cold.partition_point(|chunk| chunk.max.saturating_add(1) < hot_min);
        let hi = self.cold.partition_point(|chunk| chunk.min <= hot_max.saturating_add(1));
        let mut merged = Vec::with_capacity(self.hot.len() + (hi - lo) * GIVEN_CHUNK_RANGES);
        for chunk in &self.cold[lo..hi] {
            let _ = chunk.decode_into(&mut merged);
        }
        merged.extend(std::mem::take(&mut self.hot));
        coalesce_sorted(&mut merged);
        let replacement: Vec<GivenChunk> = merged.chunks(GIVEN_CHUNK_RANGES).map(GivenChunk::from_sorted).collect();
        self.cold.splice(lo..hi, replacement);
    }

    pub fn ranges(&self) -> Vec<(u128, u128)> {
        if self.cold.is_empty() {
            return self.hot.iter().map(|(&start, &end)| (start, end)).collect();
        }
        let mut all = Vec::with_capacity(self.hot.len() + self.cold.iter().map(|c| c.count as usize).sum::<usize>());
        for chunk in &self.cold {
            let _ = chunk.decode_into(&mut all);
        }
        all.extend(self.hot.iter().map(|(&start, &end)| (start, end)));
        coalesce_sorted(&mut all);
        all
    }

    pub fn len(&self) -> usize {
        if self.cold.is_empty() {
            self.hot.len()
        } else {
            self.ranges().len()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.hot.is_empty() && self.cold.is_empty()
    }

    pub fn hold_range(&mut self, start: u128, end: u128) {
        self.hot.insert(start, end);
        if self.hot.len() >= GIVEN_HOT_LIMIT {
            self.compact_hot();
        }
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        use crate::unit::put_varint;
        put_varint(out, self.cold.len() as u64);
        for chunk in &self.cold {
            put_u128_varint(out, chunk.min);
            put_u128_varint(out, chunk.max - chunk.min);
            put_varint(out, u64::from(chunk.count));
            put_varint(out, u64::from(chunk.raw_len));
            put_varint(out, chunk.compressed.len() as u64);
            out.extend_from_slice(&chunk.compressed);
        }
        put_varint(out, self.hot.len() as u64);
        let mut prev_start = 0u128;
        for (i, (&start, &end)) in self.hot.iter().enumerate() {
            if i == 0 {
                put_u128_varint(out, start);
            } else {
                put_u128_varint(out, start - prev_start);
            }
            put_u128_varint(out, end.saturating_sub(start));
            prev_start = start;
        }
    }

    pub fn decode(bytes: &[u8], at: &mut usize) -> io::Result<Self> {
        use crate::unit::get_varint;
        let cold_count = get_varint(bytes, at)? as usize;
        if cold_count > bytes.len().saturating_sub(*at) {
            return Err(invalid("Adapter state counts more given chunks than it holds"));
        }
        let mut cold = Vec::with_capacity(cold_count);
        for _ in 0..cold_count {
            let min = get_u128_varint(bytes, at)?;
            let span = get_u128_varint(bytes, at)?;
            let max = min.checked_add(span).ok_or_else(|| invalid("Given chunk max overflows"))?;
            let count = u32::try_from(get_varint(bytes, at)?).map_err(|_| invalid("Given chunk count overflows"))?;
            let raw_len = u32::try_from(get_varint(bytes, at)?).map_err(|_| invalid("Given chunk raw_len overflows"))?;
            let len = get_varint(bytes, at)? as usize;
            let raw = bytes.get(*at..at.saturating_add(len)).ok_or_else(|| invalid("Adapter state ends inside a given chunk"))?;
            *at += len;
            let mut chunk = GivenChunk { min, max, count, raw_len, compressed: raw.to_vec(), filter: None };
            let mut ranges = Vec::new();
            if chunk.decode_into(&mut ranges).is_ok() {
                chunk.filter = KeyFilter::of(&ranges);
            }
            cold.push(chunk);
        }
        let hot_count = get_varint(bytes, at)? as usize;
        if hot_count > bytes.len().saturating_sub(*at) {
            return Err(invalid("Adapter state counts more hot given ranges than it holds"));
        }
        let mut hot = BTreeMap::new();
        let mut prev_start = 0u128;
        for i in 0..hot_count {
            let delta = get_u128_varint(bytes, at)?;
            let start = if i == 0 { delta } else { prev_start.checked_add(delta).ok_or_else(|| invalid("Given hot start overflows"))? };
            let span = get_u128_varint(bytes, at)?;
            let end = start.checked_add(span).ok_or_else(|| invalid("Given hot end overflows"))?;
            hot.insert(start, end);
            prev_start = start;
        }
        Ok(Self { hot, cold })
    }
}

pub(crate) fn label(name: &str) -> engine_allocation::labels::Scope {
    use engine_allocation::labels;
    labels::enter(labels::owner(name), labels::Kind::Operator)
}

pub const KEPT_LABEL: &str = "store: kept cells";

#[inline]
fn log_push<T>(held: &mut Vec<T>, value: T) {
    if held.len() == held.capacity() {
        let _label = label("hour log");
        held.push(value);
    } else {
        held.push(value);
    }
}

fn reserve_tight<T>(held: &mut Vec<T>, wanted: usize, what: &str) {
    if held.capacity() < wanted {
        let _label = label(what);
        let room = wanted + (wanted / 16).max(4096 / size_of::<T>().max(1));
        held.reserve_exact(room - held.len());
    }
}

fn shrink_loose<T>(held: &mut Vec<T>) {
    let keep = held.len() + held.len() / 16;
    if held.capacity() > keep + 4096 / size_of::<T>().max(1) {
        held.shrink_to(keep);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Narrow {
    width: u8,
    signed: bool,
    bytes: Vec<u8>,
}

#[inline]
fn width_of(bits: u64, signed: bool) -> u8 {
    if signed {
        let value = bits as i64;
        if value == 0 {
            0
        } else if i64::from(value as i8) == value {
            1
        } else if i64::from(value as i16) == value {
            2
        } else if i64::from(value as i32) == value {
            4
        } else {
            8
        }
    } else if bits == 0 {
        0
    } else if bits <= u64::from(u8::MAX) {
        1
    } else if bits <= u64::from(u16::MAX) {
        2
    } else if bits <= u64::from(u32::MAX) {
        4
    } else {
        8
    }
}

impl Narrow {
    pub fn new(signed: bool) -> Self {
        Self { width: 0, signed, bytes: Vec::new() }
    }

    pub fn width(&self) -> u8 {
        self.width
    }

    #[inline]
    pub fn get(&self, slot: u32) -> u64 {
        let at = slot as usize;
        let bytes = &self.bytes;
        match self.width {
            0 => 0,
            1 => {
                let byte = bytes.get(at).copied().unwrap_or(0);
                if self.signed { byte as i8 as i64 as u64 } else { u64::from(byte) }
            }
            2 => {
                let Some(held) = bytes.get(at * 2..at * 2 + 2) else { return 0 };
                let value = u16::from_le_bytes([held[0], held[1]]);
                if self.signed { value as i16 as i64 as u64 } else { u64::from(value) }
            }
            4 => {
                let Some(held) = bytes.get(at * 4..at * 4 + 4) else { return 0 };
                let value = u32::from_le_bytes(held.try_into().expect("four bytes"));
                if self.signed { value as i32 as i64 as u64 } else { u64::from(value) }
            }
            _ => {
                let Some(held) = bytes.get(at * 8..at * 8 + 8) else { return 0 };
                u64::from_le_bytes(held.try_into().expect("eight bytes"))
            }
        }
    }

    pub fn grow(&mut self, slots: usize) {
        let wanted = slots * self.width as usize;
        if self.bytes.len() < wanted {
            reserve_tight(&mut self.bytes, wanted, "store: cells grown");
            self.bytes.resize(wanted, 0);
        }
    }

    fn widen(&mut self, width: u8, slots: usize) {
        let _label = label("store: cells widened");
        let old = std::mem::replace(self, Self { width, signed: self.signed, bytes: vec![0; slots * width as usize] });
        let count = if old.width == 0 { 0 } else { old.bytes.len() / old.width as usize };
        for slot in 0..count as u32 {
            let bits = old.get(slot);
            if bits != 0 {
                self.store(slot, bits);
            }
        }
    }

    #[inline]
    fn store(&mut self, slot: u32, bits: u64) {
        let at = slot as usize;
        match self.width {
            0 => {}
            1 => self.bytes[at] = bits as u8,
            2 => self.bytes[at * 2..at * 2 + 2].copy_from_slice(&(bits as u16).to_le_bytes()),
            4 => self.bytes[at * 4..at * 4 + 4].copy_from_slice(&(bits as u32).to_le_bytes()),
            _ => self.bytes[at * 8..at * 8 + 8].copy_from_slice(&bits.to_le_bytes()),
        }
    }

    #[inline]
    pub fn set(&mut self, slot: u32, bits: u64, slots: usize) {
        let needed = width_of(bits, self.signed);
        if needed > self.width {
            self.widen(needed, slots);
        } else {
            self.grow(slots);
        }
        self.store(slot, bits);
    }

    pub fn narrow(&mut self, slots: usize) {
        let needed = (0..slots as u32).map(|slot| width_of(self.get(slot), self.signed)).max().unwrap_or(0);
        if needed < self.width {
            let mut narrowed = Self { width: needed, signed: self.signed, bytes: vec![0; slots * needed as usize] };
            for slot in 0..slots as u32 {
                narrowed.store(slot, self.get(slot));
            }
            *self = narrowed;
        }
    }

    pub fn signed(&self) -> bool {
        self.signed
    }

    fn zero_range(&mut self, from: u32, to: u32) {
        let width = self.width as usize;
        let end = (to as usize * width).min(self.bytes.len());
        let start = (from as usize * width).min(end);
        self.bytes[start..end].fill(0);
    }

    pub(crate) fn cells_mut(&mut self, slots: usize) -> &mut [u8] {
        self.grow(slots);
        &mut self.bytes[..slots * self.width as usize]
    }

    pub(crate) fn hold(&mut self, bits: u64, slots: usize) {
        let needed = width_of(bits, self.signed);
        if needed > self.width {
            self.widen(needed, slots);
        }
    }

    pub fn bytes(&self) -> usize {
        self.bytes.capacity()
    }

    pub fn used(&self) -> usize {
        self.bytes.len()
    }

    fn truncate(&mut self, slots: usize) {
        self.bytes.truncate(slots * self.width as usize);
        shrink_loose(&mut self.bytes);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListPolicy {
    pub room_eighths: u32,
    pub slack_sixteenths: u32,
}

impl ListPolicy {
    pub const ROOMY: Self = Self { room_eighths: 1, slack_sixteenths: 4 };
    pub const TIGHT: Self = Self { room_eighths: 0, slack_sixteenths: 1 };
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListPage {
    spans: Vec<Span>,
    segments: Vec<Vec<u8>>,
    abandoned: u32,
    held: usize,
}

const SEGMENT: usize = 1 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Span {
    segment: u32,
    start: u32,
    length: u32,
    room: u32,
}

impl ListPage {
    #[inline]
    fn get(&self, offset: usize) -> &[u8] {
        match self.spans.get(offset) {
            Some(span) if span.length > 0 => &self.segments[span.segment as usize][span.start as usize..(span.start + span.length) as usize],
            _ => &[],
        }
    }

    #[inline]
    fn get_mut(&mut self, offset: usize) -> &mut [u8] {
        match self.spans.get(offset) {
            Some(span) if span.length > 0 => &mut self.segments[span.segment as usize][span.start as usize..(span.start + span.length) as usize],
            _ => &mut [],
        }
    }

    fn set(&mut self, offset: usize, cell: &[u8], policy: ListPolicy) -> io::Result<()> {
        if self.spans.len() <= offset {
            self.spans.resize(offset + 1, Span::default());
        }
        let span = self.spans[offset];
        if cell.len() <= span.room as usize {
            if !cell.is_empty() {
                self.segments[span.segment as usize][span.start as usize..span.start as usize + cell.len()].copy_from_slice(cell);
            }
            self.spans[offset].length = cell.len() as u32;
            return Ok(());
        }
        let room = if span.room == 0 { cell.len() } else { cell.len() + cell.len() * policy.room_eighths as usize / 8 };
        self.abandoned += span.room;
        let fits = self.segments.last().is_some_and(|last| last.len() + room <= SEGMENT);
        if !fits {
            self.segments.push(Vec::new());
        }
        let segment = self.segments.len() - 1;
        let held = &mut self.segments[segment];
        let start = held.len();
        let end = u32::try_from(start + room).map_err(|_| invalid("A list segment passes 4 GiB"))?;
        self.spans[offset] = Span { segment: segment as u32, start: start as u32, length: cell.len() as u32, room: end - start as u32 };
        reserve_tight(held, end as usize, "store: list items grown");
        held.extend_from_slice(cell);
        held.resize(end as usize, 0);
        self.held += room;
        if self.abandoned as usize * 4 > self.held && self.held > 4096 {
            self.compact(policy);
        }
        Ok(())
    }

    fn fill(&mut self, cells: &[(u16, u32, u32)], bytes: &[u8]) -> io::Result<()> {
        let Some(&(last, ..)) = cells.last() else { return Ok(()) };
        if self.spans.len() <= usize::from(last) {
            self.spans.resize(usize::from(last) + 1, Span::default());
        }
        let mut at = 0;
        while at < cells.len() {
            let fits = |used: usize, length: u32| used == 0 || used + length as usize <= SEGMENT;
            let mut taken = 0_usize;
            let mut end = at;
            while end < cells.len() && fits(taken, cells[end].2) {
                taken += cells[end].2 as usize;
                end += 1;
            }
            let appends = self.segments.last().is_some_and(|held| held.len() + taken <= SEGMENT);
            if !appends {
                self.segments.push(Vec::new());
            }
            let segment = self.segments.len() - 1;
            let held = &mut self.segments[segment];
            reserve_tight(held, held.len() + taken, "store: list items grown");
            for &(offset, start, length) in &cells[at..end] {
                let span = &mut self.spans[usize::from(offset)];
                if span.room != 0 || span.length != 0 {
                    return Err(invalid("A list cell is filled twice"));
                }
                let begin = u32::try_from(held.len()).map_err(|_| invalid("A list segment passes 4 GiB"))?;
                let cell = bytes.get(start as usize..(start + length) as usize).ok_or_else(|| invalid("A list cell passes its bytes"))?;
                held.extend_from_slice(cell);
                *span = Span { segment: segment as u32, start: begin, length, room: length };
            }
            self.held += taken;
            at = end;
        }
        Ok(())
    }

    fn compact(&mut self, policy: ListPolicy) {
        if policy.room_eighths == 0 {
            for span in &mut self.spans {
                span.room = span.length;
            }
        }
        let mut order: Vec<u32> = (0..self.spans.len() as u32).filter(|&at| self.spans[at as usize].room != 0).collect();
        order.sort_unstable_by_key(|&at| (self.spans[at as usize].segment, self.spans[at as usize].start));
        let mut kept = vec![0_u32; self.segments.len()];
        for at in order {
            let span = self.spans[at as usize];
            let segment = span.segment as usize;
            let place = kept[segment];
            self.segments[segment].copy_within(span.start as usize..(span.start + span.length) as usize, place as usize);
            self.spans[at as usize].start = place;
            kept[segment] = place + span.room;
        }
        let mut renumbered = vec![u32::MAX; self.segments.len()];
        let mut next = 0_u32;
        for (segment, &used) in kept.iter().enumerate() {
            if used > 0 {
                renumbered[segment] = next;
                next += 1;
            }
        }
        for span in &mut self.spans {
            if span.room == 0 {
                *span = Span { length: span.length, ..Span::default() };
            } else {
                span.segment = renumbered[span.segment as usize];
            }
        }
        let segments = std::mem::take(&mut self.segments);
        self.held = 0;
        for (mut held, used) in segments.into_iter().zip(kept) {
            if used == 0 {
                continue;
            }
            held.truncate(used as usize);
            let keep = held.len() + held.len() * policy.slack_sixteenths as usize / 16;
            if held.capacity() > keep + 4096 {
                let _label = label("store: list items compacted");
                held.shrink_to(keep);
            }
            self.held += held.len();
            self.segments.push(held);
        }
        self.abandoned = 0;
    }

    fn truncate(&mut self, offset: usize, policy: ListPolicy) {
        self.spans.truncate(offset);
        self.compact(policy);
    }

    fn holds(&self, offset: usize) -> bool {
        self.spans.len() > offset
    }

    fn bytes(&self) -> (usize, usize) {
        (
            self.spans.capacity() * size_of::<Span>() + self.segments.capacity() * size_of::<Vec<u8>>(),
            self.segments.iter().map(Vec::capacity).sum(),
        )
    }

    fn used(&self) -> usize {
        self.spans.iter().map(|span| span.length as usize).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnState {
    Number { kind: Kind, cells: Narrow, present: Option<Flags>, unrecorded: Option<Flags> },
    Bool { cells: Flags, unrecorded: Option<Flags> },
    Text { ids: Narrow, unrecorded: Option<Flags> },
    List { kind: Kind, pages: Vec<ListPage>, unrecorded: Option<Flags> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Unrecorded,
    Missing,
    Number(u64),
    Text(u32),
    List(&'a [u8]),
}

impl Value<'_> {
    fn owned_scalar(self) -> Value<'static> {
        match self {
            Value::Unrecorded => Value::Unrecorded,
            Value::Missing => Value::Missing,
            Value::Number(bits) => Value::Number(bits),
            Value::Text(id) => Value::Text(id),
            Value::List(_) => Value::Unrecorded,
        }
    }
}

fn signed(kind: Kind) -> bool {
    matches!(kind, Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64 | Kind::OptionalI32 | Kind::OptionalI64)
}

fn optional(kind: Kind) -> bool {
    matches!(kind, Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64)
}

pub fn item_width(kind: Kind) -> usize {
    match kind {
        Kind::U32List => 4,
        Kind::U64List => 8,
        _ => 1,
    }
}

#[inline]
fn at_width(kind: Kind, bits: u64) -> u64 {
    match kind {
        Kind::U8 => bits as u8 as u64,
        Kind::I8 => bits as i8 as i64 as u64,
        Kind::U16 => bits as u16 as u64,
        Kind::I16 => bits as i16 as i64 as u64,
        Kind::U32 | Kind::OptionalU32 => bits as u32 as u64,
        Kind::I32 | Kind::OptionalI32 => bits as i32 as i64 as u64,
        _ => bits,
    }
}

fn value_of<'a>(kind: Kind, cell: Cell<'a>, scratch: &'a mut Vec<u8>) -> io::Result<Value<'a>> {
    let number = |bits: u64| Ok(Value::Number(bits));
    match (kind, cell) {
        (Kind::U8, Cell::U8(value)) => number(value.into()),
        (Kind::I8, Cell::I8(value)) => number(value as i64 as u64),
        (Kind::U16, Cell::U16(value)) => number(value.into()),
        (Kind::I16, Cell::I16(value)) => number(value as i64 as u64),
        (Kind::U32, Cell::U32(value)) => number(value.into()),
        (Kind::I32, Cell::I32(value)) => number(value as i64 as u64),
        (Kind::U64, Cell::U64(value)) => number(value),
        (Kind::I64, Cell::I64(value)) => number(value as u64),
        (Kind::Bool, Cell::Bool(value)) => number(value.into()),
        (Kind::OptionalI32, Cell::OptionalI32(value)) => Ok(value.map_or(Value::Missing, |value| Value::Number(value as i64 as u64))),
        (Kind::OptionalU32, Cell::OptionalU32(value)) => Ok(value.map_or(Value::Missing, |value| Value::Number(value.into()))),
        (Kind::OptionalI64, Cell::OptionalI64(value)) => Ok(value.map_or(Value::Missing, |value| Value::Number(value as u64))),
        (Kind::OptionalU64, Cell::OptionalU64(value)) => Ok(value.map_or(Value::Missing, Value::Number)),
        (Kind::Bytes, Cell::Bytes(id)) => Ok(Value::Text(id)),
        (Kind::U32List, Cell::U32List(items)) => {
            scratch.clear();
            items.iter().for_each(|item| scratch.extend_from_slice(&item.to_le_bytes()));
            Ok(Value::List(scratch))
        }
        (Kind::U64List, Cell::U64List(items)) => {
            scratch.clear();
            items.iter().for_each(|item| scratch.extend_from_slice(&item.to_le_bytes()));
            Ok(Value::List(scratch))
        }
        (Kind::Opaque, Cell::Opaque(items)) => Ok(Value::List(items)),
        (kind, cell) => Err(invalid(format!("A {cell:?} cell for a {kind:?} column"))),
    }
}

impl ColumnState {
    fn new(kind: Kind) -> Self {
        match kind {
            Kind::Bool => Self::Bool { cells: Flags::default(), unrecorded: None },
            Kind::Bytes => Self::Text { ids: Narrow::new(false), unrecorded: None },
            Kind::U32List | Kind::U64List | Kind::Opaque => Self::List { kind, pages: Vec::new(), unrecorded: None },
            _ => Self::Number { kind, cells: Narrow::new(signed(kind)), present: optional(kind).then(Flags::default), unrecorded: None },
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Self::Number { kind, .. } | Self::List { kind, .. } => *kind,
            Self::Bool { .. } => Kind::Bool,
            Self::Text { .. } => Kind::Bytes,
        }
    }

    fn unrecorded(&self) -> Option<&Flags> {
        match self {
            Self::Number { unrecorded, .. } | Self::Bool { unrecorded, .. } | Self::Text { unrecorded, .. } | Self::List { unrecorded, .. } => {
                unrecorded.as_ref()
            }
        }
    }

    fn unrecorded_mut(&mut self) -> &mut Option<Flags> {
        match self {
            Self::Number { unrecorded, .. } | Self::Bool { unrecorded, .. } | Self::Text { unrecorded, .. } | Self::List { unrecorded, .. } => {
                unrecorded
            }
        }
    }

    pub fn recorded(&self, slot: u32) -> bool {
        self.unrecorded().is_none_or(|bits| !bits.get(slot))
    }

    #[inline]
    pub fn held(&self, slot: u32) -> Value<'_> {
        match self {
            Self::Number { cells, present, .. } => match present {
                Some(present) if !present.get(slot) => Value::Missing,
                _ => Value::Number(cells.get(slot)),
            },
            Self::Bool { cells, .. } => Value::Number(u64::from(cells.get(slot))),
            Self::Text { ids, .. } => Value::Text(ids.get(slot) as u32),
            Self::List { pages, .. } => Value::List(pages.get(slot as usize / PAGE).map_or(&[][..], |page| page.get(slot as usize % PAGE))),
        }
    }

    #[inline]
    pub fn value(&self, slot: u32) -> Value<'_> {
        if self.recorded(slot) { self.held(slot) } else { Value::Unrecorded }
    }

    fn put(&mut self, slot: u32, value: Value<'_>, slots: usize, policy: ListPolicy) -> io::Result<()> {
        match (&mut *self, value) {
            (Self::Number { cells, present, .. }, Value::Number(bits)) => {
                cells.set(slot, bits, slots);
                if let Some(present) = present {
                    present.set(slot);
                }
            }
            (Self::Number { cells, present: Some(present), .. }, Value::Missing) => {
                cells.set(slot, 0, slots);
                present.clear(slot);
            }
            (Self::Bool { cells, .. }, Value::Number(bits)) => cells.put(slot, bits != 0),
            (Self::Text { ids, .. }, Value::Text(id)) => ids.set(slot, u64::from(id), slots),
            (Self::List { pages, .. }, Value::List(bytes)) => {
                let page = slot as usize / PAGE;
                if pages.len() <= page {
                    pages.resize_with(page + 1, ListPage::default);
                }
                pages[page].set(slot as usize % PAGE, bytes, policy)?;
            }
            (_, value) => return Err(invalid(format!("A {value:?} value for a {:?} column", self.kind()))),
        }
        if let Some(bits) = self.unrecorded_mut() {
            bits.clear(slot);
        }
        Ok(())
    }

    fn release(&mut self, slot: u32, policy: ListPolicy) -> io::Result<()> {
        match self {
            Self::Number { cells, present, .. } => {
                if cells.width > 0 && (slot as usize + 1) * cells.width as usize <= cells.bytes.len() {
                    cells.store(slot, 0);
                }
                if let Some(present) = present {
                    present.clear(slot);
                }
            }
            Self::Bool { cells, .. } => cells.clear(slot),
            Self::Text { ids, .. } => {
                if ids.width > 0 && (slot as usize + 1) * ids.width as usize <= ids.bytes.len() {
                    ids.store(slot, 0);
                }
            }
            Self::List { pages, .. } => {
                if let Some(page) = pages.get_mut(slot as usize / PAGE)
                    && page.holds(slot as usize % PAGE)
                {
                    page.set(slot as usize % PAGE, &[], policy)?;
                }
            }
        }
        if let Some(bits) = self.unrecorded_mut() {
            bits.clear(slot);
        }
        Ok(())
    }

    fn release_range(&mut self, from: u32, to: u32, policy: ListPolicy) -> io::Result<()> {
        match self {
            Self::Number { cells, present, .. } => {
                cells.zero_range(from, to);
                if let Some(present) = present {
                    present.clear_range(from, to);
                }
            }
            Self::Bool { cells, .. } => cells.clear_range(from, to),
            Self::Text { ids, .. } => ids.zero_range(from, to),
            Self::List { .. } => {
                for slot in from..to {
                    self.release(slot, policy)?;
                }
            }
        }
        if let Some(bits) = self.unrecorded_mut() {
            bits.clear_range(from, to);
        }
        Ok(())
    }

    fn unrecord(&mut self, slot: u32) {
        self.unrecorded_mut().get_or_insert_with(Flags::default).set(slot);
    }

    fn move_cell(&mut self, old: u32, new: u32, slots: usize, policy: ListPolicy, scratch: &mut Vec<u8>) -> io::Result<()> {
        let recorded = self.recorded(old);
        match self {
            Self::Number { cells, present, .. } => {
                cells.store(new, cells.get(old));
                if let Some(present) = present {
                    present.put(new, present.get(old));
                }
            }
            Self::Bool { cells, .. } => cells.put(new, cells.get(old)),
            Self::Text { ids, .. } => ids.store(new, ids.get(old)),
            Self::List { pages, .. } => {
                scratch.clear();
                scratch.extend_from_slice(pages.get(old as usize / PAGE).map_or(&[][..], |page| page.get(old as usize % PAGE)));
                let page = new as usize / PAGE;
                if pages.len() <= page {
                    pages.resize_with(page + 1, ListPage::default);
                }
                pages[page].set(new as usize % PAGE, scratch, policy)?;
            }
        }
        if let Some(bits) = self.unrecorded_mut() {
            bits.put(new, !recorded);
        }
        let _ = slots;
        self.release(old, policy)
    }

    fn grow(&mut self, slots: usize) {
        match self {
            Self::Number { cells, .. } => cells.grow(slots),
            Self::Text { ids, .. } => ids.grow(slots),
            Self::Bool { .. } | Self::List { .. } => {}
        }
    }

    pub fn bytes(&self) -> ColumnBytes {
        let unrecorded = self.unrecorded().map_or(0, Flags::bytes);
        match self {
            Self::Number { cells, present, .. } => {
                ColumnBytes { numbers: cells.bytes(), numbers_used: cells.used(), bits: unrecorded + present.as_ref().map_or(0, Flags::bytes), ..ColumnBytes::default() }
            }
            Self::Bool { cells, .. } => ColumnBytes { bits: unrecorded + cells.bytes(), ..ColumnBytes::default() },
            Self::Text { ids, .. } => ColumnBytes { numbers: ids.bytes(), numbers_used: ids.used(), bits: unrecorded, ..ColumnBytes::default() },
            Self::List { pages, .. } => {
                let mut bytes = ColumnBytes { bits: unrecorded, ..ColumnBytes::default() };
                for page in pages {
                    let (spans, items) = page.bytes();
                    bytes.list_spans += spans;
                    bytes.list_items += items;
                    bytes.list_items_used += page.used();
                    bytes.list_abandoned += page.abandoned as usize;
                }
                bytes.list_spans += pages.capacity() * size_of::<ListPage>();
                bytes
            }
        }
    }
}

pub(crate) struct Numbers<'a> {
    pub(crate) live: &'a Flags,
    pub(crate) slots: usize,
    pub(crate) cells: NumberCells<'a>,
    pub(crate) present: Option<&'a mut Flags>,
    pub(crate) unrecorded: &'a mut Option<Flags>,
}

pub(crate) enum NumberCells<'a> {
    Narrow { cells: &'a mut Narrow, text: bool },
    Bool(&'a mut Flags),
}

pub(crate) struct Lists<'a> {
    pub(crate) live: &'a Flags,
    pages: &'a mut Vec<ListPage>,
    unrecorded: &'a mut Option<Flags>,
    policy: ListPolicy,
}

impl Lists<'_> {
    #[inline]
    pub(crate) fn get(&self, slot: u32) -> &[u8] {
        self.pages.get(slot as usize / PAGE).map_or(&[][..], |page| page.get(slot as usize % PAGE))
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, slot: u32) -> &mut [u8] {
        match self.pages.get_mut(slot as usize / PAGE) {
            Some(page) => page.get_mut(slot as usize % PAGE),
            None => &mut [],
        }
    }

    pub(crate) fn set(&mut self, slot: u32, cell: &[u8]) -> io::Result<()> {
        let page = slot as usize / PAGE;
        if self.pages.len() <= page {
            self.pages.resize_with(page + 1, ListPage::default);
        }
        self.pages[page].set(slot as usize % PAGE, cell, self.policy)
    }

    pub(crate) fn fill(&mut self, page: usize, cells: &[(u16, u32, u32)], bytes: &[u8]) -> io::Result<()> {
        if self.pages.len() <= page {
            self.pages.resize_with(page + 1, ListPage::default);
        }
        self.pages[page].fill(cells, bytes)
    }

    #[inline]
    pub(crate) fn unrecorded(&self, slot: u32) -> bool {
        self.unrecorded.as_ref().is_some_and(|bits| bits.get(slot))
    }

    pub(crate) fn record(&mut self, slot: u32, recorded: bool) {
        if recorded {
            if let Some(bits) = self.unrecorded.as_mut() {
                bits.clear(slot);
            }
        } else {
            self.unrecorded.get_or_insert_with(Flags::default).set(slot);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColumnBytes {
    pub numbers: usize,
    pub bits: usize,
    pub list_spans: usize,
    pub list_items: usize,
    pub list_abandoned: usize,
    pub numbers_used: usize,
    pub list_items_used: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreBytes {
    pub tables: usize,
    pub live_rows: usize,
    pub slots: usize,
    pub keys: usize,
    pub keys_used: usize,
    pub index: usize,
    pub live: usize,
    pub columns: ColumnBytes,
    pub views: usize,
    pub last_complete: usize,
    pub strings: usize,
}

impl StoreBytes {
    pub fn total(&self) -> usize {
        self.keys + self.index + self.live + self.columns.numbers + self.columns.bits + self.columns.list_spans + self.columns.list_items + self.views + self.last_complete + self.strings
    }

    fn add(&mut self, other: &Self) {
        self.tables += other.tables;
        self.live_rows += other.live_rows;
        self.slots += other.slots;
        self.keys += other.keys;
        self.index += other.index;
        self.live += other.live;
        self.columns.numbers += other.columns.numbers;
        self.columns.bits += other.columns.bits;
        self.columns.list_spans += other.columns.list_spans;
        self.columns.list_items += other.columns.list_items;
        self.columns.list_abandoned += other.columns.list_abandoned;
        self.columns.numbers_used += other.columns.numbers_used;
        self.columns.list_items_used += other.columns.list_items_used;
        self.keys_used += other.keys_used;
        self.views += other.views;
        self.last_complete += other.last_complete;
        self.strings += other.strings;
    }
}

const KEY_USED: u8 = 1;
const KEY_PINNED: u8 = 2;

#[derive(Debug, Default)]
struct Accessed(std::sync::atomic::AtomicU8);

impl Clone for Accessed {
    fn clone(&self) -> Self {
        Self(std::sync::atomic::AtomicU8::new(self.0.load(Ordering::Relaxed)))
    }
}

impl PartialEq for Accessed {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Accessed {}

pub trait RowKeys {
    fn row_key(&self, slot: u32) -> u128;
}

impl RowKeys for Vec<u128> {
    fn row_key(&self, slot: u32) -> u128 {
        self[slot as usize]
    }
}

impl RowKeys for Keys {
    fn row_key(&self, slot: u32) -> u128 {
        self.get(slot)
    }
}

#[derive(Clone, Debug, Default)]
pub struct KeyIndex {
    buckets: Vec<u32>,
    held: usize,
    lookups: u64,
    used: Accessed,
    hasher: foldhash::fast::RandomState,
}

impl PartialEq for KeyIndex {
    fn eq(&self, other: &Self) -> bool {
        self.held == other.held && self.lookups == other.lookups
    }
}

impl Eq for KeyIndex {}

impl KeyIndex {
    pub fn from_slots(keys: &impl RowKeys, slots: impl Iterator<Item = u32>, count: usize) -> Self {
        let mut index = Self::with_capacity(count);
        for slot in slots {
            index.set(slot, keys);
        }
        index
    }

    fn with_capacity(count: usize) -> Self {
        let size = if count == 0 { 0 } else { (count * 4 / 3 + 1).next_power_of_two().max(16) };
        Self { buckets: vec![0; size], held: 0, lookups: 0, used: Accessed(std::sync::atomic::AtomicU8::new(KEY_USED)), hasher: foldhash::fast::RandomState::default() }
    }

    #[inline]
    fn bucket(&self, key: u128, mask: usize) -> usize {
        std::hash::BuildHasher::hash_one(&self.hasher, key) as usize & mask
    }

    fn entry(&self, key: u128, keys: &impl RowKeys) -> usize {
        let mask = self.buckets.len() - 1;
        let mut at = self.bucket(key, mask);
        loop {
            match self.buckets[at] {
                0 => return at,
                held if keys.row_key(held - 1) == key => return at,
                _ => at = (at + 1) & mask,
            }
        }
    }

    pub fn find(&self, key: u128, keys: &impl RowKeys) -> Option<u32> {
        let flags = self.used.0.load(Ordering::Relaxed);
        if (flags & KEY_USED) == 0 {
            self.used.0.fetch_or(KEY_USED, Ordering::Relaxed);
        }
        if self.buckets.is_empty() {
            return None;
        }
        self.buckets[self.entry(key, keys)].checked_sub(1)
    }

    pub fn set(&mut self, slot: u32, keys: &impl RowKeys) {
        self.reserve(1, keys);
        let at = self.entry(keys.row_key(slot), keys);
        self.held += usize::from(self.buckets[at] == 0);
        self.buckets[at] = slot + 1;
    }

    #[inline]
    fn reserve(&mut self, additional: usize, keys: &impl RowKeys) {
        let needed = self.held.saturating_add(additional);
        if needed == 0 || needed * 4 <= self.buckets.len() * 3 {
            return;
        }
        self.grow(needed, keys);
    }

    #[cold]
    fn grow(&mut self, needed: usize, keys: &impl RowKeys) {
        let _label = label("store: index grown");
        let size = (needed * 4 / 3 + 1).next_power_of_two().max(16);
        let old = std::mem::replace(&mut self.buckets, vec![0; size]);
        self.held = 0;
        for held in old.into_iter().filter(|&held| held != 0) {
            self.place(keys.row_key(held - 1), held);
        }
    }

    fn prepare_insert_unique(&mut self, key: u128, slot: u32, keys: &Keys) -> io::Result<usize> {
        self.reserve(1, keys);
        let at = self.entry(key, keys);
        if let Some(held) = self.buckets[at].checked_sub(1) {
            return Err(invalid(format!("Row key {key:#x} at slot {slot} is already held at slot {held}")));
        }
        Ok(at)
    }

    fn insert_unique(&mut self, key: u128, slot: u32, keys: &Keys) -> io::Result<()> {
        let at = self.prepare_insert_unique(key, slot, keys)?;
        self.buckets[at] = slot + 1;
        self.held += 1;
        Ok(())
    }

    fn insert(&mut self, key: u128, slot: u32, keys: &Keys) {
        self.reserve(1, keys);
        self.place(key, slot + 1);
    }

    fn place(&mut self, key: u128, held: u32) {
        let mask = self.buckets.len() - 1;
        let mut at = self.bucket(key, mask);
        while self.buckets[at] != 0 {
            at = (at + 1) & mask;
        }
        self.buckets[at] = held;
        self.held += 1;
    }

    pub fn remove(&mut self, key: u128, slot: u32, keys: &impl RowKeys) {
        if self.buckets.is_empty() {
            return;
        }
        let mask = self.buckets.len() - 1;
        let mut at = self.bucket(key, mask);
        loop {
            match self.buckets[at] {
                0 => return,
                held if held == slot + 1 => break,
                _ => at = (at + 1) & mask,
            }
        }
        self.buckets[at] = 0;
        self.held -= 1;
        let mut next = (at + 1) & mask;
        while self.buckets[next] != 0 {
            let held = self.buckets[next];
            let home = self.bucket(keys.row_key(held - 1), mask);
            let between = if at <= next { home <= at || home > next } else { home <= at && home > next };
            if between {
                self.buckets[at] = held;
                self.buckets[next] = 0;
                at = next;
            }
            next = (next + 1) & mask;
        }
    }

    fn shrink_if_excess(&mut self, keys: &Keys) {
        let target = if self.held == 0 { 0 } else { (self.held * 4 / 3 + 1).next_power_of_two().max(16) };
        if self.buckets.len() > target.saturating_mul(2).max(64) {
            if target == 0 {
                self.buckets = Vec::new();
            } else {
                let old = std::mem::replace(&mut self.buckets, vec![0; target]);
                self.held = 0;
                for held in old.into_iter().filter(|&held| held != 0) {
                    self.place(keys.get(held - 1), held);
                }
            }
        }
    }

    pub fn bytes(&self) -> usize {
        self.buckets.capacity() * 4
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    high: Narrow,
    low: Narrow,
}

impl Keys {
    fn new() -> Self {
        Self { high: Narrow::new(false), low: Narrow::new(false) }
    }

    #[inline]
    pub fn get(&self, slot: u32) -> u128 {
        u128::from(self.high.get(slot)) << 64 | u128::from(self.low.get(slot))
    }

    fn set(&mut self, slot: u32, key: u128, slots: usize) {
        self.high.set(slot, (key >> 64) as u64, slots);
        self.low.set(slot, key as u64, slots);
    }

    fn bytes(&self) -> usize {
        self.high.bytes() + self.low.bytes()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Last {
    Held(Option<i32>),
    Apart(Box<TableState>, Option<i32>),
}

#[derive(Clone, Debug, Default)]
struct Touched {
    count: u16,
    last_seq: u64,
}

impl PartialEq for Touched {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Touched {}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FrozenTable {
    had_pinned_index: bool,
    head_raw_len: u32,
    head: Box<[u8]>,
    list_pages: Vec<(u32, Box<[u8]>)>,
    referenced_strings: Box<[u32]>,
}

impl FrozenTable {
    fn stored_bytes(&self) -> usize {
        self.head.len()
            + self.list_pages.iter().map(|(_, chunk)| chunk.len()).sum::<usize>()
            + self.referenced_strings.len() * size_of::<u32>()
    }
}

fn put_u32_le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn take_u32_le(src: &[u8], at: &mut usize) -> u32 {
    let v = u32::from_le_bytes(src[*at..*at + 4].try_into().expect("u32"));
    *at += 4;
    v
}

fn put_u64_le(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn take_u64_le(src: &[u8], at: &mut usize) -> u64 {
    let v = u64::from_le_bytes(src[*at..*at + 8].try_into().expect("u64"));
    *at += 8;
    v
}

fn put_flags(out: &mut Vec<u8>, flags: &Flags) {
    put_u32_le(out, flags.0.len() as u32);
    for &w in &flags.0 {
        put_u64_le(out, w);
    }
}

fn take_flags(src: &[u8], at: &mut usize) -> Flags {
    let len = take_u32_le(src, at) as usize;
    let mut words = Vec::with_capacity(len);
    for _ in 0..len {
        words.push(take_u64_le(src, at));
    }
    Flags(words)
}

fn put_opt_flags(out: &mut Vec<u8>, flags: &Option<Flags>) {
    match flags {
        Some(f) => {
            out.push(1);
            put_flags(out, f);
        }
        None => out.push(0),
    }
}

fn take_opt_flags(src: &[u8], at: &mut usize) -> Option<Flags> {
    let tag = src[*at];
    *at += 1;
    if tag == 0 { None } else { Some(take_flags(src, at)) }
}

fn put_narrow(out: &mut Vec<u8>, n: &Narrow) {
    out.push(n.width);
    put_u32_le(out, n.bytes.len() as u32);
    out.extend_from_slice(&n.bytes);
}

fn take_narrow(src: &[u8], at: &mut usize, signed: bool) -> Narrow {
    let width = src[*at];
    *at += 1;
    let len = take_u32_le(src, at) as usize;
    let bytes = src[*at..*at + len].to_vec();
    *at += len;
    Narrow { width, signed, bytes }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableState {
    slots: u32,
    live: Flags,
    free_from: u32,
    keys: Keys,
    index: Option<KeyIndex>,
    columns: Vec<ColumnState>,
    status: Status,
    sampled: Option<i32>,
    view: Vec<u32>,
    last: Option<Last>,
    lists: ListPolicy,
    log: bool,
    count: u64,
    listed: Listed,
    frozen: Option<FrozenTable>,
    touched_since_trim: Touched,
}

impl TableState {
    pub fn new(kinds: &[Kind]) -> Self {
        Self {
            slots: 0,
            live: Flags::default(),
            free_from: 0,
            keys: Keys::new(),
            index: None,
            columns: kinds.iter().map(|&kind| ColumnState::new(kind)).collect(),
            status: Status::NotRecorded,
            sampled: None,
            view: Vec::new(),
            last: None,
            lists: ListPolicy::ROOMY,
            log: false,
            count: 0,
            listed: Listed::default(),
            frozen: None,
            touched_since_trim: Touched::default(),
        }
    }

    pub fn log(kinds: &[Kind], count: u64, listed: Listed) -> Self {
        Self { log: true, count, listed, ..Self::new(kinds) }
    }

    pub fn listed(&self) -> Option<&Listed> {
        self.log.then_some(&self.listed)
    }

    pub(crate) fn set_log_rows(&mut self, count: u64, listed: Listed) {
        self.count = count;
        self.listed = listed;
    }

    pub fn is_log(&self) -> bool {
        self.log
    }

    pub fn count(&self) -> Option<u64> {
        self.log.then_some(self.count)
    }

    pub fn holding_lists(mut self, policy: ListPolicy) -> Self {
        self.lists = policy;
        self
    }

    pub fn set_lists(&mut self, policy: ListPolicy) {
        self.lists = policy;
    }

    pub fn slots(&self) -> u32 {
        self.slots
    }

    pub fn live(&self) -> &Flags {
        &self.live
    }

    pub fn rows(&self) -> impl Iterator<Item = u32> + '_ {
        self.live.ones()
    }

    pub fn key(&self, slot: u32) -> Option<u128> {
        self.live.get(slot).then(|| self.keys.get(slot))
    }

    pub fn columns(&self) -> &[ColumnState] {
        &self.columns
    }

    pub fn column(&self, column: usize) -> Option<&ColumnState> {
        self.columns.get(column)
    }

    pub fn value(&self, column: usize, slot: u32) -> Value<'_> {
        self.columns.get(column).map_or(Value::Unrecorded, |held| held.value(slot))
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn sampled_at(&self) -> Option<i32> {
        self.sampled
    }

    pub fn view(&self) -> Option<&[u32]> {
        matches!(self.status, Status::Truncated { .. }).then_some(self.view.as_slice())
    }

    pub fn last(&self) -> Option<&Last> {
        self.last.as_ref()
    }

    fn build_index(&self) -> io::Result<KeyIndex> {
        let mut index = KeyIndex::with_capacity(self.live.count());
        for slot in self.live.ones() {
            index.insert_unique(self.keys.get(slot), slot, &self.keys)?;
        }
        Ok(index)
    }

    pub fn slot(&mut self, key: u128) -> Option<u32> {
        if self.index.is_none() && self.try_index_keys().is_err() {
            return self.live.ones().find(|&slot| self.keys.get(slot) == key);
        }
        let index = self.index.as_mut().expect("built");
        index.lookups += 1;
        index.find(key, &self.keys)
    }

    pub fn slot_of(&mut self, key: u128, hint: Option<u32>) -> Option<u32> {
        if let Some(hint) = hint
            && self.live.get(hint)
            && self.keys.get(hint) == key
        {
            return Some(hint);
        }
        self.slot(key)
    }

    fn let_go_index(&mut self) {
        let rows = self.live.count() as u64;
        if let Some(index) = &mut self.index {
            if (index.used.0.load(Ordering::Relaxed) & KEY_PINNED) != 0 {
                index.lookups = 0;
            } else if index.lookups < rows {
                self.index = None;
            } else {
                index.lookups = 0;
            }
        }
    }

    fn drop_unused_index(&mut self) {
        if let Some(index) = &mut self.index {
            let flags = index.used.0.load(Ordering::Relaxed);
            if (flags & KEY_PINNED) == 0 {
                let prev = index.used.0.fetch_and(!KEY_USED, Ordering::Relaxed);
                if (prev & KEY_USED) == 0 {
                    self.index = None;
                }
            }
        }
    }

    fn freeze(&mut self) {
        if self.log || self.frozen.is_some() || matches!(self.last, Some(Last::Apart(..))) || self.slots == 0 {
            return;
        }
        let col_mem: usize = self.columns.iter().map(|c| {
            let b = c.bytes();
            b.numbers + b.bits + b.list_spans + b.list_items
        }).sum();
        let raw_mem = self.keys.bytes() + col_mem;
        if raw_mem < 4096 {
            return;
        }
        let mut raw = Vec::new();
        let mut list_pages: Vec<(u32, Box<[u8]>)> = Vec::new();
        put_narrow(&mut raw, &self.keys.high);
        put_narrow(&mut raw, &self.keys.low);
        for column in &self.columns {
            match column {
                ColumnState::Number { cells, present, unrecorded, .. } => {
                    put_narrow(&mut raw, cells);
                    put_opt_flags(&mut raw, present);
                    put_opt_flags(&mut raw, unrecorded);
                }
                ColumnState::Bool { cells, unrecorded } => {
                    put_flags(&mut raw, cells);
                    put_opt_flags(&mut raw, unrecorded);
                }
                ColumnState::Text { ids, unrecorded } => {
                    put_narrow(&mut raw, ids);
                    put_opt_flags(&mut raw, unrecorded);
                }
                ColumnState::List { pages, unrecorded, .. } => {
                    put_u32_le(&mut raw, pages.len() as u32);
                    put_opt_flags(&mut raw, unrecorded);
                }
            }
        }
        let Ok(head_raw_len) = u32::try_from(raw.len()) else { return };
        let Some(head_compressed) = store_zstd_compress(&raw) else { return };
        let head = head_compressed.into_boxed_slice();
        let mut compressed_total = head.len();
        raw.clear();
        if raw.capacity() > (2 << 20) {
            raw = Vec::new();
        }
        for column in &self.columns {
            if let ColumnState::List { pages, .. } = column {
                list_pages.reserve(pages.len());
                for page in pages {
                    raw.clear();
                    put_u32_le(&mut raw, page.spans.len() as u32);
                    for span in &page.spans {
                        put_u32_le(&mut raw, span.segment);
                        put_u32_le(&mut raw, span.start);
                        put_u32_le(&mut raw, span.length);
                        put_u32_le(&mut raw, span.room);
                    }
                    put_u32_le(&mut raw, page.segments.len() as u32);
                    for seg in &page.segments {
                        put_u32_le(&mut raw, seg.len() as u32);
                        raw.extend_from_slice(seg);
                    }
                    put_u32_le(&mut raw, page.abandoned);
                    put_u64_le(&mut raw, page.held as u64);
                    let Ok(page_raw_len) = u32::try_from(raw.len()) else { return };
                    let Some(page_compressed) = store_zstd_compress(&raw) else { return };
                    let chunk = page_compressed.into_boxed_slice();
                    compressed_total += chunk.len();
                    if compressed_total + 64 >= raw_mem {
                        return;
                    }
                    list_pages.push((page_raw_len, chunk));
                    if raw.capacity() > (2 << 20) {
                        raw = Vec::new();
                    }
                }
            }
        }
        drop(raw);
        let mut referenced_strings = Vec::new();
        for column in &self.columns {
            if let ColumnState::Text { ids, unrecorded } = column {
                for slot in self.live.ones() {
                    if unrecorded.as_ref().is_none_or(|bits| !bits.get(slot)) {
                        referenced_strings.push(ids.get(slot) as u32);
                    }
                }
            }
        }
        referenced_strings.sort_unstable();
        referenced_strings.dedup();
        let referenced_strings = referenced_strings.into_boxed_slice();
        if compressed_total + referenced_strings.len() * size_of::<u32>() + 64 >= raw_mem {
            return;
        }
        let had_pinned_index = self.index.as_ref().is_some_and(|idx| (idx.used.0.load(Ordering::Relaxed) & KEY_PINNED) != 0);
        self.index = None;
        self.keys = Keys::new();
        for column in &mut self.columns {
            match column {
                ColumnState::Number { cells, present, unrecorded, .. } => {
                    *cells = Narrow::new(cells.signed);
                    if present.is_some() {
                        *present = Some(Flags::default());
                    }
                    *unrecorded = None;
                }
                ColumnState::Bool { cells, unrecorded } => {
                    *cells = Flags::default();
                    *unrecorded = None;
                }
                ColumnState::Text { ids, unrecorded } => {
                    *ids = Narrow::new(false);
                    *unrecorded = None;
                }
                ColumnState::List { pages, unrecorded, .. } => {
                    *pages = Vec::new();
                    *unrecorded = None;
                }
            }
        }
        self.frozen = Some(FrozenTable { had_pinned_index, head_raw_len, head, list_pages, referenced_strings });
    }

    fn thaw(&mut self) {
        let Some(frozen) = self.frozen.take() else { return };
        let mut raw = Vec::new();
        store_zstd_decompress_into(&frozen.head, frozen.head_raw_len as usize, &mut raw).expect("valid frozen table");
        let mut at = 0usize;
        self.keys.high = take_narrow(&raw, &mut at, false);
        self.keys.low = take_narrow(&raw, &mut at, false);
        let mut list_counts: Vec<usize> = Vec::new();
        for column in &mut self.columns {
            match column {
                ColumnState::Number { cells, present, unrecorded, .. } => {
                    let signed = cells.signed;
                    *cells = take_narrow(&raw, &mut at, signed);
                    *present = take_opt_flags(&raw, &mut at);
                    *unrecorded = take_opt_flags(&raw, &mut at);
                }
                ColumnState::Bool { cells, unrecorded } => {
                    *cells = take_flags(&raw, &mut at);
                    *unrecorded = take_opt_flags(&raw, &mut at);
                }
                ColumnState::Text { ids, unrecorded } => {
                    *ids = take_narrow(&raw, &mut at, false);
                    *unrecorded = take_opt_flags(&raw, &mut at);
                }
                ColumnState::List { unrecorded, .. } => {
                    let page_count = take_u32_le(&raw, &mut at) as usize;
                    *unrecorded = take_opt_flags(&raw, &mut at);
                    list_counts.push(page_count);
                }
            }
        }
        debug_assert_eq!(at, raw.len());
        drop(frozen.head);
        let mut page_iter = frozen.list_pages.into_iter();
        let mut count_iter = list_counts.into_iter();
        for column in &mut self.columns {
            if let ColumnState::List { pages, .. } = column {
                let page_count = count_iter.next().expect("frozen list count");
                let mut decoded_pages = Vec::with_capacity(page_count);
                for _ in 0..page_count {
                    let (page_raw_len, chunk) = page_iter.next().expect("frozen list page");
                    store_zstd_decompress_into(&chunk, page_raw_len as usize, &mut raw).expect("valid frozen list page");
                    let mut pat = 0usize;
                    let span_count = take_u32_le(&raw, &mut pat) as usize;
                    let mut spans = Vec::with_capacity(span_count);
                    for _ in 0..span_count {
                        spans.push(Span {
                            segment: take_u32_le(&raw, &mut pat),
                            start: take_u32_le(&raw, &mut pat),
                            length: take_u32_le(&raw, &mut pat),
                            room: take_u32_le(&raw, &mut pat),
                        });
                    }
                    let seg_count = take_u32_le(&raw, &mut pat) as usize;
                    let mut segments = Vec::with_capacity(seg_count);
                    for _ in 0..seg_count {
                        let len = take_u32_le(&raw, &mut pat) as usize;
                        segments.push(raw[pat..pat + len].to_vec());
                        pat += len;
                    }
                    let abandoned = take_u32_le(&raw, &mut pat);
                    let held = take_u64_le(&raw, &mut pat) as usize;
                    debug_assert_eq!(pat, raw.len());
                    decoded_pages.push(ListPage { spans, segments, abandoned, held });
                    if raw.capacity() > (2 << 20) {
                        raw = Vec::new();
                    }
                }
                *pages = decoded_pages;
            }
        }
        if frozen.had_pinned_index {
            self.index_keys();
        }
    }

    fn ensure_thawed(&mut self) {
        if self.frozen.is_some() {
            self.thaw();
        }
    }

    fn note_hour_touch(&mut self, seq: u64) {
        if self.touched_since_trim.last_seq != seq {
            self.touched_since_trim.last_seq = seq;
            self.touched_since_trim.count = self.touched_since_trim.count.saturating_add(1);
        }
    }

    pub fn find(&self, key: u128) -> Option<u32> {
        match &self.index {
            Some(index) => {
                if (index.used.0.load(Ordering::Relaxed) & KEY_PINNED) == 0 {
                    index.used.0.fetch_or(KEY_PINNED, Ordering::Relaxed);
                }
                index.find(key, &self.keys)
            }
            None => self.live.ones().find(|&slot| self.keys.get(slot) == key),
        }
    }

    pub fn has_unique_key_index(&self) -> bool {
        self.index.is_some()
    }

    pub fn index_keys(&mut self) {
        if self.index.is_none() {
            self.slot(0);
        }
        if let Some(index) = &self.index {
            index.used.0.fetch_or(KEY_PINNED, Ordering::Relaxed);
        }
    }

    pub fn try_index_keys(&mut self) -> io::Result<()> {
        if self.index.is_none() {
            self.index = Some(self.build_index()?);
        }
        Ok(())
    }

    pub(crate) fn check_unique_keys(&self) -> io::Result<()> {
        let _ = self.build_index()?;
        Ok(())
    }

    pub(crate) fn enable_index(&mut self) {
        if self.index.is_none() {
            self.index = Some(KeyIndex::default());
        }
    }

    pub(crate) fn clear_index(&mut self) {
        self.index = None;
    }

    fn lowest_free(&mut self) -> Option<u32> {
        let mut word = self.free_from as usize / 64;
        while self.live.0.get(word) == Some(&u64::MAX) {
            word += 1;
        }
        let bits = self.live.0.get(word).copied().unwrap_or(0);
        let slot = slot_at(word, bits.trailing_ones())?;
        self.free_from = slot;
        Some(slot)
    }

    pub(crate) fn insert_at(&mut self, slot: u32, key: u128) -> io::Result<()> {
        if !valid_slot(slot) {
            return Err(past_slots("A table"));
        }
        if self.live.get(slot) {
            return Err(invalid(format!("Insert names slot {slot}, which holds a row")));
        }
        let bucket = match &mut self.index {
            Some(index) => Some(index.prepare_insert_unique(key, slot, &self.keys)?),
            None => None,
        };
        if slot >= self.slots {
            self.slots = slot + 1;
        }
        let slots = self.slots as usize;
        self.keys.set(slot, key, slots);
        self.live.set(slot);
        if slot == self.free_from {
            self.free_from += 1;
        }
        if let (Some(index), Some(at)) = (&mut self.index, bucket) {
            index.buckets[at] = slot + 1;
            index.held += 1;
        }
        for column in &mut self.columns {
            column.grow(slots);
        }
        Ok(())
    }

    fn delete(&mut self, slot: u32) -> io::Result<u128> {
        if !self.live.get(slot) {
            return Err(invalid(format!("Delete names slot {slot}, which holds no row")));
        }
        let key = self.keys.get(slot);
        if let Some(index) = &mut self.index {
            index.remove(key, slot, &self.keys);
        }
        self.live.clear(slot);
        self.free_from = self.free_from.min(slot);
        let slots = self.slots as usize;
        self.keys.set(slot, 0, slots);
        for column in &mut self.columns {
            column.release(slot, self.lists)?;
        }
        Ok(key)
    }

    pub(crate) fn set_slots(&mut self, slots: u32) {
        if slots > self.slots {
            self.slots = slots;
            let held = slots as usize;
            for column in &mut self.columns {
                column.grow(held);
            }
        }
    }

    pub(crate) fn set_status(&mut self, status: Status, sampled: Option<i32>) {
        self.status = status;
        self.sampled = sampled;
        if status == Status::Complete && matches!(self.last, Some(Last::Held(_))) {
            self.last = Some(Last::Held(sampled));
        }
    }

    pub(crate) fn set_meta(&mut self, status: Status, sampled: Option<i32>, view: Option<Vec<u32>>, last: Option<Last>) {
        self.status = status;
        self.sampled = sampled;
        self.view = view.unwrap_or_default();
        self.last = last;
    }

    pub(crate) fn put_rows(&mut self, from: u32, to: u32, bits: &[u8], keys: &[u128]) -> io::Result<()> {
        let Some(bits) = to.checked_sub(from).filter(|_| to <= self.slots).and_then(|rows| bits.get(..rows.div_ceil(8) as usize)) else {
            return Err(invalid("A restore's rows pass its slots"));
        };
        let (mut high, mut low) = (0_u64, 0_u64);
        for &key in keys {
            high |= (key >> 64) as u64;
            low |= key as u64;
        }
        let slots = self.slots as usize;
        self.keys.high.hold(high, slots);
        self.keys.low.hold(low, slots);
        self.keys.high.grow(slots);
        self.keys.low.grow(slots);
        let words = (to as usize).div_ceil(64);
        if self.live.0.len() < words {
            reserve_tight(&mut self.live.0, words, "store: bits grown");
            self.live.0.resize(words, 0);
        }
        let mut count = 0;
        for (index, &byte) in bits.iter().enumerate() {
            let first = from + index as u32 * 8;
            if byte == 0 || first >= to {
                continue;
            }
            let byte = if to - first < 8 { byte & ((1_u16 << (to - first)) - 1) as u8 } else { byte };
            let (word, shift) = (first as usize / 64, first % 64);
            let wide = u128::from(byte) << shift;
            let (low, high) = (wide as u64, (wide >> 64) as u64);
            if self.live.0[word] & low != 0 || (high != 0 && self.live.0[word + 1] & high != 0) {
                return Err(invalid(format!("A restore names a slot of {first}..{} twice", u64::from(first) + 8)));
            }
            self.live.0[word] |= low;
            if high != 0 {
                self.live.0[word + 1] |= high;
            }
            count += byte.count_ones() as usize;
        }
        if count != keys.len() {
            return Err(invalid("A restore's rows hold another count of keys than live slots"));
        }
        if let Some(index) = &mut self.index {
            index.reserve(keys.len(), &self.keys);
        }
        let mut keys = keys.iter();
        let (high, low) = (self.keys.high.width(), self.keys.low.width());
        for (index, &byte) in bits.iter().enumerate() {
            let mut rest = byte;
            while rest != 0 {
                let slot = from + index as u32 * 8 + rest.trailing_zeros();
                rest &= rest - 1;
                if slot >= to {
                    break;
                }
                let key = *keys.next().expect("counted");
                if high > 0 {
                    self.keys.high.store(slot, (key >> 64) as u64);
                }
                if low > 0 {
                    self.keys.low.store(slot, key as u64);
                }
                if let Some(index) = &mut self.index {
                    index.insert_unique(key, slot, &self.keys)?;
                }
            }
        }
        if self.index.is_none() {
            self.check_unique_keys()?;
        }
        self.free_from = 0;
        Ok(())
    }

    pub(crate) fn put_snapshot_cell(&mut self, slot: u32, column: usize, value: Value<'_>) -> io::Result<()> {
        let cells = &mut self.columns[column];
        if value == Value::Unrecorded {
            cells.unrecord(slot);
            return Ok(());
        }
        cells.put(slot, value, self.slots as usize, self.lists)
    }

    pub(crate) fn unrecord_rows(&mut self, column: usize) -> io::Result<()> {
        let Some(held) = self.columns.get_mut(column) else { return Ok(()) };
        let held = held.unrecorded_mut();
        match held {
            None => *held = Some(self.live.clone()),
            Some(bits) => self.live.ones().for_each(|slot| bits.set(slot)),
        }
        Ok(())
    }

    pub(crate) fn insert_row(&mut self, slot: u32, key: u128) -> io::Result<()> {
        self.insert_at(slot, key)
    }

    pub(crate) fn delete_row(&mut self, slot: u32) -> io::Result<()> {
        self.delete(slot).map(drop)
    }

    pub fn put_row_from(&mut self, key: u128, rows: &TableState, at: u32, columns: &[usize]) -> io::Result<u32> {
        let slot = self.lowest_free().ok_or_else(|| past_slots("A table"))?;
        self.insert_at(slot, key)?;
        for column in 0..self.columns.len() {
            match columns.contains(&column).then(|| rows.value(column, at)) {
                Some(Value::Unrecorded) | None => self.unrecord_cell(column, slot)?,
                Some(value) => self.put_cell(column, slot, value)?,
            }
        }
        Ok(slot)
    }

    pub fn remove_row(&mut self, slot: u32) -> io::Result<u128> {
        self.delete(slot)
    }

    pub fn restore_row(&mut self, slot: u32, key: u128, cells: &[Value<'_>]) -> io::Result<()> {
        if cells.len() != self.columns.len() {
            return Err(invalid(format!("A restored row holds {} cells for {} columns", cells.len(), self.columns.len())));
        }
        self.insert_at(slot, key)?;
        for (column, &value) in cells.iter().enumerate() {
            match value {
                Value::Unrecorded => self.unrecord_cell(column, slot)?,
                value => self.put_cell(column, slot, value)?,
            }
        }
        Ok(())
    }

    pub(crate) fn delete_rows(&mut self, from: u32, to: u32, mut each: impl FnMut(u32, u128)) -> io::Result<()> {
        if !self.live.all(from, to) {
            return Err(invalid(format!("Delete names a slot of {from}..{to}, which holds no row")));
        }
        for slot in from..to {
            let key = self.keys.get(slot);
            if let Some(index) = &mut self.index {
                index.remove(key, slot, &self.keys);
            }
            each(slot, key);
        }
        self.live.clear_range(from, to);
        self.free_from = self.free_from.min(from);
        self.keys.high.zero_range(from, to);
        self.keys.low.zero_range(from, to);
        for column in &mut self.columns {
            column.release_range(from, to, self.lists)?;
        }
        Ok(())
    }

    pub(crate) fn numbers(&mut self, column: usize) -> Option<Numbers<'_>> {
        let slots = self.slots as usize;
        let live = &self.live;
        Some(match self.columns.get_mut(column)? {
            ColumnState::Number { cells, present, unrecorded, .. } => {
                Numbers { live, slots, cells: NumberCells::Narrow { cells, text: false }, present: present.as_mut(), unrecorded }
            }
            ColumnState::Text { ids, unrecorded } => Numbers { live, slots, cells: NumberCells::Narrow { cells: ids, text: true }, present: None, unrecorded },
            ColumnState::Bool { cells, unrecorded } => Numbers { live, slots, cells: NumberCells::Bool(cells), present: None, unrecorded },
            ColumnState::List { .. } => return None,
        })
    }

    pub(crate) fn lists(&mut self, column: usize) -> Option<Lists<'_>> {
        let live = &self.live;
        match self.columns.get_mut(column)? {
            ColumnState::List { pages, unrecorded, .. } => Some(Lists { live, pages, unrecorded, policy: self.lists }),
            _ => None,
        }
    }

    pub(crate) fn put_cell(&mut self, column: usize, slot: u32, value: Value<'_>) -> io::Result<()> {
        let slots = self.slots as usize;
        let policy = self.lists;
        self.columns.get_mut(column).ok_or_else(|| invalid(format!("No column {column}")))?.put(slot, value, slots, policy)
    }

    pub(crate) fn unrecord_cell(&mut self, column: usize, slot: u32) -> io::Result<()> {
        if let Some(held) = self.columns.get_mut(column) {
            held.unrecord(slot);
        }
        Ok(())
    }

    pub fn pack(&mut self) -> io::Result<Vec<Option<u32>>> {
        if self.log {
            return Err(invalid("A log holds no slots to pack"));
        }
        let _label = label("store: packed");
        let mut moved = vec![None; self.slots as usize];
        let mut new = 0_u32;
        let live: Vec<u32> = self.live.ones().collect();
        let policy = self.lists;
        let slots = self.slots as usize;
        let mut scratch = Vec::new();
        for &old in &live {
            moved[old as usize] = Some(new);
            if new != old {
                let key = self.keys.get(old);
                self.keys.set(new, key, slots);
                self.live.set(new);
                self.live.clear(old);
                for column in &mut self.columns {
                    column.move_cell(old, new, slots, policy, &mut scratch)?;
                }
            }
            new += 1;
        }
        self.free_from = new;
        for slot in &mut self.view {
            *slot = moved.get(*slot as usize).copied().flatten().unwrap_or(u32::MAX);
        }
        self.view.retain(|&slot| slot != u32::MAX);
        self.index = None;
        self.trim();
        Ok(moved)
    }

    pub fn narrow(&mut self) {
        let slots = self.slots as usize;
        for column in &mut self.columns {
            match column {
                ColumnState::Number { cells, .. } => cells.narrow(slots),
                ColumnState::Text { ids, .. } => ids.narrow(slots),
                _ => {}
            }
        }
        self.keys.high.narrow(slots);
        self.keys.low.narrow(slots);
    }

    fn trim(&mut self) {
        if self.log {
            return;
        }
        let end = self.live.ones().last().map_or(0, |slot| slot + 1);
        self.cut(end);
        let policy = self.lists;
        for column in &mut self.columns {
            match column {
                ColumnState::List { pages, .. } => {
                    for page in pages {
                        let cap: usize = page.segments.iter().map(Vec::capacity).sum();
                        if page.abandoned > 512 || cap > page.held.saturating_add(1024) {
                            page.compact(policy);
                        }
                    }
                }
                ColumnState::Number { cells, .. } => shrink_loose(&mut cells.bytes),
                ColumnState::Text { ids, .. } => shrink_loose(&mut ids.bytes),
                _ => {}
            }
        }
        shrink_loose(&mut self.keys.high.bytes);
        shrink_loose(&mut self.keys.low.bytes);
        if let Some(index) = &mut self.index {
            index.shrink_if_excess(&self.keys);
        }
    }

    fn cut(&mut self, end: u32) {
        if end >= self.slots {
            return;
        }
        self.slots = end;
        let slots = end as usize;
        let policy = self.lists;
        self.live.truncate(slots);
        self.keys.high.truncate(slots);
        self.keys.low.truncate(slots);
        self.free_from = self.free_from.min(end);
        for column in &mut self.columns {
            match column {
                ColumnState::Number { cells, present, unrecorded, .. } => {
                    cells.truncate(slots);
                    if let Some(bits) = present {
                        bits.truncate(slots);
                    }
                    if let Some(bits) = unrecorded {
                        bits.truncate(slots);
                    }
                }
                ColumnState::Text { ids, unrecorded } => {
                    ids.truncate(slots);
                    if let Some(bits) = unrecorded {
                        bits.truncate(slots);
                    }
                }
                ColumnState::Bool { cells, unrecorded } => {
                    cells.truncate(slots);
                    if let Some(bits) = unrecorded {
                        bits.truncate(slots);
                    }
                }
                ColumnState::List { pages, unrecorded, .. } => {
                    pages.truncate(slots.div_ceil(PAGE));
                    if let Some(page) = pages.get_mut(slots / PAGE)
                        && slots % PAGE != 0
                    {
                        page.truncate(slots % PAGE, policy);
                    }
                    if let Some(bits) = unrecorded {
                        bits.truncate(slots);
                    }
                }
            }
        }
    }

    pub fn bytes(&self) -> StoreBytes {
        let mut bytes = StoreBytes {
            tables: 1,
            live_rows: self.live.count(),
            slots: self.slots as usize,
            keys: self.keys.bytes(),
            index: self.index.as_ref().map_or(0, KeyIndex::bytes),
            live: self.live.bytes() + self.listed.bytes(),
            views: self.view.capacity() * 4,
            ..StoreBytes::default()
        };
        for column in &self.columns {
            let held = column.bytes();
            bytes.columns.numbers += held.numbers;
            bytes.columns.bits += held.bits;
            bytes.columns.list_spans += held.list_spans;
            bytes.columns.list_items += held.list_items;
            bytes.columns.list_abandoned += held.list_abandoned;
            bytes.columns.numbers_used += held.numbers_used;
            bytes.columns.list_items_used += held.list_items_used;
        }
        bytes.keys_used = self.keys.high.used() + self.keys.low.used();
        if let Some(frozen) = &self.frozen {
            let stored = frozen.stored_bytes();
            bytes.columns.numbers += stored;
            bytes.columns.numbers_used += stored;
        }
        if let Some(Last::Apart(table, _)) = &self.last {
            bytes.last_complete = table.bytes().total();
        }
        bytes
    }

    pub fn column_capacity_bytes(&self) -> usize { self.columns.capacity() * size_of::<ColumnState>() }
}

pub trait StringSource {
    fn text(&mut self, id: u32) -> io::Result<Option<Vec<u8>>>;

    fn release(&mut self) {}
}

const ABSENT_SPAN: u32 = u32::MAX;

#[derive(Default)]
pub struct Strings {
    shared: Option<Arc<SharedTexts>>,
    restored: Vec<crate::unit::restore::StringTable>,
    dense_heap: Vec<u8>,
    dense_spans: Vec<(u32, u32)>,
    dense_base: u32,
    dense_live: usize,
    dense_dead_bytes: usize,
    held: HashMap<u32, (u32, u32), foldhash::fast::RandomState>,
    pinned: HashMap<u32, Box<[u8]>, foldhash::fast::RandomState>,
    next: u32,
    pinned_from: Option<u32>,
    bytes: usize,
    pinned_bytes: usize,
    by_text: Option<TextIndex>,
}

#[derive(Default)]
struct TextIndex {
    hasher: foldhash::fast::RandomState,
    first: HashMap<u64, u32, foldhash::fast::RandomState>,
    more: HashMap<u64, Vec<u32>, foldhash::fast::RandomState>,
}

fn text_digest(hasher: &foldhash::fast::RandomState, text: &[u8]) -> u64 {
    std::hash::BuildHasher::hash_one(hasher, text)
}

impl TextIndex {
    fn add(&mut self, text: &[u8], id: u32) {
        let digest = text_digest(&self.hasher, text);
        match self.first.entry(digest) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(id);
            }
            std::collections::hash_map::Entry::Occupied(_) => self.more.entry(digest).or_default().push(id),
        }
    }

    fn find_with<'a>(&self, text: &[u8], lookup: impl Fn(u32) -> Option<&'a [u8]>) -> Option<u32> {
        let digest = text_digest(&self.hasher, text);
        let first = *self.first.get(&digest)?;
        std::iter::once(first)
            .chain(self.more.get(&digest).into_iter().flatten().copied())
            .filter(|&id| lookup(id).is_some_and(|held| held == text))
            .min()
    }

    fn bytes(&self) -> usize {
        self.first.capacity() * (size_of::<u64>() + size_of::<u32>() + 1)
            + self.more.capacity() * (size_of::<u64>() + size_of::<Vec<u32>>() + 1)
            + self.more.values().map(|ids| ids.capacity() * size_of::<u32>()).sum::<usize>()
    }
}

#[derive(Default)]
pub struct SharedTexts {
    bytes: Vec<u8>,
    ends: Vec<usize>,
    hasher: foldhash::fast::RandomState,
    index: hashbrown::HashTable<u32>,
}

impl SharedTexts {
    pub fn from_bytes<'a>(values: impl Iterator<Item = &'a [u8]>) -> io::Result<Self> {
        let mut pool = Self::default();
        for value in values {
            if pool.find(value).is_some() {
                continue;
            }
            let id = pool.ends.len() as u32;
            if id == STRINGS {
                return Err(invalid("Shared texts exceed the format's string id width"));
            }
            let Self { bytes, ends, hasher, index } = &mut pool;
            index.insert_unique(text_digest(hasher, value), id, |&held| text_digest(hasher, Self::at(bytes, ends, held)));
            bytes.extend_from_slice(value);
            ends.push(bytes.len());
        }
        Ok(pool)
    }

    fn at<'a>(bytes: &'a [u8], ends: &[usize], id: u32) -> &'a [u8] {
        let start = id.checked_sub(1).map_or(0, |prev| ends[prev as usize]);
        &bytes[start..ends[id as usize]]
    }

    fn get(&self, id: u32) -> Option<&[u8]> {
        ((id as usize) < self.ends.len()).then(|| Self::at(&self.bytes, &self.ends, id))
    }

    fn find(&self, text: &[u8]) -> Option<u32> {
        self.index.find(text_digest(&self.hasher, text), |&id| self.get(id) == Some(text)).copied()
    }
}

impl Strings {
    pub fn restored(tables: Vec<crate::unit::restore::StringTable>) -> Self {
        Self { restored: tables, ..Self::default() }
    }

    #[inline]
    fn owned_get(&self, id: u32) -> Option<&[u8]> {
        if id >= self.dense_base
            && let Some(&(off, len)) = self.dense_spans.get((id - self.dense_base) as usize)
            && len != ABSENT_SPAN
        {
            return Some(&self.dense_heap[off as usize..off as usize + len as usize]);
        }
        self.held.get(&id).map(|&(off, len)| &self.dense_heap[off as usize..off as usize + len as usize])
    }

    #[inline]
    fn has_owned(&self, id: u32) -> bool {
        if id >= self.dense_base
            && let Some(&(_, len)) = self.dense_spans.get((id - self.dense_base) as usize)
            && len != ABSENT_SPAN
        {
            return true;
        }
        self.held.contains_key(&id)
    }

    fn alloc_heap(&mut self, text: &[u8]) -> (u32, u32) {
        if self.dense_heap.len().saturating_add(text.len()) > u32::MAX as usize {
            self.compact_heap();
        }
        let need = self.dense_heap.len().saturating_add(text.len());
        if need > self.dense_heap.capacity() {
            let grow = text.len().max(256 * 1024);
            self.dense_heap.reserve_exact(grow);
        }
        let off = u32::try_from(self.dense_heap.len()).expect("string heap fits u32");
        let len = u32::try_from(text.len()).expect("string fits u32");
        self.dense_heap.extend_from_slice(text);
        (off, len)
    }

    fn compact_heap(&mut self) {
        let live = self.dense_heap.len().saturating_sub(self.dense_dead_bytes);
        let old = std::mem::take(&mut self.dense_heap);
        let mut next = Vec::with_capacity(live);
        for span in &mut self.dense_spans {
            if span.1 != ABSENT_SPAN {
                let s = &old[span.0 as usize..span.0 as usize + span.1 as usize];
                span.0 = u32::try_from(next.len()).expect("compacted string heap fits u32");
                next.extend_from_slice(s);
            }
        }
        for span in self.held.values_mut() {
            let s = &old[span.0 as usize..span.0 as usize + span.1 as usize];
            span.0 = u32::try_from(next.len()).expect("compacted string heap fits u32");
            next.extend_from_slice(s);
        }
        self.dense_heap = next;
        self.dense_dead_bytes = 0;
    }

    pub fn get(&self, id: u32) -> Option<&[u8]> {
        self.shared.as_ref().and_then(|pool| pool.get(id))
            .or_else(|| self.owned_get(id))
            .or_else(|| self.pinned.get(&id).map(|text| &**text))
            .or_else(|| self.restored.iter().find_map(|table| table.get(id)))
    }

    pub fn hold(&mut self, id: u32, text: &[u8]) {
        if self.owned_get(id).is_some_and(|held| held == text) {
            return;
        }
        let span = self.alloc_heap(text);
        if id >= self.dense_base && ((id - self.dense_base) as usize) < self.dense_spans.len() {
            let idx = (id - self.dense_base) as usize;
            let old = std::mem::replace(&mut self.dense_spans[idx], span);
            if old.1 != ABSENT_SPAN {
                self.bytes -= old.1 as usize;
                self.dense_dead_bytes += old.1 as usize;
            } else {
                self.dense_live += 1;
            }
            self.bytes += text.len();
        } else {
            self.bytes += text.len();
            if let Some(old) = self.held.insert(id, span) {
                self.bytes -= old.1 as usize;
                self.dense_dead_bytes += old.1 as usize;
            }
        }
        self.by_text = None;
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &[u8])> {
        let shared = self.shared.iter().flat_map(|pool| (0..pool.ends.len() as u32).map(|id| (id, SharedTexts::at(&pool.bytes, &pool.ends, id))));
        let dense = self.dense_spans.iter().enumerate().filter_map(|(i, &(off, len))| {
            (len != ABSENT_SPAN).then(|| (self.dense_base + i as u32, &self.dense_heap[off as usize..off as usize + len as usize]))
        });
        let held = self.held.iter().map(|(&id, &(off, len))| (id, &self.dense_heap[off as usize..off as usize + len as usize]));
        let pinned = self.pinned.iter().map(|(&id, text)| (id, &**text));
        let own = shared.chain(dense).chain(held).chain(pinned);
        own.chain(self.restored.iter().flat_map(|table| table.iter()).filter(|&(id, _)| !self.has_owned(id) && !self.pinned.contains_key(&id)))
    }

    pub fn copied(&self) -> usize {
        self.dense_live + self.held.len() + self.pinned.len()
    }

    pub fn bytes(&self) -> usize {
        self.held_bytes()
    }

    pub fn reader_bytes(&self) -> usize {
        self.bytes() + 2 * (self.held.capacity() + self.pinned.capacity()) * size_of::<(u32, Box<[u8]>)>()
    }

    pub fn pin(&mut self, id: u32, text: &[u8]) -> io::Result<()> {
        if id < self.next {
            return Err(invalid(format!("A writer's string {id} is among the appends")));
        }
        match self.pinned.get(&id).map(|held| &**held).or_else(|| self.restored.iter().find_map(|table| table.get(id))) {
            Some(held) if *held != *text => Err(invalid(format!("A writer's string {id} is held as another text"))),
            Some(_) => Ok(()),
            None => {
                self.bytes += text.len();
                self.pinned_bytes += text.len();
                self.pinned.insert(id, text.into());
                self.pinned_from = Some(self.pinned_from.map_or(id, |lowest| lowest.min(id)));
                Ok(())
            }
        }
    }

    fn room(&self) -> u32 {
        self.pinned_from.unwrap_or(STRINGS).saturating_sub(self.next)
    }

    fn full(&self) -> io::Error {
        match self.pinned_from {
            Some(id) if id < STRINGS => invalid(format!("The run's strings reach {id}, a writer's string")),
            _ => invalid("The run's strings pass 4,294,967,295, the format's string id width"),
        }
    }

    fn append(&mut self, text: &[u8]) {
        if self.dense_spans.is_empty() && self.held.is_empty() {
            self.dense_base = self.next;
        }
        let span = self.alloc_heap(text);
        self.bytes += text.len();
        if self.next == self.dense_base.wrapping_add(self.dense_spans.len() as u32) {
            if self.dense_spans.len() == self.dense_spans.capacity() {
                self.dense_spans.reserve_exact(16_384);
            }
            self.dense_spans.push(span);
            self.dense_live += 1;
        } else {
            self.held.insert(self.next, span);
        }
        if let Some(by_text) = &mut self.by_text {
            by_text.add(text, self.next);
        }
        self.next += 1;
    }

    fn intern(&mut self, text: &[u8]) -> io::Result<u32> {
        if let Some(id) = self.shared.as_ref().and_then(|pool| pool.find(text)) {
            return Ok(id);
        }
        if self.by_text.is_none() {
            self.index_texts();
        }
        if let Some(id) = self.by_text.as_ref().and_then(|by_text| by_text.find_with(text, |id| self.owned_get(id))) {
            return Ok(id);
        }
        if self.room() == 0 {
            return Err(self.full());
        }
        let id = self.next;
        let _label = label("strings");
        self.append(text);
        Ok(id)
    }

    fn index_texts(&mut self) {
        let _label = label("strings: by text");
        let mut by_text = TextIndex::default();
        by_text.first.reserve(self.dense_live + self.held.len());
        for (i, &(off, len)) in self.dense_spans.iter().enumerate() {
            if len != ABSENT_SPAN {
                let text = &self.dense_heap[off as usize..off as usize + len as usize];
                by_text.add(text, self.dense_base + i as u32);
            }
        }
        for (&id, &(off, len)) in &self.held {
            let text = &self.dense_heap[off as usize..off as usize + len as usize];
            by_text.add(text, id);
        }
        self.by_text = Some(by_text);
    }

    pub fn next(&self) -> u32 {
        self.next
    }

    fn named(&mut self, id: u32, source: &mut dyn StringSource) -> io::Result<()> {
        if id >= self.next || self.shared.as_ref().is_some_and(|pool| (id as usize) < pool.ends.len()) || self.has_owned(id) {
            return Ok(());
        }
        if self.pinned.contains_key(&id) {
            return Ok(());
        }
        let _label = label("strings");
        let text = source.text(id)?.ok_or_else(|| invalid(format!("String {id} is in neither the store nor its file")))?;
        let span = self.alloc_heap(&text);
        self.bytes += text.len();
        if let Some(by_text) = &mut self.by_text {
            by_text.add(&text, id);
        }
        if id >= self.dense_base && ((id - self.dense_base) as usize) < self.dense_spans.len() {
            self.dense_spans[(id - self.dense_base) as usize] = span;
            self.dense_live += 1;
        } else {
            self.held.insert(id, span);
        }
        Ok(())
    }

    fn retain(&mut self, named: &Flags) {
        let bytes = &mut self.bytes;
        let dead = &mut self.dense_dead_bytes;
        let base = self.dense_base;
        for (i, span) in self.dense_spans.iter_mut().enumerate() {
            if span.1 != ABSENT_SPAN && !named.get(base + i as u32) {
                *bytes -= span.1 as usize;
                *dead += span.1 as usize;
                *span = (0, ABSENT_SPAN);
                self.dense_live -= 1;
            }
        }
        while matches!(self.dense_spans.last(), Some(&(_, ABSENT_SPAN))) {
            self.dense_spans.pop();
        }
        self.dense_spans.shrink_to_fit();
        self.held.retain(|&id, span| {
            let keep = named.get(id);
            if !keep {
                *bytes -= span.1 as usize;
                *dead += span.1 as usize;
            }
            keep
        });
        self.held.shrink_to_fit();
        if self.dense_dead_bytes > 0 && (self.dense_dead_bytes >= 4096 || self.dense_dead_bytes.saturating_mul(2) >= self.dense_heap.len()) {
            self.compact_heap();
        }
        if self.by_text.is_some() {
            self.index_texts();
        }
    }

    fn drop_text_index(&mut self) {
        self.by_text = None;
        if self.dense_heap.capacity() > self.dense_heap.len().saturating_add(512 * 1024) {
            let target = self.dense_heap.len().saturating_add(256 * 1024);
            self.dense_heap.shrink_to(target);
        }
        if self.dense_spans.capacity() > self.dense_spans.len().saturating_add(32_768) {
            let target = self.dense_spans.len().saturating_add(16_384);
            self.dense_spans.shrink_to(target);
        }
        if self.held.capacity() > self.held.len().saturating_mul(2).saturating_add(256) {
            self.held.shrink_to_fit();
        }
    }

    fn held_bytes(&self) -> usize {
        self.dense_heap.capacity()
            + self.dense_spans.capacity() * size_of::<(u32, u32)>()
            + self.held.capacity() * (size_of::<u32>() + size_of::<(u32, u32)>() + 1)
            + self.pinned_bytes
            + self.pinned.capacity() * (size_of::<u32>() + size_of::<Box<[u8]>>() + 1)
            + self.by_text.as_ref().map_or(0, TextIndex::bytes)
            + self.restored.capacity() * size_of::<crate::unit::restore::StringTable>()
            + self.restored.iter().map(crate::unit::restore::StringTable::held_bytes).sum::<usize>()
    }
}

#[derive(Clone, Copy)]
pub struct TableView<'a> {
    table: &'a TableState,
    kinds: &'a [Kind],
    strings: &'a Strings,
    log: Option<&'a TableState>,
}

impl<'a> TableView<'a> {
    pub fn new(table: &'a TableState, kinds: &'a [Kind], strings: &'a Strings) -> Self {
        Self { table, kinds, strings, log: None }
    }

    pub fn is_log(&self) -> bool {
        self.log.is_some()
    }

    pub fn appended_from(&self) -> Option<u64> {
        self.log.map(|log| log.count - u64::from(self.table.slots))
    }

    pub fn state(&self) -> &'a TableState {
        self.table
    }

    pub fn kinds(&self) -> &'a [Kind] {
        self.kinds
    }

    pub fn status(&self) -> Status {
        self.log.unwrap_or(self.table).status
    }

    pub fn sampled_at(&self) -> Option<i32> {
        self.log.unwrap_or(self.table).sampled
    }

    pub fn view(&self) -> Option<&'a [u32]> {
        if self.log.is_some() { None } else { self.table.view() }
    }

    pub fn live(&self) -> &'a Flags {
        &self.table.live
    }

    pub fn rows(&self) -> impl Iterator<Item = u32> + 'a {
        self.table.live.ones()
    }

    pub fn key(&self, slot: u32) -> Option<u128> {
        self.table.key(slot)
    }

    pub fn slot(&self, key: u128) -> Option<u32> {
        self.table.find(key)
    }

    pub fn recorded(&self, column: usize, slot: u32) -> bool {
        self.table.columns.get(column).is_some_and(|held| held.recorded(slot))
    }

    pub fn value(&self, column: usize, slot: u32) -> Value<'a> {
        self.table.value(column, slot)
    }

    pub fn number(&self, column: usize, slot: u32) -> Option<i64> {
        match self.table.columns.get(column)? {
            ColumnState::Number { .. } | ColumnState::Bool { .. } => match self.table.value(column, slot) {
                Value::Number(bits) => Some(bits as i64),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn bool(&self, column: usize, slot: u32) -> Option<bool> {
        match (self.table.columns.get(column)?, self.table.value(column, slot)) {
            (ColumnState::Bool { .. }, Value::Number(bits)) => Some(bits != 0),
            _ => None,
        }
    }

    pub fn text(&self, column: usize, slot: u32) -> Option<u32> {
        match self.table.value(column, slot) {
            Value::Text(id) => Some(id),
            _ => None,
        }
    }

    pub fn list(&self, column: usize, slot: u32) -> Option<&'a [u8]> {
        match self.table.value(column, slot) {
            Value::List(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn string(&self, id: u32) -> Option<&'a [u8]> {
        self.strings.get(id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableHour {
    pub inserted: Vec<u32>,
    pub deleted: Vec<(u32, u128)>,
    written_cols: Vec<Vec<u32>>,
    written_dirty: Vec<u16>,
    written_unsorted: Vec<bool>,
    written_mask: u64,
    pub touched: Vec<u32>,
    pub status_changed: bool,
    pub present: bool,
    pub whole: bool,
    pub appended: u32,
    pub appended_from: u64,
    pub forgotten: Vec<std::ops::Range<u64>>,
    born_written: Vec<(u32, u16)>,
    pub previous: Vec<(u32, u16, Kept)>,
    pub dropped: Dropped,
    pub witnessed: Vec<u32>,
    same_view: bool,
    truncated_before: bool,
}

impl TableHour {
    pub fn view_kept(&self) -> bool {
        self.same_view && self.inserted.is_empty() && self.deleted.is_empty()
    }

    pub fn note_written(&mut self, slot: u32, column: u16) {
        let col = usize::from(column);
        if self.written_cols.len() <= col {
            let _label = label("hour log");
            self.written_cols.resize_with(col + 1, Vec::new);
            self.written_unsorted.resize(col + 1, false);
        }
        let vec = &mut self.written_cols[col];
        if let Some(&last) = vec.last() {
            if slot == last {
                return;
            }
            if slot < last {
                self.written_unsorted[col] = true;
            }
        } else {
            log_push(&mut self.written_dirty, column);
            if col < 64 {
                self.written_mask |= 1u64 << col;
            }
        }
        log_push(vec, slot);
    }

    pub fn settle_written(&mut self) {
        if self.written_dirty.len() > 1 {
            self.written_dirty.sort_unstable();
        }
        for &column in &self.written_dirty {
            let col = usize::from(column);
            if self.written_unsorted[col] {
                let slots = &mut self.written_cols[col];
                slots.sort_unstable();
                slots.dedup();
                self.written_unsorted[col] = false;
            }
        }
    }

    pub fn clear_written(&mut self) {
        for column in self.written_dirty.drain(..) {
            let col = usize::from(column);
            self.written_cols[col].clear();
            self.written_unsorted[col] = false;
        }
        self.written_mask = 0;
    }

    #[inline]
    pub fn has_written(&self) -> bool {
        !self.written_dirty.is_empty()
    }

    #[inline]
    pub fn has_written_col(&self, column: usize) -> bool {
        if column < 64 {
            (self.written_mask & (1u64 << column)) != 0
        } else {
            self.written_cols.get(column).is_some_and(|slots| !slots.is_empty())
        }
    }

    #[inline]
    pub fn has_written_any(&self, mut pred: impl FnMut(usize) -> bool) -> bool {
        self.written_dirty.iter().any(|&column| pred(usize::from(column)))
    }

    #[inline]
    pub fn written_col(&self, column: usize) -> &[u32] {
        self.written_cols.get(column).map_or(&[], Vec::as_slice)
    }

    #[inline]
    pub fn written_columns(&self) -> impl Iterator<Item = (u16, &[u32])> + '_ {
        self.written_dirty.iter().map(|&column| (column, self.written_cols[usize::from(column)].as_slice()))
    }

    pub fn written_len(&self) -> usize {
        self.written_dirty.iter().map(|&column| self.written_cols[usize::from(column)].len()).sum()
    }

    pub fn written_capacity(&self) -> usize {
        self.written_cols.capacity() + self.written_dirty.capacity() + self.written_unsorted.capacity()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    width: usize,
    keys: Vec<u128>,
    cells: Vec<Kept>,
}

impl Dropped {
    fn push(&mut self, key: u128, cells: impl ExactSizeIterator<Item = Kept>) {
        self.width = cells.len();
        self.keys.push(key);
        self.cells.extend(cells);
    }

    fn clear(&mut self) {
        self.keys.clear();
        self.cells.clear();
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn row(&self, at: usize) -> &[Kept] {
        self.cells.get(at * self.width..(at + 1) * self.width).unwrap_or(&[])
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u128, &[Kept])> + '_ {
        self.keys.iter().zip(self.cells.chunks(self.width.max(1)).chain(std::iter::repeat(&[][..])))
    }

    pub fn bytes(&self) -> usize {
        self.keys.capacity() * 16 + self.cells.capacity() * size_of::<Kept>()
    }
}

impl<'a> IntoIterator for &'a Dropped {
    type Item = (&'a u128, &'a [Kept]);
    type IntoIter = Box<dyn Iterator<Item = (&'a u128, &'a [Kept])> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    Unrecorded,
    Missing,
    Number(u64),
    Text(u32),
    List(Box<Box<[u8]>>),
}

impl Kept {
    fn of(value: Value<'_>) -> Self {
        match value {
            Value::Unrecorded => Self::Unrecorded,
            Value::Missing => Self::Missing,
            Value::Number(bits) => Self::Number(bits),
            Value::Text(id) => Self::Text(id),
            Value::List(bytes) => Self::List(Box::new(bytes.into())),
        }
    }

    pub fn value(&self) -> Value<'_> {
        match self {
            Self::Unrecorded => Value::Unrecorded,
            Self::Missing => Value::Missing,
            Self::Number(bits) => Value::Number(*bits),
            Self::Text(id) => Value::Text(*id),
            Self::List(bytes) => Value::List(bytes),
        }
    }
}

#[derive(Default)]
pub struct HourLog {
    pub tables: Vec<TableHour>,
    present: Vec<usize>,
    unsettled: Vec<usize>,
    unsettled_marks: Vec<bool>,
}

impl HourLog {
    pub fn present(&self) -> &[usize] {
        &self.present
    }
}

pub struct Store {
    tables: Vec<TableState>,
    kinds: Vec<Vec<Kind>>,
    keeps: Vec<bool>,
    previous: Vec<bool>,
    dropped: Vec<bool>,
    strings: Strings,
    log: HourLog,
    hour: i32,
    hour_seq: u64,
    born: Vec<Flags>,
    given: Vec<Flags>,
    scratch: Vec<u8>,
    list: Vec<u8>,
    source: std::sync::Mutex<Option<Box<dyn StringSource + Send>>>,
    encoder: Option<crate::unit::Encoder>,
    moves: Vec<(usize, Vec<Option<u32>>)>,
    unwritten: Vec<u64>,
    run_first: Option<i32>,
    whole: bool,
    unrecorded_given: Vec<(usize, u16, u32)>,
    logs: Vec<bool>,
    freezeable: Vec<bool>,
    appended: Vec<Option<Box<TableState>>>,
    reads: Vec<Option<bool>>,
}

impl Store {
    pub fn new(kinds: Vec<Vec<Kind>>, keeps: Vec<bool>) -> Self {
        let tables = kinds.iter().map(|kinds| TableState::new(kinds).holding_lists(ListPolicy::TIGHT)).collect();
        let count = kinds.len();
        Self {
            tables,
            keeps,
            previous: vec![false; count],
            dropped: vec![false; count],
            strings: Strings::default(),
            log: HourLog {
                tables: vec![TableHour::default(); count],
                present: Vec::new(),
                unsettled: Vec::new(),
                unsettled_marks: vec![false; count],
            },
            hour: 0,
            hour_seq: 0,
            born: vec![Flags::default(); count],
            given: vec![Flags::default(); count],
            scratch: Vec::new(),
            list: Vec::new(),
            source: std::sync::Mutex::new(None),
            encoder: None,
            moves: Vec::new(),
            unwritten: vec![0; count],
            run_first: None,
            whole: false,
            unrecorded_given: Vec::new(),
            logs: vec![false; count],
            freezeable: vec![false; count],
            appended: (0..count).map(|_| None).collect(),
            reads: vec![None; count],
            kinds,
        }
    }

    pub fn set_freezeable(&mut self, freezeable: Vec<bool>) {
        if freezeable.len() == self.tables.len() {
            self.freezeable = freezeable;
        }
    }

    pub fn thaw(&mut self, table: usize) {
        if let Some(held) = self.tables.get_mut(table) {
            held.note_hour_touch(self.hour_seq);
            held.ensure_thawed();
        }
    }

    pub fn thaw_all(&mut self) {
        for table in &mut self.tables {
            table.thaw();
        }
    }

    pub fn read_this_hour(&self, table: usize) -> Option<bool> {
        self.reads.get(table).copied().flatten()
    }

    pub fn declare_logs(&mut self, logs: &[bool]) -> io::Result<()> {
        if logs.len() != self.tables.len() {
            return Err(invalid(format!("Logs declared for {} tables of a store of {}", logs.len(), self.tables.len())));
        }
        if let Some(table) = self.tables.iter().position(|table| table.slots > 0 || table.count > 0) {
            return Err(invalid(format!("Table {table} is declared a log or state after it holds rows")));
        }
        self.set_logs(logs.to_vec());
        Ok(())
    }

    fn set_logs(&mut self, logs: Vec<bool>) {
        for (table, &log) in logs.iter().enumerate() {
            self.tables[table].log = log;
            self.appended[table] = log.then(|| Box::new(TableState::new(&self.kinds[table]).holding_lists(ListPolicy::TIGHT)));
        }
        if let Some(encoder) = &mut self.encoder {
            encoder.declare_logs(&logs);
        }
        self.logs = logs;
    }

    pub fn logs(&self) -> &[bool] {
        &self.logs
    }

    pub fn unwritten(&self) -> &[u64] {
        &self.unwritten
    }

    pub fn take_moves(&mut self) -> Vec<(usize, Vec<Option<u32>>)> {
        std::mem::take(&mut self.moves)
    }

    pub fn attach(&mut self, mut encoder: crate::unit::Encoder) {
        encoder.declare_logs(&self.logs);
        self.encoder = Some(encoder);
    }

    pub fn encoder(&self) -> Option<&crate::unit::Encoder> {
        self.encoder.as_ref()
    }

    pub fn encoder_mut(&mut self) -> Option<&mut crate::unit::Encoder> {
        self.encoder.as_mut()
    }

    pub fn read_strings_from(&mut self, source: Box<dyn StringSource + Send>) {
        *self.source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(source);
    }

    pub fn status(&mut self, table: usize, status: Status, read: bool, sampled: Option<i32>, sectioned: bool) -> io::Result<()> {
        if let Status::Unavailable { reason } = status {
            self.hold_again(reason)?;
        }
        if let Some(encoder) = &mut self.encoder {
            encoder.status(table, crate::unit::HourStatus { status, read, sampled });
        }
        let keeps = self.keeps.get(table).copied().unwrap_or(false);
        if let Some(held) = self.reads.get_mut(table) {
            *held = Some(read);
        }
        let state = self.tables.get_mut(table).ok_or_else(|| invalid(format!("No table {table}")))?;
        if keeps && sectioned && matches!(status, Status::Truncated { .. })
            && let Some(Last::Held(read)) = state.last
        {
            state.ensure_thawed();
            let _label = label("store: last read kept apart");
            let mut apart = state.clone();
            apart.last = None;
            apart.index = None;
            state.last = Some(Last::Apart(Box::new(apart), read));
        }
        state.sampled = sampled;
        self.log.tables[table].truncated_before = matches!(state.status, Status::Truncated { .. });
        if !matches!(status, Status::Truncated { .. }) {
            state.view.clear();
        }
        if state.status != status {
            state.status = status;
            if !self.log.tables[table].present {
                self.log.tables[table].present = true;
                self.log.present.push(table);
            }
            if !self.log.unsettled_marks[table] {
                self.log.unsettled_marks[table] = true;
                self.log.unsettled.push(table);
            }
            self.log.tables[table].status_changed = true;
        }
        Ok(())
    }

    pub fn after(&mut self, table: usize, sectioned: bool) {
        if !self.keeps.get(table).copied().unwrap_or(false) {
            return;
        }
        let state = &mut self.tables[table];
        if state.status != Status::Complete {
            return;
        }
        let kept = match &state.last {
            Some(Last::Held(read)) if !sectioned => *read,
            _ => None,
        };
        state.last = Some(Last::Held(state.sampled.or(kept)));
    }

    pub fn tables(&self) -> &[TableState] {
        &self.tables
    }

    pub fn view(&self, table: usize) -> TableView<'_> {
        match &self.appended[table] {
            Some(rows) => TableView { table: rows, kinds: &self.kinds[table], strings: &self.strings, log: Some(&self.tables[table]) },
            None => TableView { table: &self.tables[table], kinds: &self.kinds[table], strings: &self.strings, log: None },
        }
    }

    pub fn keep_previous(&mut self, table: usize) {
        if let Some(held) = self.previous.get_mut(table) {
            *held = true;
        }
    }

    pub fn keep_dropped(&mut self, table: usize) {
        if let Some(held) = self.dropped.get_mut(table) {
            *held = true;
        }
    }

    pub fn index(&mut self, table: usize) {
        if let Some(held) = self.tables.get_mut(table) {
            held.ensure_thawed();
            held.index_keys();
        }
    }

    pub fn intern(&mut self, text: &[u8]) -> io::Result<u32> {
        self.strings.intern(text)
    }

    pub fn restore_log(&mut self, table: usize, count: u64, listed: Listed) -> io::Result<()> {
        let state = self.tables.get_mut(table).ok_or_else(|| invalid(format!("No table {table}")))?;
        if !state.log {
            return Err(invalid(format!("Table {table} holds state: it has no log rows to restore")));
        }
        state.set_log_rows(count, listed);
        Ok(())
    }

    pub fn restore_last(&mut self, table: usize, read: Option<i32>, apart: bool) -> io::Result<()> {
        let state = self.tables.get_mut(table).ok_or_else(|| invalid(format!("No table {table}")))?;
        if apart {
            state.ensure_thawed();
        }
        state.last = Some(if apart {
            let mut kept = state.clone();
            kept.last = None;
            kept.index = None;
            Last::Apart(Box::new(kept), read)
        } else {
            Last::Held(read)
        });
        Ok(())
    }

    pub fn pin_string(&mut self, id: u32, text: &[u8]) -> io::Result<()> {
        self.strings.pin(id, text)
    }

    pub fn table_state(&self, table: usize) -> Option<&TableState> {
        self.tables.get(table)
    }

    pub fn kinds(&self, table: usize) -> &[Kind] {
        &self.kinds[table]
    }

    pub fn strings(&self) -> &Strings {
        &self.strings
    }

    pub fn log(&self) -> &HourLog {
        &self.log
    }

    pub fn hour(&self) -> i32 {
        self.hour
    }

    pub fn first_of_run(&self) -> bool {
        self.whole
    }

    pub fn begin_run(&mut self, first_hour: i32) {
        self.restart();
        self.run_first = Some(first_hour);
        if let Some(encoder) = &mut self.encoder {
            encoder.begin_run(first_hour);
        }
    }

    pub fn begin_run_with_shared_texts(&mut self, first_hour: i32, shared: Arc<SharedTexts>) {
        self.begin_run(first_hour);
        self.strings.next = shared.ends.len() as u32;
        self.strings.shared = Some(shared);
    }

    pub fn clear_run_first(&mut self) {
        self.run_first = None;
    }

    pub fn release(&mut self) {
        self.restart();
    }

    fn restart(&mut self) {
        let kinds = std::mem::take(&mut self.kinds);
        let keeps = std::mem::take(&mut self.keeps);
        let previous = std::mem::take(&mut self.previous);
        let dropped = std::mem::take(&mut self.dropped);
        let source = self.source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let encoder = self.encoder.take();
        let unwritten = std::mem::take(&mut self.unwritten);
        let logs = std::mem::take(&mut self.logs);
        let freezeable = std::mem::take(&mut self.freezeable);
        *self = Self::new(kinds, keeps);
        self.previous = previous;
        self.dropped = dropped;
        self.set_logs(logs);
        self.freezeable = freezeable;
        *self.source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) = source;
        self.encoder = encoder;
        self.unwritten = unwritten;
    }

    pub fn begin_hour(&mut self, hour: i32, appends: &[&[u8]]) -> io::Result<()> {
        if u32::try_from(appends.len()).ok().is_none_or(|count| count > self.strings.room()) {
            return Err(self.strings.full());
        }
        self.clear_log();
        self.hour_seq = self.hour_seq.wrapping_add(1).max(1);
        self.reads.iter_mut().for_each(|read| *read = None);
        let whole = self.run_first == Some(hour);
        if whole {
            self.thaw_all();
        }
        if whole || self.whole {
            for held in &mut self.log.tables {
                held.whole = whole;
            }
        }
        self.whole = whole;
        if let Some(source) = self.source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) {
            source.release();
        }
        {
            let _label = label("strings");
            for text in appends {
                self.strings.append(text);
            }
        }
        self.hour = hour;
        if let Some(encoder) = &mut self.encoder {
            encoder.begin_hour(hour);
        }
        Ok(())
    }

    fn clear_log(&mut self) {
        for &table in &self.log.present {
            let held = &mut self.log.tables[table];
            for &slot in &held.inserted {
                self.born[table].clear(slot);
                self.given[table].clear(slot);
            }
            held.inserted.clear();
            held.deleted.clear();
            held.clear_written();
            held.touched.clear();
            held.status_changed = false;
            held.present = false;
            held.born_written.clear();
            held.previous.clear();
            held.dropped.clear();
            held.witnessed.clear();
            held.same_view = false;
            if held.appended > 0 {
                held.appended = 0;
                if let Some(rows) = &mut self.appended[table] {
                    **rows = TableState::new(&self.kinds[table]).holding_lists(ListPolicy::TIGHT);
                }
            }
            held.forgotten.clear();
        }
        for &table in &self.log.unsettled {
            self.log.unsettled_marks[table] = false;
        }
        self.log.unsettled.clear();
        self.log.present.clear();
    }

    fn hold_again(&mut self, id: u32) -> io::Result<()> {
        if self.strings.get(id).is_some() {
            return Ok(());
        }
        let Store { strings, source, .. } = self;
        match source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Some(source) => strings.named(id, &mut **source),
            None if id >= strings.next() => Err(invalid(format!("String {id} was never added"))),
            None => Err(invalid(format!("String {id} was let go of and no file is given to read it again"))),
        }
    }

    pub fn shed(&mut self) {
        self.clear_log();
        for held in &mut self.log.tables {
            *held = TableHour::default();
        }
        self.log.present = Vec::new();
        self.log.unsettled = Vec::new();
        self.log.unsettled_marks.fill(false);
        for born in self.born.iter_mut().chain(&mut self.given) {
            *born = Flags::default();
        }
        self.scratch = Vec::new();
        self.list = Vec::new();
    }

    pub fn table(&mut self, table: usize) -> io::Result<TableChanges<'_>> {
        if table >= self.tables.len() {
            return Err(invalid(format!("No table {table}")));
        }
        self.tables[table].note_hour_touch(self.hour_seq);
        self.tables[table].ensure_thawed();
        if !self.log.tables[table].present {
            self.log.tables[table].present = true;
            self.log.present.push(table);
        }
        if !self.log.unsettled_marks[table] {
            self.log.unsettled_marks[table] = true;
            self.log.unsettled.push(table);
        }
        Ok(TableChanges { store: self, table, _label: label("store") })
    }

    pub fn settle(&mut self) {
        if self.whole || self.log.unsettled.is_empty() {
            return;
        }
        let Self { tables, log, kinds, unwritten: counted, given, .. } = self;
        for table in log.unsettled.drain(..) {
            log.unsettled_marks[table] = false;
            let held = &mut log.tables[table];
            held.settle_written();
            held.touched.sort_unstable();
            held.touched.dedup();
            if held.inserted.is_empty() && held.deleted.is_empty() {
                continue;
            }
            held.inserted.sort_unstable();
            held.deleted.sort_unstable_by_key(|&(slot, _)| slot);
            let columns = kinds[table].len();
            held.born_written.sort_unstable();
            held.born_written.dedup();
            let given = &given[table];
            let tracked = held.inserted.iter().filter(|&&slot| !given.get(slot)).count();
            if held.born_written.len() != tracked * columns {
                let mut unwritten = Vec::new();
                for &slot in held.inserted.iter().filter(|&&slot| !given.get(slot)) {
                    for column in 0..columns {
                        if held.born_written.binary_search(&(slot, column as u16)).is_err() && tables[table].live.get(slot) {
                            tables[table].columns[column].unrecord(slot);
                            unwritten.push((slot, column as u16));
                        }
                    }
                }
                if let Some(count) = counted.get_mut(table) {
                    *count += unwritten.len() as u64;
                }
                held.born_written.extend(unwritten);
                held.born_written.sort_unstable();
                held.born_written.dedup();
            }
        }
    }

    pub fn end_hour(&mut self, sink: &mut dyn crate::unit::PartSink) -> io::Result<()> {
        self.settle();
        if self.whole {
            self.count_whole_unwritten();
        }
        let Self { tables, log, encoder, kinds, .. } = self;
        if let Some(encoder) = encoder.as_mut().filter(|encoder| encoder.is_on()) {
            for &table in &log.present {
                let held = &log.tables[table];
                if held.inserted.is_empty() && held.deleted.is_empty() {
                    continue;
                }
                let columns = kinds[table].len();
                let keys = &tables[table].keys;
                encoder.lives(table, &held.deleted, &held.inserted, |slot| keys.get(slot));
                for column in 0..columns {
                    for &slot in &held.inserted {
                        encoder.inserted(table, column, tables[table].value(column, slot));
                    }
                }
            }
        }
        let ends_block = encoder.as_ref().is_some_and(crate::unit::Encoder::ends_block);
        if ends_block {
            self.shed();
        }
        let Self { tables, encoder, strings, moves, .. } = self;
        let Some(encoder) = encoder else { return Ok(()) };
        encoder.end_hour(tables, strings, sink)?;
        moves.extend(encoder.take_moves());
        Ok(())
    }

    fn count_whole_unwritten(&mut self) {
        let mut given = std::mem::take(&mut self.unrecorded_given);
        given.sort_unstable();
        given.dedup();
        for (index, table) in self.tables.iter_mut().enumerate() {
            let TableState { live, columns, .. } = table;
            for (column, held) in columns.iter_mut().enumerate() {
                let bits = held.unrecorded_mut();
                let Some(flags) = bits else { continue };
                let key = (index, column as u16);
                let from = given.partition_point(|&(table, at, _)| (table, at) < key);
                let to = given.partition_point(|&(table, at, _)| (table, at) <= key);
                let set = flags.count();
                self.unwritten[index] += (set - given[from..to].iter().filter(|&&(_, _, slot)| flags.get(slot) && live.get(slot)).count()) as u64;
                if set == 0 {
                    *bits = None;
                } else {
                    flags.trim_zeros();
                }
            }
        }
    }

    pub fn end_run(&mut self, sink: &mut dyn crate::unit::PartSink) -> io::Result<()> {
        match &mut self.encoder {
            Some(encoder) => encoder.end_run(&mut self.tables, &self.strings, sink),
            None => Ok(()),
        }
    }

    pub fn end_block(&mut self) {
        let next = self.strings.next;
        let mut named = Flags::default();
        let mut name = |id: u32| {
            if id < next {
                named.set(id);
            }
        };
        for table in &self.tables {
            if let Status::Unavailable { reason } = table.status {
                name(reason);
            }
            if let Some(frozen) = &table.frozen {
                for &id in &frozen.referenced_strings {
                    name(id);
                }
            } else {
                for column in &table.columns {
                    if let ColumnState::Text { ids, unrecorded } = column {
                        for slot in table.live.ones() {
                            if unrecorded.as_ref().is_none_or(|bits| !bits.get(slot)) {
                                name(ids.get(slot) as u32);
                            }
                        }
                    }
                }
            }
            if let Some(Last::Apart(last, _)) = &table.last {
                for column in &last.columns {
                    if let ColumnState::Text { ids, .. } = column {
                        for slot in last.live.ones() {
                            name(ids.get(slot) as u32);
                        }
                    }
                }
            }
        }
        self.strings.retain(&named);
        for table in &mut self.tables {
            if table.frozen.is_none() {
                table.trim();
                table.let_go_index();
            }
        }
        if let Some(source) = self.source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) {
            source.release();
        }
    }

    pub fn trim_tables(&mut self) {
        let _l = label("store: trim");
        for (i, table) in self.tables.iter_mut().enumerate() {
            if table.frozen.is_some() {
                continue;
            }
            table.narrow();
            table.trim();
            table.drop_unused_index();
            if self.freezeable.get(i).copied().unwrap_or(false)
                && (table.touched_since_trim.count <= 6
                    || (table.touched_since_trim.count <= 24 && table.bytes().total() >= 4 << 20))
            {
                table.freeze();
            }
            table.touched_since_trim.count = 0;
        }
        self.strings.drop_text_index();
    }

    pub fn bytes(&self) -> (StoreBytes, Vec<StoreBytes>) {
        let mut total = StoreBytes::default();
        let tables: Vec<StoreBytes> = self.tables.iter().map(TableState::bytes).collect();
        for table in &tables {
            total.add(table);
        }
        total.strings = self.strings.held_bytes();
        (total, tables)
    }

    pub fn resume(&mut self, tables: Vec<TableState>, next: u32) -> io::Result<()> {
        if tables.len() != self.tables.len() {
            return Err(invalid("Resumed tables of another schema"));
        }
        if let Some(table) = (0..tables.len()).find(|&table| tables[table].log != self.logs[table]) {
            let (file, build) = if self.logs[table] { ("state", "a log") } else { ("a log", "state") };
            return Err(invalid(format!("Table {table} is {file} in the file and {build} in this build: a table keeps its class for the run")));
        }
        self.tables = tables;
        for table in &mut self.tables {
            table.set_lists(ListPolicy::TIGHT);
            table.trim();
        }
        self.strings.next = next;
        if let Some(mut source) = self.source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            let held = (0..self.tables.len()).try_for_each(|table| self.hold_named(table, &mut *source));
            *self.source.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(source);
            held?;
        }
        Ok(())
    }

    pub fn hold_named(&mut self, table: usize, source: &mut dyn StringSource) -> io::Result<()> {
        let held = &self.tables[table];
        let mut ids = Vec::new();
        if let Status::Unavailable { reason } = held.status {
            ids.push(reason);
        }
        if let Some(frozen) = &held.frozen {
            ids.extend_from_slice(&frozen.referenced_strings);
        } else {
            for column in &held.columns {
                if let ColumnState::Text { ids: cells, unrecorded } = column {
                    for slot in held.live.ones() {
                        if unrecorded.as_ref().is_none_or(|bits| !bits.get(slot)) {
                            ids.push(cells.get(slot) as u32);
                        }
                    }
                }
            }
        }
        for id in ids {
            self.strings.named(id, source)?;
        }
        Ok(())
    }
}

fn witnessed_between(before: &[u32], after: &[u32], out: &mut Vec<u32>) {
    let (mut at, mut to) = (0, 0);
    loop {
        match (before.get(at), after.get(to)) {
            (Some(a), Some(b)) if a == b => {
                at += 1;
                to += 1;
            }
            (Some(&a), Some(&b)) if a < b => {
                out.push(a);
                at += 1;
            }
            (_, Some(&b)) => {
                out.push(b);
                to += 1;
            }
            (Some(&a), None) => {
                out.push(a);
                at += 1;
            }
            (None, None) => break,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Edits<'a> {
    pub hunks: &'a [(u32, u32, u32)],
    pub items: &'a [u8],
}

pub struct TableChanges<'s> {
    store: &'s mut Store,
    table: usize,
    _label: engine_allocation::labels::Scope,
}

impl TableChanges<'_> {
    fn state(&mut self) -> &mut TableState {
        &mut self.store.tables[self.table]
    }

    fn log(&mut self) -> &mut TableHour {
        &mut self.store.log.tables[self.table]
    }

    pub fn held(&self) -> &TableState {
        &self.store.tables[self.table]
    }

    fn holds_state(&self, what: &str) -> io::Result<()> {
        if self.store.tables[self.table].log {
            return Err(invalid(format!("Table {} is a log: its rows are appended and forgotten, never {what}", self.table)));
        }
        Ok(())
    }

    pub fn append(&mut self, key: u128, cells: &[Option<Cell<'_>>]) -> io::Result<u64> {
        let table = self.table;
        if !self.store.tables[table].log {
            return Err(invalid(format!("Table {table} holds state: its rows are inserted, never appended")));
        }
        let columns = self.store.kinds[table].len();
        if cells.len() != columns {
            return Err(invalid(format!("A row of {} cells appended to log table {table} of {columns} columns", cells.len())));
        }
        let ordinal = self.store.tables[table].count;
        let next = ordinal.checked_add(1).ok_or_else(|| invalid(format!("Log table {table} passes 2^64 rows")))?;
        let mut scratch = std::mem::take(&mut self.store.scratch);
        let checked = cells.iter().enumerate().try_for_each(|(column, cell)| match cell {
            Some(cell) => value_of(self.store.kinds[table][column], *cell, &mut scratch).map(drop),
            None => Ok(()),
        });
        let held = checked.and_then(|()| {
            cells.iter().try_for_each(|cell| match cell {
                Some(Cell::Bytes(id)) => self.store.hold_again(*id),
                _ => Ok(()),
            })
        });
        if let Err(error) = held {
            self.store.scratch = scratch;
            return Err(error);
        }
        let _label = label("hour log");
        let Store { kinds, appended, encoder, .. } = &mut *self.store;
        let rows = appended[table].as_mut().expect("a log's hour rows");
        let at = rows.slots;
        let result: io::Result<()> = (|| {
            if !valid_slot(at) {
                return Err(past_slots(format_args!("Log table {table}'s hour")));
            }
            rows.insert_at(at, key)?;
            if let Some(encoder) = encoder.as_mut() {
                encoder.append_row(table, ordinal, key)?;
            }
            for (column, cell) in cells.iter().enumerate() {
                let value = match cell {
                    Some(cell) => value_of(kinds[table][column], *cell, &mut scratch)?,
                    None => Value::Unrecorded,
                };
                match value {
                    Value::Unrecorded => rows.unrecord_cell(column, at)?,
                    value => rows.put_cell(column, at, value)?,
                }
                if let Some(encoder) = encoder.as_mut() {
                    encoder.inserted(table, column, value);
                }
            }
            Ok(())
        })();
        self.store.scratch = scratch;
        result?;
        let Store { tables, log, .. } = &mut *self.store;
        let state = &mut tables[table];
        state.count = next;
        state.listed.append(ordinal);
        let hour = &mut log.tables[table];
        if hour.appended == 0 {
            hour.appended_from = ordinal;
        }
        hour.appended += 1;
        Ok(ordinal)
    }

    pub fn forget(&mut self, ordinal: u64) -> io::Result<()> {
        self.forget_run(ordinal, 1)
    }

    pub fn forget_run(&mut self, first: u64, count: u64) -> io::Result<()> {
        let table = self.table;
        let state = &mut self.store.tables[table];
        if !state.log {
            return Err(invalid(format!("Table {table} holds state: its rows are deleted, never forgotten")));
        }
        if count == 0 {
            return Ok(());
        }
        let end = first.checked_add(count).filter(|&end| end <= state.count).ok_or_else(|| {
            let past = first.max(state.count);
            invalid(format!("Log table {table} forgets row {past}, which it never appended"))
        })?;
        if !state.listed.all(first, end) {
            let forgotten = (first..end).find(|&ordinal| !state.listed.get(ordinal)).unwrap_or(first);
            return Err(invalid(format!("Log table {table} forgets row {forgotten}, which it forgot before")));
        }
        self.forgotten(first..end);
        Ok(())
    }

    fn forgotten(&mut self, run: std::ops::Range<u64>) {
        if run.is_empty() {
            return;
        }
        let table = self.table;
        self.store.tables[table].listed.clear_range(run.start, run.end);
        if let Some(encoder) = &mut self.store.encoder {
            encoder.forget_rows(table, run.start, run.end - run.start);
        }
        let forgotten = &mut self.store.log.tables[table].forgotten;
        match forgotten.last_mut() {
            Some(last) if last.end == run.start => last.end = run.end,
            _ => log_push(forgotten, run),
        }
    }

    pub fn read_rows(&mut self, slots: &[u32]) -> io::Result<()> {
        self.holds_state("read in part")?;
        let table = self.table;
        let Store { tables, log, .. } = &mut *self.store;
        let state = &mut tables[table];
        if let Some(&slot) = slots.iter().find(|&&slot| !state.live.get(slot)) {
            return Err(invalid(format!("A partly read table reads slot {slot}, which holds no row")));
        }
        let hour = &mut log.tables[table];
        hour.witnessed.clear();
        hour.same_view = hour.truncated_before && state.view == slots;
        if !hour.same_view {
            if hour.truncated_before {
                hour.witnessed.extend_from_slice(&state.view);
            }
            state.view.clear();
            state.view.extend_from_slice(slots);
        }
        if let Some(encoder) = &mut self.store.encoder {
            encoder.read_rows(self.table, slots);
        }
        Ok(())
    }

    pub fn read_done(&mut self) {
        let table = self.table;
        if self.store.tables[table].log {
            return;
        }
        if self.store.whole {
            let state = &mut self.store.tables[table];
            state.view.clear();
            state.view.extend(state.live.ones());
            let hour = &mut self.store.log.tables[table];
            hour.witnessed.clear();
            hour.same_view = false;
            return;
        }
        let hour = &mut self.store.log.tables[table];
        if hour.view_kept() {
            return;
        }
        if std::mem::take(&mut hour.same_view) {
            hour.witnessed.extend_from_slice(&self.store.tables[table].view);
        }
        let inserted = std::mem::take(&mut self.store.log.tables[table].inserted);
        let state = &mut self.store.tables[table];
        let live = &state.live;
        state.view.retain(|&slot| live.get(slot));
        state.view.extend_from_slice(&inserted);
        state.view.sort_unstable();
        state.view.dedup();
        let hour = &mut self.store.log.tables[table];
        hour.inserted = inserted;
        if hour.truncated_before {
            let before = std::mem::take(&mut hour.witnessed);
            witnessed_between(&before, &state.view, &mut hour.witnessed);
        }
    }

    pub fn slot(&mut self, key: u128) -> Option<u32> {
        self.slot_of(key, None)
    }

    pub fn slot_of(&mut self, key: u128, hint: Option<u32>) -> Option<u32> {
        if self.store.tables[self.table].log {
            return None;
        }
        self.state().slot_of(key, hint)
    }

    pub fn insert(&mut self, key: u128) -> io::Result<u32> {
        self.holds_state("inserted")?;
        let slot = self.lowest_free()?;
        self.insert_at(slot, key)?;
        Ok(slot)
    }

    fn lowest_free(&mut self) -> io::Result<u32> {
        let table = self.table;
        self.state().lowest_free().ok_or_else(|| past_slots(format_args!("Table {table}")))
    }

    pub fn insert_at(&mut self, slot: u32, key: u128) -> io::Result<()> {
        self.inserting(slot, key, false)
    }

    pub fn insert_given_at(&mut self, slot: u32, key: u128) -> io::Result<()> {
        self.inserting(slot, key, true)
    }

    pub fn insert_given(&mut self, key: u128) -> io::Result<u32> {
        self.holds_state("inserted")?;
        let slot = self.lowest_free()?;
        self.inserting(slot, key, true)?;
        Ok(slot)
    }

    fn inserting(&mut self, slot: u32, key: u128, given: bool) -> io::Result<()> {
        self.holds_state("inserted")?;
        if !valid_slot(slot) {
            return Err(past_slots(format_args!("Table {}", self.table)));
        }
        self.state().insert_at(slot, key)?;
        if self.store.whole && given {
            return Ok(());
        }
        if self.store.whole {
            for column in &mut self.store.tables[self.table].columns {
                column.unrecord(slot);
            }
            return Ok(());
        }
        self.store.born[self.table].set(slot);
        if given {
            self.store.given[self.table].set(slot);
        }
        log_push(&mut self.log().inserted, slot);
        Ok(())
    }

    pub fn delete(&mut self, slot: u32) -> io::Result<()> {
        self.holds_state("deleted")?;
        if !self.store.whole && (self.store.previous[self.table] || self.store.dropped[self.table]) && self.store.tables[self.table].live.get(slot) {
            let _label = label(KEPT_LABEL);
            let Store { tables, log, .. } = &mut *self.store;
            let state = &tables[self.table];
            log.tables[self.table].dropped.push(state.keys.get(slot), (0..state.columns.len()).map(|column| Kept::of(state.value(column, slot))));
        }
        let key = self.state().delete(slot)?;
        if self.store.whole {
            let table = self.table;
            self.store.unrecorded_given.retain(|&(held, _, at)| held != table || at != slot);
            return Ok(());
        }
        log_push(&mut self.log().deleted, (slot, key));
        Ok(())
    }

    fn note(&mut self, slot: u32, column: usize) {
        if self.store.whole {
            return;
        }
        if self.store.born[self.table].get(slot) {
            if self.store.given[self.table].get(slot) {
                return;
            }
            log_push(&mut self.store.log.tables[self.table].born_written, (slot, column as u16));
        } else {
            self.store.log.tables[self.table].note_written(slot, column as u16);
        }
    }

    fn event(&mut self, slot: u32, column: usize, new: Value<'_>) {
        let table = self.table;
        let Store { tables, encoder, born, previous, log, whole, .. } = &mut *self.store;
        if born[table].get(slot) {
            return;
        }
        let need_prev = previous[table] && !*whole;
        let need_enc = encoder.as_ref().is_some_and(|encoder| encoder.is_on());
        if !need_prev && !need_enc {
            return;
        }
        let held = &tables[table].columns[column];
        let old = held.value(slot);
        if need_prev {
            let _label = label(KEPT_LABEL);
            log.tables[table].previous.push((slot, column as u16, Kept::of(old)));
        }
        let Some(encoder) = encoder.as_mut().filter(|encoder| encoder.is_on()) else { return };
        if matches!(held, ColumnState::List { .. }) {
            encoder.list(table, column, slot, old, new);
        } else {
            encoder.number(table, column, slot, old, new);
        }
    }

    fn live(&self, slot: u32) -> io::Result<()> {
        if self.store.tables[self.table].live.get(slot) {
            Ok(())
        } else {
            Err(invalid(format!("A change names slot {slot}, which holds no row")))
        }
    }

    fn put(&mut self, slot: u32, column: usize, value: Value<'_>) -> io::Result<()> {
        let state = &mut self.store.tables[self.table];
        let slots = state.slots as usize;
        let held = state.columns.get_mut(column).ok_or_else(|| invalid(format!("No column {column}")))?;
        held.put(slot, value, slots, state.lists)
    }

    pub fn write(&mut self, slot: u32, column: usize, cell: Cell<'_>) -> io::Result<()> {
        self.holds_state("written")?;
        self.live(slot)?;
        let kind = self.store.kinds[self.table].get(column).copied().ok_or_else(|| invalid(format!("No column {column}")))?;
        let mut scratch = std::mem::take(&mut self.store.scratch);
        let result = value_of(kind, cell, &mut scratch).and_then(|value| self.put_value(slot, column, value));
        self.store.scratch = scratch;
        result
    }

    pub fn put_value(&mut self, slot: u32, column: usize, value: Value<'_>) -> io::Result<()> {
        self.holds_state("written")?;
        if let Value::Text(id) = value {
            self.store.hold_again(id)?;
        }
        if value == Value::Unrecorded {
            return self.unrecord(slot, column);
        }
        if column >= self.store.kinds[self.table].len() {
            return Err(invalid(format!("No column {column}")));
        }
        self.event(slot, column, value);
        self.put(slot, column, value)?;
        self.note(slot, column);
        Ok(())
    }

    pub fn rewrite(&mut self, slot: u32, column: usize) -> io::Result<()> {
        self.holds_state("written")?;
        self.live(slot)?;
        if column >= self.store.kinds[self.table].len() {
            return Err(invalid(format!("No column {column}")));
        }
        let mut list = std::mem::take(&mut self.store.list);
        let held = match self.store.tables[self.table].columns[column].value(slot) {
            Value::List(bytes) => {
                list.clear();
                list.extend_from_slice(bytes);
                None
            }
            other => Some(other.owned_scalar()),
        };
        let value = match held {
            None => Value::List(&list),
            Some(value) => value,
        };
        self.event(slot, column, value);
        self.store.list = list;
        self.note(slot, column);
        Ok(())
    }

    pub fn offer(&mut self, slot: u32, column: usize, cell: Cell<'_>) -> io::Result<bool> {
        self.holds_state("offered")?;
        self.live(slot)?;
        let kind = self.store.kinds[self.table].get(column).copied().ok_or_else(|| invalid(format!("No column {column}")))?;
        let mut scratch = std::mem::take(&mut self.store.scratch);
        let result = value_of(kind, cell, &mut scratch).and_then(|value| {
            if self.store.tables[self.table].value(column, slot) == value {
                return Ok(false);
            }
            self.put_value(slot, column, value).map(|()| true)
        });
        self.store.scratch = scratch;
        result
    }

    pub fn add(&mut self, slot: u32, column: usize, difference: u64) -> io::Result<()> {
        self.holds_state("added to")?;
        self.live(slot)?;
        let kind = self.store.kinds[self.table].get(column).copied().ok_or_else(|| invalid(format!("No column {column}")))?;
        let held = self.store.tables[self.table].columns[column].held(slot);
        let Value::Number(bits) = held else {
            return Err(invalid(format!("ADD to a {held:?} cell at slot {slot}")));
        };
        let new = Value::Number(at_width(kind, bits.wrapping_add(difference)));
        self.event(slot, column, new);
        self.put(slot, column, new)?;
        self.note(slot, column);
        Ok(())
    }

    pub fn edit(&mut self, slot: u32, column: usize, edits: Edits<'_>) -> io::Result<()> {
        self.holds_state("edited")?;
        self.live(slot)?;
        let kind = self.store.kinds[self.table].get(column).copied().ok_or_else(|| invalid(format!("No column {column}")))?;
        let width = item_width(kind);
        let mut cell = std::mem::take(&mut self.store.list);
        cell.clear();
        let result = (|| {
            let Value::List(held) = self.store.tables[self.table].columns[column].held(slot) else {
                return Err(invalid("PATCH to a cell that is not a list"));
            };
            let (mut from, mut item) = (0_usize, 0_usize);
            for &(skip, removed, inserted) in edits.hunks {
                let kept = from + skip as usize * width;
                cell.extend_from_slice(held.get(from..kept).ok_or_else(|| invalid("PATCH keeps items past its cell"))?);
                from = kept + removed as usize * width;
                if from > held.len() {
                    return Err(invalid("PATCH removes items past its cell"));
                }
                let end = item + inserted as usize * width;
                cell.extend_from_slice(edits.items.get(item..end).ok_or_else(|| invalid("PATCH ends inside its items"))?);
                item = end;
            }
            cell.extend_from_slice(&held[from..]);
            if item != edits.items.len() {
                return Err(invalid("PATCH carries items past its edits"));
            }
            Ok(())
        })();
        let result = result.and_then(|()| {
            self.event(slot, column, Value::List(&cell));
            self.put(slot, column, Value::List(&cell))
        });
        self.store.list = cell;
        result?;
        self.note(slot, column);
        Ok(())
    }

    pub fn fill(&mut self, column: usize, cell: Cell<'_>, except: &[u32]) -> io::Result<Vec<u32>> {
        self.holds_state("filled")?;
        let slots: Vec<u32> = {
            let state = &self.store.tables[self.table];
            let mut except = except.iter().peekable();
            state
                .live
                .ones()
                .filter(|slot| {
                    while except.next_if(|&&held| held < *slot).is_some() {}
                    except.peek() != Some(&slot)
                })
                .collect()
        };
        for &slot in &slots {
            self.write(slot, column, cell)?;
        }
        Ok(slots)
    }

    pub fn unrecord(&mut self, slot: u32, column: usize) -> io::Result<()> {
        self.holds_state("unrecorded")?;
        self.live(slot)?;
        if column >= self.store.kinds[self.table].len() {
            return Err(invalid(format!("No column {column}")));
        }
        self.event(slot, column, Value::Unrecorded);
        self.store.tables[self.table].columns.get_mut(column).ok_or_else(|| invalid(format!("No column {column}")))?.unrecord(slot);
        if self.store.whole {
            self.store.unrecorded_given.push((self.table, column as u16, slot));
        }
        self.note(slot, column);
        Ok(())
    }

    pub fn touch(&mut self, slot: u32) -> io::Result<()> {
        self.holds_state("touched")?;
        self.live(slot)?;
        if !self.store.whole {
            log_push(&mut self.log().touched, slot);
        }
        if let Some(encoder) = &mut self.store.encoder {
            encoder.touch(self.table, slot);
        }
        Ok(())
    }
}
