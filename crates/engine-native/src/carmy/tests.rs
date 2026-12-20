#[test]
fn experience_pending_conversion_reads_full_template_handle_and_null_absence() {
    use super::*;
    let mut bytes = fixture();
    let run =
        |bytes: &[u8]| pending_template(&engine_native_memory::memory::SliceMemory { base: 0, bytes }, 0, A1);
    p64(&mut bytes, A1 + PREVIOUS_TEMPLATE, 0);
    assert_eq!(run(&bytes), Ok(0));
    p64(&mut bytes, A1 + PREVIOUS_TEMPLATE, T1 as u64);
    p64(&mut bytes, T1 + 8, handle(u32::MAX, u32::MAX));
    assert_eq!(run(&bytes), Ok(u64::MAX));
    p64(&mut bytes, T1, 0);
    assert_eq!(run(&bytes), Err("division template vtable mismatch"));
}

#[test]
fn icon_inputs_keep_raw_byte_and_full_alternate_template_handle() {
    use super::*;
    let mut bytes = fixture();
    let source = crate::cequipment_variant::pool::DivisionSource {
        pointer: A1,
        division: handle(9, 9000),
        country: 3,
        template: handle(0, 52),
    };
    bytes[A1 + SEPARATE_COUNTER] = 255;
    p64(&mut bytes, A1 + FAKE_INTEL_TEMPLATE, T1 as u64);
    p64(&mut bytes, T1 + 8, handle(0xffff_ffff, 0));
    let run = |bytes: &[u8]| {
        read_icon_inputs(
            &engine_native_memory::memory::SliceMemory { base: 0, bytes },
            0,
            source,
            None,
        )
    };
    assert_eq!(
        run(&bytes),
        Ok(IconInputsRow {
            division: source.division,
            separate_counter: 255,
            alternate_template: handle(0xffff_ffff, 0),
        })
    );
    p64(&mut bytes, A1 + FAKE_INTEL_TEMPLATE, 0);
    assert_eq!(run(&bytes).unwrap().alternate_template, 0);
}

#[test]
fn icon_inputs_reject_stale_army_sources_and_bad_nonnull_templates() {
    use super::*;
    let source = crate::cequipment_variant::pool::DivisionSource {
        pointer: A1,
        division: handle(9, 9000),
        country: 3,
        template: handle(0, 52),
    };
    for (at, value, reason) in [
        (A1, 0, "army icon source identity changed"),
        (A1 + SECONDARY_BASE, 0, "army icon source identity changed"),
        (A1 + cunit::HANDLE, 0, "army icon source identity changed"),
        (
            A1 + cunit::ROSTER_OWNER,
            2,
            "army icon source identity changed",
        ),
        (T1, 0, "division template vtable mismatch"),
        (T1 + 8, 0, "non-null division template has null handle"),
    ] {
        let mut bytes = fixture();
        p64(&mut bytes, A1 + FAKE_INTEL_TEMPLATE, T1 as u64);
        p64(&mut bytes, at, value);
        assert_eq!(
            read_icon_inputs(
                &engine_native_memory::memory::SliceMemory {
                    base: 0,
                    bytes: &bytes
                },
                0,
                source,
                None
            ),
            Err(reason)
        );
    }
}

#[test]
fn icon_inputs_unreadable_byte_and_bad_pointer_never_become_zero() {
    use super::*;
    let mut bytes = fixture();
    let source = crate::cequipment_variant::pool::DivisionSource {
        pointer: A1,
        division: handle(9, 9000),
        country: 3,
        template: handle(0, 52),
    };
    assert_eq!(
        read_icon_inputs(
            &engine_native_memory::memory::SliceMemory {
                base: 0,
                bytes: &bytes[..A1 + SEPARATE_COUNTER]
            },
            0,
            source,
            None
        ),
        Err("army separate-counter byte unreadable")
    );
    p64(&mut bytes, A1 + FAKE_INTEL_TEMPLATE, u64::MAX);
    assert_eq!(
        read_icon_inputs(
            &engine_native_memory::memory::SliceMemory {
                base: 0,
                bytes: &bytes
            },
            0,
            source,
            None
        ),
        Err("division template vtable mismatch")
    );
}

#[test]
fn seeded_icons_reuse_identity_and_exact_standard_template_alias() {
    use super::*;
    let mut bytes = fixture();
    let source = crate::cequipment_variant::pool::DivisionSource {
        pointer: A1,
        division: handle(9, 9000),
        country: 25,
        template: handle(17, 52),
    };
    p32(&mut bytes, A1 + cunit::ROSTER_OWNER, source.country);
    p64(&mut bytes, A1 + STANDARD_TEMPLATE, T1 as u64);
    p64(&mut bytes, T1 + 8, source.template);
    bytes[A1 + SEPARATE_COUNTER] = 255;
    let seed_of = |bytes: &[u8]| {
        let mut seeds = [DivisionSeed {
            pointer: A1,
            division: source.division,
            ..Default::default()
        }];
        capture_division_seeds(&engine_native_memory::memory::SliceMemory { base: 0, bytes }, &mut seeds);
        seeds[0]
    };
    const ALTERNATE: usize = T1 + 0x100;
    p64(
        &mut bytes,
        ALTERNATE,
        creferenced_division_template::VTABLE_RVA.0 as u64,
    );
    p64(&mut bytes, ALTERNATE + 8, handle(23, 52));
    for (pointer, calls_saved) in [(0, 10), (T1, 12), (ALTERNATE, 10)] {
        p64(&mut bytes, A1 + FAKE_INTEL_TEMPLATE, pointer as u64);
        let seed = seed_of(&bytes);
        let memory = engine_native_memory::memory::SliceMemory {
            base: 0,
            bytes: &bytes,
        };
        let scalar = engine_native_memory::read_census::ReadCensus::new(&memory);
        let expected = read_icon_inputs(&scalar, 0, source, None).unwrap();
        let owned = engine_native_memory::read_census::ReadCensus::new(&memory);
        assert_eq!(
            read_icon_inputs(&owned, 0, source, Some(&seed)),
            Ok(expected)
        );
        assert_eq!(scalar.calls() - owned.calls(), calls_saved);
        assert_eq!(expected.separate_counter, 255);
    }
    let seed = seed_of(&bytes);
    let memory = engine_native_memory::memory::SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let owned = engine_native_memory::read_census::ReadCensus::new(&memory);
    assert_eq!(
        read_icon_inputs(
            &owned,
            0,
            crate::cequipment_variant::pool::DivisionSource {
                country: 3,
                ..source
            },
            Some(&seed)
        ),
        Err("army icon source identity changed")
    );
    assert_eq!(owned.calls(), 0);
}

use super::{Row, walk, walk_with};
use crate::{
    carmy,
    ccountry,
    corders_group,
    cprovince,
    creferenced_division_template,
    cunit,
};
use engine_native_parts::carmy_group;
use engine_native_memory::{memory::SliceMemory, walk::Outcome};
const GS: usize = 0x1000;
const COUNTRIES: usize = 0x3000;
const LINKS: usize = 0x3100;
const PROVINCES: usize = 0x3200;
const FIRST: usize = 0x3600;
const SECOND: usize = 0x3640;
const C1: usize = 0x5000;
const C2: usize = 0x7000;
const A1: usize = 0xa000;
const A2: usize = 0xb000;
const A3: usize = 0xc000;
const P1: usize = 0xd000;
const T1: usize = 0xe000;
const G1: usize = 0xf000;

fn p32(b: &mut [u8], at: usize, value: u32) {
    b[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn p64(b: &mut [u8], at: usize, value: u64) {
    b[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn handle(id: u32, kind: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(kind)
}
fn array(b: &mut [u8], at: usize, data: usize, count: u32) {
    p64(b, at, data as u64);
    p32(b, at + 8, count);
    p32(b, at + 12, count);
}
fn fixture() -> Vec<u8> {
    let mut b = vec![0; 0x10000];
    array(&mut b, GS + 0x310, COUNTRIES, 4);
    array(&mut b, GS + 0x340, LINKS, 4);
    array(&mut b, GS + 0x2b0, PROVINCES, 2);
    for (slot, ptr) in [u64::MAX, C1 as u64, C2 as u64, C1 as u64]
        .into_iter()
        .enumerate()
    {
        p64(&mut b, COUNTRIES + slot * 8, ptr);
    }
    for (slot, id) in [0, 1, 2, 1].into_iter().enumerate() {
        p32(&mut b, LINKS + slot * 4, id);
    }
    for (country, id, data, count) in [(C1, 3, FIRST, 3), (C2, 2, SECOND, 2)] {
        p64(&mut b, country, ccountry::VTABLE_RVA.0 as u64);
        p32(&mut b, country + 8, id);
        array(&mut b, country + 0x290, data, count);
    }
    for (slot, ptr) in [A1 as u64, 0, A2 as u64].into_iter().enumerate() {
        p64(&mut b, FIRST + slot * 8, ptr);
    }
    p64(&mut b, SECOND, 0);
    p64(&mut b, SECOND + 8, A3 as u64);
    p64(&mut b, PROVINCES, u64::MAX);
    p64(&mut b, PROVINCES + 8, P1 as u64);
    p64(&mut b, P1, cprovince::VTABLE_RVA.0 as u64);
    p32(&mut b, P1 + 0xa4, 1);
    p64(
        &mut b,
        T1,
        creferenced_division_template::VTABLE_RVA.0 as u64,
    );
    p64(&mut b, T1 + 8, handle(0, 52));
    p64(&mut b, G1, corders_group::VTABLE_RVA.0 as u64);
    p64(&mut b, G1 + 8, handle(57, corders_group::REFERENCE_TYPE));
    for (at, id, owner, group) in [
        (A1, handle(9, 9000), 3, G1),
        (A2, handle(9, 51), 3, G1),
        (A3, handle(1, 0), 2, 0),
    ] {
        p64(&mut b, at, carmy::VTABLE_RVA.0 as u64);
        p64(&mut b, at + 0x10, carmy::SECONDARY_VTABLE_RVA.0 as u64);
        p64(&mut b, at + 0x18, id);
        p64(&mut b, at + carmy::ORDERS_GROUP, group as u64);
        p32(&mut b, at + 0x1d8, owner);
        p32(&mut b, at + 0x1dc, 0);
        p32(&mut b, at + 0x1e0, 2);
        p64(&mut b, at + 0x1f0, P1 as u64);
        p64(&mut b, at + 0x3b8, T1 as u64);
        p64(&mut b, at + 0x420, i64::MIN as u64);
        p64(&mut b, at + 0x428, i64::MAX as u64);
    }
    b
}
fn run(b: &[u8], out: &mut [Row]) -> Outcome {
    walk(&SliceMemory { base: 0, bytes: b }, 0, GS, out)
}
fn expected(id: u64, owner: u32) -> Row {
    Row {
        id,
        roster_owner: owner,
        logical_owner: 2,
        expeditionary_owner: 0,
        province: 1,
        template: handle(0, 52),
        hit_points: i64::MIN,
        organisation: i64::MAX,
        orders_group: handle(57, corders_group::REFERENCE_TYPE),
        reveal_skip: 0,
        theatre: Some(0),
    }
}

#[test]
fn raw_fields_and_native_roster_order_survive_country_aliases_and_holes() {
    let b = fixture();
    let mut out = [Row::default(); 5];
    assert_eq!(run(&b, &mut out), Outcome::Rows { len: 3 });
    assert_eq!(
        &out[..3],
        &[
            expected(handle(9, 9000), 3),
            expected(handle(9, 51), 3),
            Row {
                orders_group: 0,
                ..expected(handle(1, 0), 2)
            },
        ]
    );
}

#[test]
fn orders_group_parent_is_authenticated_and_a_null_parent_is_not_a_failure() {
    let mut b = fixture();
    p64(&mut b, G1, carmy_group::VTABLE_RVA.0 as u64);
    let mut out = [Row::default(); 5];
    assert_eq!(run(&b, &mut out), Outcome::Rows { len: 3 });
    assert_eq!(
        out[0].orders_group,
        handle(57, corders_group::REFERENCE_TYPE)
    );
    p64(&mut b, G1, cprovince::VTABLE_RVA.0 as u64);
    assert_eq!(
        run(&b, &mut out),
        Outcome::Unavailable {
            reason: "division orders group vtable mismatch"
        }
    );
    p64(&mut b, G1, corders_group::VTABLE_RVA.0 as u64);
    p64(&mut b, G1 + 8, handle(57, 61));
    assert_eq!(
        run(&b, &mut out),
        Outcome::Unavailable {
            reason: "division orders group reference type mismatch"
        }
    );
}

#[test]
fn shared_visitors_preserve_source_identity_and_never_visit_omitted_or_failed_rows() {
    let mut bytes = fixture();
    let mut output = [Row::default(); 3];
    for hit_points in [i64::MIN, 42] {
        p64(&mut bytes, A1 + 0x420, hit_points as u64);
        let mut visited = [(0, Row::default()); 3];
        let mut count = 0;
        assert_eq!(
            walk_with(
                &SliceMemory {
                    base: 0,
                    bytes: &bytes
                },
                0,
                GS,
                &mut output,
                |pointer, row| {
                    visited[count] = (pointer, *row);
                    count += 1;
                },
            ),
            Outcome::Rows { len: 3 }
        );
        assert_eq!(count, 3);
        assert_eq!(visited, [(A1, output[0]), (A2, output[1]), (A3, output[2])]);
        assert_eq!(visited[0].1.hit_points, hit_points);
        assert_eq!(
            (
                visited[0].1.id,
                visited[0].1.template,
                visited[0].1.roster_owner
            ),
            (handle(9, 9000), handle(0, 52), 3)
        );
    }
    p64(&mut bytes, A2 + 0x3b8, u64::MAX);
    let mut count = 0;
    assert_eq!(
        walk_with(
            &SliceMemory {
                base: 0,
                bytes: &bytes
            },
            0,
            GS,
            &mut output[..1],
            |pointer, _| {
                assert_eq!(pointer, A1);
                count += 1;
            },
        ),
        Outcome::Truncated {
            len: 1,
            unread_rows: 2
        }
    );
    assert_eq!(count, 1);
    count = 0;
    assert!(matches!(
        walk_with(
            &SliceMemory {
                base: 0,
                bytes: &bytes
            },
            0,
            GS,
            &mut output,
            |pointer, _| {
                assert_eq!(pointer, A1);
                count += 1;
            },
        ),
        Outcome::Unavailable { .. }
    ));
    assert_eq!(count, 1);
    p64(&mut bytes, A1 + 0x3b8, u64::MAX);
    assert!(matches!(
        walk_with(
            &SliceMemory {
                base: 0,
                bytes: &bytes
            },
            0,
            GS,
            &mut output,
            |_, _| panic!("unreadable row reached visitor"),
        ),
        Outcome::Unavailable { .. }
    ));
}

#[test]
fn null_location_and_template_are_explicit_and_nonzero_half_handles_are_valid() {
    let mut b = fixture();
    let mut out = [Row::default(); 3];
    p64(&mut b, A1 + 0x1f0, 0);
    p64(&mut b, A1 + 0x3b8, 0);
    p64(&mut b, A1 + 0x18, handle(0, 9000));
    p32(&mut b, A1 + 0x1dc, 3);
    p64(&mut b, A1 + 0x420, i64::MAX as u64);
    p64(&mut b, A1 + 0x428, i64::MIN as u64);
    assert_eq!(run(&b, &mut out), Outcome::Rows { len: 3 });
    assert_eq!(
        out[0],
        Row {
            id: handle(0, 9000),
            roster_owner: 3,
            logical_owner: 2,
            expeditionary_owner: 3,
            province: 0,
            template: 0,
            hit_points: i64::MAX,
            organisation: i64::MIN,
            orders_group: handle(57, corders_group::REFERENCE_TYPE),
            reveal_skip: 0,
            theatre: Some(0),
        }
    );
}

#[test]
fn capacity_counts_nonnull_rows_across_later_countries_without_reading_their_fields() {
    let mut b = fixture();
    let mut out = [Row::default(); 1];
    p64(&mut b, A2, 0);
    assert_eq!(
        run(&b, &mut out),
        Outcome::Truncated {
            len: 1,
            unread_rows: 2
        }
    );
    assert_eq!(out[0], expected(handle(9, 9000), 3));
    assert_eq!(
        run(&b, &mut []),
        Outcome::Truncated {
            len: 0,
            unread_rows: 3
        }
    );
    p64(&mut b, C2 + 0x290, 0xffff_0000);
    assert!(matches!(run(&b, &mut out), Outcome::Unavailable { .. }));
}

#[test]
fn legal_empty_rosters_return_zero_rows() {
    let mut b = fixture();
    let mut out = [Row::default(); 1];
    array(&mut b, C1 + 0x290, 0, 0);
    array(&mut b, C2 + 0x290, 0, 0);
    assert_eq!(run(&b, &mut out), Outcome::Rows { len: 0 });
}

struct PresentationMemory {
    bytes: Vec<u8>,
    globals: std::collections::BTreeMap<usize, Vec<u8>>,
}

impl engine_native_memory::Memory for PresentationMemory {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if let Some((&start, bytes)) = self.globals.range(..=address).next_back()
            && let Some(source) = address
                .checked_sub(start)
                .and_then(|offset| bytes.get(offset..offset.checked_add(output.len())?))
        {
            output.copy_from_slice(source);
            return true;
        }
        SliceMemory {
            base: 0,
            bytes: &self.bytes,
        }
        .copy(address, output)
    }
}

struct ObservedMovementMemory<'a> {
    source: &'a PresentationMemory,
    reads: std::cell::RefCell<Vec<usize>>,
    fault: Option<usize>,
}

impl engine_native_memory::Memory for ObservedMovementMemory<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.borrow_mut().push(address);
        !self
            .fault
            .is_some_and(|fault| address <= fault && fault < address.saturating_add(output.len()))
            && self.source.copy(address, output)
    }
}

