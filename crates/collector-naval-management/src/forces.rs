use crate::{FastMap, Snapshot, changes};
use engine_native_memory::{Memory, read};
use engine_native::ccountry;
use engine_native_naval::naval_management as native;
use engine_sites::Rva;
use replay_data::rows::*;
use std::{
    hash::Hash,
    sync::{Arc, LazyLock, Mutex},
};

pub const TABLES: [TableId; 7] = [
    TableId::NavalRepairCountries,
    TableId::NavalRepairFleets,
    TableId::NavalRepairTaskForces,
    TableId::NavalTaskForceComposition,
    TableId::NavalRefitShips,
    TableId::NavalRefitProgress,
    TableId::NavalRepairChildren,
];
pub type Captured = Snapshot<7>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Country {
        country: engine_native_memory::country_identity::Country,
        production: usize,
        navy: usize,
    },
    Fleet(u64),
    Task(u64),
    Composition {
        task: usize,
        handle: u64,
        kind: u8,
    },
    Ship(u64),
    Line(u64),
    Children {
        task: usize,
        handle: u64,
    },
}
#[derive(Default)]
struct Store {
    epoch: Option<u64>,
    entries: FastMap<usize, Entry>,
    countries: FastMap<u32, NavalRepairCountryRow>,
    fleets: FastMap<u64, NavalRepairFleetRow>,
    tasks: FastMap<u64, NavalRepairTaskForceRow>,
    composition: FastMap<u128, NavalTaskForceCompositionRow>,
    composition_lengths: FastMap<(u64, u8), usize>,
    ships: FastMap<u64, NavalRefitShipRow>,
    lines: FastMap<u64, NavalRefitProgressRow>,
    line_receivers: FastMap<u64, (usize, usize)>,
    composition_scratch: Vec<native::CompositionEntry>,
    children: FastMap<u128, NavalRepairChildRow>,
    child_lengths: FastMap<u64, usize>,
    child_scratch: Vec<u64>,
    dirty: Vec<usize>,
    changed: [bool; 7],
    failures: [Option<&'static str>; 7],
    snapshots: Captured,
}
#[derive(Default)]
struct Slot {
    store: Option<Store>,
    latest: u64,
    spares: Vec<Store>,
}
static SLOT: LazyLock<Mutex<Slot>> = LazyLock::new(|| Mutex::new(Slot::default()));

fn give_back(id: u64, mut held: Store, complete: bool) {
    if !complete {
        held.epoch = None;
    }
    let mut slot = SLOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if id == slot.latest {
        slot.store = Some(held);
        let spares = std::mem::take(&mut slot.spares);
        drop(slot);
        drop(spares);
    } else {
        held.epoch = None;
        if engine_allocation::advisory(|| engine_allocation::reserve(&mut slot.spares, 1)).is_ok() {
            slot.spares.push(held);
        }
    }
}

pub struct Owned {
    store: Option<Store>,
    id: u64,
    complete: bool,
}
impl Owned {
    pub fn decode(mut self) -> Captured {
        let rows = self.store.as_mut().unwrap().publish();
        self.complete = true;
        rows
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        if let Some(held) = self.store.take() {
            give_back(self.id, held, self.complete);
        }
    }
}

fn insert<K: Copy + Eq + Hash, V: PartialEq>(
    map: &mut FastMap<K, V>,
    key: K,
    value: V,
) -> Result<bool, &'static str> {
    if let Some(current) = map.get_mut(&key) {
        if *current == value {
            return Ok(false);
        }
        *current = value;
        return Ok(true);
    }
    engine_allocation::reserve_map(map, 1).map_err(|_| "naval management map allocation failed")?;
    map.insert(key, value);
    Ok(true)
}
fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    object: usize,
    offset: usize,
) -> Result<T, &'static str> {
    object
        .checked_add(offset)
        .and_then(|at| read(memory, at))
        .ok_or("naval management identity unreadable or overflow")
}
fn identity(
    memory: &impl Memory,
    base: usize,
    object: usize,
    vtable: Rva,
    handle_offset: usize,
    handle: u64,
    authenticated: bool,
) -> Result<(), &'static str> {
    if authenticated {
        return Ok(());
    }
    if field::<u64>(memory, object, 0)?
        != engine_sites::at(base, vtable).ok_or("naval management vtable address overflow")? as u64
        || field::<u64>(memory, object, handle_offset)? != handle
    {
        return Err("naval management held object identity changed");
    }
    Ok(())
}

