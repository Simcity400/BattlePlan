use super::*;

static EXCLUSIVE: Mutex<()> = Mutex::new(());

#[test]
fn detach_waits_for_admitted_callbacks_after_stopping_receipt_admission() {
    let _exclusive = EXCLUSIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    LOG.enabled.store(true, Ordering::SeqCst);
    let call = LOG.enter();
    assert!(LOG.enabled.load(Ordering::SeqCst));
    let mut hooks = Hooks {
        taps: Vec::new(),
        publication_attempted: false,
    };
    assert_eq!(hooks.set_enabled(false), Ok(false));
    assert!(!LOG.enabled.load(Ordering::SeqCst));
    assert_eq!(active(), 1);
    drop(call);
    assert_eq!(active(), 0);
    assert!(stop_admission_and_drained());
}

struct Memory(Vec<u8>);
impl engine_native_memory::Memory for Memory {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        let Some(end) = address.checked_add(output.len()) else {
            return false;
        };
        let Some(bytes) = self.0.get(address..end) else {
            return false;
        };
        output.copy_from_slice(bytes);
        true
    }
}
fn name(memory: &mut Memory, bytes: &[u8]) -> native::StoredName {
    memory.0[0x358..0x368].fill(0);
    memory.0[0x358..0x358 + bytes.len()].copy_from_slice(bytes);
    memory.0[0x368..0x370].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
    memory.0[0x370..0x378].copy_from_slice(&15_u64.to_le_bytes());
    native::stored_name(memory, 0x100, 2).unwrap()
}

#[test]
fn stored_names_and_signed_awards_survive_a_growing_handover_and_later_rename() {
    let log = Log::new(2);
    let spill = Spill::new();
    let buffer = Buffer::new(2, 16, Default::default()).unwrap();
    let mut memory = Memory(vec![0; 0x400]);
    let first = name(&mut memory, b"before");
    append_buffer(
        &log,
        &spill,
        &buffer,
        Entry {
            amount: 0,
            ..Default::default()
        },
        Some(first),
        &memory,
    );
    let second = name(&mut memory, b"after");
    append_buffer(
        &log,
        &spill,
        &buffer,
        Entry {
            amount: -9,
            ..Default::default()
        },
        Some(second),
        &memory,
    );
    let mut output = vec![Entry::default()];
    let mut names = vec![0; 16];
    let (drained, len, required) =
        handover_buffers(&log, &spill, &buffer, None, engine_native_memory::walk::Buffer::Growing(&mut output), engine_native_memory::walk::Buffer::Growing(&mut names), None).unwrap();
    assert_eq!(
        (drained.copied, drained.pending, len, required),
        (2, 2, 11, 11)
    );
    assert_eq!(output[0].amount, 0);
    assert_eq!(output[1].amount, -9);
    assert_eq!(output[1].name, Some((6, 5)));
    assert_eq!(&names[..11], b"beforeafter");
}

#[test]
fn a_name_past_the_stride_is_kept_whole_with_its_money() {
    let log = Log::new(1);
    let spill = Spill::new();
    let buffer = Buffer::new(1, 2, Default::default()).unwrap();
    let mut memory = Memory(vec![0; 0x400]);
    let stored = name(&mut memory, b"long");
    assert!(append_buffer(
        &log,
        &spill,
        &buffer,
        Entry {
            amount: -1,
            ..Default::default()
        },
        Some(stored),
        &memory,
    ));
    let mut output = vec![Entry::default()];
    let mut names = vec![0; 4];
    let (drained, len, required) =
        handover_buffers(&log, &spill, &buffer, None, engine_native_memory::walk::Buffer::Growing(&mut output), engine_native_memory::walk::Buffer::Growing(&mut names), None).unwrap();
    assert_eq!((drained.copied, len, required), (1, 4, 4));
    assert_eq!(output[0].amount, -1);
    assert_eq!(output[0].name, Some((0, 4)));
    assert_eq!(output[0].name_reason, None);
    assert_eq!(&names, b"long");
    assert!(spill.held().entries.is_empty());
    assert_eq!(log.epoch.load(Ordering::SeqCst), 1);
}

