use engine_executable::modifier_keys as keys;
use engine_native::{
    carmy, carmy_leader, ccombat_tactic, ccountry, ccountry_intel as intel, cdiplomacy_status, cgame_state, cland_combat, cland_combatant as combatant, corder_instance as order, corders_group, corders_group_member, country_intel_row, cprovince, crelation::status as crelation_status, cstate,
    cstrategic_navy as navy, cstrategic_navy_manager, cstrategic_region, cunit, cunit_leader, naval_commander_inputs,
};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, read, walk::Outcome};
use engine_native_parts::{
    carmy_group, cdiplomacy_status_layout,
    cland_border_war_combat as border, cland_border_war_combatant as border_side, cnull_combat_tactic, cstatic_modifier, cunit_leader_skill, cunit_leader_trait, unit_history_layout as history,
};
use std::collections::{BTreeMap, BTreeSet};

pub const AREA: std::ops::Range<usize> = 0x5000_0000_0000..0x5100_0000_0000;

pub struct Random(pub u64);
impl Random {
    pub fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) }
    pub fn below(&mut self, n: usize) -> usize { (self.next() >> 8) as usize % n.max(1) }
    pub fn one_in(&mut self, n: usize) -> bool { self.below(n) == 0 }
    pub fn raw(&mut self) -> i64 { let value = self.next() as i64; if self.one_in(9) { value } else { value % 500_000 } }
    pub fn pick<T: Copy>(&mut self, of: &[T]) -> T { of[self.below(of.len())] }
}

pub struct Graft<'a, M> { inner: &'a M, objects: Vec<(usize, Vec<u8>)>, changed: BTreeMap<usize, u8>, base: usize, state: usize, r: Random, odd: bool }
impl<M: Memory> Memory for Graft<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        if AREA.contains(&address) {
            let at = self.objects.partition_point(|object| object.0 <= address);
            if at == 0 { return false }
            let (start, bytes) = &self.objects[at - 1];
            let Some(end) = (address - start).checked_add(to.len()) else { return false };
            let Some(part) = bytes.get(address - start..end) else { return false };
            to.copy_from_slice(part);
            return true;
        }
        let Some(end) = address.checked_add(to.len()) else { return false };
        if !(0x1_0000..0x7fff_ffff_0000).contains(&address) { return false }
        if !self.inner.copy(address, to) { for (i, byte) in to.iter_mut().enumerate() { let mut one = [0]; *byte = if self.inner.copy(address + i, &mut one) { one[0] } else { 0 } } }
        for (at, value) in self.changed.range(address..end) { to[at - address] = *value }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

pub fn site(base: usize, rva: engine_sites::Rva) -> usize { engine_sites::at(base, rva).unwrap_or(1) }
pub fn after(offset: usize) -> usize { engine_sites::after_strength(offset) }

impl<M: Memory> Graft<'_, M> {
    fn room(&mut self, len: usize) -> usize {
        let at = self.objects.last().map_or(AREA.start, |(at, bytes)| (at + bytes.len() + 127) & !63);
        self.objects.push((at, vec![0; len]));
        at
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        if AREA.contains(&at) {
            let object = self.objects.partition_point(|object| object.0 <= at) - 1;
            let (start, own) = &mut self.objects[object];
            own[at - *start..at - *start + bytes.len()].copy_from_slice(bytes);
        } else { for (i, byte) in bytes.iter().enumerate() { self.changed.insert(at + i, *byte); } }
    }
    fn u8(&mut self, at: usize, value: u8) { self.put(at, &[value]) }
    fn u32(&mut self, at: usize, value: u32) { self.put(at, &value.to_le_bytes()) }
    fn u64(&mut self, at: usize, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn i64(&mut self, at: usize, value: i64) { self.put(at, &value.to_le_bytes()) }
    fn table(&mut self, at: usize, rva: engine_sites::Rva) { let value = site(self.base, rva); self.u64(at, value as u64) }
    fn object(&mut self, len: usize, rva: engine_sites::Rva) -> usize { let at = self.room(len); self.table(at, rva); at }
    fn header(&mut self, at: usize, data: usize, count: usize) { self.u64(at, data as u64); self.u32(at + 8, count as u32 + 3); self.u32(at + 12, count as u32) }
    fn list(&mut self, at: usize, count: usize, stride: usize) -> usize {
        if count == 0 && self.r.one_in(2) { self.header(at, 0, 0); return 0 }
        let data = self.room(count * stride + 1);
        self.header(at, data, count);
        data
    }
    fn pointers(&mut self, at: usize, values: &[u64]) { let data = self.list(at, values.len(), 8); for (i, value) in values.iter().enumerate() { self.u64(data + i * 8, *value) } }
    fn numbers(&mut self, at: usize, values: &[u32]) { let data = self.list(at, values.len(), 4); for (i, value) in values.iter().enumerate() { self.u32(data + i * 4, *value) } }
    fn text(&mut self, at: usize) {
        let len = match self.r.below(6) { 0 => 0, 1 => 15, 2 => 16, 3 => 100 + self.r.below(40), _ => 1 + self.r.below(14) };
        let bytes: Vec<u8> = (0..len).map(|_| if self.r.one_in(20) { 1 + self.r.below(255) as u8 } else { b'a' + self.r.below(26) as u8 }).collect();
        self.put(at, &[0; 32]);
        if len <= 15 { self.put(at, &bytes); self.u64(at + 24, 15) } else { let far = self.room(len + 1); self.put(far, &bytes); self.u64(at, far as u64); self.u64(at + 24, (len + len / 2) as u64) }
        self.u64(at + 16, len as u64);
    }
    fn name(&mut self, at: usize) { loop { self.text(at); if self.read(at + 16) != 0 || self.r.one_in(60) { break } } }
    fn modifiers(&mut self, at: usize, keys: &[u32]) {
        let mut some: Vec<u32> = keys.iter().copied().filter(|_| !self.r.one_in(3)).collect();
        some.extend((0..self.r.below(4)).map(|_| 1 + self.r.below(0x6ff) as u32));
        some.sort_unstable();
        if !self.odd || !self.r.one_in(90) { some.dedup() }
        let data = self.list(at, some.len(), 16);
        for (i, key) in some.iter().enumerate() { let value = self.r.raw(); self.u32(data + i * 16, *key); self.i64(data + i * 16 + 8, value) }
    }
    fn read(&self, at: usize) -> usize { read::<u64>(self, at).unwrap_or(0) as usize }
    fn read_list(&self, at: usize, limit: usize) -> Vec<usize> {
        let Some(list) = Array::read(self, at, 8) else { return Vec::new() };
        (0..list.count.min(limit as u32)).filter_map(|i| list.element(i, 8)).map(|at| self.read(at)).collect()
    }
}

