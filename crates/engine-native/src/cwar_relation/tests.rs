use super::*;
use crate::cgame_state;
use engine_native_memory::memory::SliceMemory;
use std::cell::{Cell, RefCell};

const GS: usize = 0x1000;
const COUNTRIES: usize = 0x3000;
const LINKS: usize = 0x3100;
const COUNTRY: [usize; 3] = [0x4000, 0x6000, 0x8000];
const DIPLOMACY: [usize; 3] = [0xa000, 0xb000, 0xc000];
const WAR1: usize = 0x1b000;
const WAR2: usize = 0x1c000;
const OTHER: usize = 0x1d000;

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
    for (index, &value) in values.iter().enumerate() {
        p64(bytes, data + index * 8, value);
    }
}
fn status(owner: usize, target: usize) -> usize {
    0xe000 + owner * 0x4000 + target * 0xa00
}
fn owned(owner: usize) -> usize {
    0xd100 + owner * 0x100
}
fn matrix(owner: usize) -> usize {
    0xd000 + owner * 0x40
}

fn fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0x20000];
    array(
        &mut bytes,
        GS + cgame_state::COUNTRIES,
        COUNTRIES,
        &[
            u64::MAX,
            COUNTRY[0] as u64,
            COUNTRY[1] as u64,
            COUNTRY[2] as u64,
            COUNTRY[0] as u64,
        ],
    );
    p64(&mut bytes, GS + cgame_state::COUNTRY_LINKS, LINKS as u64);
    p32(&mut bytes, GS + cgame_state::COUNTRY_LINKS + 8, 5);
    p32(&mut bytes, GS + cgame_state::COUNTRY_LINKS + 12, 5);
    for (index, id) in [0, 1, 2, 3, 1].into_iter().enumerate() {
        p32(&mut bytes, LINKS + index * 4, id);
    }
    for owner in 0..3 {
        p64(&mut bytes, COUNTRY[owner], ccountry::VTABLE_RVA.0 as u64);
        p32(&mut bytes, COUNTRY[owner] + ccountry::ID, [4, 2, 3][owner]);
        p64(
            &mut bytes,
            COUNTRY[owner] + ccountry::DIPLOMACY_STATUS,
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
            COUNTRY[owner] as u64,
        );
        let entries: Vec<_> = (0..5).map(|target| status(owner, target) as u64).collect();
        array(
            &mut bytes,
            DIPLOMACY[owner] + engine_native_parts::cdiplomacy_status_layout::RELATIONS,
            matrix(owner),
            &entries,
        );
        for target in 0..5 {
            let at = status(owner, target);
            p64(&mut bytes, at, crelation_status::VTABLE_RVA.0 as u64);
            p64(
                &mut bytes,
                at + crelation_status::DIPLOMACY_STATUS,
                DIPLOMACY[owner] as u64,
            );
            p32(
                &mut bytes,
                at + crelation_status::TARGET_COUNTRY,
                [0, 4, 2, 3, 0][target],
            );
        }
    }
    array(
        &mut bytes,
        DIPLOMACY[0] + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
        owned(0),
        &[WAR2 as u64, OTHER as u64, WAR1 as u64],
    );
    array(
        &mut bytes,
        DIPLOMACY[1] + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
        owned(1),
        &[WAR1 as u64],
    );
    array(
        &mut bytes,
        DIPLOMACY[2] + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
        owned(2),
        &[WAR2 as u64],
    );
    p32(&mut bytes, OTHER + crelation::TYPE_ID, 0x28da);
    for (war, second) in [(WAR1, 2), (WAR2, 3)] {
        p64(&mut bytes, war, VTABLE_RVA.0 as u64);
        p32(&mut bytes, war + crelation::TYPE_ID, engine_sites::FixedToken::WarRelation.id());
        p32(&mut bytes, war + crelation::FIRST_COUNTRY, 4);
        p32(&mut bytes, war + crelation::SECOND_COUNTRY, second as u32);
        p32(&mut bytes, war + crelation::START_HOUR, i32::MIN as u32);
        p32(&mut bytes, war + crelation::END_HOUR, i32::MAX as u32);
        bytes[war + crelation::CANCEL] = 7;
        bytes[war + FIRST_WAS_INSTIGATOR] = 255;
        p64(&mut bytes, war + FIRST_CASUALTIES, i64::MAX as u64);
        p64(&mut bytes, war + SECOND_CASUALTIES, i64::MIN as u64);
        p64(&mut bytes, war + FIRST_UNKNOWN_CASUALTIES, 0x1_0000_0001);
        p64(
            &mut bytes,
            war + SECOND_UNKNOWN_CASUALTIES,
            (-0x1_0000_0001_i64) as u64,
        );
        for (owner, target, serializable) in [(0, second, true), (second - 1, 1, false)] {
            let at = status(owner, target);
            p64(&mut bytes, at + crelation_status::WAR_RELATION, war as u64);
            array(
                &mut bytes,
                at + crelation_status::SUBRELATIONS,
                at + 0x400,
                &[war as u64],
            );
            if serializable {
                array(
                    &mut bytes,
                    at + crelation_status::SERIALIZABLE_RELATIONS,
                    at + 0x420,
                    &[war as u64],
                );
            }
        }
    }
    bytes
}