#[test]
fn a_spill_never_waits_for_the_drain_and_a_burst_keeps_every_receipt_and_name_in_order() {
    let log = Log::new(1);
    let spill = Spill::new();
    let buffer = Buffer::new(1, 2, Default::default()).unwrap();
    let mut memory = Memory(vec![0; 0x400]);
    name(&mut memory, b"long");
    let consumer = spill.held.lock().unwrap();
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let (log, spill, buffer, memory) = (&log, &spill, &buffer, &memory);
        scope.spawn(move || {
            for amount in 1..=50 {
                let stored = (amount > 1).then(|| native::stored_name(memory, 0x100, 2).unwrap());
                let entry = Entry {
                    amount,
                    ..Default::default()
                };
                assert!(append_buffer(log, spill, buffer, entry, stored, memory));
            }
            done.send(()).unwrap();
        });
        finished
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("a fuel receipt spill waited for the drain's lock");
        drop(consumer);
    });
    let mut output = Vec::new();
    let mut names = Vec::new();
    let (drained, len, required) = handover_buffers(
        &log,
        &spill,
        &buffer,
        None,
        engine_native_memory::walk::Buffer::Growing(&mut output),
        engine_native_memory::walk::Buffer::Growing(&mut names),
        None,
    )
    .unwrap();
    assert_eq!((drained.copied, drained.pending, len, required), (50, 50, 196, 196));
    assert_eq!((output[0].amount, output[0].name), (1, None));
    for (n, entry) in output[1..50].iter().enumerate() {
        assert_eq!(entry.amount, n as i64 + 2);
        assert_eq!(entry.name, Some((n * 4, 4)));
    }
    assert_eq!(names[..196], b"long".repeat(49)[..]);
    assert!(spill.held().entries.is_empty());
    assert_eq!(log.epoch.load(Ordering::SeqCst), 1);
}

#[test]
fn receipts_before_the_first_buffer_are_handed_over_after_it_installs() {
    let _guard = EXCLUSIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    release().unwrap();
    for amount in [3, -4] {
        assert!(append(
            &LOG.enter(),
            Entry {
                amount,
                ..Default::default()
            },
            None,
            &Memory(Vec::new())
        ));
    }
    offer(1, 0);
    install_offered();
    assert!(!LIVE.load(Ordering::SeqCst).is_null());
    assert!(append(
        &LOG.enter(),
        Entry {
            amount: 5,
            ..Default::default()
        },
        None,
        &Memory(Vec::new())
    ));
    LOG.enabled.store(true, Ordering::SeqCst);
    let mut entries = Vec::new();
    let (drained, _, _) = drain(&mut entries, &mut Vec::new()).unwrap();
    LOG.enabled.store(false, Ordering::SeqCst);
    assert_eq!((drained.copied, drained.pending), (3, 3));
    assert_eq!(
        entries[..3].iter().map(|entry| entry.amount).collect::<Vec<_>>(),
        [3, -4, 5]
    );
    release().unwrap();
}

fn started(root: u64) -> Pending {
    Pending {
        root,
        epoch: LOG.epoch.load(Ordering::SeqCst),
        started: native::Started {
            country: root as u32,
            ..Default::default()
        },
        located: native::Located::new(
            0,
            engine_native_memory::country_identity::Country {
                pointer: 0,
                canonical_slot: 0,
                id: root as u32,
            },
        ),
        stamp: (0, 0),
        received: [0; 3],
        refused: false,
        cause: None,
    }
}

