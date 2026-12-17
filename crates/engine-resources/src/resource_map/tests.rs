use super::*;
use crate::{ccountry_resources::test_support::Fixture, cresource_exchange as exchange};

const GAME_STATE: usize = 0x1000;
const THRESHOLD: i64 = 80_000;
const TYPE_WORD: u32 = 4713;

struct PathMemory<'a> {
    source: &'a Fixture,
    denied: Option<usize>,
    guards: std::cell::Cell<usize>,
    faults: std::cell::Cell<usize>,
}
impl PathMemory<'_> {
    fn copy_source(&self, address: usize, output: &mut [u8]) -> bool {
        if self
            .denied
            .is_some_and(|denied| denied >= address && denied - address < output.len())
        {
            self.faults.set(self.faults.get() + 1);
            return false;
        }
        self.source.copy(address, output)
    }
}
impl Memory for PathMemory<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.guards.set(self.guards.get() + 1);
        self.copy_source(address, output)
    }
}


fn state(f: &mut Fixture, address: usize, id: u32) {
    f.u32(address + cstate::ID, id);
    f.u64(address + cstate::COUNTRY_MODIFIERS, 0x90000);
    f.u32(address + cstate::COUNTRY_MODIFIERS + 8, 0);
    f.u32(address + cstate::COUNTRY_MODIFIERS + 12, 0);
    f.put(address + cstate::COUNTRY_MODIFIERS + 16, &[0]);
    f.put(0x90000, &[0; 16]);
    f.array(address + cstate::BASE_MODIFIERS, 0, 0);
}

fn client(f: &mut Fixture, address: usize, vtable: usize, handle: u32, efficiency: [i64; 2]) {
    f.u64(address, vtable as u64);
    f.u32(address + CLIENT_CONVOYS, handle / 10);
    f.u32(address + CLIENT_CONVOYS + 4, handle / 10 + 1);
    f.u32(address + CLIENT_HANDLE_TYPE, TYPE_WORD);
    f.u32(address + CLIENT_HANDLE_ID, handle);
    f.u64(address + CLIENT_EFFICIENCY_A, efficiency[0] as u64);
    f.u64(address + CLIENT_EFFICIENCY_B, efficiency[1] as u64);
    f.u32(address + CLIENT_CONVOYS_BASE, handle / 10 + 2);
}

fn route(f: &mut Fixture, address: usize, kind: u8, ends: [usize; 2], path: &[usize]) {
    f.put(address, &[0; 0x70]);
    f.u64(address, ROUTE_VTABLE_RVA.0 as u64);
    f.put(address + ROUTE_KIND, &[kind]);
    let (ends_at, list) = if kind == NAVAL {
        (ROUTE_FROM_PORT, ROUTE_SEA_REGIONS)
    } else {
        (ROUTE_FROM, ROUTE_LAND_STATES)
    };
    f.u64(address + ends_at, ends[0] as u64);
    f.u64(address + ends_at + 8, ends[1] as u64);
    let data = address + 0x100;
    f.array(
        address + list,
        if path.is_empty() { 0 } else { data },
        path.len() as u32,
    );
    for (index, &item) in path.iter().enumerate() {
        f.u64(data + index * 8, item as u64);
    }
}

