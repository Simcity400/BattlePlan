use super::*;
use engine_native_memory::memory::SliceMemory;

#[test]
fn carried_splice_keeps_order_offsets_aliases_masks_and_bulk_without_read_charges() {
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &[17; 16],
    };
    let bytes = [1, 2, 3, 4, 5, 6, 7, 8];
    let spans = [
        Span {
            addr: 0x2000,
            len: 4,
            ok: true,
            mask: 1,
            start: 4,
            bulk: false,
        },
        Span {
            addr: 0x3000,
            len: 8,
            ok: true,
            mask: 2,
            start: 0,
            bulk: true,
        },
        Span {
            addr: 0x2000,
            len: 4,
            ok: true,
            mask: 3,
            start: 0,
            bulk: false,
        },
    ];
    let mut log = RawLog::<2>::new(1, 4);
    assert_eq!(log.take(&memory, 0x1000, 4, 1), Some(0));
    let reads = log.raw_bytes;
    let mut expected = log.spans.clone();
    assert!(log.splice(&spans, &bytes));
    assert_eq!(log.raw_bytes, reads);
    expected.extend(spans.into_iter().map(|span| Span {
        start: 4 + span.start,
        ..span
    }));
    assert_eq!(log.spans, expected);
    assert_eq!(
        log.bytes.as_ref(),
        &[17, 17, 17, 17, 1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert!(log.has_bulk);
    assert!(!log.overflowed);
    assert_eq!(log.fault, [false; 2]);
}

#[test]
fn growth_preserves_raw_prefixes_and_first_fault_without_retry() {
    struct Once {
        reads: std::cell::RefCell<Vec<usize>>,
    }
    impl Memory for Once {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            assert!(
                !self.reads.borrow().contains(&address),
                "native read repeated"
            );
            self.reads.borrow_mut().push(address);
            if address == 0x9000 {
                return false;
            }
            destination.fill(address as u8);
            true
        }
    }
    let memory = Once {
        reads: Default::default(),
    };
    let mut log = RawLog::<1>::new(1, 1);
    for ordinal in 0..5000 {
        assert_eq!(log.take(&memory, 0x1000 + ordinal, 4, 1), Some(ordinal * 4));
    }
    assert_eq!(log.take(&memory, 0x9000, 4, 1), None);
    assert!(!log.overflowed);
    assert!(log.fault[0]);
    let reader = Recorded::build(&log).unwrap();
    for ordinal in 0..5000 {
        let mut bytes = [0; 4];
        assert!(reader.copy(0x1000 + ordinal, &mut bytes));
        assert_eq!(bytes, [(0x1000 + ordinal) as u8; 4]);
    }
    assert!(!reader.copy(0x9000, &mut [0; 4]));
    assert_eq!(memory.reads.borrow().len(), 5001);
}

fn immutable_view_positions(reader: &Recorded<'_>) -> (Vec<usize>, usize, usize) {
    (
        reader
            .index()
            .slots
            .iter()
            .map(|slot| slot.get() as usize)
            .collect(),
        reader.next_exact.get(),
        reader.last_bulk.get(),
    )
}

fn immutable_view_log() -> RawLog<1> {
    let mut log = RawLog::new(16, 512);
    log.has_bulk = true;
    let bytes: Vec<u8> = (0..64).collect();
    assert_eq!(
        log.take_bulk(
            &SliceMemory {
                base: 0x1000,
                bytes: &bytes
            },
            0x1000,
            64,
            1
        ),
        Some(0)
    );
    log
}