struct ScalarBatchMemory<'a> {
    source: &'a PresentationMemory,
    reads: std::cell::RefCell<Vec<(usize, usize)>>,
    batches: std::cell::Cell<usize>,
    fault: std::cell::Cell<Option<usize>>,
}
impl<'a> ScalarBatchMemory<'a> {
    fn new(source: &'a PresentationMemory) -> Self {
        Self {
            source,
            reads: Default::default(),
            batches: std::cell::Cell::new(0),
            fault: std::cell::Cell::new(None),
        }
    }
}
impl engine_native_memory::Memory for ScalarBatchMemory<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, output.len()));
        if self.fault.get().is_some_and(|fault| {
            address <= fault && fault < address.saturating_add(output.len())
        }) {
            output.fill(255);
            return false;
        }
        self.source.copy(address, output)
    }
    fn copy_records(
        &self,
        sources: engine_native_memory::memory::RecordSources<'_>,
        layout: &engine_native_memory::memory::RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        self.batches.set(self.batches.get() + 1);
        struct ScalarOnly<'a, 'b>(&'a ScalarBatchMemory<'b>);
        impl engine_native_memory::Memory for ScalarOnly<'_, '_> {
            fn copy(&self, address: usize, output: &mut [u8]) -> bool {
                engine_native_memory::Memory::copy(self.0, address, output)
            }
        }
        engine_native_memory::Memory::copy_records(&ScalarOnly(self), sources, layout, destination)
    }
}


fn presentation_fixture() -> PresentationMemory {
    use crate::{cgame_state, cunit, cprovince::definition as definition};
    use crate::csub_unit_definition as stats;
    let mut bytes = fixture();
    bytes.resize(0x20000, 0);
    for army in [A1, A2, A3] {
        p64(
            &mut bytes,
            army + carmy::ACCLIMATIZATION,
            engine_native_parts::acclimatization_data::VTABLE_RVA.0 as u64,
        );
    }
    p64(&mut bytes, A1 + cunit::STAT_BLOCK, 0x11000);
    p64(&mut bytes, 0x11000, stats::VTABLE_RVA.0 as u64);
    p64(&mut bytes, 0x11000 + stats::MAXIMUM_STRENGTH, 200_000);
    p64(
        &mut bytes,
        0x11000 + stats::MAXIMUM_ORGANISATION,
        i64::MAX as u64,
    );
    p64(&mut bytes, A1 + carmy::STRENGTH, 150_000);
    p64(&mut bytes, A1 + carmy::ENTRENCHMENT, i64::MIN as u64);
    p64(&mut bytes, A1 + carmy::ENTRENCHMENT_CAP, i64::MAX as u64);
    p64(
        &mut bytes,
        A1 + carmy::COUNTER_SUPPLY_STATUS,
        -25_i64 as u64,
    );
    p64(&mut bytes, A1 + carmy::COUNTER_ATTRITION, 501);
    p64(&mut bytes, P1 + cprovince::DEFINITION, 0x12000);
    p32(&mut bytes, 0x12000 + definition::ID, 1);
    p64(&mut bytes, A1 + cunit::MAP_ENTITY, 0x14000);
    p64(&mut bytes, 0x14000, A1 as u64);
    array(&mut bytes, GS + cgame_state::HUMAN_STATUS, 0x15000, 4);
    array(&mut bytes, GS + cgame_state::AUTONOMOUS_STATUS, 0x15010, 4);
    let mut thresholds_header = vec![0_u8; 16];
    array(&mut thresholds_header, 0, 0x15100, 3);
    for (i, threshold) in [100_u64, 200, 300].into_iter().enumerate() {
        p64(&mut bytes, 0x15100 + i * 8, threshold);
    }
    PresentationMemory {
        bytes,
        globals: [
            (
                carmy::COUNTER_ATTRITION_THRESHOLD_RVA.0,
                500_i64.to_le_bytes().to_vec(),
            ),
            (
                carmy::EXERCISE_MAXIMUM_LEVEL_RVA.0,
                2_i32.to_le_bytes().to_vec(),
            ),
            (
                carmy::EXERCISE_MINIMUM_STRENGTH_RVA.0,
                50_000_i64.to_le_bytes().to_vec(),
            ),
            (carmy::EXPERIENCE_THRESHOLDS_RVA.0, thresholds_header),
        ]
        .into(),
    }
}

fn normal_route_fixture() -> PresentationMemory {
    let mut memory = presentation_fixture();
    memory.bytes.resize(0x30000, 0);
    let b = &mut memory.bytes;
    p64(b, A1 + carmy::ORDERS_GROUP, 0);
    p32(b, A1 + crate::cunit::LOGICAL_OWNER, 3);
    p64(b, A1 + carmy::ORGANISATION, 200_000);
    p64(b, A1 + carmy::FUEL_CANDIDATE, 50_000);
    b[A1 + 0x2ae] = 1;
    b[A1 + carmy::RETREAT] = 1;
    p64(b, 0x11000 + 0x120, 100_000);
    p64(b, 0x11000 + 0x280, 200_000);
    p64(b, 0x11000 + 0x290, 400_003);
    array(b, 0x11000 + 0x3f8, 0x16000, 2);
    for (terrain, entry, token, index, speed) in [
        (0x17000, 0x16000, 123_u32, 1_u32, 12_345_i64),
        (0x17400, 0x16028, 124, 2, -10_001),
    ] {
        p64(b, terrain, 0x02a3_b470);
        p32(b, terrain + 8, token);
        p32(b, terrain + 0x88, index);
        p64(b, terrain + 0x168, 0x0280_75d8);
        p64(b, terrain + 0x188, (-2_345_i64) as u64);
        p64(b, entry, 0x0280_75d8);
        p32(b, entry + 8, token);
        p64(b, entry + 0x20, speed as u64);
    }
    array(b, GS + crate::cgame_state::PROVINCES, PROVINCES, 4);
    for (id, province, definition, terrain) in [
        (1_u32, P1, 0x12000, 0x17000),
        (2, 0x18200, 0x18600, 0x17000),
        (3, 0x18400, 0x18700, 0x17400),
    ] {
        p64(b, PROVINCES + id as usize * 8, province as u64);
        p64(b, province, cprovince::VTABLE_RVA.0 as u64);
        p32(b, province + cprovince::ID, id);
        p64(b, province + cprovince::DEFINITION, definition as u64);
        p32(b, definition + crate::cprovince::definition::ID, id);
        p64(b, definition + 0xa8, terrain as u64);
        b[definition + crate::cprovince::definition::TERRAIN_FLAGS] = 1;
    }
    array(b, A1 + crate::cunit::ORDINARY_ROUTE_DATA, 0x1f000, 2);
    p32(b, 0x1f000, 2);
    p32(b, 0x1f004, 3);
    p64(b, GS + crate::cgame_state::WEATHER_MANAGER, 0x19000);
    p64(b, 0x19000, crate::cweather_manager::VTABLE_RVA.0 as u64);
    p64(
        b,
        T1 + creferenced_division_template::PRIORITY_UNIT,
        0x1a000,
    );
    p64(b, 0x1a000, crate::csub_unit_definition::VTABLE_RVA.0 as u64);
    p64(b, C1 + ccountry::DIPLOMACY_STATUS, 0x1b000);
    array(b, C1 + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, 0x1c000, 1);
    p32(b, 0x1c000, 0x2b);
    p64(b, 0x1c008, 10_001);
    memory.globals.insert(
        crate::modifier_definition::TABLE_RVA.0,
        0x1d000_u64.to_le_bytes().to_vec(),
    );
    memory.globals.insert(
        crate::cgame_state::PLAY_SESSION_STARTED_AT_RVA.0,
        7_i64.to_le_bytes().to_vec(),
    );
    for (rva, value) in [
        (0x033e_0898, 50_000_i64),
        (0x033e_3e60, 100_000),
        (0x033e_4690, 25_000),
        (0x033e_10c8, 100_003),
        (0x033e_3c20, 25_003),
        (0x033e_2cc0, 33_333),
    ] {
        memory.globals.insert(rva, value.to_le_bytes().to_vec());
    }
    memory
}

#[test]
fn state_movement_modifier_keeps_raw_values_for_aliased_owners_and_fails_each_read() {
    let mut source = normal_route_fixture();
    let state = 0x28000;
    p64(&mut source.bytes, state, crate::cstate::VTABLE_RVA.0 as u64);
    p64(
        &mut source.bytes,
        state + crate::cstate::COUNTRY_MODIFIERS,
        0x29000,
    );
    array(
        &mut source.bytes,
        state + crate::cstate::RESOURCE_MODIFIER + 0x10,
        0x2a000,
        2,
    );
    for (index, key, value) in [(0, 0x2b, i64::MIN), (1, 0x1e7, i64::MAX)] {
        p32(&mut source.bytes, 0x2a000 + index * 16, key);
        p64(&mut source.bytes, 0x2a008 + index * 16, value as u64);
    }
    let observed = ScalarBatchMemory::new(&source);
    for (owner, key, expected) in [
        (3, 0x2b, i64::MIN),
        (1, 0x2b, i64::MIN),
        (3, 0x1e7, i64::MAX),
    ] {
        observed.reads.borrow_mut().clear();
        assert_eq!(
            crate::cstate::movement_modifier(&observed, 0, GS, state, owner, key),
            Ok(expected)
        );
        let direct = observed.reads.borrow().clone();
        assert!(!direct.is_empty());
        for &(fault, _) in &direct {
            observed.fault.set(Some(fault));
            assert!(crate::cstate::movement_modifier(&observed, 0, GS, state, owner, key).is_err());
        }
        observed.fault.set(None);
    }
}

