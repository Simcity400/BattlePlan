use super::*;
use engine_native_memory::memory::SliceMemory;
use std::cell::{Cell, RefCell};

#[test]
fn requested_operand_keeps_lazy_disabled_presence_separate_from_raw_and_clamped_zero() {
    use crate::modifier_definition as definition;
    use std::collections::BTreeMap;
    struct Bytes(BTreeMap<usize, u8>);
    impl Bytes {
        fn put(&mut self, address: usize, bytes: &[u8]) {
            self.0.extend(
                bytes
                    .iter()
                    .enumerate()
                    .map(|(index, byte)| (address + index, *byte)),
            );
        }
    }
    impl Memory for Bytes {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            for (index, byte) in output.iter_mut().enumerate() {
                let Some(value) = self.0.get(&(address + index)) else {
                    return false;
                };
                *byte = *value;
            }
            true
        }
    }
    let mut memory = Bytes(BTreeMap::new());
    memory.put(0x1000, &0x2000_u64.to_le_bytes());
    memory.put(0x1000 + COUNT, &1_i32.to_le_bytes());
    memory.put(0x2000, &1_u32.to_le_bytes());
    memory.put(definition::TABLE_RVA.0, &0x4000_u64.to_le_bytes());
    let metadata = 0x4000 + definition::STRIDE;
    memory.put(
        metadata + definition::FEATURE_SELECTOR,
        &4_u32.to_le_bytes(),
    );
    memory.put(definition::ELIGIBILITY_CALLBACK_RVA.0, &0_u64.to_le_bytes());
    assert_eq!(
        requested_operand_at(&memory, 0, 0x1000, 1),
        Ok(RequestedOperand {
            raw: None,
            present: true,
            effective: 0
        })
    );
    assert_eq!(
        requested_effective_memo(
            &memory,
            0,
            0x1000,
            1,
            &definition::DefinitionMemo::default()
        ),
        Ok(0)
    );
    memory.put(
        metadata + definition::FEATURE_SELECTOR,
        &0_u32.to_le_bytes(),
    );
    memory.put(
        metadata + definition::FLAGS,
        &definition::CLAMP_MAXIMUM.to_le_bytes(),
    );
    memory.put(0x2000 + modifier_entry::VALUE, &(-1_i64).to_le_bytes());
    assert_eq!(
        requested_operand_at(&memory, 0, 0x1000, 1),
        Ok(RequestedOperand {
            raw: Some(-1),
            present: true,
            effective: 0
        })
    );
    assert_eq!(
        requested_effective_memo(
            &memory,
            0,
            0x1000,
            1,
            &definition::DefinitionMemo::default()
        ),
        Ok(0)
    );
    assert_eq!(
        requested_operand_at(&memory, 0, 0x1000, 2),
        Ok(RequestedOperand::default())
    );
}

struct SnapshotMemory {
    bytes: RefCell<Vec<u8>>,
    calls: Cell<usize>,
    failure: Option<usize>,
    failure_calls: Cell<usize>,
}

impl SnapshotMemory {
    fn new(count: u32, failure: Option<usize>) -> Self {
        let mut bytes = vec![0; 0x600 + count as usize * 16];
        let header = &mut bytes[engine_native_memory::country_identity::MODIFIER_ACCUMULATOR..][..16];
        header[..8].copy_from_slice(&0x1600_u64.to_le_bytes());
        header[8..12].copy_from_slice(&count.to_le_bytes());
        header[12..].copy_from_slice(&count.to_le_bytes());
        for (index, entry) in bytes[0x600..].chunks_exact_mut(16).enumerate() {
            entry[..4].copy_from_slice(&(index as u32 + 1).to_le_bytes());
            entry[8..].copy_from_slice(&(-(index as i64) * 15).to_le_bytes());
        }
        Self {
            bytes: RefCell::new(bytes),
            calls: Cell::new(0),
            failure,
            failure_calls: Cell::new(0),
        }
    }
}