pub struct Session<'a, M: Memory> {
    memory: &'a M,
    base: usize,
    state: usize,
    store: Store,
    observed: bool,
    navies: Option<Result<engine_native_memory::cpdx_array::Array, &'static str>>,
    id: u64,
    loaned: bool,
    complete: bool,
}
impl<M: Memory> Drop for Session<'_, M> {
    fn drop(&mut self) {
        if !self.loaned && self.id != 0 {
            let held = std::mem::take(&mut self.store);
            give_back(self.id, held, self.complete);
        }
    }
}
impl<'a, M: Memory> Session<'a, M> {
    /// # Safety
    /// Only the admitted naval capture (or an isolated fixture owning the global naval-force store)
    /// may open a session against the authenticated image, and must settle or drop any returned
    /// `Owned` loan before reusing its frame or detaching.
    pub unsafe fn begin_owned(
        memory: &'a M,
        base: usize,
        state: usize,
        stopped: fn() -> bool,
    ) -> Self {
        Self::begin_inner(memory, base, state, Some(stopped))
    }

    fn begin_inner(
        memory: &'a M,
        base: usize,
        state: usize,
        stopped: Option<fn() -> bool>,
    ) -> Self {
        if stopped.is_some_and(|stopped| stopped()) {
            return Self {
                memory,
                base,
                state,
                store: Store::default(),
                observed: false,
                navies: None,
                id: 0,
                loaned: false,
                complete: false,
            };
        }
        let (mut store, id) = {
            let mut slot = SLOT
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.latest += 1;
            let id = slot.latest;
            let store = slot
                .store
                .take()
                .or_else(|| slot.spares.pop())
                .unwrap_or_default();
            (store, id)
        };
        store.dirty.clear();
        let mut dirty = std::mem::take(&mut store.dirty);
        let mut shortage = false;
        let epoch = changes::take_forces(|pointer| {
            if engine_allocation::reserve(&mut dirty, 1).is_err() {
                shortage = true;
            } else {
                dirty.push(pointer);
            }
        });
        let observed = epoch.is_some() && !shortage;
        if epoch != store.epoch {
            let scratch = std::mem::take(&mut store.composition_scratch);
            store = Store {
                epoch,
                changed: [true; 7],
                composition_scratch: scratch,
                ..Store::default()
            };
            dirty.clear();
        }
        store.dirty = dirty;
        if !observed {
            store.epoch = None;
        }
        let mut session = Self {
            memory,
            base,
            state,
            store,
            observed,
            navies: None,
            id,
            loaned: false,
            complete: false,
        };
        if observed {
            for index in 0..session.store.dirty.len() {
                let pointer = session.store.dirty[index];
                if pointer & 1 != 0 {
                    session.retire(pointer & !1);
                }
            }
            for index in 0..session.store.dirty.len() {
                let pointer = session.store.dirty[index];
                if pointer & 1 == 0
                    && let Some(entry) = session.store.entries.get(&pointer).copied()
                {
                    session.update(pointer, entry, false);
                }
            }
        }
        session
    }

    fn retain(&mut self, pointer: usize, entry: Entry) -> bool {
        if !self.observed {
            return false;
        }
        if self.store.entries.get(&pointer) == Some(&entry) {
            return false;
        }
        if self.store.entries.contains_key(&pointer) {
            self.retire(pointer);
        }
        if insert(&mut self.store.entries, pointer, entry).is_err() {
            self.store
                .failures
                .fill(Some("naval management receiver allocation failed"));
            return false;
        }
        if !changes::register_force(pointer) {
            self.store
                .failures
                .fill(Some("naval management receiver registration refused"));
            return false;
        }
        true
    }

