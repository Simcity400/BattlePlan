//! Made-up air fights, histories, missions, raids and aces, put into the memory of the recorded run, which has none of them.
//! They lie in `AREA`, each object by itself, and words of the real memory point at them.
//! File: for each graft the number of objects u64, then address u64, length u64 and bytes of each; the number of changed
//! bytes u64, then address u64 and value u64 of each; the number of orders u64, then four numbers of each.
use super::*;
use engine_native::cnaval_combatant;
use std::collections::BTreeMap;

pub const AREA: std::ops::Range<usize> = 0x5000_0000_0000..0x5100_0000_0000;

pub struct Random(pub u64);
impl Random {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) }
    fn below(&mut self, n: usize) -> usize { (self.next() >> 8) as usize % n.max(1) }
    fn one_in(&mut self, n: usize) -> bool { self.below(n) == 0 }
    fn raw(&mut self) -> i64 { let value = self.next() as i64; if self.one_in(6) { value } else { value % 5_000_000 } }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T { of[self.below(of.len())] }
}

/// The memory of `inner` with the graft in it.
pub struct Grafted<'a, M> { pub inner: &'a M, pub objects: Vec<(usize, Vec<u8>)>, pub changed: BTreeMap<usize, u8> }
impl<M: Memory> Memory for Grafted<'_, M> {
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
        let known = self.inner.copy(address, to);
        if !known && self.changed.range(address..end).count() != to.len() { return false }
        for (at, value) in self.changed.range(address..end) { to[at - address] = *value }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

pub struct Graft<'a, M> { pub memory: Grafted<'a, M>, base: usize, state: usize, r: Random, pub orders: Vec<[u64; 4]>,
    /// The country of the player whose order is made up at the moment.
    actor: u32,
    /// The wings of raids.
    raiding: Vec<usize> }

fn site(base: usize, rva: engine_sites::Rva) -> u64 { engine_sites::at(base, rva).map_or(1, |at| at as u64) }
fn after(offset: usize) -> usize { engine_sites::after_strength(offset) }

