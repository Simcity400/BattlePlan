use super::*;
use engine_native_memory::memory::SliceMemory;

const GS: usize = 0x1000;
const COUNTRY: usize = 0x2000;
const COUNTRIES: usize = 0x4000;
const LINKS: usize = 0x4100;
const MANAGER: usize = 0x5000;
const OWNERS: usize = 0x6000;
const OWNER: usize = 0x7000;
const POOLS: usize = 0x8000;
const POOL_OBJECT: usize = 0x9000;
const WINGS: usize = 0xa000;
const WING_A: usize = 0xb000;
const WING_B: usize = 0xc000;
const REGION: usize = 0xd000;

fn p32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn p64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn array(bytes: &mut [u8], at: usize, data: usize, count: u32) {
    p64(bytes, at, data as u64);
    p32(bytes, at + 8, count);
    p32(bytes, at + 12, count);
}
fn fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0xe000];
    array(&mut bytes, GS + 0x310, COUNTRIES, 4);
    array(&mut bytes, GS + 0x340, LINKS, 4);
    p64(&mut bytes, COUNTRIES + 8, COUNTRY as u64);
    p64(&mut bytes, COUNTRIES + 24, COUNTRY as u64);
    p32(&mut bytes, LINKS + 4, 1);
    p32(&mut bytes, LINKS + 12, 1);
    p64(&mut bytes, COUNTRY, ccountry::VTABLE_RVA.0 as u64);
    p32(&mut bytes, COUNTRY + 8, 3);
    p64(&mut bytes, GS + 0x690, MANAGER as u64);
    p64(
        &mut bytes,
        MANAGER,
        cstrategic_air_manager::VTABLE_RVA.0 as u64,
    );
    array(&mut bytes, MANAGER + 0x30, OWNERS, 4);
    p64(&mut bytes, OWNERS + 8, OWNER as u64);
    p64(&mut bytes, OWNER, cstrategic_air::VTABLE_RVA.0 as u64);
    p32(&mut bytes, OWNER + 0x90, 3);
    array(&mut bytes, OWNER + 0x58, POOLS, 1);
    p64(&mut bytes, POOLS, POOL_OBJECT as u64);
    p64(&mut bytes, POOL_OBJECT, cair_wing_pool::VTABLE_RVA.0 as u64);
    p64(&mut bytes, POOL_OBJECT + 0x18, 0xfeed_beef_0000_0041);
    p64(&mut bytes, POOL_OBJECT + 0x40, OWNER as u64);
    array(&mut bytes, POOL_OBJECT + 0x28, WINGS, 2);
    p64(&mut bytes, WINGS, WING_A as u64);
    p64(&mut bytes, WINGS + 8, WING_B as u64);
    for (wing, id) in [(WING_A, u64::MAX), (WING_B, 69)] {
        p64(&mut bytes, wing, VTABLE_RVA.0 as u64);
        p64(&mut bytes, wing + 0x10, SECONDARY_VTABLE_RVA.0 as u64);
        p64(&mut bytes, wing + 0x18, id);
        p64(&mut bytes, wing + 0x38, POOL_OBJECT as u64);
        p32(&mut bytes, wing + 0x7c, i32::MIN as u32);
        p32(&mut bytes, wing + 0xa0, 0x8000_0800);
        p32(&mut bytes, wing + 0x9c4, i32::MIN as u32);
    }
    p64(&mut bytes, WING_A + 0x48, 0xffff_ffff_0000_0041);
    p64(&mut bytes, WING_A + 0xc0, REGION as u64);
    p64(&mut bytes, REGION, cstrategic_region::VTABLE_RVA.0 as u64);
    p64(
        &mut bytes,
        REGION + 8,
        cstrategic_region::SECONDARY_VTABLE_RVA.0 as u64,
    );
    p32(&mut bytes, REGION + 0x58, u32::MAX);
    bytes
}


fn capture(bytes: &[u8], rows: &mut Vec<Row>) -> Outcome {
    walk(&SliceMemory { base: 0, bytes }, 0, GS, rows)
}

