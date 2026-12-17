use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

const STATE: usize = 0x100;
const COUNTRY: usize = 0x1000;
const TASK: usize = 0x2000;
const STATS: usize = 0x4000;
const META: usize = 0x11000;
const TERRAIN_IMAGE: usize = 0x10_0000;

struct Fixture {
    bytes: Vec<u8>,
    globals: BTreeMap<usize, u8>,
    fault: Option<(usize, usize)>,
    second_fault: Option<(usize, usize)>,
    fail_once: bool,
    failed: Cell<bool>,
    reads: RefCell<Vec<(usize, usize)>>,
}
impl Memory for Fixture {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, output.len()));
        let Some(end) = address.checked_add(output.len()) else {
            return false;
        };
        if self
            .fault
            .is_some_and(|(first, len)| address < first + len && end > first)
            && (!self.fail_once || !self.failed.replace(true))
        {
            return false;
        }
        if self
            .second_fault
            .is_some_and(|(first, len)| address < first + len && end > first)
        {
            return false;
        }
        if let Some(bytes) = self.bytes.get(address..end) {
            output.copy_from_slice(bytes);
            return true;
        }
        for (index, byte) in output.iter_mut().enumerate() {
            let Some(value) = self.globals.get(&(address + index)) else {
                return false;
            };
            *byte = *value;
        }
        true
    }
}
impl Fixture {
    fn put(&mut self, address: usize, bytes: &[u8]) {
        if let Some(output) = self.bytes.get_mut(address..address + bytes.len()) {
            output.copy_from_slice(bytes);
        } else {
            for (index, byte) in bytes.iter().enumerate() {
                self.globals.insert(address + index, *byte);
            }
        }
    }
    fn u64(&mut self, address: usize, value: u64) {
        self.put(address, &value.to_le_bytes());
    }
    fn i64(&mut self, address: usize, value: i64) {
        self.put(address, &value.to_le_bytes());
    }
    fn u32(&mut self, address: usize, value: u32) {
        self.put(address, &value.to_le_bytes());
    }
    fn array(&mut self, address: usize, data: usize, count: u32) {
        self.u64(address, data as u64);
        self.u32(address + 8, count);
        self.u32(address + 12, count);
    }
    fn accumulator(&mut self, address: usize, data: usize, values: &[(u32, i64)]) {
        self.array(address, data, values.len() as u32);
        for (index, (key, value)) in values.iter().enumerate() {
            self.u32(data + index * 16, *key);
            self.i64(data + index * 16 + 8, *value);
        }
    }
    fn observed(&self, address: usize, len: usize) -> usize {
        self.reads
            .borrow()
            .iter()
            .filter(|&&read| read == (address, len))
            .count()
    }
    fn calls(&self, address: usize) -> usize {
        self.reads
            .borrow()
            .iter()
            .filter(|(at, _)| *at == address)
            .count()
    }
}

fn fixture() -> Fixture {
    let mut memory = Fixture {
        bytes: vec![0; 0x30000],
        globals: BTreeMap::new(),
        fault: None,
        second_fault: None,
        fail_once: false,
        failed: Cell::new(false),
        reads: RefCell::new(Vec::new()),
    };
    memory.array(STATE + crate::cgame_state::COUNTRIES, 0x800, 2);
    memory.array(STATE + crate::cgame_state::COUNTRY_LINKS, 0x900, 2);
    memory.u64(0x808, COUNTRY as u64);
    memory.u32(0x904, 1);
    memory.u64(COUNTRY, ccountry::VTABLE_RVA.0 as u64);
    memory.u32(COUNTRY + ccountry::ID, 1);
    memory.u32(TASK + cunit::ROSTER_OWNER, 1);
    memory.u32(TASK + cunit::LOGICAL_OWNER, 7);
    memory.u64(TASK + cunit::STAT_BLOCK, STATS as u64);
    memory.u64(STATS, csub_unit_definition::VTABLE_RVA.0 as u64);
    memory.u32(STATS + 8, u32::MAX);
    memory.i64(STATS + 0x1a8, 700_001);
    memory.i64(STATS + mission::STAT_RANGE, 1_000_000);
    memory.put(TASK + cunit::EXILED, &[0xfe, 0xff]);
    memory.u64(metadata::TABLE_RVA.0, META as u64);
    memory
}

fn verified_reader(memory: &Fixture) -> Reader<'_, Fixture> {
    Reader::new(memory, 0, STATE).with_modifier_guard(Ok(()))
}





impl<M: Memory> Reader<'_, M> {





}

#[test]
fn current_packet_preserves_native_values_and_independent_stats_fields() {
    let mut memory = fixture();
    memory.fault = Some((STATS + 0x1a8, 8));
    let (row, owner) = verified_reader(&memory).capture(TASK, i32::MIN);
    assert_eq!(row.sample_hour, i32::MIN);
    assert!(row.base_speed.is_err());
    assert_eq!(row.terrain_class, Ok(-1));
    assert_eq!(row.speed_modifier, Ok(0));
    assert_eq!(row.modified_range, Ok(1_000_000));
    assert_eq!(
        (row.exiled, row.strategic_redeployment),
        (Ok(0xfe), Ok(0xff))
    );
    assert_eq!((owner.unwrap().id, owner.unwrap().canonical_slot), (1, 1));
    assert_eq!(memory.calls(TASK + cunit::STAT_BLOCK), 1);
    assert_eq!(memory.calls(TASK + cunit::ROSTER_OWNER), 1);
}