#[test]
fn immutable_view_borrows_current_bytes_without_changing_independent_cursors() {
    let mut log = immutable_view_log();
    for value in [71, 93] {
        assert!(
            log.take(
                &SliceMemory {
                    base: 0x3000,
                    bytes: &[value]
                },
                0x3000,
                1,
                1
            )
            .is_some()
        );
    }
    log.spans.push(Span {
        addr: 0x1010,
        len: 0,
        ok: false,
        mask: 1,
        start: 0,
        bulk: false,
    });
    {
        let first = Recorded::build(&log).unwrap();
        let second = Recorded::build(&log).unwrap();
        let mut outside = [0];
        assert!(first.copy(0x3000, &mut outside));
        assert_eq!(outside, [71]);
        let before = immutable_view_positions(&first);
        let view = first.immutable_view(0x1001, 62).unwrap();
        assert_eq!(view.base, 0x1001);
        assert!(std::ptr::eq(view.bytes.as_ptr(), log.bytes[1..].as_ptr()));
        for (address, len) in [(0x1001, 1), (0x1007, 9), (0x103d, 2)] {
            let mut direct = vec![0; len];
            let mut replay = vec![0; len];
            assert!(view.copy(address, &mut direct));
            assert!(second.copy(address, &mut replay));
            assert_eq!(direct, replay);
        }
        assert_eq!(immutable_view_positions(&first), before);
        assert!(first.immutable_view(0x1000, 64).is_none());
        assert_eq!(immutable_view_positions(&first), before);
        assert!(first.copy(0x3000, &mut outside));
        assert_eq!(outside, [93]);
        assert!(second.copy(0x3000, &mut outside));
        assert_eq!(outside, [71]);
        assert!(second.copy(0x3000, &mut outside));
        assert_eq!(outside, [93]);
        assert!(first.copy(0x3000, &mut outside));
        assert_eq!(outside, [93]);
    }
    log.bytes.extend_from_slice(&[0xa7; 64]);
    let current_start = log.bytes.len() - 64;
    log.spans[0].start = current_start as u32;
    log.spans[0].mask = 0;
    let reader = Recorded::build(&log).unwrap();
    assert_eq!(
        reader.immutable_view(0x1001, 62).unwrap().bytes,
        &[0xa7; 62]
    );
}

#[test]
fn initialized_arena_gathers_hide_dirty_failed_fields_and_unread_suffixes() {
    struct PartialSource {
        fail: usize,
        partial: usize,
        calls: RefCell<Vec<(usize, usize)>>,
    }
    impl Memory for PartialSource {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            self.calls.borrow_mut().push((address, destination.len()));
            let complete = address != self.fail;
            let len = if complete {
                destination.len()
            } else {
                self.partial.min(destination.len())
            };
            destination[..len].fill((address / 8) as u8);
            complete
        }
    }
    for completed in 0..=4 {
        for partial in [0, 3, 7] {
            let mut log = RawLog::<2>::new(8, 64);
            log.bytes.storage.fill(0xda);
            log.bytes.extend_from_slice(&[0xb3, 0x91, 0x7e]);
            let source = PartialSource {
                fail: 0x1000 + completed * 8,
                partial,
                calls: RefCell::default(),
            };
            assert_eq!(
                log.take_array_chunk(&source, 0x1000, 8, 4, 2),
                Some((3, completed))
            );
            let mut expected = vec![0xb3, 0x91, 0x7e];
            for index in 0..completed {
                expected.extend_from_slice(&[(0x1000 / 8 + index) as u8; 8]);
            }
            assert_eq!(log.bytes, expected);
            assert!(log.bytes.get(expected.len()).is_none());
            assert_eq!(source.calls.borrow().len(), (completed + 1).min(4));
            assert_eq!(log.raw_bytes, [0, (completed * 8) as u64]);
            assert_eq!(log.fault, [false, completed != 4]);
            if completed != 4 {
                let reader = Recorded::build(&log).unwrap();
                let mut failed = [0xe7; 8];
                assert!(!reader.copy(source.fail, &mut failed));
                assert_eq!(failed, [0xe7; 8]);
            }
            let current = SliceMemory {
                base: 0x2000,
                bytes: &[31; 4],
            };
            assert_eq!(log.take(&current, 0x2000, 4, 1), Some(expected.len()));
            expected.extend_from_slice(&[31; 4]);
            assert_eq!(log.bytes, expected);
        }
    }
    for partial in [0, 2, 3] {
        let mut log = RawLog::<2>::new(8, 32);
        log.bytes.storage.fill(0xe3);
        log.bytes.extend_from_slice(&[0xb3, 0x91, 0x7e]);
        let source = PartialSource {
            fail: 0x1008,
            partial,
            calls: RefCell::default(),
        };
        assert_eq!(
            log.take_scattered(
                &source,
                [0x1000, usize::MAX, 0x1008, 0x1010],
                [8, 0, 4, 4],
                [1, 1, 2, 1],
            ),
            Some(([3, 11, 11, 15], 2))
        );
        assert_eq!(*source.calls.borrow(), vec![(0x1000, 8), (0x1008, 4)]);
        assert_eq!(log.bytes, [0xb3, 0x91, 0x7e, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(log.bytes.get(11).is_none());
        assert_eq!(log.raw_bytes, [8, 0]);
        assert_eq!(log.fault, [false, true]);
        let reader = Recorded::build(&log).unwrap();
        assert!(!reader.copy(0x1008, &mut [0; 4]));
        assert!(!reader.copy(0x1010, &mut [0; 4]));
    }
}







#[test]
fn cached_index_rebuilds_when_address_or_failure_changes() {
    let mut log = RawLog::<1>::new(4, 32);
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &[9; 16],
    };
    log.take(&memory, 0x1000, 8, 1).unwrap();
    assert!(Recorded::build(&log).unwrap().copy(0x1000, &mut [0; 8]));
    log.clear();
    log.take(&memory, 0x1008, 8, 1).unwrap();
    {
        let recorded = Recorded::build(&log).unwrap();
        assert!(!recorded.copy(0x1000, &mut [0; 8]));
        assert!(recorded.copy(0x1008, &mut [0; 8]));
    }
    log.clear();
    assert!(log.take(&FailAll, 0x1008, 8, 1).is_none());
    assert!(!Recorded::build(&log).unwrap().copy(0x1008, &mut [0; 8]));
}

