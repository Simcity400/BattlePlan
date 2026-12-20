use super::*;
use engine_native_memory::memory::SliceMemory;
use std::cell::RefCell;
const TASK: usize = 0x100;
const STATS: usize = 0x900;
fn put(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn visit() -> cfleet::TaskForceVisit {
    cfleet::TaskForceVisit {
        country: engine_native_memory::country_identity::Country {
            id: 1,
            canonical_slot: 1,
            pointer: 1,
        },
        task: TASK,
        id: 61 | (5_u64 << 32),
        fleet: 1,
        fleet_handle: 61 | (4_u64 << 32),
        leader: 0,
        kind: 1,
    }
}
fn bytes(target: u64) -> Vec<u8> {
    let mut b = vec![0; 0x1200];
    let m = TASK + ctask_force::NAVAL_MISSION;
    put(&mut b, m, cnaval_mission::VTABLE_RVA.0 as u64);
    put(&mut b, m + 8, TASK as u64);
    put(&mut b, m + TARGET, target);
    put(&mut b, m + PROGRESS, (-123_i64) as u64);
    put(&mut b, m + CHANCE, 456);
    put(&mut b, TASK + cunit::STAT_BLOCK, STATS as u64);
    put(&mut b, STATS + SURFACE_DETECTION, 777);
    put(&mut b, STATS + CARRIER_DETECTION, (-88_i64) as u64);
    b
}
struct Trace<'a> {
    memory: SliceMemory<'a>,
    reads: RefCell<Vec<usize>>,
    deny: Option<usize>,
}
impl Memory for Trace<'_> {
    fn copy(&self, at: usize, out: &mut [u8]) -> bool {
        self.reads.borrow_mut().push(at);
        self.deny.is_none_or(|deny| !(at..at + out.len()).contains(&deny)) && self.memory.copy(at, out)
    }
}
#[test]
fn null_target_does_not_reach_progress_chance_or_resolver() {
    let b = bytes(0);
    let memory = Trace {
        memory: SliceMemory { base: 0, bytes: &b },
        reads: Default::default(),
        deny: None,
    };
    let row = read_with(&memory, 0, visit(), None, None, false, |_| {
        panic!("null target must not resolve")
    });
    assert_eq!(
        row,
        Operands {
            target: Some(0),
            target_live: Some(0),
            surface_detection: Some(777),
            carrier_detection: Some(-88),
            submarine_detection: Some(0),
            carrier_submarine_detection: Some(0),
            ..Default::default()
        }
    );
    let mission = TASK + ctask_force::NAVAL_MISSION;
    let tail: Vec<_> = memory
        .reads
        .borrow()
        .iter()
        .copied()
        .filter(|at| (mission + CHANCE..mission + TARGET + 8).contains(at))
        .collect();
    assert_eq!(tail, [mission + CHANCE], "chance, progress and target are one read");
}
#[test]
fn independent_leaf_refusal_keeps_target_chance_and_carrier_stat() {
    let b = bytes(99);
    let memory = Trace {
        memory: SliceMemory { base: 0, bytes: &b },
        reads: Default::default(),
        deny: Some(TASK + ctask_force::NAVAL_MISSION + PROGRESS),
    };
    let row = read_with(&memory, 0, visit(), None, None, false, |raw| {
        assert_eq!(raw, 99);
        Ok(Some(0x800))
    });
    assert_eq!(row.target, Some(99));
    assert_eq!(row.target_live, Some(1));
    assert_eq!(row.progress, None);
    assert_eq!(row.chance, Some(456));
    assert_eq!(row.carrier_detection, Some(-88));
}
#[test]
fn shifted_patrol_stats_survive_a_failed_batch_and_target_lookup() {
    let mut b = bytes(99);
    let first = STATS + 0x130;
    let class = 0x1700;
    put(&mut b, TASK + ctask_force::NAVAL_MISSION, class);
    put(&mut b, first, 15);
    put(&mut b, first + 40, 42);
    let memory = Trace {
        memory: SliceMemory { base: 0, bytes: &b },
        reads: Default::default(),
        deny: Some(first + 8),
    };
    let row = read_member_with(
        &memory,
        MemberLayout {
            mission_vtable: Some(class as usize),
            surface_detection: 0x130,
        },
        TASK,
        None,
        Some(Ok(STATS)),
        true,
        |_| Err("unreadable target"),
    );
    assert_eq!(row.target, Some(99));
    assert_eq!(row.target_live, None);
    assert_eq!(row.surface_detection, Some(15));
    assert_eq!(row.submarine_detection, None);
    assert_eq!(row.carrier_detection, Some(42));
    assert_eq!(row.progress, Some(-123));
}

#[test]
fn unresolved_and_failed_target_resolution_remain_distinct() {
    let b = bytes(99);
    let memory = SliceMemory { base: 0, bytes: &b };
    assert_eq!(
        read_with(&memory, 0, visit(), None, None, false, |_| Ok(None)).target_live,
        Some(0)
    );
    assert_eq!(
        read_with(&memory, 0, visit(), None, None, false, |_| Err(
            "registry failed"
        ))
        .target_live,
        None
    );
}

#[test]
fn convoy_target_demand_reaches_progress_with_no_patrol_target() {
    let b = bytes(0);
    let memory = SliceMemory { base: 0, bytes: &b };
    let row = read_with(&memory, 0, visit(), None, None, true, |_| {
        panic!("no patrol target")
    });
    assert_eq!(row.target, Some(0));
    assert_eq!(row.progress, Some(-123));
    assert_eq!(row.chance, Some(456));
    assert_eq!(row.radar_cache, Some(0));
    assert_eq!(row.air_cache, Some(0));
    assert_eq!(row.surface_visibility, Some(0));
    assert_eq!(row.submarine_visibility, Some(0));
}
#[test]
fn null_location_has_no_local_modifier_demand_and_empty_hq_is_known() {
    let b = bytes(0);
    let memory = Trace {
        memory: SliceMemory { base: 0, bytes: &b },
        reads: Default::default(),
        deny: None,
    };
    let context = read_context(&memory, 0, visit(), engine_native_memory::walk::Buffer::Count);
    assert_eq!(context.region, Some(0));
    assert_eq!(context.headquarters, Ok(0));
    assert_eq!(context.local_detection, Some(Default::default()));
    assert!(
        !memory
            .reads
            .borrow()
            .contains(&(TASK + engine_native::ctask_force::mission_layout::LOCAL_MODIFIERS))
    );
}