pub fn centres(memory: &impl Memory, base: usize, state: usize) -> Vec<usize> {
    let mut found = vec![state];
    let mut roots = Vec::new();
    let _ = corders_group::walk_roots(memory, base, &mut roots);
    for root in roots.iter().step_by(3) { found.push(root.pointer) }
    let seeds = super::divisions(memory, base, state);
    for seed in seeds.iter().step_by(9) {
        found.push(seed.pointer);
        found.extend([seed.stat_block, seed.standard_template, seed.location].into_iter().flatten().filter(|at| *at != 0));
    }
    let _ = cland_combat::walk_with(memory, base, state, &mut Vec::new(), &mut Vec::new(), &mut Vec::new(), |source| {
        for _ in 0..3 { found.push(source.pointer); found.extend(source.sides); for side in source.sides { found.push(side + engine_native::cland_combatant::STATS_OBSERVER) } }
    });
    for at in [engine_native::cgame_state::COMBAT_LOGS, 0x400] { if let Some(at) = read::<u64>(memory, state + at) { found.push(at as usize) } }
    found.retain(|at| *at > 0x1_0000);
    found
}

const KEYS: [u32; 26] = [
    keys::ARMY_SPEED_FACTOR, keys::ARMY_ATTACK_SPEED_FACTOR, keys::OUT_OF_SUPPLY_FACTOR, keys::SPECIAL_FORCES_OUT_OF_SUPPLY_FACTOR, keys::ARMY_RETREAT_SPEED_FACTOR, keys::ARMY_SPEED_FACTOR_FOR_CONTROLLER,
    keys::ENEMY_ARMY_SPEED_FACTOR, keys::NAVAL_SPEED_FACTOR, keys::NAVAL_MINES_EFFECT_REDUCTION, keys::LAND_REINFORCE_RATE, keys::COMBAT_WIDTH_FACTOR, keys::INITIATIVE_FACTOR, keys::AIR_INVASION_PREPARATION,
    keys::AIR_INVASION_PREP_DAYS, keys::PARATROOPER_WEIGHT_FACTOR, 0x5f, 0x60, 0x61, 0x62, 3, 0x174, 0x175, 0x176, 0x177, 0x178, 900,
];

pub fn make<'a, M: Memory>(inner: &'a M, base: usize, state: usize, seed: u64) -> Graft<'a, M> {
    let mut g = Graft { inner, objects: Vec::new(), changed: BTreeMap::new(), base, state, r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), odd: seed % 5 == 4 };
    let countries = ccountry::Reader::new(inner, base, state).expect("the recorded run has countries");
    let known: Vec<Country> = (1..countries.count()).filter_map(|slot| countries.at(slot).ok().flatten()).collect();
    let seeds = super::divisions(inner, base, state);
    let mut roots = Vec::new();
    if !matches!(corders_group::walk_roots(inner, base, &mut roots), Outcome::Rows { .. }) { roots.clear() }
    let mut battles = Vec::new();
    let _ = cland_combat::walk_with(inner, base, state, &mut Vec::new(), &mut Vec::new(), &mut Vec::new(), |source| battles.push(source));
    let mut variants: Vec<usize> = seeds.iter().step_by(7).filter_map(|seed| Array::read(inner, seed.pointer + carmy::EQUIPMENT_POOL + 0x20, 16)).filter_map(|list| list.element(0, 16)).filter_map(|at| read::<u64>(inner, at)).map(|at| at as usize).filter(|at| *at != 0).collect();
    variants.sort_unstable();
    variants.dedup();
    let session = site(base, cgame_state::PLAY_SESSION_STARTED_AT_RVA);
    let started = g.r.next() >> 20;
    g.u64(session, started);
    rules(&mut g);
    for country in &known { g.modifiers(country.pointer + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, &KEYS) }
    for (nth, country) in known.iter().enumerate() {
        let pool = country.pointer + ccountry::CONVOY_STATE;
        let owner = if seed % 10 == 9 && nth + 1 == known.len() { known[0].id } else { country.id };
        let (assigned, valid, held) = (g.r.below(40) as u32, u8::from(!g.r.one_in(4)), g.r.below(90) as i64 * 100_000);
        g.table(pool, engine_native_parts::cconvoys::VTABLE_RVA); g.u32(pool + engine_native_parts::cconvoys::COUNTRY, owner); g.u32(pool + engine_native_parts::cconvoys::COUNTRY + 4, country.id.wrapping_mul(0x9e37_79b9)); g.u32(pool + engine_native_parts::cconvoys::ASSIGNED, assigned);
        g.u8(pool + engine_native_parts::cconvoys::CACHE_VALID, valid); g.i64(pool + engine_native_parts::cconvoys::CACHE_RAW, held);
    }
    let own = read::<i32>(&g, state + cgame_state::LOCAL_PLAYER_COUNTRY).unwrap_or(0) as u32;
    let player = known.iter().find(|country| country.id == own).map_or(0, |country| g.read(country.pointer + ccountry::LOGISTICS_STATUS));
    let mut series = [0; 16];
    if player != 0 && read::<[u8; 16]>(&g, player + 8).is_some_and(|header| { series = header; true }) {
        for country in &known {
            let status = g.object(0x40, engine_sites::Rva(0x2a2_ec48));
            g.put(status + 8, &series); g.u64(status + 0x20, country.pointer as u64); g.u64(country.pointer + ccountry::LOGISTICS_STATUS, status as u64);
        }
    }
    let tactics = tactics(&mut g, &known);
    let leaders = leaders(&mut g, &known, &roots, &tactics);
    commands(&mut g, &roots, &leaders, &seeds);
    groups(&mut g, &roots, &leaders);
    seas(&mut g, &known);
    fights(&mut g, &battles, &roots, &tactics, &variants, &known, seed);
    logbook(&mut g, &known, &roots, &variants, &seeds);
    orders(&mut g, &roots, &seeds, seed % 3 == 0);
    careers(&mut g, &seeds, &known);
    quarters(&mut g, &roots, &variants);
    reserves(&mut g, &seeds, &known, &roots);
    powers(&mut g, &known, &leaders);
    kinds(&mut g);
    ties(&mut g, &known, &roots);
    stocks(&mut g, player);
    g
}

fn stocks<M: Memory>(g: &mut Graft<'_, M>, status: usize) {
    if status == 0 { return }
    let list = g.read(status + 8);
    let window = g.read(g.read(list + 15 * 8) + 0x10);
    let slot = read::<u32>(g, window + 0x24).unwrap_or(0) as usize;
    let record = g.read(g.read(window + 8) + slot * 8);
    let Some(values) = Array::read(g, record, 8) else { return };
    for at in (0..values.count.min(400)).filter_map(|i| values.element(i, 8)) {
        let amount = match g.r.below(8) { 0..=2 => 0, 3 => g.r.raw(), _ => g.r.below(12) as i64 * 50_000 };
        g.i64(at, amount);
    }
}

