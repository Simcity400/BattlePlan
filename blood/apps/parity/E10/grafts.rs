use crate::pointers;
use engine_native::{cbuilding, ccharacter, ccountry, cfleet, cgame_state, cprovince, cship, cstate, cstrategic_navy, cstrategic_region, csub_unit_definition, ctask_force, cunit};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, read};
use engine_native_parts::{cbuilding_template, cnavy_leader};
use engine_sites::{Rva, after_strength};
use std::collections::BTreeMap;

pub const AREA: std::ops::Range<usize> = 0x5000_0000_0000..0x5100_0000_0000;
const COUNTRIES: usize = 6;
const WIDE: u32 = u32::MAX;
pub const BASES: usize = 12;
const DESIGN: Rva = Rva(0x029c_e250);
const POOL: Rva = Rva(0x027c_6ec8);
const LEADER: u64 = engine_native::cunit_leader::REFERENCE_TYPE as u64;
const TRADE: u64 = 85;
const TRANSFER: u64 = 86;
const PERSON: u64 = ccharacter::REFERENCE_TYPE as u64;
const AGENT: u64 = 87;
const INVALID: u64 = 0xffff_ffff << 32;
const KEYS: [u32; 25] = [0x11, 0x24, 0x3b, 0x3c, 0x4b, 0x6f, 0x70, 0x105, 0x106, 0x1f7, 0x1f8, 0x1ff, 0x210, 0x223, 0x19, 0x29, 0x2a, 0x55, 0x8a, 0x8b, 0xcc, 0x108, 0x19f, 0x19e, 0x25a];

pub struct Random(pub u64);
impl Random {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) }
    fn below(&mut self, n: usize) -> usize { (self.next() >> 8) as usize % n.max(1) }
    fn one_in(&mut self, n: usize) -> bool { self.below(n) == 0 }
    fn raw(&mut self) -> i64 { let value = self.next() as i64; if self.one_in(6) { value } else { value % 5_000_000 } }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T { of[self.below(of.len())] }
}

pub struct Grafted<'a, M> { pub inner: &'a M, pub objects: Vec<(usize, Vec<u8>)>, pub changed: BTreeMap<usize, u8>, pub headers: BTreeMap<u32, Vec<usize>> }
impl<M: Memory> Memory for Grafted<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let Some(end) = address.checked_add(to.len()) else { return false };
        if AREA.contains(&address) {
            let nth = self.objects.partition_point(|object| object.0 <= address);
            let Some((start, bytes)) = nth.checked_sub(1).map(|nth| &self.objects[nth]) else { return false };
            let Some(part) = bytes.get(address - start..end - start) else { return false };
            to.copy_from_slice(part);
            return true;
        }
        if !self.inner.copy(address, to) { return self.each(address, to) }
        for (at, value) in self.changed.range(address..end) { to[at - address] = *value }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}
impl<M: Memory> Grafted<'_, M> {
    fn each(&self, address: usize, to: &mut [u8]) -> bool {
        for (i, byte) in to.iter_mut().enumerate() {
            if let Some(value) = self.changed.get(&(address + i)) { *byte = *value; continue }
            let mut one = [0];
            if !self.inner.copy(address + i, &mut one) { return false }
            *byte = one[0];
        }
        true
    }
}

struct Graft<'a, M> { memory: Grafted<'a, M>, base: usize, state: usize, hour: i32, r: Random, next: u64, has_carriers: bool, known: Vec<Country>, areas: Vec<usize>, provinces: Vec<usize>, states: Vec<usize>, designs: Vec<usize>, handles: BTreeMap<u64, Vec<(u64, usize)>> }

