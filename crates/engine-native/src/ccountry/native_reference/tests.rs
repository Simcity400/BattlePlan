use super::*;
use crate::cgame_state;
use engine_native_memory::memory::SliceMemory;
use std::{cell::RefCell, collections::BTreeMap};

const GS: usize = 0x1000;
const COUNTRIES: usize = 0x2000;
const LINKS: usize = 0x3000;
const OBJECT: usize = 0x5000;
const RESERVED: Country = Country {
    pointer: 0x4000,
    canonical_slot: 0,
    id: 0,
};

struct Source {
    bytes: Vec<u8>,
    copies: RefCell<BTreeMap<usize, usize>>,
    reserved_calls: Cell<usize>,
    reserved: Option<CountryResult>,
    fail_once: Option<usize>,
}

impl Source {
    fn new() -> Self {
        Self {
            bytes: vec![0; 0x8000],
            copies: RefCell::new(BTreeMap::new()),
            reserved_calls: Cell::new(0),
            reserved: Some(Ok(RESERVED)),
            fail_once: None,
        }
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }
    fn u32(&mut self, at: usize, word: u32) {
        self.put(at, &word.to_le_bytes());
    }
    fn u64(&mut self, at: usize, word: u64) {
        self.put(at, &word.to_le_bytes());
    }
    fn array(&mut self, at: usize, data: usize, count: u32) {
        self.u64(at, data as u64);
        self.u32(at + 8, count);
        self.u32(at + 12, count);
    }
    fn positive() -> Self {
        let mut source = Self::new();
        source.array(GS + cgame_state::COUNTRIES, COUNTRIES, 2);
        source.array(GS + cgame_state::COUNTRY_LINKS, LINKS, 9);
        source.u64(COUNTRIES + 8, OBJECT as u64);
        source.u64(OBJECT, super::super::VTABLE_RVA.0 as u64);
        source.u32(OBJECT + super::super::ID, 7);
        for raw in [1, 7, 8] {
            source.u32(LINKS + raw * 4, 1);
        }
        source
    }
    fn attempts(&self, at: usize) -> usize {
        self.copies.borrow().get(&at).copied().unwrap_or(0)
    }
}

impl Memory for Source {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        let count = {
            let mut copies = self.copies.borrow_mut();
            let count = copies.entry(address).or_default();
            *count += 1;
            *count
        };
        if self.fail_once == Some(address) && count == 1 {
            return false;
        }
        SliceMemory {
            base: 0,
            bytes: &self.bytes,
        }
        .copy(address, destination)
    }
    fn authenticated_reserved_country(&self, base: usize, state: usize) -> Option<CountryResult> {
        self.reserved_calls.set(self.reserved_calls.get() + 1);
        ((base, state) == (0, GS))
            .then_some(self.reserved)
            .flatten()
    }
}

fn memo(raw: usize, links: usize) -> NativeReferenceMemo {
    let mut memo = NativeReferenceMemo::try_with_capacity(raw, links).unwrap();
    memo.reset(0, GS);
    memo
}


#[test]
fn positive_header_failure_is_terminal_but_does_not_poison_zero() {
    let mut source = Source::positive();
    source.fail_once = Some(GS + cgame_state::COUNTRY_LINKS);
    let memo = memo(4, 9);
    let context = memo.view(&source, 0, GS);
    assert_eq!(
        context.resolve(7),
        Err("country links unreadable or invalid")
    );
    assert_eq!(
        context.resolve(8),
        Err("country links unreadable or invalid")
    );
    assert_eq!(source.attempts(GS + cgame_state::COUNTRY_LINKS), 1);
    assert_eq!(context.resolve(0), Ok(RESERVED));
    assert_eq!(source.attempts(RESERVED.pointer), 0);
}

