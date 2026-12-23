use super::*;
use engine_native::cgame_state;
use engine_native_parts::cunit_leader_trait;
#[cfg(test)]
use std::cell::Cell;
#[cfg(test)]
use engine_native_memory::memory::SliceMemory;

#[cfg(test)]
pub(super) fn minimal_capacities() -> Capacities {
    Capacities {
        rows: [16; N],
        bytes: [4096; N],
    }
}


#[cfg(test)]
pub(super) fn fixture_capacities() -> Capacities {
    Capacities {
        rows: [16_384, 4096, 4096, 2048, 4096, 0],
        bytes: [524_288, 0, 262_144, 131_072, 131_072, 0],
    }
}

pub(super) fn fixture_bindings() -> CharacterSourceBindings {
    let mut value = CharacterSourceBindings::new();
    value.sources = Vec::with_capacity(8192);
    value.update_charge();
    value
}



#[cfg(test)]
fn section_job() -> CharactersJob {
    let mut job = CharactersJob::with_storage(2, 256, 8192, false);
    job.advisor_roots = collector_raw::raw::RawLog::new(4, 48);
    job.advisor_dynamic = Some(Box::new(CharactersJob::with_storage(2, 256, 8192, false)));
    job
}

#[cfg(test)]
fn section_context() -> CharactersCopyContext {
    CharactersCopyContext {
        force_full: false,
        base: IMAGE,
        game_state: ADDRESS,
        active: PART_MASKS[2],
    }
}

#[cfg(test)]
pub(super) fn section_fixture() -> Vec<u8> {
    let mut bytes = characters_test_kit::mapped_fixture();
    array(
        &mut bytes,
        MANAGER + ccharacter_manager::HISTORICAL_CHARACTERS,
        ROSTER,
        1,
    );
    array(
        &mut bytes,
        MANAGER + ccharacter_manager::DYNAMIC_CHARACTERS,
        0x8800,
        1,
    );
    pointer(&mut bytes, 0x8800, CHARACTERS[1]);
    bytes
}

#[cfg(test)]
fn direct_advisors(memory: &impl Memory) -> Captured {
    let mut captured = Captured::with_capacities(&minimal_capacities());
    let result = walk_family(
        memory,
        IMAGE,
        ADDRESS,
        captured.family().select(PART_MASKS[2]),
        None,
        None,
    );
    captured.advisors.primary(result[2]);
    captured
}

#[cfg(test)]
fn assert_advisors_match_into(
    captured: &mut Captured,
    direct: &mut Captured,
    job: &CharactersJob,
    memory: &impl Memory,
) {
    captured.reset();
    direct.reset();
    captured.decode_characters_payload(IMAGE, job, &mut [0; N]);
    let result = walk_family(
        memory,
        IMAGE,
        ADDRESS,
        direct.family().select(PART_MASKS[2]),
        None,
        None,
    );
    direct.advisors.primary(result[2]);
    assert_eq!(captured.advisors.rows.outcome, direct.advisors.rows.outcome);
    let len = direct.advisors.rows.outcome.len();
    assert_eq!(
        captured.advisors.rows.rows[..len],
        direct.advisors.rows.rows[..len]
    );
    assert_eq!(
        captured.advisors.bytes.first[..captured.advisors.bytes.len],
        direct.advisors.bytes.first[..direct.advisors.bytes.len]
    );
    assert_eq!(
        captured.advisors.bytes.required,
        direct.advisors.bytes.required
    );
}

#[cfg(test)]
fn assert_advisors_match(job: &CharactersJob, memory: &impl Memory) {
    let mut captured = Captured::with_capacities(&minimal_capacities());
    let mut direct = Captured::with_capacities(&minimal_capacities());
    assert_advisors_match_into(&mut captured, &mut direct, job, memory);
}

#[test]
fn advisor_raw_copy_keeps_fresh_ordered_modifier_entries_and_owned_bytes() {
    let _globals = crate::extended::characters::test_globals();
    let mut bytes = section_fixture();
    let data = 0x8a00;
    array(
        &mut bytes,
        characters_test_kit::ADV_ROLE + cadvisor::MODIFIER_ENTRIES,
        data,
        65,
    );
    bytes.resize(0x9000 + 65 * engine_native_parts::modifier_entry::STRIDE, 0);
    for index in 0..65 {
        put(&mut bytes, data + index * 16, (index as u32).to_le_bytes());
        put(
            &mut bytes,
            data + index * 16 + 8,
            (-(index as i64)).to_le_bytes(),
        );
    }
    let mut job = section_job();
    let mut expected = direct_advisors(&characters_test_kit::memory(&bytes));
    for round in 0..2 {
        if round != 0 {
            put(&mut bytes, data + 8, i64::MIN.to_le_bytes());
            expected = direct_advisors(&characters_test_kit::memory(&bytes));
        }
        let report = copy_characters(
            &characters_test_kit::memory(&bytes),
            section_context(),
            &mut job,
            Roles::Independent,
        );
        assert!(report.raw_ok);
        assert_advisors_match(&job, &characters_test_kit::memory(&bytes));
        if round == 0 {
            job.prepare_read_plans();
        }
    }
    bytes.fill(0);
    let mut captured = Captured::with_capacities(&split_capacities());
    captured.decode_characters_payload(IMAGE, &job, &mut [0; N]);
    assert_eq!(captured.advisors_table(), expected.advisors_table());
    let TableView::Complete(TableRows::AdvisorRoles(rows)) = captured.advisors_table() else {
        panic!("complete advisor roles");
    };
    let entries = &rows[0]
        .modifier_cache
        .require("AdvisorRoles.modifier_cache")
        .unwrap()
        .as_ref()
        .unwrap()
        .entries;
    assert_eq!(entries.len(), 65);
    assert_eq!(entries[0].value, i64::MIN);
    assert_eq!(entries[64].definition, 64);
    assert_eq!(entries[64].value, -64);
}

#[test]
fn advisor_projection_refuses_partial_modifier_entries() {
    let _globals = crate::extended::characters::test_globals();
    let mut captured = Captured::with_capacities(&small_capacities());
    captured.advisors.rows.rows[0] = cadvisor::Row {
        character: 1,
        modifier_len: engine_native_parts::modifier_entry::STRIDE,
        modifier_recorded: true,
        ..Default::default()
    };
    captured.advisors.rows.outcome = Outcome::Rows { len: 1 };
    captured.advisors.bytes.len = engine_native_parts::modifier_entry::STRIDE;
    captured.advisors.bytes.first[..4].copy_from_slice(&77_u32.to_le_bytes());
    captured.advisors.bytes.first[8..16].copy_from_slice(&i64::MIN.to_le_bytes());
    let TableView::Complete(TableRows::AdvisorRoles(rows)) = captured.advisors_table() else {
        panic!("complete advisor roles");
    };
    assert_eq!(
        rows[0]
            .modifier_cache
            .require("AdvisorRoles.modifier_cache")
            .unwrap()
            .as_ref()
            .unwrap()
            .entries[0]
            .value,
        i64::MIN
    );
    captured.advisors.rows.rows[0].modifier_len -= 1;
    assert!(matches!(
        captured.advisors_table(),
        TableView::Unavailable { .. }
    ));
}

