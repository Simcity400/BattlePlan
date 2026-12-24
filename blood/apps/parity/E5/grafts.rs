use super::*;
use crate::made::Random;
use engine_executable::modifier_keys as keys;
use engine_native::{ccharacter, ccountry_intel, cdiplomacy_status, cequipment_variant, cgame_state, cland_combat, cland_combatant, creference_registry as registry, crelation::status as relation, cstrategic_region, cunit_leader, equipment_variant_identity, modifier_definition as md};
use engine_native_parts::{cdiplomacy_status_layout as diplomacy, cland_border_war_combat as border, cland_border_war_combatant, cnavy_leader, cstatic_modifier, cterrain_type};
use engine_sites::{Rva, after_strength};
use std::collections::{BTreeMap, BTreeSet};

const AREA: std::ops::Range<usize> = 0x5000_0000_0000..0x5100_0000_0000;
const KEYS: [u32; 16] = [
    keys::NAVAL_SPEED_FACTOR, keys::NAVAL_RANGE, keys::NAVAL_RANGE_FACTOR, keys::NAVY_WEATHER_PENALTY, keys::UNDERWAY_REPLENISHMENT_RANGE_FACTOR, keys::SPOTTING_CHANCE_AGAINST,
    keys::NAVAL_MINES_EFFECT_REDUCTION, keys::NAVY_ORG, keys::NAVY_ORG_FACTOR, keys::MAX_ORGANISATION, keys::NAVAL_CRITICAL_EFFECT_FACTOR, 0x300,
    DOCTRINE_KEYS[0], DOCTRINE_KEYS[1], DOCTRINE_KEYS[2], DOCTRINE_KEYS[3],
];
const DOCTRINE_KEYS: [u32; 4] = [0x301, 0x302, 0x303, 0x304];
const DOCTRINES: usize = 8;
const BATTLE: u64 = 98;
const FIXED_MODIFIERS: Rva = Rva(0x033d_e590);
const NAVAL_BODY: Rva = Rva(0x02a5_6e70);
const NUMBERS: [(Rva, i64, i64); 8] = [
    (transports::BASE_SPEED_RVA, 50_000, 300_000), (Rva(0x033e_1d68), 0, 150_000), (Rva(0x033e_1000), 0, 40_000), (Rva(0x033e_1088), 30_000, 100_000), (Rva(0x033e_2200), 0, 90_000),
    (Rva(0x033d_f978), -100_000, 0), (Rva(0x033d_fa08), -100_000, 0), (Rva(0x033d_fbc0), 0, 200_000),
];

pub struct Grafted<'a, M> { inner: &'a M, objects: Vec<(usize, Vec<u8>)>, changed: BTreeMap<usize, u8>, gone: BTreeSet<usize>, losses: Vec<(usize, Option<u64>)> }
impl<M: Memory> Memory for Grafted<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let Some(end) = address.checked_add(to.len()) else { return false };
        if self.gone.range(address / 8..=(end - 1) / 8).next().is_some() { return false }
        if AREA.contains(&address) {
            let nth = self.objects.partition_point(|object| object.0 <= address);
            let Some((start, bytes)) = nth.checked_sub(1).map(|nth| &self.objects[nth]) else { return false };
            let Some(part) = bytes.get(address - start..end - start) else { return false };
            to.copy_from_slice(part);
            return true;
        }
        if !self.inner.copy(address, to) && self.changed.range(address..end).count() != to.len() { return false }
        for (at, value) in self.changed.range(address..end) { to[at - address] = *value }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

impl<M> Grafted<'_, M> {
    pub fn lose(&mut self) {
        for (at, value) in std::mem::take(&mut self.losses) {
            match value {
                Some(value) => self.changed.extend(value.to_le_bytes().into_iter().enumerate().map(|(i, byte)| (at + i, byte))),
                None => { self.gone.insert(at / 8); }
            }
        }
    }
}

struct Graft<'a, M> { memory: Grafted<'a, M>, base: usize, r: Random, battles: Vec<(u64, usize)>, characters: Vec<(u64, usize)> }

