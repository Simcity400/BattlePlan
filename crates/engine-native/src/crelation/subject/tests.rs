use super::*;
use crate::cgame_state;
use engine_native_memory::memory::SliceMemory;

const GS: usize = 0x1000;
const COUNTRIES: [usize; 2] = [0x4000, 0x6000];
const DIPLOMACY: [usize; 2] = [0x8000, 0x9000];
const RELATION: usize = 0x18000;
const RETIRED_RELATION: usize = 0x19000;
const DEFINITION: usize = 0x1b000;

fn p32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn p64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn array(bytes: &mut [u8], at: usize, data: usize, values: &[u64]) {
    p64(bytes, at, data as u64);
    p32(bytes, at + 8, values.len() as u32);
    p32(bytes, at + 12, values.len() as u32);
    for (index, value) in values.iter().enumerate() {
        p64(bytes, data + index * 8, *value);
    }
}
fn status(owner: usize, target: usize) -> usize {
    0xb000 + owner * 0x5000 + target * 0xa00
}
fn owned(owner: usize) -> usize {
    0xa100 + owner * 0x100
}

fn fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0x20000];
    array(
        &mut bytes,
        GS + cgame_state::COUNTRIES,
        0x3000,
        &[
            u64::MAX,
            COUNTRIES[0] as u64,
            COUNTRIES[1] as u64,
            COUNTRIES[0] as u64,
        ],
    );
    p64(&mut bytes, GS + cgame_state::COUNTRY_LINKS, 0x3100);
    p32(&mut bytes, GS + cgame_state::COUNTRY_LINKS + 8, 4);
    p32(&mut bytes, GS + cgame_state::COUNTRY_LINKS + 12, 4);
    for (index, value) in [0, 1, 2, 1].into_iter().enumerate() {
        p32(&mut bytes, 0x3100 + index * 4, value);
    }
    for (owner, diplomacy) in DIPLOMACY.into_iter().enumerate() {
        p64(&mut bytes, COUNTRIES[owner], ccountry::VTABLE_RVA.0 as u64);
        p32(&mut bytes, COUNTRIES[owner] + ccountry::ID, [3, 2][owner]);
        p64(
            &mut bytes,
            COUNTRIES[owner] + ccountry::DIPLOMACY_STATUS,
            DIPLOMACY[owner] as u64,
        );
        p64(
            &mut bytes,
            DIPLOMACY[owner],
            engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA.0 as u64,
        );
        p64(
            &mut bytes,
            DIPLOMACY[owner] + engine_native_parts::cdiplomacy_status_layout::COUNTRY,
            COUNTRIES[owner] as u64,
        );
        let entries: Vec<_> = (0..4).map(|target| status(owner, target) as u64).collect();
        array(
            &mut bytes,
            diplomacy + engine_native_parts::cdiplomacy_status_layout::RELATIONS,
            0xa000 + owner * 0x40,
            &entries,
        );
        array(
            &mut bytes,
            DIPLOMACY[owner] + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
            owned(owner),
            &[RELATION as u64, RETIRED_RELATION as u64, 0x1a000],
        );
        for target in 0..4 {
            let entry = status(owner, target);
            p64(&mut bytes, entry, crelation_status::VTABLE_RVA.0 as u64);
            p64(
                &mut bytes,
                entry + crelation_status::DIPLOMACY_STATUS,
                DIPLOMACY[owner] as u64,
            );
            p32(
                &mut bytes,
                entry + crelation_status::TARGET_COUNTRY,
                [0, 3, 2, 0][target],
            );
        }
        let entry = status(owner, [2, 1][owner]);
        p64(
            &mut bytes,
            entry + crelation_status::SUBJECT_RELATION,
            RELATION as u64,
        );
        array(
            &mut bytes,
            entry + crelation_status::SUBRELATIONS,
            entry + 0x400,
            &[RELATION as u64],
        );
        if owner == 0 {
            array(
                &mut bytes,
                entry + crelation_status::SERIALIZABLE_RELATIONS,
                entry + 0x420,
                &[RELATION as u64],
            );
        }
    }
    p64(&mut bytes, RELATION, VTABLE_RVA.0 as u64);
    p32(&mut bytes, RELATION + TYPE_ID, engine_sites::FixedToken::SubjectRelation.id());
    p32(&mut bytes, RELATION + OVERLORD, 3);
    p32(&mut bytes, RELATION + SUBJECT, 2);
    p32(&mut bytes, RELATION + START_HOUR, i32::MIN as u32);
    p32(&mut bytes, RELATION + crelation::END_HOUR, i32::MAX as u32);
    bytes[RELATION + crelation::CANCEL] = 255;
    p64(&mut bytes, RELATION + AUTONOMY_RATIO, i64::MIN as u64);
    p64(&mut bytes, RELATION + AUTONOMY_STATE, DEFINITION as u64);
    let name = DEFINITION + autonomy_state_definition::NAME;
    bytes[name..name + 4].copy_from_slice(&[b'a', 255, 0, b'z']);
    p64(&mut bytes, name + msvc_string::LENGTH, 4);
    p64(&mut bytes, name + msvc_string::CAPACITY, 15);
    p64(&mut bytes, RETIRED_RELATION, VTABLE_RVA.0 as u64);
    p32(&mut bytes, RETIRED_RELATION + TYPE_ID, engine_sites::FixedToken::SubjectRelation.id());
    bytes[RETIRED_RELATION + crelation::RETIRED] = 7;
    p32(&mut bytes, 0x1a000 + TYPE_ID, 0x1234);
    bytes
}