fn world() -> Fixture {
    let mut f = Fixture::new();
    f.u64(BAD_EFFICIENCY_THRESHOLD_RVA.0, THRESHOLD as u64);
    for (country, resources) in [(0x2000, 0x6000), (0x4000, 0x7000)] {
        f.array(country + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, 0, 0);
        for list in [
            ccountry_resources::RESOURCE_ORIGINS,
            RIGHTS_ORIGINS,
            LEND_LEASE_GIVEN,
            LEND_LEASE_RECEIVED,
        ] {
            f.array(resources + list, 0, 0);
        }
    }
    state(&mut f, 0x30000, 101);
    state(&mut f, 0x31000, 102);
    f.array(0x6000 + ccountry_resources::RESOURCE_ORIGINS, 0x20800, 1);
    f.u64(0x20800, 0x20000);
    client(&mut f, 0x20000, ORIGIN_VTABLE_RVA.0, 41, [100_000, 70_000]);
    f.u64(0x20000 + ORIGIN_STATE, 0x30000);
    f.u64(0x20000 + ORIGIN_EFFICIENCY, 70_000);
    f.u64(0x20000 + ORIGIN_ROUTE_FACTOR, 110_000);
    f.array(0x20000 + ORIGIN_RIGHTS, 0x20900, 1);
    f.u32(0x20900, 3);
    f.u32(0x20904, 2);
    f.u32(0x32000 + PROVINCE_ID, 11);
    f.u32(0x33000 + PROVINCE_ID, 12);
    f.u32(0x34000 + REGION_ID, 501);
    f.u32(0x35000 + REGION_ID, 502);
    route(
        &mut f,
        0x20000 + ORIGIN_ROUTE,
        NAVAL,
        [0x32000, 0x33000],
        &[0x34000, 0x35000],
    );
    f.array(0x6000 + DELIVERY_ROUTES, 0x40800, 3);
    f.put(0x40800, &[0; 24]);
    f.u64(0x40810, 0x40000);
    route(&mut f, 0x40000, 1, [0x30000, 0x31000], &[0x30000, 0x31000]);
    f.u32(0xa000 + exchange::REFERENCE, TYPE_WORD);
    f.u32(0xa000 + exchange::REFERENCE + 4, 0x33);
    f.u32(0xa000 + exchange::CONVOYS_ASSIGNED, 0);
    f.u32(0xa000 + exchange::CONVOYS_REQUIRED, 1);
    f.u32(0xa000 + CLIENT_CONVOYS_BASE, 2);
    f.u64(GAME_STATE + cgame_state::SUPPLY_SYSTEM, 0x50000);
    f.u64(0x50000 + SUPPLY_COUNTRY_SYSTEMS, 0x50800);
    f.put(0x50800, &[0; 24]);
    f.u64(0x50810, 0x51000);
    f.array(0x51000 + SUPPLY_TRANSFERS, 0x51800, 1);
    f.put(0x51800, &[0; SUPPLY_TRANSFER_STRIDE]);
    f.u64(0x51800 + SUPPLY_TRANSFER_CLIENT, 0x52000);
    client(&mut f, 0x52000, SUPPLY_VTABLE_RVA.0, 77, [100_000, 100_000]);
    route(&mut f, 0x52000 + SUPPLY_ROUTE, 0, [0, 0], &[]);
    f.u64(GAME_STATE + cgame_state::MARKET_MANAGER, 0x60000);
    f.array(0x60000 + MARKET_OWNED_CONTRACTS, 0x60800, 1);
    f.u64(0x60800, 0x61000);
    f.u32(0x61000 + CONTRACT_SELLER, 7);
    f.u32(0x61000 + CONTRACT_BUYER, 2);
    client(
        &mut f,
        0x61000 + CONTRACT_CLIENT,
        CONTRACT_CLIENT_VTABLE_RVA.0,
        88,
        [100_000, 50_000],
    );
    f.u64(0x61000 + CONTRACT_CLIENT + CONTRACT_CLIENT_ROUTE, 0x40000);
    for (country, status) in [(0x2000, 0x62000), (0x4000, 0x62200)] {
        f.u64(country + ccountry::EQUIPMENT_MARKET_STATUS, status);
        f.u64(status as usize + MARKET_STATUS_MANAGER, 0x60000);
    }
    for (table, data) in [(MARKET_SELLERS, 0x63000), (MARKET_BUYERS, 0x64000)] {
        f.array(0x60000 + table, data, 3);
        for slot in 0..3 {
            f.array(data + slot * MARKET_COUNTRY_STRIDE, 0, 0);
        }
    }
    f.array(0x63000 + MARKET_COUNTRY_STRIDE, 0x65000, 1);
    f.u64(0x65000, 0x61000);
    f.array(0x64000 + 2 * MARKET_COUNTRY_STRIDE, 0x65010, 1);
    f.u64(0x65010, 0x61000);

    f
}

#[derive(Debug, PartialEq, Eq)]
struct Rows {
    origins: Vec<OriginRow>,
    rights: Vec<RightsRow>,
    oil: Vec<OilRow>,
    clients: Vec<ClientRow>,
}

fn walk(memory: &impl Memory) -> (Outcomes, Rows) {
    let mut rows = Rows {
        origins: Vec::new(),
        rights: Vec::new(),
        oil: Vec::new(),
        clients: Vec::new(),
    };
    let outcomes = walk_buffer(
        memory,
        0,
        GAME_STATE,
        Outputs {
            origins: Buffer::Growing(&mut rows.origins),
            rights: Buffer::Growing(&mut rows.rights),
            oil: Buffer::Growing(&mut rows.oil),
            clients: Buffer::Growing(&mut rows.clients),
        },
    );
    (outcomes, rows)
}

