
use std::{
    io,
    sync::{Arc, OnceLock},
};

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "a kept buffer is damaged")
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

pub fn put_texts(out: &mut Vec<u8>, texts: &[String]) {
    out.extend((texts.len() as u64).to_le_bytes());
    for text in texts {
        put_bytes(out, text.as_bytes());
    }
}

pub struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    pub fn new(bytes: &'a [u8], at: usize) -> Self {
        Self { bytes, at }
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn take(&mut self, length: usize) -> io::Result<&'a [u8]> {
        let end = self.at.checked_add(length).ok_or_else(damaged)?;
        let taken = self.bytes.get(self.at..end).ok_or_else(damaged)?;
        self.at = end;
        Ok(taken)
    }

    pub fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().map_err(|_| damaged())?,
        ))
    }

    fn count(&mut self, least: usize) -> io::Result<usize> {
        let count = usize::try_from(self.u64()?).map_err(|_| damaged())?;
        let rest = self.bytes.len().saturating_sub(self.at);
        (count <= rest / least.max(1))
            .then_some(count)
            .ok_or_else(damaged)
    }

    pub fn bytes(&mut self) -> io::Result<&'a [u8]> {
        let length = self.count(1)?;
        self.take(length)
    }

    pub fn text(&mut self) -> io::Result<String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| damaged())
    }

    pub fn texts(&mut self) -> io::Result<Vec<String>> {
        let count = self.count(8)?;
        (0..count).map(|_| self.text()).collect()
    }
}

#[derive(Clone)]
pub struct Table {
    bytes: Arc<Vec<u8>>,
    count: usize,
    ends: usize,
    data: usize,
}

impl std::fmt::Debug for Table {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Table")
            .field("count", &self.count)
            .finish()
    }
}

impl Table {
    const ENTRY_BYTES: usize = 2 * size_of::<u64>();

    pub fn raw_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn pack<K: AsRef<[u8]>, V: AsRef<[u8]>>(
        entries: impl ExactSizeIterator<Item = (K, V)>,
        payload_bytes: usize,
    ) -> io::Result<Self> {
        let header = size_of::<u64>() + Self::ENTRY_BYTES * entries.len();
        let mut bytes = Vec::with_capacity(header + payload_bytes);
        Self::write(&mut bytes, entries);
        Self::read(&Arc::new(bytes), 0).map(|(table, _)| table)
    }

    pub fn write<K: AsRef<[u8]>, V: AsRef<[u8]>>(
        out: &mut Vec<u8>,
        entries: impl ExactSizeIterator<Item = (K, V)>,
    ) {
        let count = entries.len();
        out.extend((count as u64).to_le_bytes());
        let ends = out.len();
        out.resize(ends + Self::ENTRY_BYTES * count, 0);
        let data = out.len();
        let mut written = 0;
        for (index, (key, value)) in entries.enumerate() {
            out.extend_from_slice(key.as_ref());
            let key_end = ((out.len() - data) as u64).to_le_bytes();
            out.extend_from_slice(value.as_ref());
            let value_end = ((out.len() - data) as u64).to_le_bytes();
            let at = ends + Self::ENTRY_BYTES * index;
            out[at..at + 8].copy_from_slice(&key_end);
            out[at + 8..at + 16].copy_from_slice(&value_end);
            written += 1;
        }
        debug_assert_eq!(written, count, "an exact-size iterator yields its length");
    }

