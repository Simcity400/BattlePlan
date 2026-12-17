use super::*;
use engine_native_parts::equipment_entry;
use engine_native_memory::memory::SliceMemory;
use std::cell::{Cell, RefCell};

const BASE: usize = 0x1000;
const PARENT: usize = 0x1000;
const VARIANTS: [usize; 2] = [0x2000, 0x2500];
const DEFINITIONS: [usize; 2] = [0x3000, 0x3800];
const BANK: usize = 0x4000;
const HEAP: usize = 0x5000;
const SHIP_ID: u64 = (42 << 32) | HANDLE_TYPE as u64;
const PARENT_ID: u64 = (17 << 32) | ctask_force::DEFAULT_HANDLE_TYPE as u64;

fn word(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn dword(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn inline(bytes: &mut [u8], at: usize, text: &[u8]) {
    bytes[at..at + text.len()].copy_from_slice(text);
    word(bytes, at + 16, text.len() as u64);
    word(bytes, at + 24, 15);
}

fn fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0x6000];
    word(&mut bytes, 0, VTABLE_RVA.0 as u64);
    word(&mut bytes, HANDLE, SHIP_ID);
    word(&mut bytes, TASK_FORCE, (BASE + PARENT) as u64);
    word(&mut bytes, PARENT, ctask_force::VTABLE_RVA.0 as u64);
    word(&mut bytes, PARENT + cunit::HANDLE, PARENT_ID);
    word(
        &mut bytes,
        EQUIPMENT_POOL,
        cequipment_variant_pool::VTABLE_RVA.0 as u64,
    );
    word(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::ITEMS,
        (BASE + BANK) as u64,
    );
    dword(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::CAPACITY,
        2,
    );
    dword(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::COUNT,
        2,
    );
    inline(&mut bytes, FALLBACK_SPRITE, b"destroyer");
    word(&mut bytes, FORMATION_FLAGS, u64::MAX);
    dword(&mut bytes, MODEL_NUMBER, i32::MIN as u32);
    for index in 0..2 {
        let variant = VARIANTS[index];
        let definition = DEFINITIONS[index];
        word(&mut bytes, variant, engine_native_parts::equipment_variant_identity::VTABLE_RVA.0 as u64);
        word(&mut bytes, variant + 8, ((index as u64 + 1) << 32) | 70);
        dword(
            &mut bytes,
            variant + cequipment_variant::EQUIPMENT_TOKEN,
            index as u32 + 11,
        );
        word(
            &mut bytes,
            variant + cequipment_variant::DEFINITION,
            (BASE + definition) as u64,
        );
        word(&mut bytes, definition, cequipment_type::VTABLE_RVA.0 as u64);
        dword(
            &mut bytes,
            definition + cequipment_type::TOKEN,
            index as u32 + 11,
        );
        inline(
            &mut bytes,
            definition + cequipment_type::HULL_SPRITE,
            &[b'A' + index as u8],
        );
        word(
            &mut bytes,
            BANK + index * equipment_entry::STRIDE,
            (BASE + variant) as u64,
        );
        word(
            &mut bytes,
            BANK + index * equipment_entry::STRIDE + 8,
            i64::MIN as u64,
        );
    }
    bytes
}

fn model(bytes: &[u8]) -> Result<ModelRow, &'static str> {
    read_model(
        &SliceMemory { base: BASE, bytes },
        0,
        BASE,
        &Row {
            id: SHIP_ID,
            task_force: PARENT_ID,
            ..Row::default()
        },
        &mut ModelMemo::default(),
    )
}