impl<'a, M: Memory> Graft<'a, M> {
    fn room(&mut self, len: usize) -> usize {
        let at = self.memory.objects.last().map_or(AREA.start, |(at, bytes)| (at + bytes.len() + 127) & !63);
        self.memory.objects.push((at, vec![0; len]));
        at
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        if AREA.contains(&at) {
            let object = self.memory.objects.partition_point(|object| object.0 <= at) - 1;
            let (start, own) = &mut self.memory.objects[object];
            own[at - *start..at - *start + bytes.len()].copy_from_slice(bytes);
        } else { for (i, byte) in bytes.iter().enumerate() { self.memory.changed.insert(at + i, *byte); } }
    }
    fn u8(&mut self, at: usize, value: u8) { self.put(at, &[value]) }
    fn u32(&mut self, at: usize, value: u32) { self.put(at, &value.to_le_bytes()) }
    fn u64(&mut self, at: usize, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn i64(&mut self, at: usize, value: i64) { self.put(at, &value.to_le_bytes()) }
    fn table(&mut self, at: usize, rva: engine_sites::Rva) { let value = site(self.base, rva); self.u64(at, value) }
    /// An object that begins with its method table.
    fn object(&mut self, len: usize, rva: engine_sites::Rva) -> usize { let at = self.room(len); self.table(at, rva); at }
    fn header(&mut self, at: usize, data: usize, count: usize) { self.u64(at, data as u64); self.u32(at + 8, count as u32 + 3); self.u32(at + 12, count as u32) }
    /// A list of elements of `stride` bytes. Answers where they lie.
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
    /// A sorted list of modifiers with some of `keys`.
    fn modifiers(&mut self, at: usize, keys: &[u32]) {
        let mut some: Vec<u32> = keys.iter().copied().filter(|_| self.r.one_in(2)).collect();
        some.extend((0..self.r.below(4)).map(|_| self.r.below(0x700) as u32));
        some.sort_unstable();
        if !self.r.one_in(5) { some.dedup() }
        let data = self.list(at, some.len(), 16);
        for (i, key) in some.iter().enumerate() { let value = self.r.raw(); self.u32(data + i * 16, *key); self.i64(data + i * 16 + 8, value) }
    }
    fn read(&self, at: usize) -> usize { engine_native_memory::read::<u64>(&self.memory, at).unwrap_or(0) as usize }
    fn read_list(&self, at: usize, limit: usize) -> Vec<usize> {
        let Some(list) = Array::read(&self.memory, at, 8) else { return Vec::new() };
        (0..list.count.min(limit as u32)).filter_map(|i| list.element(i, 8)).map(|at| self.read(at)).collect()
    }
    /// The table in which the game finds the objects of one type by their handles.
    fn registry(&mut self, kind: u32, objects: &[(u64, usize)]) {
        use engine_native::creference_registry as registry;
        let capacity = (objects.len() * 8 / 7 + 1).next_power_of_two().max(8);
        let overflow = capacity.trailing_zeros() as usize + 2;
        let mut cells: Vec<Option<(usize, u64, usize)>> = vec![None; capacity + overflow];
        let mut count = 0;
        for &(handle, object) in objects {
            let hash = handle.rotate_left(32).wrapping_mul(engine_executable::native_values::reference_registry::HASH_MULTIPLIER);
            let mut held = (0, handle, object);
            let mut at = ((hash >> 32) as u32 ^ hash as u32) as usize & (capacity - 1);
            while at < cells.len() && held.0 <= overflow {
                match &mut cells[at] {
                    empty @ None => { *empty = Some(held); count += 1; break }
                    Some(own) => if own.0 < held.0 { std::mem::swap(own, &mut held) },
                }
                at += 1; held.0 += 1;
            }
        }
        let entries = self.room((cells.len() + 1) * 24);
        for (i, cell) in cells.iter().enumerate() {
            if let Some((distance, handle, object)) = cell { self.u8(entries + i * 24 + 4, *distance as u8 + 1); self.u64(entries + i * 24 + 8, *handle); self.u64(entries + i * 24 + 16, *object as u64) }
        }
        self.u8(entries + cells.len() * 24 + 4, 0xff);
        let table = self.room(0x20);
        self.u64(table + 8, entries as u64); self.u32(table + 0x10, count); self.u32(table + 0x14, capacity as u32 - 1); self.u8(table + 0x18, overflow as u8);
        let root = site(self.base, registry::LOW_ROOTS_RVA) as usize + kind as usize * 8;
        self.u64(root, table as u64);
    }

    // ---- what a country remembers of its fights

    fn window(&mut self, history: usize, capacity: usize) -> usize {
        let at = self.object(0x40, engine_native_parts::loop_history_window::VTABLE_RVA);
        let current = self.r.below(capacity);
        let data = self.list(at + 8, capacity, 8);
        for slot in 0..capacity {
            let record = self.room(0x20);
            let values = self.list(record, 89, 8);
            if !self.r.one_in(3) { for channel in 0..89 { if self.r.one_in(2) { let value = self.r.raw(); self.i64(values + channel * 8, value) } } }
            self.u64(record + 0x18, history as u64);
            self.u64(data + slot * 8, record as u64);
            if slot == current { self.u64(at + 0x30, record as u64) }
        }
        let wrapped = u8::from(self.r.one_in(2));
        self.u32(at + 0x20, capacity as u32); self.u32(at + 0x24, current as u32); self.u8(at + 0x28, wrapped); self.u64(at + 0x38, history as u64);
        at
    }
    fn history(&mut self) -> usize {
        let at = self.object(0x40, cloop_history::VTABLE_RVA);
        let daily = if self.r.one_in(12) { 7 } else { cloop_history::DAILY_WINDOW_CAPACITY as usize };
        let monthly = 1 + self.r.below(12);
        let yearly = 1 + self.r.below(5);
        for (level, capacity) in [daily, monthly, yearly].into_iter().enumerate() { let window = self.window(at, capacity); self.u64(at + 0x10 + level * 8, window as u64) }
        let roll_up = self.r.below(2) as u32;
        self.u64(at + 0x28, at as u64); self.u32(at + 0x30, roll_up); self.u32(at + 0x34, 89);
        at
    }
    fn holder(&mut self, owner: u32, wings: &[cair_wing::Source], variants: &[usize], hour: i32) -> usize {
        let at = self.object(0x40, combat::VTABLE_RVA);
        self.u32(at + 0x38, owner);
        for side in [8, 0x20] {
            let count = self.r.below(9);
            let data = self.list(at + side, count, 0x98);
            let mut date = hour - 24 * count as i32;
            for i in 0..count {
                let record = data + i * 0x98;
                date += self.r.below(3) as i32 * 24;
                self.table(record, engine_air_history::sair_wing_combat_data::VTABLE_RVA);
                let wing = self.r.pick(wings).row;
                let (planes, mask, flags, attributed) = (self.r.below(200) as u32, 1 << self.r.below(18), self.r.next(), self.r.below(90) as u32);
                self.u32(record + 8, (wing.id >> 32) as u32); self.u32(record + 12, date as u32); self.u32(record + 0x10, planes); self.u32(record + 0x14, mask);
                self.u8(record + 0x18, flags as u8 & 1); self.u8(record + 0x19, (flags >> 1) as u8 & 1); self.u8(record + 0x90, (flags >> 2) as u8 & 1); self.u32(record + 0x50, attributed);
                for channel in [0x20, 0x38] {
                    let some = self.r.below(4);
                    let entries = self.list(record + channel, some, 0x18);
                    for i in 0..some {
                        let (cause, amount) = (self.r.below(9) as u32, self.r.raw());
                        self.table(entries + i * 0x18, engine_air_history::sdamage_entry::VTABLE_RVA); self.u32(entries + i * 0x18 + 8, cause); self.i64(entries + i * 0x18 + 16, amount);
                    }
                }
                self.pool(record + 0x58, variants);
            }
        }
        at
    }
    /// A pool of equipment, and behind it how much of each kind there is.
    fn pool(&mut self, at: usize, variants: &[usize]) {
        self.table(at, engine_sites::Rva(0x27c_6ec8));
        let count = if variants.is_empty() { 0 } else { self.r.below(5) };
        let items = self.list(at + 0x20, count, 16);
        let mut kinds = Vec::new();
        for i in 0..count {
            let (variant, amount) = (self.r.pick(variants), if self.r.one_in(6) { 0 } else { self.r.raw().wrapping_abs() });
            self.u64(items + i * 16, variant as u64); self.i64(items + i * 16 + 8, amount);
            kinds.push(self.read(variant + after(0x3f0)));
        }
        kinds.retain(|kind| *kind != 0);
        let totals = self.list(at + 8, kinds.len(), 24);
        for (i, kind) in kinds.iter().enumerate() { let amount = self.r.raw(); self.u64(totals + i * 24, *kind as u64); self.i64(totals + i * 24 + 16, amount) }
    }
}

/// Keys that the operands of a raid and the speeds ask for.
fn keys() -> Vec<u32> {
    use engine_executable::modifier_keys::*;
    vec![
        AIR_DEFENCE_FACTOR, AIR_AGILITY_FACTOR, AIR_NIGHT_PENALTY, AIR_WEATHER_PENALTY, AIR_STRATEGIC_BOMBER_BOMBING_FACTOR, AIR_ACE_BONUSES_FACTOR, AIR_HOME_DEFENCE_FACTOR, AIR_POWER_PROJECTION_FACTOR,
        AIR_STRATEGIC_BOMBER_DEFENCE_FACTOR, AIR_STRATEGIC_BOMBER_NIGHT_PENALTY, AIR_CARRIER_NIGHT_PENALTY_REDUCTION_FACTOR, ACE_EFFECTIVENESS_FACTOR, AIR_MAXIMUM_SPEED_FACTOR,
        AIR_RANGE_FACTOR, AIR_FUEL_CONSUMPTION_FACTOR, AIR_ATTACK_FACTOR,
    ]
}

pub fn graft<'a, M: Memory>(inner: &'a M, base: usize, state: usize, hour: i32, seed: u64, exe: &Classes) -> Graft<'a, M> {
    let mut g = Graft { memory: Grafted { inner, objects: Vec::new(), changed: BTreeMap::new() }, base, state, r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), orders: Vec::new(), actor: 0, raiding: Vec::new() };
    let countries = ccountry::Reader::new(inner, base, state).expect("the recorded run has countries");
    let known: Vec<Country> = (1..countries.count()).filter_map(|slot| countries.at(slot).ok().flatten()).collect();
    let mut roots = Vec::new();
    let _ = air_kamikaze::country_air_roots(inner, base, state, 0, 1, &mut roots);
    let (mut rows, mut wings) = (Vec::new(), Vec::new());
    let walk = cair_wing::walk_shared(inner, base, state, Buffer::Growing(&mut rows), Buffer::Growing(&mut wings), |_, _, _, _| {});
    wings.truncate(len(walk.sources));
    let mut variants: Vec<usize> = wings.iter().filter_map(|wing| cair_wing::equipment_pool(inner, base, wing.pointer).ok()).filter_map(|list| list.element(0, 16)).filter_map(|at| pointer(inner, at)).collect();
    variants.sort_unstable();
    variants.dedup();
    let areas: Vec<usize> = (0..12).map(|i| { let at = g.object(0x100, engine_native::cstrategic_region::VTABLE_RVA); g.table(at + 8, engine_native::cstrategic_region::SECONDARY_VTABLE_RVA); g.u32(at + 0x58, i * 5 + 1); at }).collect();
    places(&mut g, &known, &areas, &wings);
    weather(&mut g, &areas);
    for country in &known { g.modifiers(country.pointer + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, &keys()) }
    let armies = armies(&mut g, &known);
    let raids = raids(&mut g, &known, &wings, &variants, &armies, hour);
    let aces = aces(&mut g, &known, &wings);
    flights(&mut g, &roots, &wings, &areas, &aces, &raids);
    fuel(&mut g, &wings, &areas);
    for _ in 0..5 {
        let slot = 1 + g.r.below(roots.len() - 1);
        if roots[slot] == 0 { continue }
        let count = 1 + g.r.below(70);
        let histories: Vec<u64> = (0..count).map(|_| if g.r.one_in(9) { g.history() as u64 } else { 0 }).collect();
        g.pointers(roots[slot] + 0x158, &histories);
        let count = 1 + g.r.below(70);
        let holders: Vec<u64> = (0..count).map(|_| if g.r.one_in(7) { g.holder(slot as u32, &wings, &variants, hour) as u64 } else { 0 }).collect();
        g.pointers(roots[slot] + 0x170, &holders);
    }
    patrols(&mut g, &known);
    people(&mut g, &known);
    orders(&mut g, &known, exe);
    g
}