#[test]
fn hourly_plan_reads_fresh_values_and_preserves_every_fault_without_retry() {
    let _globals = crate::extended::characters::test_globals();
    use super::characters_test_kit as kit;
    use std::cell::RefCell;
    struct Trace<'a> {
        bytes: &'a [u8],
        calls: RefCell<Vec<(usize, usize)>>,
        fault: Option<(usize, usize)>,
    }
    impl Memory for Trace<'_> {
        fn copy(&self, address: usize, out: &mut [u8]) -> bool {
            self.calls.borrow_mut().push((address, out.len()));
            if self.fault == Some((address, out.len())) {
                out.fill(0xEE);
                return false;
            }
            kit::memory(self.bytes).copy(address, out)
        }
    }
    fn job() -> CharactersJob {
        let mut log = collector_raw::raw::RawLog::new(256, 8192);
        log.initialize_scattered_read_plan(256, 256, 8192);
        CharactersJob {
            log,
            ..Default::default()
        }
    }
    let capacities = minimal_capacities();
    let ctx = CharactersCopyContext {
        force_full: false,
        base: kit::BASE,
        game_state: kit::GAME_STATE,
        active: [true, false, false, true, false, true],
    };
    let baseline = kit::mapped_fixture();
    let mut first = job();
    assert!(copy_characters(&kit::memory(&baseline), ctx, &mut first, Roles::Independent).raw_ok);
    first.log.prepare_read_plan();
    let mut fresh = baseline.clone();
    put(
        &mut fresh,
        UNITS[0] + cunit_leader::EXPERIENCE,
        123456789_i64.to_le_bytes(),
    );
    let report = copy_characters(&kit::memory(&fresh), ctx, &mut first, Roles::Independent);
    assert!(report.raw_ok && !report.plan_failed);
    assert!(
        first.log.planned_capture_succeeded(),
        "quiet structure must skip discovery"
    );
    let mut canonical = job();
    assert!(copy_characters(&kit::memory(&fresh), ctx, &mut canonical, Roles::Independent).raw_ok);
    assert!(first.log.logs_equal(&canonical.log));
    let captured = |payload: &CharactersJob| {
        let mut result = Captured::with_capacities(&capacities);
        result.decode_characters_payload(kit::BASE, payload, &mut [0; N]);
        result
    };
    kit::assert_matches_direct(&captured(&first), &captured(&canonical));
    let source = Trace {
        bytes: &baseline,
        calls: RefCell::new(vec![]),
        fault: None,
    };
    copy_characters(&source, ctx, &mut canonical, Roles::Independent);
    let reads = source.calls.into_inner();
    for rename in [false, true] {
        for fault in reads.iter().copied().map(Some).chain([None]) {
            let mut planned = job();
            copy_characters(
                &kit::memory(&baseline),
                ctx,
                &mut planned,
                Roles::Independent,
            );
            planned.log.prepare_read_plan();
            let mut changed = fresh.clone();
            if rename {
                changed[CHARACTERS[0] + ccharacter::NAME] ^= 1;
            }
            let actual = Trace {
                bytes: &changed,
                calls: RefCell::new(vec![]),
                fault,
            };
            let report = copy_characters(&actual, ctx, &mut planned, Roles::Independent);
            assert!(report.raw_ok && !report.plan_failed, "fault {fault:?}");
            let reference = Trace {
                bytes: &changed,
                calls: RefCell::new(vec![]),
                fault,
            };
            let mut expected = job();
            copy_characters(&reference, ctx, &mut expected, Roles::Independent);
            assert_eq!(
                *actual.calls.borrow(),
                *reference.calls.borrow(),
                "fault {fault:?}"
            );
            assert!(planned.log.logs_equal(&expected.log), "fault {fault:?}");
            kit::assert_matches_direct(&captured(&planned), &captured(&expected));
        }
    }
    for field in [
        ROSTER,
        CHARACTERS[0] + ccharacter::UNIT_LEADER,
        UNITS[0] + cunit_leader::SKILL,
    ] {
        let mut planned = job();
        copy_characters(
            &kit::memory(&baseline),
            ctx,
            &mut planned,
            Roles::Independent,
        );
        planned.log.prepare_read_plan();
        let mut changed = baseline.clone();
        put(&mut changed, field, 0_u64.to_le_bytes());
        let actual = Trace {
            bytes: &changed,
            calls: RefCell::new(vec![]),
            fault: None,
        };
        let report = copy_characters(&actual, ctx, &mut planned, Roles::Independent);
        assert!(report.raw_ok && !report.plan_failed);
        let reference = Trace {
            bytes: &changed,
            calls: RefCell::new(vec![]),
            fault: None,
        };
        let mut expected = job();
        copy_characters(&reference, ctx, &mut expected, Roles::Independent);
        assert_eq!(
            *actual.calls.borrow(),
            *reference.calls.borrow(),
            "changed field {field:x}"
        );
        assert!(planned.log.logs_equal(&expected.log));
        kit::assert_matches_direct(&captured(&planned), &captured(&expected));
    }
}

pub const ADDRESS: usize = 0x10000;
pub const IMAGE: usize = 0x140000000;
pub const MANAGER: usize = 0x1000;
pub const ROSTER: usize = 0x2000;
pub const CHARACTERS: [usize; 2] = [0x2100, 0x2200];
pub const UNITS: [usize; 2] = [0x3000, 0x5000];
pub const TRAIT_ARRAY: usize = 0x7000;
pub(crate) const EXPERIENCE_ARRAY: usize = 0x7040;
pub const DEFINITION: usize = 0x7800;

#[cfg(test)]
fn walk_units(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    units: GrowingBatch<'_, LeaderRow>,
    traits: Batch<'_, cunit_leader::TraitRow>,
) -> [ReadResult; 2] {
    let result = walk_family(
        memory,
        base,
        game_state,
        Family {
            characters: Batch::new(&mut Vec::new(), &mut Vec::new()),
            leaders: Batch::new(&mut Vec::new(), &mut Vec::new()),
            advisors: Batch::new(&mut Vec::new(), &mut Vec::new()),
            units,
            traits,
            training: true,
        },
        None,
        None,
    );
    [result[3], result[4]]
}

pub fn put<const N: usize>(bytes: &mut [u8], offset: usize, value: [u8; N]) {
    bytes[offset..offset + N].copy_from_slice(&value);
}

pub fn pointer(bytes: &mut [u8], offset: usize, target: usize) {
    put(bytes, offset, ((ADDRESS + target) as u64).to_le_bytes());
}

pub fn array(bytes: &mut [u8], offset: usize, data: usize, count: u32) {
    pointer(bytes, offset, data);
    put(bytes, offset + 8, count.to_le_bytes());
    put(bytes, offset + 12, count.to_le_bytes());
}

pub fn literal(bytes: &mut [u8], offset: usize, value: &[u8]) {
    assert!(value.len() < 16);
    bytes[offset..offset + 32].fill(0);
    bytes[offset..offset + value.len()].copy_from_slice(value);
    put(bytes, offset + 16, (value.len() as u64).to_le_bytes());
    put(bytes, offset + 24, 15_u64.to_le_bytes());
}

