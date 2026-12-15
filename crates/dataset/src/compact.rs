use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;

use engine_allocation::zstd::{Compressor, Decompressor, Holder};

static ZSTD_COMPACT: Holder = Holder::new("zstd: compact store");

thread_local! {
    static ZSTD_COMP: RefCell<Option<Compressor>> = const { RefCell::new(None) };
    static ZSTD_DECOMP: RefCell<Option<Decompressor>> = const { RefCell::new(None) };
}

fn new_compact_compressor() -> Option<Compressor> {
    let mut c = Compressor::new(&ZSTD_COMPACT, 1).ok()?;
    let _ = c.cap_window(1, 15);
    Some(c)
}

fn compress_compact(c: &mut Compressor, raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(engine_allocation::zstd::bound(raw.len()));
    c.compress_append(raw, &mut out).ok()?;
    Some(out)
}

pub(crate) fn zstd_compress_block(raw: &[u8]) -> Option<Vec<u8>> {
    let kept = ZSTD_COMP.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = new_compact_compressor();
        }
        compress_compact(held.as_mut()?, raw)
    });
    match kept.ok().flatten() {
        Some(done) => Some(done),
        None => compress_compact(&mut new_compact_compressor()?, raw),
    }
}

pub(crate) fn zstd_decompress_block(stored: &[u8], raw_len: usize) -> Vec<u8> {
    let kept = ZSTD_DECOMP.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = Decompressor::new(&ZSTD_COMPACT).ok();
        }
        let mut out = Vec::with_capacity(raw_len);
        held.as_mut()?.decompress_append(stored, &mut out).ok()?;
        Some(out)
    });
    match kept.ok().flatten() {
        Some(done) => done,
        None => {
            let mut d = Decompressor::new(&ZSTD_COMPACT).expect("zstd decompressor");
            let mut out = Vec::with_capacity(raw_len);
            d.decompress_append(stored, &mut out).expect("valid frozen compact block");
            out
        }
    }
}

use widget_data::model::{Cell, Codec, Column, Paint, Reader, RowKey, Table, Writer};
use widget_data::missing::Missing;
use widget_data::{Fixed, Value};

use crate::rows::Population;
use crate::state::{FastHash, State};

const TAG_EMPTY_MAX: u8 = 63;
const TAG_ZERO: u8 = 64;
const TAG_I64_INT: u8 = 65;
const TAG_I64_FIXED: u8 = 66;
const TAG_INT: u8 = 67;
const TAG_PALETTE: u8 = 68;
const TAG_INLINE: u8 = 69;

const PALETTE_CAP: usize = 8_192;

const BLOCK_TARGET: usize = 512;
const BLOCK_SPLIT: usize = 768;
const BLOCK_MERGE: usize = 128;
const FREEZE_MIN_ROWS: usize = 8;

#[inline]
fn zigzag(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

#[inline]
fn unzigzag(z: u64) -> i64 {
    ((z >> 1) as i64) ^ -((z & 1) as i64)
}

#[inline]
fn put_varu64(buf: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        buf.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

#[inline]
fn take_varu64(src: &[u8], at: &mut usize) -> u64 {
    let mut out = 0u64;
    let mut shift = 0u32;
    loop {
        let b = src[*at];
        *at += 1;
        out |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return out;
        }
        shift += 7;
    }
}

fn should_intern(cell: &Cell) -> bool {
    matches!(
        cell,
        Cell::Text(_)
            | Cell::Art(_)
            | Cell::Paint(Paint::Role(_) | Paint::Series(_) | Paint::Recorded(_))
            | Cell::Value(Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_))
    )
}

#[derive(Default)]
struct LiveBlock {
    key_spans: Vec<(u32, u32)>,
    key_heap: Vec<u8>,
    key_dead: usize,
    spans: Vec<(u32, u32)>,
    heap: Vec<u8>,
    dead: usize,
    idle: u8,
}

impl LiveBlock {
    #[inline]
    fn len(&self) -> usize {
        self.key_spans.len()
    }

    #[inline]
    fn row_key_str(&self, local: usize) -> &str {
        let (off, len) = self.key_spans[local];
        std::str::from_utf8(&self.key_heap[off as usize..(off + len) as usize]).expect("compact store key is utf-8")
    }

    #[inline]
    fn row_bytes(&self, local: usize) -> &[u8] {
        let (off, len) = self.spans[local];
        &self.heap[off as usize..(off + len) as usize]
    }

    fn alloc_key(&mut self, key: &str) -> (u32, u32) {
        let bytes = key.as_bytes();
        if self.key_heap.len().saturating_add(bytes.len()) > u32::MAX as usize {
            self.compact_keys();
        }
        let off = u32::try_from(self.key_heap.len()).expect("block key heap fits u32");
        let len = u32::try_from(bytes.len()).expect("row key fits u32");
        self.key_heap.extend_from_slice(bytes);
        (off, len)
    }

    fn alloc_row(&mut self, encoded: &[u8]) -> (u32, u32) {
        if self.heap.len().saturating_add(encoded.len()) > u32::MAX as usize {
            self.compact_rows();
        }
        let off = u32::try_from(self.heap.len()).expect("block heap fits u32");
        let len = u32::try_from(encoded.len()).expect("encoded row fits u32");
        self.heap.extend_from_slice(encoded);
        (off, len)
    }