fn country_census(log: &[HeldCensus]) -> HeldCensus {
    let address = COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR;
    *log.iter()
        .find(|census| census.receiver == COUNTRY && census.address == address)
        .expect("the certified country census is logged")
}

#[test]
fn a_held_census_whose_certificate_moved_is_read_afresh() {
    let mut memory = fixture();
    let address = COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR;
    memory.accumulator(
        address,
        0x1800,
        &[(KEYS[0], 123), (KEYS[1], 5), (KEYS[2], -100_000)],
    );
    let mut log = Vec::new();
    let _ = verified_reader(&memory)
        .with_censuses(Censuses {
            held: &[],
            certify: &|_: usize| Some((1_u64, 4_u64)),
            log: &mut log,
        })
        .capture(TASK, 1);
    let mut held = log;
    held.sort_by_key(HeldCensus::identity);
    let before = country_census(&held);
    memory.accumulator(
        address,
        0x1800,
        &[(KEYS[0], 250), (KEYS[1], 5), (KEYS[2], -100_000)],
    );
    let current = verified_reader(&memory).capture(TASK, 2).0;
    let reads = memory.calls(address);
    let asked = RefCell::new(Vec::new());
    let certify = |receiver: usize| {
        if receiver == COUNTRY {
            asked.borrow_mut().push(memory.calls(address));
        }
        Some((1_u64, 6_u64))
    };
    let mut next = Vec::new();
    let row = verified_reader(&memory)
        .with_censuses(Censuses {
            held: &held,
            certify: &certify,
            log: &mut next,
        })
        .capture(TASK, 2)
        .0;
    assert_eq!(
        *asked.borrow(),
        [reads],
        "the certificate precedes the read"
    );
    assert_eq!(memory.calls(address), reads + 1, "the moved census is read");
    assert_eq!(
        (row.speed_modifier, row.modified_range),
        (current.speed_modifier, current.modified_range)
    );
    let after = country_census(&next);
    assert_eq!(after.certificate, (1, 6));
    assert_ne!(
        after.values, before.values,
        "the held values are not served"
    );
}

#[test]
fn fuel_uses_native_full_default_skips_and_independent_deficit_defines() {
    let mut memory = fixture();
    memory.fault = Some((TASK + mission::FUEL, 8));
    let row = verified_reader(&memory).capture(TASK, 1).0;
    assert_eq!(
        (row.speed_modifier, row.modified_range),
        (Ok(0), Ok(1_000_000))
    );
    assert_eq!(memory.calls(TASK + mission::FUEL), 0);

    memory.fault = Some((0x033d_f978, 8));
    memory.i64(TASK + ctask_force::CURRENT_FUEL_USAGE, 100_000);
    memory.i64(TASK + mission::FUEL, 50_000);
    memory.i64(0x033d_f978, -50_000);
    memory.i64(0x033d_fa08, -200_000);
    let row = verified_reader(&memory).capture(TASK, 2).0;
    assert!(row.speed_modifier.is_err());
    assert_eq!(row.modified_range, Ok(100_000));
    assert_eq!(memory.calls(TASK + mission::FUEL), 1);
}

fn located_fixture() -> Fixture {
    let mut memory = fixture();
    memory.u64(COUNTRY, (TERRAIN_IMAGE + ccountry::VTABLE_RVA.0) as u64);
    memory.u64(
        STATS,
        (TERRAIN_IMAGE + csub_unit_definition::VTABLE_RVA.0) as u64,
    );
    memory.u64(TERRAIN_IMAGE + metadata::TABLE_RVA.0, META as u64);
    let (location, region, template, terrain) = (0x5000, 0x5800, 0x6000, 0x7000);
    memory.u64(TASK + cunit::LOCATION, location as u64);
    memory.u64(
        location,
        (TERRAIN_IMAGE + crate::cprovince::VTABLE_RVA.0) as u64,
    );
    memory.u64(location + crate::cprovince::STRATEGIC_REGION, region as u64);
    memory.u64(
        region,
        (TERRAIN_IMAGE + engine_native_parts::cstrategic_region::VTABLE_RVA.0) as u64,
    );
    memory.u32(region + engine_native_parts::cstrategic_region::ID, 3);
    memory.u64(region + engine_native_parts::cstrategic_region::TEMPLATE, template as u64);
    memory.u64(
        template,
        (TERRAIN_IMAGE + engine_native_parts::cstrategic_region::TEMPLATE_VTABLE_RVA.0) as u64,
    );
    memory.u64(template + 0x130, terrain as u64);
    memory.u64(
        terrain,
        (TERRAIN_IMAGE + engine_native_parts::cterrain_type::VTABLE_RVA.0) as u64,
    );
    memory.put(terrain + 0x10, &[1]);
    memory.u64(terrain + 0x1b8, 0x8500);
    memory.u32(terrain + 0x1b8 + 12, 0);
    memory.put(terrain + 0x1b8 + 16, &[1]);
    memory.put(0x8500, &[1]);
    memory.u32(0x8504, 2);
    memory.u32(0x8508, 0);
    memory.array(terrain + 0x198, 0x9000, 1);
    memory.accumulator(
        0x9038,
        0x9800,
        &[(KEYS[0], 50_000), (KEYS[1], 25_000), (KEYS[2], 10_000)],
    );
    memory.accumulator(
        terrain + 0xb8,
        0x9b00,
        &[(KEYS[0], -20_000), (KEYS[1], -20_000), (KEYS[2], -5_000)],
    );
    memory.array(TASK + ctask_force::SHIPS, 0xa000, 3);
    for (index, class) in [2, 2, 3].into_iter().enumerate() {
        let ship = 0xb000 + index * 0x1000;
        memory.u64(0xa000 + index * 8, ship as u64);
        memory.u64(ship, (TERRAIN_IMAGE + cship::VTABLE_RVA.0) as u64);
        memory.u64(ship + cship::TASK_FORCE, TASK as u64);
        memory.u32(ship + cship::CLASS_DATABASE_ID, class);
    }
    memory.u64(STATE + crate::cgame_state::WEATHER_MANAGER, 0xe000);
    memory.u64(
        0xe000,
        (TERRAIN_IMAGE + cweather_manager::VTABLE_RVA.0) as u64,
    );
    memory
}

