use super::*;
use crate::cstrategic_resource_database;
use engine_native_parts::modifier_definition;
use std::collections::BTreeMap;

#[derive(Default)]
struct Mem(BTreeMap<usize, u8>);

impl Memory for Mem {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        for (index, byte) in destination.iter_mut().enumerate() {
            match self.0.get(&(address + index)) {
                Some(value) => *byte = *value,
                None => return false,
            }
        }
        true
    }
}

trait Store {
    fn put(&mut self, address: usize, bytes: &[u8]);
    fn base(&self) -> usize;
    fn rva(&self, rva: engine_sites::Rva) -> u64 {
        (self.base() + rva.0) as u64
    }
    fn u8(&mut self, address: usize, value: u8) {
        self.put(address, &[value]);
    }
    fn u32(&mut self, address: usize, value: u32) {
        self.put(address, &value.to_le_bytes());
    }
    fn u64(&mut self, address: usize, value: u64) {
        self.put(address, &value.to_le_bytes());
    }
    fn array(&mut self, address: usize, data: usize, count: u32) {
        self.u64(address, data as u64);
        self.u32(address + 8, count);
        self.u32(address + 12, count);
    }
    fn pointers(&mut self, address: usize, data: usize, pointers: &[usize]) {
        self.array(address, data, pointers.len() as u32);
        for (index, pointer) in pointers.iter().enumerate() {
            self.u64(data + index * 8, *pointer as u64);
        }
    }
}

impl Store for Mem {
    fn put(&mut self, address: usize, bytes: &[u8]) {
        for (index, byte) in bytes.iter().enumerate() {
            self.0.insert(address + index, *byte);
        }
    }
    fn base(&self) -> usize {
        0
    }
}

const GS: usize = 0x4000_0000;
const STATE_A: usize = 0x4600_1000;
const STATE_B: usize = 0x4600_3000;
const COUNTRY: usize = 0x4200_1000;
const RESOURCES: usize = 0x4300_0000;
const COMPANION: usize = 0x4400_3000 + supply_companion::STRIDE;

fn state(m: &mut impl Store, pointer: usize, id: u32, controller: u32, scratch: usize) {
    m.u64(pointer, m.rva(cstate::VTABLE_RVA));
    m.u32(pointer + cstate::ID, id);
    m.u32(pointer + cstate::CONTROLLER, controller);
    m.u64(pointer + cstate::TEMPLATE, 0);
    m.array(pointer + cstate::PROVINCES, scratch, 0);
    m.array(pointer + cstate::CLAIMS, scratch, 0);
    m.array(pointer + cstate::STRATEGIC_LOCATIONS, scratch, 0);
    let status = pointer + cstate::BUILDING_STATUS;
    m.array(status + cbuilding_status::BUILDING_INDICES, scratch, 0);
    m.array(status + cbuilding_status::BUILDINGS, scratch, 0);
    m.u8(pointer + cstate::RESOURCE_MODIFIER_GATE, 0);
    let pool = pointer + cstate::RESOURCE_POOL;
    m.u64(pool, m.rva(cstrategic_resource_pool::VTABLE_RVA));
    m.u64(pool + 8, (scratch + 0x100) as u64);
    m.u32(pool + 16, 3);
    m.u32(pool + 20, 3);
    for (slot, token) in [(0, 0), (1, 101), (2, 102)] {
        m.put(scratch + 0x100 + slot * 16, &[0; 16]);
        m.u32(scratch + 0x100 + slot * 16 + 8, token);
    }
    m.array(pointer + cstate::BASE_MODIFIERS, scratch + 0x200, 0);
    let container = pointer + cstate::DYNAMIC_MODIFIERS;
    m.put(container, &[0; 0x38]);
    m.u64(container, m.rva(cdynamic_modifier_container::VTABLE_RVA));
    m.u64(container + cdynamic_modifier_container::COUNTRY, 0);
    m.u32(container + cdynamic_modifier_container::STATE, id);
    m.array(container + cdynamic_modifier_container::ENTRIES, scratch, 0);
    m.put(pointer + cstate::COUNTRY_MODIFIERS, &[0; 17]);
    m.u64(
        pointer + cstate::COUNTRY_MODIFIERS,
        (scratch + 0x300) as u64,
    );
    m.u32(pointer + cstate::COUNTRY_MODIFIERS + 12, 0);
    m.u8(pointer + cstate::COUNTRY_MODIFIERS + 16, 0);
    m.u8(scratch + 0x300 + 4, 0);
}