#[test]
fn embark_define_refreshes_without_a_session_or_province_census_change() {
    let mut memory = normal_route_fixture();
    let define = crate::cunit::EMBARK_MOVEMENT_DISTANCE_RVA.0;
    let mut statics = cprovince::StaticGeometry::default();
    memory
        .globals
        .insert(define, 12_345_i64.to_le_bytes().to_vec());
    assert!(statics.begin(&memory, 0, GS));
    assert_eq!(statics.embark(&memory, 0), Ok(12_345));
    let key = memory.globals[&crate::cgame_state::PLAY_SESSION_STARTED_AT_RVA.0].clone();
    memory
        .globals
        .insert(define, 67_890_i64.to_le_bytes().to_vec());
    assert_eq!(statics.embark(&memory, 0), Ok(12_345));
    assert!(statics.begin(&memory, 0, GS));
    assert_eq!(statics.counters().cleared, 0);
    assert_eq!(statics.embark(&memory, 0), Ok(67_890));
    assert_eq!(
        memory.globals[&crate::cgame_state::PLAY_SESSION_STARTED_AT_RVA.0],
        key
    );

    let unreadable = ObservedMovementMemory {
        source: &memory,
        reads: Default::default(),
        fault: Some(define),
    };
    assert!(statics.begin(&unreadable, 0, GS));
    assert!(statics.embark(&unreadable, 0).is_err());
    assert!(unreadable.reads.borrow().contains(&define));
}

#[test]
fn adjacency_reload_refreshes_crossings_absence_and_reallocated_arrays() {
    let mut memory = normal_route_fixture();
    let header = 0x12000 + crate::cprovince::definition::NEIGHBOURS;
    let stride = engine_native_parts::province_neighbour::STRIDE;
    let id = engine_native_parts::province_neighbour::PROVINCE_ID;
    let distance = engine_native_parts::province_neighbour::MOVEMENT_DISTANCE;
    let crossing = engine_native_parts::province_neighbour::CROSSING_KIND;
    array(&mut memory.bytes, header, 0x1e000, 1);
    p32(&mut memory.bytes, 0x1e000 + id, 2);
    p64(&mut memory.bytes, 0x1e000 + distance, 4_321);
    memory.bytes[0x1e000 + crossing] = 1;
    let mut statics = cprovince::StaticGeometry::default();
    assert!(statics.begin(&memory, 0, GS));
    let old = statics.edge(&memory, 0, 1, 2).unwrap();
    assert_eq!((old.distance, old.crossing), (4_321, Some(1)));
    assert_eq!(statics.edge(&memory, 0, 1, 3).unwrap().crossing, None);

    array(&mut memory.bytes, header, 0x1e100, 2);
    for (slot, target, length, kind) in [(0, 2, 9_876, 3), (1, 3, 4_567, 2)] {
        let entry = 0x1e100 + slot * stride;
        p32(&mut memory.bytes, entry + id, target);
        p64(&mut memory.bytes, entry + distance, length);
        memory.bytes[entry + crossing] = kind;
    }
    assert_eq!(statics.edge(&memory, 0, 1, 2), Ok(old));
    assert!(statics.begin(&memory, 0, GS));
    assert_eq!(statics.counters().cleared, 0);
    let changed = statics.edge(&memory, 0, 1, 2).unwrap();
    assert_eq!((changed.distance, changed.crossing), (9_876, Some(3)));
    let appended = statics.edge(&memory, 0, 1, 3).unwrap();
    assert_eq!((appended.distance, appended.crossing), (4_567, Some(2)));

    let unreadable = ObservedMovementMemory {
        source: &memory,
        reads: Default::default(),
        fault: Some(0x1e100 + id),
    };
    assert!(statics.begin(&unreadable, 0, GS));
    assert!(statics.edge(&unreadable, 0, 1, 2).is_err());
    assert!(unreadable.reads.borrow().contains(&(0x1e100 + id)));
}

fn presentation_source() -> [crate::cequipment_variant::pool::DivisionSource; 1] {
    [crate::cequipment_variant::pool::DivisionSource {
        pointer: A1,
        division: handle(9, 9000),
        template: handle(0, 52),
        country: 3,
    }]
}

fn shared_geometry_fixture() -> PresentationMemory {
    let mut memory = presentation_fixture();
    array(
        &mut memory.bytes,
        A1 + crate::cunit::ORDINARY_ROUTE_DATA,
        0x16000,
        2,
    );
    p32(&mut memory.bytes, 0x16000, 1);
    p32(&mut memory.bytes, 0x16004, 1);
    array(
        &mut memory.bytes,
        0x12000 + crate::cprovince::definition::NEIGHBOURS,
        0x18000,
        3,
    );
    for (index, id) in [2, 1, 99].into_iter().enumerate() {
        p32(
            &mut memory.bytes,
            0x18000
                + index * engine_native_parts::province_neighbour::STRIDE
                + engine_native_parts::province_neighbour::PROVINCE_ID,
            id,
        );
    }
    p64(
        &mut memory.bytes,
        0x18000 + engine_native_parts::province_neighbour::STRIDE + engine_native_parts::province_neighbour::MOVEMENT_DISTANCE,
        200_000,
    );
    memory
}

fn owned_movement_fixture_run(
    memory: &impl engine_native_memory::Memory,
    sources: &[crate::cequipment_variant::pool::DivisionSource],
    output: &mut [super::MovementRow],
    paths: &mut [u32],
) -> super::MovementWalk {
    let mut seeds: Vec<_> = sources
        .iter()
        .map(|source| super::DivisionSeed {
            pointer: source.pointer,
            division: source.division,
            ..super::DivisionSeed::default()
        })
        .collect();
    super::capture_division_seeds(memory, &mut seeds);
    let mut geometry = crate::cprovince::GeometryPacket::with_capacities(
        crate::cprovince::GeometryCapacities::default(),
    );
    geometry.begin(memory, 0, GS).unwrap();
    let mut packet = super::MovementPacket::new(sources.len(), paths.len());
    let allocated = packet.allocated_bytes();
    super::capture_movement_inputs(
        memory,
        0,
        GS,
        &seeds,
        Outcome::Rows { len: sources.len() },
        &mut geometry,
        &mut packet,
    );
    let result = super::project_movement(&packet, output, paths);
    assert_eq!(packet.allocated_bytes(), allocated);
    result
}

fn movement_combat_fixture() -> (
    PresentationMemory,
    [crate::cequipment_variant::pool::DivisionSource; 3],
) {
    use crate::{cland_combat as combat, cland_combatant as side, cunit};
    let mut source = presentation_fixture();
    let army = source.bytes[A1..A1 + 0x700].to_vec();
    let sources = std::array::from_fn(|index| {
        let pointer = [A1, A2, A3][index];
        source.bytes[pointer..pointer + army.len()].copy_from_slice(&army);
        let division = handle(9 + index as u32, 9000);
        p64(&mut source.bytes, pointer + cunit::HANDLE, division);
        p32(&mut source.bytes, pointer + cunit::CLASS, 1);
        p32(&mut source.bytes, pointer + cunit::LOGICAL_OWNER, 3);
        p64(&mut source.bytes, pointer + cunit::MAP_ENTITY, 0);
        let references = 0x19000 + index * 0x10;
        array(
            &mut source.bytes,
            pointer + cunit::COMBAT_REFERENCE_DATA,
            references,
            1,
        );
        p64(&mut source.bytes, references, 0x16000);
        crate::cequipment_variant::pool::DivisionSource {
            pointer,
            division,
            ..presentation_source()[0]
        }
    });
    p64(&mut source.bytes, 0x16000, combat::VTABLE_RVA.0 as u64);
    p64(&mut source.bytes, 0x16000 + combat::ATTACKER, 0x17000);
    p64(&mut source.bytes, 0x16000 + combat::PROVINCE, P1 as u64);
    p64(&mut source.bytes, 0x17000, side::VTABLE_RVA.0 as u64);
    p64(&mut source.bytes, 0x17000 + side::COMBAT, 0x16000);
    p64(&mut source.bytes, 0x17000 + side::COUNTRIES, 0x18000);
    p32(&mut source.bytes, 0x18000, 3);
    (source, sources)
}

#[test]
fn movement_records_the_map_entity_bit_and_fails_closed_on_its_read() {
    use crate::cunit;
    let (mut source, sources) = movement_combat_fixture();
    p64(&mut source.bytes, A2 + cunit::MAP_ENTITY, 0x14000);
    let run = |fault: Option<usize>| {
        let direct = ScalarBatchMemory::new(&source);
        let owned = ScalarBatchMemory::new(&source);
        direct.fault.set(fault);
        owned.fault.set(fault);
        let mut expected = [super::MovementRow::default(); 3];
        let mut actual = expected;
        let expected_walk = super::walk_movement(
            &direct,
            0,
            GS,
            &sources,
            Outcome::Rows { len: 3 },
            &mut expected,
            &mut [],
        );
        let actual_walk = owned_movement_fixture_run(&owned, &sources, &mut actual, &mut []);
        (
            (expected_walk.outcome, expected),
            (actual_walk.outcome, actual),
        )
    };
    let (expected, actual) = run(None);
    assert_eq!(actual, expected);
    assert_eq!(actual.0, Outcome::Rows { len: 3 });
    assert_eq!(actual.1.map(|row| row.map_entity), [0, 1, 0]);
    let (expected, actual) = run(Some(A2 + cunit::MAP_ENTITY));
    for outcome in [expected.0, actual.0] {
        assert!(
            matches!(outcome, Outcome::Unavailable { .. }),
            "{outcome:?}"
        );
    }
}

#[test]
fn optional_arrow_styles_preserve_all_movement_rows_and_read_once_without_retry() {
    let (mut source, sources) = movement_combat_fixture();
    for (index, pointer) in [A1, A2, A3].into_iter().enumerate() {
        source.bytes[pointer + crate::cunit::WITHDRAWAL] = 0xfe - index as u8;
        p32(
            &mut source.bytes,
            pointer + crate::cunit::MOVEMENT_PRIORITY,
            (i32::MIN + index as i32) as u32,
        );
        p32(
            &mut source.bytes,
            pointer + crate::cunit::QUEUED_ACTION_COUNT,
            1 + index as u32,
        );
    }
    let run = |memory: &ScalarBatchMemory<'_>, rows: &mut [super::MovementRow; 3], owned| {
        if owned {
            owned_movement_fixture_run(memory, &sources, rows, &mut [])
        } else {
            super::walk_movement(
                memory,
                0,
                GS,
                &sources,
                Outcome::Rows { len: 3 },
                rows,
                &mut [],
            )
        }
    };
    let mut baseline = [super::MovementRow::default(); 3];
    let healthy = ScalarBatchMemory::new(&source);
    assert_eq!(
        run(&healthy, &mut baseline, false).outcome,
        Outcome::Rows { len: 3 }
    );
    let tail = [A1, A2, A3]
        .into_iter()
        .flat_map(|pointer| {
            [
                (pointer + crate::cunit::WITHDRAWAL, 1),
                (pointer + crate::cunit::MOVEMENT_PRIORITY, 4),
                (pointer + carmy::FUEL_CANDIDATE, 8),
                (pointer + crate::cunit::QUEUED_ACTION_COUNT, 4),
            ]
        })
        .collect::<Vec<_>>();
    assert!(healthy.reads.borrow().ends_with(&tail));
    for owned in [false, true] {
        let memory = ScalarBatchMemory::new(&source);
        let mut rows = [super::MovementRow::default(); 3];
        assert_eq!(
            run(&memory, &mut rows, owned).outcome,
            Outcome::Rows { len: 3 }
        );
        assert_eq!(rows, baseline);
        if owned {
            for &(address, len) in &tail {
                assert_eq!(
                    memory
                        .reads
                        .borrow()
                        .iter()
                        .filter(|&&(read_addr, read_len)| {
                            read_addr <= address
                                && address + len <= read_addr.saturating_add(read_len)
                        })
                        .count(),
                    1
                );
            }
            assert!(!memory.reads.borrow().ends_with(&tail));
        } else {
            assert!(memory.reads.borrow().ends_with(&tail));
        }
        for fault in [
            A1 + crate::cunit::WITHDRAWAL,
            A1 + crate::cunit::MOVEMENT_PRIORITY,
            A1 + crate::cunit::QUEUED_ACTION_COUNT,
        ] {
            let memory = ScalarBatchMemory::new(&source);
            memory.fault.set(Some(fault));
            let mut rows = [super::MovementRow::default(); 3];
            assert_eq!(
                run(&memory, &mut rows, owned).outcome,
                Outcome::Rows { len: 3 }
            );
            assert_eq!(
                memory
                    .reads
                    .borrow()
                    .iter()
                    .filter(|&&(address, _)| address == fault)
                    .count(),
                1,
                "an optional field is read once without retry"
            );
            assert_eq!(
                rows[0].withdrawal,
                (fault != A1 + crate::cunit::WITHDRAWAL).then_some(0xfe)
            );
            assert_eq!(
                rows[0].movement_priority,
                (fault != A1 + crate::cunit::MOVEMENT_PRIORITY).then_some(i32::MIN)
            );
            assert_eq!(
                rows[0].queued_actions,
                (fault != A1 + crate::cunit::QUEUED_ACTION_COUNT).then_some(1)
            );
            assert_eq!(rows[1..], baseline[1..]);
            for (mut actual, mut expected) in rows.into_iter().zip(baseline) {
                actual.withdrawal = None;
                actual.movement_priority = None;
                actual.queued_actions = None;
                expected.withdrawal = None;
                expected.movement_priority = None;
                expected.queued_actions = None;
                assert_eq!(actual, expected);
            }
        }
    }
}