impl<M: Memory> Graft<'_, M> {
    fn site(&self, rva: Rva) -> u64 { engine_sites::at(self.base, rva).map_or(1, |at| at as u64) }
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
    fn u16(&mut self, at: usize, value: u16) { self.put(at, &value.to_le_bytes()) }
    fn u32(&mut self, at: usize, value: u32) { self.put(at, &value.to_le_bytes()) }
    fn u64(&mut self, at: usize, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn raw(&mut self, at: usize) { let value = self.r.raw(); self.u64(at, value as u64) }
    fn small(&mut self, at: usize, below: usize) { let value = self.r.below(below) as u32; self.u32(at, value) }
    fn flag(&mut self, at: usize) { let value = self.r.below(2) as u8; self.u8(at, value) }
    fn country(&mut self) -> u32 { let at = self.r.below(self.known.len()); self.known[at].id }
    fn table(&mut self, at: usize, rva: Rva) { let value = self.site(rva); self.u64(at, value) }
    fn object(&mut self, len: usize, rva: Rva) -> usize { let at = self.room(len); self.table(at, rva); at }
    fn global(&mut self, rva: Rva, value: u64) { let at = self.site(rva) as usize; self.u64(at, value) }
    #[track_caller]
    fn header(&mut self, at: usize, data: usize, count: usize) {
        if count > 0 { let own = self.memory.headers.entry(std::panic::Location::caller().line()).or_default(); if own.len() < 2 { own.push(at) } }
        self.u64(at, data as u64); self.u32(at + 8, count as u32 + 1); self.u32(at + 12, count as u32) }
    #[track_caller]
    fn list(&mut self, at: usize, count: usize, stride: usize) -> usize {
        if count == 0 && self.r.one_in(2) { self.header(at, 0, 0); return 0 }
        let data = self.room(count * stride + 1);
        self.header(at, data, count);
        data
    }
    #[track_caller]
    fn longs(&mut self, at: usize, values: &[u64]) -> usize { let data = self.list(at, values.len(), 8); for (i, value) in values.iter().enumerate() { self.u64(data + i * 8, *value) } data }
    #[track_caller]
    fn numbers(&mut self, at: usize, values: &[u32]) -> usize { let data = self.list(at, values.len(), 4); for (i, value) in values.iter().enumerate() { self.u32(data + i * 4, *value) } data }
    fn some<T>(&mut self, below: usize, mut each: impl FnMut(&mut Self) -> T) -> Vec<T> { (0..self.r.below(below)).map(|_| each(self)).collect() }
    fn text(&mut self, at: usize) {
        let len = match self.r.below(6) { 0 => 0, 1 => 15, 2 => 16, 3 => 100 + self.r.below(40), _ => 1 + self.r.below(14) };
        let bytes: Vec<u8> = (0..len).map(|_| if self.r.one_in(20) { 1 + self.r.below(255) as u8 } else { b'a' + self.r.below(26) as u8 }).collect();
        self.put(at, &[0; 32]);
        if len <= 15 { self.put(at, &bytes); self.u64(at + 24, 15) } else { let far = self.room(len + 1); self.put(far, &bytes); self.u64(at, far as u64); self.u64(at + 24, (len + len / 2) as u64) }
        self.u64(at + 16, len as u64);
    }
    #[track_caller]
    fn modifiers(&mut self, at: usize) { self.modifiers_with(at, &[]) }
    #[track_caller]
    fn modifiers_with(&mut self, at: usize, more: &[u32]) {
        let mut some: Vec<u32> = KEYS.into_iter().chain(more.iter().copied()).chain(engine_executable::native_values::naval_modifiers::KEYS).filter(|_| self.r.one_in(2)).collect();
        some.extend((0..self.r.below(4)).map(|_| 1 + self.r.below(0x700) as u32));
        some.sort_unstable();
        if !self.r.one_in(12) { some.dedup() }
        let data = self.list(at, some.len(), 16);
        for (i, key) in some.iter().enumerate() { self.u32(data + i * 16, *key); self.raw(data + i * 16 + 8) }
    }
    fn named(&mut self, kind: u64, object: usize) -> u64 {
        self.next += 1;
        let handle = self.next << 32 | kind;
        self.handles.entry(kind).or_default().push((handle, object));
        handle
    }
    fn gone(&mut self, kind: u64) -> u64 { (900_000 + self.r.below(1000) as u64) << 32 | kind }
    fn known_or_gone(&mut self, kind: u64) -> u64 {
        if self.r.one_in(6) { return self.gone(kind) }
        if self.r.one_in(8) { return 0 }
        let some = self.handles.get(&kind).cloned().unwrap_or_default();
        if some.is_empty() { self.gone(kind) } else { self.r.pick(&some).0 }
    }
    fn zero(&mut self, at: usize, len: usize) {
        for word in (at..at + len).step_by(8) {
            let mut bytes = [0; 8];
            if !self.memory.inner.copy(word, &mut bytes) {
                for i in 0..8 { let mut one = [0]; if !self.memory.inner.copy(word + i, &mut one) { self.memory.changed.entry(word + i).or_insert(0); } }
            }
        }
    }
    fn word(&self, at: usize) -> usize { read::<u64>(&self.memory, at).unwrap_or(0) as usize }
    fn count(&mut self, list: usize, most: u32) { if read::<u32>(&self.memory, list + 12).unwrap_or(0) > most { self.u32(list + 12, most) } }

    fn register(&mut self) {
        use engine_native::creference_registry as registry;
        for (kind, objects) in std::mem::take(&mut self.handles) {
            let capacity = (objects.len() * 2).next_power_of_two().max(16);
            let overflow = capacity.trailing_zeros() as usize + 2;
            let mut cells: Vec<Option<(usize, u64, usize)>> = vec![None; capacity + overflow];
            let mut count = 0;
            for (handle, object) in objects {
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
            let root = if kind < 100 { self.site(registry::LOW_ROOTS_RVA) + kind * 8 } else if kind < 0x1269 { self.site(registry::MID_ROOT_RVA) } else { self.site(registry::HIGH_ROOT_RVA) };
            self.u64(root as usize, table as u64);
        }
    }

    fn design(&mut self) -> usize {
        let at = self.object(0x620, DESIGN);
        let handle = (1000 + self.designs.len() as u64) << 32 | u64::from(engine_native::cequipment_variant::REFERENCE_TYPE);
        self.u64(at + 8, handle);
        for stat in 0..88 { self.raw(at + 0x140 + stat * 8) }
        let modules = self.some(4, |g| { let module = g.room(0x2d8); g.flag(module + 0x2d0); module as u64 });
        let data = self.list(at + 0xb8, modules.len(), 16);
        for (i, module) in modules.iter().enumerate() { self.u64(data + i * 16 + 8, *module) }
        self.designs.push(at);
        at
    }
    fn pool(&mut self, at: usize) {
        self.table(at, POOL);
        let count = self.r.below(4);
        let items = self.list(at + 0x20, count, 16);
        for i in 0..count { let (design, amount) = (self.r.pick(&self.designs.clone()), if self.r.one_in(3) { 0 } else { self.r.raw() }); self.u64(items + i * 16, design as u64); self.u64(items + i * 16 + 8, amount as u64) }
        self.header(at + 8, 0, 0);
    }

    fn world(&mut self) {
        let state = self.state;
        self.global(engine_native::creference_registry::INVALID_REFERENCE_RVA, INVALID);
        for list in [ccountry_list::COUNTRIES, ccountry_list::NAVIES(self), ccountry_list::SYSTEMS(self), ccountry_list::COMPANIONS(self), ccountry_list::AIR(self)] { if list != 0 { let at = if list < 0x1000 { state + list } else { list }; self.u32(at + 12, COUNTRIES as u32 + 1); self.memory.headers.entry(WIDE).or_default().push(at) } }
        let countries: Vec<Country> = self.known.clone();
        for country in &countries { self.zero(country.pointer + 0x240, 0x100); self.zero(country.pointer + 0x4a0, 0x180); self.zero(country.pointer + 0xf60, 0x100) }
        self.areas = (0..10).map(|i| {
            let at = self.object(0x200, cstrategic_region::VTABLE_RVA);
            self.table(at + 8, cstrategic_region::SECONDARY_VTABLE_RVA); self.u32(at + 0x58, i * 5 + 1); self.u32(at + 0x60, i + 1);
            let template = self.room(0x160);
            self.u64(at + 0x30, template as u64);
            let phase = self.r.below(9) as u32;
            self.u32(at + after_strength(0x140), phase);
            at
        }).collect();
        self.states = (0..8).map(|i| { let at = self.object(0x920, cstate::VTABLE_RVA); self.u32(at + 0x58, i + 1); at }).collect();
        self.provinces = (0..40).map(|i| {
            let at = self.object(0x260, cprovince::VTABLE_RVA);
            let (area, holder) = (if self.r.one_in(12) { 0 } else { self.r.pick(&self.areas.clone()) }, self.country());
            self.u32(at + 0xa4, i + 1); self.u64(at + 0xc0, self.states[(i as usize / 5).min(7)] as u64); self.u64(at + 0xc8, area as u64); self.u32(at + 0x188, holder);
            let tokens = self.some(3, |g| 100 + g.r.below(50) as u32);
            self.numbers(at + 0x140, &tokens);
            at
        }).collect();
        let with_none = |of: &[usize]| std::iter::once(0).chain(of.iter().map(|at| *at as u64)).collect::<Vec<u64>>();
        let (areas, states, provinces) = (with_none(&self.areas), with_none(&self.states), with_none(&self.provinces));
        self.longs(state + cgame_state::STRATEGIC_REGIONS, &areas); self.longs(state + cgame_state::STATES, &states); self.longs(state + 0x2b0, &provinces);
        for i in 0..self.areas.len() {
            let own: Vec<u64> = self.provinces.iter().filter(|at| self.word(**at + 0xc8) == self.areas[i]).map(|at| *at as u64).collect();
            self.longs(self.areas[i] + 0x18, &own);
            self.dominance(self.areas[i]);
        }
        for _ in 0..5 { self.design(); }
        self.weather();
    }

    fn dominance(&mut self, area: usize) {
        let at = self.object(0x60, Rva(0x02a0_1090));
        self.u64(at + 8, area as u64);
        let count = self.r.below(70);
        let entries = self.list(at + 0x40, count, 0x50);
        for i in 0..count {
            let (entry, country) = (entries + i * 0x50, self.r.below(200) as u32);
            self.u32(entry, country); self.table(entry + 8, Rva(0x02a0_1040)); self.u32(entry + 0x10, country); self.u64(entry + 0x18, area as u64);
            for word in 0..6 { self.raw(entry + 0x20 + word * 8) }
        }
        self.u64(area + after_strength(0xe8), at as u64);
    }

    fn weather(&mut self) {
        let manager = self.object(0x400, Rva(0x029f_4138));
        let regions = self.list(manager + 0x40, 60, 0x160);
        for i in 0..60 { self.table(regions + i * 0x160, Rva(0x029f_40e8)); self.u32(regions + i * 0x160 + 8, i as u32); self.modifiers(regions + i * 0x160 + 0x58) }
        let clocks = self.list(manager + 0x370, 41, 0x330);
        for i in 0..41 { for word in 0..72 { let value = self.r.below(200_000) as i64 - 100_000; self.u64(clocks + i * 0x330 + word * 8, value as u64) } self.raw(clocks + i * 0x330 + 0x268) }
        for place in [0x350, 0x358, 0x360] { let value = self.r.below(200_000) as i64 - 100_000; self.u64(manager + place, value as u64) }
        for (rva, below) in [(0x033e_b160, 60_000), (0x0312_9ea8, 300_000), (0x033e_0b40, 200_000), (0x033e_24c8, 400_000)] { let value = self.r.below(below) as u64; self.global(Rva(rva), value) }
        let most = 1 + self.r.below(9) as u32; let at = self.site(Rva(0x033e_2448)) as usize; self.u32(at, most); self.u32(at + 4, 0);
        let held = if self.r.one_in(3) { 0 } else { 1 };
        self.u8(manager + 0x349, held);
        self.u64(self.state + cgame_state::WEATHER_MANAGER, manager as u64);
    }

    fn leaders(&mut self) {
        for _ in 0..6 {
            let at = self.object(0x1100, cnavy_leader::VTABLE_RVA);
            let handle = self.named(LEADER, at);
            self.u64(at + 8, handle);
            let (kind, rest) = (if self.r.one_in(6) { 1 } else { 2 }, if self.r.one_in(3) { 5 } else { 0 });
            self.u32(at + 0xe7c, kind); self.u32(at + 0xe84, rest);
            for place in [0xf70, 0xf80, 0xf90, 0xfa0] { let source = self.room(0x120); self.modifiers(source + 0xe0); if !self.r.one_in(20) { self.u64(at + place, source as u64) } }
            self.modifiers(at + 0x418);
            let person = self.object(0x140, ccharacter::VTABLE_RVA);
            let reference = self.named(PERSON, person);
            self.u64(person + 8, reference);
            if self.r.one_in(3) { self.u64(person + 0xc8, handle) } else { self.u64(person + 0xa8, at as u64) }
        }
        let bare = self.object(0x140, ccharacter::VTABLE_RVA);
        self.named(PERSON, bare);
        for _ in 0..4 {
            let trade = self.room(0x40);
            self.named(TRADE, trade);
            let country = self.country();
            self.u32(trade + 0x18, country); self.small(trade + 0x28, 900);
            let units: Vec<u64> = self.some(4, |g| g.known_or_gone(LEADER));
            let troops = self.object(0xa0, Rva(0x029e_a3a0));
            let handle = self.named(TRANSFER, troops);
            let country = self.country();
            self.u64(troops + 8, handle); self.longs(troops + 0x38, &units); self.u32(troops + 0x58, country); self.flag(troops + 0x5c); self.small(troops + 0x90, 90);
        }
    }

    fn navies(&mut self) -> Vec<usize> {
        let countries = self.known.clone();
        let mut tasks = Vec::new();
        for country in &countries {
            let fleets = country.pointer + ccountry::FLEETS;
            self.count(fleets, 2);
            for fleet in pointers(&self.memory, fleets) {
                self.count(fleet + cfleet::TASK_FORCES, 3);
                self.zero(fleet + 0x40, 0x100);
                let leader = self.known_or_gone(LEADER);
                self.u64(fleet + cfleet::LEADER, leader); self.flag(fleet + 0x104);
                tasks.extend(pointers(&self.memory, fleet + cfleet::TASK_FORCES).into_iter().map(|task| (task, fleet)));
            }
        }
        for &(task, fleet) in &tasks { self.task(task, fleet) }
        let missions: Vec<u64> = tasks.iter().map(|(task, _)| *task as u64 + 0x360).collect();
        for country in &countries {
            let Ok(navy) = engine_native::cstrategic_navy_manager::navy(self.memory.inner, self.base, self.state, *country) else { continue };
            self.zero(navy + 0x60, 0x150);
            let ledgers = self.list(navy + cstrategic_navy::REGION_MISSIONS, 11, 0x18);
            for i in 0..11 { let own = self.some(4, |g| if missions.is_empty() { 1 } else { g.r.pick(&missions) }); self.longs(ledgers + i * 0x18, &own) ; }
            let registered = self.some(9, |g| g.r.next());
            self.longs(navy + cstrategic_navy::REGISTERED_MISSIONS, &registered);
            let hubs = self.some(6, |g| 1 + g.r.below(40) as u32);
            self.numbers(navy + 0x170, &hubs);
            let mines: Vec<u64> = (0..self.r.below(60)).map(|_| if self.r.one_in(2) { 0 } else { self.r.raw() as u64 }).collect();
            self.longs(navy + 0xc8, &mines);
            self.small(navy + 0x1a0, 40); self.small(navy + 0x1a4, 40);
            self.presence(navy + 0x150);
            for (place, table) in [(0xe0, Rva(0x029d_a718)), (0xf8, Rva(0x029d_a768))] {
                let reports = self.some(5, |g| {
                    let at = g.object(0x50, table);
                    let (area, owner, other, ship) = (g.r.pick(&g.areas.clone()), g.country(), g.country(), g.r.next());
                    g.u64(at + 8, area as u64); g.raw(at + 0x10); g.raw(at + 0x18); g.flag(at + 0x20); g.u64(at + 0x24, ship); g.u32(at + 0x2c, owner); g.small(at + 0x38, 60_000_000); g.u32(at + 0x48, other);
                    at as u64
                });
                self.longs(navy + place, &reports);
            }
        }
        self.bases();
        tasks.into_iter().map(|(task, _)| task).collect()
    }

    fn presence(&mut self, at: usize) {
        let mask = 15;
        let hash = |slot: u32| { let first = ((slot >> 16) ^ slot).wrapping_mul(0x045d_9f3b); let second = ((first >> 16) ^ first).wrapping_mul(0x045d_9f3b); ((second >> 16) ^ second) & mask };
        let mut cells: Vec<Option<(u8, u32)>> = vec![None; 24];
        for slot in (0..12).map(|i| i * 7) {
            if self.r.one_in(4) { continue }
            let mut held = (1, slot);
            for i in hash(slot) as usize.. {
                let Some(cell) = cells.get_mut(i) else { break };
                match cell { empty @ None => { *empty = Some(held); break } Some(own) => if own.0 < held.0 { std::mem::swap(own, &mut held) } }
                held.0 += 1;
            }
        }
        let entries = self.room((cells.len() + 1) * 0x28);
        for (i, cell) in cells.iter().enumerate() {
            let Some((distance, slot)) = cell else { continue };
            let entry = entries + i * 0x28;
            let capacity = [1, 30, 721, 900][self.r.below(4)];
            let ring = self.room(capacity * 4);
            for i in 0..capacity { let value = [u32::MAX, 0, 1, 3][self.r.below(4)]; self.u32(ring + i * 4, value) }
            self.u8(entry + 4, *distance); self.u32(entry + 8, *slot); self.u64(entry + 0x10, ring as u64); self.u32(entry + 0x18, capacity as u32);
            let (head, tail) = (self.r.below(capacity) as u32, self.r.below(capacity + 2) as u32);
            self.u32(entry + 0x1c, head); self.u32(entry + 0x20, tail);
        }
        self.u64(at, entries as u64); self.u32(at + 8, 12); self.u32(at + 12, mask); self.u8(at + 16, 8);
    }

    fn bases(&mut self) {
        let manager = self.word(self.state + cgame_state::STRATEGIC_NAVY_MANAGER);
        let cells = self.room(40 * 0x18);
        let mut navies: Vec<(usize, u32, Vec<u64>)> = Vec::new();
        for country in self.known.clone() { if let Ok(navy) = engine_native::cstrategic_navy_manager::navy(self.memory.inner, self.base, self.state, country) { navies.push((navy, country.id, Vec::new())) } }
        for i in 0..39 {
            if self.r.one_in(3) { continue }
            let at = self.object(0x60, Rva(0x029e_f8b0));
            let (mut holder, mut owner) = (self.room(0x20), self.country());
            if !navies.is_empty() && !self.r.one_in(4) { let nth = self.r.below(navies.len()); let own = &mut navies[nth]; own.2.push(at as u64); (holder, owner) = (own.0, own.1) }
            let distance = 1 + self.r.below(4) as u8; self.u8(cells + i * 0x18 + 4, distance); self.u32(cells + i * 0x18 + 8, i as u32 + 1); self.u64(cells + i * 0x18 + 0x10, at as u64);
            self.u32(holder + 0x10, owner); self.u64(at + 8, holder as u64); self.u32(at + 0x10, i as u32 + 1);
            for place in [0x14, 0x18, 0x1c, 0x20] { self.small(at + place, 11) }
            let queue = self.some(4, |g| g.r.next());
            self.longs(at + 0x28, &queue);
            let allowed = self.some(7, |g| g.country());
            self.numbers(at + 0x40, &allowed);
            if self.r.one_in(12) { self.u64(at + 0x40, 0); self.u32(at + 0x4c, 3) }
        }
        for (navy, _, own) in &navies { self.longs(navy + 0x18, own) ; }
        self.u8(cells + 39 * 0x18 + 4, 0xff);
        self.u64(manager + 0x28, cells as u64); self.u32(manager + 0x34, 31); self.u8(manager + 0x38, 7);
    }

    fn officers(&mut self, at: usize) {
        let officers = self.some(4, |g| {
            let (officer, commander, person) = (g.room(0x50), g.room(0x10), g.known_or_gone(PERSON));
            if !g.r.one_in(6) { g.u64(officer + 0x40, commander as u64) }
            g.u64(commander + 8, person);
            officer as u64
        });
        self.longs(at, &officers);
    }

    fn task(&mut self, at: usize, fleet: usize) {
        self.zero(at + 0x130, 0x100); self.zero(at + 0x258, 0x20); self.zero(at + 0x340, 0x3f0); self.zero(at + 0x730, 0x10);
        let stats = self.room(0x260);
        for i in 0..75 { self.raw(stats + i * 8) }
        let place = if self.r.one_in(8) { 0 } else { self.r.pick(&self.provinces.clone()) };
        self.u64(at + 0x138, stats as u64); self.u64(at + cunit::LOCATION, place as u64);
        self.table(at + 0x360, Rva(0x029f_b658)); self.u64(at + 0x368, at as u64);
        let kind = [0, 2, 3, 3, 4, 9][self.r.below(6)];
        let (owner, lender) = (self.country(), self.country());
        self.u32(at + ctask_force::MISSION, kind); self.u32(at + 0x370, owner); self.u32(at + 0x1dc, lender);
        let fights = if self.r.one_in(2) { 0 } else { self.r.below(4) as u32 }; self.u32(at + cunit::COMBAT_REFERENCE_COUNT, fights);
        self.small(at + 0x3a0, 90); self.u8(at + 0x390, u8::from(!matches!(kind, 0)));
        for place in [0x380, 0x388, 0x3d8, 0x3e0] { self.raw(at + place) }
        let (trade, transport, target) = (self.known_or_gone(TRADE), self.known_or_gone(TRANSFER), self.known_or_gone(LEADER));
        self.u64(at + 0x3e8, target);
        if kind == 3 { self.u64(at + 0x3f0, trade); self.u64(at + 0x3f8, transport) }
        let area = if self.r.one_in(5) { 0 } else { self.r.pick(&self.areas.clone()) };
        self.u64(at + 0x448, area as u64);
        let range = if self.r.one_in(4) { 0 } else { fleet }; self.u64(at + 0x450, range as u64);
        for place in [0x458, 0x45c, 0x464, 0x478, 0x47c, 0x4b8, 0x4ec, 0x608] { self.small(at + place, 900) }
        self.raw(at + 0x4f8); self.raw(at + 0x500); self.raw(at + 0x4e0); self.flag(at + 0x468); self.flag(at + 0x4f4); self.flag(at + 0x4f7);
        self.modifiers(at + 0x668);
        self.officers(at + 0x728);
        for place in [0x4c8, 0x4d0] { let design = if self.r.one_in(2) { 0 } else { self.r.pick(&self.designs.clone()) }; self.u64(at + place, design as u64) }
        let repair = if self.r.one_in(2) { 0 } else { self.r.pick(&self.provinces.clone()) };
        self.u64(at + 0x4c0, repair as u64);
        let children = self.some(4, |g| g.r.next());
        self.longs(at + 0x498, &children);
        for ship in pointers(&self.memory, at + ctask_force::SHIPS).into_iter().take(40) {
            let line = [0, INVALID, self.r.next()][self.r.below(3)];
            self.u64(ship + after_strength(0x738), line);
        }
        for place in [0x538, 0x5a0] {
            self.table(at + place, Rva(0x029f_b6a8));
            let count = self.r.below(5);
            let entries = self.list(at + place + 8, count, 16);
            for i in 0..count * 4 { self.small(entries + i * 4, 90) }
        }
    }

    fn sunk(&mut self) {
        let classes: Vec<usize> = (0..4).map(|i| {
            let at = self.object(0x100, if i == 3 { csub_unit_definition::NULL_VTABLE_RVA } else { csub_unit_definition::VTABLE_RVA });
            self.u32(at + csub_unit_definition::TOKEN, 700 + i); self.text(at + csub_unit_definition::NAME);
            at
        }).collect();
        let ships = self.some(9, |g| {
            let at = g.object(0xa8, Rva(0x029d_4788));
            let (victim, killer, hour) = (g.country(), g.country(), 1 + g.r.below(g.hour as usize) as u32);
            g.text(at + 8); g.text(at + 0x28); g.u32(at + 0x48, victim); g.u32(at + 0x4c, killer); g.table(at + 0x50, Rva(0x0279_63d0)); g.u32(at + 0x58, hour); g.table(at + 0x60, Rva(0x0279_6400));
            let (class, by, place) = (g.r.pick(&classes), if g.r.one_in(2) { 0 } else { g.r.pick(&classes) }, if g.r.one_in(4) { 0 } else { g.r.pick(&g.provinces.clone()) });
            g.u64(at + 0x68, class as u64); g.u64(at + 0x70, by as u64); g.small(at + 0x78, 5); g.raw(at + 0x7c); g.raw(at + 0x84); g.u64(at + 0x90, place as u64); g.raw(at + 0x98); g.flag(at + 0xa0); g.flag(at + 0xa1);
            at as u64
        });
        self.longs(self.state + 0x590, &ships);
        let convoys = self.some(9, |g| {
            let at = g.object(0x18, Rva(0x029f_0218));
            let (victim, killer) = (g.country(), g.r.below(9) as u32);
            g.small(at + 8, 30_000); let convoys = g.r.next() as u32; g.u32(at + 12, convoys); g.u32(at + 0x10, killer); g.u32(at + 0x14, victim);
            at as u64
        });
        self.longs(self.state + 0x5a8, &convoys);
    }

    fn hits(&mut self, at: usize) {
        let own = self.some(4, |g| {
            let hit = g.object(0x50, engine_native::naval_combat_hit::VTABLE_RVA);
            g.small(hit + 8, 40); g.text(hit + 0x10); g.flag(hit + 0x30); g.raw(hit + 0x38); g.raw(hit + 0x40); g.flag(hit + 0x48);
            hit as u64
        });
        self.longs(at, &own);
        for list in [at + 0x18, at + 0x30] {
            let own = self.some(4, |g| {
                let hit = g.object(0x18, engine_native::naval_combat_air_hit::VTABLE_RVA);
                let (design, country) = (g.r.pick(&g.designs.clone()), g.country());
                g.u64(hit + 8, design as u64); g.small(hit + 0x10, 90); g.u32(hit + 0x14, country);
                hit as u64
            });
            self.longs(list, &own);
        }
    }

    fn results(&mut self) {
        let mut filed: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
        let results = self.some(7, |g| {
            let at = g.object(0x168, Rva(0x029d_a6c0));
            let (handle, province) = ((5000 + g.memory.objects.len() as u64) << 32 | 97, 1 + g.r.below(4) as u32);
            g.u64(at + 8, handle); g.u32(at + 0x108, province);
            for side in [at + 0x18, at + 0x88] { g.side(side) }
            for place in [0xf8, 0x100] { let side = [0, at + 0x18, at + 0x88][g.r.below(3)]; g.u64(at + place, side as u64) }
            let kept = u8::from(!g.r.one_in(5)); g.u8(at + 0x10, kept);
            let spare = g.object(0x180, engine_native::cnaval_combat::VTABLE_RVA);
            let registered = g.r.one_in(2); g.u64(spare + engine_native::cnaval_combat::HANDLE, if registered { 6001 << 32 | 59 } else { INVALID }); g.u8(spare + 0x20, u8::from(registered));
            g.flag(spare + engine_native::cnaval_combat::RESULT_FLAG_A); g.flag(spare + engine_native::cnaval_combat::RESULT_FLAG_B); g.u64(at + 0x160, spare as u64);
            if g.r.one_in(3) { g.small(at + 0x118, 60_000_000) } else { let hour = read::<u32>(&g.memory, g.state + cgame_state::CURRENT_HOUR).unwrap_or(0); g.u32(at + 0x118, hour) }
            g.small(at + 0x138, 60_000_000); for i in 0..4 { let flag = if g.r.one_in(2) { g.r.below(2) as u8 } else { g.r.next() as u8 }; g.u8(at + 0x128 + i, flag) } g.small(at + 0x148, 4);
            let admitted = g.some(4, |g| g.country());
            g.numbers(at + 0x150, &admitted);
            at as u64
        });
        for result in &results { let province = read::<u32>(&self.memory, *result as usize + 0x108).unwrap_or(0); filed.entry(province).or_default().push(*result) }
        self.longs(self.state + 0x5c0, &results);
        let head = self.room(0x28);
        let mut nodes = vec![head];
        for (province, own) in &filed { let node = self.room(0x30); self.u32(node + 0x10, *province); self.longs(node + 0x18, own); nodes.push(node) }
        for i in 0..nodes.len() { let next = nodes[(i + 1) % nodes.len()]; self.u64(nodes[i], next as u64); self.u64(next + 8, nodes[i] as u64) }
        self.u64(self.state + 0x5e0, head as u64); self.u64(self.state + 0x5e8, filed.len() as u64);
    }
    fn side(&mut self, side: usize) {
        self.table(side, Rva(0x029d_a670));
        let planes = self.some(4, |g| {
            let at = g.object(0x90, Rva(0x029d_a5d0));
            let (design, country) = (g.r.pick(&g.designs.clone()), g.country());
            g.u64(at + 8, design as u64); for i in 0..3 { g.small(at + 0x10 + i * 4, 90) } g.u32(at + 0x1c, country); g.text(at + 0x20); g.hits(at + 0x40);
            at as u64
        });
        self.longs(side + 8, &planes);
        let ships = self.some(5, |g| {
            let at = g.object(0x128, Rva(0x029d_a620));
            let (handle, owner) = ((7000 + g.r.below(900) as u64) << 32 | 51, g.country());
            g.u64(at + 8, handle); g.u32(at + 0x18, owner); g.small(at + 0x1c, 40); g.small(at + 0x20, 6); g.raw(at + 0x28); g.raw(at + 0x30); g.flag(at + 0x38); g.flag(at + 0x39);
            for text in [0x40, 0x60, 0x80, 0xa0] { g.text(at + text) }
            g.raw(at + 0xc0); g.raw(at + 0xc8); g.small(at + 0xd0, 40); g.hits(at + 0xd8);
            at as u64
        });
        self.longs(side + 0x20, &ships);
        let countries = self.some(4, |g| g.country());
        self.numbers(side + 0x38, &countries);
        let (leader, commander) = (self.known_or_gone(LEADER), self.known_or_gone(LEADER));
        self.u64(side + 0x50, leader); self.u64(side + 0x58, commander);
        let officers = self.some(4, |g| {
            let (officer, own, person) = (g.room(0x50), g.room(0x10), g.known_or_gone(PERSON));
            if !g.r.one_in(6) { g.u64(officer + 0x40, own as u64) }
            g.u64(own + 8, person);
            officer as u64
        });
        let data = self.room(officers.len() * 8 + 8);
        for (i, officer) in officers.iter().enumerate() { self.u64(data + i * 8, *officer) }
        self.u64(side + 0x60, data as u64); self.u64(side + 0x68, (data + officers.len() * 8) as u64);
    }

    fn kinds(&mut self) -> Vec<usize> {
        (0..5).map(|i| {
            let at = self.object(0x510, cbuilding_template::VTABLE_RVA);
            let rockets = [0, 0, 1, 2, u32::MAX][i];
            self.u32(at + 8, 100 + i as u32); self.u8(at + 0x20, 1); self.u32(at + 0x2e0, i as u32); self.u32(at + 0x310, rockets);
            at
        }).collect()
    }
    fn buildings(&mut self) {
        let kinds = self.kinds();
        let database = self.room(0x400);
        self.u64(database + 0x3b0, kinds[1] as u64);
        self.global(engine_native_parts::cbuilding_database::SINGLETON_RVA, database as u64);
        for i in 0..self.states.len() {
            let status = self.states[i] + 0x120;
            self.table(status, engine_native::cprovince::buildings::VTABLE_RVA);
            let country = self.country();
            let flags = if self.r.one_in(9) { 1 } else { 2 }; self.u32(status + 0x68, flags); self.u32(status + 0x6c, i as u32 + 1); self.u32(status + 0x70, country);
            let (mut indices, mut own) = (Vec::new(), Vec::new());
            for kind in &kinds {
                if self.r.one_in(3) { indices.push(u32::MAX); continue }
                let building = self.object(0x1f0, cbuilding::VTABLE_RVA);
                let token = read::<u32>(&self.memory, kind + 8).unwrap_or(0);
                self.u32(building + 8, token); self.small(building + 0x40, 12); self.u64(building + 0x1d8, status as u64); self.u64(building + 0x1e0, *kind as u64);
                for list in [0x10, 0x28] {
                    let shares = self.some(4, |g| { let share = g.room(0x90); let level = g.r.below(9) as u16; g.u16(share + 0x48, level.wrapping_sub(2)); g.flag(share + 0x8c); share as u64 });
                    self.longs(building + list, &shares);
                }
                indices.push(own.len() as u32); own.push(building as u64);
            }
            self.numbers(status + 0x20, &indices); self.longs(status + 0x38, &own); self.longs(status + 0x50, &own);
        }
    }

    fn air(&mut self, wings: &[(usize, usize)], bases: &[u64], tasks: &[usize]) {
        let count = 40;
        let factors = self.list(engine_sites::at(self.base, Rva(0x033e_7208)).unwrap(), count, 8);
        for i in 0..count { if self.r.one_in(2) { self.raw(factors + i * 8) } }
        for (place, sorted) in [(Rva(0x033d_da48), false), (Rva(0x033d_da60), true)] {
            let own = self.some(80, |g| (g.r.below(300) as u32, g.r.raw()));
            let mut own = own;
            if sorted && !self.r.one_in(6) { own.sort_unstable(); own.dedup_by_key(|row| row.0); if self.r.one_in(2) { own.reverse() } }
            let data = self.list(engine_sites::at(self.base, place).unwrap(), own.len(), 16);
            for (i, (country, value)) in own.iter().enumerate() { self.u32(data + i * 16, *country); self.u64(data + i * 16 + 8, *value as u64) }
        }
        let table = self.site(engine_native_parts::air_mission::VTABLE_RVA);
        for &(wing, _) in wings {
            let at = wing + 0x90;
            self.zero(at, 0xf0); self.zero(wing + 0x238, 0x10);
            self.u64(at, table);
            for place in [0x50, 0xa8, 0xc0, 0xd0] { self.raw(at + place) }
            if self.r.one_in(3) { self.u64(at + 0xa8, 0) }
            let reached = self.some(5, |g| 1 + g.r.below(40) as u32);
            let data = self.list(at + 0x38, reached.len(), 16);
            for (i, province) in reached.iter().enumerate() { self.u32(data + i * 16, *province) }
            let (area, mask) = (self.r.pick(&self.areas.clone()), if self.r.one_in(4) { 0 } else if self.r.one_in(9) { 6 } else { 1 << self.r.below(18) });
            self.u64(at + 0x30, area as u64); self.small(at + 0x64, 4); self.small(at + 0x70, 40); self.u32(at + 0x14, mask); self.small(at + 0xe0, 60);
            self.modifiers(wing + 0x238);
            let stride = engine_native::air_wing_mission_stats::mission_stat_stride();
            for stat in 0..stride / 8 { self.raw(wing + 0x390 + stat * 8) }
            let records = self.r.below(3);
            let data = self.list(wing + after_strength(0x968), records, stride);
            for i in 0..records * stride / 8 { self.raw(data + i * 8) }
            for i in 0..18 { let index = if self.r.one_in(2) { 255 } else { self.r.below(4) as u8 }; self.u8(wing + after_strength(0x968) + 0x18 + i, index) }
        }
        let mut hosted = Vec::new();
        let mut pass = engine_map_air::map_air_base_reference::Pass::new(self.base);
        for (nth, handle) in bases.iter().enumerate() {
            let own_handle = *handle;
            let Ok(Some(own)) = pass.read_base(self.memory.inner, self.state, *handle) else { continue };
            let at = own.object;
            self.zero(at, 0x90);
            let state = if own.host != 0 || nth % 7 == 0 { 0 } else { self.r.pick(&self.states.clone()) };
            let (kind, place) = ([0, 1, 1, 2][self.r.below(4)], if self.r.one_in(3) { 0 } else { self.r.pick(&self.provinces.clone()) });
            self.u64(at + 0x68, state as u64); self.u32(at + 0x7c, kind); self.u64(at + 0x70, place as u64);
            if state == 0 && !tasks.is_empty() && self.has_carriers {
                let ship = self.object(0xc00, cship::VTABLE_RVA);
                let (handle, task) = (self.named(51, ship), if self.r.one_in(5) { 0 } else { self.r.pick(tasks) });
                self.u64(ship + cship::HANDLE, handle); self.u64(ship + after_strength(cship::TASK_FORCE), task as u64); self.u64(ship + after_strength(cship::CARRIER_AIR_BASE), at as u64);
                if !self.r.one_in(8) { self.u64(at + 0x60, handle); hosted.push(own_handle) }
                let formation = [0, 0x80, 0x83, 1][self.r.below(4)]; self.u8(ship + after_strength(cship::FORMATION_FLAGS), formation);
                self.flag(ship + after_strength(0x801)); self.flag(ship + after_strength(0x802));
                let designs = self.some(4, |g| { let designs = g.designs.clone(); g.r.pick(&designs) as u64 });
                let data = self.list(ship + 0x60, designs.len(), 16);
                for (i, design) in designs.iter().enumerate() { self.u64(data + i * 16, *design) }
            }
            let containers = self.list(at + 0x30, COUNTRIES + 1, 8);
            for (i, country) in self.known.clone().into_iter().enumerate() {
                if self.r.one_in(3) { continue }
                let own = self.object(0xf8, engine_native_parts::ccountry_air_container::VTABLE_RVA);
                self.u32(own + 0xb0, country.id); for word in [0x30, 0xd0, 0xd8, 0xe0, 0xf0] { self.raw(own + word) }
                self.u64(containers + (i + 1) * 8, own as u64);
            }
        }
        let objects: Vec<u64> = bases.iter().filter_map(|handle| pass.read_base(self.memory.inner, self.state, *handle).ok().flatten()).map(|own| own.object as u64).collect();
        for country in self.known.clone() {
            let Some(air) = Array::read(&self.memory, self.word(self.state + 0x690) + 0x30, 8).and_then(|list| list.element(country.canonical_slot, 8)).map(|at| self.word(at)).filter(|&at| at != 0) else { continue };
            let own = self.some(5, |g| if objects.is_empty() { 0 } else { g.r.pick(&objects) });
            self.longs(air + 0x28, &own);
        }
        self.train(wings, &hosted);
        let manager = self.word(self.state + 0x690);
        for list in [0x48, 0x60, 0x78] {
            let data = self.list(manager + list, 9, 0x18);
            for i in 0..9 { let own = self.some(3, |g| 1 + g.r.below(40) as u32); self.numbers(data + i * 0x18, &own); }
        }
        let countries = self.known.clone();
        for country in countries { self.region_map(country.pointer + 0x4d8); let hosts = self.some(4, |g| g.country()); self.numbers(country.pointer + ccountry::VOLUNTEER_HOSTS, &hosts); }
    }

    fn train(&mut self, wings: &[(usize, usize)], hosted: &[u64]) {
        let thresholds = self.room(8 * 8);
        for i in 0..8 { let value = self.r.below(400_000) as u64; self.u64(thresholds + i * 8, value) }
        self.global(Rva(0x033e_70e8), thresholds as u64);
        let kinds: Vec<usize> = (0..3).map(|i| {
            let at = self.object(0x620, csub_unit_definition::VTABLE_RVA);
            self.u64(at + after_strength(0x5a8), if i == 2 { 1 << 33 } else { 0 });
            for kind in 0..4 { self.small(at + after_strength(0x600) + kind * 4, 120) }
            at
        }).collect();
        for &(wing, pool) in wings {
            if self.r.one_in(3) || pool == 0 { continue }
            self.u32(wing + 0xa4, 0); self.u32(wing + 0xa0, 0x801); self.u8(wing + 0x79, 0); self.u64(wing + 0x48, 0);
            let (counter, limit, planes, class) = (self.r.below(4) as u32, 1 + self.r.below(4) as u32, self.r.below(200) as u32, self.r.below(8) as u32);
            self.u32(wing + 0x60, counter); self.u32(wing + 0x64, limit); self.u32(wing + 0x7c, planes); self.u32(wing + 0xac, class);
            let kind = self.r.pick(&kinds); self.u64(pool + 0x20, kind as u64);
            if !hosted.is_empty() && !self.r.one_in(3) { let base = self.r.pick(hosted); self.u64(pool + 0x18, base) }
        }
        let countries = self.known.clone();
        for &(wing, _) in wings {
            let period = self.r.below(3) as u8; self.u8(wing + 0xa8, period);
            let over = if self.r.one_in(3) { self.country() } else if self.r.one_in(5) { u32::MAX } else { 0 }; self.u32(wing + after_strength(0x9c4), over);
            if self.r.one_in(3) { self.u64(wing + 0x2e8, 0); continue }
            let ace = self.object(0x180, Rva(0x0285_be00));
            let handle = if self.r.one_in(8) { self.gone(91) } else { self.named(91, ace) };
            self.u64(wing + 0x2e8, handle);
            let alive = u8::from(!self.r.one_in(6)); self.u8(ace + 0x158, alive);
            self.modifiers(ace + 0x30);
            let country = self.r.pick(&countries); self.u64(ace + 0xe0, country.pointer as u64);
            let other = self.r.pick(wings).0;
            let flies = match self.r.below(4) { 0 => 0, 1 => self.gone(92), _ => self.named(92, other + 0x10) }; self.u64(ace + 0xe8, flies);
        }
    }
    fn region_map(&mut self, at: usize) {
        let hash = |area: usize| (area as u64).to_le_bytes().iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3));
        let sentinel = self.room(0x20);
        let mut own: Vec<usize> = self.areas.clone();
        own.retain(|_| self.r.one_in(2));
        own.sort_by_key(|area| hash(*area) & 7);
        let nodes: Vec<usize> = own.iter().map(|_| self.room(0x20)).collect();
        let buckets = self.room(8 * 16);
        for i in 0..8 { self.u64(buckets + i * 16, sentinel as u64); self.u64(buckets + i * 16 + 8, sentinel as u64) }
        for (i, area) in own.iter().enumerate() {
            let value = self.object(0x70, Rva(0x0286_44f0));
            self.flag(value + 0x38); self.modifiers(value + 0x50);
            let (before, next) = (if i == 0 { sentinel } else { nodes[i - 1] }, nodes.get(i + 1).copied().unwrap_or(sentinel));
            self.u64(nodes[i], before as u64); self.u64(nodes[i] + 8, next as u64); self.u64(nodes[i] + 0x10, *area as u64); self.u64(nodes[i] + 0x18, value as u64);
            let bucket = buckets + (hash(*area) & 7) as usize * 16;
            if i == 0 || hash(own[i - 1]) & 7 != hash(*area) & 7 { self.u64(bucket + 8, nodes[i] as u64) }
            self.u64(bucket, nodes[i] as u64);
        }
        self.u64(sentinel, nodes.last().copied().unwrap_or(sentinel) as u64); self.u64(sentinel + 8, nodes.first().copied().unwrap_or(sentinel) as u64);
        self.u64(at + 8, sentinel as u64); self.u64(at + 0x10, own.len() as u64); self.u64(at + 0x18, buckets as u64); self.u64(at + 0x30, 7); self.u64(at + 0x38, 8);
    }

    fn supply(&mut self) {
        let root = self.word(self.state + cgame_state::SUPPLY_SYSTEM);
        for system in pointers(&self.memory, root + 0x108) {
            let count = self.r.below(4);
            let nodes = self.list(system + 0x1e0, count, 0x70);
            for i in 0..count {
                let (node, province) = (nodes + i * 0x70, 1 + self.r.below(40) as u32);
                self.u32(node, province); self.u32(node + 0x50, province);
                for word in [8, 0x10, 0x18, 0x20, 0x48, 0x58, 0x60] { self.raw(node + word) }
                self.text(node + 0x28); self.flag(node + 0x68);
            }
        }
        let companions = Array::read(&self.memory, root + 0x120, 800).unwrap();
        for slot in 1..companions.count {
            let at = companions.element(slot, 800).unwrap();
            let count = self.r.below(30);
            let nodes = self.list(at + 0xb8, 12, 0xe8);
            let mut pairs: Vec<(u32, u32)> = (0..count).map(|_| (1 + self.r.below(40) as u32, if self.r.one_in(6) { u32::MAX } else { self.r.below(12) as u32 })).collect();
            pairs.sort_unstable(); pairs.dedup_by_key(|pair| pair.0);
            let mut seen = Vec::new();
            pairs.retain(|pair| { let is_new = pair.1 == u32::MAX || !seen.contains(&pair.1); seen.push(pair.1); is_new });
            for (province, node) in &pairs { if *node != u32::MAX { let node_at = nodes + *node as usize * 0xe8; self.u32(node_at, *node); self.u32(node_at + 4, *province); if self.r.one_in(2) { self.raw(node_at + 0x78) } } }
            let data = self.list(at + 0x2c0, pairs.len(), 8);
            for (i, (province, node)) in pairs.iter().enumerate() { self.u32(data + i * 8, *province); self.u32(data + i * 8 + 4, *node) }
            let consumers = self.some(9, |g| g.consumer());
            let list = self.list(at + 0x1b8, consumers.len(), 16);
            for (i, consumer) in consumers.iter().enumerate() { self.u64(list + i * 16, *consumer) }
        }
    }
    fn consumer(&mut self) -> u64 {
        let at = self.room(0x200);
        let kind = self.r.below(6) as u8;
        self.small(at + 0x18, 41); self.u8(at + 0x1c, kind);
        for word in [0x28, 0x48, 0x68] { let value = self.r.below(9_000_000) as u64; self.u64(at + word, value) }
        let ratio = self.r.below(120_000) as u64;
        self.u64(at + 0x30, ratio);
        let count = self.r.below(3);
        let origins = self.list(at + 0x50, count, 0x30);
        for i in 0..count { let value = self.r.below(900_000) as u64; self.u64(origins + i * 0x30 + 0x18, value) }
        for place in [0xa8, 0x1c8, 0x1d0] { let country = self.country(); self.u32(at + place, country) }
        if kind == 2 {
            let base = self.object(0x90, engine_native_parts::cair_base_layout::VTABLE_RVA);
            let (handle, country, place) = (self.named(88, base), self.country(), if self.r.one_in(4) { 0 } else { self.r.pick(&self.provinces.clone()) });
            self.u64(base + 8, handle); self.u64(base + 0x70, place as u64); self.u64(at + 0xa8, handle); self.u32(at + 0xb0, country);
        }
        self.named(89, at)
    }

    fn state_inputs(&mut self) {
        let countries = self.known.clone();
        let global = engine_sites::at(self.base, engine_native_parts::cstrategic_resource_database_layout::SINGLETON_RVA).and_then(|at| read::<u64>(&self.memory, at)).unwrap_or(0) as usize;
        let resources = Array::read(&self.memory, global + 0x40, 4).unwrap();
        let tokens: Vec<u32> = (0..resources.count).map(|i| read::<u32>(&self.memory, resources.element(i, 4).unwrap()).unwrap()).collect();
        let mut keys = Vec::new();
        for item in pointers(&self.memory, global + 0x28).into_iter().skip(1) { for place in [0xf0, 0xf4, 0xfc] { keys.extend(read::<u32>(&self.memory, item + place)) } }
        let of_states: Vec<u32> = keys.iter().copied().chain([0x292]).collect();
        let modifiers: Vec<usize> = (0..3).map(|_| { let at = self.object(0x1d0, engine_native::cdynamic_modifier::VTABLE_RVA); while self.word(at + 0x38) == 0 { self.text(at + 0x28) } at }).collect();
        for i in 0..self.states.len() {
            let at = self.states[i];
            let (owner, holder) = (self.country(), if self.r.one_in(8) { 0 } else { self.country() });
            self.u32(at + 0xc8, owner); self.u32(at + 0xcc, holder);
            let own: Vec<u64> = self.provinces.iter().skip(i * 5).take(if i == 7 { 0 } else { 5 }).map(|at| *at as u64).collect();
            self.longs(at + 0x18, &own);
            for list in [0x98, 0xb0] { let own = self.some(4, |g| g.country()); self.numbers(at + list, &own); }
            let own = self.some(3, |g| g.r.next());
            self.longs(at + 0x800, &own);
            self.flag(at + 0x1b4);
            self.table(at + 0x1b8, Rva(0x029c_e1e8));
            let pool = self.list(at + 0x1c0, tokens.len() + 1, 16);
            for (nth, token) in tokens.iter().enumerate() { let value = if self.r.one_in(2) { 0 } else { self.r.raw() }; self.u64(pool + 16 + nth * 16, value as u64); self.u32(pool + 24 + nth * 16, *token) }
            self.modifiers_with(at + 0x558, &of_states);
            self.table(at + 0x788, Rva(0x0285_3f18)); self.u32(at + 0x788 + 0x18, i as u32 + 1);
            let count = self.r.below(4);
            let entries = self.list(at + 0x788 + 0x28, count, 0x40);
            for nth in 0..count {
                let entry = entries + nth * 0x40;
                let (country, modifier) = (self.country(), self.r.pick(&modifiers));
                self.table(entry, Rva(0x0285_3ec8)); self.u32(entry + 8, country); self.small(entry + 12, 9); self.u64(entry + 0x18, modifier as u64); self.flag(entry + 0x20);
            }
            let buckets = self.room(9 * 0xd0);
            for bucket in 0..8 { if self.r.one_in(2) { let (country, distance) = (self.country(), 1 + self.r.below(3) as u8); self.u8(buckets + bucket * 0xd0 + 4, distance); self.u32(buckets + bucket * 0xd0 + 8, country); self.modifiers_with(buckets + bucket * 0xd0 + 0x20, &of_states) } }
            self.u64(at + 0x8d0, buckets as u64); self.u32(at + 0x8dc, 7); self.u8(at + 0x8e0, 1);
        }
        for country in &countries {
            let own = self.word(country.pointer + ccountry::RESOURCES);
            if own == 0 { continue }
            self.zero(own + 0x700, 0xc0);
            let states = self.states.clone();
            let origins = self.some(6, |g| { let at = g.object(0x90, Rva(0x029d_8dc0)); let state = g.r.pick(&states); g.u64(at + 0x80, state as u64); at as u64 });
            self.longs(own + 0x710, &origins);
            let count = self.r.below(4);
            let entries = self.list(own + 0x7a0, count, 0x20);
            for i in 0..count {
                self.small(entries + i * 0x20, 300);
                let some = self.r.below(4);
                let amounts = self.list(entries + i * 0x20 + 8, some, 16);
                for nth in 0..some { let resource = self.r.below(tokens.len() + 1) as u32; self.u32(amounts + nth * 16, resource); self.raw(amounts + nth * 16 + 8) }
            }
        }
    }

    fn raids(&mut self) {
        let system = self.word(self.state + 0x3f0);
        if system == 0 { return }
        let army_leader = engine_native::carmy_leader::VTABLE_RVA;
        let targets: Vec<u64> = (0..9).map(|_| {
            let at = self.room(0x50);
            match self.r.below(5) {
                0 => {
                    let state = self.r.pick(&self.states.clone());
                    let all = pointers(&self.memory, state + 0x120 + 0x38);
                    let building = if all.is_empty() { 0 } else { self.r.pick(&all) };
                    self.u64(at + 8, building as u64);
                }
                1 => { let place = self.r.pick(&self.provinces.clone()); self.u64(at + 0x10, place as u64) }
                2 => { let state = self.r.pick(&self.states.clone()); self.u64(at + 0x18, state as u64) }
                _ => {
                    let (leader, place) = (self.object(0x1100, army_leader), self.r.pick(&self.provinces.clone()));
                    let handle = self.named(90, leader);
                    let captor = self.country();
                    self.u32(leader + 0x105c, captor);
                    if self.r.one_in(4) { self.u64(leader, 7) }
                    self.u64(at + 0x20, handle); self.u64(at + 0x28, place as u64);
                }
            }
            self.flag(at + 0x31);
            let count = self.r.below(70);
            let bits = self.list(at + 0x38, count, 1);
            for i in 0..count { self.flag(bits + i) }
            at as u64
        }).collect();
        self.longs(system + 8, &targets);
        for memo in [system + 0x230, system + 0x258] {
            let (mask, extra) = (15_usize, 4_usize);
            let cells = self.room((mask + 1 + extra + 1) * 0x20);
            let mut count = 0;
            for i in 0..mask + 1 + extra {
                if self.r.one_in(2) { continue }
                count += 1;
                let distance = 1 + self.r.below(4) as u8; self.u8(cells + i * 0x20 + 4, distance); self.small(cells + i * 0x20 + 8, 6); self.u32(cells + i * 0x20 + 12, i as u32); self.raw(cells + i * 0x20 + 16); self.flag(cells + i * 0x20 + 24);
            }
            self.u8(cells + (mask + 1 + extra) * 0x20 + 4, 0xff);
            let locked = u32::from(self.r.one_in(9));
            self.zero(memo, 0x28);
            self.u64(memo + 8, cells as u64); self.u32(memo + 0x10, count); self.u32(memo + 0x14, mask as u32); self.u8(memo + 0x18, extra as u8); self.u32(memo + 0x20, locked);
        }
        for country in self.known.clone() {
            let status = self.word(country.pointer + ccountry::PROGRAM_STATUS);
            for program in pointers(&self.memory, status + 0x20) { if status != 0 && self.r.one_in(2) { let owner = self.country(); self.u32(program + 0x18, owner) } }
        }
        self.intel();
        self.scores();
    }

    fn intel(&mut self) {
        let countries = self.known.clone();
        let bound = self.object(0x80, engine_native_parts::cstatic_modifier::VTABLE_RVA);
        self.modifiers(bound + 0x10);
        let fixed = self.room(0x140);
        let absent = self.r.one_in(5);
        self.u64(fixed + 0x130, if absent { 0 } else { bound as u64 });
        self.global(Rva(0x033d_e590), fixed as u64);
        let agents: Vec<u64> = (0..12).map(|_| {
            let at = self.object(0x1100, engine_native_parts::coperative_leader_layout::VTABLE_RVA);
            let handle = self.named(AGENT, at);
            let mission = self.object(0x20, Rva(0x02a9_8f90));
            let (kind, target) = (if self.r.one_in(3) { 1 } else { 3 }, if self.r.one_in(8) { 0 } else { self.country() });
            self.u64(at + 8, handle); self.modifiers(at + 0x418); self.u32(mission + 0x10, target);
            self.u64(at + 0x1088 + 0x10, mission as u64); self.u32(at + 0x1088 + 0x18, kind);
            let mut homes = self.some(4, |g| g.country());
            homes.sort_unstable(); homes.dedup();
            self.numbers(at + 0xf68, &homes);
            handle
        }).collect();
        let manager = self.word(self.state + 0x6a0);
        for (nth, country) in countries.iter().enumerate() {
            self.modifiers(country.pointer + 0x5b8);
            let agency = if nth == 2 { 0 } else { self.object(0x150, Rva(0x029f_e450)) };
            self.u64(country.pointer + ccountry::INTELLIGENCE_AGENCY, agency as u64);
            if agency != 0 {
                self.u64(agency + 0x78, country.pointer as u64);
                if !self.r.one_in(4) { let crypto = self.object(0x40, Rva(0x02a3_7ef0)); self.u64(crypto + 8, country.pointer as u64); self.u64(agency + 0x138, crypto as u64) }
            }
            let Some(slot) = Array::read(&self.memory, manager + 8, 8).and_then(|list| list.element(country.canonical_slot, 8)) else { continue };
            let working = if self.r.one_in(6) { 0 } else { self.object(0x1c8, Rva(0x02a1_e598)) };
            self.u64(slot, working as u64);
            if working == 0 { continue }
            self.u32(working + 8, country.id);
            let own = self.some(8, |g| if g.r.one_in(6) { g.gone(AGENT) } else { g.r.pick(&agents) });
            self.longs(working + 0x28, &own);
        }
        let countries: Vec<usize> = countries.iter().map(|country| self.word(country.pointer + ccountry::PROGRAM_STATUS)).collect();
        for status in countries { if status != 0 { self.count(status + 0x20, 4) } }
    }

    fn scores(&mut self) {
        let manager = self.word(self.state + 0x690);
        let count = self.areas.len() + 1;
        for (slot, air) in pointers(&self.memory, manager + 0x30).into_iter().enumerate().take(COUNTRIES) {
            let scores = self.list(air + 0xe0, count, 0xa0);
            for i in 0..count {
                let at = scores + i * 0xa0;
                let empty = self.r.one_in(3);
                if !empty { for word in [0, 8, 0x10, 0x18, 0x30, 0x38, 0x40, 0x48, 0x80] { self.raw(at + word) } let (own, other) = (self.r.below(300) as u16, self.r.below(300) as u16); self.u16(at + 0x28, own); self.u16(at + 0x2a, other) }
                for place in [0x50, 0x60] { let some = if empty { 0 } else { self.r.below(7) }; self.tree(at + place, some) }
            }
            let _ = slot;
        }
    }
    fn tree(&mut self, at: usize, count: usize) {
        let head = self.room(0x30);
        let nodes: Vec<usize> = (0..count).map(|_| self.room(0x30)).collect();
        fn link<M: Memory>(g: &mut Graft<'_, M>, nodes: &[usize], parent: usize, head: usize) -> usize {
            if nodes.is_empty() { return head }
            let middle = g.r.below(nodes.len());
            let own = nodes[middle];
            let (left, right) = (link(g, &nodes[..middle], own, head), link(g, &nodes[middle + 1..], own, head));
            g.u64(own, left as u64); g.u64(own + 8, parent as u64); g.u64(own + 16, right as u64);
            own
        }
        let root = link(self, &nodes, head, head);
        for (i, node) in nodes.iter().enumerate() { self.u32(node + 0x20, i as u32 * 3 + 1); self.raw(node + 0x28) }
        self.u64(head, nodes.first().copied().unwrap_or(head) as u64); self.u64(head + 8, root as u64); self.u64(head + 16, nodes.last().copied().unwrap_or(head) as u64);
        self.u8(head + 0x18, 1); self.u8(head + 0x19, 1);
        self.u64(at, head as u64); self.u64(at + 8, count as u64);
    }

    fn trees(&mut self) {
        let countries = self.known.clone();
        for country in countries.iter().step_by(2) {
            let mut open = vec![(country.pointer + 0x5b8, 0)];
            while let Some((node, depth)) = open.pop() {
                if depth > 0 { self.modifiers(node); self.text(node + 0x48) }
                let count = if depth > 3 { 0 } else { self.r.below(4) };
                let own: Vec<u64> = (0..count).map(|_| self.room(0x90) as u64).collect();
                self.longs(node + 0x18, &own);
                open.extend(own.iter().map(|at| (*at as usize + 0x10, depth + 1)));
            }
        }
    }

    fn definitions(&mut self) {
        use engine_native::modifier_definition as md;
        if !self.r.one_in(3) { return }
        self.global(md::ELIGIBILITY_CALLBACK_RVA, engine_sites::at(self.base, md::ELIGIBILITY_FLAGS_GETTER_RVA).map_or(0, |at| at as u64));
        let features = self.site(md::TRADE_FEATURE_FLAGS_RVA) as usize; self.small(features, 8);
        let Some(table) = Array::read(&self.memory, self.site(md::TABLE_RVA) as usize, md::STRIDE) else { return };
        for key in KEYS { if let Some(own) = table.element(key, md::STRIDE) { self.small(own + md::FEATURE_SELECTOR, 5) } }
    }

    fn groups(&mut self) {
        use engine_native::{carmy, carmy_leader, corders_group as orders, corders_group_member as member};
        let mut roots = Vec::new();
        let _ = orders::walk_roots(self.memory.inner, self.base, &mut roots);
        let mut units: BTreeMap<usize, usize> = BTreeMap::new();
        for country in self.known.clone() { for division in pointers(&self.memory, country.pointer + ccountry::DIVISIONS) { units.insert(self.word(division + carmy::ORDERS_GROUP), division); } }
        for root in roots {
            if self.r.one_in(2) { continue }
            let level = self.r.below(4) as u8; self.u8(root.pointer + orders::MOTORIZATION_LEVEL, level);
            let leader = self.object(0x100, carmy_leader::VTABLE_RVA);
            let handle = self.named(LEADER, leader);
            self.u64(leader + 8, handle); self.u64(root.pointer + orders::LEADER, leader as u64);
            if let Some(division) = units.get(&root.pointer).copied() { self.u64(root.pointer + orders::HQ_PROVIDER, (division + member::HOST_OFFSET) as u64) }
        }
    }

    fn fuel(&mut self) {
        let countries = self.known.clone();
        for country in &countries {
            self.zero(country.pointer + 0x1590, 0x10);
            self.small(country.pointer + ccountry::SURRENDER_TARGET, 300);
            let status = self.word(country.pointer + ccountry::FUEL_STATUS);
            if status != 0 { for place in [0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x38, 0x40, 0x68, 0x70, 0x90] { self.raw(status + place) } }
            let consumers = self.list(status + 0x48, 3, 0x18);
            for i in 0..3 { self.small(consumers + i * 0x18, 9); self.raw(consumers + i * 0x18 + 8); self.raw(consumers + i * 0x18 + 16) }
            let convoys = country.pointer + ccountry::CONVOY_STATE;
            self.table(convoys, Rva(0x0286_4500)); self.u32(convoys + 8, country.id); self.pool(convoys + 0x10);
            let production = self.word(country.pointer + ccountry::PRODUCTION_STATUS);
            if production != 0 { self.small(production + 0x4c8, 90) }
        }
    }
}