    fn push_raw(&mut self, key: &str, encoded: &[u8]) {
        let ks = self.alloc_key(key);
        let rs = self.alloc_row(encoded);
        self.key_spans.push(ks);
        self.spans.push(rs);
        self.idle = 0;
    }

    fn compact_rows(&mut self) {
        let live = self.heap.len().saturating_sub(self.dead);
        let mut next = Vec::with_capacity(live);
        for span in &mut self.spans {
            let (off, len) = *span;
            let new_off = u32::try_from(next.len()).expect("compacted block heap fits u32");
            next.extend_from_slice(&self.heap[off as usize..(off + len) as usize]);
            *span = (new_off, len);
        }
        self.heap = next;
        self.dead = 0;
    }

    fn compact_keys(&mut self) {
        let live = self.key_heap.len().saturating_sub(self.key_dead);
        let mut next = Vec::with_capacity(live);
        for span in &mut self.key_spans {
            let (off, len) = *span;
            let new_off = u32::try_from(next.len()).expect("compacted block key heap fits u32");
            next.extend_from_slice(&self.key_heap[off as usize..(off + len) as usize]);
            *span = (new_off, len);
        }
        self.key_heap = next;
        self.key_dead = 0;
    }

    fn maybe_compact(&mut self) {
        if self.dead > 4_096 && self.dead.saturating_mul(3) >= self.heap.len() {
            self.compact_rows();
        }
        if self.key_dead > 4_096 && self.key_dead.saturating_mul(3) >= self.key_heap.len() {
            self.compact_keys();
        }
    }

    fn shrink_excess(&mut self) {
        if self.dead > 0 {
            self.compact_rows();
        }
        if self.key_dead > 0 {
            self.compact_keys();
        }
        if self.key_spans.capacity() > self.key_spans.len().saturating_add(32) {
            self.key_spans.shrink_to_fit();
        }
        if self.key_heap.capacity() > self.key_heap.len().saturating_add(512) {
            self.key_heap.shrink_to_fit();
        }
        if self.spans.capacity() > self.spans.len().saturating_add(32) {
            self.spans.shrink_to_fit();
        }
        if self.heap.capacity() > self.heap.len().saturating_add(512) {
            self.heap.shrink_to_fit();
        }
    }

    fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.key_spans.capacity() * size_of::<(u32, u32)>()
            + self.key_heap.capacity()
            + self.spans.capacity() * size_of::<(u32, u32)>()
            + self.heap.capacity()
    }

    fn freeze(&self) -> Option<FrozenBlock> {
        let n = self.len();
        if n < FREEZE_MIN_ROWS || n > u16::MAX as usize {
            return None;
        }
        let est = self.key_heap.len().saturating_sub(self.key_dead)
            + self.heap.len().saturating_sub(self.dead)
            + n * 4;
        let mut raw = Vec::with_capacity(est);
        for i in 0..n {
            let (koff, klen) = self.key_spans[i];
            let (roff, rlen) = self.spans[i];
            put_varu64(&mut raw, u64::from(klen));
            raw.extend_from_slice(&self.key_heap[koff as usize..(koff + klen) as usize]);
            put_varu64(&mut raw, u64::from(rlen));
            raw.extend_from_slice(&self.heap[roff as usize..(roff + rlen) as usize]);
        }
        let raw_len = u32::try_from(raw.len()).ok()?;
        let compressed = zstd_compress_block(&raw)?.into_boxed_slice();
        if compressed.len() + size_of::<FrozenBlock>() >= self.memory_bytes() {
            return None;
        }
        Some(FrozenBlock { len: n as u16, raw_len, compressed })
    }
}

struct FrozenBlock {
    len: u16,
    raw_len: u32,
    compressed: Box<[u8]>,
}

impl FrozenBlock {
    fn decompress(&self) -> Vec<u8> {
        zstd_decompress_block(&self.compressed, self.raw_len as usize)
    }

    fn thaw(&self) -> LiveBlock {
        let raw = self.decompress();
        let n = usize::from(self.len);
        let mut key_spans = Vec::with_capacity(n);
        let mut spans = Vec::with_capacity(n);
        let mut key_heap = Vec::with_capacity(raw.len() / 2);
        let mut heap = Vec::with_capacity(raw.len() / 2);
        let mut cur = 0usize;
        for _ in 0..n {
            let klen = take_varu64(&raw, &mut cur) as usize;
            let koff = key_heap.len() as u32;
            key_heap.extend_from_slice(&raw[cur..cur + klen]);
            cur += klen;
            key_spans.push((koff, klen as u32));
            let rlen = take_varu64(&raw, &mut cur) as usize;
            let roff = heap.len() as u32;
            heap.extend_from_slice(&raw[cur..cur + rlen]);
            cur += rlen;
            spans.push((roff, rlen as u32));
        }
        debug_assert_eq!(cur, raw.len());
        LiveBlock { key_spans, key_heap, key_dead: 0, spans, heap, dead: 0, idle: 0 }
    }

