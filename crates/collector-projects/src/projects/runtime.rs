use super::*;
use collector_observers::project_variable_changes;
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut state = self.0;
        for &byte in bytes {
            state = (state ^ u64::from(byte)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = state;
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.0 = (self.0 ^ u64::from(value)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<KeyHasher>>;

#[derive(Default)]
struct PendingRaw {
    entries: Vec<engine_scripts::cvariables::Row>,
    names: Vec<u8>,
    entries_len: usize,
    seed: Option<u32>,
}

impl PendingRaw {
    fn allocated_bytes(&self) -> usize {
        size_of::<Self>()
            + self.entries.capacity() * size_of::<engine_scripts::cvariables::Row>()
            + self.names.capacity()
    }
}

const EMPTY_RUNTIME_SERIAL: u64 = u64::MAX;

fn next_runtime_serial() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Default)]
struct Held {
    pointer: usize,
    stamp_val: (u64, u64),
    pending_stamp_val: (u64, u64),
    quiet_token_val: (u64, u64),
    runtime_serial: u64,
    pending_raw: Option<Box<PendingRaw>>,
    recorded_variables: Option<std::sync::Arc<rows::ProjectVariableStore>>,
    recorded_bytes: u32,
    pending_val: u32,
    pending_ordinal_val: u32,
    iterations: i32,
    variables_known: bool,
    freeze_pending: bool,
    queued: bool,
    pending_known: bool,
    has_stamp: bool,
    has_pending_stamp: bool,
    has_quiet_token: bool,
    has_pending: bool,
    has_pending_ordinal: bool,
}

impl Held {
    #[inline]
    fn stamp(&self) -> Option<(u64, u64)> {
        self.has_stamp.then_some(self.stamp_val)
    }

    #[inline]
    fn set_stamp(&mut self, value: Option<(u64, u64)>) {
        self.has_stamp = value.is_some();
        self.stamp_val = value.unwrap_or_default();
    }

    #[inline]
    fn pending_stamp(&self) -> Option<(u64, u64)> {
        self.has_pending_stamp.then_some(self.pending_stamp_val)
    }

    #[inline]
    fn set_pending_stamp(&mut self, value: Option<(u64, u64)>) {
        self.has_pending_stamp = value.is_some();
        self.pending_stamp_val = value.unwrap_or_default();
    }

    #[inline]
    fn quiet_token(&self) -> Option<(u64, u64)> {
        self.has_quiet_token.then_some(self.quiet_token_val)
    }

    #[inline]
    fn set_quiet_token(&mut self, value: Option<(u64, u64)>) {
        self.has_quiet_token = value.is_some();
        self.quiet_token_val = value.unwrap_or_default();
    }

    #[inline]
    fn pending(&self) -> Option<u32> {
        self.has_pending.then_some(self.pending_val)
    }

    #[inline]
    fn set_pending(&mut self, value: Option<u32>) {
        self.has_pending = value.is_some();
        self.pending_val = value.unwrap_or_default();
    }

    #[inline]
    fn pending_ordinal(&self) -> Option<u32> {
        self.has_pending_ordinal.then_some(self.pending_ordinal_val)
    }

    #[inline]
    fn set_pending_ordinal(&mut self, value: Option<u32>) {
        self.has_pending_ordinal = value.is_some();
        self.pending_ordinal_val = value.unwrap_or_default();
    }
}

fn hash_raw_project_variables(
    seed: u32,
    entries: &[engine_scripts::cvariables::Row],
    names: &[u8],
) -> Option<u64> {
    let mut hasher = KeyHasher(0xcbf2_9ce4_8422_2325);
    hasher.write_u32(seed);
    hasher.write_u32(entries.len() as u32);
    for entry in entries {
        let end = entry.start().checked_add(entry.len())?;
        let name = names.get(entry.start()..end)?;
        hasher.write_u32(name.len() as u32);
        hasher.write(name);
        hasher.write(&entry.value_raw.to_le_bytes());
    }
    Some(hasher.finish())
}

fn matches_raw_project_variables(
    store: &rows::ProjectVariableStore,
    seed: u32,
    entries: &[engine_scripts::cvariables::Row],
    names: &[u8],
) -> bool {
    store.seed == seed
        && store.entries.len() == entries.len()
        && store.entries.iter().zip(entries).all(|(a, b)| {
            a.value_raw == b.value_raw
                && b.start()
                    .checked_add(b.len())
                    .and_then(|end| names.get(b.start()..end))
                    == Some(a.name.as_slice())
        })
}

impl Held {
    fn freeze(
        &mut self,
        empty_stores: &mut FastMap<u32, std::sync::Arc<rows::ProjectVariableStore>>,
        shared_stores: &mut FastMap<u64, std::sync::Weak<rows::ProjectVariableStore>>,
    ) {
        if !std::mem::take(&mut self.freeze_pending) {
            return;
        }
        self.runtime_serial = next_runtime_serial();
        let Some(raw) = self.pending_raw.take() else {
            self.variables_known = false;
            return;
        };
        let seed = raw.seed.unwrap();
        if raw.entries_len == 0 {
            if let Some(shared) = empty_stores.get(&seed) {
                self.recorded_bytes = 0;
                self.recorded_variables = Some(std::sync::Arc::clone(shared));
                return;
            }
            match freeze_project_variables(&[], &[], seed) {
                Ok(value) => {
                    if empty_stores.len() < 4096
                        && engine_allocation::advisory(|| {
                            engine_allocation::reserve_map(empty_stores, 1)
                        })
                        .is_ok()
                    {
                        empty_stores.insert(seed, std::sync::Arc::clone(&value));
                        self.recorded_bytes = 0;
                    } else {
                        self.recorded_bytes = u32::try_from(
                            size_of::<rows::ProjectVariableStore>() + 2 * size_of::<usize>(),
                        )
                        .unwrap_or(u32::MAX);
                    }
                    self.recorded_variables = Some(value);
                }
                Err(_) => self.variables_known = false,
            }
            return;
        }
        let raw_entries = &raw.entries[..raw.entries_len];
        let hash = hash_raw_project_variables(seed, raw_entries, &raw.names);
        if let Some(hash) = hash
            && let Some(existing) = shared_stores
                .get(&hash)
                .and_then(std::sync::Weak::upgrade)
                .filter(|store| matches_raw_project_variables(store, seed, raw_entries, &raw.names))
        {
            self.recorded_bytes = 0;
            self.recorded_variables = Some(existing);
            return;
        }
        let value = freeze_project_variables(raw_entries, &raw.names, seed);
        match value {
            Ok(value) => {
                if let Some(hash) = hash {
                    if shared_stores.len() >= 16_384 {
                        shared_stores.retain(|_, weak| weak.strong_count() > 0);
                    }
                    if shared_stores.len() < 16_384
                        && engine_allocation::advisory(|| {
                            engine_allocation::reserve_map(shared_stores, 1)
                        })
                        .is_ok()
                    {
                        shared_stores.insert(hash, std::sync::Arc::downgrade(&value));
                    }
                }
                let bytes = size_of::<rows::ProjectVariableStore>()
                    + 2 * size_of::<usize>()
                    + value.entries.capacity() * size_of::<rows::ProjectVariable>()
                    + value
                        .entries
                        .iter()
                        .map(|entry| entry.name.capacity())
                        .sum::<usize>();
                self.recorded_bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
                self.recorded_variables = Some(value);
            }
            Err(_) => self.variables_known = false,
        }
    }

    fn allocated_bytes(&self) -> usize {
        self.pending_raw
            .as_ref()
            .map_or(0, |raw| raw.allocated_bytes())
            + self.recorded_bytes as usize
    }
}

#[derive(Clone, Default)]
pub(super) struct Snapshot {
    pub(super) runtime_serial: u64,
    pub(super) pending_known: bool,
    pub(super) pending_reward: Option<u32>,
    pub(super) pending_ordinal: Option<u32>,
    pub(super) variables: Option<std::sync::Arc<rows::ProjectVariableStore>>,
}

impl Snapshot {
    pub(super) fn value(&self) -> rows::Recorded<rows::ProjectRuntime> {
        rows::Recorded::Value(rows::ProjectRuntime {
            pending_known: self.pending_known,
            pending_reward: self.pending_reward,
            pending_ordinal: self.pending_ordinal,
            variables: self.variables.as_ref().map(std::sync::Arc::clone),
        })
    }
}

#[derive(Default)]
struct EntryList(Vec<(u32, Held)>);

impl EntryList {
    #[inline]
    fn get(&self, id: &u32) -> Option<&Held> {
        self.0
            .binary_search_by_key(id, |entry| entry.0)
            .ok()
            .map(|idx| &self.0[idx].1)
    }

    #[inline]
    fn get_mut(&mut self, id: &u32) -> Option<&mut Held> {
        self.0
            .binary_search_by_key(id, |entry| entry.0)
            .ok()
            .map(|idx| &mut self.0[idx].1)
    }

    #[inline]
    fn contains_key(&self, id: &u32) -> bool {
        self.0.binary_search_by_key(id, |entry| entry.0).is_ok()
    }

    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[inline]
    fn capacity(&self) -> usize {
        self.0.capacity()
    }

    fn reserve_exact_additional(&mut self, additional: usize) -> std::io::Result<()> {
        if self.0.capacity() - self.0.len() < additional {
            engine_allocation::reserve_exact(&mut self.0, additional)?;
        }
        Ok(())
    }

    fn insert(&mut self, id: u32, held: Held) -> Option<Held> {
        match self.0.binary_search_by_key(&id, |entry| entry.0) {
            Ok(idx) => Some(std::mem::replace(&mut self.0[idx].1, held)),
            Err(idx) => {
                self.0.insert(idx, (id, held));
                None
            }
        }
    }

    fn entry_or_default(&mut self, id: u32) -> Result<(&mut Held, bool), std::io::Error> {
        match self.0.binary_search_by_key(&id, |entry| entry.0) {
            Ok(idx) => Ok((&mut self.0[idx].1, false)),
            Err(idx) => {
                if self.0.len() == self.0.capacity() {
                    engine_allocation::reserve(&mut self.0, 1)?;
                }
                self.0.insert(idx, (id, Held::default()));
                Ok((&mut self.0[idx].1, true))
            }
        }
    }

    fn retain(&mut self, mut f: impl FnMut(&u32, &mut Held) -> bool) {
        self.0.retain_mut(|(id, held)| f(id, held));
    }

    #[cfg(test)]
    fn values(&self) -> impl Iterator<Item = &Held> {
        self.0.iter().map(|(_, held)| held)
    }
}

impl IntoIterator for EntryList {
    type Item = (u32, Held);
    type IntoIter = std::vec::IntoIter<(u32, Held)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

#[derive(Default)]
struct OwnerBucket {
    entries: EntryList,
    heap_bytes: usize,
}

#[derive(Default)]
pub(super) struct Runtime {
    by_owner: FastMap<u32, OwnerBucket>,
    held_len: usize,
    heap_bytes: usize,
    pending: Vec<(u32, u32)>,
    empty_stores: FastMap<u32, std::sync::Arc<rows::ProjectVariableStore>>,
    shared_stores: FastMap<u64, std::sync::Weak<rows::ProjectVariableStore>>,
}

impl Runtime {
    #[inline]
    fn get(&self, owner: u32, id: u32) -> Option<&Held> {
        self.by_owner
            .get(&owner)
            .and_then(|bucket| bucket.entries.get(&id))
    }

    #[inline]
    fn contains_key(&self, owner: u32, id: u32) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|bucket| bucket.entries.contains_key(&id))
    }

    pub(super) fn clear(&mut self) {
        self.by_owner.clear();
        self.held_len = 0;
        self.pending.clear();
        self.empty_stores.clear();
        self.shared_stores.clear();
        self.heap_bytes = 0;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.held_len == 0 && self.pending.is_empty()
    }

    pub(super) fn pending_is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub(super) fn owner_count(&self) -> usize {
        self.by_owner.len()
    }

    pub(super) fn quiet_misses_at_least<'a>(
        &self,
        slices: impl Iterator<
            Item = (
                &'a [nproject_cproject::Row],
                &'a [Option<(Option<(u64, u64)>, Option<(u64, u64)>)>],
            ),
        >,
        quiet: Option<(u64, u64)>,
        limit: usize,
    ) -> bool {
        let mut misses = 0usize;
        for (rows, stamps) in slices {
            let mut offset = 0usize;
            for chunk in rows.chunk_by(|a, b| a.owner == b.owner) {
                let Some(bucket) = self.by_owner.get(&chunk[0].owner) else {
                    misses += chunk.len();
                    if misses >= limit {
                        return true;
                    }
                    offset += chunk.len();
                    continue;
                };
                for (i, row) in chunk.iter().enumerate() {
                    let row_stamp = stamps.get(offset + i).copied().flatten();
                    let hit = bucket.entries.get(&row.local_id).is_some_and(|held| {
                        held.pointer == row.source_pointer
                            && held.pending_known
                            && held.variables_known
                            && held.iterations == row.state.iterations
                            && ((quiet.is_some() && held.quiet_token() == quiet)
                                || row_stamp.is_some_and(|(s, p)| {
                                    s.is_some()
                                        && s == held.stamp()
                                        && p.is_some()
                                        && p == held.pending_stamp()
                                }))
                    });
                    if !hit {
                        misses += 1;
                        if misses >= limit {
                            return true;
                        }
                    }
                }
                offset += chunk.len();
            }
        }
        false
    }

    pub(super) fn take_owners(
        &mut self,
        owners: &[u32],
        dst: &mut Self,
    ) -> Result<(), &'static str> {
        let present = owners
            .iter()
            .filter(|owner| self.by_owner.contains_key(owner))
            .count();
        if present == 0 {
            return Ok(());
        }
        engine_allocation::reserve_map(&mut dst.by_owner, present)
            .map_err(|_| "project runtime partition allocation failed")?;
        for &owner in owners {
            let Some(bucket) = self.by_owner.remove(&owner) else {
                continue;
            };
            self.held_len -= bucket.entries.len();
            self.heap_bytes -= bucket.heap_bytes;
            dst.held_len += bucket.entries.len();
            dst.heap_bytes += bucket.heap_bytes;
            dst.by_owner.insert(owner, bucket);
        }
        Ok(())
    }

    pub(super) fn cold_counts(&self) -> (usize, usize) {
        (self.held_len, self.pending.len())
    }
    pub(super) fn reserve_cold(
        &mut self,
        owners: usize,
        pending: usize,
    ) -> Result<(), &'static str> {
        engine_allocation::reserve_map(&mut self.by_owner, owners)
            .map_err(|_| "project runtime join allocation failed")?;
        engine_allocation::reserve(&mut self.pending, pending)
            .map_err(|_| "project runtime join allocation failed")
    }
    pub(super) fn append_cold(&mut self, other: &mut Self) -> Result<(), &'static str> {
        engine_allocation::reserve_map(&mut self.by_owner, other.by_owner.len())
            .map_err(|_| "project runtime join allocation failed")?;
        engine_allocation::reserve(&mut self.pending, other.pending.len())
            .map_err(|_| "project runtime join allocation failed")?;
        for (owner, bucket) in other.by_owner.drain() {
            if let Some(existing) = self.by_owner.get_mut(&owner) {
                existing
                    .entries
                    .reserve_exact_additional(bucket.entries.len())
                    .map_err(|_| "project runtime join allocation failed")?;
                for (id, held) in bucket.entries {
                    let bytes = held.allocated_bytes();
                    if let Some(prev) = existing.entries.insert(id, held) {
                        let prev_bytes = prev.allocated_bytes();
                        existing.heap_bytes -= prev_bytes;
                        self.heap_bytes -= prev_bytes;
                    } else {
                        self.held_len += 1;
                    }
                    existing.heap_bytes += bytes;
                    self.heap_bytes += bytes;
                }
            } else {
                self.held_len += bucket.entries.len();
                self.heap_bytes += bucket.heap_bytes;
                self.by_owner.insert(owner, bucket);
            }
        }
        other.held_len = 0;
        other.heap_bytes = 0;
        self.pending.append(&mut other.pending);
        Ok(())
    }

    pub(super) fn order_pending(&mut self) {
        self.pending.sort_unstable();
    }

    pub(super) fn read(
        &mut self,
        memory: &impl Memory,
        base: usize,
        rows: &[nproject_cproject::Row],
        force: bool,
        full_census: bool,
        selection: Option<&SliceSelection>,
    ) {
        self.read_impl(memory, base, rows, force, full_census, selection, false);
    }

    pub(super) fn acquire(
        &mut self,
        memory: &impl Memory,
        base: usize,
        rows: &[nproject_cproject::Row],
        force: bool,
        full_census: bool,
        selection: Option<&SliceSelection>,
    ) {
        self.read_impl(memory, base, rows, force, full_census, selection, true);
    }

    pub(super) fn decode(&mut self) {
        for (owner, local_id) in self.pending.drain(..) {
            let Some(bucket) = self.by_owner.get_mut(&owner) else {
                continue;
            };
            let Some(held) = bucket.entries.get_mut(&local_id) else {
                continue;
            };
            held.queued = false;
            if !held.freeze_pending {
                continue;
            }
            let before = held.allocated_bytes();
            bucket.heap_bytes -= before;
            self.heap_bytes -= before;
            held.freeze(&mut self.empty_stores, &mut self.shared_stores);
            if !held.variables_known {
                PROJECT_VARIABLE_REFUSALS.fetch_add(1, Relaxed);
            }
            let after = held.allocated_bytes();
            bucket.heap_bytes += after;
            self.heap_bytes += after;
        }
    }

    fn read_impl(
        &mut self,
        memory: &impl Memory,
        base: usize,
        rows: &[nproject_cproject::Row],
        force: bool,
        full_census: bool,
        selection: Option<&SliceSelection>,
        defer: bool,
    ) {
        let quiet_before = (!force)
            .then(project_variable_changes::global_quiet)
            .flatten();
        if !self.read_pass(memory, base, rows, force, defer, quiet_before) {
            for chunk in rows.chunk_by(|a, b| a.owner == b.owner) {
                if let Some(bucket) = self.by_owner.get_mut(&chunk[0].owner) {
                    for row in chunk {
                        if let Some(held) = bucket.entries.get_mut(&row.local_id) {
                            held.set_quiet_token(None);
                        }
                    }
                }
            }
            self.read_pass(memory, base, rows, force, defer, None);
        }
        if full_census {
            self.finish_census(rows, selection);
        }
    }

    fn read_pass(
        &mut self,
        memory: &impl Memory,
        base: usize,
        rows: &[nproject_cproject::Row],
        force: bool,
        defer: bool,
        quiet_before: Option<(u64, u64)>,
    ) -> bool {
        let mut reader: Option<project_variable_changes::StampReader> = None;
        let mut skipped_quiet = false;
        let mut stamped_quiet = false;
        for chunk in rows.chunk_by(|a, b| a.owner == b.owner) {
            let owner = chunk[0].owner;
            if !self.by_owner.contains_key(&owner) {
                if engine_allocation::reserve_map(&mut self.by_owner, 1).is_err() {
                    PROJECT_VARIABLE_REFUSALS.fetch_add(chunk.len() as u64, Relaxed);
                    PROJECT_REWARD_REFUSALS.fetch_add(chunk.len() as u64, Relaxed);
                    continue;
                }
                self.by_owner.insert(owner, OwnerBucket::default());
            }
            let bucket = self.by_owner.get_mut(&owner).unwrap();
            if bucket.entries.is_empty() && !chunk.is_empty() {
                let _ = bucket.entries.reserve_exact_additional(chunk.len());
            }
            for row in chunk {
                let key = (row.owner, row.local_id);
                let held = match bucket.entries.entry_or_default(row.local_id) {
                    Ok((held, inserted)) => {
                        if inserted {
                            self.held_len += 1;
                        }
                        held
                    }
                    Err(_) => {
                        PROJECT_VARIABLE_REFUSALS.fetch_add(1, Relaxed);
                        PROJECT_REWARD_REFUSALS.fetch_add(1, Relaxed);
                        continue;
                    }
                };
                let pointer = row.source_pointer;
                if !force
                    && pointer == held.pointer
                    && held.pending_known
                    && held.variables_known
                    && row.state.iterations == held.iterations
                {
                    if quiet_before.is_some() && held.quiet_token() == quiet_before {
                        skipped_quiet = true;
                        continue;
                    }
                    if reader.is_none() {
                        reader = project_variable_changes::stamp_reader();
                    }
                    if let Some(store) = pointer.checked_add(nproject_cproject::VARIABLES)
                        && let Some(r) = reader.as_ref()
                        && let Some((stamp, pending_stamp)) =
                            r.stamps(store, row.owner, row.local_id)
                        && stamp.is_some()
                        && stamp == held.stamp()
                        && pending_stamp.is_some()
                        && pending_stamp == held.pending_stamp()
                    {
                        if quiet_before.is_some() {
                            held.set_quiet_token(quiet_before);
                            stamped_quiet = true;
                        }
                        continue;
                    }
                }
                let before_bytes = held.allocated_bytes();
                bucket.heap_bytes -= before_bytes;
                self.heap_bytes -= before_bytes;
                let prev_state = (
                    held.pointer,
                    held.pending_known,
                    held.pending(),
                    held.pending_ordinal(),
                    held.variables_known,
                    held.freeze_pending,
                );
                (|| {
                    if pointer != held.pointer {
                        *held = Held {
                            pointer,
                            queued: held.queued,
                            ..Default::default()
                        };
                    }
                    held.set_quiet_token(None);
                    let Some(store) = pointer.checked_add(nproject_cproject::VARIABLES) else {
                        held.variables_known = false;
                        held.pending_known = false;
                        held.freeze_pending = false;
                        return;
                    };
                    if reader.is_none() {
                        reader = project_variable_changes::stamp_reader();
                    }
                    let (stamp, pending_stamp) = match reader
                        .as_ref()
                        .and_then(|reader| reader.stamps(store, row.owner, row.local_id))
                    {
                        Some(stamps) => stamps,
                        None => {
                            reader = None;
                            (
                                project_variable_changes::register(store, row.owner, row.local_id),
                                project_variable_changes::pending_stamp(store),
                            )
                        }
                    };
                    if pending_stamp.is_none() {
                        held.pending_known = false;
                        PROJECT_REWARD_REFUSALS.fetch_add(1, Relaxed);
                    } else if force
                        || !held.pending_known
                        || pending_stamp != held.pending_stamp()
                        || row.state.iterations != held.iterations
                    {
                        let pending = pointer
                            .checked_add(nproject_cproject::PENDING_REWARD)
                            .and_then(|address| engine_native_memory::read::<u64>(memory, address))
                            .and_then(|value| usize::try_from(value).ok());
                        held.pending_known = false;
                        if let Some(pending) = pending {
                            if pending == 0 {
                                held.set_pending(None);
                                held.set_pending_ordinal(None);
                                held.pending_known = true;
                            } else if let Some(header) =
                                engine_native_memory::read::<[u8; 12]>(memory, pending).filter(
                                    |header| {
                                        engine_sites::at(base, nproject_cproject::REWARD_VTABLE_RVA)
                                            .is_some_and(|expected| {
                                                u64::from_le_bytes(header[..8].try_into().unwrap())
                                                    == expected as u64
                                            })
                                    },
                                )
                            {
                                let token = nproject_cproject::REWARD_TOKEN;
                                held.set_pending(Some(u32::from_le_bytes(
                                    header[token..token + 4].try_into().unwrap(),
                                )));
                                held.set_pending_ordinal(
                                    nproject_cproject::pending_reward_ordinal(
                                        memory, base, pointer, pending,
                                    )
                                    .ok(),
                                );
                                held.pending_known = held.has_pending_ordinal;
                            }
                        }
                        let current_pending = reader
                            .as_ref()
                            .and_then(|reader| reader.stamps(store, row.owner, row.local_id))
                            .map(|(_, pending)| pending)
                            .unwrap_or_else(|| project_variable_changes::pending_stamp(store));
                        held.pending_known &= pending_stamp == current_pending;
                        held.set_pending_stamp(pending_stamp);
                        held.iterations = row.state.iterations;
                        if !held.pending_known {
                            PROJECT_REWARD_REFUSALS.fetch_add(1, Relaxed);
                        }
                    }
                    if stamp.is_none() {
                        held.variables_known = false;
                        held.freeze_pending = false;
                        PROJECT_VARIABLE_REFUSALS.fetch_add(1, Relaxed);
                        return;
                    }
                    if !force && held.variables_known && stamp == held.stamp() {
                        return;
                    }
                    held.variables_known = false;
                    held.freeze_pending = false;
                    if held.pending_raw.is_none() {
                        let Ok(raw) = engine_allocation::boxed(PendingRaw::default()) else {
                            PROJECT_VARIABLE_REFUSALS.fetch_add(1, Relaxed);
                            return;
                        };
                        held.pending_raw = Some(raw);
                    }
                    let raw = held.pending_raw.as_mut().unwrap();
                    let read = engine_scripts::cvariables::read_store_carried(
                        memory,
                        base,
                        engine_scripts::cvariables::Scope::Global,
                        store,
                        engine_native_memory::walk::Buffer::Growing(&mut raw.entries),
                        engine_native_memory::walk::Buffer::Growing(&mut raw.names),
                        &mut engine_scripts::cvariables::Fresh,
                    );
                    if let Ok((read, seed)) = read
                        && let Outcome::Rows { len } = read.outcome
                    {
                        raw.entries_len = len;
                        raw.seed = seed;
                        let after_stamp = match reader
                            .as_ref()
                            .and_then(|reader| reader.stamps(store, row.owner, row.local_id))
                        {
                            Some((stamp, _)) => stamp,
                            None => {
                                reader = None;
                                project_variable_changes::register(store, row.owner, row.local_id)
                            }
                        };
                        held.variables_known =
                            seed.is_some() && stamp.is_some() && stamp == after_stamp;
                        held.set_stamp(stamp);
                        if held.variables_known {
                            if defer && !held.queued {
                                if engine_allocation::reserve_push_batch(&mut self.pending, 1)
                                    .is_err()
                                {
                                    held.variables_known = false;
                                    held.pending_raw = None;
                                    PROJECT_VARIABLE_REFUSALS.fetch_add(1, Relaxed);
                                    return;
                                }
                                self.pending.push(key);
                                held.queued = true;
                            }
                            held.freeze_pending = true;
                            if !defer {
                                held.freeze(&mut self.empty_stores, &mut self.shared_stores);
                            }
                        }
                    }
                    if !held.variables_known {
                        held.pending_raw = None;
                        PROJECT_VARIABLE_REFUSALS.fetch_add(1, Relaxed);
                    }
                })();
                if quiet_before.is_some()
                    && held.pending_known
                    && held.variables_known
                    && held.has_stamp
                    && held.has_pending_stamp
                {
                    held.set_quiet_token(quiet_before);
                    stamped_quiet = true;
                }
                if held.runtime_serial == 0
                    || prev_state
                        != (
                            held.pointer,
                            held.pending_known,
                            held.pending(),
                            held.pending_ordinal(),
                            held.variables_known,
                            held.freeze_pending,
                        )
                {
                    held.runtime_serial = next_runtime_serial();
                }
                let after_bytes = held.allocated_bytes();
                bucket.heap_bytes += after_bytes;
                self.heap_bytes += after_bytes;
            }
        }
        drop(reader);
        if (skipped_quiet || stamped_quiet)
            && project_variable_changes::global_quiet() != quiet_before
        {
            if !skipped_quiet {
                for chunk in rows.chunk_by(|a, b| a.owner == b.owner) {
                    if let Some(bucket) = self.by_owner.get_mut(&chunk[0].owner) {
                        for row in chunk {
                            if let Some(held) = bucket.entries.get_mut(&row.local_id) {
                                held.set_quiet_token(None);
                            }
                        }
                    }
                }
                return true;
            }
            return false;
        }
        true
    }

    pub(super) fn prune_rows(&mut self, rows: &[nproject_cproject::Row]) -> bool {
        let heap_bytes = &mut self.heap_bytes;
        let held_len = &mut self.held_len;
        let mut pruned_any = false;
        self.by_owner.retain(|&owner, bucket| {
            let start = rows.partition_point(|row| row.owner < owner);
            let mut end = start;
            while end < rows.len() && rows[end].owner == owner {
                end += 1;
            }
            let owner_rows = &rows[start..end];
            bucket.entries.retain(|&id, held| {
                let keep = owner_rows
                    .binary_search_by_key(&id, |row| row.local_id)
                    .is_ok();
                if !keep {
                    let bytes = held.allocated_bytes();
                    bucket.heap_bytes -= bytes;
                    *heap_bytes -= bytes;
                    *held_len -= 1;
                    pruned_any = true;
                }
                keep
            });
            !bucket.entries.is_empty()
        });
        pruned_any
    }

    pub(super) fn finish_census_owners(&mut self, selection: Option<&SliceSelection>) {
        let heap_bytes = &mut self.heap_bytes;
        let held_len = &mut self.held_len;
        let mut removed = false;
        self.by_owner.retain(|&owner, bucket| {
            let live = selection.map_or(true, |selection| selection.live(owner));
            if !live {
                *held_len -= bucket.entries.len();
                *heap_bytes -= bucket.heap_bytes;
                removed = true;
                return false;
            }
            if bucket.entries.is_empty() {
                removed = true;
                return false;
            }
            true
        });
        if removed {
            project_variable_changes::retain_live(|owner, id| self.contains_key(owner, id));
        }
    }

    pub(super) fn finish_census(
        &mut self,
        rows: &[nproject_cproject::Row],
        selection: Option<&SliceSelection>,
    ) {
        let heap_bytes = &mut self.heap_bytes;
        let held_len = &mut self.held_len;
        self.by_owner.retain(|&owner, bucket| {
            let (live, read) = selection.map_or((true, true), |selection| {
                (selection.live(owner), selection.contains(owner))
            });
            if !live {
                *held_len -= bucket.entries.len();
                *heap_bytes -= bucket.heap_bytes;
                return false;
            }
            if !read {
                return true;
            }
            bucket.entries.retain(|&id, held| {
                let keep = rows
                    .binary_search_by_key(&(owner, id), |row| (row.owner, row.local_id))
                    .is_ok();
                if !keep {
                    let bytes = held.allocated_bytes();
                    bucket.heap_bytes -= bytes;
                    *heap_bytes -= bytes;
                    *held_len -= 1;
                }
                keep
            });
            !bucket.entries.is_empty()
        });
        project_variable_changes::retain_live(|owner, id| self.contains_key(owner, id));
    }

    pub(super) fn runtime_serial(&self, row: &nproject_cproject::Row) -> u64 {
        match self
            .get(row.owner, row.local_id)
            .filter(|held| held.pointer == row.source_pointer)
        {
            Some(held) => held.runtime_serial,
            None => EMPTY_RUNTIME_SERIAL,
        }
    }

    pub(super) fn value(
        &self,
        row: &nproject_cproject::Row,
    ) -> rows::Recorded<rows::ProjectRuntime> {
        let Some(held) = self
            .get(row.owner, row.local_id)
            .filter(|held| held.pointer == row.source_pointer)
        else {
            return rows::Recorded::Value(rows::ProjectRuntime::default());
        };
        rows::Recorded::Value(rows::ProjectRuntime {
            pending_known: held.pending_known,
            pending_reward: held.pending_known.then_some(held.pending()).flatten(),
            pending_ordinal: held.pending_known.then_some(held.pending_ordinal()).flatten(),
            variables: (held.variables_known && !held.freeze_pending)
                .then(|| std::sync::Arc::clone(held.recorded_variables.as_ref().unwrap())),
        })
    }

    pub(super) fn snapshot_into(&self, rows: &[nproject_cproject::Row], out: &mut Vec<Snapshot>) {
        out.clear();
        if engine_allocation::reserve(out, rows.len()).is_err() {
            return;
        }
        for chunk in rows.chunk_by(|a, b| a.owner == b.owner) {
            let bucket = self.by_owner.get(&chunk[0].owner);
            for row in chunk {
                let snap = match bucket
                    .and_then(|bucket| bucket.entries.get(&row.local_id))
                    .filter(|held| held.pointer == row.source_pointer)
                {
                    Some(held) => Snapshot {
                        runtime_serial: held.runtime_serial,
                        pending_known: held.pending_known,
                        pending_reward: held.pending_known.then_some(held.pending()).flatten(),
                        pending_ordinal: held.pending_known.then_some(held.pending_ordinal()).flatten(),
                        variables: (held.variables_known && !held.freeze_pending)
                            .then(|| std::sync::Arc::clone(held.recorded_variables.as_ref().unwrap())),
                    },
                    None => Snapshot {
                        runtime_serial: EMPTY_RUNTIME_SERIAL,
                        ..Snapshot::default()
                    },
                };
                out.push(snap);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn pending_count(&self) -> usize {
        self.pending.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn allocation_failure_fixture() -> Self {
        let held = Held {
            pending_raw: Some(Box::new(PendingRaw {
                entries: vec![engine_scripts::cvariables::Row {
                    name_start: 0,
                    name_len: 1,
                    value_raw: -1,
                }],
                names: vec![b'x'],
                entries_len: 1,
                seed: Some(7),
            })),
            variables_known: true,
            freeze_pending: true,
            queued: true,
            ..Default::default()
        };
        let bytes = held.allocated_bytes();
        Self {
            heap_bytes: bytes,
            held_len: 1,
            by_owner: FastMap::from_iter([(
                5_000,
                OwnerBucket {
                    entries: EntryList(vec![(9, held)]),
                    heap_bytes: bytes,
                },
            )]),
            pending: vec![(5_000, 9)],
            ..Default::default()
        }
    }

    pub(super) fn allocated_bytes(&self) -> usize {
        self.by_owner.capacity() * (size_of::<u32>() + size_of::<OwnerBucket>())
            + self
                .by_owner
                .values()
                .map(|bucket| bucket.entries.capacity() * (size_of::<u32>() + size_of::<Held>()))
                .sum::<usize>()
            + self.heap_bytes
            + self.pending.capacity() * size_of::<(u32, u32)>()
            + self.empty_stores.capacity()
                * (size_of::<u32>() + size_of::<std::sync::Arc<rows::ProjectVariableStore>>())
            + self.empty_stores.len()
                * (size_of::<rows::ProjectVariableStore>() + 2 * size_of::<usize>())
            + self.shared_stores.capacity()
                * (size_of::<u64>() + size_of::<std::sync::Weak<rows::ProjectVariableStore>>())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::allocation;
    use std::cell::Cell;
    #[test]
    fn deferred_freeze_owns_names_and_keeps_exact_encoded_runtime() {
        let row = nproject_cproject::Row {
            owner: 5_000,
            local_id: 7,
            source_pointer: 123,
            ..Default::default()
        };
        let make = || Held {
            pointer: row.source_pointer,
            pending_raw: Some(Box::new(PendingRaw {
                entries: vec![
                    engine_scripts::cvariables::Row {
                        name_start: 0,
                        name_len: 3,
                        value_raw: i64::MIN,
                    },
                    engine_scripts::cvariables::Row {
                        name_start: 3,
                        name_len: 2,
                        value_raw: i64::MAX,
                    },
                ],
                names: vec![b'a', 0, 255, b'b', b'c'],
                entries_len: 2,
                seed: Some(u32::MAX),
            })),
            variables_known: true,
            freeze_pending: true,
            pending_known: true,
            pending_val: 42,
            has_pending: true,
            pending_ordinal_val: 3,
            has_pending_ordinal: true,
            ..Default::default()
        };
        let encode = |value| {
            let mut bytes = Vec::new();
            rows::TableRows::Projects(vec![rows::ProjectRow {
                runtime: value,
                ..Default::default()
            }])
            .encode_rows(&mut bytes)
            .unwrap();
            bytes
        };
        let mut eager = make();
        let mut empty_stores = FastMap::default();
        let mut shared_stores = FastMap::default();
        eager.freeze(&mut empty_stores, &mut shared_stores);
        let eager_bytes = eager.allocated_bytes();
        let eager = Runtime {
            heap_bytes: eager_bytes,
            held_len: 1,
            by_owner: FastMap::from_iter([(
                row.owner,
                OwnerBucket {
                    entries: EntryList(vec![(row.local_id, eager)]),
                    heap_bytes: eager_bytes,
                },
            )]),
            pending: Vec::new(),
            ..Default::default()
        };
        let held = make();
        let held_bytes = held.allocated_bytes();
        let mut deferred = Runtime {
            heap_bytes: held_bytes,
            held_len: 1,
            by_owner: FastMap::from_iter([(
                row.owner,
                OwnerBucket {
                    entries: EntryList(vec![(row.local_id, held)]),
                    heap_bytes: held_bytes,
                },
            )]),
            pending: vec![(row.owner, row.local_id)],
            ..Default::default()
        };
        let rows::Recorded::Value(before) = deferred.value(&row) else {
            panic!("runtime")
        };
        assert!(
            before.variables.is_none(),
            "unsettled rows cannot expose an earlier store"
        );
        deferred.decode();
        assert_eq!(encode(eager.value(&row)), encode(deferred.value(&row)));
        let bytes = deferred.allocated_bytes();
        collector_test_support::with_allocations_denied(|| deferred.decode());
        assert_eq!(deferred.allocated_bytes(), bytes);
        assert_eq!(encode(eager.value(&row)), encode(deferred.value(&row)));
    }

    #[test]
    fn failed_deferred_freeze_refuses_variables_instead_of_reusing_an_older_store() {
        isolated(
            "failed_deferred_freeze_refuses_variables_instead_of_reusing_an_older_store",
            || {
                let row = nproject_cproject::Row {
                    owner: 5_000,
                    local_id: 7,
                    source_pointer: 123,
                    ..Default::default()
                };
                let held = Held {
                    pointer: row.source_pointer,
                    pending_raw: Some(Box::new(PendingRaw {
                        entries: vec![engine_scripts::cvariables::Row {
                            name_start: 0,
                            name_len: 3,
                            value_raw: -9,
                        }],
                        names: b"new".to_vec(),
                        entries_len: 1,
                        seed: Some(9),
                    })),
                    variables_known: true,
                    freeze_pending: true,
                    pending_known: true,
                    pending_val: 42,
                    has_pending: true,
                    pending_ordinal_val: 1,
                    has_pending_ordinal: true,
                    recorded_variables: Some(
                        rows::ProjectVariableStore {
                            seed: 8,
                            entries: Vec::new(),
                        }
                        .into(),
                    ),
                    ..Default::default()
                };
                let held_bytes = held.allocated_bytes();
                let mut runtime = Runtime {
                    heap_bytes: held_bytes,
                    held_len: 1,
                    by_owner: FastMap::from_iter([(
                        row.owner,
                        OwnerBucket {
                            entries: EntryList(vec![(row.local_id, held)]),
                            heap_bytes: held_bytes,
                        },
                    )]),
                    pending: vec![(row.owner, row.local_id)],
                    ..Default::default()
                };
                install_terminal_hooks();
                collector_test_support::with_allocations_denied(|| runtime.decode());
                assert_terminal_refusal();
                let rows::Recorded::Value(value) = runtime.value(&row) else {
                    panic!("runtime")
                };
                assert!(value.variables.is_none());
                assert_eq!(value.pending_reward, Some(42));
                assert_eq!(value.pending_ordinal, Some(1));
                let held = runtime.get(row.owner, row.local_id).unwrap();
                assert!(!held.variables_known && !held.freeze_pending);
                assert_eq!(runtime.heap_bytes, held.allocated_bytes());
            },
        );
    }

    fn isolated(name: &str, run: impl FnOnce()) {
        const CHILD: &str = "BATTLEPLAN_PROJECT_RUNTIME_TEST";
        if std::env::var(CHILD).ok().as_deref() == Some(name) {
            run();
            return;
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(format!("projects::runtime::tests::{name}"))
            .arg("--nocapture")
            .env(CHILD, name)
            .status()
            .unwrap();
        assert!(status.success(), "isolated project runtime exercise failed");
    }
    fn install_terminal_hooks() {
        fn failed() {
            allocation::record_failure(allocation::Phase::Decode, allocation::Code::Reserve);
        }
        allocation::reset();
        engine_allocation::set_hooks(None, Some(failed));
        engine_allocation::set_stop_hook(Some(allocation::failed));
    }
    fn assert_terminal_refusal() {
        assert!(allocation::failed());
        assert!(engine_allocation::capture_stopped());
        let failure = allocation::failure().unwrap();
        assert_eq!(failure.phase, allocation::Phase::Decode as u8);
        assert_eq!(failure.code, allocation::Code::Reserve as u8);
    }
    use super::super::variable_test_kit::Fixture;
    fn encoded(runtime: &Runtime, row: &nproject_cproject::Row) -> Vec<u8> {
        let mut bytes = Vec::new();
        rows::TableRows::Projects(vec![rows::ProjectRow {
            owner: row.owner,
            local_id: row.local_id,
            runtime: runtime.value(row),
            ..Default::default()
        }])
        .encode_rows(&mut bytes)
        .unwrap();
        bytes
    }
    fn variables(
        runtime: &Runtime,
        row: &nproject_cproject::Row,
    ) -> Option<std::sync::Arc<rows::ProjectVariableStore>> {
        let rows::Recorded::Value(value) = runtime.value(row) else {
            panic!("runtime")
        };
        value.variables
    }
    fn observers() {
        project_variable_changes::enabled(true);
        project_variable_changes::project_hooks_enabled(true);
    }
    #[test]
    fn nonempty_acquire_fifo_decode_and_recycle_keep_callback_time_bytes() {
        isolated(
            "nonempty_acquire_fifo_decode_and_recycle_keep_callback_time_bytes",
            || {
                observers();
                let memory = Fixture::new(0x1000, 7);
                let row = memory.row();
                let mut fifo = std::collections::VecDeque::new();
                let mut expected = Vec::new();
                for seed in [7, 9] {
                    let write = project_variable_changes::writing(
                        memory.pointer + nproject_cproject::VARIABLES,
                    );
                    memory.replace(seed);
                    drop(write);
                    let mut eager = Runtime::default();
                    eager.read(&memory, 0, &[row], false, false, None);
                    assert_eq!(variables(&eager, &row).unwrap().entries.len(), 3);
                    expected.push(encoded(&eager, &row));
                    let mut acquired = Runtime::default();
                    acquired.acquire(&memory, 0, &[row], false, false, None);
                    assert!(variables(&acquired, &row).is_none());
                    assert_eq!(acquired.pending.len(), 1);
                    fifo.push_back(acquired);
                }
                memory.replace(11);
                memory.refuse.set(true);
                let reads = memory.reads.get();
                let mut recycled = None;
                for bytes in expected {
                    let mut runtime = fifo.pop_front().unwrap();
                    runtime.decode();
                    assert_eq!(encoded(&runtime, &row), bytes);
                    assert!(runtime.pending.is_empty());
                    runtime.decode();
                    assert_eq!(encoded(&runtime, &row), bytes);
                    recycled = Some(runtime);
                }
                assert_eq!(memory.reads.get(), reads);
                memory.refuse.set(false);
                let write = project_variable_changes::writing(
                    memory.pointer + nproject_cproject::VARIABLES,
                );
                memory.replace(13);
                drop(write);
                let mut eager = Runtime::default();
                eager.read(&memory, 0, &[row], true, false, None);
                let mut recycled = recycled.unwrap();
                recycled.acquire(&memory, 0, &[row], false, false, None);
                memory.replace(15);
                recycled.decode();
                assert_eq!(encoded(&recycled, &row), encoded(&eager, &row));
            },
        );
    }
    #[test]
    fn dropped_pruned_and_pointer_reused_acquisitions_never_publish_stale_stores() {
        isolated(
            "dropped_pruned_and_pointer_reused_acquisitions_never_publish_stale_stores",
            || {
                observers();
                let first = Fixture::new(0x1000, 7);
                let second = Fixture::new(0x9000, 9);
                let mut runtime = Runtime::default();
                runtime.acquire(&first, 0, &[first.row()], false, false, None);
                runtime.acquire(&second, 0, &[second.row()], false, false, None);
                assert_eq!(runtime.pending.len(), 1);
                first.refuse.set(true);
                second.refuse.set(true);
                runtime.decode();
                assert!(variables(&runtime, &first.row()).is_none());
                assert_eq!(variables(&runtime, &second.row()).unwrap().seed, 9);
                second.refuse.set(false);
                runtime.acquire(&second, 0, &[second.row()], true, false, None);
                assert_eq!(runtime.pending.len(), 1);
                runtime.acquire(&second, 0, &[], false, true, None);
                assert!(runtime.by_owner.is_empty());
                runtime.decode();
                assert!(runtime.pending.is_empty());
                assert_eq!(runtime.heap_bytes, 0);
                let mut dropped = Runtime::default();
                dropped.acquire(&second, 0, &[second.row()], false, false, None);
                let bytes = encoded(&runtime, &second.row());
                drop(dropped);
                assert_eq!(encoded(&runtime, &second.row()), bytes);
            },
        );
    }
    #[test]
    fn acquisition_read_and_certificate_refusal_cancel_queued_freezing() {
        isolated(
            "acquisition_read_and_certificate_refusal_cancel_queued_freezing",
            || {
                observers();
                let memory = Fixture::new(0x1000, 7);
                let row = memory.row();
                let mut runtime = Runtime::default();
                runtime.read(&memory, 0, &[row], false, false, None);
                runtime.acquire(&memory, 0, &[row], true, false, None);
                memory.refuse.set(true);
                runtime.acquire(&memory, 0, &[row], true, false, None);
                runtime.decode();
                assert!(variables(&runtime, &row).is_none());
                memory.refuse.set(false);
                runtime.acquire(&memory, 0, &[row], false, false, None);
                let write = project_variable_changes::writing(
                    memory.pointer + nproject_cproject::VARIABLES,
                );
                runtime.acquire(&memory, 0, &[row], false, false, None);
                drop(write);
                runtime.decode();
                assert!(variables(&runtime, &row).is_none());
                assert!(runtime.pending.is_empty());
            },
        );
    }
    #[test]
    fn pending_queue_allocation_failure_is_terminal_and_cannot_publish_variables() {
        isolated(
            "pending_queue_allocation_failure_is_terminal_and_cannot_publish_variables",
            || {
                observers();
                let memory = Fixture::new(0x1000, 7);
                let row = memory.row();
                let mut runtime = Runtime::default();
                runtime.read(&memory, 0, &[row], false, false, None);
                assert!(runtime.pending.is_empty());
                install_terminal_hooks();
                collector_test_support::with_allocations_denied(|| {
                    runtime.acquire(&memory, 0, &[row], true, false, None);
                });
                assert_terminal_refusal();
                runtime.decode();
                assert!(runtime.pending.is_empty());
                assert!(variables(&runtime, &row).is_none());
            },
        );
    }

    struct Counted<'a> {
        bytes: &'a [u8],
        variable_reads: Cell<usize>,
        pending_reads: Cell<usize>,
    }
    impl Memory for Counted<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            if (0x1000 + nproject_cproject::VARIABLES..0x1000 + nproject_cproject::VARIABLES + 0x30)
                .contains(&address)
            {
                self.variable_reads.set(self.variable_reads.get() + 1);
            }
            if address == 0x1000 + nproject_cproject::PENDING_REWARD {
                self.pending_reads.set(self.pending_reads.get() + 1);
            }
            engine_native_memory::memory::SliceMemory {
                base: 0x1000,
                bytes: self.bytes,
            }
            .copy(address, destination)
        }
    }
    #[test]
    fn gap_research_grants_project_runtime_reads_only_selected_objects_and_carries_variables_until_their_writer()
     {
        project_variable_changes::enabled(true);
        project_variable_changes::project_hooks_enabled(true);
        let mut bytes = vec![0; 0x900];
        bytes[0x20..0x28].copy_from_slice(&0x1418u64.to_le_bytes());
        bytes[0x400..0x408].copy_from_slice(&0x29b_dee8u64.to_le_bytes());
        bytes[0x418 + 0x358..0x418 + 0x360].copy_from_slice(&0x1800u64.to_le_bytes());
        bytes[0x418 + 0x360..0x418 + 0x364].copy_from_slice(&1u32.to_le_bytes());
        bytes[0x418 + 0x364..0x418 + 0x368].copy_from_slice(&1i32.to_le_bytes());
        bytes[0x800..0x808].copy_from_slice(&0x11c0u64.to_le_bytes());
        bytes[nproject_cproject::PENDING_REWARD..nproject_cproject::PENDING_REWARD + 8]
            .copy_from_slice(&0x11c0u64.to_le_bytes());
        bytes[0x1c0..0x1c8]
            .copy_from_slice(&(nproject_cproject::REWARD_VTABLE_RVA.0 as u64).to_le_bytes());
        bytes[0x1c8..0x1cc].copy_from_slice(&123u32.to_le_bytes());
        let store = nproject_cproject::VARIABLES;
        bytes[store..store + 8]
            .copy_from_slice(&(engine_scripts::cvariables::VTABLE_RVA.0 as u64).to_le_bytes());
        bytes[store + engine_scripts::cvariables::SEED
            ..store + engine_scripts::cvariables::SEED + 4]
            .copy_from_slice(&7u32.to_le_bytes());
        bytes[store + engine_scripts::cvariables::STORAGE
            ..store + engine_scripts::cvariables::STORAGE + 8]
            .copy_from_slice(
                &(engine_scripts::cvariables::EMPTY_STORAGE_RVA.0 as u64).to_le_bytes(),
            );
        let row = nproject_cproject::Row {
            owner: 5_000,
            local_id: 9,
            source_pointer: 0x1000,
            ..Default::default()
        };
        let memory = Counted {
            bytes: &bytes,
            variable_reads: Cell::new(0),
            pending_reads: Cell::new(0),
        };
        let mut runtime = Runtime::default();
        runtime.read(&memory, 0, &[], false, false, None);
        assert_eq!(memory.variable_reads.get(), 0);
        let pre_registration_write = project_variable_changes::writing_project(row.source_pointer);
        runtime.read(&memory, 0, &[row], false, false, None);
        let rows::Recorded::Value(unready) = runtime.value(&row) else {
            panic!("captured runtime")
        };
        assert!(
            !unready.pending_known,
            "first pending reward must not certify while a pre-registration writer is active"
        );
        assert!(
            unready.variables.is_none(),
            "first variable store must not certify while a pre-registration writer is active"
        );
        assert_eq!(memory.pending_reads.get(), 0);
        drop(pre_registration_write);
        runtime.read(&memory, 0, &[row], false, false, None);
        let rows::Recorded::Value(value) = runtime.value(&row) else {
            panic!("captured runtime")
        };
        assert_eq!(value.pending_reward, Some(123));
        assert_eq!(value.pending_ordinal, Some(0));
        assert!(value.pending_known);
        assert_eq!(value.variables.as_ref().unwrap().seed, 7);
        assert!(value.variables.unwrap().entries.is_empty());
        let bucket = runtime.by_owner.get_mut(&row.owner).unwrap();
        let held = bucket.entries.get_mut(&row.local_id).unwrap();
        held.recorded_variables = Some(
            rows::ProjectVariableStore {
                seed: 7,
                entries: vec![rows::ProjectVariable {
                    name: b"mod_variable".to_vec(),
                    value_raw: 123,
                }],
            }
            .into(),
        );
        bucket.heap_bytes -= held.recorded_bytes as usize;
        runtime.heap_bytes -= held.recorded_bytes as usize;
        let value = held.recorded_variables.as_ref().unwrap();
        let bytes = size_of::<rows::ProjectVariableStore>()
            + 2 * size_of::<usize>()
            + value.entries.capacity() * size_of::<rows::ProjectVariable>()
            + value
                .entries
                .iter()
                .map(|entry| entry.name.capacity())
                .sum::<usize>();
        held.recorded_bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
        bucket.heap_bytes += held.recorded_bytes as usize;
        runtime.heap_bytes += held.recorded_bytes as usize;
        let growths = engine_allocation::growths();
        let (first, second) = collector_test_support::with_allocations_denied(|| {
            (runtime.value(&row), runtime.value(&row))
        });
        let rows::Recorded::Value(first) = first else {
            panic!("runtime")
        };
        let rows::Recorded::Value(second) = second else {
            panic!("runtime")
        };
        assert_eq!(
            engine_allocation::growths(),
            growths,
            "hourly conversion must not rebuild variable maps"
        );
        assert!(std::sync::Arc::ptr_eq(
            first.variables.as_ref().unwrap(),
            second.variables.as_ref().unwrap()
        ));
        let initial = memory.variable_reads.get();
        assert!(initial > 0);
        runtime.read(&memory, 0, &[row], false, false, None);
        assert_eq!(
            memory.variable_reads.get(),
            initial,
            "quiet variables cause no native reads"
        );
        assert_eq!(
            memory.pending_reads.get(),
            1,
            "quiet selected objects do not reread pending offers"
        );
        let variable_reads = memory.variable_reads.get();
        drop(project_variable_changes::writing_project(
            row.source_pointer,
        ));
        runtime.read(&memory, 0, &[row], false, false, None);
        assert_eq!(memory.pending_reads.get(), 2);
        assert_eq!(
            memory.variable_reads.get(),
            variable_reads,
            "project lifecycle marks do not demand variable maps"
        );
        drop(project_variable_changes::writing(0x1000 + store));
        runtime.read(&memory, 0, &[row], false, false, None);
        assert!(memory.variable_reads.get() > initial);
        let stamp = project_variable_changes::register(0x1000 + store, row.owner, row.local_id);
        let write = project_variable_changes::writing(0x1000 + store);
        assert!(
            project_variable_changes::register(0x1000 + store, row.owner, row.local_id).is_none()
        );
        drop(write);
        assert_ne!(
            stamp,
            project_variable_changes::register(0x1000 + store, row.owner, row.local_id)
        );
        let write = project_variable_changes::writing_project(row.source_pointer);
        let pending_reads = memory.pending_reads.get();
        runtime.read(&memory, 0, &[row], false, false, None);
        let rows::Recorded::Value(value) = runtime.value(&row) else {
            panic!("captured runtime")
        };
        assert!(!value.pending_known);
        assert_eq!(memory.pending_reads.get(), pending_reads);
        drop(write);
        runtime.read(&memory, 0, &[row], false, false, None);
        assert_eq!(memory.pending_reads.get(), pending_reads + 1);
        let evicted_pending = memory.pending_reads.get();
        let evicted_variables = memory.variable_reads.get();
        let mut other_frame = Runtime::default();
        let other_census = SliceSelection::for_test(1, true, &[]).with_census(&[row.owner]);
        other_frame.read(&memory, 0, &[], false, true, Some(&other_census));
        drop(project_variable_changes::writing(0x1000 + store));
        drop(project_variable_changes::writing_project(
            row.source_pointer,
        ));
        runtime.read(&memory, 0, &[row], false, false, None);
        assert_eq!(
            memory.pending_reads.get(),
            evicted_pending + 1,
            "eviction from another frame must invalidate quiet tokens before a missed write"
        );
        assert!(
            memory.variable_reads.get() > evicted_variables,
            "eviction from another frame must force variable re-registration and reread"
        );
        let variable_reads = memory.variable_reads.get();
        project_variable_changes::enabled(false);
        runtime.read(&memory, 0, &[row], false, false, None);
        let rows::Recorded::Value(value) = runtime.value(&row) else {
            panic!("runtime")
        };
        assert!(
            value.variables.is_none(),
            "an unavailable observer withdraws its detail"
        );
        assert_eq!(
            memory.variable_reads.get(),
            variable_reads,
            "unavailable detail never polls"
        );
        let expected = runtime
            .by_owner
            .values()
            .flat_map(|bucket| bucket.entries.values())
            .map(Held::allocated_bytes)
            .sum::<usize>()
            + runtime.by_owner.capacity() * (size_of::<u32>() + size_of::<OwnerBucket>())
            + runtime
                .by_owner
                .values()
                .map(|bucket| bucket.entries.capacity() * (size_of::<u32>() + size_of::<Held>()))
                .sum::<usize>()
            + runtime.pending.capacity() * size_of::<(u32, u32)>()
            + runtime.empty_stores.capacity()
                * (size_of::<u32>() + size_of::<std::sync::Arc<rows::ProjectVariableStore>>())
            + runtime.empty_stores.len()
                * (size_of::<rows::ProjectVariableStore>() + 2 * size_of::<usize>())
            + runtime.shared_stores.capacity()
                * (size_of::<u64>() + size_of::<std::sync::Weak<rows::ProjectVariableStore>>());
        assert_eq!(runtime.allocated_bytes(), expected);
        let unread = SliceSelection::for_test(1, false, &[]).with_census(&[row.owner]);
        assert!(unread.live(row.owner) && !unread.contains(row.owner));
        runtime.read(&memory, 0, &[], false, true, Some(&unread));
        assert!(
            runtime.contains_key(row.owner, row.local_id),
            "a live unread owner retains its detail registration"
        );
        let read = SliceSelection::for_test(1, true, &[]).with_census(&[row.owner]);
        runtime.read(&memory, 0, &[], false, true, Some(&read));
        assert_eq!(
            runtime.heap_bytes, 0,
            "daily pruning retires the retained-byte total"
        );
        project_variable_changes::project_hooks_enabled(false);
        project_variable_changes::enabled(false);
    }
}

#[cfg(test)]
mod cold_join_tests {
    use super::*;
    #[test]
    fn presized_uneven_cold_runtime_join_keeps_nonempty_values_without_rehashing_or_allocation() {
        let variables = freeze_project_variables(
            &[engine_scripts::cvariables::Row {
                name_start: 0,
                name_len: 1,
                value_raw: -17,
            }],
            b"x",
            23,
        )
        .unwrap();
        let recorded_bytes = u32::try_from(
            size_of::<rows::ProjectVariableStore>()
                + 2 * size_of::<usize>()
                + variables.entries.capacity() * size_of::<rows::ProjectVariable>()
                + variables
                    .entries
                    .iter()
                    .map(|entry| entry.name.capacity())
                    .sum::<usize>(),
        )
        .unwrap_or(u32::MAX);
        let mut parts = Vec::new();
        let mut expected = Vec::new();
        let mut first = 1u32;
        for count in [503, 499, 498] {
            let mut runtime = Runtime::default();
            for owner in first..first + count {
                let row = nproject_cproject::Row {
                    owner,
                    local_id: 7,
                    source_pointer: owner as usize,
                    ..Default::default()
                };
                let held = Held {
                    pointer: owner as usize,
                    pending_known: true,
                    pending_val: owner,
                    has_pending: true,
                    variables_known: true,
                    recorded_variables: Some(std::sync::Arc::clone(&variables)),
                    recorded_bytes,
                    ..Default::default()
                };
                let bytes = held.allocated_bytes();
                runtime.by_owner.insert(
                    owner,
                    OwnerBucket {
                        entries: EntryList(vec![(7, held)]),
                        heap_bytes: bytes,
                    },
                );
                runtime.held_len += 1;
                runtime.heap_bytes += bytes;
                expected.push((row, runtime.value(&row)));
                runtime.pending.push((owner, 7));
            }
            first += count;
            parts.push(runtime);
        }
        let heap_bytes = parts.iter().map(|part| part.heap_bytes).sum::<usize>();
        let mut joined = Runtime::default();
        joined.reserve_cold(1500, 1500).unwrap();
        let capacity = (joined.by_owner.capacity(), joined.pending.capacity());
        collector_test_support::with_allocations_denied(|| {
            for part in &mut parts {
                joined.append_cold(part).unwrap();
            }
            joined.order_pending();
        });
        assert_eq!(
            (joined.by_owner.capacity(), joined.pending.capacity()),
            capacity
        );
        assert_eq!(joined.cold_counts(), (1500, 1500));
        assert_eq!(joined.heap_bytes, heap_bytes);
        assert!(parts.iter().all(|part| part.heap_bytes == 0));
        for (row, value) in expected {
            assert_eq!(joined.value(&row), value);
        }
        assert!(parts.iter().all(Runtime::is_empty));
    }
}
