use super::*;
use engine_native_memory::{Memory, memory::SliceMemory};
use crate::{corder_instance as order, corders_group as group};

const MEMBER: usize = 0x1000;
const OWN: usize = 0x2000;
const PARENT: usize = 0x3000;
const ORDER: usize = 0x4000;
const ROOTS: usize = 0x5000;
const MEMBERS: usize = 0x6000;

struct Fixture {
    bytes: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let mut result = Self {
            bytes: vec![0; 0x9000],
        };
        result.word(MEMBER + GROUP, OWN as u64);
        result.word(OWN, group::VTABLE_RVA.0 as u64);
        result.word(OWN + group::HANDLE, 0xffff_ffff_0000_0035);
        result.word(PARENT, engine_native_parts::carmy_group::VTABLE_RVA.0 as u64);
        result.word(PARENT + group::HANDLE, 0xffff_fffe_0000_0035);
        result
    }

    fn word(&mut self, at: usize, value: u64) {
        self.bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn array(&mut self, at: usize, data: usize, count: u32) {
        self.word(at, data as u64);
        self.bytes[at + 8..at + 12].copy_from_slice(&count.to_le_bytes());
        self.bytes[at + 12..at + 16].copy_from_slice(&count.to_le_bytes());
    }

    fn assigned(&mut self, owner: usize, offset: usize, index: usize) {
        self.array(owner + offset, ROOTS, 1);
        self.word(ROOTS, ORDER as u64);
        self.word(ORDER, order::VTABLE_RVA.0 as u64);
        self.word(ORDER + order::OWNER, owner as u64);
        self.array(
            ORDER + order::ASSIGNED_MEMBER_DATA,
            MEMBERS,
            index as u32 + 1,
        );
        self.word(MEMBERS + index * 8, MEMBER as u64);
    }
}

impl Memory for Fixture {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        SliceMemory {
            base: 0,
            bytes: &self.bytes,
        }
        .copy(address, destination)
    }
}

struct Trace<'a> {
    source: &'a Fixture,
    reads: std::cell::RefCell<Vec<(usize, usize)>>,
    fault: Option<usize>,
}
impl Memory for Trace<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, output.len()));
        self.fault != Some(address) && self.source.copy(address, output)
    }
}
impl<'a> Trace<'a> {
    fn new(source: &'a Fixture) -> Self {
        Self {
            source,
            reads: Default::default(),
            fault: None,
        }
    }
    fn count(&self, address: usize) -> usize {
        self.reads
            .borrow()
            .iter()
            .filter(|&&(at, _)| at == address)
            .count()
    }
}

fn packet(queries: &[(usize, usize)]) -> MembershipPacket {
    let mut result = MembershipPacket::new(queries.len(), 16, 16, 16);
    for &(member, own_group) in queries {
        result
            .push_query(MembershipQuery { member, own_group })
            .unwrap();
    }
    result
}

#[test]
fn packet_matches_scalar_branch_and_static_fault_outcomes() {
    for owner in [OWN, PARENT] {
        for offset in [group::PRIMARY_ORDER_DATA, group::SECONDARY_ORDER_DATA] {
            let mut source = Fixture::new();
            source.word(OWN + group::PARENT, PARENT as u64);
            source.assigned(owner, offset, 64);
            let direct = Trace::new(&source);
            let expected = has_order(&direct, 0, MEMBER);
            let mut inputs = packet(&[(MEMBER, OWN)]);
            inputs.acquire(&source, 0);
            assert_eq!(inputs.outcome(0), expected);
            let addresses: std::collections::BTreeSet<_> = direct
                .reads
                .borrow()
                .iter()
                .map(|&(at, _)| at)
                .filter(|&at| at != MEMBER + GROUP)
                .collect();
            for address in addresses {
                let direct = Trace {
                    fault: Some(address),
                    ..Trace::new(&source)
                };
                let memory = Trace {
                    fault: Some(address),
                    ..Trace::new(&source)
                };
                let mut inputs = packet(&[(MEMBER, OWN)]);
                inputs.acquire(&memory, 0);
                assert_eq!(
                    inputs.outcome(0),
                    has_order(&direct, 0, MEMBER),
                    "fault {address:x}"
                );
                assert_eq!(
                    memory.count(address),
                    1,
                    "no retry of failed source {address:x}"
                );
            }
        }
    }
}