    pub fn read(bytes: &Arc<Vec<u8>>, at: usize) -> io::Result<(Self, usize)> {
        let mut input = Input::new(bytes, at);
        let count = usize::try_from(input.u64()?).map_err(|_| damaged())?;
        let ends = input.at();
        let data = count
            .checked_mul(Self::ENTRY_BYTES)
            .and_then(|length| ends.checked_add(length))
            .filter(|data| *data <= bytes.len())
            .ok_or_else(damaged)?;
        let table = Self {
            bytes: Arc::clone(bytes),
            count,
            ends,
            data,
        };
        let length = match count.checked_sub(1) {
            Some(last) => table.end(2 * last + 1).ok_or_else(damaged)?,
            None => 0,
        };
        let end = data
            .checked_add(length)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(damaged)?;
        Ok((table, end))
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn end(&self, slot: usize) -> Option<usize> {
        let at = self.ends.checked_add(slot.checked_mul(8)?)?;
        let end = u64::from_le_bytes(self.bytes.get(at..at.checked_add(8)?)?.try_into().ok()?);
        usize::try_from(end).ok()
    }

    fn slot(&self, slot: usize) -> Option<&[u8]> {
        let start = match slot.checked_sub(1) {
            Some(before) => self.end(before)?,
            None => 0,
        };
        let end = self.end(slot)?;
        self.bytes
            .get(self.data.checked_add(start)?..self.data.checked_add(end)?)
    }

    pub fn key(&self, index: usize) -> Option<&[u8]> {
        if index < self.count {
            self.slot(2 * index)
        } else {
            None
        }
    }

    pub fn value(&self, index: usize) -> Option<&[u8]> {
        if index < self.count {
            self.slot(2 * index + 1)
        } else {
            None
        }
    }

    pub fn find(&self, key: &[u8]) -> Option<usize> {
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = low + (high - low) / 2;
            match self.key(middle)?.cmp(key) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }
}

const SHORT_VALUE_MAX: usize = 96;
const SHORT_BLOCK_ENTRIES: usize = 32;
const LONG_BLOCK_ENTRIES: usize = 16;

struct CompressedBlock {
    len: u16,
    uncompressed_len: u32,
    compressed_start: u32,
    compressed_end: u32,
    decoded: OnceLock<Box<[u8]>>,
}

static KEPT_ZSTD: engine_allocation::zstd::Holder = engine_allocation::zstd::Holder::new("kept-table");

impl CompressedBlock {
    fn decode_into(&self, pool: &[u8], out: &mut Vec<u8>) {
        out.clear();
        let slice = &pool[self.compressed_start as usize..self.compressed_end as usize];
        let Ok(mut decompressor) = engine_allocation::zstd::Decompressor::new(&KEPT_ZSTD) else {
            return;
        };
        out.resize(self.uncompressed_len as usize, 0);
        let Ok(len) = decompressor.decompress(out, slice) else {
            out.clear();
            return;
        };
        out.truncate(len);
    }

    fn slot_in<'a>(bytes: &'a [u8], len: u16, slot: usize) -> Option<&'a [u8]> {
        let data = usize::from(len) * 8;
        let end = |at: usize| -> Option<usize> {
            let off = at.checked_mul(4)?;
            let raw = u32::from_le_bytes(bytes.get(off..off + 4)?.try_into().ok()?);
            usize::try_from(raw).ok()
        };
        let start = match slot.checked_sub(1) {
            Some(before) => end(before)?,
            None => 0,
        };
        let stop = end(slot)?;
        bytes.get(data.checked_add(start)?..data.checked_add(stop)?)
    }

    fn decode(&self, pool: &[u8]) -> &[u8] {
        self.decoded.get_or_init(|| {
            let mut out = Vec::new();
            self.decode_into(pool, &mut out);
            out.into_boxed_slice()
        })
    }

    fn slot(&self, pool: &[u8], slot: usize) -> Option<&[u8]> {
        Self::slot_in(self.decode(pool), self.len, slot)
    }

    fn key(&self, pool: &[u8], index: usize) -> Option<&[u8]> {
        (index < usize::from(self.len)).then(|| self.slot(pool, 2 * index)).flatten()
    }

    fn value(&self, pool: &[u8], index: usize) -> Option<&[u8]> {
        (index < usize::from(self.len)).then(|| self.slot(pool, 2 * index + 1)).flatten()
    }

    fn find(&self, pool: &[u8], key: &[u8]) -> Option<usize> {
        let (mut low, mut high) = (0, usize::from(self.len));
        while low < high {
            let middle = low + (high - low) / 2;
            match self.key(pool, middle)?.cmp(key) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }
}

struct BlockGroup {
    count: usize,
    block_entries: usize,
    first_keys: Box<[u8]>,
    first_key_ends: Box<[u32]>,
    blocks: Box<[CompressedBlock]>,
}

impl BlockGroup {
    fn first_key(&self, block: usize) -> &[u8] {
        let start = block.checked_sub(1).map_or(0, |b| self.first_key_ends[b] as usize);
        let end = self.first_key_ends[block] as usize;
        &self.first_keys[start..end]
    }

    fn get<'a>(&'a self, pool: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
        if self.blocks.is_empty() {
            return None;
        }
        let (mut low, mut high) = (0, self.blocks.len());
        while low < high {
            let mid = low + (high - low) / 2;
            if self.first_key(mid) <= key {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let block = &self.blocks[low.checked_sub(1)?];
        let local = block.find(pool, key)?;
        block.value(pool, local)
    }

    fn entry<'a>(&'a self, pool: &'a [u8], index: usize) -> Option<(&'a [u8], &'a [u8])> {
        if index >= self.count {
            return None;
        }
        let block = &self.blocks[index / self.block_entries];
        let local = index % self.block_entries;
        Some((block.key(pool, local)?, block.value(pool, local)?))
    }

