use crate::naval_details_fixtures::*;
use engine_native::{ccharacter, ccountry, cfleet, crelation::status as relation, cnaval_combat, cnaval_combatant, creference_registry as registry, cunit, cunit_leader, modifier_definition as md, naval_commander_inputs as commander};
use engine_native_memory::{Memory, memory::SliceMemory};
use engine_native_parts::{cnavy_leader, cunit_leader_skill, cunit_leader_trait, reference_bucket};
use std::cell::RefCell;

const COMBATS: usize = 3;
const DEFINITIONS: usize = 0x4000_0000;
const SUMMARY_KEYS: [u32; 5] = engine_native::naval_combat_summary_inputs::MODIFIER_KEYS;
const DOCTRINE_KEYS: [u32; 3] = [0x301, 0x302, 0x303];

pub struct Random(pub u64);
impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: u64) -> u64 { (self.next() >> 20) % n }
    pub fn one_in(&mut self, n: u64) -> bool { self.below(n) == 0 }
    pub fn pick<T: Copy>(&mut self, of: &[T]) -> T { of[self.below(of.len() as u64) as usize] }
    pub fn raw(&mut self) -> i64 { let value = self.next() as i64; if self.one_in(12) { value } else { value % 60_000 } }
}

#[derive(Clone)]
pub struct Made {
    pub stretches: Vec<(usize, Vec<u8>)>,
    pub kinds: Vec<(Vec<usize>, usize)>,
    pub asked: RefCell<Vec<(usize, usize)>>,
    pub learns: bool,
    pub is_moved: bool,
}
impl Memory for Made {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if self.learns { self.asked.borrow_mut().push((address, to.len())) }
        if self.stretches.iter().any(|(base, bytes)| SliceMemory { base: *base, bytes }.copy(address, to)) { return true }
        let is_program = self.learns && (IMAGE..IMAGE + 0x0400_0000).contains(&address);
        if is_program { to.fill(0) }
        is_program
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}
impl Made {
    fn word(&self, address: usize) -> u64 {
        let mut bytes = [0; 8];
        let (base, all) = self.stretches.iter().find(|(base, bytes)| address >= *base && address + 8 <= base + bytes.len()).expect("a word of the game");
        bytes.copy_from_slice(&all[address - base..address - base + 8]);
        u64::from_le_bytes(bytes)
    }
    fn put(&mut self, address: usize, value: u64) {
        let (base, bytes) = self.stretches.iter_mut().find(|(base, bytes)| address >= *base && address + 8 <= base + bytes.len()).expect("a word of the game");
        bytes[address - *base..address - *base + 8].copy_from_slice(&value.to_le_bytes());
    }
}

