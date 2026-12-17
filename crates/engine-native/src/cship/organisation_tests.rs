use super::*;
use crate::{ccountry, cgame_state};
use engine_native_parts::{modifier_accumulator, modifier_definition as md};
use engine_native_memory::modifier_cache::Value;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

fn maximum_organisation(
    memory: &impl Memory,
    base: usize,
    ship: usize,
) -> Result<i64, &'static str> {
    read_maximum_organisation_memo(memory, base, ship, &mut OrganisationMemo::default())
}

const IMAGE: usize = 0x140000000;
const SHIP: usize = 0x1000;
const TASK: usize = 0x2000;
const GAME: usize = 0x3000;
const COUNTRY: usize = 0x5000;
#[derive(Clone)]
struct Fixture {
    bytes: BTreeMap<usize, u8>,
    calls: Cell<usize>,
    copied: Cell<usize>,
}
impl Fixture {
    fn put(&mut self, p: usize, v: &[u8]) {
        for (i, &b) in v.iter().enumerate() {
            self.bytes.insert(p + i, b);
        }
    }
    fn word(&mut self, p: usize, v: u64) {
        self.put(p, &v.to_le_bytes());
    }
    fn dword(&mut self, p: usize, v: u32) {
        self.put(p, &v.to_le_bytes());
    }
    fn array(&mut self, p: usize, data: usize, count: u32) {
        self.word(p, data as u64);
        self.dword(p + 8, count);
        self.dword(p + 12, count);
    }
    fn modifier(&mut self, p: usize, data: usize, values: &[(u32, i64)]) {
        self.array(p, data, values.len() as u32);
        for (i, &(key, value)) in values.iter().enumerate() {
            self.dword(data + i * 16, key);
            self.word(data + i * 16 + 8, value as u64);
        }
    }
}
impl Memory for Fixture {
    fn copy(&self, p: usize, out: &mut [u8]) -> bool {
        self.calls.set(self.calls.get() + 1);
        self.copied.set(self.copied.get() + out.len());
        for (i, b) in out.iter_mut().enumerate() {
            let Some(v) = self.bytes.get(&(p + i)) else {
                return false;
            };
            *b = *v;
        }
        true
    }
}
struct Snapshotted<'a, M> {
    source: &'a M,
    arena: RefCell<modifier_accumulator::SnapshotArena>,
    lookups: Cell<usize>,
}
impl<M: Memory> Memory for Snapshotted<'_, M> {
    fn copy(&self, p: usize, out: &mut [u8]) -> bool {
        self.source.copy(p, out)
    }
    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.source.copy_scattered(addresses, destinations)
    }
    fn modifier_accumulator_value(
        &self,
        address: usize,
        key: u32,
    ) -> Option<Result<Value, &'static str>> {
        self.lookups.set(self.lookups.get() + 1);
        let mut arena = self.arena.borrow_mut();
        Some(
            arena
                .capture_at(self.source, address, key)
                .and_then(|observation| arena.value(observation)),
        )
    }
}
fn fixture() -> Fixture {
    let mut f = Fixture {
        bytes: BTreeMap::new(),
        calls: Cell::new(0),
        copied: Cell::new(0),
    };
    f.put(0x1000, &vec![0; 0x20000]);
    f.word(SHIP, (IMAGE + VTABLE_RVA.0) as u64);
    f.word(SHIP + HANDLE, (42 << 32) | 51);
    f.word(SHIP + TASK_FORCE, TASK as u64);
    f.word(TASK, (IMAGE + ctask_force::VTABLE_RVA.0) as u64);
    f.dword(TASK + cunit::ROSTER_OWNER, 1);
    f.word(IMAGE + cgame_state::SINGLETON_RVA.0, GAME as u64);
    f.array(GAME + cgame_state::COUNTRIES, 0x4000, 2);
    f.word(0x4008, COUNTRY as u64);
    f.array(GAME + cgame_state::COUNTRY_LINKS, 0x4100, 2);
    f.dword(0x4104, 1);
    f.word(COUNTRY, (IMAGE + ccountry::VTABLE_RVA.0) as u64);
    f.dword(COUNTRY + ccountry::ID, 1);
    f.word(SHIP + 0x8f8, 0x7000);
    f.word(TASK + 0x640, 0x8000);
    f.word(0x8000, 0x8000);
    f.put(0x8019, &[1]);
    f.word(IMAGE + md::TABLE_RVA.0, 0x9000);
    f.word(SHIP + BASE_ORGANISATION, 10_000_000);
    f.modifier(
        COUNTRY + 0x5b8,
        0x6000,
        &[(0x46, 100000), (0x47, 10000), (0x27e, 20000)],
    );
    f
}

