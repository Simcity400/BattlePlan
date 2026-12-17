use super::*;
use crate::census_test_fixture as kit;
use std::cell::{RefCell};





struct Observed<'a> {
    bytes: &'a [u8],
    reads: RefCell<Vec<(usize, usize)>>,
    fault: Option<usize>,
    fault_at: Option<usize>,
}
impl Memory for Observed<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        let ordinal = self.reads.borrow().len();
        self.reads.borrow_mut().push((address, output.len()));
        if self.fault_at == Some(ordinal)
            || self.fault.is_some_and(|fault| {
                address <= fault && address.saturating_add(output.len()) > fault
            })
        {
            return false;
        }
        kit::memory(self.bytes).copy(address, output)
    }
}

mod many {
    use super::*;
    pub(super) const GAME_STATE: usize = 0x1000;
    pub(super) const CTAB: usize = 0x10000;
    pub(super) const LTAB: usize = 0x30000;
    pub(super) const COUNTRY0: usize = 0x40000;
    pub(super) const COUNTRY_STRIDE: usize = 0x300;
    pub(super) const ROSTERS: usize = 0x400000;
    pub(super) const ARMY: usize = 0x430000;

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }
    fn header(bytes: &mut [u8], at: usize, data: usize, count: u32) {
        put(bytes, at, &(data as u64).to_le_bytes());
        put(bytes, at + 8, &count.to_le_bytes());
        put(bytes, at + 12, &count.to_le_bytes());
    }
    pub(super) fn country(slot: u32) -> usize {
        COUNTRY0 + (slot as usize - 1) * COUNTRY_STRIDE
    }
    pub(super) fn roster(slot: u32, per: u32) -> usize {
        ROSTERS + (slot as usize - 1) * per as usize * 8
    }
    pub(super) fn world(countries: u32, per: u32) -> Vec<u8> {
        assert!(roster(countries + 1, per) <= ARMY);
        let mut bytes = vec![0; 0x480000];
        header(
            &mut bytes,
            GAME_STATE + cgame_state::COUNTRIES,
            CTAB,
            countries + 1,
        );
        header(
            &mut bytes,
            GAME_STATE + cgame_state::COUNTRY_LINKS,
            LTAB,
            countries + 1,
        );
        for slot in 1..=countries {
            let object = country(slot);
            put(
                &mut bytes,
                CTAB + slot as usize * 8,
                &(object as u64).to_le_bytes(),
            );
            put(&mut bytes, LTAB + slot as usize * 4, &slot.to_le_bytes());
            put(
                &mut bytes,
                object,
                &(ccountry::VTABLE_RVA.0 as u64).to_le_bytes(),
            );
            put(&mut bytes, object + ccountry::ID, &slot.to_le_bytes());
            header(
                &mut bytes,
                object + ccountry::DIVISIONS,
                roster(slot, per),
                per,
            );
            for index in 0..per as usize {
                put(
                    &mut bytes,
                    roster(slot, per) + index * 8,
                    &(ARMY as u64).to_le_bytes(),
                );
            }
        }
        put(
            &mut bytes,
            ARMY,
            &(carmy::VTABLE_RVA.0 as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            ARMY + carmy::SECONDARY_BASE,
            &(carmy::SECONDARY_VTABLE_RVA.0 as u64).to_le_bytes(),
        );
        bytes
    }
}

#[test]
fn null_slots_are_skipped_but_a_foreign_object_fails_the_census() {
    let mut bytes = many::world(4, 1);
    bytes[many::CTAB + 16..many::CTAB + 24].fill(0);
    let mut census = Census::new();
    census.capture_inputs(&kit::memory(&bytes), 0, many::GAME_STATE);
    assert_eq!(
        census.unit_inputs().unwrap().outcome(),
        Outcome::Rows { len: 3 }
    );
    let foreign = many::country(3);
    bytes[foreign..foreign + 8].copy_from_slice(&1_u64.to_le_bytes());
    census.capture_inputs(&kit::memory(&bytes), 0, many::GAME_STATE);
    assert_eq!(
        census.unit_inputs().unwrap().outcome(),
        Outcome::Unavailable {
            reason: "country vtable mismatch"
        }
    );
}

