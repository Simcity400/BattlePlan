/// What K4 puts on top of E11's made-up game: memory that is made up at the moment when somebody reads it first, a game's functions that change
/// what was read, and the script that tells our side of it.
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

pub struct Play {
    pub w: World,
    initial: Pages,
    gone: BTreeSet<u64>,
    reads: Vec<(u64, usize)>,
    pub text: String,
    rooms: Vec<u64>,
    asked: HashMap<usize, Vec<u64>>,
    /// Whose opinion it is stands in the opinion of one country of another from the moment it is made. The fifteen functions that change one part of it are under way at these places.
    pub settled: Vec<u64>,
    pub now: usize,
    lines: Vec<(String, Vec<u64>)>,
    is_changing: bool,
    pub refuses: bool,
    pub asked_for: u64,
}
/// No callback of today's reads more often in one step.
const MOST: u64 = 5_000_000;
thread_local! { static PLAY: RefCell<Option<Play>> = const { RefCell::new(None) }; }
pub fn with<R>(f: impl FnOnce(&mut Play) -> R) -> R { PLAY.with_borrow_mut(|play| f(play.as_mut().unwrap())) }
pub fn asks(site: usize) { PLAY.with(|play| if let Ok(mut play) = play.try_borrow_mut() { if let Some(play) = play.as_mut() { play.asks(site) } }) }
pub fn end() -> Play { PLAY.with_borrow_mut(|play| play.take().unwrap()) }
pub fn read(address: usize, to: &mut [u8]) -> bool { with(|play| play.read(address as u64, to)) }

pub fn begin(base: usize, seed: u64) {
    let mut w = make(base, seed);
    w.random = seed.wrapping_mul(0x9e37_79b9).wrapping_add(17);
    w.global(0x34f_fc00, 800);
    let mut initial = Pages::default();
    for (at, bytes) in w.pages.stretches() { initial.put(at, &bytes, |_| ()) }
    more(&mut w);
    for (at, bytes) in w.pages.stretches() { initial.put(at, &bytes, |_| ()) }
    let rooms = (0..24).map(|_| w.room(0x2000)).collect();
    let lines = w.asked.iter().map(|line| { let mut words = line.split(' '); (words.next().unwrap().to_owned(), words.filter_map(|word| word.parse().ok()).collect()) }).collect();
    let gone = w.gone.iter().copied().collect();
    let play = Play { w, initial, gone, reads: vec![], text: String::new(), rooms, asked: HashMap::new(), settled: vec![], now: 0, lines, is_changing: seed % 3 != 0, refuses: seed % 4 != 0, asked_for: 0 };
    PLAY.set(Some(play));
}