fn support_fixture() -> Fixture {
    use engine_native_parts::{
        creference_registry as registry,
        reference_bucket as bucket,
    };
    let mut f = fixture();
    let handle = (2_u64 << 32) | 7;
    f.array(TASK + 0x728, 0x12000, 1);
    f.word(0x12000, 0x12100);
    f.word(0x12140, 0x12200);
    f.word(0x12208, handle);
    f.word(IMAGE + registry::LOW_ROOTS_RVA.0 + 7 * 8, 0x14000);
    f.word(0x14000 + registry::ENTRIES, 0x15000);
    f.dword(0x14000 + registry::COUNT, 1);
    f.dword(0x14000 + registry::MASK, 7);
    f.put(0x14000 + registry::OVERFLOW_DISTANCE, &[5]);
    f.put(0x15000 + 13 * bucket::STRIDE + bucket::DISTANCE, &[255]);
    let hash = handle
        .rotate_left(32)
        .wrapping_mul(registry::HASH_MULTIPLIER);
    let first = ((hash >> 32) as u32 ^ hash as u32) & 7;
    let cell = 0x15000 + first as usize * bucket::STRIDE;
    f.put(cell + bucket::DISTANCE, &[1]);
    f.word(cell + 8, handle);
    f.word(cell + 16, 0x17000);
    f.word(0x17000, (IMAGE + crate::ccharacter::VTABLE_RVA.0) as u64);
    f.word(0x17000 + crate::ccharacter::UNIT_LEADER, 0x18000);
    f.word(0x18000, (IMAGE + engine_native_parts::cnavy_leader::VTABLE_RVA.0) as u64);
    f.dword(0x18000 + crate::cunit_leader::CATEGORY, 2);
    for (index, offset) in [0xf70, 0xf80, 0xfa0, 0xf90].into_iter().enumerate() {
        let definition = 0x1a000 + index * 0x200;
        f.word(0x18000 + offset, definition as u64);
        f.modifier(
            definition + 0xe0,
            definition + 0x100,
            &[(0x46, 3), (0x47, 4), (0x1bb, 6), (0x27e, 5)],
        );
    }
    f
}

const PROVINCE: usize = 0x22000;
const PROVINCE_DEFINITION: usize = 0x23000;
const TERRAIN_SOURCE: usize = 0x24000;
const TERRAIN: usize = 0x25000;
const TERRAIN_ROWS: usize = 0x26000;
const TERRAIN_BUCKET: usize = 0x27000;
const WEATHER: usize = 0x28000;
const FLEET: usize = 0x2c000;
const LEADER: usize = 0x2e000;
const CLASS_ROWS: usize = 0x30000;