fn capture(bytes: &[u8], output: &mut Vec<Row>) -> Outcome {
    walk_from(&SliceMemory { base: 0, bytes }, &SliceMemory { base: 0, bytes }, 0, GS, engine_native_memory::walk::Buffer::Growing(output), &mut crelation_status::Resolver::default(), None, None)
}

fn count(bytes: &[u8]) -> Outcome {
    walk_from(&SliceMemory { base: 0, bytes }, &SliceMemory { base: 0, bytes }, 0, GS, engine_native_memory::walk::Buffer::Count, &mut crelation_status::Resolver::default(), None, None)
}


#[test]
fn casualty_refresh_refuses_mismatched_rows_and_overflowing_war_pointers() {
    let mut bytes = vec![0_u8; 0x300];
    let wars = [0x100, 0x200];
    for (index, &war) in wars.iter().enumerate() {
        bytes[war + FIRST_CASUALTIES..][..8].copy_from_slice(&7_i64.to_le_bytes());
        bytes[war + SECOND_UNKNOWN_CASUALTIES..][..8]
            .copy_from_slice(&(index as i64).to_le_bytes());
    }
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut rows = [Row::default(); 2];
    assert!(read_casualties(&memory, &wars, &mut rows));
    assert_eq!(
        rows.map(|row| (row.first_casualties, row.second_unknown_casualties)),
        [(7, 0), (7, 1)]
    );
    assert!(!read_casualties(&memory, &wars[1..], &mut rows));
    assert!(!read_casualties(
        &memory,
        &[usize::MAX - 0x10],
        &mut rows[..1]
    ));
}




fn reader<'a, M: Memory>(memory: &'a M, resolver: &'a mut crelation_status::Resolver) -> Reader<'a, M> {
    let countries = ccountry::Reader::new(memory, 0, GS).unwrap();
    resolver.begin(&countries);
    resolver.grow().unwrap();
    Reader {
        memory,
        base: 0,
        countries,
        resolver,
        current_matrix: (0, None),
        ownership: None,
    }
}

struct ObservedMemory<'a> {
    bytes: &'a [u8],
    reads: RefCell<Vec<(usize, usize)>>,
    gathers: RefCell<Vec<usize>>,
    blocked: std::ops::Range<usize>,
}

impl<'a> ObservedMemory<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            reads: RefCell::new(Vec::new()),
            gathers: RefCell::new(Vec::new()),
            blocked: 0..0,
        }
    }
}

struct ObservedFields<'a, 'b>(&'a ObservedMemory<'b>);

impl Memory for ObservedFields<'_, '_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.0.copy(address, destination)
    }
}

impl Memory for ObservedMemory<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, destination.len()));
        if address < self.blocked.end && address + destination.len() > self.blocked.start {
            destination[0] = 0xff;
            return false;
        }
        SliceMemory {
            base: 0,
            bytes: self.bytes,
        }
        .copy(address, destination)
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        self.gathers.borrow_mut().push(layout.field_count());
        ObservedFields(self).copy_records(sources, layout, destination)
    }
}