#[test]
fn strategic_bombing_stat_uses_the_signed_mission_index_and_default_only_for_minus_one() {
    const RECORDS: usize = 0xe000;
    const COLLECTION: usize = WING_A + 0x968;
    const INDEX: usize = COLLECTION + 0x18 + 3;
    const DEFAULT: usize = WING_A + 0x520;
    let mut bytes = fixture();
    bytes.resize(RECORDS + 3 * 0x270, 0);
    array(&mut bytes, COLLECTION, RECORDS, 3);
    p64(&mut bytes, DEFAULT, 765_432);
    p64(&mut bytes, RECORDS + 2 * 0x270 + 0x32 * 8, i64::MIN as u64);
    for (index, expected) in [
        (2_i8, Ok(i64::MIN)),
        (-1, Ok(765_432)),
        (-2, Err("strategic bombing mission index outside vector")),
        (3, Err("strategic bombing mission index outside vector")),
    ] {
        bytes[INDEX] = index as u8;
        assert_eq!(
            strategic_bombing_stat(
                &SliceMemory {
                    base: 0,
                    bytes: &bytes
                },
                WING_A
            ),
            expected
        );
    }
    bytes[INDEX] = 2;
    for (fault, expected) in [
        (INDEX, "strategic bombing mission index unreadable"),
        (COLLECTION, "strategic bombing mission-stat vector invalid"),
        (
            RECORDS + 2 * 0x270 + 0x32 * 8,
            "strategic bombing selected stat unreadable",
        ),
    ] {
        let memory = Traced {
            bytes: &bytes,
            reads: Default::default(),
            fault: Some(fault),
        };
        assert_eq!(strategic_bombing_stat(&memory, WING_A), Err(expected));
        assert!(!memory.reads.borrow().iter().any(|&(at, _)| at == DEFAULT));
    }
    bytes[INDEX] = u8::MAX;
    let memory = Traced {
        bytes: &bytes,
        reads: Default::default(),
        fault: Some(COLLECTION),
    };
    assert_eq!(strategic_bombing_stat(&memory, WING_A), Ok(765_432));

    engine_sites::with_postern_1_20_2(|| {
        let mut bytes = fixture();
        bytes.resize(RECORDS + 3 * 0x278, 0);
        array(&mut bytes, WING_A + 0x970, RECORDS, 3);
        bytes[WING_A + 0x970 + 0x18 + 3] = 2;
        p64(&mut bytes, RECORDS + 2 * 0x278 + 0x32 * 8, 89_123);
        p32(&mut bytes, WING_A + MISSION + air_mission::ENABLED_MASK, 8);
        p32(&mut bytes, WING_A + 0x9cc, 42);
        let memory = SliceMemory { base: 0, bytes: &bytes };
        assert_eq!(strategic_bombing_stat(&memory, WING_A), Ok(89_123));
        assert_eq!(mission_stat_index(&memory, WING_A, 8), Ok(2));
        assert_eq!(mission_stat_record(&memory, WING_A, 2), Ok(RECORDS + 2 * 0x278));
        let mut rows = Vec::new();
        assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 2 });
        assert_eq!(rows[0].strategic_bombing_raw, Some(89_123));
        assert_eq!(rows[0].country_override, 42);
    });
}

#[test]
fn strategic_bombing_optional_fault_preserves_the_wing_and_observed_zero() {
    let mut bytes = fixture();
    p32(&mut bytes, WING_A + MISSION + air_mission::ENABLED_MASK, 8);
    bytes[WING_A + 0x968 + 0x18 + 3] = u8::MAX;
    let mut rows = vec![Row::default(); 2];
    assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 2 });
    assert_eq!(rows[0].strategic_bombing_raw, Some(0));
    assert_eq!(rows[1].strategic_bombing_raw, None);
    let memory = Traced {
        bytes: &bytes,
        reads: Default::default(),
        fault: Some(WING_A + 0x520),
    };
    assert_eq!(walk(&memory, 0, GS, &mut rows), Outcome::Rows { len: 2 });
    assert_eq!(rows[0].strategic_bombing_raw, None);
    assert_eq!(rows[0].id, u64::MAX);
}

#[test]
fn stored_wing_names_keep_sso_heap_empty_bytes_and_field_local_failures() {
    for text in [
        Vec::new(),
        b"Player %d".to_vec(),
        vec![0xff, 0, b'X'],
        vec![b'x'; 4097],
    ] {
        let mut bytes = fixture();
        bytes.resize(0xe000 + text.len() + 1, 0);
        let source = if text.len() <= 15 {
            WING_A + NAME
        } else {
            p64(&mut bytes, WING_A + NAME, 0xe000);
            0xe000
        };
        bytes[source..source + text.len()].copy_from_slice(&text);
        p64(
            &mut bytes,
            WING_A + NAME + engine_native_memory::msvc_string::LENGTH,
            text.len() as u64,
        );
        p64(
            &mut bytes,
            WING_A + NAME + engine_native_memory::msvc_string::CAPACITY,
            text.len().max(15) as u64,
        );
        p64(&mut bytes, WING_B + NAME + engine_native_memory::msvc_string::CAPACITY, 15);
        let memory = SliceMemory {
            base: 0,
            bytes: &bytes,
        };
        assert_eq!(name_demand(&memory, 0, GS), Ok(text.len()));
        let mut storage = vec![0; text.len()];
        let mut arena = NameArena {
            bytes: &mut storage,
            used: 0,
            required: 0,
            failures: 0,
        };
        let mut rows = vec![Row::default(); 2];
        assert_eq!(
            walk_with_names(&memory, 0, GS, &mut rows, &mut arena, |_, _, _| {}),
            Outcome::Rows { len: 2 }
        );
        assert_eq!(
            (arena.used, arena.required, arena.failures),
            (text.len(), text.len(), 0)
        );
        assert_eq!(rows[0].name, Some((0, text.len())));
        assert_eq!(rows[1].name, Some((text.len(), 0)));
        assert_eq!(storage, text);
        let fault = Traced {
            bytes: &bytes,
            reads: Default::default(),
            fault: Some(WING_A + NAME + engine_native_memory::msvc_string::LENGTH),
        };
        let mut arena = NameArena {
            bytes: &mut storage,
            used: 0,
            required: 0,
            failures: 0,
        };
        assert_eq!(
            walk_with_names(&fault, 0, GS, &mut rows, &mut arena, |_, _, _| {}),
            Outcome::Rows { len: 2 }
        );
        assert_eq!(rows[0].name, None);
        assert_eq!(rows[1].name, Some((0, 0)));
        assert_eq!(arena.failures, 1);
    }
}