fn shared_sources_fixture() -> Fixture {
    use engine_native_parts::{
        creference_registry as registry,
        reference_bucket as bucket,
    };
    let mut f = fixture();
    f.put(PROVINCE, &vec![0; 0x20000]);
    f.word(TASK + cunit::LOCATION, PROVINCE as u64);
    f.word(PROVINCE, (IMAGE + crate::cprovince::VTABLE_RVA.0) as u64);
    f.word(PROVINCE + 0xc8, PROVINCE_DEFINITION as u64);
    f.word(PROVINCE_DEFINITION + 0x30, TERRAIN_SOURCE as u64);
    f.word(TERRAIN_SOURCE + 0x130, TERRAIN as u64);
    f.word(TERRAIN, (IMAGE + engine_native_parts::cterrain_type::VTABLE_RVA.0) as u64);
    f.put(TERRAIN + 0x10, &[1]);
    f.dword(SHIP + CLASS_DATABASE_ID, 9);
    f.word(TERRAIN + 0x1b8, TERRAIN_BUCKET as u64);
    f.put(TERRAIN + 0x1c8, &[1]);
    f.put(TERRAIN_BUCKET, &[1]);
    f.dword(TERRAIN_BUCKET + 4, 9);
    f.array(TERRAIN + 0x198, TERRAIN_ROWS, 1);
    f.modifier(
        TERRAIN_ROWS + 0x38,
        0x34000,
        &[(0x46, 101), (0x47, 103), (0x1bb, 109), (0x27e, 107)],
    );
    f.word(GAME + cgame_state::WEATHER_MANAGER, WEATHER as u64);
    f.word(
        WEATHER,
        (IMAGE + crate::cweather_manager::VTABLE_RVA.0) as u64,
    );
    f.array(WEATHER + 0x40, 0x29000, 1);
    f.array(WEATHER + 0x370, 0x2a000, 1);
    f.word(SHIP + 0x270, 100000);

    let handle = (2_u64 << 32) | 7;
    f.word(TASK + ctask_force::FLEET, FLEET as u64);
    f.word(FLEET, (IMAGE + crate::cfleet::VTABLE_RVA.0) as u64);
    f.word(FLEET + 0xb0, handle);
    f.word(IMAGE + registry::LOW_ROOTS_RVA.0 + 7 * 8, 0x14000);
    f.word(0x14000 + registry::ENTRIES, 0x15000);
    f.dword(0x14000 + registry::COUNT, 1);
    f.dword(0x14000 + registry::MASK, 7);
    f.put(0x14000 + registry::OVERFLOW_DISTANCE, &[5]);
    f.put(0x15000 + 13 * bucket::STRIDE + bucket::DISTANCE, &[255]);
    let hash = handle
        .rotate_left(32)
        .wrapping_mul(registry::HASH_MULTIPLIER);
    let first = ((hash >> 32) as u32 ^ hash as u32) & 7;
    let cell = 0x15000 + first as usize * bucket::STRIDE;
    f.put(cell + bucket::DISTANCE, &[1]);
    f.word(cell + 8, handle);
    f.word(cell + 16, LEADER as u64);
    f.word(LEADER, (IMAGE + engine_native_parts::cnavy_leader::VTABLE_RVA.0) as u64);
    f.modifier(
        LEADER + 0x418,
        0x33000,
        &[(0x46, 11), (0x47, 13), (0x1bb, 19), (0x27e, 17)],
    );
    f.dword(SHIP + 0x60c, 2);
    f.array(LEADER + 0x148, CLASS_ROWS, 2);
    f.dword(CLASS_ROWS + 8, 1);
    f.dword(CLASS_ROWS + 0xd0 + 8, 2);
    f.modifier(
        CLASS_ROWS + 0xd0 + 0x20,
        0x35000,
        &[(0x46, 47), (0x47, 53), (0x1bb, 61), (0x27e, 59)],
    );
    f
}

fn weather_fixture() -> Fixture {
    let mut f = shared_sources_fixture();
    f.modifier(
        COUNTRY + 0x5b8,
        0x6000,
        &[
            (0x46, 100000),
            (0x47, 10000),
            (0x248, -25000),
            (0x27e, 20000),
        ],
    );
    for (address, entries, values) in [
        (0x29000 + 0x58, 0x37000, [50, 60, 70, 80]),
        (0x2a000 + 0x280, 0x37100, [11, 13, 17, 19]),
        (TASK + 0x668, 0x37200, [23, 29, 31, 37]),
    ] {
        f.modifier(
            address,
            entries,
            &[
                (0x46, values[0]),
                (0x47, values[1]),
                (0x1bb, values[3]),
                (0x27e, values[2]),
            ],
        );
    }
    f.array(SHIP + 0x918, 0x36000, 1);
    f.word(0x36000, 0x7400);
    f.dword(0x36008, 1);
    f.modifier(0x7400 + 0x98, 0x36100, &[(0x46, 100000)]);
    f
}

fn current_task_terms(memory: &impl Memory, memo: &mut OrganisationMemo) -> TaskTerms {
    let task = TaskForceFields {
        pointer: TASK,
        vtable: (IMAGE + ctask_force::VTABLE_RVA.0) as u64,
        handle: 0,
        roster_owner: 1,
        location: read::<u64>(memory, TASK + cunit::LOCATION).unwrap() as usize,
        fleet: read::<u64>(memory, TASK + ctask_force::FLEET).unwrap() as usize,
        mine_exposure: 0,
        modifiers: TASK + 0x668,
        influences_count: Some(0),
    };
    read_task_terms(memory, IMAGE, &task, memo)
        .unwrap()
        .unwrap()
}

