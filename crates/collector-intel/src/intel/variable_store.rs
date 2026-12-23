use crate::variable_changes::{Changes, Counts, Taken};
use engine_allocation::{self as allocation, SharedBox};
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    walk::{Buffer, Outcome},
};
use engine_native::{ccountry, cgame_state, cstate};
use engine_scripts::{
    cvariables, cvariables::HEADER, cvariables::Row, cvariables::Scope, cvariables::ScopeRow,
    cvariables::ScopeWalk, cvariables::Store, cvariables::VariableCarry,
};

use std::sync::atomic::{AtomicU64, Ordering};

const SCOPE_CHUNK: usize = 64;
static NEXT_NAMES_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
fn next_names_id() -> u64 {
    NEXT_NAMES_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug)]
pub(crate) struct HeldScope {
    pub scope: Scope,
    pub seed: Option<u32>,
    pub entries: Vec<Row>,
    pub names: SharedBox<Vec<u8>>,
    pub bytes_len: usize,
    pub names_id: u64,
}

impl HeldScope {
    pub(crate) fn from_normalized(
        scope: Scope,
        seed: Option<u32>,
        entries: &[Row],
        names: &[u8],
    ) -> Option<SharedBox<Self>> {
        let mut bytes_len = 0_usize;
        for entry in entries {
            let end = entry.start().checked_add(entry.len())?;
            if end > names.len() {
                return None;
            }
            bytes_len = bytes_len.checked_add(entry.len())?;
        }
        allocation::advisory(|| {
            let entries = allocation::copy_vec(entries).ok()?;
            let names = allocation::shared(allocation::copy_vec(names).ok()?).ok()?;
            allocation::shared(Self {
                scope,
                seed,
                entries,
                names,
                bytes_len,
                names_id: next_names_id(),
            })
            .ok()
        })
    }

    fn from_shared_names(
        scope: Scope,
        seed: Option<u32>,
        entries: &[Row],
        names: SharedBox<Vec<u8>>,
        bytes_len: usize,
        names_id: u64,
    ) -> Option<SharedBox<Self>> {
        allocation::advisory(|| {
            let entries = allocation::copy_vec(entries).ok()?;
            allocation::shared(Self {
                scope,
                seed,
                entries,
                names,
                bytes_len,
                names_id,
            })
            .ok()
        })
    }

    fn from_raw(
        scope: Scope,
        seed: Option<u32>,
        raw_entries: &[Row],
        all_names: &[u8],
    ) -> Option<SharedBox<Self>> {
        let mut total_bytes = 0_usize;
        for entry in raw_entries {
            let end = entry.start().checked_add(entry.len())?;
            if end > all_names.len() {
                return None;
            }
            total_bytes = total_bytes.checked_add(entry.len())?;
        }
        allocation::advisory(|| {
            let mut entries = allocation::vec(raw_entries.len()).ok()?;
            let mut names = allocation::vec(total_bytes).ok()?;
            for entry in raw_entries {
                let rel_start = u32::try_from(names.len()).ok()?;
                names.extend_from_slice(
                    &all_names[entry.start()..entry.start() + entry.len()],
                );
                entries.push(Row {
                    name_start: rel_start,
                    ..*entry
                });
            }
            let names = allocation::shared(names).ok()?;
            allocation::shared(Self {
                scope,
                seed,
                entries,
                names,
                bytes_len: total_bytes,
                names_id: next_names_id(),
            })
            .ok()
        })
    }

    #[cfg(test)]
    pub(crate) fn from_normalized_with_id(
        scope: Scope,
        seed: Option<u32>,
        raw_entries: &[Row],
        all_names: &[u8],
        names_id: u64,
    ) -> Option<SharedBox<Self>> {
        let mut total_bytes = 0usize;
        for entry in raw_entries {
            total_bytes = total_bytes.checked_add(entry.len())?;
        }
        allocation::advisory(|| {
            let mut entries = allocation::vec(raw_entries.len()).ok()?;
            let mut names = allocation::vec(total_bytes).ok()?;
            for entry in raw_entries {
                let rel_start = u32::try_from(names.len()).ok()?;
                names.extend_from_slice(
                    &all_names[entry.start()..entry.start() + entry.len()],
                );
                entries.push(Row {
                    name_start: rel_start,
                    ..*entry
                });
            }
            let names = allocation::shared(names).ok()?;
            allocation::shared(Self {
                scope,
                seed,
                entries,
                names,
                bytes_len: total_bytes,
                names_id,
            })
            .ok()
        })
    }

    fn allocated_bytes(&self) -> usize {
        let owned_names = if SharedBox::strong_count(&self.names) == 1 {
            size_of::<Vec<u8>>() + self.names.capacity()
        } else {
            0
        };
        size_of::<Self>() + self.entries.capacity() * size_of::<Row>() + owned_names
    }
}

#[derive(Debug)]
pub(crate) struct FlatBase {
    pub(crate) rows: Vec<ScopeRow>,
    name_lens: Vec<usize>,
    name_ids: Vec<u64>,
    entries: Vec<Row>,
    pub(crate) names: SharedBox<Vec<u8>>,
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

impl FlatBase {
    fn intern_name(
        pool: &mut Vec<u8>,
        seen: &mut std::collections::HashMap<u64, Vec<(usize, usize)>>,
        name: &[u8],
    ) -> Option<usize> {
        if name.is_empty() {
            return Some(0);
        }
        let hash = fnv1a(name);
        if let Some(bucket) = seen.get(&hash) {
            for &(start, len) in bucket {
                if len == name.len() && &pool[start..start + len] == name {
                    return Some(start);
                }
            }
        }
        let start = pool.len();
        allocation::reserve(pool, name.len()).ok()?;
        pool.extend_from_slice(name);
        if let Some(bucket) = seen.get_mut(&hash) {
            allocation::reserve(bucket, 1).ok()?;
            bucket.push((start, name.len()));
        } else {
            allocation::reserve_map(seen, 1).ok()?;
            let mut bucket = allocation::vec(1).ok()?;
            bucket.push((start, name.len()));
            seen.insert(hash, bucket);
        }
        Some(start)
    }

    pub(crate) fn from_flat(
        rows: &[ScopeRow],
        all_entries: &[Row],
        all_names: &[u8],
    ) -> Option<SharedBox<Self>> {
        let mut total_entries = 0_usize;
        for row in rows {
            let end = row.entries_start.checked_add(row.entries_len)?;
            let slice = all_entries.get(row.entries_start..end)?;
            total_entries = total_entries.checked_add(slice.len())?;
            for entry in slice {
                let entry_end = entry.start().checked_add(entry.len())?;
                if entry_end > all_names.len() {
                    return None;
                }
            }
        }
        allocation::advisory(|| {
            let mut out_rows = allocation::vec(rows.len()).ok()?;
            let mut name_lens = allocation::vec(rows.len()).ok()?;
            let mut name_ids = allocation::vec(rows.len()).ok()?;
            let mut out_entries = allocation::vec(total_entries).ok()?;
            let mut pool = Vec::<u8>::new();
            let mut seen = std::collections::HashMap::<u64, Vec<(usize, usize)>>::new();
            for row in rows {
                let slice = &all_entries[row.entries_start..row.entries_start + row.entries_len];
                let entry_start = out_entries.len();
                let mut scope_bytes = 0_usize;
                for entry in slice {
                    let bytes = &all_names[entry.start()..entry.start() + entry.len()];
                    let start = u32::try_from(Self::intern_name(&mut pool, &mut seen, bytes)?).ok()?;
                    scope_bytes += entry.len();
                    out_entries.push(Row {
                        name_start: start,
                        ..*entry
                    });
                }
                name_lens.push(scope_bytes);
                name_ids.push(next_names_id());
                out_rows.push(ScopeRow {
                    scope: row.scope,
                    entries_start: entry_start,
                    entries_len: slice.len(),
                    seed: row.seed,
                });
            }
            let pool = if pool.capacity() > pool.len().saturating_add(4096) {
                allocation::copy_vec(&pool).ok().unwrap_or(pool)
            } else {
                pool
            };
            let names = allocation::shared(pool).ok()?;
            allocation::shared(Self {
                rows: out_rows,
                name_lens,
                name_ids,
                entries: out_entries,
                names,
            })
            .ok()
        })
    }

    fn get(&self, ordinal: usize) -> Option<(Scope, Option<u32>, &[Row], &[u8])> {
        let row = self.rows.get(ordinal)?;
        let entries = &self.entries[row.entries_start..row.entries_start + row.entries_len];
        Some((row.scope, row.seed, entries, self.names.as_slice()))
    }

    fn get_with_id(&self, ordinal: usize) -> Option<(Scope, Option<u32>, &[Row], &[u8], u64)> {
        let (scope, seed, entries, names) = self.get(ordinal)?;
        let id = *self.name_ids.get(ordinal)?;
        Some((scope, seed, entries, names, id))
    }

    fn shared_names(&self, ordinal: usize) -> Option<(SharedBox<Vec<u8>>, usize, u64)> {
        let bytes_len = *self.name_lens.get(ordinal)?;
        let id = *self.name_ids.get(ordinal)?;
        Some((SharedBox::clone(&self.names), bytes_len, id))
    }