    fn row_at<'a>(&self, raw: &'a [u8], local: usize) -> (&'a str, &'a [u8]) {
        let mut cur = 0usize;
        for i in 0..usize::from(self.len) {
            let klen = take_varu64(raw, &mut cur) as usize;
            let kstart = cur;
            cur += klen;
            let rlen = take_varu64(raw, &mut cur) as usize;
            let rstart = cur;
            cur += rlen;
            if i == local {
                let key = std::str::from_utf8(&raw[kstart..kstart + klen]).expect("compact store key is utf-8");
                return (key, &raw[rstart..rstart + rlen]);
            }
        }
        unreachable!("local row index out of range")
    }

    fn for_each_in(&self, mut f: impl FnMut(&str, &[u8])) {
        let raw = self.decompress();
        let mut cur = 0usize;
        for _ in 0..usize::from(self.len) {
            let klen = take_varu64(&raw, &mut cur) as usize;
            let key = std::str::from_utf8(&raw[cur..cur + klen]).expect("compact store key is utf-8");
            cur += klen;
            let rlen = take_varu64(&raw, &mut cur) as usize;
            let row = &raw[cur..cur + rlen];
            cur += rlen;
            f(key, row);
        }
        debug_assert_eq!(cur, raw.len());
    }
}

enum RowBlock {
    Live(Box<LiveBlock>),
    Frozen(FrozenBlock),
}

impl RowBlock {
    #[inline]
    fn len(&self) -> usize {
        match self {
            RowBlock::Live(b) => b.len(),
            RowBlock::Frozen(f) => usize::from(f.len),
        }
    }

    fn ensure_live(&mut self) -> &mut LiveBlock {
        if let RowBlock::Frozen(f) = self {
            *self = RowBlock::Live(Box::new(f.thaw()));
        }
        match self {
            RowBlock::Live(b) => {
                b.idle = 0;
                b
            }
            RowBlock::Frozen(_) => unreachable!(),
        }
    }

    fn try_freeze(&mut self) {
        if let RowBlock::Live(b) = self
            && let Some(frozen) = b.freeze()
        {
            *self = RowBlock::Frozen(frozen);
        }
    }
}

pub(crate) struct CompactStore {
    pub(crate) columns: Vec<Column>,
    pub(crate) missing: Option<Missing>,
    pub(crate) population: Population,
    blocks: Vec<RowBlock>,
    block_starts: Vec<u32>,
    total_len: usize,
    palette: Vec<Cell>,
    palette_idx: HashMap<Cell, u32, FastHash>,
    quiet_ticks: u8,
    day_ticks: u8,
}

impl CompactStore {
    pub(crate) fn new(columns: Vec<Column>) -> Self {
        Self {
            columns,
            missing: None,
            population: Population::default(),
            blocks: Vec::new(),
            block_starts: Vec::new(),
            total_len: 0,
            palette: Vec::new(),
            palette_idx: HashMap::with_hasher(FastHash),
            quiet_ticks: 0,
            day_ticks: 0,
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.total_len
    }

    #[inline]
    pub(crate) fn width(&self) -> usize {
        self.columns.len()
    }

    #[inline]
    fn locate(&self, at: usize) -> Option<(usize, usize)> {
        if at >= self.total_len || self.blocks.is_empty() {
            return None;
        }
        let b = self.block_starts.partition_point(|&start| (start as usize) <= at) - 1;
        let local = at - self.block_starts[b] as usize;
        Some((b, local))
    }

    fn rebuild_starts(&mut self) {
        self.block_starts.clear();
        self.block_starts.reserve(self.blocks.len());
        let mut acc = 0usize;
        for block in &self.blocks {
            self.block_starts.push(acc as u32);
            acc += block.len();
        }
        self.total_len = acc;
    }

    pub(crate) fn ensure_live_at(&mut self, at: usize) {
        if let Some((b, _)) = self.locate(at) {
            self.blocks[b].ensure_live();
        }
    }

    pub(crate) fn row_key_str(&self, at: usize) -> Option<Cow<'_, str>> {
        let (b, local) = self.locate(at)?;
        match &self.blocks[b] {
            RowBlock::Live(live) => Some(Cow::Borrowed(live.row_key_str(local))),
            RowBlock::Frozen(frozen) => {
                let raw = frozen.decompress();
                let (key, _) = frozen.row_at(&raw, local);
                Some(Cow::Owned(key.to_owned()))
            }
        }
    }

    pub(crate) fn contains_key(&self, target: &str) -> bool {
        let target_bytes = target.as_bytes();
        let target_len = target_bytes.len() as u32;
        for block in &self.blocks {
            match block {
                RowBlock::Live(live) => {
                    if live.key_spans.iter().any(|&(off, len)| len == target_len && &live.key_heap[off as usize..(off + len) as usize] == target_bytes) {
                        return true;
                    }
                }
                RowBlock::Frozen(frozen) => {
                    let raw = frozen.decompress();
                    let mut cur = 0usize;
                    for _ in 0..usize::from(frozen.len) {
                        let klen = take_varu64(&raw, &mut cur) as usize;
                        if klen == target_bytes.len() && &raw[cur..cur + klen] == target_bytes {
                            return true;
                        }
                        cur += klen;
                        let rlen = take_varu64(&raw, &mut cur) as usize;
                        cur += rlen;
                    }
                }
            }
        }
        false
    }

