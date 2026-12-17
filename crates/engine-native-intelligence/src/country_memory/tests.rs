use std::cell::Cell;

use super::*;
use engine_native::cgame_state;
use engine_native_memory::{read, walk::Outcome};

#[test]
fn reserved_observation_does_not_preauthenticate_unrelated_positive_objects() {
    let source = Synthetic::countries();
    source.put(0x1500, &0x2800_u64.to_le_bytes());
    source.put(0x2800, &(ccountry::VTABLE_RVA.0 as u64).to_le_bytes());
    source.put(0x2800 + ccountry::ID, &0_u32.to_le_bytes());
    let reader = ccountry::Reader::new(&source, 0, 0x1000).unwrap();
    assert!(reader.at(1).unwrap().is_some());
    assert!(
        !source
            .observations
            .borrow()
            .iter()
            .any(|(address, _)| matches!(*address, 0x1500 | 0x2800 | 0x2808))
    );
    assert!(reader.reserved().is_ok());

    source.put(0x2000 + ccountry::ID, &0_u32.to_le_bytes());
    source.observations.borrow_mut().clear();
    assert_eq!(reader.at(1), Err("country id is zero"));
    assert_eq!(
        &*source.observations.borrow(),
        &[(0x1508, 8), (0x2000, 8), (0x2008, 4)]
    );
    source.put(0x1508, &0x2800_u64.to_le_bytes());
    source.observations.borrow_mut().clear();
    assert_eq!(reader.at(1), Ok(None));
    assert_eq!(&*source.observations.borrow(), &[(0x1508, 8)]);
}

#[test]
fn shared_snapshot_refuses_reseed_while_leased_without_reading_or_mutating() {
    let source = Synthetic::countries();
    let mut owner = engine_allocation::shared(Cache::with_capacity(64)).unwrap();
    let first = Cache::prepare_shared(&mut owner, &source, 0, 0x1000).unwrap();
    let initial = shared_walks(&first.view(&source));
    source.observations.borrow_mut().clear();
    let worker = first.clone();
    assert_eq!(
        Cache::prepare_shared(&mut owner, &source, 0, 0x1000).err(),
        Some("country snapshot still leased by a reader")
    );
    assert!(source.observations.borrow().is_empty());
    assert_eq!(shared_walks(&worker.view(&source)), initial);
    drop(worker);
    drop(first);
    let next = Cache::prepare_shared(&mut owner, &source, 0, 0x1000).unwrap();
    assert_eq!(shared_walks(&next.view(&source)), initial);
}

#[test]
fn roster_view_keeps_scoped_authentication_and_fresh_faulted_byte_reads() {
    let source = Synthetic::countries();
    let expected = shared_walks(&source);
    let mut cache = Cache::with_capacity(64);
    cache.prepare(&source, 0, 0x1000);
    let memory = cache.roster_view(&source);
    assert_eq!(shared_walks(&memory), expected);
    assert!(memory.authenticated_countries(0, 0x1000).is_some());
    assert!(memory.authenticated_countries(1, 0x1000).is_none());
    assert!(memory.authenticated_countries(0, 0x1100).is_none());

    let identity = 0x2000 + ccountry::ID;
    source.put(identity, &99_u32.to_le_bytes());
    let scalar_before = source.scalar_reads.get();
    assert_eq!(read::<u32>(&memory, identity), Some(99));
    assert_eq!(source.scalar_reads.get(), scalar_before + 1);
    assert_eq!(read::<u32>(&cache.view(&source), identity), Some(7));
    assert_eq!(source.scalar_reads.get(), scalar_before + 1);
    source.fault.set(Some(identity));
    assert_eq!(read::<u32>(&memory, identity), None);
    assert_eq!(source.scalar_reads.get(), scalar_before + 2);
    for prefetched in [false, true] {
        let mut first = [0; 8];
        let mut failed = [0x55; 4];
        let mut later = [0x66; 4];
        let addresses = [0x2000, identity, 0x2000 + ccountry::COMMAND_POWER];
        let mut destinations: [&mut [u8]; 3] = [&mut first, &mut failed, &mut later];
        let completed = if prefetched {
            memory.copy_scattered_prefetched(addresses, &mut destinations)
        } else {
            memory.copy_scattered(addresses, &mut destinations)
        };
        assert_eq!(completed, 1);
        assert_eq!(first, (ccountry::VTABLE_RVA.0 as u64).to_le_bytes());
        assert_eq!(failed, [0x7e, 0x55, 0x55, 0x55]);
        assert_eq!(later, [0x66; 4]);
    }
    source.fault.set(None);
    source.fault.set(Some(0x1000 + cgame_state::COUNTRIES));
    cache.prepare(&source, 0, 0x1000);
    assert!(
        cache
            .roster_view(&source)
            .authenticated_countries(0, 0x1000)
            .is_none()
    );
}