fn original_owned_occurrence(
    memory: &impl Memory,
    root: usize,
    war: usize,
) -> Result<(), &'static str> {
    let array = root
        .checked_add(engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS)
        .and_then(|address| Array::read(memory, address, 8))
        .ok_or("war ownership vector unreadable or invalid")?;
    if array.count <= 1 {
        let found = if array.count == 0 {
            0
        } else {
            let pointer = array
                .element(0, 8)
                .and_then(|address| read::<u64>(memory, address))
                .and_then(|pointer| usize::try_from(pointer).ok())
                .ok_or("war ownership pointer unreadable")?;
            if pointer == 0 {
                return Err("null war ownership entry");
            }
            u32::from(pointer == war)
        };
        return if found == 1 {
            Ok(())
        } else {
            Err("war ownership cross-link count mismatch")
        };
    }
    let mut found = 0;
    let mut batch = PointerBatch::default();
    for index in 0..array.count {
        let offset = index as usize % BATCH_SIZE;
        if offset == 0 {
            batch.read(memory, array, index);
        }
        let pointer = batch.get(offset, "war ownership pointer unreadable")?;
        if pointer == 0 {
            return Err("null war ownership entry");
        }
        if pointer == war {
            found += 1;
        }
    }
    if found == 1 {
        Ok(())
    } else {
        Err("war ownership cross-link count mismatch")
    }
}

fn prepared_snapshot(countries: usize, words: usize) -> OwnedSnapshotScratch {
    let mut scratch = OwnedSnapshotScratch::with_capacity(countries);
    scratch.stats.required_words = words;
    scratch.stats.required_cells = words.saturating_mul(4);
    scratch.grow(countries).unwrap();
    scratch
}


fn isolated_owned(values: &[u64]) -> Vec<u8> {
    let mut bytes = vec![0; 0x4000];
    array(
        &mut bytes,
        0x100 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
        0x1000,
        values,
    );
    bytes
}

#[test]
fn owned_snapshot_current_header_guard_rejects_changed_or_malformed_geometry() {
    let bytes = isolated_owned(&[0x8000, 0x8008]);
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut changed = bytes.clone();
    p32(&mut changed, 0x120 + engine_native_memory::cpdx_array::CAPACITY, 3);
    let changed_memory = SliceMemory {
        base: 0,
        bytes: &changed,
    };
    assert_eq!(
        Array::read(&changed_memory, 0x120, 8),
        Some(Array {
            data: 0x1000,
            count: 2
        })
    );
    assert_eq!(
        original_owned_occurrence(&changed_memory, 0x100, 0x8000),
        Ok(())
    );
    let mut scratch = prepared_snapshot(1, 2);
    assert_eq!(scratch.occurrence(&memory, 0x100, 0x8000), Ok(()));
    assert_eq!(
        scratch.occurrence(&changed_memory, 0x100, 0x8000),
        Err("war ownership snapshot changed or became unreadable")
    );

    scratch.begin();
    assert_eq!(scratch.occurrence(&memory, 0x100, 0x8000), Ok(()));
    let mut invalid = bytes.clone();
    p32(&mut invalid, 0x120 + engine_native_memory::cpdx_array::COUNT, 3);
    let invalid_memory = SliceMemory {
        base: 0,
        bytes: &invalid,
    };
    let expected = original_owned_occurrence(&invalid_memory, 0x100, 0x8000);
    assert_eq!(expected, Err("war ownership vector unreadable or invalid"));
    assert_eq!(scratch.occurrence(&invalid_memory, 0x100, 0x8000), expected);
}


fn warmed_war1_reader<'a, M: Memory>(memory: &'a M, resolver: &'a mut crelation_status::Resolver) -> (Reader<'a, M>, engine_native_memory::country_identity::Country) {
    let mut walker = reader(memory, resolver);
    let first = walker.resolve(4).unwrap();
    let second = walker.resolve(2).unwrap();
    walker.diplomacy(first).unwrap();
    walker.diplomacy(second).unwrap();
    walker.current_matrix = (DIPLOMACY[0], None);
    (walker, first)
}