fn ties<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], roots: &[corders_group::Root]) {
    let Some(provinces) = Array::read(g, g.state + cgame_state::PROVINCES, 8) else { return };
    let mut done = BTreeSet::new();
    for root in roots {
        let Some(own) = known.iter().find(|country| country.id == root.country) else { continue };
        for order in g.read_list(root.pointer + corders_group::PRIMARY_ORDER_DATA, 20) {
            let first = read::<u32>(g, g.read(order + order::PATH_DATA)).unwrap_or(0);
            let Some(place) = provinces.element(first, 8).map(|at| g.read(at)).filter(|at| *at != 0) else { continue };
            let holder = read::<u32>(g, g.read(place + cprovince::STATE) + cstate::CONTROLLER).unwrap_or(0);
            let Some(other) = known.iter().find(|country| country.id == holder) else { continue };
            let Some(row) = Array::read(g, g.read(own.pointer + ccountry::DIPLOMACY_STATUS) + cdiplomacy_status_layout::RELATIONS, 8).and_then(|rows| rows.element(other.canonical_slot, 8)) else { continue };
            let relation = g.read(row);
            if relation != 0 && done.insert(relation) { g.modifiers(relation + crelation_status::MODIFIER_ACCUMULATOR, &[keys::INVASION_PREPARATION, keys::AIR_INVASION_PREPARATION, keys::INVASION_PREPARATION_AGAINST]) }
        }
    }
}

fn kinds<M: Memory>(g: &mut Graft<'_, M>) {
    let database = g.read(site(g.base, engine_sites::Rva(0x33d_d300)));
    let all = g.read_list(database + 0x80, 900);
    for (nth, kind) in all.iter().enumerate() {
        if nth % 9 != 4 || *kind == 0 { continue }
        let of = g.r.pick(&all);
        g.u64(kind + after(0x5a0), 0); g.u64(kind + after(0x538), of as u64);
    }
}

fn groups<M: Memory>(g: &mut Graft<'_, M>, roots: &[corders_group::Root], leaders: &[usize]) {
    for (nth, root) in roots.iter().enumerate() {
        if !g.r.one_in(3) { continue }
        let at = g.object(0x240, carmy_group::VTABLE_RVA);
        let leader = if g.r.one_in(5) { 0 } else { g.r.pick(leaders) };
        g.u64(at + corders_group::HANDLE, (8_000_000 + nth as u64) << 32 | u64::from(corders_group::REFERENCE_TYPE)); g.u64(at + corders_group::LEADER, leader as u64); g.u32(at + corders_group::COUNTRY, root.country);
        let orders: Vec<u64> = if g.r.one_in(3) { Vec::new() } else { g.read_list(root.pointer + corders_group::PRIMARY_ORDER_DATA, 3).into_iter().filter(|at| *at != 0).map(|at| at as u64).collect() };
        g.pointers(at + corders_group::PRIMARY_ORDER_DATA, &orders);
        g.u64(root.pointer + corders_group::PARENT, at as u64);
    }
}

fn seas<M: Memory>(g: &mut Graft<'_, M>, known: &[Country]) {
    let slots = known.iter().map(|country| country.canonical_slot as usize + 1).max().unwrap_or(1);
    let manager = g.object(0x40, cstrategic_navy_manager::VTABLE_RVA);
    let navies = g.list(manager + cstrategic_navy_manager::NAVIES, slots, 8);
    for country in known {
        let table = g.object(intel::SIZE, intel::VTABLE_RVA);
        let (owner, rows, fog, gone) = (if g.r.one_in(20) { 0 } else { country.id }, if g.r.one_in(9) { 2 } else { slots }, u32::from(!g.r.one_in(8)), u8::from(g.r.one_in(9)));
        g.u32(table + intel::OWNER, owner);
        let data = g.list(table + intel::DATA, rows, country_intel_row::STRIDE);
        for i in 0..rows { let insight = g.r.below(100_000) as i64; g.i64(data + i * country_intel_row::STRIDE + country_intel_row::NAVY, insight) }
        g.u32(country.pointer + ccountry::FOG_NETWORK_TABLE_COUNT, fog); g.u64(country.pointer + ccountry::INTEL_TABLE, table as u64);
        let diplomacy = g.read(country.pointer + ccountry::DIPLOMACY_STATUS);
        if diplomacy != 0 { g.u8(diplomacy + cdiplomacy_status::CAPITULATED, gone); g.u64(diplomacy + cdiplomacy_status_layout::COUNTRY, country.pointer as u64) }
        let fleet = g.object(0x140, navy::VTABLE_RVA);
        g.table(fleet + navy::SECONDARY, navy::SECONDARY_VTABLE_RVA); g.u32(fleet + navy::OWNER, country.id);
        let regions = g.list(fleet + navy::REGIONAL_OPERANDS, 420, 8);
        for i in 0..420 { let strength = g.r.below(9_000_000) as i64 - 900_000; g.i64(regions + i * 8, strength) }
        g.u64(navies + country.canonical_slot as usize * 8, fleet as u64);
    }
    g.u64(g.state + cgame_state::STRATEGIC_NAVY_MANAGER, manager as u64);
}

fn rules<M: Memory>(g: &mut Graft<'_, M>) {
    let flags = site(g.base, engine_native::modifier_definition::TRADE_FEATURE_FLAGS_RVA);
    let own = read::<u32>(g, flags).unwrap_or(0);
    let (fleets, quarters) = (g.r.one_in(4), g.r.one_in(3));
    g.u32(flags, own & !(1 << 4 | 1 << 17) | u32::from(!fleets) << 4 | u32::from(!quarters) << 17);
    for (rva, value) in [
        (0x33e1ac8, 80_000_i64), (0x33e3c20, 25_000), (0x33e3cb8, 15_000), (0x33e1850, 100_000), (0x33e3990, -80_000), (0x33e3ad0, -20_000), (0x33e3a20, -50_000), (0x33e18b8, 1_000_000), (0x33e1830, 75_000), (0x33e1d68, 30_000_000),
        (0x33e1000, 20_000), (0x33e1088, 90_000), (0x33e2200, 60_000), (0x33e4ce0, 5_000),
    ] {
        let value = if g.r.one_in(5) { g.r.raw() } else { value };
        let at = site(g.base, engine_sites::Rva(rva));
        g.i64(at, value);
    }
    for (rva, value) in [(0x33e3678, 72_u32), (0x33e3844, 30)] {
        let value = if g.r.one_in(6) { g.r.below(3) as u32 } else { value };
        let at = site(g.base, engine_sites::Rva(rva));
        g.u32(at, value);
    }
    let fixed = g.room(0x200);
    let modifier = g.object(0x200, cstatic_modifier::VTABLE_RVA);
    g.modifiers(modifier + cstatic_modifier::ACCUMULATOR, &[keys::NAVAL_SPEED_FACTOR]);
    if !g.r.one_in(6) { g.u64(fixed + 0xf8, modifier as u64) }
    let at = site(g.base, engine_sites::Rva(0x33de590));
    g.u64(at, fixed as u64);
}