#[test]
fn front_filter_collision_never_serves_wrong_bytes_or_masks_source_failure() {
    let source = Synthetic::countries();
    let mut cache = Cache::with_capacity(64);
    cache.status = SeedStatus::Ready;
    let bytes = (ccountry::VTABLE_RVA.0 as u64).to_le_bytes();
    cache.observe(0x2000, &bytes);
    let key = cache.front_filter_bit(0x2000, 8);
    let collision = (1..=(cache.filter_mask + 1) * 8)
        .find(|&address| address != 0x2000 && cache.front_filter_bit(address, 8) == key)
        .expect("finite bitmap permits collisions");
    assert!(cache.find(collision, 8).is_none());
    source.fault.set(Some(collision));
    let memory = CountryMemory::<_> {
        source: &source,
        cache: &cache,
    };
    let mut output = [0; 8];
    assert!(!memory.copy(collision, &mut output));
    assert_eq!(source.observations.borrow().last(), Some(&(collision, 8)));

    let mut changed = bytes;
    changed[0] ^= 1;
    cache.observe(0x2000, &changed);
    assert!(matches!(cache.status, SeedStatus::Unavailable { .. }));
    assert!(cache.find(0x2000, 8).is_none());
}

struct Synthetic {
    bytes: RefCell<Vec<u8>>,
    fault: Cell<Option<usize>>,
    guards: Cell<usize>,
    scalar_reads: Cell<usize>,
    id_reads: Cell<usize>,
    change_id_during_seed: Cell<bool>,
    observations: RefCell<Vec<(usize, usize)>>,
}

impl Synthetic {
    fn countries() -> Self {
        let memory = Self {
            bytes: RefCell::new(vec![0; 0x3000]),
            fault: Cell::new(None),
            guards: Cell::new(0),
            scalar_reads: Cell::new(0),
            id_reads: Cell::new(0),
            change_id_during_seed: Cell::new(false),
            observations: RefCell::new(Vec::new()),
        };
        for (offset, pointer, count) in [
            (cgame_state::COUNTRIES, 0x1500_u64, 4_u32),
            (cgame_state::COUNTRY_LINKS, 0x1700, 8),
        ] {
            memory.put(0x1000 + offset, &pointer.to_le_bytes());
            memory.put(0x1000 + offset + 8, &count.to_le_bytes());
            memory.put(0x1000 + offset + 12, &count.to_le_bytes());
        }
        for slot in [1, 2] {
            memory.put(0x1500 + slot * 8, &0x2000_u64.to_le_bytes());
        }
        for link in [1, 2, 7] {
            memory.put(0x1700 + link * 4, &1_u32.to_le_bytes());
        }
        memory.put(0x2000, &(ccountry::VTABLE_RVA.0 as u64).to_le_bytes());
        memory.put(0x2000 + ccountry::ID, &7_u32.to_le_bytes());
        memory.put(0x2000 + ccountry::COMMAND_POWER, &11_i64.to_le_bytes());
        memory
    }

    fn put(&self, address: usize, value: &[u8]) {
        let start = address - 0x1000;
        self.bytes.borrow_mut()[start..start + value.len()].copy_from_slice(value);
    }

    fn copy_source(&self, address: usize, destination: &mut [u8]) -> bool {
        self.observations
            .borrow_mut()
            .push((address, destination.len()));
        if self
            .fault
            .get()
            .is_some_and(|fault| (address..address + destination.len()).contains(&fault))
        {
            destination[0] = 0x7e;
            return false;
        }
        if address == 0x2000 + ccountry::ID && destination.len() == 4 {
            self.id_reads.set(self.id_reads.get() + 1);
            if self.change_id_during_seed.get() && self.id_reads.get() == 2 {
                self.put(address, &2_u32.to_le_bytes());
            }
        }
        engine_native_memory::memory::SliceMemory {
            base: 0x1000,
            bytes: &self.bytes.borrow(),
        }
        .copy(address, destination)
    }
}

