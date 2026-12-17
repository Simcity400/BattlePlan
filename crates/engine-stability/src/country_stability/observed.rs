
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, hash_map::Entry},
    hash::{BuildHasherDefault, Hasher},
};

use engine_native_memory::{Memory, memory::{RecordLayout, RecordSources}};

const BATCH_FIELDS: usize = 64;
const BATCH_BYTES: usize = 8192;

#[derive(Default)]
struct SpanHasher(u64);

impl Hasher for SpanHasher {
    fn finish(&self) -> u64 {
        let mut hash = self.0;
        hash = (hash ^ (hash >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        hash = (hash ^ (hash >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        hash ^ (hash >> 33)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }
}

#[derive(Debug, Default)]
pub struct Memo {
    spans: HashMap<(usize, usize), Option<usize>, BuildHasherDefault<SpanHasher>>,
    bytes: Vec<u8>,
    acquired: usize,
}

impl Memo {
    pub fn clear(&mut self) {
        self.spans.clear();
        self.bytes.clear();
        self.acquired = 0;
    }

    pub fn allocated_bytes(&self) -> usize {
        self.bytes.capacity()
            + self.spans.capacity() * std::mem::size_of::<((usize, usize), Option<usize>)>()
    }

    fn copy(&self, address: usize, destination: &mut [u8]) -> Option<bool> {
        let start = *self.spans.get(&(address, destination.len()))?;
        match start {
            Some(start) if start < self.acquired => {
                destination.copy_from_slice(&self.bytes[start..start + destination.len()]);
                Some(true)
            }
            Some(_) => None,
            None => Some(false),
        }
    }

    fn reserve(&mut self, spans: usize, bytes: usize) -> bool {
        if spans <= self.spans.capacity() - self.spans.len()
            && bytes <= self.bytes.capacity() - self.bytes.len()
        {
            return true;
        }
        crate::allocation::advisory(|| {
            crate::allocation::reserve_map(&mut self.spans, spans).ok()?;
            crate::allocation::reserve(&mut self.bytes, bytes).ok()?;
            Some(())
        })
        .is_some()
    }

    fn room_for(&mut self, key: (usize, usize)) -> bool {
        self.spans.len() < self.spans.capacity()
            || self.spans.contains_key(&key)
            || self.reserve(1, 0)
    }

    fn retain(&mut self, address: usize, bytes: &[u8], copied: bool) -> bool {
        let key = (address, bytes.len());
        if bytes.is_empty() {
            return true;
        }
        if !self.room_for(key) {
            return false;
        }
        let Entry::Vacant(entry) = self.spans.entry(key) else {
            return true;
        };
        let start = if copied {
            if bytes.len() > self.bytes.capacity() - self.bytes.len()
                && crate::allocation::advisory(|| {
                    crate::allocation::reserve(&mut self.bytes, bytes.len())
                })
                .is_err()
            {
                return false;
            }
            let start = self.bytes.len();
            self.bytes.extend_from_slice(bytes);
            self.acquired = self.bytes.len();
            Some(start)
        } else {
            None
        };
        entry.insert(start);
        true
    }
}

struct Chunk {
    spans: [(usize, usize); BATCH_FIELDS],
    count: usize,
    start: usize,
}

impl Chunk {
    fn new(start: usize) -> Self {
        Self {
            spans: [(0, 0); BATCH_FIELDS],
            count: 0,
            start,
        }
    }

    fn discard(&self, memo: &mut Memo) {
        for key in &self.spans[..self.count] {
            memo.spans.remove(key);
        }
        memo.bytes.truncate(self.start);
    }
}

pub(super) struct Observed<'a, M> {
    source: &'a M,
    local: RefCell<&'a mut Memo>,
    shared: RefCell<&'a mut Memo>,
    fallbacks: Cell<u64>,
    stopped: Cell<bool>,
}

impl<'a, M: Memory> Observed<'a, M> {
    pub(super) fn new(source: &'a M, local: &'a mut Memo, shared: &'a mut Memo) -> Self {
        local.clear();
        Self {
            source,
            local: RefCell::new(local),
            shared: RefCell::new(shared),
            fallbacks: Cell::new(0),
            stopped: Cell::new(false),
        }
    }

    pub(super) fn shared(&self) -> Shared<'_, 'a, M> {
        Shared(self)
    }

    pub(super) fn prepared(&self) -> Prepared<'_, 'a, M> {
        Prepared(self)
    }

    pub(super) fn fallbacks(&self) -> u64 {
        self.fallbacks.get()
    }

    pub(super) fn gather(&self, spans: impl IntoIterator<Item = (usize, usize)>, shared: bool) {
        if self.stopped.get() {
            return;
        }
        let mut chunk: Option<Chunk> = None;
        for (address, len) in spans {
            if len == 0 || len > BATCH_BYTES || address == 0 || address.checked_add(len).is_none() {
                continue;
            }
            let (target, other) = if shared {
                (&self.shared, &self.local)
            } else {
                (&self.local, &self.shared)
            };
            if other.borrow().spans.contains_key(&(address, len)) {
                continue;
            }
            let mut memo = target.borrow_mut();
            if !memo.room_for((address, len)) {
                if let Some(chunk) = chunk.as_ref() {
                    chunk.discard(&mut memo);
                }
                self.stopped.set(true);
                return;
            }
            let memo = &mut **memo;
            let Entry::Vacant(entry) = memo.spans.entry((address, len)) else {
                continue;
            };
            if len > memo.bytes.capacity() - memo.bytes.len()
                && crate::allocation::advisory(|| crate::allocation::reserve(&mut memo.bytes, len))
                    .is_err()
            {
                if let Some(chunk) = chunk.as_ref() {
                    chunk.discard(memo);
                }
                self.stopped.set(true);
                return;
            }
            let start = memo.bytes.len();
            let pending = chunk.get_or_insert_with(|| Chunk::new(start));
            memo.bytes.resize(start + len, 0);
            entry.insert(Some(start));
            pending.spans[pending.count] = (address, len);
            pending.count += 1;
            if pending.count == BATCH_FIELDS {
                if !self.gather_chunk(memo, pending) {
                    return;
                }
                chunk = None;
            }
        }
        if let Some(chunk) = chunk {
            let mut memo = if shared {
                self.shared.borrow_mut()
            } else {
                self.local.borrow_mut()
            };
            self.gather_chunk(&mut memo, &chunk);
        }
    }

    fn gather_chunk(&self, memo: &mut Memo, chunk: &Chunk) -> bool {
        let addresses = std::array::from_fn(|index| chunk.spans[index].0);
        let mut remaining = &mut memo.bytes[chunk.start..];
        let mut destinations: [&mut [u8]; BATCH_FIELDS] = std::array::from_fn(|index| {
            let (destination, tail) =
                std::mem::take(&mut remaining).split_at_mut(chunk.spans[index].1);
            remaining = tail;
            destination
        });
        if self.source.copy_scattered(addresses, &mut destinations) != addresses.len() {
            chunk.discard(memo);
            self.fallbacks.set(self.fallbacks.get().saturating_add(1));
            self.stopped.set(true);
            return false;
        }
        memo.acquired = memo.bytes.len();
        true
    }

    fn copy_observed(&self, address: usize, destination: &mut [u8], shared: bool) -> bool {
        if destination.is_empty() {
            return self.source.copy(address, destination);
        }
        if shared && let Some(copied) = self.local.borrow().copy(address, destination) {
            return copied;
        }
        let target = if shared { &self.shared } else { &self.local };
        let mut memo = target.borrow_mut();
        if !memo.room_for((address, destination.len())) {
            self.stopped.set(true);
            return memo
                .copy(address, destination)
                .or_else(|| {
                    (!shared)
                        .then(|| self.shared.borrow().copy(address, destination))
                        .flatten()
                })
                .unwrap_or_else(|| self.source.copy(address, destination));
        }
        let memo = &mut **memo;
        match memo.spans.entry((address, destination.len())) {
            Entry::Occupied(entry) => match *entry.get() {
                Some(start) => {
                    destination.copy_from_slice(&memo.bytes[start..start + destination.len()]);
                    true
                }
                None => false,
            },
            Entry::Vacant(entry) => {
                if !shared && let Some(copied) = self.shared.borrow().copy(address, destination) {
                    return copied;
                }
                let copied = self.source.copy(address, destination);
                let start = if copied {
                    if destination.len() > memo.bytes.capacity() - memo.bytes.len()
                        && crate::allocation::advisory(|| {
                            crate::allocation::reserve(&mut memo.bytes, destination.len())
                        })
                        .is_err()
                    {
                        self.stopped.set(true);
                        return copied;
                    }
                    let start = memo.bytes.len();
                    memo.bytes.extend_from_slice(destination);
                    memo.acquired = memo.bytes.len();
                    Some(start)
                } else {
                    None
                };
                entry.insert(start);
                copied
            }
        }
    }

    pub(super) fn copy_child_heads(
        &self,
        sources: RecordSources<'_>,
        destination: &mut [u8],
    ) -> usize {
        let layout = &super::CHILD_HEAD_LAYOUT;
        let Some(count) = layout.count(sources, destination.len()) else {
            return 0;
        };
        let completed = self.source.copy_records(sources, layout, destination);
        let fields = layout.fields();
        let mut memo = self.local.borrow_mut();
        for index in (2..count.min(completed.saturating_add(1))).step_by(fields.len()) {
            let row = index / fields.len();
            let field = fields[2];
            let Some(address) = sources
                .pointer(row)
                .filter(|&p| p != 0)
                .and_then(|p| p.checked_add(field.source_offset))
                .filter(|p| p.checked_add(field.len).is_some())
            else {
                break;
            };
            let start = row * layout.stride() + field.destination_offset;
            if !memo.retain(
                address,
                &destination[start..start + field.len],
                index < completed,
            ) {
                self.stopped.set(true);
            }
        }
        completed
    }
}

impl<M: Memory> Memory for Observed<'_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.copy_observed(address, destination, false)
    }

    fn prefetch(&self, address: usize, len: usize) {
        self.source.prefetch(address, len);
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        let completed = self.source.copy_scattered(addresses, destinations);
        let mut memo = self.local.borrow_mut();
        for (index, (address, destination)) in addresses
            .into_iter()
            .zip(destinations.iter())
            .take(completed.saturating_add(1))
            .enumerate()
        {
            if !memo.retain(address, destination, index < completed) {
                self.stopped.set(true);
            }
        }
        completed
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        let Some(count) = layout.count(sources, destination.len()) else {
            return 0;
        };
        let completed = self.source.copy_records(sources, layout, destination);
        let fields = layout.fields();
        let mut memo = self.local.borrow_mut();
        for index in 0..count.min(completed.saturating_add(1)) {
            let row = index / fields.len();
            let field = fields[index % fields.len()];
            let Some(address) = sources
                .pointer(row)
                .filter(|&p| p != 0)
                .and_then(|p| p.checked_add(field.source_offset))
                .filter(|p| p.checked_add(field.len).is_some())
            else {
                break;
            };
            let start = row * layout.stride() + field.destination_offset;
            if !memo.retain(
                address,
                &destination[start..start + field.len],
                index < completed,
            ) {
                self.stopped.set(true);
            }
        }
        completed
    }
}

pub(super) struct Shared<'a, 'b, M>(&'a Observed<'b, M>);

impl<M: Memory> Memory for Shared<'_, '_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.0.copy_observed(address, destination, true)
    }

    fn prefetch(&self, address: usize, len: usize) {
        self.0.source.prefetch(address, len);
    }
}

pub(super) struct Prepared<'a, 'b, M>(&'a Observed<'b, M>);

impl<M: Memory> Memory for Prepared<'_, '_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        if self.0.stopped.get() {
            return false;
        }
        self.0
            .local
            .borrow()
            .copy(address, destination)
            .or_else(|| self.0.shared.borrow().copy(address, destination))
            .unwrap_or(false)
    }
}