struct Copies {
    image: Fixture,
    fail: std::cell::Cell<Option<usize>>,
    spans: std::cell::RefCell<Vec<(usize, usize)>>,
    batches: std::cell::Cell<usize>,
}

#[test]
fn effective_metadata_is_pass_local_and_keeps_current_values_absence_and_faults() {
    const ACCUMULATOR: usize = 0xb0000;
    const ENTRY: usize = 0xb1000;
    const TABLE: usize = 0xc0000;
    let key = LOCAL_RESOURCES_FACTOR;
    let definition = TABLE + key as usize * modifier_definition::STRIDE;
    let prepare = |memory: &mut Copies, present: bool, selector: u32| {
        memory.image.array(ACCUMULATOR, ENTRY, u32::from(present));
        memory.image.put(ENTRY, &[0; 16]);
        memory.image.u32(ENTRY, key);
        memory.image.u64(ENTRY + 8, 123_456);
        memory
            .image
            .u64(modifier_definition::TABLE_RVA.0, TABLE as u64);
        memory
            .image
            .u32(definition + modifier_definition::FEATURE_SELECTOR, selector);
        memory.image.u32(
            definition + modifier_definition::FLAGS,
            modifier_definition::CLAMP_MAXIMUM,
        );
        memory
            .image
            .u64(modifier_definition::ELIGIBILITY_CALLBACK_RVA.0, 0);
    };
    for failed in [
        None,
        Some(modifier_definition::TABLE_RVA.0),
        Some(definition + modifier_definition::FEATURE_SELECTOR),
        Some(definition + modifier_definition::FLAGS),
    ] {
        let mut serial = Copies::new(failed);
        prepare(&mut serial, true, 0);
        let expected = modifier_accumulator::lookup_effective_at(&serial, 0, ACCUMULATOR, key)
            .map(|value| value.effective);
        let mut cached = Copies::new(failed);
        prepare(&mut cached, true, 0);
        let metadata = Default::default();
        assert_eq!(effective(&cached, 0, ACCUMULATOR, key, &metadata), expected);
        assert_eq!(
            *cached.spans.borrow(),
            *serial.spans.borrow(),
            "first demand {failed:?}"
        );
        if failed.is_some() {
            assert!(metadata.get().is_none());
            assert_eq!(
                effective(&cached, 0, ACCUMULATOR, key, &metadata),
                Ok(100_000)
            );
        }
        assert!(metadata.get().is_some());
        cached.image.u64(ENTRY + 8, (-7_i64) as u64);
        cached.spans.borrow_mut().clear();
        assert_eq!(effective(&cached, 0, ACCUMULATOR, key, &metadata), Ok(0));
        assert!(
            !cached
                .spans
                .borrow()
                .iter()
                .any(|&(address, _)| address == modifier_definition::TABLE_RVA.0)
        );
        cached.image.u32(definition + modifier_definition::FLAGS, 0);
        assert_eq!(
            effective(&cached, 0, ACCUMULATOR, key, &Default::default()),
            Ok(-7)
        );
    }
    for (present, selector) in [(false, 0), (true, 1)] {
        let mut memory = Copies::new(None);
        prepare(&mut memory, present, selector);
        memory
            .image
            .bytes
            .remove(&(definition + modifier_definition::FLAGS));
        let metadata = Default::default();
        assert_eq!(effective(&memory, 0, ACCUMULATOR, key, &metadata), Ok(0));
        assert_eq!(metadata.get().is_some(), present);
        let spans = memory.spans.borrow();
        assert!(
            !spans
                .iter()
                .any(|&(address, _)| address == definition + modifier_definition::FLAGS)
        );
        if !present {
            assert!(
                !spans
                    .iter()
                    .any(|&(address, _)| address == modifier_definition::TABLE_RVA.0)
            );
        }
    }
}

impl Copies {
    fn new(fail: Option<usize>) -> Self {
        Self {
            image: world(),
            fail: std::cell::Cell::new(fail),
            spans: Default::default(),
            batches: Default::default(),
        }
    }
}
impl Memory for Copies {
    fn copy(&self, at: usize, output: &mut [u8]) -> bool {
        self.spans.borrow_mut().push((at, output.len()));
        if self.fail.get() == Some(at) {
            self.fail.set(None);
            return false;
        }
        self.image.copy(at, output)
    }
    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.batches.set(self.batches.get() + 1);
        for (n, (&at, output)) in addresses.iter().zip(destinations).enumerate() {
            if !self.copy(at, output) {
                return n;
            }
        }
        N
    }
}