    fn metadata_bytes(&self) -> usize {
        self.first_keys.len()
            + self.first_key_ends.len() * size_of::<u32>()
            + self.blocks.len() * size_of::<CompressedBlock>()
    }

    fn decoded_count(&self) -> usize {
        self.blocks.iter().filter(|block| block.decoded.get().is_some()).count()
    }

    fn find_index(&self, pool: &[u8], key: &[u8]) -> Option<usize> {
        if self.blocks.is_empty() {
            return None;
        }
        let (mut low, mut high) = (0, self.blocks.len());
        while low < high {
            let mid = low + (high - low) / 2;
            if self.first_key(mid) <= key {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let block_idx = low.checked_sub(1)?;
        let local = self.blocks[block_idx].find(pool, key)?;
        Some(block_idx * self.block_entries + local)
    }

    fn key_at<'a>(&'a self, pool: &'a [u8], index: usize) -> Option<&'a [u8]> {
        if index >= self.count {
            return None;
        }
        let block = &self.blocks[index / self.block_entries];
        block.key(pool, index % self.block_entries)
    }

    fn value_at<'a>(&'a self, pool: &'a [u8], index: usize) -> Option<&'a [u8]> {
        if index >= self.count {
            return None;
        }
        let block = &self.blocks[index / self.block_entries];
        block.value(pool, index % self.block_entries)
    }

    fn write(&self, out: &mut Vec<u8>) {
        put_u64(out, self.count as u64);
        put_u64(out, self.block_entries as u64);
        put_bytes(out, &self.first_keys);
        put_u64(out, self.first_key_ends.len() as u64);
        for &end in &self.first_key_ends {
            out.extend_from_slice(&end.to_le_bytes());
        }
        put_u64(out, self.blocks.len() as u64);
        for block in &self.blocks {
            out.extend_from_slice(&block.len.to_le_bytes());
            out.extend_from_slice(&block.uncompressed_len.to_le_bytes());
            out.extend_from_slice(&block.compressed_start.to_le_bytes());
            out.extend_from_slice(&block.compressed_end.to_le_bytes());
        }
    }

    fn read(bytes: &[u8], at: usize, pool_len: usize) -> io::Result<(Self, usize)> {
        let mut cursor = at;
        let take_u64 = |cursor: &mut usize| -> io::Result<u64> {
            let end = cursor.checked_add(8).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
            let value = u64::from_le_bytes(bytes[*cursor..end].try_into().map_err(|_| damaged())?);
            *cursor = end;
            Ok(value)
        };
        let take_u32 = |cursor: &mut usize| -> io::Result<u32> {
            let end = cursor.checked_add(4).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
            let value = u32::from_le_bytes(bytes[*cursor..end].try_into().map_err(|_| damaged())?);
            *cursor = end;
            Ok(value)
        };
        let take_u16 = |cursor: &mut usize| -> io::Result<u16> {
            let end = cursor.checked_add(2).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
            let value = u16::from_le_bytes(bytes[*cursor..end].try_into().map_err(|_| damaged())?);
            *cursor = end;
            Ok(value)
        };
        let count = usize::try_from(take_u64(&mut cursor)?).map_err(|_| damaged())?;
        let block_entries = usize::try_from(take_u64(&mut cursor)?).map_err(|_| damaged())?;
        if block_entries == 0 && count != 0 {
            return Err(damaged());
        }
        let first_keys_len = usize::try_from(take_u64(&mut cursor)?).map_err(|_| damaged())?;
        let first_keys_end = cursor.checked_add(first_keys_len).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
        let first_keys = bytes[cursor..first_keys_end].to_vec().into_boxed_slice();
        cursor = first_keys_end;
        let ends_len = usize::try_from(take_u64(&mut cursor)?).map_err(|_| damaged())?;
        let mut first_key_ends = Vec::with_capacity(ends_len.min((bytes.len() - cursor) / 4));
        let mut prev_end = 0u32;
        for _ in 0..ends_len {
            let end = take_u32(&mut cursor)?;
            if end < prev_end || (end as usize) > first_keys.len() {
                return Err(damaged());
            }
            prev_end = end;
            first_key_ends.push(end);
        }
        let blocks_len = usize::try_from(take_u64(&mut cursor)?).map_err(|_| damaged())?;
        if blocks_len != ends_len {
            return Err(damaged());
        }
        let mut blocks = Vec::with_capacity(blocks_len.min((bytes.len() - cursor) / 14));
        for _ in 0..blocks_len {
            let len = take_u16(&mut cursor)?;
            let uncompressed_len = take_u32(&mut cursor)?;
            let compressed_start = take_u32(&mut cursor)?;
            let compressed_end = take_u32(&mut cursor)?;
            if compressed_start > compressed_end || (compressed_end as usize) > pool_len {
                return Err(damaged());
            }
            blocks.push(CompressedBlock {
                len,
                uncompressed_len,
                compressed_start,
                compressed_end,
                decoded: OnceLock::new(),
            });
        }
        Ok((
            Self {
                count,
                block_entries,
                first_keys,
                first_key_ends: first_key_ends.into_boxed_slice(),
                blocks: blocks.into_boxed_slice(),
            },
            cursor,
        ))
    }
}

struct GroupBuilder {
    block_entries: usize,
    count: usize,
    first_keys: Vec<u8>,
    first_key_ends: Vec<u32>,
    specs: Vec<(usize, usize, u16)>,
}

impl GroupBuilder {
    fn new(block_entries: usize) -> Self {
        Self {
            block_entries,
            count: 0,
            first_keys: Vec::new(),
            first_key_ends: Vec::new(),
            specs: Vec::new(),
        }
    }

    fn flush<K: AsRef<[u8]>, V: AsRef<[u8]>>(
        &mut self,
        batch: &mut Vec<(K, V)>,
        raw_pool: &mut Vec<u8>,
    ) -> io::Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        self.first_keys.extend_from_slice(batch[0].0.as_ref());
        self.first_key_ends
            .push(u32::try_from(self.first_keys.len()).map_err(|_| damaged())?);

        let len = batch.len();
        let data = len * 8;
        let payload: usize = batch.iter().map(|(k, v)| k.as_ref().len() + v.as_ref().len()).sum();
        let raw_start = raw_pool.len();
        raw_pool.reserve(data + payload);
        raw_pool.resize(raw_start + data, 0);
        for (index, (key, value)) in batch.iter().enumerate() {
            raw_pool.extend_from_slice(key.as_ref());
            let key_end = u32::try_from(raw_pool.len() - raw_start - data).map_err(|_| damaged())?.to_le_bytes();
            raw_pool.extend_from_slice(value.as_ref());
            let val_end = u32::try_from(raw_pool.len() - raw_start - data).map_err(|_| damaged())?.to_le_bytes();
            let at = raw_start + index * 8;
            raw_pool[at..at + 4].copy_from_slice(&key_end);
            raw_pool[at + 4..at + 8].copy_from_slice(&val_end);
        }
        let raw_end = raw_pool.len();
        let _ = u32::try_from(raw_end - raw_start).map_err(|_| damaged())?;
        self.specs.push((raw_start, raw_end, len as u16));
        batch.clear();
        Ok(())
    }

    fn finish(self, blocks: Vec<CompressedBlock>) -> BlockGroup {
        BlockGroup {
            count: self.count,
            block_entries: self.block_entries,
            first_keys: self.first_keys.into_boxed_slice(),
            first_key_ends: self.first_key_ends.into_boxed_slice(),
            blocks: blocks.into_boxed_slice(),
        }
    }
}

const PACK_ZSTD_LEVEL: i32 = 1;
const PACK_PARALLEL_THRESHOLD: usize = 32;

fn compress_chunk(raw_pool: &[u8], chunk: &[(usize, usize, u16)]) -> io::Result<(Vec<u8>, Vec<(u16, u32, u32, u32)>)> {
    let mut compressor = engine_allocation::zstd::Compressor::new(&KEPT_ZSTD, PACK_ZSTD_LEVEL)?;
    let _ = compressor.cap_window(PACK_ZSTD_LEVEL, 16);
    let mut pool = Vec::new();
    let mut blocks = Vec::with_capacity(chunk.len());
    let mut out = Vec::new();
    for &(start, end, len) in chunk {
        let raw = &raw_pool[start..end];
        let uncompressed_len = u32::try_from(raw.len()).map_err(|_| damaged())?;
        let bound = engine_allocation::zstd::bound(raw.len());
        if out.len() < bound {
            out.resize(bound, 0);
        }
        let compressed_len = compressor.compress(&mut out[..bound], raw)?;
        let c_start = u32::try_from(pool.len()).map_err(|_| damaged())?;
        pool.extend_from_slice(&out[..compressed_len]);
        let c_end = u32::try_from(pool.len()).map_err(|_| damaged())?;
        blocks.push((len, uncompressed_len, c_start, c_end));
    }
    Ok((pool, blocks))
}

struct CompressedTableInner {
    count: usize,
    compressed_pool: Box<[u8]>,
    short: BlockGroup,
    long: BlockGroup,
}

#[derive(Clone)]
pub struct CompressedTable(Arc<CompressedTableInner>);

impl std::fmt::Debug for CompressedTable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CompressedTable")
            .field("count", &self.0.count)
            .field("short_blocks", &self.0.short.blocks.len())
            .field("long_blocks", &self.0.long.blocks.len())
            .finish()
    }
}

