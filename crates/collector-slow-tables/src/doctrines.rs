use collector_observers::doctrine_changes::{self as changes, Domain};
use engine_allocation as a;
use engine_land_inputs::{country_tactic_unlocks, doctrine_state as n};
use engine_native_memory::{Memory, cpdx_array::Array};
use replay_data::rows::*;
use replay_frame::frame::TableInput;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub const N: usize = 7;
pub const TABLES: [TableId; N] = [
    TableId::DoctrineCountries,
    TableId::DoctrineFolders,
    TableId::DoctrineTracks,
    TableId::DoctrineLeaderMastery,
    TableId::DoctrineCostReductions,
    TableId::DoctrineMasteryGrants,
    TableId::DoctrineEquipmentBonuses,
];
const DOMAINS: [Domain; 11] = [
    Domain::Status,
    Domain::Folder,
    Domain::Gains,
    Domain::Track,
    Domain::Costs,
    Domain::Grants,
    Domain::Equipment,
    Domain::GrantExpiry,
    Domain::Bank,
    Domain::Progress,
    Domain::StatusFolders,
];
type Result<T> = std::result::Result<T, &'static str>;
fn alloc<T>(value: std::io::Result<T>) -> Result<T> {
    value.map_err(|_| "doctrine allocation failed")
}
fn put<K: std::hash::Hash + Eq, V>(map: &mut HashMap<K, V>, key: K, value: V) -> Result<()> {
    if !map.contains_key(&key) {
        alloc(a::reserve_map(map, 1))?;
    }
    map.insert(key, value);
    Ok(())
}
fn key2(slot: u32, ordinal: u32) -> u128 {
    (u128::from(slot) << 32) | u128::from(ordinal)
}
fn key3(slot: u32, folder: u32, ordinal: u32) -> u128 {
    (u128::from(slot) << 64) | (u128::from(folder) << 32) | u128::from(ordinal)
}
fn key4(slot: u32, folder: u32, track: u32, ordinal: u32) -> u128 {
    (u128::from(slot) << 96)
        | (u128::from(folder) << 64)
        | (u128::from(track) << 32)
        | u128::from(ordinal)
}
fn element(array: Array, index: u32, stride: usize) -> Result<usize> {
    array
        .element(index, stride)
        .ok_or("doctrine array element outside captured bounds")
}

enum Action<R> {
    Set(R),
    Remove(u128),
}
struct Rows<R: RowCodec> {
    rows: Vec<R>,
    indices: HashMap<u128, usize>,
    shared: Option<Arc<TableRows>>,
    dirty: bool,
    actions: Vec<Action<R>>,
    marks: HashMap<u128, (u64, usize)>,
    epoch: u64,
    record: bool,
    shared_bytes: usize,
    row_heap: usize,
    action_heap: usize,
    spares: Vec<Vec<Action<R>>>,
    prepared: Option<usize>,
}
impl<R: RowCodec> Default for Rows<R> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            indices: HashMap::new(),
            shared: None,
            dirty: true,
            actions: Vec::new(),
            marks: HashMap::new(),
            epoch: 1,
            record: true,
            shared_bytes: 0,
            row_heap: 0,
            action_heap: 0,
            spares: Vec::new(),
            prepared: None,
        }
    }
}
impl<R: RowCodec> Rows<R> {
    fn set(&mut self, row: R) -> Result<()> {
        let key = row.key();
        if self
            .indices
            .get(&key)
            .is_some_and(|&index| self.rows[index] == row)
        {
            return Ok(());
        }
        if self.record {
            let event = Action::Set(alloc(row.try_clone_validated())?);
            if let Some(&(epoch, index)) = self.marks.get(&key)
                && epoch == self.epoch
            {
                self.action_heap -= match &self.actions[index] {
                    Action::Set(row) => row.heap_bytes(),
                    Action::Remove(_) => 0,
                };
                self.action_heap += row.heap_bytes();
                self.actions[index] = event;
            } else {
                alloc(a::reserve(&mut self.actions, 1))?;
                put(&mut self.marks, key, (self.epoch, self.actions.len()))?;
                self.action_heap += row.heap_bytes();
                self.actions.push(event);
            }
        }
        if let Some(&index) = self.indices.get(&key) {
            if self.rows[index] != row {
                self.row_heap -= self.rows[index].heap_bytes();
                self.row_heap += row.heap_bytes();
                self.rows[index] = row;
                self.dirty = true;
            }
        } else {
            alloc(a::reserve(&mut self.rows, 1))?;
            put(&mut self.indices, key, self.rows.len())?;
            self.row_heap += row.heap_bytes();
            self.rows.push(row);
            self.dirty = true;
            if self.prepared.is_some_and(|count| count < self.rows.len()) {
                self.prepare_baseline()?;
            }
        }
        Ok(())
    }
    fn remove(&mut self, key: u128) -> Result<()> {
        if !self.indices.contains_key(&key) {
            return Ok(());
        }
        if self.record {
            if let Some(&(epoch, index)) = self.marks.get(&key)
                && epoch == self.epoch
            {
                self.action_heap -= match &self.actions[index] {
                    Action::Set(row) => row.heap_bytes(),
                    Action::Remove(_) => 0,
                };
                self.actions[index] = Action::Remove(key);
            } else {
                alloc(a::reserve(&mut self.actions, 1))?;
                put(&mut self.marks, key, (self.epoch, self.actions.len()))?;
                self.actions.push(Action::Remove(key));
            }
        }
        if let Some(index) = self.indices.remove(&key) {
            self.row_heap -= self.rows[index].heap_bytes();
            self.rows.swap_remove(index);
            if let Some(row) = self.rows.get(index) {
                *self.indices.get_mut(&row.key()).expect("indexed row") = index;
            }
            self.dirty = true;
        }
        Ok(())
    }
    fn prepare_baseline(&mut self) -> Result<()> {
        self.prepare_capacity(self.rows.len())
    }
    fn prepare_capacity(&mut self, count: usize) -> Result<()> {
        self.spares.clear();
        let additional = count.saturating_sub(self.actions.len());
        alloc(a::reserve(&mut self.actions, additional))?;
        for _ in 0..collector_extended_support::hourly::BUFFERS {
            let spare = alloc(a::vec(count))?;
            alloc(a::reserve(&mut self.spares, 1))?;
            self.spares.push(spare);
        }
        self.prepared = Some(count);
        Ok(())
    }
    fn handoff(&mut self, output: &mut Vec<Action<R>>) -> Result<()> {
        if !output.is_empty() {
            return Err("doctrine event buffer was not consumed");
        }
        let prepared = self.prepared.unwrap_or(0);
        if output.capacity() < prepared {
            *output = match self.spares.pop() {
                Some(spare) => spare,
                None => alloc(a::vec(prepared))?,
            };
        }
        std::mem::swap(output, &mut self.actions);
        self.action_heap = 0;
        self.epoch = self
            .epoch
            .checked_add(1)
            .ok_or("doctrine event epoch exhausted")?;
        Ok(())
    }
    fn apply(&mut self, actions: &mut Vec<Action<R>>) -> Result<()> {
        for action in actions.drain(..) {
            match action {
                Action::Set(row) => self.set(row)?,
                Action::Remove(key) => self.remove(key)?,
            }
        }
        alloc(a::reserve(actions, self.rows.len()))?;
        Ok(())
    }
    fn publish(&mut self, wrap: impl FnOnce(Vec<R>) -> TableRows) -> Result<Arc<TableRows>> {
        if self.dirty || self.shared.is_none() {
            let mut rows = alloc(a::vec(self.rows.len()))?;
            let mut bytes = rows.capacity() * std::mem::size_of::<R>();
            for row in &self.rows {
                let row = alloc(row.try_clone_validated())?;
                bytes += row.heap_bytes();
                rows.push(row);
            }
            self.shared_bytes = bytes;
            rows.sort_unstable_by_key(RowCodec::key);
            self.shared = Some(Arc::new(wrap(rows)));
            self.dirty = false;
        }
        Ok(Arc::clone(self.shared.as_ref().expect("published rows")))
    }
    fn bytes(&self) -> usize {
        self.rows.capacity() * std::mem::size_of::<R>()
            + self.row_heap
            + self.indices.capacity() * (std::mem::size_of::<(u128, usize)>() + 1)
            + self.shared_bytes
            + self.actions.capacity() * std::mem::size_of::<Action<R>>()
            + self.action_heap
            + self
                .spares
                .iter()
                .map(|spare| spare.capacity() * std::mem::size_of::<Action<R>>())
                .sum::<usize>()
            + self.spares.capacity() * std::mem::size_of::<Vec<Action<R>>>()
            + self.marks.capacity() * (std::mem::size_of::<(u128, (u64, usize))>() + 1)
    }
}

