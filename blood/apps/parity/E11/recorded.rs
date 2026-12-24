use crate::{calls, pages::Pages, put_game, trace::{MORE, Reader, Replayed}};
use engine_native::ccountry;
use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_trace::format::Kind;
use std::{cell::RefCell, error::Error, io::Write as _};

/// The bytes that the readers of this side have asked for, and nothing else.
struct Seen<'a, M: Memory> { inner: &'a M, pages: RefCell<Pages> }
impl<M: Memory> Memory for Seen<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        let is_read = self.inner.copy(address, to);
        if is_read && !to.is_empty() { self.pages.borrow_mut().put(address as u64, to, |_| ()); }
        is_read
    }
}

fn pointers<M: Memory>(memory: &M, at: usize, limit: u32) -> Vec<u64> {
    let Some(list) = Array::read(memory, at, 8) else { return vec![] };
    (0..list.count.min(limit)).filter_map(|i| read::<u64>(memory, list.data + i as usize * 8)).filter(|&one| one != 0).collect()
}

fn find<M: Memory>(memory: &M, base: usize, state: usize) -> Vec<String> {
    let mut all: Vec<String> = ["nukes", "experience", "offers", "conferences", "saved", "random", "border", "balances", "demand", "pending", "fired", "map_world", "current_state"].iter().map(|name| format!("{name} {state}")).collect();
    all.extend(["lexical", "buildings", "cleanup", "world_hour", "places", "building_sites"].map(str::to_owned));
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return all };
    let mut armies = 0;
    for slot in 1..countries.count() {
        let Ok(Some(country)) = countries.at(slot) else { continue };
        let (at, id) = (country.pointer, country.id);
        for name in ["command_owner", "country_owner", "world_object", "decisions", "delayed", "countries 0"] { all.push(if name == "countries 0" { format!("{name} {at} 0") } else { format!("{name} {at}") }) }
        for call in [format!("focus {at} {id}"), format!("world_country {id}"), format!("link {id}"), format!("wanted {state} {at} x74657374")] { all.push(call) }
        for (offset, names) in [(0x1588, &["gain #"][..]), (0xf90, &["status_owner #", "countries 6 # 0"]), (0xf60, &["countries 12 # 0", "countries 15 # 0", "rosters #"]), (0xf88, &["countries 22 # 0", "countries 23 # 0"]), (0xff0, &["countries 5 # 0", "rosters #"]), (0x1380, &["countries 18 # 0"])] {
            let Some(object) = read::<u64>(memory, at + offset).filter(|&one| one != 0) else { continue };
            for name in names { all.push(name.replace('#', &object.to_string())) }
            if offset == 0xf90 { if let Some(party) = read::<u64>(memory, object as usize + 0xd0) { all.push(format!("party {party}")) } }
            if offset == 0xf60 {
                for technology in pointers(memory, object as usize + 0x88, 400).into_iter().step_by(40) { all.push(format!("countries 14 {technology} 0")) }
                for slot in pointers(memory, object as usize + 0xa0, 9) { all.push(format!("countries 11 {slot} 0")) }
            }
        }
        if let Some(production) = read::<u64>(memory, at + 0xf68) {
            let pool = production + 0x200;
            for name in ["reserve_owner", "snapshot", "touched"] { all.push(format!("{name} {pool}")) }
        }
        for army in pointers(memory, at + 0x290, 12) {
            armies += 1;
            if armies > 400 { break }
            for name in ["army #", "unit_province @ #", "deliveries # 1", "intel # 0 1", "snapshot %"] { all.push(name.replace('#', &army.to_string()).replace('@', &state.to_string()).replace('%', &(army + 0x348).to_string())) }
        }
    }
    for state in pointers(memory, state + 0x2c8, 60) { all.push(format!("state_owner {state}")); all.push(format!("raid 0 {state} 0 0")) }
    for province in pointers(memory, state + 0x2b0, 300) { all.push(format!("struck {province}")); all.push(format!("raid 9 {province} 0 0")) }
    for conference in pointers(memory, state + 0x4e8, 20) { all.push(format!("bids {conference}")); all.push(format!("world_conference {conference}")) }
    all
}

pub fn run(game: &str, trace: &str, captures: u32, input: &str, out: &str) -> Result<(), Box<dyn Error>> {
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    crate::install(game, base)?;
    let (mut input, mut out) = (std::io::BufWriter::new(std::fs::File::create(input)?), std::io::BufWriter::new(std::fs::File::create(out)?));
    input.write_all(&(base as u64).to_le_bytes())?;
    let mut memory = Replayed::default();
    let mut captured = 0;
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        let list = find(&memory, base, step.long(0) as usize);
        let seen = Seen { inner: &memory, pages: RefCell::default() };
        let mut text = format!("hour {}\n", step.hour);
        for line in &list { calls::call(&seen, base, line, &mut calls::Kept::default(), &mut text) }
        out.write_all(text.as_bytes())?;
        put_game(&mut input, &seen.pages.borrow(), &format!("hour {}\n{}\n", step.hour, list.join("\n")))?;
        captured += 1;
        if captured == captures { break }
    }
    if captured != captures { return Err(format!("the trace has {captured} captures").into()) }
    Ok(())
}