pub struct CompressedTableIter<'a> {
    table: &'a CompressedTableInner,
    short_at: usize,
    long_at: usize,
}

impl<'a> Iterator for CompressedTableIter<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let short = self.table.short.entry(&self.table.compressed_pool, self.short_at);
        let long = self.table.long.entry(&self.table.compressed_pool, self.long_at);
        match (short, long) {
            (Some(s), Some(l)) => {
                if s.0 <= l.0 {
                    self.short_at += 1;
                    Some(s)
                } else {
                    self.long_at += 1;
                    Some(l)
                }
            }
            (Some(s), None) => {
                self.short_at += 1;
                Some(s)
            }
            (None, Some(l)) => {
                self.long_at += 1;
                Some(l)
            }
            (None, None) => None,
        }
    }
}

impl CompressedTable {
    pub fn pack<K: AsRef<[u8]>, V: AsRef<[u8]>>(
        entries: impl Iterator<Item = (K, V)>,
    ) -> io::Result<Self> {
        let mut count = 0usize;
        let mut raw_pool = Vec::new();
        let mut short = GroupBuilder::new(SHORT_BLOCK_ENTRIES);
        let mut long = GroupBuilder::new(LONG_BLOCK_ENTRIES);
        let mut short_batch: Vec<(K, V)> = Vec::with_capacity(SHORT_BLOCK_ENTRIES);
        let mut long_batch: Vec<(K, V)> = Vec::with_capacity(LONG_BLOCK_ENTRIES);

        for (key, value) in entries {
            count += 1;
            if value.as_ref().len() <= SHORT_VALUE_MAX {
                short.count += 1;
                short_batch.push((key, value));
                if short_batch.len() == SHORT_BLOCK_ENTRIES {
                    short.flush(&mut short_batch, &mut raw_pool)?;
                }
            } else {
                long.count += 1;
                long_batch.push((key, value));
                if long_batch.len() == LONG_BLOCK_ENTRIES {
                    long.flush(&mut long_batch, &mut raw_pool)?;
                }
            }
        }
        short.flush(&mut short_batch, &mut raw_pool)?;
        long.flush(&mut long_batch, &mut raw_pool)?;

        let short_block_count = short.specs.len();
        let mut all_specs = Vec::with_capacity(short_block_count + long.specs.len());
        all_specs.extend_from_slice(&short.specs);
        all_specs.extend_from_slice(&long.specs);

        let compressed_chunks: Vec<(Vec<u8>, Vec<(u16, u32, u32, u32)>)> = if all_specs.len() <= PACK_PARALLEL_THRESHOLD {
            vec![compress_chunk(&raw_pool, &all_specs)?]
        } else {
            let chunk_size = all_specs.len().div_ceil(24).max(16);
            let slices: Vec<&[(usize, usize, u16)]> = all_specs.chunks(chunk_size).collect();
            crate::parallel::map(&slices, |chunk| compress_chunk(&raw_pool, chunk))
                .into_iter()
                .collect::<io::Result<Vec<_>>>()?
        };
        drop(raw_pool);

        let total_pool: usize = compressed_chunks.iter().map(|(pool, _)| pool.len()).sum();
        let mut compressed_pool = Vec::with_capacity(total_pool);
        let mut all_blocks = Vec::with_capacity(all_specs.len());
        for (pool, blocks) in compressed_chunks {
            let base = u32::try_from(compressed_pool.len()).map_err(|_| damaged())?;
            compressed_pool.extend_from_slice(&pool);
            for (len, uncompressed_len, c_start, c_end) in blocks {
                all_blocks.push(CompressedBlock {
                    len,
                    uncompressed_len,
                    compressed_start: base.checked_add(c_start).ok_or_else(damaged)?,
                    compressed_end: base.checked_add(c_end).ok_or_else(damaged)?,
                    decoded: OnceLock::new(),
                });
            }
        }
        let long_blocks = all_blocks.split_off(short_block_count);
        let short_blocks = all_blocks;

        Ok(Self(Arc::new(CompressedTableInner {
            count,
            compressed_pool: compressed_pool.into_boxed_slice(),
            short: short.finish(short_blocks),
            long: long.finish(long_blocks),
        })))
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        put_u64(out, self.0.count as u64);
        put_bytes(out, &self.0.compressed_pool);
        self.0.short.write(out);
        self.0.long.write(out);
    }