#[derive(Default)]
struct Pending {
    country_rows: Vec<Action<DoctrineCountryRow>>,
    folder_rows: Vec<Action<DoctrineFolderRow>>,
    track_rows: Vec<Action<DoctrineTrackRow>>,
    leader_rows: Vec<Action<DoctrineLeaderMasteryRow>>,
    costs: Vec<Action<DoctrineCostReductionRow>>,
    grants: Vec<Action<DoctrineMasteryGrantRow>>,
    equipment: Vec<Action<DoctrineEquipmentBonusRow>>,
}
#[derive(Default)]
struct SharedProjection {
    rows: Mutex<Projection>,
    bytes: AtomicUsize,
    failed: AtomicBool,
}

pub struct Projection {
    country_rows: Rows<DoctrineCountryRow>,
    folder_rows: Rows<DoctrineFolderRow>,
    track_rows: Rows<DoctrineTrackRow>,
    leader_rows: Rows<DoctrineLeaderMasteryRow>,
    costs: Rows<DoctrineCostReductionRow>,
    grants: Rows<DoctrineMasteryGrantRow>,
    equipment: Rows<DoctrineEquipmentBonusRow>,
}
impl Default for Projection {
    fn default() -> Self {
        Self {
            country_rows: Rows {
                record: false,
                ..Default::default()
            },
            folder_rows: Rows {
                record: false,
                ..Default::default()
            },
            track_rows: Rows {
                record: false,
                ..Default::default()
            },
            leader_rows: Rows {
                record: false,
                ..Default::default()
            },
            costs: Rows {
                record: false,
                ..Default::default()
            },
            grants: Rows {
                record: false,
                ..Default::default()
            },
            equipment: Rows {
                record: false,
                ..Default::default()
            },
        }
    }
}
pub struct Frame {
    pub store_bytes: Option<usize>,
    pending_heap: usize,
    pending: Pending,
    projection: Option<a::SharedBox<SharedProjection>>,
    pub counts: [usize; N],
    rows: Option<[Arc<TableRows>; N]>,
    pub refusal: &'static str,
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            store_bytes: None,
            pending_heap: 0,
            pending: Pending::default(),
            projection: None,
            counts: [0; N],
            rows: None,
            refusal: "doctrine state not acquired",
        }
    }
}
impl Frame {
    pub fn allocated_bytes(&self) -> usize {
        self.pending_heap
            + self.pending.country_rows.capacity()
                * std::mem::size_of::<Action<DoctrineCountryRow>>()
            + self.pending.folder_rows.capacity() * std::mem::size_of::<Action<DoctrineFolderRow>>()
            + self.pending.track_rows.capacity() * std::mem::size_of::<Action<DoctrineTrackRow>>()
            + self.pending.leader_rows.capacity()
                * std::mem::size_of::<Action<DoctrineLeaderMasteryRow>>()
            + self.pending.costs.capacity()
                * std::mem::size_of::<Action<DoctrineCostReductionRow>>()
            + self.pending.grants.capacity()
                * std::mem::size_of::<Action<DoctrineMasteryGrantRow>>()
            + self.pending.equipment.capacity()
                * std::mem::size_of::<Action<DoctrineEquipmentBonusRow>>()
    }
    pub fn reset(&mut self) {
        self.store_bytes = None;
        self.projection = None;
        self.rows = None;
        self.counts = [0; N];
        self.refusal = "doctrine state not acquired";
    }
    pub fn fail(&mut self, reason: &'static str) {
        self.reset();
        self.refusal = reason;
    }
    pub fn complete(&self) -> bool {
        self.projection.is_some()
    }
    pub fn inputs(&mut self) -> [TableInput; N] {
        let result = (|| -> Result<()> {
            if self.rows.is_none() {
                let Some(shared) = &self.projection else {
                    return Err(self.refusal);
                };
                if shared.failed.load(Ordering::Acquire) {
                    return Err(
                        "doctrine projection requires full refresh after failed conversion",
                    );
                }
                let mut projection = shared
                    .rows
                    .lock()
                    .map_err(|_| "doctrine projection poisoned")?;
                projection
                    .country_rows
                    .apply(&mut self.pending.country_rows)?;
                projection
                    .folder_rows
                    .apply(&mut self.pending.folder_rows)?;
                projection.track_rows.apply(&mut self.pending.track_rows)?;
                projection
                    .leader_rows
                    .apply(&mut self.pending.leader_rows)?;
                projection.costs.apply(&mut self.pending.costs)?;
                if projection.costs.rows.len() != self.counts[4] {
                    return Err("doctrine cost snapshot count differs from native result");
                }
                projection.grants.apply(&mut self.pending.grants)?;
                projection.equipment.apply(&mut self.pending.equipment)?;
                self.rows = Some([
                    projection
                        .country_rows
                        .publish(TableRows::DoctrineCountries)?,
                    projection.folder_rows.publish(TableRows::DoctrineFolders)?,
                    projection.track_rows.publish(TableRows::DoctrineTracks)?,
                    projection
                        .leader_rows
                        .publish(TableRows::DoctrineLeaderMastery)?,
                    projection
                        .costs
                        .publish(TableRows::DoctrineCostReductions)?,
                    projection
                        .grants
                        .publish(TableRows::DoctrineMasteryGrants)?,
                    projection
                        .equipment
                        .publish(TableRows::DoctrineEquipmentBonuses)?,
                ]);
                shared.bytes.store(
                    projection.country_rows.bytes()
                        + projection.folder_rows.bytes()
                        + projection.track_rows.bytes()
                        + projection.leader_rows.bytes()
                        + projection.costs.bytes()
                        + projection.grants.bytes()
                        + projection.equipment.bytes(),
                    Ordering::Relaxed,
                );
                self.pending_heap = 0;
            }
            Ok(())
        })();
        if let Err(reason) = result {
            if let Some(shared) = &self.projection {
                shared.failed.store(true, Ordering::Release);
            }
            self.refusal = reason;
            self.pending.country_rows.clear();
            self.pending.folder_rows.clear();
            self.pending.track_rows.clear();
            self.pending.leader_rows.clear();
            self.pending.costs.clear();
            self.pending.grants.clear();
            self.pending.equipment.clear();
            self.pending_heap = 0;
            return std::array::from_fn(|_| crate::table_conversion::unavailable(reason).into());
        }
        std::array::from_fn(|i| {
            TableInput::SharedComplete(Arc::clone(
                &self.rows.as_ref().expect("projected doctrine events")[i],
            ))
        })
    }
}
#[derive(Default)]
struct Country {
    pointer: usize,
    country: u32,
    folders: Vec<usize>,
    costs: u32,
    grants: u32,
    expiry_events: u64,
    equipment: u32,
}
struct Folder {
    slot: u32,
    ordinal: u32,
    owner: usize,
    tracks: Vec<usize>,
}
#[derive(Clone, Copy)]
struct Track {
    slot: u32,
    folder: u32,
    ordinal: u32,
    owner: usize,
    parent: usize,
    leaders: u32,
}