pub fn fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0x9000];
    pointer(&mut bytes, cgame_state::CHARACTER_MANAGER, MANAGER);
    put(
        &mut bytes,
        MANAGER,
        ((IMAGE + ccharacter_manager::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    array(
        &mut bytes,
        MANAGER + ccharacter_manager::HISTORICAL_CHARACTERS,
        ROSTER,
        2,
    );
    put(
        &mut bytes,
        DEFINITION,
        ((IMAGE + cunit_leader_trait::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        DEFINITION + cunit_leader_trait::TOKEN_ID,
        (-22_i32).to_le_bytes(),
    );
    put(
        &mut bytes,
        DEFINITION + cunit_leader_trait::ORDINAL,
        i32::MIN.to_le_bytes(),
    );
    literal(
        &mut bytes,
        DEFINITION + cunit_leader_trait::TOKEN,
        b"trait\xff",
    );
    for index in 0..2 {
        let character = CHARACTERS[index];
        let unit = UNITS[index];
        let id = u32::MAX - index as u32;
        pointer(&mut bytes, ROSTER + index * 8, character);
        put(
            &mut bytes,
            character,
            ((IMAGE + ccharacter::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            character + ccharacter::TYPE,
            ccharacter::REFERENCE_TYPE.to_le_bytes(),
        );
        put(&mut bytes, character + ccharacter::ID, id.to_le_bytes());
        put(
            &mut bytes,
            character + ccharacter::COUNTRY,
            (index as u32 + 1).to_le_bytes(),
        );
        pointer(&mut bytes, character + ccharacter::UNIT_LEADER, unit);
        literal(&mut bytes, character + ccharacter::NAME, b"literal");
        literal(&mut bytes, character + ccharacter::TOKEN, b"saved");
        for (role, offset) in [ccharacter::LEADER_MAP_HEAD, ccharacter::ADVISOR_MAP_HEAD]
            .into_iter()
            .enumerate()
        {
            let head = 0x2400 + (index * 2 + role) * 0x30;
            pointer(&mut bytes, character + offset, head);
            for link in [0, 8, 16] {
                pointer(&mut bytes, head + link, head);
            }
            bytes[head + 0x19] = 1;
        }
        put(
            &mut bytes,
            unit,
            ((IMAGE + cunit_leader::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::TYPE,
            cunit_leader::REFERENCE_TYPE.to_le_bytes(),
        );
        put(&mut bytes, unit + cunit_leader::ID, id.to_le_bytes());
        put(
            &mut bytes,
            unit + cunit_leader::CHARACTER_TYPE,
            ccharacter::REFERENCE_TYPE.to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::CHARACTER_ID,
            id.to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::EXPERIENCE,
            (i64::MIN + index as i64).to_le_bytes(),
        );
        literal(
            &mut bytes,
            unit + cunit_leader::TOKEN,
            if index == 0 { b"saved1" } else { b"saved2" },
        );
        literal(
            &mut bytes,
            unit + cunit_leader::NAME,
            if index == 0 { b"other1" } else { b"other2" },
        );
        array(
            &mut bytes,
            unit + cunit_leader::TRAIT_DATA,
            TRAIT_ARRAY + index * 8,
            1,
        );
        pointer(&mut bytes, TRAIT_ARRAY + index * 8, DEFINITION);
        array(
            &mut bytes,
            unit + cunit_leader::TRAIT_EXPERIENCE_DATA,
            EXPERIENCE_ARRAY + index * 16,
            1,
        );
        pointer(&mut bytes, EXPERIENCE_ARRAY + index * 16, DEFINITION);
        put(
            &mut bytes,
            EXPERIENCE_ARRAY + index * 16 + 8,
            (i64::MAX - index as i64).to_le_bytes(),
        );
    }
    bytes
}

#[cfg(test)]
struct CountedMemory<'a> {
    memory: SliceMemory<'a>,
    character_header_reads: Cell<usize>,
}



#[cfg(test)]
impl Memory for CountedMemory<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if output.len() == 16
            && CHARACTERS
                .iter()
                .any(|&character| address == ADDRESS + character)
        {
            self.character_header_reads
                .set(self.character_header_reads.get() + 1);
        }
        self.memory.copy(address, output)
    }
}

#[test]
fn shared_roster_keeps_traits_when_scalar_capacity_is_exhausted() {
    let _globals = crate::extended::characters::test_globals();
    let bytes = fixture();
    let memory = CountedMemory {
        memory: SliceMemory {
            base: ADDRESS,
            bytes: &bytes,
        },
        character_header_reads: Cell::new(0),
    };
    let mut units = vec![LeaderRow::default(); 1];
    let mut names = vec![0; 24];
    let mut traits = vec![cunit_leader::TraitRow::default(); 2];
    let mut tokens = vec![0; 12];
    let results = walk_units(
        &memory,
        IMAGE,
        ADDRESS,
        GrowingBatch::new(&mut units, &mut names),
        Batch::new(&mut traits, &mut tokens),
    );
    assert_eq!(memory.character_header_reads.get(), 2);
    assert_eq!(results[0].outcome, Outcome::Rows { len: 2 });
    assert_eq!(results[1].outcome, Outcome::Rows { len: 2 });
    assert_eq!(traits[1].token_start, 6);
    assert_eq!(&tokens[..12], b"trait\xfftrait\xff");
    assert_eq!(leader_row(&units[0], &names).experience, 0);
    assert_eq!(leader_row(&units[0], &names).inherited_text_a, b"saved1");
    assert_eq!(leader_row(&units[0], &names).inherited_text_b, b"other1");
    assert_eq!(leader_row(&units[1], &names).inherited_text_a, b"saved2");
    assert_eq!(leader_row(&units[1], &names).inherited_text_b, b"other2");
    assert_eq!(leader_reference(traits[0].leader_id), 0xffff_ffff_0000_1269);
}

#[test]
fn a_roster_larger_than_the_pool_is_recorded_whole_in_the_same_hour() {
    let _globals = crate::extended::characters::test_globals();
    let bytes = fixture();
    let memory = SliceMemory {
        base: ADDRESS,
        bytes: &bytes,
    };
    let mut ample = Captured::with_capacities(&fixture_capacities());
    ample.capture(&memory, IMAGE, ADDRESS, 0, true);
    let mut short = Captured::with_capacities(&Capacities {
        rows: [1; N],
        bytes: [1; N],
    });
    short.capture(&memory, IMAGE, ADDRESS, 0, true);
    assert_eq!(
        short.outcomes()[..5],
        [
            Outcome::Rows { len: 2 },
            Outcome::Rows { len: 0 },
            Outcome::Rows { len: 0 },
            Outcome::Rows { len: 2 },
            Outcome::Rows { len: 2 },
        ]
    );
    assert_eq!(short.outcomes(), ample.outcomes());
    assert_eq!(short.tables(), ample.tables());
}

#[test]
fn one_trait_vector_fault_does_not_invalidate_other_family_tables() {
    let _globals = crate::extended::characters::test_globals();
    let mut bytes = fixture();
    put(
        &mut bytes,
        UNITS[1] + cunit_leader::TRAIT_COUNT,
        (-1_i32).to_le_bytes(),
    );
    let memory = SliceMemory {
        base: ADDRESS,
        bytes: &bytes,
    };
    let mut units = vec![LeaderRow::default(); 2];
    let mut names = vec![0; 24];
    let mut traits = vec![cunit_leader::TraitRow::default(); 2];
    let mut tokens = vec![0; 12];
    let results = walk_units(
        &memory,
        IMAGE,
        ADDRESS,
        GrowingBatch::new(&mut units, &mut names),
        Batch::new(&mut traits, &mut tokens),
    );
    assert_eq!(results[0].outcome, Outcome::Rows { len: 2 });
    assert!(matches!(results[1].outcome, Outcome::Unavailable { .. }));
    assert_eq!(results[1].bytes_len, 0);
    assert_eq!(leader_row(&units[1], &names).inherited_text_a, b"saved2");
}

#[test]
fn invalid_name_header_does_not_hide_roles_or_unit_state() {
    let _globals = crate::extended::characters::test_globals();
    let mut bytes = fixture();
    put(
        &mut bytes,
        CHARACTERS[0] + ccharacter::NAME + 16,
        16_u64.to_le_bytes(),
    );
    let memory = SliceMemory {
        base: ADDRESS,
        bytes: &bytes,
    };
    let capacity = Capacities {
        rows: [2; N],
        bytes: [32; N],
    };
    let mut captured = Captured::with_capacities(&capacity);
    let results = walk_family(&memory, IMAGE, ADDRESS, captured.family(), None, None);
    assert!(matches!(results[0].outcome, Outcome::Unavailable { .. }));
    assert_eq!(results[1].outcome, Outcome::Rows { len: 0 });
    assert_eq!(results[2].outcome, Outcome::Rows { len: 0 });
    for result in &results[3..] {
        assert_eq!(result.outcome, Outcome::Rows { len: 2 });
    }
}

#[test]
fn active_abilities_grow_every_row_and_token_past_the_default_storage() {
    let _globals = crate::extended::characters::test_globals();
    use engine_land_inputs::cability;
    use engine_native::cgame_state;
    const COUNTRIES: u32 = 5000;
    const GAME_STATE: usize = 0x1000;
    const CTAB: usize = 0x10000;
    const LTAB: usize = 0x20000;
    const COUNTRY0: usize = 0x30000;
    const STRIDE: usize = 0x50;
    const RECORDS: usize = 0x100000;
    const DEFINITION: usize = 0x180000;
    let put = |bytes: &mut Vec<u8>, at: usize, value: &[u8]| {
        bytes[at..at + value.len()].copy_from_slice(value)
    };
    let header = |bytes: &mut Vec<u8>, at: usize, data: usize, count: u32| {
        bytes[at..at + 8].copy_from_slice(&(data as u64).to_le_bytes());
        bytes[at + 8..at + 12].copy_from_slice(&count.to_le_bytes());
        bytes[at + 12..at + 16].copy_from_slice(&count.to_le_bytes());
    };
    let mut bytes = vec![0; 0x190000];
    header(
        &mut bytes,
        GAME_STATE + cgame_state::COUNTRIES,
        CTAB,
        COUNTRIES + 1,
    );
    header(
        &mut bytes,
        GAME_STATE + cgame_state::COUNTRY_LINKS,
        LTAB,
        COUNTRIES + 1,
    );
    for slot in 1..=COUNTRIES {
        let country = COUNTRY0 + (slot as usize - 1) * STRIDE;
        let record = RECORDS + (slot as usize - 1) * active_ability_record::STRIDE;
        put(
            &mut bytes,
            CTAB + slot as usize * 8,
            &(country as u64).to_le_bytes(),
        );
        put(&mut bytes, LTAB + slot as usize * 4, &slot.to_le_bytes());
        put(
            &mut bytes,
            country,
            &(ccountry::VTABLE_RVA.0 as u64).to_le_bytes(),
        );
        put(&mut bytes, country + ccountry::ID, &slot.to_le_bytes());
        header(&mut bytes, country + ccountry::ACTIVE_ABILITIES, record, 1);
        put(
            &mut bytes,
            record + active_ability_record::DEFINITION,
            &(DEFINITION as u64).to_le_bytes(),
        );
    }
    put(
        &mut bytes,
        DEFINITION,
        &(cability::VTABLE_RVA.0 as u64).to_le_bytes(),
    );
    put(&mut bytes, DEFINITION + cability::TOKEN, b"ability");
    put(
        &mut bytes,
        DEFINITION + cability::TOKEN_LENGTH,
        &7_u64.to_le_bytes(),
    );
    put(
        &mut bytes,
        DEFINITION + cability::TOKEN_CAPACITY,
        &15_u64.to_le_bytes(),
    );
    assert!(COUNTRY0 + COUNTRIES as usize * STRIDE + ccountry::ACTIVE_ABILITIES < RECORDS);
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let defaults = super::super::active_abilities::Capacities::default();
    let (mut row_capacity, mut byte_capacity) = (defaults.rows, defaults.bytes);
    let total = COUNTRIES as usize;
    assert!(total > row_capacity && total * 7 > byte_capacity);
    let mut rows = vec![active_ability_record::Row::default(); row_capacity];
    let mut arena = vec![0; byte_capacity];
    let first = walk_abilities(&memory, 0, GAME_STATE, &mut rows, &mut arena);
    assert_eq!(first.outcome, Outcome::Rows { len: total });
    assert_eq!(first.required_bytes, total * 7);
    collector_primitives::table_capture::grow_capacity(&mut row_capacity, total);
    collector_primitives::table_capture::grow_capacity(&mut byte_capacity, first.required_bytes);
    let mut rows = vec![active_ability_record::Row::default(); row_capacity];
    let mut arena = vec![0; byte_capacity];
    engine_native_memory::read_counts::ReadCounts::take_current();
    let second = walk_abilities(
        &engine_native_memory::read_counts::CountedMemory::new(memory),
        0,
        GAME_STATE,
        &mut rows,
        &mut arena,
    );
    let with_records = engine_native_memory::read_counts::ReadCounts::take_current();
    assert_eq!(second.outcome, Outcome::Rows { len: total });
    assert_eq!(
        (second.bytes_len, second.required_bytes),
        (total * 7, total * 7)
    );
    for (index, row) in rows[..total].iter().enumerate() {
        assert_eq!((row.country, row.ordinal), (index as u32 + 1, 0));
        assert_eq!((row.token_start, row.token_len), (index * 7, 7));
        assert_eq!(&arena[row.token_start..row.token_start + 7], b"ability");
    }
    for slot in 1..=COUNTRIES {
        let country = COUNTRY0 + (slot as usize - 1) * STRIDE;
        header(&mut bytes, country + ccountry::ACTIVE_ABILITIES, 0, 0);
    }
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let empty = walk_abilities(
        &engine_native_memory::read_counts::CountedMemory::new(memory),
        0,
        GAME_STATE,
        &mut rows,
        &mut arena,
    );
    let countries_only = engine_native_memory::read_counts::ReadCounts::take_current();
    assert_eq!(empty.outcome, Outcome::Rows { len: 0 });
    let calls =
        |counts: engine_native_memory::read_counts::ReadCounts| counts.copy_calls + counts.scattered_calls;
    let countries = u64::from(COUNTRIES);
    assert_eq!(calls(countries_only), 1 + 7 * countries);
    assert_eq!(calls(with_records) - calls(countries_only), 3 * countries);
}

#[cfg(test)]
fn small_capacities() -> Capacities {
    Capacities {
        rows: [2; N],
        bytes: [16; N],
    }
}

#[test]
fn ability_conversion_retains_presence_native_widths_and_literal_bytes() {
    let _globals = crate::extended::characters::test_globals();
    let native = active_ability_record::Row {
        country: u32::MAX,
        ordinal: u32::MAX,
        scope_country: 0x8000_0000,
        token_start: 1,
        token_len: 2,
        caster: Some(leader_reference(u32::MAX)),
        strategic_region: Some(u32::MAX),
        division_count: i32::MIN,
        activation_hour: i32::MIN,
        phase: 0xff,
        allocate_cost: 0xfe,
        allocated_command_power: i64::MIN,
        duration_hours: i32::MAX,
        cooldown_hours: i32::MIN,
        target_kind: i32::MIN,
    };
    let replay = ability_row(&native, b"x\xff\x80");
    assert_eq!(replay.token, b"\xff\x80");
    assert_eq!(replay.caster, Some(0xffff_ffff_0000_1269));
    assert_eq!(replay.strategic_region, Some(u32::MAX));
    assert_eq!(replay.division_count, i32::MIN);
    assert_eq!(replay.allocated_command_power, i64::MIN);
    assert_eq!(replay.phase, 0xff);
    assert_eq!(replay.allocate_cost, 0xfe);
    assert_eq!(replay.key(), u64::MAX as u128);
    let absent = ability_row(
        &active_ability_record::Row {
            caster: None,
            strategic_region: None,
            division_count: 1,
            allocated_command_power: -1,
            ..native
        },
        b"x\xff\x80",
    );
    assert_eq!(absent.caster, None);
    assert_eq!(absent.strategic_region, None);
    assert_eq!(
        (absent.division_count, absent.allocated_command_power),
        (1, -1)
    );
}

#[test]
fn conversion_rejects_bad_ranges_and_duplicate_keys() {
    let _globals = crate::extended::characters::test_globals();
    let mut captured = Captured::with_capacities(&small_capacities());
    captured.characters.rows.rows[0].id = u32::MAX;
    captured.characters.rows.rows[1] = captured.characters.rows.rows[0];
    captured.characters.rows.outcome = Outcome::Rows { len: 2 };
    captured.leaders.rows.rows[0].character = u32::MAX;
    captured.leaders.rows.rows[0].ideology = i32::MIN;
    captured.leaders.rows.rows[1] = captured.leaders.rows.rows[0];
    captured.leaders.rows.outcome = Outcome::Rows { len: 2 };
    captured.advisors.rows.rows[0].character = u32::MAX;
    captured.advisors.rows.rows[1] = captured.advisors.rows.rows[0];
    captured.advisors.rows.outcome = Outcome::Rows { len: 2 };
    let views = captured.tables();
    for view in &views[..3] {
        assert!(matches!(view, TableView::Unavailable { .. }));
    }
}

const COST_CHARACTERS: usize = 32;
const COST_LEADER_STEP: usize = 7;
const COST_ADVISORS_PER: usize = 2;
const COST_UNIT_STEP: usize = 11;
const COST_TRAITS: u32 = 2;
const COST_EXPERIENCE: u32 = 15;
const COST_LITERAL: &[u8] = b"seventeen_bytes__";

const COST_MANAGER: usize = 0x1000;
const COST_ROSTER: usize = 0x2000;
const COST_CHARACTER: usize = 0x4000;
const COST_LEADER_HEAD: usize = 0x8000;
const COST_ADVISOR_HEAD: usize = 0x9000;
const COST_LEADER_NODE: usize = 0xa000;
const COST_ADVISOR_NODE: usize = 0xb000;
const COST_LEADER_ROLE: usize = 0xd000;
const COST_LEADER_ROLE_STRIDE: usize = 0x200;
const COST_ADVISOR_ROLE: usize = 0x12000;
const COST_ADVISOR_ROLE_STRIDE: usize = 0x400;
const COST_UNIT: usize = 0x24000;
const COST_DEFINITION: usize = 0x28000;
const COST_TRAIT_ARRAY: usize = 0x2c000;
const COST_EXPERIENCE_ARRAY: usize = 0x2d000;
const COST_HEAP: usize = 0x2e000;

struct CostHeap {
    next: usize,
}

impl CostHeap {
    fn write(&mut self, bytes: &mut [u8], header: usize) {
        let body = self.next;
        self.next += 32;
        put(bytes, header, ((ADDRESS + body) as u64).to_le_bytes());
        put(
            bytes,
            header + 16,
            (COST_LITERAL.len() as u64).to_le_bytes(),
        );
        put(
            bytes,
            header + 24,
            (COST_LITERAL.len() as u64).to_le_bytes(),
        );
        bytes[body..body + COST_LITERAL.len()].copy_from_slice(COST_LITERAL);
        bytes[body + COST_LITERAL.len()] = 0;
    }
}

fn cost_tree(bytes: &mut [u8], field: usize, head: usize, node: usize, stride: usize, count: u32) {
    pointer(bytes, field, head);
    put(bytes, field + 8, u64::from(count).to_le_bytes());
    bytes[head + 0x19] = 1;
    if count == 0 {
        for link in [0, 8, 16] {
            pointer(bytes, head + link, head);
        }
        return;
    }
    let last = node + (count as usize - 1) * stride;
    pointer(bytes, head, node);
    pointer(bytes, head + 8, node);
    pointer(bytes, head + 16, last);
    for index in 0..count as usize {
        let current = node + index * stride;
        pointer(bytes, current, head);
        pointer(
            bytes,
            current + 8,
            if index == 0 { head } else { current - stride },
        );
        pointer(
            bytes,
            current + 16,
            if index + 1 == count as usize {
                head
            } else {
                current + stride
            },
        );
    }
}

pub fn cost_fixture() -> Vec<u8> {
    use engine_native_parts::character_advisor_node;
    use engine_native_politics::character_leader_node;
    let mut bytes = vec![0; 0x32000];
    let mut heap = CostHeap { next: COST_HEAP };
    pointer(&mut bytes, cgame_state::CHARACTER_MANAGER, COST_MANAGER);
    put(
        &mut bytes,
        COST_MANAGER,
        ((IMAGE + ccharacter_manager::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    array(
        &mut bytes,
        COST_MANAGER + ccharacter_manager::HISTORICAL_CHARACTERS,
        COST_ROSTER,
        COST_CHARACTERS as u32,
    );
    for definition in 0..4 {
        let at = COST_DEFINITION + definition * 0x1000;
        put(
            &mut bytes,
            at,
            ((IMAGE + cunit_leader_trait::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            at + cunit_leader_trait::TOKEN_ID,
            (definition as i32).to_le_bytes(),
        );
        put(
            &mut bytes,
            at + cunit_leader_trait::ORDINAL,
            (definition as i32).to_le_bytes(),
        );
        heap.write(&mut bytes, at + cunit_leader_trait::TOKEN);
    }
    for index in 0..COST_CHARACTERS {
        let character = COST_CHARACTER + index * 0x100;
        pointer(&mut bytes, COST_ROSTER + index * 8, character);
        put(
            &mut bytes,
            character,
            ((IMAGE + ccharacter::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            character + ccharacter::TYPE,
            ccharacter::REFERENCE_TYPE.to_le_bytes(),
        );
        put(
            &mut bytes,
            character + ccharacter::ID,
            (index as u32 + 1).to_le_bytes(),
        );
        put(
            &mut bytes,
            character + ccharacter::COUNTRY,
            (index as u32 % 7 + 1).to_le_bytes(),
        );
        heap.write(&mut bytes, character + ccharacter::NAME);
        heap.write(&mut bytes, character + ccharacter::TOKEN);
        let leaders = u32::from(index % COST_LEADER_STEP == 0);
        cost_tree(
            &mut bytes,
            character + ccharacter::LEADER_MAP_HEAD,
            COST_LEADER_HEAD + index * 0x40,
            COST_LEADER_NODE + index * 0x40,
            character_leader_node::SIZE,
            leaders,
        );
        if leaders != 0 {
            let node = COST_LEADER_NODE + index * 0x40;
            let role = COST_LEADER_ROLE + index * COST_LEADER_ROLE_STRIDE;
            put(
                &mut bytes,
                node + character_leader_node::IDEOLOGY,
                (index as i32).to_le_bytes(),
            );
            pointer(&mut bytes, node + character_leader_node::LEADER, role);
            put(
                &mut bytes,
                role,
                ((IMAGE + engine_native_parts::ccountry_leader_layout::VTABLE_RVA.0) as u64).to_le_bytes(),
            );
            pointer(&mut bytes, role + engine_native_parts::ccountry_leader_layout::CHARACTER, character);
        }
        let advisors = if index % 3 == 1 {
            COST_ADVISORS_PER as u32
        } else {
            0
        };
        cost_tree(
            &mut bytes,
            character + ccharacter::ADVISOR_MAP_HEAD,
            COST_ADVISOR_HEAD + index * 0x40,
            COST_ADVISOR_NODE + index * 0x100,
            character_advisor_node::SIZE,
            advisors,
        );
        for advisor in 0..advisors as usize {
            let node = COST_ADVISOR_NODE + index * 0x100 + advisor * character_advisor_node::SIZE;
            let role = COST_ADVISOR_ROLE
                + (index * COST_ADVISORS_PER + advisor) * COST_ADVISOR_ROLE_STRIDE;
            put(
                &mut bytes,
                node + character_advisor_node::KEY_HASH,
                (advisor as u32).to_le_bytes(),
            );
            heap.write(&mut bytes, node + character_advisor_node::KEY);
            pointer(&mut bytes, node + character_advisor_node::ADVISOR, role);
            put(
                &mut bytes,
                role,
                ((IMAGE + cadvisor::VTABLE_RVA.0) as u64).to_le_bytes(),
            );
            pointer(&mut bytes, role + cadvisor::CHARACTER, character);
            heap.write(&mut bytes, role + cadvisor::IDEA_TOKEN);
            heap.write(&mut bytes, role + cadvisor::SLOT);
        }
        if index % COST_UNIT_STEP != 2 {
            continue;
        }
        let slot = index / COST_UNIT_STEP;
        let unit = COST_UNIT + slot * 0x1000;
        pointer(&mut bytes, character + ccharacter::UNIT_LEADER, unit);
        put(
            &mut bytes,
            unit,
            ((IMAGE + cunit_leader::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::TYPE,
            cunit_leader::REFERENCE_TYPE.to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::ID,
            (index as u32 + 1).to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::CHARACTER_TYPE,
            ccharacter::REFERENCE_TYPE.to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::CHARACTER_ID,
            (index as u32 + 1).to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::EXPERIENCE,
            (index as i64).to_le_bytes(),
        );
        heap.write(&mut bytes, unit + cunit_leader::TOKEN);
        heap.write(&mut bytes, unit + cunit_leader::NAME);
        let traits = COST_TRAIT_ARRAY + slot * 0x100;
        array(
            &mut bytes,
            unit + cunit_leader::TRAIT_DATA,
            traits,
            COST_TRAITS,
        );
        for entry in 0..COST_TRAITS as usize {
            pointer(
                &mut bytes,
                traits + entry * 8,
                COST_DEFINITION + (entry % 4) * 0x1000,
            );
        }
        let experience = COST_EXPERIENCE_ARRAY + slot * 0x400;
        array(
            &mut bytes,
            unit + cunit_leader::TRAIT_EXPERIENCE_DATA,
            experience,
            COST_EXPERIENCE,
        );
        for entry in 0..COST_EXPERIENCE as usize {
            pointer(
                &mut bytes,
                experience + entry * 16,
                COST_DEFINITION + (entry % 4) * 0x1000,
            );
            put(
                &mut bytes,
                experience + entry * 16 + 8,
                (entry as i64).to_le_bytes(),
            );
        }
    }
    bytes
}




#[cfg(test)]
fn split_capacities() -> Capacities {
    Capacities {
        rows: [4096; N],
        bytes: [131_072; N],
    }
}

#[test]
fn a_manager_character_with_no_country_and_no_name_is_recorded_in_its_roster_position() {
    let _globals = crate::extended::characters::test_globals();
    use super::characters_test_kit as kit;
    let mut bytes = kit::mapped_fixture();
    put(
        &mut bytes,
        CHARACTERS[0] + ccharacter::COUNTRY,
        0_u32.to_le_bytes(),
    );
    literal(&mut bytes, CHARACTERS[0] + ccharacter::TOKEN, b"");
    let capacities = split_capacities();
    let direct = kit::direct(&kit::memory(&bytes), &capacities);
    assert_eq!(direct.characters.rows.outcome, Outcome::Rows { len: 3 });
    let rows = &direct.characters.rows.rows[..3];
    assert_eq!(
        (rows[0].id, rows[0].country, rows[0].token_len),
        (u32::MAX, 0, 0)
    );
    assert_eq!(
        rows.iter()
            .map(|row| (row.roster, row.ordinal))
            .collect::<Vec<_>>(),
        [(0, 0), (0, 1), (0, 2)]
    );
    assert_eq!(rows[1].country, 2);
    assert_eq!(direct.advisors.rows.outcome, Outcome::Rows { len: 1 });
    let advisor = &direct.advisors.rows.rows[0];
    assert_eq!((advisor.character, advisor.country), (u32::MAX, 0));
    let (split, _, _) = kit::split(&kit::memory(&bytes), &capacities);
    kit::assert_matches_direct(&split, &direct);
}

#[test]
fn operative_codenames_match_raw_and_typed_capture_with_heap_faults_and_growth() {
    let _globals = crate::extended::characters::test_globals();
    use super::characters_test_kit as kit;
    use engine_native::cname_group_member as naming;
    let mut bytes = kit::mapped_fixture();
    put(
        &mut bytes,
        0x2300 + ccharacter::UNIT_LEADER,
        0_u64.to_le_bytes(),
    );
    let group = b"long-operative-group-key";
    let custom = b"player-operative-rename";
    for (index, unit) in UNITS.into_iter().enumerate() {
        put(
            &mut bytes,
            unit,
            ((IMAGE + engine_native_parts::coperative_leader_layout::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            unit + cunit_leader::CATEGORY,
            3_i32.to_le_bytes(),
        );
        let member = unit + engine_native_parts::coperative_leader_layout::CODENAME;
        bytes[member..member + naming::INPUT_SPAN].fill(0);
        put(
            &mut bytes,
            member,
            ((IMAGE + naming::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(&mut bytes, member + naming::TYPE, 2_i32.to_le_bytes());
        put(
            &mut bytes,
            member + naming::ORDER,
            (index as i32 - 1).to_le_bytes(),
        );
        bytes[member + naming::FLAG_A] = 1;
        for (offset, payload, value) in [
            (
                naming::FIRST_NAME_TEXT,
                0x8a00 + index * 0x100,
                group.as_slice(),
            ),
            (
                naming::OVERRIDE_NAME,
                0x8a40 + index * 0x100,
                custom.as_slice(),
            ),
        ] {
            pointer(&mut bytes, member + offset, payload);
            put(
                &mut bytes,
                member + offset + 16,
                (value.len() as u64).to_le_bytes(),
            );
            put(
                &mut bytes,
                member + offset + 24,
                (value.len() as u64).to_le_bytes(),
            );
            bytes[payload..payload + value.len()].copy_from_slice(value);
        }
    }
    let capacities = split_capacities();
    let direct = kit::direct(&kit::memory(&bytes), &capacities);
    assert_eq!(direct.units.rows.outcome, Outcome::Rows { len: 2 });
    let (split, _, _) = kit::split(&kit::memory(&bytes), &capacities);
    kit::assert_matches_direct(&split, &direct);
    for (index, row) in direct.units.rows.rows[..2].iter().enumerate() {
        let captured = leader_row(row, &direct.units.bytes.first);
        let name = captured
            .codename
            .require("UnitLeaders.codename")
            .unwrap()
            .as_ref()
            .unwrap();
        assert_eq!(name.group.as_slice(), group.as_slice());
        assert_eq!(name.custom.as_slice(), custom.as_slice());
        assert_eq!(name.order, index as i32 - 1);
    }
    let mut small = capacities;
    small.bytes[3] = 24;
    let (mut split, _, _) = kit::split(&kit::memory(&bytes), &small);
    kit::assert_matches_direct(&split, &kit::direct(&kit::memory(&bytes), &small));
    assert_eq!(split.units.rows.outcome, Outcome::Rows { len: 2 });
    for (index, row) in split.units.rows.rows[..2].iter().enumerate() {
        assert_eq!(row.codename_reason, None);
        let captured = leader_row(row, &split.units.bytes.first);
        let name = captured
            .codename
            .require("UnitLeaders.codename")
            .unwrap()
            .as_ref()
            .unwrap();
        assert_eq!(name.group.as_slice(), group.as_slice());
        assert_eq!(name.custom.as_slice(), custom.as_slice());
        assert_eq!(name.order, index as i32 - 1);
    }
    assert_eq!(
        leader_row(&split.units.rows.rows[1], &split.units.bytes.first).inherited_text_a,
        b"saved2"
    );
    split.grow(&mut small);
    assert!(small.bytes[3] >= 12 + group.len() + custom.len());
    for fault in [
        UNITS[0] + engine_native_parts::coperative_leader_layout::CODENAME,
        0x8a00,
        0x8a00 + group.len(),
        0x8a40 + custom.len(),
    ] {
        let source = WaveMemory::new(&bytes, Some(ADDRESS + fault));
        let (split, _, _) = kit::split(&source, &capacities);
        let source = WaveMemory::new(&bytes, Some(ADDRESS + fault));
        let direct = kit::direct(&source, &capacities);
        kit::assert_matches_direct(&split, &direct);
        assert_eq!(direct.units.rows.outcome, Outcome::Rows { len: 2 });
        assert!(direct.units.rows.rows[0].codename_reason.is_some());
        assert!(direct.units.rows.rows[1].codename.is_some());
        assert!(matches!(direct.traits.rows.outcome, Outcome::Rows { .. }));
    }
    put(
        &mut bytes,
        UNITS[0] + engine_native_parts::coperative_leader_layout::CODENAME + naming::TYPE,
        1_i32.to_le_bytes(),
    );
    let (split, _, _) = kit::split(&kit::memory(&bytes), &capacities);
    let direct = kit::direct(&kit::memory(&bytes), &capacities);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(direct.units.rows.outcome, Outcome::Rows { len: 2 });
    assert_eq!(
        direct.units.rows.rows[0].codename_reason,
        Some("operative codename member is not type two")
    );
}

#[test]
fn shared_skills_keep_current_rows_native_costs_and_recycled_freshness() {
    let _globals = crate::extended::characters::test_globals();
    use super::characters_test_kit as kit;
    let mut bytes = kit::mapped_fixture();
    pointer(&mut bytes, UNITS[1] + cunit_leader::SKILL, kit::SKILL0);
    let capacities = split_capacities();
    let context = CharactersCopyContext {
        force_full: false,
        base: IMAGE,
        game_state: ADDRESS,
        active: [true; N],
    };
    let mut job = small_wave_job();
    for level in [-7_i32, 9] {
        put(
            &mut bytes,
            kit::SKILL0 + cunit_leader_skill::LEVEL,
            level.to_le_bytes(),
        );
        let source = engine_native_memory::memory::CountedMemory::new(WaveMemory::new(&bytes, None));
        let report = copy_characters(&source, context, &mut job, Roles::Independent);
        assert!(report.raw_ok);
        let skill = ADDRESS + kit::SKILL0;
        for (address, len) in [
            (skill, 8),
            (skill + cunit_leader_skill::VALID, 1),
            (skill + cunit_leader_skill::LEVEL, 12),
        ] {
            assert_eq!(
                source
                    .0
                    .reads
                    .borrow()
                    .iter()
                    .filter(|&&key| key == (address, len))
                    .count(),
                1
            );
            assert_eq!(
                job.log
                    .spans
                    .iter()
                    .filter(|span| span.addr == address && span.len as usize == len)
                    .count(),
                2
            );
        }
        let mut decoded = Captured::with_capacities(&capacities);
        decoded.decode_characters_payload(IMAGE, &job, &mut [0; N]);
        kit::assert_matches_direct(&decoded, &kit::direct(&kit::memory(&bytes), &capacities));
        assert_eq!(decoded.units.rows.rows[0].native.skill_level, level);
        assert_eq!(decoded.units.rows.rows[1].native.skill_level, level);
    }
    for offset in [0, cunit_leader_skill::VALID, cunit_leader_skill::LEVEL] {
        let source = WaveMemory::new(&bytes, Some(ADDRESS + kit::SKILL0 + offset));
        let report = copy_characters(&source, context, &mut job, Roles::Independent);
        assert!(report.raw_ok);
        assert!(job.skills.iter().all(|skill| skill.pointer == 0));
        let mut decoded = Captured::with_capacities(&capacities);
        decoded.decode_characters_payload(IMAGE, &job, &mut [0; N]);
        kit::assert_matches_direct(&decoded, &kit::direct(&source, &capacities));
    }
}

#[test]
fn split_copy_matches_direct_walk_with_skills_kinds_and_heap_names() {
    let _globals = crate::extended::characters::test_globals();
    use super::characters_test_kit as kit;
    let bytes = kit::mapped_fixture();
    let memory = kit::memory(&bytes);
    let capacities = split_capacities();
    let direct = kit::direct(&memory, &capacities);
    let (split, report, _) = kit::split(&memory, &capacities);
    assert!(report.raw_ok);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(split.leaders.rows.outcome, Outcome::Rows { len: 1 });
    assert_eq!(split.leaders.rows.rows[0].ideology, 7);
    assert_eq!(split.advisors.rows.outcome, Outcome::Rows { len: 1 });
    let advisor = &split.advisors.rows.rows[0];
    assert_eq!(
        &split.advisors.bytes.first[advisor.key_start..advisor.key_start + advisor.key_len],
        b"twenty-byte-advisor!"
    );
    let units = &split.units.rows.rows;
    assert_eq!(units[0].native.skill_status, 2);
    assert_eq!(units[0].native.skill_level, 3);
    assert_eq!(units[0].native.skill_required_experience, 100);
    assert_eq!(units[0].native.skill_category, 5);
    assert_eq!(units[1].native.kind, cunit_leader::KIND_ARMY);
    assert_eq!(units[1].native.components, [11, 22, 33, 44]);
    assert_eq!(units[2].native.kind, cunit_leader::KIND_NAVY);
    assert_eq!(units[2].native.components, [51, 52, 53, 54]);
    let character = &split.characters.rows.rows[2];
    assert_eq!(
        &split.characters.bytes.first
            [character.name_start..character.name_start + character.name_len],
        b"heap-named-character!"
    );
}

#[test]
fn army_formation_suffix_is_fresh_in_prepared_copy_and_preserves_prefix_on_fault() {
    let _globals = crate::extended::characters::test_globals();
    use super::characters_test_kit as kit;
    let mut bytes = kit::mapped_fixture();
    let capacities = split_capacities();
    let active = [true, false, false, true, false, true];
    let context = CharactersCopyContext {
        force_full: false,
        base: IMAGE,
        game_state: ADDRESS,
        active,
    };
    let mut job = CharactersJob::new_part(0);
    let field = UNITS[1] + carmy_leader::FORMATION_REFERENCE;
    put(
        &mut bytes,
        UNITS[1] + carmy_leader::DEPLOYMENT_COMMAND_POWER_COST,
        1_500_000_i64.to_le_bytes(),
    );
    for (reference, blocked) in [
        (0, false),
        (0, false),
        ((7 << 32) | 53, false),
        (u64::MAX, false),
        (53, true),
        ((9 << 32) | 53, false),
    ] {
        put(&mut bytes, field, reference.to_le_bytes());
        let source = WaveMemory::new(&bytes, blocked.then_some(ADDRESS + field));
        let report = copy_characters(&source, context, &mut job, Roles::Independent);
        assert!(
            report.raw_ok,
            "a formation suffix cannot withhold the old prefix"
        );
        let mut decoded = Captured::with_capacities(&capacities);
        decoded.decode_characters_payload(IMAGE, &job, &mut [0; N]);
        let direct = kit::direct(
            &WaveMemory::new(&bytes, blocked.then_some(ADDRESS + field)),
            &capacities,
        );
        assert_eq!(decoded.units.rows.outcome, Outcome::Rows { len: 3 });
        assert_eq!(
            decoded.characters.rows.outcome,
            direct.characters.rows.outcome
        );
        assert_eq!(&decoded.units.rows.rows[..3], &direct.units.rows.rows[..3]);
        let row = &decoded.units.rows.rows[1];
        assert_eq!(row.formation_reference, (!blocked).then_some(reference));
        assert_eq!(row.formation_reason.is_some(), blocked);
        assert_eq!(
            row.deployment_command_power,
            Some(1_500_000),
            "the command power the army paid for its headquarters is read in the same copy"
        );
        assert_eq!(
            leader_row(row, &decoded.units.bytes.first).deployment_command_power,
            replay_data::rows::Recorded::Value(Some(1_500_000))
        );
        assert_eq!(decoded.units.rows.rows[2].deployment_command_power, None, "an admiral has none");
        assert_eq!(row.native.components, [11, 22, 33, 44]);
        assert_eq!(
            leader_row(row, &decoded.units.bytes.first).inherited_text_a,
            b"saved2"
        );
        assert_eq!(
            leader_row(row, &decoded.units.bytes.first).formation_reference,
            replay_data::rows::Recorded::Value((!blocked).then_some(reference))
        );
        let reads = source.reads.borrow();
        assert_eq!(
            reads
                .iter()
                .filter(|&&(at, len)| at == ADDRESS + field && len == 8)
                .count(),
            1
        );
        let suffix = reads
            .iter()
            .position(|&(at, len)| at == ADDRESS + field && len == 8)
            .unwrap();
        let later_prefix = reads
            .iter()
            .position(|&(at, len)| {
                let header = ADDRESS + kit::UNIT2 + cunit_leader::NAME;
                at <= header && at + len >= header + 32
            })
            .unwrap();
        assert!(later_prefix < suffix);
        drop(reads);
        decoded.remember_templates(&mut job);
        job.prepare_read_plans();
        job.clear();
    }
    put(
        &mut bytes,
        UNITS[1] + cunit_leader::CATEGORY,
        (-1_i32).to_le_bytes(),
    );
    let source = WaveMemory::new(&bytes, Some(ADDRESS + field));
    assert!(copy_characters(&source, context, &mut job, Roles::Independent).raw_ok);
    let mut decoded = Captured::with_capacities(&capacities);
    decoded.decode_characters_payload(IMAGE, &job, &mut [0; N]);
    assert_eq!(decoded.units.rows.rows[1].formation_reference, None);
    assert_eq!(decoded.units.rows.rows[1].formation_reason, None);
    assert_eq!(decoded.units.rows.rows[1].deployment_command_power, None);
    assert!(
        !source
            .reads
            .borrow()
            .iter()
            .any(|&(at, _)| at == ADDRESS + field)
    );
}







#[cfg(test)]
fn serial_family_reference(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    family: Family<'_>,
) -> [ReadResult; N] {
    let Family {
        mut characters,
        mut leaders,
        mut advisors,
        mut units,
        mut traits,
        training,
    } = family;
    let result = (|| {
        let roster = ccharacter_manager::Roster::read(memory, base, game_state)?;
        let mut cursor = roster.cursor();
        loop {
            if !characters.active()
                && !leaders.active()
                && !advisors.active()
                && !units.active()
                && !traits.active()
            {
                break;
            }
            let Some(view) = cursor.next(
                memory,
                [
                    characters.active(),
                    leaders.active(),
                    units.active() || traits.active(),
                    advisors.active(),
                ],
            )?
            else {
                break;
            };
            let (character_pointer, character_id) = view.reference();
            match view.entry() {
                Ok(character) => {
                    characters.append(
                        |rows, bytes| {
                            ccharacter::walk_entry(&view, base, character, |_| None, rows, bytes)
                                .into()
                        },
                        |row, offset| {
                            relocate(&mut row.name_start, offset)
                                && relocate(&mut row.token_start, offset)
                                && relocate(&mut row.template_file_start, offset)
                        },
                    );
                    leaders.append(
                        |rows, _| {
                            ReadResult::rows(ccountry_leader::walk_entry(
                                &view, base, character, rows,
                            ))
                        },
                        |_, _| true,
                    );
                    advisors.append(
                        |rows, bytes| {
                            cadvisor::walk_prefix_entry(&view, base, character, rows, bytes).into()
                        },
                        |row, offset| {
                            relocate(&mut row.key_start, offset)
                                && relocate(&mut row.idea_start, offset)
                                && relocate(&mut row.slot_start, offset)
                                && relocate(&mut row.modifier_start, offset)
                        },
                    );
                }
                Err(reason) => {
                    characters.fail(reason);
                    leaders.fail(reason);
                    advisors.fail(reason);
                }
            }
            if !units.active() && !traits.active() {
                continue;
            }
            let pointer = character_pointer
                .checked_add(ccharacter::UNIT_LEADER)
                .and_then(|address| read::<u64>(&view, address))
                .and_then(|pointer| usize::try_from(pointer).ok());
            let Some(pointer) = pointer else {
                units.fail("character unit leader pointer unreadable");
                traits.fail("character unit leader pointer unreadable");
                continue;
            };
            if pointer == 0 {
                continue;
            }
            let previous_len = units.len;
            units.append(
                |rows, at, bytes, from| {
                    read_unit_selected(memory, base, pointer, character_pointer, character_id, bytes, from, training)
                        .and_then(|read| read.store(rows, at))
                },
                |row, offset| {
                    relocate(&mut row.text_a_start, offset)
                        && relocate(&mut row.text_b_start, offset)
                        && row.visible_origin.as_mut().is_none_or(|((start, _), _)| relocate(start, offset))
                        && relocate(&mut row.training.0, offset)
                        && relocate(&mut row.training_factors.0, offset)
                },
            );
            let identity = if traits.active() {
                Some(if units.len > previous_len {
                    Ok(units.rows[previous_len].native.id)
                } else {
                    unit_identity(memory, pointer, character_id)
                })
            } else {
                None
            };
            match identity {
                Some(Ok(id)) => {
                    traits.append(
                        |rows, bytes| {
                            cunit_leader::walk_traits(memory, base, pointer, id, rows, bytes).into()
                        },
                        |row, offset| relocate(&mut row.token_start, offset),
                    );
                }
                Some(Err(reason)) => traits.fail(reason),
                None => {}
            }
        }
        Ok::<_, &'static str>(())
    })();
    if let Err(reason) = result {
        characters.fail(reason);
        leaders.fail(reason);
        advisors.fail(reason);
        units.fail(reason);
        traits.fail(reason);
    }
    advisors.append_tooltips(memory, 0, advisors.len);
    [
        characters.result(),
        leaders.result(),
        advisors.result(),
        units.result(),
        traits.result(),
        units.result(),
    ]
}

#[cfg(test)]
pub(super) struct WaveMemory<'a> {
    bytes: &'a [u8],
    blocked: Option<usize>,
    changing: Option<(usize, usize)>,
    sequence: Cell<u8>,
    fail_sequence: Option<u8>,
    pub(super) reads: std::cell::RefCell<Vec<(usize, usize)>>,
}

#[cfg(test)]
impl<'a> WaveMemory<'a> {
    #[cfg(test)]
    pub(super) fn new(bytes: &'a [u8], blocked: Option<usize>) -> Self {
        Self {
            bytes,
            blocked,
            changing: None,
            sequence: Cell::new(0),
            fail_sequence: None,
            reads: std::cell::RefCell::new(Vec::new()),
        }
    }
}

#[cfg(test)]
impl Memory for WaveMemory<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, output.len()));
        if self
            .blocked
            .is_some_and(|at| address <= at && at - address < output.len())
        {
            let prefix = output.len().min(3);
            output[..prefix].fill(0xfe);
            return false;
        }
        if !(SliceMemory {
            base: ADDRESS,
            bytes: self.bytes,
        })
        .copy(address, output)
        {
            return false;
        }
        if self.changing == Some((address, output.len())) {
            self.sequence.set(self.sequence.get().wrapping_add(1));
            if self.fail_sequence == Some(self.sequence.get()) {
                output[0] = 0xfe;
                return false;
            }
            output[0] = b'A' + self.sequence.get() % 26;
        }
        true
    }
}

#[cfg(test)]
fn serial_family_capture(memory: &impl Memory, capacities: &Capacities) -> Captured {
    let mut captured = Captured::with_capacities(capacities);
    let results = serial_family_reference(memory, IMAGE, ADDRESS, captured.family());
    captured.characters.primary(results[0]);
    captured.leaders.primary(results[1]);
    captured.advisors.primary(results[2]);
    captured.units.primary(results[3]);
    captured.traits.primary(results[4]);
    captured
}

#[cfg(test)]
fn small_wave_job() -> CharactersJob {
    CharactersJob {
        log: collector_raw::raw::RawLog::new(8192, 262_144),
        appended_roles: Vec::with_capacity(1024),
        game_state: 0,
        active: [true; N],
        traits: TraitCapture::with_test_capacities(4096, 4096, 4096, 1 << 20),
        advisor_demand: AdvisorDemand::default(),
        skills: [SkillCopy::default(); 32],
        ..Default::default()
    }
}

#[cfg(test)]
fn wave_split_once(memory: &impl Memory, capacities: &Capacities) -> Captured {
    let mut job = small_wave_job();
    copy_pass(
        memory,
        CharactersCopyContext {
            force_full: false,
            base: IMAGE,
            game_state: ADDRESS,
            active: [true; N],
        },
        &mut job,
        None,
    );
    assert!(!job.overflowed());
    let mut captured = Captured::with_capacities(capacities);
    captured.decode_characters_payload(IMAGE, &job, &mut [0; N]);
    captured
}

#[cfg(test)]
fn assert_wave_rows(left: &Captured, right: &Captured) {
    characters_test_kit::assert_matches_direct(left, right);
    fn written<R: PartialEq + Default + std::fmt::Debug>(name: &str, left: &[R], right: &[R]) {
        let len = left.len().min(right.len());
        assert_eq!(left[..len], right[..len], "{name} rows");
        let blank = R::default();
        assert!(
            left[len..].iter().chain(&right[len..]).all(|row| *row == blank),
            "{name} rows past the shorter pool"
        );
    }
    written(
        "characters",
        &left.characters.rows.rows,
        &right.characters.rows.rows,
    );
    written("leaders", &left.leaders.rows.rows, &right.leaders.rows.rows);
    written(
        "advisors",
        &left.advisors.rows.rows,
        &right.advisors.rows.rows,
    );
    written("units", &left.units.rows.rows, &right.units.rows.rows);
    written("traits", &left.traits.rows.rows, &right.traits.rows.rows);
}


#[test]
fn character_page_wave_preserves_alias_cursors_and_current_values() {
    let _globals = crate::extended::characters::test_globals();
    let full = Capacities {
        rows: [64; N],
        bytes: [8192; N],
    };
    let mut bytes = fixture();
    let alias = ADDRESS + CHARACTERS[1] + ccharacter::NAME;
    pointer(
        &mut bytes,
        CHARACTERS[0] + ccharacter::NAME,
        CHARACTERS[1] + ccharacter::NAME,
    );
    put(
        &mut bytes,
        CHARACTERS[0] + ccharacter::NAME + 16,
        64_u64.to_le_bytes(),
    );
    put(
        &mut bytes,
        CHARACTERS[0] + ccharacter::NAME + 24,
        64_u64.to_le_bytes(),
    );
    put(
        &mut bytes,
        CHARACTERS[1] + ccharacter::COUNTRY,
        0_u32.to_le_bytes(),
    );
    let mut native = WaveMemory::new(&bytes, None);
    native.changing = Some((alias, 64));
    let mut raw = WaveMemory::new(&bytes, None);
    raw.changing = Some((alias, 64));
    let direct = characters_test_kit::direct(&native, &full);
    let split = wave_split_once(&raw, &full);
    assert_wave_rows(&split, &direct);
    assert_eq!(native.sequence.get(), 2);
    assert_eq!(raw.sequence.get(), 2);
    assert_eq!(direct.characters.rows.outcome, Outcome::Rows { len: 2 });
    let rows = &direct.characters.rows.rows;
    assert_eq!(direct.characters.bytes.first[rows[0].name_start], b'C');
    assert_eq!(direct.characters.bytes.first[rows[1].name_start], b'B');

    let mut serial_memory = WaveMemory::new(&bytes, None);
    serial_memory.changing = Some((alias, 64));
    let serial = serial_family_capture(&serial_memory, &full);
    assert_eq!(
        serial.characters.bytes.first[serial.characters.rows.rows[0].name_start],
        b'B'
    );
    assert_eq!(
        serial.characters.bytes.first[serial.characters.rows.rows[1].name_start],
        b'C'
    );
    for failure in [1, 2] {
        let mut native = WaveMemory::new(&bytes, None);
        native.changing = Some((alias, 64));
        native.fail_sequence = Some(failure);
        let mut raw = WaveMemory::new(&bytes, None);
        raw.changing = Some((alias, 64));
        raw.fail_sequence = Some(failure);
        let direct = characters_test_kit::direct(&native, &full);
        assert_wave_rows(&wave_split_once(&raw, &full), &direct);
        assert_eq!((native.sequence.get(), raw.sequence.get()), (2, 2));
    }

    let mut bytes = fixture();
    pointer(&mut bytes, ROSTER + 8, CHARACTERS[0]);
    array(
        &mut bytes,
        MANAGER + ccharacter_manager::DYNAMIC_CHARACTERS,
        0x2080,
        1,
    );
    pointer(&mut bytes, 0x2080, CHARACTERS[0]);
    let key = (ADDRESS + CHARACTERS[0] + ccharacter::NAME, 64);
    let mut native = WaveMemory::new(&bytes, None);
    native.changing = Some(key);
    let mut raw = WaveMemory::new(&bytes, None);
    raw.changing = Some(key);
    let direct = characters_test_kit::direct(&native, &full);
    assert_wave_rows(&wave_split_once(&raw, &full), &direct);
    assert_eq!((native.sequence.get(), raw.sequence.get()), (3, 3));
    assert_eq!(direct.characters.rows.rows[2].roster, 1);
    assert_eq!(direct.characters.rows.rows[2].ordinal, 0);

    let mut job = small_wave_job();
    let mut decoded = Captured::with_capacities(&full);
    for value in [b'x', b'y', b'z'] {
        bytes[CHARACTERS[0] + ccharacter::NAME] = value;
        copy_pass(
            &WaveMemory::new(&bytes, None),
            CharactersCopyContext {
                force_full: false,
                base: IMAGE,
                game_state: ADDRESS,
                active: [true; N],
            },
            &mut job,
            None,
        );
        assert!(!job.log.overflowed);
        decoded.decode_characters_payload(IMAGE, &job, &mut [0; N]);
        let current = characters_test_kit::direct(&WaveMemory::new(&bytes, None), &full);
        assert_wave_rows(&decoded, &current);
    }
}
