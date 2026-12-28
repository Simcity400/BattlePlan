use engine_native::{ccharacter, ccountry, cgame_state, creference_registry, cstate, cunit};
use engine_native_memory::{Memory, country_identity::{Country, MODIFIER_ACCUMULATOR}, cpdx_array::Array, memory::Raw, read};
use engine_sites::Rva;
use std::collections::BTreeMap;

pub type Edits = BTreeMap<u64, u8>;
pub struct Edited<'a, M: Memory> { pub inner: &'a M, pub edits: Edits }

impl<M: Memory> Memory for Edited<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        let start = address as u64;
        let Some(end) = start.checked_add(to.len() as u64) else { return false };
        let mut at = start;
        for (&place, &byte) in self.edits.range(start..end) {
            if place > at && !self.inner.copy(at as usize, &mut to[(at - start) as usize..(place - start) as usize]) { return false }
            to[(place - start) as usize] = byte;
            at = place + 1;
        }
        at == end || self.inner.copy(at as usize, &mut to[(at - start) as usize..])
    }
}

pub fn write(edits: &Edits) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut next = None;
    for (&at, byte) in edits {
        if next != Some(at) { let _ = write!(out, "{}{at} ", if next.is_some() { "\n" } else { "" }); }
        let _ = write!(out, "{byte:02x}");
        next = Some(at + 1);
    }
    out.push('\n');
    out
}
const FREE: u64 = 0x1000_0000_0000;
const SPEED: u32 = 0xcd;
const SHARED: u32 = 0xcf;
const COMBAT_INTEL: u32 = 0x24b;
const LOCAL_INTEL: u32 = 0x4b;
const SCIENTIST_SPEED: u32 = 0x27a;
const BREAKTHROUGH: u32 = 0x27b;

struct Maker<'a, M: Memory> { memory: Edited<'a, M>, base: usize, state: u64, next: u64, random: u64, countries: Vec<(u64, u32)>, templates: Vec<u64>, scientists: Vec<u64>, handles: Vec<u64>, commanders: Vec<u64>, sources: Vec<u64>, fields: Vec<u64>, slots: BTreeMap<u32, u32> }

pub fn few(every: &[Country], seed: u64) -> Vec<Country> {
    let step = (every.len() / 16).max(1);
    every.iter().enumerate().filter(|(i, _)| *i < 8 || (*i + seed as usize) % step == 0).map(|(_, country)| *country).collect()
}

pub fn leave<M: Memory>(inner: &M, state: usize, stay: &[Country], edits: &mut Edits) {
    let lists = [cgame_state::COUNTRIES, cgame_state::COUNTRY_LINKS].map(|offset| Array::read(inner, state + offset, 4));
    let [Some(countries), Some(links)] = lists else { return };
    for slot in (1..countries.count).filter(|slot| stay.iter().all(|country| country.canonical_slot != *slot)) {
        for i in 0..8 { edits.insert(countries.data as u64 + u64::from(slot) * 8 + i, 0); }
    }
    for raw in 1..links.count {
        let at = links.data + raw as usize * 4;
        let slot = read::<u32>(inner, at).unwrap_or(0);
        if slot == 0 || stay.iter().any(|country| country.canonical_slot == slot) { continue }
        let other = stay[raw as usize % stay.len()].canonical_slot;
        for (i, byte) in other.to_le_bytes().into_iter().enumerate() { edits.insert((at + i) as u64, byte); }
    }
}

pub fn make<M: Memory>(inner: &M, base: usize, state: usize, seed: u64, every: &[Country]) -> Edits {
    let mut maker = Maker { memory: Edited { inner, edits: Edits::new() }, base, state: state as u64, next: FREE, random: seed, countries: every.iter().map(|country| (country.pointer as u64, country.id)).collect(), templates: vec![], scientists: vec![], handles: vec![], commanders: vec![], sources: vec![], fields: vec![], slots: every.iter().map(|country| (country.id, country.canonical_slot)).collect() };
    maker.keys();
    maker.people();
    maker.research();
    if seed % 4 == 3 { maker.other_definition() }
    maker.battalions();
    maker.training();
    maker.projects();
    maker.sight();
    maker.occupation();
    maker.memory.edits
}

