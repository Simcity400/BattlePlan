use crate::trace::{MORE, Reader, Replayed};
use collector_raw::raw::{CountrySlots, RawLog, Recorded};
use engine_native::{ccountry, cgame_state, cstate};
use engine_native_memory::{Memory, cpdx_array::Array, memory::{RecordField, RecordLayout, RecordSources}};
use engine_trace::format::Kind;
use std::{error::Error, fmt::Write as _};

const SLOTS: u32 = 1;
const ROWS: u32 = 2;
const LISTS: u32 = 4;
const STATES: u32 = 8;
const LONE: u32 = 16;
const SHORT: u32 = 32;

struct Damaged<'a, M> { inner: &'a M, seed: u64, rate: u64 }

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
        if self.seed == 0 { return self.inner.copy(address, to) }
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
                _ => (0x0003_ffff_0000_0000, 0x0004_0000_7fff_ffff),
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

struct Said { sum: crc32fast::Hasher, asked: Vec<(usize, usize)>, out: String }
impl Said {
    fn note(&mut self, address: usize, bytes: &[u8]) {
        self.sum.update(bytes);
        self.asked.push((address, bytes.len()));
    }
}

fn short_reads<M: Memory>(memory: &M, pointers: &[usize], turn: u64, log: &mut RawLog<6>, said: &mut Said) {
    for nth in 0..60 {
        let draw = mixed(nth, turn);
        let same = pointers[nth as usize % pointers.len()];
        let other = if draw % 2 == 0 { pointers[(draw >> 8) as usize % pointers.len()] } else { same };
        if turn > 1 { assert!(log.take(memory, other + 0x7000_0000, 72, SHORT).is_none()); }
        for (address, len) in [
            (other + ccountry::CAPITAL, 4), (other + ccountry::CONTROLLED_STATES + 8, 1 + (draw >> 4) as usize % 4), (same + ccountry::ID, 1),
            (other + ccountry::ID, 2), (same + ccountry::CONTROLLED_STATES, 8), (same + ccountry::CONTROLLED_STATES, 16),
        ] {
            if let Some(at) = log.take(memory, address, len, SHORT) { let bytes = log.bytes[at..at + len].to_vec(); said.note(address, &bytes); }
        }
    }
}