    pub fn visit(&mut self, visit: engine_native::cfleet::CensusVisit) {
        if !self.observed {
            return;
        }
        match visit {
            engine_native::cfleet::CensusVisit::Country(country) => {
                if matches!(self.store.entries.get(&country.pointer), Some(Entry::Country { country: old, .. }) if *old == country)
                {
                    return;
                }
                let selected = (|| {
                    let production = usize::try_from(field::<u64>(
                        self.memory,
                        country.pointer,
                        ccountry::PRODUCTION_STATUS,
                    )?)
                    .map_err(|_| "naval repair production pointer overflow")?;
                    let navies = *self.navies.get_or_insert_with(|| {
                        engine_native_naval::cstrategic_navy_manager::navies(
                            self.memory,
                            self.base,
                            self.state,
                        )
                    });
                    let at = navies?
                        .element(country.canonical_slot, 8)
                        .ok_or("naval repair country outside navy array")?;
                    let navy = usize::try_from(field::<u64>(self.memory, at, 0)?)
                        .map_err(|_| "naval repair navy pointer overflow")?;
                    Ok::<_, &'static str>(Entry::Country {
                        country,
                        production,
                        navy,
                    })
                })();
                match selected {
                    Ok(
                        entry @ Entry::Country {
                            production, navy, ..
                        },
                    ) => {
                        for pointer in [country.pointer, production, navy] {
                            self.retain(pointer, entry);
                        }
                        self.update(country.pointer, entry, true);
                    }
                    Ok(_) => unreachable!(),
                    Err(reason) => {
                        changes::read_refused(0);
                        self.store.failures[0] = Some(reason);
                        self.retain(
                            country.pointer,
                            Entry::Country {
                                country,
                                production: 0,
                                navy: 0,
                            },
                        );
                    }
                }
            }
            engine_native::cfleet::CensusVisit::Fleet { pointer, handle } => {
                let entry = Entry::Fleet(handle);
                if self.retain(pointer, entry) {
                    self.update(pointer, entry, true);
                }
            }
            engine_native::cfleet::CensusVisit::TaskForce { pointer, handle } => {
                let entry = Entry::Task(handle);
                if self.retain(pointer, entry) {
                    self.update(pointer, entry, true);
                    if let Some(array) = pointer.checked_add(native::REPAIR_CHILDREN) {
                        let entry = Entry::Children {
                            task: pointer,
                            handle,
                        };
                        if self.retain(array, entry) {
                            self.update(array, entry, true);
                        }
                    } else {
                        self.store.failures[6] = Some("naval repair children address overflow");
                    }
                    for (kind, offset) in [(0, native::REQUIREMENTS), (1, native::FULFILLMENT)] {
                        let Some(object) = pointer.checked_add(offset) else {
                            self.store.failures[3] =
                                Some("naval composition object address overflow");
                            continue;
                        };
                        let entry = Entry::Composition {
                            task: pointer,
                            handle,
                            kind,
                        };
                        if self.retain(object, entry) {
                            self.update(object, entry, true);
                        }
                    }
                }
            }
            engine_native::cfleet::CensusVisit::TaskForceFields(_) => {}
        }
    }

    pub fn ship(&mut self, pointer: usize, row: &engine_native::cship::Row) {
        let entry = Entry::Ship(row.id);
        if self.retain(pointer, entry) {
            self.update(pointer, entry, true);
        }
    }

    fn update(&mut self, pointer: usize, entry: Entry, authenticated: bool) {
        let index = match entry {
            Entry::Country { .. } => 0,
            Entry::Fleet(_) => 1,
            Entry::Task(_) => 2,
            Entry::Composition { .. } => 3,
            Entry::Ship(_) => 4,
            Entry::Line(_) => 5,
            Entry::Children { .. } => 6,
        };
        if let Err(reason) = self.read(pointer, entry, authenticated) {
            changes::read_refused(index);
            self.store.failures[index] = Some(reason);
        }
    }

    fn read(
        &mut self,
        pointer: usize,
        entry: Entry,
        authenticated: bool,
    ) -> Result<(), &'static str> {
        match entry {
            Entry::Country {
                country,
                production,
                navy,
            } => {
                if Some(field::<u64>(self.memory, production, 0)?)
                    != engine_sites::at(self.base, engine_native::cproduction_status::VTABLE_RVA)
                        .map(|vtable| vtable as u64)
                    || field::<u64>(
                        self.memory,
                        production,
                        engine_native::cproduction_status::COUNTRY,
                    )? != country.pointer as u64
                {
                    return Err("naval repair production owner identity mismatch");
                }
                engine_native_naval::cstrategic_navy::authenticate(self.memory, self.base, navy)?;
                let (maximum, used) = native::repair_dockyards(self.memory, navy)?;
                let row = NavalRepairCountryRow {
                    country: country.id,
                    max_factories_for_repair: native::max_factories_for_repair(
                        self.memory,
                        production,
                    )?,
                    max_allowed_dockyards_to_repair: maximum,
                    num_used_dockyards: used,
                };
                let changed = insert(&mut self.store.countries, row.country, row)?;
                self.store.changed[0] |= changed;
            }
            Entry::Fleet(handle) => {
                identity(
                    self.memory,
                    self.base,
                    pointer,
                    engine_native::cfleet::VTABLE_RVA,
                    engine_native::cfleet::HANDLE,
                    handle,
                    authenticated,
                )?;
                let row = NavalRepairFleetRow {
                    fleet: handle,
                    automated_homebase: native::automated_homebase(self.memory, pointer)?,
                };
                let changed = insert(&mut self.store.fleets, handle, row)?;
                self.store.changed[1] |= changed;
            }
            Entry::Task(handle) => {
                identity(
                    self.memory,
                    self.base,
                    pointer,
                    engine_native::ctask_force::VTABLE_RVA,
                    engine_native::cunit::HANDLE,
                    handle,
                    authenticated,
                )?;
                let value = native::task_settings(self.memory, self.base, self.state, pointer)?;
                let row = NavalRepairTaskForceRow {
                    task_force: handle,
                    repair_mode: value.repair_mode,
                    repair_split: value.repair_split,
                    repair_target: value.repair_target,
                    auto_reinforcement: value.auto_reinforcement,
                    refit_variant: value.refit_variant,
                    refit_after_repair: value.refit_after_repair,
                    composition_token: value.composition_token,
                    merge_after_repair: value.merge_after_repair,
                };
                let changed = insert(&mut self.store.tasks, handle, row)?;
                self.store.changed[2] |= changed;
            }
            Entry::Composition { task, handle, kind } => {
                identity(
                    self.memory,
                    self.base,
                    task,
                    engine_native::ctask_force::VTABLE_RVA,
                    engine_native::cunit::HANDLE,
                    handle,
                    authenticated,
                )?;
                native::composition(
                    self.memory,
                    self.base,
                    pointer,
                    &mut self.store.composition_scratch,
                )?;
                let mut changed = false;
                for ordinal in 0..self.store.composition_scratch.len() {
                    let value = self.store.composition_scratch[ordinal];
                    let ordinal =
                        u32::try_from(ordinal).map_err(|_| "naval composition ordinal overflow")?;
                    let row = NavalTaskForceCompositionRow {
                        task_force: handle,
                        kind,
                        ordinal,
                        sub_unit: value.sub_unit,
                        role: value.role,
                        definition: value.definition,
                        amount: value.amount,
                    };
                    changed |= insert(&mut self.store.composition, row.key(), row)?;
                }
                let len = self.store.composition_scratch.len();
                let previous = self
                    .store
                    .composition_lengths
                    .get(&(handle, kind))
                    .copied()
                    .unwrap_or(0);
                for ordinal in len..previous {
                    let key =
                        (u128::from(handle) << 40) | (u128::from(kind) << 32) | ordinal as u128;
                    changed |= self.store.composition.remove(&key).is_some();
                }
                insert(&mut self.store.composition_lengths, (handle, kind), len)?;
                self.store.changed[3] |= changed;
            }
            Entry::Ship(handle) => {
                identity(
                    self.memory,
                    self.base,
                    pointer,
                    engine_native::cship::VTABLE_RVA,
                    engine_native::cship::HANDLE,
                    handle,
                    authenticated,
                )?;
                let line = native::ship_refit_line(self.memory, self.base, pointer)?;
                if line == 0 {
                    if let Some(old) = self.store.ships.remove(&handle) {
                        self.store.changed[4] = true;
                        self.release_line(old.line);
                    }
                } else {
                    let old = self.store.ships.get(&handle).copied();
                    let changed = insert(
                        &mut self.store.ships,
                        handle,
                        NavalRefitShipRow { ship: handle, line },
                    )?;
                    self.store.changed[4] |= changed;
                    if let Some(old) = old
                        && old.line != line
                    {
                        self.release_line(old.line);
                    }
                    if old.is_none_or(|old| old.line != line) {
                        if let Some((_, users)) = self.store.line_receivers.get_mut(&line) {
                            *users = users.checked_add(1).ok_or("naval refit demand overflow")?;
                        } else {
                            insert(&mut self.store.line_receivers, line, (0, 1))?;
                        }
                    }
                    if let Err(reason) = self.observe_line(line) {
                        changes::read_refused(5);
                        self.store.failures[5] = Some(reason);
                    }
                }
            }
            Entry::Children { task, handle } => {
                identity(
                    self.memory,
                    self.base,
                    task,
                    engine_native::ctask_force::VTABLE_RVA,
                    engine_native::cunit::HANDLE,
                    handle,
                    authenticated,
                )?;
                native::repair_children(self.memory, pointer, &mut self.store.child_scratch)?;
                let length = self.store.child_scratch.len();
                let mut changed = false;
                for index in 0..length {
                    let ordinal =
                        u32::try_from(index).map_err(|_| "naval repair child ordinal overflow")?;
                    let row = NavalRepairChildRow {
                        task_force: handle,
                        ordinal,
                        child: self.store.child_scratch[index],
                    };
                    changed |= insert(&mut self.store.children, row.key(), row)?;
                }
                let previous = self.store.child_lengths.get(&handle).copied().unwrap_or(0);
                for ordinal in length..previous {
                    changed |= self
                        .store
                        .children
                        .remove(&((u128::from(handle) << 32) | ordinal as u128))
                        .is_some();
                }
                insert(&mut self.store.child_lengths, handle, length)?;
                self.store.changed[6] |= changed;
            }
            Entry::Line(handle) => {
                identity(
                    self.memory,
                    self.base,
                    pointer,
                    engine_native_parts::cship_refit_production_line::VTABLE_RVA,
                    engine_native_parts::cproduction_line::REFERENCE_TYPE,
                    handle,
                    false,
                )?;
                let row = NavalRefitProgressRow {
                    line: handle,
                    progress_raw: field(
                        self.memory,
                        pointer,
                        engine_native_parts::cproduction_line::PRODUCED,
                    )?,
                };
                let changed = insert(&mut self.store.lines, handle, row)?;
                self.store.changed[5] |= changed;
            }
        }
        Ok(())
    }

    fn observe_line(&mut self, handle: u64) -> Result<(), &'static str> {
        let Some(object) =
            engine_native_parts::creference_registry::resolve(self.memory, self.base, handle)?
        else {
            return Ok(());
        };
        self.store
            .line_receivers
            .get_mut(&handle)
            .expect("raw refit demand registered")
            .0 = object;
        let entry = Entry::Line(handle);
        if self.retain(object, entry) {
            self.update(object, entry, false);
        }
        Ok(())
    }

    fn release_line(&mut self, handle: u64) {
        let Some((pointer, users)) = self.store.line_receivers.get_mut(&handle) else {
            return;
        };
        *users -= 1;
        if *users == 0 {
            let pointer = *pointer;
            self.store.line_receivers.remove(&handle);
            self.store.changed[5] |= self.store.lines.remove(&handle).is_some();
            if self.store.entries.get(&pointer) == Some(&Entry::Line(handle)) {
                self.store.entries.remove(&pointer);
            }
        }
    }
    fn retire(&mut self, pointer: usize) {
        let Some(entry) = self.store.entries.remove(&pointer) else {
            return;
        };
        match entry {
            Entry::Country {
                country,
                production,
                navy,
            } => {
                self.store.changed[0] |= self.store.countries.remove(&country.id).is_some();
                for pointer in [country.pointer, production, navy] {
                    self.store.entries.remove(&pointer);
                }
            }
            Entry::Fleet(handle) => {
                self.store.changed[1] |= self.store.fleets.remove(&handle).is_some()
            }
            Entry::Task(handle) => {
                self.store.changed[2] |= self.store.tasks.remove(&handle).is_some();
                for offset in [
                    native::REQUIREMENTS,
                    native::FULFILLMENT,
                    native::REPAIR_CHILDREN,
                ] {
                    if let Some(at) = pointer.checked_add(offset) {
                        self.retire(at);
                    }
                }
            }
            Entry::Composition { handle, kind, .. } => {
                let length = self
                    .store
                    .composition_lengths
                    .remove(&(handle, kind))
                    .unwrap_or(0);
                for ordinal in 0..length {
                    let key =
                        (u128::from(handle) << 40) | (u128::from(kind) << 32) | ordinal as u128;
                    self.store.changed[3] |= self.store.composition.remove(&key).is_some();
                }
            }
            Entry::Ship(handle) => {
                if let Some(old) = self.store.ships.remove(&handle) {
                    self.store.changed[4] = true;
                    self.release_line(old.line);
                }
            }
            Entry::Line(handle) => {
                self.store.changed[5] |= self.store.lines.remove(&handle).is_some();
                if let Some((receiver, _)) = self.store.line_receivers.get_mut(&handle)
                    && *receiver == pointer
                {
                    *receiver = 0;
                }
            }
            Entry::Children { handle, .. } => {
                let length = self.store.child_lengths.remove(&handle).unwrap_or(0);
                for ordinal in 0..length {
                    self.store.changed[6] |= self
                        .store
                        .children
                        .remove(&((u128::from(handle) << 32) | ordinal as u128))
                        .is_some();
                }
            }
        }
    }

    pub fn finish(mut self, parent: engine_native::cfleet::Capture) -> Captured {
        if let Some(reason) = self.failure(parent) {
            return Captured {
                tables: std::array::from_fn(|_| Err(reason)),
            };
        }
        changes::force_demand(self.store.entries.len());
        let out = self.store.publish();
        self.complete = true;
        out
    }

    pub fn finish_owned(
        mut self,
        parent: engine_native::cfleet::Capture,
    ) -> (Captured, Option<Owned>) {
        if let Some(reason) = self.failure(parent) {
            return (
                Captured {
                    tables: std::array::from_fn(|_| Err(reason)),
                },
                None,
            );
        }
        changes::force_demand(self.store.entries.len());
        if !self.store.changed.iter().any(|changed| *changed)
            && self.store.failures.iter().all(Option::is_none)
        {
            self.complete = true;
            return (self.store.snapshots.clone(), None);
        }
        let held = std::mem::take(&mut self.store);
        self.loaned = true;
        (
            Captured::default(),
            Some(Owned {
                store: Some(held),
                id: self.id,
                complete: false,
            }),
        )
    }

    fn failure(&mut self, parent: engine_native::cfleet::Capture) -> Option<&'static str> {
        if !self.observed {
            return Some(changes::UNAVAILABLE);
        }
        if !matches!(parent.fleets, engine_native_memory::walk::Outcome::Rows { .. })
            || !matches!(
                parent.task_forces,
                engine_native_memory::walk::Outcome::Rows { .. }
            )
            || !matches!(parent.ships, engine_native_memory::walk::Outcome::Rows { .. })
        {
            self.store.epoch = None;
            return Some("naval management source census incomplete");
        }
        None
    }
}

impl Store {
    fn publish(&mut self) -> Captured {
        macro_rules! publish {
            ($index:expr, $map:ident, $table:ident) => {
                if let Some(reason) = self.failures[$index] {
                    self.snapshots.tables[$index] = Err(reason);
                } else if self.changed[$index] {
                    let rows = engine_allocation::collect_vec(self.$map.values().copied()).map(
                        |mut rows| {
                            rows.sort_unstable_by_key(RowCodec::key);
                            rows
                        },
                    );
                    self.snapshots.tables[$index] = rows
                        .map(|rows| Arc::new(TableRows::$table(rows)))
                        .map_err(|_| "naval management snapshot allocation failed");
                }
            };
        }
        publish!(0, countries, NavalRepairCountries);
        publish!(1, fleets, NavalRepairFleets);
        publish!(2, tasks, NavalRepairTaskForces);
        publish!(3, composition, NavalTaskForceComposition);
        publish!(4, ships, NavalRefitShips);
        publish!(5, lines, NavalRefitProgress);
        publish!(6, children, NavalRepairChildren);
        self.changed.fill(false);
        self.snapshots.clone()
    }
}