pub fn graft<M: Memory>(inner: &M, base: usize, state: usize, seed: u64) -> Grafted<'_, M> {
    let mut g = Graft { memory: Grafted { inner, objects: Vec::new(), changed: BTreeMap::new(), gone: BTreeSet::new(), losses: Vec::new() }, base, r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), battles: Vec::new(), characters: Vec::new() };
    let countries = ccountry::Reader::new(inner, base, state).expect("the recorded run has countries");
    let known: Vec<Country> = (1..countries.count()).filter_map(|slot| countries.at(slot).ok().flatten()).collect();
    let mut owners = Vec::new();
    let (mut fleets, mut tasks) = (Vec::new(), Vec::new());
    for &country in &known {
        let own = g.read_list(country.pointer + ccountry::FLEETS);
        if !own.is_empty() { owners.push(country) }
        for &fleet in &own { tasks.extend(g.read_list(fleet + cfleet::TASK_FORCES)) }
        fleets.extend(own);
    }
    let ships: Vec<usize> = tasks.iter().flat_map(|task| g.read_list(task + ctask_force::SHIPS)).collect();
    let places: Vec<usize> = tasks.iter().map(|task| g.read(task + cunit::LOCATION)).filter(|&place| place != 0).collect::<BTreeSet<_>>().into_iter().collect();
    let handles: Vec<u64> = tasks.iter().map(|task| g.read(task + cunit::HANDLE) as u64).collect();
    let admirals = g.admirals(&fleets);
    let characters = g.officers(&admirals);
    g.program();
    let holders: Vec<Country> = (0..6).map(|_| g.r.pick(&owners)).collect();
    for &place in &places { let holder = if g.r.one_in(9) { 0 } else { g.r.pick(&holders).id }; g.u32(place + cprovince::CONTROLLER, holder) }
    g.countries(state, &owners, &holders);
    let classes: Vec<u32> = ships.iter().map(|ship| g.number(ship + cship::CLASS_DATABASE_ID)).collect::<BTreeSet<_>>().into_iter().collect();
    g.terrains(&places, &classes);
    for &task in &tasks { g.task(task, &places, &owners, &characters, &handles) }
    g.words();
    for &task in &tasks { if g.r.one_in(2) { g.doctrines(task) } }
    let areas: Vec<usize> = places.iter().map(|place| g.read(place + cprovince::STRATEGIC_REGION)).filter(|&area| area != 0).collect();
    for &task in &tasks { g.counter(task, &places, &areas, &handles) }
    let designs = g.designs();
    for &ship in &ships { g.ship(ship, &designs) }
    g.prides(&owners);
    g.weather(state, &places);
    g.kinds_of(&admirals, &ships);
    g.loss(&fleets, seed);
    let (battles, officers) = (std::mem::take(&mut g.battles), std::mem::take(&mut g.characters));
    g.register(BATTLE, &battles);
    g.register(ccharacter::REFERENCE_TYPE.into(), &officers);
    g.memory
}