#[test]
fn only_a_standing_root_lends_its_location() {
    let _guard = EXCLUSIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let standing = Pending {
        stamp: stamp(),
        ..started(7)
    };
    assert_eq!(held(&standing), Some(standing.located));
    let refused = Pending {
        refused: true,
        cause: Some(1),
        ..standing
    };
    assert_eq!(held(&refused), None);
    let stale_epoch = Pending {
        epoch: standing.epoch.wrapping_add(1),
        ..standing
    };
    assert_eq!(held(&stale_epoch), None);
    let earlier_hour = Pending {
        stamp: (standing.stamp.0, standing.stamp.1.wrapping_sub(1)),
        ..standing
    };
    assert_eq!(held(&earlier_hour), None);
}

#[test]
fn stale_publisher_can_fill_successor_before_the_boundary_publishes_it() {
    let log = Log::new(1);
    let spill = Spill::new();
    let old = Buffer::new(1, 0, Default::default()).unwrap();
    let mut fresh = Buffer::new(2, 0, Default::default()).unwrap();
    let memory = Memory(Vec::new());
    assert!(append_buffer(
        &log,
        &spill,
        &old,
        Entry {
            amount: 5,
            ..Default::default()
        },
        None,
        &memory
    ));
    old.next.store(&raw mut fresh, Ordering::Release);
    assert!(
        old.publishers
            .compare_exchange(0, usize::MAX, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    );
    let lease = publishing(&old).unwrap();
    assert!(append_buffer(
        &log,
        &spill,
        lease.0,
        Entry {
            amount: 9,
            ..Default::default()
        },
        None,
        &memory
    ));
    drop(lease);
    let epoch = log.epoch.load(Ordering::SeqCst);
    assert!(successor(&old).is_some());
    let mut entries = Vec::new();
    let (drained, _, _) = handover_buffers(
        &log,
        &spill,
        &fresh,
        Some(&old),
        engine_native_memory::walk::Buffer::Growing(&mut entries),
        engine_native_memory::walk::Buffer::Growing(&mut Vec::new()),
        None,
    )
    .unwrap();
    assert_eq!((drained.first, drained.cursor, drained.copied), (0, 2, 2));
    assert_eq!((entries[0].amount, entries[1].amount), (5, 9));
    assert_eq!(log.epoch.load(Ordering::SeqCst), epoch);
}

#[test]
fn concurrent_callbacks_and_short_drains_keep_all_receipts_and_name_bytes() {
    let _guard = EXCLUSIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    release().unwrap();
    NAME_STRIDE.store(6, Ordering::Release);
    offer(5000, 30_000);
    install_offered();
    LOG.enabled.store(true, Ordering::SeqCst);
    let epoch = LOG.epoch.load(Ordering::SeqCst);
    let done = AtomicUsize::new(0);
    let mut seen = vec![false; 5000];
    let mut output = vec![Entry::default(); 137];
    let mut names = vec![0; 137 * 6];
    let mut count = 0;
    struct Done<'a>(&'a AtomicUsize);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Release);
        }
    }
    std::thread::scope(|scope| {
        for lane in 0..8 {
            let done = &done;
            scope.spawn(move || {
                let _done = Done(done);
                let mut memory = Memory(vec![0; 0x400]);
                for country in (lane..5000).step_by(8) {
                    let stored = name(&mut memory, b"before");
                    assert!(append(
                        &LOG.enter(),
                        Entry {
                            country: country as u32,
                            ..Default::default()
                        },
                        Some(stored),
                        &memory
                    ));
                    std::thread::yield_now();
                }
            });
        }
        loop {
            let finished = done.load(Ordering::Acquire) == 8;
            let (drained, _, _) = drain(&mut output, &mut names).unwrap();
            if finished && drained.copied == 0 {
                assert_eq!(drained.pending, 0);
                break;
            }
            assert!(drained.copied <= drained.pending);
            for entry in &output[..drained.copied] {
                let index = entry.country as usize;
                assert!(!seen[index]);
                seen[index] = true;
                let (start, length) = entry.name.unwrap();
                assert_eq!(&names[start..start + length], b"before");
                count += 1;
            }
            std::thread::yield_now();
        }
    });
    LOG.enabled.store(false, Ordering::SeqCst);
    assert_eq!(count, 5000);
    assert!(seen.into_iter().all(|observed| observed));
    assert_eq!(LOG.epoch.load(Ordering::SeqCst), epoch);
    assert_eq!(ENTRY_CONSUMED.load(Ordering::Relaxed), 5000);
    assert_eq!(NAME_CONSUMED.load(Ordering::Relaxed), 30_000);
    release().unwrap();
}