#[test]
fn state_cores_read_the_state_s_and_its_provinces_strategic_locations() {
    let mut m = fixture();
    m.array(STATE_A + cstate::CORES, 0, 0);
    m.array(STATE_B + cstate::CORES, 0, 0);
    m.array(STATE_A + cstate::STRATEGIC_LOCATIONS, 0x4642_0000, 2);
    for (index, (token, province)) in [(701_u32, 31_u32), (702, 32)].into_iter().enumerate() {
        m.u32(0x4642_0000 + index * 8, token);
        m.u32(0x4642_0004 + index * 8, province);
    }
    let provinces = 0x4643_0000;
    m.array(STATE_A + cstate::PROVINCES, provinces, 2);
    let province = |m: &mut Mem, slot: usize, at: usize, id: u32, state: usize, tokens: &[u32]| {
        m.u64(provinces + slot * 8, at as u64);
        m.put(at, &[0; 0x150]);
        m.u64(at, m.rva(cprovince::VTABLE_RVA));
        m.u64(at + cprovince::STATE, state as u64);
        m.u32(at + cprovince::ID, id);
        let list = at + 0x1000;
        m.array(
            at + cprovince::STRATEGIC_LOCATIONS,
            list,
            tokens.len() as u32,
        );
        for (index, &token) in tokens.iter().enumerate() {
            m.u32(list + index * 4, token);
        }
    };
    province(&mut m, 0, 0x4644_0000, 31, STATE_A, &[801]);
    province(&mut m, 1, 0x4645_0000, 32, STATE_A, &[802, 803]);
    let run = |m: &Mem| {
        let mut rows = vec![CoreRow::default(); 2];
        let mut links = vec![0; 16];
        let mut required = 0;
        let outcome = state_cores(
            m,
            0,
            GS,
            &[1, 2],
            &|_| true,
            &mut rows,
            &mut links,
            &mut required,
        );
        (outcome, rows, links, required)
    };
    let (outcome, rows, links, required) = run(&m);
    assert_eq!(outcome, Outcome::Rows { len: 2 });
    assert_eq!(
        rows[0],
        CoreRow {
            state: 1,
            locations_len: 2,
            province_locations_start: 4,
            province_locations_len: 3,
            ..CoreRow::default()
        }
    );
    assert_eq!(required, 10);
    assert_eq!(&links[..10], &[701, 31, 702, 32, 31, 801, 32, 802, 32, 803]);

    struct OneShot<'a> {
        inner: &'a Mem,
        fail: usize,
        hits: std::cell::Cell<usize>,
    }
    impl Memory for OneShot<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            if address <= self.fail && self.fail < address.saturating_add(destination.len()) {
                let seen = self.hits.get();
                self.hits.set(seen + 1);
                if seen == 0 {
                    return false;
                }
            }
            self.inner.copy(address, destination)
        }
    }
    let state_ptr_addr = Array::read(&m, GS + cgame_state::STATES, 8)
        .unwrap()
        .element(2, 8)
        .unwrap();
    let ptr_fault = OneShot {
        inner: &m,
        fail: state_ptr_addr,
        hits: std::cell::Cell::new(0),
    };
    let (mut r, mut l, mut req) = (vec![CoreRow::default(); 2], vec![0; 16], 0);
    assert_eq!(
        state_cores(&ptr_fault, 0, GS, &[1, 2], &|_| true, &mut r, &mut l, &mut req),
        Outcome::Unavailable {
            reason: "state pointer unreadable"
        }
    );
    assert_eq!(ptr_fault.hits.get(), 1);
    let prov_fault = OneShot {
        inner: &m,
        fail: 0x4645_0000 + cprovince::ID,
        hits: std::cell::Cell::new(0),
    };
    let (mut r, mut l, mut req) = (vec![CoreRow::default(); 2], vec![0; 16], 0);
    assert_eq!(
        state_cores(&prov_fault, 0, GS, &[1, 2], &|_| true, &mut r, &mut l, &mut req),
        Outcome::Unavailable {
            reason: "state province id unreadable or zero"
        }
    );
    assert_eq!(prov_fault.hits.get(), 1);

    province(&mut m, 1, 0x4645_0000, 32, STATE_B, &[802]);
    assert!(matches!(run(&m).0, Outcome::Unavailable { .. }));
}