#[cfg(all(windows, target_env = "msvc", target_arch = "x86_64"))]
#[test]
fn status_header_hints_preserve_owned_page_protection_after_later_auth_failure() {
    use std::ffi::c_void;

    const PAGE: usize = 4096;
    const READWRITE: u32 = 4;
    const NOACCESS: u32 = 1;
    const GUARD: u32 = 0x100;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(address: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualProtect(address: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
        fn VirtualFree(address: *mut c_void, size: usize, kind: u32) -> i32;
    }

    struct OwnedStatus {
        page: *mut c_void,
        offset: usize,
    }

    impl OwnedStatus {
        fn new(bytes: &[u8], offset: usize) -> Self {
            assert!(offset + 0x300 <= PAGE);
            let page = unsafe { VirtualAlloc(std::ptr::null_mut(), PAGE, 0x3000, READWRITE) };
            assert!(!page.is_null());
            let owned_status = Self { page, offset };
            let source = &bytes[status(0, 2)..status(0, 2) + 0x300];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    source.as_ptr(),
                    owned_status.pointer() as *mut u8,
                    source.len(),
                );
            }
            owned_status
        }

        fn pointer(&self) -> usize {
            self.page as usize + self.offset
        }

        fn protect(&self, protection: u32) -> u32 {
            let mut previous = 0;
            assert_ne!(
                unsafe { VirtualProtect(self.page, PAGE, protection, &raw mut previous) },
                0
            );
            previous
        }
    }

    impl Drop for OwnedStatus {
        fn drop(&mut self) {
            unsafe { VirtualFree(self.page, 0, 0x8000) };
        }
    }

    struct ArmedStatusMemory<'a> {
        bytes: &'a [u8],
        status: &'a OwnedStatus,
        live: engine_native_memory::memory::LiveMemory,
        protection: u32,
        armed: Cell<bool>,
    }

    impl Memory for ArmedStatusMemory<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            if address
                .checked_sub(self.status.pointer())
                .and_then(|offset| offset.checked_add(destination.len()))
                .is_some_and(|end| end <= 0x300)
            {
                let copied = self.live.copy(address, destination);
                if copied
                    && address == self.status.pointer() + crelation_status::WAR_RELATION
                    && destination.len() == 8
                {
                    assert!(!self.armed.replace(true));
                    assert_eq!(self.status.protect(self.protection), READWRITE);
                }
                return copied;
            }
            if address == status(1, 1) {
                return false;
            }
            SliceMemory {
                base: 0,
                bytes: self.bytes,
            }
            .copy(address, destination)
        }
    }

    for offset in [0, 0x10, 0x28] {
        for protection in [NOACCESS, READWRITE | GUARD] {
            let mut bytes = fixture();
            let owned_status = OwnedStatus::new(&bytes, offset);
            p64(&mut bytes, matrix(0) + 2 * 8, owned_status.pointer() as u64);
            let memory = ArmedStatusMemory {
                bytes: &bytes,
                status: &owned_status,
                live: unsafe { engine_native_memory::memory::LiveMemory::new() },
                protection,
                armed: Cell::new(false),
            };
            let mut resolver = crelation_status::Resolver::default();
            let (mut walker, first) = warmed_war1_reader(&memory, &mut resolver);
            assert_eq!(
                walker.relation(WAR1, first),
                Err("relation status vtable mismatch")
            );
            assert!(memory.armed.get());
            assert_eq!(owned_status.protect(READWRITE), protection);
            owned_status.protect(protection);
            let mut destination = [0xa5; 16];
            assert!(!memory.live.copy(
                owned_status.pointer() + crelation_status::SUBRELATIONS,
                &mut destination
            ));
            assert_eq!(destination, [0xa5; 16]);
            assert_eq!(owned_status.protect(READWRITE), protection);
        }
    }
}

