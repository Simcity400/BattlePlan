#![allow(clippy::all, clippy::pedantic, dead_code)]
mod balance;
mod commands;
mod cost;
mod facts;
mod owners;
mod pages;
mod roster;
mod trace;
mod walk;

use std::error::Error;

pub struct Draws(pub u64);
impl Draws {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }
    pub fn below(&mut self, n: u64) -> u64 { if n == 0 { 0 } else { self.next() % n } }
    pub fn one_in(&mut self, n: u64) -> bool { self.below(n) == 0 }
}

#[derive(Default)]
pub struct Case(pub Vec<u8>);
impl Case {
    pub fn word(&mut self, value: u32) { self.0.extend_from_slice(&value.to_le_bytes()); }
    pub fn long(&mut self, value: u64) { self.0.extend_from_slice(&value.to_le_bytes()); }
    pub fn bytes(&mut self, value: &[u8]) { self.word(value.len() as u32); self.0.extend_from_slice(value); }
}

#[derive(Default)]
pub struct World { pub pages: std::collections::HashMap<usize, Vec<u8>>, patches: Vec<(usize, Vec<u8>)> }
impl World {
    pub fn put(&mut self, at: usize, bytes: &[u8]) {
        let mut same = true;
        for (index, byte) in bytes.iter().enumerate() {
            let address = at + index;
            let page = self.pages.entry(address / 4096).or_insert_with(|| { same = false; vec![0; 4096] });
            same &= page[address % 4096] == *byte;
            page[address % 4096] = *byte;
        }
        if !same { self.patches.push((at, bytes.to_vec())); }
    }
    pub fn u64(&mut self, at: usize, value: u64) { self.put(at, &value.to_le_bytes()); }
    pub fn u32(&mut self, at: usize, value: u32) { self.put(at, &value.to_le_bytes()); }
    pub fn list(&mut self, at: usize, data: usize, count: u32) { self.u64(at, data as u64); self.u32(at + 8, count); self.u32(at + 12, count); }
    pub fn text(&mut self, at: usize, text: &[u8], heap: usize) {
        let mut head = [0; 32];
        if heap == 0 { head[..text.len()].copy_from_slice(text) } else {
            head[..8].copy_from_slice(&(heap as u64).to_le_bytes());
            let mut ended = text.to_vec();
            ended.push(0);
            self.put(heap, &ended);
        }
        head[16..24].copy_from_slice(&(text.len() as u64).to_le_bytes());
        head[24..].copy_from_slice(&(if heap == 0 { 15 } else { 47_u64.max(text.len() as u64) }).to_le_bytes());
        self.put(at, &head);
    }
    pub fn tell(&mut self, case: &mut Case) {
        case.word(self.patches.len() as u32);
        for (at, bytes) in self.patches.drain(..) { case.long(at as u64); case.bytes(&bytes); }
    }
}
impl engine_native_memory::Memory for World {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        let mut done = 0;
        while done < to.len() {
            let at = address.wrapping_add(done);
            let Some(page) = self.pages.get(&(at / 4096)) else { return false };
            let count = (4096 - at % 4096).min(to.len() - done);
            to[done..done + count].copy_from_slice(&page[at % 4096..at % 4096 + count]);
            done += count;
        }
        true
    }
}

pub const BASE: usize = 0x1_4000_0000;
pub fn install(game: &str) -> Result<(), Box<dyn Error>> {
    let bytes = std::fs::read(game)?;
    let build = engine_executable::build::hash_executable(bytes.as_slice())?;
    engine_executable::executable_tables::initialize_executable(std::path::Path::new(game))?;
    engine_sites::install_file(&bytes, &build.sha256, BASE, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let clock = engine_native::cgame_state::PLAY_SESSION_STARTED_AT_RVA;
    assert_eq!(engine_sites::at(BASE, clock), Some(BASE + clock.0));
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["walk", game, trace, captures, seeds, rate, out] => walk::run(game, trace, captures.parse()?, seeds.parse()?, rate.parse()?, out),
        ["made", game, seeds, damaged, rate, case, out] => walk::made(game, seeds.parse()?, damaged.parse()?, rate.parse()?, case, out),
        ["cost", game, case] => cost::run(game, case),
        ["owners", seeds, hours, case, out] => owners::run(seeds.parse()?, hours.parse()?, case, out),
        ["balance", game, seeds, steps, case, out] => balance::run(game, seeds.parse()?, steps.parse()?, case, out),
        ["roster", seeds, case, out] => roster::run(seeds.parse()?, case, out),
        ["commands", game, seeds, steps, case, out] => commands::run(game, seeds.parse()?, steps.parse()?, case, out),
        ["facts", game, seeds, case, out] => facts::run(game, seeds.parse()?, case, out),
        _ => Err("workers walk GAME TRACE CAPTURES SEEDS RATE OUT | made GAME SEEDS DAMAGED RATE CASE OUT | cost GAME CASE | owners SEEDS HOURS CASE OUT | balance GAME SEEDS STEPS CASE OUT | roster SEEDS CASE OUT | commands GAME SEEDS STEPS CASE OUT | facts GAME SEEDS CASE OUT".into()),
    }
}