#[test]
fn game_score_shared_walk_preserves_stored_names_in_map_and_source_rows() {
    let mut bytes = fixture();
    let text = b"Literal mod player wing";
    bytes.resize(0xe000 + text.len() + 1, 0);
    bytes[0xe000..0xe000 + text.len()].copy_from_slice(text);
    p64(&mut bytes, WING_A + NAME, 0xe000);
    p64(
        &mut bytes,
        WING_A + NAME + engine_native_memory::msvc_string::LENGTH,
        text.len() as u64,
    );
    p64(
        &mut bytes,
        WING_A + NAME + engine_native_memory::msvc_string::CAPACITY,
        text.len() as u64,
    );
    p64(&mut bytes, WING_B + NAME + engine_native_memory::msvc_string::CAPACITY, 15);
    for fault in [None, Some(0xe000)] {
        let memory = Traced {
            bytes: &bytes,
            reads: Default::default(),
            fault,
        };
        let mut names = vec![0; text.len()];
        let mut arena = NameArena {
            bytes: &mut names,
            used: 0,
            required: 0,
            failures: 0,
        };
        let mut map = vec![Row::default(); 2];
        let mut sources = vec![Source::default(); 2];
        let mut leaves = Vec::new();
        let result = walk_shared_game_score_with_owners(
            &memory,
            0,
            GS,
            &mut map,
            &mut sources,
            Some(&mut arena),
            true,
            |_, _, _, _| {},
            |_, row| leaves.push(*row),
            |_, _| {},
        );
        assert_eq!(result.shared.map, Outcome::Rows { len: 2 });
        assert_eq!(result.shared.sources, Outcome::Rows { len: 2 });
        assert_eq!(result.score, Outcome::Rows { len: 2 });
        assert_eq!(sources.iter().map(|source| source.row).collect::<Vec<_>>(), map);
        assert_eq!(map[0].name, fault.is_none().then_some((0, text.len())));
        assert_eq!(map[1].name, Some((arena.used, 0)));
        assert_eq!(
            (arena.required, arena.failures),
            (text.len(), usize::from(fault.is_some()))
        );
        assert_eq!(
            leaves.iter().map(|row| row.planes).collect::<Vec<_>>(),
            [Ok(i32::MIN); 2]
        );
        if fault.is_none() {
            assert_eq!(names, text);
        }
    }
}

#[test]
fn game_score_slot_zero_air_owner_uses_the_catalogue_object() {
    let mut bytes = fixture();
    p64(&mut bytes, COUNTRIES, COUNTRY as u64);
    p64(&mut bytes, COUNTRIES + 8, 0);
    p64(&mut bytes, COUNTRIES + 24, 0);
    p32(&mut bytes, COUNTRY + ccountry::ID, 0);
    p64(&mut bytes, OWNERS, OWNER as u64);
    p64(&mut bytes, OWNERS + 8, 0);
    p32(&mut bytes, OWNER + cstrategic_air::COUNTRY, 0);
    let mut rows = vec![Row::default(); 2];
    let disabled = Traced {
        bytes: &bytes,
        reads: Default::default(),
        fault: None,
    };
    let result = walk_game_score_with_owners(
        &disabled,
        0,
        GS,
        &mut rows,
        None,
        false,
        |_, _, _| {},
        |_, _| panic!("disabled score visitor"),
        |_, _| {},
    );
    assert_eq!(
        result.shared.map,
        Outcome::Unavailable {
            reason: "country id is zero"
        }
    );
    assert!(
        !disabled
            .reads
            .borrow()
            .iter()
            .any(|&(at, _)| at == COUNTRIES)
    );
    assert_eq!(capture(&bytes, &mut rows), result.shared.map);
    let mut owners = Vec::new();
    let result = walk_game_score_with_owners(
        &SliceMemory {
            base: 0,
            bytes: &bytes,
        },
        0,
        GS,
        &mut rows,
        None,
        true,
        |_, _, _| {},
        |_, _| {},
        |slot, pointer| owners.push((slot, pointer)),
    );
    assert_eq!(result.score, Outcome::Rows { len: 2 });
    assert_eq!(rows.iter().map(|row| row.owner).collect::<Vec<_>>(), [0, 0]);
    assert_eq!(owners[0], (0, Some(OWNER)));
    p64(&mut bytes, COUNTRIES, 0);
    let result = walk_game_score_with_owners(
        &SliceMemory {
            base: 0,
            bytes: &bytes,
        },
        0,
        GS,
        &mut rows,
        None,
        true,
        |_, _, _| {},
        |_, _| {},
        |_, _| {},
    );
    assert_eq!(
        result.score,
        Outcome::Unavailable {
            reason: "strategic air slot zero owner has no catalogue object"
        }
    );
}

