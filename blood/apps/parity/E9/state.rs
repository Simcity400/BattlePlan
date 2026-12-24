#![allow(warnings, clippy::all, clippy::pedantic, clippy::nursery, clippy::restriction)]
mod fixed;
mod grafts;
mod intel;
mod pages;
mod politics;
mod single;
mod trace;

use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, walk::Outcome};
use engine_trace::format::Kind;
use std::{alloc::{GlobalAlloc, Layout, System}, error::Error, io::Write as _, sync::atomic::{AtomicUsize, Ordering}};
use trace::{MORE, Reader, Replayed};

const MOST_MEMORY: usize = 3 << 30;
pub static ASKED: AtomicUsize = AtomicUsize::new(0);
struct Limited;
impl Limited { fn refuses(size: usize) -> bool { ASKED.fetch_max(size, Ordering::Relaxed); size > MOST_MEMORY } }
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 { if Self::refuses(layout.size()) { std::ptr::null_mut() } else { unsafe { System.alloc(layout) } } }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 { if Self::refuses(layout.size()) { std::ptr::null_mut() } else { unsafe { System.alloc_zeroed(layout) } } }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) { unsafe { System.dealloc(at, layout) } }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 { if Self::refuses(size) { std::ptr::null_mut() } else { unsafe { System.realloc(at, layout, size) } } }
}
#[global_allocator]
static LIMITED: Limited = Limited;

pub trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { out.push_str(&format!(" {self}")) } })* } }
whole!(u8, i8, u32, i32, u64, i64, usize);
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl Put for f32 { fn put(&self, out: &mut String) { self.to_bits().put(out) } }
impl Put for &'static str { fn put(&self, out: &mut String) { out.push_str(" !"); out.push_str(self) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => { out.push_str(" +"); value.put(out) } None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => why.put(out) } } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
pub struct Text<'a>(pub &'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { out.push_str(" x"); self.0.iter().for_each(|byte| out.push_str(&format!("{byte:02x}"))) } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
impl Put for Country { fn put(&self, out: &mut String) { self.pointer.put(out); self.canonical_slot.put(out); self.id.put(out) } }
impl Put for Outcome {
    fn put(&self, out: &mut String) {
        match self {
            Outcome::Rows { len } => len.put(out),
            Outcome::Truncated { len, unread_rows } => { len.put(out); out.push_str(" without"); unread_rows.put(out) }
            Outcome::Unavailable { reason } => reason.put(out),
        }
    }
}
#[macro_export]
macro_rules! rows { ($($of:ty: $($field:ident)*;)*) => { $(impl $crate::Put for $of { fn put(&self, out: &mut String) { $(self.$field.put(out);)* } })* } }
#[macro_export]
macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($value.put($out);)* $out.push('\n'); }} }

pub fn len(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }
pub fn all<T: Put>(out: &mut String, tag: &str, outcome: Outcome, rows: &[T]) {
    line!(out, tag, outcome);
    for row in &rows[..len(outcome)] { line!(out, tag, row) }
}
impl<T: Put> Put for &T { fn put(&self, out: &mut String) { (**self).put(out) } }

pub struct Damaged<'a, M> { inner: &'a M, seed: u64, rate: u64, within: std::ops::Range<usize> }

