use super::*;
use crate::{country_input_changes::Domain, reserved_visibility};
use engine_native::{
    cgame_state,
    
    crelation::status as crelation_status,
    cship,
};
use engine_native::{creference_registry};
use engine_native_memory::memory::SliceMemory;
use replay_frame::frame::TableView;
use std::cell::RefCell;

const STATE: usize = 0x1000;
const COUNTRY_DATA: usize = 0x2000;
const LINK_DATA: usize = 0x10000;
const BLOCKS: usize = 0x20000;
const BLOCK: usize = 0x2000;
const DIPLOMACY: usize = 0x1300;
const MATRIX: usize = 0x1660;
const FORWARD: usize = 0x1680;
const NEIGHBOR_DATA: usize = 0x19a0;
const CHARACTERS: usize = 0x1a00;
const REVERSE: usize = 0x1b00;

fn block(slot: usize) -> usize {
    BLOCKS + slot * BLOCK
}

struct World {
    bytes: Vec<u8>,
    pride: usize,
}

impl World {
    fn new(countries: usize) -> Self {
        let reverse_matrix = block(countries + 1);
        let pride = (reverse_matrix + 8 * (countries + 1) + 0xfff) & !0xfff;
        let mut world = Self {
            bytes: vec![0; pride + 0x5000],
            pride,
        };
        let slots = countries as u32 + 1;
        world.header(STATE + cgame_state::COUNTRIES, COUNTRY_DATA, slots);
        world.header(STATE + cgame_state::COUNTRY_LINKS, LINK_DATA, slots);
        for slot in 0..=countries {
            let country = block(slot);
            let root = country + DIPLOMACY;
            world.put64(COUNTRY_DATA + slot * 8, country as u64);
            world.put32(LINK_DATA + slot * 4, slot as u32);
            world.put64(country, ccountry::VTABLE_RVA.0 as u64);
            world.put32(country + ccountry::ID, slot as u32);
            world.put64(country + ccountry::DIPLOMACY_STATUS, root as u64);
            world.put64(root, engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA.0 as u64);
            world.put64(root + engine_native_parts::cdiplomacy_status_layout::COUNTRY, country as u64);
            let (matrix, cells) = if slot == 0 {
                (reverse_matrix, countries + 1)
            } else {
                (country + MATRIX, 1)
            };
            world.header(root + engine_native_parts::cdiplomacy_status_layout::RELATIONS, matrix, cells as u32);
            for target in 0..cells {
                let status = if slot == 0 {
                    block(target) + REVERSE
                } else {
                    country + FORWARD
                };
                world.put64(matrix + target * 8, status as u64);
                world.put64(status, crelation_status::VTABLE_RVA.0 as u64);
                world.put64(status + crelation_status::DIPLOMACY_STATUS, root as u64);
                world.put32(status + crelation_status::TARGET_COUNTRY, target as u32);
            }
            if slot != 0 {
                world.bytes[country + FORWARD + crelation_status::CO_BELLIGERENT] =
                    (slot % 2) as u8;
                let neighbors: Vec<u32> = (0..slot % 4).map(|n| (slot * 10 + n) as u32).collect();
                world.neighbors(slot, &neighbors);
            }
        }
        world
    }

    fn put32(&mut self, at: usize, value: u32) {
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put64(&mut self, at: usize, value: u64) {
        self.bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn header(&mut self, at: usize, data: usize, count: u32) {
        self.put64(at, data as u64);
        self.put32(at + 8, count);
        self.put32(at + 12, count);
    }

    fn neighbors(&mut self, slot: usize, values: &[u32]) {
        let data = block(slot) + NEIGHBOR_DATA;
        self.header(block(slot) + ccountry::NEIGHBORS, data, values.len() as u32);
        for (index, value) in values.iter().enumerate() {
            self.put32(data + index * 4, *value);
        }
    }

    fn characters(&mut self, slot: usize) {
        let object = block(slot) + CHARACTERS;
        self.put64(block(slot) + ccountry::CHARACTERS, object as u64);
        self.put64(object, engine_native::ccountry::rosters::VTABLE_RVA.0 as u64);
        self.put64(object + engine_native::ccountry::rosters::OWNER, block(slot) as u64);
    }


    fn memory(&self, fault: Option<usize>) -> Probe<'_> {
        Probe {
            bytes: &self.bytes,
            pride_table: (self.pride + 0x2000) as u64,
            fault,
            reads: RefCell::default(),
        }
    }
}

struct Probe<'a> {
    bytes: &'a [u8],
    pride_table: u64,
    fault: Option<usize>,
    reads: RefCell<Vec<(usize, usize)>>,
}