    fn encode_cells_into(&mut self, cells: &[Cell], scratch: &mut Vec<u8>) {
        scratch.clear();
        let mut i = 0;
        while i < cells.len() {
            if matches!(cells[i], Cell::Empty) {
                let mut run = 1usize;
                while i + run < cells.len() && run < 64 && matches!(cells[i + run], Cell::Empty) {
                    run += 1;
                }
                scratch.push((run - 1) as u8);
                i += run;
                continue;
            }
            match &cells[i] {
                Cell::Empty => unreachable!(),
                Cell::Value(Value::Zero) => scratch.push(TAG_ZERO),
                Cell::Value(Value::Known(nz)) if i64::try_from(nz.get().units()).is_ok() => {
                    let units = nz.get().units() as i64;
                    let scale = nz.get().scale();
                    if scale == 0 {
                        scratch.push(TAG_I64_INT);
                        put_varu64(scratch, zigzag(units));
                    } else {
                        scratch.push(TAG_I64_FIXED);
                        scratch.push(scale);
                        put_varu64(scratch, zigzag(units));
                    }
                }
                Cell::Int(n) => {
                    scratch.push(TAG_INT);
                    put_varu64(scratch, zigzag(*n));
                }
                other => {
                    if let Some(&idx) = self.palette_idx.get(other) {
                        scratch.push(TAG_PALETTE);
                        put_varu64(scratch, u64::from(idx));
                    } else if should_intern(other) && self.palette.len() < PALETTE_CAP {
                        let idx = self.palette.len() as u32;
                        self.palette.push(other.clone());
                        self.palette_idx.insert(other.clone(), idx);
                        scratch.push(TAG_PALETTE);
                        put_varu64(scratch, u64::from(idx));
                    } else {
                        scratch.push(TAG_INLINE);
                        let mut w = Writer::default();
                        other.encode(&mut w);
                        put_varu64(scratch, w.bytes.len() as u64);
                        scratch.extend_from_slice(&w.bytes);
                    }
                }
            }
            i += 1;
        }
    }

    fn decode_bytes_into(&self, src: &[u8], out: &mut Vec<Cell>) {
        out.clear();
        let mut cur = 0usize;
        while cur < src.len() {
            let tag = src[cur];
            cur += 1;
            if tag <= TAG_EMPTY_MAX {
                for _ in 0..=usize::from(tag) {
                    out.push(Cell::Empty);
                }
                continue;
            }
            let cell = match tag {
                TAG_ZERO => Cell::Value(Value::Zero),
                TAG_I64_INT => {
                    let units = unzigzag(take_varu64(src, &mut cur));
                    Cell::Value(Value::known(Fixed::integer(i128::from(units))))
                }
                TAG_I64_FIXED => {
                    let scale = src[cur];
                    cur += 1;
                    let units = unzigzag(take_varu64(src, &mut cur));
                    Cell::Value(Value::known(Fixed::new(i128::from(units), scale).expect("valid fixed")))
                }
                TAG_INT => Cell::Int(unzigzag(take_varu64(src, &mut cur))),
                TAG_PALETTE => {
                    let idx = take_varu64(src, &mut cur) as usize;
                    self.palette[idx].clone()
                }
                TAG_INLINE => {
                    let blen = take_varu64(src, &mut cur) as usize;
                    let mut r = Reader::new(&src[cur..cur + blen]);
                    cur += blen;
                    Cell::decode(&mut r).expect("valid inline compact cell")
                }
                other => unreachable!("unknown compact cell tag {other}"),
            };
            out.push(cell);
        }
        debug_assert_eq!(out.len(), self.columns.len());
    }

    pub(crate) fn decode_row(&self, at: usize, out: &mut Vec<Cell>) {
        let (b, local) = self.locate(at).expect("compact row in bounds");
        match &self.blocks[b] {
            RowBlock::Live(live) => self.decode_bytes_into(live.row_bytes(local), out),
            RowBlock::Frozen(frozen) => {
                let raw = frozen.decompress();
                let (_, row_bytes) = frozen.row_at(&raw, local);
                self.decode_bytes_into(row_bytes, out);
            }
        }
    }

    pub(crate) fn for_each_key(&self, mut f: impl FnMut(&str)) {
        for block in &self.blocks {
            match block {
                RowBlock::Live(live) => {
                    for i in 0..live.len() {
                        f(live.row_key_str(i));
                    }
                }
                RowBlock::Frozen(frozen) => {
                    frozen.for_each_in(|key, _| f(key));
                }
            }
        }
    }

    pub(crate) fn for_each_row(&self, mut f: impl FnMut(usize, &str, &[Cell])) {
        let mut buf = Vec::with_capacity(self.columns.len());
        let mut at = 0usize;
        for block in &self.blocks {
            match block {
                RowBlock::Live(live) => {
                    for i in 0..live.len() {
                        self.decode_bytes_into(live.row_bytes(i), &mut buf);
                        f(at, live.row_key_str(i), &buf);
                        at += 1;
                    }
                }
                RowBlock::Frozen(frozen) => {
                    frozen.for_each_in(|key, row_bytes| {
                        self.decode_bytes_into(row_bytes, &mut buf);
                        f(at, key, &buf);
                        at += 1;
                    });
                }
            }
        }
    }

