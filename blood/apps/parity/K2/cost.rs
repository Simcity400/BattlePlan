use crate::{Case, Draws};
use collector_certificates::slicing::{Changed, SliceFingerprints, SliceSelection, select_changed};
use collector_combat::combat_details::{Captured, MemberReads, ReserveTrees, TABLES, parity::{GAME, made}};
use collector_logistics::logistics_balance::parity::Book;
use collector_projection::projection::{Projection, ProjectionScratch};
use collector_projection::table_conversion::unavailable;
use engine_land_inputs::clogistics_status as native;
use engine_native_memory::memory::LiveMemory;
use replay_frame::frame::{BaselineRetention, FrameEncoder, FrameInput, Metrics};
use std::{error::Error, hint::black_box};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetThreadTimes(thread: isize, created: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}
fn worked() -> u64 {
    let mut times = [0_u64; 4];
    let [created, ended, kernel, user] = &mut times;
    assert_ne!(unsafe { GetThreadTimes(GetCurrentThread(), created, ended, kernel, user) }, 0);
    (times[2] + times[3]) * 100
}
fn time(name: &str, times: u64, mut work: impl FnMut(u64)) {
    let before = worked();
    for at in 0..times { work(at); }
    eprintln!("{name} {}", (worked() - before) / times);
}

struct NoTrees;
impl ReserveTrees for NoTrees { fn reserve(&self, _: usize) {} fn sequence(&self, _: usize) -> Option<(u64, u64)> { None } }

#[link(name = "kernel32")]
unsafe extern "system" { fn VirtualAlloc(at: usize, size: usize, kind: u32, protect: u32) -> usize; }
const PLACES: [(usize, usize); 4] = [(0x100_0000, 0x400_0000), (GAME, 0x10_0000), (0x5000_0000, 0x10_0000), (0x1_0000_0000, 0x2000_0000)];
fn put(at: usize, bytes: &[u8]) { unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) } }

pub fn run(game: &str, case_path: &str) -> Result<(), Box<dyn Error>> {
    let bytes = std::fs::read(game)?;
    let build = engine_executable::build::hash_executable(bytes.as_slice())?;
    engine_executable::executable_tables::initialize_executable(std::path::Path::new(game))?;
    engine_sites::install_file(&bytes, &build.sha256, 0, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    for (at, size) in PLACES { assert_eq!(unsafe { VirtualAlloc(at, size, 0x3000, 4) }, at, "{at:x} is taken"); }
    let memory = unsafe { LiveMemory::new() };
    let mut case = Case::default();
    for (name, combats, divisions, times) in [("few", 4, 3, 20_000), ("many", 60, 20, 200), ("most", 300, 24, 30)] {
        let pages = made([60, combats, divisions, 30, 40, 40, 200, 6, 2, 40], true, false);
        put(0x1_0000_0000, &vec![0; 0x800_0000]);
        case.word(pages.len() as u32);
        for (at, bytes) in &pages { put(*at, bytes); case.long(*at as u64); case.bytes(bytes); }
        let mut battles = Captured::vacant();
        let joined = |reads: &MemberReads<'_>| (reads.stats.division >> 32) % 3 == 0;
        for _ in 0..3 { battles.capture(&memory, 0, GAME, &NoTrees); }
        time(&format!("battles-{name}-read"), times, |_| { black_box(battles.capture(&memory, 0, GAME, &NoTrees)); });
        battles.join_members(joined);
        time(&format!("battles-{name}-whole"), times, |_| { battles.join_members(joined); black_box(battles.table_inputs(None)); });
        let mut encoder = FrameEncoder::new();
        encoder.set_unencoded_filter(Some(|_| true));
        let mut frame = FrameInput { branch: 1, hour: 0, metrics: Metrics::default(), tables: std::array::from_fn(|_| unavailable("another table").into()) };
        for (table, input) in TABLES.into_iter().zip(battles.table_inputs(None)) { frame.tables[table.index()] = input; }
        let mut none = std::array::from_fn(|_| None);
        let prepared = encoder.prepare_contained_keeping(frame, false, &mut none, |_| false, |_, error| Err(error)).unwrap();
        encoder.commit_retiring_mode(prepared, |_| BaselineRetention::Full).unwrap();
        let scratch = ProjectionScratch::default();
        time(&format!("battles-{name}-same"), times, |_| { battles.join_members(joined); black_box(battles.table_inputs(Some(&mut Projection::new(&encoder, 1, 1, false, &scratch)))); });
    }

    std::fs::write(case_path, case.0)?;
    let mut draws = Draws(7);
    let prints: Vec<u64> = (0..1000).map(|_| draws.next()).collect();
    for (name, owners, times) in [("countries", 200_u32, 40_000_u64), ("states", 1000, 8_000)] {
        let (mut selection, mut store, mut changed) = (SliceSelection::new(), SliceFingerprints::new(), Changed::default());
        time(&format!("owners-{name}-prints"), times, |hour| {
            selection.reset(hour as i32, false);
            for owner in 0..owners { selection.scan(&mut store, owner, Some(prints[owner as usize] ^ u64::from(hour % 50 == u64::from(owner) % 50))); }
            selection.finish_pass(&mut store, true);
            black_box((0..owners).filter(|&owner| selection.contains(owner)).count());
        });
        let mut store = SliceFingerprints::new();
        time(&format!("owners-{name}-hooked"), times, |hour| {
            selection.reset_hooked(hour as i32, false);
            select_changed(&mut selection, &mut store, &mut changed, |push| { for at in 0..4 { push((hour as usize * 7 + at * 31) % owners as usize); } Some(1) }, 0);
            for owner in 0..owners { selection.scan(&mut store, owner, Some(1)); }
            selection.finish_pass(&mut store, true);
            black_box((0..owners).filter(|&owner| selection.contains(owner)).count());
        });
    }

    let (countries, fields) = (150_usize, 70_usize);
    let owners: Vec<_> = (0..countries).map(|country| native::BalanceOwner { country: country as u32, history: 0x10_0000 + country * 0x100, fields: fields as u32 }).collect();
    let book = Book::new(&owners, 123);
    let at = 0x5000_0000;
    put(engine_native::cgame_state::PLAY_SESSION_STARTED_AT_RVA.0, &123_u64.to_le_bytes());
    put(at, &(at as u64 + 0x1000).to_le_bytes());
    put(at + 8, &(fields as u32).to_le_bytes());
    put(at + 12, &(fields as u32).to_le_bytes());
    put(at + 0x18, &(0x10_0000_u64 + 77 * 0x100).to_le_bytes());
    time("balance-write", 1_000_000, |turn| {
        let kind = (turn % fields as u64) as u32;
        let begun = book.begin(&memory, at, kind);
        book.end(begun, &memory, 0, at, 0, kind, (at + 0x3000, 0x90));
    });
    let mut rows: Vec<_> = (0..countries * fields).map(|one| native::Row { country: (one / fields) as u32, archetype: (one % fields) as u32, balance_history: 0x10_0000 + one / fields * 0x100, balance_values: at + 0x1000, ..Default::default() }).collect();
    time("balance-fill", 2_000, |_| book.fill(&mut rows));
    Ok(())
}