#[test]
fn convoy_clients_admit_whatever_dynamic_type_word_their_handles_carry() {
    let baseline = walk(&world());
    assert_eq!(baseline.0.clients, Outcome::Rows { len: 3 });
    for word in [0, 53, u32::MAX] {
        let mut f = world();
        for client in [0xa000, 0x52000, 0x61000 + CONTRACT_CLIENT] {
            f.u32(client + CLIENT_HANDLE_TYPE, word);
        }
        assert_eq!(walk(&f), baseline, "type word {word}");
    }
    let mut f = world();
    f.u32(
        0x61000 + CONTRACT_CLIENT + CLIENT_HANDLE_TYPE,
        TYPE_WORD + 1,
    );
    f.u32(0x61000 + CONTRACT_CLIENT + CLIENT_HANDLE_ID, 77);
    let (outcomes, _) = walk(&f);
    assert_eq!(
        outcomes.clients,
        Outcome::Unavailable {
            reason: "duplicate convoy client handle in native order index"
        }
    );
    assert_eq!(outcomes.origins, baseline.0.origins);
}

#[test]
fn every_client_names_its_route_and_whether_its_line_is_bad() {
    let f = world();
    let (outcomes, rows) = walk(&f);
    assert_eq!(
        outcomes,
        Outcomes {
            origins: Outcome::Rows { len: 1 },
            rights: Outcome::Rows { len: 1 },
            oil: Outcome::Rows { len: 0 },
            clients: Outcome::Rows { len: 3 },
        }
    );
    assert_eq!(
        rows.origins[..1],
        [OriginRow {
            ordinal: 0,
            state: 101,
            country: 7,
            list: 0,
            efficiency: 70_000,
            route_factor: 110_000,
            local_resources_factor: 0,
            bad: true,
            convoys: [4, 5],
            convoys_base: 6,
            route_address: 0x20000 + ORIGIN_ROUTE,
        }]
    );
    assert_eq!(
        rows.rights[..1],
        [RightsRow {
            ordinal: 0,
            state: 101,
            resource: 3,
            holder: 2,
        }]
    );
    let delivery = RouteKey {
        class: DELIVERY_ROUTE_CLASS,
        country: 7,
        other: 2,
    };
    assert_eq!(
        rows.clients[..3],
        [
            ClientRow {
                address: 0xa000,
                owner_ordinal: None,
                other_ordinal: None,
                handle: 0x33,
                category: IMPORT,
                owner: 2,
                other: 7,
                route: delivery,
                bad: false,
                convoys: [0, 1],
                efficiency: [100_000, 99_999],
                convoys_base: 2,
                route_address: 0x40000,
            },
            ClientRow {
                address: 0x52000,
                owner_ordinal: Some(0),
                other_ordinal: None,
                handle: 77,
                category: SUPPLY_TRANSFER,
                owner: 2,
                other: 0,
                route: RouteKey {
                    class: SUPPLY_ROUTE_CLASS,
                    country: 2,
                    other: 77,
                },
                bad: false,
                convoys: [7, 8],
                efficiency: [100_000, 100_000],
                convoys_base: 9,
                route_address: 0x52000 + SUPPLY_ROUTE,
            },
            ClientRow {
                address: 0x61000 + CONTRACT_CLIENT,
                owner_ordinal: Some(0),
                other_ordinal: Some(0),
                handle: 88,
                category: MARKET,
                owner: 7,
                other: 2,
                route: delivery,
                bad: true,
                convoys: [8, 9],
                efficiency: [100_000, 50_000],
                convoys_base: 10,
                route_address: 0x40000,
            },
        ]
    );
}

#[test]
fn routes_draw_ports_and_regions_by_sea_and_states_by_land() {
    let f = world();
    let mut path = Vec::new();
    let key = RouteKey {
        class: ORIGIN_ROUTE_CLASS,
        country: 7,
        other: 101,
    };
    let naval = read_route(&f, 0, key, 0x20000 + ORIGIN_ROUTE, None, &mut path).unwrap();
    assert_eq!(
        (naval.kind, naval.from, naval.to, naval.path_len),
        (NAVAL, 11, 12, 2)
    );
    let land = read_route(&f, 0, key, 0x40000, None, &mut path).unwrap();
    assert_eq!(
        (land.kind, land.from, land.to, land.path_len),
        (1, 101, 102, 2)
    );
    assert_eq!(path, [501, 502, 101, 102]);
    let none = read_route(&f, 0, key, 0x52000 + SUPPLY_ROUTE, None, &mut path).unwrap();
    assert_eq!((none.kind, none.from, none.to, none.path_len), (0, 0, 0, 0));
    assert_eq!(path.len(), 4);
}