#[test]
fn owned_census_preserves_aliases_native_values_and_truncation() {
    let bytes = fixture();
    let mut rows = vec![Row::default(); 4];
    let memory = ObservedMemory::new(&bytes);
    assert_eq!(walk_from(&memory, &memory, 0, GS, engine_native_memory::walk::Buffer::Growing(&mut rows), &mut crelation_status::Resolver::default(), None, None), Outcome::Rows { len: 2 });
    let mut scratch = prepared_snapshot(3, 8);
    for (pass, matrix_counts) in [[3, 2, 2], [4, 3, 3]].into_iter().enumerate() {
        let reads = memory.reads.borrow();
        for (owner, count) in matrix_counts.into_iter().enumerate() {
            assert_eq!(
                reads
                    .iter()
                    .filter(|&&span| {
                        span == (DIPLOMACY[owner] + engine_native_parts::cdiplomacy_status_layout::RELATIONS, 16)
                    })
                    .count(),
                count
            );
            assert_eq!(
                reads
                    .iter()
                    .filter(|&&span| {
                        span == (DIPLOMACY[owner] + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, 16)
                    })
                    .count(),
                [5, 3, 3][owner] * (pass + 1)
            );
        }
        drop(reads);
        if pass == 0 {
            let mut owned_rows = vec![Row::default(); 4];
            assert_eq!(
                walk_owned(&memory, &memory, 0, GS, &mut owned_rows, &mut scratch, None),
                Outcome::Rows { len: 2 }
            );
            assert_eq!(owned_rows, rows);
        }
    }
    assert_eq!(rows[0].second_country, 3);
    assert_eq!(
        rows[1],
        Row {
            first_country: 4,
            second_country: 2,
            start_hour: i32::MIN,
            end_hour: i32::MAX,
            cancel: 7,
            first_casualties: i64::MAX,
            second_casualties: i64::MIN,
            first_unknown_casualties: 0x1_0000_0001,
            second_unknown_casualties: -0x1_0000_0001,
            first_was_instigator: 255,
        }
    );
    assert_eq!(
        count(&bytes),
        Outcome::Truncated {
            len: 0,
            unread_rows: 2
        }
    );
}

#[test]
fn inactive_installed_relations_and_readable_empty_vectors_are_not_wars() {
    let mut bytes = fixture();
    bytes[WAR1 + crelation::RETIRED] = 1;
    bytes[WAR2 + crelation::RETIRED] = 255;
    assert_eq!(count(&bytes), Outcome::Rows { len: 0 });
    for (owner, diplomacy) in DIPLOMACY.into_iter().enumerate() {
        array(
            &mut bytes,
            diplomacy + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS,
            0,
            &[],
        );
        for target in 0..5 {
            p64(
                &mut bytes,
                status(owner, target) + crelation_status::WAR_RELATION,
                0,
            );
        }
    }
    assert_eq!(count(&bytes), Outcome::Rows { len: 0 });
}

#[test]
fn missing_duplicate_and_disagreeing_links_are_unavailable_even_at_capacity() {
    let cases = [
        (owned(1), WAR2 as u64),
        (owned(0) + 8, WAR2 as u64),
        (status(1, 1) + crelation_status::WAR_RELATION, WAR2 as u64),
        (
            status(0, 3) + crelation_status::DIPLOMACY_STATUS,
            DIPLOMACY[1] as u64,
        ),
        (DIPLOMACY[0] + engine_native_parts::cdiplomacy_status_layout::COUNTRY, COUNTRY[1] as u64),
        (status(0, 3) + 0x400, WAR1 as u64),
        (status(0, 3) + 0x420, WAR1 as u64),
        (WAR2, 0),
    ];
    for (at, replacement) in cases {
        let mut bytes = fixture();
        p64(&mut bytes, at, replacement);
        let mut output = vec![Row::default(); 4];
        assert!(
            matches!(capture(&bytes, &mut output), Outcome::Unavailable { .. }),
            "address {at:x}"
        );
        assert!(
            matches!(count(&bytes), Outcome::Unavailable { .. }),
            "address {at:x}"
        );
    }
    let mut bytes = fixture();
    p32(&mut bytes, WAR2 + crelation::SECOND_COUNTRY, 1);
    assert_eq!(
        count(&bytes),
        Outcome::Unavailable {
            reason: "war relation endpoints resolve to same country"
        }
    );
}