#[test]
fn organisation_certified_operands_match_direct_after_task_terms_change() {
    use engine_native_memory::read_census::ReadCensus;
    for factor in [100000_i64, 25000, -1, i64::MIN, i64::MAX] {
        let mut f = weather_fixture();
        f.word(SHIP + 0x270, factor as u64);
        f.modifier(SHIP + 0x750, 0x6100, &[(0x46, 33333), (0x1bb, -50000)]);
        f.modifier(0x7000 + 0x1b0, 0x6200, &[(0x46, -33333)]);
        let mut memo = OrganisationMemo::default();
        let before = read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo).unwrap();
        let held = memo.organisation_operands(SHIP).unwrap();
        assert!(memo.organisation_operands(SHIP + 8).is_none());

        const MOVED: usize = 0x40000;
        f.word(TASK + cunit::LOCATION, MOVED as u64);
        f.word(MOVED, (IMAGE + crate::cprovince::VTABLE_RVA.0) as u64);
        f.word(MOVED + 0xc8, PROVINCE_DEFINITION as u64);
        f.dword(MOVED + crate::cprovince::ID, 0);
        f.modifier(TASK + 0x668, 0x37200, &[(0x46, 700000), (0x1bb, 25000)]);
        let expected = maximum_organisation(&f, IMAGE, SHIP).unwrap();
        if factor == 100000 {
            assert_ne!(before, expected);
        }
        let mut memo = OrganisationMemo::default();
        let terms = current_task_terms(&f, &mut memo);
        let census = ReadCensus::new(&f);
        assert_eq!(
            read_maximum_organisation_from_terms(&census, IMAGE, SHIP, &held, &terms, &mut memo),
            Ok(Some(expected)),
        );
        let carried_calls = census.calls();
        assert_eq!(memo.organisation_operands(SHIP), Some(held));

        for address in [
            SHIP,
            SHIP + HANDLE,
            SHIP + CLASS_DATABASE_ID,
            SHIP + 0x270,
            SHIP + BASE_ORGANISATION,
            SHIP + 0x60c,
            SHIP + TASK_FORCE,
            SHIP + 0x750,
            SHIP + 0x8f8,
            SHIP + 0x918,
            0x7000 + 0x1b0,
            0x6100,
            0x6200,
        ] {
            f.bytes.remove(&address);
        }
        let mut memo = OrganisationMemo::default();
        let terms = current_task_terms(&f, &mut memo);
        assert_eq!(
            read_maximum_organisation_from_terms(&f, IMAGE, SHIP, &held, &terms, &mut memo),
            Ok(Some(expected)),
        );
        let fresh = weather_fixture();
        let census = ReadCensus::new(&fresh);
        assert!(maximum_organisation(&census, IMAGE, SHIP).is_ok());
        assert!(carried_calls < census.calls());
    }
}

#[test]
fn organisation_certified_operands_reread_critical_and_class_sources() {
    let mut f = weather_fixture();
    let mut memo = OrganisationMemo::default();
    let before = read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo).unwrap();
    let held = memo.organisation_operands(SHIP).unwrap();
    f.dword(0x36008, 3);
    f.modifier(0x7400 + 0x98, 0x36100, &[(0x46, 33333), (0x1bb, -50000)]);
    f.modifier(TERRAIN_ROWS + 0x38, 0x34000, &[(0x46, 44444)]);
    f.modifier(CLASS_ROWS + 0xd0 + 0x20, 0x35000, &[(0x46, 55555)]);
    let expected = maximum_organisation(&f, IMAGE, SHIP).unwrap();
    assert_ne!(before, expected);
    let mut memo = OrganisationMemo::default();
    let terms = current_task_terms(&f, &mut memo);
    assert_eq!(
        read_maximum_organisation_from_terms(&f, IMAGE, SHIP, &held, &terms, &mut memo),
        Ok(Some(expected)),
    );
    for address in [
        0x36008,
        0x36000,
        0x7400 + 0x98,
        0x36100,
        TERRAIN_BUCKET + 4,
        CLASS_ROWS + 0xd0 + 0x20,
    ] {
        let mut faulted = f.clone();
        faulted.bytes.remove(&address);
        let expected = maximum_organisation(&faulted, IMAGE, SHIP).unwrap_err();
        let mut memo = OrganisationMemo::default();
        let terms = current_task_terms(&faulted, &mut memo);
        assert_eq!(
            read_maximum_organisation_from_terms(&faulted, IMAGE, SHIP, &held, &terms, &mut memo),
            Err(expected),
            "uncertified source {address:#x}",
        );
        assert!(memo.organisation_operands(SHIP).is_none());
    }
}

