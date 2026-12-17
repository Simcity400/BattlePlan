use super::*;
use crate::sampling::Shared;

#[test]
fn slots_keep_their_place_as_segments_are_added() {
    for index in 0..10_000 {
        let (segment, offset) = locate(index);
        assert!(offset < STEADY << segment, "slot {index}");
        assert_eq!(STEADY * ((1 << segment) - 1) + offset, index);
    }
    let pool = FramePool::new();
    let first = pool.vacant().unwrap();
    let address = std::ptr::from_ref::<Slot>(pool.slot(first));
    let made: Vec<_> = (0..200).map(|_| pool.vacant().unwrap()).collect();
    assert_eq!(made, (1..=200).collect::<Vec<_>>());
    assert_eq!(std::ptr::from_ref::<Slot>(pool.slot(first)), address);
    assert_eq!(pool.made(), 201);
    assert_eq!(pool.live(), 0);
    pool.abandon(57);
    assert_eq!(pool.vacant().unwrap(), 57);
    assert!(pool.slot_bytes() >= 201 * size_of::<Slot>() as u64);
}

#[test]
fn two_builders_making_slots_at_once_never_share_one() {
    let pool = std::sync::Arc::new(FramePool::new());
    let per_builder = 40 * STEADY;
    let start = std::sync::Arc::new(std::sync::Barrier::new(2));
    let builders: Vec<_> = (0..2)
        .map(|_| {
            let pool = std::sync::Arc::clone(&pool);
            let start = std::sync::Arc::clone(&start);
            std::thread::spawn(move || {
                start.wait();
                (0..per_builder)
                    .map(|_| pool.vacant().unwrap())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut made: Vec<_> = builders
        .into_iter()
        .flat_map(|builder| builder.join().unwrap())
        .collect();
    made.sort_unstable();
    assert_eq!(made, (0..2 * per_builder).collect::<Vec<_>>());
    assert_eq!(pool.made(), 2 * per_builder);
    let segments = pool
        .segments
        .iter()
        .take_while(|segment| !segment.load(Ordering::Acquire).is_null())
        .count();
    assert_eq!(locate(2 * per_builder - 1).0 + 1, segments);
    pool.abandon(5);
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| pool.vacant().unwrap());
        let second = scope.spawn(|| pool.vacant().unwrap());
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_ne!(first, second);
    assert!(first == 5 || second == 5);
}

#[test]
fn fifos_keep_order_while_a_producer_pushes_and_never_fill() {
    let pool = std::sync::Arc::new(FramePool::new());
    let count = 50 * STEADY;
    for _ in 0..count {
        pool.vacant().unwrap();
    }
    assert_eq!(
        // SAFETY: The sole decode consumer owns this queue and takes responsibility for the slot.
        unsafe { pool.pop_decode() },
        None
    );
    let producer = {
        let pool = std::sync::Arc::clone(&pool);
        std::thread::spawn(move || {
            for index in 0..count {
                // SAFETY: The producer owns this slot and its initialized decode job.
                unsafe { pool.push_decode(index) };
            }
        })
    };
    let deadline = std::time::Instant::now() + collector_test_support::TEST_HANG_GUARD;
    let mut popped = Vec::new();
    while popped.len() < count {
        assert!(
            std::time::Instant::now() < deadline,
            "the FIFO lost an index"
        );
        match
        // SAFETY: The sole decode consumer owns this queue and takes responsibility for the slot.
        unsafe { pool.pop_decode() } {
            Some(index) => {
                popped.push(index);
                pool.push_ready(index);
            }
            None => std::thread::yield_now(),
        }
    }
    producer.join().unwrap();
    assert_eq!(popped, (0..count).collect::<Vec<_>>());
    assert_eq!(pool.decode_len(), 0);
    assert_eq!(pool.ready_len(), count);
    let ready: Vec<_> = std::iter::from_fn(|| {
        // SAFETY: The test is the only consumer of this fixture's ready queue.
        unsafe { pool.pop_ready() }
    })
    .collect();
    assert_eq!(ready, (0..count).collect::<Vec<_>>());
    assert!(pool.ready_is_empty());
    // SAFETY: The producer owns this slot and its initialized decode job.
    unsafe { pool.push_decode(3) };
    // SAFETY: The producer owns this slot and its initialized decode job.
    unsafe { pool.push_decode(1) };
    assert_eq!(
        (
            // SAFETY: The sole decode consumer owns this queue and takes responsibility for the slot.
            unsafe { pool.pop_decode() },
            // SAFETY: The sole decode consumer owns this queue and takes responsibility for the slot.
            unsafe { pool.pop_decode() },
            // SAFETY: The sole decode consumer owns this queue and takes responsibility for the slot.
            unsafe { pool.pop_decode() }
        ),
        (Some(3), Some(1), None)
    );
}

#[test]
fn take_frame_waits_for_returned_pipeline_frame_instead_of_dropping() {
    // SAFETY: Isolated unit test owns this `Shared` fixture and its frame slots exclusively.
    let mut shared = unsafe { Shared::new(0, 0, 1) };
    let (wait_started, waiting) = std::sync::mpsc::channel();
    shared.frames.wait_started = Some(wait_started);
    let pool = &shared.frames;
    let mut held: Vec<_> = (0..STEADY)
        .map(|_| unsafe { shared.take_frame(&mut 0) }.unwrap())
        .collect();
    pool.set_slot_bytes(0, MAX_LIVE_BYTES);
    assert!(pool.at_limit());
    let returning = held.pop().unwrap();
    pool.stage(returning, FrameStage::Spool, 1);
    assert!(pool.has_pipeline_work());
    pool.stage(returning, FrameStage::Free, 2);
    assert!(pool.has_pipeline_work(), "the slot still needs to be published");

    let taken = std::thread::scope(|scope| {
        let shared = &shared;
        scope.spawn(move || {
            waiting.recv_timeout(collector_test_support::TEST_HANG_GUARD).expect("the consumer waits for a pipeline frame");
            // SAFETY: Isolated unit test owns this slot.
            unsafe { shared.recycle_frame_prepared(returning) };
        });
        // SAFETY: Isolated unit test owns this fixture.
        unsafe { shared.take_frame(&mut 0) }
    });
    assert_eq!(taken, Some(returning));
    assert_eq!(pool.limit_drops(), 0);
    assert_eq!(pool.stalled_drops(), 0);

    pool.set_slot_bytes(0, 1);
    if let Some(slot) = taken {
        held.push(slot);
    }
    for slot in held {
        // SAFETY: Isolated unit test owns this slot.
        unsafe { shared.recycle_frame_prepared(slot) };
    }
}