#[test]
fn model_selects_first_signed_maximum_and_preserves_bits_and_native_bytes() {
    let mut bytes = fixture();
    let row = model(&bytes).unwrap();
    engine_sites::with_postern_1_20_2(|| {
        let mut moved = bytes.clone();
        moved.copy_within(0x310..0x938, 0x318);
        for variant in VARIANTS {
            moved.copy_within(variant + 0x2f0..variant + 0x4f0, variant + 0x2f8);
        }
        word(&mut moved, 0x700, 77_777);
        word(&mut moved, 0x708, 123_456);
        word(&mut moved, 0x710, 98_765);
        let memory = SliceMemory {
            base: BASE,
            bytes: &moved,
        };
        let sampled = read_row(&memory, 0, BASE, BASE + PARENT, PARENT_ID).unwrap();
        assert_eq!(
            (sampled.strength, sampled.organisation, sampled.experience),
            (77_777, 123_456, 98_765)
        );
        let mut packed = [0; ROW_EXTENDED_STRIDE];
        memory.copy_records(
            engine_native_memory::memory::RecordSources::Pointers(&[BASE]),
            ROW_EXTENDED_LAYOUT.current(),
            &mut packed,
        );
        assert_eq!(
            decode_row(&packed, VTABLE_RVA.0 as u64, BASE + PARENT, PARENT_ID),
            Ok(sampled)
        );
        assert_eq!(model(&moved).unwrap(), row);
        let mut fields = ShipFields::new(0);
        fields.visit(&memory, BASE);
        assert_eq!(traced_model(&fields.memory(&memory)).unwrap(), row);
    });
    assert_eq!(row.ship, SHIP_ID);
    assert_eq!(row.variant, (1 << 32) | 70);
    assert_eq!(row.hull_sprite.as_bytes(), b"A");
    assert_eq!(row.fallback_sprite.as_bytes(), b"destroyer");
    assert_eq!(row.model_number, i32::MIN);
    assert_eq!(row.formation_flags, u64::MAX);
    word(&mut bytes, BANK + 8, -1_i64 as u64);
    word(&mut bytes, BANK + equipment_entry::STRIDE + 8, 0);
    inline(
        &mut bytes,
        DEFINITIONS[1] + cequipment_type::HULL_SPRITE,
        &[0xff, 0, b'X'],
    );
    let row = model(&bytes).unwrap();
    assert_eq!(row.variant, (2 << 32) | 70);
    assert_eq!(row.hull_sprite.as_bytes(), &[0xff, 0, b'X']);
    word(&mut bytes, BANK + 8, i64::MAX as u64);
    assert_eq!(model(&bytes).unwrap().variant, (1 << 32) | 70);
}

#[test]
fn empty_and_selected_null_pools_preserve_no_variant_without_invented_hull() {
    let mut bytes = fixture();
    dword(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::COUNT,
        0,
    );
    word(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::ITEMS,
        0,
    );
    let row = model(&bytes).unwrap();
    assert_eq!(row.variant, 0);
    assert!(row.hull_sprite.as_bytes().is_empty());
    assert_eq!(row.fallback_sprite.as_bytes(), b"destroyer");
    let mut bytes = fixture();
    word(&mut bytes, BANK, 0);
    word(&mut bytes, BANK + 8, i64::MAX as u64);
    assert_eq!(
        model(&bytes),
        Err("positive ship equipment has null variant")
    );
    word(&mut bytes, BANK + 8, 0);
    assert_eq!(model(&bytes).unwrap().variant, 0);
}

#[test]
fn counter_flags_include_all_positive_variants_and_preserve_raw_maximum_and_airbase() {
    let mut bytes = fixture();
    word(&mut bytes, BANK + 8, 5);
    word(&mut bytes, BANK + 24, 1);
    word(
        &mut bytes,
        VARIANTS[0] + cequipment_variant::CLASSIFIER_FLAGS,
        1 << 6,
    );
    word(
        &mut bytes,
        VARIANTS[1] + cequipment_variant::CLASSIFIER_FLAGS,
        (1 << 37) | (1 << 63),
    );
    bytes[DEFINITION_VALID] = 255;
    word(&mut bytes, MAXIMUM_STRENGTH, i64::MIN as u64);
    word(&mut bytes, CARRIER_AIR_BASE, (BASE + 0x5800) as u64);
    word(&mut bytes, ANTI_AIR_BASE, i64::MIN as u64);
    word(&mut bytes, 0x5800, engine_native_parts::cair_base_layout::VTABLE_RVA.0 as u64);
    word(&mut bytes, 0x5808, (7 << 32) | 65);
    word(&mut bytes, 0x5860, SHIP_ID);
    let row = model(&bytes).unwrap();
    assert_eq!(row.variant, (1 << 32) | 70);
    assert_eq!(
        row.positive_equipment_flags,
        (1 << 6) | (1 << 37) | (1 << 63)
    );
    assert_eq!(row.definition_valid, 255);
    assert_eq!(row.maximum_strength, i64::MIN);
    assert_eq!(row.anti_air_base, i64::MIN);
    assert_eq!(row.carrier_air_base, (7 << 32) | 65);
    word(&mut bytes, BANK + 24, 0);
    assert_eq!(model(&bytes).unwrap().positive_equipment_flags, 1 << 6);
    word(&mut bytes, 0x5860, 0);
    assert!(model(&bytes).is_err());
}

