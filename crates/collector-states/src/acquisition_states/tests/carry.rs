use super::*;
use collector_observers::territory_changes::{Domain, Target};
use engine_mutations::{territory_mutations::MUTATIONS, territory_mutations::Receiver};

fn domain() -> &'static Domain {
    Box::leak(Box::new(Domain::enabled(64, 64)))
}

fn store(domain: &'static Domain) -> Option<Box<StateStore>> {
    Some(Box::new(StateStore::new(domain)))
}

fn named() -> Vec<u8> {
    use engine_native_memory::msvc_string::LENGTH;
    let mut bytes = fixture();
    for (at, text) in [
        (FIRST + cstate::PRIMARY_DISPLAY_NAME, b"Alpha".as_slice()),
        (
            LAST + cstate::SECONDARY_DISPLAY_NAME,
            b"Bravo Land".as_slice(),
        ),
    ] {
        bytes[at..at + text.len()].copy_from_slice(text);
        put(&mut bytes, at + LENGTH, (text.len() as u64).to_le_bytes());
    }
    bytes
}

fn carried_request(store: &mut Option<Box<StateStore>>) -> Request {
    let mut request = request(2);
    request.inputs = Inputs::with_capacity(2).unwrap();
    request.store = store.take();
    request
}

fn hour(store: &mut Option<Box<StateStore>>, memory: &impl Memory) -> Request {
    let mut request = carried_request(store);
    let report = request.run(memory);
    assert!(matches!(report.census.result, Outcome::Rows { len: 2 }));
    *store = request.store.take();
    request
}

fn assert_fresh(carried: &Request, memory: &impl Memory) {
    let mut fresh = carried_request(&mut None);
    fresh.run(memory);
    assert_eq!(carried.census.payload[..2], fresh.census.payload[..2]);
    assert_eq!(
        (carried.names.len, carried.names.required),
        (fresh.names.len, fresh.names.required)
    );
    assert_eq!(
        carried.names.bytes[..carried.names.len],
        fresh.names.bytes[..fresh.names.len]
    );
    assert_eq!(carried.inputs.outcome, fresh.inputs.outcome);
    for id in [1, 3] {
        assert_eq!(carried.inputs.fraction(id), fresh.inputs.fraction(id));
    }
    assert_eq!(carried.visitor.outcomes(), fresh.visitor.outcomes());
    assert_eq!(carried.visitor.rows(), fresh.visitor.rows());
}

fn reads(memory: &Traced, address: usize) -> usize {
    memory
        .calls
        .borrow()
        .iter()
        .filter(|(at, _)| *at == address)
        .count()
}

fn reread(memory: &Traced) -> [bool; 2] {
    [FIRST, LAST].map(|state| reads(memory, state + cstate::OWNER) != 0)
}

#[test]
fn a_quiet_hour_carries_every_state_and_reads_only_identity_manpower_and_flags() {
    let bytes = named();
    let domain = domain();
    let mut store = store(domain);
    let first = Traced::new(&bytes);
    hour(&mut store, &first);
    assert_eq!(reread(&first), [true, true]);
    let memory = Traced::new(&bytes);
    let carried = hour(&mut store, &memory);
    for state in [FIRST, LAST] {
        assert_eq!(reads(&memory, state + cstate::OWNER), 0);
        assert_eq!(reads(&memory, state + cstate::PRIMARY_DISPLAY_NAME), 0);
        assert_eq!(reads(&memory, state + cstate::MANPOWER_AVAILABLE), 1);
        assert_eq!(reads(&memory, state + cstate::DEMILITARIZED), 1);
        assert_eq!(reads(&memory, state), 2);
    }
    assert_fresh(&carried, &Traced::new(&bytes));
    let counts = store.as_ref().unwrap().counts();
    assert_eq!((counts.reused, counts.read, counts.quiet), (2, 0, true));
    let mut changed = bytes.clone();
    put(
        &mut changed,
        FIRST + cstate::MANPOWER_AVAILABLE,
        77_i32.to_le_bytes(),
    );
    let carried = hour(&mut store, &Traced::new(&changed));
    assert_eq!(carried.census.payload[0].manpower_available, 77);
    assert_fresh(&carried, &Traced::new(&changed));
}

#[test]
fn each_state_site_rereads_exactly_its_state() {
    let bytes = named();
    let mut written = bytes.clone();
    put(
        &mut written,
        LAST + cstate::OWNER,
        0x8000_0007_u32.to_le_bytes(),
    );
    for (site, (mutation, receiver)) in MUTATIONS.iter().enumerate() {
        let domain = domain();
        let mut store = store(domain);
        hour(&mut store, &Traced::new(&bytes));
        let (target, expected) = match *receiver {
            Receiver::State(rows) => (
                Target::State {
                    id: Some(3),
                    state: rows.state,
                    provinces: rows.provinces,
                },
                [false, rows.state],
            ),
            Receiver::Province => (Target::Province(Some(3)), [false, false]),
            Receiver::EveryProvince => (Target::EveryProvince, [false, false]),
            Receiver::EveryState => (Target::EveryState, [true, true]),
        };
        drop(domain.notify(site, target));
        let memory = Traced::new(&written);
        let carried = hour(&mut store, &memory);
        assert_eq!(reread(&memory), expected, "{}", mutation.name);
        if expected[1] {
            assert_fresh(&carried, &Traced::new(&written));
            assert_eq!(carried.census.payload[1].owner, 0x8000_0007);
        }
    }
}

#[test]
fn a_changed_infrastructure_operand_rereads_every_state() {
    struct PerLevel<'a>(&'a Traced<'a>, i64);
    impl Memory for PerLevel<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            if address == 0x033e_5080 && destination.len() == 8 {
                destination.copy_from_slice(&self.1.to_le_bytes());
                return true;
            }
            self.0.copy(address, destination)
        }
    }
    let bytes = named();
    let mut store = store(domain());
    hour(&mut store, &Traced::new(&bytes));
    let traced = Traced::new(&bytes);
    let memory = PerLevel(&traced, -15_000);
    let carried = hour(&mut store, &memory);
    assert_eq!(reread(&traced), [true, true]);
    assert_eq!(
        carried.census.payload[0].movement_infrastructure,
        i64::from(MAXIMUM) * -15_000
    );
    assert_fresh(&carried, &memory);
    assert!(store.as_ref().unwrap().counts().full);
}