#[test]
fn actual_location_terrain_keeps_adjacent_class_runs_and_native_weighting() {
    let memory = located_fixture();
    let terrain = 0x7000;
    let row = Reader::new(&memory, TERRAIN_IMAGE, STATE)
        .with_modifier_guard(Ok(()))
        .capture(TASK, 17)
        .0;
    assert_eq!(row.speed_modifier, Ok(26_666));
    assert_eq!(row.modified_range, Ok(1_060_500));
    assert_eq!(memory.calls(0x9038), 1);
    assert_eq!(memory.calls(0x9028), 0);
    assert_eq!(memory.calls(terrain + 0xb8), 1);
    assert_eq!(memory.calls(terrain + 0xa8), 0);
    assert_eq!(memory.calls(TASK + cunit::LOCATION), 1);
}



#[test]
fn reached_underway_uses_signed_convoy_ratio_and_positive_expeditionary_alias() {
    let mut memory = fixture();
    memory.array(STATE + crate::cgame_state::COUNTRY_LINKS, 0x900, 3);
    memory.u32(0x908, 1);
    memory.accumulator(
        COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR,
        0x1800,
        &[(KEYS[4], 50_000)],
    );
    memory.put(TASK + mission::UNDERWAY, &[0xfe]);
    memory.u32(TASK + cunit::EXPEDITIONARY_OWNER, 2);
    memory.u32(TASK + mission::REPLENISHMENT, (-1_i32) as u32);
    memory.u32(TASK + mission::REPLENISHMENT + 4, 2);
    memory.i64(0x033d_fbc0, 100_000);
    let row = verified_reader(&memory).capture(TASK, 9).0;
    assert_eq!(row.modified_range, Ok(250_000));
    assert_eq!(memory.calls(COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR), 1);
    assert_eq!(memory.calls(TASK + cunit::EXPEDITIONARY_OWNER), 1);

    memory.u32(TASK + mission::REPLENISHMENT + 4, 0);
    let row = verified_reader(&memory).capture(TASK, 10).0;
    assert_eq!(row.modified_range, Ok(2_500_000));
}

fn headquarters_fixture() -> Fixture {
    use engine_native_parts::creference_registry as registry;
    let mut memory = fixture();
    let (table, entries) = (0x25000, 0x26000);
    let leader_ref = (7_u64 << 32) | u64::from(crate::cunit_leader::REFERENCE_TYPE);
    let characters = [(2_u64 << 32) | 73, (3_u64 << 32) | 73];
    memory.u64(registry::HIGH_ROOT_RVA.0, table as u64);
    memory.u64(registry::LOW_ROOTS_RVA.0 + 73 * 8, table as u64);
    memory.u64(table + registry::ENTRIES, entries as u64);
    memory.u32(table + registry::COUNT, 3);
    memory.u32(table + registry::MASK, 7);
    memory.put(table + registry::OVERFLOW_DISTANCE, &[5]);
    memory.put(
        entries + 13 * 24 + engine_native_parts::reference_bucket::DISTANCE,
        &[255],
    );
    let slot = |reference: u64| {
        let hash = reference
            .rotate_left(32)
            .wrapping_mul(registry::HASH_MULTIPLIER);
        (((hash >> 32) as u32 ^ hash as u32) & 7) as usize
    };
    assert_ne!(slot(leader_ref), slot(characters[0]));
    assert_ne!(slot(leader_ref), slot(characters[1]));
    assert_ne!(slot(characters[0]), slot(characters[1]));
    for (reference, pointer) in [
        (leader_ref, 0x8000),
        (characters[0], 0xa000),
        (characters[1], 0xb000),
    ] {
        let bucket = entries + slot(reference) * 24;
        memory.put(bucket + engine_native_parts::reference_bucket::DISTANCE, &[1]);
        memory.u64(bucket + 8, reference);
        memory.u64(bucket + 16, pointer);
    }
    memory.u64(TASK + ctask_force::FLEET, 0x7000);
    memory.u64(0x7000, cfleet::VTABLE_RVA.0 as u64);
    memory.u64(0x7000 + cfleet::LEADER, leader_ref);
    memory.u64(0x8000, engine_native_parts::cnavy_leader::VTABLE_RVA.0 as u64);
    memory.u64(0x8008, leader_ref);
    memory.accumulator(
        0x8000 + mission::LEADER_MODIFIERS,
        0x8800,
        &[(KEYS[0], 100), (KEYS[1], 100)],
    );
    memory.array(TASK + ctask_force::ATTACHED_HEADQUARTERS, 0x9000, 2);
    for (index, &character_ref) in characters.iter().enumerate() {
        let (head, commander, character, leader) = (
            0x9200 + index * 0x100,
            0x9600 + index * 0x100,
            0xa000 + index * 0x1000,
            0xc000 + index * 0x1000,
        );
        memory.u64(0x9000 + index * 8, head as u64);
        memory.u64(head + mission::HEADQUARTERS_COMMANDER, commander as u64);
        memory.u64(commander + mission::COMMANDER_CHARACTER, character_ref);
        memory.u64(character, crate::ccharacter::VTABLE_RVA.0 as u64);
        memory.u64(character + 8, character_ref);
        memory.u64(character + mission::CHARACTER_UNIT_LEADER, leader as u64);
        memory.u64(leader, engine_native_parts::cnavy_leader::VTABLE_RVA.0 as u64);
        memory.u32(leader + mission::UNIT_LEADER_KIND, 2);
        for (ordinal, offset) in mission::UNIT_LEADER_SOURCES.into_iter().enumerate() {
            let source = 0xe000 + index * 0x1000 + ordinal * 0x200;
            memory.u64(leader + offset, source as u64);
            let values = if index == 0 {
                [(KEYS[0], 20), (KEYS[1], -50)]
            } else {
                [(KEYS[0], 30), (KEYS[1], -100)]
            };
            memory.accumulator(
                source + mission::SOURCE_MODIFIERS,
                0x18000 + index * 0x1000 + ordinal * 0x100,
                &values,
            );
        }
    }
    memory
}