#[test]
fn shared_seeds_keep_the_complete_census_and_private_faults() {
    let bytes = kit::fixture();
    let mut census = Census::new();
    census.capture(&kit::memory(&bytes), kit::BASE, kit::GAME_STATE);
    assert_eq!(census.rows().1, Outcome::Rows { len: 3 });
    let inputs = engine_allocation::SharedBox::clone(census.unit_inputs().unwrap());
    assert_eq!(inputs.outcome(), Outcome::Rows { len: 3 });
    assert_eq!(inputs.seeds().len(), 3);
    drop(inputs);

    struct Fault<'a>(&'a [u8]);
    impl Memory for Fault<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            let fault = kit::A1 + carmy::STRENGTH;
            if address <= fault && address.saturating_add(output.len()) > fault {
                return false;
            }
            kit::memory(self.0).copy(address, output)
        }
    }
    census.capture(&Fault(&bytes), kit::BASE, kit::GAME_STATE);
    assert_eq!(
        census.rows().1,
        Outcome::Unavailable {
            reason: "division hit points unreadable"
        }
    );
    let inputs = census.unit_inputs().unwrap();
    assert_eq!(inputs.outcome(), Outcome::Rows { len: 3 });
    assert_eq!(inputs.seeds()[0].strength, None);
    assert!(inputs.seeds()[0].organisation.is_some());
    assert!(inputs.seeds()[2].handle.is_some());
}

#[test]
fn core_identity_collisions_failures_and_next_walk_use_original_sources() {
    fn read_children(
        memory: &impl Memory,
        identities: &mut CoreIdentities,
        pointers: [usize; 3],
    ) -> Result<[u64; 3], &'static str> {
        Ok([
            identities.province(memory, pointers[0])? as u64,
            identities.template(memory, pointers[1])?.0,
            identities.group(memory, pointers[2])?,
        ])
    }
    let mut bytes = kit::fixture();
    let original = [kit::P1, 0x40000, 0x41000];
    let collision = |pointer, range: std::ops::Range<usize>| {
        range
            .step_by(16)
            .find(|&other| {
                other != pointer && CoreIdentities::slot(other) == CoreIdentities::slot(pointer)
            })
            .unwrap()
    };
    let colliding = [
        collision(original[0], 0x60000..0x67000),
        collision(original[1], 0x56000..0x59000),
        collision(original[2], 0x5c000..0x5f000),
    ];
    let group_handle =
        (u32::MAX as u64) << 32 | engine_native::corders_group::REFERENCE_TYPE as u64;
    for (address, value) in [
        (colliding[0], cprovince::VTABLE_RVA.0 as u64),
        (kit::PTAB + 16, colliding[0] as u64),
        (
            colliding[1],
            creferenced_division_template::VTABLE_RVA.0 as u64,
        ),
        (colliding[1] + creferenced_division_template::TYPE, u64::MAX),
        (
            colliding[2],
            engine_native_parts::carmy_group::VTABLE_RVA.0 as u64,
        ),
        (colliding[2] + 8, group_handle),
    ] {
        bytes[address..address + 8].copy_from_slice(&value.to_le_bytes());
    }
    let province_id = colliding[0] + cprovince::ID;
    bytes[province_id..province_id + 4].copy_from_slice(&2_u32.to_le_bytes());
    for offset in [8, 12] {
        let address = kit::GAME_STATE + cgame_state::PROVINCES + offset;
        bytes[address..address + 4].copy_from_slice(&3_u32.to_le_bytes());
    }
    let provinces = Array {
        data: kit::PTAB,
        count: 3,
    };
    let memory = Observed {
        bytes: &bytes,
        reads: RefCell::new(Vec::new()),
        fault: None,
        fault_at: None,
    };
    let mut identities = CoreIdentities::new(kit::BASE, provinces);
    assert_eq!(read_children(&memory, &mut identities, [0; 3]), Ok([0; 3]));
    assert!(memory.reads.borrow().is_empty());
    let expected_original = [
        1,
        0x3455_0000_0034,
        (57_u64 << 32) | engine_native::corders_group::REFERENCE_TYPE as u64,
    ];
    let expected_collision = [2, u64::MAX, group_handle];
    for (pointers, expected) in [
        (original, expected_original),
        (colliding, expected_collision),
        (original, expected_original),
    ] {
        assert_eq!(
            read_children(&memory, &mut identities, pointers),
            Ok(expected)
        );
    }
    assert_eq!(memory.reads.borrow().len(), 21);
    assert_eq!(
        read_children(&memory, &mut identities, original),
        Ok(expected_original)
    );
    assert_eq!(memory.reads.borrow().len(), 21);

    for fault in [
        colliding[0],
        province_id,
        kit::PTAB + 16,
        colliding[1],
        colliding[1] + 8,
        colliding[2],
    ] {
        let mut identities = CoreIdentities::new(kit::BASE, provinces);
        assert_eq!(
            read_children(&kit::memory(&bytes), &mut identities, original),
            Ok(expected_original)
        );
        let failing = Observed {
            bytes: &bytes,
            reads: RefCell::new(Vec::new()),
            fault: Some(fault),
            fault_at: None,
        };
        let expected = read_children(
            &failing,
            &mut CoreIdentities::new(kit::BASE, provinces),
            colliding,
        )
        .unwrap_err();
        let expected_reads = failing.reads.take();
        assert_eq!(
            read_children(&failing, &mut identities, colliding),
            Err(expected)
        );
        assert_eq!(*failing.reads.borrow(), expected_reads);
        assert_eq!(
            read_children(&kit::memory(&bytes), &mut identities, colliding),
            Ok(expected_collision)
        );
    }

    let mut census = Census::new();
    census.capture(&kit::memory(&bytes), kit::BASE, kit::GAME_STATE);
    assert_eq!(census.rows[0].province, 1);
    assert_eq!(census.rows[0].template, expected_original[1]);
    assert_eq!(census.rows[0].orders_group, expected_original[2]);
    for (address, value) in [
        (kit::PTAB + 16, kit::P1 as u64),
        (original[1] + 8, u64::MAX),
        (original[2] + 8, group_handle),
    ] {
        bytes[address..address + 8].copy_from_slice(&value.to_le_bytes());
    }
    bytes[kit::P1 + cprovince::ID..kit::P1 + cprovince::ID + 4]
        .copy_from_slice(&2_u32.to_le_bytes());
    census.capture(&kit::memory(&bytes), kit::BASE, kit::GAME_STATE);
    assert_eq!(census.outcome(), Outcome::Rows { len: 3 });
    assert_eq!(census.rows[0].province, expected_collision[0] as u32);
    assert_eq!(census.rows[0].template, expected_collision[1]);
    assert_eq!(census.rows[0].orders_group, expected_collision[2]);
}