#[test]
fn game_score_leaf_census_survives_unrelated_details_and_keeps_plane_fault_independent() {
    let mut bytes = fixture();
    for (pointer, stat) in [(WING_A, 73_u64), (WING_B, 74)] {
        bytes[pointer + MISSION_STATS + MISSION_STAT_INDEXES] = 255;
        p64(&mut bytes, pointer + DEFAULT_STATS + 0x33 * 8, stat);
    }
    for fault in [
        REGION,
        WING_A + MISSION + air_mission::REGION,
        WING_A + PLANE_COUNT,
        POOL_OBJECT + cair_wing_pool::AIR_BASE_REFERENCE,
    ] {
        let memory = Traced {
            bytes: &bytes,
            reads: Default::default(),
            fault: Some(fault),
        };
        let mut rows = vec![Row::default(); 2];
        let mut scores = Vec::new();
        let result = walk_game_score_with_owners(
            &memory,
            0,
            GS,
            &mut rows,
            None,
            true,
            |_, _, _| {},
            |pointer, leaf| {
                scores.push(crate::game_score_inputs::read_wing(&memory, pointer, leaf))
            },
            |_, _| {},
        );
        assert!(matches!(result.shared.map, Outcome::Unavailable { .. }));
        assert_eq!(result.score, Outcome::Rows { len: 2 });
        assert_eq!(
            scores.iter().map(|row| row.stat_raw).collect::<Vec<_>>(),
            [Ok(73), Ok(74)]
        );
        assert_eq!(scores[1].planes, Ok(i32::MIN));
        assert_eq!(
            scores[0].planes,
            if fault == WING_A + PLANE_COUNT {
                Err("game score air-wing plane count unreadable")
            } else {
                Ok(i32::MIN)
            }
        );
        let reads = memory.reads.borrow();
        for wing in [WING_A, WING_B] {
            let planes = reads
                .iter()
                .filter(|&&(at, _)| at == wing + PLANE_COUNT)
                .count();
            assert!((1..=2).contains(&planes), "{fault:x} {wing:x} {planes}");
        }
    }
    let legacy = Traced {
        bytes: &bytes,
        reads: Default::default(),
        fault: None,
    };
    let mut expected = vec![Row::default(); 2];
    let expected_outcome = walk(&legacy, 0, GS, &mut expected);
    let disabled = Traced {
        bytes: &bytes,
        reads: Default::default(),
        fault: None,
    };
    let mut rows = vec![Row::default(); 2];
    let result = walk_game_score_with_owners(
        &disabled,
        0,
        GS,
        &mut rows,
        None,
        false,
        |_, _, _| {},
        |_, _| panic!("disabled score visitor"),
        |_, _| {},
    );
    assert_eq!((result.shared.map, rows), (expected_outcome, expected));
    assert_eq!(*disabled.reads.borrow(), *legacy.reads.borrow());
}

struct Traced<'a> {
    bytes: &'a [u8],
    reads: std::cell::RefCell<Vec<(usize, usize)>>,
    fault: Option<usize>,
}

impl Memory for Traced<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, destination.len()));
        if self.fault.is_some_and(|fault| {
            address <= fault && fault < address.saturating_add(destination.len())
        }) {
            return false;
        }
        SliceMemory {
            base: 0,
            bytes: self.bytes,
        }
        .copy(address, destination)
    }
}

struct Part {
    walked: GameScoreWalk,
    rows: Vec<Row>,
    owners: Vec<(u32, Option<usize>)>,
    scores: Vec<u64>,
}

fn part(bytes: &[u8], slots: std::ops::Range<u32>) -> Part {
    let mut rows = Vec::new();
    let mut owners = Vec::new();
    let mut scores = Vec::new();
    let walked = walk_shared_game_score_buffers_with_owners(
        &SliceMemory { base: 0, bytes },
        0,
        GS,
        slots,
        Buffer::Growing(&mut rows),
        Buffer::Growing(&mut Vec::new()),
        None,
        true,
        |_, _, _, _| {},
        |_, leaf| scores.push(leaf.id),
        |slot, entry| owners.push((slot, entry)),
    );
    rows.truncate(walked.shared.map.len());
    Part {
        walked,
        rows,
        owners,
        scores,
    }
}

#[test]
fn owner_slot_parts_walk_only_their_slots_and_end_where_the_serial_walk_ends() {
    let mut bytes = fixture();
    let serial = part(&bytes, EVERY_OWNER);
    assert!(!serial.walked.ended);
    assert_eq!(serial.walked.shared.map, Outcome::Rows { len: 2 });
    let parts = [0..1, 1..2, 2..u32::MAX].map(|slots| part(&bytes, slots));
    assert_eq!(
        parts
            .each_ref()
            .map(|part| (part.walked.shared.map, part.walked.ended)),
        [
            (Outcome::Rows { len: 0 }, false),
            (Outcome::Rows { len: 2 }, false),
            (Outcome::Rows { len: 0 }, false),
        ]
    );
    assert_eq!(
        parts
            .iter()
            .flat_map(|part| part.rows.clone())
            .collect::<Vec<_>>(),
        serial.rows
    );
    assert_eq!(
        parts
            .iter()
            .flat_map(|part| part.owners.clone())
            .collect::<Vec<_>>(),
        serial.owners
    );
    assert_eq!(
        parts
            .iter()
            .flat_map(|part| part.scores.clone())
            .collect::<Vec<_>>(),
        serial.scores
    );
    p64(&mut bytes, POOL_OBJECT, 0);
    let serial = part(&bytes, EVERY_OWNER).walked;
    let faulted = part(&bytes, 1..2).walked;
    assert!(serial.ended && faulted.ended);
    assert_eq!(faulted.shared, serial.shared);
    assert!(!part(&bytes, 0..1).walked.ended);
    p64(&mut bytes, GS + cgame_state::STRATEGIC_AIR_MANAGER, 0);
    let first = part(&bytes, 0..1);
    let later = part(&bytes, 1..u32::MAX);
    assert!(first.walked.ended && later.walked.ended);
    assert_eq!(first.owners, [(0, None), (1, None), (2, None), (3, None)]);
    assert!(later.owners.is_empty());
}

#[test]
fn shared_walk_mandatory_roster_and_header_faults_affect_all_capped_consumers() {
    for fault in [
        WINGS + 8,
        POOL_OBJECT + cair_wing_pool::WINGS + 12,
        POOL_OBJECT + cair_wing_pool::OWNER,
        OWNERS + 16,
    ] {
        let bytes = fixture();
        let memory = Traced {
            bytes: &bytes,
            reads: Default::default(),
            fault: Some(fault),
        };
        let result = walk_shared(
            &memory,
            0,
            GS,
            engine_native_memory::walk::Buffer::Count,
            engine_native_memory::walk::Buffer::Count,
            |_, _, _, _| {},
        );
        assert!(matches!(result.map, Outcome::Unavailable { .. }));
        assert_eq!(result.map, result.sources);
        assert_eq!(result.map, result.naval);
    }
}

