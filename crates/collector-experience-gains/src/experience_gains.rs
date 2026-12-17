use crate::hook::{Hook, Registers, Tap};
type Clock = engine_native::cgame_state::Clock<u64>;
use engine_events::experience_gain_sites as native;
use engine_native_memory::{Memory, read};
use engine_native::ccountry;
use replay_data::rows::CountryExperienceGainRow;
use std::{
    ops::Range,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicI64, AtomicPtr, AtomicU64, AtomicUsize, Ordering},
    },
};

struct Lanes {
    active: AtomicUsize,
    poisoned: AtomicBool,
    closed: AtomicBool,
    table: AtomicPtr<Table>,
}
impl Lanes {
    const fn new() -> Self {
        Self {
            active: AtomicUsize::new(0),
            poisoned: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            table: AtomicPtr::new(std::ptr::null_mut()),
        }
    }
    fn close(&self) -> bool {
        self.closed.store(true, Ordering::SeqCst);
        self.active.load(Ordering::SeqCst) == 0
    }
    fn open(&self) {
        self.closed.store(false, Ordering::SeqCst);
    }
    fn publish(&self, table: &Table) {
        self.table
            .store(std::ptr::from_ref(table).cast_mut(), Ordering::SeqCst);
    }
    fn record(
        &self,
        memory: &impl Memory,
        base: usize,
        registers: &Registers,
        site: usize,
    ) -> Result<(), &'static str> {
        let source = &native::SITES[site];
        let amount_pointer = if source.air_argument {
            registers.rsi
        } else {
            registers.rdi
        };
        let amount = read::<i64>(memory, amount_pointer)
            .ok_or("experience accepted adjustment unreadable")?;
        if amount <= 0 {
            return Ok(());
        }
        let (owner, _) = native::owner(memory, base, registers.rbx)?;
        if self.closed.load(Ordering::SeqCst) {
            return Err("experience gain writer overlaps drain");
        }
        let table = self.table.load(Ordering::SeqCst);
        if table.is_null() {
            return Err("experience gain storage not prepared");
        }
        // SAFETY: a table is retired only while the gate is closed and freed once every reader that
        // entered before the close has drained; a callback entering later sees the closed gate, or
        // loads the replacement once the gate reopens.
        unsafe { &*table }.add(owner, source.branch, amount)
    }
}
static LIVE: Lanes = Lanes::new();

const VACANT_COUNTRY: u64 = u64::MAX;

struct Slot {
    pointer: AtomicUsize,
    country: AtomicU64,
    gains: [AtomicI64; 3],
}
impl Slot {
    fn vacant() -> Self {
        Self {
            pointer: AtomicUsize::new(0),
            country: AtomicU64::new(VACANT_COUNTRY),
            gains: Default::default(),
        }
    }
}