#[test]
fn model_rejects_changed_census_identity_bad_pool_and_mismatched_variant_definition() {
    for at in [
        0,
        HANDLE,
        TASK_FORCE,
        PARENT,
        PARENT + cunit::HANDLE,
        EQUIPMENT_POOL,
        VARIANTS[0],
        VARIANTS[0] + cequipment_variant::TYPE,
        VARIANTS[0] + cequipment_variant::DEFINITION,
        DEFINITIONS[0],
        DEFINITIONS[0] + cequipment_type::TOKEN,
    ] {
        let mut bytes = fixture();
        bytes[at] ^= 1;
        assert!(model(&bytes).is_err(), "bad field at {at:x}");
    }
    let mut bytes = fixture();
    dword(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::COUNT,
        3,
    );
    assert!(model(&bytes).is_err());
    dword(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::COUNT,
        u32::MAX,
    );
    assert!(model(&bytes).is_err());
}

#[test]
fn model_strings_reject_corruption_and_unreadable_bytes_and_grow_without_truncation() {
    let mut bytes = fixture();
    word(&mut bytes, FALLBACK_SPRITE + 16, 16);
    assert!(model(&bytes).is_err());
    let mut bytes = fixture();
    word(&mut bytes, FALLBACK_SPRITE, (BASE + HEAP) as u64);
    word(&mut bytes, FALLBACK_SPRITE + 16, MODEL_TEXT_CAPACITY as u64);
    word(&mut bytes, FALLBACK_SPRITE + 24, 511);
    bytes[HEAP..HEAP + MODEL_TEXT_CAPACITY].fill(b'X');
    assert_eq!(
        model(&bytes).unwrap().fallback_sprite.as_bytes(),
        &[b'X'; MODEL_TEXT_CAPACITY]
    );
    word(
        &mut bytes,
        FALLBACK_SPRITE + 16,
        MODEL_TEXT_CAPACITY as u64 + 1,
    );
    bytes[HEAP + MODEL_TEXT_CAPACITY] = b'Y';
    let mut long = vec![b'X'; MODEL_TEXT_CAPACITY];
    long.push(b'Y');
    assert_eq!(model(&bytes).unwrap().fallback_sprite.as_bytes(), long);
    word(&mut bytes, FALLBACK_SPRITE + 16, MODEL_TEXT_CAPACITY as u64);
    bytes[HEAP + MODEL_TEXT_CAPACITY] = 1;
    assert!(model(&bytes).is_err());
    bytes[HEAP + MODEL_TEXT_CAPACITY] = 0;
    assert!(model(&bytes[..HEAP + MODEL_TEXT_CAPACITY]).is_err());
    word(&mut bytes, FALLBACK_SPRITE, 0);
    assert!(model(&bytes).is_err());
}

