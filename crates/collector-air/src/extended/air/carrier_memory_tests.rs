use super::*;
use collector_raw::raw::Recorded;

struct Live<'a> {
    image: SliceMemory<'a>,
    calls: Cell<usize>,
    fail: Cell<Option<usize>>,
}

impl<'a> Live<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            image: SliceMemory {
                base: 0x1000,
                bytes,
            },
            calls: Cell::new(0),
            fail: Cell::new(None),
        }
    }
}

impl Memory for Live<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.calls.set(self.calls.get() + 1);
        if self.fail.get() == Some(address) {
            if let Some(first) = destination.first_mut() {
                *first = 0xee;
            }
            return false;
        }
        self.image.copy(address, destination)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SourceSnapshot {
    spans: Vec<Span>,
    bytes: Vec<u8>,
    fault: [bool; 3],
    raw_bytes: [u64; 3],
    overflowed: bool,
    has_bulk: bool,
}

fn source_snapshot(log: &RawLog<3>) -> SourceSnapshot {
    SourceSnapshot {
        spans: log.spans.clone(),
        bytes: log.bytes.to_vec(),
        fault: log.fault,
        raw_bytes: log.raw_bytes,
        overflowed: log.overflowed,
        has_bulk: log.has_bulk,
    }
}

#[test]
fn seeded_original_fault_never_retries_live_and_another_scalar_remains_readable() {
    let mut original = RawLog::<3>::new(4, 16);
    assert_eq!(original.record(0x1000, 4, None, 7), None);
    let before = source_snapshot(&original);
    let mut slots = vec![usize::MAX; 32];
    let mut index = ExactIndex::new(&mut slots);
    let mut carrier = RawLog::<2>::new(8, 32);
    assert_eq!(seed_census(&mut carrier, &original, &mut index), Ok(()));
    let carrier = RefCell::new(carrier);
    let index = RefCell::new(index);
    let live = Live::new(&[0x42; 32]);
    let capture = CaptureMemory::new(&carrier, &live, &index);
    assert!(!capture.copy(0x1000, &mut [0; 4]));
    assert_eq!(live.calls.get(), 0);
    capture.set_mask(2);
    assert!(capture.copy(0x1008, &mut [0; 4]));
    assert_eq!(live.calls.get(), 1);
    assert_eq!(source_snapshot(&original), before);
    let log = carrier.borrow();
    assert_eq!(log.fault, [true; 2]);
    assert_eq!(log.raw_bytes, [0, 4]);
    let recorded = Recorded::build(&log).unwrap();
    assert!(!recorded.copy(0x1000, &mut [0; 4]));
    assert!(recorded.copy(0x1008, &mut [0; 4]));
}

#[test]
fn exact_failure_overrides_a_successful_containing_bulk_on_capture_and_decode() {
    let image = SliceMemory {
        base: 0x1000,
        bytes: &[0x29; 32],
    };
    let mut original = RawLog::<3>::new(8, 32 + 4);
    assert_eq!(original.take_bulk(&image, 0x1000, 32, 7), Some(0));
    assert_eq!(original.record(0x1008, 4, None, 7), None);
    assert!(!original.overflowed);
    assert_eq!(original.spans.len(), 2);
    assert!(!original.spans[1].ok);
    let mut slots = vec![usize::MAX; 32];
    let mut index = ExactIndex::new(&mut slots);
    let mut carrier = RawLog::<2>::new(8, 32 + 4);
    assert_eq!(seed_census(&mut carrier, &original, &mut index), Ok(()));
    let carrier = RefCell::new(carrier);
    let index = RefCell::new(index);
    let live = Live::new(&[0x77; 32]);
    let capture = CaptureMemory::new(&carrier, &live, &index);
    assert!(!capture.copy(0x1008, &mut [0; 4]));
    let mut contained = [0; 4];
    assert!(capture.copy(0x1010, &mut contained));
    assert_eq!(contained, [0x29; 4]);
    assert_eq!(live.calls.get(), 0);
    let log = carrier.borrow();
    let recorded = Recorded::build(&log).unwrap();
    assert!(!recorded.copy(0x1008, &mut [0; 4]));
    assert!(recorded.copy(0x1010, &mut contained));
    assert_eq!(contained, [0x29; 4]);
}

#[test]
fn equal_successful_census_duplicates_coalesce_and_changed_or_failed_ones_refuse() {
    let mut original = RawLog::<3>::new(8, 32);
    for _ in 0..2 {
        assert!(original.record(0x1000, 4, Some(&[0x29; 4]), 7).is_some());
    }
    let mut slots = vec![usize::MAX; 32];
    let mut index = ExactIndex::new(&mut slots);
    let mut carrier = RawLog::<2>::new(8, 32);
    assert_eq!(seed_census(&mut carrier, &original, &mut index), Ok(()));
    assert_eq!(carrier.spans.len(), 1);
    assert_eq!(carrier.bytes.len(), 4);
    assert_eq!(carrier.raw_bytes, [0; 2]);
    assert!(original.record(0x1000, 4, Some(&[0x30; 4]), 7).is_some());
    let before = source_snapshot(&original);
    assert_eq!(
        seed_census(&mut carrier, &original, &mut index),
        Err("carrier census repeated observation changed")
    );
    assert_eq!(source_snapshot(&original), before);
    original.clear();
    assert_eq!(original.record(0x1000, 4, None, 7), None);
    assert_eq!(original.record(0x1000, 4, None, 7), None);
    assert_eq!(
        seed_census(&mut carrier, &original, &mut index),
        Err("carrier census repeated failed observation")
    );
}