impl<M: Memory> Graft<'_, M> {
    fn room(&mut self, len: usize) -> usize {
        let at = self.memory.objects.last().map_or(AREA.start, |(at, bytes)| (at + bytes.len() + 127) & !63);
        self.memory.objects.push((at, vec![0; len]));
        at
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        if AREA.contains(&at) {
            let nth = self.memory.objects.partition_point(|object| object.0 <= at) - 1;
            let (start, own) = &mut self.memory.objects[nth];
            own[at - *start..at - *start + bytes.len()].copy_from_slice(bytes);
        } else { self.memory.changed.extend(bytes.iter().enumerate().map(|(i, byte)| (at + i, *byte))) }
    }
    fn u8(&mut self, at: usize, value: u8) { self.put(at, &[value]) }
    fn u32(&mut self, at: usize, value: u32) { self.put(at, &value.to_le_bytes()) }
    fn u64(&mut self, at: usize, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn raw(&mut self, at: usize) { let value = self.r.raw(); self.u64(at, value as u64) }
    fn site(&self, rva: Rva) -> usize { engine_sites::at(self.base, rva).expect("a place of the program") }
    fn object(&mut self, len: usize, table: Rva) -> usize { let at = self.room(len); let table = self.site(table); self.u64(at, table as u64); at }
    fn list(&mut self, at: usize, count: usize, stride: usize) -> usize {
        let data = self.room(count.max(1) * stride);
        self.u64(at, data as u64); self.u32(at + 8, count as u32 + 1); self.u32(at + 12, count as u32);
        data
    }
    fn longs(&mut self, at: usize, values: &[u64]) { let data = self.list(at, values.len(), 8); for (i, value) in values.iter().enumerate() { self.u64(data + i * 8, *value) } }
    fn modifiers(&mut self, at: usize) {
        let mut some: Vec<u32> = KEYS.into_iter().filter(|_| self.r.one_in(2)).collect();
        some.sort_unstable();
        let data = self.list(at, some.len(), 16);
        for (i, key) in some.iter().enumerate() { self.u32(data + i * 16, *key); self.raw(data + i * 16 + 8) }
    }
    fn text(&mut self, at: usize) {
        let len = self.r.pick(&[0, 3, 15, 16, 40]);
        let bytes: Vec<u8> = (0..len).map(|_| self.r.below(256) as u8).collect();
        self.name(at, &bytes);
    }
    fn name(&mut self, at: usize, bytes: &[u8]) {
        let from = if bytes.len() > 15 { let far = self.room(bytes.len() + 1); self.u64(at, far as u64); far } else { at };
        self.put(from, bytes);
        self.put(from + bytes.len(), &[0]);
        self.u64(at + 16, bytes.len() as u64); self.u64(at + 24, bytes.len().max(15) as u64);
    }
    fn read(&self, at: usize) -> usize { engine_native_memory::read::<u64>(&self.memory, at).unwrap_or(0) as usize }
    fn number(&self, at: usize) -> u32 { engine_native_memory::read::<u32>(&self.memory, at).expect("a number of the recorded run") }
    fn read_list(&self, at: usize) -> Vec<usize> {
        let Some(list) = Array::read(&self.memory, at, 8) else { return Vec::new() };
        (0..list.count).filter_map(|i| list.element(i, 8)).map(|at| self.read(at)).filter(|&object| object != 0).collect()
    }

    fn admirals(&mut self, fleets: &[usize]) -> Vec<(u64, usize)> {
        let mut admirals = Vec::new();
        for &fleet in fleets {
            let handle = self.read(fleet + cfleet::LEADER) as u64;
            let Ok(Some(leader)) = registry::resolve(self.memory.inner, self.base, handle) else { continue };
            admirals.push((handle, leader));
            if self.r.one_in(2) { self.modifiers(leader + 0x418) }
            if self.r.one_in(4) {
                let count = self.r.below(4) as usize;
                let kinds = self.list(leader + 0x148, count, 0xd0);
                for i in 0..count { let kind = self.r.below(40) as u32; self.u32(kinds + i * 0xd0 + 8, kind); self.modifiers(kinds + i * 0xd0 + 0x20) }
            }
        }
        admirals
    }

    fn officers(&mut self, admirals: &[(u64, usize)]) -> Vec<u64> {
        let mut references = Vec::new();
        for nth in 1..=8 + self.r.below(8) {
            let reference = nth << 32 | u64::from(ccharacter::REFERENCE_TYPE);
            references.push(reference);
            if self.r.one_in(12) { continue }
            let character = self.object(0x200, ccharacter::VTABLE_RVA);
            let own = if self.r.one_in(20) { reference + 1 } else { reference };
            self.u64(character + ccharacter::TYPE, own);
            self.characters.push((reference, character));
            if self.r.one_in(12) { continue }
            let leader = if self.r.one_in(4) && !admirals.is_empty() {
                let (handle, leader) = self.r.pick(admirals);
                self.u64(character + 0xc8, handle);
                leader
            } else {
                let leader = self.object(0x1000, cnavy_leader::VTABLE_RVA);
                self.u64(character + ccharacter::UNIT_LEADER, leader as u64);
                leader
            };
            let kind = if self.r.one_in(8) { 1 } else { 2 };
            self.u32(leader + cunit_leader::CATEGORY, kind);
            for offset in [0xf70, 0xf80, 0xfa0, 0xf90] { let source = self.room(0x100); self.modifiers(source + 0xe0); self.u64(leader + offset, source as u64) }
        }
        references
    }

    fn program(&mut self) {
        for (rva, least, most) in NUMBERS { let at = self.site(rva); let value = least + self.r.below((most - least) as u64) as i64; self.u64(at, value as u64) }
        let at = self.site(md::TRADE_FEATURE_FLAGS_RVA);
        let spoiled = self.r.below(12);
        let flags = if spoiled == 0 { self.r.next() as u32 & !(1 << 4) } else { self.r.next() as u32 | 1 << 4 };
        self.u32(at, flags);
        let table = self.read(self.site(md::TABLE_RVA));
        for key in KEYS {
            let row = table + key as usize * md::STRIDE;
            let (mut flags, category, mut selector) = (self.r.pick(&[0, 0, 0x10, 0x20, 1, 0x8000_0000]), u32::from(key != keys::NAVAL_SPEED_FACTOR || spoiled != 1), if self.r.one_in(3) { self.r.below(8) as u32 } else { 0 });
            if key == keys::NAVAL_SPEED_FACTOR && spoiled > 3 { flags &= !0x10; selector = 0 }
            self.u32(row + md::FLAGS, flags); self.u32(row + md::CATEGORY_MASK, category); self.u32(row + md::FEATURE_SELECTOR, selector);
        }
        let root = self.site(FIXED_MODIFIERS);
        let mut fixed = self.read(root);
        if fixed == 0 { fixed = self.room(0x100); self.u64(root, fixed as u64) }
        let threat = self.object(0x200, cstatic_modifier::VTABLE_RVA);
        let slows = self.list(threat + 0x10, 1, 16);
        let value = self.r.below(120_000) as i64 - 100_000;
        self.u32(slows, keys::NAVAL_SPEED_FACTOR); self.u64(slows + 8, value as u64);
        self.u64(fixed + 0xf8, if spoiled == 2 { 0 } else { threat as u64 });
    }

    fn countries(&mut self, state: usize, owners: &[Country], holders: &[Country]) {
        let regions = Array::read(&self.memory, state + cgame_state::STRATEGIC_REGIONS, 8).map_or(0, |list| list.count as usize);
        let slots = |of: &[Country]| of.iter().map(|country| country.canonical_slot as usize).max().unwrap_or(0) + 1;
        let (all, held) = (slots(owners), slots(holders));
        for country in owners {
            let at = country.pointer;
            let status = self.object(0x3c0, diplomacy::VTABLE_RVA);
            self.u64(at + ccountry::DIPLOMACY_STATUS, status as u64); self.u64(status + 0x2d0, at as u64);
            let capitulated = u8::from(self.r.one_in(8));
            self.u8(status + cdiplomacy_status::CAPITULATED, capitulated);
            let count = self.r.below(5) as usize;
            let enemies = self.list(status + diplomacy::ENEMY_COUNTRIES, count, 4);
            for i in 0..count { let enemy = self.r.pick(owners).id; self.u32(enemies + i * 4, enemy) }
            let relations = self.list(status + diplomacy::RELATIONS, held, 8);
            for holder in holders {
                if self.r.one_in(12) { continue }
                let own = self.object(0x210, relation::VTABLE_RVA);
                self.u32(own + relation::TARGET_COUNTRY, holder.id); self.u64(own + relation::DIPLOMACY_STATUS, status as u64); self.modifiers(own + relation::MODIFIER_ACCUMULATOR);
                self.u64(relations + holder.canonical_slot as usize * 8, own as u64);
            }
            let intel = self.object(0x100, ccountry_intel::VTABLE_RVA);
            let owner = if self.r.one_in(12) { 0 } else { country.id };
            self.u32(intel + 8, owner); self.u64(at + ccountry::INTEL_TABLE, intel as u64);
            let some = if self.r.one_in(4) { all / 2 } else { all };
            let rows = self.list(intel + 0x10, some, 0x20);
            for i in 0..some { let value = self.r.below(100_000); self.u64(rows + i * 0x20 + 0x10, value) }
            let networks = self.r.below(6) as u32;
            self.u32(at + ccountry::FOG_NETWORK_TABLE_COUNT, networks);
            if self.r.one_in(3) { self.modifiers(at + 0x5b8) }
            let Ok(navy) = cstrategic_navy_manager::navy(self.memory.inner, self.base, state, *country) else { continue };
            let strengths: Vec<u64> = (0..regions).map(|_| if self.r.one_in(3) { 0 } else { self.r.below(60_000).wrapping_sub(5_000) }).collect();
            self.longs(navy + cstrategic_navy::REGIONAL_OPERANDS, &strengths);
            let (modes, missions) = (self.list(navy + cstrategic_navy::ACCESS_MODES, regions, 1), self.r.below(9) as usize);
            for i in 0..regions { let mode = self.r.pick(&[0, 0, 0, 0, 1, 2, 3, 255]); self.u8(modes + i, mode) }
            let convoys = self.list(navy + 0x98, regions / 2, cstrategic_navy::REGIONAL_CONVOYS_STRIDE);
            for i in 0..regions / 2 { self.raw(convoys + i * cstrategic_navy::REGIONAL_CONVOYS_STRIDE + cstrategic_navy::REGIONAL_CONVOY_EFFICIENCY) }
            self.list(navy + cstrategic_navy::REGISTERED_MISSIONS, missions, 8);
        }
    }

    fn terrains(&mut self, places: &[usize], classes: &[u32]) {
        for &place in places {
            if self.r.one_in(3) { continue }
            let template = self.read(self.read(place + cprovince::STRATEGIC_REGION) + cstrategic_region::TEMPLATE);
            if template == 0 { continue }
            let land = self.object(0x1e0, cterrain_type::VTABLE_RVA);
            self.u64(template + 0x130, land as u64);
            self.u8(land + 0x10, 1); self.u64(land + 0x30, 15);
            self.modifiers(land + 0xb8);
            let mut some = classes.to_vec();
            some.retain(|_| !self.r.one_in(3));
            some.truncate(200);
            let rows = self.list(land + 0x198, some.len(), 0x110);
            let buckets = self.room((some.len() + 1) * 12);
            for (i, class) in some.iter().enumerate() {
                self.modifiers(rows + i * 0x110 + 0x38);
                self.u8(buckets + i * 12, i as u8 + 1); self.u32(buckets + i * 12 + 4, *class); self.u32(buckets + i * 12 + 8, i as u32);
            }
            self.u64(land + 0x1b8, buckets as u64); self.u8(land + 0x1c8, some.len() as u8);
        }
    }

    fn task(&mut self, at: usize, places: &[usize], owners: &[Country], characters: &[u64], handles: &[u64]) {
        if self.r.one_in(3) {
            let officers: Vec<u64> = (0..1 + self.r.below(3)).map(|_| {
                let (officer, influence) = (self.room(0x48), self.room(0x10));
                let character = self.r.pick(characters);
                if !self.r.one_in(8) { self.u64(officer + 0x40, influence as u64) }
                self.u64(influence + 8, character);
                officer as u64
            }).collect();
            self.longs(at + 0x728, &officers);
        }
        if self.r.one_in(2) { let (usage, fuel) = (self.r.below(400_000), self.r.below(400_000)); self.u64(at + 0x500, usage); self.u64(at + 0x4f8, fuel) }
        if self.r.one_in(3) { self.modifiers(at + 0x668) }
        if self.r.one_in(4) { let place = self.r.pick(places); self.u64(at + cunit::LOCATION, place as u64) }
        if self.r.one_in(4) {
            let (days, convoys, lender) = (self.r.below(9) as u32, self.r.below(9) as u32, self.r.pick(owners).id);
            self.u8(at + 0x468, 1); self.u32(at + 0x478, days.wrapping_sub(2)); self.u32(at + 0x47c, convoys); self.u32(at + cunit::EXPEDITIONARY_OWNER, lender);
        }
        match self.r.below(4) {
            0 => { let battles: Vec<u64> = (0..1 + self.r.below(3)).map(|_| self.battle(places, owners) as u64).collect(); self.longs(at + cunit::COMBAT_REFERENCE_DATA, &battles) }
            1 | 2 => {
                let target = match self.r.below(4) { 0 => 0, 1 => 77 << 32 | 61, _ => self.r.pick(handles) };
                self.u32(at + ctask_force::MISSION, 2); self.u32(at + 0x4b8, 0); self.u32(at + cunit::COMBAT_REFERENCE_COUNT, 0); self.u64(at + 0x400, target);
                let searchers: Vec<u64> = (0..self.r.below(4)).map(|_| if self.r.one_in(6) { 0 } else { self.r.pick(handles) }).collect();
                self.longs(at + 0x610, &searchers);
                let count = self.r.below(4) as usize;
                let names = self.list(at + 0x740, count, 32);
                for i in 0..count { self.text(names + i * 32) }
            }
            _ => {}
        }
    }

    fn battle(&mut self, places: &[usize], owners: &[Country]) -> usize {
        let (table, body, side_table) = self.r.pick(&[
            (cnaval_combat::VTABLE_RVA, NAVAL_BODY, cnaval_combatant::VTABLE_RVA), (cland_combat::VTABLE_RVA, cland_combat::BODY_VTABLE_RVA, cland_combatant::VTABLE_RVA),
            (border::VTABLE_RVA, border::BODY_VTABLE_RVA, cland_border_war_combatant::VTABLE_RVA),
        ]);
        let at = self.object(0x140, table);
        let handle = (1 + self.battles.len() as u64) << 32 | BATTLE;
        let (body, place) = (self.site(body), self.r.pick(places));
        self.u64(at + 0x10, body as u64); self.u64(at + cnaval_combat::HANDLE, handle); self.u64(at + 0x38, place as u64);
        for offset in [0x28, 0x30] {
            let side = self.object(0x180, side_table);
            self.u64(at + offset, side as u64); self.u64(side + 0x18, at as u64);
            let count = self.r.below(12);
            let mut from = side + 0x38;
            for _ in 0..count { let node = self.room(24); let country = self.r.pick(owners).id; self.u32(node, country); self.u64(from, node as u64); from = node + 16 }
            self.u32(side + 0x48, count as u32);
        }
        if !self.r.one_in(9) { self.battles.push((handle, at + 0x10)) }
        at
    }

    fn words(&mut self) {
        let mut names: Vec<Vec<u8>> = vec![Vec::new()];
        names.extend((1..=DOCTRINES).map(|nth| if nth == 3 { b"a_doctrine_of_a_mod_with_a_long_name".to_vec() } else { format!("doctrine_{nth}").into_bytes() }));
        let lanes: [(&[u8], &[u8]); 2] = [(b"reach_of_", b"_factor"), (b"", b"_strength")];
        let (mut dictionary, has_gaps) = (Vec::new(), self.r.one_in(5));
        for nth in 1..=DOCTRINES {
            for (prefix, suffix) in lanes {
                if has_gaps && self.r.one_in(8) { continue }
                dictionary.push((names.len() as u32, self.r.pick(&DOCTRINE_KEYS)));
                names.push([prefix, &names[nth], suffix].concat());
            }
        }
        let table = self.room(names.len() * 32);
        for (nth, name) in names.iter().enumerate() { self.name(table + nth * 32, name) }
        let (last, count) = (names.len() as u64 - 1, names.len() as u64);
        let at = self.site(engine_native::cpdx_lexer::INITIALIZED_RVA);
        for (nth, word) in [1 | last << 32, last << 32, 0, 0, 0, 0, table as u64, count | count << 32].into_iter().enumerate() { self.u64(at + nth * 8, word) }
        for ((prefix, suffix), rva) in lanes.into_iter().zip([Rva(0x0343_9158), Rva(0x0343_9150)]) {
            let maker = self.room(0x60);
            self.name(maker + 0x10, prefix); self.name(maker + 0x30, suffix);
            let at = self.site(rva); self.u64(at, maker as u64);
        }
        let head = self.room(0x10);
        let nodes: Vec<usize> = dictionary.iter().map(|&(token, key)| { let node = self.room(0x18); self.u32(node + 0x10, token); self.u32(node + 0x14, key); node }).collect();
        let ring: Vec<usize> = std::iter::once(head).chain(nodes).collect();
        for (nth, &node) in ring.iter().enumerate() { self.u64(node, ring[(nth + ring.len() - 1) % ring.len()] as u64); self.u64(node + 8, ring[(nth + 1) % ring.len()] as u64) }
        let at = self.site(Rva(0x030f_eba8)); self.u64(at, head as u64);
    }

    fn doctrines(&mut self, task: usize) {
        let head = self.room(0x40);
        self.u8(head + 0x19, 1);
        let mut selectors: Vec<u32> = (1..=DOCTRINES as u32).filter(|_| !self.r.one_in(3)).collect();
        selectors.truncate(6);
        let nodes: Vec<usize> = selectors.iter().map(|&selector| {
            let (node, modifier) = (self.room(0x38), self.room(0x28));
            self.modifiers(modifier + 0x10);
            let (whole, some, less) = (self.r.below(7) as u32, self.r.below(9) as u32, self.r.one_in(12));
            let part = if less { some.wrapping_neg() } else { some };
            self.u32(node + 0x20, selector); self.u32(node + 0x28, whole); self.u32(node + 0x2c, part); self.u64(node + 0x30, modifier as u64);
            node
        }).collect();
        let root = self.branch(&nodes, head, head);
        self.u64(head, nodes.first().copied().unwrap_or(head) as u64); self.u64(head + 8, root as u64); self.u64(head + 0x10, nodes.last().copied().unwrap_or(head) as u64);
        self.u64(task + 0x640, head as u64); self.u64(task + 0x648, nodes.len() as u64);
    }
    fn branch(&mut self, nodes: &[usize], parent: usize, head: usize) -> usize {
        if nodes.is_empty() { return head }
        let middle = self.r.below(nodes.len() as u64) as usize;
        let own = nodes[middle];
        self.u64(own + 8, parent as u64);
        let (left, right) = (self.branch(&nodes[..middle], own, head), self.branch(&nodes[middle + 1..], own, head));
        self.u64(own, left as u64); self.u64(own + 0x10, right as u64);
        own
    }

    fn counter(&mut self, at: usize, places: &[usize], areas: &[usize], handles: &[u64]) {
        let away = u8::from(self.r.one_in(3)); self.u8(at + 0x360 + 0x31, away);
        if self.r.one_in(3) { let area = self.r.pick(areas); self.u64(at + 0x360 + 0x60, area as u64) }
        if self.r.one_in(3) { let area = self.r.pick(areas); self.u64(at + 0x360 + 0x70, area as u64) }
        if self.r.one_in(3) { let parent = self.r.pick(handles); self.u64(at + 0x4b0, parent) }
        if self.r.one_in(2) { let last = self.r.below(14) as u32; self.u32(at + 0x4f0, last) }
        if self.r.one_in(6) { let kind = self.r.below(5) as u32; self.u32(at + 0x4b8, kind) }
        for offset in [0x58, 0x88, 0x98, 0xa8, 0xb0] { if self.r.one_in(2) { self.raw(at + offset) } }
        for offset in [0x80, 0x90, 0xa0] { if self.r.one_in(2) { let count = self.r.below(300) as u32; self.u32(at + offset, count) } }
        for offset in [engine_native::carmy::MOVEMENT_NUMERATOR, 0x650] { if self.r.one_in(3) { self.raw(at + offset) } }
        for offset in [cunit::RETREAT, cunit::WITHDRAWAL, cunit::EXILED, cunit::STRATEGIC_REDEPLOYMENT] { if self.r.one_in(3) { let value = self.r.below(256) as u8; self.u8(at + offset, value) } }
        if self.r.one_in(3) { let transfer = self.r.below(3) * 0x1000; self.u64(at + cunit::NAVAL_TRANSFER_MEMBERSHIP, transfer) }
        if self.r.one_in(3) { let place = self.r.pick(places); self.u64(at + cunit::MOVEMENT_TARGET, place as u64) }
    }

    fn designs(&mut self) -> Vec<usize> {
        (1..=12).map(|nth| {
            let design = self.object(0x10, equipment_variant_identity::VTABLE_RVA);
            let kind = if nth == 12 { BATTLE } else { u64::from(cequipment_variant::REFERENCE_TYPE) };
            self.u64(design + 8, nth << 32 | kind);
            design
        }).collect()
    }

    fn ship(&mut self, at: usize, designs: &[usize]) {
        let name = self.read(at + after_strength(0x818));
        if name != 0 && self.r.one_in(2) { let design = self.r.pick(designs); self.u64(name + cname_group_member::NAMING_EQUIPMENT, design as u64) }
        if name != 0 && self.r.one_in(4) { self.text(name + cname_group_member::OVERRIDE_NAME) }
        if name != 0 && self.r.one_in(3) { let (kind, made) = (self.r.below(6) as u32, self.r.below(2) as u8); self.u32(name + cname_group_member::TYPE, kind); self.u8(name + cname_group_member::FLAG_B, made) }
        if self.r.one_in(3) { let sunk = (self.r.below(40) as u32).wrapping_sub(3); self.u32(at + 0x3c, sunk) }
        if self.r.one_in(2) {
            let (has, holds) = (if self.r.one_in(20) { 2 } else { self.r.below(2) as u8 }, u8::from(!self.r.one_in(5)));
            self.u8(at + after_strength(0x801), has); self.u8(at + after_strength(0x802), holds);
        }
        for entry in 0..2 {
            let design = self.read(self.read(at + cship::EQUIPMENT_POOL + cequipment_variant::pool::ITEMS) + entry * 16);
            if design != 0 && self.r.one_in(4) { for offset in [0x414, 0x4b0] { let value = self.r.below(20) as u32; self.u32(design + after_strength(offset), value) } }
        }
        if self.r.one_in(15) { let base = self.r.pick(designs); self.u64(at + after_strength(cship::CARRIER_AIR_BASE), base as u64) }
        if self.r.one_in(12) {
            let count = 1 + self.r.below(3) as usize;
            let hits = self.list(at + after_strength(0x918), count, 16);
            for i in 0..count { let kind = self.room(0x120); self.modifiers(kind + 0x98); let times = self.r.below(5) as u32; self.u64(hits + i * 16, kind as u64); self.u32(hits + i * 16 + 8, times) }
        }
        if self.r.one_in(12) { self.modifiers(at + after_strength(0x750)) }
        let medals = self.read(at + after_strength(0x8f8));
        if medals != 0 && self.r.one_in(20) { self.modifiers(medals + 0x1b0) }
    }

    fn prides(&mut self, owners: &[Country]) {
        let proud = self.room(0x60);
        self.modifiers(proud + 0x10);
        let fixed = self.read(self.site(FIXED_MODIFIERS));
        self.u64(fixed + 0xb0, proud as u64);
        for owner in owners {
            let tasks: Vec<usize> = self.read_list(owner.pointer + ccountry::FLEETS).iter().flat_map(|fleet| self.read_list(fleet + cfleet::TASK_FORCES)).collect();
            let ships: Vec<usize> = tasks.iter().flat_map(|task| self.read_list(task + ctask_force::SHIPS)).collect();
            if ships.is_empty() || self.r.one_in(4) { continue }
            let ship = self.r.pick(&ships);
            let handle = self.read(ship + cship::HANDLE);
            self.u64(owner.pointer + 0x250, handle as u64);
        }
    }

    fn weather(&mut self, state: usize, places: &[usize]) {
        let manager = self.read(state + cgame_state::WEATHER_MANAGER);
        let (areas, provinces) = (self.read(manager + 0x40), self.read(manager + 0x370));
        for &place in places {
            let area = self.read(place + cprovince::STRATEGIC_REGION);
            if area != 0 && !self.r.one_in(3) { let number = self.number(area + cstrategic_region::ID) as usize; self.modifiers(areas + number * 0x160 + 0x58) }
            if self.r.one_in(2) { let number = self.number(place + cprovince::ID) as usize; self.modifiers(provinces + number * 0x330 + 0x280) }
        }
    }

    fn kinds_of(&mut self, admirals: &[(u64, usize)], ships: &[usize]) {
        let kinds: BTreeSet<u32> = ships.iter().map(|ship| self.number(ship + after_strength(cship::SUBUNIT_INDEX))).collect();
        for &(_, leader) in admirals {
            let some: Vec<u32> = kinds.iter().copied().filter(|_| !self.r.one_in(3)).collect();
            let rows = self.list(leader + 0x148, some.len(), 0xd0);
            for (i, kind) in some.iter().enumerate() { self.u32(rows + i * 0xd0 + 8, *kind); self.modifiers(rows + i * 0xd0 + 0x20) }
        }
    }

    fn loss(&mut self, fleets: &[usize], seed: u64) {
        let (some, last) = (self.r.pick(&fleets[..fleets.len() - 1]), fleets[fleets.len() - 1]);
        let half = self.r.below(2) as usize * 8;
        self.memory.losses = match seed % 4 {
            0 => vec![(some + cfleet::COLOR_COMPONENTS + half, None)],
            1 => vec![(some + cfleet::MISSION_REGIONS + half, None)],
            2 => vec![(some + cfleet::MISSION_REGIONS, Some(0)), (some + cfleet::MISSION_REGIONS + 8, Some(5 << 32 | 5))],
            _ => vec![(last + cfleet::COLOR_COMPONENTS + half, None)],
        };
    }

    fn register(&mut self, kind: u64, objects: &[(u64, usize)]) {
        let mut capacity = (objects.len() * 2).next_power_of_two().max(8);
        let cells = loop {
            if let Some(cells) = buckets(objects, capacity) { break cells }
            capacity *= 2;
        };
        let entries = self.room((cells.len() + 1) * 24);
        for (i, cell) in cells.iter().enumerate() {
            if let Some((distance, handle, object)) = cell { self.u8(entries + i * 24 + 4, *distance as u8 + 1); self.u64(entries + i * 24 + 8, *handle); self.u64(entries + i * 24 + 16, *object as u64) }
        }
        self.u8(entries + cells.len() * 24 + 4, 0xff);
        let table = self.room(0x20);
        self.u64(table + 8, entries as u64); self.u32(table + 0x10, objects.len() as u32); self.u32(table + 0x14, capacity as u32 - 1); self.u8(table + 0x18, (cells.len() - capacity) as u8);
        let root = self.site(registry::LOW_ROOTS_RVA) + kind as usize * 8;
        self.u64(root, table as u64);
    }
}