#[test]
fn organisation_certified_operands_apply_current_own_only_feature_eligibility() {
    use engine_native_memory::read_census::ReadCensus;
    let mut f = fixture();
    f.modifier(SHIP + 0x750, 0x6100, &[(0x1bb, -50000)]);
    f.array(SHIP + 0x918, 0x6300, 1);
    f.word(0x6300, 0x7400);
    f.dword(0x6308, 1);
    f.modifier(0x7400 + 0x98, 0x6400, &[(0x46, 100000)]);
    f.dword(0x9000 + 0x1bb * md::STRIDE + md::FEATURE_SELECTOR, 4);
    f.word(
        IMAGE + md::ELIGIBILITY_CALLBACK_RVA.0,
        (IMAGE + md::ELIGIBILITY_FLAGS_GETTER_RVA.0) as u64,
    );
    f.dword(IMAGE + md::TRADE_FEATURE_FLAGS_RVA.0, 0);
    let mut memo = OrganisationMemo::default();
    let before = read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo).unwrap();
    let held = memo.organisation_operands(SHIP).unwrap();
    let old_terms = current_task_terms(&f, &mut OrganisationMemo::default());
    f.dword(IMAGE + md::TRADE_FEATURE_FLAGS_RVA.0, 4);
    let expected = maximum_organisation(&f, IMAGE, SHIP).unwrap();
    assert_ne!(before, expected);
    let mut memo = OrganisationMemo::default();
    let terms = current_task_terms(&f, &mut memo);
    assert_eq!(
        terms, old_terms,
        "the changed key is absent from task terms"
    );
    let census = ReadCensus::new(&f);
    assert_eq!(
        organisation_modifier_guard_matches(&census, IMAGE, held.modifier_guard(), &mut memo),
        Ok(false)
    );
    let calls = census.calls();
    assert!(calls > 0);
    assert_eq!(
        organisation_modifier_guard_matches(&census, IMAGE, held.modifier_guard(), &mut memo),
        Ok(false)
    );
    assert_eq!(census.calls(), calls, "a guard is checked once per capture");
    assert_eq!(
        read_maximum_organisation_from_terms(&f, IMAGE, SHIP, &held, &terms, &mut memo),
        Ok(Some(expected)),
    );
    let current = memo.organisation_operands(SHIP).unwrap();
    assert_ne!(current.modifier_guard(), held.modifier_guard());
    assert_eq!(
        organisation_modifier_guard_matches(&f, IMAGE, current.modifier_guard(), &mut memo),
        Ok(true)
    );

    let mut faulted = f.clone();
    faulted.bytes.remove(&(IMAGE + md::TRADE_FEATURE_FLAGS_RVA.0));
    let mut memo = OrganisationMemo::default();
    let terms = current_task_terms(&faulted, &mut memo);
    assert_eq!(
        organisation_modifier_guard_matches(&faulted, IMAGE, held.modifier_guard(), &mut memo),
        Err("modifier feature flags unreadable")
    );
    assert_eq!(
        read_maximum_organisation_from_terms(&faulted, IMAGE, SHIP, &held, &terms, &mut memo),
        maximum_organisation(&faulted, IMAGE, SHIP).map(Some),
    );
    let mut memo = OrganisationMemo::default();
    let census = ReadCensus::new(&faulted);
    assert_eq!(
        organisation_modifier_guard_matches(&census, IMAGE, 0, &mut memo),
        Ok(true)
    );
    assert_eq!(census.calls(), 0, "absent own keys need no metadata");
}