#[test]
fn movement_combat_memo_preserves_rows_raw_owner_keys_and_first_pointer_reads() {
    use crate::{cland_combat as combat, cland_combatant as side, cunit};
    for (owner, groups) in [(3, 1), (1, 2), (2, 2)] {
        for border in [false, true] {
            let (mut source, sources) = movement_combat_fixture();
            p32(&mut source.bytes, A2 + cunit::LOGICAL_OWNER, owner);
            if border {
                p64(
                    &mut source.bytes,
                    0x16000,
                    engine_native_parts::cland_border_war_combat::VTABLE_RVA.0 as u64,
                );
                p64(
                    &mut source.bytes,
                    0x17000,
                    engine_native_parts::cland_border_war_combatant::VTABLE_RVA.0 as u64,
                );
            }
            let direct = ScalarBatchMemory::new(&source);
            let owned = ScalarBatchMemory::new(&source);
            let mut expected = [super::MovementRow::default(); 3];
            let mut actual = expected;
            let expected_walk = super::walk_movement(
                &direct,
                0,
                GS,
                &sources,
                Outcome::Rows { len: 3 },
                &mut expected,
                &mut [],
            );
            let actual_walk = owned_movement_fixture_run(&owned, &sources, &mut actual, &mut []);
            assert_eq!((actual_walk, actual), (expected_walk, expected));
            assert_eq!(actual_walk.outcome, Outcome::Rows { len: 3 });
            assert_eq!(
                actual.map(|row| row.combat_role),
                [1, if owner == 2 { 2 } else { 1 }, 1]
            );
            assert_eq!(actual.map(|row| row.combat_province), [1; 3]);
            let count = |memory: &ScalarBatchMemory<'_>, address| {
                memory
                    .reads
                    .borrow()
                    .iter()
                    .filter(|&&(at, _)| at == address)
                    .count()
            };
            for address in [0x19000, 0x19010, 0x19020] {
                assert_eq!(count(&direct, address), 1);
                assert_eq!(count(&owned, address), 1);
            }
            for address in [
                0x16000,
                0x16000 + combat::ATTACKER,
                0x17000,
                0x17000 + side::COMBAT,
                0x17000 + side::COUNTRIES,
                0x18000,
                0x16000 + combat::PROVINCE,
            ] {
                assert_eq!(count(&direct, address), 3);
                assert_eq!(count(&owned, address), groups);
            }
        }
    }
}

#[test]
fn movement_combat_hits_do_not_hide_later_first_pointer_failure() {
    for invalid in [None, Some(0), Some(0x16001)] {
        let (mut source, sources) = movement_combat_fixture();
        if let Some(pointer) = invalid {
            p64(&mut source.bytes, 0x19010, pointer);
        }
        let direct = ScalarBatchMemory::new(&source);
        let owned = ScalarBatchMemory::new(&source);
        if invalid.is_none() {
            direct.fault.set(Some(0x19010));
            owned.fault.set(Some(0x19010));
        }
        let mut expected = [super::MovementRow::default(); 3];
        let mut actual = expected;
        let expected_walk = super::walk_movement(
            &direct,
            0,
            GS,
            &sources,
            Outcome::Rows { len: 3 },
            &mut expected,
            &mut [],
        );
        let actual_walk = owned_movement_fixture_run(&owned, &sources, &mut actual, &mut []);
        assert_eq!((actual_walk, actual), (expected_walk, expected));
        assert!(matches!(actual_walk.outcome, Outcome::Unavailable { .. }));
        assert_eq!(actual[0].combat_role, 1);
        assert!(!owned.reads.borrow().contains(&(0x19020, 8)));
        for (memory, gathered) in [(&direct, 0), (&owned, 1)] {
            for pointer in [A1, A2, A3] {
                for field in [crate::cunit::WITHDRAWAL, crate::cunit::MOVEMENT_PRIORITY] {
                    let target = pointer + field;
                    assert_eq!(
                        memory
                            .reads
                            .borrow()
                            .iter()
                            .filter(|&&(address, len)| {
                                address <= target && target < address.saturating_add(len)
                            })
                            .count(),
                        gathered
                    );
                }
            }
        }
    }
}

#[test]
fn owned_movement_admits_every_route_and_ignores_private_status_fault() {
    let mut source = shared_geometry_fixture();
    let army = source.bytes[A1..A1 + 0x700].to_vec();
    source.bytes[A2..A2 + 0x700].copy_from_slice(&army);
    p64(
        &mut source.bytes,
        A2 + crate::cunit::HANDLE,
        handle(10, 9000),
    );
    p64(&mut source.bytes, A2 + crate::cunit::MAP_ENTITY, 0);
    array(
        &mut source.bytes,
        A2 + crate::cunit::ORDINARY_ROUTE_DATA,
        0x16000,
        1,
    );
    let sources = [
        presentation_source()[0],
        crate::cequipment_variant::pool::DivisionSource {
            pointer: A2,
            division: handle(10, 9000),
            ..presentation_source()[0]
        },
    ];
    let memory = ObservedMovementMemory {
        source: &source,
        reads: Default::default(),
        fault: Some(A2 + crate::cunit::STAT_BLOCK),
    };
    let mut rows = [super::MovementRow::default(); 2];
    let result = owned_movement_fixture_run(&memory, &sources, &mut rows, &mut [0; 3]);
    assert_eq!(result.outcome, Outcome::Rows { len: 2 });
    assert_eq!((result.paths_len, result.required_paths), (3, 3));
    assert_eq!(rows[1].division, handle(10, 9000));
    assert_eq!(
        memory
            .reads
            .borrow()
            .iter()
            .filter(|&&at| at == A2 + crate::cunit::STAT_BLOCK)
            .count(),
        1
    );
}

#[test]
fn only_moving_divisions_read_their_authenticated_stat_block_base_speed() {
    use crate::csub_unit_definition as stats;
    const STATIONARY: usize = 0x19000;
    const STATS: usize = 0x11000;
    const FOREIGN_STATS: usize = 0x1b000;
    const STATIONARY_STATS: usize = 0x1c000;
    const SPEED: i64 = -412_345;
    let mut source = shared_geometry_fixture();
    p64(
        &mut source.bytes,
        STATS + stats::MAXIMUM_SPEED,
        SPEED as u64,
    );
    let postern_speed = SPEED + 3;
    p64(
        &mut source.bytes,
        STATS + stats::MAXIMUM_SPEED + 8,
        postern_speed as u64,
    );
    let army = source.bytes[A1..A1 + 0x700].to_vec();
    for (at, id, stat) in [
        (A2, 10, FOREIGN_STATS),
        (A3, 11, 0),
        (STATIONARY, 12, STATIONARY_STATS),
    ] {
        source.bytes[at..at + 0x700].copy_from_slice(&army);
        p64(&mut source.bytes, at + cunit::HANDLE, handle(id, 9000));
        p64(&mut source.bytes, at + cunit::MAP_ENTITY, 0);
        p64(&mut source.bytes, at + cunit::STAT_BLOCK, stat as u64);
    }
    p64(
        &mut source.bytes,
        FOREIGN_STATS,
        stats::NULL_VTABLE_RVA.0 as u64,
    );
    p64(&mut source.bytes, FOREIGN_STATS + stats::MAXIMUM_SPEED, 7);
    p64(
        &mut source.bytes,
        STATIONARY_STATS,
        stats::VTABLE_RVA.0 as u64,
    );
    p64(
        &mut source.bytes,
        STATIONARY_STATS + stats::MAXIMUM_SPEED,
        9,
    );
    array(
        &mut source.bytes,
        STATIONARY + cunit::ORDINARY_ROUTE_DATA,
        0,
        0,
    );
    let sources = [(A1, 9), (A2, 10), (A3, 11), (STATIONARY, 12)].map(|(pointer, id)| {
        crate::cequipment_variant::pool::DivisionSource {
            pointer,
            division: handle(id, 9000),
            ..presentation_source()[0]
        }
    });
    for fault in [None, Some(A3 + cunit::STAT_BLOCK)] {
        let memory = ObservedMovementMemory {
            source: &source,
            reads: Default::default(),
            fault,
        };
        let mut seeds = sources.map(|source| super::DivisionSeed {
            pointer: source.pointer,
            division: source.division,
            ..super::DivisionSeed::default()
        });
        super::capture_division_seeds(&memory, &mut seeds);
        assert_eq!(seeds[2].stat_block, fault.is_none().then_some(0));
        let mut geometry =
            cprovince::GeometryPacket::with_capacities(cprovince::GeometryCapacities::default());
        geometry.begin(&memory, 0, GS).unwrap();
        let mut packet = super::MovementPacket::new(sources.len(), 16);
        super::capture_movement_inputs(
            &memory,
            0,
            GS,
            &seeds,
            Outcome::Rows { len: sources.len() },
            &mut geometry,
            &mut packet,
        );
        let mut rows = [super::MovementRow::default(); 4];
        let mut paths = [0; 16];
        let owned = super::project_movement(&packet, &mut rows, &mut paths);
        assert_eq!(owned.outcome, Outcome::Rows { len: 4 });
        assert_eq!(
            rows.map(|row| (row.path_total, row.base_speed)),
            [(2, Some(SPEED)), (2, None), (2, None), (0, None)]
        );
        assert_eq!(packet.base_speed_refusals(), 2);
        let reads = memory.reads.borrow();
        for at in [STATS, STATS + stats::MAXIMUM_SPEED] {
            assert!(reads.contains(&at));
        }
        assert!(
            reads.iter().all(
                |&at| !(STATIONARY_STATS..=STATIONARY_STATS + stats::MAXIMUM_SPEED).contains(&at)
            ),
            "a stationary division never reads its stat block"
        );
        drop(reads);
        let mut expected = [super::MovementRow::default(); 4];
        let mut expected_paths = [0; 16];
        let direct = super::walk_movement(
            &memory,
            0,
            GS,
            &sources,
            Outcome::Rows { len: sources.len() },
            &mut expected,
            &mut expected_paths,
        );
        assert_eq!((direct, expected, expected_paths), (owned, rows, paths));
        engine_sites::with_postern_1_20_2(|| {
            super::capture_movement_inputs(
                &memory,
                0,
                GS,
                &seeds,
                Outcome::Rows { len: sources.len() },
                &mut geometry,
                &mut packet,
            );
            super::project_movement(&packet, &mut rows, &mut paths);
            assert_eq!(rows[0].base_speed, Some(postern_speed));
            super::walk_movement(
                &memory,
                0,
                GS,
                &sources,
                Outcome::Rows { len: sources.len() },
                &mut expected,
                &mut expected_paths,
            );
            assert_eq!(rows, expected);
        });
    }
}

mod status_batches;

mod organisation_batches;

mod read_ahead;

#[path = "tests/border_index/tests.rs"]
mod border_index;

mod movement_pairs;

#[test]
fn movement_routes_are_whole_and_keep_whole_row_capacity() {
    use crate::{cunit, cprovince::definition as definition};
    use engine_native_parts::province_neighbour as neighbor;
    let mut memory = presentation_fixture();
    let b = &mut memory.bytes;
    array(b, A1 + cunit::ORDINARY_ROUTE_DATA, 0x16000, 300);
    array(b, A1 + cunit::ALTERNATE_ROUTE_DATA, 0x17000, 2);
    for i in 0..300 {
        p32(b, 0x16000 + i * 4, 1);
    }
    p32(b, 0x16000 + 299 * 4, 99);
    p32(b, 0x17000, 21);
    p32(b, 0x17004, 22);
    array(b, 0x12000 + definition::NEIGHBOURS, 0x18000, 2);
    p32(b, 0x18000 + neighbor::PROVINCE_ID, 2);
    p32(b, 0x18000 + neighbor::STRIDE + neighbor::PROVINCE_ID, 1);
    p64(
        b,
        0x18000 + neighbor::STRIDE + neighbor::MOVEMENT_DISTANCE,
        200_000,
    );
    p64(b, A1 + carmy::MOVEMENT_NUMERATOR, 300_000);
    let mut rows = [super::MovementRow::default(); 1];
    let mut paths = [0; 302];
    let result = super::walk_movement(
        &memory,
        0,
        GS,
        &presentation_source(),
        Outcome::Rows { len: 1 },
        &mut rows,
        &mut paths,
    );
    assert_eq!(result.outcome, Outcome::Rows { len: 1 });
    assert_eq!((result.paths_len, result.required_paths), (302, 302));
    assert_eq!(
        (paths[0], paths[299], rows[0].path_len, rows[0].path_total),
        (1, 99, 300, 300)
    );
    assert_eq!(rows[0].numerator, 300_000);
    assert_eq!(&paths[300..], &[21, 22]);
    for capacity in [0, 301] {
        let result = super::walk_movement(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Truncated {
                len: 1,
                unread_rows: 2,
            },
            &mut rows,
            &mut paths[..capacity],
        );
        assert_eq!(
            result.outcome,
            Outcome::Truncated {
                len: 0,
                unread_rows: 3
            }
        );
        assert_eq!((result.paths_len, result.required_paths), (0, 302));
    }
    p64(&mut memory.bytes, A1, 0);
    assert!(matches!(
        super::walk_movement(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows,
            &mut paths
        )
        .outcome,
        Outcome::Unavailable { .. }
    ));
}

