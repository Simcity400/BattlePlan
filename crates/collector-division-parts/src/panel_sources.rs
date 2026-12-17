use crate::clock::qpc;
use collector_observers::division_panel_changes as operands;

mod owned;
mod preparation;
use preparation::NativeReads;

pub const PHASE_NAMES: [&str; 4] = [
    "sources_ordered",
    "sources_prune",
    "sources_variants",
    "sources_publish",
];
use collector_observers::naval_tree_changes as changes;
use collector_projection::certified::{Snapshot, Store as Rows};
use engine_native_memory::{Memory, read};
use engine_native::{carmy::DivisionSeed, carmy_leader, ccountry};
use engine_native_politics::modifier_breakdown;
use replay_data::rows::{DivisionPanelSourceRow, SharedDivisionPanelSourceRow};
use std::sync::{Arc, OnceLock};
type RowSnapshot = Snapshot<SharedDivisionPanelSourceRow>;
type Map<K, V> = std::collections::HashMap<K, V, foldhash::fast::FixedState>;
fn table_bytes<K, V>(capacity: usize) -> usize {
    const GROUP: usize = 16;
    if capacity == 0 {
        return 0;
    }
    let buckets = if capacity < 8 {
        capacity + 1
    } else {
        capacity / 7 * 8
    };
    let align = std::mem::align_of::<(K, V)>().max(GROUP);
    (std::mem::size_of::<(K, V)>() * buckets).next_multiple_of(align) + buckets + GROUP
}
struct Table<K, V> {
    map: Map<K, V>,
    bytes: usize,
}
impl<K, V> Default for Table<K, V> {
    fn default() -> Self {
        Self {
            map: Map::default(),
            bytes: 0,
        }
    }
}
impl<K: Eq + std::hash::Hash, V> Table<K, V> {
    fn put(&mut self, key: K, value: V) {
        match self.map.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut held) => {
                held.insert(value);
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(value);
                self.bytes = self.bytes.max(table_bytes::<K, V>(self.map.capacity()));
            }
        }
    }
    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.map.get_mut(key)
    }
    fn remove(&mut self, key: &K) -> Option<V> {
        self.map.remove(key)
    }
    fn values_mut(&mut self) -> std::collections::hash_map::ValuesMut<'_, K, V> {
        self.map.values_mut()
    }
    fn clear(&mut self) {
        self.map.clear();
    }
}
impl<K, V> std::ops::Deref for Table<K, V> {
    type Target = Map<K, V>;
    fn deref(&self) -> &Map<K, V> {
        &self.map
    }
}
impl<'a, K, V> IntoIterator for &'a Table<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::collections::hash_map::Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.map.iter()
    }
}
const VARIANT_WITHDRAWN: &str = "held variant terrain availability capability expired";
pub struct SourceSnapshot {
    rows: Arc<RowSnapshot>,
    availability: Option<u64>,
    withdrawn: OnceLock<Result<Arc<RowSnapshot>, &'static str>>,
}
impl SourceSnapshot {
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    fn current(&self) -> bool {
        self.availability
            .is_some_and(operands::variant_capability_is_current)
            || !self.rows.has_range(key(3, 0, 0)..key(4, 0, 0))
    }
    fn withdrawn(&self) -> Result<&RowSnapshot, &'static str> {
        self.withdrawn
            .get_or_init(|| {
                let mut rows = Rows::from_snapshot(Arc::clone(&self.rows));
                let mut previous = None;
                let mut failure = None;
                self.rows.visit_range(key(3, 0, 0)..key(4, 0, 0), |row| {
                    if row.node.is_none() || previous == Some(row.owner) {
                        return;
                    }
                    previous = Some(row.owner);
                    operands::refused();
                    let result = (|| {
                        rows.remove_range(owner_range(3, row.owner))?;
                        rows.insert(Arc::new(DivisionPanelSourceRow {
                            kind: 3,
                            owner: row.owner,
                            reason: engine_allocation::copy_vec(VARIANT_WITHDRAWN.as_bytes())
                                .map_err(|_| "variant withdrawal allocation failed")?,
                            ..Default::default()
                        }))
                    })();
                    if let Err(reason) = result {
                        failure = Some(reason);
                    }
                });
                if let Some(reason) = failure {
                    return Err(reason);
                }
                rows.finish()
            })
            .as_ref()
            .map(Arc::as_ref)
            .map_err(|&reason| reason)
    }
    pub fn publish<T>(&self, project: impl Fn(&RowSnapshot) -> T) -> Result<T, &'static str> {
        if !self.current() {
            return Ok(project(self.withdrawn()?));
        }
        let result = project(&self.rows);
        if self.current() {
            Ok(result)
        } else {
            Ok(project(self.withdrawn()?))
        }
    }
}
#[derive(Clone, Copy)]
pub struct Selection {
    country: Option<(u32, Result<engine_native_memory::country_identity::Country, &'static str>)>,
    movement: Option<carmy_leader::MovementPreparation>,
    commander: Option<(usize, Result<u64, &'static str>)>,
    province: Result<usize, &'static str>,
    context: Option<Result<Option<(u32, usize)>, &'static str>>,
    membership: Option<((u64, u64), usize)>,
}

pub struct Preparation {
    memo: carmy_leader::LeaderMemo,
    memo_used: bool,
    countries: Map<u32, Result<engine_native_memory::country_identity::Country, &'static str>>,
    commanders: Map<usize, u64>,
    provinces: Map<usize, Option<(u32, usize)>>,
    route_provinces: Map<u32, usize>,
    route_key: (usize, usize, usize, u32),
    last_country: Option<(u32, Result<engine_native_memory::country_identity::Country, &'static str>)>,
    last_province: Option<(usize, bool, Option<(u32, usize)>)>,
    roster: Option<engine_native_memory::cpdx_array::Array>,
    reads: NativeReads,
    local_province_refusal: bool,
    store_checked: Option<(usize, bool, Option<bool>)>,
}
impl Default for Preparation {
    fn default() -> Self {
        Self {
            memo: carmy_leader::LeaderMemo::vacant(),
            memo_used: false,
            countries: Map::default(),
            commanders: Map::default(),
            provinces: Map::default(),
            route_provinces: Map::default(),
            route_key: (0, 0, 0, 0),
            last_country: None,
            last_province: None,
            roster: None,
            reads: NativeReads::default(),
            local_province_refusal: false,
            store_checked: None,
        }
    }
}
impl Preparation {
    pub fn can_settle_owned(&self) -> bool {
        self.reads.complete
    }
    pub fn has_local_province_refusal(&self) -> bool {
        self.local_province_refusal
    }
    pub fn has_variant(&self, handle: u64, pointer: usize) -> bool {
        self.reads.has_variant(handle, pointer)
    }
    pub fn allocated_bytes(&self) -> usize {
        self.memo.allocated_bytes()
            + self.reads.allocated_bytes()
            + table_bytes::<u32, Result<engine_native_memory::country_identity::Country, &'static str>>(self.countries.capacity())
            + table_bytes::<usize, u64>(self.commanders.capacity())
            + table_bytes::<usize, Option<(u32, usize)>>(self.provinces.capacity())
            + table_bytes::<u32, usize>(self.route_provinces.capacity())
    }
    pub fn begin(&mut self, divisions: usize) -> bool {
        self.begin_part(divisions, true)
    }
    pub fn begin_part(&mut self, divisions: usize, read_dirty: bool) -> bool {
        self.begin_sharded(divisions, read_dirty, (0, 1, 1))
    }
    pub fn begin_sharded(
        &mut self,
        divisions: usize,
        read_dirty: bool,
        dirty_range: (usize, usize, usize),
    ) -> bool {
        self.local_province_refusal = false;
        self.store_checked = None;
        self.last_country = None;
        self.last_province = None;
        if !self.countries.is_empty() {
            self.countries.clear();
        }
        if !self.commanders.is_empty() {
            self.commanders.clear();
        }
        if !self.provinces.is_empty() {
            self.provinces.clear();
        }
        self.roster = None;
        if std::mem::take(&mut self.memo_used) {
            self.memo.clear();
        }
        engine_allocation::advisory(|| {
            engine_allocation::reserve_map(&mut self.countries, divisions.min(8))?;
            self.reads.begin_sharded(divisions, read_dirty, dirty_range)
        })
        .is_ok()
    }
    pub fn capture_dirty(&mut self, memory: &impl Memory, base: usize, store: &Store) {
        self.reads.capture_dirty(memory, base, store);
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        countries: Option<&ccountry::Reader<'_, impl Memory>>,
        store: &Store,
        seed: &DivisionSeed,
    ) -> Selection {
        if countries.is_none() {
            self.reads.incomplete();
        }
        let store_ptr = std::ptr::from_ref::<Store>(store) as usize;
        let (can_settle, admitted) = match self.store_checked {
            Some((ptr, settle, admitted)) if ptr == store_ptr => (settle, admitted),
            _ => {
                let settle = store.can_settle_owned();
                let admitted = store
                    .admitted()
                    .map(|admitted| std::ptr::eq(admitted, store));
                self.store_checked = Some((store_ptr, settle, admitted));
                (settle, admitted)
            }
        };
        let held = match admitted {
            Some(true) => store,
            Some(false) => &FORGOTTEN,
            None => store,
        };
        let country = source_owner(seed).ok().and_then(|owner| {
            countries.map(|countries| {
                let country = if let Some((last_owner, last_country)) = self.last_country
                    && last_owner == owner
                {
                    last_country
                } else if let Some(&country) = self.countries.get(&owner) {
                    self.last_country = Some((owner, country));
                    country
                } else {
                    let country = countries.resolve(owner);
                    if engine_allocation::advisory(|| {
                        engine_allocation::reserve_map(&mut self.countries, 1)
                    })
                    .is_ok()
                    {
                        self.countries.insert(owner, country);
                    }
                    self.last_country = Some((owner, country));
                    country
                };
                (owner, country)
            })
        });
        let led = country.is_some_and(|(_, country)| country.is_ok());
        let movement = (led && seed.selected.is_none()).then(|| {
            if self.memo.capacity() == 0
                && let Ok(memo) =
                    engine_allocation::advisory(|| carmy_leader::LeaderMemo::try_with_capacity(64))
            {
                self.memo = memo;
            }
            self.memo_used = true;
            carmy_leader::MovementPreparation::capture(memory, base, seed, &mut self.memo)
        });
        let commander = match seed.selected {
            Some(selected) => selected
                .leader
                .and_then(Result::ok)
                .filter(|&leader| led && leader != 0)
                .map(|leader| {
                    let handle = selected
                        .handle
                        .ok_or("division source commander identity unreadable");
                    (leader, handle)
                }),
            None => movement
                .and_then(|movement| movement.leader())
                .map(|receiver| {
                    let handle = if !self.commanders.is_empty()
                        && let Some(&handle) = self.commanders.get(&receiver)
                    {
                        Ok(handle)
                    } else {
                        let handle =
                            read::<u64>(memory, receiver + engine_native::cunit_leader::TYPE)
                                .ok_or("division source commander identity unreadable");
                        if let Ok(handle) = handle
                            && engine_allocation::advisory(|| {
                                engine_allocation::reserve_map(&mut self.commanders, 1)
                            })
                            .is_ok()
                        {
                            self.commanders.insert(receiver, handle);
                        }
                        handle
                    };
                    (receiver, handle)
                }),
        };
        {
            if self.roster.is_none()
                && let Some(roster) = state
                    .checked_add(engine_native::cgame_state::PROVINCES)
                    .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, 8))
            {
                let next_key = (base, state, roster.data, roster.count);
                if self.route_key != next_key {
                    self.route_provinces.clear();
                    self.route_key = next_key;
                }
                self.roster = Some(roster);
            }
        }
        let province = engine_native_land::division_panel_operands::selected_province_cached(
            memory,
            &mut self.roster,
            state,
            seed,
            |id, read| {
                if !self.route_provinces.is_empty()
                    && let Some(&province) = self.route_provinces.get(&id)
                {
                    return Ok(province);
                }
                let province = read()?;
                if engine_allocation::advisory(|| {
                    engine_allocation::reserve_map(&mut self.route_provinces, 1)
                })
                .is_ok()
                {
                    self.route_provinces.insert(id, province);
                }
                Ok(province)
            },
        );
        self.local_province_refusal |= province.is_err();
        if let Err(reason) = province {
            let reason = source_owner(seed).err().unwrap_or(reason);
            if !held
                .pools
                .get(&seed.division)
                .is_some_and(|held| held.context_refusal == Some(reason))
            {
                self.reads.incomplete();
            }
        }
        let (context, resolved_context) = match province {
            Ok(province) => {
                if let Some((last_p, in_held, last_ctx)) = self.last_province
                    && last_p == province
                {
                    ((!in_held).then_some(Ok(last_ctx)), last_ctx)
                } else if let Some(&ctx) = held.provinces.get(&province) {
                    self.last_province = Some((province, true, ctx));
                    (None, ctx)
                } else if !self.provinces.is_empty()
                    && let Some(&ctx) = self.provinces.get(&province)
                {
                    self.last_province = Some((province, false, ctx));
                    (Some(Ok(ctx)), ctx)
                } else {
                    let result = engine_native_land::division_panel_operands::province_state(
                        memory, base, province,
                    );
                    if let Ok(ctx) = result {
                        if engine_allocation::advisory(|| {
                            engine_allocation::reserve_map(&mut self.provinces, 1)
                        })
                        .is_ok()
                        {
                            self.provinces.insert(province, ctx);
                        }
                        self.last_province = Some((province, false, ctx));
                    }
                    (Some(result), result.ok().flatten())
                }
            }
            Err(_) => (None, None),
        };
        let mut selection = Selection {
            country,
            movement,
            commander,
            province,
            context,
            membership: None,
        };
        let block = match seed.selected {
            Some(selected) if led => Some(selected.block),
            Some(_) => None,
            None => movement.map(|movement| {
                carmy_leader::movement_block_prepared(
                    memory,
                    base,
                    seed,
                    &mut self.memo,
                    Some(movement),
                )
            }),
        }
        .and_then(|block| match block {
            Ok(block) => block,
            Err(_) => {
                self.reads.incomplete();
                None
            }
        });
        if country.is_some_and(|(_, value)| value.is_err())
            || commander.is_some_and(|(_, value)| value.is_err())
            || context.is_some_and(|value| value.is_err())
        {
            self.reads.incomplete();
        }
        self.reads.capture_checked(
            memory,
            base,
            state,
            held,
            &store.boundary,
            can_settle,
            admitted.is_some(),
            seed,
            selection,
            block,
            resolved_context,
        );
        selection.membership = self.reads.membership_observation;
        selection
    }
}

fn source_owner(seed: &DivisionSeed) -> Result<u32, &'static str> {
    seed.expeditionary_owner
        .filter(|&owner| (owner as i32) > 0)
        .or(seed.roster_owner)
        .ok_or("division source owner unavailable")
}

