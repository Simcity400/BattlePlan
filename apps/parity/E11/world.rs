use crate::pages::Pages;
use engine_native::creference_registry::HASH_MULTIPLIER;
use engine_native_memory::Memory;
use engine_sites::{FixedToken, Rva};
use std::collections::BTreeMap;

const FREE: u64 = 0x1000_0000_0000;

#[derive(Default)]
struct Scene {
    state: u64,
    countries: Vec<u64>,
    numbers: Vec<u32>,
    diplomacies: Vec<u64>,
    politics: Vec<u64>,
    provinces: Vec<u64>,
    states: Vec<u64>,
    buildings: Vec<u64>,
    wings: Vec<u64>,
    airs: Vec<u64>,
    armies: Vec<u64>,
    guns: Vec<u64>,
    variants: Vec<u64>,
    pools: Vec<u64>,
    reserves: Vec<u64>,
    events: Vec<u64>,
    scopes: Vec<u64>,
    technologies: Vec<u64>,
    areas: Vec<u64>,
    parties: Vec<u64>,
    ships: Vec<u64>,
    names: Vec<Vec<u8>>,
    tied: Vec<(u64, u64)>,
}

pub struct World { pub pages: Pages, base: usize, next: u64, random: u64, pub calls: Vec<String>, asked: Vec<String>, written: Vec<u64>, objects: BTreeMap<u32, Vec<(u64, u64)>>, s: Scene }

impl Memory for World {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        to.is_empty() || (address != 0 && address.checked_add(to.len()).is_some_and(|end| end < 1 << 47) && self.pages.get(address as u64, to))
    }
}

pub fn make(base: usize, seed: u64) -> World {
    let mut w = World { pages: Pages::default(), base, next: FREE, random: seed.wrapping_mul(0x2545_f491_4f6c_dd1d), calls: vec![], asked: vec![], written: vec![], objects: BTreeMap::new(), s: Scene::default() };
    w.globals();
    w.equipment();
    w.countries();
    w.land();
    w.forces();
    w.stocks();
    w.decisions();
    w.scripts();
    w.border();
    w.peace();
    w.balances();
    w.research();
    w.others();
    w.war();
    w.registries();
    w.places();
    w.asked = w.calls.clone();
    w.ask_for_nothing();
    if seed % 4 != 0 { let some = 1 + w.below(8); w.corrupt(some, seed % 4 != 1) }
    w
}