#[test]
fn organisation_memo_shares_country_and_support_but_reads_current_ship_terms() {
    let mut f = support_fixture();
    let mut memo = OrganisationMemo::default();
    let first = read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo).unwrap();
    assert_eq!(
        first,
        organisation_maximum(10_000_000, [100012, 10016, 20020])
    );
    assert_eq!(memo.country, Some((COUNTRY, [100000, 10000, 20000, 0])));
    assert_eq!(memo.support, Some((TASK, [12, 16, 20, 24])));
    let cold = f.calls.replace(0);
    assert_eq!(
        read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo),
        Ok(first)
    );
    assert!(f.calls.get() < cold);

    f.word(SHIP + BASE_ORGANISATION, 5_000_001);
    f.modifier(SHIP + 0x750, 0x6100, &[(0x46, 33333), (0x1bb, -50000)]);
    f.modifier(0x7000 + 0x1b0, 0x6200, &[(0x47, 777)]);
    f.array(SHIP + 0x918, 0x6300, 1);
    f.word(0x6300, 0x7400);
    f.dword(0x6308, 3);
    f.modifier(0x7400 + 0x98, 0x6400, &[(0x46, 33333)]);
    let current = maximum_organisation(&f, IMAGE, SHIP).unwrap();
    assert_ne!(current, first);
    assert_eq!(
        read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo),
        Ok(current)
    );

    const OTHER_TASK: usize = 0x22000;
    f.put(OTHER_TASK, &[0; 0x900]);
    f.word(OTHER_TASK, (IMAGE + ctask_force::VTABLE_RVA.0) as u64);
    f.dword(OTHER_TASK + cunit::ROSTER_OWNER, 1);
    f.word(OTHER_TASK + 0x640, 0x8000);
    f.word(SHIP + TASK_FORCE, OTHER_TASK as u64);
    let other = maximum_organisation(&f, IMAGE, SHIP).unwrap();
    assert_ne!(other, current);
    assert_eq!(
        read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo),
        Ok(other)
    );
    assert_eq!(memo.support, Some((OTHER_TASK, [0; 4])));

    const OTHER_COUNTRY: usize = 0x24000;
    f.put(OTHER_COUNTRY, &[0; 0xc00]);
    f.array(GAME + cgame_state::COUNTRIES, 0x4000, 3);
    f.array(GAME + cgame_state::COUNTRY_LINKS, 0x4100, 3);
    f.word(0x4010, OTHER_COUNTRY as u64);
    f.dword(0x4108, 2);
    f.word(OTHER_COUNTRY, (IMAGE + ccountry::VTABLE_RVA.0) as u64);
    f.dword(OTHER_COUNTRY + ccountry::ID, 2);
    f.dword(OTHER_TASK + cunit::ROSTER_OWNER, 2);
    let other = maximum_organisation(&f, IMAGE, SHIP).unwrap();
    assert_eq!(
        read_maximum_organisation_memo(&f, IMAGE, SHIP, &mut memo),
        Ok(other)
    );
    assert_eq!(memo.country, Some((OTHER_COUNTRY, [0; 4])));
}

const NATIVE_KEYS: [u32; 4] = [0x46, 0x47, 0x27e, 0x1bb];
const ACCUMULATOR: usize = COUNTRY + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR;
const ENTRIES: usize = 0x6000;
const METADATA: usize = 0x9000;

fn scalar_values(memory: &impl Memory) -> Result<[i64; 4], &'static str> {
    let mut values = [0; 4];
    for (value, key) in values.iter_mut().zip(NATIVE_KEYS) {
        *value =
            modifier_accumulator::lookup_effective_at(memory, IMAGE, ACCUMULATOR, key)?.effective;
    }
    Ok(values)
}