struct Table {
    slots: Vec<Slot>,
    claims: Vec<AtomicUsize>,
    claimed: AtomicUsize,
}
impl Table {
    fn slots_for(countries: usize) -> Result<usize, &'static str> {
        if countries == 0 {
            return Ok(0);
        }
        countries
            .checked_mul(2)
            .and_then(usize::checked_next_power_of_two)
            .ok_or("experience gain allocation failed")
    }
    fn new(slots: usize) -> Result<Self, &'static str> {
        let failed = |_| "experience gain allocation failed";
        let mut owners = engine_allocation::vec(slots).map_err(failed)?;
        owners.resize_with(slots, Slot::vacant);
        let mut claims = engine_allocation::vec(slots).map_err(failed)?;
        claims.resize_with(slots, AtomicUsize::default);
        Ok(Self {
            slots: owners,
            claims,
            claimed: AtomicUsize::new(0),
        })
    }
    fn bytes(&self) -> u64 {
        crate::raw_memory::vector_bytes(&self.slots) + crate::raw_memory::vector_bytes(&self.claims)
    }
    fn start(&self, owner: native::Owner) -> usize {
        let key = owner.pointer as u64 ^ u64::from(owner.country).rotate_left(32);
        crate::table_hash::slot(key, self.slots.len())
    }
    fn add(&self, owner: native::Owner, branch: usize, amount: i64) -> Result<(), &'static str> {
        if amount <= 0 {
            return Ok(());
        }
        if self.slots.is_empty() {
            return Err("experience gain country storage overflow");
        }
        let country = u64::from(owner.country);
        let mut index = self.start(owner);
        for _ in 0..self.slots.len() {
            let slot = &self.slots[index];
            let pointer = match slot.pointer.compare_exchange(
                0,
                owner.pointer,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    let at = self.claimed.fetch_add(1, Ordering::Relaxed);
                    if let Some(claim) = self.claims.get(at) {
                        claim.store(index, Ordering::Relaxed);
                    }
                    owner.pointer
                }
                Err(current) => current,
            };
            if pointer == owner.pointer {
                let current = match slot.country.compare_exchange(
                    VACANT_COUNTRY,
                    country,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(_) => country,
                    Err(current) => current,
                };
                if current == country {
                    let previous = slot.gains[branch].fetch_add(amount, Ordering::Relaxed);
                    return if previous >= 0 && previous.checked_add(amount).is_some() {
                        Ok(())
                    } else {
                        Err("experience hourly gain overflow")
                    };
                }
            }
            index = (index + 1) & (self.slots.len() - 1);
        }
        Err("experience gain country storage overflow")
    }
    fn get(&self, owner: native::Owner) -> [i64; 3] {
        if self.slots.is_empty() {
            return [0; 3];
        }
        let mut index = self.start(owner);
        for _ in 0..self.slots.len() {
            let slot = &self.slots[index];
            match slot.pointer.load(Ordering::Relaxed) {
                0 => break,
                pointer
                    if pointer == owner.pointer
                        && slot.country.load(Ordering::Relaxed) == u64::from(owner.country) =>
                {
                    return slot
                        .gains
                        .each_ref()
                        .map(|gain| gain.load(Ordering::Relaxed));
                }
                _ => {}
            }
            index = (index + 1) & (self.slots.len() - 1);
        }
        [0; 3]
    }
    fn clear(&self) {
        let claimed = self
            .claimed
            .swap(0, Ordering::Relaxed)
            .min(self.claims.len());
        for claim in &self.claims[..claimed] {
            if let Some(slot) = self.slots.get(claim.load(Ordering::Relaxed)) {
                slot.pointer.store(0, Ordering::Relaxed);
                slot.country.store(VACANT_COUNTRY, Ordering::Relaxed);
                for gain in &slot.gains {
                    gain.store(0, Ordering::Relaxed);
                }
            }
        }
    }
}