#[test]
fn partial_drain_reclaims_only_consumed_root_slots_under_out_of_order_reservation() {
    let log = Log::new(4);
    let spill = Spill::new();
    let buffer = Buffer::new(4, 32, Default::default()).unwrap();
    assert_eq!(buffer.roots.len(), 4);
    let memory = Memory(Vec::new());
    let mapping = [(0_u64, 1_usize, 101_i64), (1, 0, 202), (2, 2, 303), (3, 3, 404)];
    log.cursor.store(4, Ordering::SeqCst);
    buffer.cursor.store(4, Ordering::Release);
    for (entry_index, root_pos, amount) in mapping {
        buffer.roots[root_pos]
            .owner
            .store(entry_index + 1, Ordering::Release);
        // SAFETY: Test owns this local `Buffer` exclusively.
        unsafe {
            *buffer.roots[root_pos].data.get() = RootData {
                amount,
                ..Default::default()
            };
            *buffer.entries[entry_index as usize].entry.get() = CompactEntry {
                root: entry_index + 10,
                payload: CompactPayload::Root {
                    country: (entry_index + 1) as u32,
                    index: root_pos as u32,
                },
            };
            *buffer.entries[entry_index as usize].name_required.get() = 0;
        }
        buffer.entries[entry_index as usize]
            .published
            .store(entry_index + 1, Ordering::Release);
    }

    let mut one = [Entry::default(); 1];
    let mut names = [0_u8; 32];
    let (drained, _, _) = handover_buffers(
        &log,
        &spill,
        &buffer,
        None,
        engine_native_memory::walk::Buffer::Exact(&mut one),
        engine_native_memory::walk::Buffer::Exact(&mut names),
        None,
    )
    .unwrap();
    assert_eq!((drained.copied, drained.pending), (1, 4));
    assert_eq!(one[0].amount, 101);
    assert_eq!(buffer.roots[1].owner.load(Ordering::Acquire), 0);
    assert_eq!(buffer.roots[0].owner.load(Ordering::Acquire), 2);

    assert!(append_buffer(
        &log,
        &spill,
        &buffer,
        Entry {
            root: 14,
            country: 5,
            amount: 505,
            ..Default::default()
        },
        None,
        &memory,
    ));
    assert_eq!(buffer.roots[1].owner.load(Ordering::Acquire), 5);
    assert_eq!(buffer.roots[0].owner.load(Ordering::Acquire), 2);

    let mut compact_out = [CompactEntry::default(); 4];
    let mut compact_roots = Vec::new();
    let (drained, _, _) = handover_compact(
        &log,
        &spill,
        &buffer,
        None,
        engine_native_memory::walk::Buffer::Exact(&mut compact_out),
        &mut compact_roots,
        engine_native_memory::walk::Buffer::Exact(&mut names),
        None,
    )
    .unwrap();
    assert_eq!((drained.copied, drained.pending), (4, 4));
    let amounts: Vec<i64> = compact_out
        .iter()
        .map(|entry| match entry.payload {
            CompactPayload::Root { index, .. } => compact_roots[index as usize].amount,
            other => panic!("expected root payload, got {other:?}"),
        })
        .collect();
    assert_eq!(amounts, [202, 303, 404, 505]);
    assert!(buffer
        .roots
        .iter()
        .all(|slot| slot.owner.load(Ordering::Acquire) == 0));
}