#[test]
fn parts_joined_in_slot_order_equal_one_walk() {
    use many::*;
    const COUNTRIES: u32 = 6;
    const PER: u32 = 2;
    let army = |slot: u32, index: u32| ARMY + ((slot - 1) * PER + index) as usize * 0x800;
    let mut bytes = world(COUNTRIES, PER);
    let base = &bytes[ARMY..ARMY + 0x100].to_vec();
    for slot in 1..=COUNTRIES {
        for index in 0..PER {
            let at = army(slot, index);
            bytes[at..at + 0x100].copy_from_slice(base);
            let handle = ((slot * PER + index) as u64) << 32 | 1;
            bytes[at + engine_native::cunit::HANDLE..][..8].copy_from_slice(&handle.to_le_bytes());
            let entry = roster(slot, PER) + index as usize * 8;
            bytes[entry..entry + 8].copy_from_slice(&(at as u64).to_le_bytes());
        }
    }
    let faults = [army(1, 1), army(4, 0), army(6, 1)].map(|at| at + carmy::STRENGTH);
    struct Faults<'a>(&'a [u8], Vec<usize>);
    impl Memory for Faults<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            if self
                .1
                .iter()
                .any(|&fault| address <= fault && address.saturating_add(output.len()) > fault)
            {
                return false;
            }
            kit::memory(self.0).copy(address, output)
        }
    }
    let walk = |memory: &Faults| {
        let mut serial = Census::new_worker();
        serial.capture_inputs(memory, 0, GAME_STATE);
        let mut parted = Census::new_worker();
        parted.capture_inputs_part(memory, 0, GAME_STATE, (1, 3));
        parted.reserve_join(serial.join_capacity());
        for slots in [(3, 5), (5, u32::MAX)] {
            let mut part = Census::new_worker();
            part.capture_inputs_part(memory, 0, GAME_STATE, slots);
            if parted.joinable() {
                parted.absorb(&mut part).unwrap();
            }
        }
        for census in [&mut serial, &mut parted] {
            census.capture_core(memory);
        }
        (serial, parted)
    };
    let observe = |census: &Census| {
        let inputs = census.unit_inputs().unwrap();
        let mut counts = vec![replay_data::rows::DivisionCensusRow::default(); 16];
        let mut rows = vec![carmy::Row::default(); 16];
        let rows_outcome = census.install_rows(&mut rows);
        (
            (
                inputs.seeds().to_vec(),
                inputs.outcome(),
                inputs.intel_sources().entries.to_vec(),
                inputs.intel_sources().outcome,
            ),
            (census.census_result, census.row_error, census.overflowed),
            (census.install_counts(&mut counts), counts),
            (rows_outcome, rows, census.sources.clone()),
            (
                census.required,
                census.required_slots,
                census.core_roots.map(|roots| roots.found),
            ),
        )
    };
    let (serial, parted) = walk(&Faults(&bytes, faults.to_vec()));
    assert_eq!(serial.census_result, Outcome::Rows { len: 12 });
    assert_eq!(
        serial
            .unit_inputs()
            .unwrap()
            .seeds()
            .iter()
            .filter(|seed| seed.strength.is_none())
            .count(),
        3
    );
    assert_eq!(observe(&parted), observe(&serial));
    let capacity = parted.entries.capacity();
    assert!(capacity >= 12);
    let mut starts = [0; MAX_PARTS - 1];
    assert_eq!(parts_for(12), 1);
    assert_eq!(serial.part_starts(&mut starts), 0);

    let mut failing = faults.to_vec();
    failing.push(country(4) + ccountry::DIVISIONS);
    let (serial, parted) = walk(&Faults(&bytes, failing));
    assert!(matches!(serial.census_result, Outcome::Unavailable { .. }));
    let refusal = |census: &Census| {
        let inputs = census.unit_inputs().unwrap();
        let mut rows = vec![carmy::Row::default(); 16];
        (
            census.census_result,
            census.row_error,
            inputs.outcome(),
            inputs.intel_sources().outcome,
            census.install_rows(&mut rows),
            census.core_roots.is_some(),
            census.joinable(),
        )
    };
    assert_eq!(refusal(&parted), refusal(&serial));
    assert!(!parted.joinable());
}