    pub(crate) fn push(&mut self, key: &str, cells: &[Cell], scratch: &mut Vec<u8>) {
        self.encode_cells_into(cells, scratch);
        let need_new = match self.blocks.last() {
            None => true,
            Some(last) => last.len() >= BLOCK_TARGET,
        };
        if need_new {
            if let Some(last) = self.blocks.last_mut() {
                last.try_freeze();
            }
            self.block_starts.push(self.total_len as u32);
            self.blocks.push(RowBlock::Live(Box::new(LiveBlock::default())));
        }
        let live = self.blocks.last_mut().expect("non-empty blocks").ensure_live();
        live.push_raw(key, scratch);
        self.total_len += 1;
    }

    pub(crate) fn apply_sorted(
        &mut self,
        removed: &[usize],
        inserted: Vec<(usize, RowKey, Vec<Cell>)>,
        changed: Vec<(usize, usize, Cell)>,
    ) {
        let mut scratch = Vec::new();
        let mut row_buf = Vec::with_capacity(self.columns.len());
        let mut touched_blocks: Vec<bool> = vec![false; self.blocks.len()];
        if !changed.is_empty() {
            let mut i = 0;
            while i < changed.len() {
                let at = changed[i].0;
                let (b, local) = self.locate(at).expect("changed row in bounds");
                self.blocks[b].ensure_live();
                touched_blocks[b] = true;
                match &self.blocks[b] {
                    RowBlock::Live(live) => self.decode_bytes_into(live.row_bytes(local), &mut row_buf),
                    RowBlock::Frozen(_) => unreachable!(),
                }
                while i < changed.len() && changed[i].0 == at {
                    row_buf[changed[i].1] = changed[i].2.clone();
                    i += 1;
                }
                self.encode_cells_into(&row_buf, &mut scratch);
                let RowBlock::Live(live) = &mut self.blocks[b] else { unreachable!() };
                live.dead += live.spans[local].1 as usize;
                let span = live.alloc_row(&scratch);
                live.spans[local] = span;
                live.maybe_compact();
            }
        }
        if !removed.is_empty() {
            let mut r = removed.len();
            while r > 0 {
                let last_at = removed[r - 1];
                let (b, _) = self.locate(last_at).expect("removed row in bounds");
                let start = self.block_starts[b] as usize;
                let mut first_r = r - 1;
                while first_r > 0 && removed[first_r - 1] >= start {
                    first_r -= 1;
                }
                let live = self.blocks[b].ensure_live();
                touched_blocks[b] = true;
                let group = &removed[first_r..r];
                for &at in group {
                    let local = at - start;
                    live.dead += live.spans[local].1 as usize;
                    live.key_dead += live.key_spans[local].1 as usize;
                }
                if group.len() <= 16 {
                    for &at in group.iter().rev() {
                        let local = at - start;
                        live.key_spans.remove(local);
                        live.spans.remove(local);
                    }
                } else {
                    let mut rem = group.iter().map(|&at| at - start).peekable();
                    let mut next_keys = Vec::with_capacity(live.len() - group.len());
                    let mut next_spans = Vec::with_capacity(live.len() - group.len());
                    for (idx, (ks, rs)) in live.key_spans.drain(..).zip(live.spans.drain(..)).enumerate() {
                        if rem.next_if_eq(&idx).is_none() {
                            next_keys.push(ks);
                            next_spans.push(rs);
                        }
                    }
                    live.key_spans = next_keys;
                    live.spans = next_spans;
                }
                live.maybe_compact();
                r = first_r;
            }
            let mut write = 0;
            for read in 0..self.blocks.len() {
                if self.blocks[read].len() > 0 {
                    if write != read {
                        self.blocks.swap(write, read);
                        touched_blocks.swap(write, read);
                    }
                    write += 1;
                }
            }
            self.blocks.truncate(write);
            touched_blocks.truncate(write);
            self.rebuild_starts();
        }
        if !inserted.is_empty() {
            let mut encoded_ins: Vec<(usize, RowKey, Vec<u8>)> = Vec::with_capacity(inserted.len());
            for (pos, key, cells) in inserted {
                self.encode_cells_into(&cells, &mut scratch);
                encoded_ins.push((pos, key, scratch.clone()));
            }
            let mut idx = 0usize;
            while idx < encoded_ins.len() {
                let pos = encoded_ins[idx].0.min(self.total_len);
                if self.blocks.is_empty() {
                    self.blocks.push(RowBlock::Live(Box::new(LiveBlock::default())));
                    self.block_starts.push(0);
                    touched_blocks.push(true);
                }
                let b = if pos == self.total_len {
                    self.blocks.len() - 1
                } else {
                    self.block_starts.partition_point(|&start| (start as usize) <= pos).saturating_sub(1)
                };
                let b_start = self.block_starts[b] as usize;
                let b_len = self.blocks[b].len();
                let mut end = idx + 1;
                let mut added_here = 1usize;
                while end < encoded_ins.len() {
                    let next_pos = encoded_ins[end].0;
                    if next_pos <= b_start + b_len + added_here && (b + 1 == self.blocks.len() || next_pos < b_start + b_len + added_here) {
                        added_here += 1;
                        end += 1;
                    } else {
                        break;
                    }
                }
                let live = self.blocks[b].ensure_live();
                touched_blocks[b] = true;
                if end - idx <= 16 {
                    for (p, key, bytes) in &encoded_ins[idx..end] {
                        let local = p.saturating_sub(b_start).min(live.len());
                        let ks = live.alloc_key(key.as_str());
                        let rs = live.alloc_row(bytes);
                        live.key_spans.insert(local, ks);
                        live.spans.insert(local, rs);
                    }
                } else {
                    let group_len = end - idx;
                    let total = live.len() + group_len;
                    let mut next_keys = Vec::with_capacity(total);
                    let mut next_spans = Vec::with_capacity(total);
                    let mut old_keys = std::mem::take(&mut live.key_spans).into_iter();
                    let mut old_spans = std::mem::take(&mut live.spans).into_iter();
                    for (p, key, bytes) in &encoded_ins[idx..end] {
                        let local = p.saturating_sub(b_start).min(total);
                        while next_keys.len() < local {
                            if let (Some(ok), Some(os)) = (old_keys.next(), old_spans.next()) {
                                next_keys.push(ok);
                                next_spans.push(os);
                            } else {
                                break;
                            }
                        }
                        next_keys.push(live.alloc_key(key.as_str()));
                        next_spans.push(live.alloc_row(bytes));
                    }
                    for (ok, os) in old_keys.zip(old_spans) {
                        next_keys.push(ok);
                        next_spans.push(os);
                    }
                    live.key_spans = next_keys;
                    live.spans = next_spans;
                }
                if live.len() > BLOCK_SPLIT {
                    let full = std::mem::take(live);
                    let mut pieces: Vec<RowBlock> = Vec::new();
                    let mut at_row = 0usize;
                    while at_row < full.len() {
                        let chunk_end = (at_row + BLOCK_TARGET).min(full.len());
                        let mut piece = LiveBlock::default();
                        piece.key_spans.reserve(chunk_end - at_row);
                        piece.spans.reserve(chunk_end - at_row);
                        for j in at_row..chunk_end {
                            piece.push_raw(full.row_key_str(j), full.row_bytes(j));
                        }
                        let mut rb = RowBlock::Live(Box::new(piece));
                        if chunk_end < full.len() {
                            rb.try_freeze();
                        }
                        pieces.push(rb);
                        at_row = chunk_end;
                    }
                    let extra = pieces.len() - 1;
                    self.blocks.splice(b..=b, pieces);
                    touched_blocks.splice(b..=b, std::iter::repeat_n(true, extra + 1));
                }
                self.rebuild_starts();
                idx = end;
            }
        }
        if !removed.is_empty() && self.blocks.len() > 1 {
            let mut i = 0;
            while i + 1 < self.blocks.len() {
                if (touched_blocks[i] || touched_blocks[i + 1])
                    && self.blocks[i].len() + self.blocks[i + 1].len() <= BLOCK_MERGE * 2
                {
                    let right = match self.blocks.remove(i + 1) {
                        RowBlock::Live(b) => *b,
                        RowBlock::Frozen(f) => f.thaw(),
                    };
                    touched_blocks.remove(i + 1);
                    let left = self.blocks[i].ensure_live();
                    for j in 0..right.len() {
                        left.push_raw(right.row_key_str(j), right.row_bytes(j));
                    }
                    touched_blocks[i] = true;
                } else {
                    i += 1;
                }
            }
            self.rebuild_starts();
        }
        self.quiet_ticks = 0;
        for (b, block) in self.blocks.iter_mut().enumerate() {
            if let RowBlock::Live(live) = block {
                if touched_blocks.get(b).copied().unwrap_or(false) {
                    live.idle = 0;
                } else if live.idle >= 1 {
                    block.try_freeze();
                } else {
                    live.idle = live.idle.saturating_add(1);
                }
            }
        }
    }