#[test]
fn shared_walk_each_pass_is_fresh_and_source_visits_do_not_depend_on_map_capacity() {
    let mut bytes = fixture();
    let mut first = vec![Source::default(); 2];
    let a = walk_shared(
        &SliceMemory {
            base: 0,
            bytes: &bytes,
        },
        0,
        GS,
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Growing(&mut first),
        |_, _, _, _| {},
    );
    assert_eq!(a.sources, Outcome::Rows { len: 2 });
    assert_eq!(
        a.map,
        Outcome::Truncated {
            len: 0,
            unread_rows: 2
        }
    );
    p32(&mut bytes, WING_B + PLANE_COUNT, 17);
    let mut second = vec![Source::default(); 2];
    let mut visited = Vec::new();
    let b = walk_shared(
        &SliceMemory {
            base: 0,
            bytes: &bytes,
        },
        0,
        GS,
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Growing(&mut second),
        |pointer, pool, row, admitted| {
            if admitted.sources {
                visited.push(Source {
                    pointer,
                    pool,
                    row: *row,
                });
            }
        },
    );
    assert_eq!(a, b);
    assert_eq!(visited, second);
    assert_eq!(first[0], second[0]);
    assert_ne!(first[1], second[1]);
    assert_eq!(second[1].row.planes, 17);
}

#[test]
fn pool_ordinals_follow_pools_then_wings() {
    const POOL_B: usize = 0x9800;
    const WINGS_B: usize = 0xa800;
    const WING_C: usize = 0xe000;
    let mut bytes = fixture();
    bytes.resize(0xf000, 0);
    array(&mut bytes, OWNER + cstrategic_air::POOLS, POOLS, 2);
    p64(&mut bytes, POOLS, POOL_B as u64);
    p64(&mut bytes, POOLS + 8, POOL_OBJECT as u64);
    p64(&mut bytes, POOL_B, cair_wing_pool::VTABLE_RVA.0 as u64);
    p64(&mut bytes, POOL_B + 0x18, 0xfeed_beef_0000_0042);
    p64(&mut bytes, POOL_B + 0x40, OWNER as u64);
    array(&mut bytes, POOL_B + 0x28, WINGS_B, 1);
    p64(&mut bytes, WINGS_B, WING_C as u64);
    p64(&mut bytes, WING_C, VTABLE_RVA.0 as u64);
    p64(&mut bytes, WING_C + 0x10, SECONDARY_VTABLE_RVA.0 as u64);
    p64(&mut bytes, WING_C + 0x18, 5);
    p64(&mut bytes, WING_C + 0x38, POOL_B as u64);
    let mut rows = vec![Row::default(); 3];
    assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 3 });
    assert_eq!(
        rows.iter().map(|row| (row.id, row.air_base, row.pool_ordinal)).collect::<Vec<_>>(),
        [
            (5, 0xfeed_beef_0000_0042, 0),
            (u64::MAX, 0xfeed_beef_0000_0041, 1),
            (69, 0xfeed_beef_0000_0041, 2),
        ]
    );
    let mut sources = vec![Source::default(); 3];
    let walked = walk_shared(
        &SliceMemory {
            base: 0,
            bytes: &bytes,
        },
        0,
        GS,
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Growing(&mut sources),
        |_, _, _, _| {},
    );
    assert_eq!(
        walked.map,
        Outcome::Truncated {
            len: 0,
            unread_rows: 3
        }
    );
    assert_eq!(sources.iter().map(|source| source.row.pool_ordinal).collect::<Vec<_>>(), [0, 1, 2]);
}

#[test]
fn raw_handles_signed_counts_alias_owner_and_nullable_region_survive() {
    let mut bytes = fixture();
    p32(&mut bytes, WING_A + ELIGIBILITY_COUNTER, i32::MIN as u32);
    p32(&mut bytes, WING_A + ELIGIBILITY_LIMIT, i32::MAX as u32);
    bytes[WING_A + MISSION + air_mission::ACTIVE] = 1;
    bytes[WING_B + ELIGIBILITY_VETO] = 1;
    let mut rows = vec![Row::default(); 2];
    assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 2 });
    assert_eq!(
        rows[0],
        Row {
            acquired_manpower: None,
            exile_country: None,
            id: u64::MAX,
            owner: 3,
            owner_pointer: COUNTRY,
            owner_slot: 1,
            pool_ordinal: 0,
            country_override: i32::MIN,
            air_base: 0xfeed_beef_0000_0041,
            base_override: 0xffff_ffff_0000_0041,
            planes: i32::MIN,
            mission_mask: 0x8000_0800,
            mission_region: Some(u32::MAX),
            region_pointer: REGION,
            base_range_raw: 0,
            ace: 0,
            mission_active: 1,
            eligibility_veto: 0,
            eligibility_counter: i32::MIN,
            eligibility_limit: i32::MAX,
            attached_orders_group: None,
            attached_group_pointer: 0,
            name: None,
            pool_subunit: None,
            raid_reference: None,
            strategic_bombing_raw: None,
            replacement_setting: None,
            map_flags: None,
            fuel_inputs: None,
        }
    );
    assert_eq!(rows[1].id, 69);
    assert_eq!(rows[1].pool_ordinal, 1);
    assert_eq!((rows[1].mission_active, rows[1].eligibility_veto), (0, 1));
    assert_eq!(rows[1].mission_region, None);
    p32(&mut bytes, REGION + 0x58, 0);
    assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 2 });
    assert_eq!(rows[0].mission_region, Some(0));
    p32(
        &mut bytes,
        WING_A + MISSION + air_mission::ENABLED_MASK,
        TACTICAL_MISSION,
    );
    assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 2 });
    assert_eq!(rows[0].attached_orders_group, Some(0));
    p64(&mut bytes, WING_A + ATTACHED_ORDERS_GROUP, 0xd000);
    assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 2 });
    assert_eq!(rows[0].attached_orders_group, None);
}