    pub fn read(bytes: &[u8], at: usize) -> io::Result<(Self, usize)> {
        let mut cursor = at;
        let end_count = cursor.checked_add(8).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
        let count = usize::try_from(u64::from_le_bytes(bytes[cursor..end_count].try_into().map_err(|_| damaged())?))
            .map_err(|_| damaged())?;
        cursor = end_count;
        let end_pool_len = cursor.checked_add(8).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
        let pool_len = usize::try_from(u64::from_le_bytes(bytes[cursor..end_pool_len].try_into().map_err(|_| damaged())?))
            .map_err(|_| damaged())?;
        cursor = end_pool_len;
        let pool_end = cursor.checked_add(pool_len).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
        let compressed_pool = bytes[cursor..pool_end].to_vec().into_boxed_slice();
        cursor = pool_end;
        let (short, next) = BlockGroup::read(bytes, cursor, compressed_pool.len())?;
        let (long, end) = BlockGroup::read(bytes, next, compressed_pool.len())?;
        if short.count.saturating_add(long.count) != count {
            return Err(damaged());
        }
        Ok((
            Self(Arc::new(CompressedTableInner {
                count,
                compressed_pool,
                short,
                long,
            })),
            end,
        ))
    }

    pub fn len(&self) -> usize {
        self.0.count
    }