struct Builder { f: Fixture, r: Random, next: u64, occupied: Vec<bool>, skills: Vec<usize>, leaders: Vec<usize>, characters: Vec<usize> }
impl Builder {
    fn text(&mut self, at: usize, text: &[u8]) {
        if text.len() <= 15 {
            self.f.put(at, &[0; 16]);
            self.f.inline(at, text);
        } else {
            let heap = self.f.allocate((text.len() + 8) & !7);
            self.f.put(heap, text);
            self.f.u64(at, heap as u64);
            self.f.u64(at + 16, text.len() as u64);
            self.f.u64(at + 24, text.len() as u64 + self.r.below(9));
        }
    }
    fn word(&mut self, stem: &str) -> Vec<u8> {
        let tail = "_a_long_name_of_a_mod".repeat(self.r.below(3) as usize * self.r.below(2) as usize);
        format!("{stem}_{}{tail}", self.r.below(1000)).into_bytes()
    }
    fn table(&mut self, rva: engine_sites::Rva) -> u64 { (IMAGE + rva.0) as u64 }
    fn register(&mut self, kind: u32, pointer: usize) -> u64 {
        loop {
            let handle = (self.next << 32) | u64::from(kind);
            self.next += 1;
            if self.occupied[Fixture::bucket(handle)] { continue }
            self.f.register(SHIP_BUCKETS, handle, pointer, &mut self.occupied);
            return handle;
        }
    }
    fn terms(&mut self, at: usize) {
        let mut some: std::collections::BTreeSet<u32> = (0..self.r.below(4)).map(|_| 1 + self.r.below(900) as u32).collect();
        for key in SUMMARY_KEYS.into_iter().chain(DOCTRINE_KEYS) { if self.r.one_in(4) { some.insert(key); } }
        let data = self.f.allocate(some.len().max(1) * 16);
        self.f.array(at, data, some.len());
        for (entry, key) in some.into_iter().enumerate() {
            self.f.u32(data + entry * 16, key);
            let value = self.r.below(90_000) as i64 - 40_000;
            self.f.u64(data + entry * 16 + 8, value as u64);
        }
    }
    fn words(&mut self, doctrines: usize) -> [usize; 2] {
        let mut names: Vec<Vec<u8>> = vec![Vec::new()];
        for nth in 1..=doctrines { let mut name = self.word("doctrine"); name.extend(format!("_{nth}").bytes()); names.push(name) }
        let lanes: [(&[u8], &[u8]); 2] = [(b"reach_of_", b"_factor"), (b"", b"_strength")];
        let mut dictionary = Vec::new();
        for nth in 1..=doctrines {
            for (prefix, suffix) in lanes {
                if self.r.one_in(4) { continue }
                dictionary.push((names.len() as u32, self.r.pick(&DOCTRINE_KEYS)));
                names.push([prefix, &names[nth], suffix].concat());
            }
        }
        let table = self.f.allocate(names.len() * 32);
        for (nth, name) in names.iter().enumerate() { self.text(table + nth * 32, name) }
        for offset in [4, 12] { self.f.u32(LEXER_AT + offset, names.len() as u32 - 1) }
        self.f.u64(LEXER_AT + 48, table as u64);
        for offset in [56, 60] { self.f.u32(LEXER_AT + offset, names.len() as u32) }
        let head = self.f.pointer(LEXER_AT + 0x48);
        let data = self.f.allocate(dictionary.len() * 0x18);
        let ring: Vec<usize> = std::iter::once(head).chain((0..dictionary.len()).map(|nth| data + nth * 0x18)).collect();
        for (nth, &node) in ring.iter().enumerate() {
            self.f.u64(node, ring[(nth + ring.len() - 1) % ring.len()] as u64);
            self.f.u64(node + 8, ring[(nth + 1) % ring.len()] as u64);
        }
        for (node, (token, key)) in ring[1..].iter().zip(&dictionary) { self.f.u32(node + 0x10, *token); self.f.u32(node + 0x14, *key) }
        lanes.map(|(prefix, suffix)| { let maker = self.f.allocate(0x60); self.text(maker + 0x10, prefix); self.text(maker + 0x30, suffix); maker })
    }
    fn tips(&mut self, at: usize) {
        let capacity = 1 + self.r.below(4) as usize;
        let overflow = 1 + self.r.below(2) as usize;
        let data = self.f.allocate((capacity + overflow + 1) * 0x28);
        let mut count = 0;
        for bucket in 0..capacity + overflow {
            if count == capacity || self.r.below(2) == 0 { continue }
            count += 1;
            self.f.u32(data + bucket * 0x28, 1 + bucket as u32 * 7);
            self.f.put(data + bucket * 0x28 + 4, &[1 + self.r.below(3) as u8]);
            let text = self.word("tip");
            self.text(data + bucket * 0x28 + 8, &text);
        }
        self.f.u64(at, data as u64);
        self.f.u32(at + 8, count as u32);
        self.f.u32(at + 12, capacity as u32);
        self.f.put(at + 16, &[overflow as u8]);
    }
    fn skill(&mut self) -> usize {
        let skill = self.f.allocate(0x1d0);
        self.skills.push(skill);
        let table = self.table(cunit_leader_skill::VTABLE_RVA);
        self.f.u64(skill, table);
        self.f.put(skill + cunit_leader_skill::VALID, &[1]);
        self.f.u32(skill + cunit_leader_skill::LEVEL, 1 + self.r.below(5) as u32);
        self.f.u32(skill + cunit_leader_skill::REQUIRED_EXPERIENCE, self.r.below(9000) as u32);
        self.f.u32(skill + cunit_leader_skill::CATEGORY, 2);
        self.terms(skill + 0x20);
        self.tips(skill + 0x20 + 0x70);
        self.terms(skill + 0xe0);
        skill
    }
    fn trait_of(&mut self) -> usize {
        let at = self.f.allocate(0xa90);
        let table = self.table(cunit_leader_trait::VTABLE_RVA);
        self.f.u64(at, table);
        self.f.u32(at + cunit_leader_trait::TOKEN_ID, 40 + self.r.below(500) as u32);
        let text = self.word("trait");
        self.text(at + cunit_leader_trait::TOKEN, &text);
        self.f.u32(at + cunit_leader_trait::REQUIRED_EXPERIENCE, self.r.below(900) as u32);
        self.f.u32(at + cunit_leader_trait::ORDINAL, self.r.below(90) as u32);
        self.f.u32(at + cunit_leader_trait::KIND, self.r.below(4) as u32);
        self.f.put(at + 0xa74, &[self.r.below(2) as u8]);
        at
    }
    fn admiral(&mut self, traits: &[usize]) -> (usize, u64) {
        let leader = self.f.allocate(0x1100);
        self.leaders.push(leader);
        let table = self.table(cnavy_leader::VTABLE_RVA);
        self.f.u64(leader, table);
        let handle = self.register(cunit_leader::REFERENCE_TYPE, leader);
        self.f.u64(leader + cunit_leader::TYPE, handle);
        self.f.u32(leader + cunit_leader::CATEGORY, 2);
        self.f.u32(leader + 0x120, 1 + self.r.below(COUNTRY_COUNT as u64) as u32);
        for (offset, stem) in [(cunit_leader::NAME, "admiral"), (0x60, "description"), (0xc0, "small"), (0xe0, "large"), (0x100, "army")] {
            let text = self.word(stem);
            self.text(leader + offset, &text);
        }
        for offset in [cunit_leader::SKILL, 0xf70, 0xf80, 0xf90, 0xfa0] {
            let skill = self.skill();
            self.f.u64(leader + offset, skill as u64);
        }
        for (offset, stride) in [(cunit_leader::TRAIT_DATA, 8), (cunit_leader::TIMED_TRAIT_DATA, 16), (cunit_leader::TRAIT_EXPERIENCE_DATA, 16)] {
            let count = self.r.below(4) as usize;
            let data = self.f.allocate((count + 1) * stride);
            self.f.array(leader + offset, data, count);
            for i in 0..count {
                let one = traits[self.r.below(traits.len() as u64) as usize];
                self.f.u64(data + i * stride, one as u64);
                if stride == 16 { let value = self.r.below(4000); self.f.u64(data + i * 16 + 8, value) }
            }
        }
        self.terms(leader + 0x408 + 0x10);
        for (offset, stride) in [(0x130, 0x38), (0x148, 0xd0)] {
            let kinds: Vec<u32> = (0..7).filter(|_| self.r.below(2) == 0).collect();
            let data = self.f.allocate((kinds.len() + 1) * stride);
            self.f.array(leader + offset, data, kinds.len());
            for (i, kind) in kinds.iter().enumerate() {
                self.f.u32(data + i * stride + 8, *kind);
                if stride == 0xd0 { self.terms(data + i * stride + 0x20) } else { for lane in 0x10..0x38 { let value = self.r.below(256) as u8; self.f.put(data + i * stride + lane, &[value]) } }
            }
        }
        self.terms(leader + 0x188 + 0x10);
        for offset in [0x248, 0x260] {
            let data = self.f.allocate(3 * 0x28);
            self.f.array(leader + offset, data, 3);
        }
        let table = self.table(ccharacter::VTABLE_RVA);
        let character = self.f.allocate(0x140);
        self.characters.push(character);
        self.f.u64(character, table);
        let reference = self.register(ccharacter::REFERENCE_TYPE, character);
        self.f.u64(character + ccharacter::TYPE, reference);
        self.f.u32(character + ccharacter::COUNTRY, 1 + self.r.below(9) as u32);
        self.f.u32(character + 0x70, self.r.below(3) as u32);
        if self.r.below(3) == 0 { self.f.u64(character + 0xc8, handle) } else { self.f.u64(character + ccharacter::UNIT_LEADER, leader as u64) }
        let count = self.r.below(4) as usize;
        let data = self.f.allocate((count + 1) * 0x38);
        self.f.array(character + ccharacter::PORTRAIT_DATA, data, count);
        for i in 0..count {
            self.f.u32(data + i * 0x38, i as u32);
            self.f.u32(data + i * 0x38 + 4, self.r.below(3) as u32);
            self.f.put(data + i * 0x38 + 8, &[self.r.below(2) as u8]);
            self.f.u32(data + i * 0x38 + 0xc, self.r.below(5) as u32);
            let text = self.word("portrait");
            self.text(data + i * 0x38 + 0x10, &text);
        }
        if self.r.below(4) != 0 { self.f.u64(leader + cunit_leader::CHARACTER_TYPE, if self.r.below(5) == 0 { reference + (77 << 32) } else { reference }) }
        (leader, reference)
    }
    fn relations(&mut self) {
        for slot in 0..COUNTRY_COUNT {
            let status = self.f.pointer(COUNTRY_BASE + slot * COUNTRY_STRIDE + ccountry::DIPLOMACY_STATUS);
            let relations = self.f.pointer(status + engine_native_parts::cdiplomacy_status_layout::RELATIONS);
            for other in 0..=COUNTRY_COUNT {
                if self.r.one_in(3) { continue }
                let (own, table) = (self.f.allocate(0x210), self.table(relation::VTABLE_RVA));
                self.f.u64(own, table);
                self.f.u64(own + relation::DIPLOMACY_STATUS, status as u64);
                self.terms(own + relation::MODIFIER_ACCUMULATOR);
                self.f.u64(relations + other * 8, own as u64);
            }
        }
    }
    fn classes(&mut self) {
        let (rows, buckets) = (self.f.allocate(3 * 0x110), self.f.allocate(4 * 12));
        self.f.array(TERRAIN + 0x198, rows, 3);
        for i in 0..3 {
            for lane in (0xe8..0x110).step_by(8) { let value = self.r.raw(); self.f.u64(rows + i * 0x110 + lane, value as u64) }
            self.terms(rows + i * 0x110 + 0x38);
            self.f.put(buckets + i * 12, &[i as u8 + 1]);
            self.f.u32(buckets + i * 12 + 4, i as u32 + 1);
            self.f.u32(buckets + i * 12 + 8, i as u32);
        }
        self.f.u64(TERRAIN + 0x1b8, buckets as u64);
        self.f.put(TERRAIN + 0x1c8, &[3]);
    }
    fn objects(&mut self, at: usize, rva: engine_sites::Rva, bytes: usize) -> Vec<usize> {
        let count = self.r.below(4) as usize;
        let data = self.f.allocate((count + 1) * 8);
        self.f.array(at, data, count);
        let table = self.table(rva);
        let made: Vec<usize> = (0..count).map(|_| self.f.allocate(bytes)).collect();
        for (i, &object) in made.iter().enumerate() {
            self.f.u64(data + i * 8, object as u64);
            self.f.u64(object, table);
        }
        made
    }
    fn air_hits(&mut self, at: usize) {
        for hit in self.objects(at, engine_native::naval_combat_air_hit::VTABLE_RVA, 0x18) {
            self.f.u64(hit + 8, VARIANT as u64);
            self.f.u32(hit + 0x10, self.r.below(90) as u32);
            self.f.u32(hit + 0x14, 1 + self.r.below(9) as u32);
        }
    }
    fn naval_hits(&mut self, at: usize) {
        for hit in self.objects(at, engine_native::naval_combat_hit::VTABLE_RVA, 0x50) {
            let text = self.word("target");
            self.text(hit + 0x10, &text);
            for (offset, limit) in [(8, 40), (0x38, 1 << 40), (0x40, 1 << 30)] { let value = self.r.below(limit); self.f.u64(hit + offset, value) }
            self.f.put(hit + 0x30, &[self.r.below(2) as u8]);
            self.f.put(hit + 0x48, &[self.r.below(2) as u8]);
        }
    }
}