#[derive(Default)]
pub struct Store {
    base: usize,
    root: (usize, u32),
    ready: bool,
    failed: bool,
    epochs: [u64; DOMAINS.len()],
    countries: Vec<Country>,
    owners: HashMap<usize, u32>,
    folders: HashMap<usize, Folder>,
    tracks: HashMap<usize, Track>,
    registrations_dirty: bool,
    nested_bytes: usize,
    text: Vec<u8>,
    projection: Option<a::SharedBox<SharedProjection>>,
    country_rows: Rows<DoctrineCountryRow>,
    folder_rows: Rows<DoctrineFolderRow>,
    track_rows: Rows<DoctrineTrackRow>,
    leader_rows: Rows<DoctrineLeaderMasteryRow>,
    costs: Rows<DoctrineCostReductionRow>,
    grants: Rows<DoctrineMasteryGrantRow>,
    equipment: Rows<DoctrineEquipmentBonusRow>,
}
impl Store {
    pub fn forget(&mut self) {
        self.failed = true;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.countries.capacity() * std::mem::size_of::<Country>()
            + self.nested_bytes
            + self.owners.capacity() * (std::mem::size_of::<(usize, u32)>() + 1)
            + self.folders.capacity() * (std::mem::size_of::<(usize, Folder)>() + 1)
            + self.tracks.capacity() * (std::mem::size_of::<(usize, Track)>() + 1)
            + self.text.capacity()
            + self.country_rows.bytes()
            + self.folder_rows.bytes()
            + self.track_rows.bytes()
            + self.leader_rows.bytes()
            + self.costs.bytes()
            + self.grants.bytes()
            + self.equipment.bytes()
            + self
                .projection
                .as_ref()
                .map_or(0, |projection| projection.bytes.load(Ordering::Relaxed))
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        root: (usize, u32),
        full: bool,
        frame: &mut Frame,
    ) -> Result<()> {
        let result = self.acquire(memory, base, root, full, frame);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn acquire(
        &mut self,
        memory: &impl Memory,
        base: usize,
        root: (usize, u32),
        full: bool,
        frame: &mut Frame,
    ) -> Result<()> {
        let mut stamps = [(0, 0); DOMAINS.len()];
        for (i, &domain) in DOMAINS.iter().enumerate() {
            stamps[i] = changes::token(domain).ok_or("doctrine writers are not observed")?;
        }
        let marked_loss = changes::take_lost();
        let lost = self.failed
            || self
                .projection
                .as_ref()
                .is_some_and(|projection| projection.failed.load(Ordering::Acquire))
            || marked_loss;
        if full || lost || !self.ready || root != self.root {
            *self = Self::default();
            self.root = root;
            self.base = base;
            alloc(a::reserve(&mut self.countries, root.1 as usize))?;
            self.countries
                .resize_with(root.1 as usize, Country::default);
            for slot in 0..root.1 {
                let pointer = root
                    .0
                    .checked_add(
                        (slot as usize)
                            .checked_mul(country_tactic_unlocks::DOCTRINE_STRIDE)
                            .ok_or("doctrine status address overflow")?,
                    )
                    .ok_or("doctrine status address overflow")?;
                n::authenticate(memory, base, pointer, n::STATUS_VTABLE)?;
                let country = n::field(memory, pointer, n::COUNTRY)?;
                self.countries[slot as usize].pointer = pointer;
                self.countries[slot as usize].country = country;
                put(&mut self.owners, pointer, slot)?;
                self.refresh_country(memory, base, slot)?;
            }
            for (i, &domain) in DOMAINS.iter().enumerate() {
                self.epochs[i] = changes::token(domain)
                    .ok_or("doctrine observer unavailable")?
                    .0;
            }
            self.country_rows.prepare_baseline()?;
            self.folder_rows.prepare_baseline()?;
            self.track_rows.prepare_baseline()?;
            self.leader_rows.prepare_baseline()?;
            self.costs.prepare_baseline()?;
            self.grants.prepare_baseline()?;
            self.equipment.prepare_baseline()?;
            self.prepare_receivers()?;
            self.ready = true;
        } else {
            for (i, &domain) in DOMAINS.iter().enumerate() {
                if changes::token(domain)
                    .ok_or("doctrine observer unavailable")?
                    .0
                    != self.epochs[i]
                {
                    return Err("doctrine writer epoch invalidated; full refresh required");
                }
            }
            self.settle_pending()?;
            self.refresh_marked(memory, base)?;
            if self.registrations_dirty {
                self.prepare_receivers()?;
            }
        }
        for (i, &domain) in DOMAINS.iter().enumerate() {
            if changes::token(domain) != Some(stamps[i]) {
                return Err("doctrine writer overlapped capture");
            }
        }
        if self.projection.is_none() {
            self.projection = Some(alloc(a::shared(SharedProjection::default()))?);
        }
        frame.pending_heap = self.country_rows.action_heap
            + self.folder_rows.action_heap
            + self.track_rows.action_heap
            + self.leader_rows.action_heap
            + self.costs.action_heap
            + self.grants.action_heap
            + self.equipment.action_heap;
        self.country_rows.handoff(&mut frame.pending.country_rows)?;
        self.folder_rows.handoff(&mut frame.pending.folder_rows)?;
        self.track_rows.handoff(&mut frame.pending.track_rows)?;
        self.leader_rows.handoff(&mut frame.pending.leader_rows)?;
        self.costs.handoff(&mut frame.pending.costs)?;
        self.grants.handoff(&mut frame.pending.grants)?;
        self.equipment.handoff(&mut frame.pending.equipment)?;
        frame.projection = self.projection.clone();
        frame.counts = [
            self.country_rows.rows.len(),
            self.folder_rows.rows.len(),
            self.track_rows.rows.len(),
            self.leader_rows.rows.len(),
            self.costs.rows.len(),
            self.grants.rows.len(),
            self.equipment.rows.len(),
        ];
        frame.store_bytes = Some(self.allocated_bytes());
        self.failed = false;
        Ok(())
    }
    fn prepare_receivers(&mut self) -> Result<()> {
        for domain in changes::REFRESH_DOMAINS {
            match domain {
                Domain::Status | Domain::StatusFolders | Domain::Equipment | Domain::Costs => {
                    changes::prepare(domain, self.owners.len(), self.owners.keys().copied())?;
                }
                Domain::Folder | Domain::Gains => {
                    changes::prepare(domain, self.folders.len(), self.folders.keys().copied())?;
                }
                Domain::Track | Domain::Bank | Domain::Progress => {
                    changes::prepare(domain, self.tracks.len(), self.tracks.keys().copied())?;
                }
                _ => unreachable!("coalesced doctrine domain"),
            }
        }
        changes::prepare_gains(self.tracks.len(), self.tracks.keys().copied())?;
        changes::prepare_expiries(self.owners.len(), self.owners.keys().copied())?;
        self.registrations_dirty = false;
        Ok(())
    }
    fn settle_expiries(&mut self, pointer: usize, mut count: u64) -> Result<()> {
        let slot = *self
            .owners
            .get(&pointer)
            .ok_or("doctrine occurrence receiver unavailable")?;
        while count != 0 && self.countries[slot as usize].grants != 0 {
            self.expire_grants(slot)?;
            count -= 1;
        }
        Ok(())
    }
    fn settle_pending(&mut self) -> Result<()> {
        let mut result = Ok(());
        changes::take_expiries(|pointer, count| {
            if result.is_ok() {
                result = self.settle_expiries(pointer, count);
            }
        })?;
        result?;
        changes::take_gains(|pointer, value| {
            if result.is_err() {
                return;
            }
            result = self.settle_gain(pointer, value);
        })?;
        result
    }
    fn settle_gain(&mut self, pointer: usize, value: i64) -> Result<()> {
        let location = self
            .tracks
            .get(&pointer)
            .copied()
            .ok_or("doctrine gain receiver unavailable")?;
        let key = key3(location.slot, location.folder, location.ordinal);
        let index = self.track_rows.indices[&key];
        if self.track_rows.rows[index].effective_daily_mastery != value {
            let mut row = self.track_rows.rows[index].clone();
            row.effective_daily_mastery = value;
            self.track_rows.set(row)?;
        }
        Ok(())
    }
    fn refresh_marked(&mut self, memory: &impl Memory, base: usize) -> Result<()> {
        for domain in changes::REFRESH_DOMAINS {
            let mut result = Ok(());
            changes::take(domain, |pointer| {
                if result.is_err() {
                    return;
                }
                result = if domain == Domain::Status {
                    if let Some(&slot) = self.owners.get(&pointer) {
                        self.refresh_folders(memory, base, slot)
                            .and_then(|()| self.refresh_costs(memory, base, slot))
                            .and_then(|()| self.refresh_equipment(memory, base, slot))
                    } else {
                        Err("doctrine status receiver unavailable")
                    }
                } else {
                    self.observe(memory, base, domain, pointer)
                };
            })
            .ok_or("doctrine refresh marks overlapped a writer")?;
            result?;
        }
        Ok(())
    }
    fn observe(
        &mut self,
        memory: &impl Memory,
        base: usize,
        domain: Domain,
        pointer: usize,
    ) -> Result<()> {
        if !self.ready || self.failed {
            return Ok(());
        }
        if matches!(domain, Domain::Costs | Domain::Grants | Domain::GrantExpiry)
            && !self.owners.contains_key(&pointer)
        {
            return Err("doctrine occurrence receiver unavailable");
        }
        match domain {
            Domain::Status => {
                if let Some(&slot) = self.owners.get(&pointer) {
                    self.refresh_country(memory, base, slot)?;
                }
            }
            Domain::StatusFolders => {
                if let Some(&slot) = self.owners.get(&pointer) {
                    self.refresh_folders(memory, base, slot)?;
                }
            }
            Domain::Folder => self.refresh_folder(memory, base, pointer)?,
            Domain::Gains => self.refresh_gains(memory, base, pointer)?,
            Domain::Bank | Domain::Progress => {
                if let Some(location) = self.tracks.get(&pointer).copied() {
                    let index = self.track_rows.indices
                        [&key3(location.slot, location.folder, location.ordinal)];
                    let mut row = self.track_rows.rows[index].clone();
                    if domain == Domain::Bank {
                        row.mastery_bank = n::field(memory, pointer, n::BANK)?;
                    } else {
                        row.mastery = n::field(memory, pointer, n::MASTERY)?;
                        row.rewards = n::field(memory, pointer, n::REWARDS)?;
                    }
                    self.track_rows.set(row)?;
                }
            }
            Domain::Track => self.refresh_track(memory, base, pointer)?,
            Domain::Costs => {
                if let Some(&slot) = self.owners.get(&pointer) {
                    self.refresh_costs(memory, base, slot)?;
                }
            }
            Domain::Grants => {
                if let Some(&slot) = self.owners.get(&pointer) {
                    self.refresh_grants(memory, base, slot, true)?;
                }
            }
            Domain::GrantExpiry => {
                if let Some(&slot) = self.owners.get(&pointer) {
                    self.expire_grants(slot)?;
                }
            }
            Domain::Equipment => {
                if let Some(&slot) = self.owners.get(&pointer) {
                    self.refresh_equipment(memory, base, slot)?;
                }
            }
        }
        Ok(())
    }
    fn remove_track(&mut self, pointer: usize) -> Result<()> {
        if let Some(track) = self.tracks.remove(&pointer) {
            self.track_rows
                .remove(key3(track.slot, track.folder, track.ordinal))?;
            for ordinal in 0..track.leaders {
                self.leader_rows
                    .remove(key4(track.slot, track.folder, track.ordinal, ordinal))?;
            }
        }
        Ok(())
    }
    fn refresh_country(&mut self, memory: &impl Memory, base: usize, slot: u32) -> Result<()> {
        self.refresh_folders(memory, base, slot)?;
        self.refresh_costs(memory, base, slot)?;
        self.refresh_grants(memory, base, slot, false)?;
        self.refresh_equipment(memory, base, slot)
    }
    fn refresh_folders(&mut self, memory: &impl Memory, base: usize, slot: u32) -> Result<()> {
        self.registrations_dirty = true;
        let country = &mut self.countries[slot as usize];
        let status = n::status(memory, base, country.pointer, country.country)?;
        let mut old = std::mem::take(&mut country.folders);
        let pointer = country.pointer;
        self.country_rows.set(DoctrineCountryRow {
            slot,
            country: country.country,
            expiry_events: country.expiry_events,
        })?;
        for &folder in &old {
            if let Some(folder) = self.folders.remove(&folder) {
                self.nested_bytes -= folder.tracks.capacity() * std::mem::size_of::<usize>();
                for track in folder.tracks {
                    self.remove_track(track)?;
                }
                self.folder_rows.remove(key2(slot, folder.ordinal))?;
            }
        }
        old.clear();
        let old_capacity = old.capacity();
        alloc(a::reserve(&mut old, status.folders.count as usize))?;
        self.nested_bytes += (old.capacity() - old_capacity) * std::mem::size_of::<usize>();
        for ordinal in 0..status.folders.count {
            let folder = element(status.folders, ordinal, n::FOLDER_STRIDE)?;
            put(
                &mut self.folders,
                folder,
                Folder {
                    slot,
                    ordinal,
                    owner: pointer,
                    tracks: Vec::new(),
                },
            )?;
            self.refresh_folder(memory, base, folder)?;
            old.push(folder);
        }
        self.countries[slot as usize].folders = old;
        Ok(())
    }
    fn refresh_folder(&mut self, memory: &impl Memory, base: usize, pointer: usize) -> Result<()> {
        let Some(mut location) = self.folders.remove(&pointer) else {
            return Ok(());
        };
        let folder = n::folder(memory, base, pointer, location.owner)?;
        let same_tracks = location.tracks.len() == folder.tracks.count as usize
            && location
                .tracks
                .first()
                .copied()
                .unwrap_or(folder.tracks.data)
                == folder.tracks.data;
        if !same_tracks {
            self.registrations_dirty = true;
            for track in location.tracks.drain(..) {
                self.remove_track(track)?;
            }
        }
        let mut completed = alloc(a::vec(folder.completed.count as usize))?;
        for ordinal in 0..folder.completed.count {
            completed.push(n::completed(
                memory,
                base,
                element(folder.completed, ordinal, 8)?,
            )?);
        }
        self.folder_rows.set(DoctrineFolderRow {
            slot: location.slot,
            ordinal: location.ordinal,
            folder: folder.token,
            grand_doctrine: folder.grand,
            completed_subdoctrines: completed,
        })?;
        if !same_tracks {
            let old_capacity = location.tracks.capacity();
            alloc(a::reserve(
                &mut location.tracks,
                folder.tracks.count as usize,
            ))?;
            self.nested_bytes +=
                (location.tracks.capacity() - old_capacity) * std::mem::size_of::<usize>();
            for ordinal in 0..folder.tracks.count {
                let track = element(folder.tracks, ordinal, n::TRACK_STRIDE)?;
                put(
                    &mut self.tracks,
                    track,
                    Track {
                        slot: location.slot,
                        folder: location.ordinal,
                        ordinal,
                        owner: location.owner,
                        parent: pointer,
                        leaders: 0,
                    },
                )?;
                self.refresh_track(memory, base, track)?;
                location.tracks.push(track);
            }
        }
        put(&mut self.folders, pointer, location)
    }
    fn refresh_track(&mut self, memory: &impl Memory, base: usize, pointer: usize) -> Result<()> {
        let Some(location) = self.tracks.get(&pointer).copied() else {
            return Ok(());
        };
        let is_new = !self.track_rows.indices.contains_key(&key3(
            location.slot,
            location.folder,
            location.ordinal,
        ));
        let track = n::track(memory, base, pointer, location.owner, location.parent)?;
        self.track_rows.set(DoctrineTrackRow {
            slot: location.slot,
            folder: location.folder,
            ordinal: location.ordinal,
            sub_doctrine: track.sub,
            rewards: track.rewards,
            mastery: track.mastery,
            mastery_bank: track.bank,
            daily_mastery: track.daily,
            effective_daily_mastery: track.effective_daily,
        })?;
        if is_new {
            self.refresh_leaders(
                memory,
                base,
                pointer,
                n::array(memory, pointer, n::LEADERS, n::LEADER_STRIDE)?,
            )?;
        }
        Ok(())
    }
    fn refresh_leaders(
        &mut self,
        memory: &impl Memory,
        base: usize,
        pointer: usize,
        leaders: Array,
    ) -> Result<()> {
        let location = self
            .tracks
            .get(&pointer)
            .copied()
            .ok_or("doctrine track location missing")?;
        for ordinal in 0..leaders.count {
            let (leader, mastery) =
                n::leader(memory, base, element(leaders, ordinal, n::LEADER_STRIDE)?)?;
            self.leader_rows.set(DoctrineLeaderMasteryRow {
                slot: location.slot,
                folder: location.folder,
                track: location.ordinal,
                ordinal,
                leader,
                mastery,
            })?;
        }
        for ordinal in leaders.count..location.leaders {
            self.leader_rows.remove(key4(
                location.slot,
                location.folder,
                location.ordinal,
                ordinal,
            ))?;
        }
        self.tracks
            .get_mut(&pointer)
            .expect("track location")
            .leaders = leaders.count;
        Ok(())
    }
    fn refresh_gains(&mut self, memory: &impl Memory, base: usize, pointer: usize) -> Result<()> {
        let Some(folder) = self.folders.get(&pointer) else {
            return Ok(());
        };
        let count = folder.tracks.len();
        for index in 0..count {
            let pointer = self.folders[&pointer].tracks[index];
            let location = self.tracks[&pointer];
            n::authenticate(memory, base, pointer, n::TRACK_VTABLE)?;
            let key = key3(location.slot, location.folder, location.ordinal);
            let row_index = self.track_rows.indices[&key];
            let daily = n::field(memory, pointer, n::DAILY)?;
            if self.track_rows.rows[row_index].daily_mastery != daily {
                let mut row = self.track_rows.rows[row_index].clone();
                row.daily_mastery = daily;
                self.track_rows.set(row)?;
            }
            let leaders = n::array(memory, pointer, n::LEADERS, n::LEADER_STRIDE)?;
            self.refresh_leaders(memory, base, pointer, leaders)?;
        }
        Ok(())
    }
    fn refresh_costs(&mut self, memory: &impl Memory, base: usize, slot: u32) -> Result<()> {
        let country = &self.countries[slot as usize];
        let array = n::array(memory, country.pointer, n::COSTS, n::COST_STRIDE)?;
        let old = country.costs;
        for ordinal in 0..array.count {
            let pointer = element(array, ordinal, n::COST_STRIDE)?;
            let (uses, cost_factor, folder) = n::cost(memory, base, pointer)?;
            let mut used = 0;
            let (start, len) = n::name(memory, pointer, n::COST_NAME, &mut self.text, &mut used)?;
            self.costs.set(DoctrineCostReductionRow {
                slot,
                ordinal,
                uses,
                cost_factor,
                folder,
                name: alloc(a::copy_vec(&self.text[start..start + len]))?,
            })?;
        }
        for ordinal in array.count..old {
            self.costs.remove(key2(slot, ordinal))?;
        }
        self.countries[slot as usize].costs = array.count;
        Ok(())
    }
    fn refresh_grants(
        &mut self,
        memory: &impl Memory,
        base: usize,
        slot: u32,
        append: bool,
    ) -> Result<()> {
        if self.ready {
            let pointer = self.countries[slot as usize].pointer;
            self.settle_expiries(pointer, changes::take_expiry(pointer)?)?;
        }
        let country = &self.countries[slot as usize];
        let array = n::array(memory, country.pointer, n::GRANTS, n::GRANT_STRIDE)?;
        let old = country.grants;
        if append && array.count < old {
            return Err("doctrine grant append lost existing membership");
        }
        for ordinal in if append { old } else { 0 }..array.count {
            let pointer = element(array, ordinal, n::GRANT_STRIDE)?;
            let (filter, daily_mastery, bonus, days) = n::grant(memory, base, pointer)?;
            let mut used = 0;
            let (start, len) = n::name(memory, pointer, n::GRANT_NAME, &mut self.text, &mut used)?;
            self.grants.set(DoctrineMasteryGrantRow {
                slot,
                ordinal,
                name: if len == 0 {
                    None
                } else {
                    Some(alloc(a::copy_vec(&self.text[start..start + len]))?)
                },
                relevant_tracks: DoctrineTrackFilter {
                    track: filter.track,
                    folder: filter.folder,
                    grand_doctrine: filter.grand,
                    sub_doctrine: filter.sub,
                    track_index: filter.track_index,
                },
                daily_mastery,
                bonus,
                days_at_anchor: days,
                expiry_events_at_anchor: self.countries[slot as usize].expiry_events,
            })?;
        }
        for ordinal in array.count..old {
            self.grants.remove(key2(slot, ordinal))?;
        }
        self.countries[slot as usize].grants = array.count;
        Ok(())
    }
    fn expire_grants(&mut self, slot: u32) -> Result<()> {
        let country = &self.countries[slot as usize];
        let old = country.grants;
        if old == 0 {
            return Ok(());
        }
        let expiry_events = country.expiry_events.wrapping_add(1);
        let raw_country = country.country;
        let mut next = 0;
        for ordinal in 0..old {
            let index = self.grants.indices[&key2(slot, ordinal)];
            let row = &self.grants.rows[index];
            let days = row.days_at(expiry_events);
            if days <= 0 || row.daily_mastery == 0 && row.bonus == 0 {
                continue;
            }
            if next != ordinal {
                let mut row = alloc(row.try_clone_validated())?;
                row.ordinal = next;
                self.grants.set(row)?;
            }
            next += 1;
        }
        for ordinal in next..old {
            self.grants.remove(key2(slot, ordinal))?;
        }
        self.countries[slot as usize].grants = next;
        self.countries[slot as usize].expiry_events = expiry_events;
        self.country_rows.set(DoctrineCountryRow {
            slot,
            country: raw_country,
            expiry_events,
        })?;
        Ok(())
    }
    fn refresh_equipment(&mut self, memory: &impl Memory, base: usize, slot: u32) -> Result<()> {
        let country = &self.countries[slot as usize];
        let array = n::array(memory, country.pointer, n::EQUIPMENT, n::EQUIPMENT_STRIDE)?;
        let old = country.equipment;
        for ordinal in 0..array.count {
            let (id, index, equipment_bonus) =
                n::equipment(memory, base, element(array, ordinal, n::EQUIPMENT_STRIDE)?)?;
            self.equipment.set(DoctrineEquipmentBonusRow {
                slot,
                ordinal,
                id,
                index,
                equipment_bonus,
            })?;
        }
        for ordinal in array.count..old {
            self.equipment.remove(key2(slot, ordinal))?;
        }
        self.countries[slot as usize].equipment = array.count;
        Ok(())
    }
}

/// The host retains this mutex until native callbacks have quiesced.
/// # Safety
/// `context` is the registered live mutex, owned for the entire observer lifetime.
pub unsafe fn observe(context: usize, domain: Domain, pointer: usize) {
    if domain == Domain::GrantExpiry {
        changes::defer_expiry(pointer);
        return;
    }
    if changes::mark(domain, pointer) && domain != Domain::Status {
        return;
    }
    let mutex = unsafe { &*(context as *const Mutex<Store>) };
    if let Ok(mut store) = mutex.lock() {
        let base = store.base;
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let result = if domain == Domain::Status && store.ready && !store.failed {
            match store.owners.get(&pointer).copied() {
                Some(slot) => store.refresh_grants(&memory, base, slot, false),
                None => Err("doctrine status receiver unavailable"),
            }
        } else {
            store.observe(&memory, base, domain, pointer)
        };
        if result.is_err() {
            store.failed = true;
        }
    }
}

/// # Safety
/// Uses the retained context and quiescence contract of `observe`.
pub unsafe fn observe_cost_consumption(_context: usize, pointer: usize, _folder: usize) {
    changes::mark(Domain::Costs, pointer);
}

/// # Safety
/// The context follows the same lifetime contract as `observe`.
pub unsafe fn observe_gain(_context: usize, pointer: usize, value: i64) {
    changes::defer_gain(pointer, value);
}

#[cfg(test)]
mod tests {
    use super::*;
    static DENY_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn doctrine_journal_coalesces_remove_reinsert_and_shares_quiet_tables() {
        let mut live = Rows::<DoctrineTrackRow>::default();
        let mut projected = Rows {
            record: false,
            ..Rows::<DoctrineTrackRow>::default()
        };
        let mut batch = Vec::new();
        let row = DoctrineTrackRow {
            slot: 5_000,
            ordinal: 7,
            mastery: -1,
            ..Default::default()
        };
        live.set(row.clone()).unwrap();
        live.prepare_baseline().unwrap();
        live.handoff(&mut batch).unwrap();
        projected.apply(&mut batch).unwrap();
        let first = projected.publish(TableRows::DoctrineTracks).unwrap();
        live.handoff(&mut batch).unwrap();
        projected.apply(&mut batch).unwrap();
        assert!(Arc::ptr_eq(
            &first,
            &projected.publish(TableRows::DoctrineTracks).unwrap()
        ));
        let mut changed = row.clone();
        changed.mastery = 51;
        live.set(changed.clone()).unwrap();
        live.remove(changed.key()).unwrap();
        changed.mastery = 67;
        live.set(changed.clone()).unwrap();
        assert_eq!(live.actions.len(), 1);
        live.handoff(&mut batch).unwrap();
        projected.apply(&mut batch).unwrap();
        assert_eq!(projected.rows, [changed]);
        live.remove(row.key()).unwrap();
        live.handoff(&mut batch).unwrap();
        projected.apply(&mut batch).unwrap();
        assert!(projected.rows.is_empty());
    }