#[test]
fn a_client_of_an_unexpected_type_refuses_the_tables_by_name() {
    let mut f = world();
    f.u64(0x52000, ROUTE_VTABLE_RVA.0 as u64);
    let (outcomes, _) = walk(&f);
    assert_eq!(
        outcomes.clients,
        Outcome::Unavailable {
            reason: "convoy client of an unexpected type"
        }
    );
    assert_eq!(outcomes.origins, Outcome::Rows { len: 1 });
    assert_eq!(outcomes.rights, Outcome::Rows { len: 1 });
    assert_eq!(outcomes.oil, Outcome::Rows { len: 0 });
}

#[test]
fn an_unreadable_origin_refuses_the_origins_and_rights_alone() {
    let mut f = world();
    f.u64(0x20000, ROUTE_VTABLE_RVA.0 as u64);
    let (outcomes, rows) = walk(&f);
    assert_eq!(
        outcomes.origins,
        Outcome::Unavailable {
            reason: "origin vtable mismatch"
        }
    );
    assert_eq!(outcomes.rights, outcomes.origins);
    assert_eq!(outcomes.clients, Outcome::Rows { len: 3 });
    let (_, healthy) = walk(&world());
    assert_eq!(rows.clients[..3], healthy.clients[..3]);
}

#[test]
fn a_rights_holder_origin_reads_its_own_route_and_line() {
    let mut f = world();
    f.array(0x7000 + RIGHTS_ORIGINS, 0x21800, 1);
    f.put(0x21800, &[0; RIGHTS_ORIGIN_STRIDE]);
    f.u64(0x21800, 0x21000);
    client(&mut f, 0x21000, ORIGIN_VTABLE_RVA.0, 55, [100_000, 60_000]);
    f.u64(0x21000 + ORIGIN_STATE, 0x31000);
    f.u64(0x21000 + ORIGIN_EFFICIENCY, 60_000);
    f.u64(0x21000 + ORIGIN_ROUTE_FACTOR, 100_000);
    f.array(0x21000 + ORIGIN_RIGHTS, 0, 0);
    route(
        &mut f,
        0x21000 + ORIGIN_ROUTE,
        1,
        [0x31000, 0x30000],
        &[0x31000, 0x30000],
    );
    let (outcomes, rows) = walk(&f);
    assert_eq!(outcomes.origins, Outcome::Rows { len: 2 });
    let held = rows.origins.iter().find(|row| row.list == 1).unwrap();
    assert_eq!(
        (held.state, held.country, held.bad, held.route_address),
        (102, 2, true, 0x21000 + ORIGIN_ROUTE)
    );
}

#[test]
fn a_line_is_bad_only_below_the_threshold() {
    let mut f = world();
    for (factors, bad) in [
        ([100_000, 80_000], false),
        ([100_000, 79_999], true),
        ([-100_000, 100_000], true),
    ] {
        f.u64(0x52000 + CLIENT_EFFICIENCY_A, factors[0] as u64);
        f.u64(0x52000 + CLIENT_EFFICIENCY_B, factors[1] as u64);
        assert_eq!(client_bad(&f, 0x52000, THRESHOLD), Ok(bad), "{factors:?}");
    }
}

#[test]
fn region_weights_skip_empty_roster_slots_and_refuse_a_foreign_object() {
    use engine_native_parts::cstrategic_region as region;
    let mut f = Fixture::new();
    f.array(GAME_STATE + cgame_state::STRATEGIC_REGIONS, 0x80000, 3);
    f.u64(0x80000, 0);
    for (slot, (address, id, weight)) in [(0x81000, 501, 12), (0x82000, 7, -3)]
        .into_iter()
        .enumerate()
    {
        f.u64(0x80008 + slot * 8, address as u64);
        f.u64(address, region::VTABLE_RVA.0 as u64);
        f.u32(address + region::ID, id);
        f.u32(address + region::ROUTE_WEIGHT, weight as u32);
    }
    let read = |f: &Fixture| {
        let mut rows = Vec::new();
        let outcome = walk_region_weights(f, 0, GAME_STATE, Buffer::Growing(&mut rows));
        (outcome, rows)
    };
    assert_eq!(
        read(&f),
        (
            Outcome::Rows { len: 2 },
            vec![
                RegionWeightRow {
                    region: 501,
                    weight: 12
                },
                RegionWeightRow {
                    region: 7,
                    weight: -3
                },
            ]
        )
    );
    f.bytes.remove(&(0x82000 + region::ROUTE_WEIGHT));
    assert_eq!(
        read(&f).0,
        Outcome::Unavailable {
            reason: "strategic region route weight unreadable"
        }
    );
    f.u32(0x82000 + region::ROUTE_WEIGHT, 1);
    f.u64(0x82000, ROUTE_VTABLE_RVA.0 as u64);
    assert_eq!(
        read(&f).0,
        Outcome::Unavailable {
            reason: "strategic region vtable mismatch"
        }
    );
}

