use crate::number;
use engine_intelligence as intel;
use engine_native::{cadvisor, ccharacter, ccountry, cdynamic_modifier, cequipment_variant::pool, cfaction, cgame_date, cgame_state, chuman_layout, cmodifier, coperation, coperation_instance as instance, cpdx_lexer, creference_registry as registry, crelation, cstate, cwar_relation};
use engine_native_intelligence as secret;
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, read};
use engine_native_parts as parts;
use engine_sites::Rva;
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

pub fn small<'a, M: Memory>(inner: &'a M, base: usize, state: usize) -> Grafted<'a, M> {
    let mut changed = BTreeMap::new();
    let mut count = |at: usize, most: u32| { let now = read::<u32>(inner, at).unwrap_or(0); for (i, byte) in now.min(most).to_le_bytes().into_iter().enumerate() { changed.insert(at + i, byte); } };
    count(state + cgame_state::COUNTRIES + 12, 31);
    count(state + cgame_state::COUNTRY_LINKS + 12, 31);
    let manager = read::<u64>(inner, state + cgame_state::CHARACTER_MANAGER).unwrap_or(0) as usize;
    let _ = base;
    count(manager + 0x10 + 12, 60);
    count(manager + 0x28 + 12, 20);
    Grafted { inner, objects: Vec::new(), changed }
}

pub struct Graft<'a, M> {
    pub memory: Grafted<'a, M>, pub roots: Vec<usize>, base: usize, state: usize, r: Random, known: Vec<Country>, states: Vec<(u32, usize)>, tokens: Vec<u32>, ideologies: Vec<usize>,
    handles: Vec<(u64, usize)>, persons: Vec<(u64, usize)>,
}

fn site(base: usize, rva: Rva) -> u64 { engine_sites::at(base, rva).map_or(1, |at| at as u64) }

fn placed<T: Clone>(capacity: usize, items: &[(u32, T)]) -> (Vec<Option<(usize, u32, T)>>, u32) {
    let overflow = capacity.trailing_zeros() as usize + 2;
    let mut cells: Vec<Option<(usize, u32, T)>> = vec![None; capacity + overflow];
    let mut count = 0_u32;
    for (hash, item) in items {
        let mut held = (0, *hash, item.clone());
        let mut at = *hash as usize & (capacity - 1);
        while at < cells.len() && held.0 < overflow {
            match &mut cells[at] {
                empty @ None => { *empty = Some(held); count += 1; break }
                Some(own) => if own.0 < held.0 { std::mem::swap(own, &mut held) },
            }
            at += 1; held.0 += 1;
        }
    }
    (cells, count)
}

