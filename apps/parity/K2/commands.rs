use crate::{BASE, Case, Draws, World, site};
use collector_player_commands::player_commands::parity::{Observer, Registers};
use engine_executable::executable_tables::commands::{CommandTables, Target, Token};
use engine_native::{ccountry, cgame_state, chuman_layout};
use engine_native_air::command_inputs as native;
use engine_native_parts::cbuilding_database;
use std::{error::Error, fmt::Write as _};

const STATE: usize = 0x10_0000;
const IDLER: usize = 0x20_0000;
pub const SESSIONS: [usize; 2] = [0x30_0000, 0x30_1000];
const PEOPLE: usize = 0x40_0000;
pub const COMMAND: usize = 0x50_0000;
const COUNTRIES: usize = 0x60_0000;
const NAMES: usize = 0x70_0000;
const SLOTS: usize = 7;
const AUTOMATION: engine_sites::Rva = engine_sites::Rva(0x033d_daa9);

pub struct Person { pub key: i32, pub country: u32, pub name: String }

pub fn begin(world: &mut World, tables: &CommandTables) {
    let global = |world: &mut World, rva: engine_sites::Rva, value: u64| world.u64(site(rva), value);
    global(world, native::IDLER_RVA, IDLER as u64);
    global(world, cgame_state::SINGLETON_RVA, STATE as u64);
    global(world, cgame_state::PLAY_SESSION_STARTED_AT_RVA, 5);
    world.u64(IDLER, site(native::IN_GAME_IDLER_VTABLE_RVA) as u64);
    world.put(IDLER + native::IDLER_PAUSED, &[0]);
    let database = 0x80_0000;
    global(world, cbuilding_database::SINGLETON_RVA, database);
    world.put(database as usize, &[0; 0x400]);
    world.list(database as usize + cbuilding_database::TEMPLATES, 0x81_0000, 1);
    world.u64(0x81_0000, 0x81_0100);
    world.u64(0x81_0100, site(engine_native_parts::cbuilding_template::NULL_VTABLE_RVA) as u64);
    for kind in &tables.kinds { if let Token::Word(offset) = kind.token { world.u32(BASE + offset as usize, offset % 5000); } }
    world.put(STATE, &[0; 0x1000]);
    world.text(STATE + cgame_state::CAMPAIGN_ID, b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6", NAMES);
    world.list(STATE + cgame_state::COUNTRIES, COUNTRIES, SLOTS as u32);
    world.list(STATE + cgame_state::COUNTRY_LINKS, COUNTRIES + 0x100, SLOTS as u32);
    world.list(STATE + cgame_state::COUNTRY_TAGS, COUNTRIES + 0x200, SLOTS as u32);
    world.list(STATE + cgame_state::HUMAN_STATUS, COUNTRIES + 0x400, SLOTS as u32);
    world.list(STATE + cgame_state::AUTONOMOUS_STATUS, COUNTRIES + 0x440, SLOTS as u32);
    for slot in 0..SLOTS {
        let country = COUNTRIES + 0x1000 * (slot + 1);
        world.put(country, &[0; 0x100]);
        world.u64(country, site(ccountry::VTABLE_RVA) as u64);
        world.u32(country + ccountry::ID, slot as u32);
        world.u64(COUNTRIES + slot * 8, country as u64);
        world.u32(COUNTRIES + 0x100 + slot * 4, if slot == 6 { 5 } else { slot as u32 });
        world.text(COUNTRIES + 0x200 + slot * 32, format!("T{slot}").as_bytes(), 0);
        world.put(COUNTRIES + 0x400 + slot, &[u8::from(slot % 3 == 1)]);
        world.put(COUNTRIES + 0x440 + slot, &[u8::from(slot % 2 == 0)]);
    }
    world.put(site(AUTOMATION), &[0]);
    for session in SESSIONS { world.u32(session + native::SESSION_STATE, 2); }
}
pub fn seat(world: &mut World, people: &[Person]) {
    world.list(STATE + cgame_state::PLAYER_RECORDS, PEOPLE, people.len() as u32);
    for (at, person) in people.iter().enumerate() {
        let row = PEOPLE + at * chuman_layout::STRIDE;
        world.u64(row, site(chuman_layout::VTABLE_RVA) as u64);
        world.text(row + chuman_layout::PLATFORM_USER, b"account", 0);
        if person.name.len() <= 15 { world.text(row + chuman_layout::NAME, person.name.as_bytes(), 0); } else { world.text(row + chuman_layout::NAME, person.name.as_bytes(), NAMES + 0x100 + at * 0x400); }
        world.u32(row + chuman_layout::COUNTRY_TAG, person.country);
        world.u32(row + chuman_layout::PLAYER_KEY, person.key as u32);
    }
}

pub fn run(game: &str, seeds: u64, steps: u64, case_path: &str, out: &str) -> Result<(), Box<dyn Error>> {
    crate::install(game)?;
    let tables = engine_executable::executable_tables::commands()?;
    let vtables: Vec<usize> = tables.kinds.iter().map(|kind| BASE + kind.vtable as usize).collect();
    let special: Vec<usize> = tables.kinds.iter().filter(|kind| ["Pause", "Speed", "Player", "HotJoin"].iter().any(|word| kind.name.contains(word))).map(|kind| BASE + kind.vtable as usize).collect();
    let owned: Vec<(usize, u32)> = tables.kinds.iter().filter_map(|kind| if let Target::Country(offset) = kind.target { Some((BASE + kind.vtable as usize, offset)) } else { None }).collect();
    let (mut case, mut text) = (Case::default(), String::new());
    case.word(seeds as u32);
    for seed in 0..seeds {
        let mut draws = Draws(seed * 389 + 3);
        writeln!(text, "seed {seed}")?;
        let mut world = World::default();
        begin(&mut world, tables);
        world.tell(&mut case);
        let mut observer = Observer::new(&world, BASE)?;
        case.word(steps as u32);
        if seed == 0 { for kind in observer.catalog() { writeln!(text, "kind {} {} {} {:?}", kind.id, kind.token, kind.name, kind.category)?; } }
        let (mut time, mut number, mut paused, mut speed, mut hour, mut people, mut session, mut next) = (100_u64, 1_u64, false, 2_i32, 50_i32, Vec::<Person>::new(), 0_usize, 1_i32);
        for _ in 0..steps {
            time += draws.below(40);
            for _ in 0..draws.below(3) {
                match draws.below(24) {
                    0..=3 => paused ^= true,
                    4..=6 => speed = draws.below(5) as i32,
                    7..=9 => hour += 1,
                    10..=12 => { people.push(Person { key: next, country: draws.below(SLOTS as u64 + 1) as u32, name: format!("player {next}") }); next += 1; }
                    13 => { let at = draws.below(people.len() as u64) as usize; if at < people.len() { people.remove(at); } }
                    14 => { let at = draws.below(people.len() as u64) as usize; if at < people.len() { people[at].country = draws.below(SLOTS as u64) as u32; } }
                    15 => { let at = draws.below(people.len() as u64) as usize; if at < people.len() { people[at].name.push_str(" of a longer name"); } }
                    16 => number = if draws.one_in(3) { 0 } else { number + 1 },
                    17 => session ^= 1,
                    18 => { let state = [2, 2, 2, 11, 12, 5][draws.below(6) as usize]; world.u32(SESSIONS[session] + native::SESSION_STATE, state); }
                    19 => { let on = draws.below(4) as usize; world.put(COUNTRIES + 0x400 + on, &[draws.below(3) as u8]); }
                    20 => { let on = u8::from(draws.one_in(3)); world.put(site(AUTOMATION), &[on]); }
                    21 => if draws.one_in(4) && !people.is_empty() { let at = draws.below(people.len() as u64) as usize; let key = people[at].key; people.push(Person { key, country: 1, name: "twin".into() }); },
                    22 => if draws.one_in(3) { speed = 9 },
                    _ => {}
                }
            }
            if speed == 9 && draws.one_in(2) { speed = 1; }
            if people.len() > 1 && people.last().is_some_and(|last| last.name == "twin") && draws.one_in(2) { people.pop(); }
            people.truncate(9);
            world.put(IDLER + native::IDLER_PAUSED, &[u8::from(paused)]);
            world.u32(STATE + cgame_state::CURRENT_HOUR, hour as u32);
            world.u32(STATE + cgame_state::SPEED, speed as u32);
            seat(&mut world, &people);
            let site = [0, 0, 1, 1, 1, 2, 2, 5][draws.below(8) as usize];
            let at = COMMAND + draws.below(3) as usize * 0x400;
            world.put(at, &[0; 0x200]);
            let player = if people.is_empty() || draws.one_in(12) { 77 } else { people[draws.below(people.len() as u64) as usize].key };
            match draws.below(10) {
                0..=3 => world.u64(at, special[draws.below(special.len() as u64) as usize] as u64),
                4..=6 => { let (vtable, offset) = owned[draws.below(owned.len() as u64) as usize]; world.u64(at, vtable as u64); world.u32(at + offset as usize, draws.below(SLOTS as u64 + 1) as u32); }
                7 | 8 => world.u64(at, vtables[draws.below(vtables.len() as u64) as usize] as u64),
                _ => world.u64(at, 0x1234),
            }
            world.u32(at + 12, player as u32);
            world.u32(at + 28, draws.below(1000) as u32);
            if draws.one_in(3) { world.u32(at + native::REMOVED_PLAYER_KEY, player as u32); }
            world.u64(COMMAND + 0x2000, at as u64);
            world.tell(&mut case);
            let mut registers: Registers = unsafe { std::mem::zeroed() };
            registers.rcx = SESSIONS[session];
            registers.r14 = SESSIONS[session];
            registers.rsi = if site == 1 { COMMAND + 0x2000 } else { SESSIONS[session] };
            registers.rdi = if draws.one_in(60) { 0x99_0000 } else { at };
            let command = if site == 1 { at } else { registers.rdi };
            case.word(site as u32);
            case.long(SESSIONS[session] as u64);
            case.long(command as u64);
            case.long(number);
            case.long(time);
            observer.observe(&world, &registers, site, number, time);
            let drains = draws.one_in(5);
            case.word(u32::from(drains));
            if drains {
                for group in observer.drain() {
                    let batch = &group.batch;
                    writeln!(text, "world {} {}..{} lost {} {}", group.world, group.from, group.to, group.lost, group.context.map_or("-".into(), |context| format!("{} {} {} {}", String::from_utf8_lossy(&context.campaign), context.hour, context.load_signal, context.qpc)))?;
                    for a in &batch.actors { writeln!(text, " actor {} {} {} {} {} {} {}", a.id, a.player, a.country, a.since_qpc, a.at_qpc, String::from_utf8_lossy(&a.name), String::from_utf8_lossy(&a.tag))?; }
                    for (actor, qpc) in &batch.departures { writeln!(text, " left {actor} {qpc}")?; }
                    for e in &batch.events { writeln!(text, " gave {} {} {} {} {} {} {:?} {} {}", e.qpc, e.hour, e.actor, e.player, e.kind, e.command_country.map_or("-".into(), |country| country.to_string()), e.origin, e.sequence, e.paused)?; }
                    for s in &batch.spans { writeln!(text, " ran {} {} {} {} {} {}", s.from_qpc, s.to_qpc, s.complete, s.hour, s.paused, s.speed.unwrap_or(-1))?; }
                    for c in &batch.clock { writeln!(text, " clock {} {:?} {} {} {}", c.qpc, c.control, c.actor, c.player, c.kind)?; }
                }
            }
        }
        let (lost, first) = observer.losses();
        writeln!(text, "lost {lost} {} active {}", first.unwrap_or("-"), observer.active())?;
    }
    std::fs::write(case_path, case.0)?;
    std::fs::write(out, text)?;
    Ok(())
}