#[test]
fn organisation_batch_preserves_metadata_rules_and_full_graph_fixed5_results() {
    struct Scalar<'a>(&'a Fixture);
    impl Memory for Scalar<'_> {
        fn copy(&self, p: usize, out: &mut [u8]) -> bool {
            self.0.copy(p, out)
        }
        fn modifier_accumulator_value(
            &self,
            address: usize,
            key: u32,
        ) -> Option<Result<Value, &'static str>> {
            Some(modifier_accumulator::lookup_at(self.0, address, key))
        }
    }
    let mut f = fixture();
    assert_eq!(maximum_organisation(&f, IMAGE, SHIP), Ok(13_130_000));
    assert_eq!(
        maximum_organisation(&Scalar(&f), IMAGE, SHIP),
        Ok(13_130_000)
    );
    f.modifier(
        ACCUMULATOR,
        ENTRIES,
        &[(0x46, 200001), (0x47, -1), (0x1bb, -50000), (0x27e, 20000)],
    );
    f.dword(METADATA + 0x46 * md::STRIDE + md::FLAGS, md::CLAMP_MAXIMUM);
    f.dword(METADATA + 0x47 * md::STRIDE + md::FEATURE_SELECTOR, 4);
    f.word(
        IMAGE + md::ELIGIBILITY_CALLBACK_RVA.0,
        (IMAGE + md::ELIGIBILITY_FLAGS_GETTER_RVA.0) as u64,
    );
    for enabled in [false, true] {
        f.dword(
            IMAGE + md::TRADE_FEATURE_FLAGS_RVA.0,
            if enabled { 4 } else { 0 },
        );
        assert_eq!(
            organisation_modifier_values(
                &f,
                IMAGE,
                ACCUMULATOR,
                &engine_native_parts::modifier_definition::DefinitionMemo::default()
            ),
            Ok([100000, if enabled { -1 } else { 0 }, 20000, -50000])
        );
        assert_eq!(
            organisation_modifier_values(
                &f,
                IMAGE,
                ACCUMULATOR,
                &engine_native_parts::modifier_definition::DefinitionMemo::default()
            ),
            scalar_values(&f)
        );
    }
    f.array(SHIP + 0x918, 0x6300, 2);
    for (i, p) in [0x7400, 0x7600].into_iter().enumerate() {
        f.word(0x6300 + i * 16, p as u64);
        f.dword(0x6308 + i * 16, if i == 0 { 1 } else { (-2_i32) as u32 });
        f.modifier(p + 0x98, 0x6400 + i * 32, &[(0x46, 1)]);
    }
    for (base, additive, scale) in [
        (10_000_001_i64, 33333_i64, -50000_i64),
        (-200000, -33333, 0),
        (i64::MAX, i64::MAX, 33333),
        (i64::MIN, i64::MIN, -100001),
    ] {
        f.word(SHIP + BASE_ORGANISATION, base as u64);
        f.modifier(SHIP + 0x750, 0x6100, &[(0x46, additive), (0x1bb, scale)]);
        let batch =
            maximum_organisation(&f, IMAGE, SHIP).expect("complete batched organisation graph");
        let scalar = maximum_organisation(&Scalar(&f), IMAGE, SHIP)
            .expect("complete scalar organisation graph");
        assert_eq!(
            batch, scalar,
            "base={base}, additive={additive}, critical scale={scale}"
        );
    }
}

#[test]
fn derives_country_ship_experience_and_per_entry_critical_terms_with_fixed5_clamp() {
    let mut f = fixture();
    assert_eq!(maximum_organisation(&f, IMAGE, SHIP), Ok(13_130_000));
    f.modifier(SHIP + 0x750, 0x6100, &[(0x46, 2), (0x1bb, -50000)]);
    f.modifier(0x7000 + 0x1b0, 0x6200, &[(0x46, 3)]);
    f.array(SHIP + 0x918, 0x6300, 2);
    for (i, p) in [0x7400, 0x7600].into_iter().enumerate() {
        f.word(0x6300 + i * 16, p as u64);
        f.dword(0x6308 + i * 16, 1);
        f.modifier(p + 0x98, 0x6400 + i * 32, &[(0x46, 1)]);
    }
    assert_eq!(maximum_organisation(&f, IMAGE, SHIP), Ok(13_130_006));
    f.word(SHIP + BASE_ORGANISATION, (-200000i64) as u64);
    assert_eq!(maximum_organisation(&f, IMAGE, SHIP), Ok(100));
    f.dword(SHIP + 0x924, 4097);
    assert!(maximum_organisation(&f, IMAGE, SHIP).is_err());
}