fn walk<M: Memory>(memory: &M, base: usize, state: usize, turn: u64, log: &mut RawLog<6>, said: &mut Said) {
    log.clear();
    let header = |at: usize, stride: usize| Array::read(memory, at, stride);
    let (Some(countries), Some(links)) = (header(state + cgame_state::COUNTRIES, 8), header(state + cgame_state::COUNTRY_LINKS, 4)) else {
        said.out.push_str("no lists\n");
        return;
    };
    let mut pointers = Vec::new();
    let mut whole = false;
    if let Some(mut slots) = CountrySlots::new(countries, links, base) {
        for at in [cgame_state::COUNTRIES, cgame_state::COUNTRY_LINKS] { let _ = log.take(memory, state + at, 16, SLOTS); }
        whole = true;
        for slot in 1..slots.count() {
            match slots.take(log, memory, slot, SLOTS) {
                Some(Some(pointer)) => pointers.push(pointer),
                Some(None) => {}
                None => { whole = false; break }
            }
        }
    }
    writeln!(said.out, "census {} {}", pointers.len(), u8::from(whole)).unwrap();
    for pointer in &pointers { said.sum.update(&(*pointer as u64).to_le_bytes()); }
    log.fault = [false; 6];
    if !pointers.is_empty() { short_reads(memory, &pointers, turn, log, said); }

    let fields = [(ccountry::ID, 4), (ccountry::CAPITAL, 4), (ccountry::CONTROLLED_STATES, 16)];
    let mut stride = 0;
    let fields: Vec<RecordField> = fields.map(|(source_offset, len)| { let field = RecordField { source_offset, destination_offset: stride, len }; stride += len; field }).to_vec();
    let layout = RecordLayout::new(&fields, stride).unwrap();
    if let Some((start, completed)) = log.take_records(memory, RecordSources::Pointers(&pointers), &layout, ROWS) {
        let rows = completed / fields.len();
        writeln!(said.out, "rows {rows}").unwrap();
        for (row, pointer) in pointers[..rows].iter().enumerate() {
            for field in &fields {
                let at = start + row * stride + field.destination_offset;
                let bytes = log.bytes[at..at + field.len].to_vec();
                said.note(pointer + field.source_offset, &bytes);
            }
        }
    }
    for &country in &pointers {
        let places = [country + ccountry::CONTROLLED_STATES, country + ccountry::ID, country + ccountry::CAPITAL];
        let (starts, done) = log.take_scattered(memory, places, [16, 4, 4], [LISTS, LONE, LONE]).unwrap();
        write!(said.out, "country {done}").unwrap();
        for at in 0..done {
            let len = [16, 4, 4][at];
            let bytes = log.bytes[starts[at]..starts[at] + len].to_vec();
            said.note(places[at], &bytes);
        }
        let list = (done > 0).then(|| { let mut header = [0; 16]; header.copy_from_slice(&log.bytes[starts[0]..starts[0] + 16]); Array::from_header(header, 8) }).flatten();
        let Some(list) = list else { said.out.push_str(" no list\n"); continue };
        let (mut all, mut states) = (0, Vec::new());
        while all < list.count as usize {
            let count = (list.count as usize - all).min(64);
            let at = list.data as usize + all * 8;
            let Some((start, completed)) = log.take_array_chunk(memory, at, 8, count, STATES) else { break };
            let bytes = log.bytes[start..start + completed * 8].to_vec();
            if completed > 0 { said.note(at, &bytes); }
            states.extend(bytes.chunks_exact(8).map(|word| u64::from_le_bytes(word.try_into().unwrap()) as usize));
            all += completed;
            if completed < count { break }
        }
        write!(said.out, " states {all}").unwrap();
        let mut known = 0;
        for &one in states.iter().take(300) {
            let Some(address) = one.checked_add(cstate::ID) else { continue };
            if let Some(start) = log.take(memory, address, 4, STATES) {
                let bytes = log.bytes[start..start + 4].to_vec();
                said.note(address, &bytes);
                known += 1;
            }
        }
        writeln!(said.out, " known {known}").unwrap();
    }
    let faults = log.fault.iter().enumerate().skip(1).fold(0, |mask, (at, fault)| mask | u32::from(*fault) << at);
    writeln!(said.out, "faults {faults} {}", log.refusal().unwrap_or("-")).unwrap();
    writeln!(said.out, "taken {} {:08x}", said.asked.len(), said.sum.clone().finalize()).unwrap();
    let kept = Recorded::build(log).unwrap();
    let mut sum = crc32fast::Hasher::new();
    for &(address, len) in &said.asked {
        let mut bytes = vec![0; len];
        assert!(kept.copy(address, &mut bytes));
        sum.update(&bytes);
    }
    let read = |address: usize| kept.copy(address, &mut [0; 8]);
    let strange = said.asked.iter().filter(|(address, _)| read(address + 0x7000_0000) || read(address ^ 0x4000_0000)).count();
    let beyond = said.asked.iter().filter(|(address, len)| kept.copy(address + 1, &mut vec![0; *len])).count();
    let again = ccountry::Reader::new(&kept, base, state).ok().map(|reader| (1..reader.count()).map_while(|slot| reader.at(slot).ok()).flatten().map(|country| country.pointer).collect::<Vec<_>>());
    writeln!(said.out, "kept {:08x} strange {strange} beyond {beyond} census {}", sum.finalize(), again.is_some_and(|again| again == pointers)).unwrap();
}

pub fn run(game: &str, trace: &str, captures: u32, seeds: u64, rate: u64, out: &str) -> Result<(), Box<dyn Error>> {
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(game)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let (mut memory, mut done, mut text) = (Replayed::default(), 0, String::new());
    let mut log = RawLog::<6>::new(0, 0);
    let mut ahead = reader.next()?;
    while let Some(step) = ahead {
        memory.apply(&step);
        ahead = reader.next()?;
        while ahead.as_ref().is_some_and(|more| more.kind == MORE) {
            memory.apply(ahead.as_ref().unwrap());
            ahead = reader.next()?;
        }
        if Kind::from_word(step.kind) != Some(Kind::GateClosed) || step.what != 1 { continue }
        done += 1;
        let state = step.long(0) as usize;
        for turn in 0..=if done == captures { seeds + 1 } else { 1 } {
            let seed = turn.saturating_sub(1);
            writeln!(text, "hour {} seed {seed} turn {turn}", step.hour)?;
            let mut said = Said { sum: crc32fast::Hasher::new(), asked: Vec::new(), out: String::new() };
            walk(&Damaged { inner: &memory, seed, rate }, base, state, turn, &mut log, &mut said);
            text.push_str(&said.out);
            if seed == 0 { let told = memory.told.borrow(); writeln!(text, "holes {}", told.holes.len())?; }
        }
        if done == captures { break }
    }
    std::fs::write(out, text)?;
    Ok(())
}