impl<M: Memory> Graft<'_, M> {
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
    fn raws(&mut self, at: usize, count: usize) { for i in 0..count { let value = self.r.raw(); self.i64(at + i * 8, value) } }
    fn table(&mut self, at: usize, rva: Rva) { let value = site(self.base, rva); self.u64(at, value) }
    fn object(&mut self, len: usize, rva: Rva) -> usize { let at = self.room(len); self.table(at, rva); at }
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
        self.named(at, &bytes)
    }
    fn named(&mut self, at: usize, bytes: &[u8]) {
        let len = bytes.len();
        self.put(at, &[0; 32]);
        if len <= 15 { self.put(at, bytes); self.u64(at + 24, 15) } else { let far = self.room(len + 1); self.put(far, bytes); self.u64(at, far as u64); self.u64(at + 24, (len + len / 2) as u64) }
        self.u64(at + 16, len as u64);
    }
    fn entries(&mut self, keys: &[u32]) -> Vec<(u32, i64)> {
        let mut some: Vec<u32> = keys.iter().copied().filter(|_| self.r.one_in(2)).collect();
        some.extend((0..self.r.below(4)).map(|_| 1 + self.r.below(0x300) as u32));
        some.sort_unstable();
        some.dedup();
        some.into_iter().map(|key| (key, if self.r.one_in(7) { 0 } else { self.r.raw() })).collect()
    }
    fn modifiers(&mut self, at: usize, entries: &[(u32, i64)]) { let data = self.list(at, entries.len(), 16); for (i, (key, value)) in entries.iter().enumerate() { self.u32(data + i * 16, *key); self.i64(data + i * 16 + 8, *value) } }
    fn word(&self, at: usize) -> usize { read::<u64>(&self.memory, at).unwrap_or(0) as usize }
    fn read_list(&self, at: usize, limit: usize) -> Vec<usize> {
        let Some(list) = Array::read(&self.memory, at, 8) else { return Vec::new() };
        (0..list.count.min(limit as u32)).filter_map(|i| list.element(i, 8)).map(|at| self.word(at)).collect()
    }
    fn country(&mut self) -> Country { let known = std::mem::take(&mut self.known); let one = self.r.pick(&known); self.known = known; one }
    fn place(&mut self) -> (u32, usize) { let states = std::mem::take(&mut self.states); let one = self.r.pick(&states); self.states = states; one }
    fn token(&mut self) -> u32 { let tokens = std::mem::take(&mut self.tokens); let one = self.r.pick(&tokens); self.tokens = tokens; one }
    fn handle(&mut self, object: usize) -> u64 { let handle = u64::from(instance::REFERENCE_TYPE) | (self.handles.len() as u64 + 1) << 32; self.handles.push((handle, object)); handle }
    fn some_handle(&mut self, of: &[u64]) -> u64 { match self.r.below(8) { 0 => 0, 1 => u64::from(instance::REFERENCE_TYPE) | 0x7000_0000_0000_0000, _ if of.is_empty() => 0, _ => self.r.pick(of) } }

    fn registry(&mut self, handles: &[(u64, usize)], root: usize) {
        let hash = |handle: u64| { let hash = handle.rotate_left(32).wrapping_mul(registry::HASH_MULTIPLIER); (hash >> 32) as u32 ^ hash as u32 };
        let items: Vec<(u32, (u64, usize))> = handles.iter().map(|&(handle, object)| (hash(handle), (handle, object))).collect();
        let capacity = (items.len() * 8 / 7 + 1).next_power_of_two().max(8);
        let (cells, count) = placed(capacity, &items);
        let entries = self.room((cells.len() + 1) * 24);
        for (i, cell) in cells.iter().enumerate() { if let Some((distance, _, (handle, object))) = cell { self.u8(entries + i * 24 + 4, *distance as u8 + 1); self.u64(entries + i * 24 + 8, *handle); self.u64(entries + i * 24 + 16, *object as u64) } }
        self.u8(entries + cells.len() * 24 + 4, 0xff);
        let table = self.room(0x20);
        self.u64(table + 8, entries as u64); self.u32(table + 0x10, count); self.u32(table + 0x14, capacity as u32 - 1); self.u8(table + 0x18, (cells.len() - capacity) as u8);
        self.u64(root, table as u64);
    }
    fn by_country(&mut self, at: usize, stride: usize, some: usize, mut fill: impl FnMut(&mut Self, usize)) {
        if some == 0 { self.u64(at, 0); self.u32(at + 8, 0); self.u32(at + 12, 0); self.u8(at + 16, 0); return }
        let mut items: Vec<(u32, u32)> = (0..some).map(|_| (self.r.next() as u32, self.country().id)).collect();
        items.sort_by_key(|item| item.1); items.dedup_by_key(|item| item.1);
        let capacity = (items.len() + 1).next_power_of_two().max(4);
        let (cells, count) = placed(capacity, &items);
        let data = self.room((cells.len() + 1) * stride);
        for (i, cell) in cells.iter().enumerate() { if let Some((distance, hash, country)) = cell { let place = data + i * stride; self.u32(place, *hash); self.u8(place + 4, *distance as u8 + 1); self.u32(place + 8, *country); fill(self, place) } }
        self.u8(data + cells.len() * stride + 4, 0xff);
        self.u64(at, data as u64); self.u32(at + 8, count); self.u32(at + 12, capacity as u32 - 1); self.u8(at + 16, (cells.len() - capacity) as u8);
    }


    fn modifier(&mut self, entries: &[(u32, i64)]) -> usize { let at = self.object(0x100, cmodifier::VTABLE_RVA); self.modifiers(at + cmodifier::ACCUMULATOR, entries); self.text(at + cmodifier::DISPLAY_NAME); at }
    fn mission(&mut self, variant: u32) -> usize {
        const TABLES: [u32; 8] = [0x02a9_8bd8, 0x02a9_92b8, 0x02a9_8f90, 0x02a9_9440, 0x02a9_8940, 0x02a9_8df0, 0x02a9_90f0, 0x02aa_22e0];
        let table = Rva(TABLES[variant as usize - 1] as usize);
        let at = self.object(0x48, table);
        let (getter, slot) = (site(self.base, Rva(0x01ac_42f0)), site(self.base, table) as usize + 0x50);
        self.u64(slot, getter);
        let (country, state) = (self.country().id, self.place().1);
        self.u32(at + 0x10, country);
        if !self.r.one_in(3) { self.u64(at + 0x18, state as u64) }
        if !self.r.one_in(4) && !self.ideologies.is_empty() { let ideologies = self.ideologies.clone(); let group = self.r.pick(&ideologies); self.u64(at + 0x40, group as u64) }
        at
    }
    fn operative(&mut self, owner: Country, operations: &[u64], hour: i32) -> (u64, usize) {
        use parts::coperative_leader_layout as layout;
        let at = self.object(0x10b0, layout::VTABLE_RVA);
        let handle = self.handle(at);
        self.u64(at + layout::IDENTITY, handle);
        self.text(at + layout::NAME); self.text(at + layout::PORTRAIT_GFX);
        self.u32(at + layout::OWNER_COUNTRY, owner.id);
        let entries = self.entries(&[0x212, 0x213, 0x20e, 0x20b]);
        self.modifiers(at + layout::MODIFIER_ACCUMULATOR, &entries);
        let experience = self.r.raw(); self.i64(at + layout::EXPERIENCE, experience);
        if !self.r.one_in(4) {
            let null = self.r.one_in(4);
            let skill = self.object(0x1c8, if null { parts::null_unit_leader_skill::VTABLE_RVA } else { parts::cunit_leader_skill::VTABLE_RVA });
            let (valid, level) = (u8::from(!null), self.r.below(9) as u32);
            self.u8(skill + 8, valid); self.u32(skill + 0x1b8, level); self.u64(at + layout::SKILL_OBJECT, skill as u64);
        }
        let assignment = self.r.below(6) as u32;
        self.u32(at + layout::ASSIGNMENT, assignment);
        let (kind, start) = (self.r.below(4) as u32, hour - self.r.below(900) as i32);
        self.u32(at + layout::COOLDOWN_KIND, kind); self.u32(at + layout::COOLDOWN_START_HOUR, start as u32); self.u32(at + layout::COOLDOWN_END_HOUR, start as u32 + 720);
        if self.r.one_in(5) { let by = self.country().id; self.u32(at + layout::CAPTURER_COUNTRY, by); self.u32(at + layout::CAPTURE_HOUR, start as u32) }
        let mut own: Vec<Country> = (0..self.r.below(5)).map(|_| self.country()).collect();
        if self.r.one_in(3) { own.push(owner) }
        own.sort_by_key(|country| country.canonical_slot); own.dedup();
        let own: Vec<u32> = own.iter().map(|country| country.id).collect();
        self.numbers(at + layout::NATIONALITIES, &own);
        let selected = u8::from(self.r.one_in(6)); self.u8(at + 0xf64, selected);
        let operation = self.some_handle(operations); self.u64(at + layout::OPERATION_REFERENCE, operation);
        if !self.r.one_in(4) { let variant = 1 + self.r.below(8) as u32; let own = self.mission(variant); self.u64(at + layout::ACTION + 0x10, own as u64); self.u32(at + layout::ACTION + 0x18, variant) }
        if self.r.one_in(3) {
            let next = at + layout::PENDING_MISSION;
            let (variant, country, state) = (1 + self.r.below(8) as u32, self.country().id, self.place().1);
            self.u8(at + layout::PENDING_MISSION_PRESENT, 1); self.u32(next + 8, variant); self.u32(next + 12, country);
            if self.r.one_in(2) { self.u64(next + 0x10, state as u64) }
            if self.r.one_in(2) && !self.ideologies.is_empty() { let ideologies = self.ideologies.clone(); let group = self.r.pick(&ideologies); self.u64(next + 0x18, group as u64) }
        }
        (handle, at)
    }


    fn upgrades(&mut self) -> Vec<usize> {
        use secret::{agency_upgrade_branch as branch, agency_upgrade_branch_database as database, cagency_upgrade as upgrade};
        let (mut all, mut branches) = (vec![0_u64], vec![0_u64]);
        for _ in 0..3 {
            let own = self.object(0x60, branch::VTABLE_RVA);
            let token = if self.r.one_in(8) { 0x00ff_ffff } else { self.token() };
            self.u32(own + branch::TOKEN, token); self.u8(own + branch::VALID, 1);
            let mut members = Vec::new();
            for _ in 0..1 + self.r.below(6) {
                let one = self.object(0x270, upgrade::VTABLE_RVA);
                let (token, valid) = (if self.r.one_in(12) { 0x00ff_ffff } else { self.token() }, u8::from(!self.r.one_in(12)));
                self.u32(one + upgrade::TOKEN, token); self.u8(one + upgrade::VALID, valid); self.u64(one + upgrade::BRANCH, if token % 13 == 5 { 0 } else { own as u64 });
                members.push(one as u64);
            }
            all.extend(&members);
            if self.r.one_in(4) { members.push(0) }
            if self.r.one_in(3) { let twice = self.r.pick(&members); members.push(twice) }
            self.pointers(own + branch::UPGRADES, &members);
            branches.push(own as u64);
        }
        let own = self.object(0x90, database::VTABLE_RVA);
        self.pointers(own + database::DEFINITIONS, &all); self.pointers(own + database::ITEMS, &branches);
        let root = site(self.base, database::SINGLETON_RVA) as usize; self.u64(root, own as u64);
        let stray = self.object(0x270, upgrade::VTABLE_RVA);
        all.push(stray as u64);
        all.iter().map(|&at| at as usize).collect()
    }
    fn agency(&mut self, country: Country, upgrades: &[usize], operations: &[u64], hour: i32) -> Vec<(u64, usize)> {
        use parts::cintelligence_agency_layout as layout;
        let at = self.object(0x160, layout::VTABLE_RVA);
        self.u64(at + layout::OWNER_COUNTRY, country.pointer as u64);
        self.table(at + layout::RECRUITMENT, secret::coperative_recruitment::VTABLE_RVA);
        let mut people = Vec::new();
        for (list, most) in [(layout::OPERATIVES, 6), (layout::RECRUITMENT + 0x10, 3), (layout::RECRUITMENT + 0x28, 3), (layout::RECRUITMENT + 0x40, 2)] {
            let own: Vec<(u64, usize)> = (0..self.r.below(most)).map(|_| self.operative(country, operations, hour)).collect();
            self.pointers(at + list, &own.iter().map(|one| one.1 as u64).collect::<Vec<_>>());
            people.extend(own);
        }
        let mut held: Vec<usize> = upgrades.iter().copied().filter(|_| self.r.one_in(3)).collect();
        if self.r.one_in(9) { held.push(0x1234) }
        let data = self.list(at + secret::agency_upgrade_levels::ACQUIRED, held.len(), 16);
        for (i, one) in held.iter().enumerate() { let level = self.r.below(5) as u32; self.u64(data + i * 16, *one as u64); self.u32(data + i * 16 + 8, level) }
        self.text(at + layout::NAME);
        let (created, ceiling, other) = (u8::from(!self.r.one_in(3)), self.r.below(9) as u32, self.r.next() as u32);
        self.u8(at + layout::CREATED, created); self.u32(at + layout::OPERATIVE_ADMISSION_CEILING, ceiling); self.u32(at + layout::UNKNOWN_F0, other);
        self.raws(at + layout::UPGRADE_PROGRESS, 1); self.raws(at + layout::DEFENSE, 1);
        if !self.r.one_in(4) { let current = self.r.pick(upgrades); self.u64(at + layout::CURRENT_UPGRADE, current as u64) }
        if !self.r.one_in(4) {
            use secret::{ccountry_decryption_state as work, ccryptology as ciphers};
            let own = self.object(0x40, ciphers::VTABLE_RVA);
            self.u64(own + ciphers::OWNER_COUNTRY, country.pointer as u64);
            let mut targets: Vec<u32> = (0..self.r.below(90)).map(|_| self.country().id).collect();
            targets.sort_unstable(); targets.dedup();
            let data = self.list(own + ciphers::DECRYPTION_STATES, targets.len(), work::STRIDE);
            for (i, target) in targets.iter().enumerate() {
                let (place, flags, days) = (data + i * work::STRIDE, self.r.next(), self.r.below(60) as u32);
                self.table(place, work::VTABLE_RVA); self.u32(place + 8, *target); self.u32(place + 12, days); self.u8(place + 0x10, flags as u8 & 1); self.u8(place + 0x12, (flags >> 1) as u8 & 1); self.raws(place + 0x18, 1);
            }
            self.u64(at + layout::CRYPTOLOGY, own as u64);
        }
        self.u64(country.pointer + ccountry::INTELLIGENCE_AGENCY, at as u64);
        people
    }
    fn captured(&mut self, country: Country, people: &[u64]) {
        use secret::ccaptured_operative_reference as captured;
        let count = self.r.below(4);
        let agency = self.word(country.pointer + ccountry::INTELLIGENCE_AGENCY);
        let data = self.list(agency + parts::cintelligence_agency_layout::CAPTURED_OPERATIVE_REFERENCES, count, captured::STRIDE);
        for i in 0..count { let handle = self.some_handle(people); self.table(data + i * captured::STRIDE, captured::VTABLE_RVA); self.u64(data + i * captured::STRIDE + 0xc, handle) }
    }


    fn network(&mut self, target: u32, people: &[u64]) -> usize {
        use intel::{ccountry_intel_network as network, clocal_intel_network as local, csub_intel_network as sub, intel_network_graph_row as row};
        let at = self.object(0xf0, network::VTABLE_RVA);
        self.u32(at + network::TARGET, target);
        let own = at + network::LOCAL_NETWORK;
        self.table(own, local::VTABLE_RVA);
        let mut states: Vec<(u32, usize)> = { let count = self.r.pick(&[0, 1, 5, 63, 64, 65, 140]); (0..count).map(|_| self.place()).collect() };
        states.sort_unstable(); states.dedup();
        let count = states.len();
        let subs = if count == 0 { self.r.below(2) } else { 1 + self.r.below(5) };
        let graph = self.room(0x50);
        self.u64(own + local::GRAPH, graph as u64); self.u32(own + 0x10, subs as u32); let depth = self.r.below(9) as u32; self.u32(own + 0x30, depth);
        let begin = if count == 0 { 0 } else { self.room(count * row::STRIDE) };
        self.u64(graph + 0x10, begin as u64); self.u64(graph + 0x18, (begin + count * row::STRIDE) as u64);
        let mut order: Vec<usize> = (0..count).collect();
        for i in (1..count).rev() { let j = self.r.below(i + 1); order.swap(i, j) }
        let vertices = self.list(graph + 0x38, count, 0x10);
        for (i, (id, _)) in states.iter().enumerate() {
            let place = begin + order[i] * row::STRIDE;
            let (selector, depth) = (self.r.below(subs + 1) as i32 - 1, self.r.below(12) as u32);
            self.u32(vertices + i * 16, *id); self.u64(vertices + i * 16 + 8, order[i] as u64);
            self.u32(place + 0x18, selector as u32); self.u32(place + 0x20, depth); self.raws(place + 0x28, 4); self.u32(place + row::STATE_ID, *id);
        }
        let head = self.room(0x20);
        let edges = self.r.below(7);
        let nodes: Vec<usize> = (0..edges).map(|_| self.room(0x20)).collect();
        for (i, node) in nodes.iter().enumerate() { let next = nodes.get(i + 1).copied().unwrap_or(head); self.u64(*node, next as u64); let (a, b) = (self.r.below(count + 1), self.r.below(count + 1)); self.u64(*node + 0x10, a as u64); self.u64(*node + 0x18, b as u64) }
        self.u64(head, nodes.first().copied().unwrap_or(head) as u64); self.u64(graph, head as u64); self.u64(graph + 8, edges as u64);
        let earlier: Vec<u32> = (0..self.r.below(4)).map(|_| self.r.below(200) as u32).collect();
        self.numbers(own + 0x38, &earlier);
        let some = self.r.below(subs + 2);
        let quiet = self.list(own + 0x18, some, 1);
        for i in 0..some { let flag = u8::from(self.r.one_in(3)); self.u8(quiet + i, flag) }
        let some = self.r.below(3);
        let data = self.list(at + 0x60, some, 12);
        for i in 0..some { let (handle, number) = (self.some_handle(people), self.r.below(99) as u32); self.u64(data + i * 12, handle); self.u32(data + i * 12 + 8, number) }
        let some = self.r.below(4);
        let data = self.list(at + 0x90, some, 40);
        for i in 0..some { let (country, a, b) = (self.country().id, self.r.below(9) as u32, self.r.below(9) as u32); self.u32(data + i * 40, country); self.u32(data + i * 40 + 8, a); self.u32(data + i * 40 + 12, b); self.raws(data + i * 40 + 16, 3) }
        for i in 0..3 { let number = self.r.below(40) as u32; self.u32(at + 0xc0 + i * 4, number) }
        self.raws(at + 0xd0, 3);
        let data = self.list(at + 0x78, subs, sub::STRIDE);
        for i in 0..subs {
            let place = data + i * sub::STRIDE;
            self.table(place, sub::VTABLE_RVA); self.raws(place + 8, 10);
            let flag = u8::from(self.r.one_in(3)); self.u8(place + sub::QUIET, flag);
            for j in 0..6 { let number = self.r.below(40) as u32; self.u32(place + 0x5c + j * 4, number) }
            let some = self.r.below(3);
            let records = self.list(place + 0x78, some, 12);
            for j in 0..some { let (country, a) = (self.country().id, self.r.below(9) as u32); self.u32(records + j * 12, country); self.u32(records + j * 12 + 4, a); self.u32(records + j * 12 + 8, a + 1) }
            let some = self.r.below(5);
            let own = self.list(place + 0x90, some, 16);
            for j in 0..some { let state = self.place().1; self.u64(own + j * 16, state as u64); self.raws(own + j * 16 + 8, 1) }
            let core: Vec<u64> = (0..self.r.below(4)).map(|_| self.place().1 as u64).collect();
            self.pointers(place + 0xa8, &core);
            let own: Vec<u64> = (0..self.r.below(3)).map(|_| self.some_handle(people)).collect();
            self.pointers(place + 0xc0, &own);
        }
        at
    }
    fn influence(&mut self, country: Country, people: &[u64]) -> usize {
        let at = self.object(0x1c8, parts::cstrategic_operative::VTABLE_RVA);
        self.u32(at + parts::cstrategic_operative::OWNER, country.id);
        let mut targets: Vec<u32> = (0..self.r.below(5)).map(|_| self.country().id).filter(|id| *id != country.id).collect();
        targets.sort_unstable(); targets.dedup();
        let own: Vec<u64> = targets.into_iter().map(|target| self.network(target, people) as u64).collect();
        self.pointers(at + 0x10, &own);
        for list in [0x28, 0x58, 0x70, 0x88, 0xa0] { let own: Vec<u64> = (0..self.r.below(4)).map(|_| self.some_handle(people)).collect(); self.pointers(at + list, &own) }
        let (trade, pressure) = (self.r.pick(&[0, 1, 9, 50]), self.r.pick(&[0, 0, 3, 20]));
        self.by_country(at + 0xd8, 0x18, trade, |g, place| g.raws(place + 0x10, 1));
        self.by_country(at + 0x118, 0x28, pressure, |g, place| g.raws(place + 0x10, 3));
        self.raws(at + 0x170, 1); self.raws(at + 0x1a8, 1); self.raws(at + 0x130, 2);
        let capacity = 1 + self.r.below(40);
        let days = self.room(capacity * 0x28);
        for i in 0..capacity { self.raws(days + i * 0x28, 2) }
        let (begin, end) = (self.r.below(capacity) as u32, self.r.below(capacity) as u32);
        let begin = if self.r.one_in(25) { capacity as u32 } else { begin };
        self.u64(at + 0xb8, days as u64); self.u32(at + 0xc0, capacity as u32); self.u32(at + 0xc4, begin); self.u32(at + 0xc8, end);
        at
    }


    fn definition(&mut self) -> usize {
        let at = self.object(0x7d0, coperation::VTABLE_RVA);
        let (token, days, flags) = (self.token(), 10 + self.r.below(90) as u32, self.r.next());
        self.u32(at + coperation::TOKEN_ID, token); self.u32(at + 0x148, days); self.i64(at + 0x500, (flags >> 40) as i64 % 40_000); self.u8(at + 0x508, flags as u8 & 1); self.u8(at + 0x7c9, u8::from(flags >> 1 & 3 == 0));
        at
    }
    fn operation(&mut self, owner: Country, definitions: &[usize], hour: i32) -> (u64, usize) {
        let at = self.object(0x190, instance::VTABLE_RVA);
        let handle = self.handle(at);
        let (definition, target, flags) = (self.r.pick(definitions), self.country().id, self.r.next());
        self.u64(at + instance::HANDLE, handle); self.raws(at + instance::PREPARATION_CURRENT, 2);
        for i in 0..3 { self.u8(at + 0x40 + i, (flags >> i) as u8 & 1) }
        self.u64(at + instance::DEFINITION, definition as u64); self.u64(at + instance::OWNER_COUNTRY, owner.pointer as u64);
        if flags & 0x700 != 0 { self.u32(at + instance::TARGET_COUNTRY_ID, target) }
        if flags & 0x3000 == 0 { let (id, state) = self.place(); let province = self.object(0x100, engine_native::cprovince::VTABLE_RVA); self.u32(province + engine_native::cprovince::ID, id * 3); self.u64(province + engine_native::cprovince::STATE, state as u64); self.u64(at + instance::TARGET_PROVINCE, province as u64) }
        self.u32(at + instance::START_HOUR, hour as u32); self.u32(at + instance::DURATION_DAYS, 30 + (flags >> 50) as u32 % 90);
        self.text(at + instance::EFFECT_DESCRIPTION);
        self.u8(at + instance::BONUS, (flags >> 5) as u8 & 1); self.u8(at + instance::DETECTED, (flags >> 6) as u8 & 1);
        let phases: Vec<u64> = (0..self.r.below(4)).map(|_| { let one = self.room(0x10); let token = self.token(); self.u32(one + 8, token); one as u64 }).collect();
        self.pointers(at + instance::PHASE_DATA, &phases);
        let some = self.r.below(3);
        let data = self.list(at + instance::REQUIREMENT_DATA, some, instance::REQUIREMENT_STRIDE);
        for i in 0..some { let place = data + i * instance::REQUIREMENT_STRIDE; self.raws(place, 1); self.u32(place + 8, 7 * i as u32); self.u8(place + 0x18, (flags >> 9) as u8 & 1) }
        self.table(at + instance::EQUIPMENT_POOL, pool::VTABLE_RVA); self.u8(at + instance::EQUIPMENT_POOL + pool::ALLOW_ZERO, (flags >> 12) as u8 & 1);
        (handle, at)
    }
    fn assign(&mut self, operation: usize, people: &[u64]) {
        let some = self.r.below(4);
        let data = self.list(operation + instance::ASSIGNED_OPERATIVE_DATA, some, 0x38);
        for i in 0..some { let (handle, choice) = (self.some_handle(people), self.r.below(5) as u32); self.u64(data + i * 0x38, handle); self.u32(data + i * 0x38 + 8, choice) }
    }
    fn done_before(&mut self, manager: usize, definitions: &[usize]) {
        let hash = |token: u32| { let mut hash = ((token >> 16) ^ token).wrapping_mul(0x045d_9f3b); hash = ((hash >> 16) ^ hash).wrapping_mul(0x045d_9f3b); (hash >> 16) ^ hash };
        let mut tokens: Vec<u32> = definitions.iter().filter_map(|at| read::<u32>(&self.memory, at + coperation::TOKEN_ID)).filter(|_| self.r.one_in(2)).collect();
        tokens.sort_unstable(); tokens.dedup();
        let capacity = (tokens.len() + 1).next_power_of_two().max(4);
        let (cells, count) = placed(capacity, &tokens.iter().map(|token| (hash(*token), *token)).collect::<Vec<_>>());
        let data = self.room((cells.len() + 1) * 0x30);
        for (i, cell) in cells.iter().enumerate() {
            let Some((distance, hash, token)) = cell else { continue };
            let place = data + i * 0x30;
            self.u32(place, *hash); self.u8(place + 4, *distance as u8 + 1); self.u32(place + 8, *token);
            let mut targets: Vec<(u32, u32)> = (0..self.r.below(9)).map(|_| self.country()).map(|country| (country.canonical_slot, country.id)).collect();
            targets.sort_unstable(); targets.dedup();
            let size = (targets.len() + 1).next_power_of_two();
            let (own, held) = placed(size, &targets);
            let store = self.room((own.len() + 1) * 12);
            for (j, cell) in own.iter().enumerate() { if let Some((distance, _, country)) = cell { let times = self.r.below(6) as u32; self.u8(store + j * 12, *distance as u8 + 1); self.u32(store + j * 12 + 4, *country); self.u32(store + j * 12 + 8, times) } }
            self.u8(store + own.len() * 12, 0xff);
            self.u64(place + 0x18, store as u64); self.u32(place + 0x20, held); self.u32(place + 0x24, size as u32 - 1); self.u8(place + 0x28, (own.len() - size) as u8);
        }
        self.u8(data + cells.len() * 0x30 + 4, 0xff);
        self.u64(manager + 0x38, data as u64); self.u32(manager + 0x40, count); self.u32(manager + 0x44, capacity as u32 - 1); self.u8(manager + 0x48, (cells.len() - capacity) as u8);
    }


    fn keyed(&mut self, at: usize) {
        let mut targets: Vec<u32> = (0..self.r.pick(&[0, 1, 4, 70])).map(|_| self.r.below(250) as u32).collect();
        targets.sort_unstable(); targets.dedup();
        let data = self.list(at, targets.len(), 0x28);
        for (i, target) in targets.iter().enumerate() { self.u32(data + i * 0x28, *target); if !self.r.one_in(5) { self.raws(data + i * 0x28 + 8, 4) } }
    }
    fn knowledge(&mut self) -> usize {
        use intel::intel_sources as sources;
        let at = self.room(0xf8);
        for offset in [sources::ALLIED, sources::CRYPTOLOGY] {
            let count = self.r.pick(&[0, 3, 64, 100]);
            let data = self.list(at + offset, count, 0x20);
            for i in 0..count { if self.r.one_in(3) { self.raws(data + i * 0x20, 4) } }
        }
        for offset in [sources::STATIC_CONTRIBUTIONS, sources::DYNAMIC_CONTRIBUTIONS, sources::PRIOR_CONTRIBUTIONS] {
            let count = self.r.below(5);
            let data = self.list(at + offset, count, sources::OUTER_STRIDE);
            for i in 0..count { self.keyed(data + i * sources::OUTER_STRIDE) }
        }
        let count = self.r.below(6);
        let data = self.list(at + sources::STATIC_POOLS, count, sources::STATIC_POOL_STRIDE);
        for i in 0..count {
            let place = data + i * sources::STATIC_POOL_STRIDE;
            self.table(place, sources::STATIC_POOL_VTABLE);
            let some = self.r.below(6);
            let own = self.list(place + 0x28, some, sources::SOURCE_STRIDE);
            for j in 0..some { let source = own + j * sources::SOURCE_STRIDE; self.table(source, sources::SOURCE_VTABLE); self.keyed(source + 8); let gone = u8::from(self.r.one_in(3)); self.u32(source + sources::SOURCE_ID, j as u32 * 3); self.u8(source + 0x24, gone) }
            self.u32(place + sources::NEXT_ID, some as u32 * 3);
        }
        let count = self.r.below(4);
        let data = self.list(at + sources::DYNAMIC_POOLS, count, sources::DYNAMIC_POOL_STRIDE);
        for i in 0..count { let place = data + i * sources::DYNAMIC_POOL_STRIDE; self.table(place, sources::DYNAMIC_POOL_VTABLE); self.keyed(place + 8); self.keyed(place + 0x20) }
        self.table(at + sources::CHEAT_REFERENCE, sources::REFERENCE_VTABLE); self.raws(at + sources::CHEAT_REFERENCE + 8, 2);
        at
    }


    fn stability(&mut self, country: Country, keys: &[u32], advisors: &[usize]) {
        let c = country.pointer;
        let mut children: Vec<u64> = self.read_list(c + 0x5b8 + 0x18, 400).into_iter().map(|at| at as u64).collect();
        let count = self.r.below(4);
        let entries = self.list(c + ccountry::DYNAMIC_MODIFIERS + 0x28, count, 0x40);
        for i in 0..count {
            let definition = self.object(0x200, cdynamic_modifier::VTABLE_RVA);
            self.named(definition + 0x28, format!("made_up_modifier_{i}").as_bytes());
            let name: Vec<u8> = format!("Made up {}", self.r.below(3)).into_bytes();
            let constant = self.entries(keys);
            self.modifiers(definition + 0xf8 + 0x10, &constant); self.named(definition + 0xf8 + 0x58, &name);
            let mut values: Vec<(u32, i64)> = self.entries(keys);
            if self.r.one_in(2) { let more = values.clone(); values.extend(more); values.reverse() }
            if self.r.one_in(2) && !keys.is_empty() { let (key, value) = (self.r.pick(keys), self.r.raw()); values.push((key, value)); values.push((key, value.wrapping_neg())) }
            let rows = self.room(values.len() * 0xd8 + 1);
            for (j, (key, _)) in values.iter().enumerate() { self.u32(rows + j * 0xd8, *key) }
            self.u64(definition + 0x1b8, rows as u64); self.u32(definition + 0x1c4, values.len() as u32);
            let place = entries + i * 0x40;
            self.table(place, Rva(0x0285_3ec8));
            let (scope, enabled) = (self.country().id, u8::from(!self.r.one_in(4)));
            self.u32(place + 8, scope); self.u32(place + 12, i as u32 * 9); self.u64(place + 0x18, definition as u64); self.u8(place + 0x20, enabled);
            let own: Vec<u64> = values.iter().map(|value| value.1 as u64).collect();
            self.pointers(place + 0x28, &own);
            let mut sums: BTreeMap<u32, i64> = BTreeMap::new();
            for (key, value) in &values { let sum = sums.entry(*key).or_default(); *sum = sum.wrapping_add(*value) }
            for held in [constant, sums.into_iter().filter(|sum| sum.1 != 0).collect()] {
                for _ in 0..self.r.pick(&[1, 1, 1, 2, 0]) { let child = self.object(0x100, cmodifier::VTABLE_RVA); self.modifiers(child + cmodifier::ACCUMULATOR, &held); self.named(child + cmodifier::DISPLAY_NAME, &name); children.push(child as u64) }
            }
        }
        let stray = { let held = self.entries(keys); self.modifier(&held) }; children.push(stray as u64);
        for held in [vec![(1, 500), (2, 7)], vec![(2, -7)], Vec::new()] {
            let parent = self.modifier(&held);
            let below: Vec<u64> = (0..1 + self.r.below(2)).map(|_| { let own = [(3, self.r.raw()), (9, 1)]; let some = self.r.below(3); let one = self.modifier(&own[..some]); if self.r.one_in(3) { let deep = self.modifier(&[(4, 11), (6, 2)]); self.pointers(one + 0x10 + 0x18, &[deep as u64]) } one as u64 }).collect();
            self.pointers(parent + 0x10 + 0x18, &below);
            children.push(parent as u64);
        }
        self.raws(c + ccountry::STABILITY, 2); self.raws(c + 0x14c0, 5); self.raws(c + 0x1600, 1);
        if self.r.one_in(6) { let more = children.clone(); children.extend(more) }
        self.pointers(c + 0x5b8 + 0x18, &children);
        let sunk = u8::from(self.r.one_in(2)); self.u8(c + 0x270, sunk);
        let (size, wrapped) = (1 + self.r.below(9), self.r.one_in(2));
        let head = self.r.below(size);
        let days: Vec<u64> = (0..size).map(|_| { let values = self.room(0x10); self.raws(values, 2); let row = self.room(8); self.u64(row, values as u64); row as u64 }).collect();
        let (ring, own, statistics) = (self.room(0x40), self.room(size * 8), self.room(0x20));
        for (i, day) in days.iter().enumerate() { self.u64(own + i * 8, *day) }
        self.u64(ring + 8, own as u64); self.u32(ring + 0x20, size as u32); self.u32(ring + 0x24, head as u32); self.u8(ring + 0x28, u8::from(wrapped));
        self.u64(statistics + 0x10, ring as u64); self.u64(c + 0xfc8, statistics as u64);
        let diplomacy = self.word(c + ccountry::DIPLOMACY_STATUS);
        let mut owned: Vec<u64> = self.read_list(diplomacy + parts::cdiplomacy_status_layout::OWNED_RELATIONS, 2000).into_iter().map(|at| at as u64).collect();
        for _ in 0..self.r.below(4) {
            let (other, first_began, turned) = (self.country(), u8::from(self.r.one_in(2)), self.r.one_in(2));
            let is_war = self.r.one_in(2);
            let at = self.object(0x160, if is_war { cwar_relation::VTABLE_RVA } else { parts::cattache_relation::VTABLE_RVA });
            let kind = engine_sites::fixed(if is_war { engine_sites::FixedToken::WarRelation } else { engine_sites::FixedToken::AttacheRelation });
            let (a, b) = if turned { (other.id, country.id) } else { (country.id, other.id) };
            self.u32(at + crelation::TYPE_ID, kind); self.u32(at + crelation::FIRST_COUNTRY, a); self.u32(at + crelation::SECOND_COUNTRY, b); self.u8(at + cwar_relation::FIRST_WAS_INSTIGATOR, first_began);
            let hosting = self.r.below(3) as u32; let theirs = self.word(other.pointer + ccountry::DIPLOMACY_STATUS); self.u32(theirs + 0x1f0, hosting);
            owned.push(at as u64);
        }
        self.pointers(diplomacy + parts::cdiplomacy_status_layout::OWNED_RELATIONS, &owned);
        let characters = self.word(c + ccountry::CHARACTERS);
        if characters != 0 && !advisors.is_empty() {
            let some: Vec<u64> = (0..self.r.below(5)).map(|_| self.r.pick(advisors) as u64).collect();
            self.pointers(characters + parts::ccountry_characters_layout::APPOINTED_ADVISORS, &some);
            for list in [0x10, 0x28] {
                let count = self.r.pick(&[0, 2, 33]);
                let data = self.list(characters + list, count, 0x10);
                for i in 0..count { let advisor = self.r.pick(advisors); let person = if self.r.one_in(4) { 0 } else { self.word(advisor + cadvisor::CHARACTER) }; self.u64(data + i * 0x10, person as u64) }
            }
        }
    }
    fn ideas(&mut self, country: Country, ideas: &[usize]) {
        use parts::cpolitical_status_layout as status;
        let own = self.word(country.pointer + ccountry::POLITICAL_STATUS);
        let now: Vec<u64> = (0..self.r.below(5)).map(|_| { let idea = self.r.pick(ideas); if self.r.one_in(2) { self.table(idea + parts::cidea::SECONDARY_BASE, parts::cidea::SECONDARY_VTABLE_RVA); (idea + parts::cidea::SECONDARY_BASE) as u64 } else { idea as u64 } }).collect();
        self.pointers(own + status::IDEAS, &now);
        let count = self.r.pick(&[0, 1, 5, 40]);
        let data = self.list(own + status::TIMED_IDEAS, count, status::TIMED_IDEA_STRIDE);
        for i in 0..count { let (idea, days) = (self.r.pick(ideas), self.r.below(900) as u32); self.table(data + i * 0x18, status::TIMED_IDEA_VTABLE_RVA); self.u64(data + i * 0x18 + 8, idea as u64); self.u32(data + i * 0x18 + 16, days) }
    }
    fn elections(&mut self, country: Country) {
        use parts::{ccountry_leader_layout as leader, cpolitical_status_layout as status};
        let own = self.word(country.pointer + ccountry::POLITICAL_STATUS);
        let last = self.r.pick(&[cgame_date::NULL_RAW_HOUR, 43_800_000 - 365 * 24, 43_800_000 - 364 * 24, 43_808_000]);
        let (next, every, allowed) = (self.r.next() as u32, self.r.pick(&[0, 1, 48, u32::MAX]), self.r.pick(&[0, 1, 1, 7]));
        self.u32(own + status::LAST_ELECTION, last as u32); self.u32(own + status::NEXT_ELECTION_CACHE, next); self.u32(own + status::ELECTION_FREQUENCY, every); self.u8(own + status::ELECTIONS_ALLOWED, allowed);
        let parties = self.read_list(own + status::PARTIES, 9);
        if !parties.is_empty() && self.r.one_in(3) { let ruling = self.r.pick(&parties); self.u64(own + status::RULING_PARTY, ruling as u64) }
        if self.r.one_in(15) { let other = self.country(); let theirs = self.word(other.pointer + ccountry::POLITICAL_STATUS); let ruling = self.word(theirs + status::RULING_PARTY); self.u64(own + status::RULING_PARTY, ruling as u64) }
        for party in parties {
            for role in self.read_list(party + 0x70, 9) {
                let kind = self.r.pick(&[leader::IDEOLOGY_VTABLE_RVA, leader::NULL_IDEOLOGY_VTABLE_RVA, leader::VTABLE_RVA]);
                let ideology = self.object(0x10, kind); let token = self.r.next() as u32;
                self.u32(ideology + 8, token); self.u64(role + leader::CURRENT_IDEOLOGY, ideology as u64);
            }
        }
    }
    fn idler(&mut self, people: &[u64]) {
        let at = self.object(0xb00, parts::cin_game_idler::VTABLE_RVA);
        let (camera, controller) = (self.room(0x700), self.room(0x1d0));
        let view: Vec<u8> = (0..6).flat_map(|_| (self.r.raw() as f32 / 1000.0).to_le_bytes()).collect();
        let owner = if self.r.one_in(5) { 1 } else { at as u64 };
        self.u64(at + 0x760, camera as u64); self.u64(at + 0xa48, controller as u64); self.u64(camera + 8, owner);
        self.put(camera + 0x190, &view); self.put(camera + 0x680, &view); self.raws(camera + 0x6c0, 2);
        if self.r.one_in(5) { self.u8(camera + 0x190 + 23, 1) }
        let warned: Vec<u64> = (0..self.r.below(40)).map(|_| self.some_handle(people)).collect();
        self.pointers(controller + 0x1b8, &warned);
        let singleton = site(self.base, parts::cin_game_idler::SINGLETON_A_RVA) as usize;
        self.u64(singleton, at as u64);
    }
    fn players(&mut self) {
        let count = self.r.pick(&[0, 1, 3, 9]);
        let data = self.list(self.state + cgame_state::PLAYER_RECORDS, count, 0xa0);
        for i in 0..count {
            let at = data + i * 0xa0;
            let (country, flags) = (self.country().id, self.r.next() as u8);
            self.table(at, Rva(0x0279_edb8)); self.text(at + chuman_layout::PLATFORM_USER); self.u32(at + 0x70, country); self.u8(at + 0x94, flags); let key = match self.r.below(12) { 0 => u32::MAX, 1 => 0, _ => i as u32 * 5 }; self.u32(at + chuman_layout::PLAYER_KEY, key);
            if self.r.one_in(3) { let same: Vec<u8> = (0..32).map(|j| read::<u8>(&self.memory, at + chuman_layout::PLATFORM_USER + j).unwrap()).collect(); self.put(at + chuman_layout::NAME, &same) } else { self.text(at + chuman_layout::NAME) }
        }
    }
    fn faction(&mut self, at: usize, advisors: &[usize], hour: i32) {
        let some = self.r.below(4);
        let seats = self.list(at + cfaction::ADVISOR_SLOTS, some, cfaction::ADVISOR_SLOT_STRIDE);
        for i in 0..some {
            let seat = seats + i * cfaction::ADVISOR_SLOT_STRIDE;
            if !advisors.is_empty() && self.r.one_in(2) {
                let advisor = self.r.pick(advisors);
                self.u64(seat, advisor as u64);
                let person = self.word(advisor + cadvisor::CHARACTER);
                let handle = read::<u64>(&self.memory, person + ccharacter::TYPE).unwrap_or(0);
                if handle != 0 && !self.r.one_in(8) && !self.persons.iter().any(|known| known.0 == handle) { self.persons.push((handle, person)) }
                if self.r.one_in(4) {
                    let id = read::<u32>(&self.memory, self.word(advisor + cadvisor::CHARACTER) + ccharacter::ID).unwrap_or(1);
                    let (twin, theirs) = (self.object(0x120, ccharacter::VTABLE_RVA), self.object(0x240, cadvisor::VTABLE_RVA));
                    self.u32(twin + ccharacter::TYPE, ccharacter::REFERENCE_TYPE); self.u32(twin + ccharacter::ID, id);
                    self.u64(theirs + cadvisor::CHARACTER, twin as u64); self.u64(seat, theirs as u64);
                }
            }
            let owner = if self.r.one_in(3) { 0 } else { self.country().id };
            self.u32(seat + cfaction::ADVISOR_SLOT_COUNTRY, owner);
            self.table(seat + 0x10, cgame_date::VTABLE_RVA); self.table(seat + 0x10 + cgame_date::PERSISTENT_BASE, cgame_date::PERSISTENT_VTABLE_RVA); self.u32(seat + 0x10 + cgame_date::DATE_BASE, hour as u32 - i as u32);
            for offset in [0x28, 0xe8] { let own = self.entries(&[3, 9]); self.table(seat + offset, cmodifier::VTABLE_RVA); self.modifiers(seat + offset + cmodifier::ACCUMULATOR, &own); self.text(seat + offset + cmodifier::DISPLAY_NAME) }
        }
        let own: Vec<u64> = (0..self.r.below(4)).map(|_| if self.r.one_in(4) { 0 } else { self.r.next() }).collect();
        self.pointers(at + 0x7c8 + 8, &own);
        let rules: Vec<u64> = (0..self.r.below(5)).map(|_| { let one = self.object(0x10, Rva(0x0279_7ee8)); let token = self.token(); self.u32(one + 8, token); one as u64 }).collect();
        self.pointers(at + 0x570 + 0x58, &rules);
        let owner = if self.r.one_in(6) { at + 8 } else { at }; self.u64(at + 0x570 + 8, owner as u64);
        let folders: Vec<u64> = (0..self.r.below(4)).map(|_| { let one = self.object(0x80, engine_native::cdoctrine_folder_template::VTABLE_RVA); let token = self.token(); self.u32(one + engine_native::cdoctrine_folder_template::TOKEN, token); one as u64 }).collect();
        self.pointers(at + cfaction::UPGRADE_STATUS + 0x78 + engine_native::cdoctrine_sharing_status::FOLDERS, &folders);
    }
    fn balances(&mut self) {
        let manager = self.room(0x20);
        let count = self.r.below(4);
        let data = self.list(manager + 8, count, 0x190);
        for i in 0..count {
            let record = data + i * 0x190;
            let (mut sources, mut children) = (Vec::new(), Vec::new());
            for _ in 0..self.r.below(5) {
                let held = self.entries(&[0x98, 0x99]);
                let source = self.object(0x1d0, parts::cstatic_modifier::VTABLE_RVA);
                self.modifiers(source + 0x10, &held); self.text(source + 0x1a8);
                let tooltip = u32::from(self.r.one_in(5)); self.u32(source + 0x88, tooltip);
                sources.push(source as u64);
                let own = self.r.one_in(2);
                if own { self.header(source + 0x10, 0, 0); let one = self.modifier(&[(0x98, 5)]); self.pointers(source + 0x28, &[one as u64]) }
                if own || !held.is_empty() || tooltip != 0 || self.r.one_in(9) { let child = self.room(0x100); self.modifiers(child + 0x10, &held); self.text(child + 0x10 + 0x48); children.push(child as u64) }
            }
            self.pointers(record + 0x50, &sources);
            let sums = self.entries(&[0x98, 0x99]); self.modifiers(record + 0xc8, &sums); self.pointers(record + 0xc8 + 0x18, &children); self.text(record + 0xc8 + 0x48);
        }
        self.u64(self.state + cgame_state::POWER_BALANCE_MANAGER, manager as u64);
    }
}