#[test]
fn simultaneous_recorded_views_have_independent_cursors() {
    let mut log = RawLog::<1>::new(4, 32);
    for byte in [7, 19] {
        log.take(
            &SliceMemory {
                base: 0x1000,
                bytes: &[byte; 8],
            },
            0x1000,
            8,
            1,
        )
        .unwrap();
    }
    let first = Recorded::build(&log).unwrap();
    let second = Recorded::build(&log).unwrap();
    let mut bytes = [0; 8];
    assert!(first.copy(0x1000, &mut bytes));
    assert!(first.copy(0x1000, &mut bytes));
    assert_eq!(bytes, [19; 8]);
    assert!(second.copy(0x1000, &mut bytes));
    assert_eq!(bytes, [7; 8]);
    drop(first);
    assert!(Recorded::build(&log).unwrap().copy(0x1000, &mut bytes));
    assert_eq!(bytes, [7; 8]);
    assert!(second.copy(0x1000, &mut bytes));
    assert_eq!(bytes, [19; 8]);
}

fn set_index_fixture(log: &mut RawLog<1>, reads: &[(usize, u32, Option<u8>, bool)]) {
    log.clear();
    for &(addr, len, value, bulk) in reads {
        let start = log.bytes.len() as u32;
        if let Some(value) = value {
            log.bytes.resize(log.bytes.len() + len as usize, value);
        }
        log.spans.push(Span {
            addr,
            len,
            ok: value.is_some(),
            mask: 1,
            start,
            bulk,
        });
        log.has_bulk |= bulk;
    }
}