struct Store {
    lanes: &'static Lanes,
    table: Option<Box<Table>>,
    offered: Option<Box<Table>>,
    retired: Option<Box<Table>>,
    owners: Vec<Option<native::Owner>>,
    census: usize,
    clock: Option<Clock>,
    world_generation: u64,
    partial: bool,
    discard: bool,
    refusal: Option<&'static str>,
    charge: crate::raw_memory::Charge,
}
impl Default for Store {
    fn default() -> Self {
        Self::on(&LIVE)
    }
}
impl Store {
    fn on(lanes: &'static Lanes) -> Self {
        Self {
            lanes,
            table: None,
            offered: None,
            retired: None,
            owners: Vec::new(),
            census: 0,
            clock: None,
            world_generation: 0,
            partial: false,
            discard: false,
            refusal: None,
            charge: Default::default(),
        }
    }
    fn table_bytes(&self) -> u64 {
        [&self.table, &self.offered, &self.retired]
            .into_iter()
            .flatten()
            .map(|table| table.bytes())
            .sum()
    }
    fn prepare(&mut self, countries: usize) -> Result<(), &'static str> {
        let result = self
            .prepare_owners(countries)
            .and_then(|()| self.prepare_table(countries));
        self.charge.set(crate::raw_memory::Capacity {
            auxiliary_vectors: crate::raw_memory::vector_bytes(&self.owners) + self.table_bytes(),
            ..Default::default()
        });
        result
    }
    fn prepare_owners(&mut self, countries: usize) -> Result<(), &'static str> {
        if self.owners.len() < countries {
            let additional = countries - self.owners.len();
            engine_allocation::reserve_exact(&mut self.owners, additional)
                .map_err(|_| "experience gain allocation failed")?;
            self.owners.resize(countries, None);
        }
        Ok(())
    }
    fn prepare_table(&mut self, countries: usize) -> Result<(), &'static str> {
        drop(self.retired.take());
        let slots = Table::slots_for(countries)?;
        let ready = |table: &Option<Box<Table>>| {
            table
                .as_ref()
                .is_some_and(|table| table.slots.len() >= slots)
        };
        if ready(&self.table) || ready(&self.offered) {
            return Ok(());
        }
        let table = engine_allocation::boxed(Table::new(slots)?)
            .map_err(|_| "experience gain allocation failed")?;
        if self.table.is_none() {
            self.lanes.publish(&table);
            self.table = Some(table);
        } else {
            self.offered = Some(table);
        }
        Ok(())
    }
    fn reset(&mut self) {
        if let Some(table) = &self.table {
            table.clear();
        }
        self.discard = false;
        if self.retired.is_none()
            && let Some(next) = self.offered.take()
        {
            self.lanes.publish(&next);
            self.retired = self.table.replace(next);
        }
    }
    fn boundary(&mut self, clock: Clock) {
        self.partial = self.world_generation != crate::world_lifetime::generation()
            || !self.clock.is_some_and(|previous| {
                previous.hour.checked_add(1) == Some(clock.hour)
                    && previous.campaign_id == clock.campaign_id
                    && previous.play_session_started_at == clock.play_session_started_at
            });
        self.clock = Some(clock);
        self.world_generation = crate::world_lifetime::generation();
        if self.partial {
            self.owners.fill(None);
            self.refusal = None;
            self.discard = true;
            if self.lanes.close() {
                self.reset();
            }
            self.lanes.poisoned.store(false, Ordering::SeqCst);
            self.lanes.open();
        }
    }
    fn snapshot_buffer(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        mut rows: engine_native_memory::walk::Buffer<'_, CountryExperienceGainRow>,
    ) -> Result<usize, &'static str> {
        let countries = ccountry::Reader::new(memory, base, state)?;
        self.census = countries.count() as usize;
        if rows.is_growing() {
            self.prepare_owners(countries.count() as usize)?;
        }
        rows.ensure(countries.count().saturating_sub(1) as usize)?;
        if countries.count() as usize > self.owners.len() {
            return Err("experience gain country identity storage too small");
        }
        self.owners[countries.count() as usize..].fill(None);
        let mut len = 0;
        let mut slot = 1;
        while slot < countries.count() {
            const BATCH: usize = 16;
            let count = (countries.count() - slot).min(BATCH as u32) as usize;
            let mut batch = [None; BATCH];
            let mut addresses = [0; BATCH];
            let mut words = [[0; 4]; BATCH];
            for index in 0..count {
                batch[index] = countries.at(slot + index as u32)?;
                if let Some(country) = batch[index] {
                    addresses[index] = country
                        .pointer
                        .checked_add(ccountry::SURRENDER_TARGET)
                        .ok_or("experience gain country surrender target address overflow")?;
                }
            }
            let mut destinations = words.each_mut().map(|word| word.as_mut_slice());
            for index in 0..BATCH {
                if batch[index].is_none() {
                    destinations[index] = &mut [];
                }
            }
            if memory.copy_scattered(addresses, &mut destinations) != BATCH {
                return Err("experience gain country surrender target unreadable");
            }
            for index in 0..count {
                let previous = &mut self.owners[(slot + index as u32) as usize];
                let Some(country) = batch[index] else {
                    *previous = None;
                    continue;
                };
                if len == rows.len() {
                    return Err("experience gain country census storage too small");
                }
                let instance = u32::from_le_bytes(words[index]);
                let key = native::Owner {
                    pointer: country.pointer,
                    country: country.id,
                };
                let complete = u8::from(!self.partial && *previous == Some(key));
                *previous = Some(key);
                let [army_raw, navy_raw, air_raw] =
                    self.table.as_ref().map_or([0; 3], |table| table.get(key));
                rows[len] = CountryExperienceGainRow {
                    country: country.id,
                    instance,
                    complete,
                    army_raw,
                    navy_raw,
                    air_raw,
                };
                len += 1;
            }
            slot += count as u32;
        }
        Ok(len)
    }

    fn snapshot_interval_buffer(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        rows: engine_native_memory::walk::Buffer<'_, CountryExperienceGainRow>,
        refused: bool,
    ) -> Result<usize, &'static str> {
        if refused {
            self.owners.fill(None);
            self.partial = true;
            self.discard = true;
        }
        let lanes = self.lanes;
        let exclusive = lanes.close();
        let result = (|| {
            if !exclusive {
                return Err("experience gain writer active at drain");
            }
            if self.discard {
                self.reset();
            }
            let len = self.snapshot_buffer(memory, base, state, rows)?;
            if lanes.active.load(Ordering::SeqCst) != 0 || lanes.poisoned.load(Ordering::SeqCst) {
                return Err("experience gain writer overlaps drain");
            }
            Ok(len)
        })();
        if exclusive {
            self.reset();
        } else {
            self.discard = true;
        }
        lanes.open();
        result
    }
}
static STORE: Mutex<Option<Store>> = Mutex::new(None);
static PREPARED: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);
static UNHOOKED: OnceLock<&'static str> = OnceLock::new();
static FIRST_REFUSAL: collector_primitives::first_reason::FirstReason =
    collector_primitives::first_reason::FirstReason::new();
