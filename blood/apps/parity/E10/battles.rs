use crate::{made::{self, Made, Random}, naval_details_fixtures::{Fixture, IMAGE, SHIP_BUCKETS, SHIP_TABLE, STATE, STRIDE}};
use engine_native::{cgame_state, cnaval_combat, creference_registry as registry};
use engine_naval_history::{cnaval_combat_result_side, cnaval_combat_results as results};
use engine_sites::Rva;

const BODIES: usize = 0x10_0000;
const TRANSFER: u64 = 86;
const TRANSFER_TABLE: Rva = Rva(0x029e_a3a0);
const INVALID: u64 = 0xffff_ffff << 32;

struct Dress { made: Made, r: Random, next: u64 }
impl Dress {
    fn bytes(&mut self) -> &mut Vec<u8> { &mut self.made.stretches[0].1 }
    fn put(&mut self, at: usize, bytes: &[u8]) { self.bytes()[at - STATE..at - STATE + bytes.len()].copy_from_slice(bytes) }
    fn u64(&mut self, at: usize, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn u32(&mut self, at: usize, value: u32) { self.put(at, &value.to_le_bytes()) }
    fn u8(&mut self, at: usize, value: u8) { self.put(at, &[value]) }
    fn word(&mut self, at: usize) -> u64 { let at = at - STATE; u64::from_le_bytes(self.bytes()[at..at + 8].try_into().unwrap()) }
    fn room(&mut self, len: usize) -> usize { let own = self.bytes(); let at = (own.len() + 63) & !15; own.resize(at + len, 0); STATE + at }
    fn object(&mut self, len: usize, table: Rva) -> usize { let at = self.room(len); self.u64(at, (IMAGE + table.0) as u64); at }
    fn list(&mut self, at: usize, values: &[u64]) {
        let data = self.room(values.len() * 8 + 8);
        for (i, value) in values.iter().enumerate() { self.u64(data + i * 8, *value) }
        self.u64(at, data as u64); self.u32(at + 8, values.len() as u32 + 1); self.u32(at + 12, values.len() as u32);
    }
    fn enter(&mut self, handle: u64, object: usize) -> bool {
        let cell = SHIP_BUCKETS + Fixture::bucket(handle) * 24;
        let place = cell + 4 - STATE;
        if self.bytes()[place] != 0 { return false }
        self.u8(cell + 4, 1); self.u64(cell + 8, handle); self.u64(cell + 16, object as u64);
        true
    }
    fn named(&mut self, kind: u64, object: usize) -> u64 { loop { self.next += 1; let handle = self.next << 32 | kind; if self.enter(handle, object) { return handle } } }
    fn root(&mut self, kind: u64) {
        let at = IMAGE + if kind < 100 { registry::LOW_ROOTS_RVA.0 + kind as usize * 8 } else { registry::MID_ROOT_RVA.0 };
        if !self.made.stretches.iter().any(|(base, bytes)| at >= *base && at + 8 <= base + bytes.len()) { self.made.stretches.push((at, (SHIP_TABLE as u64).to_le_bytes().to_vec())) }
    }
}

pub fn game(seed: u64) -> Made {
    let mut d = Dress { made: made::game(seed), r: Random(seed.wrapping_mul(0x5851_f42d_4c95_7f2d) | 1), next: 900_000 };
    let hour = 60_000_000 + d.r.below(1000) as u32;
    d.u32(STATE + cgame_state::CURRENT_HOUR, hour);
    d.root(TRANSFER);
    let units: Vec<u64> = (0..6).map(|nth| { let unit = if nth == 5 { 0x10 } else { d.room(0x40) }; d.named(TRANSFER, unit) }).collect();
    let transfers: Vec<u64> = (0..5).map(|_| {
        let at = d.object(0xa0, TRANSFER_TABLE);
        let handle = d.named(TRANSFER, at);
        let own: Vec<u64> = (0..d.r.below(5)).map(|_| match d.r.below(6) { 0 => 0, 1 => 777 << 32 | TRANSFER, _ => d.r.pick(&units) }).collect();
        d.u64(at + 8, handle); d.list(at + 0x38, &own);
        handle
    }).collect();
    for battle in 0..3 {
        let body = BODIES + battle * STRIDE;
        let handle = d.word(body + cnaval_combat::HANDLE);
        d.root(handle & 0xffff_ffff);
        d.enter(handle, body);
        let own: Vec<u64> = (0..d.r.below(4)).map(|_| match d.r.below(6) { 0 => 0, 1 => 778 << 32 | TRANSFER, _ => d.r.pick(&transfers) }).collect();
        d.list(body + 0xf0, &own);
        let flags = d.r.next();
        d.u8(body + 0x20, u8::from(flags & 7 != 0)); d.u8(body + 0x10c, (flags >> 3) as u8 & 1); d.u8(body + 0x10d, (flags >> 4) as u8 & 1);
    }
    let own: Vec<u64> = (0..4).map(|nth| {
        let at = d.object(0x168, results::VTABLE_RVA);
        let handle = if nth == 3 { INVALID } else { (5000 + nth) << 32 | 97 };
        let (kept, late) = (u8::from(d.r.below(5) != 0), u32::from(d.r.below(5) == 0));
        d.u64(at + 8, handle); d.u8(at + 0x10, kept); d.u32(at + results::RESULT_HOUR, hour.wrapping_add(late));
        let spare = d.object(0x180, cnaval_combat::VTABLE_RVA);
        let flags = d.r.next();
        d.u64(spare + cnaval_combat::HANDLE, INVALID); d.u8(spare + cnaval_combat::RESULT_FLAG_A, flags as u8 & 1); d.u8(spare + cnaval_combat::RESULT_FLAG_B, (flags >> 1) as u8 & 1); d.u64(at + 0x160, spare as u64);
        for side in [results::FIRST_SIDE, results::SECOND_SIDE] { d.u64(at + side, (IMAGE + cnaval_combat_result_side::VTABLE_RVA.0) as u64) }
        at as u64
    }).collect();
    d.list(STATE + 0x5c0, &own);
    d.made.stretches.retain(|(base, _)| *base != IMAGE + registry::INVALID_REFERENCE_RVA.0);
    d.made.stretches.push((IMAGE + registry::INVALID_REFERENCE_RVA.0, INVALID.to_le_bytes().to_vec()));
    d.made
}