fn places<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], areas: &[usize], wings: &[cair_wing::Source]) {
    use engine_native::{cbuilding, cprovince, cstate};
    let mut kinds: Vec<usize> = Vec::new();
    for i in 0..5 { let at = g.object(0x510, engine_native_parts::cbuilding_template::VTABLE_RVA); let active = u8::from(!g.r.one_in(4)); g.u32(at + 8, 100 + i); g.u8(at + 0x20, active); g.u32(at + 0x2e0, i); kinds.push(at) }
    let database = g.room(0x240);
    let listed: Vec<u64> = kinds.iter().map(|kind| *kind as u64).collect();
    g.pointers(database + 0x40, &listed); g.pointers(database + 0x220, &listed);
    let singleton = site(g.base, engine_native_parts::cbuilding_database::SINGLETON_RVA) as usize;
    g.u64(singleton, database as u64);
    let states: Vec<usize> = (0..8).map(|_| g.object(0x920, cstate::VTABLE_RVA)).collect();
    let provinces: Vec<usize> = (0..40).map(|_| g.object(0x210, cprovince::VTABLE_RVA)).collect();
    let status = |g: &mut Graft<'_, M>, at: usize, id: u32, flags: u32| {
        g.table(at, engine_sites::Rva(0x2a1_5510));
        let country = g.r.pick(known).id;
        g.u32(at + 0x68, flags); g.u32(at + 0x6c, id); g.u32(at + 0x70, country);
        let (mut own, mut indices) = (Vec::new(), Vec::new());
        for (i, kind) in kinds.iter().enumerate() {
            if g.r.one_in(2) { indices.push(u32::MAX); continue }
            let building = g.object(0x1f0, cbuilding::VTABLE_RVA);
            let level = g.r.next() as u32;
            g.u32(building + 8, 100 + i as u32); g.u32(building + 0x40, level); g.u64(building + 0x1d8, at as u64); g.u64(building + 0x1e0, *kind as u64);
            indices.push(own.len() as u32);
            own.push(building as u64);
        }
        g.numbers(at + 0x20, &indices); g.pointers(at + 0x38, &own);
    };
    for (i, &at) in states.iter().enumerate() {
        let template = g.room(0x160);
        let (x, y, resistance, owner, holder) = (g.r.below(5000) as u32, g.r.below(5000) as u32, g.r.raw(), g.r.pick(known).id, if g.r.one_in(3) { g.r.pick(known).id } else { g.r.pick(wings).row.owner });
        g.u32(template + 0x148, x); g.u32(template + 0x14c, y);
        let own: Vec<u64> = provinces.iter().skip(i * 5).take(if i == 7 { 0 } else { 5 }).map(|at| *at as u64).collect();
        g.pointers(at + 0x18, &own); g.u64(at + 0x30, template as u64); g.u32(at + 0x58, i as u32 + 1);
        let cores: Vec<u32> = (0..g.r.below(4)).map(|_| g.r.pick(known).id).collect();
        g.numbers(at + 0xb0, &cores); g.u32(at + 0xc8, owner); g.u32(at + 0xcc, holder); g.i64(at + 0x278, resistance);
        status(g, at + 0x120, i as u32 + 1, 0);
    }
    for (i, &at) in provinces.iter().enumerate() {
        let definition = g.room(0x100);
        let (x, y, sea, port, holder) = (g.r.below(5000) as u32, g.r.below(5000) as u32, 1 + g.r.below(40) as u32, g.r.below(2) as u8, g.r.pick(known).id);
        g.u32(definition + 0xb8, x); g.u32(definition + 0xbc, y); g.u32(definition + 0xc8, sea); g.u8(definition + 0xd2, port);
        let area = if g.r.one_in(12) { 0 } else { g.r.pick(areas) };
        g.u32(at + 0xa4, i as u32 + 1); g.u64(at + 0xb8, definition as u64); g.u64(at + 0xc0, states[(i / 5).min(7)] as u64); g.u64(at + 0xc8, area as u64); g.u32(at + 0x188, holder);
        status(g, at + 0x190, i as u32 + 1, 1);
    }
    let with_none = |of: &[usize]| std::iter::once(0).chain(of.iter().map(|at| *at as u64)).collect::<Vec<u64>>();
    let state = g.state;
    g.pointers(state + 0x2b0, &with_none(&provinces)); g.pointers(state + 0x2c8, &with_none(&states));
}