fn capture(bytes: &[u8], matrix: bool, output: &mut Vec<Row>, names: &mut Vec<u8>) -> NameWalk {
    let memory = SliceMemory { base: 0, bytes };
    if matrix {
        walk_matrix(&memory, 0, GS, output, names)
    } else {
        walk(&memory, 0, GS, output, names)
    }
}

#[test]
fn censuses_preserve_native_direction_full_width_and_literal_bytes() {
    let bytes = fixture();
    for matrix in [false, true] {
        let mut rows = vec![Row::default(); 2];
        let mut names = vec![0; 20];
        assert_eq!(
            capture(&bytes, matrix, &mut rows, &mut names),
            NameWalk {
                outcome: Outcome::Rows { len: 1 },
                bytes_len: 4,
                required_bytes: 4
            }
        );
        assert_eq!(
            rows[0],
            Row {
                overlord: 3,
                subject: 2,
                start_hour: i32::MIN,
                end_hour: i32::MAX,
                cancel: 255,
                autonomy_ratio: i64::MIN,
                state: Name { start: 0, len: 4 }
            }
        );
        assert_eq!(&names[..4], &[b'a', 255, 0, b'z']);
    }
}

#[test]
fn a_retired_subject_counts_while_it_is_installed() {
    let mut bytes = fixture();
    p32(&mut bytes, RETIRED_RELATION + OVERLORD, 3);
    p32(&mut bytes, RETIRED_RELATION + SUBJECT, 2);
    bytes[RELATION + crelation::RETIRED] = 1;
    for matrix in [false, true] {
        let mut rows = vec![Row::default(); 2];
        let mut names = vec![0; 20];
        assert_eq!(
            capture(&bytes, matrix, &mut rows, &mut names).outcome,
            Outcome::Rows { len: 1 }
        );
        assert_eq!((rows[0].overlord, rows[0].subject), (3, 2));
    }
}

#[test]
fn an_unreadable_installation_slot_is_not_an_uninstalled_subject() {
    struct Hole<'a> {
        bytes: &'a [u8],
        hole: std::ops::Range<usize>,
    }
    impl Memory for Hole<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            !(address < self.hole.end && self.hole.start < address.saturating_add(output.len()))
                && SliceMemory {
                    base: 0,
                    bytes: self.bytes,
                }
                .copy(address, output)
        }
    }
    let mut bytes = fixture();
    bytes[RELATION + crelation::RETIRED] = 1;
    let mut rows = vec![Row::default(); 2];
    let mut names = vec![0; 20];
    assert_eq!(
        capture(&bytes, false, &mut rows, &mut names).outcome,
        Outcome::Rows { len: 1 }
    );
    let slot = status(0, 2) + crelation_status::SUBJECT_RELATION;
    let memory = Hole {
        bytes: &bytes,
        hole: slot..slot + 8,
    };
    assert_eq!(
        walk(&memory, 0, GS, &mut rows, &mut names).outcome,
        Outcome::Unavailable {
            reason: "subject field unreadable or address overflow"
        }
    );
}