    #[test]
    fn a_frame_past_the_steady_count_takes_a_new_journal_and_every_hour_lands() {
        let count: u32 = 8;
        let frames = collector_extended_support::hourly::BUFFERS + 1;
        let row = |slot: u32, mastery: i64| DoctrineTrackRow {
            slot,
            mastery,
            ..Default::default()
        };
        let mut live = Rows::<DoctrineTrackRow>::default();
        let mut projected = Rows {
            record: false,
            ..Rows::<DoctrineTrackRow>::default()
        };
        for slot in 0..count {
            live.set(row(slot, 0)).unwrap();
        }
        live.prepare_baseline().unwrap();
        let mut batches: Vec<Vec<Action<DoctrineTrackRow>>> =
            (0..frames).map(|_| Vec::new()).collect();
        for (hour, batch) in (0u32..).zip(&mut batches) {
            if hour > 0 {
                live.set(row(hour, i64::from(hour))).unwrap();
            }
            live.handoff(batch).unwrap();
            assert!(batch.capacity() >= count as usize, "hour {hour}");
        }
        assert!(live.spares.is_empty());
        for (hour, batch) in (0u32..).zip(&mut batches) {
            projected.apply(batch).unwrap();
            let mut rows = projected.rows.clone();
            rows.sort_unstable_by_key(RowCodec::key);
            let expected: Vec<_> = (0..count)
                .map(|slot| row(slot, if (1..=hour).contains(&slot) { i64::from(slot) } else { 0 }))
                .collect();
            assert_eq!(rows, expected, "hour {hour}");
        }
    }