/// Where `places` put them.
const PROVINCES: usize = 0x2b0;
const STATES: usize = 0x2c8;
fn place<M: Memory>(g: &mut Graft<'_, M>, list: usize) -> usize { let all = g.read_list(g.state + list, 100); let at = 1 + g.r.below(all.len() - 1); all[at] }
fn building<M: Memory>(g: &mut Graft<'_, M>) -> usize {
    let status = if g.r.one_in(2) { place(g, PROVINCES) + 0x190 } else { place(g, STATES) + 0x120 };
    let all = g.read_list(status + 0x38, 20);
    if all.is_empty() { 0 } else { g.r.pick(&all) }
}

const GROUP: u64 = 66;
const ARMY: u64 = 70;
const LEADER: u64 = 71;
const TEMPLATE: u64 = 72;
const SHIP: u64 = 51;
const ACE: u64 = 73;
const WING: u64 = 69;
const BASE: u64 = 65;

fn name<M: Memory>(g: &mut Graft<'_, M>, ship: usize, templates: &[(u64, usize)], groups: &[usize]) -> usize {
    use engine_native::cname_group_member as member;
    let at = g.object(0xb0, member::VTABLE_RVA);
    let (kind, order, flags) = (g.r.below(3) as u32, g.r.below(300) as u32, g.r.next());
    g.u32(at + 8, kind); g.text(at + 0x10); g.text(at + 0x60); g.u32(at + 0x80, order); g.text(at + 0x88);
    if g.r.one_in(2) { g.put(at + 0x88, &[0; 24]); g.u64(at + 0xa0, 15) }
    g.u8(at + 0xa8, flags as u8 & 1); g.u8(at + 0xa9, (flags >> 1) as u8 & 1);
    let of = if g.r.one_in(4) { 9u64 << 32 | TEMPLATE } else { g.r.pick(templates).0 };
    g.u64(at + 0x58, of); g.u64(at + 0x40, ship as u64);
    if g.r.one_in(2) {
        let design = g.object(after(0x480) + 8, engine_sites::Rva(0x29c_e250));
        let group = g.r.pick(groups);
        g.u64(design + after(0x480), group as u64); g.u64(at + 0x50, design as u64);
    }
    at
}

/// Armies by their handles, with their figures and names; ships, leaders and division templates beside them.
fn armies<M: Memory>(g: &mut Graft<'_, M>, known: &[Country]) -> Vec<u64> {
    use engine_native::{carmy, carmy_leader, cname_group_member as member, cship, ctask_force, creferenced_division_template as template};
    let groups: Vec<usize> = (0..3).map(|_| { let at = g.object(0x60, member::GROUP_VTABLE_RVA); g.text(at + 8); at }).collect();
    let templates: Vec<(u64, usize)> = (1..4u64).map(|i| { let at = g.object(0x1e0, template::VTABLE_RVA); let group = if i == 3 { 0 } else { groups[0] }; g.u64(at + 0x1d0, group as u64); (i << 32 | TEMPLATE, at) }).collect();
    let mut armies = Vec::new();
    for i in 1..=8u64 {
        let at = g.object(0x620, carmy::VTABLE_RVA);
        let stats = g.room(after(0x2a0));
        for offset in (0..0x2a0).step_by(8) { let value = g.r.raw(); g.i64(stats + offset, value) }
        let own = name(g, 0, &templates, &groups);
        let (owner, raid) = (g.r.pick(known).id, (1 + g.r.below(9) as u64) << 32 | u64::from(craid_instance::REFERENCE_TYPE_VALUE));
        g.u64(at + 0x138, stats as u64); g.u32(at + 0x1d8, owner); g.u64(at + 0x32c, raid); g.u64(at + 0x340, own as u64);
        for offset in [0x420, 0x428, 0x430] { let value = g.r.raw(); g.i64(at + offset, value) }
        let count = g.r.below(4);
        let data = g.list(at + 0x3e0, count, 8);
        for i in 0..count { let value = g.r.below(9000) as u32; g.u32(data + i * 8 + 4, value) }
        armies.push((i << 32 | ARMY, at + 0x10));
    }
    let leaders: Vec<_> = (1..4u64).map(|i| { let at = g.object(0x1068, carmy_leader::VTABLE_RVA); let captor = if i == 1 { 0 } else { g.r.pick(known).id }; g.u32(at + 0x105c, captor); (i << 32 | LEADER, at) }).collect();
    let ships: Vec<_> = (0x7000..0x7004u64).map(|i| {
        let at = g.object(after(0x920), cship::VTABLE_RVA);
        let task = g.object(0x3a0, ctask_force::VTABLE_RVA);
        let (location, mission) = (place(g, PROVINCES), g.r.below(12) as u32);
        g.u64(task + 0x1f0, location as u64); g.u32(task + 0x374, mission);
        g.u64(at + after(0x728), task as u64);
        let own = name(g, at, &templates, &groups);
        g.u64(at + 8, i << 32 | SHIP); g.u64(at + after(0x818), own as u64);
        (i << 32 | SHIP, at)
    }).collect();
    let bases: Vec<_> = (0x7000..0x7006u64).map(|i| {
        let at = g.object(0x90, cair_base::VTABLE_RVA);
        let (home, kind, own) = (place(g, STATES), g.r.below(3) as u32, if g.r.one_in(2) { 0 } else { place(g, PROVINCES) });
        let ship = if g.r.one_in(3) { g.r.pick(&ships) } else { (0, 0) };
        g.u64(at + 8, i << 32 | BASE); g.u32(at + 0x7c, kind); g.u64(at + 0x60, ship.0);
        if ship.0 == 0 || g.r.one_in(3) { g.u64(at + 0x68, home as u64); g.u64(at + 0x70, own as u64) }
        (i << 32 | BASE, at)
    }).collect();
    for (nth, ship) in ships.iter().enumerate() { if nth != 3 { g.u64(ship.1 + after(0x730), bases[nth].1 as u64) } }
    let (mut bases, mut ships) = (bases, ships);
    let manager = g.read(g.state + STRATEGIC_AIR_MANAGER);
    for list in [0x90, 0xd8] {
        for at in g.read_list(manager + list, 2000) {
            if at == 0 { continue }
            let (handle, host) = (g.read(at + 8) as u64, g.read(at + 0x60) as u64);
            bases.push((handle, at));
            if host != 0 && let Ok(Some(ship)) = engine_native::creference_registry::resolve(g.memory.inner, g.base, host) { ships.push((host, ship)) }
        }
    }
    for _ in 0..25 { let at = place(g, PROVINCES); let some: Vec<u64> = (0..g.r.below(4)).map(|_| g.r.pick(&armies).1 as u64 - 0x10).collect(); g.pointers(at + 0x110, &some) }
    g.registry(ARMY as u32, &armies); g.registry(LEADER as u32, &leaders); g.registry(TEMPLATE as u32, &templates); g.registry(SHIP as u32, &ships); g.registry(BASE as u32, &bases);
    armies.iter().map(|army| army.0).collect()
}

fn raids<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], wings: &[cair_wing::Source], variants: &[usize], armies: &[u64], hour: i32) -> Vec<u64> {
    use engine_native_parts::{cgame_date_layout as date, craid_system_layout as system};
    let object = g.read(g.state + engine_native::cgame_state::RAID_SYSTEM);
    let statuses = g.read(object + system::COUNTRY_STATUSES);
    let kinds = g.read_list(statuses + 0xb0 + 0x68, 30);
    let mut raids = Vec::new();
    for _ in 0..6 {
        let owner = g.r.pick(known);
        let parent = statuses + owner.canonical_slot as usize * 0xb0;
        let count = g.r.below(4);
        let mut own = Vec::new();
        for _ in 0..count {
            let id = 1 + raids.len() as u64;
            let at = g.object(0x1e0, craid_instance::VTABLE_RVA);
            let handle = id << 32 | u64::from(craid_instance::REFERENCE_TYPE_VALUE);
            let phase = g.r.pick(&[1u32, 2, 3, 4, 4, 4, 5, 5]);
            let (outcome, wait, travelled, kind, nukes) = (g.r.below(6) as u32, g.r.below(500) as u32, g.r.raw(), if g.r.one_in(9) { 0 } else { g.r.pick(&kinds) }, g.r.below(3) as u32);
            g.u64(at + 8, handle); g.u32(at + 0x38, phase); g.u32(at + 0x3c, outcome); g.u32(at + 0x44, wait); g.i64(at + 0x50, travelled); g.u64(at + 0x58, owner.pointer as u64); g.u64(at + 0x98, kind as u64); g.u32(at + 0x150, nukes);
            target(g, at + 0xa0);
            if g.r.one_in(3) { let army = g.r.pick(armies); g.u64(at + 0xc8, army) } else if !g.r.one_in(9) { let wing = g.r.pick(wings); figures(g, wing.pointer); g.u64(at + 0xd0, wing.row.id) }
            source(g, at + 0xd8, known);
            g.pool(at + 0x110, variants);
            let (seen, ended, victim) = (g.r.below(2) as u8, phase == 5 && !g.r.one_in(8), g.r.pick(known).id);
            g.u8(at + 0x190, seen);
            g.table(at + 0x198, date::VTABLE_RVA); g.table(at + 0x1a8, date::PERSISTENT_VTABLE_RVA);
            let end = hour - g.r.below(4) as i32;
            g.u32(at + 0x1a0, end as u32); g.u8(at + 0x1b0, u8::from(ended));
            let shown: Vec<u32> = (0..g.r.below(5)).map(|_| g.r.pick(known).id).collect();
            g.numbers(at + 0x1b8, &shown);
            if g.r.one_in(2) { let odd = g.r.below(9); g.u32(at + 0x1d0, match odd { 0 => 0xffff_ff00, 1 => 70_000, _ => victim }) }
            own.push(at as u64);
            raids.push((handle, at));
        }
        g.pointers(parent + 0x18, &own);
        let count = g.r.below(5);
        let rests = g.list(parent + 0x48, count, 0x40);
        for i in 0..count {
            let at = rests + i * 0x40;
            let (kind, days) = (g.r.pick(&kinds), g.r.below(100) as u32);
            g.table(at, engine_sites::Rva(0x2a4_6878)); g.u64(at + 8, kind as u64); target(g, at + 0x10); g.u32(at + 0x38, days);
        }
    }
    g.registry(craid_instance::REFERENCE_TYPE_VALUE, &raids);
    raids.iter().map(|raid| raid.0).collect()
}
/// The figures of a wing, its own and those for missions, of which the recorder read only some.
fn figures<M: Memory>(g: &mut Graft<'_, M>, wing: usize) {
    let stride = engine_native::air_wing_mission_stats::mission_stat_stride();
    for at in (0..0x270).step_by(8) { let value = g.r.raw(); g.i64(wing + 0x390 + at, value) }
    let roster = wing + after(0x968);
    let data = g.list(roster, 3, stride);
    for at in (0..3 * stride).step_by(8) { let value = g.r.raw(); g.i64(data + at, value) }
    for mission in 0..24 { let index = g.r.pick(&[0u8, 1, 2, 0xff]); g.u8(roster + 0x18 + mission, index) }
    g.modifiers(wing + 0x238, &keys());
    g.raiding.push(wing);
}
fn target<M: Memory>(g: &mut Graft<'_, M>, at: usize) {
    match g.r.below(5) {
        0 => { let building = building(g); g.u64(at, building as u64) }
        1 => { let place = place(g, PROVINCES); g.u64(at + 8, place as u64) }
        2 => { let place = place(g, STATES); g.u64(at + 0x10, place as u64) }
        3 => { let leader = (1 + g.r.below(4) as u64) << 32 | LEADER; g.u64(at + 0x18, leader); let place = place(g, PROVINCES); if g.r.one_in(2) { g.u64(at + 0x20, place as u64) } }
        _ => {}
    }
}
fn source<M: Memory>(g: &mut Graft<'_, M>, at: usize, known: &[Country]) {
    if g.r.one_in(8) { return }
    let (kind, province, ship, country, building) = (g.r.below(4) as u32, place(g, PROVINCES), (0x7000 + g.r.below(5) as u64) << 32 | SHIP, g.r.pick(known).id, g.r.next() as u32 % 50);
    g.u32(at, kind); g.u8(at + 4, 1); g.u64(at + 8, province as u64); g.u64(at + 0x10, ship); g.u32(at + 0x18, country); g.u32(at + 0x28, building); g.u32(at + 0x2c, building + 1); g.u32(at + 0x30, country);
}