impl Memory for SnapshotMemory {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.calls.set(self.calls.get() + 1);
        if self.failure == Some(address) {
            destination.fill(0xff);
            self.failure_calls.set(self.failure_calls.get() + 1);
            return false;
        }
        SliceMemory {
            base: 0x1000,
            bytes: &self.bytes.borrow(),
        }
        .copy(address, destination)
    }
}

#[test]
fn explicit_address_capture_needs_no_country_offset_and_shares_country_nodes() {
    let mut bytes = [0u8; 64];
    bytes[..8].copy_from_slice(&0x30u64.to_le_bytes());
    bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&2u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&1u32.to_le_bytes());
    bytes[40..48].copy_from_slice(&i64::MIN.to_le_bytes());
    bytes[48..52].copy_from_slice(&3u32.to_le_bytes());
    bytes[56..64].copy_from_slice(&i64::MAX.to_le_bytes());
    let direct = SliceMemory {
        base: 0x10,
        bytes: &bytes,
    };
    let capacity = SnapshotCapacity {
        nodes: 2,
        entries: 4,
    };
    let mut arena = SnapshotArena::new(capacity);
    let observation = arena.capture_at(&direct, 0x10, 3).unwrap();
    assert_eq!(
        arena.value(observation),
        Ok(Value {
            raw: i64::MAX,
            present: true
        })
    );
    arena.clear();
    let memory = SnapshotMemory::new(2, None);
    arena.capture(&memory, 0x1000, 1).unwrap();
    let reads = memory.calls.get();
    assert_eq!(reads, 3);
    let observation = arena
        .capture_at(&memory, 0x1000 + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, 2)
        .unwrap();
    assert_eq!(
        arena.value(observation),
        Ok(Value {
            raw: -15,
            present: true
        })
    );
    assert_eq!(memory.calls.get(), reads);
    assert_eq!(
        arena.required_capacity(),
        SnapshotCapacity {
            nodes: 1,
            entries: 2
        }
    );
    assert_eq!(
        arena.capture_at(&memory, 0x10, 0),
        Err("modifier lookup keys or output invalid")
    );
    assert_eq!(
        arena.capture(&memory, usize::MAX, 1),
        Err("modifier accumulator address overflow")
    );
}

#[test]
fn owned_snapshot_binary_lookup_matches_full_live_census() {
    let mut bytes = [0_u8; 96];
    bytes[..8].copy_from_slice(&0x1020_u64.to_le_bytes());
    bytes[8..12].copy_from_slice(&4_u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&4_u32.to_le_bytes());
    for (index, (key, raw)) in [(1_u32, i64::MIN), (3, 0), (7, -17), (u32::MAX, i64::MAX)]
        .into_iter()
        .enumerate()
    {
        let at = 32 + index * 16;
        bytes[at..at + 4].copy_from_slice(&key.to_le_bytes());
        bytes[at + 8..at + 16].copy_from_slice(&raw.to_le_bytes());
    }
    let snapshot = &bytes[32..];
    assert_eq!(validate_snapshot(snapshot), Ok(()));
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    for key in [1, 2, 3, 4, 7, 8, u32::MAX - 1, u32::MAX] {
        assert_eq!(
            lookup_snapshot(snapshot, key),
            lookup_at(&memory, 0x1000, key)
        );
    }
    assert_eq!(validate_snapshot(&[]), Ok(()));
    assert_eq!(lookup_snapshot(&[], 1), Ok(Value::default()));
    assert!(lookup_snapshot(snapshot, 0).is_err());
    assert!(lookup_snapshot(&snapshot[..63], 1).is_err());
}

#[test]
fn owned_snapshot_rejects_invalid_unused_suffix_and_partial_entries() {
    let mut bytes = [0_u8; 48];
    bytes[..4].copy_from_slice(&2_u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&5_u32.to_le_bytes());
    for suffix in [0_u32, 1, 5] {
        bytes[32..36].copy_from_slice(&suffix.to_le_bytes());
        assert!(validate_snapshot(&bytes).is_err());
    }
    bytes[32..36].copy_from_slice(&9_u32.to_le_bytes());
    assert_eq!(validate_snapshot(&bytes), Ok(()));
    for len in [1, 15, 17, 47] {
        assert!(validate_snapshot(&bytes[..len]).is_err());
    }
}

