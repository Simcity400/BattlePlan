use crate::{BASE, Case, Draws, World};
use collector_logistics::logistics_balance::parity::{Begun, Book, Moving};
use engine_land_inputs::clogistics_status as native;
use engine_native::cgame_state;
use std::{error::Error, fmt::Write as _};

const RECORDS: usize = 0x1_0000;
const VALUES: usize = 0x2_0000;
const STACK: usize = 0x3_0000;
const FIELDS: usize = 4;

pub fn run(game: &str, seeds: u64, steps: u64, case_path: &str, out: &str) -> Result<(), Box<dyn Error>> {
    crate::install(game)?;
    let (mut case, mut text) = (Case::default(), String::new());
    case.word(seeds as u32);
    for seed in 0..seeds {
        let mut draws = Draws(seed * 613 + 11);
        writeln!(text, "seed {seed}")?;
        let countries = 1 + draws.below(4) as usize;
        let history = |country: usize| 0x5_0000 + country * 0x1000;
        let owners: Vec<_> = (0..countries).map(|country| native::BalanceOwner { country: country as u32 + 1, history: history(country), fields: FIELDS as u32 }).collect();
        let book = Book::new(&owners, 123);
        let mut world = World::default();
        world.put(BASE + cgame_state::PLAY_SESSION_STARTED_AT_RVA.0, &123_i64.to_le_bytes());
        let records = countries + 2;
        for record in 0..records {
            let at = RECORDS + record * 0x40;
            world.list(at, VALUES + record * 0x100, FIELDS as u32);
            world.u64(at + 0x18, if record < countries { history(record) } else { 0x9_0000 + record } as u64);
            for field in 0..FIELDS { world.u64(VALUES + record * 0x100 + field * 8, 0); }
        }
        for at in 0..64 { world.u64(STACK + at * 8, 0); }
        case.word(countries as u32);
        case.word(steps as u32);
        let mut writes: [Option<(usize, u32, i64, Begun<'_>)>; 3] = [None, None, None];
        let mut moves: [Option<Moving<'_>>; 2] = [None, None];
        for _ in 0..steps {
            let step = draws.below(10);
            match step {
                0..=5 => {
                    let slot = draws.below(3) as usize;
                    case.word(if writes[slot].is_none() { 0 } else { 1 });
                    case.word(slot as u32);
                    if let Some((record, archetype, balance, begun)) = writes[slot].take() {
                        let at = VALUES + record * 0x100 + archetype.min(FIELDS as u32 - 1) as usize * 8;
                        if (archetype as usize) < FIELDS && record < 100 { world.u64(at, if draws.one_in(12) { 77 } else { balance as u64 }); }
                        world.u64(STACK + slot * 0x100 + 0x90, if draws.one_in(15) { -5_i64 as u64 } else { draws.below(1000) });
                        let real = RECORDS + record * 0x40;
                        if record < 100 && draws.one_in(20) { world.u64(real + 0x18, history(draws.below(countries as u64) as usize) as u64); }
                        world.tell(&mut case);
                        book.end(begun, &world, BASE, real, balance, archetype, (STACK + slot * 0x100, 0x90));
                    } else {
                        let record = if draws.one_in(40) { 4000 } else { draws.below(records as u64) as usize };
                        let archetype = if draws.one_in(25) { 9 } else { draws.below(FIELDS as u64) as u32 };
                        let balance = draws.below(4) as i64 - 2;
                        world.tell(&mut case);
                        case.long((RECORDS + record * 0x40) as u64);
                        case.word(archetype);
                        case.long(balance as u64);
                        writes[slot] = Some((record, archetype, balance, book.begin(&world, RECORDS + record * 0x40, archetype)));
                    }
                }
                6 => {
                    let slot = draws.below(2) as usize;
                    let ends = moves[slot].is_some();
                    let which = if ends { 0 } else { draws.below(countries as u64 + 1) as usize };
                    case.word(if ends { 3 } else { 2 });
                    case.word(slot as u32);
                    case.long(history(which) as u64);
                    if ends { moves[slot] = None } else { moves[slot] = Some(book.moving(history(which))); }
                }
                _ => {
                    case.word(4);
                    if writes.iter().any(Option::is_some) || moves.iter().any(Option::is_some) { case.word(0); continue }
                    case.word(1);
                    let mut rows = Vec::new();
                    for country in 0..countries {
                        for field in 0..FIELDS {
                            let values = VALUES + country * 0x100;
                            let mut balance = [0; 8];
                            engine_native_memory::Memory::copy(&world, values + field * 8, &mut balance);
                            rows.push(native::Row { country: country as u32 + 1, archetype: field as u32, balance_raw: i64::from_le_bytes(balance), balance_history: history(country), balance_values: values, ..Default::default() });
                        }
                    }
                    world.tell(&mut case);
                    book.fill(&mut rows);
                    writeln!(text, "{}", rows.iter().map(|row| row.available_raw.map_or("-".into(), |raw| raw.to_string())).collect::<Vec<_>>().join(" "))?;
                }
            }
        }
    }
    eprintln!("{}", collector_logistics::logistics_balance::parity::refusals());
    std::fs::write(case_path, case.0)?;
    std::fs::write(out, text)?;
    Ok(())
}