fn aces<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], wings: &[cair_wing::Source]) -> Vec<u64> {
    let wanted = keys();
    let kinds: Vec<usize> = (0..5).map(|_| { let at = g.room(0x100); g.text(at + 8); g.modifiers(at + 0x48, &wanted); at }).collect();
    let gui = g.object(0xe00, engine_native_parts::cgame_gui::VTABLE_RVA);
    for at in [cace::GUI_MALE_PORTRAIT_POOLS, cace::GUI_FEMALE_PORTRAIT_POOLS] {
        let pools = g.list(gui + at, 460, 24);
        for slot in 0..460 {
            let count = if g.r.one_in(2) { 0 } else { g.r.below(4) };
            let texts = g.list(pools + slot * 24, count, 32);
            for i in 0..count { g.text(texts + i * 32) }
        }
    }
    let singleton = site(g.base, engine_native_parts::cgui::SINGLETON_RVA) as usize;
    g.u64(singleton, gui as u64);
    let mut aces = Vec::new();
    for _ in 0..12 {
        let owner = g.r.pick(known);
        g.text(owner.pointer + 0x1050);
        let mut own = Vec::new();
        for _ in 0..g.r.below(5) {
            let at = g.object(0x190, cace::VTABLE_RVA);
            let handle = (1 + aces.len() as u64) << 32 | ACE;
            let (mask, wing, alive, kill, killer, by, handled, gender, index) =
                (g.r.next() as u32 & 0xf, if g.r.one_in(4) { 0 } else { g.r.pick(wings).row.id }, u8::from(!g.r.one_in(4)), g.r.below(4) as u32, g.r.next(), g.r.pick(known).id, g.r.below(2) as u8, g.r.below(2) as u8, g.r.below(9) as i32 - 2);
            let kind = if g.r.one_in(5) { 0 } else { g.r.pick(&kinds) };
            g.u64(at + 8, handle); g.u32(at + cace::AIRCRAFT_TYPE_MASK, mask); g.modifiers(at + cace::MODIFIERS, &wanted); g.u64(at + cace::OWNER_COUNTRY, owner.pointer as u64); g.u64(at + cace::ASSIGNED_WING_REFERENCE, wing);
            for name in [cace::NAME, cace::SURNAME, cace::CALLSIGN] { g.text(at + name) }
            g.u8(at + cace::PORTRAIT_GENDER, gender); g.u32(at + cace::PORTRAIT_GENDER + 4, index as u32); g.u8(at + cace::ALIVE, alive); g.u32(at + cace::KILL_TYPE, kill); g.u64(at + cace::KILLER_ACE_REFERENCE, killer);
            g.u32(at + cace::KILLER_COUNTRY, by); g.u8(at + cace::HANDLED, handled); g.u64(at + cace::TYPE_DEFINITION, kind as u64);
            own.push(at as u64);
            aces.push((handle, at));
        }
        g.pointers(owner.pointer + 0x12d8, &own);
    }
    g.registry(ACE as u32, &aces);
    aces.iter().map(|ace| ace.0).collect()
}