#[test]
fn division_status_keeps_the_model_number_and_camouflage_and_fails_only_that_field() {
    use crate::acclimatization_category;
    use engine_native_parts::acclimatization_data;
    let mut memory = presentation_fixture();
    p32(
        &mut memory.bytes,
        A1 + carmy::RETAINED_VISUAL_VARIANT,
        0x1ff,
    );
    let object = A1 + carmy::ACCLIMATIZATION;
    array(
        &mut memory.bytes,
        object + acclimatization_data::DATA,
        0x16000,
        3,
    );
    p64(
        &mut memory.bytes,
        object + acclimatization_data::MAXIMUM,
        15_000_000,
    );
    memory.globals.insert(
        acclimatization_data::CAMO_SHOW_AT_RVA.0,
        50_000_i64.to_le_bytes().to_vec(),
    );
    let entry = |memory: &mut PresentationMemory, index: usize, category: usize, weight: i64| {
        p64(&mut memory.bytes, 0x16000 + index * 16, category as u64);
        p64(&mut memory.bytes, 0x16008 + index * 16, weight as u64);
    };
    for (category, token) in [(0x16100_usize, 7_u32), (0x16200, 8)] {
        p32(
            &mut memory.bytes,
            category + acclimatization_category::TOKEN,
            token,
        );
    }
    entry(&mut memory, 0, 0x16100, 9_000_000);
    entry(&mut memory, 1, 0x16200, 8_000_000);
    entry(&mut memory, 2, 0x16200, -1);
    memory.globals.insert(
        acclimatization_category::REGISTRY_RVA.0,
        0x16800_u64.to_le_bytes().to_vec(),
    );
    array(&mut memory.bytes, 0x16800, 0x16900, 2);
    p64(&mut memory.bytes, 0x16900, 0x16200);
    p64(&mut memory.bytes, 0x16908, 0x16100);
    let capture = |memory: &PresentationMemory,
                   packet: &mut super::StatusPacket,
                   rows: &mut [super::StatusRow; 1]| {
        super::status_test_capture(
            memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            rows,
            packet,
        )
    };
    let shown = |category| {
        Some(super::Camouflage {
            category: Some(category),
        })
    };
    let none = Some(super::Camouflage { category: None });
    let mut packet = super::StatusPacket::new(1).unwrap();
    let mut rows = [super::StatusRow::default(); 1];
    assert_eq!(
        capture(&memory, &mut packet, &mut rows),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(
        (rows[0].model_number, rows[0].camouflage),
        (0x1ff, shown(7))
    );
    let camouflage = |memory: &PresentationMemory, packet: &mut super::StatusPacket| {
        let mut rows = [super::StatusRow::default(); 1];
        assert_eq!(capture(memory, packet, &mut rows), Outcome::Rows { len: 1 });
        assert_eq!(rows[0].model_number, 0x1ff);
        rows[0].camouflage
    };
    entry(&mut memory, 1, 0x16200, 9_000_000);
    assert_eq!(camouflage(&memory, &mut packet), shown(7));
    entry(&mut memory, 1, 0x16200, 9_000_001);
    assert_eq!(camouflage(&memory, &mut packet), shown(8));
    entry(&mut memory, 0, 0x16100, 7_499_999);
    entry(&mut memory, 1, 0x16200, 7_000_000);
    let mut unread = super::StatusPacket::with_capacities(super::StatusCapacities {
        modifiers: crate::modifier_accumulator::SnapshotCapacity {
            nodes: 1,
            entries: 1,
        },
        ..super::StatusCapacities::new(1)
    })
    .unwrap();
    assert_eq!(camouflage(&memory, &mut unread), none);
    entry(&mut memory, 0, 0x16100, 7_500_000);
    assert_eq!(camouflage(&memory, &mut packet), shown(7));
    for weight in [0, -1] {
        entry(&mut memory, 0, 0x16100, weight);
        entry(&mut memory, 1, 0x16200, weight);
        assert_eq!(camouflage(&memory, &mut unread), none);
    }
    entry(&mut memory, 0, 0x16100, 9_000_000);
    entry(&mut memory, 1, 0x16300, 1);
    assert_eq!(camouflage(&memory, &mut packet), shown(7));
    entry(&mut memory, 0, 0, 9_000_000);
    assert_eq!(camouflage(&memory, &mut unread), none);
    entry(&mut memory, 0, 0x16300, 9_000_000);
    assert_eq!(camouflage(&memory, &mut packet), None);
    entry(&mut memory, 0, 0x16100, 9_000_000);
    let define = memory
        .globals
        .remove(&acclimatization_data::CAMO_SHOW_AT_RVA.0)
        .unwrap();
    assert_eq!(camouflage(&memory, &mut packet), None);
    entry(&mut memory, 0, 0x16100, 0);
    entry(&mut memory, 1, 0x16200, 0);
    assert_eq!(camouflage(&memory, &mut packet), none);
    memory
        .globals
        .insert(acclimatization_data::CAMO_SHOW_AT_RVA.0, define);
    entry(&mut memory, 0, 0x16100, 9_000_000);
    assert_eq!(camouflage(&memory, &mut packet), shown(7));
    p64(&mut memory.bytes, object, 0);
    assert_eq!(camouflage(&memory, &mut packet), None);
}

#[test]
fn division_status_move_flags_read_exile_and_exfiltration_and_bans_are_their_own_read() {
    use crate::{carmy_leader, cunit, cunit_leader};
    use crate::csub_unit_definition as stats;
    const LEADER: usize = 0x20000;
    let mut memory = presentation_fixture();
    memory.bytes.resize(0x40000, 0);
    let run = |memory: &PresentationMemory| {
        let mut rows = [super::StatusRow::default(); 1];
        let outcome = super::walk_status(
            memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows,
        );
        (outcome, rows[0].move_flags)
    };
    type Owner<'o> = &'o dyn Fn(u32) -> Result<Option<u32>, &'static str>;
    let seeds_of = |memory: &PresentationMemory| {
        let mut seeds: Vec<_> = presentation_source()
            .iter()
            .map(|source| super::DivisionSeed {
                pointer: source.pointer,
                division: source.division,
                ..super::DivisionSeed::default()
            })
            .collect();
        super::capture_division_seeds(memory, &mut seeds);
        seeds
    };
    let read = |memory: &PresentationMemory, seeds: &[super::DivisionSeed], owner: Owner<'_>| {
        let mut packet = super::StatusPacket::new(1).unwrap();
        let mut rows = [super::RetreatBanRow::default(); 1];
        let outcome = packet.retreat_bans(
            memory,
            0,
            seeds,
            Outcome::Rows { len: 1 },
            owner,
            &mut rows,
            &mut |_| None,
        );
        (outcome, rows[0])
    };
    let bans =
        |memory: &PresentationMemory, owner: Owner<'_>| read(memory, &seeds_of(memory), owner);
    let rows = Outcome::Rows { len: 1 };
    assert_eq!(run(&memory), (rows, 0));
    memory.bytes[A1 + carmy::EXILED] = 1;
    memory.bytes[0x11000 + stats::CAN_EXFILTRATE_FROM_COAST] = 0x80;
    let base_flags =
        super::StatusRow::MOVE_EXILED | super::StatusRow::MOVE_CAN_EXFILTRATE_FROM_COAST;
    assert_eq!(run(&memory), (rows, base_flags));
    p64(&mut memory.bytes, A1 + carmy::AIR_SUPPLY, (-1_i64) as u64);
    assert_eq!(run(&memory), (rows, base_flags));
    p64(&mut memory.bytes, A1 + carmy::AIR_SUPPLY, 1);
    assert_eq!(
        run(&memory),
        (rows, base_flags | super::StatusRow::MOVE_NONCORE_AIR)
    );
    p64(&mut memory.bytes, A1 + carmy::AIR_SUPPLY, 0);
    assert_eq!(bans(&memory, &|_| Ok(Some(3))).0, Outcome::Rows { len: 0 });
    let b = &mut memory.bytes;
    p64(b, G1 + corders_group::LEADER, LEADER as u64);
    p64(b, LEADER, carmy_leader::VTABLE_RVA.0 as u64);
    p32(b, LEADER + cunit_leader::TYPE, cunit_leader::REFERENCE_TYPE);
    for (block, data, movement) in [
        (
            carmy_leader::MOVEMENT_MODIFIER,
            0x21000,
            (engine_executable::modifier_keys::ARMY_SPEED_FACTOR, -10_000_i64),
        ),
        (
            carmy_leader::SEPARATE_HQ_MOVEMENT_MODIFIER,
            0x21100,
            (engine_executable::modifier_keys::RIVER_CROSSING_FACTOR, 5_000),
        ),
    ] {
        array(b, LEADER + block + 0x10, data, 3);
        p32(b, data, movement.0);
        p64(b, data + 8, movement.1 as u64);
        p32(b, data + 16, carmy_leader::CANNOT_RETREAT_WHILE_DEFENDING);
        p64(b, data + 24, 1);
        p32(b, data + 32, carmy_leader::CANNOT_RETREAT_WHILE_ATTACKING);
        p64(b, data + 40, 0);
    }
    memory.globals.insert(
        crate::modifier_definition::TABLE_RVA.0,
        0x22000_u64.to_le_bytes().to_vec(),
    );
    assert_eq!(run(&memory), (rows, base_flags));
    array(
        &mut memory.bytes,
        A1 + cunit::COMBAT_REFERENCE_DATA,
        0x21800,
        1,
    );
    assert_eq!(run(&memory), (rows, base_flags));
    let (outcome, row) = bans(&memory, &|_| Ok(Some(3)));
    assert_eq!(outcome, rows);
    assert_eq!(
        (row.owner, row.bans),
        (3, carmy_leader::RETREAT_BANNED_DEFENDING)
    );
    let seeds = seeds_of(&memory);
    let mut packet = super::StatusPacket::new(1).unwrap();
    packet.retreat_bans(
        &memory,
        0,
        &seeds,
        Outcome::Rows { len: 1 },
        &|_| Ok(Some(3)),
        &mut [super::RetreatBanRow::default(); 1],
        &mut |_| None,
    );
    let division = seeds[0].division;
    assert_eq!(
        packet.commander_movement(division, super::COMMANDER_BLOCK_ORDINARY),
        Some([Some(-10_000), None, None, None, None, None])
    );
    assert_eq!(
        packet.commander_movement(division, super::COMMANDER_BLOCK_SEPARATE_HQ),
        Some([None, None, None, None, Some(5_000), None])
    );
    assert_eq!(
        packet.commander_movement(division, super::COMMANDER_BLOCK_NONE),
        Some([None; 6])
    );
    assert_eq!(
        packet.commander_movement(division + 1, super::COMMANDER_BLOCK_ORDINARY),
        None
    );
    assert_eq!(bans(&memory, &|_| Ok(None)).0, Outcome::Rows { len: 0 });
    let (outcome, row) = bans(&memory, &|_| Err("country link unreadable"));
    assert_eq!(
        (outcome, row),
        (
            Outcome::Truncated {
                len: 0,
                unread_rows: 1
            },
            super::RetreatBanRow::default()
        )
    );
    let mut seeds = seeds_of(&memory);
    seeds[0].roster_owner = None;
    assert_eq!(
        read(&memory, &seeds, &|_| Ok(Some(3))).0,
        Outcome::Truncated {
            len: 0,
            unread_rows: 1
        }
    );
    p64(&mut memory.bytes, LEADER, 0);
    assert!(matches!(
        bans(&memory, &|_| Ok(Some(3))).0,
        Outcome::Unavailable { .. }
    ));
    let seeds = seeds_of(&memory);
    let mut packet = super::StatusPacket::new(1).unwrap();
    let mut rows = [super::RetreatBanRow::default(); 1];
    let mut asked = Vec::new();
    let outcome = packet.retreat_bans(
        &memory,
        0,
        &seeds,
        Outcome::Rows { len: 1 },
        &|_| Ok(Some(3)),
        &mut rows,
        &mut |leader| {
            asked.push(leader);
            Some(carmy_leader::RetreatBans {
                leader,
                ordinary: carmy_leader::RETREAT_BANNED_ATTACKING,
                alternate: carmy_leader::RETREAT_BANNED_ATTACKING,
                movement: [[None; 6]; 2],
            })
        },
    );
    assert_eq!(asked, [LEADER]);
    assert_eq!(
        (outcome, rows[0].bans),
        (
            Outcome::Rows { len: 1 },
            carmy_leader::RETREAT_BANNED_ATTACKING
        )
    );
    assert_eq!(
        packet
            .commander_bans()
            .map(|bans| bans.map(|bans| bans.map(|bans| bans.leader)))
            .collect::<Vec<_>>(),
        [Ok(Some(LEADER))]
    );
}

#[test]
fn division_status_preserves_maxima_and_distinguishes_training_orders_and_attrition() {
    let mut memory = presentation_fixture();
    let mut rows = [super::StatusRow::default(); 1];
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Rows { len: 1 }
    );
    let row = rows[0];
    assert_eq!(
        (row.maximum_hit_points, row.maximum_organisation),
        (200_000, i64::MAX)
    );
    assert_eq!(
        (row.entrenchment, row.entrenchment_cap, row.supply_ratio),
        (i64::MIN, i64::MAX, -25)
    );
    assert_eq!(
        (
            row.attrition_threshold,
            row.attrition,
            row.has_order,
            row.exercising
        ),
        (500, 1, 0, 0)
    );
    memory.bytes[G1 + corders_group::TRAINING] = 1;
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(rows[0].exercising, 1);
    p64(&mut memory.bytes, A1 + carmy::STRENGTH, 100_000);
    p64(&mut memory.bytes, A1 + carmy::COUNTER_ATTRITION, 500);
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Rows { len: 1 }
    );
    assert_eq!((rows[0].attrition, rows[0].exercising), (0, 0));
    p64(&mut memory.bytes, A1 + carmy::ORDERS_GROUP, 0);
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(rows[0].has_order, 0);
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Truncated {
                len: 1,
                unread_rows: 3
            },
            &mut []
        ),
        Outcome::Truncated {
            len: 0,
            unread_rows: 4
        }
    );
}

#[derive(Default)]
struct MembershipTestSignals {
    stamps: std::cell::RefCell<std::collections::BTreeMap<usize, u64>>,
    calls: std::cell::Cell<usize>,
}

impl MembershipTestSignals {
    fn bump(&self, group: usize) {
        *self.stamps.borrow_mut().entry(group).or_insert(0) += 1;
    }
}