struct Pool {
    army: usize,
    certificate: Option<(u64, u64)>,
    count: u32,
    variants: Arc<Vec<(u32, u64, usize)>>,
    seen: u64,
    context: Option<(usize, u32, u32)>,
    context_refusal: Option<&'static str>,
    slot: usize,
}
struct Variant {
    refs: usize,
    lifetime: Option<(u64, u64)>,
    pointer: usize,
    certificate: Option<(u64, u64)>,
    count: u32,
    availability: Option<u64>,
    values: Vec<i64>,
}
struct State {
    slot: usize,
    pointer: usize,
    certificate: Option<(u64, u64)>,
    seen: u64,
}
struct Held {
    slot: usize,
    receiver: usize,
    accumulator: usize,
    certificate: Option<(u64, u64)>,
    count: u32,
    seen: u64,
}
pub struct Store {
    roots: Table<(u8, u64), Held>,
    countries: Table<u32, (u64, Result<engine_native_memory::country_identity::Country, &'static str>, bool)>,
    leaders: Table<usize, (u64, u64, u8)>,
    rows: Rows<SharedDivisionPanelSourceRow>,
    turn: u64,
    world_epoch: u64,
    memo: carmy_leader::LeaderMemo,
    capacity: usize,
    pools: Table<u64, Pool>,
    variants: Table<u64, Variant>,
    states: Table<(u32, u32), State>,
    variant_handles: Table<usize, u64>,
    provinces: Table<usize, Option<(u32, usize)>>,
    membership_scratch: Vec<(u32, u64, usize)>,
    membership_changed: bool,
    membership_bytes: usize,
    variant_value_bytes: usize,
    context_changed: bool,
    dirty: Vec<usize>,
    variant_epoch: Option<u64>,
    variant_observation: Option<((u64, u64), u64)>,
    retired: Vec<usize>,
    lifetime_epoch: Option<u64>,
    published: Option<Arc<SourceSnapshot>>,
    phase_ticks: [u64; PHASE_NAMES.len()],
    boundary: owned::Boundary,
    settling_owned: bool,
    settling_availability: Option<u64>,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            roots: Table::default(),
            countries: Table::default(),
            leaders: Table::default(),
            rows: Rows::default(),
            turn: 0,
            world_epoch: 0,
            memo: carmy_leader::LeaderMemo::vacant(),
            capacity: 0,
            pools: Table::default(),
            variants: Table::default(),
            states: Table::default(),
            variant_handles: Table::default(),
            provinces: Table::default(),
            membership_scratch: Vec::new(),
            membership_changed: false,
            membership_bytes: 0,
            variant_value_bytes: 0,
            context_changed: false,
            dirty: Vec::new(),
            variant_epoch: None,
            variant_observation: None,
            retired: Vec::new(),
            lifetime_epoch: None,
            published: None,
            phase_ticks: [0; PHASE_NAMES.len()],
            boundary: Default::default(),
            settling_owned: false,
            settling_availability: None,
        }
    }
}
fn key(kind: u8, owner: u64, ordinal: u32) -> u128 {
    ((kind as u128) << 96) | ((owner as u128) << 32) | ordinal as u128
}
fn owner_range(kind: u8, owner: u64) -> std::ops::Range<u128> {
    let start = key(kind, owner, 0);
    start..start + (1u128 << 32)
}
static FORGOTTEN: std::sync::LazyLock<Store> = std::sync::LazyLock::new(Store::default);
impl Store {
    fn admitted(&self) -> Option<&Store> {
        let world = operands::world_epoch();
        if self.world_epoch == world {
            Some(self)
        } else if self.boundary.active && self.boundary.world_epoch == world {
            Some(&FORGOTTEN)
        } else {
            None
        }
    }
    pub fn forget(&mut self) {
        self.boundary.active = false;
        self.settling_owned = false;
        self.settling_availability = None;
        self.roots.clear();
        self.countries.clear();
        self.leaders.clear();
        self.rows.clear();
        self.memo.clear();
        self.pools.clear();
        self.membership_bytes = 0;
        self.variant_value_bytes = 0;
        self.variants.clear();
        self.states.clear();
        self.variant_handles.clear();
        self.provinces.clear();
        self.variant_epoch = None;
        self.variant_observation = None;
        self.lifetime_epoch = None;
        self.retired.clear();
        self.published = None;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.boundary.allocated_bytes()
            + self.retired.capacity() * std::mem::size_of::<usize>()
            + self.memo.allocated_bytes()
            + self.roots.bytes
            + self.countries.bytes
            + self.leaders.bytes
            + self.pools.bytes
            + self.membership_bytes
            + self.variant_value_bytes
            + self.variants.bytes
            + self.variant_handles.bytes
            + self.states.bytes
            + self.provinces.bytes
            + self.membership_scratch.capacity() * std::mem::size_of::<(u32, u64, usize)>()
            + self.dirty.capacity() * std::mem::size_of::<usize>()
    }
    fn root_prepared(
        &mut self,
        memory: &impl Memory,
        kind: u8,
        owner: u64,
        receiver: usize,
        accumulator: usize,
        reads: Option<&NativeReads>,
    ) -> Result<(), &'static str> {
        if self
            .roots
            .get(&(kind, owner))
            .is_some_and(|held| held.seen == self.turn)
        {
            return Ok(());
        }
        if let Some(held) = self.roots.get_mut(&(kind, owner))
            && let Some(slot) = reads.and_then(|reads| reads.root_slot(kind, owner))
        {
            held.slot = slot;
        }
        let certificate = if self.settling_owned {
            reads.and_then(|reads| reads.root_certificate(kind, owner))
        } else {
            changes::sequence(receiver)
        };
        self.root_with_observation(
            memory,
            kind,
            owner,
            receiver,
            accumulator,
            certificate,
            reads,
        )
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "one root observation names its kind, owner, receiver, accumulator, certificate and reads"
    )]
    fn root_with_observation(
        &mut self,
        memory: &impl Memory,
        kind: u8,
        owner: u64,
        receiver: usize,
        accumulator: usize,
        certificate: Option<(u64, u64)>,
        reads: Option<&NativeReads>,
    ) -> Result<(), &'static str> {
        if self
            .roots
            .get(&(kind, owner))
            .is_some_and(|held| held.seen == self.turn)
        {
            return Ok(());
        }
        if let Some(held) = self.roots.get_mut(&(kind, owner))
            && held.certificate == certificate
            && held.receiver == receiver
            && held.accumulator == accumulator
        {
            held.seen = self.turn;
            return Ok(());
        }
        let old_count = self.roots.get(&(kind, owner)).map_or(0, |held| held.count);
        let mut count = 0;
        let result = (|| {
            certificate.ok_or("division modifier source writer certificate unavailable")?;
            if let Some(observed) =
                reads.and_then(|reads| reads.root(kind, owner, receiver, accumulator, certificate))
            {
                for row in &observed.rows {
                    count = row
                        .ordinal
                        .checked_add(1)
                        .ok_or("division modifier source ordinal overflow")?;
                    self.rows.insert(Arc::clone(row))?;
                }
                return observed.result;
            }
            modifier_breakdown::source_nodes(memory, accumulator, |ordinal, node| {
                count = ordinal
                    .checked_add(1)
                    .ok_or("division modifier source ordinal overflow")?;
                self.rows.insert(Arc::new(DivisionPanelSourceRow {
                    kind,
                    owner,
                    ordinal,
                    node: Some(node),
                    reason: Vec::new(),
                }))
            })
        })();
        if let Err(reason) = result {
            operands::refused();
            self.rows
                .remove_range(key(kind, owner, 1)..key(kind, owner, old_count.max(count).max(1)))?;
            self.refusal_row(
                kind,
                owner,
                reason,
                "division source refusal allocation failed",
            )?;
            count = 1;
        } else if count < old_count {
            self.rows
                .remove_range(key(kind, owner, count)..key(kind, owner, old_count))?;
        }
        self.roots.put(
            (kind, owner),
            Held {
                slot: reads
                    .and_then(|reads| reads.root_slot(kind, owner))
                    .unwrap_or(usize::MAX),
                receiver,
                accumulator,
                certificate,
                count,
                seen: self.turn,
            },
        );
        Ok(())
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        seeds: &[DivisionSeed],
        selected: &mut Vec<(u64, Option<[u64; 3]>)>,
    ) -> Result<Arc<SourceSnapshot>, &'static str> {
        self.capture_prepared(memory, base, state, seeds, selected, |_| None)
    }
    pub fn capture_prepared(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        seeds: &[DivisionSeed],
        selected: &mut Vec<(u64, Option<[u64; 3]>)>,
        prepared: impl Fn(usize) -> Option<Selection>,
    ) -> Result<Arc<SourceSnapshot>, &'static str> {
        self.capture_staged(
            memory,
            base,
            state,
            seeds,
            selected,
            prepared,
            |_| None,
            |_, _| None,
        )
    }
    pub fn phase_ticks(&self) -> [u64; PHASE_NAMES.len()] {
        self.phase_ticks
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "the staged capture takes the seeds, selection, preparation and both read sets separately"
    )]
    pub fn capture_staged<'a>(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        seeds: &[DivisionSeed],
        selected: &mut Vec<(u64, Option<[u64; 3]>)>,
        prepared: impl Fn(usize) -> Option<Selection>,
        reads: impl Fn(usize) -> Option<&'a Preparation>,
        variant_reads: impl Fn(u64, usize) -> Option<&'a Preparation>,
    ) -> Result<Arc<SourceSnapshot>, &'static str> {
        self.capture_boundary();
        let boundary = std::mem::take(&mut self.boundary);
        let result = self.capture_inner(
            memory,
            base,
            state,
            seeds,
            selected,
            prepared,
            reads,
            variant_reads,
            &boundary,
        );
        self.boundary = boundary;
        self.boundary.active = false;
        result
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "the inner capture takes the seeds, selection, preparation, both read sets and the boundary separately"
    )]
    fn capture_inner<'a>(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        seeds: &[DivisionSeed],
        selected: &mut Vec<(u64, Option<[u64; 3]>)>,
        prepared: impl Fn(usize) -> Option<Selection>,
        reads: impl Fn(usize) -> Option<&'a Preparation>,
        variant_reads: impl Fn(u64, usize) -> Option<&'a Preparation>,
        boundary: &owned::Boundary,
    ) -> Result<Arc<SourceSnapshot>, &'static str> {
        self.phase_ticks = [0; PHASE_NAMES.len()];
        let setup = qpc();
        let availability = boundary.availability.unwrap_or(0);
        let world_epoch = boundary.world_epoch;
        if self.world_epoch != world_epoch {
            let settling_owned = self.settling_owned;
            let settling_availability = self.settling_availability;
            self.forget();
            self.settling_owned = settling_owned;
            self.settling_availability = settling_availability;
            self.world_epoch = world_epoch;
        }
        self.turn = self.turn.wrapping_add(1);
        selected.clear();
        engine_allocation::reserve(selected, seeds.len())
            .map_err(|_| "division source selection allocation failed")?;
        if seeds.len() > self.capacity {
            self.memo = carmy_leader::LeaderMemo::try_with_capacity(seeds.len())
                .map_err(|_| "division source memo allocation failed")?;
            self.capacity = seeds.len();
        }
        self.memo.clear();
        self.membership_changed = self.pools.len() != seeds.len();
        self.context_changed = self.membership_changed;
        self.dirty.clear();

        boundary.result?;
        self.retire_from(boundary.lifetime_epoch, &boundary.retired)?;
        engine_allocation::reserve(&mut self.dirty, boundary.dirty.len())
            .map_err(|_| "attrition dirty ranges allocation failed")?;
        self.dirty.extend_from_slice(&boundary.dirty);
        let operand_epoch = boundary.variant_epoch;
        let variant_recovery = self.variant_epoch != operand_epoch;
        self.variant_epoch = operand_epoch;
        let countries = if self.settling_owned {
            None
        } else {
            Some(ccountry::Reader::new(memory, base, state)?)
        };
        let mut roster = None;
        for (index, seed) in seeds.iter().enumerate() {
            let prepared = prepared(index);
            let reads = reads(index).map(|preparation| &preparation.reads);
            let selection = (|| {
                let owner = source_owner(seed)?;
                let (country, root_seen) = match self.countries.get(&owner) {
                    Some(&(turn, country, root_seen)) if turn == self.turn => (country, root_seen),
                    _ => {
                        let country = prepared
                            .and_then(|p| p.country)
                            .filter(|(selected, _)| *selected == owner)
                            .map(|(_, country)| country)
                            .unwrap_or_else(|| {
                                countries
                                    .as_ref()
                                    .ok_or("division source owned selection missing")?
                                    .resolve(owner)
                            });
                        self.countries.put(owner, (self.turn, country, false));
                        (country, false)
                    }
                };
                let country = country?;
                if !root_seen {
                    self.root_prepared(
                        memory,
                        0,
                        country.id as u64,
                        country.pointer,
                        country
                            .pointer
                            .checked_add(engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)
                            .ok_or("division source country overflow")?,
                        reads,
                    )?;
                    if let Some(entry) = self.countries.get_mut(&owner) {
                        entry.2 = true;
                    }
                }
                let selection = (|| {
                    let block = match seed.selected {
                        Some(selected) => selected.block,
                        None => carmy_leader::movement_block_prepared(
                            memory,
                            base,
                            seed,
                            &mut self.memo,
                            prepared.and_then(|p| p.movement),
                        ),
                    };
                    let Some((accumulator, hq)) = block? else {
                        return Ok([country.id as u64, 0, 0]);
                    };
                    let offset = if hq {
                        carmy_leader::SEPARATE_HQ_MOVEMENT_MODIFIER
                    } else {
                        carmy_leader::MOVEMENT_MODIFIER
                    } + carmy_leader::MODIFIER_ACCUMULATOR;
                    let receiver = accumulator
                        .checked_sub(offset)
                        .ok_or("division source commander overflow")?;
                    let kind = if hq { 2 } else { 1 };
                    let kind_bit = 1u8 << kind;
                    let selected_handle = seed.selected.and_then(|selected| selected.handle);
                    let (handle, leader_root_seen) = match self.leaders.get(&receiver) {
                        Some(&(turn, cached, mask))
                            if turn == self.turn
                                && selected_handle.is_none_or(|handle| handle == cached) =>
                        {
                            (cached, mask & kind_bit != 0)
                        }
                        _ => {
                            let handle = match selected_handle {
                                Some(handle) => handle,
                                None => prepared
                                    .and_then(|p| p.commander)
                                    .filter(|(selected, _)| *selected == receiver)
                                    .map(|(_, handle)| handle)
                                    .unwrap_or_else(|| {
                                        read::<u64>(
                                            memory,
                                            receiver + engine_native::cunit_leader::TYPE,
                                        )
                                        .ok_or("division source commander identity unreadable")
                                    })?,
                            };
                            self.leaders.put(receiver, (self.turn, handle, 0));
                            (handle, false)
                        }
                    };
                    if handle as u32 != engine_native::cunit_leader::REFERENCE_TYPE {
                        return Err("division source commander identity mismatch");
                    }
                    if !leader_root_seen {
                        self.root_prepared(memory, kind, handle, receiver, accumulator, reads)?;
                        if let Some(entry) = self.leaders.get_mut(&receiver)
                            && entry.0 == self.turn
                            && entry.1 == handle
                        {
                            entry.2 |= kind_bit;
                        }
                    }
                    Ok::<_, &'static str>([country.id as u64, kind as u64, handle])
                })()
                .unwrap_or([country.id as u64, u64::MAX, 0]);
                Ok::<_, &'static str>(selection)
            })();
            selected.push((seed.division, selection.ok()));
            let selection_failure = selection.err();

            self.membership_prepared(
                memory,
                base,
                seed,
                reads,
                prepared.and_then(|p| p.membership),
                (!self.settling_owned).then_some(&boundary.operands),
            )?;
            let context_result = (|| {
                let province = match prepared {
                    Some(prepared) => prepared.province,
                    None => engine_native_land::division_panel_operands::selected_province_in(
                        memory,
                        &mut roster,
                        state,
                        seed,
                    ),
                }?;
                let current = (
                    province,
                    seed.roster_owner.unwrap_or(0),
                    seed.logical_owner.unwrap_or(0),
                );
                if self
                    .pools
                    .get_mut(&seed.division)
                    .unwrap()
                    .context
                    .replace(current)
                    != Some(current)
                {
                    self.context_changed = true;
                }
                let context = match self.provinces.get(&province) {
                    Some(context) => *context,
                    None => {
                        let context = prepared.and_then(|p| p.context).unwrap_or_else(|| {
                            engine_native_land::division_panel_operands::province_state(
                                memory, base, province,
                            )
                        })?;
                        self.provinces.put(province, context);
                        context
                    }
                };
                if let Some((id, pointer)) = context {
                    if let Some(country) = seed.roster_owner {
                        self.state_prepared(memory, base, state, id, pointer, country, reads)?;
                    }
                    if let Some(country) = seed.logical_owner
                        && Some(country) != seed.roster_owner
                    {
                        self.state_prepared(memory, base, state, id, pointer, country, reads)?;
                    }
                }
                Ok::<_, &'static str>(())
            })();
            let result =
                self.context_refusal(seed.division, selection_failure.or(context_result.err()));
            result?;
        }
        let begin = qpc();
        let result = if self.membership_changed || self.context_changed {
            self.prune()
        } else {
            Ok(())
        };
        self.phase_ticks[1] += qpc().saturating_sub(begin).max(0) as u64;
        result?;
        if variant_recovery {
            self.dirty.clear();
            engine_allocation::reserve(&mut self.dirty, self.variants.len())
                .map_err(|_| "variant certificate recovery allocation failed")?;
            let mut handles = Vec::new();
            engine_allocation::reserve(&mut handles, self.variants.len())
                .map_err(|_| "variant certificate recovery allocation failed")?;
            handles.extend(
                self.variants
                    .iter()
                    .map(|(&handle, held)| (handle, held.pointer)),
            );
            handles.sort_unstable_by_key(|&(handle, _)| handle);
            self.dirty
                .extend(handles.into_iter().map(|(_, pointer)| pointer));
        }
        let variants_begin = qpc();
        for index in 0..self.dirty.len() {
            let pointer = self.dirty[index];
            if let Some(&handle) = self.variant_handles.get(&pointer) {
                let observed = variant_reads(handle, pointer);
                self.variant_prepared(memory, base, handle, pointer, observed.map(|p| &p.reads))?;
            }
        }

        self.phase_ticks[2] = qpc().saturating_sub(variants_begin).max(0) as u64;
        let begin = qpc();
        operands::demand(self.pools.len(), self.variants.len(), self.states.len());
        changes::division_trees(self.roots.len());
        let mut gone = Vec::new();
        for (&identity, held) in &self.roots {
            if held.seen != self.turn {
                engine_allocation::reserve(&mut gone, 1)
                    .map_err(|_| "division source removal allocation failed")?;
                gone.push(identity);
            }
        }
        gone.sort_unstable();
        for (kind, owner) in gone {
            let held = self.roots.remove(&(kind, owner)).unwrap();
            self.rows
                .remove_range(key(kind, owner, 0)..key(kind, owner, held.count))?;
        }
        self.phase_ticks[1] += qpc().saturating_sub(begin).max(0) as u64;
        let begin = qpc();
        let result = (|| {
            let rows = self.rows.finish()?;
            let availability = Some(availability);
            if let Some(held) = &self.published
                && Arc::ptr_eq(&held.rows, &rows)
                && held.availability == availability
            {
                return Ok(Arc::clone(held));
            }
            let snapshot = Arc::new(SourceSnapshot {
                rows,
                availability,
                withdrawn: OnceLock::new(),
            });
            self.published = Some(Arc::clone(&snapshot));
            Ok(snapshot)
        })();
        let finished = qpc();
        self.phase_ticks[3] += finished.saturating_sub(begin).max(0) as u64;
        self.phase_ticks[0] = (finished.saturating_sub(setup).max(0) as u64)
            .saturating_sub(self.phase_ticks[1..].iter().sum());
        if result.is_ok() {
            self.variant_observation = boundary.stamp;
        }
        result
    }
    fn retire_from(&mut self, epoch: Option<u64>, retired: &[usize]) -> Result<(), &'static str> {
        let recovery = self.lifetime_epoch != epoch;
        self.lifetime_epoch = epoch;
        if recovery || !retired.is_empty() {
            for held in self.pools.values_mut() {
                if recovery
                    || held
                        .variants
                        .iter()
                        .any(|&(_, _, pointer)| retired.binary_search(&pointer).is_ok())
                {
                    held.certificate = None;
                }
            }
        }
        Ok(())
    }
    fn context_refusal(
        &mut self,
        division: u64,
        reason: Option<&'static str>,
    ) -> Result<(), &'static str> {
        if self.pools[&division].context_refusal == reason {
            return Ok(());
        }
        if let Some(reason) = reason {
            self.refusal(6, division, reason)?;
        } else {
            self.rows
                .remove_range(key(6, division, 0)..key(6, division, 1))?;
        }
        self.pools.get_mut(&division).unwrap().context_refusal = reason;
        Ok(())
    }
    fn refusal(&mut self, kind: u8, owner: u64, reason: &'static str) -> Result<(), &'static str> {
        if self
            .rows
            .get(key(kind, owner, 0))
            .is_some_and(|row| row.node.is_none() && row.reason == reason.as_bytes())
        {
            return Ok(());
        }
        operands::refused();
        self.refusal_row(
            kind,
            owner,
            reason,
            "division operand refusal allocation failed",
        )
    }
    fn refusal_row(
        &mut self,
        kind: u8,
        owner: u64,
        reason: &'static str,
        allocation_failure: &'static str,
    ) -> Result<(), &'static str> {
        if self
            .rows
            .get(key(kind, owner, 0))
            .is_some_and(|row| row.node.is_none() && row.reason == reason.as_bytes())
        {
            return Ok(());
        }
        self.rows.insert(Arc::new(DivisionPanelSourceRow {
            kind,
            owner,
            reason: engine_allocation::copy_vec(reason.as_bytes())
                .map_err(|_| allocation_failure)?,
            ..Default::default()
        }))
    }
    fn operand(
        &mut self,
        kind: u8,
        owner: u64,
        ordinal: u32,
        values: Vec<game_base::modifier_breakdown::SourceValue>,
    ) -> Result<(), &'static str> {
        self.rows.insert(Arc::new(DivisionPanelSourceRow {
            kind,
            owner,
            ordinal,
            node: Some(game_base::modifier_breakdown::SourceNode {
                children: 0,
                name: Vec::new(),
                values,
            }),
            reason: Vec::new(),
        }))
    }
    fn terrain_operand(&mut self, owner: u64, ordinal: u32, raw: i64) -> Result<(), &'static str> {
        let value = game_base::modifier_breakdown::SourceValue { key: 0, raw };
        if self.rows.get(key(3, owner, ordinal)).is_some_and(|row| {
            row.reason.is_empty()
                && row.node.as_ref().is_some_and(|node| {
                    node.children == 0
                        && node.name.is_empty()
                        && node.values.as_slice() == std::slice::from_ref(&value)
                })
        }) {
            return Ok(());
        }
        self.operand(3, owner, ordinal, vec![value])
    }
    fn variant_prepared(
        &mut self,
        memory: &impl Memory,
        base: usize,
        handle: u64,
        pointer: usize,
        reads: Option<&NativeReads>,
    ) -> Result<(), &'static str> {
        self.variant_observed(memory, base, handle, pointer, reads)
    }
    fn variant_observed(
        &mut self,
        memory: &impl Memory,
        base: usize,
        handle: u64,
        pointer: usize,
        reads: Option<&NativeReads>,
    ) -> Result<(), &'static str> {
        let availability = if self.settling_owned {
            self.settling_availability
        } else {
            operands::variant_capability()
        };
        let certificate = if self.settling_owned {
            reads.and_then(|reads| reads.variant_certificate(handle, pointer))
        } else {
            operands::variant_sequence(pointer)
        };
        if let Some(held) = self.variants.get(&handle)
            && held.certificate == certificate
            && held.pointer == pointer
            && held.availability == availability
            && (self.settling_owned
                || availability.is_some_and(operands::variant_capability_is_current)
                || self
                    .rows
                    .get(key(3, handle, 0))
                    .is_some_and(|row| row.node.is_none()))
        {
            return Ok(());
        }
        let (old, mut cached_values) = match self.variants.get_mut(&handle) {
            Some(held) => {
                let values = std::mem::take(&mut held.values);
                self.variant_value_bytes = self
                    .variant_value_bytes
                    .saturating_sub(values.capacity() * std::mem::size_of::<i64>());
                (held.count, values)
            }
            None => (0, Vec::new()),
        };
        let mut next_values = Vec::new();
        let result = (|| {
            certificate.ok_or("held variant terrain writer certificate unavailable")?;
            let result = if let Some(observed) = reads.and_then(|reads| {
                reads.variant_observed(
                    handle,
                    pointer,
                    certificate,
                    availability,
                    self.settling_owned,
                )
            }) {
                let same = observed.result.is_ok()
                    && cached_values.len() == observed.values.len()
                    && cached_values.as_slice() == observed.values.as_slice();
                if same {
                    next_values = std::mem::take(&mut cached_values);
                } else {
                    for (ordinal, &raw) in observed.values.iter().enumerate() {
                        if cached_values.get(ordinal).copied() != Some(raw) {
                            self.terrain_operand(handle, ordinal as u32, raw)?;
                        }
                    }
                    if observed.result.is_ok() {
                        cached_values.clear();
                        if engine_allocation::advisory(|| {
                            engine_allocation::reserve(&mut cached_values, observed.values.len())
                        })
                        .is_ok()
                        {
                            cached_values.extend_from_slice(&observed.values);
                            next_values = std::mem::take(&mut cached_values);
                        }
                    }
                }
                observed.result
            } else {
                let mut seen = 0_usize;
                let mut record_ok = true;
                let res = engine_native_land::division_panel_operands::terrain(
                    memory,
                    base,
                    pointer,
                    handle,
                    |ordinal, raw| {
                        let ordinal = ordinal as usize;
                        if cached_values.get(ordinal).copied() != Some(raw) {
                            self.terrain_operand(handle, ordinal as u32, raw)?;
                        }
                        if record_ok {
                            if ordinal == seen {
                                if ordinal < cached_values.len() {
                                    cached_values[ordinal] = raw;
                                    seen += 1;
                                } else if cached_values.len() < cached_values.capacity()
                                    || engine_allocation::advisory(|| {
                                        engine_allocation::reserve(&mut cached_values, 1)
                                    })
                                    .is_ok()
                                {
                                    cached_values.push(raw);
                                    seen += 1;
                                } else {
                                    record_ok = false;
                                }
                            } else {
                                record_ok = false;
                            }
                        }
                        Ok(())
                    },
                );
                if res.is_ok() && record_ok {
                    cached_values.truncate(seen);
                    next_values = std::mem::take(&mut cached_values);
                }
                res
            };
            result.and_then(|count| {
                if self.settling_owned
                    || (availability.is_some_and(operands::variant_capability_is_current)
                        && operands::variant_sequence(pointer) == certificate)
                {
                    Ok(count)
                } else {
                    Err(VARIANT_WITHDRAWN)
                }
            })
        })();
        let count = match result {
            Ok(count) => {
                if count < old {
                    self.rows
                        .remove_range(key(3, handle, count)..key(3, handle, old))?;
                }
                count
            }
            Err(reason) => {
                next_values.clear();
                operands::refused();
                self.rows
                    .remove_range(key(3, handle, 1)..owner_range(3, handle).end)?;
                self.refusal_row(3, handle, reason, "attrition refusal allocation failed")?;
                1
            }
        };
        if let Some(old) = self.variants.get(&handle)
            && old.pointer != pointer
            && self.variant_handles.get(&old.pointer) == Some(&handle)
        {
            self.variant_handles.remove(&old.pointer);
        }
        self.variant_handles.put(pointer, handle);
        self.variant_value_bytes = self
            .variant_value_bytes
            .saturating_add(next_values.capacity() * std::mem::size_of::<i64>());
        self.variants.put(
            handle,
            Variant {
                refs: self.variants.get(&handle).map_or(0, |held| held.refs),
                lifetime: if self.settling_owned {
                    reads.and_then(|reads| reads.variant_lifetime(handle, pointer))
                } else {
                    operands::observed_lifetime_sequence(pointer)
                },
                pointer,
                certificate,
                count,
                availability,
                values: next_values,
            },
        );
        Ok(())
    }
    fn membership_prepared(
        &mut self,
        memory: &impl Memory,
        base: usize,
        seed: &DivisionSeed,
        reads: Option<&NativeReads>,
        observation: Option<((u64, u64), usize)>,
        quiet: Option<&crate::observations::Taken>,
    ) -> Result<(), &'static str> {
        let pool = seed
            .pointer
            .checked_add(engine_native::carmy::EQUIPMENT_POOL)
            .ok_or("attrition pool overflow")?;
        let certificate = if self.settling_owned {
            observation.map(|(certificate, _)| certificate)
        } else {
            match self.pools.get_mut(&seed.division) {
                Some(held)
                    if held.army == seed.pointer
                        && held
                            .certificate
                            .is_some_and(|cert| quiet.is_some_and(|quiet| quiet.quiet(pool, cert.0))) =>
                {
                    held.seen = self.turn;
                    if let Some((_, slot)) = observation {
                        held.slot = slot;
                    }
                    return Ok(());
                }
                _ => operands::sequence(pool),
            }
        };
        if let Some(held) = self.pools.get_mut(&seed.division)
            && held.certificate == certificate
            && held.army == seed.pointer
        {
            held.seen = self.turn;
            if let Some((_, slot)) = observation {
                held.slot = slot;
            }
            return Ok(());
        }
        let old_count = self.pools.get(&seed.division).map_or(0, |held| held.count);
        self.membership_scratch.clear();
        let result = (|| {
            certificate.ok_or("held variant membership writer certificate unavailable")?;
            let scratch = &mut self.membership_scratch;
            if let Some(observed) = reads.and_then(|reads| reads.membership(seed, certificate)) {
                engine_allocation::reserve(scratch, observed.variants.len())
                    .map_err(|_| "attrition membership scratch allocation failed")?;
                scratch.extend_from_slice(&observed.variants);
                return observed.result;
            }
            let count = engine_native_land::division_panel_operands::held_variants(
                memory,
                base,
                seed,
                |entry| {
                    engine_allocation::reserve(scratch, 1)
                        .map_err(|_| "attrition membership scratch allocation failed")?;
                    scratch.push((
                        entry.source_ordinal,
                        entry.variant_handle,
                        entry.variant_pointer,
                    ));
                    Ok(())
                },
            )?;
            Ok::<_, &'static str>(count + 1)
        })();
        if let (Ok(count), Some(held)) = (result, self.pools.get_mut(&seed.division))
            && held.army == seed.pointer
            && self
                .rows
                .get(key(5, seed.division, 0))
                .is_some_and(|summary| summary.node.is_some())
            && held.variants.as_ref() == &self.membership_scratch
        {
            held.certificate = certificate;
            held.count = count;
            held.seen = self.turn;
            return Ok(());
        }
        self.membership_changed = true;
        let mut scratch = std::mem::take(&mut self.membership_scratch);
        let count = match result {
            Ok(count) => {
                let mut current = scratch.iter().peekable();
                for ordinal in 0..old_count.max(count) {
                    if ordinal == 0 {
                        self.operand(5, seed.division, 0, Vec::new())?;
                    } else if current.peek().is_some_and(|(at, _, _)| *at + 1 == ordinal) {
                        let (_, handle, _) = current.next().unwrap();
                        self.operand(
                            5,
                            seed.division,
                            ordinal,
                            vec![game_base::modifier_breakdown::SourceValue {
                                key: 0,
                                raw: *handle as i64,
                            }],
                        )?;
                    } else {
                        self.rows.remove_range(
                            key(5, seed.division, ordinal)..key(5, seed.division, ordinal + 1),
                        )?;
                    }
                }
                for &(_, handle, pointer) in &scratch {
                    self.variant_prepared(memory, base, handle, pointer, reads)?;
                }
                count
            }
            Err(reason) => {
                operands::refused();
                scratch.clear();
                self.rows.remove_range(
                    key(5, seed.division, 1)..key(5, seed.division, old_count.max(1)),
                )?;
                self.refusal_row(
                    5,
                    seed.division,
                    reason,
                    "attrition refusal allocation failed",
                )?;
                1
            }
        };
        if let Some(old) = self.pools.get(&seed.division) {
            for (_, handle, _) in old.variants.iter() {
                if let Some(held) = self.variants.get_mut(handle) {
                    held.refs = held.refs.saturating_sub(1);
                }
            }
        }
        for (_, handle, _) in &scratch {
            if let Some(held) = self.variants.get_mut(handle) {
                held.refs += 1;
            }
        }
        let variants = match self.pools.get(&seed.division) {
            Some(held) if held.variants.as_ref() == &scratch => Arc::clone(&held.variants),
            _ => Arc::new(
                engine_allocation::copy_vec(&scratch)
                    .map_err(|_| "attrition membership ownership allocation failed")?,
            ),
        };
        self.membership_bytes = self.membership_bytes.saturating_sub(
            self.pools.get(&seed.division).map_or(0, |held| {
                held.variants.capacity() * std::mem::size_of::<(u32, u64, usize)>()
            }),
        ) + variants.capacity() * std::mem::size_of::<(u32, u64, usize)>();
        scratch.clear();
        self.membership_scratch = scratch;
        let previous = self.pools.get(&seed.division);
        let context = previous.and_then(|held| held.context);
        let context_refusal = previous.and_then(|held| held.context_refusal);
        self.pools.put(
            seed.division,
            Pool {
                army: seed.pointer,
                certificate,
                count,
                variants,
                seen: self.turn,
                context,
                context_refusal,
                slot: observation.map_or(usize::MAX, |(_, slot)| slot),
            },
        );
        Ok(())
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "one state preparation names its id, pointer, country and reads beside the read operands"
    )]
    fn state_prepared(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        id: u32,
        pointer: usize,
        country: u32,
        reads: Option<&NativeReads>,
    ) -> Result<(), &'static str> {
        let certificate = if self.settling_owned {
            reads.and_then(|reads| reads.state_certificate(id, country))
        } else {
            operands::state_sequence(id)
        };
        if let Some(held) = self.states.get_mut(&(id, country))
            && held.certificate == certificate
            && held.pointer == pointer
        {
            held.seen = self.turn;
            if let Some(slot) = reads.and_then(|reads| reads.state_slot(id, country)) {
                held.slot = slot;
            }
            return Ok(());
        }
        let owner = ((id as u64) << 32) | country as u64;
        let result = (|| {
            certificate.ok_or("state attrition writer certificate unavailable")?;
            let mut values = Vec::new();
            let observed = reads.and_then(|reads| reads.state(id, pointer, country, certificate));
            for (index, key) in [
                engine_executable::modifier_keys::ATTRITION,
                engine_executable::modifier_keys::ATTRITION_FOR_CONTROLLER,
                engine_executable::modifier_keys::ENEMY_ATTRITION,
            ]
            .into_iter()
            .enumerate()
            {
                let raw = match observed {
                    Some(observed) => observed.values[index],
                    None => engine_native::cstate::movement_modifier(
                        memory, base, game_state, pointer, country, key,
                    ),
                }?;
                engine_allocation::reserve(&mut values, 1)
                    .map_err(|_| "state attrition allocation failed")?;
                values.push(game_base::modifier_breakdown::SourceValue { key, raw });
            }
            self.operand(4, owner, 0, values)
        })();
        if let Err(reason) = result {
            operands::refused();
            self.refusal_row(
                4,
                owner,
                reason,
                "state attrition refusal allocation failed",
            )?;
        }
        self.states.put(
            (id, country),
            State {
                slot: reads
                    .and_then(|reads| reads.state_slot(id, country))
                    .unwrap_or(usize::MAX),
                pointer,
                certificate,
                seen: self.turn,
            },
        );
        Ok(())
    }
    fn prune(&mut self) -> Result<(), &'static str> {
        let mut gone = Vec::new();
        for (&division, held) in &self.pools {
            if held.seen != self.turn {
                engine_allocation::reserve(&mut gone, 1)
                    .map_err(|_| "attrition membership removal allocation failed")?;
                gone.push(division);
            }
        }
        gone.sort_unstable();
        for division in gone {
            let pool = self.pools.remove(&division).unwrap();
            self.membership_bytes = self.membership_bytes.saturating_sub(
                pool.variants.capacity() * std::mem::size_of::<(u32, u64, usize)>(),
            );
            self.rows
                .remove_range(key(6, division, 0)..key(6, division, 1))?;
            self.rows
                .remove_range(key(5, division, 0)..key(5, division, pool.count))?;
            for (_, handle, _) in pool.variants.iter() {
                if let Some(held) = self.variants.get_mut(handle) {
                    held.refs = held.refs.saturating_sub(1);
                }
            }
        }
        let mut gone = Vec::new();
        for (&handle, held) in &self.variants {
            if held.refs == 0 {
                engine_allocation::reserve(&mut gone, 1)
                    .map_err(|_| "attrition variant removal allocation failed")?;
                gone.push(handle);
            }
        }
        gone.sort_unstable();
        for handle in gone {
            let held = self.variants.remove(&handle).unwrap();
            self.variant_value_bytes = self
                .variant_value_bytes
                .saturating_sub(held.values.capacity() * std::mem::size_of::<i64>());
            if self.variant_handles.get(&held.pointer) == Some(&handle) {
                self.variant_handles.remove(&held.pointer);
            }
            self.rows
                .remove_range(key(3, handle, 0)..key(3, handle, held.count))?;
        }
        let mut gone = Vec::new();
        for (&identity, held) in &self.states {
            if held.seen != self.turn {
                engine_allocation::reserve(&mut gone, 1)
                    .map_err(|_| "attrition context removal allocation failed")?;
                gone.push(identity);
            }
        }
        gone.sort_unstable();
        for (id, country) in gone {
            self.states.remove(&(id, country));
            let owner = ((id as u64) << 32) | country as u64;
            self.rows.remove_range(key(4, owner, 0)..key(4, owner, 1))?;
        }
        Ok(())
    }
}