impl Memory for Probe<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, destination.len()));
        if self
            .fault
            .is_some_and(|at| address <= at && at < address.saturating_add(destination.len()))
        {
            return false;
        }
        let root = creference_registry::LOW_ROOTS_RVA.0 + cship::HANDLE_TYPE as usize * 8;
        if address == root && destination.len() == 8 {
            destination.copy_from_slice(&self.pride_table.to_le_bytes());
            return true;
        }
        SliceMemory {
            base: 0,
            bytes: self.bytes,
        }
        .copy(address, destination)
    }

    fn authenticated_reserved_country(
        &self,
        base: usize,
        state: usize,
    ) -> Option<Result<engine_native_memory::country_identity::Country, &'static str>> {
        (base == 0 && state == STATE).then_some(Ok(engine_native_memory::country_identity::Country {
            pointer: block(0),
            canonical_slot: 0,
            id: 0,
        }))
    }
}

fn domain(ids: usize) -> &'static Domain {
    Box::leak(Box::new(Domain::enabled(ids)))
}

struct Hour {
    captured: Captured,
    reverse: Option<replay_data::rows::ReservedReverseVisibilityInputs>,
    reads: Vec<(usize, usize)>,
}

fn hour(world: &World, store: Option<&mut CounterStore>, at: i32, fault: Option<usize>) -> Hour {
    let memory = world.memory(fault);
    let mut naming = ccountry::read_reserved_naming_observed_inner(&memory, 0, STATE, engine_native_memory::walk::Buffer::Count, None);
    let observed = naming
        .visibility
        .take()
        .expect("completed controls survive naming refusal");
    naming.launch_states = None;
    memory.reads.borrow_mut().clear();
    let mut captured = Captured::vacant();
    let mut reverse = reserved_visibility::Captured::new(0);
    captured.capture_carried(
        &memory,
        0,
        STATE,
        Some(reserved_visibility::Request {
            hour: Some(at),
            observation: Some(observed),
            prefix_ready: true,
            capture: &mut reverse,
        }),
        store,
    );
    Hour {
        reverse: reverse.projection().unwrap(),
        captured,
        reads: memory.reads.into_inner(),
    }
}

type Arenas = (
    Vec<u32>,
    Vec<u64>,
    Vec<u32>,
    Vec<u32>,
    Vec<u32>,
    Vec<u8>,
    [usize; 7],
);

fn arenas(captured: &Captured) -> Arenas {
    (
        captured.states.first[..captured.states.len].to_vec(),
        captured.leaders.first[..captured.leaders.len].to_vec(),
        captured.neighbors.first[..captured.neighbors.len].to_vec(),
        captured.policies.first[..captured.policies.len].to_vec(),
        captured.co_belligerents.first[..captured.co_belligerents.len].to_vec(),
        captured.pride_names.first[..captured.pride_names.len].to_vec(),
        [
            captured.states.required,
            captured.leaders.required,
            captured.neighbors.required,
            captured.policies.required,
            captured.co_belligerents.required,
            captured.pride_names.required,
            captured.relations.len,
        ],
    )
}

fn assert_same(carried: &Hour, full: &Hour) {
    assert_eq!(carried.captured.tables(), full.captured.tables());
    assert_eq!(carried.reverse, full.reverse);
    assert_eq!(arenas(&carried.captured), arenas(&full.captured));
}

fn read_countries(reads: &[(usize, usize)], countries: usize) -> Vec<usize> {
    let allowed = [
        (0, 8),
        (ccountry::ID, 4),
        (WORDS, WORDS_LEN),
        (ccountry::CIVIL_WAR_TARGETS, 16),
    ];
    let mut slots: Vec<usize> = reads
        .iter()
        .filter_map(|&(address, len)| {
            let offset = address.checked_sub(block(1))?;
            let (slot, within) = (offset / BLOCK + 1, offset % BLOCK);
            (slot <= countries && within < REVERSE && !allowed.contains(&(within, len)))
                .then_some(slot)
        })
        .collect();
    slots.sort_unstable();
    slots.dedup();
    slots
}

fn quiet() -> Counts {
    Counts::default()
}

#[test]
fn marked_countries_are_read_afresh() {
    let mut world = World::new(4);
    let domain = domain(64);
    let mut store = CounterStore::new(domain);
    hour(&world, Some(&mut store), 10, None);
    world.neighbors(2, &[7, 8, 9]);
    domain.write(Table::Counters, 2);
    domain.boundary(false);
    let marked = hour(&world, Some(&mut store), 11, None);
    assert_same(&marked, &hour(&world, None, 11, None));
    assert_eq!(read_countries(&marked.reads, 4), [2]);
    assert_eq!(
        store.counts(),
        Counts {
            marked: 1,
            read: 1,
            ..quiet()
        }
    );
    domain.boundary(false);
    let held = hour(&world, Some(&mut store), 12, None);
    assert_same(&held, &hour(&world, None, 12, None));
    assert!(read_countries(&held.reads, 4).is_empty());
}