fn tactics<M: Memory>(g: &mut Graft<'_, M>, known: &[Country]) -> Vec<usize> {
    let mut found = Vec::new();
    for id in 0..7 {
        let at = g.object(0x200, if id == 6 { cnull_combat_tactic::VTABLE_RVA } else { ccombat_tactic::VTABLE_RVA });
        let key = g.r.pick(&KEYS);
        g.name(at + ccombat_tactic::TOKEN); g.u32(at + ccombat_tactic::ID, id * 3 + 1); g.u32(at + ccombat_tactic::COUNTER_ID, id); g.u32(at + ccombat_tactic::MODIFIER_KEY, key);
        found.push(at);
    }
    for country in known { if g.r.one_in(3) { let tactic = g.r.pick(&found[..6]); g.u64(country.pointer + engine_native_memory::country_identity::PREFERRED_TACTIC, tactic as u64) } }
    found
}

fn leaders<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], roots: &[corders_group::Root], tactics: &[usize]) -> Vec<usize> {
    let database = g.room(0x400);
    let mut skills = Vec::new();
    for category in 0..5 {
        let mut own = Vec::new();
        for level in 0..6 {
            let at = g.object(0x1c8, cunit_leader_skill::VTABLE_RVA);
            let valid = u8::from(!g.r.one_in(9));
            g.u8(at + cunit_leader_skill::VALID, valid); g.u32(at + cunit_leader_skill::LEVEL, level); g.u32(at + cunit_leader_skill::REQUIRED_EXPERIENCE, level * 700); g.u32(at + cunit_leader_skill::CATEGORY, category);
            own.push(at as u64);
        }
        g.pointers(database + 0xe8 + category as usize * 0x18, &own);
        skills.extend(own);
    }
    let at = site(g.base, naval_commander_inputs::SKILL_DATABASE_RVA);
    g.u64(at, database as u64);
    let traits: Vec<usize> = (0..9).map(|i| {
        let at = g.object(0xa90, cunit_leader_trait::VTABLE_RVA);
        let (kind, relevant, mask) = (g.r.below(5) as u32, g.r.below(2) as u8, g.r.next() as u32);
        g.u32(at + cunit_leader_trait::TOKEN_ID, 500 + i); g.name(at + cunit_leader_trait::TOKEN); g.u32(at + cunit_leader_trait::REQUIRED_EXPERIENCE, i * 100); g.u32(at + cunit_leader_trait::ORDINAL, i);
        g.u32(at + cunit_leader_trait::CATEGORY_MASK, mask); g.u32(at + cunit_leader_trait::KIND, kind); g.u8(at + 0xa74, relevant);
        at
    }).collect();
    (0..40_u64).map(|id| {
        let at = g.object(0x1200, carmy_leader::VTABLE_RVA);
        let (skill, category, owner, experience) = (g.r.pick(&skills), g.r.below(4) as u32, g.r.pick(known).id, g.r.raw());
        g.u64(at + cunit_leader::TYPE, (id + 41) << 32 | u64::from(cunit_leader::REFERENCE_TYPE));
        for text in [cunit_leader::TOKEN, cunit_leader::NAME, cunit_leader::DESCRIPTION_TOKEN, 0xc0, 0xe0, 0x100] { g.text(at + text) }
        g.u32(at + cunit_leader::OWNER, owner); g.u64(at + cunit_leader::SKILL, skill); g.u32(at + cunit_leader::CATEGORY, category); g.i64(at + cunit_leader::EXPERIENCE, experience);
        for block in [carmy_leader::MOVEMENT_MODIFIER, carmy_leader::SEPARATE_HQ_MOVEMENT_MODIFIER] { g.modifiers(at + block + carmy_leader::MODIFIER_ACCUMULATOR, &KEYS) }
        let count = g.r.below(4);
        let own: Vec<u64> = (0..count).map(|_| g.r.pick(&traits) as u64).collect();
        g.pointers(at + cunit_leader::TRAIT_DATA, &own);
        for list in [cunit_leader::TIMED_TRAIT_DATA, cunit_leader::TRAIT_EXPERIENCE_DATA] {
            let count = g.r.below(4);
            let data = g.list(at + list, count, 16);
            for i in 0..count { let (of, amount) = (g.r.pick(&traits), g.r.raw()); g.u64(data + i * 16, of as u64); g.i64(data + i * 16 + 8, amount) }
        }
        let formation = if roots.is_empty() || g.r.one_in(2) { 0 } else { g.r.pick(roots).handle };
        g.u64(at + carmy_leader::FORMATION_REFERENCE, formation);
        let tactic = g.r.pick(tactics);
        if !g.r.one_in(8) { g.u64(at + 0x10b0, tactic as u64) }
        at
    }).collect()
}

fn commands<M: Memory>(g: &mut Graft<'_, M>, roots: &[corders_group::Root], leaders: &[usize], seeds: &[carmy::DivisionSeed]) {
    for (nth, root) in roots.iter().enumerate() {
        let leader = if g.r.one_in(7) { 0 } else { leaders[nth % leaders.len()] };
        g.u64(root.pointer + corders_group::LEADER, leader as u64);
        let mine: Vec<usize> = seeds.iter().filter(|seed| seed.orders_group == Some(root.pointer)).map(|seed| seed.pointer).collect();
        if !mine.is_empty() && !g.r.one_in(4) { let carrier = g.r.pick(&mine); g.u64(root.pointer + corders_group::HQ_PROVIDER, (carrier + cunit::SCHEDULED_MEMBER) as u64) }
        for army in mine { if !g.r.one_in(12) { g.u8(army + cunit::SCHEDULED_MEMBER + corders_group_member::ORDER_CACHE_DIRTY, 1) } }
    }
}