impl crate::corders_group_member::MembershipSignals for MembershipTestSignals {
    fn available(&self) -> bool {
        true
    }

    fn group(&self, receiver: usize, _slot: usize) -> Option<((u64, u64), usize)> {
        self.calls.set(self.calls.get() + 1);
        (receiver != 0).then(|| {
            (
                (1, self.stamps.borrow().get(&receiver).copied().unwrap_or(0)),
                receiver,
            )
        })
    }
}

fn membership_signal_fixture() -> (PresentationMemory, [super::DivisionSeed; 2]) {
    use crate::corder_instance as order;
    let mut memory = presentation_fixture();
    array(
        &mut memory.bytes,
        G1 + corders_group::PRIMARY_ORDER_DATA,
        0x17000,
        1,
    );
    p64(&mut memory.bytes, 0x17000, 0x18000);
    p64(&mut memory.bytes, 0x18000, order::VTABLE_RVA.0 as u64);
    p64(&mut memory.bytes, 0x18000 + order::OWNER, G1 as u64);
    array(
        &mut memory.bytes,
        0x18000 + order::ASSIGNED_MEMBER_DATA,
        0x19000,
        2,
    );
    let seeds = [A1, A2].map(|pointer| super::DivisionSeed {
        pointer,
        division: pointer as u64,
        orders_group: Some(G1),
        ..Default::default()
    });
    for (index, seed) in seeds.iter().enumerate() {
        p64(
            &mut memory.bytes,
            0x19000 + index * 8,
            (seed.pointer + cunit::SCHEDULED_MEMBER) as u64,
        );
    }
    (memory, seeds)
}

fn membership_test_packet(seeds: &[super::DivisionSeed]) -> super::StatusPacket {
    let mut packet = super::StatusPacket::new(seeds.len()).unwrap();
    for seed in seeds {
        packet.units.push(super::StatusUnitInputs {
            division: seed.division,
            group: seed.orders_group.unwrap(),
            ..Default::default()
        });
    }
    packet.outcome = Outcome::Rows { len: seeds.len() };
    packet
}

fn signaled_membership(
    memory: &impl engine_native_memory::Memory,
    seeds: &[super::DivisionSeed],
    cache: &mut super::status_membership::Cache,
    signals: &impl crate::corders_group_member::MembershipSignals,
) -> super::StatusPacket {
    let mut packet = membership_test_packet(seeds);
    cache
        .acquire(memory, 0, seeds, &mut packet, signals)
        .unwrap();
    packet
}

#[test]
fn status_membership_carries_without_native_reads_and_reacquires_own_writes() {
    let (mut source, seeds) = membership_signal_fixture();
    let signals = MembershipTestSignals::default();
    let mut cache = super::status_membership::Cache::default();
    for _ in 0..2 {
        signaled_membership(&source, &seeds, &mut cache, &signals);
    }
    let observed = ObservedMovementMemory {
        source: &source,
        reads: Default::default(),
        fault: None,
    };
    let packet = signaled_membership(&observed, &seeds, &mut cache, &signals);
    for unit in &packet.units {
        assert_eq!(unit.has_order, Some(Ok(true)));
        assert_eq!(unit.membership, usize::MAX);
    }
    #[cfg(not(feature = "order_membership_oracle"))]
    assert!(observed.reads.borrow().is_empty());
    array(
        &mut source.bytes,
        0x18000 + crate::corder_instance::ASSIGNED_MEMBER_DATA,
        0x19000,
        0,
    );
    signals.bump(G1);
    let packet = signaled_membership(&source, &seeds, &mut cache, &signals);
    assert!(
        packet
            .units
            .iter()
            .all(|unit| unit.has_order == Some(Ok(false)) && unit.membership != usize::MAX)
    );
}