/// The weather of every region and the sun over every province, and what the game's rules say about fuel.
fn weather<M: Memory>(g: &mut Graft<'_, M>, areas: &[usize]) {
    use engine_native::cweather_manager as weather;
    use engine_native_parts::air_fuel_defines as defines;
    const CLOCK: usize = 0x330;
    let wanted = keys();
    let manager = g.object(0x400, weather::VTABLE_RVA);
    for i in 0..3 { let value = g.r.below(90_000) as i64; g.i64(manager + 0x350 + i * 8, value) }
    let skies = g.list(manager + 0x40, 60, 0x160);
    for i in 0..60 { g.modifiers(skies + i * 0x160 + 0x58, &wanted) }
    let clocks = g.list(manager + 0x370, 41, CLOCK);
    for i in 0..41 {
        for at in (0..0x248).step_by(8) { let value = g.r.below(200_000) as i64 - 50_000; g.i64(clocks + i * CLOCK + at, value) }
        g.modifiers(clocks + i * CLOCK + 0x280, &wanted);
    }
    let state = g.state;
    g.u64(state + 0x688, manager as u64);
    let provinces = g.read_list(state + PROVINCES, 100);
    let listed: Vec<u64> = areas.iter().map(|at| *at as u64).collect();
    g.pointers(state + 0x2e0, &listed);
    for (slot, &at) in areas.iter().enumerate() {
        let own: Vec<u64> = (0..g.r.below(5)).map(|_| g.r.pick(&provinces[1..]) as u64).collect();
        let slot = if g.r.one_in(20) { slot as u32 + 1 } else { slot as u32 };
        g.u32(at + 0x60, slot); g.pointers(at + 0x18, &own);
    }
    for (rva, most) in [(defines::AIR_WEIGHT_RVA, 300_000), (defines::CONTEXT_THRESHOLD_RVA, 100_000), (defines::ACE_COUNT_RVA, 9_000_000), (defines::ACE_CAP_RVA, 200_000), (defines::CONTEXT_SUBTRACT_RVA, 60_000), (defines::CONTEXT_SCALE_RVA, 300_000)] {
        let value = g.r.below(most) as i64;
        let at = site(g.base, rva) as usize;
        g.i64(at, value);
    }
    for (rva, count) in [(defines::MISSION_COSTS_RVA, 20), (defines::CAPACITY_THRESHOLDS_RVA, 4)] {
        let at = site(g.base, rva) as usize;
        let data = g.list(at, count, 8);
        for i in 0..count { let value = g.r.below(150_000) as i64; g.i64(data + i * 8, value) }
    }
}

/// Gives the wings on ships something to burn fuel for.
fn fuel<M: Memory>(g: &mut Graft<'_, M>, wings: &[cair_wing::Source], areas: &[usize]) {
    use engine_native_parts::{air_mission as mission, ccountry_air_container as container};
    let mut rows = Vec::new();
    let _ = cair_base::walk(g.memory.inner, g.base, g.state, &mut rows);
    let manager = g.read(g.state + STRATEGIC_AIR_MANAGER);
    for base in g.read_list(manager + 0xd8, 400) {
        for container in g.read_list(base + cair_base::COUNTRY_CONTAINERS, 500) {
            if container == 0 { continue }
            for at in [container::FUEL_DEMAND_RAW, container::FUEL_ALLOCATED_RAW, container::CAPACITY_RAW] { let value = g.r.raw(); g.i64(container + at, value) }
        }
    }
    for wing in wings {
        if !rows.iter().any(|base| base.state.is_none() && base.id == wing.row.air_base) || g.r.one_in(4) { continue }
        let at = wing.pointer + 0x90;
        // A wing whose mission is on a list keeps it.
        if g.read(at + mission::REGION) != 0 && !g.r.one_in(300) { continue }
        let trains = g.r.one_in(2);
        let (kind, mode, class, planes, area, table) = (g.r.below(18), g.r.below(3) as u8, g.r.below(4) as u32, g.r.below(100) as u32, g.r.pick(areas), site(g.base, mission::VTABLE_RVA));
        g.u64(at, table); g.u32(at + mission::CURRENT_TYPE, if trains { 0 } else { 1 << kind }); g.u32(at + mission::ENABLED_MASK, if trains { 0x800 } else { 1 << kind });
        g.u8(at + mission::CONTEXT_MODE, mode); g.u32(at + mission::CAPACITY_CLASS, class); g.u32(at + mission::EFFECTIVE_AIRCRAFTS, planes); g.u64(at + mission::WING, wing.pointer as u64);
        let nowhere = g.r.one_in(9);
        g.u64(at + mission::REGION, if nowhere { 0 } else { area as u64 });
        if trains { g.u32(wing.pointer + 0x60, 5); g.u32(wing.pointer + 0x64, 4 + 3 * g.r.0 as u32 % 9); g.u8(wing.pointer + 0x79, 0); g.u64(wing.pointer + 0x48, 0) }
        // What the collector did not read on that day: the kind of the ship and how many planes its deck takes.
        let definition = g.read(wing.pool + engine_native_parts::cair_wing_pool::DEFINITION);
        for i in 0..4 { let value = g.r.below(120) as u32; g.u32(definition + after(0x600) + i * 4, value) }
        let base = g.read(wing.pool + engine_native_parts::cair_wing_pool::AIR_BASE_REFERENCE) as u64;
        let Ok(Some(base)) = engine_native::creference_registry::resolve(&g.memory, g.base, base) else { continue };
        let host = g.read(base + 0x60) as u64;
        let Ok(Some(ship)) = engine_native::creference_registry::resolve(&g.memory, g.base, host) else { continue };
        let (formation, modules, current) = (if g.r.one_in(4) { 0x80u8 } else { 1 }, g.r.below(2) as u8, u8::from(!g.r.one_in(5)));
        g.u8(ship + after(0x628), formation); g.u8(ship + after(0x801), modules); g.u8(ship + after(0x801) + 1, current);
    }
}