    pub(crate) fn reset(&mut self, columns: Vec<Column>) {
        self.columns = columns;
        self.blocks.clear();
        self.block_starts.clear();
        self.total_len = 0;
        self.palette.clear();
        self.palette_idx.clear();
    }

    pub(crate) fn tick_quiet(&mut self) {
        if self.quiet_ticks < 24 {
            self.quiet_ticks += 1;
            if self.quiet_ticks == 24 {
                self.shrink_excess();
            }
        }
    }

    pub(crate) fn shrink_excess_daily(&mut self) {
        self.day_ticks = self.day_ticks.saturating_add(1);
        let weekly = self.day_ticks >= 7;
        if weekly {
            self.day_ticks = 0;
        }
        for block in &mut self.blocks {
            if let RowBlock::Live(live) = block {
                live.idle = live.idle.saturating_add(1);
                if weekly || live.dead > 256 || live.key_dead > 256 {
                    live.shrink_excess();
                }
                if live.idle >= 1 {
                    block.try_freeze();
                }
            }
        }
        if weekly {
            if self.blocks.capacity() > self.blocks.len().saturating_add(8) {
                self.blocks.shrink_to_fit();
            }
            if self.block_starts.capacity() > self.block_starts.len().saturating_add(8) {
                self.block_starts.shrink_to_fit();
            }
            if self.palette.capacity() > self.palette.len().saturating_add(64) {
                self.palette.shrink_to_fit();
            }
            if self.palette_idx.capacity() > self.palette_idx.len().saturating_mul(2).saturating_add(64) {
                self.palette_idx.shrink_to_fit();
            }
        }
    }