impl<M: Memory> Graft<'_, M> {
    fn pool(&mut self, at: usize, variants: &[usize]) {
        self.table(at, engine_sites::Rva(0x27c_6ec8));
        let count = if variants.is_empty() { 0 } else { self.r.below(5) };
        let mut some: Vec<usize> = (0..count).map(|_| self.r.pick(variants)).collect();
        if !self.odd || !self.r.one_in(90) { some.sort_unstable(); some.dedup() }
        let items = self.list(at + 0x20, some.len(), 16);
        for (i, variant) in some.iter().enumerate() { let amount = if self.r.one_in(6) { 0 } else { self.r.raw() }; self.u64(items + i * 16, *variant as u64); self.i64(items + i * 16 + 8, amount) }
        let totals = self.list(at + 8, some.len(), 24);
        let empty = self.r.one_in(5);
        for (i, variant) in some.iter().enumerate() { let (kind, amount) = (self.read(variant + after(0x3f0)), if empty { 0 } else { self.r.raw() }); self.u64(totals + i * 24, kind as u64); self.i64(totals + i * 24 + 16, amount) }
        let allow = self.r.below(2) as u8;
        self.u8(at + 0x38, allow);
    }
    fn logged_side(&mut self, at: usize, variants: &[usize], known: &[Country]) {
        self.table(at, engine_sites::Rva(0x29d_9fe0));
        let (people, air, leader) = (self.r.below(9_000) as u32, self.r.raw(), 41 + self.r.below(40) as u64);
        self.u32(at + 8, people); self.i64(at + 0x10, air); self.u64(at + 0x208, leader << 32 | 4713);
        for pool in [0x18, 0x158, 0x198] { self.pool(at + pool, variants) }
        let count = self.r.below(5);
        let hours = self.list(at + 0x1d8, count, 16);
        for i in 0..count { let (kind, hour) = (self.r.below(30) as u32, self.r.below(400) as u32); self.table(hours + i * 16, engine_sites::Rva(0x29d_9f90)); self.u32(hours + i * 16 + 8, kind); self.u32(hours + i * 16 + 12, hour) }
        let count = self.r.below(5);
        let tags: Vec<u32> = (0..count).map(|_| self.r.pick(known).id).collect();
        self.numbers(at + 0x1f0, &tags);
    }
}

fn fights<M: Memory>(g: &mut Graft<'_, M>, battles: &[cland_combat::Source], roots: &[corders_group::Root], tactics: &[usize], variants: &[usize], known: &[Country], seed: u64) {
    for (nth, battle) in battles.iter().enumerate() {
        for (at, value) in [(cland_combat::ATTACKER_BONUS, 40_000), (cland_combat::DEFENDER_BONUS, 9_000), (cland_combat::WIDTH_FACTOR, 100_000), (cland_combat::MOVEMENT_MODIFIER, 70_000)] { let value = value + g.r.raw() % 1_000; g.i64(battle.pointer + at, value) }
        for (side, units) in battle.sides.into_iter().zip([battle.attackers, battle.defenders]) {
            let tactic = if g.r.one_in(8) { 0 } else { g.r.pick(tactics) };
            g.u64(side + combatant::TACTIC, tactic as u64);
            let units: Vec<u64> = (0..units.count).filter_map(|i| units.element(i, 8)).filter_map(|at| read::<u64>(g, at)).collect();
            let split = g.r.below(units.len() + 1);
            let twice = g.r.one_in(12) && split > 0;
            g.pointers(side + combatant::COMMITTED, &units[..split]);
            g.pointers(side + combatant::RESERVES, &units[if twice { split - 1 } else { split }..]);
            let planes: Vec<u64> = (0..g.r.below(4)).map(|_| { let at = g.room(0x40); let count = g.r.next() as u32; g.u32(at + 0x14, count); at as u64 }).collect();
            g.pointers(side + combatant::AIR_SUPPORT, &planes);
            let count = g.r.pick(&[0_u32, 5, 24, 24, 30]);
            let window = g.room(24 * 8);
            for i in 0..24 { let value = g.r.raw(); g.i64(window + i * 8, value) }
            for i in 0..6 { let value = g.r.raw(); g.i64(side + combatant::AIR_STRENGTH_DAMAGE + i * 8, value) }
            g.u64(side + combatant::ORGANISATION_LOSS_WINDOW, window as u64); g.u32(side + combatant::ORGANISATION_LOSS_COUNT, count);
            let observer = side + combatant::STATS_OBSERVER;
            g.logged_side(observer + 0x58, variants, known);
            let groups: Vec<u64> = (0..g.r.below(4)).map(|_| activity(g, roots, variants) as u64).collect();
            g.pointers(observer + 8, &groups);
            let count = g.r.below(3);
            let chiefs = g.list(observer + 0x20, count, 12);
            for i in 0..count { let (id, hours) = (g.r.next(), g.r.below(90) as u32); g.u64(chiefs + i * 12, id); g.u32(chiefs + i * 12 + 8, hours) }
            let count = g.r.below(4);
            let harm = g.list(observer + 0x38, count, 32);
            for i in 0..count { let (from, to, amount) = (g.r.pick(known).id, g.r.pick(known).id, g.r.raw()); let at = harm + i * 32; g.table(at, engine_sites::Rva(0x29d_a030)); g.u32(at + 8, from); g.u32(at + 12, to); g.u32(at + 16, from); g.i64(at + 24, amount) }
            for i in 0..30 { let hours = g.r.below(500) as u32; g.u32(observer + 0x270 + i * 4, hours) }
        }
        if nth > 1 || seed % 2 != 0 { continue }
        g.table(battle.pointer, border::VTABLE_RVA); g.table(battle.pointer + border::BODY, border::BODY_VTABLE_RVA);
        let (width, stage, ends) = (g.r.raw(), g.r.below(3) as u8, g.r.next());
        g.i64(battle.pointer + border::COMBAT_WIDTH, width); g.u8(battle.pointer + border::TRANSFER_STATE, stage);
        for i in 0..3 { g.u8(battle.pointer + border::END_FLAGS + i, (ends >> i) as u8 & 1) }
        for side in battle.sides {
            let (country, place) = (g.r.pick(known).id, 1 + g.r.below(90) as u32);
            g.table(side, border_side::VTABLE_RVA); g.u32(side + border_side::COUNTRY, country);
            let area = g.object(0x200, cstate::VTABLE_RVA);
            g.u32(area + cstate::ID, place); g.u64(side + border_side::STATE, area as u64); g.name(side + border_side::WIN_EVENT); g.name(side + border_side::LOSE_EVENT);
        }
    }
}
fn activity<M: Memory>(g: &mut Graft<'_, M>, roots: &[corders_group::Root], variants: &[usize]) -> usize {
    let at = g.object(0x88, engine_sites::Rva(0x29d_a080));
    let (group, deals, takes) = (if roots.is_empty() { 0 } else { g.r.pick(roots).handle }, g.r.below(300) as u32, g.r.below(300) as u32);
    g.u64(at + 8, group); g.u32(at + 0x80, deals); g.u32(at + 0x84, takes);
    let designs: Vec<u64> = (0..g.r.below(4)).map(|_| g.r.next()).collect();
    g.pointers(at + 0x10, &designs);
    let count = g.r.below(4);
    let harm = g.list(at + 0x28, count, 16);
    for i in 0..count { let (id, amount) = (g.r.next(), g.r.raw()); g.u64(harm + i * 16, id); g.i64(harm + i * 16 + 8, amount) }
    g.pool(at + 0x40, variants);
    at
}