    fn allocated_bytes(&self) -> usize {
        size_of::<Self>()
            + self.rows.capacity() * size_of::<ScopeRow>()
            + self.name_lens.capacity() * size_of::<usize>()
            + self.name_ids.capacity() * size_of::<u64>()
            + self.entries.capacity() * size_of::<Row>()
            + size_of::<Vec<u8>>()
            + self.names.capacity()
    }
}

#[derive(Clone, Debug)]
enum ScopeSlot {
    Base(usize),
    Override(SharedBox<HeldScope>),
}

#[derive(Clone, Debug)]
enum ScopeChunk {
    Base(usize, usize),
    Owned(SharedBox<Vec<ScopeSlot>>),
}

const COMPACT_OVERRIDE_NAME_BYTES: usize = 6 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct VariableSnapshot {
    base: Option<SharedBox<FlatBase>>,
    chunks: Vec<ScopeChunk>,
    len: usize,
    entries_len: usize,
    bytes_len: usize,
    override_count: usize,
    override_owned_name_bytes: usize,
}

impl VariableSnapshot {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn entries_len(&self) -> usize {
        self.entries_len
    }

    pub fn bytes_len(&self) -> usize {
        self.bytes_len
    }

    fn can_shallow_carry(&self) -> bool {
        self.base.is_some() && self.override_count <= (self.len / 3).max(64)
    }

    fn override_name_bytes(base: Option<&SharedBox<FlatBase>>, held: &HeldScope) -> usize {
        let shared_with_base = base
            .is_some_and(|flat| std::ptr::eq(&raw const *held.names, &raw const *flat.names));
        if shared_with_base {
            0
        } else {
            held.names.capacity()
        }
    }

    fn should_compact(&self) -> bool {
        self.base.is_some()
            && (self.override_count >= (self.len / 3).max(64)
                || self.override_owned_name_bytes >= COMPACT_OVERRIDE_NAME_BYTES)
    }

    pub(crate) fn compact(&mut self) {
        let len = self.len;
        let entries_len = self.entries_len;
        let base_names = self.base.as_ref().map(|flat| SharedBox::clone(&flat.names));
        let all_share_base = base_names.is_some() && self.override_owned_name_bytes == 0;
        let reuse_base_prefix = !all_share_base
            && base_names.as_ref().is_some_and(|names| {
                names.len().saturating_add(self.override_owned_name_bytes) <= 24 * 1024 * 1024
            });
        let flat = allocation::advisory(|| {
            let mut out_rows = allocation::vec(len).ok()?;
            let mut name_lens = allocation::vec(len).ok()?;
            let mut name_ids = allocation::vec(len).ok()?;
            let mut out_entries = allocation::vec(entries_len).ok()?;
            let names = if all_share_base {
                let base_names = base_names.as_ref()?;
                let base_ptr = &raw const **base_names;
                for ordinal in 0..len {
                    let (scope, seed, entries, scope_names, names_id) =
                        self.get_with_id(ordinal)?;
                    if !std::ptr::eq(scope_names.as_ptr(), base_names.as_ptr())
                        || scope_names.len() != base_names.len()
                    {
                        let _ = base_ptr;
                        return None;
                    }
                    let entry_start = out_entries.len();
                    let scope_bytes = self.scope_bytes_len(ordinal)?;
                    out_entries.extend_from_slice(entries);
                    name_lens.push(scope_bytes);
                    name_ids.push(names_id);
                    out_rows.push(ScopeRow {
                        scope,
                        entries_start: entry_start,
                        entries_len: entries.len(),
                        seed,
                    });
                }
                SharedBox::clone(base_names)
            } else if reuse_base_prefix {
                let base_names = base_names.as_ref()?;
                let mut pool = allocation::vec(
                    base_names
                        .len()
                        .saturating_add(self.override_owned_name_bytes),
                )
                .ok()?;
                pool.extend_from_slice(base_names);
                let mut seen = std::collections::HashMap::<u64, Vec<(usize, usize)>>::new();
                for ordinal in 0..len {
                    let (scope, seed, entries, scope_names, names_id) =
                        self.get_with_id(ordinal)?;
                    let entry_start = out_entries.len();
                    if std::ptr::eq(scope_names.as_ptr(), base_names.as_ptr())
                        && scope_names.len() == base_names.len()
                    {
                        let scope_bytes = self.scope_bytes_len(ordinal)?;
                        out_entries.extend_from_slice(entries);
                        name_lens.push(scope_bytes);
                    } else {
                        let mut scope_bytes = 0_usize;
                        for entry in entries {
                            let bytes =
                                scope_names.get(entry.start()..entry.start() + entry.len())?;
                            let start =
                                u32::try_from(FlatBase::intern_name(&mut pool, &mut seen, bytes)?)
                                    .ok()?;
                            scope_bytes += entry.len();
                            out_entries.push(Row {
                                name_start: start,
                                ..*entry
                            });
                        }
                        name_lens.push(scope_bytes);
                    }
                    name_ids.push(names_id);
                    out_rows.push(ScopeRow {
                        scope,
                        entries_start: entry_start,
                        entries_len: entries.len(),
                        seed,
                    });
                }
                let pool = if pool.capacity() > pool.len().saturating_add(4096) {
                    allocation::copy_vec(&pool).ok().unwrap_or(pool)
                } else {
                    pool
                };
                allocation::shared(pool).ok()?
            } else {
                let mut pool = Vec::<u8>::new();
                let mut seen = std::collections::HashMap::<u64, Vec<(usize, usize)>>::new();
                for ordinal in 0..len {
                    let (scope, seed, entries, names, names_id) = self.get_with_id(ordinal)?;
                    let entry_start = out_entries.len();
                    let mut scope_bytes = 0_usize;
                    for entry in entries {
                        let bytes = names.get(entry.start()..entry.start() + entry.len())?;
                        let start =
                            u32::try_from(FlatBase::intern_name(&mut pool, &mut seen, bytes)?)
                                .ok()?;
                        scope_bytes += entry.len();
                        out_entries.push(Row {
                            name_start: start,
                            ..*entry
                        });
                    }
                    name_lens.push(scope_bytes);
                    name_ids.push(names_id);
                    out_rows.push(ScopeRow {
                        scope,
                        entries_start: entry_start,
                        entries_len: entries.len(),
                        seed,
                    });
                }
                let pool = if pool.capacity() > pool.len().saturating_add(4096) {
                    allocation::copy_vec(&pool).ok().unwrap_or(pool)
                } else {
                    pool
                };
                allocation::shared(pool).ok()?
            };
            allocation::shared(FlatBase {
                rows: out_rows,
                name_lens,
                name_ids,
                entries: out_entries,
                names,
            })
            .ok()
        });
        if let Some(flat) = flat
            && let Some(rebuilt) = Self::from_base(flat)
        {
            *self = rebuilt;
        }
    }

    fn slot(&self, ordinal: usize) -> Option<ScopeSlot> {
        let chunk = self.chunks.get(ordinal / SCOPE_CHUNK)?;
        let slot = ordinal % SCOPE_CHUNK;
        match chunk {
            ScopeChunk::Base(start, count) => {
                (slot < *count).then_some(ScopeSlot::Base(start + slot))
            }
            ScopeChunk::Owned(slots) => slots.get(slot).cloned(),
        }
    }

    fn base_index(&self, ordinal: usize) -> Option<usize> {
        let chunk = self.chunks.get(ordinal / SCOPE_CHUNK)?;
        let slot = ordinal % SCOPE_CHUNK;
        match chunk {
            ScopeChunk::Base(start, count) => (slot < *count).then_some(start + slot),
            ScopeChunk::Owned(slots) => match slots.get(slot)? {
                ScopeSlot::Base(index) => Some(*index),
                ScopeSlot::Override(_) => None,
            },
        }
    }

    pub fn get(&self, ordinal: usize) -> Option<(Scope, Option<u32>, &[Row], &[u8])> {
        let (scope, seed, entries, names, _) = self.get_with_id(ordinal)?;
        Some((scope, seed, entries, names))
    }

    pub(crate) fn get_with_id(&self, ordinal: usize) -> Option<(Scope, Option<u32>, &[Row], &[u8], u64)> {
        let chunk = self.chunks.get(ordinal / SCOPE_CHUNK)?;
        let slot = ordinal % SCOPE_CHUNK;
        match chunk {
            ScopeChunk::Base(start, count) => {
                if slot >= *count {
                    return None;
                }
                self.base.as_ref()?.get_with_id(start + slot)
            }
            ScopeChunk::Owned(slots) => match slots.get(slot)? {
                ScopeSlot::Base(base_index) => self.base.as_ref()?.get_with_id(*base_index),
                ScopeSlot::Override(held) => {
                    Some((held.scope, held.seed, &held.entries, &held.names, held.names_id))
                }
            },
        }
    }

    fn shared_names(&self, ordinal: usize) -> Option<(SharedBox<Vec<u8>>, usize, u64)> {
        let chunk = self.chunks.get(ordinal / SCOPE_CHUNK)?;
        let slot = ordinal % SCOPE_CHUNK;
        match chunk {
            ScopeChunk::Base(start, count) => {
                if slot >= *count {
                    return None;
                }
                self.base.as_ref()?.shared_names(start + slot)
            }
            ScopeChunk::Owned(slots) => match slots.get(slot)? {
                ScopeSlot::Base(base_index) => self.base.as_ref()?.shared_names(*base_index),
                ScopeSlot::Override(held) => {
                    Some((SharedBox::clone(&held.names), held.bytes_len, held.names_id))
                }
            },
        }
    }

