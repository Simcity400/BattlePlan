mod bases;
mod battles;
mod fleets;
mod grafts;
mod made;
#[allow(dead_code)]
mod naval_details_fixtures;
mod pages;
mod trace;

use engine_native::{ccountry, cfleet, creference_registry, cstrategic_navy_manager};
use engine_native_air::{cair_base, cair_wing};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, walk::Outcome};
use engine_trace::format::Kind;
use std::{error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

pub trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { out.push_str(&format!(" {self}")) } })* } }
whole!(u8, u16, i16, u32, i32, u64, i64, usize);
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl Put for () { fn put(&self, out: &mut String) { out.push_str(" 0") } }
impl Put for &'static str { fn put(&self, out: &mut String) { out.push_str(" !"); out.push_str(self) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => why.put(out) } } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
pub struct Text<'a>(pub &'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { out.push_str(" x"); self.0.iter().for_each(|byte| out.push_str(&format!("{byte:02x}"))) } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
impl Put for Country { fn put(&self, out: &mut String) { self.pointer.put(out); self.canonical_slot.put(out); self.id.put(out) } }
impl Put for engine_native_memory::modifier_cache::Value { fn put(&self, out: &mut String) { self.raw.put(out); self.present.put(out) } }
impl Put for engine_native::modifier_accumulator::RequestedOperand { fn put(&self, out: &mut String) { self.raw.put(out); self.present.put(out); self.effective.put(out) } }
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
macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($crate::Put::put(&$value, $out);)* $out.push('\n'); }} }

pub fn len(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }
pub fn all<T: Put>(out: &mut String, tag: &str, outcome: Outcome, rows: &[T]) {
    line!(out, tag, outcome);
    for row in &rows[..len(outcome)] { line!(out, tag, row) }
}
pub fn listed<T: Put>(out: &mut String, tag: &str, done: Result<(), &'static str>, rows: &[T]) {
    line!(out, tag, done.map(|()| rows.len()));
    if done.is_ok() { for row in rows { line!(out, tag, row) } }
}
impl<T: Put> Put for &T { fn put(&self, out: &mut String) { (**self).put(out) } }

pub fn word<M: Memory>(memory: &M, at: usize) -> Option<usize> { engine_native_memory::read::<u64>(memory, at).map(|word| word as usize).filter(|&word| word != 0) }
pub fn pointers<M: Memory>(memory: &M, at: usize) -> Vec<usize> {
    let Some(list) = Array::read(memory, at, 8) else { return Vec::new() };
    (0..list.count.min(5000)).filter_map(|i| list.element(i, 8)).filter_map(|at| word(memory, at)).collect()
}
pub fn found<M: Memory>(memory: &M, base: usize, handle: u64) -> Result<Option<usize>, &'static str> { creference_registry::resolve(memory, base, handle) }

struct Damaged<'a, M> { inner: &'a M, seed: u64, rate: u64, within: std::ops::Range<usize>, torn: usize }