#[test]
fn only_a_gated_state_is_read_for_temporary_resources() {
    let mut f = world();
    let descriptors = f.descriptors();
    f.u32(0xd000 + cstrategic_resource::TEMPORARY_KEY, 0x55);
    f.array(GAME_STATE + cgame_state::STATES, 0x70000, 3);
    f.put(0x70000, &[0; 24]);
    f.u64(0x70008, 0x30000);
    f.u64(0x70010, 0x31000);
    for state in [0x30000, 0x31000] {
        f.u32(state + STATE_TEMPORARY_LIST_COUNT, 0);
        f.put(state + STATE_TEMPORARY_FLAG, &[0]);
    }
    let read = |f: &Fixture| {
        let mut rows = Vec::new();
        let outcome = walk_temporary(f, 0, GAME_STATE, &descriptors, Buffer::Growing(&mut rows));
        (outcome, rows.len())
    };
    f.bytes.retain(|&address, _| {
        !(0x31000 + cstate::BASE_MODIFIERS..0x31010 + cstate::BASE_MODIFIERS).contains(&address)
    });
    assert_eq!(read(&f), (Outcome::Rows { len: 0 }, 0));
    f.put(0x31000 + STATE_TEMPORARY_FLAG, &[1]);
    assert!(matches!(read(&f).0, Outcome::Unavailable { .. }));
    f.array(0x31000 + cstate::BASE_MODIFIERS, 0, 0);
    assert_eq!(read(&f), (Outcome::Rows { len: 0 }, 0));
}

fn serial_temporary(
    memory: &impl Memory,
    base: usize,
    descriptors: &[cstrategic_resource::Row],
    rows: &mut Vec<TemporaryRow>,
) -> Result<(), &'static str> {
    let states = array(
        memory,
        at(GAME_STATE, cgame_state::STATES)?,
        8,
        "state table unreadable",
    )?;
    for index in 0..states.count {
        let state = element(memory, states, index, 8, "state unreadable")?;
        if state == 0 {
            continue;
        }
        let count = read::<i32>(memory, at(state, STATE_TEMPORARY_LIST_COUNT)?)
            .ok_or("state temporary list unreadable")?;
        let flag = read::<u8>(memory, at(state, STATE_TEMPORARY_FLAG)?)
            .ok_or("state temporary flag unreadable")?;
        if count == 0 && flag == 0 {
            continue;
        }
        let id = read::<u32>(memory, at(state, cstate::ID)?).ok_or("state id unreadable")?;
        let accumulator = at(state, cstate::BASE_MODIFIERS)?;
        for descriptor in descriptors {
            let key = read::<u32>(
                memory,
                at(descriptor.address, cstrategic_resource::TEMPORARY_KEY)?,
            )
            .ok_or("resource temporary key unreadable")?;
            if key == 0 {
                continue;
            }
            let amount = modifier_accumulator::lookup_effective_at(memory, base, accumulator, key)?
                .effective;
            if amount != 0 {
                rows.push(TemporaryRow {
                    state: id,
                    resource: descriptor.token,
                    amount,
                });
            }
        }
    }
    Ok(())
}

const TEMPORARY_SLOTS: usize = 0x80000;

fn temporary_state(slot: usize) -> usize {
    0x10_0000 + slot * 0x1000
}

fn temporary_states() -> (Fixture, Vec<cstrategic_resource::Row>) {
    let mut f = world();
    let descriptors = f.descriptors();
    f.u32(0xd000 + cstrategic_resource::TEMPORARY_KEY, 0x55);
    let (slots, count, state) = (TEMPORARY_SLOTS, 130, temporary_state);
    f.array(GAME_STATE + cgame_state::STATES, slots, count);
    for slot in 0..count as usize {
        if slot % 7 == 3 {
            f.u64(slots + slot * 8, 0);
            continue;
        }
        f.u64(slots + slot * 8, state(slot) as u64);
        f.u32(
            state(slot) + STATE_TEMPORARY_LIST_COUNT,
            u32::from(slot % 5 == 1),
        );
        f.put(
            state(slot) + STATE_TEMPORARY_FLAG,
            &[u8::from(slot % 11 == 2)],
        );
        f.u32(state(slot) + cstate::ID, slot as u32);
        f.array(state(slot) + cstate::BASE_MODIFIERS, 0, 0);
    }
    (f, descriptors)
}