    fn scope_bytes_len(&self, ordinal: usize) -> Option<usize> {
        let chunk = self.chunks.get(ordinal / SCOPE_CHUNK)?;
        let slot = ordinal % SCOPE_CHUNK;
        match chunk {
            ScopeChunk::Base(start, count) => {
                if slot >= *count {
                    return None;
                }
                self.base.as_ref()?.name_lens.get(start + slot).copied()
            }
            ScopeChunk::Owned(slots) => match slots.get(slot)? {
                ScopeSlot::Base(base_index) => {
                    self.base.as_ref()?.name_lens.get(*base_index).copied()
                }
                ScopeSlot::Override(held) => Some(held.bytes_len),
            },
        }
    }

    fn clear(&mut self) {
        self.base = None;
        self.chunks.clear();
        self.len = 0;
        self.entries_len = 0;
        self.bytes_len = 0;
        self.override_count = 0;
        self.override_owned_name_bytes = 0;
    }

    pub(crate) fn shallow_clone(&self) -> Option<Self> {
        let chunks = allocation::advisory(|| {
            let mut out = allocation::vec(self.chunks.len()).ok()?;
            out.extend(self.chunks.iter().cloned());
            Some(out)
        })?;
        Some(Self {
            base: self.base.as_ref().map(SharedBox::clone),
            chunks,
            len: self.len,
            entries_len: self.entries_len,
            bytes_len: self.bytes_len,
            override_count: self.override_count,
            override_owned_name_bytes: self.override_owned_name_bytes,
        })
    }

    pub(crate) fn from_base(base: SharedBox<FlatBase>) -> Option<Self> {
        let len = base.rows.len();
        let entries_len = base.entries.len();
        let bytes_len: usize = base.name_lens.iter().copied().sum();
        let chunk_count = len.div_ceil(SCOPE_CHUNK);
        let chunks = allocation::advisory(|| {
            let mut chunks = allocation::vec(chunk_count).ok()?;
            let mut start = 0;
            while start < len {
                let take = (len - start).min(SCOPE_CHUNK);
                chunks.push(ScopeChunk::Base(start, take));
                start += take;
            }
            Some(chunks)
        })?;
        Some(Self {
            base: Some(base),
            chunks,
            len,
            entries_len,
            bytes_len,
            override_count: 0,
            override_owned_name_bytes: 0,
        })
    }

    fn rebuild_from_walk(
        &self,
        rows: &[ScopeRow],
        plans: &[Plan],
        entries: &[Row],
        names: &[u8],
    ) -> Option<Self> {
        let base = self.base.as_ref()?;
        if rows.len() != plans.len() {
            return None;
        }
        let len = rows.len();
        let chunk_count = len.div_ceil(SCOPE_CHUNK);
        let mut chunks = allocation::advisory(|| allocation::vec(chunk_count).ok())?;
        let mut entries_len = 0_usize;
        let mut bytes_len = 0_usize;
        let mut override_count = 0_usize;
        let mut override_owned_name_bytes = 0_usize;
        let mut chunk_start = 0_usize;
        while chunk_start < len {
            let count = (len - chunk_start).min(SCOPE_CHUNK);
            let contiguous_base = plans[chunk_start]
                .carried
                .then(|| plans[chunk_start].held.and_then(|h| self.base_index(h as usize)))
                .flatten()
                .filter(|&base_start| {
                    base_start + count <= base.rows.len()
                        && (0..count).all(|offset| {
                            let j = chunk_start + offset;
                            let plan = &plans[j];
                            plan.carried
                                && plan.held.and_then(|h| self.base_index(h as usize))
                                    == Some(base_start + offset)
                                && base.rows[base_start + offset].scope == rows[j].scope
                                && base.rows[base_start + offset].seed == rows[j].seed
                        })
                });
            if let Some(base_start) = contiguous_base {
                for offset in 0..count {
                    let b = base_start + offset;
                    entries_len += base.rows[b].entries_len;
                    bytes_len += base.name_lens[b];
                }
                chunks.push(ScopeChunk::Base(base_start, count));
            } else {
                let mut slots = allocation::advisory(|| allocation::vec(count).ok())?;
                for offset in 0..count {
                    let j = chunk_start + offset;
                    let row = &rows[j];
                    let plan = &plans[j];
                    if let Some(read) = &plan.read {
                        entries_len += read.scope.entries.len();
                        bytes_len += read.scope.bytes_len;
                        override_count += 1;
                        override_owned_name_bytes +=
                            Self::override_name_bytes(Some(base), &read.scope);
                        slots.push(ScopeSlot::Override(SharedBox::clone(&read.scope)));
                    } else if plan.carried {
                        let old_idx = plan.held? as usize;
                        let (old_scope, old_seed, old_entries, _) = self.get(old_idx)?;
                        let old_bytes = self.scope_bytes_len(old_idx)?;
                        if old_scope == row.scope && old_seed == row.seed {
                            let slot = self.slot(old_idx)?;
                            if let ScopeSlot::Override(held) = &slot {
                                override_count += 1;
                                override_owned_name_bytes +=
                                    Self::override_name_bytes(Some(base), held);
                            }
                            entries_len += old_entries.len();
                            bytes_len += old_bytes;
                            slots.push(slot);
                        } else {
                            let (shared_names, shared_bytes, names_id) = self.shared_names(old_idx)?;
                            let held = HeldScope::from_shared_names(
                                row.scope,
                                row.seed,
                                old_entries,
                                shared_names,
                                shared_bytes,
                                names_id,
                            )?;
                            override_count += 1;
                            override_owned_name_bytes +=
                                Self::override_name_bytes(Some(base), &held);
                            entries_len += held.entries.len();
                            bytes_len += held.bytes_len;
                            slots.push(ScopeSlot::Override(held));
                        }
                    } else {
                        let end = row.entries_start.checked_add(row.entries_len)?;
                        let raw_entries = entries.get(row.entries_start..end)?;
                        let held = HeldScope::from_raw(row.scope, row.seed, raw_entries, names)?;
                        override_count += 1;
                        override_owned_name_bytes += Self::override_name_bytes(Some(base), &held);
                        entries_len += held.entries.len();
                        bytes_len += held.bytes_len;
                        slots.push(ScopeSlot::Override(held));
                    }
                }
                let shared = allocation::advisory(|| allocation::shared(slots).ok())?;
                chunks.push(ScopeChunk::Owned(shared));
            }
            chunk_start += count;
        }
        Some(Self {
            base: Some(SharedBox::clone(base)),
            chunks,
            len,
            entries_len,
            bytes_len,
            override_count,
            override_owned_name_bytes,
        })
    }

    pub(crate) fn replace(&mut self, ordinal: usize, scope: SharedBox<HeldScope>) -> Option<()> {
        let old_entries = self.get(ordinal)?.2.len();
        let old_bytes = self.scope_bytes_len(ordinal)?;
        let new_entries = scope.entries.len();
        let new_bytes = scope.bytes_len;
        let new_owned = Self::override_name_bytes(self.base.as_ref(), &scope);
        let base_ref = self.base.as_ref();
        let chunk_ref = self.chunks.get_mut(ordinal / SCOPE_CHUNK)?;
        let slot = ordinal % SCOPE_CHUNK;
        let added_override;
        let old_owned;
        match chunk_ref {
            ScopeChunk::Base(start, count) => {
                if slot >= *count {
                    return None;
                }
                let base_start = *start;
                let base_count = *count;
                let next = allocation::advisory(|| {
                    let mut slots = allocation::vec(base_count).ok()?;
                    for offset in 0..base_count {
                        if offset == slot {
                            slots.push(ScopeSlot::Override(SharedBox::clone(&scope)));
                        } else {
                            slots.push(ScopeSlot::Base(base_start + offset));
                        }
                    }
                    allocation::shared(slots).ok()
                })?;
                *chunk_ref = ScopeChunk::Owned(next);
                added_override = true;
                old_owned = 0;
            }
            ScopeChunk::Owned(chunk_arc) => {
                if slot >= chunk_arc.len() {
                    return None;
                }
                added_override = matches!(chunk_arc[slot], ScopeSlot::Base(_));
                old_owned = match &chunk_arc[slot] {
                    ScopeSlot::Base(_) => 0,
                    ScopeSlot::Override(held) => Self::override_name_bytes(base_ref, held),
                };
                if let Some(chunk) = SharedBox::get_mut(chunk_arc) {
                    chunk[slot] = ScopeSlot::Override(scope);
                } else {
                    let next = allocation::advisory(|| {
                        let mut chunk = allocation::vec(chunk_arc.len()).ok()?;
                        chunk.extend(chunk_arc.iter().cloned());
                        chunk[slot] = ScopeSlot::Override(scope);
                        allocation::shared(chunk).ok()
                    })?;
                    *chunk_arc = next;
                }
            }
        }
        if added_override {
            self.override_count += 1;
        }
        self.override_owned_name_bytes = self
            .override_owned_name_bytes
            .saturating_sub(old_owned)
            .saturating_add(new_owned);
        self.entries_len = self.entries_len - old_entries + new_entries;
        self.bytes_len = self.bytes_len - old_bytes + new_bytes;
        Some(())
    }