static CALLS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static REFUSALS: AtomicU64 = AtomicU64::new(0);

pub fn active() -> usize {
    LIVE.active.load(Ordering::SeqCst)
}

fn refuse(reason: &'static str) {
    FIRST_REFUSAL.record(reason);
    if let Ok(mut guard) = STORE.try_lock()
        && let Some(store) = guard.as_mut()
    {
        store.refusal.get_or_insert(reason);
    }
    REFUSALS.fetch_add(1, Ordering::Relaxed);
    LIVE.poisoned.store(true, Ordering::SeqCst);
}

fn prepare_store(store: &mut Store, countries: usize) {
    match store.prepare(countries) {
        Ok(()) => {
            PREPARED.fetch_max(countries.saturating_add(1), Ordering::AcqRel);
        }
        Err(reason) => {
            store.refusal.get_or_insert(reason);
            refuse(reason);
        }
    }
}

pub fn prepare(countries: usize) {
    if countries < PREPARED.load(Ordering::Acquire) {
        return;
    }
    let Ok(mut guard) = STORE.try_lock() else {
        return;
    };
    prepare_store(guard.get_or_insert_with(Store::default), countries);
}

pub fn boundary(clock: Option<Clock>) {
    let Some(clock) = clock else {
        lost_drain();
        return;
    };
    let Ok(mut guard) = STORE.try_lock() else {
        lost_drain();
        return;
    };
    let Some(store) = guard.as_mut() else {
        lost_drain();
        return;
    };
    store.boundary(clock);
}

pub fn lost_drain() {
    refuse("experience gain observation lost an hourly interval");
}