#[test]
fn distribution_start_resets_cached_reference_registry_headers() {
    use engine_native::creference_registry as reg;
    use engine_native_parts::reference_bucket as bucket;
    const UNIT: usize = 0x1000;
    let mut state = ThreadState::default();
    let handle = (1_u64 << 32) | 5_u64;
    let root = reg::LOW_ROOTS_RVA.0 + 5 * 8;
    struct RegistryMemory {
        root: usize,
        header: usize,
        bytes: Vec<u8>,
    }
    impl engine_native_memory::Memory for RegistryMemory {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            if address == self.root && output.len() == 8 {
                output.copy_from_slice(&(self.header as u64).to_le_bytes());
                return true;
            }
            let Some(end) = address.checked_add(output.len()) else {
                return false;
            };
            let Some(slice) = self.bytes.get(address..end) else {
                return false;
            };
            output.copy_from_slice(slice);
            true
        }
    }
    let write_table = |bytes: &mut [u8], header: usize, buckets: usize, value: usize| {
        let mask = 7_u32;
        let overflow = 5_u8;
        bytes[header + reg::ENTRIES..header + reg::ENTRIES + 8]
            .copy_from_slice(&(buckets as u64).to_le_bytes());
        bytes[header + reg::COUNT..header + reg::COUNT + 4].copy_from_slice(&1_u32.to_le_bytes());
        bytes[header + reg::MASK..header + reg::MASK + 4].copy_from_slice(&mask.to_le_bytes());
        bytes[header + reg::MASK + 4] = overflow;
        let hash = handle.rotate_left(32).wrapping_mul(reg::HASH_MULTIPLIER);
        let slot = ((hash >> 32) as u32 ^ hash as u32) & mask;
        let cell = buckets + slot as usize * bucket::STRIDE;
        bytes[cell + bucket::TYPE..cell + bucket::TYPE + 8].copy_from_slice(&handle.to_le_bytes());
        bytes[cell + bucket::OBJECT..cell + bucket::OBJECT + 8]
            .copy_from_slice(&(value as u64).to_le_bytes());
        bytes[cell + bucket::DISTANCE] = 1;
        let terminal = buckets + (mask as usize + 1 + overflow as usize) * bucket::STRIDE;
        bytes[terminal + bucket::DISTANCE] = bucket::TERMINAL_DISTANCE;
    };
    let mut bytes = vec![0_u8; 0x2000];
    bytes[UNIT..UNIT + 8]
        .copy_from_slice(&(engine_native::carmy::VTABLE_RVA.0 as u64).to_le_bytes());
    bytes[UNIT + 8..UNIT + 12].copy_from_slice(&0_u32.to_le_bytes());
    bytes[UNIT + 24..UNIT + 32].copy_from_slice(&handle.to_le_bytes());
    let owner_at = UNIT + engine_native::cunit::ROSTER_OWNER;
    bytes[owner_at..owner_at + 4].copy_from_slice(&7_u32.to_le_bytes());
    write_table(&mut bytes, 0x100, 0x200, UNIT + 0x10);
    let mut reg_mem = RegistryMemory {
        root,
        header: 0x100,
        bytes,
    };
    let expected = native::Recipient {
        kind: 0,
        reference: handle,
        owner: 7,
        host: 0,
    };
    assert_eq!(
        native::unit_with(&reg_mem, 0, UNIT, 0, &mut state.registry),
        Ok((expected, false))
    );
    assert_eq!(
        native::unit_with(&reg_mem, 0, UNIT, 0, &mut state.registry),
        Ok((expected, true))
    );
    reg_mem.bytes[0x200..0x600].fill(0);
    write_table(&mut reg_mem.bytes, 0x100, 0x800, UNIT + 0x10);
    assert!(
        native::unit_with(&reg_mem, 0, UNIT, 0, &mut state.registry).is_err(),
        "reused registry header must fail against relocated buckets before a new distribution"
    );
    let _ = state.begin_distribution(started(1));
    assert_eq!(
        native::unit_with(&reg_mem, 0, UNIT, 0, &mut state.registry),
        Ok((expected, false))
    );
}