#[test]
fn readable_alias_zero_and_link_failures_remain_distinct() {
    let mut source = Source::positive();
    source.u32(LINKS + 7 * 4, 0);
    source.fail_once = Some(LINKS + 8 * 4);
    let memo = memo(4, 9);
    let context = memo.view(&source, 0, GS);
    assert_eq!(context.resolve(7), Ok(RESERVED));
    assert_eq!(context.canonical_slot(7), Ok(0));
    let failed = context.resolve(8);
    assert_eq!(
        failed,
        Err("country link unreadable or outside country table")
    );
    assert_eq!(context.resolve(8), failed);
    assert_eq!(
        context.canonical_slot(8),
        failed.map(|country| country.canonical_slot)
    );
    assert_eq!(source.attempts(LINKS + 7 * 4), 1);
    assert_eq!(source.attempts(LINKS + 8 * 4), 1);
    assert_eq!(context.resolve(0), Ok(RESERVED));
    assert!(context.resolve(9).is_err());
    assert_eq!(source.attempts(LINKS + 9 * 4), 0);
}

#[test]
fn at_canonical_checks_reuse_first_link_and_native_id() {
    let source = Source::positive();
    let memo = memo(4, 9);
    let context = memo.view(&source, 0, GS);
    let expected = Country {
        pointer: OBJECT,
        canonical_slot: 1,
        id: 7,
    };
    assert_eq!(context.resolve(7), Ok(expected));
    assert_eq!(context.resolve(8), Ok(expected));
    assert_eq!(context.resolve(1), Ok(expected));
    assert_eq!(source.attempts(LINKS + 7 * 4), 1);
    assert_eq!(source.attempts(LINKS + 4), 1);
    assert_eq!(source.attempts(LINKS + 8 * 4), 1);
    assert_eq!(source.attempts(OBJECT), 1);
    assert_eq!(memo.canonical_used(), 1);
}

#[test]
fn shared_reserved_fault_or_missing_source_never_falls_back() {
    for supplied in [None, Some(Err("initial reserved fault"))] {
        let mut source = Source::positive();
        source.reserved = supplied;
        source.u32(LINKS + 7 * 4, 0);
        let memo = memo(4, 9);
        let context = memo.view(&source, 0, GS);
        let expected =
            supplied.unwrap_or(Err("native country reference lacks shared reserved source"));
        assert_eq!(context.resolve(0), expected);
        assert_eq!(context.resolve(7), expected);
        assert_eq!(source.reserved_calls.get(), 1);
        assert_eq!(source.attempts(COUNTRIES), 0);
        assert_eq!(source.attempts(RESERVED.pointer), 0);
    }
}

#[test]
fn changing_workers_reuses_owned_context_and_failure_results_until_reset() {
    let mut source = Source::positive();
    source.fail_once = Some(LINKS + 7 * 4);
    let mut memo = memo(4, 9);
    let failure = memo.view(&source, 0, GS).resolve(7);
    assert!(failure.is_err());
    assert_eq!(memo.view(&source, 0, GS).resolve(7), failure);
    assert_eq!(source.attempts(GS + cgame_state::COUNTRIES), 1);
    assert_eq!(source.attempts(LINKS + 7 * 4), 1);
    memo.reset(0, GS);
    assert!(memo.view(&source, 0, GS).resolve(7).is_ok());
    assert_eq!(source.attempts(GS + cgame_state::COUNTRIES), 2);
    assert_eq!(source.attempts(LINKS + 7 * 4), 2);
}

struct FullObservationSource {
    source: Source,
    observation: super::super::ReservedCountryObservation,
    observation_calls: Cell<usize>,
}

impl FullObservationSource {
    fn failed_identity_once() -> Self {
        let mut source = Source::positive();
        source.reserved = None;
        source.u64(COUNTRIES, RESERVED.pointer as u64);
        source.u64(COUNTRIES + 8, RESERVED.pointer as u64);
        source.u64(RESERVED.pointer, super::super::VTABLE_RVA.0 as u64);
        source.u32(RESERVED.pointer + super::super::ID, 0);
        source.fail_once = Some(RESERVED.pointer);
        let observation = super::super::read_reserved_observation(&source, 0, GS);
        assert_eq!(
            observation.result(),
            Err("reserved country object identity mismatch")
        );
        Self {
            source,
            observation,
            observation_calls: Cell::new(0),
        }
    }
}