impl<M: Memory> Maker<'_, M> {
    fn roll(&mut self) -> u64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, end: u64) -> u64 { self.roll() % end.max(1) }
    fn one_in(&mut self, n: u64) -> bool { self.below(n) == 0 }
    fn pick(&mut self, from: &[u64]) -> u64 { if from.is_empty() { 0 } else { from[self.below(from.len() as u64) as usize] } }
    fn number(&mut self) -> i64 {
        match self.below(8) {
            0 => 0,
            1 => 1,
            2 => -1,
            3 => i64::MIN,
            4 => i64::MAX,
            5 => self.below(2_000_000) as i64 - 1_000_000,
            6 => (self.roll() >> 24) as i64,
            _ => self.roll() as i64,
        }
    }
    fn modest(&mut self) -> i64 { self.below(400_000) as i64 - 200_000 }
    fn get<T: Raw>(&self, at: u64) -> Option<T> { read::<T>(&self.memory, at as usize) }
    fn pointer(&self, at: u64) -> u64 { self.get::<u64>(at).unwrap_or(0) }
    fn put(&mut self, at: u64, bytes: &[u8]) { for (i, &byte) in bytes.iter().enumerate() { self.memory.edits.insert(at + i as u64, byte); } }
    fn put_8(&mut self, at: u64, value: u8) { self.put(at, &[value]) }
    fn put_32(&mut self, at: u64, value: u32) { self.put(at, &value.to_le_bytes()) }
    fn put_64(&mut self, at: u64, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn some_32(&mut self, at: u64) { let value = self.number() as u32; self.put_32(at, value) }
    fn some_64(&mut self, at: u64) { let value = self.number() as u64; self.put_64(at, value) }
    fn modest_64(&mut self, at: u64) { let value = self.modest() as u64; self.put_64(at, value) }
    fn some_8(&mut self, at: u64) { let value = self.roll() as u8; self.put_8(at, value) }
    fn supply(&mut self, at: u64, len: u64) {
        for word in at / 8..(at + len).div_ceil(8) { if self.get::<u64>(word * 8).is_none() { self.put_64(word * 8, 0) } }
    }
    fn room(&mut self, len: u64) -> u64 {
        let at = self.next;
        self.next += len.max(1).div_ceil(16) * 16;
        self.put(at, &vec![0; (self.next - at) as usize]);
        at
    }
    fn site(&self, place: usize) -> u64 { engine_sites::at(self.base, Rva(place)).unwrap_or(0) as u64 }
    fn class(&mut self, at: u64, place: usize) { let table = self.site(place); self.put_64(at, table) }
    fn list(&mut self, at: u64, data: u64, count: u64) { self.put_64(at, data); self.put_32(at + 8, count as u32); self.put_32(at + 12, count as u32) }
    fn pointers_to(&mut self, at: u64, objects: &[u64]) {
        let data = self.room(objects.len() as u64 * 8);
        for (i, &object) in objects.iter().enumerate() { self.put_64(data + i as u64 * 8, object) }
        self.list(at, data, objects.len() as u64);
    }
    fn numbers_to(&mut self, at: u64, numbers: &[u32]) {
        let data = self.room(numbers.len() as u64 * 4);
        for (i, &number) in numbers.iter().enumerate() { self.put_32(data + i as u64 * 4, number) }
        self.list(at, data, numbers.len() as u64);
    }
    fn elements(&self, at: u64, stride: u64) -> Vec<u64> {
        let Some(list) = Array::read(&self.memory, at as usize, stride as usize) else { return vec![] };
        (0..u64::from(list.count).min(20_000)).map(|i| list.data as u64 + i * stride).collect()
    }
    fn objects(&self, at: u64) -> Vec<u64> { self.elements(at, 8).into_iter().map(|at| self.pointer(at)).filter(|&at| at != 0).collect() }
    fn text(&mut self, at: u64) {
        let len = match self.below(5) { 0 => 0, 1 => 15, 2 => 16 + self.below(300), _ => 1 + self.below(14) };
        let bytes: Vec<u8> = (0..len).map(|_| b'a' + (self.roll() % 26) as u8).collect();
        self.put(at, &[0; 32]);
        if len < 16 { self.put(at, &bytes) } else { let heap = self.room(len + 1); self.put(heap, &bytes); self.put_64(at, heap) }
        self.put_64(at + 16, len);
        let capacity = if len < 16 { 15 } else { len + self.below(9) };
        self.put_64(at + 24, capacity);
    }
    fn modifiers(&mut self, at: u64, keys: &[u32]) {
        let data = self.room(keys.len() as u64 * 16);
        for (i, &key) in keys.iter().enumerate() {
            self.put_32(data + i as u64 * 16, key);
            self.modest_64(data + i as u64 * 16 + 8);
        }
        self.list(at, data, keys.len() as u64);
    }
    fn some_modifiers(&mut self, at: u64, from: &[u32]) {
        let mut keys: Vec<u32> = from.iter().copied().filter(|_| self.random % 3 != 0 || self.random % 2 == 0).collect();
        keys.retain(|_| !self.one_in(3));
        keys.sort_unstable();
        self.modifiers(at, &keys);
    }
    fn sources(&mut self, at: u64, depth: u64) {
        let mut sources = vec![];
        for _ in 0..self.below(4) {
            let source = self.room(0x90);
            self.some_modifiers(source + 0x10, &[LOCAL_INTEL, SPEED, SHARED]);
            self.text(source + 0x58);
            if depth != 0 && self.one_in(2) { self.sources(source + 0x28, depth - 1) }
            sources.push(source);
        }
        self.pointers_to(at, &sources);
    }

    fn keys(&mut self) {
        let table = self.pointer(self.site(0x33d_d1d0));
        let features = if self.pointer(self.site(0x33d_e580)) == 0 { 0 } else { self.get::<u32>(self.site(0x33d_d698)).unwrap_or(0) };
        let off = 1_u32 << features.trailing_ones().min(31);
        for key in [LOCAL_INTEL, SPEED, SHARED, COMBAT_INTEL, SCIENTIST_SPEED, BREAKTHROUGH] {
            let row = table + u64::from(key) * 0x78;
            let (flags, selector) = ([0, 0, 16, 0x100][self.below(4) as usize], [0, 0, 1, 8, off, off][self.below(6) as usize]);
            self.put_32(row + 0x60, flags);
            self.put_32(row + 0x68, selector);
        }
        for place in [0x33d_daa9, 0x33d_daa3] { let at = self.site(place); self.some_8(at) }
        for (place, bytes) in [(0x33d_f328, 8), (0x33e_4658, 8), (0x33e_4328, 8), (0x33e_4280, 8), (0x33e_4138, 8), (0x33e_41e0, 8), (0x33e_46e8, 8), (0x33e_4c18, 8), (0x33e_55b8, 8), (0x33e_5328, 8), (0x33e_5cd0, 8), (0x33e_525c, 4)] {
            let at = self.site(place);
            if bytes == 4 { let value = self.below(20) as u32; self.put_32(at, value) } else { self.modest_64(at) }
        }
        let speeds = self.room(12 * 8);
        for i in 0..12 { self.modest_64(speeds + i * 8) }
        let at = self.site(0x33e_73d0);
        self.list(at, speeds, 12);
    }

    fn people(&mut self) {
        let manager = self.pointer(self.state + cgame_state::CHARACTER_MANAGER as u64);
        let mut everyone = self.objects(manager + 0x10);
        everyone.extend(self.objects(manager + 0x28));
        let mut table = vec![];
        for (country, _) in self.countries.clone() {
            for program in self.objects(self.pointer(country + ccountry::PROGRAM_STATUS as u64) + 0x20) {
                for token in self.elements(self.pointer(program + 0x48) + 0x298, 4) { let token = self.get::<u32>(token).unwrap_or(1); self.fields.push(u64::from(token)) }
            }
        }
        for &at in &everyone {
            let template = self.pointer(self.pointer(at + ccharacter::SCIENTIST as u64) + 0x128);
            if let Some(source) = self.get::<u64>(template + 0x60 + 0x2c) { self.sources.push(source) }
        }
        for &at in &everyone {
            let scientist = self.pointer(at + ccharacter::SCIENTIST as u64);
            if scientist != 0 {
                self.scientists.push(scientist);
                self.class(scientist, 0x29f_b128);
                self.put_64(scientist + 8, at);
                let id = self.get::<u32>(at + ccharacter::ID as u64).unwrap_or(0);
                let handle = (u64::from(id) << 32) | u64::from(ccharacter::REFERENCE_TYPE);
                self.handles.push(handle);
                table.push((handle, at));
                if self.one_in(3) {
                    let template = self.room(0xa0);
                    self.class(template, 0x27e_3720);
                    self.condition(template + 0x60);
                    self.put_64(scientist + 0x128, if self.random % 4 == 0 { 0 } else { template });
                }
                self.supply(scientist + 0x58, 0x30);
                self.supply(scientist + 0x130, 8);
                self.trained(scientist);
                self.some_modifiers(scientist + 0x58, &[SCIENTIST_SPEED, BREAKTHROUGH]);
                if self.one_in(2) { self.some_8(scientist + 0x130); self.some_32(scientist + 0x134) }
                for skill in self.elements(scientist + 0x110, 0x20) {
                    if self.one_in(3) { let level = self.below(12) as u32; self.put_32(skill + 0x18, level); self.some_64(skill + 0x10) }
                }
                for one in self.objects(scientist + 0x30) { self.supply(one + 0x58, 0x20); if self.one_in(2) { self.some_modifiers(one + 0x58, &[SPEED, SCIENTIST_SPEED, BREAKTHROUGH]) } }
            }
            let operative = self.pointer(at + ccharacter::OPERATIVE as u64);
            if operative != 0 && let Ok(Some(leader)) = creference_registry::resolve(&self.memory, self.base, operative) {
                let leader = leader as u64;
                self.commanders.push(operative);
                let role = self.room(0x80);
                self.class(role, 0x2a3_a8a8);
                self.condition(role + 0x48);
                self.put_64(leader + 0x18, if self.random % 2 == 0 { role } else { 0 });
                self.put_8(leader + 0xf50, (self.random / 2 % 2) as u8);
                self.text(leader + 0x40);
                self.some_32(leader + 0x120);
                self.some_32(leader + 0xe7c);
                if self.one_in(4) { self.put_64(leader + 0xe60, 0) }
                let name = leader + 0xfd0;
                if self.get::<u64>(name).is_some() {
                    self.text(name + 0x10);
                    self.text(name + 0x88);
                    self.some_32(name + 0x80);
                    let (ordered, made, kind) = (self.below(2) as u8, self.below(2) as u8, if self.one_in(6) { 1 } else { 2 });
                    self.put_8(name + 0xa8, ordered);
                    self.put_8(name + 0xa9, made);
                    self.put_32(name + 0x08, kind);
                }
            }
        }
        self.characters(table);
        for &at in &everyone {
            if self.commanders.is_empty() || !self.one_in(20) { continue }
            let commander = self.pick(&self.commanders.clone());
            self.put_64(at + ccharacter::UNIT_LEADER as u64, commander);
            let (template, role) = (self.room(0x250), self.room(0x80));
            self.class(template, 0x2a3_74d8);
            self.class(role, 0x2a3_a8a8);
            self.condition(role + 0x48);
            self.put_64(template + 0x230, if self.random % 3 == 0 { 0 } else { role });
            self.put_64(at + 0x20, if self.random % 5 == 0 { 0 } else { template });
        }
    }
    fn trained(&mut self, scientist: u64) {
        if Array::read(&self.memory, scientist as usize + 0x110, 0x20).is_none() {
            let count = self.below(4);
            let skills = self.room(count * 0x20);
            for i in 0..count { let token = self.pick(&self.fields.clone()); self.put_32(skills + i * 0x20, token as u32); self.some_64(skills + i * 0x20 + 0x10); let level = self.below(12) as u32; self.put_32(skills + i * 0x20 + 0x18, level) }
            self.list(scientist + 0x110, skills, count);
        }
        if Array::read(&self.memory, scientist as usize + 0x30, 8).is_none() { self.pointers_to(scientist + 0x30, &[]) }
        for one in self.objects(scientist + 0x30) {
            self.class(one, 0x279_9590);
            if self.get::<u32>(one + 8).is_none() { let token = 1 + self.below(900) as u32; self.put_32(one + 8, token) }
        }
    }
    fn condition(&mut self, at: u64) {
        self.class(at, 0x279_64c8);
        let children = self.below(3);
        let data = self.room(children * 8);
        self.list(at + 8, data, children);
        let (source, flag) = (self.pick(&self.sources.clone()), self.below(3) as u8);
        self.put_64(at + 0x2c, source);
        self.put_8(at + 0x34, flag);
    }
    fn characters(&mut self, mut table: Vec<(u64, u64)>) {
        let exponent = 12;
        let mask = (1_u64 << exponent) - 1;
        let home = |handle: u64| { let hash = handle.rotate_left(32).wrapping_mul(creference_registry::HASH_MULTIPLIER); u64::from((hash >> 32) as u32 ^ hash as u32) & mask };
        table.sort_unstable_by_key(|&(handle, _)| (home(handle), handle));
        table.dedup_by_key(|&mut (handle, _)| handle);
        let entries = self.room((mask + exponent + 4) * 24);
        let mut next = 0;
        for &(handle, object) in &table {
            let place = next.max(home(handle));
            next = place + 1;
            self.put_8(entries + place * 24 + 4, (place - home(handle) + 1) as u8);
            self.put_64(entries + place * 24 + 8, handle);
            self.put_64(entries + place * 24 + 16, object);
        }
        self.put_8(entries + (mask + exponent + 3) * 24 + 4, 255);
        let root = self.room(0x20);
        self.put_64(root + 8, entries);
        self.put_32(root + 0x10, table.len() as u32);
        self.put_32(root + 0x14, mask as u32);
        self.put_8(root + 0x18, exponent as u8 + 2);
        let at = self.site(0x34f_fc00) + u64::from(ccharacter::REFERENCE_TYPE) * 8;
        self.put_64(at, root);
    }

    fn research(&mut self) {
        let ids: Vec<u32> = self.countries.iter().map(|&(_, id)| id).collect();
        let first = self.pointer(self.countries.first().map_or(0, |&(country, _)| country) + ccountry::TECHNOLOGY_STATUS as u64);
        self.templates = self.objects(first + 0x88).into_iter().map(|technology| self.pointer(technology + 0x160)).filter(|&at| at != 0).collect();
        for template in self.templates.clone() {
            if self.one_in(3) { self.some_32(template + 0x3d8); self.some_32(template + 0x3dc); self.some_64(template + 0x3e0) }
            self.modest_64(template + 0x538);
            self.put_8(template + 0x409, 0);
            self.categories(template + 0x2c0);
        }
        for template in self.templates.clone() { if self.one_in(6) { self.put_8(template + 0x409, 1) } }

        let mut names = ids.clone();
        let at = self.state + cgame_state::COUNTRY_LINKS as u64;
        let mut links: Vec<u32> = self.elements(at, 4).into_iter().map(|link| self.get(link).unwrap_or(0)).collect();
        for id in ids.iter().step_by(3) { names.push(links.len() as u32); links.push(self.slots[id]) }
        self.numbers_to(at, &links);
        let mut groups = vec![];
        for id in 1..=8_u32 {
            let group = self.room(0x60);
            self.put_32(group + 8, id * 7);
            self.some_64(group + 0x10);
            let mut members: Vec<u32> = (0..self.below(9)).map(|_| names[self.below(names.len() as u64) as usize]).collect();
            members.dedup();
            self.numbers_to(group + 0x18, &members);
            let bonuses = self.room(members.len() as u64 * 8);
            for i in 0..members.len() as u64 { self.some_64(bonuses + i * 8) }
            self.list(group + 0x30, bonuses, members.len() as u64);
            if id % 3 == 0 { self.class(group, 0x2ac_66b8); groups.push(group); continue }
            self.class(group, 0x279_f740);
            let template = self.room(0xa0);
            self.class(template, 0x29c_11e0);
            self.text(template + 0x10);
            self.put_8(template + 0x78, u8::from(id % 4 == 0));
            self.categories(template + 0x80);
            self.put_64(group + 0x48, template);
            groups.push(group);
        }
        for group in self.objects(self.state + cgame_state::TECH_SHARING_GROUPS as u64) {
            self.some_64(group + 0x10);
            for bonus in self.elements(group + 0x30, 8) { self.some_64(bonus) }
        }

        let idea = self.room(0x60);
        self.class(idea, 0x29f_daf8);
        self.text(idea + 0x18);
        let equipment = self.room(0x40);
        let other_equipment = self.room(0x40);
        for (country, id) in self.countries.clone() {
            let status = self.pointer(country + ccountry::TECHNOLOGY_STATUS as u64);
            self.supply(status + 0xe8, 0x60);
            self.some_32(status + 0x13c);
            self.some_32(status + 0x140);
            let member: Vec<u64> = groups.iter().copied().filter(|_| self.below(3) == 0).collect();
            self.pointers_to(status + 0x118, &member);
            for group in member {
                let own: Vec<u64> = names.iter().copied().filter(|&name| links[name as usize] == self.slots[&id]).map(u64::from).collect();
                let numbers = self.elements(group + 0x18, 4);
                if self.one_in(2) && !numbers.is_empty() { let (place, name) = (self.pick(&numbers), self.pick(&own)); self.put_32(place, name as u32) }
            }
            let mut speed = self.objects(status + 0xe8);
            for _ in 0..self.below(3) { let bonus = self.speed_bonus(); speed.push(bonus) }
            if speed.len() > 1 && self.one_in(3) { let id = self.get::<u32>(speed[0] + 0x30).unwrap_or(1); self.put_32(speed[speed.len() - 1] + 0x30, id) }
            self.pointers_to(status + 0xe8, &speed);
            let cost: Vec<u64> = (0..self.below(3)).map(|_| self.cost_bonus()).collect();
            self.pointers_to(status + 0x100, &cost);
            let mut known: Vec<u32> = speed.iter().filter_map(|&at| self.get(at + 0x30)).collect();
            known.extend(cost.iter().filter_map(|&at| self.get::<u32>(at + 0x50)));
            known.push(424_242);

            let every = self.objects(status + 0x88);
            for &technology in &every {
                self.supply(technology + 0xc8, 0x10);
                if !self.one_in(12) { continue }
                self.some_32(technology + 0x170);
                self.some_32(technology + 0x174);
                self.some_64(technology + 0x198);
                self.some_64(technology + 0x1c0);
                let before: Vec<u64> = (0..self.below(3)).map(|_| self.pick(&every)).collect();
                self.pointers_to(technology + 0xc8, &before);
            }
            for slot in self.objects(status + 0xa0) {
                self.some_64(slot + 0x20);
                self.some_64(slot + 0x28);
                self.some_64(slot + 0x38);
                let mut technology = self.pointer(slot + 0x18);
                if technology == 0 && self.one_in(2) {
                    technology = self.pick(&every);
                    let handle = self.get::<u32>(technology + 8).unwrap_or(0);
                    self.put_64(slot + 0x18, technology);
                    self.put_32(slot + 8, handle);
                }
                if technology != 0 { self.assigned(technology, idea, &[equipment, other_equipment], &known) }
            }
            let list = country + MODIFIER_ACCUMULATOR as u64;
            self.some_modifiers(list, &[LOCAL_INTEL, SPEED, SHARED, COMBAT_INTEL]);
            self.sources(list + 0x18, 2);
            let production = self.pointer(country + ccountry::PRODUCTION_STATUS as u64);
            let licences: Vec<u64> = (0..self.below(3)).map(|_| {
                let variant = self.room(0x400);
                let definition = self.pick(&[equipment, other_equipment]);
                self.put_64(variant + 0x3f8, definition);
                variant
            }).collect();
            self.pointers_to(production + 0x1b0, &licences);
            self.scientist_map(country);
        }
    }
    fn other_definition(&mut self) {
        let country = self.countries[self.countries.len() / 2].0;
        let every = self.objects(self.pointer(country + ccountry::TECHNOLOGY_STATUS as u64) + 0x88);
        let technology = every[every.len() / 3];
        let template = self.pointer(technology + 0x160);
        let copy = self.room(0x620);
        for word in (0..0x620).step_by(8) { if let Some(value) = self.get::<u64>(template + word) { self.put_64(copy + word, value) } }
        self.put_64(technology + 0x160, copy);
    }
    fn categories(&mut self, at: u64) {
        let count = self.below(3);
        let data = self.room(count * 40);
        for i in 0..count { self.text(data + i * 40); self.some_32(data + i * 40 + 32) }
        self.list(at, data, count);
    }
    fn restrictions(&mut self, technologies: u64, categories: u64) {
        let templates = self.templates.clone();
        let some: Vec<u64> = (0..self.below(3)).map(|_| self.pick(&templates)).collect();
        self.pointers_to(technologies, &some);
        let some: Vec<u64> = (0..self.below(3)).map(|_| { let category = self.room(0x40); self.some_32(category + 0x2c); category }).collect();
        self.pointers_to(categories, &some);
    }
    fn speed_bonus(&mut self) -> u64 {
        let at = self.room(0x80);
        self.class(at, 0x29f_1918);
        self.some_32(at + 8);
        self.some_32(at + 12);
        self.text(at + 0x10);
        let id = 100_000 + self.below(1 << 24) as u32;
        self.put_32(at + 0x30, id);
        self.restrictions(at + 0x38, at + 0x50);
        self.some_64(at + 0x68);
        self.some_64(at + 0x70);
        at
    }
    fn cost_bonus(&mut self) -> u64 {
        let at = self.room(0x80);
        self.class(at, 0x29f_1968);
        self.some_64(at + 8);
        self.some_32(at + 0x28);
        self.text(at + 0x30);
        let id = 50_000_000 + self.below(1 << 24) as u32;
        self.put_32(at + 0x50, id);
        self.restrictions(at + 0x10, at + 0x58);
        at
    }
    fn assigned(&mut self, technology: u64, idea: u64, equipment: &[u64], known: &[u32]) {
        for (at, len) in [(0x68, 0x10), (0x110, 0x40), (0x190, 0x18), (0x1c8, 0x30)] { self.supply(technology + at, len) }
        let ideas: Vec<u64> = (0..self.below(3)).map(|_| {
            let source = self.room(0x50);
            if !self.one_in(4) { self.modest_64(source + 0x38); self.put_64(source + 0x40, idea) }
            source
        }).collect();
        self.pointers_to(technology + 0x110, &ideas);
        let scripts = self.below(3);
        let data = self.room(scripts * 40);
        for i in 0..scripts {
            let source = self.room(0x40);
            if !self.one_in(4) { self.modest_64(source + 0x30) }
            self.put_64(data + i * 40, source);
            self.text(data + i * 40 + 8);
        }
        self.list(technology + 0x128, data, scripts);
        let categories: Vec<u32> = (0..self.below(4)).map(|_| 17 + self.below(9) as u32).collect();
        self.numbers_to(technology + 0x140, &categories);
        let designs: Vec<u64> = equipment.iter().copied().filter(|_| self.below(2) == 0).collect();
        self.pointers_to(technology + 0x68, &designs);
        self.some_64(technology + 0x190);
        self.some_64(technology + 0x1a0);
        let uses = self.below(3) as u8;
        self.put_8(technology + 0x1e8, uses);
        self.some_64(technology + 0x1ec);
        self.some_64(technology + 0x1c8);
        let ids: Vec<u32> = (0..self.below(4)).map(|_| known[self.below(known.len() as u64) as usize]).collect();
        self.numbers_to(technology + 0x1d0, &ids);
    }
    fn scientist_map(&mut self, country: u64) {
        let status = self.pointer(country + ccountry::PROGRAM_STATUS as u64);
        let (mask, reach) = (7_u32, 4_u64);
        let data = self.room((8 + reach) * 48);
        let mut taken = [false; 12];
        for category in 17..26_u32 {
            if self.one_in(2) { continue }
            let mixed = ((category >> 16) ^ category).wrapping_mul(0x045d_9f3b);
            let mixed = ((mixed >> 16) ^ mixed).wrapping_mul(0x045d_9f3b);
            let place = u64::from(((mixed >> 16) ^ mixed) & mask);
            let Some(distance) = (0..=reach).find(|distance| place + distance < 12 && !taken[(place + distance) as usize]) else { continue };
            taken[(place + distance) as usize] = true;
            let bucket = data + (place + distance) * 48;
            self.put_8(bucket + 4, distance as u8 + 1);
            self.put_32(bucket + 8, category);
            self.some_64(bucket + 16);
            let scientists = self.scientists.clone();
            let some: Vec<u64> = (0..self.below(3)).map(|_| self.pick(&scientists)).filter(|&at| at != 0).collect();
            self.pointers_to(bucket + 24, &some);
        }
        self.put_64(status + 0x88, data);
        self.put_32(status + 0x90, 0);
        self.put_32(status + 0x94, mask);
        self.put_8(status + 0x98, reach as u8);
    }

    fn battalions(&mut self) {
        let database = self.pointer(self.site(0x33d_d4d8));
        let mut definitions = self.objects(database + 0x40);
        let globals = definitions.len();
        for (country, _) in self.countries.clone() {
            let deployment = self.pointer(country + ccountry::DEPLOYMENT_MANAGER as u64);
            self.some_32(deployment + 0xa8);
            self.some_64(deployment + 0xac);
            definitions.extend(self.objects(deployment + 0x20));
            for bonus in self.elements(deployment + 8, 0x70) {
                let kind = self.below(7) as u32;
                self.put_32(bonus + 0x40, kind);
                self.some_32(bonus + 0x44);
                self.some_32(bonus + 0x48);
                self.text(bonus + 0x50);
            }
        }
        for (country, _) in self.countries.clone() {
            for bonus in self.elements(self.pointer(country + ccountry::DEPLOYMENT_MANAGER as u64) + 8, 0x70) {
                let mut targets = self.objects(bonus + 0x10);
                targets.extend(self.elements(bonus + 0x28, 16).into_iter().map(|pair| self.pointer(pair + 8)));
                for target in targets { for grant in self.elements(target + 0x88, 0x30) { for stat in self.elements(grant + 0x10, 16) { let native = self.below(engine_sites::stat_count() as u64) as u32; self.put_32(stat, native) } } }
            }
        }
        for (i, at) in definitions.into_iter().enumerate() {
            if self.one_in(4) {
                for offset in [0x50, 0x58, 0x5b0] { self.some_64(at + offset) }
                for offset in [0x5ac, 0x5f8] { self.some_32(at + offset) }
                for offset in [0x5c6, 0x5c7] { self.some_8(at + offset) }
                let stat = self.below(79);
                self.some_64(at + 0xa0 + stat * 8);
                for grant in self.elements(at + 0x88, 0x30) { for stat in self.elements(grant + 0x10, 16) { let native = self.below(engine_sites::stat_count() as u64) as u32; self.put_32(stat, native) } }
                for need in self.elements(at + 0x540, 0x18) { for one in self.elements(need, 8) { self.some_32(one + 4) } }
                for offset in [0x338, 0x360, 0x388, 0x3b0, 0x3d8] { self.some_64(at + offset + 0x10); self.some_64(at + offset + 0x20) }
            }
            if i >= globals && self.one_in(20) { for need in self.elements(at + 0x320, 16) { self.modest_64(need + 8) } }
        }
    }

    fn training(&mut self) {
        let mut variants = vec![];
        for (country, id) in self.countries.clone() {
            let deployment = self.pointer(country + ccountry::DEPLOYMENT_MANAGER as u64);
            for conveyor in self.objects(deployment + 0x48) {
                for offset in [0x48, 0x4c, 0x50, 0x90] { self.some_32(conveyor + offset) }
                self.some_8(conveyor + 0x94);
                let exile = if self.one_in(2) { id } else { 0 };
                self.put_32(conveyor + 0x98, exile);
                self.text(conveyor + 0x28);
                for line in self.objects(conveyor + 0x78) {
                    self.some_32(line + 0x28);
                    let name = self.pointer(line + 0x20);
                    self.some_32(name + 0x80);
                    self.text(name + 0x88);
                    let flags = (self.below(2) as u8, self.below(2) as u8);
                    self.put(name + 0xa8, &[flags.0, flags.1]);
                    let gathering = self.pointer(line + 0x30);
                    for offset in [0x60, 0x68] { self.some_64(gathering + offset) }
                    for offset in [0x08, 0xb0, 0xc0] { self.some_32(gathering + offset) }
                    self.some_8(gathering + 0xc4);
                    self.some_8(gathering + 0x20 + 0x38);
                    for entry in self.elements(gathering + 0x20 + 0x20, 16) { self.some_64(entry + 8); let variant = self.pointer(entry); variants.push(variant) }
                    self.manpower(gathering + 0x70);
                    self.manpower(gathering + 0x90);
                }
            }
        }
        for (country, _) in self.countries.clone() {
            for army in self.objects(country + ccountry::DIVISIONS as u64) {
                let group = self.pointer(army + 0x478).wrapping_add(0x70);
                if self.one_in(3) { self.some_32(group + 8) }
                for request in self.elements(group + 0x30, 0x18) { self.some_64(request + 8); self.some_64(request + 16); let variant = self.pointer(request); variants.push(variant) }
                if self.one_in(20) && !variants.is_empty() {
                    let count = self.below(4);
                    let data = self.room(count * 0x18);
                    for i in 0..count { let variant = self.pick(&variants.clone()); self.put_64(data + i * 0x18, variant); self.some_64(data + i * 0x18 + 8); self.some_64(data + i * 0x18 + 16) }
                    self.list(group + 0x30, data, count);
                }
                if !self.one_in(20) || variants.is_empty() { continue }
                let deliveries: Vec<u64> = (0..self.below(3)).map(|_| {
                    let delivery = self.room(0x80);
                    self.class(delivery, 0x2a4_b900);
                    let status = self.below(3) as u32;
                    self.put_32(delivery + 8, status);
                    self.some_64(delivery + 0x10);
                    self.some_64(delivery + 0x18);
                    self.class(delivery + 0x20, 0x27c_6ec8);
                    self.some_8(delivery + 0x20 + 0x38);
                    let count = self.below(3);
                    let data = self.room(count * 16);
                    for i in 0..count { let variant = self.pick(&variants.clone()); self.put_64(data + i * 16, variant); self.some_64(data + i * 16 + 8) }
                    self.list(delivery + 0x20 + 0x20, data, count);
                    delivery
                }).collect();
                self.pointers_to(group + 0x48, &deliveries);
            }
        }
    }
    fn manpower(&mut self, at: u64) {
        self.class(at, 0x29d_6bc8);
        let count = self.below(4);
        let data = self.room(count * 8);
        for i in 0..count * 2 { self.some_32(data + i * 4) }
        self.list(at + 8, data, count);
    }

    fn projects(&mut self) {
        let provinces = self.pointer(self.state + cgame_state::PROVINCES as u64);
        let handles = self.handles.clone();
        for (country, id) in self.countries.clone() {
            let status = self.pointer(country + ccountry::PROGRAM_STATUS as u64);
            for project in self.elements(self.pointer(status + 0x18) + 0x10, 0x1c0) {
                if self.one_in(8) { self.modest_64(project + 0x130) }
                if !self.one_in(6) { continue }
                let flags = (self.below(2) as u8, self.below(2) as u8);
                self.put(project + 0x1bc, &[flags.0, flags.1]);
                self.some_64(project + 0x60);
                let machine = self.pointer(project + 0x28);
                let state = [0x18, 0xe8, 0x168, 0x1e8][self.below(4) as usize];
                self.put_64(machine + 8, machine + state);
                self.put_8(machine + 0x10, flags.1);
                self.supply(machine + state + 0x48, 12);
                self.some_64(machine + state + 0x48);
                self.some_32(machine + state + 0x50);
                self.some_32(machine + 0xa0);
                self.some_32(machine + 0xa4);
                for state in [0x18, 0xe8, 0x168, 0x1e8] { self.some_32(machine + state + 0x78) }
                let count = self.below(3);
                let data = self.room(count * 0x58);
                for i in 0..count {
                    let at = data + i * 0x58;
                    self.class(at, 0x29f_f3b0);
                    self.class(at + 0x10, 0x29f_f360);
                    for offset in [0x08, 0x0c, 0x48, 0x18, 0x1c, 0x20, 0x24, 0x28, 0x28, 0x30, 0x38] { self.some_32(at + offset) }
                    for offset in [0x2c, 0x34, 0x3c] { let flag = self.below(3) as u8; self.put_8(at + offset, flag) }
                }
                self.list(project + 0x68, data, count);
                let definition = self.pointer(project + 0x20);
                if !self.memory.edits.contains_key(&(definition + 0x358)) {
                    self.class(definition - 0x18, 0x29b_dee8);
                    let count = 1 + self.below(4);
                    let rewards = self.room(count * 16);
                    for i in 0..count { let reward = self.room(0x10); self.put_64(rewards + i * 16, reward) }
                    self.list(definition + 0x358, rewards, count);
                }
                let rewards = self.elements(definition + 0x358, 16);
                let place = self.pick(&rewards);
                let reward = if self.one_in(9) { 77 } else { self.pointer(place) };
                self.put_64(project + 0x190, reward);
            }
            let pool = self.pointer(status + 0x18);
            let projects = self.elements(pool + 0x10, 0x1c0);
            let tokens = [7_001_u32, 7_002];
            if !projects.is_empty() {
                let index = self.room(3 * 12);
                for (i, token) in tokens.into_iter().enumerate() {
                    let place = self.below(projects.len() as u64) as u16;
                    self.put_8(index + i as u64 * 12, i as u8 + 1);
                    self.put_32(index + i as u64 * 12 + 4, token);
                    self.put(index + i as u64 * 12 + 8, &place.to_le_bytes());
                }
                self.put_64(pool + 0x30, index);
                self.put_32(pool + 0x38, 2);
                self.put_32(pool + 0x3c, 0);
                self.put_8(pool + 0x40, 1);
            }
            for program in self.objects(status + 0x20) {
                if !projects.is_empty() && !self.one_in(4) {
                    let token = [tokens[0], tokens[1], 9_999][self.below(9) as usize % 4 % 3];
                    self.put_32(program + 0x50, token);
                    self.put_8(program + 0x54, 1);
                    let leader = self.pick(&handles);
                    self.put_64(program + 0x58, leader);
                    self.some_64(program + 0x58 + 0x10);
                    self.some_8(program + 0x58 + 0x28);
                    let special = self.elements(self.pointer(program + 0x48) + 0x298, 4);
                    for &project in &projects {
                        self.modest_64(project + 0x130);
                        let definition = self.pointer(project + 0x20);
                        if special.is_empty() || self.memory.edits.contains_key(&(definition + 0x3c8)) { continue }
                        let own = self.pick(&special);
                        let token = self.get::<u32>(own).unwrap_or(1);
                        self.put_32(definition, token);
                        let keys: Vec<u32> = [SPEED, SCIENTIST_SPEED, BREAKTHROUGH, LOCAL_INTEL].into_iter().filter(|_| self.below(2) == 0).collect();
                        self.numbers_to(definition + 0x3c8, &keys);
                    }
                }
                self.some_32(program + 0x178);
                self.modest_64(program + 0xf8);
                self.modest_64(program + 0x180);
                self.text(program + 0x20);
                let helpers = self.below(4);
                let data = self.room(helpers * 0x30);
                for i in 0..helpers {
                    let handle = if self.one_in(5) { 0 } else { self.pick(&handles) };
                    self.put_64(data + i * 0x30, handle);
                    self.some_64(data + i * 0x30 + 0x10);
                    self.some_8(data + i * 0x30 + 0x28);
                }
                self.list(program + 0xb0, data, helpers);
                let province = self.pointer(provinces + u64::from(self.get::<u32>(program + 0x1c).unwrap_or(0)) * 8);
                let kind = self.pointer(program + 0x48);
                let mut buildings = self.objects(province + 0x190 + 0x38);
                buildings.extend(self.objects(self.pointer(province + 0xc0) + 0x120 + 0x38));
                for building in buildings {
                    if self.pointer(building + 0x1e0) != kind || self.one_in(4) { continue }
                    let (level, healthy) = (self.below(6) as i16 - 1, self.below(4) as i16);
                    self.put(building + 0x40, &level.to_le_bytes());
                    self.put(building + 0x42, &healthy.to_le_bytes());
                    if self.one_in(4) { self.some_64(building + 0x48) } else { let partial = self.below(60_000_000) as i64 - 30_000_000; self.put_64(building + 0x48, partial as u64) }
                }
            }
            let head = self.pointer(status + 0x50 + 8);
            let mut nodes = vec![self.pointer(head + 8)];
            while let Some(node) = nodes.pop() {
                if node == 0 || node == head { continue }
                self.some_32(node + 0x20);
                nodes.push(self.pointer(node));
                nodes.push(self.pointer(node + 0x10));
            }
            let _ = id;
        }
        let map = self.pointer(self.pointer(self.pointer(self.site(0x33d_db08)) + 0x530) + 0x370);
        for graphics in self.objects(map + 0x68) { if self.get::<u8>(graphics + 0x175b).is_some() { let flag = self.below(3) as u8; self.put_8(graphics + 0x175b, flag) } }
    }

    fn definitions(&mut self, at: u64) {
        let some: Vec<u64> = (0..self.below(3)).map(|_| { let definition = self.room(0x40); self.class(definition, 0x2a3_5550); self.text(definition + 0x10); definition }).collect();
        self.pointers_to(at, &some);
    }
    fn entries(&self, at: u64) -> Vec<(u32, u64)> {
        let (data, mask) = (self.pointer(at), self.get::<u32>(at + 12).unwrap_or(0));
        let reach = self.get::<u8>(at + 16).unwrap_or(0);
        (0..u64::from(mask.min(100_000)) + u64::from(reach) + 1).map(|i| data + i * 24).filter(|&bucket| !matches!(self.get::<u8>(bucket + 4), None | Some(0 | 255))).map(|bucket| (self.get(bucket + 8).unwrap_or(0), self.pointer(bucket + 16))).collect()
    }
    fn occupation(&mut self) {
        let ids: Vec<u32> = self.countries.iter().map(|&(_, id)| id).collect();
        let (mut templates, mut laws) = (vec![0], vec![0]);
        for i in 0..3_u64 {
            let template = self.room(0x10);
            self.class(template, 0x29c_c350);
            self.put_64(template + 8, ((i + 5) << 32) | 52);
            templates.push(template);
            let law = self.room(0x40);
            self.class(law, 0x29b_c290);
            self.text(law + 0x10);
            laws.push(law);
        }
        let mut relations = BTreeMap::new();
        let mut every = self.countries.clone();
        if let Ok(nobody) = ccountry::Reader::new(&self.memory, self.base, self.state as usize).and_then(|countries| countries.reserved()) {
            let diplomacy = self.room(0x300);
            self.put_64(nobody.pointer as u64 + ccountry::DIPLOMACY_STATUS as u64, diplomacy);
            every.push((nobody.pointer as u64, 0));
        }
        for (country, id) in every {
            let diplomacy = self.pointer(country + ccountry::DIPLOMACY_STATUS as u64);
            self.class(diplomacy, 0x29d_e5e8);
            self.put_64(diplomacy + 0x2d0, country);
            let count = u64::from(self.slots.values().max().copied().unwrap_or(0)) + 1;
            let list = self.room(count * 8);
            self.list(diplomacy + 8, list, count);
            relations.insert(id, (diplomacy, list));
        }
        for (country, _) in self.countries.clone() {
            let status = self.pointer(country + ccountry::OCCUPATION_STATUS as u64);
            let (template, law) = (self.pointer(status + 0x78), self.pointer(status + 0x118));
            if template != 0 { templates.push(template) }
            if law != 0 { laws.push(law) }
        }
        for (country, _) in self.countries.clone() {
            let status = self.pointer(country + ccountry::OCCUPATION_STATUS as u64);
            self.some_32(status + 8);
            self.manpower(status + 0x90);
            if self.one_in(3) { let (template, law) = (self.pick(&templates.clone()), self.pick(&laws.clone())); self.put_64(status + 0x78, template); self.put_64(status + 0x118, law) }
            for (_, data) in self.entries(status + 0x48) {
                let (template, law) = (self.pick(&templates.clone()), self.pick(&laws.clone()));
                self.put_64(data + 0xc8, template);
                self.put_64(data + 0xa0, law);
                self.definitions(data + 0x58);
                self.definitions(data + 0x70);
                for (at, from) in [(0xf8, &templates), (0xb0, &laws)] {
                    let buckets = self.room(6 * 24);
                    let count = self.below(3);
                    for i in 0..count {
                        let object = self.pick(&from[1..]);
                        self.put_8(buckets + i * 24 + 4, 1);
                        self.put_32(buckets + i * 24 + 8, 40 - i as u32 * 7);
                        self.put_64(buckets + i * 24 + 16, object);
                    }
                    self.put_64(data + at, buckets);
                    self.put_32(data + at + 8, count as u32);
                    self.put_32(data + at + 12, 3);
                    self.put_8(data + at + 16, 1);
                }
                for (_, garrison) in self.entries(data + 0xd8) {
                    self.some_8(garrison + 0x60);
                    self.some_32(garrison + 0x88);
                    self.some_64(garrison + 0xf0);
                    self.some_64(garrison + 0xf8);
                    self.manpower(garrison + 0x68);
                    for want in self.elements(garrison + 0xd8, 16) { self.some_64(want + 8) }
                    for given in self.elements(garrison + 0x98, 24) { self.some_64(given + 16) }
                }
            }
            let diplomacy = self.pointer(country + ccountry::DIPLOMACY_STATUS as u64);
            let host = if self.one_in(5) { ids[self.below(ids.len() as u64) as usize] } else { 0 };
            self.put_32(diplomacy + 0x1f0, host);
            self.some_64(diplomacy + 0x1f8);
        }
        let states = self.objects(self.state + cgame_state::STATES as u64);
        for &state in &states {
            let own = state + cstate::RESISTANCE as u64;
            for offset in [0x18, 0x48, 0x28, 0x2d0] { self.some_64(own + offset) }
            for offset in [0x10, 0x40] { if self.one_in(2) { self.put_64(own + offset, 0) } else { self.some_64(own + offset) } }
            if self.one_in(3) || (self.get::<u32>(own + 0x50) == Some(0) && !self.one_in(5)) { let country = ids[self.below(ids.len() as u64) as usize]; self.put_32(own + 0x50, country) }
            self.some_8(own + 0x208);
            let from = self.pick(&states);
            self.put_64(own + 0x30, if self.random % 5 == 0 { 0 } else { from });
            self.modest_64(own + 0x38);
            let count = self.below(3);
            let data = self.room(count * 0x48);
            for i in 0..count { self.some_64(data + i * 0x48 + 0x10); self.some_64(data + i * 0x48 + 0x1c); self.text(data + i * 0x48 + 0x28) }
            self.list(own + 0x258, data, count);
            let (controller, target) = (self.get::<u32>(state + cstate::CONTROLLER as u64).unwrap_or(0), self.get::<u32>(own + 0x50).unwrap_or(0));
            if let (Some(&(diplomacy, list)), Some(&slot)) = (relations.get(&controller), self.slots.get(&target)) && !self.one_in(4) {
                let relation = self.room(0x200);
                self.class(relation, 0x29d_d490);
                self.put_32(relation + 0x50, target);
                self.put_64(relation + 0x1f0, diplomacy);
                self.put_64(list + u64::from(slot) * 8, relation);
            }
            self.definitions(own + 0x210);
            self.definitions(own + 0x228);
            for effect in [0x58, 0x118] {
                self.some_modifiers(own + effect + 0x10, &[LOCAL_INTEL, SPEED, SHARED, COMBAT_INTEL]);
                let (sources, tooltips) = (self.below(5) as u32, self.below(5) as u32);
                self.put_32(own + effect + 0x10 + 0x24, sources);
                self.put_32(own + effect + 0x10 + 0x78, tooltips);
            }
        }
    }

    fn sight(&mut self) {
        let ids: Vec<u32> = self.countries.iter().map(|&(_, id)| id).collect();
        for state in self.objects(self.state + cgame_state::STATES as u64) {
            let lists = self.room(2 * 0xd0);
            let owner = self.get::<u32>(state + cstate::OWNER as u64).unwrap_or(0);
            if self.one_in(4) {
                let controller = ids[self.below(ids.len() as u64) as usize];
                self.put_32(state + cstate::CONTROLLER as u64, controller);
            }
            if self.one_in(2) {
                self.put_8(lists + 4, 1);
                self.put_32(lists + 8, owner);
                self.some_modifiers(lists + 0x20, &[LOCAL_INTEL, SPEED, SCIENTIST_SPEED]);
            }
            self.supply(state + 0x558, 0x18);
            self.some_modifiers(state + 0x558, &[LOCAL_INTEL, SPEED]);
            self.put_32(state + cstate::COUNTRY_MODIFIERS as u64 + 12, 0);
            self.put_8(state + cstate::COUNTRY_MODIFIERS as u64 + 16, 1);
            self.put_64(state + cstate::COUNTRY_MODIFIERS as u64, lists);
        }
        for (country, _) in self.countries.clone() {
            let mut units = self.objects(country + ccountry::DIVISIONS as u64);
            units.extend(self.objects(country + ccountry::RAILWAY_UNITS as u64));
            for fleet in self.objects(country + ccountry::FLEETS as u64) { units.extend(self.objects(fleet + 0xb8)) }
            for unit in units {
                if !self.one_in(10) { continue }
                let count = self.below(80);
                let data = self.room(count * 24);
                for i in 0..count { self.some_32(data + i * 24); self.some_8(data + i * 24 + 16) }
                self.list(unit + cunit::VIEWER_DATA as u64, data, count);
            }
        }
        let cache = self.pointer(self.state + cgame_state::RAID_SYSTEM as u64) + 0xf0;
        self.some_32(cache + 8);
        let count = self.below(9);
        let data = self.room(count * 2);
        for i in 0..count { let place = self.below(40) as u16; self.put(data + i * 2, &place.to_le_bytes()) }
        self.list(cache + 0x10, data, count);
    }
}