fn logbook<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], roots: &[corders_group::Root], variants: &[usize], seeds: &[carmy::DivisionSeed]) {
    let now = read::<i32>(g, g.state + cgame_state::CURRENT_HOUR).unwrap_or(60_791_000);
    let count = 9;
    let records = g.room(count * 0x448);
    let (refs, used) = (g.room(count * 2), g.room(count));
    for i in 0..count {
        let at = records + i * 0x448;
        let held = u8::from(!g.r.one_in(4));
        let (date, province, flags) = (now - g.r.below(9_000) as i32, 1 + g.r.below(9_000) as u32, g.r.next() as u32 & 0x0101_0101);
        g.table(at, engine_sites::Rva(0x29d_a120)); g.u32(at + 0x430, date as u32); g.u32(at + 0x440, province); g.u32(at + 0x444, flags);
        for side in [8, 0x218] { g.logged_side(at + side, variants, known) }
        let odd = g.odd && g.r.one_in(9);
        g.put(refs + i * 2, &[held * (1 + i as u8), 0]); g.u8(used + i, held ^ u8::from(odd));
    }
    for (rva, data) in [(0x33ea870, records), (0x33ea888, refs), (0x33ea8a0, used)] { let at = site(g.base, engine_sites::Rva(rva)); g.header(at, data, count) }
    for manager in g.read_list(g.state + cgame_state::COMBAT_LOGS, 400) {
        if manager == 0 || !g.r.one_in(3) { continue }
        let groups: Vec<u64> = (0..g.r.below(4)).map(|_| log_of(g, roots, variants, seeds, now) as u64).collect();
        g.pointers(manager + 8, &groups);
    }
}
fn log_of<M: Memory>(g: &mut Graft<'_, M>, roots: &[corders_group::Root], variants: &[usize], seeds: &[carmy::DivisionSeed], now: i32) -> usize {
    let at = g.object(0xe8, engine_sites::Rva(0x29d_a210));
    let group = if roots.is_empty() || g.r.one_in(3) { (9_000_000 + g.r.below(1_000) as u64) << 32 | u64::from(corders_group::REFERENCE_TYPE) } else { g.r.pick(roots).handle };
    g.u64(at + 0xe0, group);
    for (kind, list) in [0x38, 0x50, 0x68, 0x80, 0x20, 8, 0x98, 0xb0].into_iter().enumerate() {
        let count = g.r.below(6);
        let mut date = now - 740 * (count as i32 + 2);
        let mut entries = Vec::new();
        for _ in 0..count {
            date += 720 + g.r.below(60) as i32;
            let entry = g.object(0x68, engine_sites::Rva([0x29d_9ef0, 0x29d_9f40, 0x29d_a1c0][kind.saturating_sub(5)]));
            if kind < 7 { let reason = if g.odd && g.r.one_in(90) { 9 } else { kind as u32 }; g.u32(entry + 8, reason); g.u32(entry + 0x18, date as u32) }
            if kind < 6 { g.pool(entry + 0x28, variants) }
            if kind == 6 { for i in 0..3 { let lost = g.r.next() as u32 % 9_000; g.u32(entry + 0x28 + i * 4, lost) } }
            if kind == 7 { let (design, wins, all) = (g.r.next(), g.r.below(40) as u32, if g.r.one_in(9) { u32::MAX } else { 90 }); g.u64(entry + 8, design); g.u32(entry + 0x18, wins); g.u32(entry + 0x1c, all); g.u32(entry + 0x28, date as u32) }
            entries.push(entry as u64);
        }
        g.pointers(at + list, &entries);
    }
    let count = g.r.below(7);
    let data = g.list(at + 0xc8, count, 8);
    for i in 0..count { let (id, attacks) = (g.r.below(9) as u32, g.r.below(2) as u8); g.u32(data + i * 8, id); g.u8(data + i * 8 + 4, attacks) }
    let _ = seeds;
    at
}

fn orders<M: Memory>(g: &mut Graft<'_, M>, roots: &[corders_group::Root], seeds: &[carmy::DivisionSeed], bare: bool) {
    let mut stands: BTreeMap<usize, usize> = BTreeMap::new();
    for seed in seeds {
        if let Some(place) = seed.location { stands.insert(seed.pointer, place); }
        if let Some(stats) = seed.stat_block.filter(|stats| *stats != 0) { let (jumps, weight) = (g.r.below(3) as u8, 100_000 + g.r.raw() % 50_000); g.u8(stats + after(0x5b5), jumps); g.i64(stats + after(0x2b8), weight) }
    }
    for root in roots {
        if bare && g.r.one_in(3) { g.pointers(root.pointer + corders_group::MEMBER_DATA, &[]) }
        for list in [corders_group::PRIMARY_ORDER_DATA, 0xb0] {
            for order in g.read_list(root.pointer + list, 20) {
                if order == 0 || g.r.one_in(2) { continue }
                let kind = g.r.pick(&[3_u32, 4, 4]);
                if bare && kind == 3 && g.r.one_in(2) { g.pointers(order + order::ASSIGNED_MEMBER_DATA, &[]) }
                let ready = u8::from(!g.r.one_in(6)) * (1 + g.r.below(3) as u8);
                let progress = g.r.raw();
                for text in [0x1a0, 0x120, 0x140, 0x160, 0x180, 0x1c0] { g.text(order + text) }
                g.u32(order + order::TYPE, kind); g.u8(order + order::CONDITION_CACHE, ready); g.i64(order + order::ACCUMULATED_PREPARATION, progress);
                let members = g.read_list(order + order::ASSIGNED_MEMBER_DATA, 40);
                let places: Vec<usize> = members.iter().filter_map(|member| stands.get(&member.wrapping_sub(cunit::SCHEDULED_MEMBER)).copied()).collect();
                let target = if places.is_empty() || g.r.one_in(8) { g.r.below(9_000) as u32 } else { let place = g.r.pick(&places); read::<u32>(g, place + cprovince::ID).unwrap_or(0) };
                g.u32(order + order::PARADROP_TARGET, target);
                for member in members { if member != 0 && list == corders_group::PRIMARY_ORDER_DATA && g.r.one_in(6) { g.u8(member + corders_group_member::ORDER_CACHE_DIRTY, 0); if !g.r.one_in(5) { g.u64(member + corders_group_member::ROOT_ORDER, order as u64) } } }
            }
        }
    }
}