#[test]
fn heap_names_have_no_fixed_length_limit_or_lossy_conversion() {
    let mut bytes = fixture();
    let name = DEFINITION + autonomy_state_definition::NAME;
    p64(&mut bytes, name, 0x1c000);
    p64(&mut bytes, name + msvc_string::LENGTH, 128);
    p64(&mut bytes, name + msvc_string::CAPACITY, 128);
    bytes[0x1c000..0x1c080].fill(255);
    let mut names = vec![0; 128];
    assert_eq!(
        capture(&bytes, false, &mut vec![Row::default(); 1], &mut names),
        NameWalk {
            outcome: Outcome::Rows { len: 1 },
            bytes_len: 128,
            required_bytes: 128
        }
    );
    assert_eq!(names, [255; 128]);
    bytes[0x1c080] = 1;
    assert!(matches!(
        capture(&bytes, false, &mut vec![Row::default(); 1], &mut names).outcome,
        Outcome::Unavailable { .. }
    ));
}

struct Space {
    bytes: Vec<u8>,
}

impl Space {
    fn alloc(&mut self, size: usize) -> usize {
        let at = (self.bytes.len() + 15) & !15;
        self.bytes.resize(at + size, 0);
        at
    }

    fn vector(&mut self, header: usize, values: &[u64]) {
        let data = if values.is_empty() {
            0
        } else {
            self.alloc(values.len() * 8)
        };
        array(&mut self.bytes, header, data, values);
    }
}

fn overlord_census(countries: usize) -> (Vec<u8>, Vec<Row>) {
    overlord_census_of(countries, |_| true)
}