fn assert_recorded_query(
    log: &RawLog<1>,
    recorded: &Recorded<'_>,
    observations: &mut std::collections::BTreeMap<(usize, u32), usize>,
    (address, len): (usize, u32),
) {
    let mut exact = log
        .spans
        .iter()
        .filter(|span| span.addr == address && span.len == len);
    let source = if let Some(first) = exact.next() {
        let observation = observations.entry((address, len)).or_default();
        let mut selected = first;
        for span in exact.take(*observation) {
            selected = span;
        }
        *observation += 1;
        selected.ok.then_some((selected, 0))
    } else {
        log.spans
            .iter()
            .enumerate()
            .filter(|(_, span)| {
                log.has_bulk
                    && span.ok
                    && span.bulk
                    && span.addr <= address
                    && address + len as usize <= span.addr + span.len as usize
            })
            .max_by_key(|(index, span)| (span.addr, span.addr + span.len as usize, *index))
            .map(|(_, span)| (span, address - span.addr))
    };
    let mut bytes = vec![0xee; len as usize];
    assert_eq!(recorded.copy(address, &mut bytes), source.is_some());
    if let Some((span, offset)) = source {
        let start = span.start as usize + offset;
        assert_eq!(bytes, log.bytes[start..start + len as usize]);
    } else {
        assert!(bytes.iter().all(|byte| *byte == 0xee));
    }
}

fn assert_index_fixture(log: &RawLog<1>) {
    let recorded = Recorded::build(log).unwrap();
    let mut observations = std::collections::BTreeMap::<(usize, u32), usize>::new();
    for _ in 0..3 {
        for span in &log.spans {
            for (address, len) in [
                (span.addr, span.len),
                (span.addr + 1, span.len.saturating_sub(1).max(1)),
                (span.addr, span.len.saturating_add(1)),
            ] {
                assert_recorded_query(log, &recorded, &mut observations, (address, len));
            }
        }
    }
}

#[test]
fn exact_length_mask_includes_failures_and_preserves_exact_over_bulk() {
    let mut log = RawLog::<1>::default();
    set_index_fixture(
        &mut log,
        &[
            (0x1000, 128, Some(7), true),
            (0x1008, 12, None, false),
            (0x1008, 12, Some(19), false),
            (0x1008, 12, None, false),
            (0x2000, 13, None, true),
        ],
    );
    let recorded = Recorded::build(&log).unwrap();
    for len in [12, 13, 128] {
        assert!(recorded.index().may_have_exact_length(len));
    }
    let mut observations = std::collections::BTreeMap::new();
    for query in [
        (0x1008, 12),
        (0x1009, 12),
        (0x1008, 12),
        (0x1008, 12),
        (0x1008, 12),
        (0x2000, 13),
        (0x1004, 13),
    ] {
        assert_recorded_query(&log, &recorded, &mut observations, query);
    }
    assert_eq!(
        recorded.index().cursor(&log.spans, 0x1008, 12).unwrap().get(),
        3
    );
}

#[test]
fn unique_exact_hint_never_skips_an_earlier_duplicate_observation() {
    let mut log = RawLog::<1>::default();
    set_index_fixture(
        &mut log,
        &[
            (0x1000, 4, Some(7), false),
            (0x2000, 4, Some(11), false),
            (0x1000, 4, None, false),
            (0x3000, 4, Some(19), false),
            (0x1000, 4, Some(23), false),
            (0x4000, 8, Some(31), false),
        ],
    );
    let recorded = Recorded::build(&log).unwrap();
    assert_eq!(
        recorded.index().next,
        [2, u32::MAX, 4, u32::MAX, 4, u32::MAX]
    );
    let mut observations = std::collections::BTreeMap::new();
    for query in [
        (0x2000, 4),
        (0x1000, 4),
        (0x3000, 4),
        (0x1000, 4),
        (0x3000, 4),
        (0x1000, 4),
        (0x2000, 4),
        (0x1000, 4),
        (0x4000, 8),
        (0x1000, 4),
    ] {
        assert_recorded_query(&log, &recorded, &mut observations, query);
    }
}