fn careers<M: Memory>(g: &mut Graft<'_, M>, seeds: &[carmy::DivisionSeed], known: &[Country]) {
    let mut medals: Vec<usize> = (0..5).map(|i| { let at = g.object(0x440, history::MEDAL_VTABLE_RVA); let open = g.r.below(2) as u8; g.u8(at + 0x10, open); g.u32(at + 0x428, i); at }).collect();
    medals.push(g.object(0x440, history::NULL_MEDAL_VTABLE_RVA));
    let places: Vec<u64> = seeds.iter().filter_map(|seed| seed.location).map(|at| at as u64).take(200).collect();
    for seed in seeds.iter().filter(|seed| seed.pointer % 5 == 0) {
        let own = seed.pointer + history::DIVISION_HISTORY;
        let store = g.read(own + history::MEDAL_STORE);
        if store == 0 { continue }
        let amount = g.r.below(9) as u32;
        g.u32(store + history::AWARD_AMOUNT, amount);
        for list in [own + history::HISTORY_ENTRIES, store + history::AWARD_ENTRIES] {
            let entries: Vec<u64> = (0..g.r.below(4)).map(|_| {
                let at = g.object(0x148, history::ENTRY_VTABLE_RVA);
                let (kind, country, hour, medal, count, bits, multiplier, orders) = (g.r.below(12) as u32, g.r.pick(known).id, 60_791_000 - g.r.below(9_000) as u32, g.r.pick(&medals), g.r.below(4) as u8, g.r.next(), g.r.raw(), g.r.below(90) as u32);
                g.text(at + 8); g.text(at + 0x28); g.u32(at + 0x48, kind); g.u32(at + 0x4c, country); g.table(at + 0x50, engine_native_parts::cgame_date_layout::VTABLE_RVA); g.u32(at + 0x58, hour);
                g.table(at + 0x60, engine_native_parts::cgame_date_layout::PERSISTENT_VTABLE_RVA);
                if !g.r.one_in(3) { g.u64(at + 0x68, medal as u64) }
                g.u8(at + 0x70, count); g.u8(at + 0x71, bits as u8 & 1); g.u8(at + 0x72, u8::from(g_one(bits, 3))); g.i64(at + 0x138, multiplier); g.u32(at + 0x140, orders);
                let named: Vec<u64> = (0..g.r.below(3)).map(|_| g.r.pick(&places)).collect();
                g.pointers(at + 0x120, &named);
                at as u64
            }).collect();
            g.pointers(list, &entries);
        }
    }
}
fn g_one(bits: u64, shift: u32) -> bool { bits >> shift & 7 == 0 }

fn quarters<M: Memory>(g: &mut Graft<'_, M>, roots: &[corders_group::Root], variants: &[usize]) {
    for root in roots {
        if !g.r.one_in(6) { continue }
        let at = g.object(0x98, engine_sites::Rva(0x2a9_63c8));
        let (first, second, third, fourth) = (g.r.below(5) as u32, g.r.next() as u32, g.r.below(9_000) as u32, g.r.next() as u32);
        g.u32(at + 8, first); g.table(at + 0x18, engine_sites::Rva(0x2a9_6400)); g.u32(at + 0x20, root.country); g.pool(at + 0x28, variants); g.table(at + 0x68, engine_sites::Rva(0x280_7538));
        g.u32(at + 0x88, second); g.u32(at + 0x8c, third); g.u32(at + 0x90, fourth); g.u8(at + 0x94, (fourth & 1) as u8);
        let kinds: Vec<usize> = variants.iter().take(9).map(|variant| g.read(variant + after(0x3f0))).filter(|kind| *kind != 0).collect();
        let count = if kinds.is_empty() { 0 } else { g.r.below(4) };
        let wants = g.list(at + 0x70, count, 16);
        for i in 0..count { let (kind, amount) = (g.r.pick(&kinds), g.r.raw()); g.u64(wants + i * 16, kind as u64); g.i64(wants + i * 16 + 8, amount) }
        g.u64(root.pointer + 0x188, at as u64);
        let target = g.r.next();
        g.u64(root.pointer + 0x190, target); g.u8(root.pointer + 0x199, target as u8 & 1); g.u8(root.pointer + 0x19a, (target >> 1) as u8 & 1);
    }
}

