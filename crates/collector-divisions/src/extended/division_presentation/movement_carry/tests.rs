use super::*;

const LOCATION: usize = 0x1000;
const REGION: usize = 0x2000;

struct Traced {
    bytes: Vec<u8>,
    reads: std::cell::RefCell<Vec<usize>>,
}

impl Memory for Traced {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.borrow_mut().push(address);
        engine_native_memory::memory::SliceMemory {
            base: 0,
            bytes: &self.bytes,
        }
        .copy(address, output)
    }
}

fn located_at(region: usize, id: u32) -> Traced {
    let mut bytes = vec![0; 0x3000];
    let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
    put(
        LOCATION + cprovince::STRATEGIC_REGION,
        &(region as u64).to_le_bytes(),
    );
    put(
        region,
        &(engine_native_parts::cstrategic_region::VTABLE_RVA.0 as u64).to_le_bytes(),
    );
    put(
        region + engine_native_parts::cstrategic_region::ID,
        &id.to_le_bytes(),
    );
    Traced {
        bytes,
        reads: Default::default(),
    }
}

fn transfer(location: usize) -> DivisionSeed {
    DivisionSeed {
        division: 1,
        logical_owner: Some(7),
        location: Some(location),
        ..Default::default()
    }
}


#[test]
fn a_locations_region_is_read_every_hour_and_authenticated_once() {
    let mut transport = Transport::default();
    let memory = located_at(REGION, 5);
    let held = TransportRegion {
        id: 5,
        pointer: REGION,
    };
    transport.begin(2).unwrap();
    transport.push(&memory, 0, 0, &transfer(LOCATION));
    transport.push(&memory, 0, 1, &transfer(LOCATION));
    assert_eq!(transport.pending, [(0, Ok((7, held))), (1, Ok((7, held)))]);

    let moved = REGION + 0x400;
    let memory = located_at(moved, 9);
    transport.begin(2).unwrap();
    transport.push(&memory, 0, 0, &transfer(LOCATION));
    assert!(memory.reads.borrow().contains(&moved));
    assert_eq!(
        transport.pending,
        [(
            0,
            Ok((
                7,
                TransportRegion {
                    id: 9,
                    pointer: moved,
                }
            ))
        )]
    );

    transport.push(&memory, 0, 1, &transfer(0x2800));
    assert_eq!(
        transport.pending[1],
        (1, Err("division transport source region absent"))
    );
    assert!(!transport.regions.contains_key(&0));
}