/// Sends wings on missions, and gives some an ace or a raid.
fn flights<M: Memory>(g: &mut Graft<'_, M>, roots: &[usize], wings: &[cair_wing::Source], areas: &[usize], aces: &[u64], raids: &[u64]) {
    use engine_native_parts::air_mission as mission;
    let mut sent: BTreeMap<usize, BTreeMap<u32, Vec<u64>>> = BTreeMap::new();
    let table = site(g.base, mission::VTABLE_RVA);
    let wanted = keys();
    let groups: Vec<(u64, usize)> = (1..4u64).map(|i| { let at = g.object(0x40, engine_native::corders_group::VTABLE_RVA); let handle = i << 32 | GROUP; g.u64(at + 8, handle); (handle, at) }).collect();
    // The game no longer finds the last one.
    g.registry(GROUP as u32, &groups[..2]);
    for at in g.raiding.clone() { if !aces.is_empty() && !g.r.one_in(3) { let ace = g.r.pick(aces); g.u64(at + 0x2e8, ace) } }
    for _ in 0..90 {
        let wing = g.r.pick(wings);
        let at = wing.pointer;
        let (own, foreign, lost, learnt, theatre, group, vetoed) =
            (g.r.below(5000) as u32, g.r.pick(wings).row.owner, g.r.below(90) as u32, g.r.raw(), g.r.next(), if g.r.one_in(4) { 0 } else { g.r.pick(&groups).1 as u64 }, u8::from(g.r.one_in(8)));
        g.u32(at + 0x80, own); g.u32(at + after(0x9c8), foreign); g.u32(at + 0x84, lost); g.i64(at + 0x218, learnt); g.u64(at + 0x40, theatre); g.u64(at + after(0x9b8), group); g.u8(at + 0x79, vetoed);
        if !aces.is_empty() && g.r.one_in(2) { let ace = g.r.pick(aces); g.u64(at + 0x2e8, ace) }
        if !raids.is_empty() && g.r.one_in(2) { let raid = g.r.pick(raids); g.u64(at + after(0xa2c), raid) }
        let handle = (0x7000 + g.r.below(7) as u64) << 32 | BASE;
        if g.r.one_in(3) { g.u64(at + 0x48, handle) }
        g.modifiers(at + 0x238, &wanted); g.text(at + after(0x998));
        let country = g.r.below(90) as u32;
        // One mission that belongs to another country than its list refuses them all.
        let flies_for_others = g.r.one_in(9);
        if flies_for_others { g.u32(at + after(0x9c4), country) }
        let numbers = sent.entry(wing.row.owner_slot as usize).or_default();
        if numbers.values().any(|list| list.contains(&(at as u64 + 0x90))) || g.r.one_in(4) || flies_for_others && !g.r.one_in(60) { continue }
        let area = g.r.below(areas.len());
        let (kind, context, class, active, planes) = (g.r.below(18), g.r.below(3) as u8, g.r.below(3) as u32, g.r.below(2) as u8, g.r.below(100) as u32);
        let more = if g.r.one_in(3) { 1 << g.r.below(18) } else { 0 };
        let able = g.r.next() as u32 >> 14;
        g.u32(at + 0x30, able);
        let at = at + 0x90;
        g.u64(at, table); g.u32(at + mission::ENABLED_MASK, 1 << kind | more); g.u32(at + mission::CURRENT_TYPE, kind as u32); g.u8(at + mission::CONTEXT_MODE, context);
        g.u32(at + mission::CAPACITY_CLASS, class); g.u8(at + mission::ACTIVE, active); g.u64(at + mission::WING, wing.pointer as u64); g.u64(at + mission::REGION, areas[area] as u64); g.u32(at + mission::EFFECTIVE_AIRCRAFTS, planes);
        numbers.entry(area as u32 * 5 + 1).or_default().push(at as u64);
    }
    let bases: Vec<u64> = (0x7000..0x7006u64).map(|id| engine_native::creference_registry::resolve(&g.memory, g.base, id << 32 | BASE).ok().flatten().unwrap_or(0) as u64).collect();
    for (slot, by_area) in sent {
        let root = roots[slot];
        let lists = g.list(root + 0x98, 80, 24);
        for (area, missions) in &by_area { g.pointers(lists + *area as usize * 24, missions) }
        let total: usize = by_area.values().map(Vec::len).sum();
        let odd = usize::from(g.r.one_in(400));
        g.header(root + 0xb0, lists, total + odd);
        let areas: Vec<u32> = by_area.keys().copied().collect();
        g.numbers(root + 0xc8, &areas);
        let some: Vec<u64> = (0..12).map(|_| g.r.pick(&bases)).collect();
        let reachable = g.room(0x120);
        g.pointers(reachable + 0x90, &some);
        g.u64(root + 0x88, reachable as u64);
    }
    let handles: Vec<(u64, usize)> = wings.iter().map(|wing| (wing.row.id, wing.pointer + 0x10)).collect();
    g.registry(WING as u32, &handles);
}

/// Battles at sea for some task forces.
fn patrols<M: Memory>(g: &mut Graft<'_, M>, known: &[Country]) {
    for country in known {
        for fleet in g.read_list(country.pointer + 0x278, 40) {
            for task in g.read_list(fleet + 0xb8, 40) {
                if task == 0 || !g.r.one_in(5) { continue }
                let combat = g.object(0x120, engine_native::cnaval_combat::VTABLE_RVA);
                let place = place(g, PROVINCES);
                g.u64(combat + 0x38, place as u64);
                if g.r.one_in(9) { g.u64(combat, 77) }
                g.pointers(task + 0x1a8, &[combat as u64, 0]);
            }
        }
    }
}

/// The tags of the countries, and two people.
fn people<M: Memory>(g: &mut Graft<'_, M>, known: &[Country]) {
    let state = g.state;
    let tags = g.list(state + engine_native::cgame_state::COUNTRY_TAGS, 100, 32);
    for i in 0..100 { g.text(tags + i * 32) }
    let count = g.r.below(4);
    let people = g.list(state + 0xf8, count, 0xa0);
    for i in 0..count {
        let at = people + i * 0xa0;
        let country = if g.r.one_in(3) { 0 } else { g.r.pick(known).id };
        g.table(at, engine_sites::Rva(0x279_edb8)); g.text(at + 0x20); g.text(at + 0x40); g.u32(at + 0x70, country); g.u32(at + 0x98, 5 + i as u32);
        if g.r.one_in(2) { let mut same = vec![0; 32]; if g.memory.copy(at + 0x20, &mut same) && same[24] == 15 { g.put(at + 0x40, &same) } }
        g.orders.push([at as u64, 0, 0, 0]);
    }
    let count = if g.r.one_in(2) { 440 } else { g.r.below(60) };
    for field in [engine_native::cgame_state::HUMAN_STATUS, engine_native::cgame_state::AUTONOMOUS_STATUS] {
        let flags = g.list(state + field, count, 1);
        for i in 0..count { let value = if g.r.one_in(4) { g.r.below(3) as u8 } else { 0 }; g.u8(flags + i, value) }
    }
}

/// The kinds of orders in the game's program, and a class of each kind of object that has an owner.
pub struct Classes { kinds: Vec<(u32, engine_executable::executable_tables::commands::Target)>, objects: Vec<u32> }
impl Classes {
    pub fn read(exe: &std::path::Path) -> std::io::Result<Self> {
        use engine_executable::executable_tables::{self as tables, commands::Object};
        tables::initialize_executable(exe)?;
        let commands = tables::commands()?;
        let mut objects = vec![0; Object::ALL.len()];
        for place in (0x270_0000..0x2b0_0000).step_by(8) {
            for (own, kind) in objects.iter_mut().zip(Object::ALL) { if *own == 0 && commands.object(place, kind) { *own = place } }
        }
        Ok(Self { kinds: commands.kinds.iter().map(|kind| (kind.vtable, kind.target)).collect(), objects })
    }
}

/// The type of every object that an order names.
const OWNED: u64 = 90;