pub fn mixed(word: u64, seed: u64) -> u64 {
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
        if self.torn != 0 {
            if !self.inner.copy(address, to) { return false }
            let mut count = [0; 4];
            if from < self.torn as u64 + 16 && end > self.torn as u64 + 8 && self.inner.copy(self.torn + 12, &mut count) {
                let word = (u64::from(u32::from_le_bytes(count) | 0x0010_0000) << 32 | 0x7fff_ffff).to_le_bytes();
                for (at, byte) in to.iter_mut().enumerate() { if let Some(nth) = (address + at).checked_sub(self.torn + 8).filter(|nth| *nth < 8) { *byte = word[nth] } }
            }
            return true;
        }
        if self.seed == 0 || !self.within.contains(&address) { return self.inner.copy(address, to) }
        let mut changes = Vec::new();
        for word in from / 8..=(end - 1) / 8 {
            let h = mixed(word, self.seed);
            if h % self.rate != 0 { continue }
            let (keep, set) = match (h >> 32) % 9 {
                0 | 1 => return false,
                2 => (0, 0),
                3 => (u64::MAX, 1 << ((h >> 40) % 64)),
                4 => (0, (h >> 40) & 0xff),
                5 => (0xffff_ffff, 0),
                6 => (u64::MAX, 1 << ((h >> 40) % 4 * 8)),
                7 => (!0xffff_ffff, 0xffff_ffff),
                _ => (0x000f_ffff_0000_0000, 0x0010_0000_7fff_ffff),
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
pub struct Found {
    pub countries: Vec<Country>,
    pub tasks: Vec<cfleet::TaskForceVisit>,
    pub navies: Vec<usize>,
    pub bases: Vec<u64>,
    pub wings: Vec<cair_wing::Source>,
    pub flying: Vec<cair_wing::Source>,
}
const MISSION_PARTS: [(usize, usize); 9] = [(0x90, 8), (0xa4, 4), (0xc0, 8), (0xc8, 16), (0xe0, 8), (0xf4, 4), (0x100, 4), (0x150, 8), (0x160, 8)];
impl Found {
    fn of<M: Memory>(memory: &M, base: usize, state: usize) -> Self {
        let mut found = Self::default();
        let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return found };
        found.countries = (1..countries.count()).filter_map(|slot| countries.at(slot).ok().flatten()).collect();
        let _ = cfleet::visit_task_forces(memory, base, &countries, |visit| { if let cfleet::Visit::TaskForce(task, _) = visit { found.tasks.push(task) } Ok(()) });
        found.navies = found.countries.iter().filter_map(|country| cstrategic_navy_manager::navy(memory, base, state, *country).ok()).collect();
        let mut rows = Vec::new();
        let outcome = cair_base::walk(memory, base, state, &mut rows);
        found.bases = rows[..len(outcome)].iter().map(|row| row.id).collect();
        let (mut rows, mut wings) = (Vec::new(), Vec::new());
        let walk = cair_wing::walk_shared(memory, base, state, engine_native_memory::walk::Buffer::Growing(&mut rows), engine_native_memory::walk::Buffer::Growing(&mut wings), |_, _, _, _| {});
        wings.truncate(len(walk.sources));
        found.flying = wings.iter().filter(|wing| MISSION_PARTS.iter().filter(|(at, len)| memory.copy(wing.pointer + at, &mut [0; 16][..*len])).count() == MISSION_PARTS.len()).copied().collect();
        found.wings = wings;
        found
    }
    fn centres(&self, state: usize) -> Vec<usize> {
        let mut centres = vec![state + 0x280];
        for country in &self.countries { centres.extend([country.pointer + 0x40, country.pointer + 0x5c0, country.pointer + 0x1000]) }
        centres.extend(self.navies.iter().flat_map(|navy| [navy + 0x40, navy + 0x1a0]));
        centres.extend(self.tasks.iter().flat_map(|task| [task.task + 0x40, task.task + 0x480, task.fleet + 0x40]));
        centres.extend(self.wings.iter().map(|wing| wing.pointer + 0x80));
        centres
    }
}

fn hour<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, found: &Found, whole: bool, kept: &mut bases::Kept, out: &mut String) {
    fleets::naval(memory, base, state, hour, found, out);
    fleets::battles(memory, base, state, found, out);
    bases::map(memory, base, state, found, out);
    bases::raids(memory, base, state, hour, found, kept, out);
    bases::fuel(memory, base, state, found, whole, out);
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["trace", exe, trace, captures, seeds, rate, out] => {
            let (seeds, rate): (u64, u64) = (seeds.parse()?, rate.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut kept = bases::Kept::default();
            replay(exe, trace, captures.parse()?, |memory, base, state, at, is_last| {
                let found = Found::of(memory, base, state);
                let mut text = format!("hour {at}\n");
                fleets::places(base, &mut text);
                hour(&Damaged { inner: memory, seed: 0, rate, within: 0..usize::MAX, torn: 0 }, base, state, at, &found, is_last, &mut kept, &mut text);
                to.write_all(text.as_bytes())?;
                let holes = std::mem::take(&mut memory.told.borrow_mut().holes);
                let centres = found.centres(state);
                for seed in 1..=if is_last { seeds } else { 0 } {
                    let mut text = format!("seed {seed}\n");
                    let centre = centres[(mixed(seed, 77) % centres.len() as u64) as usize] & !7;
                    let (rate, within) = if seed % 2 == 0 { (12, centre - 64..centre + 0x600) } else { (rate, 0..usize::MAX) };
                    hour(&Damaged { inner: memory, seed, rate, within, torn: 0 }, base, state, at, &found, true, &mut kept, &mut text);
                    to.write_all(text.as_bytes())?;
                }
                memory.told.borrow_mut().holes = holes;
                Ok(())
            })
        }
        ["made", exe, trace, captures, count, seeds, rate, file, out] => {
            let (seeds, rate): (u64, u64) = (seeds.parse()?, rate.parse()?);
            let (first, last) = count.split_once('-').ok_or("GRAFTS is FIRST-LAST")?;
            let (first, last): (u64, u64) = (first.parse()?, last.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            replay(exe, trace, captures.parse()?, |memory, base, state, at_hour, is_last| {
                let mut made = Vec::new();
                let before = Found::of(memory, base, state);
                for nth in first..=if is_last { last } else { 0 } {
                    let graft = grafts::graft(memory, base, state, at_hour, nth);
                    grafts::write(&graft, &mut made);
                    let mut kept = bases::Kept::default();
                    let mut found = Found::of(&graft, base, state);
                    if found.bases.is_empty() { found.bases = before.bases.iter().copied().step_by(grafts::BASES).collect() }
                    for seed in 0..=seeds {
                        let mut text = format!("graft {nth} seed {seed}\n");
                        hour(&Damaged { inner: &graft, seed: if seed == 0 { 0 } else { nth * 1000 + seed }, rate: if seed % 2 == 1 { rate * 5 } else { rate }, within: if seed % 2 == 1 { 0..usize::MAX } else { grafts::AREA }, torn: 0 }, base, state, at_hour, &found, true, &mut kept, &mut text);
                        to.write_all(text.as_bytes())?;
                    }
                    for (n, at) in graft.headers.values().flatten().enumerate().filter(|_| nth == first) {
                        let mut text = format!("graft {nth} seed {}\n", 1000 + n);
                        hour(&Damaged { inner: &graft, seed: 0, rate, within: 0..usize::MAX, torn: *at }, base, state, at_hour, &found, true, &mut kept, &mut text);
                        to.write_all(text.as_bytes())?;
                    }
                }
                if is_last { std::fs::write(file, &made)? }
                memory.told.borrow_mut().holes.clear();
                Ok(())
            })
        }
        ["battles", games, seeds, rate, out] => battles(games.parse()?, seeds.parse()?, rate.parse()?, out),
        _ => Err("usage: readers trace GAME_EXE TRACE CAPTURES SEEDS RATE OUT | made GAME_EXE TRACE CAPTURES GRAFTS SEEDS RATE FILE OUT | battles GAMES SEEDS RATE OUT".into()),
    }
}

fn battles(games: u64, seeds: u64, rate: u64, out: &str) -> Result<(), Box<dyn Error>> {
    use naval_details_fixtures::{IMAGE, STATE};
    let all = |memory: &made::Made| { let mut text = String::new(); fleets::battles(memory, IMAGE, STATE, &Found::default(), &mut text); text };
    let (mut text, mut file) = (String::new(), games.to_le_bytes().to_vec());
    for game in 0..games {
        let mut base = battles::game(game + 1);
        base.learns = true;
        let first = all(&base);
        if !first.contains("tree battles 3 90\n") { return Err(first.lines().filter(|line| line.contains('!') || line.starts_with("tree")).take(9).collect::<Vec<_>>().join("\n").into()) }
        let base = made::settled(base);
        for base in [base.clone(), made::moved(base)] {
            made::write(&base, &mut file);
            for seed in 0..=seeds {
                line!(&mut text, if seed == 0 { "hour" } else { "seed" }, if seed == 0 { game } else { game * 1000 + seed });
                line!(&mut text, "updated", base.is_moved);
                let mut read = || fleets::battles(&Damaged { inner: &base, seed, rate, within: 0..usize::MAX, torn: 0 }, IMAGE, STATE, &Found::default(), &mut text);
                if base.is_moved { engine_sites::with_postern_1_20_2(read) } else { read() }
            }
        }
    }
    std::fs::write(std::path::Path::new(out).with_file_name("games"), file)?;
    std::fs::write(out, text)?;
    Ok(())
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
        for (address, len) in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((done - 1, address, len)); }
        if done == captures { break }
    }
    if done != captures { return Err(format!("the trace has {done} captures").into()) }
    for (capture, address, len) in &holes { eprintln!("{capture} {address} {len}") }
    Ok(())
}