    #[test]
    fn doctrine_lost_observation_rebuilds_at_the_next_capture() {
        let _guard = DENY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        struct NoReads;
        impl Memory for NoReads {
            fn copy(&self, _: usize, _: &mut [u8]) -> bool {
                panic!("an empty doctrine root read native memory")
            }
        }
        changes::enabled(true);
        let mut store = Store {
            ready: true,
            failed: true,
            ..Default::default()
        };
        let mut frame = Frame::default();
        store
            .capture(&NoReads, 0, (0, 0), false, &mut frame)
            .unwrap();
        assert!(frame.complete() && !store.failed);
        let failed = store.projection.clone().unwrap();
        failed.failed.store(true, Ordering::Release);
        frame.reset();
        store
            .capture(&NoReads, 0, (0, 0), false, &mut frame)
            .unwrap();
        assert!(frame.complete());
        assert!(!a::SharedBox::ptr_eq(&failed, store.projection.as_ref().unwrap()));
        let previous = store.projection.clone().unwrap();
        assert!(changes::mark(Domain::Bank, usize::MAX));
        frame.reset();
        store
            .capture(&NoReads, 0, (0, 0), false, &mut frame)
            .unwrap();
        assert!(!a::SharedBox::ptr_eq(&previous, store.projection.as_ref().unwrap()));
        for gain in [true, false] {
            let previous = store.projection.clone().unwrap();
            if gain {
                changes::defer_gain(usize::MAX, -1);
            } else {
                changes::defer_expiry(usize::MAX);
            }
            frame.reset();
            store
                .capture(&NoReads, 0, (0, 0), false, &mut frame)
                .unwrap();
            assert!(!a::SharedBox::ptr_eq(&previous, store.projection.as_ref().unwrap()));
        }
        changes::enabled(false);
    }