fn overlord_census_of(countries: usize, is_subject: impl Fn(usize) -> bool) -> (Vec<u8>, Vec<Row>) {
    let mut space = Space {
        bytes: vec![0; 0x2000],
    };
    let census = space.alloc((countries + 1) * 8);
    let links = space.alloc((countries + 1) * 4);
    let objects = space.alloc(24 * (countries + 2 + ccountry::DIPLOMACY_STATUS / 24));
    let country = |slot: usize| objects + 24 * slot;
    let mut pointers = vec![u64::MAX];
    pointers.extend((1..=countries).map(|slot| country(slot) as u64));
    array(
        &mut space.bytes,
        GS + cgame_state::COUNTRIES,
        census,
        &pointers,
    );
    p64(
        &mut space.bytes,
        GS + cgame_state::COUNTRY_LINKS,
        links as u64,
    );
    for offset in [8, 12] {
        p32(
            &mut space.bytes,
            GS + cgame_state::COUNTRY_LINKS + offset,
            countries as u32 + 1,
        );
    }
    for slot in 0..=countries {
        p32(&mut space.bytes, links + slot * 4, slot as u32);
    }
    let mut diplomacy = vec![0; countries + 1];
    for (slot, root) in diplomacy.iter_mut().enumerate().skip(1) {
        let at = country(slot);
        p64(&mut space.bytes, at, ccountry::VTABLE_RVA.0 as u64);
        p32(&mut space.bytes, at + ccountry::ID, slot as u32);
        *root = space.alloc(engine_native_parts::cdiplomacy_status_layout::COUNTRY + 8);
        p64(
            &mut space.bytes,
            at + ccountry::DIPLOMACY_STATUS,
            *root as u64,
        );
        p64(
            &mut space.bytes,
            *root,
            engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA.0 as u64,
        );
        p64(
            &mut space.bytes,
            *root + engine_native_parts::cdiplomacy_status_layout::COUNTRY,
            at as u64,
        );
    }
    let definition = space.alloc(0x40);
    let name = definition + autonomy_state_definition::NAME;
    space.bytes[name..name + 6].copy_from_slice(b"puppet");
    p64(&mut space.bytes, name + msvc_string::LENGTH, 6);
    p64(&mut space.bytes, name + msvc_string::CAPACITY, 15);
    let status = |space: &mut Space, owner: usize, target: usize, relation: usize, first| {
        let at = space.alloc(0x2a0);
        p64(&mut space.bytes, at, crelation_status::VTABLE_RVA.0 as u64);
        p64(
            &mut space.bytes,
            at + crelation_status::DIPLOMACY_STATUS,
            diplomacy[owner] as u64,
        );
        p32(
            &mut space.bytes,
            at + crelation_status::TARGET_COUNTRY,
            target as u32,
        );
        p64(
            &mut space.bytes,
            at + crelation_status::SUBJECT_RELATION,
            relation as u64,
        );
        space.vector(at + crelation_status::SUBRELATIONS, &[relation as u64]);
        if first {
            space.vector(
                at + crelation_status::SERIALIZABLE_RELATIONS,
                &[relation as u64],
            );
        }
        at
    };
    let mut hub_matrix = vec![0_u64; countries + 1];
    let mut hub_owned = Vec::new();
    let mut rows = Vec::new();
    for subject in (2..=countries).filter(|&slot| is_subject(slot)) {
        let relation = space.alloc(0x68);
        p64(&mut space.bytes, relation, VTABLE_RVA.0 as u64);
        p32(&mut space.bytes, relation + TYPE_ID, engine_sites::FixedToken::SubjectRelation.id());
        p32(&mut space.bytes, relation + OVERLORD, 1);
        p32(&mut space.bytes, relation + SUBJECT, subject as u32);
        p32(&mut space.bytes, relation + START_HOUR, subject as u32);
        p32(&mut space.bytes, relation + crelation::END_HOUR, u32::MAX);
        p64(&mut space.bytes, relation + AUTONOMY_RATIO, subject as u64);
        p64(
            &mut space.bytes,
            relation + AUTONOMY_STATE,
            definition as u64,
        );
        hub_matrix[subject] = status(&mut space, 1, subject, relation, true) as u64;
        let back = status(&mut space, subject, 1, relation, false);
        let matrix = space.alloc(16);
        p64(&mut space.bytes, matrix + 8, back as u64);
        p64(
            &mut space.bytes,
            diplomacy[subject] + engine_native_parts::cdiplomacy_status_layout::RELATIONS,
            matrix as u64,
        );
        for offset in [8, 12] {
            p32(
                &mut space.bytes,
                diplomacy[subject] + engine_native_parts::cdiplomacy_status_layout::RELATIONS + offset,
                2,
            );
        }
        space.vector(
            diplomacy[subject] + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
            &[relation as u64],
        );
        hub_owned.push(relation as u64);
        rows.push(Row {
            overlord: 1,
            subject: subject as u32,
            start_hour: subject as i32,
            end_hour: -1,
            autonomy_ratio: subject as i64,
            state: Name {
                start: rows.len() * 6,
                len: 6,
            },
            ..Row::default()
        });
    }
    space.vector(diplomacy[1] + engine_native_parts::cdiplomacy_status_layout::RELATIONS, &hub_matrix);
    space.vector(
        diplomacy[1] + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
        &hub_owned,
    );
    (space.bytes, rows)
}

#[test]
fn owned_subject_walk_matches_the_plain_walk_and_scans_each_owner_once() {
    let (bytes, expected) = overlord_census(600);
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut plain = vec![Row::default(); 600];
    let mut plain_names = vec![0; 600 * 6];
    let plain_walk = walk(&memory, 0, GS, &mut plain, &mut plain_names);
    assert_eq!(plain_walk.outcome, Outcome::Rows { len: 599 });
    assert_eq!(plain[..599], expected[..]);
    for grown in [false, true] {
        let mut scratch = OwnedSnapshotScratch::default();
        if grown {
            let mut rows = vec![Row::default(); 600];
            let mut names = vec![0; 600 * 6];
            walk_owned(&memory, 0, GS, &mut rows, &mut names, &mut scratch);
            scratch.grow(0).unwrap();
        }
        let mut rows = vec![Row::default(); 600];
        let mut names = vec![0; 600 * 6];
        let owned = walk_owned(&memory, 0, GS, &mut rows, &mut names, &mut scratch);
        assert_eq!(owned, plain_walk);
        assert_eq!(rows, plain);
        assert_eq!(names, plain_names);
        assert!(scratch.stats().installed > 0, "grown {grown}");
    }
}