#[test]
fn state_cores_read_each_selected_states_list_in_stored_order() {
    let mut m = fixture();
    m.array(STATE_A + cstate::CORES, 0x4640_0000, 2);
    m.u32(0x4640_0000, 42);
    m.u32(0x4640_0004, 5);
    m.array(STATE_B + cstate::CORES, 0, 0);
    m.array(STATE_B + cstate::CLAIMS, 0x4641_0000, 2);
    m.u32(0x4641_0000, 9);
    m.u32(0x4641_0004, 42);
    let census = [1, 2];
    let run = |m: &Mem, selected: &dyn Fn(u32) -> bool, links: usize| {
        let mut rows = vec![CoreRow::default(); 2];
        let mut buffer = vec![0; links];
        let mut required = 0;
        let outcome = state_cores(
            m,
            0,
            GS,
            &census,
            selected,
            &mut rows,
            &mut buffer,
            &mut required,
        );
        (outcome, rows, buffer, required)
    };
    let (outcome, rows, links, required) = run(&m, &|_| true, 4);
    assert_eq!(outcome, Outcome::Rows { len: 2 });
    assert_eq!(
        rows,
        [
            CoreRow {
                state: 1,
                start: 0,
                len: 2,
                claims_start: 2,
                claims_len: 0,
                locations_start: 2,
                province_locations_start: 2,
                ..CoreRow::default()
            },
            CoreRow {
                state: 2,
                start: 2,
                len: 0,
                claims_start: 2,
                claims_len: 2,
                locations_start: 4,
                province_locations_start: 4,
                ..CoreRow::default()
            }
        ]
    );
    assert_eq!((&links[..4], required), (&[42, 5, 9, 42][..], 4));
    let (outcome, rows, _, required) = run(&m, &|state| state == 2, 4);
    assert_eq!(
        (outcome, rows[0].state, required),
        (Outcome::Rows { len: 1 }, 2, 2)
    );
    let (outcome, rows, _, required) = run(&m, &|_| true, 2);
    assert_eq!(outcome, Outcome::Rows { len: 2 });
    assert_eq!((rows[0].state, required), (1, 4));
    m.array(STATE_B + cstate::CLAIMS, 0x4642_0000, 1);
    assert_eq!(
        run(&m, &|_| true, 4).0,
        Outcome::Unavailable {
            reason: "state claim list unreadable"
        }
    );
    m.array(STATE_B + cstate::CLAIMS, 0x4641_0000, 2);
    m.u32(STATE_B + cstate::ID, 7);
    assert!(matches!(
        run(&m, &|_| true, 4).0,
        Outcome::Unavailable { .. }
    ));
}