#[test]
fn bad_identity_links_and_missing_roots_never_become_empty_air() {
    for (at, value, reason) in [
        (WING_A, 0, "air wing primary vtable mismatch"),
        (WING_A + 0x18, 0, "non-null air wing has null handle"),
        (WING_A + 0x38, 1, "air wing pool differs from roster"),
        (
            POOL_OBJECT + 0x40,
            1,
            "air wing pool owner differs from roster",
        ),
        (
            REGION + 8,
            0,
            "air wing mission region secondary vtable mismatch",
        ),
        (GS + 0x690, 0, "strategic air manager absent"),
    ] {
        let mut bytes = fixture();
        p64(&mut bytes, at, value);
        assert_eq!(
            capture(&bytes, &mut Vec::new()),
            Outcome::Unavailable { reason }
        );
    }
    let mut bytes = fixture();
    p32(&mut bytes, OWNER + cstrategic_air::COUNTRY, 1);
    let mut rows = vec![Row::default(); 2];
    assert_eq!(capture(&bytes, &mut rows), Outcome::Rows { len: 2 });
    assert_eq!(
        (rows[0].owner, rows[0].owner_slot, rows[0].owner_pointer),
        (1, 1, COUNTRY)
    );
    p32(&mut bytes, LINKS + 12, 0);
    assert!(matches!(
        capture(&bytes, &mut rows),
        Outcome::Unavailable { .. }
    ));
    p32(&mut bytes, LINKS + 12, 1);
    p64(&mut bytes, OWNERS + 8, 0);
    p64(&mut bytes, OWNERS + 24, OWNER as u64);
    assert_eq!(
        capture(&bytes, &mut Vec::new()),
        Outcome::Unavailable {
            reason: "strategic air owner differs from canonical country slot"
        }
    );
    p64(&mut bytes, OWNERS + 24, 0);
    assert_eq!(
        capture(&bytes, &mut Vec::new()),
        Outcome::Rows { len: 0 }
    );
    p32(&mut bytes, MANAGER + 0x3c, 0);
    assert_eq!(
        capture(&bytes, &mut Vec::new()),
        Outcome::Unavailable {
            reason: "strategic air manager has no country slots"
        }
    );
}

#[test]
fn shared_extensions_visit_only_authenticated_emitted_rows() {
    let bytes = fixture();
    let mut visits = Vec::new();
    let outcome = walk_with(
        &SliceMemory {
            base: 0,
            bytes: &bytes,
        },
        0,
        GS,
        &mut vec![Row::default(); 1],
        |wing, pool, row| visits.push((wing, pool, row.id)),
    );
    assert_eq!(
        visits,
        [(WING_A, POOL_OBJECT, u64::MAX), (WING_B, POOL_OBJECT, 69)]
    );
    assert_eq!(outcome, Outcome::Rows { len: 2 });
    let mut corrupt = bytes;
    p64(&mut corrupt, WING_A + 0x38, 0);
    let outcome = walk_with(
        &SliceMemory {
            base: 0,
            bytes: &corrupt,
        },
        0,
        GS,
        &mut vec![Row::default(); 2],
        |_, _, _| panic!("invalid wing must not reach an extension"),
    );
    assert!(matches!(outcome, Outcome::Unavailable { .. }));
}

#[test]
fn cumulative_extension_preserves_native_width_and_reports_faults() {
    let mut bytes = fixture();
    p32(&mut bytes, WING_A + AIR_ACCIDENTS, i32::MIN as u32);
    p64(&mut bytes, WING_A + EXPERIENCE, i64::MAX as u64);
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let row = Row {
        id: u64::MAX,
        ..Row::default()
    };
    assert_eq!(
        read_cumulative(&memory, WING_A, &row),
        Ok(CumulativeRow {
            id: u64::MAX,
            accidents: i32::MIN,
            experience: i64::MAX,
        })
    );
    let broken = SliceMemory {
        base: 0,
        bytes: &bytes[..WING_A + EXPERIENCE + 7],
    };
    assert!(read_cumulative(&broken, WING_A, &row).is_err());
    assert!(read_cumulative(&memory, usize::MAX - AIR_ACCIDENTS, &row).is_err());
}

