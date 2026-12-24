use crate::{BASE, roster::{identity, put_verification}, trace::{MORE, Reader, Replayed}};
use collector_combat::combat_details::{Captured, MemberReads, ReserveTrees, TABLES};
use collector_metadata::{fixed_layout, roster::{MountLayer, Roster}};
use engine_native_memory::{Memory, memory::{RecordLayout, RecordSources}};
use engine_trace::format::Kind;

use replay_data::rows::{RowCodec, TABLE_COUNT, TableId, TableRows, TableSchema, tables};
use replay_frame::frame::{TableInput, TableView};
use std::{error::Error, fmt::Write as _};

pub struct Damaged<'a, M> { inner: &'a M, seed: u64, rate: u64 }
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
    fn copy_records(&self, sources: RecordSources<'_>, layout: &RecordLayout<'_>, destination: &mut [u8]) -> usize {
        let mut completed = 0;
        for row in 0..sources.len() {
            for field in layout.fields() {
                if field.len != 0 {
                    let Some(address) = sources.pointer(row).filter(|&pointer| pointer != 0).and_then(|pointer| pointer.checked_add(field.source_offset)) else { return completed };
                    let start = row * layout.stride() + field.destination_offset;
                    if !self.copy(address, &mut destination[start..start + field.len]) { return completed }
                }
                completed += 1;
            }
        }
        completed
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

struct NoTrees;
impl ReserveTrees for NoTrees {
    fn reserve(&self, _: usize) {}
    fn sequence(&self, _: usize) -> Option<(u64, u64)> { None }
}

fn put_rows<S: TableSchema>(text: &mut String, input: &TableInput) {
    let table = S::ID;
    let rows = match input {
        TableInput::Sampled(TableView::Complete(rows)) => rows,
        TableInput::Sampled(TableView::Truncated { missing, .. }) => return writeln!(text, "{table:?} without {missing}").unwrap(),
        TableInput::Sampled(TableView::Unavailable { reason }) => return writeln!(text, "{table:?} unavailable {reason}").unwrap(),
        _ => return writeln!(text, "{table:?} told in another way").unwrap(),
    };
    let mut rows: Vec<&S::Row> = rows.rows::<S>().unwrap().iter().collect();
    rows.sort_by_key(|row| row.key());
    writeln!(text, "{table:?} {}", rows.len()).unwrap();
    for row in rows {
        write!(text, " {:x}", row.key()).unwrap();
        row.visit_wire(&mut |_, field| {
            let mut bytes = Vec::new();
            field.encode(&mut bytes)?;
            write!(text, " {:08x}", crc32fast::hash(&bytes)).unwrap();
            Ok(())
        }).unwrap();
        text.push('\n');
    }
}

fn put_battles<M: Memory>(memory: &M, base: usize, state: usize, text: &mut String) {
    let mut battles = Captured::vacant();
    battles.capture(memory, base, state, &NoTrees);
    battles.join_members(|reads: &MemberReads<'_>| (reads.stats.division >> 32) % 3 == 0);
    let inputs = battles.table_inputs(None);
    let _ = TABLES;
    put_rows::<tables::LandCombatDetails>(text, &inputs[0]);
    put_rows::<tables::LandCombatDivisions>(text, &inputs[1]);
    put_rows::<tables::LandCombatModifiers>(text, &inputs[2]);
    put_rows::<tables::LandCombatSides>(text, &inputs[3]);
    put_rows::<tables::LandCombatDivisionModifiers>(text, &inputs[4]);
    put_rows::<tables::ReserveModifierTrees>(text, &inputs[5]);
}

fn walk<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, seed: u64, text: &mut String) {
    put_battles(memory, base, state, text);

    let mut capacities = collector_lexical::lexical::Capacities::default();
    if let Err(reason) = capacities.presize(memory, base, state) { writeln!(text, "words unavailable {reason}").unwrap(); } else { put_words(memory, base, state, hour, &capacities, text); }
    put_layout(memory, base, text);
    if seed == 0 { put_roster(memory, base, hour, text); }
}
fn put_words<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, capacities: &collector_lexical::lexical::Capacities, text: &mut String) {
    let mut words = collector_lexical::lexical::Captured::with_capacities(capacities);
    words.capture(memory, base, state, hour, true);
    match &words.tables()[0] {
        TableView::Complete(rows) => { let mut bytes = Vec::new(); rows.encode_rows(&mut bytes).unwrap(); writeln!(text, "words {} {:08x}", rows.len(), crc32fast::hash(&bytes)).unwrap() }
        TableView::Unavailable { reason } => writeln!(text, "words unavailable {reason}").unwrap(),
        _ => text.push_str("words in another way\n"),
    }
}
fn put_layout<M: Memory>(memory: &M, base: usize, text: &mut String) {

    let mut buffer = vec![0; engine_native::fixed_layout::longest_name()];
    let layout = engine_native::fixed_layout::check(memory, base, &mut buffer);
    let mut inputs: [TableInput; TABLE_COUNT] = std::array::from_fn(|at| TableInput::SharedComplete(std::sync::Arc::new(TableRows::empty(TableId::ALL[at]))));
    fixed_layout::apply(&mut inputs, &layout).unwrap();
    for (table, input) in TableId::ALL.into_iter().zip(&inputs) { if let TableInput::Sampled(TableView::Unavailable { reason }) = input { writeln!(text, "doubt {table:?} {reason}").unwrap(); } }
    writeln!(text, "layout {} {}", serde_json::to_string(&fixed_layout::status(layout.as_ref().ok())).unwrap(), fixed_layout::task_force_eta_guard(Some(&layout)).err().unwrap_or("-")).unwrap();
}
fn put_roster<M: Memory>(memory: &M, base: usize, hour: i32, text: &mut String) {
    {
        let mut roster = Roster::with_counts(engine_dlc::cdlc_manager::observe_counts(memory, base));
        roster.prepare(memory, base);
        roster.sample(memory, base, Some(hour));
        roster.ticks = 7;
        let mut identity = identity(&["dlc001".into()], &[]);
        let _ = roster.verify(&mut identity, &["F:/game".into()], &[None::<MountLayer>], &[], &[]);
        text.push_str("roster ");
        put_verification(text, &identity.verification);
        writeln!(text, " {}", serde_json::to_string(&roster.diagnostics(&["F:/game".into()], &identity.verification)).unwrap()).unwrap();
    }

}