#[expect(non_snake_case)]
mod ccountry_list {
    use super::*;
    pub const COUNTRIES: usize = 0x310;
    pub fn NAVIES<M: Memory>(g: &Graft<'_, M>) -> usize { g.word(g.state + cgame_state::STRATEGIC_NAVY_MANAGER) + 8 }
    pub fn SYSTEMS<M: Memory>(g: &Graft<'_, M>) -> usize { g.word(g.state + cgame_state::SUPPLY_SYSTEM) + 0x108 }
    pub fn AIR<M: Memory>(g: &Graft<'_, M>) -> usize { g.word(g.state + 0x690) + 0x30 }
    pub fn COMPANIONS<M: Memory>(g: &Graft<'_, M>) -> usize { g.word(g.state + cgame_state::SUPPLY_SYSTEM) + 0x120 }
}

pub fn graft<'a, M: Memory>(inner: &'a M, base: usize, state: usize, hour: i32, seed: u64) -> Grafted<'a, M> {
    let countries = ccountry::Reader::new(inner, base, state).expect("the recorded run has countries");
    let known: Vec<Country> = (1..=COUNTRIES as u32).filter_map(|slot| countries.at(slot).ok().flatten()).collect();
    let found = crate::Found::of(inner, base, state);
    let mut g = Graft {
        memory: Grafted { inner, objects: Vec::new(), changed: BTreeMap::new(), headers: BTreeMap::new() }, base, state, hour, r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), next: 100_000, has_carriers: seed % 3 == 0,
        known, areas: Vec::new(), provinces: Vec::new(), states: Vec::new(), designs: Vec::new(), handles: BTreeMap::new(),
    };
    let wings: Vec<(usize, usize)> = found.wings.iter().filter(|wing| wing.row.owner_slot as usize <= COUNTRIES).map(|wing| (wing.pointer, wing.pool)).collect();
    g.world();
    g.leaders();
    let tasks = g.navies();
    g.sunk();
    g.results();
    g.buildings();
    g.air(&wings, &found.bases.iter().copied().step_by(BASES).collect::<Vec<_>>(), &tasks);
    g.supply();
    g.state_inputs();
    g.trees();
    g.raids();
    g.fuel();
    g.definitions();
    g.groups();
    g.register();
    g.memory
}

pub fn write(of: &Grafted<'_, impl Memory>, out: &mut Vec<u8>) {
    let long = |out: &mut Vec<u8>, value: usize| out.extend_from_slice(&(value as u64).to_le_bytes());
    long(out, of.objects.len());
    for (at, bytes) in &of.objects { long(out, *at); long(out, bytes.len()); out.extend_from_slice(bytes) }
    let mut runs: Vec<(usize, Vec<u8>)> = Vec::new();
    for (at, value) in &of.changed { match runs.last_mut() { Some((start, bytes)) if *start + bytes.len() == *at => bytes.push(*value), _ => runs.push((*at, vec![*value])) } }
    long(out, runs.len());
    for (at, bytes) in &runs { long(out, *at); long(out, bytes.len()); out.extend_from_slice(bytes) }
    let headers: Vec<usize> = of.headers.values().flatten().copied().collect();
    long(out, headers.len());
    for at in headers { long(out, at) }
    long(out, of.headers.get(&WIDE).map_or(0, Vec::len));
}