#[test]
fn organisation_snapshot_reuses_raw_arrays_but_evaluates_current_metadata() {
    use modifier_accumulator::{SnapshotArena, SnapshotCapacity};
    struct Source<'a> {
        fixture: &'a Fixture,
        clamp: Cell<bool>,
    }
    impl Memory for Source<'_> {
        fn copy(&self, p: usize, out: &mut [u8]) -> bool {
            if !self.fixture.copy(p, out) {
                return false;
            }
            if p == METADATA + 0x46 * md::STRIDE + md::FLAGS && self.clamp.get() {
                out.copy_from_slice(&md::CLAMP_MAXIMUM.to_le_bytes());
            }
            true
        }
    }
    let mut f = fixture();
    f.modifier(
        ACCUMULATOR,
        ENTRIES,
        &[(0x46, 200001), (0x47, 10000), (0x27e, 20000)],
    );
    let source = Source {
        fixture: &f,
        clamp: Cell::new(false),
    };
    let memory = Snapshotted {
        source: &source,
        lookups: Cell::new(0),
        arena: RefCell::new(SnapshotArena::new(SnapshotCapacity {
            nodes: 4,
            entries: 8,
        })),
    };
    assert_eq!(maximum_organisation(&memory, IMAGE, SHIP), Ok(13_260_001));
    let first_reads = f.calls.replace(0);
    assert_eq!(maximum_organisation(&memory, IMAGE, SHIP), Ok(13_260_001));
    assert!(
        f.calls.get() < first_reads,
        "a repeated derivation reuses every raw accumulator"
    );
    source.clamp.set(true);
    assert_eq!(maximum_organisation(&memory, IMAGE, SHIP), Ok(13_130_000));
    assert_eq!(maximum_organisation(&source, IMAGE, SHIP), Ok(13_130_000));
}
#[test]
fn rejects_unreadable_sources_bad_identity_and_doctrine_cycles() {
    for p in [SHIP, TASK, COUNTRY, 0x7000 + 0x1b0, TASK + 0x640] {
        let mut f = fixture();
        f.bytes.remove(&p);
        assert!(maximum_organisation(&f, IMAGE, SHIP).is_err());
    }
    let mut f = fixture();
    f.word(TASK + 0x648, 1);
    f.word(0x8000, 0x8100);
    f.word(0x8100, 0x8100);
    f.word(0x8110, 0x8100);
    f.word(0x8130, 0x8200);
    assert_eq!(
        maximum_organisation(&f, IMAGE, SHIP),
        Err("ship organisation doctrine traversal bound exceeded")
    );
}

#[test]
fn organisation_arrays_use_original_counts_above_former_limits() {
    let mut f = fixture();
    f.array(SHIP + 0x918, 0x22000, 4_097);
    f.modifier(0x7400 + 0x98, 0, &[]);
    for index in 0..4_097 {
        f.word(0x22000 + index * 16, 0x7400);
        f.dword(0x22008 + index * 16, 1);
    }
    let expected = maximum_organisation(&f, IMAGE, SHIP).unwrap();
    f.array(TASK + 0x728, 0x40000, 4_097);
    f.word(0x12140, 0);
    for index in 0..4_097 {
        f.word(0x40000 + index * 8, 0x12100);
    }
    assert_eq!(maximum_organisation(&f, IMAGE, SHIP), Ok(expected));
    let mut weather = weather_fixture();
    weather.array(WEATHER + 0x40, 0x29000, 65_537);
    weather.array(WEATHER + 0x370, 0x2a000, 65_537);
    assert!(maximum_organisation(&weather, IMAGE, SHIP).is_ok());
}

#[test]
fn organisation_doctrine_uses_native_map_size_and_deep_successors() {
    let mut f = fixture();
    const COUNT: usize = 4_097;
    const NODES: usize = 0x50000;
    const HEAD: usize = 0x8000;
    f.word(TASK + 0x648, COUNT as u64);
    f.word(HEAD, NODES as u64);
    for index in 0..COUNT {
        let at = NODES + index * 0x40;
        f.word(at, HEAD as u64);
        f.word(at + 8, if index == 0 { HEAD } else { at - 0x40 } as u64);
        f.word(
            at + 0x10,
            if index + 1 == COUNT { HEAD } else { at + 0x40 } as u64,
        );
        f.put(at + 0x19, &[0]);
        f.dword(at + 0x20, index as u32);
        f.word(at + 0x30, 0x7800);
    }
    f.modifier(0x7810, 0, &[]);
    assert!(maximum_organisation(&f, IMAGE, SHIP).is_ok());
    f.word(TASK + 0x648, COUNT as u64 - 1);
    assert_eq!(
        maximum_organisation(&f, IMAGE, SHIP),
        Err("ship organisation doctrine size mismatch")
    );
}