pub fn run(game: &str, trace: &str, captures: u32, seeds: u64, rate: u64, out: &str) -> Result<(), Box<dyn Error>> {
    crate::install(game)?;
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    if base != BASE {
        let bytes = std::fs::read(game)?;
        let build = engine_executable::build::hash_executable(bytes.as_slice())?;
        engine_sites::install_file(&bytes, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    }
    let (mut memory, mut done, mut text) = (Replayed::default(), 0, String::new());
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
        for seed in 0..=if done == captures { seeds } else { 0 } {
            writeln!(text, "hour {} seed {seed}", step.hour)?;
            walk(&Damaged { inner: &memory, seed, rate }, base, state, step.hour, seed, &mut text);
            if seed == 0 { writeln!(text, "holes {}", memory.told.borrow().holes.len())?; }
        }
        if done == captures { break }
    }
    std::fs::write(out, text)?;
    Ok(())
}

struct Open(std::collections::HashMap<usize, Vec<u8>>);
impl Memory for Open {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if address < 0x1_0000 { return false }
        for (at, byte) in to.iter_mut().enumerate() { *byte = self.0.get(&((address + at) / 4096)).map_or(0, |page| page[(address + at) % 4096]); }
        true
    }
}

pub fn made(game: &str, seeds: u64, damaged: u64, rate: u64, case_path: &str, out: &str) -> Result<(), Box<dyn Error>> {
    use collector_combat::combat_details::parity::{GAME, made};
    let bytes = std::fs::read(game)?;
    let build = engine_executable::build::hash_executable(bytes.as_slice())?;
    engine_executable::executable_tables::initialize_executable(std::path::Path::new(game))?;
    engine_sites::install_file(&bytes, &build.sha256, 0, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let (mut case, mut text) = (crate::Case::default(), String::new());
    case.long(GAME as u64);
    for word in [seeds, damaged, rate] { case.long(word); }
    for seed in 0..seeds {
        let mut draws = crate::Draws(seed * 71 + 9);
        let sizes: [usize; 10] = std::array::from_fn(|at| { let (least, most) = [(6, 40), (1, 9), (2, 9), (1, 6), (1, 8), (1, 6), (2, 14), (0, 7), (0, 4), (0, 5)][at]; least + draws.below(most - least + 1) as usize });
        let pages = made(sizes, draws.one_in(2), draws.one_in(3));
        case.word(pages.len() as u32);
        for (at, bytes) in &pages { case.long(*at as u64); case.bytes(bytes); }
        let memory = Open(pages.into_iter().map(|(at, bytes)| (at / 4096, bytes)).collect());
        for damage in 0..=damaged {
            writeln!(text, "seed {seed}.{damage}")?;
            put_battles(&Damaged { inner: &memory, seed: damage, rate }, 0, GAME, &mut text);
        }
    }
    std::fs::write(case_path, case.0)?;
    std::fs::write(out, text)?;
    Ok(())
}