    pub(crate) fn allocated_bytes_shallow(&self) -> usize {
        self.chunks.capacity() * size_of::<ScopeChunk>()
    }

    fn allocated_bytes_owned(&self) -> usize {
        let mut bytes = self.allocated_bytes_shallow();
        if let Some(base) = &self.base {
            bytes += base.allocated_bytes();
        }
        for chunk in &self.chunks {
            if let ScopeChunk::Owned(slots) = chunk {
                bytes += size_of::<Vec<ScopeSlot>>() + slots.capacity() * size_of::<ScopeSlot>();
                for slot in slots.iter() {
                    if let ScopeSlot::Override(scope) = slot {
                        bytes += scope.allocated_bytes();
                    }
                }
            }
        }
        bytes
    }

    #[cfg(any(test, feature = "test-support"))]
    fn materialize(
        &self,
        rows: &mut Vec<ScopeRow>,
        entries: &mut Vec<Row>,
        names: &mut Vec<u8>,
    ) -> Option<ScopeWalk> {
        grow(rows, self.len)?;
        grow(entries, self.entries_len)?;
        grow(names, self.bytes_len)?;
        let mut row_at = 0;
        let mut entry_at = 0;
        let mut byte_at = 0;
        for ordinal in 0..self.len {
            let (scope, seed, scope_entries, scope_names) = self.get(ordinal)?;
            let count = scope_entries.len();
            rows[row_at] = ScopeRow {
                scope,
                entries_start: entry_at,
                entries_len: count,
                seed,
            };
            for (target, entry) in entries[entry_at..entry_at + count]
                .iter_mut()
                .zip(scope_entries)
            {
                let start = u32::try_from(byte_at).ok()?;
                let slice = scope_names.get(entry.start()..entry.start() + entry.len())?;
                names[byte_at..byte_at + entry.len()].copy_from_slice(slice);
                byte_at += entry.len();
                *target = Row {
                    name_start: start,
                    ..*entry
                };
            }
            row_at += 1;
            entry_at += count;
        }
        Some(ScopeWalk {
            outcome: Outcome::Rows { len: row_at },
            entries_len: entry_at,
            required_entries: entry_at,
            bytes_len: byte_at,
            required_bytes: byte_at,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QuietKey {
    taken: Taken,
    roster: (u64, u64),
    scope: (usize, usize),
}

#[derive(Default)]
struct Witness {
    global: usize,
    countries: Vec<(usize, u32)>,
    state_header: [u8; 16],
    states: Vec<usize>,
}

impl Witness {
    fn read(&mut self, memory: &impl Memory, base: usize, state: usize) -> bool {
        self.countries.clear();
        self.states.clear();
        let Some(global) = state
            .checked_add(cgame_state::GLOBAL_VARIABLES)
            .and_then(|at| engine_native_memory::read::<u64>(memory, at))
            .and_then(|pointer| usize::try_from(pointer).ok())
        else {
            return false;
        };
        self.global = global;
        let Ok(countries) = ccountry::Reader::new(memory, base, state) else {
            return false;
        };
        for slot in 1..countries.count() {
            match countries.at(slot) {
                Ok(Some(country)) => {
                    if allocation::advisory(|| allocation::reserve(&mut self.countries, 1)).is_err()
                    {
                        return false;
                    }
                    self.countries.push((country.pointer, country.id));
                }
                Ok(None) => {}
                Err(_) => return false,
            }
        }
        let Some(header) = cstate::header(memory, state) else {
            return false;
        };
        let Some(array) = Array::from_header(header, 8).filter(|array| array.count >= 2) else {
            return false;
        };
        self.state_header = header;
        allocation::advisory(|| {
            allocation::resize_default(&mut self.states, array.count as usize - 1)
        })
        .is_ok()
            && cstate::read_slots(memory, array, &mut self.states).is_ok()
    }

    fn same(&self, other: &Self) -> bool {
        self.global == other.global
            && self.countries == other.countries
            && self.state_header == other.state_header
            && self.states == other.states
    }

    fn agrees(&self, rows: &[ScopeRow], global: Option<usize>) -> bool {
        let mut scopes = rows.iter().map(|row| row.scope);
        if scopes.next() != Some(Scope::Global) || global != Some(self.global) {
            return false;
        }
        for &(_, id) in &self.countries {
            if scopes.next() != Some(Scope::Country(id)) {
                return false;
            }
        }
        for (slot, &pointer) in self.states.iter().enumerate() {
            if pointer != 0 && scopes.next() != Some(Scope::State(slot as u32 + 1)) {
                return false;
            }
        }
        scopes.all(|scope| matches!(scope, Scope::Character(_)))
    }

    fn measure(&self) -> usize {
        self.countries.capacity() * size_of::<(usize, u32)>()
            + self.states.capacity() * size_of::<usize>()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Meta {
    container: usize,
    certificate: Option<(u64, u64)>,
    fresh: bool,
    header: [u8; HEADER],
}

struct Plan {
    held: Option<u32>,
    carried: bool,
    meta: Meta,
    read: Option<ScopeResult>,
}

struct ScopeResult {
    scope: SharedBox<HeldScope>,
    same_entries: bool,
}

struct ScopeRead {
    token: usize,
    head: cvariables::Head,
    scope: Scope,
    seed: Option<u32>,
    previous: Option<usize>,
    value_only: bool,
    captured: Option<ScopeResult>,
}

pub struct VariableShard {
    snapshot: SharedBox<VariableSnapshot>,
    reads: Vec<ScopeRead>,
    rows: usize,
}

impl VariableShard {
    pub fn capture(&mut self, memory: &impl Memory, base: usize) {
        let _reads = crate::read_accounting::table(super::TABLES[8]);
        for read in &mut self.reads {
            if read.value_only
                && let Some(at) = read.previous
                && let Some((_, _, old_entries, _, _)) = self.snapshot.get_with_id(at)
                && !old_entries.is_empty()
            {
                let mut entries = Vec::new();
                if allocation::advisory(|| allocation::resize_default(&mut entries, old_entries.len()))
                    .is_ok()
                    && let Ok(changed) = cvariables::walk_values_only(
                        memory,
                        base,
                        read.head,
                        old_entries,
                        &mut entries,
                    )
                {
                    let Some((names, bytes_len, names_id)) = self.snapshot.shared_names(at) else {
                        return;
                    };
                    let held = HeldScope {
                        scope: read.scope,
                        seed: read.seed,
                        entries,
                        names,
                        bytes_len,
                        names_id,
                    };
                    let Ok(scope) = allocation::advisory(|| allocation::shared(held)) else {
                        return;
                    };
                    read.captured = Some(ScopeResult {
                        scope,
                        same_entries: !changed,
                    });
                    continue;
                }
            }
            let mut entries = Vec::new();
            let mut names = Vec::new();
            let previous = read.previous.and_then(|at| self.snapshot.get(at));
            if let Some(old_bytes) = read.previous.and_then(|at| self.snapshot.scope_bytes_len(at)) {
                let _ = allocation::advisory(|| allocation::reserve(&mut names, old_bytes));
            }
            let walk = allocation::advisory(|| {
                cvariables::walk_head_buffer(
                    memory,
                    base,
                    read.head,
                    Buffer::Growing(&mut entries),
                    Buffer::Growing(&mut names),
                )
            });
            let Outcome::Rows { len } = walk.outcome else { return };
            entries.truncate(len);
            names.truncate(walk.bytes_len);
            let same_entries = previous.is_some_and(|(_, _, old_entries, old_names)| {
                same_entries(&entries, &names, old_entries, old_names)
            });
            let (entries, shared_names, bytes_len, names_id) = if let Some(at) = read.previous
                && let Some((_, _, old_entries, old_names)) = previous
                && entries.len() == old_entries.len()
                && entries.iter().zip(old_entries).all(|(left, right)| {
                    left.name_len == right.name_len
                        && names.get(left.start()..left.start() + left.len())
                            == old_names.get(right.start()..right.start() + right.len())
                })
                && let Some((shared_names, shared_bytes, names_id)) =
                    self.snapshot.shared_names(at)
            {
                for (new_row, old_row) in entries.iter_mut().zip(old_entries) {
                    new_row.name_start = old_row.name_start;
                }
                (entries, shared_names, shared_bytes, names_id)
            } else {
                let bytes_len = walk.bytes_len;
                let Ok(shared_names) = allocation::advisory(|| allocation::shared(names)) else {
                    return;
                };
                (entries, shared_names, bytes_len, next_names_id())
            };
            let held = HeldScope {
                scope: read.scope,
                seed: read.seed,
                entries,
                names: shared_names,
                bytes_len,
                names_id,
            };
            let Ok(scope) = allocation::advisory(|| allocation::shared(held)) else { return };
            read.captured = Some(ScopeResult { scope, same_entries });
        }
    }
}

pub type VariableDispatch<'a> = &'a dyn Fn(Vec<VariableShard>) -> Option<Vec<VariableShard>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariableDelta {
    pub generation: Option<u64>,
    pub since: Option<u64>,
    pub same_scopes: bool,
    pub changed: Vec<u32>,
    pub seed_only: Vec<u32>,
}

impl VariableDelta {
    pub fn clear(&mut self) {
        self.generation = None;
        self.since = None;
        self.same_scopes = false;
        self.changed.clear();
        self.seed_only.clear();
    }

    pub fn allocated_bytes(&self) -> usize {
        (self.changed.capacity() + self.seed_only.capacity()) * size_of::<u32>()
    }
}

#[inline]
fn pointer_slot(container: usize, mask: usize) -> usize {
    let hash = (container as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    ((hash ^ (hash >> 32)) as usize) & mask
}

#[derive(Default)]
struct Held {
    snapshot: VariableSnapshot,
    meta: Vec<Meta>,
    index: Vec<(usize, u32)>,
    always: Vec<u32>,
    fresh: Vec<u32>,
    taken: Option<Taken>,
    generation: Option<u64>,
    quiet: Option<QuietKey>,
    witness: Witness,
    #[cfg(any(test, feature = "test-support"))]
    full_copies: usize,
}

impl Held {
    fn clear(&mut self) {
        self.snapshot.clear();
        self.meta.clear();
        self.index.clear();
        self.always.clear();
        self.fresh.clear();
        self.taken = None;
        self.generation = None;
        self.quiet = None;
    }

    #[inline]
    fn find(&self, container: usize) -> Option<usize> {
        if container == 0 || self.index.is_empty() {
            return None;
        }
        let mask = self.index.len() - 1;
        let mut slot = pointer_slot(container, mask);
        loop {
            let (held, index) = self.index[slot];
            if held == 0 {
                return None;
            }
            if held == container {
                return (index != u32::MAX).then_some(index as usize);
            }
            slot = (slot + 1) & mask;
        }
    }

    fn publish_from(&mut self, rows: &[ScopeRow], entries: &[Row], names: &[u8]) -> bool {
        let Some(next) =
            FlatBase::from_flat(rows, entries, names).and_then(VariableSnapshot::from_base)
        else {
            return false;
        };
        self.snapshot = next;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.full_copies += 1;
        }
        true
    }

    fn publish_shallow(
        &mut self,
        rows: &[ScopeRow],
        plans: &[Plan],
        entries: &[Row],
        names: &[u8],
    ) -> Option<VariableSnapshot> {
        let next = self.snapshot.rebuild_from_walk(rows, plans, entries, names)?;
        let published = next.shallow_clone()?;
        self.snapshot = next;
        Some(published)
    }

    fn certify(&mut self, plans: &[Plan]) -> bool {
        let len = self.snapshot.len();
        let buckets = if len == 0 {
            0
        } else {
            let Some(buckets) = len
                .checked_mul(2)
                .and_then(|n| n.max(16).checked_next_power_of_two())
            else {
                return false;
            };
            buckets
        };
        let stored = allocation::advisory(|| {
            self.meta.clear();
            self.index.clear();
            self.always.clear();
            self.fresh.clear();
            allocation::reserve(&mut self.meta, len)?;
            allocation::reserve(&mut self.index, buckets)?;
            allocation::reserve(&mut self.always, len)?;
            allocation::reserve(&mut self.fresh, len)?;
            std::io::Result::Ok(())
        });
        if stored.is_err() || plans.len() != len || u32::try_from(len).is_err() || len == u32::MAX as usize {
            return false;
        }
        self.meta.extend(plans.iter().map(|plan| plan.meta));
        self.index.resize(buckets, (0, 0));
        let mask = buckets.saturating_sub(1);
        let mut had_duplicate = false;
        for (index, meta) in self.meta.iter().enumerate() {
            if meta.certificate.is_some() && meta.container != 0 && buckets != 0 {
                let mut slot = pointer_slot(meta.container, mask);
                loop {
                    let (held, existing) = self.index[slot];
                    if held == 0 {
                        self.index[slot] = (meta.container, index as u32);
                        break;
                    }
                    if held == meta.container {
                        had_duplicate = true;
                        if existing != u32::MAX {
                            self.always.push(existing);
                            self.index[slot] = (meta.container, u32::MAX);
                        }
                        self.always.push(index as u32);
                        break;
                    }
                    slot = (slot + 1) & mask;
                }
            } else {
                self.always.push(index as u32);
            }
        }
        if had_duplicate {
            self.always.sort_unstable();
        }
        for (index, meta) in self.meta.iter().enumerate() {
            if meta.fresh
                && meta.certificate.is_some()
                && meta.container != 0
                && (!had_duplicate || self.find(meta.container) == Some(index))
            {
                self.fresh.push(index as u32);
            }
        }
        true
    }

    fn measure(&self) -> usize {
        self.snapshot.allocated_bytes_owned()
            + self.meta.capacity() * size_of::<Meta>()
            + self.index.capacity() * size_of::<(usize, u32)>()
            + (self.always.capacity() + self.fresh.capacity()) * size_of::<u32>()
            + self.witness.measure()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Hour {
    taken: Option<Taken>,
    roster: Option<(u64, u64)>,
    scope: (usize, usize),
    marks: bool,
    witness: bool,
}

impl Hour {
    fn key(&self) -> Option<QuietKey> {
        Some(QuietKey {
            taken: self.taken?,
            roster: self.roster?,
            scope: self.scope,
        })
        .filter(|_| self.witness)
    }
}

#[derive(Default)]
pub struct VariableStore {
    held: Held,
    hour: Hour,
    marked: Vec<usize>,
    marked_bloom: [u64; 8],
    structural_marked: Vec<usize>,
    structural_complete: bool,
    witness: Witness,
    plans: Vec<Plan>,
    visits: Vec<(u32, bool)>,
    visiting: Option<(u32, bool)>,
    since: Option<u64>,
    changed: Vec<u32>,
    seed_only: Vec<u32>,
    scratch_entries: Vec<Row>,
    scratch_names: Vec<u8>,
    pending_updates: Vec<(usize, SharedBox<HeldScope>)>,
    unlisted: bool,
    quiet: bool,
    shallow_carry: bool,
    renewed: bool,
    broken: bool,
    counts: Counts,
    bytes: usize,
    forgotten: bool,
}

impl VariableStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn forget(&mut self) {
        self.forgotten = true;
    }

    pub fn allocated_bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn full_copies(&self) -> usize {
        self.held.full_copies
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn counts(&self) -> Counts {
        self.counts
    }

    fn begin(&mut self, changes: &dyn Changes) {
        if std::mem::take(&mut self.forgotten) {
            self.held.clear();
        }
        self.since = self.held.generation;
        self.plans.clear();
        let target_plans = self.held.meta.len();
        if self.plans.capacity() < target_plans {
            let _ = allocation::advisory(|| allocation::reserve(&mut self.plans, target_plans));
        }
        self.visits.clear();
        self.visiting = None;
        self.pending_updates.clear();
        self.clear_changed();
        self.quiet = false;
        self.shallow_carry = false;
        self.renewed = false;
        self.broken = false;
        self.counts = Counts::default();
        self.marked.clear();
        self.marked_bloom = [0; 8];
        let marked = &mut self.marked;
        let bloom = &mut self.marked_bloom;
        let mut complete = true;
        let taken = changes.take(&mut |container| {
            let h = container.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as usize);
            let b1 = (h >> 55) & 511;
            let b2 = (h >> 46) & 511;
            bloom[b1 >> 6] |= 1u64 << (b1 & 63);
            bloom[b2 >> 6] |= 1u64 << (b2 & 63);
            if allocation::advisory(|| allocation::reserve(marked, 1)).is_ok() {
                marked.push(container);
            } else {
                complete = false;
            }
        });
        self.marked.sort_unstable();
        self.marked.dedup();
        self.structural_complete = changes.take_structural(&mut self.structural_marked);
        self.structural_marked.sort_unstable();
        self.structural_marked.dedup();
        self.hour = Hour {
            taken,
            roster: changes.roster(),
            scope: (0, 0),
            marks: complete,
            witness: false,
        };
    }

    #[inline]
    fn can_walk_values_only(&self, container: usize, index: usize, head: &cvariables::Head) -> bool {
        self.structural_complete
            && self.hour.taken.is_some()
            && self.hour.taken == self.held.taken
            && self
                .held
                .meta
                .get(index)
                .is_some_and(|meta| meta.container == container && meta.header == head.header())
            && self.structural_marked.binary_search(&container).is_err()
    }

    #[inline]
    fn unmarked(&self, container: usize) -> bool {
        if !(self.hour.marks && self.hour.taken.is_some() && self.hour.taken == self.held.taken) {
            return false;
        }
        if self.marked.is_empty() {
            return true;
        }
        let h = container.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as usize);
        let b1 = (h >> 55) & 511;
        let b2 = (h >> 46) & 511;
        if (self.marked_bloom[b1 >> 6] & (1u64 << (b1 & 63))) == 0
            || (self.marked_bloom[b2 >> 6] & (1u64 << (b2 & 63))) == 0
        {
            return true;
        }
        self.marked.binary_search(&container).is_err()
    }

    fn plan_visits(&mut self) -> bool {
        let Self {
            held,
            marked,
            visits,
            ..
        } = self;
        visits.clear();
        let demand = marked.len() + held.always.len() + held.fresh.len();
        if allocation::advisory(|| allocation::reserve(visits, demand)).is_err() {
            return false;
        }
        for &container in marked.iter() {
            if let Some(index) = held.find(container) {
                visits.push((index as u32, true));
            }
        }
        visits.extend(held.always.iter().map(|&index| (index, false)));
        visits.extend(held.fresh.iter().map(|&index| (index, true)));
        visits.sort_unstable();
        visits.dedup_by(|later, kept| {
            let same = later.0 == kept.0;
            if same {
                kept.1 |= later.1;
            }
            same
        });
        true
    }

    fn clear_changed(&mut self) {
        self.changed.clear();
        self.seed_only.clear();
        self.unlisted = false;
    }

    fn change(&mut self, index: u32) {
        if self.unlisted
            || allocation::advisory(|| allocation::reserve(&mut self.changed, 1)).is_err()
        {
            self.unlisted = true;
        } else {
            self.changed.push(index);
        }
    }

    fn seed_change(&mut self, index: u32) {
        if self.unlisted
            || allocation::advisory(|| allocation::reserve(&mut self.seed_only, 1)).is_err()
        {
            self.unlisted = true;
        } else {
            self.seed_only.push(index);
        }
    }

    fn delta(&mut self, rows: &[ScopeRow], delta: &mut VariableDelta) {
        if !self.quiet {
            self.clear_changed();
            self.unlisted = self.plans.len() != rows.len();
            for index in 0..self.plans.len().min(rows.len()) {
                let plan = &self.plans[index];
                if plan.carried
                    && let Some((scope, seed, _, _)) = plan
                        .held
                        .and_then(|held| self.held.snapshot.get(held as usize))
                    && scope == rows[index].scope
                {
                    if seed != rows[index].seed {
                        self.seed_change(index as u32);
                    }
                    continue;
                }
                self.change(index as u32);
            }
        }
        delta.same_scopes = self.quiet
            || (rows.len() == self.held.snapshot.len()
                && rows.iter().enumerate().all(|(index, row)| {
                    self.held
                        .snapshot
                        .get(index)
                        .is_some_and(|(scope, _, _, _)| row.scope == scope)
                }));
        if let Some(since) = self.since
            && !self.unlisted
            && allocation::advisory(|| {
                allocation::reserve(&mut delta.changed, self.changed.len())?;
                allocation::reserve(&mut delta.seed_only, self.seed_only.len())
            })
            .is_ok()
        {
            delta.changed.extend_from_slice(&self.changed);
            delta.seed_only.extend_from_slice(&self.seed_only);
            delta.since = Some(since);
        }
    }

    fn restart(&mut self) {
        self.plans.clear();
        let target_plans = self.held.meta.len();
        if self.plans.capacity() < target_plans {
            let _ = allocation::advisory(|| allocation::reserve(&mut self.plans, target_plans));
        }
        self.visits.clear();
        self.visiting = None;
        self.pending_updates.clear();
        self.clear_changed();
        self.quiet = false;
        self.shallow_carry = false;
        self.renewed = false;
        self.broken = false;
        self.counts = Counts::default();
    }

    fn measure(&mut self) {
        self.bytes = self.held.measure()
            + self.witness.measure()
            + (self.marked.capacity() + self.structural_marked.capacity()) * size_of::<usize>()
            + self.plans.capacity() * size_of::<Plan>()
            + self.visits.capacity() * size_of::<(u32, bool)>()
            + (self.changed.capacity() + self.seed_only.capacity()) * size_of::<u32>()
            + self.scratch_entries.capacity() * size_of::<Row>()
            + self.scratch_names.capacity()
            + self.pending_updates.capacity() * size_of::<(usize, SharedBox<HeldScope>)>();
    }
}

fn same_entries(left: &[Row], left_names: &[u8], right: &[Row], right_names: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    if left_names.len() == right_names.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.value_raw == right.value_raw
                && left.name_len == right.name_len
                && left.name_start == right.name_start
        })
    {
        return left_names == right_names;
    }
    left.iter().zip(right).all(|(left, right)| {
        left.value_raw == right.value_raw
            && left.name_len == right.name_len
            && left_names.get(left.start()..left.start() + left.len())
                == right_names.get(right.start()..right.start() + right.len())
    })
}

#[cfg(any(test, feature = "test-support"))]
fn grow<T: Default>(values: &mut Vec<T>, len: usize) -> Option<()> {
    Buffer::Growing(values)
        .ensure(len)
        .ok()
        .filter(|&room| room)
        .map(|_| ())
}

pub struct VariableReuse<'a> {
    store: &'a mut VariableStore,
    changes: &'a dyn Changes,
    dispatch: Option<VariableDispatch<'a>>,
    shards: Vec<VariableShard>,
    deferred: usize,
}

impl<'a> VariableReuse<'a> {
    pub fn begin(store: &'a mut VariableStore, changes: &'a dyn Changes) -> Self {
        store.begin(changes);
        Self { store, changes, dispatch: None, shards: Vec::new(), deferred: 0 }
    }

    pub(super) fn split(&mut self, lanes: usize, dispatch: VariableDispatch<'a>) {
        let store = &self.store;
        let rows: usize = store.marked.iter()
            .filter_map(|&container| store.held.find(container))
            .filter_map(|index| store.held.snapshot.get(index))
            .map(|(_, _, entries, _)| entries.len())
            .sum();
        let count = lanes.min(store.marked.len()).min(rows.div_ceil(2_048));
        if count > 1 {
            self.prepare_shards(count, dispatch);
        }
    }

    pub(super) fn prepare_shards(&mut self, count: usize, dispatch: VariableDispatch<'a>) {
        let Some(previous) = self.store.held.snapshot.shallow_clone() else { return };
        let Ok(snapshot) = allocation::advisory(|| allocation::shared(previous)) else { return };
        let Ok(mut shards) = allocation::advisory(|| allocation::vec(count)) else { return };
        shards.resize_with(count, || VariableShard {
            snapshot: SharedBox::clone(&snapshot),
            reads: Vec::new(),
            rows: 0,
        });
        self.shards = shards;
        self.dispatch = Some(dispatch);
    }

    pub(super) fn finish_reads(&mut self, complete: bool) -> Option<()> {
        if !complete || self.store.broken {
            return None;
        }
        if self.deferred == 0 {
            return Some(());
        }
        let dispatch = self.dispatch?;
        let mut missing = self.deferred;
        for shard in dispatch(std::mem::take(&mut self.shards))? {
            for read in shard.reads {
                let captured = read.captured?;
                let plan = self.store.plans.get_mut(read.token)?;
                if plan.read.is_some() || plan.carried {
                    return None;
                }
                self.store.counts.read += 1;
                self.store.counts.read_rows += captured.scope.entries.len() as u64;
                plan.read = Some(captured);
                missing = missing.checked_sub(1)?;
            }
        }
        self.deferred = 0;
        (missing == 0).then_some(())
    }

    pub(crate) fn enable_shallow(&mut self) -> bool {
        if self.store.held.snapshot.can_shallow_carry() {
            self.store.shallow_carry = true;
            true
        } else {
            false
        }
    }

    pub(crate) fn quiet_hour_snapshot(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Option<(ScopeWalk, VariableSnapshot)> {
        let store = &mut *self.store;
        store.hour.scope = (base, state);
        store.hour.witness = store.witness.read(memory, base, state);
        let key = store.hour.key();
        let matched = key.is_some()
            && store.held.quiet == key
            && store.hour.marks
            && store.witness.same(&store.held.witness);
        if !matched || !store.plan_visits() {
            return None;
        }
        let result = self.publish_snapshot(memory, base);
        if result.is_none() {
            self.shards.clear();
            self.deferred = 0;
            self.store.restart();
        }
        result
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn quiet_hour(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        rows: &mut Vec<ScopeRow>,
        entries: &mut Vec<Row>,
        names: &mut Vec<u8>,
    ) -> Option<ScopeWalk> {
        let (_, snapshot) = self.quiet_hour_snapshot(memory, base, state)?;
        let walk = snapshot.materialize(rows, entries, names);
        if walk.is_none() {
            self.store.restart();
        }
        walk
    }

    fn publish_snapshot(
        &mut self,
        memory: &impl Memory,
        base: usize,
    ) -> Option<(ScopeWalk, VariableSnapshot)> {
        let mut scratch_entries = std::mem::take(&mut self.store.scratch_entries);
        let mut scratch_names = std::mem::take(&mut self.store.scratch_names);
        let mut pending_updates = std::mem::take(&mut self.store.pending_updates);
        pending_updates.clear();

        let visited_ok = (|| -> Option<()> {
            let total = self.store.visits.len();
            let mut containers = [0_usize; cvariables::HEAD_BATCH];
            let mut heads = [cvariables::Head::default(); cvariables::HEAD_BATCH];
            let mut start = 0_usize;
            while start < total {
                let batch = (total - start).min(cvariables::HEAD_BATCH);
                for j in 0..batch {
                    let (index, _) = self.store.visits[start + j];
                    containers[j] = self.store.held.meta[index as usize].container;
                }
                cvariables::read_heads(memory, &containers[..batch], &mut heads[..batch]);
                for j in 0..batch {
                    let visit = start + j;
                    let (index, marked) = self.store.visits[visit];
                    let at = index as usize;
                    let (scope, _, _, _) = self.store.held.snapshot.get(at)?;
                    let container = containers[j];
                    self.store.visiting = Some((index, marked));
                    if self.shards.is_empty()
                        && marked
                        && self.store.can_walk_values_only(container, at, &heads[j])
                        && let Some(store_ref) = heads[j].store(base, scope, container)
                        && let Some((_, old_seed, old_entries, _, _)) =
                            self.store.held.snapshot.get_with_id(at)
                        && !old_entries.is_empty()
                    {
                        let old_len = old_entries.len();
                        let (token, carry_dims) = self.plan(&store_ref);
                        if self.store.plans.len() != visit + 1 {
                            self.store.visiting = None;
                            return None;
                        }
                        if let Some((carried_rows, _)) = carry_dims {
                            self.store.visiting = None;
                            self.store.plans[token].carried = true;
                            self.store.counts.reused += 1;
                            self.store.counts.reused_rows += carried_rows as u64;
                            let seed = heads[j].seed();
                            if old_seed != seed {
                                let (_, _, old_entries, _) = self.store.held.snapshot.get(at)?;
                                let (shared_names, shared_bytes, names_id) =
                                    self.store.held.snapshot.shared_names(at)?;
                                let next = HeldScope::from_shared_names(
                                    scope,
                                    seed,
                                    old_entries,
                                    shared_names,
                                    shared_bytes,
                                    names_id,
                                )?;
                                allocation::advisory(|| {
                                    allocation::reserve(&mut pending_updates, 1)
                                })
                                .ok()?;
                                pending_updates.push((at, next));
                                self.store.renewed = true;
                                self.store.seed_change(index);
                            }
                            continue;
                        }
                        let walked_changed = if allocation::advisory(|| {
                            allocation::resize_default(&mut scratch_entries, old_len)
                        })
                        .is_ok()
                        {
                            self.store
                                .held
                                .snapshot
                                .get(at)
                                .and_then(|(_, _, old_entries, _)| {
                                    cvariables::walk_values_only(
                                        memory,
                                        base,
                                        heads[j],
                                        old_entries,
                                        &mut scratch_entries[..old_len],
                                    )
                                    .ok()
                                })
                        } else {
                            None
                        };
                        let values_ok = if let Some(changed) = walked_changed {
                            self.store.counts.read += 1;
                            self.store.counts.read_rows += old_len as u64;
                            let seed = heads[j].seed();
                            let same = old_seed == seed && !changed;
                            if same {
                                true
                            } else if let Some((shared_names, shared_bytes, names_id)) =
                                self.store.held.snapshot.shared_names(at)
                                && let Some(next) = HeldScope::from_shared_names(
                                    scope,
                                    seed,
                                    &scratch_entries[..old_len],
                                    shared_names,
                                    shared_bytes,
                                    names_id,
                                )
                                && allocation::advisory(|| {
                                    allocation::reserve(&mut pending_updates, 1)
                                })
                                .is_ok()
                            {
                                pending_updates.push((at, next));
                                self.store.renewed = true;
                                if !changed {
                                    self.store.seed_change(index);
                                } else {
                                    self.store.change(index);
                                }
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        self.store.visiting = None;
                        if values_ok {
                            continue;
                        }
                        let walk = cvariables::walk_head_buffer(
                            memory,
                            base,
                            heads[j],
                            Buffer::Growing(&mut scratch_entries),
                            Buffer::Growing(&mut scratch_names),
                        );
                        let Outcome::Rows { len: count } = walk.outcome else {
                            return None;
                        };
                        self.read(
                            token,
                            walk.outcome,
                            &scratch_entries[..count],
                            &scratch_names[..walk.bytes_len],
                        );
                        let seed = heads[j].seed();
                        let (_, old_seed, old_entries, old_names) =
                            self.store.held.snapshot.get(at)?;
                        let entries_same = scratch_entries
                            .get(..count)
                            .zip(scratch_names.get(..walk.bytes_len))
                            .is_some_and(|(entries, names)| {
                                same_entries(entries, names, old_entries, old_names)
                            });
                        if old_seed != seed || !entries_same {
                            let new_entries = scratch_entries.get(..count)?;
                            let new_names = scratch_names.get(..walk.bytes_len)?;
                            let names_same = new_entries.len() == old_entries.len()
                                && new_entries.iter().zip(old_entries).all(|(left, right)| {
                                    left.name_len == right.name_len
                                        && new_names
                                            .get(left.start()..left.start() + left.len())
                                            == old_names.get(
                                                right.start()
                                                    ..right.start() + right.len(),
                                            )
                                });
                            let next = if names_same {
                                let (shared_names, shared_bytes, names_id) =
                                    self.store.held.snapshot.shared_names(at)?;
                                let mut remapped = allocation::advisory(|| {
                                    allocation::vec(new_entries.len()).ok()
                                })?;
                                for (new_row, old_row) in new_entries.iter().zip(old_entries) {
                                    remapped.push(Row {
                                        name_start: old_row.name_start,
                                        ..*new_row
                                    });
                                }
                                allocation::advisory(|| {
                                    allocation::shared(HeldScope {
                                        scope,
                                        seed,
                                        entries: remapped,
                                        names: shared_names,
                                        bytes_len: shared_bytes,
                                        names_id,
                                    })
                                    .ok()
                                })?
                            } else {
                                HeldScope::from_normalized(scope, seed, new_entries, new_names)?
                            };
                            allocation::advisory(|| allocation::reserve(&mut pending_updates, 1))
                                .ok()?;
                            pending_updates.push((at, next));
                            self.store.renewed = true;
                            if entries_same {
                                self.store.seed_change(index);
                            } else {
                                self.store.change(index);
                            }
                        }
                        continue;
                    }
                    let read = cvariables::read_store_carried_with_head(
                        memory,
                        base,
                        scope,
                        container,
                        heads[j],
                        Buffer::Growing(&mut scratch_entries),
                        Buffer::Growing(&mut scratch_names),
                        &mut *self,
                    );
                    self.store.visiting = None;
                    let (walk, seed) = read.ok()?;
                    let Outcome::Rows { len: count } = walk.outcome else {
                        return None;
                    };
                    if self.store.plans.len() != visit + 1 {
                        return None;
                    }
                    if !self.shards.is_empty() && !self.store.plans[visit].carried {
                        continue;
                    }
                    let (_, old_seed, old_entries, old_names) = self.store.held.snapshot.get(at)?;
                    let entries_same = self.store.plans[visit].carried
                        || scratch_entries
                            .get(..count)
                            .zip(scratch_names.get(..walk.bytes_len))
                            .is_some_and(|(entries, names)| {
                                same_entries(entries, names, old_entries, old_names)
                            });
                    let same = old_seed == seed && entries_same;
                    if !same {
                        let next = if self.store.plans[visit].carried {
                            let (shared_names, shared_bytes, names_id) =
                                self.store.held.snapshot.shared_names(at)?;
                            HeldScope::from_shared_names(
                                scope,
                                seed,
                                old_entries,
                                shared_names,
                                shared_bytes,
                                names_id,
                            )?
                        } else {
                            HeldScope::from_normalized(
                                scope,
                                seed,
                                scratch_entries.get(..count)?,
                                scratch_names.get(..walk.bytes_len)?,
                            )?
                        };
                        allocation::advisory(|| allocation::reserve(&mut pending_updates, 1))
                            .ok()?;
                        pending_updates.push((at, next));
                        self.store.renewed = true;
                        if entries_same {
                            self.store.seed_change(index);
                        } else {
                            self.store.change(index);
                        }
                    }
                }
                start += batch;
            }
            if self.deferred != 0 {
                self.finish_reads(true)?;
                for visit in 0..self.store.visits.len() {
                    let Some(read) = self.store.plans[visit].read.take() else { continue };
                    let next = read.scope;
                    let index = self.store.visits[visit].0;
                    let (_, old_seed, _, _) = self.store.held.snapshot.get(index as usize)?;
                    if !read.same_entries {
                        self.store.change(index);
                    } else if next.seed != old_seed {
                        self.store.seed_change(index);
                    } else {
                        continue;
                    }
                    allocation::advisory(|| allocation::reserve(&mut pending_updates, 1)).ok()?;
                    pending_updates.push((index as usize, next));
                    self.store.renewed = true;
                }
            }
            Some(())
        })();

        self.store.scratch_entries = scratch_entries;
        self.store.scratch_names = scratch_names;

        if visited_ok.is_none() || self.store.broken {
            pending_updates.clear();
            self.store.pending_updates = pending_updates;
            return None;
        }

        let store = &mut *self.store;
        let mut applied = true;
        for (at, next) in pending_updates.drain(..) {
            if store.held.snapshot.replace(at, next).is_none() {
                applied = false;
                break;
            }
        }
        store.pending_updates = pending_updates;
        if !applied {
            store.held.clear();
            return None;
        }
        if store.held.snapshot.should_compact() {
            store.held.snapshot.compact();
        }
        let Some(snapshot) = store.held.snapshot.shallow_clone() else {
            store.held.clear();
            return None;
        };
        store.quiet = true;
        store.counts.quiet = true;
        store.counts.visited = store.visits.len() as u64;
        store.counts.reused = snapshot.len() as u64 - store.counts.read;
        store.counts.reused_rows = snapshot.entries_len() as u64 - store.counts.read_rows;
        let walk = ScopeWalk {
            outcome: Outcome::Rows {
                len: snapshot.len(),
            },
            entries_len: snapshot.entries_len(),
            required_entries: snapshot.entries_len(),
            bytes_len: snapshot.bytes_len(),
            required_bytes: snapshot.bytes_len(),
        };
        Some((walk, snapshot))
    }

    pub(crate) fn finish_quiet(self, delta: &mut VariableDelta) {
        let store = self.store;
        delta.clear();
        store.delta(&[], delta);
        let held = !store.broken && store.plans.len() == store.visits.len();
        if held {
            for (plan, &(index, _)) in store.plans.iter().zip(&store.visits) {
                store.held.meta[index as usize] = plan.meta;
            }
            store.held.fresh.clear();
            store.held.generation = Some(collector_projection::projection::generation());
            delta.generation = store.held.generation;
        } else {
            store.held.clear();
        }
        let scopes = store.held.snapshot.len();
        store.plans.clear();
        store.visits.clear();
        store.counts.quiet = store.quiet;
        store.measure();
        crate::variable_changes::record(&store.counts, held.then_some(scopes));
    }

    pub(crate) fn finish_shallow(
        self,
        complete: bool,
        rows: &[ScopeRow],
        entries: &[Row],
        names: &[u8],
        delta: &mut VariableDelta,
    ) -> Option<(ScopeWalk, VariableSnapshot)> {
        let store = self.store;
        delta.clear();
        if complete {
            store.delta(rows, delta);
        }
        let holds = complete && self.deferred == 0 && !store.broken && store.plans.len() == rows.len();
        let published = if holds {
            store.held.publish_shallow(rows, &store.plans, entries, names)
        } else {
            None
        };
        let result = if let Some(snapshot) = published
            && store.held.certify(&store.plans)
        {
            store.held.generation = Some(collector_projection::projection::generation());
            delta.generation = store.held.generation;
            store.held.taken = store.hour.taken;
            let global = store.plans.first().map(|plan| plan.meta.container);
            let key = store
                .hour
                .key()
                .filter(|_| store.witness.agrees(rows, global));
            store.held.quiet = key;
            if key.is_some() {
                std::mem::swap(&mut store.held.witness, &mut store.witness);
            }
            let walk = ScopeWalk {
                outcome: Outcome::Rows {
                    len: snapshot.len(),
                },
                entries_len: snapshot.entries_len(),
                required_entries: snapshot.entries_len(),
                bytes_len: snapshot.bytes_len(),
                required_bytes: snapshot.bytes_len(),
            };
            Some((walk, snapshot))
        } else {
            store.held.clear();
            None
        };
        store.plans.clear();
        store.visits.clear();
        store.shallow_carry = false;
        store.counts.quiet = store.quiet;
        store.measure();
        crate::variable_changes::record(
            &store.counts,
            result.as_ref().map(|(_, snap)| snap.len()),
        );
        result
    }

    pub fn finish(
        self,
        complete: bool,
        rows: &[ScopeRow],
        entries: &[Row],
        names: &[u8],
        delta: &mut VariableDelta,
    ) -> Option<VariableSnapshot> {
        let store = self.store;
        delta.clear();
        if complete {
            store.delta(rows, delta);
        }
        let holds = complete && !store.broken;
        if store.quiet {
            let held = holds
                && store.plans.len() == store.visits.len()
                && rows.len() == store.held.snapshot.len();
            if held {
                for (plan, &(index, _)) in store.plans.iter().zip(&store.visits) {
                    store.held.meta[index as usize] = plan.meta;
                }
                store.held.fresh.clear();
                store.held.generation = Some(collector_projection::projection::generation());
                delta.generation = store.held.generation;
            } else {
                store.held.clear();
            }
        } else {
            let held = holds
                && store.plans.len() == rows.len()
                && store.held.publish_from(rows, entries, names)
                && store.held.certify(&store.plans);
            if held {
                store.held.generation = Some(collector_projection::projection::generation());
                delta.generation = store.held.generation;
                store.held.taken = store.hour.taken;
                let global = store.plans.first().map(|plan| plan.meta.container);
                let key = store
                    .hour
                    .key()
                    .filter(|_| store.witness.agrees(rows, global));
                store.held.quiet = key;
                if key.is_some() {
                    std::mem::swap(&mut store.held.witness, &mut store.witness);
                }
            } else {
                store.held.clear();
            }
        }
        let snapshot = (complete && delta.generation.is_some())
            .then(|| store.held.snapshot.shallow_clone())
            .flatten();
        store.plans.clear();
        store.visits.clear();
        store.counts.quiet = store.quiet;
        store.measure();
        crate::variable_changes::record(&store.counts, complete.then_some(rows.len()));
        snapshot
    }
}

impl VariableCarry for VariableReuse<'_> {
    fn plan(&mut self, store: &Store) -> (usize, Option<(usize, usize)>) {
        let changes = self.changes;
        let state = &mut *self.store;
        let (candidate, unmarked) = match state.visiting {
            Some((index, marked)) => (Some(index as usize), !marked),
            None => (
                state.held.find(store.container),
                state.unmarked(store.container),
            ),
        };
        let fast_cert = if unmarked
            && let Some(index) = candidate
        {
            let meta = &state.held.meta[index];
            if meta.container == store.container && !meta.fresh {
                meta.certificate
            } else {
                None
            }
        } else {
            None
        };
        let (certificate, fresh) = match fast_cert {
            Some(cert) => (Some(cert), false),
            None => match changes.register(store.container) {
                Some((cert, fresh)) => (Some(cert), fresh),
                None => (None, false),
            },
        };
        let held = &state.held;
        let current = candidate.filter(|&index| {
            let meta = &held.meta[index];
            let Some((row_scope, row_seed, _, _)) = held.snapshot.get(index) else {
                return false;
            };
            certificate.is_some()
                && meta.certificate == certificate
                && meta.container == store.container
                && meta.header == store.header
                && row_scope == store.scope
                && (!unmarked || meta.fresh || row_seed == store.seed)
        });
        let carry = current.and_then(|index| {
            if state.shallow_carry && state.visiting.is_none() {
                Some((0, 0))
            } else {
                let (_, _, row_entries, _) = held.snapshot.get(index)?;
                let scope_bytes = held.snapshot.scope_bytes_len(index)?;
                Some((row_entries.len(), scope_bytes))
            }
        });
        let plans = &mut state.plans;
        let token = plans.len();
        if plans.len() == plans.capacity()
            && allocation::advisory(|| allocation::reserve(plans, 1)).is_err()
        {
            state.broken = true;
            return (usize::MAX, None);
        }
        plans.push(Plan {
            held: current.map(|index| index as u32),
            carried: false,
            read: None,
            meta: Meta {
                container: store.container,
                certificate,
                fresh,
                header: store.header,
            },
        });
        (token, carry)
    }

    fn defer(&mut self, token: usize, scope: Scope, seed: Option<u32>, head: cvariables::Head) -> bool {
        if self.store.broken || !(self.store.shallow_carry || self.store.visiting.is_some()) {
            return false;
        }
        let Some(shard) = self.shards.iter_mut().min_by_key(|shard| shard.rows) else { return false };
        if allocation::advisory(|| allocation::reserve(&mut shard.reads, 1)).is_err() {
            self.store.broken = true;
            return false;
        }
        let container = self.store.plans[token].meta.container;
        let previous = self.store.visiting.map(|(at, _)| at as usize)
            .or_else(|| self.store.held.find(container));
        let value_only = previous
            .is_some_and(|at| self.store.can_walk_values_only(container, at, &head));
        shard.rows += previous.and_then(|at| shard.snapshot.get(at))
            .map_or(1, |(_, _, entries, _)| entries.len().max(1));
        shard.reads.push(ScopeRead { token, head, scope, seed, previous, value_only, captured: None });
        self.deferred += 1;
        true
    }

    fn carry(&mut self, token: usize, entries: &mut [Row], names: &mut [u8]) {
        let state = &mut *self.store;
        let Some(plan) = state.plans.get_mut(token) else {
            return;
        };
        let Some(index) = plan.held else {
            return;
        };
        let Some((_, _, held_entries, held_names)) = state.held.snapshot.get(index as usize) else {
            return;
        };
        plan.carried = true;
        if !(state.shallow_carry && state.visiting.is_none()) {
            let mut cursor = 0usize;
            for (dst, src) in entries.iter_mut().zip(held_entries) {
                let slice = &held_names[src.start()..src.start() + src.len()];
                names[cursor..cursor + slice.len()].copy_from_slice(slice);
                *dst = Row {
                    name_start: cursor as u32,
                    ..*src
                };
                cursor += slice.len();
            }
        }
        state.counts.reused += 1;
        state.counts.reused_rows += held_entries.len() as u64;
    }

    fn read(&mut self, token: usize, _: Outcome, entries: &[Row], _: &[u8]) {
        let state = &mut *self.store;
        state.counts.read += 1;
        state.counts.read_rows += entries.len() as u64;
        if token >= state.plans.len() {
            state.broken = true;
        }
    }
}