    pub fn is_empty(&self) -> bool {
        self.0.count == 0
    }

    pub fn compressed_bytes(&self) -> usize {
        self.0.compressed_pool.len()
            + self.0.short.metadata_bytes()
            + self.0.long.metadata_bytes()
    }

    pub fn decoded_blocks(&self) -> (usize, usize) {
        (self.0.short.decoded_count(), self.0.long.decoded_count())
    }

    pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
        self.0
            .short
            .get(&self.0.compressed_pool, key)
            .or_else(|| self.0.long.get(&self.0.compressed_pool, key))
    }

    pub fn iter(&self) -> CompressedTableIter<'_> {
        CompressedTableIter {
            table: &self.0,
            short_at: 0,
            long_at: 0,
        }
    }

    pub fn for_each_uncached(&self, mut visit: impl FnMut(&[u8], &[u8])) {
        struct Cursor<'a> {
            group: &'a BlockGroup,
            pool: &'a [u8],
            block: usize,
            local: usize,
            buf: Vec<u8>,
        }
        impl<'a> Cursor<'a> {
            fn new(group: &'a BlockGroup, pool: &'a [u8]) -> Self {
                let mut cursor = Self { group, pool, block: 0, local: 0, buf: Vec::new() };
                cursor.load_block();
                cursor
            }
            fn load_block(&mut self) {
                if let Some(block) = self.group.blocks.get(self.block) {
                    if let Some(cached) = block.decoded.get() {
                        self.buf.clear();
                        self.buf.extend_from_slice(cached);
                    } else {
                        block.decode_into(self.pool, &mut self.buf);
                    }
                } else {
                    self.buf.clear();
                }
            }
            fn current(&self) -> Option<(&[u8], &[u8])> {
                let block = self.group.blocks.get(self.block)?;
                let key = CompressedBlock::slot_in(&self.buf, block.len, 2 * self.local)?;
                let value = CompressedBlock::slot_in(&self.buf, block.len, 2 * self.local + 1)?;
                Some((key, value))
            }
            fn advance(&mut self) {
                let Some(block) = self.group.blocks.get(self.block) else {
                    return;
                };
                self.local += 1;
                if self.local >= usize::from(block.len) {
                    self.block += 1;
                    self.local = 0;
                    self.load_block();
                }
            }
        }
        let mut short = Cursor::new(&self.0.short, &self.0.compressed_pool);
        let mut long = Cursor::new(&self.0.long, &self.0.compressed_pool);
        loop {
            match (short.current(), long.current()) {
                (Some(s), Some(l)) => {
                    if s.0 <= l.0 {
                        visit(s.0, s.1);
                        short.advance();
                    } else {
                        visit(l.0, l.1);
                        long.advance();
                    }
                }
                (Some(s), None) => {
                    visit(s.0, s.1);
                    short.advance();
                }
                (None, Some(l)) => {
                    visit(l.0, l.1);
                    long.advance();
                }
                (None, None) => break,
            }
        }
    }
}