fn fixture() -> Mem {
    let mut m = Mem::default();
    let database = 0x4100_0000;
    m.u64(
        cstrategic_resource_database::SINGLETON_RVA.0,
        database as u64,
    );
    m.pointers(
        database + cstrategic_resource_database::ITEMS,
        0x4100_1000,
        &[0x4100_2000, 0x4100_3000, 0x4100_4000],
    );
    m.array(
        database + cstrategic_resource_database::KEYS,
        0x4100_1100,
        2,
    );
    for (index, (descriptor, token, first_key)) in
        [(0x4100_3000, 101, 0x10), (0x4100_4000, 102, 0x20)]
            .into_iter()
            .enumerate()
    {
        m.u32(0x4100_1100 + index * 4, token);
        m.u64(descriptor, cstrategic_resource::VTABLE_RVA.0 as u64);
        m.u32(descriptor + cstrategic_resource::TOKEN_ID, token);
        m.u8(descriptor + cstrategic_resource::ACTIVE, 1);
        m.u32(descriptor + cstrategic_resource::INDEX, index as u32 + 1);
        m.u64(descriptor + cstrategic_resource::FACTORY_COST, 0);
        for offset in [0, 4, 8, 12] {
            m.u32(
                descriptor + cstrategic_resource::STATE_ADDITIVE_KEY + offset,
                first_key + offset as u32 / 4,
            );
        }
    }
    let table = 0x4a00_0000;
    m.u64(modifier_definition::TABLE_RVA.0, table as u64);
    for key in [0x10_usize, 0x13, 0x223, 0x292] {
        let row = table + key * modifier_definition::STRIDE;
        m.u32(row + modifier_definition::FEATURE_SELECTOR, 0);
        m.u32(row + modifier_definition::FLAGS, 0);
    }
    m.pointers(GS + cgame_state::COUNTRIES, 0x4200_0000, &[0, COUNTRY]);
    m.array(GS + cgame_state::COUNTRY_LINKS, 0x4200_0100, 2);
    m.u32(0x4200_0100, 0);
    m.u32(0x4200_0104, 1);
    m.u64(COUNTRY, ccountry::VTABLE_RVA.0 as u64);
    m.u32(COUNTRY + ccountry::ID, 1);
    m.u64(COUNTRY + ccountry::RESOURCES, RESOURCES as u64);
    m.u64(RESOURCES, ccountry_resources::VTABLE_RVA.0 as u64);
    m.u32(RESOURCES + ccountry_resources::OWNER, 1);
    m.pointers(
        RESOURCES + ccountry_resources::RESOURCE_ORIGINS,
        0x4300_1000,
        &[0x4300_2000],
    );
    m.put(0x4300_2000, &[0; 0x88]);
    m.u64(0x4300_2000, cresource_origin::VTABLE_RVA.0 as u64);
    m.u64(0x4300_2000 + cresource_origin::STATE, STATE_A as u64);
    m.array(
        RESOURCES + ccountry_resources::BUILDING_RESOURCE_OVERRIDES,
        0x4300_3000,
        2,
    );
    m.put(0x4300_3000, &[0; 0x40]);
    m.u32(0x4300_3000, 555);
    m.array(0x4300_3008, 0x4300_4000, 1);
    m.put(0x4300_4000, &[0; 16]);
    m.u32(0x4300_4000, 2);
    m.u64(0x4300_4008, 50_000);
    m.u32(0x4300_3020, 556);
    m.array(0x4300_3028, 0, 0);
    let root = 0x4400_0000;
    m.u64(GS + cgame_state::SUPPLY_SYSTEM, root as u64);
    m.u64(root, csupply_system::VTABLE_RVA.0 as u64);
    m.u64(root + 8, csupply_system::SECONDARY_VTABLE_RVA.0 as u64);
    m.pointers(
        root + csupply_system::COUNTRY_SYSTEM_DATA,
        0x4400_1000,
        &[0, 0x4400_2000],
    );
    m.array(
        root + csupply_system::COUNTRY_COMPANION_DATA,
        0x4400_3000,
        2,
    );
    let system = 0x4400_2000;
    m.u64(system, ccountry_supply_system::VTABLE_RVA.0 as u64);
    m.u64(
        system + 8,
        ccountry_supply_system::SECONDARY_VTABLE_RVA.0 as u64,
    );
    m.u64(system + ccountry_supply_system::SUPPLY_SYSTEM, root as u64);
    m.u64(system + ccountry_supply_system::COUNTRY, COUNTRY as u64);
    m.u64(system + ccountry_supply_system::COMPANION, COMPANION as u64);
    m.array(
        COMPANION + supply_companion::ROUTES_SUBTYPE_ZERO,
        0x4400_5000,
        2,
    );
    for (index, province) in [7_u32, 9].into_iter().enumerate() {
        m.u32(0x4400_5000 + index * 8, province);
        m.u32(0x4400_5004 + index * 8, index as u32);
        let node = 0x4400_6000 + index * engine_native_parts::supply_node_layout::STRIDE;
        m.put(node, &[0; engine_native_parts::supply_node_layout::STRIDE]);
        m.u32(node, index as u32);
        m.u32(node + 4, province);
        m.u64(node + supply_node::ROUTE_VALUE, index as u64 * 5);
    }
    m.array(COMPANION + supply_companion::NODES, 0x4400_6000, 2);
    m.u64(cbuilding_database::SINGLETON_RVA.0, 0x4500_0000);
    m.u64(0x4500_0000 + INFRASTRUCTURE_TEMPLATE, 0x4500_1000);
    m.u8(
        0x4500_1000 + cbuilding_template::LOOKUP_ENABLED_CANDIDATE,
        1,
    );
    m.u32(0x4500_1000 + cbuilding_template::DATABASE_ORDINAL, 0);
    m.pointers(
        GS + cgame_state::STATES,
        0x4600_0000,
        &[0, STATE_A, STATE_B],
    );
    state(&mut m, STATE_A, 1, 1, 0x4610_0000);
    state(&mut m, STATE_B, 2, 0, 0x4620_0000);
    m.pointers(
        STATE_A + cstate::PROVINCES,
        0x4630_0000,
        &[0x4700_0000, 0x4700_1000],
    );
    for (pointer, id) in [(0x4700_0000, 7), (0x4700_1000, 9)] {
        m.put(pointer, &[0; 0x150]);
        m.u64(pointer, cprovince::VTABLE_RVA.0 as u64);
        m.u32(pointer + cprovince::ID, id);
        m.u64(pointer + cprovince::STATE, STATE_A as u64);
        m.array(pointer + cprovince::STRATEGIC_LOCATIONS, 0, 0);
    }
    let status = STATE_A + cstate::BUILDING_STATUS;
    m.array(status + cbuilding_status::BUILDING_INDICES, 0x4630_1000, 1);
    m.u32(0x4630_1000, 0);
    m.pointers(
        status + cbuilding_status::BUILDINGS,
        0x4630_2000,
        &[0x4800_0000],
    );
    m.u64(0x4800_0000 + cbuilding::TEMPLATE, 0x4500_1000);
    m.put(0x4800_0000 + cbuilding::LEVEL, &3_i16.to_le_bytes());
    m.u8(STATE_A + cstate::RESOURCE_MODIFIER_GATE, 1);
    m.u64(0x4610_0000 + 0x110, 800_000);
    m.array(STATE_A + cstate::BASE_MODIFIERS, 0x4630_3000, 3);
    for (index, (key, value)) in [(0x10_u32, 1000_i64), (0x13, 200), (0x223, -300)]
        .into_iter()
        .enumerate()
    {
        m.put(0x4630_3000 + index * 16, &[0; 16]);
        m.u32(0x4630_3000 + index * 16, key);
        m.u64(0x4630_3008 + index * 16, value as u64);
    }
    let container = STATE_A + cstate::DYNAMIC_MODIFIERS;
    m.array(
        container + cdynamic_modifier_container::ENTRIES,
        0x4630_4000,
        1,
    );
    let entry = 0x4630_4000;
    m.put(entry, &[0; dynamic_modifier_entry::STRIDE]);
    m.u64(entry, dynamic_modifier_entry::VTABLE_RVA.0 as u64);
    m.u32(entry + dynamic_modifier_entry::SCOPE_COUNTRY, 0);
    m.u32(entry + dynamic_modifier_entry::SCOPE_STATE, 0);
    m.u32(entry + dynamic_modifier_entry::DAYS_REMAINING, u32::MAX);
    m.u64(entry + dynamic_modifier_entry::DEFINITION, 0x4900_0000);
    m.u8(entry + dynamic_modifier_entry::ENABLED, 1);
    m.array(entry + dynamic_modifier_entry::VALUES, 0, 0);
    m.put(0x4900_0000, &[0; 0x48]);
    m.u64(0x4900_0000, cdynamic_modifier::VTABLE_RVA.0 as u64);
    m.put(0x4900_0000 + cdynamic_modifier::ID, b"refinery\0");
    m.u64(0x4900_0000 + cdynamic_modifier::ID + 16, 8);
    m.u64(0x4900_0000 + cdynamic_modifier::ID + 24, 15);
    m
}