pub fn graft<'a, M: Memory>(inner: &'a M, base: usize, state: usize, hour: i32, seed: u64) -> Graft<'a, M> {
    let countries = ccountry::Reader::new(inner, base, state).expect("the recorded run has countries");
    let known: Vec<Country> = (1..countries.count()).filter_map(|slot| countries.at(slot).ok().flatten()).collect();
    let tokens = cpdx_lexer::TokenNames::witnessed(inner, base).map(|(names, _)| (1..60_000).filter(|token| names.text(inner, *token).is_ok_and(|text| !text.is_empty())).take(400).collect()).unwrap_or_else(|_| vec![1]);
    let mut g = Graft { memory: Grafted { inner, objects: Vec::new(), changed: BTreeMap::new() }, roots: Vec::new(), base, state, r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), known: known.clone(), states: Vec::new(), tokens, ideologies: Vec::new(), handles: Vec::new(), persons: Vec::new() };
    let states = g.read_list(state + cgame_state::STATES, 5000);
    g.states = states.iter().enumerate().filter(|(id, at)| *id != 0 && **at != 0).map(|(id, at)| (id as u32, *at)).collect();
    for (id, at) in g.states.clone() {
        g.table(at, cstate::VTABLE_RVA); g.u32(at + cstate::ID, id);
        let (active, country) = (u8::from(g.r.one_in(2)), if g.r.one_in(5) { 0 } else { g.country().id });
        g.u32(at + cstate::RESISTANCE + 0x50, country); g.u8(at + cstate::RESISTANCE + 0x208, active);
    }
    let (mut ideas, mut advisors) = (Vec::new(), Vec::new());
    for country in &known {
        let status = g.word(country.pointer + ccountry::POLITICAL_STATUS);
        for idea in g.read_list(status + parts::cpolitical_status_layout::IDEAS, 40) { if read::<u64>(inner, idea) == Some(site(base, parts::cidea::VTABLE_RVA)) { ideas.push(idea) } }
        for party in g.read_list(status + parts::cpolitical_status_layout::PARTIES, 9) { let group = g.word(party + 0x18); if group != 0 && !g.ideologies.contains(&group) { g.ideologies.push(group) } }
        let characters = g.word(country.pointer + ccountry::CHARACTERS);
        if characters != 0 { for list in [parts::ccountry_characters_layout::APPOINTED_ADVISORS, parts::ccountry_characters_layout::AVAILABLE_ADVISORS] { advisors.extend(g.read_list(characters + list, 12).into_iter().filter(|at| *at != 0)) } }
    }
    let keys: Vec<u32> = engine_stability::country_stability::Keys::resolve(inner, base).map(|keys| keys.keys.iter().flatten().copied().collect()).unwrap_or_default();
    let mut order = known.clone();
    for i in (1..order.len()).rev() { let j = g.r.below(i + 1); order.swap(i, j) }

    let definitions: Vec<usize> = (0..7).map(|_| g.definition()).collect();
    let mut operations = Vec::new();
    for country in &order[..order.len().min(14)] {
        let own: Vec<(u64, usize)> = (0..g.r.below(4)).map(|_| g.operation(*country, &definitions, hour)).collect();
        let manager = g.word(country.pointer + ccountry::OPERATION_MANAGER);
        if manager == 0 { continue }
        g.pointers(manager + 0x10, &own.iter().map(|one| one.1 as u64).collect::<Vec<_>>());
        operations.extend(own);
    }
    let handles: Vec<u64> = operations.iter().map(|one| one.0).collect();
    let upgrades = g.upgrades();
    let mut people = Vec::new();
    for country in &order[..order.len().min(30)] { people.extend(g.agency(*country, &upgrades, &handles, hour)) }
    let people: Vec<u64> = people.iter().map(|one| one.0).collect();
    for country in &order[..order.len().min(30)] { g.captured(*country, &people) }
    for (_, at) in &operations { g.assign(*at, &people) }
    g.idler(&people);
    let manager = g.word(state + cgame_state::STRATEGIC_OPERATIVE_MANAGER);
    let objects = Array::read(inner, manager + 8, 8);
    for country in &order[order.len().min(4)..order.len().min(26)] { let own = g.influence(*country, &people); if let Some(slot) = objects.and_then(|objects| objects.element(country.canonical_slot, 8)) { g.u64(slot, own as u64) } }

    let viewer = order[3];
    let own_manager = g.word(viewer.pointer + ccountry::OPERATION_MANAGER);
    g.done_before(own_manager, &definitions);
    g.u32(state + 0x520, viewer.id);
    let buffer = site(base, intel::agency_operation_buffers::BUFFER_RVA) as usize;
    for bucket in [0x00, 0x18, 0x30, 0x48] { let own: Vec<u64> = (0..g.r.below(5)).map(|_| g.some_handle(&handles)).collect(); g.pointers(buffer + bucket, &own) }
    let offers = g.r.below(12);
    let data = g.list(buffer + 0x60, offers, 16);
    for i in 0..offers { let (definition, target) = (g.r.pick(&definitions), order[g.r.below(40.min(order.len()))].id); g.u64(data + i * 16, definition as u64); g.u32(data + i * 16 + 8, target) }
    let (revision, multiplier, factor, cheat) = (g.r.next() as u32, g.r.below(50_000) as i64, 100 + g.r.below(900) as i64, u8::from(g.r.one_in(2)));
    g.u32(buffer + 0xa8, revision);
    for (rva, value) in [(0x033e_04f0, multiplier), (0x033e_0120, factor)] { let at = site(base, Rva(rva)) as usize; g.i64(at, value) }
    let at = site(base, Rva(0x033d_da94)) as usize; g.u8(at, cheat);

    for country in &order[..order.len().min(20)] {
        let manager = g.word(country.pointer + ccountry::OPERATION_TOKEN_MANAGER);
        let some = g.r.pick(&[1, 4, 30]);
        g.by_country(manager + 0x28 + 8, 0x28, some, |g, place| { let own: Vec<u32> = (0..g.r.pick(&[0, 1, 5, 70])).map(|_| g.token()).collect(); g.numbers(place + 0x10, &own) });
    }
    let mut pairs: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for _ in 0..40 { let (a, b) = (g.r.below(known.len()), g.r.below(known.len())); if a != b && !pairs.entry(a).or_default().contains(&b) { pairs.get_mut(&a).unwrap().push(b) } }
    for (at, country) in known.iter().enumerate() {
        let status = g.word(country.pointer + ccountry::COLLABORATION_STATUS);
        if status == 0 { continue }
        let outgoing: Vec<(u32, u64)> = pairs.get(&at).into_iter().flatten().map(|to| { let one = g.object(0x18, intel::ccountry_collaboration_data::VTABLE_RVA); g.u32(one + 8, known[*to].id); g.raws(one + 0x10, 1); (known[*to].canonical_slot, one as u64) }).collect();
        let mut incoming: Vec<u32> = pairs.iter().filter(|(_, to)| to.contains(&at)).map(|(from, _)| known[*from].id).collect();
        if seed % 4 == 1 && !incoming.is_empty() && g.r.one_in(9) { incoming.push(incoming[0]) }
        g.pointers(status + 0x28, &outgoing.iter().map(|one| one.1).collect::<Vec<_>>());
        g.numbers(status + 0x48, &incoming);
        let mix = |value: u32| (value ^ (value >> 16)).wrapping_mul(0x045d_9f3b);
        let items: Vec<(u32, (u32, u64))> = outgoing.iter().map(|&(slot, one)| { let hash = mix(mix(slot)); (hash ^ (hash >> 16), (slot, one)) }).collect();
        let capacity = (items.len() + 1).next_power_of_two().max(2);
        let (cells, count) = placed(capacity, &items);
        let data = g.room((cells.len() + 1) * 0x18);
        for (i, cell) in cells.iter().enumerate() { if let Some((distance, hash, (slot, one))) = cell { let place = data + i * 0x18; g.u32(place, *hash); g.u8(place + 4, *distance as u8 + 1); g.u32(place + 8, *slot); g.u64(place + 0x10, *one) } }
        g.u8(data + cells.len() * 0x18 + 4, 0xff);
        g.u64(status + 0x10, data as u64); g.u32(status + 0x18, count); g.u32(status + 0x1c, capacity as u32 - 1); g.u8(status + 0x20, (cells.len() - capacity) as u8);
        let target = if g.r.one_in(3) { 0 } else { outgoing.first().map_or_else(|| g.country().id, |one| known.iter().find(|country| country.canonical_slot == one.0).unwrap().id) };
        g.u32(country.pointer + ccountry::SURRENDER_TARGET, target);
        for i in 0..4 { let weight = g.r.below(5000) as u32; g.u32(country.pointer + 0x1338 + i * 4, weight) }
    }
    for _ in 0..6 { let root = g.knowledge(); g.roots.push(root) }

    for country in &order[..order.len().min(25)] { g.stability(*country, &keys, &advisors) }
    if !ideas.is_empty() { for country in &order[..order.len().min(12)] { g.ideas(*country, &ideas) } }
    for country in &order[..order.len().min(60)] { g.elections(*country) }
    g.players();
    if seed % 3 == 0 && known.len() > 20 {
        let links = g.word(state + cgame_state::COUNTRY_LINKS);
        if links != 0 { let (alias, to) = (order[order.len() - 1].id as usize, known[0].canonical_slot); g.u32(links + alias * 4, to); let table = g.word(state + cgame_state::COUNTRIES); g.u64(table + alias * 8, known[0].pointer as u64) }
    }
    let mut factions = Vec::new();
    let _ = cfaction::walk_with(inner, base, state, &mut Vec::new(), &mut Vec::new(), |pointer, _| factions.push(pointer));
    for faction in factions { g.faction(faction, &advisors, hour) }
    g.balances();
    let (handles, persons) = (g.handles.clone(), g.persons.clone());
    g.registry(&handles, site(base, registry::HIGH_ROOT_RVA) as usize);
    g.registry(&persons, site(base, registry::LOW_ROOTS_RVA) as usize + ccharacter::REFERENCE_TYPE as usize * 8);
    let _ = ccharacter::TYPE;
    g
}

pub fn write(graft: &Graft<'_, impl Memory>, out: &mut Vec<u8>) {
    number(out, graft.memory.objects.len());
    for (at, bytes) in &graft.memory.objects { number(out, *at); number(out, bytes.len()); out.extend_from_slice(bytes) }
    number(out, graft.memory.changed.len());
    for (at, value) in &graft.memory.changed { number(out, *at); number(out, usize::from(*value)) }
    number(out, graft.roots.len());
    for root in &graft.roots { number(out, *root) }
}