/// What a loss of aircraft and a battle need beside E11's game: what a country has lost over a region today, a wing whose kind is known, and combats with two sides.
fn more(w: &mut World) {
    use engine_native::{cland_combat, cland_combatant, cnaval_combat, cnaval_combatant, cstrategic_air, cstrategic_region, csub_unit_definition};
    use engine_native_parts::{cair_wing_layout, cair_wing_pool, cland_border_war_combat, cland_border_war_combatant, cloop_history_layout as history_at, loop_history_record_fields as record_at, loop_history_window as window_at};
    let regions = 5;
    for _ in 0..3 {
        let air = w.object(cstrategic_air::SIZE as u64, cstrategic_air::VTABLE_RVA.0);
        let owner = w.number_of_country();
        w.put_32(air + cstrategic_air::COUNTRY as u64, owner);
        let table = w.room(regions * 8);
        w.list(air + cstrategic_air::HISTORY_TABLE as u64, table, regions);
        for region in 0..regions {
            if w.one_in(10) { w.put_64(table + region * 8, 0); continue }
            let (history, window, record) = (w.object(0x40, history_at::VTABLE_RVA.0), w.object(0x40, window_at::VTABLE_RVA.0), w.room(0x20));
            let slot = w.below(30);
            w.put_64(table + region * 8, history);
            w.put_64(history + history_at::SELF_REFERENCE as u64, history);
            w.put_32(history + history_at::FIELD_COUNT as u64, 89);
            w.put_64(history + history_at::DAILY_WINDOW as u64, window);
            let records = w.room(30 * 8);
            w.list(window + window_at::RECORDS as u64, records, 30);
            w.put_64(records + slot * 8, record);
            w.put_32(window + window_at::CAPACITY as u64, 30);
            w.put_32(window + window_at::CURRENT_SLOT as u64, slot as u32);
            w.flag(window + window_at::WRAPPED as u64, 2);
            w.put_64(window + window_at::RECORD_FIELDS as u64, record);
            w.put_64(window + window_at::HISTORY as u64, history);
            let values = w.room(89 * 8);
            w.list(record + record_at::VALUES as u64, values, 89);
            w.put_64(record + record_at::HISTORY as u64, history);
        }
        let area = w.object(0x60, cstrategic_region::VTABLE_RVA.0);
        let region = w.below(regions) as u32;
        w.put_32(area + cstrategic_region::ID as u64, region);
        let kind = w.object(0x800, csub_unit_definition::VTABLE_RVA.0);
        let bit = [10, 11, 32, 12, 13, 15, 21, 17, 14, 20, 18, 16, 34, 35, 36, 40][w.below(16) as usize];
        w.put_64(kind + engine_sites::after_strength(csub_unit_definition::AIR_FLAGS) as u64, 1 << bit);
        let (wing, pool) = (w.object(0xa40, cair_wing_layout::VTABLE_RVA.0), w.object(0x48, cair_wing_pool::VTABLE_RVA.0));
        w.put_64(wing + cair_wing_layout::POOL as u64, pool);
        w.put_64(pool + cair_wing_pool::DEFINITION as u64, kind);
        w.asked.push(format!("sky {air} {wing} {area}"));
    }
    for _ in 0..4 {
        let which = w.below(3) as usize;
        let (combat, side, at) = [(cland_combat::VTABLE_RVA, cland_combatant::VTABLE_RVA, cland_combatant::COMBAT), (cland_border_war_combat::VTABLE_RVA, cland_border_war_combatant::VTABLE_RVA, cland_combatant::COMBAT),
            (cnaval_combat::VTABLE_RVA, cnaval_combatant::VTABLE_RVA, cnaval_combatant::COMBAT)][which];
        let combat = w.object(0x40, combat.0);
        if which < 2 { w.class(combat + cland_combat::BODY as u64, [cland_combat::BODY_VTABLE_RVA, cland_border_war_combat::BODY_VTABLE_RVA][which].0) }
        let (handle, attacker, defender) = if which < 2 { (cland_combat::HANDLE, cland_combat::ATTACKER, cland_combat::DEFENDER) } else { (cnaval_combat::HANDLE, cnaval_combat::ATTACKER, cnaval_combat::DEFENDER) };
        w.some_64(combat + handle as u64);
        for place in [attacker, defender] {
            let one = w.object(0x40, side.0);
            w.put_64(one + at as u64, combat);
            w.put_64(combat + place as u64, one);
            w.asked.push(format!("battle {} {one}", which / 2));
        }
    }
}