#[test]
fn input_stage_gathers_the_mover_packet_and_each_group_once() {
    use engine_native::{corders_group, cunit};
    let mut bytes = kit::fixture();
    let route = kit::A1 + cunit::ORDINARY_ROUTE_DATA;
    bytes[route..route + 8].copy_from_slice(&0x43000_u64.to_le_bytes());
    for offset in [8, 12] {
        bytes[route + offset..route + offset + 4].copy_from_slice(&2_u32.to_le_bytes());
    }
    bytes[0x43000..0x43008].copy_from_slice(&(1_u64 | (1_u64 << 32)).to_le_bytes());
    bytes[0x41000 + corders_group::TRAINING] = 1;
    let memory = Observed {
        bytes: &bytes,
        reads: RefCell::new(Vec::new()),
        fault: None,
        fault_at: None,
    };
    let mut census = Census::new();
    census.capture_inputs(&memory, kit::BASE, kit::GAME_STATE);
    let seeds = census.unit_inputs().unwrap().seeds();
    assert_eq!(seeds.len(), 3);
    assert_eq!(seeds[0].route_head, Some(Some(1)));
    assert_eq!(seeds[0].location_id, Some(Some(1)));
    assert_eq!((seeds[1].route_head, seeds[2].location_id), (None, None));
    for index in [0, 2] {
        let selected = seeds[index].selected.unwrap();
        assert_eq!(selected.leader, Some(Ok(0)));
        assert_eq!(selected.training, Some(Ok(1)));
        assert_eq!(selected.block, Ok(None));
    }
    assert_eq!(seeds[1].selected.unwrap().leader, None);
    assert!(seeds[0].selected.unwrap().group_identity);
    let reads = memory.reads.borrow();
    for address in [
        0x41000,
        0x41000 + corders_group::LEADER,
        0x41000 + corders_group::TRAINING,
        0x43000,
        kit::P1 + cprovince::ID,
    ] {
        assert_eq!(
            reads.iter().filter(|&&(at, _)| at == address).count(),
            1,
            "{address:#x}"
        );
    }
}