#[test]
fn mod_sized_model_pool_has_no_chosen_limit_and_preserves_original_read_faults() {
    let mut bytes = fixture();
    for count in [5_000, 12_001] {
        bytes.resize(BANK + count * equipment_entry::STRIDE, 0);
        dword(
            &mut bytes,
            EQUIPMENT_POOL + cequipment_variant_pool::COUNT,
            count as u32,
        );
        dword(
            &mut bytes,
            EQUIPMENT_POOL + cequipment_variant_pool::CAPACITY,
            count as u32,
        );
        for slot in 0..count {
            word(
                &mut bytes,
                BANK + slot * equipment_entry::STRIDE,
                (BASE + VARIANTS[0]) as u64,
            );
            word(
                &mut bytes,
                BANK + slot * equipment_entry::STRIDE + 8,
                slot as u64,
            );
        }
        word(
            &mut bytes,
            BANK + (count - 1) * equipment_entry::STRIDE,
            (BASE + VARIANTS[1]) as u64,
        );
        assert_eq!(model(&bytes).unwrap().variant, (2 << 32) | 70);
        assert_eq!(
            model(&bytes[..BANK]),
            Err("equipment model pool entries unreadable")
        );
    }
}

struct Scalar<'a, M>(&'a M);

impl<M: Memory> Memory for Scalar<'_, M> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.0.copy(address, output)
    }
}

struct Trace<'a, M> {
    source: &'a M,
    reads: RefCell<Vec<(usize, usize)>>,
    fault: Option<(usize, usize)>,
    change: Option<(usize, usize, u8)>,
    prefetched: Cell<usize>,
}

impl<'a, M> Trace<'a, M> {
    fn new(source: &'a M) -> Self {
        Self {
            source,
            reads: RefCell::new(Vec::new()),
            fault: None,
            change: None,
            prefetched: Cell::new(0),
        }
    }
}

impl<M: Memory> Memory for Trace<'_, M> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        let ordinal = self.reads.borrow().len();
        self.reads.borrow_mut().push((address, output.len()));
        if let Some((failed, partial)) = self.fault
            && ordinal == failed
        {
            let len = partial.min(output.len());
            if len != 0 {
                self.source.copy(address, &mut output[..len]);
            }
            return false;
        }
        if !self.source.copy(address, output) {
            return false;
        }
        if let Some((changed, byte, xor)) = self.change
            && ordinal == changed
        {
            output[byte] ^= xor;
        }
        true
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        Scalar(self).copy_scattered(addresses, destinations)
    }

    fn copy_scattered_prefetched<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.prefetched.set(self.prefetched.get() + 1);
        self.copy_scattered(addresses, destinations)
    }
}

#[test]
fn subunit_index_preserves_signed_words_and_authenticates_the_embedded_copy() {
    for (token, valid, index) in [
        (0, 1, i32::MIN),
        (0, 1, -1),
        (0x165, 0, 0),
        (0, 1, 17),
        (u32::MAX, 255, i32::MAX),
    ] {
        let mut bytes = fixture();
        word(
            &mut bytes,
            SUBUNIT_DEFINITION,
            engine_native_parts::csub_unit_definition::VTABLE_RVA.0 as u64,
        );
        dword(&mut bytes, CLASS_DATABASE_ID, token);
        bytes[DEFINITION_VALID] = valid;
        dword(&mut bytes, SUBUNIT_INDEX, index as u32);
        let source = Row {
            class_id: token as i32,
            ..Default::default()
        };
        let memory = SliceMemory {
            base: BASE,
            bytes: &bytes,
        };
        let trace = Trace::new(&memory);
        assert_eq!(
            read_model_subunit_index(&trace, 0, BASE, &source),
            Ok(index)
        );
        assert_eq!(
            *trace.reads.borrow(),
            [(BASE + SUBUNIT_DEFINITION, 12), (BASE + SUBUNIT_INDEX, 4)]
        );
        assert_eq!(model(&bytes).unwrap().subunit_index, None);
        for at in [SUBUNIT_DEFINITION, CLASS_DATABASE_ID] {
            bytes[at] ^= 1;
            let memory = SliceMemory {
                base: BASE,
                bytes: &bytes,
            };
            let trace = Trace::new(&memory);
            assert_eq!(
                read_model_subunit_index(&trace, 0, BASE, &source),
                Err("ship subunit identity differs from census")
            );
            assert_eq!(trace.reads.borrow().len(), 1);
            bytes[at] ^= 1;
        }
    }
}




const AIR: usize = 0x5800;