struct CompressedIndexedInner {
    compressed_pool: Box<[u8]>,
    group: BlockGroup,
}

#[derive(Clone)]
pub struct CompressedIndexedTable(Arc<CompressedIndexedInner>);

impl CompressedIndexedTable {
    pub fn pack<K: AsRef<[u8]>, V: AsRef<[u8]>>(
        entries: impl Iterator<Item = (K, V)>,
    ) -> io::Result<Self> {
        let mut raw_pool = Vec::new();
        let mut group = GroupBuilder::new(LONG_BLOCK_ENTRIES);
        let mut batch: Vec<(K, V)> = Vec::with_capacity(LONG_BLOCK_ENTRIES);
        for (key, value) in entries {
            group.count += 1;
            batch.push((key, value));
            if batch.len() == LONG_BLOCK_ENTRIES {
                group.flush(&mut batch, &mut raw_pool)?;
            }
        }
        group.flush(&mut batch, &mut raw_pool)?;

        let compressed_chunks: Vec<(Vec<u8>, Vec<(u16, u32, u32, u32)>)> =
            if group.specs.len() <= PACK_PARALLEL_THRESHOLD {
                vec![compress_chunk(&raw_pool, &group.specs)?]
            } else {
                let chunk_size = group.specs.len().div_ceil(24).max(16);
                let slices: Vec<&[(usize, usize, u16)]> = group.specs.chunks(chunk_size).collect();
                crate::parallel::map(&slices, |chunk| compress_chunk(&raw_pool, chunk))
                    .into_iter()
                    .collect::<io::Result<Vec<_>>>()?
            };
        drop(raw_pool);

        let total_pool: usize = compressed_chunks.iter().map(|(pool, _)| pool.len()).sum();
        let mut compressed_pool = Vec::with_capacity(total_pool);
        let mut blocks = Vec::with_capacity(group.specs.len());
        for (pool, chunk_blocks) in compressed_chunks {
            let base = u32::try_from(compressed_pool.len()).map_err(|_| damaged())?;
            compressed_pool.extend_from_slice(&pool);
            for (len, uncompressed_len, c_start, c_end) in chunk_blocks {
                blocks.push(CompressedBlock {
                    len,
                    uncompressed_len,
                    compressed_start: base.checked_add(c_start).ok_or_else(damaged)?,
                    compressed_end: base.checked_add(c_end).ok_or_else(damaged)?,
                    decoded: OnceLock::new(),
                });
            }
        }
        Ok(Self(Arc::new(CompressedIndexedInner {
            compressed_pool: compressed_pool.into_boxed_slice(),
            group: group.finish(blocks),
        })))
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        put_bytes(out, &self.0.compressed_pool);
        self.0.group.write(out);
    }

    pub fn read(bytes: &[u8], at: usize) -> io::Result<(Self, usize)> {
        let end_pool_len = at.checked_add(8).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
        let pool_len = usize::try_from(u64::from_le_bytes(bytes[at..end_pool_len].try_into().map_err(|_| damaged())?))
            .map_err(|_| damaged())?;
        let pool_end = end_pool_len.checked_add(pool_len).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
        let compressed_pool = bytes[end_pool_len..pool_end].to_vec().into_boxed_slice();
        let (group, end) = BlockGroup::read(bytes, pool_end, compressed_pool.len())?;
        Ok((Self(Arc::new(CompressedIndexedInner { compressed_pool, group })), end))
    }

    pub fn len(&self) -> usize {
        self.0.group.count
    }

    pub fn is_empty(&self) -> bool {
        self.0.group.count == 0
    }

    pub fn find(&self, key: &[u8]) -> Option<usize> {
        self.0.group.find_index(&self.0.compressed_pool, key)
    }

    pub fn key(&self, index: usize) -> Option<&[u8]> {
        self.0.group.key_at(&self.0.compressed_pool, index)
    }