impl Memory for Synthetic {
    fn read_scalar<T: engine_native_memory::memory::Raw>(&self, address: usize) -> Option<T> {
        self.scalar_reads.set(self.scalar_reads.get() + 1);
        let mut bytes = vec![0; size_of::<T>()];
        if !self.copy(address, &mut bytes) {
            return None;
        }
        engine_native_memory::memory::scalar_from_bytes(&bytes)
    }

    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.guards.set(self.guards.get() + 1);
        self.copy_source(address, destination)
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.guards.set(self.guards.get() + 1);
        for index in 0..N {
            if destinations[index].is_empty() {
                continue;
            }
            if addresses[index] == 0
                || addresses[index]
                    .checked_add(destinations[index].len())
                    .is_none()
                || !self.copy_source(addresses[index], destinations[index])
            {
                return index;
            }
        }
        N
    }
}

fn shared_walks(memory: &impl Memory) -> (Vec<engine_native_memory::country_identity::Country>, Vec<ccountry::LinkRow>) {
    let reader = ccountry::Reader::new(memory, 0, 0x1000).unwrap();
    let countries = (1..reader.count())
        .filter_map(|slot| reader.at(slot).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(reader.resolve(7).unwrap(), countries[0]);
    let mut links = [ccountry::LinkRow::default(); 8];
    let Outcome::Rows { len } = ccountry::walk_links(memory, 0, 0x1000, &mut links) else {
        panic!("the synthetic aliases must remain readable");
    };
    (countries, links[..len].to_vec())
}

#[test]
fn failed_censuses_and_capacity_never_serve_a_cached_prefix() {
    for capacity in [0, 1] {
        let source = Synthetic::countries();
        let mut cache = Cache::with_capacity(capacity);
        let memory = cache.prepare(&source, 0, 0x1000);
        assert!(
            matches!(memory.seed_status(), SeedStatus::Capacity { required_cells } if required_cells > capacity)
        );
        assert_eq!(memory.cached_entries(), 0);
        source.put(0x2008, &2_u32.to_le_bytes());
        assert_eq!(read::<u32>(&memory, 0x2008), Some(2));
        source.fault.set(Some(0x2008));
        let scalar_before = source.scalar_reads.get();
        assert_eq!(read::<u32>(&memory, 0x2008), None);
        assert_eq!(source.scalar_reads.get(), scalar_before + 1);
        let mut failed = [0xa5; 4];
        assert!(!memory.copy(0x2008, &mut failed));
        assert_eq!(failed, [0x7e, 0xa5, 0xa5, 0xa5]);
        source.fault.set(None);
        assert_eq!(cache.capacity(), capacity);
    }
    let source = Synthetic::countries();
    source.fault.set(Some(0x2008));
    let mut cache = Cache::with_capacity(64);
    let memory = cache.prepare(&source, 0, 0x1000);
    assert_eq!(
        memory.seed_status(),
        SeedStatus::Unavailable {
            reason: "country id unreadable"
        }
    );
    assert_eq!(memory.cached_entries(), 0);
    let mut failed = [0xa5; 4];
    assert!(!memory.copy(0x2008, &mut failed));
    assert_eq!(failed, [0x7e, 0xa5, 0xa5, 0xa5]);
    source.fault.set(None);
    source.put(0x2008, &2_u32.to_le_bytes());
    assert_eq!(read::<u32>(&memory, 0x2008), Some(2));
    let memory = cache.prepare(&source, 0, 0x1000);
    assert_eq!(memory.seed_status(), SeedStatus::Ready);
    assert_eq!(read::<u32>(&memory, 0x2008), Some(2));
    let memory = cache.prepare(&source, 0, usize::MAX);
    assert!(matches!(
        memory.seed_status(),
        SeedStatus::Unavailable { .. }
    ));
    source.put(0x2000, &0_u64.to_le_bytes());
    let memory = cache.prepare(&source, 0, 0x1000);
    assert_eq!(
        memory.seed_status(),
        SeedStatus::Unavailable {
            reason: "country vtable mismatch"
        }
    );
    source.put(0x1508, &0_u64.to_le_bytes());
    assert_eq!(read::<u64>(&memory, 0x1508), Some(0));
}

#[test]
fn individually_valid_aliases_that_change_during_seeding_disable_the_cache() {
    let source = Synthetic::countries();
    source.change_id_during_seed.set(true);
    let mut cache = Cache::with_capacity(64);
    let memory = cache.prepare(&source, 0, 0x1000);
    assert_eq!(
        memory.seed_status(),
        SeedStatus::Unavailable {
            reason: "country authentication changed during census"
        }
    );
    assert!(memory.authenticated_countries(0, 0x1000).is_none());
    let scalar_before = source.scalar_reads.get();
    assert!(scalar_before > 0);
    assert_eq!(read::<u32>(&memory, 0x2008), Some(2));
    assert_eq!(source.scalar_reads.get(), scalar_before + 1);
}

struct ByteOnly<'a, M>(&'a M);