#[test]
fn has_order_requires_membership_and_ignores_both_dirty_and_clean_caches() {
    let mut memory = Fixture::new();
    for dirty in [0, 1] {
        memory.bytes[MEMBER + 0x28] = dirty;
        memory.word(MEMBER + 0x18, ORDER as u64);
        memory.word(MEMBER + 0x20, ORDER as u64);
        assert_eq!(has_order(&memory, 0, MEMBER), Ok(false));
    }
    memory.assigned(OWN, group::PRIMARY_ORDER_DATA, 0);
    for dirty in [0, 1] {
        memory.bytes[MEMBER + 0x28] = dirty;
        memory.word(MEMBER + 0x18, 0);
        memory.word(MEMBER + 0x20, 0);
        assert_eq!(has_order(&memory, 0, MEMBER), Ok(true));
    }
    memory.word(MEMBERS, (MEMBER - HOST_OFFSET) as u64);
    assert_eq!(has_order(&memory, 0, MEMBER), Ok(false));
    memory.word(MEMBER + GROUP, 0);
    assert_eq!(has_order(&memory, 0, MEMBER), Ok(false));
}

#[test]
fn has_order_searches_primary_fallback_and_immediate_parent_across_batches() {
    for owner in [OWN, PARENT] {
        for offset in [group::PRIMARY_ORDER_DATA, group::SECONDARY_ORDER_DATA] {
            let mut memory = Fixture::new();
            memory.word(OWN + group::PARENT, PARENT as u64);
            memory.assigned(owner, offset, 64);
            assert_eq!(has_order(&memory, 0, MEMBER), Ok(true));
            memory.word(MEMBERS + 64 * 8, 0);
            assert_eq!(has_order(&memory, 0, MEMBER), Ok(false));
        }
    }
    let mut memory = Fixture::new();
    memory.assigned(OWN, group::TERTIARY_ORDER_DATA, 0);
    assert_eq!(has_order(&memory, 0, MEMBER), Ok(false));
}

#[test]
fn has_order_rejects_bad_identities_headers_and_overflow_without_absence() {
    for (address, value) in [
        (OWN, 1),
        (OWN + group::HANDLE, 0xffff_ffff_0000_0034),
        (ORDER, 1),
        (ORDER + order::OWNER, PARENT as u64),
        (ROOTS, 0),
        (ORDER + order::ASSIGNED_MEMBER_DATA, u64::MAX),
    ] {
        let mut memory = Fixture::new();
        memory.assigned(OWN, group::PRIMARY_ORDER_DATA, 0);
        memory.word(address, value);
        assert!(has_order(&memory, 0, MEMBER).is_err(), "{address:x}");
    }
    let mut memory = Fixture::new();
    memory.assigned(OWN, group::PRIMARY_ORDER_DATA, 0);
    memory.bytes[ORDER + order::ASSIGNED_MEMBER_DATA + 8..ORDER + order::ASSIGNED_MEMBER_DATA + 12]
        .fill(0);
    assert!(has_order(&memory, 0, MEMBER).is_err());
    memory.word(OWN + group::PARENT, PARENT as u64);
    memory.word(PARENT, 1);
    memory.array(OWN + group::PRIMARY_ORDER_DATA, 0, 0);
    assert!(has_order(&memory, 0, MEMBER).is_err());
    assert!(has_order(&memory, 0, usize::MAX).is_err());
    assert!(has_order(&memory, usize::MAX, MEMBER).is_err());
}
