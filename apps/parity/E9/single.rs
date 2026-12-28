use crate::{intel, number, politics};
use engine_native_memory::Memory;
use std::{cell::RefCell, collections::{BTreeMap, BTreeSet}, error::Error, io::Write, sync::atomic::Ordering};

const NEAR: u64 = 0x2000;
const WIDE: u64 = 0x10000;
const FAR: u64 = u64::MAX;
const FAR_PICKS: usize = 40;
const MOST: usize = 8000;
const PROGRAM: usize = 0x500_0000;
const TORN: u64 = 0x40_0000;
const SMALL: u64 = 100_000;
const TOLD: usize = 1 << 30;

fn class<M: Memory>(memory: &M, base: usize, object: u64) -> u64 {
    let mut table = [0; 8];
    if object == 0 || !memory.copy(object as usize, &mut table) { return 0 }
    let table = u64::from_le_bytes(table);
    if (base as u64..(base + PROGRAM) as u64).contains(&table) { table } else { 0 }
}

struct Recorded<'a, M> { inner: &'a M, reads: RefCell<BTreeSet<(usize, usize)>>, pointers: RefCell<BTreeSet<u64>> }
impl<M: Memory> Memory for Recorded<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        self.reads.borrow_mut().insert((address, to.len()));
        if !self.inner.copy(address, to) { return false }
        for word in to.chunks_exact(8) { let value = u64::from_le_bytes(word.try_into().unwrap()); if value > 0x10000 && value >> 47 == 0 { self.pointers.borrow_mut().insert(value); } }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

struct Broken<'a, M> { inner: &'a M, word: usize, kind: usize, turn: u64 }
impl<M: Memory> Memory for Broken<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let Some(last) = address.checked_add(to.len() - 1) else { return false };
        let touches = (address / 8..=last / 8).contains(&self.word);
        if touches && self.kind == 0 { return false }
        if !self.inner.copy(address, to) { return false }
        if touches {
            for (at, byte) in to.iter_mut().enumerate() {
                let place = address + at;
                if place / 8 == self.word { let turn = (self.turn >> (place % 8 * 8)) as u8; *byte = if self.kind == 1 { turn } else { *byte ^ turn } }
            }
        }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

fn group<M: Memory>(which: usize, memory: &M, base: usize, state: usize, at: i32, roots: &[usize]) -> String {
    let mut out = String::new();
    if which < politics::GROUPS { politics::group(which, memory, base, state, at, &mut politics::Kept::default(), &mut out) } else { intel::group(which - politics::GROUPS, memory, base, state, roots, &mut intel::Kept::default(), &mut out) }
    out
}

fn mixed(word: u64) -> u64 { let h = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9); let h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb); h ^ (h >> 31) }

pub fn changes(whole: &str, now: &str, out: &mut String) {
    let (a, b) = (whole.as_bytes(), now.as_bytes());
    let mut from = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while from > 0 && b[from - 1] != b'\n' { from -= 1 }
    let mut behind = 0;
    while behind < a.len() - from && behind < b.len() - from && a[a.len() - 1 - behind] == b[b.len() - 1 - behind] { behind += 1 }
    while behind > 0 && b.len() - behind > from && b[b.len() - behind - 1] != b'\n' { behind -= 1 }
    let changed = &now[from..now.len() - behind];
    let sum = changed.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    out.push_str(&format!("changed {from} {behind} {sum}\n"));
    for line in changed.split_inclusive('\n').take(12) { out.push_str(line) }
}