#[test]
fn equipment_extension_preserves_duplicate_variants_zero_and_signed_amounts() {
    let mut bytes = fixture();
    const ENTRIES: usize = 0xd000;
    const VARIANT: usize = 0xd100;
    let variant = (u64::from(u32::MAX) << 32) | 70;
    p64(
        &mut bytes,
        WING_A + EQUIPMENT_POOL,
        engine_native::cequipment_variant::pool::VTABLE_RVA.0 as u64,
    );
    array(&mut bytes, WING_A + EQUIPMENT_BANK, ENTRIES, 3);
    p64(
        &mut bytes,
        VARIANT,
        engine_native::equipment_variant_identity::VTABLE_RVA.0 as u64,
    );
    p64(&mut bytes, VARIANT + 8, variant);
    for (index, amount) in [0_i64, i64::MIN, i64::MAX].into_iter().enumerate() {
        p64(&mut bytes, ENTRIES + index * 16, VARIANT as u64);
        p64(&mut bytes, ENTRIES + index * 16 + 8, amount as u64);
    }
    let wing = Row {
        id: u64::MAX,
        ..Row::default()
    };
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut output = [EquipmentRow::default(); 3];
    assert_eq!(
        read_equipment(&memory, 0, WING_A, &wing, &mut output),
        Outcome::Rows { len: 3 }
    );
    for (ordinal, amount) in [0_i64, i64::MIN, i64::MAX].into_iter().enumerate() {
        assert_eq!(
            output[ordinal],
            EquipmentRow {
                wing: wing.id,
                ordinal: ordinal as u32,
                variant,
                amount_raw: amount,
                variant_pointer: VARIANT,
            }
        );
    }
    assert_eq!(
        read_equipment(&memory, 0, WING_A, &wing, &mut output[..1]),
        Outcome::Truncated {
            len: 1,
            unread_rows: 2,
        }
    );
    p64(&mut bytes, WING_A + EQUIPMENT_POOL, 0);
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    assert!(matches!(
        read_equipment(&memory, 0, WING_A, &wing, &mut output),
        Outcome::Unavailable { .. }
    ));
}

struct Scale {
    bytes: Vec<u8>,
    owners: Vec<usize>,
    pools: Vec<usize>,
    wing_pointers: Vec<usize>,
    slots: Vec<usize>,
    catalogue: Vec<usize>,
    links: Vec<usize>,
    countries: Vec<usize>,
}

impl Scale {
    const WING_SIZE: usize = 0xa00;
    const HEAP_NAME: usize = 20;

    fn new(countries: usize, wings: impl Fn(usize) -> usize) -> Self {
        Self::build(countries, wings, false)
    }

    fn build(countries: usize, wings: impl Fn(usize) -> usize, zero: bool) -> Self {
        let first = usize::from(!zero);
        let total: usize = (first..=countries).map(&wings).sum();
        let countries_at = 0x10000;
        let links_at = countries_at + (countries + 1) * 8;
        let objects_at = (links_at + (countries + 1) * 4 + 15) & !15;
        let owners_at = objects_at + (countries + 1) * 16;
        let owner_objects = owners_at + (countries + 1) * 8;
        let pool_objects = owner_objects + (countries + 1) * 0xa0;
        let pointers_at = pool_objects + (countries + 1) * 0x50;
        let wings_at = (pointers_at + total * 8 + 15) & !15;
        let texts_at = wings_at + total * Self::WING_SIZE;
        let region = texts_at + total * 32;
        let mut scale = Self {
            bytes: vec![0; region + 0x100],
            owners: Vec::with_capacity(countries),
            pools: Vec::with_capacity(countries),
            wing_pointers: Vec::with_capacity(total),
            slots: Vec::with_capacity(total),
            catalogue: Vec::new(),
            links: Vec::new(),
            countries: Vec::new(),
        };
        let bytes = &mut scale.bytes;
        p64(bytes, region, cstrategic_region::VTABLE_RVA.0 as u64);
        p64(
            bytes,
            region + cstrategic_region::SECONDARY,
            cstrategic_region::SECONDARY_VTABLE_RVA.0 as u64,
        );
        p32(bytes, region + cstrategic_region::ID, 77);
        array(
            bytes,
            GS + cgame_state::COUNTRIES,
            countries_at,
            countries as u32 + 1,
        );
        array(
            bytes,
            GS + cgame_state::COUNTRY_LINKS,
            links_at,
            countries as u32 + 1,
        );
        p64(
            bytes,
            GS + cgame_state::STRATEGIC_AIR_MANAGER,
            MANAGER as u64,
        );
        p64(bytes, MANAGER, cstrategic_air_manager::VTABLE_RVA.0 as u64);
        array(
            bytes,
            MANAGER + cstrategic_air_manager::COUNTRY_AIR,
            owners_at,
            countries as u32 + 1,
        );
        let mut wing_at = wings_at;
        let mut pointer_at = pointers_at;
        for country in first..=countries {
            let object = objects_at + country * 16;
            p64(bytes, countries_at + country * 8, object as u64);
            p32(bytes, links_at + country * 4, country as u32);
            p64(bytes, object, ccountry::VTABLE_RVA.0 as u64);
            p32(bytes, object + ccountry::ID, country as u32);
            scale.catalogue.push(countries_at + country * 8);
            scale.links.push(links_at + country * 4);
            scale.countries.push(object);
            let owner = owner_objects + country * 0xa0;
            let pool = pool_objects + country * 0x50;
            p64(bytes, owners_at + country * 8, owner as u64);
            p64(bytes, owner, cstrategic_air::VTABLE_RVA.0 as u64);
            p32(bytes, owner + cstrategic_air::COUNTRY, country as u32);
            array(bytes, owner + cstrategic_air::POOLS, pool + 0x48, 1);
            p64(bytes, pool + 0x48, pool as u64);
            p64(bytes, pool, cair_wing_pool::VTABLE_RVA.0 as u64);
            p64(bytes, pool + cair_wing_pool::OWNER, owner as u64);
            p64(
                bytes,
                pool + cair_wing_pool::AIR_BASE_REFERENCE,
                country as u64,
            );
            let count = wings(country);
            array(
                bytes,
                pool + cair_wing_pool::WINGS,
                pointer_at,
                count as u32,
            );
            scale.owners.push(owner);
            scale.pools.push(pool);
            for _ in 0..count {
                let ordinal = scale.wing_pointers.len();
                p64(bytes, pointer_at, wing_at as u64);
                scale.slots.push(pointer_at);
                pointer_at += 8;
                p64(bytes, wing_at, VTABLE_RVA.0 as u64);
                p64(bytes, wing_at + SECONDARY, SECONDARY_VTABLE_RVA.0 as u64);
                p64(bytes, wing_at + SECONDARY + 8, ordinal as u64 + 1);
                p64(bytes, wing_at + POOL, pool as u64);
                p32(bytes, wing_at + PLANE_COUNT, ordinal as u32);
                p32(bytes, wing_at + COUNTRY_OVERRIDE, country as u32);
                if ordinal % 5 == 1 {
                    p64(
                        bytes,
                        wing_at + MISSION + air_mission::REGION,
                        region as u64,
                    );
                }
                let name = wing_at + NAME;
                if ordinal % 7 == 3 {
                    let text = texts_at + ordinal * 32;
                    bytes[text..text + Self::HEAP_NAME].fill(b'a' + (ordinal % 26) as u8);
                    p64(bytes, name, text as u64);
                    p64(
                        bytes,
                        name + engine_native_memory::msvc_string::LENGTH,
                        Self::HEAP_NAME as u64,
                    );
                    p64(bytes, name + engine_native_memory::msvc_string::CAPACITY, 31);
                } else {
                    let text = format!("w{ordinal}");
                    bytes[name..name + text.len()].copy_from_slice(text.as_bytes());
                    p64(bytes, name + engine_native_memory::msvc_string::LENGTH, text.len() as u64);
                    p64(bytes, name + engine_native_memory::msvc_string::CAPACITY, 15);
                }
                scale.wing_pointers.push(wing_at);
                wing_at += Self::WING_SIZE;
            }
        }
        scale
    }


