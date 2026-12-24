use engine_native_memory::Memory;
use std::{cell::{Cell, RefCell}, collections::{BTreeMap, HashMap}};

pub const GROUPS: u8 = 6;
const SHARED: u32 = 4;
const PER_GROUP: u64 = 3;
const KEPT: usize = 64;
thread_local! { static GROUP: Cell<u8> = const { Cell::new(0) }; }

pub fn group(number: u8) { GROUP.set(number); }

#[derive(Default)]
struct Reads { address: u64, len: u64, before: u64, sites: BTreeMap<(u8, u64, u64), (u64, Vec<u64>)>, readers: HashMap<u64, u8> }

pub struct Watched<'a, M: Memory> { inner: &'a M, reads: RefCell<Reads> }

impl<'a, M: Memory> Watched<'a, M> {
    pub fn new(inner: &'a M) -> Self { Self { inner, reads: RefCell::default() } }

    pub fn aims(&self, seed: u64) -> Vec<u64> {
        let reads = self.reads.borrow();
        let mut words = Vec::new();
        for group in 0..GROUPS {
            let sites: Vec<_> = reads.sites.range((group, 0, 0)..(group + 1, 0, 0)).map(|(_, (_, words))| words).collect();
            for turn in 0..PER_GROUP {
                if sites.is_empty() { break }
                let draw = super::mixed(u64::from(group) << 8 | turn, seed);
                let site = sites[(draw % sites.len() as u64) as usize];
                let word = site[(draw >> 32) as usize % site.len()];
                if reads.readers[&word].count_ones() < SHARED { words.push(word) }
            }
        }
        words.sort_unstable();
        words.dedup();
        words
    }
}

impl<M: Memory> Memory for Watched<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if !self.inner.copy(address, to) { return false }
        if to.is_empty() { return true }
        let (address, len, group) = (address as u64, to.len() as u64, GROUP.get());
        let mut reads = self.reads.borrow_mut();
        let step = address.wrapping_sub(reads.address) as i64;
        let near = if step.unsigned_abs() < 0x2000 { step } else { i64::MAX };
        let way = [len, near as u64, reads.len, reads.before].iter().fold(0, |hash, &part| super::mixed(part, hash));
        (reads.before, reads.len, reads.address) = (reads.len, len, address);
        for (place, word) in (address / 8..=(address + len - 1) / 8).enumerate() {
            *reads.readers.entry(word).or_default() |= 1 << group;
            let (count, words) = reads.sites.entry((group, way, (place as u64).min(255))).or_default();
            *count += 1;
            if words.len() < KEPT { words.push(word) } else if let Some(old) = words.get_mut((super::mixed(word, *count) % *count) as usize) { *old = word }
        }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}