    pub(crate) fn shrink_excess(&mut self) {
        for block in &mut self.blocks {
            if let RowBlock::Live(live) = block {
                live.shrink_excess();
            }
            block.try_freeze();
        }
        if self.blocks.capacity() > self.blocks.len().saturating_add(8) {
            self.blocks.shrink_to_fit();
        }
        if self.block_starts.capacity() > self.block_starts.len().saturating_add(8) {
            self.block_starts.shrink_to_fit();
        }
        if self.palette.capacity() > self.palette.len().saturating_add(64) {
            self.palette.shrink_to_fit();
        }
        if self.palette_idx.capacity() > self.palette_idx.len().saturating_mul(2).saturating_add(64) {
            self.palette_idx.shrink_to_fit();
        }
    }

    pub(crate) fn memory_bytes(&self) -> usize {
        let mut total = size_of::<Self>()
            + self.columns.capacity().saturating_mul(size_of::<Column>())
            + self.columns.iter().map(|c| c.key.len().saturating_add(c.label.len())).sum::<usize>()
            + self.missing.as_ref().map_or(0, Missing::memory_bytes)
            + self.population.memory_bytes()
            + self.blocks.capacity().saturating_mul(size_of::<RowBlock>())
            + self.block_starts.capacity().saturating_mul(size_of::<u32>())
            + self.palette.capacity().saturating_mul(size_of::<Cell>())
            + self.palette_idx.capacity().saturating_mul(size_of::<Cell>() + size_of::<u32>() + 1);
        for block in &self.blocks {
            total = total.saturating_add(match block {
                RowBlock::Live(b) => b.memory_bytes(),
                RowBlock::Frozen(f) => size_of::<FrozenBlock>().saturating_add(f.compressed.len()),
            });
        }
        for cell in &self.palette {
            total = total.saturating_add(cell.heap_bytes());
        }
        total
    }

    pub(crate) fn materialize(&self) -> State {
        let mut table = Table::new(self.columns.clone());
        self.for_each_row(|_, key, cells| {
            let _ = table.push(RowKey::new(key), cells.to_vec());
        });
        table.clear_index();
        State { table, missing: self.missing.clone(), population: self.population.clone() }
    }
}

struct CachedBlock {
    block: usize,
    raw: Vec<u8>,
    spans: Vec<(u32, u32, u32, u32)>,
}

impl CachedBlock {
    fn from_frozen(block: usize, frozen: &FrozenBlock) -> Self {
        let raw = frozen.decompress();
        let n = usize::from(frozen.len);
        let mut spans = Vec::with_capacity(n);
        let mut cur = 0usize;
        for _ in 0..n {
            let klen = take_varu64(&raw, &mut cur) as usize;
            let koff = cur as u32;
            cur += klen;
            let rlen = take_varu64(&raw, &mut cur) as usize;
            let roff = cur as u32;
            cur += rlen;
            spans.push((koff, klen as u32, roff, rlen as u32));
        }
        debug_assert_eq!(cur, raw.len());
        Self { block, raw, spans }
    }

    #[inline]
    fn key(&self, local: usize) -> &str {
        let (koff, klen, _, _) = self.spans[local];
        std::str::from_utf8(&self.raw[koff as usize..(koff + klen) as usize]).expect("compact store key is utf-8")
    }

    #[inline]
    fn row(&self, local: usize) -> &[u8] {
        let (_, _, roff, rlen) = self.spans[local];
        &self.raw[roff as usize..(roff + rlen) as usize]
    }
}

enum ShownViewInner<'a> {
    Full(&'a State),
    Compact(&'a CompactStore),
}

pub struct ShownView<'a> {
    inner: ShownViewInner<'a>,
    cache: std::cell::RefCell<Option<CachedBlock>>,
}

impl<'a> ShownView<'a> {
    pub fn full(state: &'a State) -> Self {
        Self { inner: ShownViewInner::Full(state), cache: std::cell::RefCell::new(None) }
    }

    pub(crate) fn compact(store: &'a CompactStore) -> Self {
        Self { inner: ShownViewInner::Compact(store), cache: std::cell::RefCell::new(None) }
    }