impl Play {
    fn read(&mut self, address: u64, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let end = address.checked_add(to.len() as u64).filter(|&end| end < 1 << 47);
        if address == 0 || end.is_none() { return false }
        self.asked_for += 1;
        if self.asked_for == MOST { panic!("the call of {:x} reads without end, last {address:x}, {} bytes", self.now, to.len()) }
        if !self.w.pages.get(address, to) && !self.make_up(address, to.len()) { return false }
        self.reads.push((address, to.len()));
        self.w.pages.get(address, to)
    }
    fn is_blank(&self, at: u64) -> bool {
        let base = self.w.base as u64;
        if (base..base + 0x400_0000).contains(&at) { return true }
        let after = self.w.blanks.partition_point(|&(from, _)| from <= at);
        after != 0 && at < self.w.blanks[after - 1].1
    }
    fn make_up(&mut self, address: u64, len: usize) -> bool {
        let last = address + len as u64 - 1;
        if !self.is_blank(address) || !self.is_blank(last) {
            // Something may be laid there later. For whoever has asked before, it stays out of reach.
            for word in address / 8..=last / 8 { self.gone.insert(word * 8); }
            return false
        }
        if (address / 8..=last / 8).any(|word| self.gone.contains(&(word * 8))) { return false }
        if self.refuses && self.w.below(150) == 0 { self.gone.insert(address / 8 * 8); return false }
        let made = self.made(address, len);
        for (i, &byte) in made.iter().enumerate() {
            let at = address + i as u64;
            if self.w.pages.get(at, &mut [0]) { continue }
            self.w.pages.put(at, &[byte], |_| ());
            self.initial.put(at, &[byte], |_| ());
        }
        true
    }
    fn made(&mut self, address: u64, len: usize) -> Vec<u8> {
        match len {
            1 => vec![match self.w.below(5) { 0 | 1 => 0, 2 | 3 => 1, _ => self.w.roll() as u8 }],
            2 => vec![self.w.below(6) as u8, 0],
            4 => self.made_4().to_le_bytes().to_vec(),
            8 => self.made_8(address).to_le_bytes().to_vec(),
            16 => {
                let (room, more, count) = (self.w.room(0x400), self.w.below(3) as u32, self.w.below(5) as u32);
                let data = if count == 0 && self.w.one_in(2) { 0 } else { room };
                [&data.to_le_bytes()[..], &(count + more).to_le_bytes(), &count.to_le_bytes()].concat()
            }
            32 => {
                let mut word = self.w.word();
                word.truncate(15);
                let count = word.len() as u64;
                word.resize(16, 0);
                [&word[..], &count.to_le_bytes(), &15_u64.to_le_bytes()].concat()
            }
            _ => {
                let narrow = self.w.one_in(2);
                let mut made = vec![];
                while made.len() < len { if narrow { made.extend(self.made_4().to_le_bytes()) } else { made.extend(self.made_8(address + made.len() as u64).to_le_bytes()) } }
                made.truncate(len);
                made
            }
        }
    }
    fn made_4(&mut self) -> u32 {
        match self.w.below(20) { 0..=8 => self.w.country_number(), 9..=11 => self.w.below(8) as u32, 12..=14 => 0, 15 => u32::MAX, 16 | 17 => self.w.below(40) as u32, _ => self.w.number() as u32 }
    }
    fn made_8(&mut self, address: u64) -> u64 {
        let is_first = self.w.blanks.binary_search_by_key(&address, |&(from, _)| from).is_ok();
        let classes = self.asked.get(&self.now).cloned().unwrap_or_default();
        if is_first && !classes.is_empty() && !self.w.one_in(6) { let which = self.w.below(classes.len() as u64) as usize; return classes[which] }
        match self.w.below(20) {
            0..=4 => 0,
            5..=10 => self.object(),
            11..=15 => { let which = self.w.below(24) as usize; self.rooms[which] }
            16 => { let more = u64::from(self.made_4()); more << 32 | u64::from(self.made_4()) }
            17 => self.w.room(0x800),
            _ => self.w.number(),
        }
    }
    /// Any object of the game.
    pub fn object(&mut self) -> u64 {
        let s = &self.w.s;
        let all = [&s.countries, &s.diplomacies, &s.politics, &s.provinces, &s.states, &s.buildings, &s.wings, &s.airs, &s.armies, &s.guns, &s.variants, &s.pools, &s.reserves, &s.technologies, &s.areas, &s.parties].map(Clone::clone);
        let which = self.w.below(all.len() as u64) as usize;
        self.w.pick(&all[which])
    }
    pub fn below(&mut self, end: u64) -> u64 { self.w.below(end) }
    pub fn one_in(&mut self, n: u64) -> bool { self.w.one_in(n) }
    pub fn site(&self, place: usize) -> u64 { self.w.site(place) }
    /// A site that the callback has asked for: it may well be the class that it looks for.
    pub fn asks(&mut self, site: usize) {
        let known = self.asked.entry(self.now).or_default();
        if known.len() < 12 && !known.contains(&(site as u64)) { known.push(site as u64) }
    }
    pub fn of(&mut self, kind: &str) -> u64 {
        let s = &self.w.s;
        let from = match kind {
            "country" => &s.countries, "diplomacy" => &s.diplomacies, "politics" => &s.politics, "province" => &s.provinces, "state" => &s.states, "building" => &s.buildings, "wing" => &s.wings, "air" => &s.airs, "army" => &s.armies,
            "gun" => &s.guns, "variant" => &s.variants, "pool" => &s.pools, "reserve" => &s.reserves, "technology" => &s.technologies, "party" => &s.parties, "area" => &s.areas,
            "game" => return self.w.s.state,
            "room" => { let which = self.w.below(24) as usize; return self.rooms[which] }
            "fresh" => return self.w.room(0x2000),
            "link" => { let link = self.w.room(8); let number = self.w.country_number(); self.w.put_32(link, number); self.say(format!("W {link:x} {}", number.to_le_bytes().map(|byte| format!("{byte:02x}")).concat())); return link }
            "number" => return u64::from(self.w.country_number()),
            "zero" => return 0,
            "small" => return self.w.below(5),
            "any" => return self.w.number(),
            _ => return self.object(),
        }.clone();
        self.w.pick(&from)
    }
    /// The words of one of E11's calls that begins like this, without what it was looked for by.
    pub fn line(&mut self, name: &str, first: Option<u64>) -> Option<Vec<u64>> {
        let some: Vec<usize> = (0..self.lines.len()).filter(|&i| self.lines[i].0 == name && first.is_none_or(|first| self.lines[i].1.first() == Some(&first))).collect();
        if some.is_empty() { return None }
        let which = some[self.w.below(some.len() as u64) as usize];
        let words = &self.lines[which].1;
        Some(if first.is_some() { words[1..].to_vec() } else { words.clone() })
    }
    pub fn say(&mut self, line: String) { self.text += &line; self.text.push('\n') }