fn aimed<M: Memory>(memory: &M, which: usize, fields: &BTreeMap<(u64, u64, usize), Vec<usize>>, nth: u64, singles: &mut Vec<(usize, usize, usize, u64)>) {
    let mut words: BTreeMap<(u64, u64), BTreeSet<usize>> = BTreeMap::new();
    for ((class, offset, len), places) in fields {
        for place in places {
            for word in place / 8..=(place + len - 1) / 8 {
                let key = if *offset == FAR { (0, FAR) } else { (*class, offset + (word * 8).saturating_sub(*place) as u64) };
                words.entry(key).or_default().insert(word);
            }
        }
    }
    let value = |word: usize| { let mut bytes = [0; 8]; memory.copy(word * 8, &mut bytes).then(|| u64::from_le_bytes(bytes)) };
    let all: BTreeSet<usize> = words.values().flatten().copied().collect();
    let mut own: BTreeSet<(usize, usize, u64)> = BTreeSet::new();
    for ((class, offset), places) in &words {
        let places: Vec<usize> = places.iter().copied().collect();
        for pick in 0..if *offset == FAR { 60 } else if *class == 0 { 4 } else { 2 } {
            let h = mixed(class.wrapping_mul(17) ^ offset.wrapping_mul(31) ^ pick << 52 ^ nth);
            own.insert((places[(h >> 8) as usize % places.len()], 0, 0));
        }
        let mut lists: Vec<usize> = places.iter().copied().filter(|&word| {
            let Some(now) = value(word) else { return false };
            let (capacity, count) = (now & 0xffff_ffff, now >> 32);
            count <= capacity && capacity < SMALL && word > 0 && all.contains(&(word - 1)) || now < SMALL
        }).collect();
        for pick in 0..if *class == 0 { 3 } else { 2 } {
            if lists.is_empty() { break }
            let h = mixed(class.wrapping_mul(19) ^ offset.wrapping_mul(37) ^ pick << 50 ^ nth);
            let word = lists.swap_remove(h as usize % lists.len());
            let now = value(word).unwrap();
            for claim in [TORN, (now >> 32) + 1, (now >> 32) + 70] { own.insert((word, 1, claim << 32 | claim.max(now & 0xffff_ffff))); }
            if now < SMALL { own.insert((word, 1, TORN)); own.insert((word, 1, now + 1)); }
        }
    }
    singles.extend(own.into_iter().map(|(word, kind, turn)| (which, word, kind, turn)));
}

pub fn run<M: Memory>(memory: &M, base: usize, state: usize, at: i32, roots: &[usize], nth: u64, picks: usize, told: &mut Vec<u8>, to: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let mut singles: Vec<(usize, usize, usize, u64)> = Vec::new();
    let mut wholes = Vec::new();
    for which in 0..politics::GROUPS + intel::GROUPS {
        let recorded = Recorded { inner: memory, reads: RefCell::default(), pointers: RefCell::default() };
        let whole = group(which, &recorded, base, state, at, roots);
        to.write_all(format!("small {nth} group {which}\n{whole}").as_bytes())?;
        let pointers = recorded.pointers.into_inner();
        let mut fields: BTreeMap<(u64, u64, usize), Vec<usize>> = BTreeMap::new();
        for (address, len) in recorded.reads.into_inner() {
            let start = pointers.range(..=address as u64).next_back().copied().unwrap_or(0);
            let offset = address as u64 - start;
            let class = class(memory, base, start);
            let is_near = offset < if class == 0 { NEAR } else { WIDE };
            fields.entry(if is_near { (class, offset, len) } else { (0, FAR, len) }).or_default().push(address);
        }
        wholes.push(whole);
        if picks == 0 { aimed(memory, which, &fields, nth, &mut singles); continue }
        let mut own: BTreeSet<(bool, u64, usize, usize, u64)> = BTreeSet::new();
        for ((class, offset, len), places) in &fields {
            for pick in 0..if *offset == FAR { FAR_PICKS } else { picks } {
                let h = mixed(class.wrapping_mul(17) ^ offset.wrapping_mul(31) ^ (*len as u64) << 40 ^ (pick as u64) << 52 ^ nth);
                let address = places[(h >> 8) as usize % places.len()];
                let words = address / 8..=(address + len - 1) / 8;
                let count = words.clone().count();
                for word in words.skip(if count > 6 { (h >> 20) as usize % (count - 5) } else { 0 }).take(6) {
                    for (kind, turn) in [(0, 0), (1, 0), (2, 1 << ((h >> 33) % 64)), (1, u64::MAX), (2, 1)] { own.insert((turn != u64::MAX, mixed(h ^ word as u64 ^ (kind as u64) << 60 ^ turn), word, kind, turn)); }
                }
            }
        }
        singles.extend(own.into_iter().take(MOST).map(|(_, _, word, kind, turn)| (which, word, kind, turn)));
    }
    number(told, singles.len());
    for (which, word, kind, turn) in singles {
        for value in [which, word, kind, turn as usize] { number(told, value) }
        crate::ASKED.store(0, Ordering::Relaxed);
        let now = group(which, &Broken { inner: memory, word, kind, turn }, base, state, at, roots);
        let asked = crate::ASKED.load(Ordering::Relaxed);
        if asked > TOLD { eprintln!("asked for {asked} bytes: group {which} word {word} kind {kind} turn {turn:#x}") }
        let mut out = format!("single {nth} group {which} word {word} kind {kind}\n");
        changes(&wholes[which], &now, &mut out);
        to.write_all(out.as_bytes())?;
    }
    Ok(())
}