#[test]
fn a_moved_characters_pointer_reads_the_country() {
    let mut world = World::new(4);
    let domain = domain(64);
    let mut store = CounterStore::new(domain);
    hour(&world, Some(&mut store), 10, None);
    world.characters(2);
    domain.boundary(false);
    let moved = hour(&world, Some(&mut store), 11, None);
    assert_same(&moved, &hour(&world, None, 11, None));
    assert_eq!(read_countries(&moved.reads, 4), [2]);
    assert_eq!(store.counts(), Counts { read: 1, ..quiet() });
    domain.boundary(false);
    let held = hour(&world, Some(&mut store), 12, None);
    assert!(read_countries(&held.reads, 4).is_empty());
}

#[test]
fn a_failed_read_holds_nothing_and_an_uncertified_take_reads_every_country() {
    let world = World::new(4);
    let domain = domain(64);
    let mut store = CounterStore::new(domain);
    let failed = hour(
        &world,
        Some(&mut store),
        10,
        Some(block(2) + ccountry::PRIDE_OF_THE_FLEET),
    );
    assert!(matches!(
        failed.captured.tables()[0],
        TableView::Unavailable { .. }
    ));
    assert_eq!(store.held.epoch, None);
    domain.boundary(false);
    let next = hour(&world, Some(&mut store), 11, None);
    assert_eq!(read_countries(&next.reads, 4), [1, 2, 3, 4]);
    assert!(store.counts().full);
    domain.boundary(true);
    let invalidated = hour(&world, Some(&mut store), 12, None);
    assert_eq!(read_countries(&invalidated.reads, 4), [1, 2, 3, 4]);
    assert!(store.counts().full);
    domain.boundary(false);
    assert!(read_countries(&hour(&world, Some(&mut store), 13, None).reads, 4).is_empty());
    domain.write_every(Table::Counters);
    domain.boundary(false);
    let every = hour(&world, Some(&mut store), 14, None);
    assert_eq!(read_countries(&every.reads, 4), [1, 2, 3, 4]);
    domain.boundary(false);
    assert!(read_countries(&hour(&world, Some(&mut store), 15, None).reads, 4).is_empty());
    store.forget();
    domain.boundary(false);
    let forgotten = hour(&world, Some(&mut store), 16, None);
    assert_eq!(read_countries(&forgotten.reads, 4), [1, 2, 3, 4]);
}

#[test]
fn air_modifier_packet_is_carried_under_the_existing_country_certificate() {
    use engine_native::modifier_accumulator;
    use engine_native_parts::modifier_entry;
    use replay_data::rows::Recorded;
    let mut world = World::new(2);
    let data = world.pride + 0x100;
    world.header(block(1) + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, data, 1);
    world.put32(data + modifier_entry::KEY, ccountry::AIR_MODIFIER_KEYS[0]);
    world.put64(data + modifier_entry::VALUE, (-12_345_i64) as u64);
    let domain = domain(64);
    let mut store = CounterStore::new(domain);
    let first = hour(&world, Some(&mut store), 10, None);
    let packet = |capture: &Captured| {
        let tables = capture.tables();
        let TableView::Complete(replay_data::rows::TableRows::CountryCounterInputs(rows)) =
            &tables[0]
        else {
            panic!("complete counter table");
        };
        rows[0].air_modifiers
    };
    let mut expected = [None; ccountry::AIR_MODIFIER_KEYS.len()];
    expected[0] = Some(-12_345);
    assert_eq!(packet(&first.captured), Recorded::Value(Some(expected)));
    domain.boundary(false);
    let carried = hour(&world, Some(&mut store), 11, None);
    assert_eq!(packet(&carried.captured), packet(&first.captured));
    assert!(
        carried
            .reads
            .iter()
            .all(|&(at, _)| at != block(1) + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR && at != data)
    );
    world.put64(data + modifier_entry::VALUE, 23_456);
    domain.write(Table::Counters, 1);
    domain.boundary(false);
    let changed = hour(&world, Some(&mut store), 12, None);
    expected[0] = Some(23_456);
    assert_eq!(packet(&changed.captured), Recorded::Value(Some(expected)));
    assert_same(&changed, &hour(&world, None, 12, None));
    let failed = hour(
        &world,
        None,
        14,
        Some(block(1) + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR + modifier_accumulator::COUNT),
    );
    assert_eq!(packet(&failed.captured), Recorded::Value(None));
}