#[test]
fn reads_every_stored_operand_and_the_state_container() {
    let m = fixture();
    let mut buffers = Buffers::new(&fixture_capacity()).unwrap();
    let walk = walk(&m, 0, GS, &mut buffers, Selection::ALL);
    assert_eq!(
        walk.outcomes,
        [
            Outcome::Rows { len: 2 },
            Outcome::Rows { len: 1 },
            Outcome::Rows { len: 1 },
            Outcome::Rows { len: 2 }
        ]
    );
    assert_eq!(
        buffers.inputs[..2],
        [
            InputRow {
                state: 1,
                gate: 1,
                global_factor: -300,
                recruitment: Some([0; 4]),
                origin: 1,
                infrastructure_level: Some(3),
                infrastructure_modifier: 0,
                supply_route: 1,
            },
            InputRow {
                state: 2,
                ..InputRow::default()
            }
        ]
    );
    assert_eq!(
        buffers.resources[0],
        ResourceRow {
            state: 1,
            resource: 101,
            pool: 800_000,
            additive: 1000,
            factor: 0,
            cost: 200,
        }
    );
    let modifier = buffers.modifiers[0];
    assert_eq!(
        (modifier.state, modifier.scope_country, modifier.scope_state),
        (1, 0, 0)
    );
    assert_eq!(
        &buffers.tokens[modifier.token_start..modifier.token_start + modifier.token_len],
        b"refinery"
    );
    assert_eq!(
        buffers.overrides[..2],
        [
            OverrideRow {
                country: 1,
                ordinal: 0,
                entry: 0,
                building: 555,
                count: 1,
                resource: 102,
                amount: 50_000,
            },
            OverrideRow {
                country: 1,
                ordinal: 1,
                entry: 1,
                building: 556,
                ..OverrideRow::default()
            }
        ]
    );
}