fn mixed(word: u64, seed: u64) -> u64 {
    let mut h = word ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

impl<M: Memory> Memory for Damaged<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let (from, end) = (address as u64, (address as u64).wrapping_add(to.len() as u64));
        if end < from { return false }
        if self.seed == 0 || !self.within.contains(&address) { return self.inner.copy(address, to) }
        let mut changes = Vec::new();
        for word in from / 8..=(end - 1) / 8 {
            let h = mixed(word, self.seed);
            if h % self.rate != 0 { continue }
            let (keep, set) = match (h >> 32) % 8 {
                0 | 1 => return false,
                2 => (0, 0),
                3 => (u64::MAX, 1 << ((h >> 40) % 64)),
                4 => (0, (h >> 40) & 0xff),
                5 => (0xffff_ffff, 0),
                6 => (u64::MAX, 1 << ((h >> 40) % 4 * 8)),
                _ => (!0xffff_ffff, 0xffff_ffff),
            };
            changes.push((word, keep, set));
        }
        if !self.inner.copy(address, to) { return false }
        for (word, keep, set) in changes {
            for (at, byte) in to.iter_mut().enumerate() {
                let place = from + at as u64;
                if place / 8 == word { let shift = place % 8 * 8; *byte = *byte & (keep >> shift) as u8 ^ (set >> shift) as u8; }
            }
        }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

#[derive(Default)]
struct Kept { politics: politics::Kept, intel: intel::Kept }

fn hour<M: Memory>(memory: &M, base: usize, state: usize, at: i32, roots: &[usize], kept: &mut Kept, out: &mut String) {
    politics::hour(memory, base, state, at, &mut kept.politics, out);
    intel::hour(memory, base, state, roots, &mut kept.intel, out);
}

fn roots(memory: &impl Memory, base: usize, state: usize) -> Vec<usize> {
    use engine_native::{ccountry, ccountry_intel};
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return Vec::new() };
    let table = engine_sites::at(base, ccountry_intel::VTABLE_RVA).map(|at| at as u64);
    let word = |at: usize| engine_native_memory::read::<u64>(memory, at);
    (1..countries.count()).filter_map(|slot| countries.at(slot).ok().flatten()).filter_map(|country| word(country.pointer + ccountry::INTEL_TABLE)).filter(|&root| root != 0 && word(root as usize) == table).map(|root| root as usize).collect()
}
pub fn number(out: &mut Vec<u8>, value: usize) { out.extend_from_slice(&(value as u64).to_le_bytes()) }

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut told = Vec::new();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["trace", exe, trace, captures, seeds, rate, file, out] => {
            let (seeds, rate): (u64, u64) = (seeds.parse()?, rate.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut text = String::new();
            fixed::tables(&mut text);
            to.write_all(text.as_bytes())?;
            let mut kept = Kept::default();
            replay(exe, trace, captures.parse()?, |memory, base, state, at, is_last| {
                let roots = roots(memory, base, state);
                number(&mut told, roots.len());
                roots.iter().for_each(|root| number(&mut told, *root));
                for seed in 0..=if is_last { seeds } else { 0 } {
                    let holes = std::mem::take(&mut memory.told.borrow_mut().holes);
                    let mut text = format!("hour {at} seed {seed}\n");
                    hour(&Damaged { inner: memory, seed, rate, within: 0..usize::MAX }, base, state, at, &roots, &mut kept, &mut text);
                    to.write_all(text.as_bytes())?;
                    if seed != 0 { memory.told.borrow_mut().holes = holes }
                }
                Ok(())
            })?;
            Ok(std::fs::write(file, &told)?)
        }
        ["made", exe, trace, captures, count, seeds, rate, file, out] => {
            let (count, seeds, rate): (u64, u64, u64) = (count.parse()?, seeds.parse()?, rate.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut kept = Kept::default();
            replay(exe, trace, captures.parse()?, |memory, base, state, at, is_last| {
                for nth in 1..=if is_last { count } else { 0 } {
                    let graft = grafts::graft(memory, base, state, at, nth);
                    grafts::write(&graft, &mut told);
                    for seed in 0..=seeds {
                        let mut text = format!("graft {nth} seed {seed}\n");
                        hour(&Damaged { inner: &graft.memory, seed: if seed == 0 { 0 } else { nth * 1000 + seed }, rate, within: grafts::AREA }, base, state, at, &graft.roots, &mut kept, &mut text);
                        to.write_all(text.as_bytes())?;
                    }
                }
                memory.told.borrow_mut().holes.clear();
                Ok(())
            })?;
            Ok(std::fs::write(file, &told)?)
        }
        ["single", exe, trace, captures, count, first, picks, file, out] => {
            let (count, first, picks): (u64, u64, usize) = (count.parse()?, first.parse()?, picks.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            replay(exe, trace, captures.parse()?, |memory, base, state, at, is_last| {
                for nth in first..first + if is_last { count } else { 0 } {
                    let small = grafts::small(memory, base, state);
                    let mut graft = grafts::graft(&small, base, state, at, 100 + nth);
                    for (address, value) in &small.changed { graft.memory.changed.entry(*address).or_insert(*value); }
                    grafts::write(&graft, &mut told);
                    single::run(&graft.memory, base, state, at, &graft.roots, nth, picks, &mut told, &mut to)?;
                }
                memory.told.borrow_mut().holes.clear();
                Ok(())
            })?;
            Ok(std::fs::write(file, &told)?)
        }
        _ => Err("usage: state trace GAME_EXE TRACE CAPTURES SEEDS RATE FILE OUT | made GAME_EXE TRACE CAPTURES GRAFTS SEEDS RATE FILE OUT | single GAME_EXE TRACE CAPTURES GRAFTS FIRST PICKS FILE OUT".into()),
    }
}

fn replay(exe: &str, trace: &str, captures: u32, mut each: impl FnMut(&Replayed, usize, usize, i32, bool) -> Result<(), Box<dyn Error>>) -> Result<(), Box<dyn Error>> {
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let mut memory = Replayed::default();
    let (mut done, mut holes) = (0, std::collections::BTreeSet::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        done += 1;
        each(&memory, base, step.long(0) as usize, step.hour, done == captures)?;
        for hole in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert(hole); }
        if done == captures { break }
    }
    if done != captures { return Err(format!("the trace has {done} captures").into()) }
    for (address, len) in &holes { eprintln!("{address} {len}") }
    Ok(())
}