fn reserves<M: Memory>(g: &mut Graft<'_, M>, seeds: &[carmy::DivisionSeed], known: &[Country], roots: &[corders_group::Root]) {
    let links = Array::read(g, g.state + cgame_state::COUNTRY_LINKS, 4);
    let mut places: Vec<usize> = seeds.iter().filter_map(|seed| seed.location).filter(|at| *at != 0).collect();
    places.sort_unstable();
    places.dedup();
    for place in &places {
        if let Ok((own, around)) = engine_native::cweather_manager::movement_modifiers(g, g.base, g.state, *place) { for list in [own, around] { if list != 0 && !AREA.contains(&g.read(list)) { g.modifiers(list, &KEYS[..8]) } } }
        let state = g.read(place + cprovince::STATE);
        if state == 0 || AREA.contains(&g.read(state + cstate::BASE_MODIFIERS)) { continue }
        g.modifiers(state + cstate::BASE_MODIFIERS, &KEYS[..8]);
        let cores: Vec<u32> = (0..g.r.below(4)).map(|_| g.r.pick(known).id).collect();
        if g.r.one_in(3) { g.numbers(state + cstate::CORES, &cores) }
        if g.r.one_in(2) { continue }
        let country = seeds.iter().find(|seed| seed.location == Some(*place)).and_then(|seed| seed.roster_owner).unwrap_or(0);
        let hash = links.and_then(|links| links.element(country, 4)).and_then(|at| read::<u32>(g, at)).unwrap_or(0);
        let table = g.room(16 * cstate::COUNTRY_MODIFIER_STRIDE);
        let at = table + (hash as usize & 7) * cstate::COUNTRY_MODIFIER_STRIDE;
        g.u8(at + 4, 1); g.u32(at + 8, country); g.modifiers(at + 0x20, &KEYS[..8]);
        g.u64(state + cstate::COUNTRY_MODIFIERS, table as u64); g.u32(state + cstate::COUNTRY_MODIFIERS + 8, 1); g.u32(state + cstate::COUNTRY_MODIFIERS + 12, 7); g.u8(state + cstate::COUNTRY_MODIFIERS + 16, 5);
    }
    let climates: Vec<usize> = (0..4).map(|_| { let at = g.room(0x60); let factor = g.r.below(140_000) as i64; g.i64(at + 0x30, factor); at }).collect();
    let mut designs: Vec<usize> = seeds.iter().filter_map(|seed| seed.standard_template).filter(|at| *at != 0).collect();
    designs.sort_unstable();
    designs.dedup();
    for design in designs {
        for battalion in Array::read(g, design + 0xc0, 16).into_iter().flat_map(|list| (0..list.count.min(90)).filter_map(move |i| list.element(i, 16))).collect::<Vec<_>>() { let (of, special) = (g.read(battalion), g.r.below(2) as u8); if of != 0 { g.u8(of + after(0x5b7), special) } }
        let (origin, country, fallback) = (if g.r.one_in(3) { engine_native::carmy_combat_inputs::EXILE_ORIGIN } else { 1 }, if g.r.one_in(2) { 0 } else { g.r.pick(known).id }, g.r.pick(known).id);
        g.u32(design + 0x1ec, fallback); g.u32(design + 0x1f4, country); g.u32(design + 0x1f8, origin as u32);
    }
    for seed in seeds {
        let army = seed.pointer;
        for (at, some) in [(0x2e, 3), (0x24c, 5), (0x24d, 4), (0x2ae, 6)] { let value = u8::from(g.r.one_in(some)); g.u8(army + at, value) }
        for (at, below) in [(0x40, 130_000), (0x58, 9_000), (0x600, 9_000_000), (0x610, 9_000_000), (0x620, 7_000)] { let value = g.r.below(below) as i64 - below as i64 / 8; g.i64(army + at, value) }
        let (days, defence) = (g.r.below(60) as u32, if g.r.one_in(3) { 0 } else { g.r.below(400_000) as i64 });
        if let Some(stats) = seed.stat_block.filter(|stats| *stats != 0) { g.i64(stats + 0x220, defence) }
        g.u32(army + 0x498, days);
        if g.r.one_in(9) && !roots.is_empty() { let ship = g.room(16); g.u64(army + cunit::NAVAL_TRANSFER_MEMBERSHIP, ship as u64) }
        if g.r.one_in(3) {
            let way: Vec<u32> = (0..1 + g.r.below(3)).map(|_| { let place = g.r.pick(&places); read::<u32>(g, place + cprovince::ID).unwrap_or(1) }).collect();
            g.numbers(army + cunit::ORDINARY_ROUTE_DATA, &way);
        }
        let count = g.r.below(4);
        let marks = g.list(army + cunit::COMBAT_MODIFIER_DATA, count, 24);
        for i in 0..count { let (id, first, second) = (g.r.next() as u32, g.r.raw(), g.r.raw()); g.u32(marks + i * 24, id); g.i64(marks + i * 24 + 8, first); g.i64(marks + i * 24 + 16, second) }
        let used = army + carmy::ACCLIMATIZATION;
        let count = g.r.below(4);
        let entries = g.list(used + 8, count, 16);
        for i in 0..count { let (kind, weight) = (g.r.pick(&climates), g.r.pick(&[0_i64, 40_000, 40_000, 90_000])); g.u64(entries + i * 16, kind as u64); g.i64(entries + i * 16 + 8, weight) }
        let active = if g.r.one_in(4) { 0 } else { g.r.pick(&climates) };
        g.u64(used + 0x20, active as u64); g.i64(used + 0x38, 100_000);
    }
    let manager = g.read(g.state + cgame_state::STRATEGIC_AIR_MANAGER);
    let air = Array::read(g, manager + 0x30, 8);
    for country in known {
        let diplomacy = g.read(country.pointer + ccountry::DIPLOMACY_STATUS);
        if diplomacy != 0 && g.r.one_in(3) { let foes: Vec<u32> = (0..1 + g.r.below(3)).map(|_| g.r.pick(known).id).collect(); g.numbers(diplomacy + 0x98, &foes) }
        if diplomacy != 0 && g.r.one_in(4) { let holders: Vec<u32> = (0..g.r.below(4)).map(|_| g.r.pick(known).id).collect(); g.numbers(diplomacy + 0x140, &holders) }
        if !g.r.one_in(3) { continue }
        let Some(own) = air.and_then(|list| list.element(country.canonical_slot, 8)).map(|at| g.read(at)).filter(|at| *at != 0) else { continue };
        let entries = g.list(own + 0xe0, 420, 0xa0);
        for i in 0..420 { let (ours, theirs, harm) = (g.r.below(900) as i64 - 9, g.r.below(900) as i64 - 300, -(g.r.below(90_000) as i64)); g.i64(entries + i * 0xa0, ours); g.i64(entries + i * 0xa0 + 8, theirs); g.i64(entries + i * 0xa0 + 0x18, harm) }
    }
}

fn powers<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], leaders: &[usize]) {
    let kinds: Vec<usize> = (0..5).map(|i| {
        let at = g.object(0x100, engine_sites::Rva(0x2a0_13e8));
        let (cost, hours) = (g.r.below(2) as u8, g.r.next());
        g.text(at + 0x70); g.u32(at + 0x90, i); g.u8(at + 0x94, cost); g.u32(at + 0xa8, hours as u32 % 900); g.u32(at + 0xac, (hours >> 32) as u32 % 900);
        at
    }).collect();
    for country in known.iter().step_by(6) {
        let count = g.r.below(4);
        let records = g.list(country.pointer + ccountry::ACTIVE_ABILITIES, count, 0x58);
        for i in 0..count {
            let at = records + i * 0x58;
            let (kind, scope, caster, divisions, hour, phase, power) = (g.r.pick(&kinds), g.r.pick(known).id, if g.r.one_in(3) { 0 } else { g.r.pick(leaders) }, g.r.below(30) as u32, g.r.next() as u32, g.r.below(4) as u8, g.r.raw());
            g.u64(at, kind as u64); g.u32(at + 8, scope); g.u64(at + 0x10, caster as u64); g.u32(at + 0x18, divisions); g.u32(at + 0x30, hour); g.u8(at + 0x48, phase); g.i64(at + 0x50, power);
            if g.r.one_in(2) {
                let area = g.object(0x80, cstrategic_region::VTABLE_RVA);
                g.table(area + cstrategic_region::SECONDARY, cstrategic_region::SECONDARY_VTABLE_RVA); g.u32(area + cstrategic_region::ID, 1 + i as u32); g.u64(at + 0x20, area as u64);
            }
        }
    }
}
pub fn write(graft: &Graft<'_, impl Memory>, out: &mut Vec<u8>) {
    let n = |out: &mut Vec<u8>, value: usize| out.extend_from_slice(&(value as u64).to_le_bytes());
    n(out, graft.objects.len());
    for (at, bytes) in &graft.objects { n(out, *at); n(out, bytes.len()); out.extend_from_slice(bytes) }
    n(out, graft.changed.len());
    for (at, value) in &graft.changed { n(out, *at); n(out, usize::from(*value)) }
}