fn full_model_fixture() -> Vec<u8> {
    let mut bytes = fixture();
    word(&mut bytes, BANK + 8, 5);
    word(&mut bytes, BANK + 24, 1);
    word(
        &mut bytes,
        VARIANTS[0] + cequipment_variant::CLASSIFIER_FLAGS,
        1 << 6,
    );
    word(
        &mut bytes,
        VARIANTS[1] + cequipment_variant::CLASSIFIER_FLAGS,
        1 << 37,
    );
    bytes[DEFINITION_VALID] = 255;
    word(&mut bytes, MAXIMUM_STRENGTH, i64::MIN as u64);
    word(&mut bytes, CARRIER_AIR_BASE, (BASE + AIR) as u64);
    word(&mut bytes, AIR, engine_native_parts::cair_base_layout::VTABLE_RVA.0 as u64);
    word(&mut bytes, AIR + engine_native_parts::cair_base_layout::HANDLE, (7 << 32) | 65);
    word(&mut bytes, AIR + engine_native_parts::cair_base_layout::HOST_REFERENCE, SHIP_ID);
    bytes
}

fn traced_model(memory: &impl Memory) -> Result<ModelRow, &'static str> {
    traced_model_memo(memory, &mut ModelMemo::default())
}

fn traced_model_memo(memory: &impl Memory, memo: &mut ModelMemo) -> Result<ModelRow, &'static str> {
    read_model(
        memory,
        0,
        BASE,
        &Row {
            id: SHIP_ID,
            task_force: PARENT_ID,
            ..Row::default()
        },
        memo,
    )
}


#[test]
fn model_hull_reuse_keeps_other_ship_and_selected_variant_inputs_fresh() {
    let mut bytes = full_model_fixture();
    let other = 0x6000;
    bytes.resize(0x7000, 0);
    bytes.copy_within(..SIZE, other);
    let other_id = SHIP_ID + (1 << 32);
    word(&mut bytes, other + HANDLE, other_id);
    word(&mut bytes, other + CARRIER_AIR_BASE, 0);
    inline(&mut bytes, other + FALLBACK_SPRITE, b"different");
    dword(&mut bytes, other + MODEL_NUMBER, 71);
    let mut memo = ModelMemo::default();
    assert!(
        traced_model_memo(
            &SliceMemory {
                base: BASE,
                bytes: &bytes
            },
            &mut memo
        )
        .is_ok()
    );

    word(&mut bytes, BANK + 24, 6);
    dword(
        &mut bytes,
        VARIANTS[1] + cequipment_variant::EQUIPMENT_TOKEN,
        11,
    );
    word(
        &mut bytes,
        VARIANTS[1] + cequipment_variant::DEFINITION,
        (BASE + DEFINITIONS[0]) as u64,
    );
    word(
        &mut bytes,
        VARIANTS[1] + cequipment_variant::CLASSIFIER_FLAGS,
        1 << 63,
    );
    let source = SliceMemory {
        base: BASE,
        bytes: &bytes,
    };
    let census = engine_native_memory::read_census::ReadCensus::new(&source);
    let row_source = Row {
        id: other_id,
        task_force: PARENT_ID,
        roster_ordinal: 9,
        ..Row::default()
    };
    let warm = read_model(&census, 0, BASE + other, &row_source, &mut memo).unwrap();
    let warm_counts = (census.calls(), census.spans(), census.bytes());
    census.reset();
    let cold = read_model(
        &census,
        0,
        BASE + other,
        &row_source,
        &mut ModelMemo::default(),
    )
    .unwrap();
    assert_eq!(warm, cold);
    assert_eq!(warm.variant, (2 << 32) | 70);
    assert_eq!(warm.fallback_sprite.as_bytes(), b"different");
    assert_eq!(warm.model_number, 71);
    assert_eq!(warm.roster_ordinal, 9);
    assert_eq!(warm.positive_equipment_flags, (1 << 6) | (1 << 63));
    assert_eq!(
        warm_counts,
        (census.calls() - 2, census.spans() - 2, census.bytes() - 44)
    );
}