#[test]
fn the_batched_temporary_walk_keeps_every_serial_row_and_refusal() {
    let (f, descriptors) = temporary_states();
    let (slots, state) = (TEMPORARY_SLOTS, temporary_state);
    for denied in [
        None,
        Some(slots + 64 * 8 + 3),
        Some(state(6) + STATE_TEMPORARY_LIST_COUNT),
        Some(state(13) + STATE_TEMPORARY_FLAG),
        Some(state(1) + cstate::ID),
        Some(state(71) + cstate::BASE_MODIFIERS),
        Some(0xd000 + cstrategic_resource::TEMPORARY_KEY),
    ] {
        let memory = || PathMemory {
            source: &f,
            denied,
            guards: Default::default(),
            faults: Default::default(),
        };
        let mut expected = Vec::new();
        let reference = match serial_temporary(&memory(), 0, &descriptors, &mut expected) {
            Ok(()) => Outcome::Rows {
                len: expected.len(),
            },
            Err(reason) => Outcome::Unavailable { reason },
        };
        let mut rows = Vec::new();
        let outcome = walk_temporary(
            &memory(),
            0,
            GAME_STATE,
            &descriptors,
            Buffer::Growing(&mut rows),
        );
        assert_eq!(outcome, reference, "fault {denied:?}");
        if let Outcome::Rows { len } = outcome {
            assert_eq!(rows[..len], expected[..], "fault {denied:?}");
        }
    }
}


#[test]
fn a_region_outside_the_records_is_full_and_one_inside_reads_its_efficiency() {
    let mut f = Fixture::new();
    let stride = engine_native_naval::cstrategic_navy::REGIONAL_CONVOYS_STRIDE;
    let efficiency = engine_native_naval::cstrategic_navy::REGIONAL_CONVOY_EFFICIENCY;
    f.u64(0x80000 + 2 * stride + efficiency, 45_000);
    let records = Array {
        data: 0x80000,
        count: 3,
    };
    let read = |region| engine_native_naval::cstrategic_navy::regional_convoy_efficiency(&f, records, region);
    assert_eq!(read(2), Ok(45_000));
    assert_eq!(read(3), Ok(100_000));
    assert!(read(1).is_err());
}

#[test]
fn only_a_bad_naval_line_reads_regional_efficiency_and_an_unread_navy_refuses() {
    let f = world();
    let (_, rows) = walk(&f);
    let regional = |origins: &[OriginRow], clients: &[ClientRow]| {
        let mut rows = Vec::new();
        let outcome = walk_regional(
            &f,
            0,
            GAME_STATE,
            origins,
            clients,
            &mut Vec::new(),
            Buffer::Growing(&mut rows),
        );
        (outcome, rows.len())
    };
    assert_eq!(regional(&[], &rows.clients), (Outcome::Rows { len: 0 }, 0));
    assert!(matches!(
        regional(&rows.origins, &rows.clients).0,
        Outcome::Unavailable { .. }
    ));
}

#[test]
fn market_directional_positions_do_not_follow_global_contract_or_handle_order() {
    let mut f = world();
    let copy: Vec<_> = (0..0x200)
        .map(|offset| *f.bytes.get(&(0x61000 + offset)).unwrap_or(&0))
        .collect();
    f.put(0x66000, &copy);
    client(
        &mut f,
        0x66000 + CONTRACT_CLIENT,
        CONTRACT_CLIENT_VTABLE_RVA.0,
        89,
        [100_000, 50_000],
    );
    f.array(0x60000 + MARKET_OWNED_CONTRACTS, 0x60800, 2);
    f.u64(0x60808, 0x66000);
    f.array(0x63000 + MARKET_COUNTRY_STRIDE, 0x65000, 2);
    f.u64(0x65000, 0x66000);
    f.u64(0x65008, 0x61000);
    f.array(0x64000 + 2 * MARKET_COUNTRY_STRIDE, 0x65010, 2);
    f.u64(0x65010, 0x61000);
    f.u64(0x65018, 0x66000);
    let (outcomes, rows) = walk(&f);
    assert_eq!(outcomes.clients, Outcome::Rows { len: 4 });
    let orders: Vec<_> = rows.clients[..4]
        .iter()
        .filter(|row| row.category == MARKET)
        .map(|row| (row.handle, row.owner_ordinal, row.other_ordinal))
        .collect();
    assert_eq!(orders, [(88, Some(1), Some(0)), (89, Some(0), Some(1))]);
}