fn buckets(objects: &[(u64, usize)], capacity: usize) -> Option<Vec<Option<(usize, u64, usize)>>> {
    let furthest = capacity.trailing_zeros() as usize + 2;
    let mut cells: Vec<Option<(usize, u64, usize)>> = vec![None; capacity + furthest];
    for &(handle, object) in objects {
        let hash = handle.rotate_left(32).wrapping_mul(registry::HASH_MULTIPLIER);
        let mut held = (0, handle, object);
        for at in ((hash >> 32) as u32 ^ hash as u32) as usize & (capacity - 1).. {
            if held.0 > furthest { return None }
            match cells.get_mut(at)? {
                empty @ None => { *empty = Some(held); break }
                Some(own) => if own.0 < held.0 { std::mem::swap(own, &mut held) },
            }
            held.0 += 1;
        }
    }
    Some(cells)
}

pub fn write(of: &Grafted<'_, impl Memory>, out: &mut Vec<u8>) {
    let long = |out: &mut Vec<u8>, value: usize| out.extend_from_slice(&(value as u64).to_le_bytes());
    long(out, of.objects.len());
    for (at, bytes) in &of.objects { long(out, *at); long(out, bytes.len()); out.extend_from_slice(bytes) }
    long(out, of.changed.len());
    for (at, value) in &of.changed { long(out, *at); out.push(*value) }
    long(out, of.losses.len());
    for (at, value) in &of.losses { long(out, *at); long(out, usize::from(value.is_none())); long(out, value.unwrap_or(0) as usize) }
}