#[test]
fn model_hull_changed_token_pointer_and_capture_reacquire_complete_definition() {
    let mut bytes = full_model_fixture();
    let mut memo = ModelMemo::default();
    assert!(
        traced_model_memo(
            &SliceMemory {
                base: BASE,
                bytes: &bytes
            },
            &mut memo
        )
        .is_ok()
    );
    dword(
        &mut bytes,
        VARIANTS[0] + cequipment_variant::EQUIPMENT_TOKEN,
        99,
    );
    let source = SliceMemory {
        base: BASE,
        bytes: &bytes,
    };
    let trace = Trace::new(&source);
    assert_eq!(
        traced_model_memo(&trace, &mut memo),
        Err("ship model equipment definition identity mismatch")
    );
    assert_eq!(trace.reads.borrow().len(), 25);
    assert_eq!(memo.hulls.len(), 1);
    assert!(memo.hulls.keys().all(|key| key.2 == 11_u32.to_le_bytes()));
    for (definition, reset, text) in [
        (DEFINITIONS[0], false, b'B'),
        (DEFINITIONS[1], false, b'C'),
        (DEFINITIONS[1], true, b'D'),
    ] {
        word(
            &mut bytes,
            VARIANTS[0] + cequipment_variant::DEFINITION,
            (BASE + definition) as u64,
        );
        dword(&mut bytes, definition + cequipment_type::TOKEN, 99);
        inline(
            &mut bytes,
            definition + cequipment_type::HULL_SPRITE,
            &[text],
        );
        if reset {
            memo = ModelMemo::default();
        }
        let source = SliceMemory {
            base: BASE,
            bytes: &bytes,
        };
        let census = engine_native_memory::read_census::ReadCensus::new(&source);
        assert_eq!(
            traced_model_memo(&census, &mut memo)
                .unwrap()
                .hull_sprite
                .as_bytes(),
            &[text]
        );
        assert_eq!(
            (census.calls(), census.spans(), census.bytes()),
            (17, 26, 309)
        );
    }
}

#[test]
fn empty_selected_pool_has_no_companion_and_the_memo_keeps_current_selectors() {
    let mut bytes = fixture();
    let source = Row {
        id: SHIP_ID,
        task_force: PARENT_ID,
        ..Default::default()
    };
    let mut memo = ModelMemo::default();
    let memory = SliceMemory {
        base: BASE,
        bytes: &bytes,
    };
    let (first, selected) =
        read_model_with_selection(&memory, 0, BASE, &source, &mut memo).unwrap();
    assert_eq!(selected.unwrap().handle, first.variant);
    word(
        &mut bytes,
        VARIANTS[0] + cequipment_variant::TYPE,
        (9 << 32) | 70,
    );
    let memory = SliceMemory {
        base: BASE,
        bytes: &bytes,
    };
    let (current, selected) =
        read_model_with_selection(&memory, 0, BASE, &source, &mut memo).unwrap();
    let selected = selected.unwrap();
    assert_eq!(selected.handle, current.variant);
    assert_eq!(selected.handle, (9 << 32) | 70);
    assert_eq!(selected.definition, BASE + DEFINITIONS[0]);
    dword(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::COUNT,
        0,
    );
    word(
        &mut bytes,
        EQUIPMENT_POOL + cequipment_variant_pool::ITEMS,
        0,
    );
    let memory = SliceMemory {
        base: BASE,
        bytes: &bytes,
    };
    let (empty, selected) =
        read_model_with_selection(&memory, 0, BASE, &source, &mut memo).unwrap();
    assert_eq!(empty.variant, 0);
    assert!(selected.is_none());
}

struct NativeNullModelMemory<'a> {
    bytes: &'a [u8],
    singleton: u64,
}

impl Memory for NativeNullModelMemory<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if address == hull_variant::NULL_DEFINITION_SINGLETON_RVA.0 && output.len() == 8 {
            output.copy_from_slice(&self.singleton.to_le_bytes());
            true
        } else {
            SliceMemory {
                base: BASE,
                bytes: self.bytes,
            }
            .copy(address, output)
        }
    }
}

