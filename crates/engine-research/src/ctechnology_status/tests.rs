use super::*;
use engine_native_memory::memory::SliceMemory;
use std::cell::Cell;

const COUNTRY_POINTER: usize = 0x1000;
const STATUS_POINTER: usize = 0x3000;
const TECHNOLOGY_A: usize = 0x4000;
const TECHNOLOGY_B: usize = 0x5000;
const TEMPLATE_A: usize = 0x6000;
const TEMPLATE_B: usize = 0x7000;
const SLOT_A: usize = 0x8000;
const SLOT_B: usize = 0x8100;
const ALL: usize = 0x9000;
const COMPLETED: usize = 0x9100;
const SLOTS: usize = 0x9200;
const MODULE: usize = 0x140000000;

fn put<const N: usize>(bytes: &mut [u8], at: usize, value: [u8; N]) {
    bytes[at - COUNTRY_POINTER..at - COUNTRY_POINTER + N].copy_from_slice(&value);
}

fn array(bytes: &mut [u8], at: usize, data: usize, count: u32) {
    put(bytes, at, (data as u64).to_le_bytes());
    put(bytes, at + 8, count.to_le_bytes());
    put(bytes, at + 12, count.to_le_bytes());
}

fn fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0xa000];
    put(
        &mut bytes,
        COUNTRY_POINTER + ccountry::TECHNOLOGY_STATUS,
        (STATUS_POINTER as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        STATUS_POINTER,
        ((MODULE + VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        STATUS_POINTER + COUNTRY,
        (COUNTRY_POINTER as u64).to_le_bytes(),
    );
    array(&mut bytes, STATUS_POINTER + TECHNOLOGIES_DATA, ALL, 3);
    array(&mut bytes, STATUS_POINTER + RESEARCHED_DATA, COMPLETED, 1);
    array(&mut bytes, STATUS_POINTER + RESEARCH_SLOTS_DATA, SLOTS, 2);
    put(&mut bytes, ALL, (TECHNOLOGY_B as u64).to_le_bytes());
    put(&mut bytes, ALL + 16, (TECHNOLOGY_A as u64).to_le_bytes());
    put(&mut bytes, COMPLETED, (TECHNOLOGY_B as u64).to_le_bytes());
    put(&mut bytes, SLOTS, (SLOT_B as u64).to_le_bytes());
    put(&mut bytes, SLOTS + 8, (SLOT_A as u64).to_le_bytes());
    for (pointer, template, handle, classifier, level, progress) in [
        (TECHNOLOGY_A, TEMPLATE_A, 3_u32, 4_u32, -2_i32, i64::MIN + 9),
        (TECHNOLOGY_B, TEMPLATE_B, 17, 0x100, 9, i64::MAX - 8),
    ] {
        put(
            &mut bytes,
            pointer,
            ((MODULE + ctechnology::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::DEFINITION_INDEX,
            handle.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::STATUS,
            (STATUS_POINTER as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::TEMPLATE,
            (template as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::CLASSIFIER,
            classifier.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::LEVEL,
            level.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::LIVE_PROGRESS,
            progress.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::AHEAD_REDUCTION_YEARS,
            (-8_123_456_789_i64).to_le_bytes(),
        );
        put(&mut bytes, template + ctechnology_template::ID, *b"tech");
        put(
            &mut bytes,
            template + ctechnology_template::ID + 16,
            4_u64.to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::ID + 24,
            15_u64.to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::DATABASE_INDEX,
            (if template == TEMPLATE_A { 3_i32 } else { 1_i32 }).to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::TECHNOLOGY_HANDLE,
            handle.to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::YEAR,
            1940_i32.to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::MAX_LEVEL,
            12_i32.to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::RESEARCH_COST,
            7_654_321_234_i64.to_le_bytes(),
        );
    }
    for (pointer, technology, handle, index) in [
        (SLOT_A, TECHNOLOGY_A, 3_u32, 0_u32),
        (SLOT_B, 0, engine_sites::FixedToken::IdleResearch.id(), 1),
    ] {
        put(
            &mut bytes,
            pointer,
            ((MODULE + cresearch_slot::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + cresearch_slot::STATUS,
            (STATUS_POINTER as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + cresearch_slot::TECHNOLOGY_HANDLE,
            handle.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + cresearch_slot::TECHNOLOGY,
            (technology as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + cresearch_slot::INDEX,
            index.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + cresearch_slot::RESEARCH_SPEED,
            5_123_456_789_i64.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + cresearch_slot::BANKED_DAYS,
            (-5_234_567_890_i64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + cresearch_slot::APPLIED_DAYS,
            6_345_678_901_i64.to_le_bytes(),
        );
    }
    bytes
}

#[test]
fn full_census_preserves_native_widths_holes_and_independent_inventory() {
    let bytes = fixture();
    let memory = SliceMemory {
        base: COUNTRY_POINTER,
        bytes: &bytes,
    };
    let mut rows = vec![ctechnology::Row::default(); 3];
    let mut source_pointers = vec![usize::MAX; 3];
    let mut entries = vec![ctechnology_template::Entry::default(); 32];
    let mut names = vec![0; 64];
    let mut definitions = ctechnology_template::Dictionary::new(&mut entries, &mut names);
    assert_eq!(
        walk_technologies(
            &memory,
            MODULE,
            COUNTRY_POINTER,
            7,
            (&mut rows, &mut source_pointers),
            0,
            &mut definitions,
        ),
        Outcome::Rows { len: 2 }
    );
    assert_eq!(source_pointers, [TECHNOLOGY_B, TECHNOLOGY_A, usize::MAX]);
    assert_eq!(
        (rows[0].technology_handle, rows[1].technology_handle),
        (17, 3)
    );
    rows[..2].sort_unstable_by_key(|row| row.technology_handle);
    assert_eq!(
        (
            rows[0].technology_handle,
            rows[0].classifier,
            rows[0].researched
        ),
        (3, 4, 0)
    );
    assert_eq!(
        (
            rows[1].technology_handle,
            rows[1].classifier,
            rows[1].researched
        ),
        (17, 0x100, 1)
    );
    assert_eq!(rows[0].progress_raw, i64::MIN + 9);
    assert_eq!(rows[1].progress_raw, i64::MAX - 8);
    assert_eq!(rows[0].level, -2);
    assert_eq!(rows[0].ahead_reduction_years_raw, -8_123_456_789);
    assert_eq!(definitions.outcome(), Outcome::Rows { len: 2 });
    assert_eq!(definitions.required_bytes, 8);
    assert_eq!(definitions.entry(3).unwrap().row.database_index, 3);
    assert_eq!(
        definitions.entry(1).unwrap().row.research_cost_raw,
        7_654_321_234
    );
    let mut slots = vec![cresearch_slot::Row::default(); 2];
    assert_eq!(
        walk_slots(&memory, MODULE, COUNTRY_POINTER, 7, &mut slots),
        Outcome::Rows { len: 2 }
    );
    assert_eq!(
        (
            slots[0].index,
            slots[0].technology_present,
            slots[1].technology_present
        ),
        (0, 1, 0)
    );
    assert_eq!(slots[1].technology_handle, engine_sites::FixedToken::IdleResearch.id());
    assert_eq!((slots[0].database_index, slots[1].database_index), (3, 0));
    assert_eq!(slots[0].research_speed_raw, 5_123_456_789);
    assert_eq!(slots[0].banked_days_raw, -5_234_567_890);
    assert_eq!(slots[1].applied_days_raw, 6_345_678_901);
}

#[test]
fn dictionary_resets_each_callback_and_refuses_conflicting_templates() {
    let mut bytes = fixture();
    let mut rows = vec![ctechnology::Row::default(); 3];
    let mut source_pointers = vec![0; 3];
    let mut entries = vec![ctechnology_template::Entry::default(); 32];
    let mut names = vec![0; 64];
    {
        let mut definitions = ctechnology_template::Dictionary::new(&mut entries, &mut names);
        let memory = SliceMemory {
            base: COUNTRY_POINTER,
            bytes: &bytes,
        };
        walk_technologies(
            &memory,
            MODULE,
            COUNTRY_POINTER,
            7,
            (&mut rows, &mut source_pointers),
            0,
            &mut definitions,
        );
        assert_eq!(definitions.instance_pointer_row(TECHNOLOGY_B), Some(0));
        assert_eq!(definitions.instance_pointer_row(TECHNOLOGY_A), Some(1));
        definitions.begin_roster();
        assert_eq!(definitions.instance_pointer_row(TECHNOLOGY_B), None);
        assert_eq!(definitions.instance_pointer_row(TECHNOLOGY_A), None);
        walk_technologies(
            &memory,
            MODULE,
            COUNTRY_POINTER,
            7,
            (&mut rows, &mut source_pointers),
            0,
            &mut definitions,
        );
        assert_eq!(definitions.outcome(), Outcome::Rows { len: 2 });
        assert_eq!(definitions.required_bytes, 8);
        definitions.admit(&memory, TEMPLATE_B, 3, 3);
        assert!(matches!(definitions.outcome(), Outcome::Unavailable { .. }));
    }
    put(
        &mut bytes,
        TEMPLATE_A + ctechnology_template::YEAR,
        2000_i32.to_le_bytes(),
    );
    let memory = SliceMemory {
        base: COUNTRY_POINTER,
        bytes: &bytes,
    };
    let mut definitions = ctechnology_template::Dictionary::new(&mut entries, &mut names);
    walk_technologies(
        &memory,
        MODULE,
        COUNTRY_POINTER,
        7,
        (&mut rows, &mut source_pointers),
        0,
        &mut definitions,
    );
    assert_eq!(definitions.entry(3).unwrap().row.year, 2000);
    assert_eq!(definitions.outcome(), Outcome::Rows { len: 2 });
}

#[test]
fn corrupt_identity_and_duplicate_keys_are_unavailable_not_empty() {
    for (address, value) in [
        (STATUS_POINTER + COUNTRY, 0_u64),
        (ALL + 16, TECHNOLOGY_B as u64),
        (TECHNOLOGY_A + ctechnology::STATUS, 0),
        (COMPLETED, TECHNOLOGY_A as u64 + 1),
    ] {
        let mut bytes = fixture();
        put(&mut bytes, address, value.to_le_bytes());
        let memory = SliceMemory {
            base: COUNTRY_POINTER,
            bytes: &bytes,
        };
        let mut rows = vec![ctechnology::Row::default(); 3];
        let mut entries = vec![ctechnology_template::Entry::default(); 32];
        let mut names = vec![0; 64];
        let mut definitions = ctechnology_template::Dictionary::new(&mut entries, &mut names);
        assert!(matches!(
            walk_technologies(
                &memory,
                MODULE,
                COUNTRY_POINTER,
                7,
                (&mut rows, &mut vec![0; 3]),
                0,
                &mut definitions,
            ),
            Outcome::Unavailable { .. }
        ));
    }
}

const BULK_COUNT: usize = 128;
const BULK_COMPLETED_COUNT: usize = 97;
const BULK_ALL: usize = 0xa000;
const BULK_COMPLETED: usize = 0xb000;
const BULK_INSTANCES: usize = 0x10000;
const BULK_TEMPLATES: usize = 0x30000;

fn bulk_fixture() -> Vec<u8> {
    let mut bytes = fixture();
    bytes.resize(0x50000, 0);
    array(
        &mut bytes,
        STATUS_POINTER + TECHNOLOGIES_DATA,
        BULK_ALL,
        BULK_COUNT as u32,
    );
    array(
        &mut bytes,
        STATUS_POINTER + RESEARCHED_DATA,
        BULK_COMPLETED,
        BULK_COMPLETED_COUNT as u32,
    );
    for index in 0..BULK_COUNT {
        let pointer = BULK_INSTANCES + index * 0x200;
        let template = BULK_TEMPLATES + index * 0x400;
        let handle = (index + 1) as u32;
        bytes.copy_within(
            TECHNOLOGY_A - COUNTRY_POINTER..TECHNOLOGY_A - COUNTRY_POINTER + 0x200,
            pointer - COUNTRY_POINTER,
        );
        bytes.copy_within(
            TEMPLATE_A - COUNTRY_POINTER..TEMPLATE_A - COUNTRY_POINTER + 0x400,
            template - COUNTRY_POINTER,
        );
        put(
            &mut bytes,
            BULK_ALL + index * 8,
            (pointer as u64).to_le_bytes(),
        );
        if index < BULK_COMPLETED_COUNT {
            put(
                &mut bytes,
                BULK_COMPLETED + index * 8,
                (pointer as u64).to_le_bytes(),
            );
        }
        put(
            &mut bytes,
            pointer + ctechnology::DEFINITION_INDEX,
            handle.to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::TEMPLATE,
            (template as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            pointer + ctechnology::LIVE_PROGRESS,
            (i64::MAX - index as i64).to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::DATABASE_INDEX,
            (handle as i32).to_le_bytes(),
        );
        put(
            &mut bytes,
            template + ctechnology_template::TECHNOLOGY_HANDLE,
            handle.to_le_bytes(),
        );
    }
    bytes
}

struct ObservedMemory<'a> {
    inner: SliceMemory<'a>,
    instance_batches: Cell<usize>,
    instance_spans: Cell<usize>,
    instance_bytes: Cell<usize>,
    identity_batches: Cell<usize>,
    identity_spans: Cell<usize>,
    identity_bytes: Cell<usize>,
    definition_batches: Cell<usize>,
    guards: Cell<usize>,
    spans: Cell<usize>,
    bytes: Cell<usize>,
    fail: Option<usize>,
}

impl<'a> ObservedMemory<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            inner: SliceMemory {
                base: COUNTRY_POINTER,
                bytes,
            },
            instance_batches: Cell::new(0),
            instance_spans: Cell::new(0),
            instance_bytes: Cell::new(0),
            identity_batches: Cell::new(0),
            identity_spans: Cell::new(0),
            identity_bytes: Cell::new(0),
            definition_batches: Cell::new(0),
            guards: Cell::new(0),
            spans: Cell::new(0),
            bytes: Cell::new(0),
            fail: None,
        }
    }
}

struct RecordSource<'a, 'b>(&'a ObservedMemory<'b>);

impl Memory for RecordSource<'_, '_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.0.span(address, destination)
    }
}

impl Memory for ObservedMemory<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.guards.set(self.guards.get() + 1);
        self.span(address, destination)
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        if (BULK_TEMPLATES..BULK_TEMPLATES + BULK_COUNT * 0x400).contains(&addresses[0]) {
            self.definition_batches
                .set(self.definition_batches.get() + 1);
        }
        if destinations
            .iter()
            .any(|destination| !destination.is_empty())
        {
            self.guards.set(self.guards.get() + 1);
        }
        for (completed, (address, destination)) in addresses
            .into_iter()
            .zip(destinations.iter_mut())
            .enumerate()
        {
            if !destination.is_empty() && !self.span(address, destination) {
                return completed;
            }
        }
        N
    }

    fn copy_records(
        &self,
        sources: engine_native_memory::memory::RecordSources<'_>,
        layout: &engine_native_memory::memory::RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        let (batches, spans, bytes) = if layout.stride() == ctechnology::IDENTITY_BYTES {
            assert_eq!(layout.field_count(), ctechnology::IDENTITY_FIELDS.len());
            (
                &self.identity_batches,
                &self.identity_spans,
                &self.identity_bytes,
            )
        } else {
            assert_eq!(layout.stride(), ctechnology::INSTANCE_BYTES);
            assert_eq!(layout.field_count(), ctechnology::FIELDS.len());
            (
                &self.instance_batches,
                &self.instance_spans,
                &self.instance_bytes,
            )
        };
        batches.set(batches.get() + 1);
        self.guards.set(self.guards.get() + 1);
        spans.set(spans.get() + sources.len() * layout.field_count());
        bytes.set(bytes.get() + layout.completed_bytes(sources.len() * layout.field_count()));
        RecordSource(self).copy_records(sources, layout, destination)
    }
}

impl ObservedMemory<'_> {
    fn span(&self, address: usize, destination: &mut [u8]) -> bool {
        self.spans.set(self.spans.get() + 1);
        self.bytes.set(self.bytes.get() + destination.len());
        self.source(address, destination)
    }

    fn source(&self, address: usize, destination: &mut [u8]) -> bool {
        if self
            .fail
            .is_some_and(|fail| address <= fail && fail < address.saturating_add(destination.len()))
        {
            destination.fill(0xfe);
            return false;
        }
        self.inner.copy(address, destination)
    }
}

#[test]
fn pointer_scratch_reuse_ignores_previous_roster_tail() {
    for dictionary_capacity in [0, 1, 32] {
        let mut bytes = fixture();
        let mut rows = vec![ctechnology::Row::default(); 3];
        let mut source_pointers = vec![usize::MAX; 3];
        let mut entries = vec![ctechnology_template::Entry::default(); dictionary_capacity];
        let mut names = vec![0; 64];
        let mut definitions = ctechnology_template::Dictionary::new(&mut entries, &mut names);
        assert_eq!(
            walk_technologies(
                &ObservedMemory::new(&bytes),
                MODULE,
                COUNTRY_POINTER,
                7,
                (&mut rows, &mut source_pointers),
                0,
                &mut definitions,
            ),
            Outcome::Rows { len: 2 }
        );
        assert_eq!(source_pointers, [TECHNOLOGY_B, TECHNOLOGY_A, usize::MAX]);

        put(&mut bytes, ALL + 16, 0_u64.to_le_bytes());
        put(&mut bytes, COMPLETED, (TECHNOLOGY_A as u64).to_le_bytes());
        let memory = ObservedMemory::new(&bytes);
        assert_eq!(
            walk_technologies(
                &memory,
                MODULE,
                COUNTRY_POINTER,
                8,
                (&mut rows, &mut source_pointers),
                0,
                &mut definitions,
            ),
            Outcome::Unavailable {
                reason: "researched technology missing from country roster"
            }
        );
        assert_eq!(source_pointers, [TECHNOLOGY_B, TECHNOLOGY_A, usize::MAX]);
        assert_eq!((rows[0].country, rows[0].researched), (8, 0));
        assert_eq!(memory.instance_bytes.get(), ctechnology::INSTANCE_BYTES);
        assert_eq!(memory.identity_bytes.get(), 28);
    }
}

#[test]
fn primary_batch_faults_invalidate_the_table_without_admitting_partial_rows() {
    let bytes = bulk_fixture();
    for (fail, kept) in [
        (BULK_INSTANCES + 31 * 0x200, 0),
        (BULK_INSTANCES + 64 * 0x200 + ctechnology::LIVE_PROGRESS, 64),
    ] {
        let mut memory = ObservedMemory::new(&bytes);
        memory.fail = Some(fail);
        let mut rows = vec![ctechnology::Row::default(); BULK_COUNT];
        let mut source_pointers = vec![usize::MAX; BULK_COUNT];
        let mut entries = vec![ctechnology_template::Entry::default(); BULK_COUNT + 1];
        let mut names = vec![0; BULK_COUNT * 4];
        let mut definitions = ctechnology_template::Dictionary::new(&mut entries, &mut names);
        assert_eq!(
            walk_technologies(
                &memory,
                MODULE,
                COUNTRY_POINTER,
                7,
                (&mut rows, &mut source_pointers),
                0,
                &mut definitions,
            ),
            Outcome::Unavailable {
                reason: "technology fields unreadable"
            }
        );
        for (index, row) in rows[..kept].iter().enumerate() {
            assert_eq!(row.technology_handle, (index + 1) as u32);
            assert_eq!(row.progress_raw, i64::MAX - index as i64);
            assert_eq!(row.researched, 0);
            assert_eq!(source_pointers[index], BULK_INSTANCES + index * 0x200);
        }
        assert!(
            rows[kept..]
                .iter()
                .all(|row| *row == ctechnology::Row::default())
        );
        assert_eq!(memory.identity_batches.get(), 0);
        assert!(
            source_pointers[kept..]
                .iter()
                .all(|&pointer| pointer == usize::MAX)
        );
    }
}

#[test]
fn slots_refuse_contradictory_idle_identity_and_duplicate_ordinals() {
    for (address, value) in [
        (SLOT_B + cresearch_slot::TECHNOLOGY_HANDLE, 7_u32),
        (SLOT_B + cresearch_slot::INDEX, 0),
        (SLOT_A + cresearch_slot::TECHNOLOGY_HANDLE, 9),
    ] {
        let mut bytes = fixture();
        put(&mut bytes, address, value.to_le_bytes());
        let memory = SliceMemory {
            base: COUNTRY_POINTER,
            bytes: &bytes,
        };
        let mut slots = vec![cresearch_slot::Row::default(); 2];
        assert!(matches!(
            walk_slots(&memory, MODULE, COUNTRY_POINTER, 7, &mut slots),
            Outcome::Unavailable { .. }
        ));
    }
}

#[test]
fn repeated_handles_keep_native_occurrences_and_exact_researched_membership_at_country_scale() {
    let mut bytes = fixture();
    let handle = 0xffff_fffe_u32;
    for pointer in [TECHNOLOGY_A, TECHNOLOGY_B] {
        put(
            &mut bytes,
            pointer + ctechnology::DEFINITION_INDEX,
            handle.to_le_bytes(),
        );
    }
    for template in [TEMPLATE_A, TEMPLATE_B] {
        put(
            &mut bytes,
            template + ctechnology_template::TECHNOLOGY_HANDLE,
            handle.to_le_bytes(),
        );
    }
    put(
        &mut bytes,
        TEMPLATE_A + ctechnology_template::YEAR,
        2001_i32.to_le_bytes(),
    );
    put(
        &mut bytes,
        TEMPLATE_A + ctechnology_template::MAX_LEVEL,
        2_i32.to_le_bytes(),
    );
    put(
        &mut bytes,
        TEMPLATE_A + ctechnology_template::RESEARCH_COST,
        17_i64.to_le_bytes(),
    );
    put(
        &mut bytes,
        TECHNOLOGY_A + ctechnology::APPLIED_BONUS_IDS + 12,
        3_i32.to_le_bytes(),
    );
    let memory = ObservedMemory::new(&bytes);
    let mut rows = Vec::new();
    let mut pointers = Vec::new();
    let mut entries = Vec::new();
    let mut names = Vec::new();
    let mut dictionary = ctechnology_template::Dictionary::new(&mut entries, &mut names);
    for country in 0..5_000 {
        assert_eq!(
            walk_technologies(
                &memory,
                MODULE,
                COUNTRY_POINTER,
                country,
                (&mut rows, &mut pointers),
                0,
                &mut dictionary
            ),
            Outcome::Rows { len: 2 }
        );
        assert_eq!((rows[0].database_index, rows[1].database_index), (1, 3));
        assert_eq!(
            (rows[0].technology_handle, rows[1].technology_handle),
            (handle, handle)
        );
        assert_eq!((rows[0].researched, rows[1].researched), (1, 0));
        assert_ne!(rows[0].level, rows[1].level);
        assert_ne!(rows[0].progress_raw, rows[1].progress_raw);
        assert_eq!(rows[1].applied_bonus_count, 3);
    }
    assert_eq!(dictionary.outcome(), Outcome::Rows { len: 2 });
    assert_eq!(dictionary.entry(3).unwrap().row.year, 2001);
    assert_eq!(dictionary.entry(3).unwrap().row.max_level, 2);
    assert_eq!(dictionary.entry(3).unwrap().row.research_cost_raw, 17);
    assert_eq!(
        memory.spans.get() - 5_000 * (5 + 2 + ctechnology::FIELDS.len() * 2),
        10
    );
}