#[test]
fn index_refresh_handles_insertions_deletions_reorders_and_duplicate_faults() {
    let a = (0x1000, 4, Some(7), false);
    let b = (0x2000, 8, Some(11), false);
    let c = (0x3000, 4, Some(19), false);
    let d = (0x4000, 4, Some(31), false);
    let failed_a = (0x1000, 4, None, false);
    let later_a = (0x1000, 4, Some(47), false);
    let mut log = RawLog::<1>::default();
    for reads in [
        vec![a, b, later_a, c],
        vec![a, b, failed_a, later_a, c],
        vec![d, a, b, failed_a, later_a, c],
        vec![d, a, failed_a, later_a, c],
        vec![d, a, failed_a, later_a, c, b],
        vec![c, failed_a, d, later_a, a, b],
        vec![c, (0x1000, 8, Some(59), false), d, a, b],
        vec![],
        vec![failed_a, later_a, a],
    ] {
        set_index_fixture(&mut log, &reads);
        assert_index_fixture(&log);
        let cached = log.index.borrow();
        let index = cached.as_ref().unwrap();
        let keys: std::collections::BTreeSet<_> =
            reads.iter().map(|read| (read.0, read.1)).collect();
        assert_eq!(index.distinct, keys.len());
        assert_eq!(index.next.len(), reads.len());
        assert_eq!(index.shape.len(), reads.len());
        assert!(
            keys.iter()
                .all(|key| index.cursor(&log.spans, key.0, key.1).is_some())
        );
    }
}

#[test]
fn compact_index_collisions_wrap_and_keep_each_observation_stream() {
    let addresses: Vec<_> = (1..=4096)
        .map(|index| 0x1000 + index * 16)
        .filter(|&address| RecordedIndex::hash(address, 4) & 7 == 7)
        .take(5)
        .collect();
    assert_eq!(addresses.len(), 5);
    let mut log = RawLog::<1>::default();
    set_index_fixture(
        &mut log,
        &[
            (addresses[0], 4, Some(7), false),
            (addresses[1], 4, Some(11), false),
            (addresses[2], 4, None, false),
            (addresses[3], 4, Some(19), false),
            (addresses[0], 4, None, false),
            (addresses[2], 4, Some(23), false),
            (addresses[0], 4, Some(31), false),
        ],
    );
    for _ in 0..3 {
        let recorded = Recorded::build(&log).unwrap();
        assert_eq!(recorded.index().slots.len(), 8);
        assert_eq!(recorded.index().distinct, 4);
        for (index, &address) in addresses[..4].iter().enumerate() {
            assert_eq!(
                recorded.index().slot(&log.spans, address, 4),
                Some((7 + index) & 7)
            );
        }
        assert_eq!(recorded.index().slot(&log.spans, addresses[4], 4), Some(3));
        assert!(recorded.index().cursor(&log.spans, addresses[4], 4).is_none());
        let mut observations = std::collections::BTreeMap::new();
        for _ in 0..4 {
            for &address in addresses.iter().rev() {
                assert_recorded_query(&log, &recorded, &mut observations, (address, 4));
                assert_recorded_query(&log, &recorded, &mut observations, (address, 8));
            }
        }
    }
}

struct FailAll;

impl Memory for FailAll {
    fn copy(&self, _address: usize, _destination: &mut [u8]) -> bool {
        false
    }
}