fn native_null_model_fixture() -> Vec<u8> {
    let mut bytes = fixture();
    word(
        &mut bytes,
        DEFINITIONS[0],
        hull_variant::NULL_DEFINITION_VTABLE_RVA.0 as u64,
    );
    dword(
        &mut bytes,
        DEFINITIONS[0] + cequipment_type::TOKEN,
        engine_sites::FixedToken::NullDefinition.id(),
    );
    dword(
        &mut bytes,
        VARIANTS[0] + cequipment_variant::EQUIPMENT_TOKEN,
        engine_sites::FixedToken::NullDefinition.id(),
    );
    dword(
        &mut bytes,
        DEFINITIONS[0] + cequipment_type::ARCHETYPE_ID,
        (-1_i32) as u32,
    );
    bytes[DEFINITIONS[0] + cequipment_type::HULL_SPRITE
        ..DEFINITIONS[0] + cequipment_type::HULL_SPRITE + engine_native_memory::msvc_string::STRIDE]
        .fill(0);
    inline(
        &mut bytes,
        DEFINITIONS[0] + cequipment_type::HULL_SPRITE,
        b"",
    );
    bytes
}

#[test]
fn registered_variant_null_type_keeps_handle_and_reads_its_actual_empty_sprite() {
    let bytes = native_null_model_fixture();
    let memory = NativeNullModelMemory {
        bytes: &bytes,
        singleton: (BASE + DEFINITIONS[0]) as u64,
    };
    let trace = Trace::new(&memory);
    let source = Row {
        id: SHIP_ID,
        task_force: PARENT_ID,
        ..Default::default()
    };
    let (row, selected) =
        read_model_with_selection(&trace, 0, BASE, &source, &mut ModelMemo::default()).unwrap();
    assert_eq!(
        row.variant,
        (1 << 32) | cequipment_variant::REFERENCE_TYPE as u64
    );
    assert_eq!(row.hull_sprite.as_bytes(), b"");
    assert_eq!(row.fallback_sprite.as_bytes(), b"destroyer");
    assert_eq!(selected.unwrap().handle, row.variant);
    let spans = trace.reads.into_inner();
    let singleton = spans
        .iter()
        .position(|&(at, _)| at == hull_variant::NULL_DEFINITION_SINGLETON_RVA.0)
        .unwrap();
    assert_eq!(
        spans[singleton + 1],
        (BASE + DEFINITIONS[0] + cequipment_type::ACTIVE, 1)
    );
    assert_eq!(
        spans[singleton + 2],
        (
            BASE + DEFINITIONS[0] + cequipment_type::HULL_SPRITE,
            engine_native_memory::msvc_string::STRIDE
        )
    );
    for ordinal in singleton..spans.len() {
        let mut trace = Trace::new(&memory);
        trace.fault = Some((ordinal, 0));
        assert!(
            read_model_with_selection(&trace, 0, BASE, &source, &mut ModelMemo::default()).is_err()
        );
        assert_eq!(*trace.reads.borrow(), spans[..=ordinal]);
    }
}

#[test]
fn null_type_impostors_and_unregistered_variants_do_not_widen_model_admission() {
    for change in 0..4 {
        let mut bytes = native_null_model_fixture();
        let mut singleton = (BASE + DEFINITIONS[0]) as u64;
        match change {
            0 => singleton += 8,
            1 => bytes[DEFINITIONS[0] + cequipment_type::ACTIVE] = 1,
            2 => dword(&mut bytes, DEFINITIONS[0] + cequipment_type::TOKEN, 0x166),
            3 => word(
                &mut bytes,
                VARIANTS[0] + 8,
                cequipment_variant::REFERENCE_TYPE as u64,
            ),
            _ => unreachable!(),
        }
        let memory = NativeNullModelMemory {
            bytes: &bytes,
            singleton,
        };
        assert_eq!(
            read_model(
                &memory,
                0,
                BASE,
                &Row {
                    id: SHIP_ID,
                    task_force: PARENT_ID,
                    ..Default::default()
                },
                &mut ModelMemo::default()
            )
            .unwrap_err(),
            "ship model equipment definition identity mismatch"
        );
    }
}