#[test]
fn status_membership_packet_preserves_rows_gaps_and_later_scalar_faults() {
    use crate::{corder_instance as order, corders_group_member::MembershipPacket, cunit};
    let mut memory = presentation_fixture();
    array(
        &mut memory.bytes,
        G1 + corders_group::PRIMARY_ORDER_DATA,
        0x17000,
        1,
    );
    p64(&mut memory.bytes, 0x17000, 0x18000);
    p64(&mut memory.bytes, 0x18000, order::VTABLE_RVA.0 as u64);
    p64(&mut memory.bytes, 0x18000 + order::OWNER, G1 as u64);
    array(
        &mut memory.bytes,
        0x18000 + order::ASSIGNED_MEMBER_DATA,
        0x19000,
        1,
    );
    p64(
        &mut memory.bytes,
        0x19000,
        (A1 + cunit::SCHEDULED_MEMBER) as u64,
    );
    let mut cache = MembershipPacket::new(8, 8, 8, 8);
    let mut direct = [super::StatusRow::default(); 1];
    let mut cached = direct;
    for outcome in [
        Outcome::Rows { len: 1 },
        Outcome::Truncated {
            len: 1,
            unread_rows: 3,
        },
    ] {
        assert_eq!(
            super::walk_status_with_membership(
                &memory,
                0,
                GS,
                &presentation_source(),
                outcome,
                &mut cached,
                &mut cache
            ),
            super::walk_status(&memory, 0, GS, &presentation_source(), outcome, &mut direct),
        );
        assert_eq!(cached, direct);
        assert_eq!(cached[0].has_order, 1);
    }
    let observed = ObservedMovementMemory {
        source: &memory,
        reads: Default::default(),
        fault: Some(A1 + carmy::COUNTER_ATTRITION),
    };
    assert!(matches!(
        super::walk_status_with_membership(
            &observed,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut cached,
            &mut cache
        ),
        Outcome::Unavailable { .. }
    ));
    assert_eq!(
        observed
            .reads
            .borrow()
            .iter()
            .filter(|&&address| address == 0x19000)
            .count(),
        1,
        "membership retains its first acquired bytes before a later scalar fails"
    );
    p64(&mut memory.bytes, 0x19000, A1 as u64);
    assert_eq!(
        super::walk_status_with_membership(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut cached,
            &mut cache
        ),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(
        cached[0].has_order, 0,
        "the failed prior pass cannot retain a cached member"
    );
    let unavailable = Outcome::Unavailable {
        reason: "source gap",
    };
    assert_eq!(
        super::walk_status_with_membership(
            &memory,
            0,
            GS,
            &[],
            unavailable,
            &mut cached,
            &mut cache
        ),
        unavailable
    );
}

#[test]
fn status_packet_preserves_raw_maxima_through_owned_projection() {
    let mut memory = presentation_fixture();
    let source = presentation_source()[0];
    p64(
        &mut memory.bytes,
        0x11000 + crate::csub_unit_definition::MAXIMUM_STRENGTH,
        99,
    );
    let mut seeds = [super::DivisionSeed {
        pointer: source.pointer,
        division: source.division,
        ..super::DivisionSeed::default()
    }];
    super::capture_division_seeds(&memory, &mut seeds);
    let mut first = super::StatusPacket::with_capacities(super::StatusCapacities {
        modifiers: crate::modifier_accumulator::SnapshotCapacity {
            nodes: 1,
            entries: 1,
        },
        ..super::StatusCapacities::new(2)
    })
    .unwrap();
    assert_eq!(
        first.capture(&memory, 0, GS, &seeds, Outcome::Rows { len: 1 }),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(first.maxima[0].strength, 99);
    let mut first_rows = [super::StatusRow::default(); 1];
    assert_eq!(first.project(&mut first_rows), first.outcome());
    p64(
        &mut memory.bytes,
        0x11000 + crate::csub_unit_definition::MAXIMUM_STRENGTH,
        50,
    );
    let mut second = super::StatusPacket::with_capacities(super::StatusCapacities {
        modifiers: crate::modifier_accumulator::SnapshotCapacity {
            nodes: 1,
            entries: 1,
        },
        ..super::StatusCapacities::new(2)
    })
    .unwrap();
    assert_eq!(
        second.capture(&memory, 0, GS, &seeds, Outcome::Rows { len: 1 }),
        first.outcome()
    );
    let mut second_rows = [super::StatusRow::default(); 1];
    second.project(&mut second_rows);
    assert_eq!(
        first_rows, second_rows,
        "both raw maxima clamp to the native minimum"
    );
    assert_eq!(second.maxima[0].strength, 50);
    let mut projected_again = [super::StatusRow::default(); 1];
    first.project(&mut projected_again);
    assert_eq!(
        projected_again, first_rows,
        "projection has only owned inputs"
    );
}

#[test]
fn division_status_supply_grace_preserves_signed_words_and_owned_seed_failures() {
    let mut memory = presentation_fixture();
    let source = presentation_source()[0];
    let maximum = 9_007_199_254_740_993_i64;
    let remaining = -1_234_567_i64;
    p64(
        &mut memory.bytes,
        A1 + carmy::MAXIMUM_SUPPLY_GRACE,
        maximum as u64,
    );
    p64(
        &mut memory.bytes,
        A1 + carmy::REMAINING_SUPPLY_GRACE,
        remaining as u64,
    );
    p64(
        &mut memory.bytes,
        A1 + crate::carmy_combat_inputs::NAME_GROUP_MEMBER,
        0x12345,
    );
    let mut seeds = [super::DivisionSeed {
        pointer: source.pointer,
        division: source.division,
        ..Default::default()
    }];
    super::capture_division_seeds(&memory, &mut seeds);
    assert_eq!(seeds[0].name_member, Some(0x12345));
    assert_eq!(seeds[0].supply_grace_maximum, Some(maximum));
    assert_eq!(seeds[0].supply_grace_remaining, Some(remaining));
    p64(&mut memory.bytes, A1 + carmy::MAXIMUM_SUPPLY_GRACE, 0);
    p64(&mut memory.bytes, A1 + carmy::REMAINING_SUPPLY_GRACE, 0);
    let mut packet = super::StatusPacket::new(1).unwrap();
    let mut rows = [super::StatusRow::default(); 1];
    assert_eq!(
        packet.capture(&memory, 0, GS, &seeds, Outcome::Rows { len: 1 }),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(packet.project(&mut rows), Outcome::Rows { len: 1 });
    assert_eq!(
        (rows[0].supply_grace_maximum, rows[0].supply_grace_remaining),
        (maximum, remaining)
    );
    for (maximum_failed, reason) in [
        (true, "division maximum supply grace unreadable"),
        (false, "division remaining supply grace unreadable"),
    ] {
        let mut failed = seeds;
        if maximum_failed {
            failed[0].supply_grace_maximum = None;
        } else {
            failed[0].supply_grace_remaining = None;
        }
        assert_eq!(
            packet.capture(&memory, 0, GS, &failed, Outcome::Rows { len: 1 }),
            Outcome::Unavailable { reason }
        );
    }
}

#[test]
fn division_status_invalid_order_reason_is_lazy_raw_and_field_local() {
    let mut memory = presentation_fixture();
    let mut packet = super::StatusPacket::new(1).unwrap();
    let mut rows = [super::StatusRow::default(); 1];
    let reason_address = A1 + cunit::INVALID_ORDERS_REASON;
    for raw in [i32::MIN, -1, 0, 1, 7, 8, i32::MAX] {
        memory.bytes[A1 + carmy::INVALID_ORDERS] = 0xff;
        p32(&mut memory.bytes, reason_address, raw as u32);
        let mut seeds = [super::DivisionSeed {
            pointer: A1,
            division: presentation_source()[0].division,
            ..Default::default()
        }];
        super::capture_division_seeds(&memory, &mut seeds);
        let observed = ScalarBatchMemory::new(&memory);
        assert_eq!(
            packet.capture(&observed, 0, GS, &seeds, Outcome::Rows { len: 1 }),
            Outcome::Rows { len: 1 }
        );
        assert_eq!(
            observed
                .reads
                .borrow()
                .iter()
                .filter(|&&(at, _)| at == reason_address)
                .count(),
            1
        );
        drop(observed);
        p32(&mut memory.bytes, reason_address, 42);
        assert_eq!(packet.project(&mut rows), Outcome::Rows { len: 1 });
        assert_eq!(rows[0].invalid_orders_reason, Some(raw));

        let observed = ScalarBatchMemory::new(&memory);
        observed.fault.set(Some(reason_address));
        assert_eq!(
            packet.capture(&observed, 0, GS, &seeds, Outcome::Rows { len: 1 }),
            Outcome::Rows { len: 1 }
        );
        assert_eq!(packet.project(&mut rows), Outcome::Rows { len: 1 });
        assert_eq!(rows[0].invalid_orders_reason, None);
        assert_eq!(rows[0].invalid_orders, 0xff);
        assert_eq!(rows[0].entrenchment, i64::MIN);
        assert_eq!(rows[0].maximum_hit_points, 200_000);

        seeds[0].invalid_orders = Some(0);
        observed.reads.borrow_mut().clear();
        assert_eq!(
            packet.capture(&observed, 0, GS, &seeds, Outcome::Rows { len: 1 }),
            Outcome::Rows { len: 1 }
        );
        assert_eq!(packet.project(&mut rows), Outcome::Rows { len: 1 });
        assert_eq!(rows[0].invalid_orders_reason, None);
        assert!(
            observed
                .reads
                .borrow()
                .iter()
                .all(|&(at, _)| at != reason_address)
        );
    }
}

#[test]
fn exercise_level_gates_honor_ai_stop_at_maximum_and_wrapping_manpower() {
    let mut memory = presentation_fixture();
    memory.bytes[G1 + corders_group::TRAINING] = 1;
    array(&mut memory.bytes, A1 + carmy::MANPOWER_DATA, 0x16000, 2);
    p32(&mut memory.bytes, 0x16004, 40);
    p32(&mut memory.bytes, 0x1600c, 60);
    p64(&mut memory.bytes, A1 + carmy::EXPERIENCE, 20_000);
    assert_eq!(super::exercise_level(&memory, 0, A1), Ok(2));
    assert_eq!(super::exercising(&memory, 0, GS, A1, G1, 200_000), Ok(true));
    memory.bytes[G1 + corders_group::STOP_AT_MAXIMUM] = 1;
    assert_eq!(
        super::exercising(&memory, 0, GS, A1, G1, 200_000),
        Ok(false)
    );
    memory.bytes[G1 + corders_group::STOP_AT_MAXIMUM] = 0;
    memory.bytes[0x15011] = 1;
    assert_eq!(
        super::exercising(&memory, 0, GS, A1, G1, 200_000),
        Ok(false)
    );
    memory.bytes[0x15001] = 1;
    assert_eq!(super::exercising(&memory, 0, GS, A1, G1, 200_000), Ok(true));
    p32(&mut memory.bytes, 0x16004, i32::MAX as u32);
    p32(&mut memory.bytes, 0x1600c, 1);
    assert_eq!(super::exercise_level(&memory, 0, A1), Ok(0));
}

#[test]
fn attrition_counter_uses_effective_country_modifier_and_rejects_unknown_feature_gates() {
    use crate::modifier_definition as metadata;
    use engine_native_parts::modifier_entry;
    let mut memory = presentation_fixture();
    array(
        &mut memory.bytes,
        C1 + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR,
        0x18000,
        1,
    );
    p32(&mut memory.bytes, 0x18000, 0x54);
    p64(
        &mut memory.bytes,
        0x18000 + modifier_entry::VALUE,
        1_000_000,
    );
    let entry = 0x0100_0000 + 0x54 * metadata::STRIDE;
    memory.globals.insert(
        metadata::TABLE_RVA.0,
        0x0100_0000_u64.to_le_bytes().to_vec(),
    );
    memory.globals.insert(
        entry + metadata::FLAGS,
        metadata::CLAMP_MAXIMUM.to_le_bytes().to_vec(),
    );
    memory.globals.insert(
        entry + metadata::FEATURE_SELECTOR,
        0_u32.to_le_bytes().to_vec(),
    );
    let mut rows = [super::StatusRow::default(); 1];
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Rows { len: 1 }
    );
    assert_eq!((rows[0].attrition_threshold, rows[0].attrition), (1000, 0));
    memory
        .globals
        .insert(entry + metadata::FLAGS, 0_u32.to_le_bytes().to_vec());
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(rows[0].attrition_threshold, 5500);
    p64(
        &mut memory.bytes,
        0x18000 + modifier_entry::VALUE,
        -200_000_i64 as u64,
    );
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Rows { len: 1 }
    );
    assert_eq!(rows[0].attrition_threshold, 0);
    memory.globals.insert(
        entry + metadata::FEATURE_SELECTOR,
        1_u32.to_le_bytes().to_vec(),
    );
    assert_eq!(
        super::walk_status(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows
        ),
        Outcome::Unavailable {
            reason: "attrition modifier needs unproved feature callback"
        }
    );
}

#[test]
fn presentation_supporting_reads_authenticate_maxima_country_sets_and_player_fallback() {
    use crate::{cgame_state, cland_combatant};
    use crate::csub_unit_definition as stats;
        let mut memory = presentation_fixture();
    p64(
        &mut memory.bytes,
        0x11000 + stats::MAXIMUM_STRENGTH,
        i64::MIN as u64,
    );
    p64(&mut memory.bytes, 0x11000 + stats::MAXIMUM_ORGANISATION, 99);
    assert_eq!(stats::division_maxima(&memory, 0, 0x11000), Ok((100, 100)));
    assert!(stats::division_maxima(&memory, 0, 0).is_err());
    assert!(stats::division_maxima(&memory, usize::MAX, 0x11000).is_err());
    p64(&mut memory.bytes, 0x11000, 0);
    assert!(stats::division_maxima(&memory, 0, 0x11000).is_err());
    p64(
        &mut memory.bytes,
        0x17000 + cland_combatant::COUNTRIES,
        0x18000,
    );
    p32(&mut memory.bytes, 0x18000, 3);
    assert_eq!(
        cland_combatant::contains_country(&memory, 0, GS, 0x17000, 1),
        Ok(true)
    );
    assert_eq!(
        cland_combatant::contains_country(&memory, 0, GS, 0x17000, 2),
        Ok(false)
    );
    p64(&mut memory.bytes, 0x18010, 0x18000);
    assert!(cland_combatant::contains_country(&memory, 0, GS, 0x17000, 2).is_err());
    p32(&mut memory.bytes, 0x18000, 12345);
    assert!(cland_combatant::contains_country(&memory, 0, GS, 0x17000, 2).is_err());
    array(&mut memory.bytes, GS + cgame_state::HUMAN_STATUS, 0, 0);
    array(&mut memory.bytes, GS + 0xf8, 0x19000, 1);
    p64(&mut memory.bytes, 0x19000, crate::chuman_layout::VTABLE_RVA.0 as u64);
    p32(&mut memory.bytes, 0x19000 + crate::chuman_layout::COUNTRY_TAG, 3);
    assert_eq!(
        cgame_state::autonomous_country(&memory, 0, GS, 1),
        Ok(false)
    );
    assert_eq!(cgame_state::autonomous_country(&memory, 0, GS, 2), Ok(true));
    p64(&mut memory.bytes, 0x19000, 0);
    assert!(cgame_state::autonomous_country(&memory, 0, GS, 1).is_err());
}

#[test]
fn movement_rejects_a_null_next_province() {
    let mut memory = presentation_fixture();
    let mut rows = [super::MovementRow::default(); 1];
    array(
        &mut memory.bytes,
        A1 + crate::cunit::ORDINARY_ROUTE_DATA,
        0x16000,
        1,
    );
    assert_eq!(
        super::walk_movement(
            &memory,
            0,
            GS,
            &presentation_source(),
            Outcome::Rows { len: 1 },
            &mut rows,
            &mut [0]
        )
        .outcome,
        Outcome::Unavailable {
            reason: "nonempty movement route has null next province"
        }
    );
}

#[test]
fn linux_supply_bypass_ignores_the_windows_byte() {
    use super::{NONCORE_SUPPLY_BYPASS, linux_noncore_supply_bypass};
    const LINUX_GATE: usize = 0x2a;
    let mut header = [0; NONCORE_SUPPLY_BYPASS + 1];
    header[NONCORE_SUPPLY_BYPASS] = 1;
    assert_eq!(linux_noncore_supply_bypass(&header), Ok(0));
    header[NONCORE_SUPPLY_BYPASS] = 0;
    header[LINUX_GATE] = 1;
    assert_eq!(linux_noncore_supply_bypass(&header), Ok(1));
    assert!(linux_noncore_supply_bypass(&header[..LINUX_GATE]).is_err());
}

#[test]
fn division_seeds_gather_supply_days_bypass_and_fuel() {
    use super::*;
    const POINTER: usize = 0x100;
    let mut bytes = vec![0_u8; 0x800];
    bytes[POINTER + NONCORE_SUPPLY_BYPASS] = 1;
    bytes[POINTER + AIR_SUPPLY..POINTER + AIR_SUPPLY + 8]
        .copy_from_slice(&7_654_321_i64.to_le_bytes());
    bytes[POINTER + OUT_OF_SUPPLY_DAYS..POINTER + OUT_OF_SUPPLY_DAYS + 4]
        .copy_from_slice(&(-3_i32).to_le_bytes());
    bytes[POINTER + FUEL_CANDIDATE..POINTER + FUEL_CANDIDATE + 8]
        .copy_from_slice(&1_234_567_i64.to_le_bytes());
    bytes[POINTER + cunit::THEATRE..POINTER + cunit::THEATRE + 8]
        .copy_from_slice(&0x7000_1230_u64.to_le_bytes());
    bytes[POINTER + cunit::QUEUED_ACTION_COUNT..POINTER + cunit::QUEUED_ACTION_COUNT + 4]
        .copy_from_slice(&2_i32.to_le_bytes());
    let memory = engine_native_memory::memory::SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut seeds = [DivisionSeed {
        pointer: POINTER,
        division: 1,
        ..Default::default()
    }];
    capture_division_seeds(&memory, &mut seeds);
    assert_eq!(
        (
            seeds[0].noncore_supply_bypass,
            seeds[0].air_supply,
            seeds[0].out_of_supply_days,
            seeds[0].fuel
        ),
        (Some(1), Some(7_654_321), Some(-3), Some(1_234_567))
    );
    assert_eq!(
        (seeds[0].theatre, seeds[0].queued_actions),
        (Some(0x7000_1230), Some(2))
    );
    let short = engine_native_memory::memory::SliceMemory {
        base: 0,
        bytes: &bytes[..POINTER + FUEL_CANDIDATE + 4],
    };
    let mut seeds = [DivisionSeed {
        pointer: POINTER,
        division: 1,
        ..Default::default()
    }];
    capture_division_seeds(&short, &mut seeds);
    assert_eq!(seeds[0].fuel, None);
    assert_eq!(seeds[0].out_of_supply_days, Some(-3));
}

#[test]
fn strategic_action_owned_movement_matches_direct_and_withholds_only_the_glyph() {
    use crate::{cstate, cunit};
    use crate::modifier_definition;
    use engine_executable::modifier_keys as keys;
    const STATE: usize = 0x1a000;
    const BUCKET: usize = 0x1b000;
    const VALUES: usize = 0x1c000;
    const DEFINITIONS: usize = 0x21000;
    let mut memory = shared_geometry_fixture();
    p64(&mut memory.bytes, A1 + cunit::MOVEMENT_TARGET, 0);
    p32(&mut memory.bytes, A1 + cunit::EXPEDITIONARY_OWNER, 2);
    memory.bytes[A1 + cunit::RETREAT] = 0;
    memory.bytes[A1 + cunit::STRATEGIC_REDEPLOYMENT] = 1;
    p64(&mut memory.bytes, P1 + cprovince::STATE, STATE as u64);
    p64(&mut memory.bytes, STATE, cstate::VTABLE_RVA.0 as u64);
    p32(&mut memory.bytes, STATE + cstate::CONTROLLER, 2);
    p64(
        &mut memory.bytes,
        STATE + cstate::COUNTRY_MODIFIERS,
        BUCKET as u64,
    );
    array(&mut memory.bytes, STATE + cstate::BASE_MODIFIERS, VALUES, 2);
    p32(
        &mut memory.bytes,
        VALUES,
        keys::DISABLE_STRATEGIC_REDEPLOYMENT,
    );
    p32(
        &mut memory.bytes,
        VALUES + 16,
        keys::DISABLE_STRATEGIC_REDEPLOYMENT_FOR_CONTROLLER,
    );
    p64(&mut memory.bytes, VALUES + 24, 17);
    memory.globals.insert(
        modifier_definition::TABLE_RVA.0,
        (DEFINITIONS as u64).to_le_bytes().to_vec(),
    );
    memory.globals.insert(
        DEFINITIONS,
        vec![
            0;
            (keys::DISABLE_STRATEGIC_REDEPLOYMENT_FOR_CONTROLLER as usize + 1)
                * modifier_definition::STRIDE
        ],
    );
    let sources = presentation_source();
    let run = |fault| {
        let observed = ScalarBatchMemory::new(&memory);
        observed.fault.set(fault);
        let mut expected = [super::MovementRow::default(); 1];
        let mut actual = expected;
        let mut expected_paths = [0; 2];
        let mut actual_paths = expected_paths;
        let direct = super::walk_movement(
            &observed,
            0,
            GS,
            &sources,
            Outcome::Rows { len: 1 },
            &mut expected,
            &mut expected_paths,
        );
        let owned = owned_movement_fixture_run(&observed, &sources, &mut actual, &mut actual_paths);
        assert_eq!(
            (direct, expected, expected_paths),
            (owned, actual, actual_paths)
        );
        (owned.outcome, actual[0])
    };
    let (outcome, row) = run(None);
    assert_eq!(outcome, Outcome::Rows { len: 1 });
    assert_eq!(
        row.strategic_action,
        super::StrategicAction::Available(super::StrategicRedeploymentInputs {
            country_modifier: 0,
            state_modifier: Some(0),
            friendly_state_modifier: Some(17),
        })
    );
    assert_eq!(run(Some(VALUES + 24)).0, Outcome::Rows { len: 1 });
    let (_, withheld) = run(Some(VALUES + 24));
    assert_eq!(
        withheld.strategic_action,
        super::StrategicAction::Withheld(super::StrategicActionFailure::FriendlyStateModifier)
    );
    assert_eq!(
        (
            withheld.source,
            withheld.target,
            withheld.path_total,
            withheld.strategic_redeployment
        ),
        (
            row.source,
            row.target,
            row.path_total,
            row.strategic_redeployment
        )
    );
}

mod unit_combat_reference_tests;

#[test]
fn movement_speed_keys_read_the_priority_sub_unit_then_its_categories_in_order() {
    use crate::csub_unit_definition as unit;
    const UNIT: usize = 0x1a000;
    const CATEGORIES: usize = 0x2c000;
    let mut memory = normal_route_fixture();
    let b = &mut memory.bytes;
    p32(b, UNIT + unit::SPEED_MODIFIER_KEY, 0x31);
    array(b, UNIT + unit::CATEGORIES, CATEGORIES, 4);
    for (slot, category, key) in [
        (0, 0x2c100, 0x40_u32),
        (1, 0x2c200, 0),
        (2, 0x2c100, 0x40),
        (3, 0x2c300, 0x41),
    ] {
        p64(b, CATEGORIES + slot * 8, category as u64);
        p32(b, category + unit::CATEGORY_MODIFIER_KEY, key);
    }
    let mut keys = vec![7];
    super::movement_speed_keys(&memory, 0, T1, &mut keys).unwrap();
    assert_eq!(keys, [7, 0x31, 0x40, 0x40, 0x41]);
    p32(&mut memory.bytes, UNIT + unit::SPEED_MODIFIER_KEY, 0);
    keys.clear();
    super::movement_speed_keys(&memory, 0, T1, &mut keys).unwrap();
    assert_eq!(keys, [0x40, 0x40, 0x41]);
    p64(&mut memory.bytes, CATEGORIES + 3 * 8, 0x7fff_0000);
    let mut keys = vec![7];
    assert!(super::movement_speed_keys(&memory, 0, T1, &mut keys).is_err());
    assert_eq!(keys, [7]);
    assert!(super::movement_speed_key_demands(&memory, 0, T1, &mut keys).is_err());
    assert_eq!(keys, [7, 0x40, 0x40]);
    p32(&mut memory.bytes, UNIT + unit::SPEED_MODIFIER_KEY, 0x31);
    p32(
        &mut memory.bytes,
        UNIT + unit::CATEGORIES + engine_native_memory::cpdx_array::COUNT,
        5,
    );
    let mut keys = vec![7];
    assert!(super::movement_speed_key_demands(&memory, 0, T1, &mut keys).is_err());
    assert_eq!(keys, [7, 0x31]);
    let mut keys = vec![7];
    assert!(super::movement_speed_keys(&memory, 0, T1, &mut keys).is_err());
    assert_eq!(keys, [7]);
}

#[test]
fn exact_organisation_capture_keeps_hostile_later_land_edges_and_independent_refusals() {
    use super::*;
        use crate::crelation::status as relation;
    const LAST: usize = 0x2e000;
    const DEFINITION: usize = 0x2e200;
    const DIPLOMACY: usize = 0x2d000;
    const RELATIONS: usize = 0x2d200;
    const RELATION: usize = 0x2d300;
    const WAR: usize = 0x2d500;
    let mut source = normal_route_fixture();
    let b = &mut source.bytes;
    array(b, GS + crate::cgame_state::PROVINCES, PROVINCES, 5);
    p64(b, PROVINCES + 4 * 8, LAST as u64);
    p64(b, LAST, cprovince::VTABLE_RVA.0 as u64);
    p32(b, LAST + cprovince::ID, 4);
    p64(b, LAST + cprovince::DEFINITION, DEFINITION as u64);
    p32(b, DEFINITION + crate::cprovince::definition::ID, 4);
    b[DEFINITION + crate::cprovince::definition::TERRAIN_FLAGS] = 1;
    b[0x18600 + crate::cprovince::definition::TERRAIN_FLAGS] = 0;
    p32(b, LAST + cprovince::CONTROLLER, 2);
    p64(b, C2 + ccountry::DIPLOMACY_STATUS, DIPLOMACY as u64);
    p64(b, DIPLOMACY, engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA.0 as u64);
    p64(b, DIPLOMACY + engine_native_parts::cdiplomacy_status_layout::COUNTRY, C2 as u64);
    array(b, DIPLOMACY + engine_native_parts::cdiplomacy_status_layout::RELATIONS, RELATIONS, 4);
    p64(b, RELATIONS + 8, RELATION as u64);
    p64(b, RELATION, relation::VTABLE_RVA.0 as u64);
    p64(b, RELATION + relation::DIPLOMACY_STATUS, DIPLOMACY as u64);
    p32(b, RELATION + relation::TARGET_COUNTRY, 3);
    p64(b, RELATION + relation::WAR_RELATION, WAR as u64);
    p64(b, WAR, crate::cwar_relation::VTABLE_RVA.0 as u64);
    p32(
        b,
        WAR + crate::crelation::TYPE_ID,
        engine_sites::FixedToken::WarRelation.id(),
    );
    array(b, A1 + cunit::ORDINARY_ROUTE_DATA, 0x1f000, 3);
    p32(b, 0x1f000, 2);
    p32(b, 0x1f004, 3);
    p32(b, 0x1f008, 4);
    let mut header = [0; 16];
    header
        .copy_from_slice(&b[A1 + cunit::ORDINARY_ROUTE_DATA..A1 + cunit::ORDINARY_ROUTE_DATA + 16]);
    let seed = DivisionSeed {
        pointer: A1,
        ordinary_route: Some(header),
        location: Some(P1),
        naval_transfer_membership: Some(0),
        strategic_redeployment: Some(0),
        organisation: Some(0),
        ..Default::default()
    };
    let mut packet = StatusPacket::vacant();
    packet.units.push(StatusUnitInputs::default());
    packet
        .maxima
        .push(crate::csub_unit_definition::DivisionMaxima {
            organisation: 1_000_000,
            ..Default::default()
        });
    assert_eq!(
        packet.capture_movement_organisation(&source, 0, GS, &[seed]),
        0
    );
    assert_eq!(
        packet.units[0].movement_organisation,
        Some(Some([0, 1_000_000]))
    );
    source.bytes[0x12000 + crate::cprovince::definition::TERRAIN_FLAGS] =
        crate::cprovince::definition::LAKE_FLAG;
    source.bytes[0x18600 + crate::cprovince::definition::TERRAIN_FLAGS] =
        crate::cprovince::definition::LAND_FLAG;
    assert_eq!(
        packet.capture_movement_organisation(&source, 0, GS, &[seed]),
        0
    );
    assert_eq!(
        packet.units[0].movement_organisation,
        Some(Some([0, 1_000_000]))
    );
    source.bytes[0x12000 + crate::cprovince::definition::TERRAIN_FLAGS] =
        crate::cprovince::definition::LAND_FLAG;
    p32(&mut source.bytes, 0x1f000, 99);
    assert_eq!(
        packet.capture_movement_organisation(&source, 0, GS, &[seed]),
        1
    );
    assert_eq!(
        packet.units[0].movement_organisation,
        Some(Some([0, 1_000_000]))
    );
    let transfer = DivisionSeed {
        naval_transfer_membership: Some(1),
        organisation: None,
        location: None,
        ..seed
    };
    assert_eq!(
        packet.capture_movement_organisation(&source, 0, GS, &[transfer]),
        0
    );
    assert_eq!(packet.units[0].movement_organisation, Some(None));
    source.bytes[0x18600 + crate::cprovince::definition::TERRAIN_FLAGS] = 0;
    source.bytes[0x12000 + crate::cprovince::definition::TERRAIN_FLAGS] = 0;
    p32(&mut source.bytes, 0x1f000, 2);
    let mut sea_header = header;
    sea_header[12..16].copy_from_slice(&1_u32.to_le_bytes());
    let sea = DivisionSeed {
        ordinary_route: Some(sea_header),
        naval_transfer_membership: None,
        organisation: None,
        ..seed
    };
    assert_eq!(
        packet.capture_movement_organisation(&source, 0, GS, &[sea]),
        0
    );
    assert_eq!(packet.units[0].movement_organisation, Some(None));
}

fn model_inputs_test_capture(
    memory: &impl engine_native_memory::Memory,
    sources: &[crate::cequipment_variant::pool::DivisionSource],
) -> (super::ModelInputsReport, Vec<super::ModelInputsRow>) {
    model_inputs_after_seeds(memory, memory, sources)
}

fn model_inputs_after_seeds(
    seed_memory: &impl engine_native_memory::Memory,
    memory: &impl engine_native_memory::Memory,
    sources: &[crate::cequipment_variant::pool::DivisionSource],
) -> (super::ModelInputsReport, Vec<super::ModelInputsRow>) {
    let mut seeds: Vec<_> = sources
        .iter()
        .map(|source| super::DivisionSeed {
            pointer: source.pointer,
            division: source.division,
            ..super::DivisionSeed::default()
        })
        .collect();
    super::capture_division_seeds(seed_memory, &mut seeds);
    let mut packet = super::StatusPacket::new(0).unwrap();
    let mut rows = vec![super::ModelInputsRow::default(); seeds.len()];
    let report = packet.capture_model_inputs(
        memory,
        0,
        GS,
        &seeds,
        Outcome::Rows { len: seeds.len() },
        &mut rows,
    );
    (report, rows)
}

fn status_model_columns(memory: &PresentationMemory) -> Option<super::ModelInputsRow> {
    let mut rows = [super::StatusRow::default(); 1];
    let outcome = super::walk_status(
        memory,
        0,
        GS,
        &presentation_source(),
        Outcome::Rows { len: 1 },
        &mut rows,
    );
    (outcome == Outcome::Rows { len: 1 }).then_some(super::ModelInputsRow {
        division: rows[0].division,
        model_number: Some(rows[0].model_number),
        camouflage: rows[0].camouflage,
        exercising: Some(rows[0].exercising),
    })
}

#[test]
fn model_inputs_equal_division_status_and_fail_only_their_own_field() {
    use crate::acclimatization_category;
    use engine_native_parts::acclimatization_data;
    let mut memory = presentation_fixture();
    p32(
        &mut memory.bytes,
        A1 + carmy::RETAINED_VISUAL_VARIANT,
        0x1ff,
    );
    let object = A1 + carmy::ACCLIMATIZATION;
    array(
        &mut memory.bytes,
        object + acclimatization_data::DATA,
        0x16000,
        2,
    );
    p64(
        &mut memory.bytes,
        object + acclimatization_data::MAXIMUM,
        15_000_000,
    );
    memory.globals.insert(
        acclimatization_data::CAMO_SHOW_AT_RVA.0,
        50_000_i64.to_le_bytes().to_vec(),
    );
    for (index, category, token, weight) in [
        (0, 0x16100_usize, 7_u32, 9_000_000_u64),
        (1, 0x16200, 8, 8_000_000),
    ] {
        p64(&mut memory.bytes, 0x16000 + index * 16, category as u64);
        p64(&mut memory.bytes, 0x16008 + index * 16, weight);
        p32(
            &mut memory.bytes,
            category + acclimatization_category::TOKEN,
            token,
        );
    }
    memory.globals.insert(
        acclimatization_category::REGISTRY_RVA.0,
        0x16800_u64.to_le_bytes().to_vec(),
    );
    array(&mut memory.bytes, 0x16800, 0x16900, 2);
    p64(&mut memory.bytes, 0x16900, 0x16200);
    p64(&mut memory.bytes, 0x16908, 0x16100);
    let witness = |memory: &PresentationMemory| {
        let (report, rows) = model_inputs_test_capture(memory, &presentation_source());
        assert_eq!(report.outcome, Outcome::Rows { len: 1 });
        (rows[0], report.training)
    };
    let shown = Some(super::Camouflage { category: Some(7) });

    let idle = status_model_columns(&memory).unwrap();
    assert_eq!(
        (idle.model_number, idle.camouflage, idle.exercising),
        (Some(0x1ff), shown, Some(0))
    );
    let observed = ObservedMovementMemory {
        source: &memory,
        reads: Default::default(),
        fault: None,
    };
    let (report, rows) = model_inputs_after_seeds(&memory, &observed, &presentation_source());
    assert_eq!((rows[0], report.training), (idle, 0));
    assert!(observed.reads.borrow().iter().all(|&address| {
        address != A1 + carmy::DEPLOYMENT_TYPE
            && address != A1 + carmy::EXPERIENCE
            && address != 0x11000
    }));

    memory.bytes[G1 + corders_group::TRAINING] = 1;
    let training = status_model_columns(&memory).unwrap();
    assert_eq!(training.exercising, Some(1));
    assert_eq!(witness(&memory), (training, 1));
    p64(&mut memory.bytes, A1 + carmy::STRENGTH, 100_000);
    let weak = status_model_columns(&memory).unwrap();
    assert_eq!(weak.exercising, Some(0));
    assert_eq!(witness(&memory), (weak, 1));
    p64(&mut memory.bytes, A1 + carmy::STRENGTH, 150_000);

    array(
        &mut memory.bytes,
        object + acclimatization_data::DATA,
        0x16000,
        0,
    );
    let empty = status_model_columns(&memory).unwrap();
    assert_eq!(empty.camouflage, Some(super::Camouflage { category: None }));
    assert_eq!(witness(&memory).0, empty);
    array(
        &mut memory.bytes,
        object + acclimatization_data::DATA,
        0x7fff_0000,
        2,
    );
    let unreadable = status_model_columns(&memory).unwrap();
    assert_eq!(
        (unreadable.camouflage, unreadable.exercising),
        (None, Some(1))
    );
    assert_eq!(witness(&memory).0, unreadable);
    array(
        &mut memory.bytes,
        object + acclimatization_data::DATA,
        0x16000,
        2,
    );

    let define = memory
        .globals
        .remove(&carmy::EXERCISE_MINIMUM_STRENGTH_RVA.0)
        .unwrap();
    assert_eq!(status_model_columns(&memory), None);
    assert_eq!(
        witness(&memory).0,
        super::ModelInputsRow {
            exercising: None,
            ..training
        }
    );
    memory
        .globals
        .insert(carmy::EXERCISE_MINIMUM_STRENGTH_RVA.0, define);

    let sources = [
        presentation_source()[0],
        crate::cequipment_variant::pool::DivisionSource {
            pointer: A2,
            division: handle(9, 51),
            template: handle(0, 52),
            country: 3,
        },
    ];
    let (report, rows) = model_inputs_test_capture(&memory, &sources);
    assert_eq!(
        (report.outcome, report.training),
        (Outcome::Rows { len: 2 }, 2)
    );
    assert_eq!(rows[0], training);
    assert_eq!(
        rows[1],
        super::ModelInputsRow {
            division: handle(9, 51),
            model_number: Some(0),
            camouflage: Some(super::Camouflage { category: None }),
            exercising: None,
        }
    );

    p64(&mut memory.bytes, A1 + cunit::HANDLE, handle(9, 9001));
    assert_eq!(status_model_columns(&memory), None);
    assert_eq!(
        witness(&memory).0,
        super::ModelInputsRow {
            division: handle(9, 9000),
            ..super::ModelInputsRow::default()
        }
    );
}