/// An object of one kind with everything that leads to its owner.
fn owned<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], exe: &Classes, kind: engine_executable::executable_tables::commands::Object, things: &mut Vec<(u64, usize)>) -> (u64, usize) {
    use engine_executable::executable_tables::commands::Object as O;
    let at = g.room(0xa40);
    let class = O::ALL.iter().position(|one| *one == kind).unwrap();
    let base = g.base;
    if exe.objects[class] != 0 { g.u64(at, (base + exe.objects[class] as usize) as u64) }
    let handle = (1 + things.len() as u64) << 32 | OWNED;
    things.push((handle, at + kind.secondary()));
    g.u64(at + kind.secondary() + 8, handle);
    let country = if g.r.one_in(12) { None } else { Some(g.r.pick(known)) };
    let id = country.map_or(0, |country| country.id);
    let object = country.map_or(at, |country| country.pointer) as u64;
    match kind {
        O::Unit => g.u32(at + 0x1d8, id),
        O::Group => g.u32(at + 0x3c, id),
        O::Theatre => g.u32(at + 0x48, id),
        O::Leader | O::IndustrialOrganisation => g.u32(at + 0x120, id),
        O::Character => g.u32(at + 0x68, id),
        O::CountryReference => g.u32(at + 0x18, id),
        O::CountryToken => g.u32(at + 0x1c, id),
        O::DiplomaticAction | O::MarketAccessRequest => { let given = g.r.below(2) as u8; g.u32(at + 0x14, id); g.u8(at + 0x78, given) }
        O::Front | O::TheatreGroup => { let theatre = owned(g, known, exe, O::Theatre, things); g.u64(at + 0x18, theatre.1 as u64) }
        O::Fleet => g.u64(at + 0xa8, object),
        O::Ace => g.u64(at + 0xe0, object),
        O::NavalTheatreGroup => g.u64(at + 0x18, object),
        O::Raid => { let status = g.object(0xb0, engine_sites::Rva(0x2a4_68c8)); g.u32(status + 8, id); g.u64(at + 0x58, status as u64) }
        O::ProductionLine => { let status = g.room(0x2b0); g.u64(status + 0x2a8, object); g.u64(at + 0x20, status as u64) }
        O::DivisionTemplate => g.u32(at + 0x1ec, id),
        O::Conveyor => { let template = owned(g, known, exe, O::DivisionTemplate, things); g.u64(at + 0x20, template.1 as u64) }
        O::ConveyorLine => { let conveyor = owned(g, known, exe, O::Conveyor, things); g.u64(at + 0x38, conveyor.1 as u64) }
        O::Ship => { let unit = owned(g, known, exe, O::Unit, things); g.u64(at + after(0x728), unit.1 as u64) }
        O::Wing => if g.r.one_in(2) { g.u32(at + after(0x9c4), id) } else {
            let pool = owned(g, known, exe, O::WingPool, things);
            let air = g.object(0xa0, cstrategic_air::VTABLE_RVA);
            g.u32(air + 0x90, id); g.u64(pool.1 + 0x40, air as u64); g.u64(at + 0x38, pool.1 as u64);
        },
        O::WingPool => if g.r.one_in(3) { g.u64(at + 0x68, 5) } else { let ship = owned(g, known, exe, O::Ship, things); g.u64(at + 0x60, ship.0) },
        O::AirGroup => { let theatre = owned(g, known, exe, O::CountryReference, things); g.u64(at + 0x70, theatre.0) }
        O::NavalCombat => for offset in [0x98, 0xa0] {
            let side = g.object(0x180, cnaval_combatant::VTABLE_RVA);
            g.u64(side + 0x18, at as u64);
            let count = g.r.below(4);
            let mut from = side + 0x38;
            for _ in 0..count { let node = g.room(24); let country = if g.r.one_in(3) { g.actor } else { g.r.pick(known).id }; g.u32(node, country); g.u64(from, node as u64); from = node + 16 }
            let odd = u32::from(g.r.one_in(12));
            g.u32(side + 0x48, count as u32 + odd); g.u64(at + offset, side as u64);
        },
    }
    (handle, at)
}

/// Orders of many kinds. `orders` gets the address of each, its class, who gave it and what he plays.
fn orders<M: Memory>(g: &mut Graft<'_, M>, known: &[Country], exe: &Classes) {
    use engine_executable::executable_tables::commands::{Object, Source, Target};
    let mut things = Vec::new();
    let database = g.read(site(g.base, engine_native_parts::cbuilding_database::SINGLETON_RVA) as usize);
    let kinds = g.read_list(database + 0x40, 20);
    let nothing = g.object(0x510, engine_native_parts::cbuilding_template::NULL_VTABLE_RVA);
    let listed: Vec<u64> = std::iter::once(nothing).chain(kinds).map(|kind| kind as u64).collect();
    g.pointers(database + 0x40, &listed);
    for (nth, (class, target)) in exe.kinds.iter().enumerate() {
        let sources: Vec<Source> = match *target {
            Target::Unknown => Vec::new(),
            Target::Country(offset) => vec![Source::Country(offset)],
            Target::Group(offset) => vec![Source::Reference(offset, Object::Group)],
            Target::Unit(offset) => vec![Source::Reference(offset, Object::Unit)],
            Target::Units(offset) => vec![Source::References(offset, Object::Unit)],
            Target::Wings(offset) => vec![Source::References(offset, Object::Wing)],
            Target::Sources(sources) => sources.to_vec(),
        };
        let fights = sources.iter().any(|source| matches!(source, Source::NavalSide { .. }));
        if !fights && (nth + g.r.below(4)) % 4 != 0 { continue }
        let at = g.room(0x400);
        let actor = g.r.pick(known).id;
        g.actor = actor;
        for source in sources {
            if g.r.one_in(8) { continue }
            match source {
                Source::Country(offset) => { let country = g.r.pick(known).id; g.u32(at + offset as usize, country) }
                Source::Reference(offset, kind) => { let one = owned(g, known, exe, kind, &mut things); let gone = g.r.one_in(12); g.u64(at + offset as usize, if gone { 9 << 40 | OWNED } else { one.0 }) }
                Source::References(offset, kind) => {
                    let count = g.r.below(3);
                    let mut some: Vec<u64> = (0..count).map(|_| owned(g, known, exe, kind, &mut things).0).collect();
                    if count != 0 && g.r.one_in(2) { some.truncate(1); some.push(some[0]) }
                    if g.r.one_in(5) { some.push(9 << 40 | OWNED) }
                    g.pointers(at + offset as usize, &some);
                }
                Source::Pointer(offset, kind) => { let one = owned(g, known, exe, kind, &mut things); g.u64(at + offset as usize, one.1 as u64) }
                Source::Province(offset) => { let province = g.r.below(42) as u32; g.u32(at + offset as usize, province) }
                Source::Building { definition, state } => { let (kind, place) = (1 + g.r.below(5) as u32, g.r.below(10) as u32); g.u32(at + definition as usize, kind); g.u32(at + state as usize, place) }
                Source::NavalSide { combat, side } => { let one = owned(g, known, exe, Object::NavalCombat, &mut things); let attacks = g.r.below(2) as u8; g.u64(at + combat as usize, one.0); g.u8(at + side as usize, attacks) }
                Source::ScriptCountry { pointer, length } => { let list = g.room(8); let country = if g.r.one_in(3) { 0 } else { g.r.pick(known).id }; let count = g.r.below(2) as u32; g.u32(list, country); g.u64(at + pointer as usize, list as u64); g.u32(at + length as usize, count) }
            }
        }
        let player = g.r.pick(&[0u64, 1, 1, 7, u64::from(u32::MAX)]);
        g.orders.push([at as u64, u64::from(*class), player, u64::from(actor)]);
    }
    g.registry(OWNED as u32, &things);
}

pub fn write(graft: &Graft<'_, impl Memory>, out: &mut Vec<u8>) {
    let n = |out: &mut Vec<u8>, value: usize| out.extend_from_slice(&(value as u64).to_le_bytes());
    n(out, graft.memory.objects.len());
    for (at, bytes) in &graft.memory.objects { n(out, *at); n(out, bytes.len()); out.extend_from_slice(bytes) }
    n(out, graft.memory.changed.len());
    for (at, value) in &graft.memory.changed { n(out, *at); n(out, usize::from(*value)) }
    n(out, graft.orders.len());
    for order in &graft.orders { for word in order { n(out, *word as usize) } }
}