impl World {
    pub fn go_on(&mut self) {
        self.calls = vec!["war_returned".into(), "damaged".into()];
        for (at, war) in std::mem::take(&mut self.s.tied) { self.put_64(at, war) }
        for building in self.s.buildings.clone() { if self.one_in(2) { let (healthy, partial) = (self.below(3) as u16, self.below(20_000_000)); self.put_16(building + 0x42, healthy); self.put_64(building + 0x48, partial) } }
        self.asked.retain(|line| line.starts_with("war_before") || line.starts_with("damage "));
        if self.one_in(2) { let some = 1 + self.below(12); self.corrupt(some, true) }
    }
    fn corrupt(&mut self, some: u64, follows: bool) {
        let all: std::collections::BTreeSet<u64> = self.written.iter().copied().collect();
        for _ in 0..some {
            let count = self.written.len() as u64;
            let which = self.below(count) as usize;
            let mut at = self.written[which];
            if follows {
                let globals: Vec<u64> = if self.one_in(12) { all.range(self.base as u64..).copied().collect() } else { vec![] };
                if !globals.is_empty() { at = globals[self.below(globals.len() as u64) as usize] } else if let Some(found) = self.reached(&all) { at = found }
            }
            let mut bytes = [0; 8];
            self.pages.get(at, &mut bytes);
            let word = u64::from_le_bytes(bytes);
            let new = match self.below(14) {
                0 | 1 => { self.pages.forget(at, 8); continue }
                2 | 3 => 0,
                4 => word ^ 1 << self.below(64),
                5 => word ^ 1 << (self.below(8) * 8),
                6 => word.wrapping_add(1),
                7 => word.wrapping_sub(1),
                8 => { let which = self.below(count) as usize; self.written[which] }
                9 => word ^ (1 + self.below(3)) << 32,
                10 => word & 0xffff_ffff,
                11 => u64::MAX - self.below(0x800) * 8,
                12 => word & 0xffff_ffff_0000_0000,
                _ => word | 0xffff_ffff,
            };
            self.pages.put(at, &new.to_le_bytes(), |_| ());
        }
    }
    fn ask_for_nothing(&mut self) {
        let mut lines: Vec<String> = vec![];
        let names: std::collections::BTreeSet<String> = self.asked.iter().filter_map(|line| line.split(' ').next()).map(str::to_owned).collect();
        for name in names {
            if !self.one_in(3) { continue }
            let some: Vec<String> = self.asked.iter().filter(|line| line.split(' ').next() == Some(name.as_str())).cloned().collect();
            let which = self.below(some.len() as u64) as usize;
            let mut words: Vec<String> = some[which].split(' ').map(str::to_owned).collect();
            let places: Vec<usize> = (1..words.len()).filter(|&i| words[i].parse::<u64>().is_ok_and(|value| value >= 0x1_0000)).collect();
            if places.is_empty() { continue }
            let place = places[self.below(places.len() as u64) as usize];
            words[place] = "0".into();
            lines.push(words.join(" "));
        }
        lines.append(&mut self.calls);
        self.calls = lines;
    }
    fn reached(&mut self, all: &std::collections::BTreeSet<u64>) -> Option<u64> {
        let names: Vec<&str> = self.asked.iter().filter_map(|line| line.split(' ').next()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        if names.is_empty() { return None }
        let name = names[(self.random >> 7) as usize % names.len()].to_owned();
        let lines: Vec<String> = self.asked.iter().filter(|line| line.split(' ').next() == Some(name.as_str())).cloned().collect();
        let which = self.below(lines.len() as u64) as usize;
        let given: Vec<u64> = lines[which].split(' ').skip(1).filter_map(|word| word.parse().ok()).filter(|&at| all.range(at..).next().is_some_and(|&next| next - at < 0x1000)).collect();
        if given.is_empty() { return None }
        let first = self.below(given.len() as u64) as usize;
        let mut at = given[first];
        loop {
            let near: Vec<u64> = all.range(at..at.saturating_add(0x1800)).copied().take(400).collect();
            if near.is_empty() { return None }
            let some = self.below(near.len() as u64) as usize;
            let mut bytes = [0; 8];
            self.pages.get(near[some], &mut bytes);
            let word = u64::from_le_bytes(bytes);
            if self.below(4) == 0 || !all.contains(&word) { return Some(near[some]) }
            at = word;
        }
    }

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
    fn pick_or_not(&mut self, from: &[u64]) -> u64 { match self.below(24) { 0 => 0, 1 => self.s.state, _ => self.pick(from) } }
    fn number(&mut self) -> u64 {
        match self.below(9) { 0 => 0, 1 => 1, 2 => u64::MAX, 3 => i64::MIN as u64, 4 => i64::MAX as u64, 5 => self.below(2_000_000), 6 => self.roll() >> 24, 7 => self.below(200).wrapping_neg(), _ => self.roll() }
    }
    fn put(&mut self, at: u64, bytes: &[u8]) {
        self.pages.put(at, bytes, |_| ());
        for word in at / 8..(at + bytes.len() as u64).div_ceil(8) { self.written.push(word * 8) }
    }
    fn put_8(&mut self, at: u64, value: u8) { self.put(at, &[value]) }
    fn put_16(&mut self, at: u64, value: u16) { self.put(at, &value.to_le_bytes()) }
    fn put_32(&mut self, at: u64, value: u32) { self.put(at, &value.to_le_bytes()) }
    fn put_64(&mut self, at: u64, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn some_8(&mut self, at: u64) { let value = self.number() as u8; self.put_8(at, value) }
    fn some_32(&mut self, at: u64) { let value = self.number() as u32; self.put_32(at, value) }
    fn some_64(&mut self, at: u64) { let value = self.number(); self.put_64(at, value) }
    fn flag(&mut self, at: u64, n: u64) { let value = u8::from(self.one_in(n)); self.put_8(at, value) }
    fn room(&mut self, len: u64) -> u64 {
        let at = self.next;
        self.next += len.div_ceil(16) * 16 + 16;
        self.pages.put(at, &vec![0; len as usize], |_| ());
        at
    }
    fn site(&self, place: usize) -> u64 { engine_sites::at(self.base, Rva(place)).unwrap_or(0) as u64 }
    fn global(&mut self, place: usize, len: u64) -> u64 { let at = self.site(place); self.pages.put(at, &vec![0; len as usize], |_| ()); at }
    fn class(&mut self, at: u64, place: usize) { let table = self.site(place); self.put_64(at, table) }
    fn object(&mut self, len: u64, place: usize) -> u64 { let at = self.room(len); self.class(at, place); at }
    fn list(&mut self, at: u64, data: u64, count: u64) { let more = self.below(3); self.put_64(at, data); self.put_32(at + 8, (count + more) as u32); self.put_32(at + 12, count as u32) }
    fn pointers(&mut self, at: u64, objects: &[u64]) {
        let data = if objects.is_empty() { 0 } else { self.room(objects.len() as u64 * 8) };
        for (i, &object) in objects.iter().enumerate() { self.put_64(data + i as u64 * 8, object) }
        self.list(at, data, objects.len() as u64);
    }
    fn numbers(&mut self, at: u64, numbers: &[u32]) {
        let data = if numbers.is_empty() { 0 } else { self.room(numbers.len() as u64 * 4) };
        for (i, &number) in numbers.iter().enumerate() { self.put_32(data + i as u64 * 4, number) }
        self.list(at, data, numbers.len() as u64);
    }
    fn table(&mut self, at: u64, stride: u64, count: u64) -> Vec<u64> {
        let data = if count == 0 { 0 } else { self.room(stride * count) };
        self.list(at, data, count);
        (0..count).map(|i| data + i * stride).collect()
    }
    fn word(&mut self) -> Vec<u8> {
        let len = match self.below(9) { 0 => 0, 1 => 15, 2 => 16, 3 => 17 + self.below(300), _ => 1 + self.below(14) };
        (0..len).map(|_| if self.random % 97 == 0 { 0x80 | self.roll() as u8 } else { b"abcdefgXYZ_0123."[self.below(16) as usize] }).collect()
    }
    fn text(&mut self, at: u64) { let word = self.word(); self.text_of(at, &word) }
    fn text_of(&mut self, at: u64, word: &[u8]) {
        self.put(at, &[0; 32]);
        let len = word.len() as u64;
        if len < 16 && !self.one_in(12) { self.put(at, word); self.put_64(at + 24, 15) } else {
            let heap = self.room(len + 1);
            self.put(heap, word);
            self.put_64(at, heap);
            let capacity = len.max(16) + self.below(9);
            self.put_64(at + 24, capacity);
        }
        self.put_64(at + 16, len);
    }
    fn hex(word: &[u8]) -> String { word.iter().fold("x".to_owned(), |all, byte| all + &format!("{byte:02x}")) }
    fn call(&mut self, words: String) { self.calls.push(words) }
    fn number_of_country(&mut self) -> u32 { let from = self.s.numbers.clone(); from[self.below(from.len() as u64) as usize] }
    fn country_number(&mut self) -> u32 { match self.below(12) { 0 => 0, 1 => self.below(40) as u32, _ => self.number_of_country() } }
    fn register(&mut self, handle: u64, object: u64) { self.objects.entry(handle as u32).or_default().push((handle, object)) }
    fn handle(&mut self, kind: u32, object: u64) -> u64 { let handle = (self.below(1 << 20) + 1) << 32 | u64::from(kind); self.register(handle, object); handle }

    fn globals(&mut self) {
        let state = self.room(0x1000);
        self.s.state = state;
        let at = self.global(0x33d_d6b0, 8);
        self.put_64(at, state);
        let hour = 60_800_000 + self.below(90_000) as u32;
        self.put_32(state + 0x468, hour);
        let running = u8::from(!self.one_in(20));
        self.put_8(state + 0xa39, running);
        let clearing = match self.below(12) { 0 => 1, 1 => 2, _ => 0 };
        self.put_8(state + 0xa3a, clearing);
        let fog = self.global(0x33d_daaa, 1);
        self.flag(fog, 2);
        let mode_at = self.global(0x33e_ad00, 8);
        let mode = self.room(8);
        self.put_64(mode_at, mode);
        let shown = 30 + self.below(40) as u32;
        self.put_32(mode, shown);
        let definitions = self.room(0x78 * 0x120);
        let at = self.global(0x33d_d1d0, 8);
        self.put_64(at, definitions);
        for key in 0x90..0xa8 { self.some_32(definitions + key * 0x78 + 0x60); let feature = u32::from(self.one_in(150)); self.put_32(definitions + key * 0x78 + 0x68, feature) }
        self.lexer();
        self.call(format!("map_world {state}"));
        self.call("cleanup".into());
        self.call(format!("current_state {state}"));
        self.call("lexical".into());
        for name in ["nukes", "experience", "offers", "conferences", "saved", "random", "border", "balances", "demand", "pending", "fired"] { self.call(format!("{name} {state}")) }
        self.call("buildings".into());
        self.call("world_hour".into());
        for _ in 0..3 { let (a, b) = (self.number(), self.number()); self.call(format!("blockade {a} {b}")); self.call(format!("arguments {a} {b}")) }
    }
    fn lexer(&mut self) {
        let block = self.global(0x368_f570, 64);
        let count = 3 + self.below(40);
        let names = self.room((count + 2) * 32);
        for i in 0..=count { self.text(names + i * 32) }
        self.put_8(block, 1);
        let added = self.below(3);
        self.put_32(block + 4, count as u32);
        self.put_32(block + 0xc, (count - added) as u32);
        self.put_64(block + 0x10, names);
        self.put_32(block + 0x18, added as u32 + 2);
        self.put_32(block + 0x1c, added as u32);
        self.put_64(block + 0x30, names);
        self.put_32(block + 0x38, count as u32 + 2);
        self.put_32(block + 0x3c, count as u32 + 1);
    }
    fn equipment(&mut self) {
        for _ in 0..6 {
            let variant = self.object(0x40, 0x29c_e250);
            let handle = (self.below(9000) + 1) << 32 | u64::from(engine_native::cequipment_variant::REFERENCE_TYPE);
            self.put_64(variant + 8, handle);
            self.s.variants.push(variant);
        }
    }
    fn pool(&mut self, at: u64) {
        self.class(at, 0x27c_6ec8);
        let count = self.below(6);
        for entry in self.table(at + 0x20, 16, count) {
            let variant = self.pick(&self.s.variants.clone());
            self.put_64(entry, variant);
            let amount = if self.one_in(6) { self.number() } else { self.below(9_000_000).wrapping_sub(500_000) };
            self.put_64(entry + 8, amount);
        }
        self.s.pools.push(at);
    }

    fn countries(&mut self) {
        let count = 2 + self.below(6);
        let slots = count + 1 + self.below(3);
        let objects = self.room(slots * 8);
        let links = self.room((slots + 8) * 4);
        let state = self.s.state;
        self.list(state + 0x310, objects, slots);
        self.list(state + 0x340, links, slots + 8);
        for slot in 0..=count {
            let country = self.object(0x1600, 0x286_4730);
            self.put_64(objects + slot * 8, country);
            self.put_32(links + slot as u32 as u64 * 4, slot as u32);
            self.put_32(country + 8, slot as u32);
            self.some_32(country + 0xc);
            if slot != 0 { self.s.countries.push(country); self.s.numbers.push(slot as u32) }
        }
        for more in count + 1..slots {
            if self.one_in(2) { continue }
            let same = 1 + self.below(count);
            self.put_64(objects + more * 8, self.s.countries[same as usize - 1]);
            self.put_32(links + more * 4, same as u32);
            self.s.numbers.push(more as u32);
        }
        for alias in slots..slots + 6 { let slot = 1 + self.below(count); self.put_32(links + alias * 4, slot as u32); self.s.numbers.push(alias as u32) }
        let every = self.s.countries.clone();
        for (i, &country) in every.iter().enumerate() {
            let id = i as u32 + 1;
            let diplomacy = self.object(0x400, 0x29d_e5e8);
            self.s.diplomacies.push(diplomacy);
            self.put_64(country + 0xf88, diplomacy);
            self.put_64(diplomacy + 0x2d0, country);
            let owned = self.below(5);
            self.table(diplomacy + 0x20, 8, owned);
            let overlord = if self.one_in(2) { 0 } else { self.country_number() };
            self.put_32(diplomacy + 0x188, overlord);
            self.politics(country, id);
            let experience = self.object(0x58, 0x2a2_34f0);
            self.put_64(country + 0x1588, experience);
            self.put_64(experience + 8, country);
            for field in 2..11 { self.some_64(experience + field * 8) }
            self.call(format!("gain {experience}"));
            self.offers(country, id);
            self.focuses(country, id);
            let nukes = [2, 2, 2, 0, 1, 3][self.below(6) as usize];
            for (kind, nuke) in self.table(country + 0x1310, 0x48, nukes).into_iter().enumerate() {
                self.class(nuke, 0x286_4640);
                let name = if self.one_in(3) { FixedToken::NullDefinition } else { FixedToken::NukeSerialType };
                self.put_32(nuke + 8, name.id());
                self.put_64(nuke + 0x10, country);
                self.some_64(nuke + 0x18);
                self.put_32(nuke + 0x38, kind as u32);
                self.some_32(nuke + 0x3c);
            }
            let abilities = self.below(4);
            self.table(country + 0x15b8, 0x58, abilities);
            let other = if self.one_in(8) { self.s.state } else { country };
            let (raw, instance) = (self.country_number(), self.below(9));
            for call in [format!("command_owner {other}"), format!("country_owner {other}"), format!("world_object {other}"), format!("world_prefetched {state} {country}"), format!("world_verify {country} {id} {instance}"), format!("world_verify {country} {raw} {instance}"),
                format!("world_country {raw}"), format!("world_country_at {}", country + 8), format!("link {raw}"), format!("focus {country} {id}"), format!("delayed {country}")] { self.call(call) }
        }
        self.call("command_owner 0".into());
        self.call("country_owner 0".into());
        self.call("world_object 0".into());
        for (i, &diplomacy) in self.s.diplomacies.clone().iter().enumerate() {
            let mut row = vec![0];
            for target in 1..=count as u32 {
                let status = self.object(0x318, 0x29d_d490);
                self.put_64(status + 0x1f0, diplomacy);
                let number = if self.one_in(3) { self.country_number() } else { target };
                self.put_32(status + 0x50, number);
                row.push(status);
                if i as u64 % 2 == 0 { self.call(format!("countries 3 {status} 0")) }
            }
            row[0] = row[1];
            self.pointers(diplomacy + 8, &row);
        }
        let factions = 1 + self.below(2);
        for _ in 0..factions {
            let faction = self.object(0x80, 0x29e_2b58);
            let members: Vec<u64> = self.s.countries.clone().into_iter().filter(|_| self.one_in(2)).collect();
            self.pointers(faction + 0x58, &members);
            for member in members { let at = every.iter().position(|&one| one == member).unwrap(); let diplomacy = self.s.diplomacies[at]; self.put_64(diplomacy + 0x2d8, faction) }
        }
    }
    fn politics(&mut self, country: u64, id: u32) {
        if self.one_in(9) { return }
        let politics = self.object(0x110, 0x29c_cb08);
        self.s.politics.push(politics);
        self.put_64(country + 0xf90, politics);
        self.put_64(politics + 0xc8, country);
        let changes = self.below(6);
        self.table(politics + 8, 8, changes);
        let party = self.object(0x90, 0x2a1_a6e0);
        let ideology = self.object(0x40, 0x29b_a288);
        let kind = self.below(5) as u32;
        self.put_32(party + 8, kind);
        self.put_32(ideology + 8, kind);
        self.put_64(party + 0x18, ideology);
        self.put_32(party + 0x20, id);
        self.text(ideology + 0x18);
        self.s.parties.push(party);
        for call in [format!("party {party}"), format!("countries 7 {party} 0"), format!("status_owner {politics}"), format!("countries 6 {politics} 0")] { self.call(call) }
    }
    fn offers(&mut self, country: u64, id: u32) {
        if self.one_in(4) { return }
        let queue = self.room(0x28);
        self.put_64(country + 0xff8, queue);
        self.put_32(queue + 0x20, id);
        let count = self.below(4);
        let mut offers = vec![];
        for _ in 0..count {
            if self.one_in(5) { offers.push(0); continue }
            let offer = self.object(0x20, 0x2aa_f838);
            let handle = self.below(70_000) << 32 | 4713;
            self.put_64(offer + 8, handle);
            self.some_8(offer + 0x10);
            let body = self.room(0x50);
            self.put_64(offer + 0x18, body);
            for at in [0x10, 0x14, 0x18, 0x1c, 0x20, 0x30, 0x48] { self.some_32(body + at) }
            offers.push(offer);
        }
        self.pointers(queue + 8, &offers);
    }
    fn focuses(&mut self, country: u64, _id: u32) {
        let progress = self.object(0xb8, 0x27b_7ad8);
        self.put_64(country + 0x1380, progress);
        self.put_64(progress + 8, country);
        for (at, name) in [(country + 0x1370, 8), (progress + 0x10, 0x18), (progress + 0x18, 0x18)] {
            if self.one_in(4) { continue }
            let definition = self.room(0x40);
            self.text(definition + name);
            self.put_64(at, definition);
        }
        self.some_64(progress + 0x38);
        self.some_8(progress + 0xb0);
        let count = self.below(5);
        let done: Vec<u64> = (0..count).map(|_| { let focus = self.room(0x40); self.text(focus + 0x18); focus }).collect();
        self.pointers(progress + 0x40, &done);
        self.call(format!("countries 18 {progress} 0"));
    }

    fn building_status(&mut self, at: u64, id: u64, is_province: bool) {
        self.class(at, 0x2a1_5510);
        let more = self.below(64) as u32 * 4;
        self.put_32(at + 0x68, if is_province { 1 } else { 2 } | more);
        self.put_32(at + 0x6c, id as u32);
        let count = self.below(4);
        let mut buildings = vec![];
        let mut indices = vec![u32::MAX; 6];
        for i in 0..count {
            let building = self.object(0x1f0, 0x2a0_65c8);
            let template = self.room(0x2f0);
            let kind = 1 + self.below(90) as u32;
            self.put_32(building + 8, kind);
            self.put_32(template + 8, kind);
            let place = (i * 2) as u32;
            self.put_32(template + 0x2e0, place);
            indices[place as usize] = i as u32;
            let level = self.below(12) as u16;
            let healthy = self.below(u64::from(level) + 1) as u16;
            self.put_16(building + 0x40, level);
            self.put_16(building + 0x42, healthy);
            let partial = self.below(12_000_000);
            self.put_64(building + 0x48, partial);
            self.put_64(building + 0x1d8, at);
            self.put_64(building + 0x1e0, template);
            buildings.push(building);
            self.s.buildings.push(building);
        }
        self.numbers(at + 0x20, &indices);
        self.pointers(at + 0x38, &buildings);
    }
    fn land(&mut self) {
        let (many, few) = (3 + self.below(5), 2 + self.below(3));
        for id in 1..=few {
            let state = self.object(0x900, 0x29b_4d58);
            self.put_32(state + 0x58, id as u32);
            let (owner, controller) = (self.country_number(), self.country_number());
            self.put_32(state + 0xc8, owner);
            self.put_32(state + 0xcc, controller);
            self.building_status(state + 0x120, id, false);
            self.s.states.push(state);
        }
        for id in 1..=many {
            let province = self.object(0x230, 0x29e_e358);
            self.put_32(province + 0xa4, id as u32);
            let definition = self.room(0xd8);
            self.put_64(province + 0xb8, definition);
            self.put_32(definition + 0xc4, id as u32);
            let flags = self.below(4) as u8;
            self.put_8(definition + 0xd2, flags);
            let home = if self.one_in(5) { 0 } else { self.pick(&self.s.states.clone()) };
            self.put_64(province + 0xc0, home);
            let controller = self.country_number();
            self.put_32(province + 0x188, controller);
            self.building_status(province + 0x190, id, true);
            self.s.provinces.push(province);
        }
        let game = self.s.state;
        for (at, objects) in [(0x2c8, self.s.states.clone()), (0x2b0, self.s.provinces.clone())] { let mut all = vec![0]; all.extend(objects); self.pointers(game + at, &all) }
        for state in self.s.states.clone() {
            let provinces: Vec<u64> = (0..1 + self.below(3)).map(|_| self.pick(&self.s.provinces.clone())).collect();
            let best = self.below(provinces.len() as u64 + 1) as u32;
            self.pointers(state + 0x18, &provinces);
            self.put_32(state + 0x85c, best.wrapping_sub(1));
            let number = self.country_number();
            let resistance = self.room(0x100);
            self.put_64(resistance + 8, state);
            self.put_64(resistance + 0x50, state);
            for call in [format!("state_owner {state}"), format!("resistance {game} {resistance}"), format!("garrison_owner {resistance}"), format!("countries 24 {state} {number}"), format!("countries 25 {state} {}", self.random << 32 | u64::from(number)),
                format!("raid 0 {state} 0 0"), format!("raid 1 {} 0 0", state + 0x1b8), format!("raid 2 {state} 0 {state}"), "raid 2 0 0 0".to_owned()] { self.call(call) }
        }
        for province in self.s.provinces.clone() { for call in [format!("raid 9 {province} 0 0"), format!("struck {province}"), format!("map_fields {province}")] { self.call(call) } }
    }

    fn forces(&mut self) {
        for i in 0..self.s.countries.len() {
            let air = self.object(0xa0, 0x29d_50f8);
            let number = if self.one_in(6) { 0 } else { i as u32 + 1 };
            self.put_32(air + 0x90, number);
            self.s.airs.push(air);
            self.call(format!("raid 5 {air} 0 0"));
        }
        for _ in 0..3 {
            let wing = self.object(0xa40, 0x29f_7748);
            let id = self.below(300) as u32;
            self.put_32(wing + 0x1c, id);
            let given = match self.below(4) { 0 => self.country_number(), 1 => u32::MAX, _ => 0 };
            self.put_32(wing + 0x9c4 + 8, given);
            let pool = self.object(0x48, 0x29f_77d8);
            self.put_64(wing + 0x38, pool);
            let air = self.pick(&self.s.airs.clone());
            self.put_64(pool + 0x40, air);
            self.pool(wing + 0x1d8);
            self.s.wings.push(wing);
            self.call(format!("air_owner {wing}"));
            self.call(format!("pools {wing}"));
        }
        let count = 3 + self.below(4);
        for _ in 0..count { self.army() }
        for _ in 0..2 {
            let gun = self.object(0x440, 0x29e_ea08);
            self.put_32(gun + 8, 13);
            self.some_64(gun + 0x18);
            self.some_32(gun + 0x1d8);
            self.some_64(gun + 0x3f0);
            self.some_32(gun + 0x3f8);
            self.s.guns.push(gun);
        }
        let ships = self.room(0x20);
        self.put_32(ships + 8, 1);
        let odd = self.room(0x20);
        self.put_32(odd + 8, 7);
        let mut units = [self.s.armies.clone(), self.s.armies.clone(), self.s.guns.clone(), vec![ships]].concat();
        if self.one_in(5) { units.push(odd) }
        for province in self.s.provinces.clone() { let here: Vec<u64> = (0..self.below(4)).map(|_| self.pick(&units)).collect(); self.pointers(province + 0xe0, &here) }
        let game = self.s.state;
        for _ in 0..3 {
            let country = self.pick(&self.s.countries.clone());
            let nuke = self.object(0x48, 0x286_4640);
            self.put_64(nuke + 0x10, country);
            let kind = self.below(2) as u32;
            self.put_32(nuke + 0x38, kind);
            let province = self.pick_or_not(&self.s.provinces.clone());
            self.call(format!("strike {game} {nuke} {province}"));
        }
        for _ in 0..2 {
            let command = self.room(0x20);
            let armies = self.s.armies.clone();
            let survivor = self.pick(&armies);
            self.put_64(command, survivor);
            let others: Vec<u64> = (0..self.below(5)).map(|_| self.pick(&armies)).collect();
            self.pointers(command + 8, &others);
            self.call(format!("merge {command}"));
            self.call(format!("merge_reserves {survivor}"));
        }
    }
    fn army(&mut self) {
        let army = self.object(0x640, 0x29d_6d98);
        self.class(army + 0x10, 0x29d_6f78);
        let handle = (self.below(9000) + 1) << 32 | self.below(99);
        self.put_64(army + 0x18, handle);
        let (roster, lender, logical) = (self.number_of_country(), if self.one_in(2) { 0 } else { self.country_number() }, self.country_number());
        self.put_32(army + 0x1d8, roster);
        self.put_32(army + 0x1dc, lender);
        self.put_32(army + 0x1e0, logical);
        let provinces = self.s.provinces.clone();
        let (here, there) = (if self.one_in(2) { provinces[0] } else { self.pick(&provinces) }, 1 + self.below(provinces.len() as u64) as u32);
        self.put_64(army + 0x1f0, here);
        if !self.one_in(3) { self.numbers(army + 0x200, &[there]) }
        let viewers = self.below(70);
        for viewer in self.table(army + 0x278, 0x18, viewers) { self.some_32(viewer); self.some_8(viewer + 0x10) }
        self.pool(army + 0x348);
        if !self.one_in(4) { let template = self.room(0x240); self.flag(template + 0x234, 2); self.put_64(army + 0x3b8, template) }
        let people = self.below(4);
        for entry in self.table(army + 0x3e0, 8, people) { self.some_32(entry + 4) }
        self.some_64(army + 0x420);
        self.some_64(army + 0x428);
        if !self.one_in(4) {
            let requests = self.object(0xe8, 0x2a4_bab0);
            self.put_64(army + 0x478, requests);
            self.put_64(requests + 8, army);
            for (child, place, list) in [(0x10, 0x2a4_b7f0, 0x28), (0x70, 0x2a4_b9a0, 0x48)] {
                self.class(requests + child, place);
                self.put_64(requests + child + 0x20, army);
                let deliveries: Vec<u64> = (0..self.below(4)).map(|_| self.room(0x60)).collect();
                self.pointers(requests + child + list, &deliveries);
            }
        }
        self.s.armies.push(army);
        let start = self.below(viewers + 1);
        let some = self.below(viewers - start + 1);
        let game = self.s.state;
        for call in [format!("army {army}"), format!("intel {army} {start} {some}"), format!("unit_province {game} {army}"), format!("deliveries {army} 1"), format!("deliveries {army} 0"), format!("map_fields {army}")] { self.call(call) }
    }

    fn stocks(&mut self) {
        for (i, country) in self.s.countries.clone().into_iter().enumerate() {
            let production = self.object(0x2c0, 0x29e_d098);
            self.put_64(country + 0xf68, production);
            self.put_64(production + 0x2a8, country);
            self.pool(production + 0x200);
            self.s.reserves.push(production + 0x200);
            let organisations: Vec<u64> = (0..self.below(3)).map(|_| {
                let organisation = self.object(0x128, 0x29e_4568);
                self.put_32(organisation + 0x120, i as u32 + 1);
                let lines = self.below(4);
                self.table(organisation + 0xd8, 0x18, lines);
                organisation
            }).collect();
            self.pointers(production + 0x130, &organisations);
            self.call(format!("reserve_owner {}", production + 0x200));
            self.call(format!("touched {}", production + 0x200));
        }
        let pools = self.s.pools.clone();
        for pool in &pools {
            let (other, variant) = (self.pick_or_not(&pools), self.pick(&self.s.variants.clone()));
            for call in [format!("snapshot {pool}"), format!("amount {pool} {variant}"), format!("removals {pool} {other}")] { self.call(call) }
        }
        let game = self.s.state;
        for building in self.s.buildings.clone() {
            self.call(format!("level_health {building}"));
            self.call(format!("map_building {game} {building}"));
            let source = match self.below(6) { 0 => 0, _ => {
                let source = self.room(0x10);
                let kind = if self.one_in(4) { self.below(5) as u32 } else { 1 };
                self.put_32(source, kind);
                let wing = self.pick_or_not(&self.s.wings.clone());
                self.put_64(source + 8, wing);
                source
            } };
            let callers = engine_events::building_damage_sites::CALLERS;
            let place = callers[self.below(callers.len() as u64) as usize].0.0;
            let back = self.site(place) + u64::from(self.one_in(10));
            let hour = self.below(1 << 31);
            self.call(format!("damage {game} {building} {source} {back} {hour}"));
        }
    }

    fn definition(&mut self) -> (u64, Vec<u8>) {
        let definition = self.object(0xb08, 0x286_8570);
        let word = self.word();
        self.text_of(definition + 0x120, &word);
        self.flag(definition + 0x960, 2);
        self.flag(definition + 0x962, 4);
        (definition, word)
    }
    fn decisions(&mut self) {
        let mut definitions: Vec<(u64, Vec<u8>)> = (0..5).map(|_| self.definition()).collect();
        let (twin, name) = (self.object(0xb08, 0x286_8570), definitions[0].1.to_ascii_uppercase());
        self.text_of(twin + 0x120, &name);
        definitions.push((twin, name));
        let game = self.s.state;
        for country in self.s.countries.clone() {
            let status = self.object(0x1c8, 0x286_8760);
            self.put_64(country + 0xfa0, status);
            self.put_64(status + 8, country);
            let mut names = vec![];
            for (container, at) in [0x40, 0x58, 0x70, 0xa0, 0xe8, 0x100].into_iter().enumerate() {
                let mut objects = vec![];
                for _ in 0..self.below(4) {
                    let (definition, name) = definitions[self.below(6) as usize].clone();
                    let one = match container {
                        0 => definition,
                        1 | 2 => { let one = self.object(0x18, 0x286_85f0); self.put_64(one + 8, definition); self.some_32(one + 0x10); one }
                        3 => { let one = self.object(0x20, 0x286_8640); self.put_64(one + 0x10, definition); self.some_32(one + 0x18); self.some_32(one + 0x1c); one }
                        _ => {
                            let one = self.object(0x38, 0x286_86a8);
                            self.put_64(one + 0x10, definition);
                            let (country, number) = (if self.one_in(2) { self.country_number() } else { [0, u32::MAX][self.below(2) as usize] }, self.below(6) as u32);
                            self.put_32(one + 0x20, country);
                            self.put_32(one + 0x24, number);
                            self.some_32(one + 0x28);
                            self.flag(one + 0x2c, 3);
                            self.flag(one + 0x2d, 3);
                            self.some_32(one + 0x30);
                            if self.one_in(2) { names.push(if self.one_in(2) { name.to_ascii_uppercase() } else { name }) }
                            one
                        }
                    };
                    objects.push(one);
                    self.call(format!("runtime {one} {container}"));
                }
                self.pointers(status + at, &objects);
                self.call(format!("runtime_list {status} {container}"));
            }
            self.call(format!("runtime_list {status} 6"));
            self.call(format!("runtime {status} {}", self.random % 8));
            let count = self.below(9);
            for item in self.table(status + 0x148, 0x18, count) {
                self.class(item, 0x286_8710);
                let definition = definitions[self.below(6) as usize].0;
                self.put_64(item + 8, definition);
                self.some_32(item + 0x10);
                let target = self.below(8) as u32;
                self.put_32(item + 0x14, target);
            }
            if self.one_in(3) { names.push(self.word()) }
            self.s.names.extend(names.clone());
            self.call(format!("decisions {country}"));
            self.call(format!("wanted {game} {country}{}", names.iter().map(|name| format!(" {}", Self::hex(name))).collect::<String>()));
        }
    }

    fn scope(&mut self) -> u64 {
        let scope = self.object(0xb0, 0x285_2168);
        self.fill_scope(scope);
        scope
    }
    fn fill_scope(&mut self, scope: u64) {
        self.class(scope, 0x285_2168);
        let country = self.country_number();
        self.put_32(scope + 8, country);
        self.some_32(scope + 0xc);
        self.some_32(scope + 0x10);
        for at in [0x50, 0x58, 0x68, 0x70, 0x78, 0x80, 0x88, 0x90, 0x98] { if self.one_in(3) { self.some_64(scope + at) } }
        if self.one_in(3) {
            let area = self.object(0x60, 0x29e_a078);
            self.some_32(area + 0x58);
            self.s.areas.push(area);
            self.put_64(scope + 0x48, area);
        }
        if self.one_in(5) { self.some_64(scope + 0x60) }
        if self.one_in(3) { let targets = self.room(0x30); self.put_64(scope + 0xa0, targets); for at in [targets, targets + 0x18] { let count = self.below(3); self.table(at, 0x70, count); } }
        self.some_32(scope + 0xa8);
        self.s.scopes.push(scope);
    }
    fn scripts(&mut self) {
        for _ in 0..2 + self.random % 5 { self.scope(); }
        let game = self.s.state;
        let mut fired: Vec<u64> = (0..4).map(|_| self.room(8)).collect();
        for entry in { let count = self.below(5); self.table(game + 0x560, 0x38, count) } {
            self.some_32(entry);
            let (definition, scope) = (self.pick(&fired), self.pick(&self.s.scopes.clone()));
            self.put_64(entry + 8, definition);
            self.put_64(entry + 0x10, scope);
            self.some_32(entry + 0x18);
            self.some_32(entry + 0x28);
            let mut last = [0; 4];
            self.pages.get(entry, &mut last);
            self.call(format!("pending_last {game} {}", u32::from_le_bytes(last)));
        }
        for country in self.s.countries.clone() {
            let events: Vec<u64> = (0..self.below(4)).map(|_| {
                let event = self.object(0xc8, 0x286_4858);
                self.fill_scope(event + 0x10);
                self.class(event, 0x286_4858);
                let definition = self.pick(&fired);
                self.put_64(event + 8, definition);
                self.some_32(event + 0xc0);
                self.some_32(event + 0xc4);
                event
            }).collect();
            self.pointers(country + 0x1290, &events);
        }
        let buckets = 1 + self.below(4);
        let heads = self.room(buckets * 8);
        let count = self.below(7);
        self.put_32(game + 0x538, count as u32);
        self.put_32(game + 0x53c, buckets as u32);
        self.put_64(game + 0x540, heads);
        for _ in 0..count {
            let (node, head) = (self.room(0x10), heads + self.below(buckets) * 8);
            let mut before = [0; 8];
            self.pages.get(head, &mut before);
            let definition = self.pick(&fired);
            self.put_64(node, definition);
            self.put_64(node + 8, u64::from_le_bytes(before));
            self.put_64(head, node);
        }
        fired.clear();
        let scopes = self.s.scopes.clone();
        for &scope in &scopes {
            for at in [0x18, 0x20, 0x28] { let next = if self.one_in(60) { 0 } else { self.pick(&scopes) }; self.put_64(scope + at, next) }
            self.call(format!("scope {scope}"));
            let r9 = u64::from(self.one_in(9));
            self.call(format!("annex {} {scope} {r9}", scope - 0xa0 + u64::from(self.random % 11 == 0)));
        }
        self.call("scope 0".into());
        self.saved_targets();
        for _ in 0..3 {
            let context = self.room(0x10);
            self.flag(context, 1 + self.random % 2);
            self.flag(context + 1, 1 + self.random % 3);
            let store = self.pick_or_not(&scopes);
            self.put_64(context + 8, store);
            self.call(format!("context {context}"));
        }
    }
    fn saved_targets(&mut self) {
        let game = self.s.state;
        let names_at = self.global(0x33e_b2b0, 16);
        let count = 1 + self.below(6);
        for name in self.table(names_at, 32, count) { self.text(name) }
        for target in { let many = self.below(80); self.table(game + 0x6c0, 0x70, many) } {
            self.class(target, 0x279_f280);
            let (state, country) = if self.one_in(2) { (0, [0, u32::MAX][self.below(2) as usize]) } else { (self.below(3) as u32, self.country_number()) };
            self.put_32(target + 8, state);
            self.put_32(target + 0xc, country);
            for (i, at) in [0x10, 0x18, 0x30, 0x38, 0x40, 0x48, 0x50, 0x58, 0x60].into_iter().enumerate() {
                if !self.one_in(4) { continue }
                let kind = [54, 55, 120, 60, 61, 4800, 62, 63, 64][i];
                let object = if i == 3 && self.one_in(2) { 0x10 } else { self.room(0xd0) };
                let handle = if self.one_in(4) { self.below(1 << 20) << 32 | u64::from(kind) } else { self.handle(kind, object) };
                self.put_64(target + at, handle);
                if i == 0 && !self.one_in(4) {
                    let leader = self.room(0x10);
                    self.some_64(leader + 8);
                    if self.one_in(2) { self.put_64(object + 0xa8, leader) } else { let handle = self.handle(1, leader); self.put_64(object + 0xc8, handle) }
                }
            }
            for at in [0x20, 0x28] { if self.one_in(5) { self.some_64(target + at) } }
            let name = self.below(count) as u16;
            self.put_16(target + 0x68, name);
        }
    }

    fn effect(&mut self, at: u64, depth: u64) {
        let kinds = [0x285_26e0, 0x285_27b0, 0x285_27b0, 0x27f_1ff0, 0x27f_1ff0, 0x27f_1ff0, 0x27e_5b28, 0x2a3_1fe8, 0x27e_9ea8, 0x286_8570];
        let kind = if depth == 0 { 0x285_26e0 } else { kinds[self.below(10) as usize] };
        self.class(at, kind);
        if kind == 0x27f_1ff0 { self.text(at + 0x58) }
        let children: Vec<u64> = (0..if depth > 3 { 0 } else { self.below(4) }).map(|_| self.room(0xb8)).collect();
        self.pointers(at + 8, &children);
        for child in children { self.effect(child, depth + 1) }
        if kind == 0x285_27b0 && depth < 4 && self.one_in(2) { let other = self.room(0xb8); self.effect(other, depth + 1); self.put_64(at + 0xb0, other) }
    }
    fn border(&mut self) {
        let game = self.s.state;
        let spaces: Vec<Vec<u8>> = [&b"border"[..], b"mod_War", b"a.b", b"a_namespace_that_is_a_little_longer"].map(<[u8]>::to_vec).to_vec();
        let at = self.global(0x33d_d7b8, 16);
        let rows = self.table(at, 0x28, spaces.len() as u64 + 1);
        self.text_of(rows[4], b"BORDER");
        for (row, name) in rows.iter().zip(&spaces) {
            self.text_of(*row, name);
            let hash = name.iter().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte.to_ascii_lowercase())).wrapping_mul(0x0100_0193));
            self.put_32(row + 0x20, hash);
        }
        for (space, number) in (0..4_u32).flat_map(|space| (1..4_u32).map(move |number| (space, number))) {
            let event = self.object(0x430, 0x2a1_6008);
            let handle = u64::from((space + 10) * 100_000 + number) << 32 | 0x32;
            self.register(handle, event);
            self.put_64(event + 8, handle);
            self.flag(event + 0x41d, 9);
            self.class(event + 0x118, 0x2a1_5f68);
            self.effect(event + 0x238, 0);
            let options: Vec<u64> = (0..[0, 1, 1, 1, 2][self.below(5) as usize]).map(|_| { let option = self.object(0x1e0, 0x2a1_5f68); self.effect(option + 0x120, 0); option }).collect();
            self.pointers(event + 0x368, &options);
            self.s.events.push(event);
        }
        let mut combats = vec![];
        for _ in 0..self.below(4) {
            if self.one_in(4) { let other = self.object(0x100, [0x2a2_37b8, 0x2a5_6d98, 0x2a2_36a0][self.random as usize % 3]); combats.push(other); continue }
            let combat = self.object(0x100, 0x2a3_71b0);
            self.class(combat + 0x10, 0x2a3_7290);
            self.some_64(combat + 0x18);
            if self.one_in(2) { self.put_64(combat + 0x18, 77 << 32 | 62) }
            for (i, at) in [0x28, 0x30].into_iter().enumerate() {
                let side = self.object(0x540, 0x2a3_72e8);
                self.put_64(combat + at, side);
                self.put_64(side + 0x18, combat);
                self.put_8(side + 0xd8, 1 - i as u8);
                for text in [0x500, 0x520] {
                    let mut name = spaces[self.below(4) as usize].clone();
                    if self.one_in(3) { name.make_ascii_uppercase() }
                    let tail: &[u8] = [&b".1"[..], b".2", b".3", b".4", b".01", b".x", b"", b".99999999999", b".\xff1", b".-1"][self.below(10) as usize];
                    name.extend_from_slice(tail);
                    if self.one_in(6) { name.clear() }
                    if self.one_in(12) { name = self.word() }
                    self.text_of(side + text, &name);
                }
            }
            combats.push(combat);
        }
        self.pointers(game + 0x268, &combats);
    }

    fn peace(&mut self) {
        let label = self.global(0x29e_c188, 22);
        self.put(label, b"PEACE_ACTION_NAVY_KEY\0");
        for _ in 0..3 { let ship = self.object(0x10, engine_native::cship::VTABLE_RVA.0); let reference = (self.below(500) + 1) << 32 | 70; self.put_64(ship + 8, reference); self.s.ships.push(ship) }
        let game = self.s.state;
        let conferences: Vec<u64> = (0..self.below(4)).map(|_| self.conference()).collect();
        self.pointers(game + 0x4e8, &conferences);
        for conference in conferences { for name in ["settlement", "bids", "world_conference"] { self.call(format!("{name} {conference}")) } }
    }
    fn conference(&mut self) -> u64 {
        let conference = self.object(0x210, 0x29c_da28);
        let reference = (self.below(5000) + 1) << 32 | 49;
        self.put_64(conference + 8, reference);
        for at in [0x34, 0x38] { let country = self.country_number(); self.put_32(conference + at, country) }
        self.some_32(conference + 0xd8);
        let over = u8::from(!self.one_in(3));
        self.put_8(conference + 0xdd, over);
        for at in [0x60, 0x78] { let some: Vec<u32> = (0..self.below(5)).map(|_| self.number_of_country()).collect(); self.numbers(conference + at, &some) }
        let head = self.room(0x40);
        self.put_8(head + 0x19, 1);
        let count = self.below(8);
        let nodes: Vec<u64> = (0..count).map(|_| self.room(0x40)).collect();
        let root = self.tree(&nodes, head, head);
        self.put_64(head, nodes.first().copied().unwrap_or(head));
        self.put_64(head + 8, root);
        self.put_64(head + 0x10, nodes.last().copied().unwrap_or(head));
        self.put_64(conference + 0x1f8, head);
        self.put_64(conference + 0x200, count);
        for (i, node) in nodes.into_iter().enumerate() {
            self.put_32(node + 0x20, i as u32 + 1);
            let turns: Vec<u64> = (0..self.below(4)).map(|_| {
                let turn = self.object(0x28, 0x29e_aec0);
                self.put_32(turn + 8, i as u32 + 1);
                let actions: Vec<u64> = (0..self.below(5)).map(|_| self.action()).collect();
                self.pointers(turn + 0x10, &actions);
                turn
            }).collect();
            self.pointers(node + 0x28, &turns);
        }
        for (at, kind) in [(0xf8, 0x2a3_c848), (0x128, 0x2a3_c900), (0x140, 0x2a3_c968), (0x158, 0x2a3_c9d8)] {
            let some: Vec<u64> = (0..self.below(3)).map(|_| {
                let one = self.object(if kind == 0x2a3_c848 { 0x160 } else { 0x68 }, kind);
                for at in [8, 0x58, 0x60] { let country = self.country_number(); self.put_32(one + at, country) }
                let states: Vec<u64> = (0..self.below(4)).map(|_| self.pick(&self.s.states.clone())).collect();
                self.pointers(one + 0x18, &states);
                if kind == 0x2a3_c848 { let kept: Vec<u32> = (0..self.below(4)).map(|_| self.number() as u32).collect(); self.numbers(one + 0x148, &kept) }
                one
            }).collect();
            self.pointers(conference + at, &some);
        }
        conference
    }
    fn tree(&mut self, nodes: &[u64], parent: u64, head: u64) -> u64 {
        if nodes.is_empty() { return head }
        let middle = self.below(nodes.len() as u64) as usize;
        let node = nodes[middle];
        self.put_64(node + 8, parent);
        let (left, right) = (self.tree(&nodes[..middle], node, head), self.tree(&nodes[middle + 1..], node, head));
        self.put_64(node, left);
        self.put_64(node + 0x10, right);
        node
    }
    fn action(&mut self) -> u64 {
        let (kind, len) = [(0x2a4_c7b0, 0x50), (0x2a4_c8d0, 0x58), (0x2a4_c9f0, 0x60), (0x2a4_cb10, 0x58), (0x2a4_cc30, 0x58)][self.below(5) as usize];
        let action = self.object(len, kind);
        self.some_32(action + 8);
        self.text(action + 0x10);
        for at in [0x30, 0x34, 0x38, 0x40] { self.some_32(action + at) }
        let status = self.below(6) as u32;
        self.put_32(action + 0x3c, status);
        if kind == 0x2a4_cc30 {
            let ship = if self.one_in(3) { 0 } else { self.pick(&self.s.ships.clone()) };
            self.put_64(action + 0x48, ship);
            self.some_64(action + 0x50);
        } else {
            self.some_32(action + 0x48);
            self.some_32(action + 0x4c);
            if len > 0x50 { self.some_32(action + 0x50) }
            if len == 0x60 { self.some_64(action + 0x58) }
        }
        action
    }

    fn balances(&mut self) {
        let manager = self.room(0x20);
        let game = self.s.state;
        self.put_64(game + 0x450, manager);
        for country in self.s.countries.clone() {
            let mut keys = vec![0x20_u32, 0x98, 0x99, 0x9a, 0x9b, 0x120];
            keys.retain(|_| !self.one_in(3));
            for (entry, key) in self.table(country + 0x5b8, 16, keys.len() as u64).into_iter().zip(keys) { self.put_32(entry, key); self.some_64(entry + 8) }
        }
        let count = self.below(3);
        for record in self.table(manager + 8, 0x190, count) {
            self.put_8(record + 8, 1);
            self.some_64(record + 0x30);
            for at in [0x10, 0x18, 0x20, 0x28] { let side = self.room(0x40); self.text(side + 0x10); self.put_64(record + at, side) }
            let ranges: Vec<u64> = (0..1 + self.below(3)).map(|_| { let range = self.room(0x740); self.text(range + 0x718); range }).collect();
            self.pointers(record + 0x68, &ranges);
            let active = self.pick(&ranges);
            self.put_64(record + 0xb0, active);
            let members: Vec<u32> = (0..self.below(4)).map(|_| self.number_of_country()).collect();
            self.numbers(record + 0x38, &members);
            let changes = self.below(3);
            for change in self.table(record + 0x178, 0x50, changes) { self.text(change + 8); self.text(change + 0x30) }
        }
    }

    fn research(&mut self) {
        let every = self.s.countries.clone();
        let mut all = vec![];
        for (i, &country) in every.iter().enumerate() {
            let status = self.object(0x150, 0x29f_1860);
            self.put_64(country + 0xf60, status);
            self.put_64(status + 0x130, country);
            let technologies: Vec<u64> = (0..5).map(|_| if self.one_in(9) { 0 } else { let one = self.object(0x1e0, 0x29f_17a0); self.put_64(one + 0x158, status); self.class(one + 0x10, 0x29f_17f0); one }).collect();
            self.pointers(status + 0x88, &technologies);
            all.push((status, technologies, i as u32 + 1));
        }
        for (status, technologies, id) in all.clone() {
            for &technology in technologies.iter().filter(|&&one| one != 0) {
                let template = self.room(0x40);
                let number = if self.one_in(12) { self.below(9) as u32 } else { technologies.iter().position(|&one| one == technology).unwrap() as u32 + 1 };
                self.put_32(template + 0x38, number);
                self.put_64(technology + 0x160, template);
                for at in [0xb0, 0xc8] { let some: Vec<u64> = (0..self.below(3)).map(|_| self.pick(&technologies)).collect(); self.pointers(technology + at, &some) }
                let listeners: Vec<u64> = (0..self.below(8) / 6).map(|_| self.pick(&technologies)).filter(|&one| one != 0).map(|one| one + 0x10).collect();
                self.pointers(technology + 0x18, &listeners);
                if self.one_in(30) { self.put_64(technology + 0x30, status) }
                self.call(format!("countries 13 {technology} 0"));
                self.call(format!("countries 14 {technology} 0"));
                self.call(format!("countries 16 {status} {technology}"));
            }
            let slots: Vec<u64> = (0..self.below(3)).map(|_| {
                let slot = self.room(0x48);
                self.put_64(slot + 0x10, status);
                let one = self.pick(&technologies);
                self.put_64(slot + 0x18, one);
                let other = self.pick(&technologies);
                self.call(format!("countries 10 {slot} 0"));
                self.call(format!("countries 11 {slot} {other}"));
                slot
            }).collect();
            self.pointers(status + 0xa0, &slots);
            let groups: Vec<u64> = (0..self.below(3)).map(|_| {
                let is_faction = self.one_in(3);
                let group = self.object(0x60, if is_faction { 0x2ac_66b8 } else { 0x279_f740 });
                self.some_64(group + 0x10);
                let members: Vec<u32> = (0..self.below(4)).map(|_| self.number_of_country()).collect();
                self.numbers(group + 0x18, &members);
                let mut faction = [0; 8];
                let diplomacy = self.s.diplomacies[id as usize - 1];
                self.pages.get(diplomacy + 0x2d8, &mut faction);
                self.put_64(group + 0x48, u64::from_le_bytes(faction));
                self.call(format!("countries 20 {group} 0"));
                self.call(format!("rosters {group}"));
                group
            }).collect();
            self.pointers(status + 0x118, &groups);
            for call in [format!("countries 12 {status} 0"), format!("countries 15 {status} 0"), format!("rosters {status}")] { self.call(call) }
        }
    }

    fn others(&mut self) {
        let game = self.s.state;
        for country in self.s.countries.clone() {
            let rosters = self.object(0xa0, 0x2a0_6b48);
            self.put_64(rosters + 8, country);
            for at in [0x70, 0x88] { let count = self.below(5); self.table(rosters + at, 8, count); }
            let column = self.below(3);
            for call in [format!("countries 5 {rosters} 0"), format!("rosters {rosters}"), format!("countries 0 {country} 0"), format!("countries 1 {country} {column}"), format!("countries 27 {country} 0")] { self.call(call) }
        }
        for diplomacy in self.s.diplomacies.clone() { self.call(format!("countries 22 {diplomacy} 0")); self.call(format!("countries 23 {diplomacy} 0")) }
        for (kind, at) in [(2, 8), (8, 0x68), (17, 0x10), (19, 0x1c), (21, 0x10), (4, 0x10)] {
            let object = self.room(0x80);
            let (one, two) = (self.country_number(), self.country_number());
            self.put_32(object + at, one);
            if kind == 4 { self.put_32(object + 0x14, two) }
            self.call(format!("countries {kind} {object} 0"));
            if kind == 8 { let scientist = self.room(0x10); self.put_64(scientist + 8, object); self.call(format!("countries 9 {scientist} 0")) }
            self.call(format!("countries 26 0 {}", object + at));
        }
        self.call("countries 26 0 0".into());
        self.call("countries 0 0 0".into());
        for kind in 0..14 {
            let object = self.room(0x360);
            for at in [0, 0x18, 0x20, 0x30, 0x90] { let country = self.country_number(); self.put_32(object + at, country) }
            let state = self.pick_or_not(&self.s.states.clone());
            self.put_64(object + 0x80, state);
            self.some_8(object + 0x358);
            let link = self.room(8);
            let country = self.country_number();
            self.put_32(link, country);
            self.call(format!("raid {kind} {object} {link} {link}"));
        }
        for _ in 0..2 {
            let info = self.room(0x10);
            let province = self.pick(&self.s.provinces.clone());
            let mut definition = [0; 8];
            self.pages.get(province + 0xb8, &mut definition);
            self.put_64(info + 8, u64::from_le_bytes(definition));
            self.call(format!("railway {info}"));
            let activity = self.room(0x390);
            self.text(activity + 0x370);
            self.call(format!("activity {activity}"));
            self.operation();
        }
        self.call("activity 0".into());
        for name in ["unit_province", "resistance", "map_building"] { self.call(format!("{name} {game} 0")) }
    }
    fn operation(&mut self) {
        let operation = self.object(0xd0, 0x2a3_8fc0);
        let handle = (self.below(500) + 1) << 32 | 88;
        self.put_64(operation + 8, handle);
        let definition = self.object(0x10, 0x29b_cc48);
        self.some_32(definition + 8);
        self.put_64(operation + 0x48, definition);
        let owner = self.pick(&self.s.countries.clone());
        self.put_64(operation + 0x50, owner);
        self.some_32(operation + 0x58);
        self.put_8(operation + 0x42, 1);
        self.text(operation + 0xa0);
        self.flag(operation + 0xc0, 2);
        self.flag(operation + 0xc1, 2);
        self.call(format!("operation {operation}"));
    }

    fn war(&mut self) {
        let count = self.s.countries.len() as u64;
        let read = |w: &Self, at: u64| { let mut bytes = [0; 8]; w.pages.get(at, &mut bytes); u64::from_le_bytes(bytes) };
        let (one, two) = (self.below(count), self.below(count));
        let war = self.object(0x200, 0x29d_cc08);
        self.put_32(war + 8, FixedToken::WarRelation.id());
        let status = |w: &Self, a: u64, b: u64| read(w, read(w, w.s.diplomacies[a as usize] + 8) + (b + 1) * 8);
        let (there, back) = (status(self, one, two), status(self, two, one));
        for (at, id) in [(0x10, one), (0x14, two)] { self.put_32(war + at, id as u32 + 1) }
        if !self.one_in(5) { for (at, id) in [(there, two), (back, one)] { self.put_32(at + 0x50, id as u32 + 1) } }
        for at in [0x48, 0x49] { self.flag(war + at, 25) }
        let stack = self.room(0x4c0);
        let source = [0xd9_8a1e, 0xd9_ed0a, 0x116_8728][self.below(3) as usize];
        for (at, place) in [(0x1d8, 0xd8_1bff), (0x448, 0xd8_167d), (0x4a8, source)] { let back = self.site(place); self.put_64(stack + at, back) }
        self.put_64(stack + 0x438, there);
        self.s.tied = vec![(there + 0x2e8, war), (back + 0x2e8, war)];
        self.call(format!("world_war {war}"));
        self.call(format!("countries 4 {war} 0"));
        self.call(format!("war_before {stack} {there} {war} {war}"));
    }

    fn registries(&mut self) {
        self.global(0x34f_fc00, 800);
        self.global(0x34f_fbf8, 8);
        self.global(0x34f_fbf0, 8);
        let mut roots: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
        for (kind, objects) in std::mem::take(&mut self.objects) {
            let root = if kind < 100 { self.site(0x34f_fc00) + u64::from(kind) * 8 } else if kind < 0x1269 { self.site(0x34f_fbf8) } else { self.site(0x34f_fbf0) };
            roots.entry(root).or_default().extend(objects);
        }
        for (root, mut table) in roots {
            let exponent = 3 + u64::from(table.len() as u32 + 1).ilog2() as u64;
            let mask = (1_u64 << exponent) - 1;
            let home = |handle: u64| { let hash = handle.rotate_left(32).wrapping_mul(HASH_MULTIPLIER); u64::from((hash >> 32) as u32 ^ hash as u32) & mask };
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
            let header = self.room(0x20);
            self.put_64(header + 8, entries);
            self.put_32(header + 0x10, table.len() as u32);
            self.put_32(header + 0x14, mask as u32);
            self.put_8(header + 0x18, exponent as u8 + 2);
            self.put_64(root, header);
        }
    }
    fn places(&mut self) {
        use engine_events::event_feed_sites::provenance::{CIVIL_WAR_CALLERS, DIPLOMACY_CALLERS, ENTRIES, STATE_OWNER_CALLERS};
        if self.random % 8 != 0 { return }
        self.call("places".into());
        self.call("building_sites".into());
        let lists: Vec<Vec<usize>> = ENTRIES.iter().map(|entry| entry.callers).chain([&DIPLOMACY_CALLERS[..], &CIVIL_WAR_CALLERS, &STATE_OWNER_CALLERS]).map(|callers| callers.iter().map(|caller| caller.return_rva.0).collect()).collect();
        for (i, places) in lists.iter().enumerate() { for &place in places { let (at, other) = (self.site(place), self.below(11)); self.call(format!("route {i} {at}")); self.call(format!("route {i} {}", at + 1)); self.call(format!("route {other} {at}")) } }
        let known = [0x147_fa46, 0x36_d5e0, 0x36_dc5e, 0x58_4fd0, 0x75_5a10, 0x15a_e6a7, 0x13f_c152, 0x72_9854, 0x73_0be0, 0x73_0cf0, 0x75_bbb8, 0x15a_cc70, 0x15b_b8c1, 0x72_b0ae, 0x72_b1c1, 0x74_f24a, 0x74_f4fc, 0x254_14d5, 0x36_b420, 0x13f_ab3c, 0x1e_c994, 0xc4_9d14, 0x134_b10b,
            0xce_6806, 0xce_54a6, 0xe6_5af8, 0x76_02ed, 0x15b_c7dd, 0xa2_8424, 0x35_b6f6, 0xce_7bb8, 0xe9_6b00, 0xce_c745, 0x112_15b3, 0xfe_23c2, 0xcb_8301, 0xcb_c912, 0xff_aaa3, 0x100_8036, 0x100_b5b0, 0x100_bc47, 0x133_b533, 0x150_2ff4, 0x1a0_cd3c];
        for place in known { let at = self.site(place); self.call(format!("deletion {at}")); self.call(format!("deletion {}", at + 1)) }
        for _ in 0..4 { let at = self.number(); self.call(format!("deletion {at}")) }
    }
}