    #[test]
    fn doctrine_marked_bank_and_progress_keep_their_narrow_read_surface() {
        let _guard = DENY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        struct Scalars(bool);
        impl Memory for Scalars {
            fn copy(&self, address: usize, bytes: &mut [u8]) -> bool {
                let value: &[u8] = match address - 0x100 {
                    n::BANK if self.0 => return false,
                    n::BANK => &31_i64.to_le_bytes(),
                    n::MASTERY => &42_i64.to_le_bytes(),
                    n::REWARDS => &3_i32.to_le_bytes(),
                    _ => panic!("scalar doctrine mark read an unrelated field"),
                };
                bytes.copy_from_slice(value);
                true
            }
        }
        changes::enabled(true);
        let mut store = Store {
            ready: true,
            ..Default::default()
        };
        for (i, domain) in DOMAINS.iter().enumerate() {
            store.epochs[i] = changes::token(*domain).unwrap().0;
        }
        store.tracks.insert(
            0x100,
            Track {
                slot: 0,
                folder: 0,
                ordinal: 0,
                owner: 0,
                parent: 0,
                leaders: 0,
            },
        );
        store.track_rows.set(DoctrineTrackRow::default()).unwrap();
        store.track_rows.prepare_baseline().unwrap();
        store.prepare_receivers().unwrap();
        for _ in 0..16 {
            changes::mark(Domain::Bank, 0x100);
            changes::mark(Domain::Progress, 0x100);
        }
        let mut frame = Frame::default();
        store
            .capture(&Scalars(false), 0, (0, 0), false, &mut frame)
            .unwrap();
        let row = &store.track_rows.rows[0];
        assert_eq!((row.mastery_bank, row.mastery, row.rewards), (31, 42, 3));
        let _ = frame.inputs();
        changes::mark(Domain::Bank, 0x100);
        frame.reset();
        assert_eq!(
            store.capture(&Scalars(true), 0, (0, 0), false, &mut frame),
            Err("doctrine field unreadable")
        );
        assert!(store.failed);
        assert!(!frame.complete());
        changes::enabled(false);
    }