    pub fn value(&self, index: usize) -> Option<&[u8]> {
        self.0.group.value_at(&self.0.compressed_pool, index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_reads_back_in_place_and_refuses_a_cut_one() {
        let entries = [("", "empty key"), ("A", ""), ("B_KEY", "ünïcode"), ("b", "lower")];
        let mut out = b"head".to_vec();
        put_texts(&mut out, &["one".to_owned(), String::new()]);
        let at = out.len();
        Table::write(&mut out, entries.iter().map(|(k, v)| (k.as_bytes(), v.as_bytes())));
        out.extend(b"tail");
        let bytes = Arc::new(out);
        let mut input = Input::new(&bytes, 4);
        assert_eq!(input.texts().unwrap(), ["one", ""]);
        assert_eq!(input.at(), at);
        let (table, end) = Table::read(&bytes, at).unwrap();
        assert_eq!(&bytes[end..], b"tail");
        assert_eq!(table.len(), entries.len());
        for (index, (key, value)) in entries.iter().enumerate() {
            assert_eq!(table.find(key.as_bytes()), Some(index));
            assert_eq!(table.key(index), Some(key.as_bytes()));
            assert_eq!(table.value(index), Some(value.as_bytes()));
        }
        assert_eq!(table.find(b"AB"), None);
        assert_eq!(table.find(b"c"), None);
        assert_eq!(table.key(entries.len()), None);
        for cut in at..end {
            let short = Arc::new(bytes[..cut].to_vec());
            assert!(Table::read(&short, at).is_err(), "cut at {cut}");
        }
        let (empty, _) = {
            let mut out = Vec::new();
            Table::write(&mut out, std::iter::empty::<(&[u8], &[u8])>());
            Table::read(&Arc::new(out), 0).unwrap()
        };
        assert!(empty.is_empty());
        assert_eq!(empty.find(b""), None);
    }

    #[test]
    fn compressed_table_round_trips_and_decodes_lazily() {
        let empty = CompressedTable::pack(std::iter::empty::<(&[u8], &[u8])>()).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.get(b""), None);
        assert_eq!(empty.iter().next(), None);

        let entries: Vec<(String, String)> = (0..400)
            .map(|i| {
                let value = if i % 5 == 0 {
                    format!(
                        "Long description {i}: {}",
                        "repeated historical essay text ünïcode ".repeat(8)
                    )
                } else {
                    format!("Short label {i} ünïcode")
                };
                (format!("KEY_{i:04}"), value)
            })
            .collect();
        let table = CompressedTable::pack(entries.iter().map(|(k, v)| (k.as_bytes(), v.as_bytes()))).unwrap();
        assert_eq!(table.len(), entries.len());
        let raw_bytes: usize = entries.iter().map(|(k, v)| k.len() + v.len()).sum();
        assert!(table.compressed_bytes() < raw_bytes, "compressed table shrinks repeated strings");
        assert_eq!(table.decoded_blocks(), (0, 0));

        let mut streamed: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        table.for_each_uncached(|k, v| streamed.push((k.to_vec(), v.to_vec())));
        assert_eq!(streamed.len(), entries.len());
        for ((k, v), (ek, ev)) in streamed.iter().zip(entries.iter()) {
            assert_eq!(k.as_slice(), ek.as_bytes());
            assert_eq!(v.as_slice(), ev.as_bytes());
        }
        assert_eq!(table.decoded_blocks(), (0, 0), "uncached walk leaves every block compressed");

        assert_eq!(table.get(b"KEY_0001"), Some(entries[1].1.as_bytes()));
        assert_eq!(table.get(b"KEY_0254"), Some(entries[254].1.as_bytes()));
        assert_eq!(table.decoded_blocks().1, 0, "short lookups never decode long blocks");

        assert_eq!(table.get(b"KEY_0000"), Some(entries[0].1.as_bytes()));
        assert_eq!(table.get(b"KEY_0255"), Some(entries[255].1.as_bytes()));
        assert_eq!(table.get(b"KEY_0399"), Some(entries[399].1.as_bytes()));
        assert_eq!(table.get(b""), None);
        assert_eq!(table.get(b"KEY_0255_extra"), None);
        assert_eq!(table.get(b"ZZZ"), None);

        let collected: Vec<(&[u8], &[u8])> = table.iter().collect();
        assert_eq!(collected.len(), entries.len());
        for ((k, v), (ek, ev)) in collected.iter().zip(entries.iter()) {
            assert_eq!(*k, ek.as_bytes());
            assert_eq!(*v, ev.as_bytes());
        }
    }
}