#[test]
fn fleet_leader_adds_once_and_headquarters_sum_then_take_maximum_from_zero() {
    let memory = headquarters_fixture();
    let row = verified_reader(&memory).capture(TASK, 12).0;
    assert_eq!(row.speed_modifier, Ok(220));
    assert_eq!(row.modified_range, Ok(1_000_100));
    assert_eq!(memory.calls(0x8000 + mission::LEADER_MODIFIERS), 1);
    assert_eq!(memory.calls(TASK + ctask_force::ATTACHED_HEADQUARTERS), 1);
}

#[test]
fn refused_or_unverified_layout_skips_modifier_graph_and_keeps_independent_prefix_and_owner() {
    for guard in [None, Some(Err("fresh task-force modifier layout mismatch"))] {
        let mut memory = fixture();
        memory.array(STATE + crate::cgame_state::PROVINCES, 0x980, 4);
        memory.array(TASK + cunit::ORDINARY_ROUTE_DATA, 0x4800, 1);
        memory.u32(0x4800, 2);
        let mut rows = vec![ctask_force::MapMotionRow::default(); 1];
        let mut paths = vec![0; 1];
        let mut combats = cunit::FirstCombatMemo::new(1);
        let mut collector = ctask_force::MapMotionCollector::new(
            &memory,
            0,
            STATE,
            &mut rows,
            &mut paths,
            &mut combats,
        )
        .with_fresh_hour(18);
        if let Some(guard) = guard {
            collector = collector.with_fresh_modifier_guard(guard);
        }
        collector.visit(TASK, 7);
        let walk = collector.finish(None);
        assert_eq!(walk.outcome, engine_native_memory::walk::Outcome::Rows { len: 1 });
        assert_eq!(paths, [2]);
        let row = rows[0].fresh.unwrap();
        let reason = guard.map_or("fresh task-force modifier layout unverified", |guard| {
            guard.unwrap_err()
        });
        assert_eq!(
            (row.speed_modifier, row.modified_range),
            (Err(reason), Err(reason))
        );
        assert_eq!((row.base_speed, row.terrain_class), (Ok(700_001), Ok(-1)));
        assert_eq!(
            (row.exiled, row.strategic_redeployment),
            (Ok(0xfe), Ok(0xff))
        );
        assert_eq!(rows[0].fresh_owner.unwrap().unwrap().id, 1);
        assert_eq!(memory.calls(COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR), 0);
        assert_eq!(memory.observed(STATS + 0x1a8, 16), 1);
        assert_eq!(memory.observed(STATS + mission::STAT_RANGE, 8), 0);
        assert_eq!(memory.calls(TASK + cunit::LOCATION), 0);
        assert_eq!(memory.calls(TASK + ctask_force::CURRENT_FUEL_USAGE), 0);
        assert_eq!(memory.calls(TASK + mission::UNDERWAY), 0);
    }
}

const RISK_LOCATION: usize = 0x30000;
const RISK_TERRAIN: usize = 0x33000;
const RISK_CLASS_TREE: usize = 0x34138;
const RISK_WEATHER_RECORD: usize = 0x39000 + 3 * crate::cweather_manager::region_weather::STRIDE;
const RISK_COMBINED: i64 = -116_351;
const RISK_METADATA_ROOT: usize = TERRAIN_IMAGE + metadata::TABLE_RVA.0;