    #[test]
    fn doctrine_expiry_derives_order_compaction_and_wrapping_days() {
        let mut store = Store::default();
        store.countries.push(Country {
            grants: 4,
            ..Default::default()
        });
        for (ordinal, days, daily, bonus) in [
            (0, 1, 10, 0),
            (1, 5, 10, 0),
            (2, 7, 0, 0),
            (3, i32::MIN, 0, 8),
        ] {
            store
                .grants
                .set(DoctrineMasteryGrantRow {
                    ordinal,
                    days_at_anchor: days,
                    daily_mastery: daily,
                    bonus,
                    name: Some(vec![ordinal as u8]),
                    ..Default::default()
                })
                .unwrap();
        }
        store.expire_grants(0).unwrap();
        assert_eq!(store.countries[0].grants, 2);
        assert_eq!(
            store.grants.rows[store.grants.indices[&key2(0, 0)]]
                .days_at(store.countries[0].expiry_events),
            4
        );
        assert_eq!(
            store.grants.rows[store.grants.indices[&key2(0, 0)]].name,
            Some(vec![1])
        );
        assert_eq!(
            store.grants.rows[store.grants.indices[&key2(0, 1)]]
                .days_at(store.countries[0].expiry_events),
            i32::MAX
        );
        assert_eq!(
            store.grants.rows[store.grants.indices[&key2(0, 1)]].name,
            Some(vec![3])
        );
    }
}