    /// What was read since the game's function was called last.
    pub fn forget_reads(&mut self) { self.reads.clear() }
    /// The game's function changes some of what was read.
    pub fn change(&mut self, by: Option<u64>) {
        let reads = std::mem::take(&mut self.reads);
        if reads.is_empty() || !self.is_changing && by.is_none() { return }
        if let Some(more) = by {
            for &(at, len) in reads.iter().rev().filter(|read| read.1 == 8).take(2) {
                let mut old = [0; 8];
                self.w.pages.get(at, &mut old);
                self.put(at, &u64::from_le_bytes(old).wrapping_add(more).to_le_bytes()[..len]);
            }
            return
        }
        for _ in 0..self.w.below(3) {
            let (at, len) = reads[self.w.below(reads.len() as u64) as usize];
            let (at, len) = if len > 8 { (at + self.w.below(len as u64 / 8) * 8, 8) } else { (at, len) };
            if self.settled.iter().any(|&place| at < place + 8 && place < at + len as u64) { continue }
            if self.refuses && self.w.below(25) == 0 {
                self.w.pages.forget(at, len);
                for word in at / 8..=(at + len as u64 - 1) / 8 { self.gone.insert(word * 8) ; }
                self.say(format!("F {at:x} {len:x}"));
                continue
            }
            let new = self.made(at, len);
            self.put(at, &new);
        }
    }
    pub fn put(&mut self, at: u64, bytes: &[u8]) {
        if !(0..bytes.len()).all(|i| self.w.pages.get(at + i as u64, &mut [0])) { return }
        self.w.pages.put(at, bytes, |_| ());
        self.say(format!("W {at:x} {}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()));
    }
    pub fn initial(&self) -> &Pages { &self.initial }
}