fn mission_risk_fixture() -> Fixture {
    use engine_native_parts::creference_registry as registry;
    let mut memory = headquarters_fixture();
    memory.bytes.resize(0x40000, 0);
    memory.u64(COUNTRY, (TERRAIN_IMAGE + ccountry::VTABLE_RVA.0) as u64);
    memory.u64(
        STATS,
        (TERRAIN_IMAGE + csub_unit_definition::VTABLE_RVA.0) as u64,
    );
    memory.u64(RISK_METADATA_ROOT, META as u64);
    memory.u64(TERRAIN_IMAGE + registry::HIGH_ROOT_RVA.0, 0x25000);
    memory.u64(TERRAIN_IMAGE + registry::LOW_ROOTS_RVA.0 + 73 * 8, 0x25000);
    memory.u64(0x7000, (TERRAIN_IMAGE + cfleet::VTABLE_RVA.0) as u64);
    memory.u64(
        0x8000,
        (TERRAIN_IMAGE + engine_native_parts::cnavy_leader::VTABLE_RVA.0) as u64,
    );
    for index in 0..2 {
        let character = 0xa000 + index * 0x1000;
        let leader = 0xc000 + index * 0x1000;
        memory.u64(
            character,
            (TERRAIN_IMAGE + crate::ccharacter::VTABLE_RVA.0) as u64,
        );
        memory.u64(
            leader,
            (TERRAIN_IMAGE + engine_native_parts::cnavy_leader::VTABLE_RVA.0) as u64,
        );
    }
    memory.accumulator(
        COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR,
        0x1800,
        &[
            (KEYS[0], 1_000),
            (keys::NAVAL_DETECTION, -120_001),
            (KEYS[1], 100),
            (KEYS[3], -50_000),
        ],
    );
    let (region, template) = (0x31000, 0x32000);
    memory.u64(TASK + cunit::LOCATION, RISK_LOCATION as u64);
    memory.u64(
        RISK_LOCATION,
        (TERRAIN_IMAGE + crate::cprovince::VTABLE_RVA.0) as u64,
    );
    memory.u64(
        RISK_LOCATION + crate::cprovince::STRATEGIC_REGION,
        region as u64,
    );
    memory.u64(
        region,
        (TERRAIN_IMAGE + engine_native_parts::cstrategic_region::VTABLE_RVA.0) as u64,
    );
    memory.u32(region + engine_native_parts::cstrategic_region::ID, 3);
    memory.u64(region + engine_native_parts::cstrategic_region::TEMPLATE, template as u64);
    memory.u64(
        template,
        (TERRAIN_IMAGE + engine_native_parts::cstrategic_region::TEMPLATE_VTABLE_RVA.0) as u64,
    );
    memory.u64(template + 0x130, RISK_TERRAIN as u64);
    memory.u64(
        RISK_TERRAIN,
        (TERRAIN_IMAGE + engine_native_parts::cterrain_type::VTABLE_RVA.0) as u64,
    );
    memory.put(RISK_TERRAIN + 0x10, &[1]);
    memory.u64(RISK_TERRAIN + 0x1b8, 0x34000);
    memory.u32(RISK_TERRAIN + 0x1b8 + 12, 0);
    memory.put(RISK_TERRAIN + 0x1b8 + 16, &[1]);
    memory.put(0x34000, &[1]);
    memory.u32(0x34004, 2);
    memory.u32(0x34008, 0);
    memory.array(RISK_TERRAIN + 0x198, 0x34100, 1);
    memory.accumulator(
        RISK_CLASS_TREE,
        0x34500,
        &[
            (KEYS[0], 300),
            (keys::NAVAL_DETECTION, 6_000),
            (KEYS[1], 900),
        ],
    );
    memory.accumulator(
        RISK_TERRAIN + 0xb8,
        0x34300,
        &[
            (KEYS[0], -300),
            (keys::NAVAL_DETECTION, -3_000),
            (KEYS[1], -900),
        ],
    );
    memory.array(TASK + ctask_force::SHIPS, 0x34400, 3);
    for (index, class) in [2, 2, 3].into_iter().enumerate() {
        let ship = 0x35000 + index * 0x1000;
        memory.u64(0x34400 + index * 8, ship as u64);
        memory.u64(ship, (TERRAIN_IMAGE + cship::VTABLE_RVA.0) as u64);
        memory.u64(ship + cship::TASK_FORCE, TASK as u64);
        memory.u32(ship + cship::CLASS_DATABASE_ID, class);
    }
    let manager = 0x38000;
    memory.u64(STATE + crate::cgame_state::WEATHER_MANAGER, manager as u64);
    memory.u64(
        manager,
        (TERRAIN_IMAGE + cweather_manager::VTABLE_RVA.0) as u64,
    );
    memory.array(manager + cweather_manager::REGIONS, 0x39000, 4);
    memory.u64(
        RISK_WEATHER_RECORD,
        (TERRAIN_IMAGE + crate::cweather_manager::region_weather::VTABLE_RVA.0) as u64,
    );
    memory.u32(RISK_WEATHER_RECORD + crate::cweather_manager::region_weather::ID, 3);
    memory.accumulator(
        RISK_WEATHER_RECORD + crate::cweather_manager::region_weather::MODIFIERS,
        0x3a000,
        &[(KEYS[0], 80), (keys::NAVAL_DETECTION, -80), (KEYS[1], 80)],
    );
    memory.accumulator(
        TASK + mission::LOCAL_MODIFIERS,
        0x3b000,
        &[(KEYS[0], 60), (keys::NAVAL_DETECTION, 70), (KEYS[1], 60)],
    );
    memory.accumulator(
        0x8000 + mission::LEADER_MODIFIERS,
        0x8800,
        &[(KEYS[0], 100), (keys::NAVAL_DETECTION, 500), (KEYS[1], 100)],
    );
    for index in 0..2 {
        for ordinal in 0..mission::UNIT_LEADER_SOURCES.len() {
            let source = 0xe000 + index * 0x1000 + ordinal * 0x200;
            let (speed, detection, range) = if index == 0 {
                (20, -10, -50)
            } else {
                (30, 30, -100)
            };
            memory.accumulator(
                source + mission::SOURCE_MODIFIERS,
                0x18000 + index * 0x1000 + ordinal * 0x100,
                &[
                    (KEYS[0], speed),
                    (keys::NAVAL_DETECTION, detection),
                    (KEYS[1], range),
                ],
            );
        }
    }
    memory
}

fn mission_risk_reader(memory: &Fixture) -> Reader<'_, Fixture> {
    Reader::new(memory, TERRAIN_IMAGE, STATE).with_modifier_guard(Ok(()))
}