#[test]
fn market_route_states_are_separate_from_ports_and_authenticate_against_the_state_roster() {
    let mut f = world();
    let address = 0x20000 + ORIGIN_ROUTE;
    f.u64(address + ROUTE_FROM, 0x30000);
    f.u64(address + ROUTE_TO, 0x31000);
    for state in [0x30000, 0x31000] {
        f.u64(state, cstate::VTABLE_RVA.0 as u64);
    }
    f.array(GAME_STATE + cgame_state::STATES, 0x80000, 103);
    f.u64(0x80000 + 101 * 8, 0x30000);
    f.u64(0x80000 + 102 * 8, 0x31000);
    let mut path = Vec::new();
    let row = read_route(
        &f,
        0,
        RouteKey::default(),
        address,
        Some(GAME_STATE),
        &mut path,
    )
    .unwrap();
    assert_eq!((row.from, row.to), (11, 12));
    assert_eq!(
        (row.source_state, row.destination_state),
        (Some(101), Some(102))
    );
    let row = read_route(&f, 0, RouteKey::default(), address, None, &mut path).unwrap();
    assert_eq!((row.source_state, row.destination_state), (None, None));
    f.u64(0x80000 + 102 * 8, 0x30000);
    assert_eq!(
        read_route(
            &f,
            0,
            RouteKey::default(),
            address,
            Some(GAME_STATE),
            &mut path
        ),
        Err("market route state roster backlink mismatch")
    );
    f.u64(0x31000, 0);
    assert_eq!(
        read_route(
            &f,
            0,
            RouteKey::default(),
            address,
            Some(GAME_STATE),
            &mut path
        ),
        Err("market route state vtable mismatch")
    );
}

#[test]
fn batched_supply_transfers_and_regional_route_dedup_match_scalar_behavior() {
    let mut f = world();
    let count = 70_u32;
    let table_data = 0x10_0000;
    f.array(0x51000 + SUPPLY_TRANSFERS, table_data, count);
    for index in 0..count as usize {
        let entry = table_data + index * SUPPLY_TRANSFER_STRIDE;
        let client_addr = 0x12_0000 + index * 0x200;
        f.put(entry, &[0; SUPPLY_TRANSFER_STRIDE]);
        f.u64(entry + SUPPLY_TRANSFER_CLIENT, client_addr as u64);
        client(
            &mut f,
            client_addr,
            SUPPLY_VTABLE_RVA.0,
            200 + index as u32,
            [100_000, 100_000],
        );
        route(&mut f, client_addr + SUPPLY_ROUTE, 0, [0, 0], &[]);
    }
    let (outcomes, rows) = walk(&f);
    assert_eq!(outcomes.clients, Outcome::Rows { len: count as usize + 2 });
    let supply_rows: Vec<_> = rows
        .clients
        .iter()
        .filter(|row| row.category == SUPPLY_TRANSFER)
        .collect();
    assert_eq!(supply_rows.len(), count as usize);
    for (index, row) in supply_rows.iter().enumerate() {
        assert_eq!(row.owner_ordinal, Some(index as u32));
        assert_eq!(row.handle, 200 + index as u32);
    }
    f.u64(0x12_0000 + 66 * 0x200, ROUTE_VTABLE_RVA.0 as u64);
    let (bad_outcomes, _) = walk(&f);
    assert_eq!(
        bad_outcomes.clients,
        Outcome::Unavailable {
            reason: "convoy client of an unexpected type"
        }
    );
    let f = world();
    let (_, rows) = walk(&f);
    let dup_origins = [rows.origins[0], rows.origins[0]];
    let memory = PathMemory {
        source: &f,
        denied: Some(0x20000 + ORIGIN_ROUTE),
        guards: Default::default(),
        faults: Default::default(),
    };
    let mut out = Vec::new();
    let outcome = walk_regional(
        &memory,
        0,
        GAME_STATE,
        &dup_origins,
        &[],
        &mut Vec::new(),
        Buffer::Growing(&mut out),
    );
    assert!(matches!(outcome, Outcome::Unavailable { .. }));
    assert_eq!(memory.faults.get(), 1);
}