#[test]
fn held_groups_are_read_again_only_after_a_writer_names_them() {
    use engine_mutations::orders_group_mutations::{DAILY_UPDATE, MUTATIONS};
    use engine_native::{corders_group as group, cunit_leader};
    const LEADER: usize = 0x1000;
    const GROUPS: [usize; 3] = [0x2000, 0x3000, 0x4000];
    const NEW: usize = 0x5000;
    struct Live {
        bytes: RefCell<Vec<u8>>,
        reads: RefCell<Vec<usize>>,
    }
    impl Memory for Live {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            self.reads.borrow_mut().push(address);
            kit::memory(&self.bytes.borrow()).copy(address, output)
        }
    }
    struct Unwatched;
    impl collector_observers::unit_leader_changes::Changes for Unwatched {
        fn quiet(&self) -> Option<(u64, u64)> {
            None
        }
        fn sequence(&self, _: usize) -> Option<(u64, u64)> {
            None
        }
    }
    let mut bytes = vec![0_u8; 0x10000];
    let mut put = |at: usize, value: u64| bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    put(LEADER, carmy_leader::VTABLE_RVA.0 as u64);
    put(
        LEADER + cunit_leader::TYPE,
        (7 << 32) | u64::from(cunit_leader::REFERENCE_TYPE),
    );
    for at in GROUPS.into_iter().chain([NEW]) {
        put(at, group::VTABLE_RVA.0 as u64);
        put(at + group::HANDLE, u64::from(group::REFERENCE_TYPE));
        put(at + group::LEADER, LEADER as u64);
    }
    let memory = Live {
        bytes: RefCell::new(bytes),
        reads: RefCell::new(Vec::new()),
    };
    let watches = collector_observers::orders_group_changes::Watches::new();
    watches.enable(16);
    let mut leaders = HeldLeaders::default();
    let mut held = HeldGroups::default();
    let mut hour = |groups: &[usize]| {
        memory.reads.borrow_mut().clear();
        let mut seeds: Vec<_> = groups
            .iter()
            .enumerate()
            .map(|(index, &group)| carmy::DivisionSeed {
                pointer: 0x8000 + index * 0x100,
                orders_group: Some(group),
                class: Some(1),
                ..Default::default()
            })
            .collect();
        select(
            &memory,
            kit::BASE,
            &mut seeds,
            &mut leaders,
            &mut held,
            &Unwatched,
            &watches,
        );
        let reads = memory.reads.borrow();
        let read: Vec<_> = GROUPS
            .into_iter()
            .chain([NEW])
            .filter(|&at| {
                reads
                    .iter()
                    .any(|&read| (at..at + group::SIZE).contains(&read))
            })
            .collect();
        let training: Vec<_> = seeds
            .iter()
            .map(|seed| seed.selected.unwrap().training)
            .collect();
        for seed in &seeds {
            let selected = seed.selected.unwrap();
            assert_eq!(selected.leader, Some(Ok(LEADER)));
            assert!(selected.group_identity);
        }
        (read, training)
    };
    assert_eq!(hour(&GROUPS).0, GROUPS);
    memory.bytes.borrow_mut()[GROUPS[0] + group::TRAINING] = 1;
    assert_eq!(hour(&GROUPS), (vec![], vec![Some(Ok(0)); 3]));
    for site in (0..MUTATIONS.len()).filter(|&site| site != DAILY_UPDATE) {
        drop(watches.notify(GROUPS[0], site));
        let (read, training) = hour(&GROUPS);
        assert_eq!(read, [GROUPS[0]], "{}", MUTATIONS[site].0.name);
        assert_eq!(training[0], Some(Ok(1)));
        assert!(hour(&GROUPS).0.is_empty(), "{}", MUTATIONS[site].0.name);
    }
    drop(watches.daily(GROUPS[1], false));
    assert!(hour(&GROUPS).0.is_empty());
    drop(watches.daily(GROUPS[1], true));
    assert_eq!(hour(&GROUPS).0, [GROUPS[1]]);
    drop(watches.destroy(GROUPS[2]));
    assert_eq!(hour(&GROUPS).0, [GROUPS[2]]);
    assert_eq!(hour(&[GROUPS[0], NEW]).0, [NEW]);
    assert_eq!(hour(&GROUPS).0, [GROUPS[1], GROUPS[2]]);
    watches.boundary(true);
    assert_eq!(hour(&GROUPS).0, GROUPS);
    watches.disable();
    assert_eq!(hour(&GROUPS).0, GROUPS);
    assert_eq!(hour(&GROUPS).0, GROUPS);
}