unsafe extern "system-unwind" fn observe(registers: &Registers, site: usize) {
    let _timing = crate::hook_timing::enter(crate::hook_timing::Family::ExperienceGains);
    struct Call;
    impl Drop for Call {
        fn drop(&mut self) {
            LIVE.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
    LIVE.active.fetch_add(1, Ordering::SeqCst);
    let _call = Call;
    CALLS[site].fetch_add(1, Ordering::Relaxed);
    if !ENABLED.load(Ordering::SeqCst)
        || crate::world_lifetime::invalidating()
        || LIVE.poisoned.load(Ordering::SeqCst)
        || crate::allocation::failed()
    {
        return;
    }
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    if let Err(reason) = LIVE.record(&memory, BASE.load(Ordering::Relaxed), registers, site) {
        refuse(reason);
    }
}

pub fn drain(
    memory: &impl Memory,
    base: usize,
    state: usize,
    rows: &mut Vec<CountryExperienceGainRow>,
) -> Result<usize, &'static str> {
    if !ENABLED.load(Ordering::SeqCst) || UNHOOKED.get().is_some() {
        return Err("experience gain hooks unavailable");
    }
    let Ok(mut guard) = STORE.try_lock() else {
        lost_drain();
        return Err("experience gain drain overlaps storage preparation");
    };
    let Some(store) = guard.as_mut() else {
        return Err("experience gain storage not prepared");
    };
    let refused = LIVE.poisoned.swap(false, Ordering::SeqCst).then(|| {
        store
            .refusal
            .take()
            .unwrap_or("experience gain observation incomplete")
    });
    let result = store.snapshot_interval_buffer(
        memory,
        base,
        state,
        engine_native_memory::walk::Buffer::Growing(rows),
        refused.is_some(),
    );
    if let Err(reason) = result {
        store.refusal.get_or_insert(reason);
        refuse(reason);
    }
    let census = store.census;
    prepare_store(store, census);
    result.and_then(|len| refused.map_or(Ok(len), Err))
}

fn release(store: &Mutex<Option<Store>>) {
    let store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(store) = &store {
        store
            .lanes
            .table
            .store(std::ptr::null_mut(), Ordering::SeqCst);
        if std::ptr::eq(store.lanes, &raw const LIVE) {
            PREPARED.store(0, Ordering::Release);
        }
    }
    drop(store);
}

pub struct Hooks {
    taps: Vec<Tap>,
    store: &'static Mutex<Option<Store>>,
    publication_attempted: bool,
}
impl Hooks {
    ///
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(_memory: &impl Memory, base: usize) -> Self {
        let result = (|| {
            let mut located = [(0, [0; 16]); native::SITES.len()];
            for (slot, site) in located.iter_mut().zip(&native::SITES) {
                *slot = engine_sites::hook(base, site.rva)
                    .and_then(|code| Ok((code.address, code.sentinel::<16>()?)))
                    .inspect_err(|cause| {
                        crate::hook::installation::refused(
                            crate::hook::installation::Kind::Sentinel,
                            None,
                            cause,
                        )
                    })?;
            }
            BASE.store(base, Ordering::Relaxed);
            located
                .iter()
                .enumerate()
                .map(|(index, &(at, original))| unsafe {
                    Tap::new(at, observe, index, original)
                        .map_err(|_| "experience gain tap construction failed")
                })
                .collect::<Result<Vec<_>, _>>()
        })();
        Self {
            taps: result.unwrap_or_else(|reason| {
                crate::hook::installation::refused(
                    crate::hook::installation::Kind::Construction,
                    None,
                    reason,
                );
                let _ = UNHOOKED.set(reason);
                Vec::new()
            }),
            store: &STORE,
            publication_attempted: false,
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        if !crate::hook::shared::defer_preparation(|| {
            ENABLED.store(false, Ordering::SeqCst);
        }) {
            ENABLED.store(false, Ordering::SeqCst);
        }
        let result = match crate::hook::shared::attach_outcome() {
            Some(outcome) => outcome.map_err(|_| "experience gain hook publication failed")?,
            None => {
                self.publication_attempted |= enabled;
                Hook::set_enabled_iter(
                    self.taps.iter_mut().map(Tap::publication_hook),
                    enabled,
                )
                .map_err(|_| "experience gain hook publication failed")?
            }
        };
        if result {
            ENABLED.store(enabled && !self.taps.is_empty(), Ordering::SeqCst);
        }
        Ok(result)
    }
    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.taps.iter().flat_map(Tap::executable_ranges)
    }
    pub fn release_after_quiet(&mut self) {
        self.publication_attempted = false;
        release(self.store);
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        if !self.publication_attempted {
            release(self.store);
        }
    }
}