#[test]
fn record_gathers_stage_each_field_and_replay_to_the_same_fault() {
    use engine_native_memory::memory::{
        CountedMemory,
        ReadCounts,
        RecordField,
        RecordLayout,
        RecordSources,
    };
    struct Fault<'a>(SliceMemory<'a>);
    impl Memory for Fault<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            address != 0x1110 && self.0.copy(address, destination)
        }
    }
    let bytes: Vec<u8> = (0..0x200).map(|at| at as u8).collect();
    let memory = CountedMemory::new(Fault(SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    }));
    let fields = [
        RecordField {
            source_offset: 0,
            destination_offset: 0,
            len: 4,
        },
        RecordField {
            source_offset: 0x10,
            destination_offset: 4,
            len: 2,
        },
    ];
    let layout = RecordLayout::new(&fields, 6).unwrap();
    let sources = RecordSources::Pointers(&[0x1000, 0x1100, 0x1180]);
    let mut log = RawLog::<2>::new(8, 64);
    ReadCounts::take_current();
    let (start, completed) = log.take_records(&memory, sources, &layout, 0x02).unwrap();
    assert_eq!(ReadCounts::take_current().record_calls, 1);
    assert_eq!((start, completed), (0, 3));
    let shape: Vec<_> = log
        .spans
        .iter()
        .map(|s| (s.addr, s.len, s.ok, s.start))
        .collect();
    assert_eq!(
        shape,
        [
            (0x1000, 4, true, 0),
            (0x1010, 2, true, 4),
            (0x1100, 4, true, 6),
            (0x1110, 2, false, 0)
        ]
    );
    assert_eq!(log.fault, [false, true]);
    assert_eq!(log.raw_bytes, [0, 10]);
    let recorded = Recorded::build(&log).unwrap();
    let mut direct = [0; 18];
    let mut replayed = [0; 18];
    assert_eq!(memory.copy_records(sources, &layout, &mut direct), 3);
    assert_eq!(recorded.copy_records(sources, &layout, &mut replayed), 3);
    assert_eq!(direct[..10], replayed[..10]);
    drop(recorded);
    let null = RecordSources::Pointers(&[0x1000, 0, 0x1180]);
    let mut log = RawLog::<2>::new(8, 64);
    ReadCounts::take_current();
    assert_eq!(log.take_records(&memory, null, &layout, 0x02), Some((0, 2)));
    let shape: Vec<_> = log.spans.iter().map(|s| (s.addr, s.len, s.ok)).collect();
    assert_eq!(shape, [(0x1000, 4, true), (0x1010, 2, true), (0, 4, false)]);
    let recorded = Recorded::build(&log).unwrap();
    let mut direct = [0; 18];
    let mut replayed = [0; 18];
    assert_eq!(memory.copy_records(null, &layout, &mut direct), 2);
    assert_eq!(recorded.copy_records(null, &layout, &mut replayed), 2);
    assert_eq!(direct[..6], replayed[..6]);
}

#[test]
fn take_records_bytes_and_failures_with_table_masks() {
    let bytes = [9u8; 64];
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    let mut log = RawLog::<3>::new(8, 64);
    let start = log.take(&memory, 0x1000, 4, 0x01).expect("copy");
    assert_eq!(&log.bytes[start..start + 4], &[9, 9, 9, 9]);
    assert_eq!(log.raw_bytes, [4, 0, 0]);
    assert_eq!(log.take(&memory, 0xdead, 0, 0x02), Some(4));
    assert_eq!(log.spans.len(), 1);
    assert!(log.take(&memory, 0, 4, 0x02).is_none());
    assert!(log.fault[1]);
    assert!(!log.fault[0]);
    assert!(log.take(&FailAll, 0x1010, 4, 0x06).is_none());
    assert_eq!(log.fault, [false, true, true]);
}

#[test]
fn recorded_serves_exact_spans_and_fails_everything_else() {
    let bytes = [7u8; 64];
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    let mut log = RawLog::<2>::new(8, 64);
    log.take(&memory, 0x1000, 8, 0x01);
    log.take(&memory, 0x1020, 4, 0x02);
    let recorded = Recorded::build(&log).unwrap();
    let mut out = [0u8; 8];
    assert!(recorded.copy(0x1000, &mut out));
    assert_eq!(out, [7; 8]);
    assert!(!recorded.copy(0x1000, &mut out[..4]));
    assert!(!recorded.copy(0x1004, &mut out));
    assert!(!recorded.copy(0x2000, &mut out));
    assert!(recorded.copy(0x2000, &mut []));
    assert!(!recorded.copy(0, &mut out));
}