    pub fn columns(&self) -> &'a [Column] {
        match self.inner {
            ShownViewInner::Full(s) => s.table.columns(),
            ShownViewInner::Compact(c) => &c.columns,
        }
    }

    pub fn missing(&self) -> Option<&'a Missing> {
        match self.inner {
            ShownViewInner::Full(s) => s.missing.as_ref(),
            ShownViewInner::Compact(c) => c.missing.as_ref(),
        }
    }

    pub fn population(&self) -> &'a Population {
        match self.inner {
            ShownViewInner::Full(s) => &s.population,
            ShownViewInner::Compact(c) => &c.population,
        }
    }

    pub fn len(&self) -> usize {
        match self.inner {
            ShownViewInner::Full(s) => s.table.len(),
            ShownViewInner::Compact(c) => c.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn with_cached_frozen<R>(&self, b: usize, frozen: &FrozenBlock, f: impl FnOnce(&CachedBlock) -> R) -> R {
        let mut slot = self.cache.borrow_mut();
        let hit = slot.as_ref().is_some_and(|c| c.block == b);
        if !hit {
            *slot = Some(CachedBlock::from_frozen(b, frozen));
        }
        f(slot.as_ref().expect("populated above"))
    }

    pub fn row_key_str(&self, at: usize) -> Option<Cow<'a, str>> {
        match self.inner {
            ShownViewInner::Full(s) => s.table.rows().get(at).map(|r| Cow::Borrowed(r.key.as_str())),
            ShownViewInner::Compact(c) => {
                let (b, local) = c.locate(at)?;
                match &c.blocks[b] {
                    RowBlock::Live(live) => Some(Cow::Borrowed(live.row_key_str(local))),
                    RowBlock::Frozen(frozen) => Some(Cow::Owned(self.with_cached_frozen(b, frozen, |cb| cb.key(local).to_owned()))),
                }
            }
        }
    }

    pub fn direct_cell(&self, at: usize, column: usize) -> Option<&'a Cell> {
        match self.inner {
            ShownViewInner::Full(s) => Some(&s.table.rows()[at].cells[column]),
            ShownViewInner::Compact(_) => None,
        }
    }

    pub fn with_cells<R>(&self, at: usize, scratch: &mut Vec<Cell>, f: impl FnOnce(&[Cell]) -> R) -> R {
        match self.inner {
            ShownViewInner::Full(s) => f(&s.table.rows()[at].cells),
            ShownViewInner::Compact(c) => {
                let (b, local) = c.locate(at).expect("compact row in bounds");
                match &c.blocks[b] {
                    RowBlock::Live(live) => c.decode_bytes_into(live.row_bytes(local), scratch),
                    RowBlock::Frozen(frozen) => {
                        self.with_cached_frozen(b, frozen, |cb| c.decode_bytes_into(cb.row(local), scratch));
                    }
                }
                f(scratch)
            }
        }
    }

    pub fn with_row<R>(&self, at: usize, scratch: &mut Vec<Cell>, f: impl FnOnce(&str, &[Cell]) -> R) -> R {
        match self.inner {
            ShownViewInner::Full(s) => {
                let row = &s.table.rows()[at];
                f(row.key.as_str(), &row.cells)
            }
            ShownViewInner::Compact(c) => {
                let (b, local) = c.locate(at).expect("compact row in bounds");
                match &c.blocks[b] {
                    RowBlock::Live(live) => {
                        c.decode_bytes_into(live.row_bytes(local), scratch);
                        f(live.row_key_str(local), scratch)
                    }
                    RowBlock::Frozen(frozen) => self.with_cached_frozen(b, frozen, |cb| {
                        c.decode_bytes_into(cb.row(local), scratch);
                        f(cb.key(local), scratch)
                    }),
                }
            }
        }
    }

    pub fn row_cells_cloned(&self, at: usize, out: &mut Vec<Cell>) {
        match self.inner {
            ShownViewInner::Full(s) => {
                out.clear();
                out.extend_from_slice(&s.table.rows()[at].cells);
            }
            ShownViewInner::Compact(c) => {
                let (b, local) = c.locate(at).expect("compact row in bounds");
                match &c.blocks[b] {
                    RowBlock::Live(live) => c.decode_bytes_into(live.row_bytes(local), out),
                    RowBlock::Frozen(frozen) => {
                        self.with_cached_frozen(b, frozen, |cb| c.decode_bytes_into(cb.row(local), out));
                    }
                }
            }
        }
    }

    pub fn for_each_key(&self, mut f: impl FnMut(&str)) {
        match self.inner {
            ShownViewInner::Full(s) => {
                for row in s.table.rows() {
                    f(row.key.as_str());
                }
            }
            ShownViewInner::Compact(c) => c.for_each_key(f),
        }
    }

    pub fn for_each_row(&self, mut f: impl FnMut(usize, &str, &[Cell])) {
        match self.inner {
            ShownViewInner::Full(s) => {
                for (at, row) in s.table.rows().iter().enumerate() {
                    f(at, row.key.as_str(), &row.cells);
                }
            }
            ShownViewInner::Compact(c) => c.for_each_row(f),
        }
    }
}

pub(crate) fn compare_compact_rows(a: &CompactStore, b: &State) -> bool {
    if a.columns != b.table.columns() || a.missing != b.missing || a.population != b.population || a.len() != b.table.len() {
        return false;
    }
    let rows = b.table.rows();
    let mut equal = true;
    a.for_each_row(|at, key, cells| {
        if equal && (rows[at].key.as_str() != key || rows[at].cells.as_slice() != cells) {
            equal = false;
        }
    });
    equal
}
