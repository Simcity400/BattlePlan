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
    stamp: Option<(u64, u64)>,
    pending_raw: Option<Box<PendingRaw>>,
    recorded_variables: Option<std::sync::Arc<rows::ProjectVariableStore>>,
    recorded_bytes: u32,
    variables_known: bool,
    freeze_pending: bool,
    queued: bool,
    pending_known: bool,
    pending: Option<u32>,
    pending_ordinal: Option<u32>,
    pending_stamp: Option<(u64, u64)>,
    iterations: i32,
    runtime_serial: u64,
    quiet_token: Option<(u64, u64)>,
}

impl Held {
    fn freeze(&mut self) {
        if !std::mem::take(&mut self.freeze_pending) {
            return;
        }
        self.runtime_serial = next_runtime_serial();
        let Some(raw) = self.pending_raw.take() else {
            self.variables_known = false;
            return;
        };
        let value = freeze_project_variables(
            &raw.entries[..raw.entries_len],
            &raw.names,
            raw.seed.unwrap(),
        );
        match value {
            Ok(value) => {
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
struct OwnerBucket {
    entries: FastMap<u32, Held>,
    heap_bytes: usize,
}

#[derive(Default)]
pub(super) struct Runtime {
    by_owner: FastMap<u32, OwnerBucket>,
    held_len: usize,
    heap_bytes: usize,
    pending: Vec<(u32, u32)>,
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
                            && ((quiet.is_some() && held.quiet_token == quiet)
                                || row_stamp.is_some_and(|(s, p)| {
                                    s.is_some()
                                        && s == held.stamp
                                        && p.is_some()
                                        && p == held.pending_stamp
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
                engine_allocation::reserve_map(&mut existing.entries, bucket.entries.len())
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
            held.freeze();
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
                            held.quiet_token = None;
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
            for row in chunk {
                let key = (row.owner, row.local_id);
                let held = if let Some(held) = bucket.entries.get_mut(&row.local_id) {
                    held
                } else {
                    if engine_allocation::reserve_map(&mut bucket.entries, 1).is_err() {
                        PROJECT_VARIABLE_REFUSALS.fetch_add(1, Relaxed);
                        PROJECT_REWARD_REFUSALS.fetch_add(1, Relaxed);
                        continue;
                    }
                    self.held_len += 1;
                    bucket.entries.entry(row.local_id).or_default()
                };
                let pointer = row.source_pointer;
                if !force
                    && pointer == held.pointer
                    && held.pending_known
                    && held.variables_known
                    && row.state.iterations == held.iterations
                {
                    if quiet_before.is_some() && held.quiet_token == quiet_before {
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
                        && stamp == held.stamp
                        && pending_stamp.is_some()
                        && pending_stamp == held.pending_stamp
                    {
                        if quiet_before.is_some() {
                            held.quiet_token = quiet_before;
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
                    held.pending,
                    held.pending_ordinal,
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
                    held.quiet_token = None;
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
                        || pending_stamp != held.pending_stamp
                        || row.state.iterations != held.iterations
                    {
                        let pending = pointer
                            .checked_add(nproject_cproject::PENDING_REWARD)
                            .and_then(|address| engine_native_memory::read::<u64>(memory, address))
                            .and_then(|value| usize::try_from(value).ok());
                        held.pending_known = false;
                        if let Some(pending) = pending {
                            if pending == 0 {
                                held.pending = None;
                                held.pending_ordinal = None;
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
                                held.pending = Some(u32::from_le_bytes(
                                    header[token..token + 4].try_into().unwrap(),
                                ));
                                held.pending_ordinal = nproject_cproject::pending_reward_ordinal(
                                    memory, base, pointer, pending,
                                )
                                .ok();
                                held.pending_known = held.pending_ordinal.is_some();
                            }
                        }
                        let current_pending = reader
                            .as_ref()
                            .and_then(|reader| reader.stamps(store, row.owner, row.local_id))
                            .map(|(_, pending)| pending)
                            .unwrap_or_else(|| project_variable_changes::pending_stamp(store));
                        held.pending_known &= pending_stamp == current_pending;
                        held.pending_stamp = pending_stamp;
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
                    if !force && held.variables_known && stamp == held.stamp {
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
                        held.stamp = stamp;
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
                                held.freeze();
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
                    && held.stamp.is_some()
                    && held.pending_stamp.is_some()
                {
                    held.quiet_token = quiet_before;
                    stamped_quiet = true;
                }
                if held.runtime_serial == 0
                    || prev_state
                        != (
                            held.pointer,
                            held.pending_known,
                            held.pending,
                            held.pending_ordinal,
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
                                held.quiet_token = None;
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
            pending_reward: held.pending_known.then_some(held.pending).flatten(),
            pending_ordinal: held.pending_known.then_some(held.pending_ordinal).flatten(),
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
                        pending_reward: held.pending_known.then_some(held.pending).flatten(),
                        pending_ordinal: held.pending_known.then_some(held.pending_ordinal).flatten(),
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



    pub(super) fn allocated_bytes(&self) -> usize {
        self.by_owner.capacity() * (size_of::<u32>() + size_of::<OwnerBucket>())
            + self
                .by_owner
                .values()
                .map(|bucket| bucket.entries.capacity() * (size_of::<u32>() + size_of::<Held>()))
                .sum::<usize>()
            + self.heap_bytes
            + self.pending.capacity() * size_of::<(u32, u32)>()
    }
}