#[test]
fn recorder_oracle_resource_origins_follow_replaced_provinces_at_the_same_address() {
    let mut memory = fixture();
    let mut buffers = Buffers::new(&fixture_capacity()).unwrap();
    let read = |memory: &Mem, buffers: &mut Buffers| {
        let capture = walk(memory, 0, GS, buffers, Selection::ALL);
        assert_eq!(capture.outcomes[0], Outcome::Rows { len: 2 });
        buffers.inputs[0].supply_route
    };
    assert_eq!(read(&memory, &mut buffers), 1);
    let replacement = 0x4700_2000;
    memory.u64(0x4630_0008, replacement as u64);
    memory.u64(replacement, memory.rva(cprovince::VTABLE_RVA));
    memory.u32(replacement + cprovince::ID, 11);
    memory.u64(replacement + cprovince::STATE, STATE_A as u64);
    let fresh = read(&memory, &mut Buffers::new(&fixture_capacity()).unwrap());
    assert_eq!(fresh, 0);
    assert_eq!(read(&memory, &mut buffers), fresh);
}

#[test]
fn no_route_value_and_no_origin_leave_the_factors_unread() {
    let mut m = fixture();
    m.u64(
        0x4400_6000 + engine_native_parts::supply_node_layout::STRIDE + supply_node::ROUTE_VALUE,
        0,
    );
    let mut buffers = Buffers::new(&fixture_capacity()).unwrap();
    walk(&m, 0, GS, &mut buffers, Selection::ALL);
    assert_eq!(buffers.inputs[0].supply_route, 0);
    m.u64(0x4300_2000 + cresource_origin::STATE, STATE_B as u64);
    walk(&m, 0, GS, &mut buffers, Selection::ALL);
    assert_eq!(
        (
            buffers.inputs[0].origin,
            buffers.inputs[0].infrastructure_level
        ),
        (0, None)
    );
}

#[test]
fn a_foreign_container_or_torn_pool_fails_the_whole_walk() {
    let mut m = fixture();
    m.u32(
        STATE_A + cstate::DYNAMIC_MODIFIERS + cdynamic_modifier_container::STATE,
        9,
    );
    let mut buffers = Buffers::new(&fixture_capacity()).unwrap();
    assert!(
        walk(&m, 0, GS, &mut buffers, Selection::ALL)
            .outcomes
            .iter()
            .all(|outcome| matches!(outcome, Outcome::Unavailable { .. }))
    );
    let mut m = fixture();
    m.u32(0x4610_0000 + 0x100 + 16 + 8, 7);
    assert!(matches!(
        walk(&m, 0, GS, &mut buffers, Selection::ALL).outcomes[1],
        Outcome::Unavailable { .. }
    ));
}








fn fixture_capacity() -> Capacity {
    Capacity {
        states: 4096,
        resources: 32,
        resource_rows: 8192,
        modifier_rows: 4096,
        token_bytes: 1 << 17,
        override_rows: 1024,
        origins: 4096,
        routes: 1 << 16,
        provinces: 1024,
        entries: 1024,
        countries: 4096,
        definitions: 2048,
        name_bytes: 1 << 16,
        batch_bytes: 1 << 18,
    }
}