#[test]
fn short_storage_grows_in_the_pass_and_a_torn_length_fails_only_its_read() {
    let bytes = [1u8; 64];
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    let mut log = RawLog::<1>::new(1, 4);
    assert_eq!(log.take(&memory, 0x1000, 4, 0x01), Some(0));
    assert_eq!(log.take(&memory, 0x1010, 4, 0x01), Some(4));
    assert!(!log.overflowed);
    assert_eq!(log.bytes, [1; 8]);
    assert_eq!(log.take(&memory, 0x1000, u32::MAX as usize + 1, 0x01), None);
    assert!(!log.overflowed);
    assert!(!log.grow_for_next());
    assert_eq!(log.refusal(), Some(TORN_READ));
    assert_eq!(log.take(&memory, 0x1000, 1, 0x01), Some(8));
    log.clear();
    assert_eq!(
        (log.overflowed, log.refusal(), log.fault),
        (false, None, [false])
    );
    assert_eq!(log.take(&memory, 0x1000, 4, 0x01), Some(0));
}

#[test]
fn repeated_takes_serve_in_record_order_then_repeat_the_last() {
    let first_bytes = [3u8; 64];
    let first = SliceMemory {
        base: 0x1000,
        bytes: &first_bytes,
    };
    let mut second_bytes = [3u8; 64];
    second_bytes[0] = 9;
    let second = SliceMemory {
        base: 0x1000,
        bytes: &second_bytes,
    };
    let mut log = RawLog::<1>::new(8, 64);
    log.take(&first, 0x1000, 4, 0x01);
    log.take(&second, 0x1000, 4, 0x01);
    let recorded = Recorded::build(&log).unwrap();
    let mut out = [0u8; 4];
    assert!(recorded.copy(0x1000, &mut out));
    assert_eq!(out, [3, 3, 3, 3]);
    assert!(recorded.copy(0x1000, &mut out));
    assert_eq!(out, [9, 3, 3, 3]);
    assert!(recorded.copy(0x1000, &mut out));
    assert_eq!(out, [9, 3, 3, 3]);
    assert!(!recorded.copy(0x2000, &mut out));
}

#[test]
fn bulk_spans_serve_enclosed_unaligned_sub_ranges() {
    let mut bytes = [0u8; 128];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = (index & 0xff) as u8;
    }
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    let mut log = RawLog::<1>::new(8, 128);
    log.has_bulk = true;
    log.take_bulk(&memory, 0x1000, 64, 0x01);
    log.take(&memory, 0x1060, 8, 0x01);
    let recorded = Recorded::build(&log).unwrap();
    let mut out = [0u8; 8];
    assert!(recorded.copy(0x1008, &mut out));
    assert_eq!(out, bytes[8..16]);
    let mut unaligned = [0u8; 7];
    assert!(recorded.copy(0x1003, &mut unaligned));
    assert_eq!(unaligned, bytes[3..10]);
    let mut tail = [0u8; 1];
    assert!(recorded.copy(0x103f, &mut tail));
    assert_eq!(tail, [bytes[63]]);
    let mut straddle = [0u8; 8];
    assert!(!recorded.copy(0x103c, &mut straddle));
    let mut exact = [0u8; 8];
    assert!(recorded.copy(0x1060, &mut exact));
    let mut plain = RawLog::<1>::new(8, 128);
    plain.take(&memory, 0x1000, 64, 0x01);
    let plain_recorded = Recorded::build(&plain).unwrap();
    assert!(!plain_recorded.copy(0x1008, &mut out));
}