struct LookupBatches<'a, M> {
    source: &'a M,
    batches: RefCell<Vec<(usize, usize)>>,
}

impl<'a, M> LookupBatches<'a, M> {
    fn new(source: &'a M) -> Self {
        Self {
            source,
            batches: RefCell::new(Vec::new()),
        }
    }
}

impl<M: Memory> Memory for LookupBatches<'_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.source.copy(address, destination)
    }

    fn copy_records(
        &self,
        sources: engine_native_memory::memory::RecordSources<'_>,
        layout: &engine_native_memory::memory::RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        let engine_native_memory::memory::RecordSources::Strided {
            base,
            stride,
            count,
        } = sources
        else {
            panic!("modifier entries must retain their exact array layout");
        };
        assert!((1..=SNAPSHOT_BATCH).contains(&count));
        assert_eq!(stride, 16);
        assert_eq!(layout.stride(), 16);
        assert_eq!(layout.field_count(), 1);
        let field = &layout.fields()[0];
        assert_eq!(
            (field.source_offset, field.destination_offset, field.len),
            (0, 0, 16)
        );
        assert_eq!(destination.len(), count * 16);
        self.batches.borrow_mut().push((base, count));
        self.source.copy_records(sources, layout, destination)
    }
}

#[test]
fn raw_lookup_batches_keep_signed_values_absence_and_cross_batch_matches() {
    let source = SnapshotMemory::new(130, None);
    {
        let mut bytes = source.bytes.borrow_mut();
        for (index, entry) in bytes[0x600..].chunks_exact_mut(16).enumerate() {
            entry[..4].copy_from_slice(&(index as u32 * 2 + 1).to_le_bytes());
        }
        bytes[0x608..0x610].copy_from_slice(&i64::MIN.to_le_bytes());
        let last = &mut bytes[0x600 + 129 * 16..][..16];
        last[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        last[8..].copy_from_slice(&i64::MAX.to_le_bytes());
    }
    let memory = LookupBatches::new(&source);
    let mut output = [Value::default(); 7];
    lookup_many(
        &memory,
        0x1000,
        &[1, 2, 127, 128, 129, 259, u32::MAX],
        &mut output,
    )
    .unwrap();
    assert_eq!(
        output.map(|value| (value.present, value.raw)),
        [
            (true, i64::MIN),
            (false, 0),
            (true, -945),
            (false, 0),
            (true, -960),
            (false, 0),
            (true, i64::MAX)
        ]
    );
    assert_eq!(source.calls.get(), 131);
    assert_eq!(memory.batches.borrow().len(), 3);
}

#[test]
fn raw_lookup_batches_reject_invalid_extents_before_entries_and_leave_invalid_outputs_alone() {
    for (data, capacity, count) in [
        (0_u64, 1_u32, 1_u32),
        (0x1600, 1, 2),
        (0x1600, u32::MAX, 1),
        (u64::MAX - 15, 2, 2),
    ] {
        let source = SnapshotMemory::new(2, None);
        {
            let mut bytes = source.bytes.borrow_mut();
            let header = &mut bytes[engine_native_memory::country_identity::MODIFIER_ACCUMULATOR..][..16];
            header[..8].copy_from_slice(&data.to_le_bytes());
            header[8..12].copy_from_slice(&capacity.to_le_bytes());
            header[12..].copy_from_slice(&count.to_le_bytes());
        }
        let memory = LookupBatches::new(&source);
        let mut output = [Value {
            raw: 77,
            present: true,
        }];
        assert_eq!(
            lookup_many(&memory, 0x1000, &[1], &mut output),
            Err("modifier accumulator header unreadable or invalid")
        );
        assert_eq!(output, [Value::default()]);
        assert_eq!(source.calls.get(), 1);
        assert!(memory.batches.borrow().is_empty());
    }
    let source = SnapshotMemory::new(2, None);
    let marker = Value {
        raw: 77,
        present: true,
    };
    for keys in [vec![0], vec![2, 1], vec![1, 1]] {
        let mut output = vec![marker; keys.len()];
        assert_eq!(
            lookup_many_at(&source, 0x1000, &keys, &mut output),
            Err("modifier lookup keys or output invalid")
        );
        assert!(output.iter().all(|value| *value == marker));
    }
    assert_eq!(
        lookup_many_at(&source, 0x1000, &[1], &mut []),
        Err("modifier lookup keys or output invalid")
    );
    assert_eq!(lookup_many_at(&source, usize::MAX, &[], &mut []), Ok(()));
    assert_eq!(source.calls.get(), 0);
}

#[test]
fn resolves_multiple_keys_exactly_and_checks_the_unselected_suffix() {
    let mut bytes = vec![0; 0x700];
    bytes[engine_native_memory::country_identity::MODIFIER_ACCUMULATOR..engine_native_memory::country_identity::MODIFIER_ACCUMULATOR + 8]
        .copy_from_slice(&0x1600_u64.to_le_bytes());
    bytes[engine_native_memory::country_identity::MODIFIER_ACCUMULATOR + 8..engine_native_memory::country_identity::MODIFIER_ACCUMULATOR + 12]
        .copy_from_slice(&3_u32.to_le_bytes());
    bytes[engine_native_memory::country_identity::MODIFIER_ACCUMULATOR + 12..engine_native_memory::country_identity::MODIFIER_ACCUMULATOR + 16]
        .copy_from_slice(&3_u32.to_le_bytes());
    for (index, (key, raw)) in [(2_u32, i64::MIN), (5, 0), (9, i64::MAX)]
        .into_iter()
        .enumerate()
    {
        let at = 0x600 + index * 16;
        bytes[at..at + 4].copy_from_slice(&key.to_le_bytes());
        bytes[at + 8..at + 16].copy_from_slice(&raw.to_le_bytes());
    }
    let mut output = [Value::default(); 4];
    lookup_many(
        &SliceMemory {
            base: 0x1000,
            bytes: &bytes,
        },
        0x1000,
        &[2, 4, 5, 9],
        &mut output,
    )
    .unwrap();
    assert_eq!(
        output,
        [
            Value {
                raw: i64::MIN,
                present: true
            },
            Value::default(),
            Value {
                raw: 0,
                present: true
            },
            Value {
                raw: i64::MAX,
                present: true
            }
        ]
    );
    bytes[0x620..0x624].copy_from_slice(&5_u32.to_le_bytes());
    assert!(
        lookup(
            &SliceMemory {
                base: 0x1000,
                bytes: &bytes
            },
            0x1000,
            2
        )
        .is_err()
    );
}

#[test]
fn arbitrary_accumulator_preserves_presence_and_absence_without_metadata() {
    let mut bytes = [0_u8; 64];
    bytes[..8].copy_from_slice(&0x1020_u64.to_le_bytes());
    bytes[8..12].copy_from_slice(&2_u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&2_u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&2_u32.to_le_bytes());
    bytes[40..48].copy_from_slice(&i64::MIN.to_le_bytes());
    bytes[48..52].copy_from_slice(&5_u32.to_le_bytes());
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    assert_eq!(
        lookup_at(&memory, 0x1000, 2),
        Ok(Value {
            raw: i64::MIN,
            present: true
        })
    );
    assert_eq!(
        lookup_at(&memory, 0x1000, 5),
        Ok(Value {
            raw: 0,
            present: true
        })
    );
    assert_eq!(lookup_at(&memory, 0x1000, 3), Ok(Value::default()));
    assert_eq!(
        lookup_effective_at(&memory, usize::MAX, 0x1000, 3),
        Ok(EffectiveValue::default())
    );
    assert!(lookup_effective_at(&memory, usize::MAX, 0x1000, 5).is_err());
    assert_eq!(lookup_many_at(&memory, usize::MAX, &[], &mut []), Ok(()));
    for keys in [vec![0], vec![5, 2], vec![2, 2]] {
        assert!(
            lookup_many_at(
                &memory,
                0x1000,
                &keys,
                &mut vec![Value::default(); keys.len()]
            )
            .is_err()
        );
    }
}