impl Memory for FullObservationSource {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.source.copy(address, destination)
    }

    fn authenticated_reserved_country(&self, _: usize, _: usize) -> Option<CountryResult> {
        panic!("a full reserved observation was downgraded to a bare Result");
    }

    fn authenticated_reserved_country_observation(
        &self,
        base: usize,
        state: usize,
    ) -> Option<super::super::ReservedCountryObservation> {
        self.observation_calls.set(self.observation_calls.get() + 1);
        ((base, state) == (0, GS)).then_some(self.observation)
    }
}

#[test]
fn observation_request_and_pass_mismatches_preserve_the_live_pass() {
    let source = FullObservationSource::failed_identity_once();
    let memo = memo(4, 9);
    let context = memo.view(&source, 0, GS);
    let memory = ObservedLinks::new(&context, None);
    let original = super::super::read_reserved_observation(&memory, 0, GS);
    let copies = source.source.copies.borrow().clone();
    for (base, state) in [(1, GS), (0, GS + 1)] {
        let wrong_request = super::super::read_reserved_observation(&memory, base, state);
        assert_eq!(
            wrong_request.result(),
            Err("native country reserved source belongs to a different context")
        );
        assert_eq!(wrong_request.physical_alias(RESERVED.pointer), None);
        let wrong_context = memo.view(&source, base, state);
        let wrong_memory = ObservedLinks::new(&wrong_context, None);
        let wrong_pass = super::super::read_reserved_observation(&wrong_memory, base, state);
        assert_eq!(
            wrong_pass.result(),
            Err("native country references belong to a different pass context")
        );
        assert_eq!(wrong_pass.physical_alias(RESERVED.pointer), None);
    }
    assert_eq!(memo.reserved.get(), Some(original));
    assert_eq!(
        super::super::read_reserved_observation(&memory, 0, GS),
        original
    );
    assert_eq!(source.observation_calls.get(), 1);
    assert_eq!(*source.source.copies.borrow(), copies);
}

#[test]
fn reset_and_reserve_clear_full_observation_before_the_next_pass() {
    let mut source = FullObservationSource::failed_identity_once();
    let mut memo = memo(4, 9);
    let failed = {
        let context = memo.view(&source, 0, GS);
        super::super::read_reserved_observation(&ObservedLinks::new(&context, None), 0, GS)
    };
    source.observation = super::super::read_reserved_observation(&source.source, 0, GS);
    assert_eq!(source.observation.result(), Ok(RESERVED));
    {
        let context = memo.view(&source, 0, GS);
        assert_eq!(
            super::super::read_reserved_observation(&ObservedLinks::new(&context, None), 0, GS),
            failed
        );
    }
    assert_eq!(source.observation_calls.get(), 1);
    let copies = source.source.copies.borrow().clone();
    memo.reset(0, GS);
    assert!(memo.reserved.get().is_none());
    {
        let context = memo.view(&source, 0, GS);
        let current =
            super::super::read_reserved_observation(&ObservedLinks::new(&context, None), 0, GS);
        assert_eq!(current, source.observation);
        assert_eq!(current.physical_alias(RESERVED.pointer), Some(Ok(())));
    }
    assert_eq!(source.observation_calls.get(), 2);
    memo.reserve(4, 9).unwrap();
    assert!(memo.reserved.get().is_none());
    {
        let context = memo.view(&source, 0, GS);
        let cleared =
            super::super::read_reserved_observation(&ObservedLinks::new(&context, None), 0, GS);
        assert_eq!(
            cleared.result(),
            Err("native country references belong to a different pass context")
        );
        assert_eq!(cleared.physical_alias(RESERVED.pointer), None);
    }
    assert!(memo.reserved.get().is_none());
    assert_eq!(source.observation_calls.get(), 2);
    memo.reset(0, GS);
    {
        let context = memo.view(&source, 0, GS);
        assert_eq!(
            super::super::read_reserved_observation(&ObservedLinks::new(&context, None), 0, GS),
            source.observation
        );
    }
    assert_eq!(source.observation_calls.get(), 3);
    assert_eq!(*source.source.copies.borrow(), copies);
}