#[test]
fn take_inner_rejects_noncanonical_addresses_as_faults_pre_copy() {
    use std::cell::Cell;
    struct Traced<'a> {
        inner: SliceMemory<'a>,
        calls: Cell<usize>,
    }
    impl Memory for Traced<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            self.calls.set(self.calls.get() + 1);
            self.inner.copy(address, destination)
        }
    }
    let bytes = [9u8; 64];
    let memory = Traced {
        inner: SliceMemory {
            base: 0x1000,
            bytes: &bytes,
        },
        calls: Cell::new(0),
    };
    let mut log = RawLog::<2>::new(8, 64);
    for noncanonical in [0x0072_6f74_6361_665fusize, 0x6f74_6361_665f_7374usize] {
        assert!(
            log.take(&memory, noncanonical, 8, 0x01).is_none(),
            "noncanonical {noncanonical:x} must fail pre-copy"
        );
        assert!(log.fault[0]);
        assert!(!log.overflowed);
    }
    assert_eq!(
        memory.calls.get(),
        0,
        "noncanonical takes must not touch memory"
    );
    assert!(log.take(&memory, 0x1000, 8, 0x02).is_some());
    assert_eq!(memory.calls.get(), 1);
    let recorded = Recorded::build(&log).unwrap();
    let mut out = [0u8; 8];
    assert!(!recorded.copy(0x0072_6f74_6361_665f, &mut out));
    assert!(!recorded.copy(0x6f74_6361_665f_7374, &mut out));
    assert!(recorded.copy(0x1000, &mut out));
}

#[test]
fn nested_bulk_arrays_do_not_hide_later_parent_object_fields() {
    let bytes: Vec<u8> = (0..128).collect();
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    let mut log = RawLog::<1>::new(8, 256);
    log.has_bulk = true;
    log.take_bulk(&memory, 0x1000, 128, 1);
    log.take_bulk(&memory, 0x1010, 16, 1);
    log.take_bulk(&memory, 0x1040, 8, 1);
    let recorded = Recorded::build(&log).unwrap();
    let mut out = [0; 24];
    assert!(recorded.copy(0x1028, &mut out));
    assert_eq!(out, bytes[40..64]);
    assert!(recorded.copy(0x1044, &mut out));
    assert_eq!(out, bytes[68..92]);
    assert!(!recorded.copy(0x1070, &mut out));
}

#[test]
fn repeated_failed_reads_keep_their_place_and_do_not_fall_back_to_bulk() {
    let bytes = [7; 64];
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &bytes,
    };
    let mut log = RawLog::<1>::new(8, 128);
    log.has_bulk = true;
    log.take_bulk(&memory, 0x1000, 64, 1);
    log.take(&memory, 0x1010, 8, 1);
    log.take(&FailAll, 0x1010, 8, 1);
    log.take(&memory, 0x1010, 8, 1);
    log.take(&FailAll, 0x1020, 8, 1);
    let recorded = Recorded::build(&log).unwrap();
    let mut out = [0; 8];
    assert!(recorded.copy(0x1010, &mut out));
    assert!(!recorded.copy(0x1010, &mut out));
    assert!(recorded.copy(0x1010, &mut out));
    assert!(recorded.copy(0x1010, &mut out));
    assert!(!recorded.copy(0x1020, &mut out));
    assert!(!recorded.copy(0x1020, &mut out));
}

#[test]
fn recorded_ranges_keep_later_success_and_bulk_outside_a_failed_prefix() {
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &[9; 64],
    };
    let mut log = RawLog::<1>::new(8, 128);
    assert!(log.take(&FailAll, 0x1010, 4, 1).is_none());
    let boundary = log.spans.len();
    assert!(log.take(&memory, 0x1010, 4, 0).is_some());
    assert!(log.take_bulk(&memory, 0x1000, 64, 0).is_some());
    {
        let prefix = Recorded::build_range(&log, 0..boundary).unwrap();
        let mut output = [0xa5; 4];
        assert!(!prefix.copy(0x1010, &mut output));
        assert_eq!(output, [0xa5; 4]);
        assert!(!prefix.copy(0x1004, &mut output));
    }
    {
        let suffix = Recorded::build_range(&log, boundary..log.spans.len()).unwrap();
        let mut output = [0; 4];
        assert!(suffix.copy(0x1010, &mut output));
        assert_eq!(output, [9; 4]);
        assert!(suffix.copy(0x1004, &mut output));
        assert_eq!(output, [9; 4]);
    }
    let prefix = Recorded::build_range(&log, 0..boundary).unwrap();
    assert!(!prefix.copy(0x1010, &mut [0; 4]));
}