    fn memory(&self) -> SliceMemory<'_> {
        SliceMemory {
            base: 0,
            bytes: &self.bytes,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Census {
    shared: SharedWalk,
    score: Outcome,
    ended: bool,
    rows: Vec<Row>,
    sources: Vec<Source>,
    names: Vec<Result<(usize, usize), NameFailure>>,
    name_bytes: Vec<u8>,
    name_required: usize,
    visits: Vec<(usize, [bool; 3])>,
    scores: Vec<(usize, u64, Result<i32, &'static str>)>,
    owners: Vec<(u32, Option<usize>)>,
}

type Capacities = Option<[usize; 2]>;

fn census(memory: &impl Memory, serial: bool, capacities: Capacities) -> (Census, u32) {
    let [map, source] = capacities.unwrap_or([0; 2]);
    let mut rows = vec![Row::default(); map];
    let mut sources = vec![Source::default(); source];
    let (mut name_bytes, mut used, mut name_required) = (Vec::new(), 0, 0);
    let mut names = Vec::new();
    let mut visits = Vec::new();
    let mut scores = Vec::new();
    let mut owners = Vec::new();
    let recorded = engine_native_memory::batch_fallback::count(engine_native_memory::batch_fallback::Batch::AirWingCensus);
    SERIAL.set(serial);
    let walked = walk_shared_game_score_buffers_with_owners(
        memory,
        0,
        GS,
        EVERY_OWNER,
        Buffer::Growing(&mut rows),
        Buffer::Growing(&mut sources),
        None,
        true,
        |pointer, _, _, admitted| {
            if admitted.map {
                names.push(capture_name_growing(
                    memory,
                    pointer,
                    admitted.name_header,
                    &mut name_bytes,
                    &mut used,
                    &mut name_required,
                ));
            }
            visits.push((pointer, [admitted.map, admitted.sources, admitted.naval]))
        },
        |pointer, leaf| scores.push((pointer, leaf.id, leaf.planes)),
        |slot, entry| owners.push((slot, entry)),
    );
    SERIAL.set(false);
    assert_eq!(
        engine_native_memory::batch_fallback::count(engine_native_memory::batch_fallback::Batch::AirWingCensus) - recorded,
        u64::from(walked.row_fallbacks),
        "every fallback is counted for status"
    );
    rows.truncate(walked.shared.map.len());
    sources.truncate(walked.shared.sources.len());
    name_bytes.truncate(used);
    (
        Census {
            shared: walked.shared,
            score: walked.score,
            ended: walked.ended,
            rows,
            sources,
            names,
            name_bytes,
            name_required,
            visits,
            scores,
            owners,
        },
        walked.row_fallbacks,
    )
}




const CAPACITIES: [Capacities; 4] = [None, Some([1, 2]), Some([70, 0]), Some([0, 0])];

#[test]
fn a_repeated_wing_across_a_replay_boundary_keeps_its_occurrences() {
    let mut scale = Scale::new(2, |country| if country == 1 { 66 } else { 1 });
    let repeated = scale.wing_pointers[63];
    let slot = scale.slots[64];
    p64(&mut scale.bytes, slot, repeated as u64);
    let (reference, _) = census(&scale.memory(), true, None);
    assert_eq!(reference.visits[63].0, repeated);
    assert_eq!(reference.visits[64].0, repeated);
    assert_eq!(
        (
            reference.rows[63].pool_ordinal,
            reference.rows[64].pool_ordinal
        ),
        (63, 64)
    );
    assert_eq!(reference.rows[63].id, reference.rows[64].id);
    for capacities in CAPACITIES {
        assert_eq!(
            census(&scale.memory(), false, capacities),
            (census(&scale.memory(), true, capacities).0, 0),
            "{capacities:?}"
        );
    }
}