type RiskShipObservation = (
    u64,
    u32,
    usize,
    Result<u64, &'static str>,
    Result<u32, &'static str>,
);

#[derive(Debug, Default, PartialEq, Eq)]
struct RiskShipSink {
    headers: Vec<(u64, Result<i32, &'static str>)>,
    ships: Vec<RiskShipObservation>,
    finishes: Vec<(u64, Result<(), &'static str>)>,
    refuse: bool,
}




impl OriginalRiskShips for RiskShipSink {
    fn begin(&mut self, receiver: u64, count: Result<i32, &'static str>) {
        self.headers.push((receiver, count));
    }
    fn ship(
        &mut self,
        receiver: u64,
        ordinal: u32,
        pointer: usize,
        handle: Result<u64, &'static str>,
        class: Result<u32, &'static str>,
    ) -> Result<(), &'static str> {
        self.ships.push((receiver, ordinal, pointer, handle, class));
        if self.refuse {
            Err("original ship numerical arena exhausted")
        } else {
            Ok(())
        }
    }
    fn finish(&mut self, receiver: u64, original: Result<(), &'static str>) {
        self.finishes.push((receiver, original));
    }
}

#[test]
fn original_risk_ship_sink_preserves_repeated_handles_and_one_original_header() {
    let mut memory = mission_risk_fixture();
    let handle = (4_u64 << 32) | u64::from(cship::HANDLE_TYPE);
    memory.u64(0x35008, handle);
    memory.u64(0x37008, handle.wrapping_add(1_u64 << 32));
    memory.u64(0x34408, 0x35000);
    let mut sink = RiskShipSink::default();
    let packet = {
        let mut reader = mission_risk_reader(&memory).with_risk_ship_observer(&mut sink);
        reader.set_receiver(7);
        reader.capture_mission_risk(TASK, 17, Ok(true), Ok(()))
    };
    assert_eq!(packet.ship_count, Ok(Some(3)));
    assert_eq!(sink.headers, vec![(7, Ok(3))]);
    assert_eq!(sink.finishes, vec![(7, Ok(()))]);
    assert_eq!(
        sink.ships
            .iter()
            .map(|row| (row.1, row.2, row.3, row.4))
            .collect::<Vec<_>>(),
        vec![
            (0, 0x35000, Ok(handle), Ok(2)),
            (1, 0x35000, Ok(handle), Ok(2)),
            (2, 0x37000, Ok(handle.wrapping_add(1_u64 << 32)), Ok(3))
        ]
    );
    assert_eq!(memory.calls(TASK + ctask_force::SHIPS), 1);
    assert_eq!(memory.calls(0x35000 + cship::CLASS_DATABASE_ID), 2);
    assert_eq!(memory.calls(TASK + cunit::STAT_BLOCK), 1);
}

#[test]
fn mixed_actual_terrain_speed_borrows_original_class_runs_independently() {
    let mut memory = mission_risk_fixture();
    memory.i64(0x34100 + 0xe8 + 0x20, 7_000);
    memory.i64(RISK_TERRAIN + 0x168 + 0x20, 13_000);
    let packet = mission_risk_reader(&memory).capture_mission_risk(TASK, 17, Ok(true), Ok(()));
    assert_eq!(packet.actual_terrain_speed, Ok(Some(9_000)));
    assert_eq!(memory.calls(0x34100 + 0xe8 + 0x20), 1);
    assert_eq!(memory.calls(RISK_TERRAIN + 0x168 + 0x20), 1);
    assert_eq!(memory.calls(TASK + ctask_force::SHIPS), 1);
    assert_eq!(memory.calls(STATS + 8), 1);

    memory.fault = Some((0x34100 + 0xe8 + 0x20, 8));
    let packet = mission_risk_reader(&memory).capture_mission_risk(TASK, 18, Ok(true), Ok(()));
    assert!(packet.actual_terrain_speed.is_err());
    assert!(packet.combined_detection.is_ok());
    assert!(packet.speed_modifier.is_ok());
}

fn motion_mission_risk_fixture(route_count: u32) -> Fixture {
    let mut memory = mission_risk_fixture();
    memory.array(STATE + crate::cgame_state::PROVINCES, 0x980, 4);
    memory.array(TASK + cunit::ORDINARY_ROUTE_DATA, 0x4800, route_count);
    memory.u32(0x4800, 2);
    memory
}

fn assert_mission_risk_graph_read_once(memory: &Fixture) {
    for address in [
        TASK + cunit::ROSTER_OWNER,
        COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR,
        TASK + cunit::LOCATION,
        TASK + ctask_force::SHIPS,
        RISK_CLASS_TREE,
        RISK_TERRAIN + 0xb8,
        STATE + crate::cgame_state::WEATHER_MANAGER,
        RISK_WEATHER_RECORD + crate::cweather_manager::region_weather::MODIFIERS,
        TASK + mission::LOCAL_MODIFIERS,
        0x8000 + mission::LEADER_MODIFIERS,
        TASK + ctask_force::ATTACHED_HEADQUARTERS,
        RISK_METADATA_ROOT,
    ] {
        assert_eq!(
            memory.calls(address),
            1,
            "duplicate graph read at {address:x}"
        );
    }
    for wrapper in [RISK_CLASS_TREE - 0x10, RISK_TERRAIN + 0xa8] {
        assert_eq!(
            memory.calls(wrapper),
            0,
            "wrapper read as accumulator at {wrapper:x}"
        );
    }
    for index in 0..2 {
        for ordinal in 0..mission::UNIT_LEADER_SOURCES.len() {
            let source = 0xe000 + index * 0x1000 + ordinal * 0x200;
            assert_eq!(memory.calls(source + mission::SOURCE_MODIFIERS), 1);
        }
    }
}

fn assert_mission_risk_skips_eta_fields(memory: &Fixture) {
    assert_eq!(memory.observed(STATS + mission::STAT_RANGE, 8), 0);
    for address in [
        TASK + mission::UNDERWAY,
        TASK + cunit::EXILED,
        TASK + cunit::STRATEGIC_REDEPLOYMENT,
    ] {
        assert_eq!(
            memory.calls(address),
            0,
            "risk-only reached ETA field at {address:x}"
        );
    }
}

#[test]
fn mission_risk_combines_country_terrain_weather_local_leader_and_headquarters_once() {
    let memory = mission_risk_fixture();
    let (eta, owner, risk) =
        mission_risk_reader(&memory).capture_with_mission_risk(TASK, 23, Ok(true), Ok(()));
    assert_eq!((eta.sample_hour, risk.sample_hour), (23, 23));
    assert_eq!(owner.unwrap().id, 1);
    assert_eq!(eta.speed_modifier, Ok(1_420));
    assert_eq!(eta.modified_range, Ok(1_000_600));
    assert_eq!(risk.combined_detection, Ok(Some(RISK_COMBINED)));
    assert!(risk.combined_detection.unwrap().unwrap() < -100_000);
    assert_mission_risk_graph_read_once(&memory);
    assert_eq!(memory.calls(TASK + cunit::STAT_BLOCK), 1);
    assert_eq!(
        memory.calls(META + keys::NAVAL_DETECTION as usize * metadata::STRIDE + metadata::FLAGS),
        1
    );
}

#[test]
fn mission_risk_false_demand_failed_demand_and_guard_skip_risk_metadata() {
    for (demand, guard, expected) in [
        (Ok(false), Ok(()), Ok(None)),
        (
            Err("original risk admission unreadable"),
            Ok(()),
            Err("original risk admission unreadable"),
        ),
        (
            Ok(true),
            Err("risk layout mismatch"),
            Err("risk layout mismatch"),
        ),
    ] {
        let memory = mission_risk_fixture();
        let (eta, _, risk) =
            mission_risk_reader(&memory).capture_with_mission_risk(TASK, 24, demand, guard);
        assert_eq!(risk.combined_detection, expected);
        assert_eq!(
            (eta.speed_modifier, eta.modified_range),
            (Ok(1_420), Ok(1_000_600))
        );
        assert_eq!(
            memory.calls(
                META + keys::NAVAL_DETECTION as usize * metadata::STRIDE
                    + metadata::FEATURE_SELECTOR
            ),
            0
        );
        assert_eq!(
            memory
                .calls(META + keys::NAVAL_DETECTION as usize * metadata::STRIDE + metadata::FLAGS),
            0
        );
    }
}

#[test]
fn motion_mission_risk_idle_admission_shares_eta_graph_without_an_ordinary_route() {
    let memory = motion_mission_risk_fixture(0);
    let mut rows = vec![ctask_force::MapMotionRow::default(); 1];
    let mut paths = vec![];
    let mut combats = cunit::FirstCombatMemo::new(1);
    let mut collector = ctask_force::MapMotionCollector::new(
        &memory,
        TERRAIN_IMAGE,
        STATE,
        &mut rows,
        &mut paths,
        &mut combats,
    )
    .with_fresh_hour(29)
    .with_fresh_modifier_guard(Ok(()));
    let risk = collector
        .visit_with_mission_risk(TASK, 7, Ok(true), Ok(()))
        .unwrap();
    let walk = collector.finish(None);
    assert_eq!(walk.outcome, engine_native_memory::walk::Outcome::Rows { len: 1 });
    assert_eq!((walk.paths_len, walk.required_paths), (0, 0));
    assert_eq!(rows[0].ordinary_len, 0);
    assert_eq!(rows[0].fresh.unwrap().sample_hour, 29);
    assert_eq!(rows[0].fresh.unwrap().speed_modifier, Ok(1_420));
    assert_eq!(risk.combined_detection, Ok(Some(RISK_COMBINED)));
    assert_eq!(risk.sample_hour, 29);
    assert_mission_risk_graph_read_once(&memory);
    assert_eq!(memory.calls(TASK + cunit::STAT_BLOCK), 1);
}

#[test]
fn motion_mission_risk_missing_hour_refuses_packet_without_reading_fresh_graph() {
    let memory = motion_mission_risk_fixture(0);
    let mut rows = vec![ctask_force::MapMotionRow::default(); 1];
    let mut paths = vec![];
    let mut combats = cunit::FirstCombatMemo::new(1);
    let mut collector = ctask_force::MapMotionCollector::new(
        &memory,
        TERRAIN_IMAGE,
        STATE,
        &mut rows,
        &mut paths,
        &mut combats,
    );
    assert_eq!(
        collector.visit_with_mission_risk(TASK, 7, Ok(true), Ok(())),
        Err("fresh task-force risk sample hour unavailable")
    );
    let walk = collector.finish(None);
    assert_eq!(walk.outcome, engine_native_memory::walk::Outcome::Rows { len: 1 });
    assert!(rows[0].fresh.is_none());
    assert_eq!(memory.calls(TASK + cunit::ROSTER_OWNER), 0);
    assert_eq!(memory.calls(COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR), 0);
    assert_eq!(memory.calls(RISK_METADATA_ROOT), 0);
    assert_mission_risk_skips_eta_fields(&memory);
}

#[test]
fn mission_risk_present_native_zero_is_reached_and_demands_metadata() {
    let risk_flags = META + keys::NAVAL_DETECTION as usize * metadata::STRIDE + metadata::FLAGS;
    for (demand, metadata_fault, expected, metadata_reads) in [
        (Ok(true), false, Ok(Some(0)), 1),
        (Ok(false), false, Ok(None), 0),
        (
            Ok(true),
            true,
            Err("fresh task-force operand unreadable"),
            1,
        ),
    ] {
        let mut memory = fixture();
        memory.accumulator(
            COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR,
            0x1800,
            &[(keys::NAVAL_DETECTION, 0)],
        );
        if metadata_fault {
            memory.fault = Some((risk_flags, 4));
        }
        let risk = verified_reader(&memory).capture_mission_risk(TASK, 34, demand, Ok(()));
        assert_eq!(risk.sample_hour, 34);
        assert_eq!(risk.combined_detection, expected);
        assert_eq!(memory.calls(risk_flags), metadata_reads);
        if demand == Ok(false) {
            assert!(memory.reads.borrow().is_empty());
        }
    }
}

#[test]
fn mission_risk_full_modifier_union_and_stat_leaves_share_original_observations() {
    let mut memory = mission_risk_fixture();
    let mut values = vec![
        (0x19, 119),
        (KEYS[0], 300),
        (keys::NAVAL_DETECTION, -120_001),
        (0x55, -55),
        (KEYS[1], 900),
        (0x108, 108),
        (0x19f, -199),
        (KEYS[3], -50_000),
    ];
    values.sort_unstable_by_key(|&(key, _)| key);
    memory.accumulator(COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, 0x1800, &values);
    memory.i64(STATS + 0x138, -138);
    memory.i64(STATS + 0x148, i64::MIN);
    memory.i64(STATS + 0x150, i64::MAX);
    memory.i64(STATS + 0x160, 160);
    let (eta, _, risk) =
        mission_risk_reader(&memory).capture_with_mission_risk(TASK, 39, Ok(true), Ok(()));
    assert_eq!(risk.combined_detection, Ok(Some(RISK_COMBINED)));
    assert_eq!(risk.coordination, Ok(Some(119)));
    assert_eq!(risk.spotting_chance, Ok(Some(-55)));
    assert_eq!(risk.night_spotting_chance, Ok(Some(108)));
    assert_eq!(risk.visibility, Ok(Some(-199)));
    assert_eq!(risk.speed_base, eta.base_speed.map(Some));
    assert_eq!(risk.speed_modifier, eta.speed_modifier.map(Some));
    assert_eq!(risk.ship_count, Ok(Some(3)));
    let stats = risk.stats.unwrap().unwrap();
    assert_eq!(
        (
            stats.detection_138,
            stats.visibility_148,
            stats.visibility_150,
            stats.carrier_detection_160
        ),
        (Ok(-138), Ok(i64::MIN), Ok(i64::MAX), Ok(160))
    );
    assert_mission_risk_graph_read_once(&memory);
    for offset in [cunit::STAT_BLOCK, ctask_force::CURRENT_FUEL_USAGE] {
        assert_eq!(memory.calls(TASK + offset), 1);
    }
    for offset in [0x138, 0x148, 0x150, 0x160, 0x1a8] {
        assert_eq!(memory.calls(STATS + offset), 1);
    }
}

#[test]
fn original_counter_risk_preserves_signed_count_and_owner_from_one_motion_attempt() {
    for (count, reached) in [(i32::MIN, true), (-1, true), (0, true), (1, false)] {
        let mut memory = motion_mission_risk_fixture(0);
        memory.u32(TASK + cunit::COMBAT_REFERENCE_COUNT, count as u32);
        let mut rows = vec![ctask_force::MapMotionRow::default(); 1];
        let mut paths = vec![];
        let mut combats = cunit::FirstCombatMemo::new(1);
        let mut collector = ctask_force::MapMotionCollector::new(
            &memory,
            TERRAIN_IMAGE,
            STATE,
            &mut rows,
            &mut paths,
            &mut combats,
        )
        .with_fresh_hour(36)
        .with_fresh_modifier_guard(Ok(()));
        let mut observed_count = None;
        let mut owner = None;
        let risk = collector
            .visit_with_original_counter_risk_observed(
                TASK,
                7,
                Ok(255),
                Ok(()),
                &mut observed_count,
                &mut owner,
            )
            .unwrap();
        let walk = collector.finish(None);
        assert_eq!(observed_count, Some(Ok(count)));
        assert_eq!(owner, Some(Ok(7)));
        assert_eq!(
            risk.combined_detection,
            Ok(reached.then_some(RISK_COMBINED))
        );
        assert_eq!(
            memory.calls(TASK + cunit::COMBAT_REFERENCE_DATA),
            1 + usize::from(count == 0)
        );
        assert_eq!(memory.calls(TASK + cunit::COMBAT_REFERENCE_COUNT), 0);
        assert_eq!(memory.calls(TASK + cunit::LOGICAL_OWNER), 1);
        if count == 0 {
            assert_eq!(walk.outcome, engine_native_memory::walk::Outcome::Rows { len: 1 });
        } else {
            assert_eq!(
                walk.outcome,
                engine_native_memory::walk::Outcome::Unavailable {
                    reason: "unit combat vector invalid"
                }
            );
        }
        if reached {
            assert_mission_risk_graph_read_once(&memory);
        } else {
            assert_eq!(memory.calls(RISK_METADATA_ROOT), 0);
        }
    }
}