pub fn game(seed: u64) -> Made {
    let mut f = live_shape().0.with_doctrines(5 + (seed % 4) as usize * 9).with_locations();
    let rest = f.0.len() % 16;
    f.allocate(16 - rest);
    let used = |f: &Fixture, slot: usize| f.0[SHIP_BUCKETS + slot * reference_bucket::STRIDE + reference_bucket::DISTANCE - STATE] != 0;
    let occupied = (0..=SHIP_MASK).map(|slot| used(&f, slot)).collect();
    let mut b = Builder { f, r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), next: 500_000, occupied, skills: Vec::new(), leaders: Vec::new(), characters: Vec::new() };
    let provinces = b.f.allocate(4 * 8);
    b.f.array(STATE + engine_native::cgame_state::PROVINCES, provinces, 4);
    for combat in 0..COMBATS { b.f.u64(provinces + (combat + 1) * 8, (BODIES_AT + combat * STRIDE + 0xb00) as u64) }
    let weather = b.f.allocate(4 * 0x330);
    b.f.array(WEATHER + 0x370, weather, 4);
    let traits: Vec<usize> = (0..6).map(|_| b.trait_of()).collect();
    let admirals: Vec<(usize, u64)> = (0..7).map(|_| b.admiral(&traits)).collect();
    let skills = b.f.allocate(0x180);
    for category in 0..4 {
        let data = b.f.allocate(8 * 8);
        b.f.array(skills + 0xe8 + category * 0x18, data, 5);
        for level in 0..5 { let skill = b.skill(); b.f.u64(data + level * 8, skill as u64) }
    }
    for slot in 0..COUNTRY_COUNT {
        let task = TASK_BASE + slot * TASK_STRIDE;
        let fleet = b.f.allocate(0x180);
        let table = b.table(cfleet::VTABLE_RVA);
        b.f.u64(fleet, table);
        let pick = b.r.below(admirals.len() as u64 + 2) as usize;
        if let Some(&(leader, _)) = admirals.get(pick) { let handle = b.f.pointer(leader + 8) as u64; b.f.u64(fleet + cfleet::LEADER, handle) }
        if b.r.below(5) != 0 { b.f.u64(task + engine_native::ctask_force::FLEET, fleet as u64) }
        let count = b.r.below(4) as usize;
        let data = b.f.allocate((count + 1) * 8);
        b.f.array(task + 0x728, data, count);
        for i in 0..count {
            let (wrapper, influence) = (b.f.allocate(0x48), b.f.allocate(0x10));
            b.f.u64(data + i * 8, wrapper as u64);
            if b.r.below(4) != 0 { b.f.u64(wrapper + 0x40, influence as u64) }
            let reference = admirals[b.r.below(admirals.len() as u64) as usize].1;
            b.f.u64(influence + 8, reference);
        }
    }
    for combat in 0..COMBATS {
        let body = BODIES_AT + combat * STRIDE;
        for (number, side) in [body + 0x200, body + 0x600].into_iter().enumerate() {
            if b.r.below(4) != 0 { let leader = admirals[b.r.below(admirals.len() as u64) as usize].0; b.f.u64(side + cnaval_combatant::COMMANDER, leader as u64) }
            for plane in 0..2 {
                let plane = body + 0xa000 + (number * 2 + plane) * 0x300;
                b.naval_hits(plane + 0x100);
                b.air_hits(plane + 0x118);
                b.air_hits(plane + 0x130);
            }
        }
        for ordinal in 0..30 {
            let member = body + 0x3000 + ordinal * 0x300;
            let ship = body + 0xc000 + ordinal * 0xa00;
            for (offset, stem) in [(0x48, "ship"), (0x68, "type"), (0x88, "sprite"), (0xa8, "sunk")] { let text = b.word(stem); b.text(member + offset, &text) }
            let count = b.r.below(4) as usize;
            let data = b.f.allocate((count + 1) * engine_native::cfex_damage_entry::STRIDE);
            b.f.array(member + 0x108, data, count);
            let table = b.table(engine_native::cfex_damage_entry::VTABLE_RVA);
            for i in 0..count {
                let entry = data + i * engine_native::cfex_damage_entry::STRIDE;
                b.f.u64(entry, table);
                for offset in [8, 0x10, 0x18] { let value = b.r.below(1 << 30); b.f.u64(entry + offset, value) }
            }
            b.air_hits(member + 0x150);
            b.air_hits(member + 0x168);
            b.naval_hits(member + 0x180);
            let count = b.r.below(3) as usize;
            let data = b.f.allocate((count + 1) * 16);
            b.f.array(ship + 0x918, data, count);
            for i in 0..count {
                let definition = b.f.allocate(0x120);
                b.terms(definition + 0x98);
                b.f.u64(data + i * 16, definition as u64);
                b.f.u32(data + i * 16 + 8, b.r.below(5) as u32);
            }
            b.f.u32(ship + engine_native::cship::SUBUNIT_INDEX, 1 + b.r.below(5) as u32);
            if b.r.below(2) == 0 {
                let data = b.f.allocate(32);
                b.f.array(ship + engine_native::cship::EQUIPMENT_POOL + engine_native::cequipment_variant::pool::ITEMS, data, 1);
                b.f.u64(data, VARIANT as u64);
                b.f.u64(data + 8, 100_000);
            }
        }
        let template = body + 0xd00;
        let count = b.r.below(12) as usize;
        b.f.u32(template + 0x140, count as u32 + 1);
        b.f.u32(template + 0x144, count as u32);
    }
    for slot in 0..COUNTRY_COUNT { b.terms(COUNTRY_BASE + slot * COUNTRY_STRIDE + 0x5b8) }
    b.terms(WEATHER_AT + 0x58);
    b.terms(TERRAIN + 0xb8);
    let generators = b.words(5 + (seed % 4) as usize * 9);
    let sea = b.f.allocate(32);
    for i in 0..4 { let value = b.r.next(); b.f.u64(sea + i * 8, value) }
    b.f.u64(WEATHER_AT + 0x30, sea as u64);
    for combat in 0..COMBATS {
        for plane in 0..4 {
            let at = BODIES_AT + combat * STRIDE + 0xa000 + plane * 0x300;
            let handle = b.f.pointer(b.f.pointer(at + 0x40)) as u64;
            let slot = SHIP_BUCKETS + Fixture::bucket(handle) * reference_bucket::STRIDE + reference_bucket::OBJECT;
            let wing = b.f.pointer(slot) - engine_native_parts::cair_wing_layout::SECONDARY;
            let moved = b.f.allocate(0xb00);
            let old = b.f.0[wing - STATE..wing - STATE + 0x100].to_vec();
            b.f.put(moved, &old);
            b.f.u64(slot, (moved + engine_native_parts::cair_wing_layout::SECONDARY) as u64);
            let count = b.r.below(4) as usize;
            let data = b.f.allocate((count + 1) * 16);
            b.f.array(moved + 0x9f8, data, count);
            for i in 0..count * 2 { let value = b.r.below(1 << 30); b.f.u64(data + i * 8, value) }
        }
    }
    b.relations();
    b.classes();
    let ships = kinds()[5].0.clone();
    for combat in 0..COMBATS { let holder = b.r.below(COUNTRY_COUNT as u64 + 1) as u32; b.f.u32(BODIES_AT + combat * STRIDE + 0xb00 + engine_native::cprovince::CONTROLLER, holder) }
    for slot in 0..COUNTRY_COUNT {
        let task = TASK_BASE + slot * TASK_STRIDE;
        if b.r.one_in(3) { let lender = 1 + b.r.below(COUNTRY_COUNT as u64) as u32; b.f.u32(task + cunit::EXPEDITIONARY_OWNER, lender) }
        let count = b.r.below(4) as usize;
        let data = b.f.allocate((count + 1) * 8);
        b.f.array(task + engine_native::ctask_force::SHIPS, data, count);
        for i in 0..count { let ship = b.r.pick(&ships); b.f.u64(data + i * 8, ship as u64) }
    }
    for &ship in &ships {
        let class = b.r.pick(&[0, 1, 2, 3, 4, u32::MAX, 0x8000_0002]);
        b.f.u32(ship + engine_native::cship::CLASS_DATABASE_ID, class);
        let task = b.f.pointer(ship + engine_native::cship::TASK_FORCE);
        if task == 0 || b.r.one_in(3) { continue }
        let owner = b.f.pointer(task + cunit::ROSTER_OWNER) as u32 as usize;
        let handle = b.f.pointer(ship + engine_native::cship::HANDLE) as u64;
        b.f.u64(COUNTRY_BASE + (owner - 1) * COUNTRY_STRIDE + 0x250, handle);
    }
    let pride = b.f.allocate(0x100);
    let modifier = b.f.allocate(0x100);
    b.f.u64(pride + 0xb0, modifier as u64);
    b.terms(modifier + 0x10);

    let mut globals: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut global = |rva: usize, words: &[u64]| globals.push((IMAGE + rva, words.iter().flat_map(|word| word.to_le_bytes()).collect()));
    global(engine_native::cgame_state::SINGLETON_RVA.0, &[STATE as u64]);
    global(registry::LOW_ROOTS_RVA.0 + 8, &[REFERENCE_TABLE_AT as u64]);
    for kind in [51, 52, engine_native_parts::cair_base_layout::TYPE as usize, engine_native_parts::cair_wing_layout::TYPE as usize, ccharacter::REFERENCE_TYPE as usize] {
        if kind < registry::LOW_ROOT_COUNT as usize { global(registry::LOW_ROOTS_RVA.0 + kind * 8, &[SHIP_TABLE as u64]) }
    }
    global(registry::HIGH_ROOT_RVA.0, &[SHIP_TABLE as u64]);
    global(registry::MID_ROOT_RVA.0, &[SHIP_TABLE as u64]);
    global(md::TABLE_RVA.0, &[DEFINITIONS as u64, 1024 | 1024 << 32]);
    global(md::ELIGIBILITY_CALLBACK_RVA.0, &[if seed % 3 == 0 { 0 } else { (IMAGE + md::ELIGIBILITY_FLAGS_GETTER_RVA.0) as u64 }]);
    global(md::TRADE_FEATURE_FLAGS_RVA.0, &[b.r.next() & 0xffff_ffff]);
    global(commander::SKILL_DATABASE_RVA.0, &[skills as u64]);
    global(commander::LEARNING_THRESHOLD_RVA.0, &[b.r.below(5_000_000)]);
    global(0x033d_e590, &[pride as u64]);
    for rva in [0x033d_fa90, 0x033d_fb30] { let value = b.r.below(500_000); global(rva, &[value]) }
    let lexer: Vec<u64> = (0..8).map(|i| b.f.pointer(LEXER_AT + i * 8) as u64).collect();
    global(engine_native::cpdx_lexer::INITIALIZED_RVA.0, &lexer);
    let dictionary = b.f.pointer(LEXER_AT + 0x48) as u64;
    global(0x0343_9158, &[generators[0] as u64]);
    global(0x0343_9150, &[generators[1] as u64]);
    global(0x030f_eba8, &[dictionary]);
    let mut definitions = vec![0; 1024 * md::STRIDE];
    for key in 0..1024 {
        let bits = [0, 0x10, 0x20, 1, 0x8000_0000, b.r.next() as u32 & 0xffff][b.r.below(6) as usize];
        for (offset, value) in [(md::FLAGS, bits), (md::CATEGORY_MASK, b.r.next() as u32 & 0xff), (md::FEATURE_SELECTOR, b.r.below(5) as u32)] {
            definitions[key * md::STRIDE + offset..key * md::STRIDE + offset + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    let flags = b.r.next();
    b.f.u64(VARIANT + engine_native::cequipment_variant::CLASSIFIER_FLAGS, flags);
    let _ = (cunit::HANDLE, cnaval_combat::HANDLE);
    let mut all = kinds();
    let bases: Vec<usize> = all[5].0.iter().map(|ship| b.f.pointer(ship + engine_native::cship::CARRIER_AIR_BASE)).filter(|&at| at != 0).collect();
    all.extend([
        (std::mem::take(&mut b.leaders), 0x1100), (std::mem::take(&mut b.characters), 0x140), (std::mem::take(&mut b.skills), 0x1d0),
        (bases.clone(), 0x90), (bases.iter().map(|base| base + 0x200).collect(), 0x100), ((0..4).map(|i| weather + i * 0x330).collect(), 0x330),
    ]);
    let mut stretches = vec![(STATE, b.f.0), (DEFINITIONS, definitions)];
    stretches.extend(globals);
    Made { stretches, kinds: all, asked: RefCell::default(), learns: false, is_moved: false }
}
const BODIES_AT: usize = 0x10_0000;
const REFERENCE_TABLE_AT: usize = 0xf000;
const WEATHER_AT: usize = 0xd000;
const LEXER_AT: usize = 0xe_8000;

fn kinds() -> Vec<(Vec<usize>, usize)> {
    let battles = || (0..COMBATS).map(|i| BODIES_AT + i * STRIDE);
    vec![
        (battles().collect(), 0x200),
        (battles().flat_map(|body| [body + 0x200, body + 0x600]).collect(), 0x390),
        (battles().map(|body| body + 0xb00).collect(), 0x100),
        (battles().flat_map(|body| (0..30).map(move |i| body + 0x3000 + i * 0x300)).collect(), 0x300),
        (battles().flat_map(|body| (0..4).map(move |i| body + 0xa000 + i * 0x300)).collect(), 0x300),
        (battles().flat_map(|body| (0..30).map(move |i| body + 0xc000 + i * 0xa00)).collect(), 0xa00),
        ((0..COUNTRY_COUNT).map(|i| TASK_BASE + i * TASK_STRIDE).collect(), 0x900),
        (vec![VARIANT], 0x300),
        (vec![CONVOY], 0x40),
        (vec![TERRAIN], 0x200),
    ]
}

fn number(r: &mut Random) -> u64 {
    match r.below(5) {
        0 => r.below(9),
        1 => r.below(1 << 20) | r.below(1 << 20) << 32,
        2 => r.below(1 << 44),
        3 => (r.below(1 << 30) as i64).wrapping_neg() as u64,
        _ => r.below(200) | r.below(200) << 32,
    }
}

fn one_more(word: u64) -> u64 { u64::from((word as u32).wrapping_add(1)) | u64::from(((word >> 32) as u32).wrapping_add(1)) << 32 }

pub fn filled(base: &Made, seed: u64, read: impl Fn(&Made)) -> Made {
    let places = |made: &Made| { read(made); made.asked.take() };
    let mut r = Random(seed.wrapping_mul(0x5851_f42d_4c95_7f2d) | 1);
    let mut whole = base.clone();
    whole.learns = true;
    let expected = places(&whole);
    let asked: std::collections::BTreeSet<usize> = expected.iter().flat_map(|&(at, len)| (at / 8..=(at + len.max(1) - 1) / 8).map(|word| word * 8)).collect();
    for (objects, bytes) in base.kinds.clone() {
        for offset in (0..bytes).step_by(8) {
            if !objects.iter().any(|at| asked.contains(&(at + offset))) { continue }
            for keep in [0, 0xffff_ffff, !0xffff_ffff] {
                let before: Vec<u64> = objects.iter().map(|at| whole.word(at + offset)).collect();
                let wanted: Vec<u64> = before.iter().map(|old| old & keep | number(&mut r) & !keep).collect();
                for (&at, &old) in objects.iter().zip(&before) { whole.put(at + offset, old & keep | one_more(old) & !keep) }
                if places(&whole) == expected {
                    for (&at, &value) in objects.iter().zip(&wanted) { whole.put(at + offset, value) }
                    if places(&whole) == expected { break }
                }
                for (&at, &old) in objects.iter().zip(&before) { whole.put(at + offset, old) }
            }
        }
    }
    whole.learns = false;
    whole
}

pub fn settled(mut made: Made) -> Made {
    let words: std::collections::BTreeSet<usize> = made.asked.borrow().iter().filter(|&&(at, len)| (IMAGE..IMAGE + 0x0400_0000).contains(&at) && len <= 8).map(|&(at, _)| at / 8 * 8).collect();
    for word in words {
        if !made.stretches.iter().any(|(base, bytes)| word + 8 > *base && word < base + bytes.len()) { made.stretches.push((word, vec![0; 8])) }
    }
    made.learns = false;
    made.asked.borrow_mut().clear();
    made
}

pub fn moved(mut made: Made) -> Made {
    let (ships, variant) = (made.kinds[5].0.clone(), VARIANT + engine_native::cequipment_variant::CLASSIFIER_FLAGS);
    let of = |rva: engine_sites::Rva| {
        let (base, bytes) = &made.stretches[0];
        bytes.chunks_exact(8).enumerate().filter(|(_, word)| u64::from_le_bytes((*word).try_into().unwrap()) == (IMAGE + rva.0) as u64).map(|(nth, _)| base + nth * 8).collect::<Vec<_>>()
    };
    let (wings, definitions) = (of(engine_native_parts::cair_wing_layout::VTABLE_RVA), of(engine_native::csub_unit_definition::VTABLE_RVA));
    assert!(ships.len() == COMBATS * 30 && !wings.is_empty() && !definitions.is_empty());
    let mut slide = |objects: &[usize], from: usize, end: usize, gap: u64| for &at in objects {
        for offset in (from..end).step_by(8).rev() { let value = made.word(at + offset); made.put(at + offset + 8, value) }
        made.put(at + from, gap);
    };
    slide(&ships, 0x318, 0x9f8, 7_777);
    slide(&wings, 0x9f8, 0xa08, 0);
    slide(&definitions, 0x588, 0x5b0, 0x0000_0033_0000_0044);
    slide(&[variant], 0, 8, 0x55);
    made.is_moved = true;
    made
}

pub fn write(made: &Made, out: &mut Vec<u8>) {
    out.extend_from_slice(&u64::from(made.is_moved).to_le_bytes());
    out.extend_from_slice(&(made.stretches.len() as u64).to_le_bytes());
    for (base, bytes) in &made.stretches {
        out.extend_from_slice(&(*base as u64).to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(bytes);
    }
}