impl<M: Memory> Memory for ByteOnly<'_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.0.copy(address, destination)
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.0.copy_scattered(addresses, destinations)
    }

    fn copy_records(
        &self,
        sources: engine_native_memory::memory::RecordSources<'_>,
        layout: &engine_native_memory::memory::RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        self.0.copy_records(sources, layout, destination)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CountryResults {
    slots: Vec<Result<Option<engine_native_memory::country_identity::Country>, &'static str>>,
    resolved: Vec<Result<engine_native_memory::country_identity::Country, &'static str>>,
    links: Vec<Result<Option<u32>, &'static str>>,
}

fn country_results(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<CountryResults, &'static str> {
    let reader = ccountry::Reader::new(memory, base, game_state)?;
    let queries = (0..=8).chain(std::iter::once(u32::MAX));
    Ok(CountryResults {
        slots: queries.clone().map(|slot| reader.at(slot)).collect(),
        resolved: queries.clone().map(|raw| reader.resolve(raw)).collect(),
        links: queries.map(|raw| reader.link(raw)).collect(),
    })
}

#[test]
fn authenticated_roster_reprepare_replaces_aliases_nulls_and_short_storage() {
    let source = Synthetic::countries();
    let mut cache = Cache::with_capacity(64);
    let allocated = cache.allocated_bytes();
    let memory = cache.prepare(&source, 0, 0x1000);
    assert!(memory.authenticated_countries(0, 0x1000).is_some());

    source.put(0x1508, &0x2800_u64.to_le_bytes());
    source.put(0x1510, &0_u64.to_le_bytes());
    source.put(0x2800, &(ccountry::VTABLE_RVA.0 as u64).to_le_bytes());
    source.put(0x2808, &1_u32.to_le_bytes());
    let memory = cache.prepare(&source, 0, 0x1000);
    let reader = ccountry::Reader::new(&memory, 0, 0x1000).unwrap();
    assert_eq!(
        reader.at(1),
        Ok(Some(engine_native_memory::country_identity::Country {
            pointer: 0x2800,
            canonical_slot: 1,
            id: 1
        }))
    );
    assert_eq!(reader.at(2), Ok(None));
    assert_eq!(reader.resolve(2), reader.resolve(1));

    source.put(0x1000 + cgame_state::COUNTRIES + 12, &2_u32.to_le_bytes());
    let memory = cache.prepare(&source, 0, 0x1000);
    assert!(memory.authenticated_countries(0, 0x1000).is_some());
    let reader = ccountry::Reader::new(&memory, 0, 0x1000).unwrap();
    assert_eq!(reader.count(), 2);
    assert_eq!(
        reader.at(2),
        Err("country pointer unreadable or outside country table")
    );
    assert_eq!(cache.allocated_bytes(), allocated);

    source.fault.set(Some(0x2808));
    let memory = cache.prepare(&source, 0, 0x1000);
    assert!(memory.authenticated_countries(0, 0x1000).is_none());
    assert!(matches!(
        memory.seed_status(),
        SeedStatus::Unavailable { .. }
    ));
    source.fault.set(None);

    cache.roster = vec![None; 1].into_boxed_slice();
    let memory = cache.prepare(&source, 0, 0x1000);
    assert_eq!(memory.seed_status(), SeedStatus::Ready);
    assert!(memory.authenticated_countries(0, 0x1000).is_none());
    assert_eq!(
        country_results(&memory, 0, 0x1000),
        country_results(&ByteOnly(&memory), 0, 0x1000)
    );
}
