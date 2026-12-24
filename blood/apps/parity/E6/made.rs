//! Made-up objects for what no recorded run holds: operations, pools, projects, the registry, parties, what factions share,
//! names, war goals, figures of air wings, designs with the named bonuses of their countries, and what countries produce and which templates they have. Every number has a value of its own, and many are the last ones of their type.
use super::{Every, Put, Text, count_of, done};
use engine_native::{
    air_wing_mission_stats as wing_stats, allocation_equipment_row, ccountry, cdoctrine_folder_template, cdoctrine_sharing_status, cequipment_type as kinds, cequipment_variant as designs, chuman_layout, coperation,
    cgame_state, cname_group_member, coperation_instance as operations, cpolitical_party_layout as party, cproduction_status, cprovince, creference_registry as registry, ctechnology_sharing_faction as sharing, cwar_goal_type, equipment_entry, equipment_variant_identity,
    nproject_cprogram_status, nproject_cproject_pool as projects, stored_string::StoredString,
};
use engine_native::{cequipment_variant::{mutations, source_mutations}, cpdx_lexer, cproduction_status::{design_templates, equipment_license, equipment_line, equipment_modules}, creferenced_division_template as templates, csub_unit_definition as subunit};
use engine_native_memory::{Memory, cpdx_array::Array, memory::SliceMemory};
use engine_native_parts::{cair_wing_layout, cequipment_module, cidea, cideology_group, civ_factory_consumer as consumer, cmilitary_production_line, cnaval_production_line, crailway_gun_production_line, cship_refit_production_line, nproject_cproject_layout, reference_bucket};

pub const PROGRAM: usize = 0x1400_0000;
const OBJECTS: usize = 0x10_0000;
const COUNTS: u64 = 4;

pub struct Random(pub u64);
impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 { (self.next() >> 20) % n }
    /// Any number, and often the first or the last of a width.
    fn any(&mut self) -> u64 {
        match self.below(6) { 0 => 0, 1 => u64::MAX, 2 => 1 << 63, 3 => i64::MAX as u64, 4 => self.below(100_000), _ => self.next() }
    }
}

/// Stretches of memory, and where each object lies.
pub struct Made { pub stretches: Vec<(usize, Vec<u8>)> }
impl Memory for Made {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool { self.stretches.iter().any(|(base, bytes)| SliceMemory { base: *base, bytes }.copy(address, to)) }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

struct Builder { bytes: Vec<u8>, r: Random }
impl Builder {
    fn room(&mut self, size: usize) -> usize {
        let at = OBJECTS + self.bytes.len();
        self.bytes.resize(self.bytes.len() + size.next_multiple_of(16) + 16, 0);
        at
    }
    fn put(&mut self, at: usize, bytes: &[u8]) { self.bytes[at - OBJECTS..at - OBJECTS + bytes.len()].copy_from_slice(bytes) }
    fn word(&mut self, at: usize, value: u64) { self.put(at, &value.to_le_bytes()) }
    fn half(&mut self, at: usize, value: u32) { self.put(at, &value.to_le_bytes()) }
    /// An object full of numbers that do not matter, with its method table.
    fn object(&mut self, size: usize, table: engine_sites::Rva) -> usize {
        let at = self.room(size);
        for word in 0..size / 8 { let value = self.r.any(); self.word(at + word * 8, value) }
        self.word(at, (PROGRAM + table.0) as u64);
        at
    }
    fn list(&mut self, at: usize, data: usize, count: usize) {
        let spare = self.r.below(3) as u32;
        let is_null = count == 0 && self.r.below(2) == 0;
        self.word(at, if is_null { 0 } else { data as u64 });
        self.half(at + 8, count as u32 + spare);
        self.half(at + 12, count as u32);
    }
    fn pointers(&mut self, at: usize, values: &[usize]) {
        let data = self.room(values.len() * 8);
        for (place, &value) in values.iter().enumerate() { self.word(data + place * 8, value as u64) }
        self.list(at, data, values.len());
    }
    fn text(&mut self, at: usize) -> Vec<u8> {
        let len = self.r.below(40) as usize;
        let text: Vec<u8> = (0..len).map(|_| self.r.next() as u8).collect();
        self.write_text(at, &text);
        text
    }
    fn write_text(&mut self, at: usize, text: &[u8]) {
        let source = if text.len() <= 15 { at } else { self.room(text.len() + 1) };
        if text.len() <= 15 { self.put(at, &[0; 16]) } else { self.word(at, source as u64) }
        self.put(source, text);
        self.word(at + 16, text.len() as u64);
        let spare = self.r.below(9);
        self.word(at + 24, if text.len() <= 15 { 15 } else { text.len() as u64 + spare });
    }
    fn get(&self, at: usize) -> u64 { u64::from_le_bytes(self.bytes[at - OBJECTS..at - OBJECTS + 8].try_into().unwrap()) }
    /// A list of anything, `stride` bytes each.
    fn amounts(&mut self, at: usize, stride: usize) {
        let count = self.r.below(COUNTS) as usize;
        let data = self.room(count * stride);
        for place in 0..count * stride / 4 { let value = self.r.any() as u32; self.half(data + place * 4, value) }
        self.list(at, data, count);
    }
    fn some<T: Copy>(&mut self, of: &[T]) -> Vec<T> { let count = self.r.below(COUNTS); (0..count).map(|_| of[self.r.below(of.len() as u64) as usize]).collect() }
}

/// Where the objects of a game lie. The same numbers go to the other side, before the stretches.
#[derive(Default)]
pub struct Places { pub all: Vec<u64> }

pub fn game(seed: u64) -> (Made, Places) {
    let mut b = Builder { bytes: Vec::new(), r: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1) };
    let late = engine_sites::after_strength;
    // Kinds of equipment, of which each names another one, or itself, as its archetype.
    let types: Vec<usize> = (0..4).map(|place| b.object(0x628, if place == 3 { kinds::NULL_VTABLE_RVA } else { kinds::VTABLE_RVA })).collect();
    for (place, &at) in types.iter().enumerate() {
        let archetype = if place == 0 || b.r.below(2) == 0 { types[0] } else { types[b.r.below(4) as usize] };
        b.word(at + late(kinds::ARCHETYPE), archetype as u64);
        let flags = if b.r.below(2) == 0 { 0 } else { b.r.next() };
        b.word(at + late(kinds::PRIMARY_CATEGORY_FLAGS), flags);
    }
    let variants: Vec<usize> = (0..5).map(|_| {
        let at = b.object(0x500, equipment_variant_identity::VTABLE_RVA);
        let number = b.r.below(1 << 32);
        b.word(at + 8, number << 32 | u64::from(designs::REFERENCE_TYPE));
        let kind = types[b.r.below(4) as usize];
        b.word(at + late(designs::DEFINITION), kind as u64);
        at
    }).collect();
    let operation = b.object(0x200, operations::VTABLE_RVA);
    let handle = b.r.next() | 1;
    b.word(operation + operations::HANDLE, handle);
    let flags = [b.r.below(2) as u8, b.r.below(2) as u8, b.r.below(2) as u8];
    b.put(operation + 0x40, &flags);
    let definition = b.object(0x20, coperation::VTABLE_RVA);
    b.word(operation + operations::DEFINITION, definition as u64);
    let province = b.object(0x40, cprovince::VTABLE_RVA);
    let target = if b.r.below(3) == 0 { 0 } else { province as u64 };
    b.word(operation + operations::TARGET_PROVINCE, target);
    b.text(operation + operations::EFFECT_DESCRIPTION);
    let ends = [b.r.below(2) as u8, b.r.below(2) as u8];
    b.put(operation + operations::BONUS, &ends);
    let slots = b.r.below(COUNTS) as usize;
    let data = b.room(slots * 0x38);
    b.list(operation + operations::ASSIGNED_OPERATIVE_DATA, data, slots);
    let phases: Vec<usize> = (0..b.r.below(COUNTS)).map(|_| b.object(0x20, coperation::VTABLE_RVA)).collect();
    b.pointers(operation + operations::PHASE_DATA, &phases);
    let needs = b.some(&types);
    let data = b.room(needs.len() * operations::REQUIREMENT_STRIDE);
    for (place, &kind) in needs.iter().enumerate() {
        let at = data + place * operations::REQUIREMENT_STRIDE;
        for word in 0..4 { let value = b.r.any(); b.word(at + word * 8, value) }
        let kind = if b.r.below(3) == 0 { 0 } else { kind as u64 };
        b.word(at + operations::REQUIREMENT_EQUIPMENT, kind);
    }
    b.list(operation + operations::REQUIREMENT_DATA, data, needs.len());
    pool(&mut b, operation + operations::EQUIPMENT_POOL, &types, &variants);

    let political = b.object(0x90, party::VTABLE_RVA);
    let ideology = b.object(0x20, cideology_group::VTABLE_RVA);
    let id = b.r.any() as u32;
    b.half(political + party::ID, id);
    b.half(ideology + cideology_group::ID, id);
    b.word(political + party::IDEOLOGY_GROUP, ideology as u64);

    let doctrine = b.object(0x30, cdoctrine_sharing_status::VTABLE_RVA);
    let folders: Vec<usize> = (0..b.r.below(COUNTS)).map(|_| b.object(0x20, cdoctrine_folder_template::VTABLE_RVA)).collect();
    b.pointers(doctrine + cdoctrine_sharing_status::FOLDERS, &folders);

    let faction = b.room(16);
    let shared = b.object(0x50, sharing::VTABLE_RVA);
    b.word(shared + sharing::OWNER, faction as u64);
    for (offset, stride) in [(sharing::COUNTRIES, 4), (sharing::BONUSES, 8)] {
        b.amounts(shared + offset, stride);
    }

    let goal = b.object(0x20, cwar_goal_type::VTABLE_RVA);
    let human = b.object(0xa0, chuman_layout::VTABLE_RVA);
    let name = b.text(human + chuman_layout::NAME);
    if b.r.below(2) == 0 { b.write_text(human + chuman_layout::PLATFORM_USER, &name) } else { b.text(human + chuman_layout::PLATFORM_USER); }

    let wing = b.object(0xa00, cair_wing_layout::VTABLE_RVA);
    let indexes: Vec<u8> = (0..32).map(|_| (b.r.below(5) as i8 - 1) as u8).collect();
    let data = b.room(3 * wing_stats::mission_stat_stride());
    b.list(wing + late(cair_wing_layout::MISSION_STATS), data, 3);
    b.put(wing + late(cair_wing_layout::MISSION_STATS) + cair_wing_layout::MISSION_STAT_INDEXES, &indexes);

    // A pool of projects with its index from tokens to places.
    let status = b.room(0xa0);
    let held = b.object(0x60, projects::VTABLE_RVA);
    b.word(status + nproject_cprogram_status::PROJECT_POOL, held as u64);
    let count = 1 + b.r.below(3) as usize;
    let data = b.room(count * nproject_cproject_layout::POOL_STRIDE);
    for place in 0..count {
        let at = data + place * nproject_cproject_layout::POOL_STRIDE;
        for word in 0..8 { let value = b.r.any(); b.word(at + word * 8, value) }
        b.word(at, (PROGRAM + nproject_cproject_layout::VTABLE_RVA.0) as u64);
    }
    b.list(held + projects::PROJECTS, data, count);
    let index = b.room(16 * 12);
    b.word(held + 0x30, index as u64);
    b.half(held + 0x3c, 7);
    b.put(held + 0x40, &[4]);
    for slot in 0..12 {
        let distance = b.r.below(4) as u8;
        b.put(index + slot * 12, &[distance]);
        let token = b.r.below(6) as u32;
        b.half(index + slot * 12 + 4, token);
        let place = b.r.below(5) as i16 - 1;
        b.put(index + slot * 12 + 8, &place.to_le_bytes());
    }

    // The registry's table for designs, filled as the game does it: whoever is nearer to his own place moves on.
    let table = b.room(0x20);
    let buckets = b.room(14 * reference_bucket::STRIDE);
    let mut cells: Vec<Option<(u8, u64, u64)>> = vec![None; 13];
    for &variant in &variants {
        let handle = b.get(variant + 8);
        let hash = handle.rotate_left(32).wrapping_mul(registry::HASH_MULTIPLIER);
        let (mut slot, mut own) = (((hash >> 32) as u32 ^ hash as u32) as usize & 7, (1_u8, handle, variant as u64));
        while slot < 13 {
            match &mut cells[slot] {
                empty @ None => { *empty = Some(own); break }
                Some(other) => if other.0 < own.0 { std::mem::swap(other, &mut own) },
            }
            slot += 1;
            own.0 += 1;
        }
    }
    b.word(table + registry::ENTRIES, buckets as u64);
    b.half(table + registry::COUNT, cells.iter().flatten().count() as u32);
    b.half(table + registry::MASK, 7);
    b.put(table + 0x18, &[5]);
    b.put(buckets + 13 * reference_bucket::STRIDE + reference_bucket::DISTANCE, &[255]);
    for (slot, cell) in cells.iter().enumerate() {
        let Some((distance, handle, object)) = *cell else { continue };
        let at = buckets + slot * reference_bucket::STRIDE;
        b.put(at + reference_bucket::DISTANCE, &[distance]);
        b.word(at + reference_bucket::TYPE, handle);
        b.word(at + reference_bucket::OBJECT, object);
    }
    let texts: Vec<usize> = (0..3).map(|_| { let at = b.room(32); b.text(at); at }).collect();

    let (state, database, null, bonuses) = world(&mut b, &types, &variants);

    let mut places = Places::default();
    places.all.extend([operation, definition, political, doctrine, faction, shared, goal, human, wing, status].map(|at| at as u64));
    places.all.extend(types.iter().chain(&variants).chain(&texts).chain([&state]).chain(&bonuses).map(|&at| at as u64));
    let root = PROGRAM + registry::LOW_ROOTS_RVA.0 + designs::REFERENCE_TYPE as usize * 8;
    let limits: Vec<u32> = equipment_line::MAX_FACTORY_DEFINE_RVAS.iter().map(|_| b.r.below(20) as u32).collect();
    let mut stretches = vec![(OBJECTS, b.bytes), (root, (table as u64).to_le_bytes().to_vec())];
    for (rva, object) in [(cgame_state::SINGLETON_RVA, state), (subunit::DATABASE_RVA, database), (subunit::NULL_OBJECT_RVA, null)] { stretches.push((PROGRAM + rva.0, (object as u64).to_le_bytes().to_vec())) }
    for (rva, limit) in equipment_line::MAX_FACTORY_DEFINE_RVAS.iter().zip(limits) { stretches.push((PROGRAM + rva.0, limit.to_le_bytes().to_vec())) }
    (Made { stretches }, places)
}

fn pool(b: &mut Builder, at: usize, types: &[usize], variants: &[usize]) {
    b.word(at, (PROGRAM + designs::pool::VTABLE_RVA.0) as u64);
    let held = b.some(variants);
    let data = b.room(held.len() * equipment_entry::STRIDE);
    for (place, &variant) in held.iter().enumerate() {
        b.word(data + place * equipment_entry::STRIDE, variant as u64);
        let amount = b.r.any();
        b.word(data + place * equipment_entry::STRIDE + equipment_entry::AMOUNT, amount);
    }
    b.list(at + designs::pool::ITEMS, data, held.len());
    let asked = b.some(&types[..3]);
    let data = b.room(asked.len() * allocation_equipment_row::STRIDE);
    for (place, &kind) in asked.iter().enumerate() {
        b.word(data + place * allocation_equipment_row::STRIDE, kind as u64);
        let amount = b.r.any();
        b.word(data + place * allocation_equipment_row::STRIDE + allocation_equipment_row::AMOUNT, amount);
    }
    b.list(at + designs::pool::ALLOCATIONS, data, asked.len());
    let allows = b.r.below(256) as u8;
    b.put(at + designs::pool::ALLOW_ZERO, &[allows]);
}

/// What a country produces.
fn production(b: &mut Builder, owner: u32, status: usize, types: &[usize], variants: &[usize], modules: &[usize]) {
    for offset in [0xa0, 0xb8, 0xe8, cproduction_status::LICENSES] { let some = b.some(variants); b.pointers(status + offset, &some) }
    let unlocked = b.r.below(3) as usize;
    b.pointers(status + equipment_modules::UNLOCKED, &modules[..unlocked]);
    let newest = b.r.below(unlocked as u64 + 1) as usize;
    b.pointers(status + 0x118, &modules[..newest]);
    let policies: Vec<usize> = (0..b.r.below(COUNTS)).map(|_| b.object(0x10, cproduction_status::POLICY_VTABLE_RVA)).collect();
    b.pointers(status + cproduction_status::POLICIES, &policies);
    let licences: Vec<usize> = (0..b.r.below(COUNTS)).map(|_| {
        let at = b.object(0x60, equipment_license::VTABLE_RVA);
        b.half(at + equipment_license::OWNER, owner);
        let parent = variants[b.r.below(5) as usize];
        b.word(at + equipment_license::PARENT, parent as u64);
        let some = b.some(variants);
        b.pointers(at + equipment_license::EQUIPMENT, &some);
        at
    }).collect();
    b.pointers(status + cproduction_status::LICENSE_RECORDS, &licences);
    pool(b, status + cproduction_status::STOCKPILE_POOL, types, variants);
    for (offset, table) in [(0x448, consumer::CONSUMER_GOODS_VTABLE_RVA), (0x460, consumer::SPECIAL_PROJECTS_VTABLE_RVA), (0x478, consumer::LICENSED_PRODUCTION_VTABLE_RVA), (0x490, consumer::TRADE_VTABLE_RVA), (0x4a8, consumer::CONTRACT_PAYMENTS_VTABLE_RVA)] { b.word(status + offset, (PROGRAM + table.0) as u64) }
    let budgets = b.r.below(COUNTS) as usize;
    let data = b.room(budgets * 40);
    for place in 0..budgets {
        for word in 0..5 { let value = b.r.any(); b.word(data + place * 40 + word * 8, value) }
        b.amounts(data + place * 40 + 16, 4);
    }
    b.list(status + design_templates::RECORDS, data, budgets);
    let lines: Vec<usize> = (0..b.r.below(COUNTS)).map(|_| {
        let table = [cmilitary_production_line::VTABLE_RVA, cnaval_production_line::VTABLE_RVA, crailway_gun_production_line::VTABLE_RVA, cship_refit_production_line::VTABLE_RVA][b.r.below(4) as usize];
        let at = b.object(0x100, table);
        let handle = b.r.next() | 1;
        b.word(at + 8, handle);
        b.word(at + 0x20, status as u64);
        let active = b.r.below(6) as i32 - 1;
        b.half(at + 0x18, active as u32);
        let variant = variants[b.r.below(5) as usize];
        b.word(at + equipment_line::EQUIPMENT_VARIANT, variant as u64);
        let data = b.room(4 * 8);
        for place in 0..4 { let share = b.r.below(1 << 40); b.word(data + place * 8, share) }
        b.list(at + equipment_line::FACTORY_EFFICIENCIES, data, 4);
        at
    }).collect();
    b.pointers(status + cproduction_status::LINES, &lines);
}

/// A division template of these battalions, of which the first is the one that stands for none.
fn template(b: &mut Builder, units: &[usize], group: usize, types: &[usize], variants: &[usize]) -> usize {
    let at = b.object(0x270, templates::VTABLE_RVA);
    let handle = b.r.below(1 << 32) << 32 | u64::from(templates::REFERENCE_TYPE);
    b.word(at + 8, handle);
    for offset in [templates::NAME, templates::NAME_KEY, templates::MODEL_ENTITY] { b.text(at + offset); }
    if b.r.below(3) == 0 { b.write_text(at + templates::NAME, &[]) }
    for (place, grid) in templates::GRIDS.into_iter().enumerate() {
        let mut cells: Vec<usize> = (0..b.r.below(6)).map(|_| [0, units[b.r.below(5) as usize]][b.r.below(2) as usize]).collect();
        if place == 0 { cells.insert(0, units[1 + b.r.below(4) as usize]) }
        b.pointers(at + grid, &cells);
    }
    let counted = b.some(units);
    let data = b.room(counted.len() * 16);
    for (place, &unit) in counted.iter().enumerate() {
        b.word(data + place * 16, unit as u64);
        let count = b.r.any();
        b.word(data + place * 16 + 8, count);
    }
    b.list(at + 0xc0, data, counted.len());
    let without = b.some(variants);
    b.pointers(at + templates::EXCLUDED_VARIANT_DATA, &without);
    let forbidden = b.some(types);
    b.pointers(at + 0x158, &forbidden);
    for offset in [0x1a8, 0x1b0, 0x1b8] {
        let unit = [0, units[b.r.below(5) as usize]][b.r.below(2) as usize];
        b.word(at + offset, unit as u64);
    }
    let names = [0, group][b.r.below(2) as usize];
    b.word(at + 0x1d0, names as u64);
    if b.r.below(2) == 0 { b.half(at + 0x230, 0) }
    if b.r.below(2) == 0 { let origin = b.r.below(4) as u32; b.half(at + 0x1f8, origin) }
    at
}

/// Fills the designs, and makes the countries whose named bonuses they have, with what these produce and their templates.
/// Answers the game state, the database of battalions, the one that stands for none, and all bonuses: four of ideas and traits,
/// then the named ones.
fn world(b: &mut Builder, types: &[usize], variants: &[usize]) -> (usize, usize, usize, Vec<usize>) {
    let late = engine_sites::after_strength;
    let ideas = [0, 1].map(|_| { let at = b.object(0x40, cidea::VTABLE_RVA); b.text(at + cidea::TOKEN); at });
    let mut bonuses = Vec::new();
    for place in 0..4 {
        let at = b.object(0xa0, if place % 2 == 0 { designs::SPECIFIC_BONUS_VTABLE_RVA } else { designs::TRAIT_BONUS_VTABLE_RVA });
        b.amounts(at + designs::BONUS_STATS, 16);
        b.amounts(at + designs::BONUS_TERRAIN, 8);
        let idea = if b.r.below(3) == 0 { 0 } else { ideas[place / 2] };
        b.word(at + designs::BONUS_IDEA, idea as u64);
        b.text(at + designs::TRAIT_BONUS_NAME);
        bonuses.push(at);
    }

    let modules = [0, 1].map(|_| b.object(0x20, cequipment_module::VTABLE_RVA));
    let group = b.object(0x40, cname_group_member::GROUP_VTABLE_RVA);
    b.text(group + cname_group_member::GROUP_KEY);
    // The last battalion says that it lies where another one does: such a one is a copy.
    let units: Vec<usize> = (0..5).map(|place| {
        let at = b.object(0x5d0, if place == 0 { subunit::NULL_VTABLE_RVA } else { subunit::VTABLE_RVA });
        let token = 1 + b.r.below(1_000) as u32;
        b.half(at + subunit::TOKEN, token);
        b.put(at + subunit::IS_REAL, &[u8::from(place != 0)]);
        b.text(at + subunit::NAME);
        b.half(at + late(subunit::DATABASE_INDEX), if place == 4 { 2 } else { place });
        at
    }).collect();
    let database = b.room(0x60);
    b.pointers(database + subunit::DATABASE_VECTOR, &units[..4]);

    let state = b.room(0x400);
    let mut countries = vec![0];
    for slot in 1..4 {
        let country = b.object(0x1000, ccountry::VTABLE_RVA);
        b.half(country + ccountry::ID, slot);
        let status = b.object(0x600, cproduction_status::VTABLE_RVA);
        b.word(country + ccountry::PRODUCTION_STATUS, status as u64);
        b.word(status + cproduction_status::COUNTRY, country as u64);
        let count = b.r.below(6) as usize;
        let data = b.room(count * designs::NAMED_BONUS_STRIDE);
        for place in 0..count {
            let at = data + place * designs::NAMED_BONUS_STRIDE;
            for word in 0..designs::NAMED_BONUS_STRIDE / 8 { let value = b.r.any(); b.word(at + word * 8, value) }
            b.word(at, (PROGRAM + designs::NAMED_BONUS_VTABLE_RVA.0) as u64);
            b.word(at + 8, (PROGRAM + designs::SPECIFIC_BONUS_VTABLE_RVA.0) as u64);
            let handle = b.r.below(6) as u32;
            b.half(at + designs::NAMED_BONUS_HANDLE, handle);
            b.text(at + designs::NAMED_BONUS_NAME);
            b.text(at + designs::NAMED_BONUS_DESCRIPTION);
            b.amounts(at + 8 + designs::BONUS_STATS, 16);
            b.amounts(at + 8 + designs::BONUS_TERRAIN, 8);
            if b.r.below(20) == 0 { let table = b.r.below(2) as usize * 8; let other = b.r.any(); b.word(at + table, other) }
            bonuses.push(at);
        }
        b.list(status + designs::COUNTRY_NAMED_BONUSES, data, count);
        production(b, slot, status, types, variants, &modules);
        let own: Vec<usize> = (0..b.r.below(5)).map(|_| template(b, &units, group, types, variants)).collect();
        b.pointers(country + ccountry::DIVISION_TEMPLATES, &own);
        countries.push(country);
    }
    b.pointers(state + cgame_state::COUNTRIES, &countries);
    let links = b.room(20);
    for (place, slot) in [0, 1, 2, 3, 1].into_iter().enumerate() { b.half(links + place * 4, slot) }
    b.list(state + cgame_state::COUNTRY_LINKS, links, 5);

    for &kind in types { for word in 0..12 { b.word(kind + 0x3c0 + word * 8, 0) } }
    for &at in variants {
        let kind = b.get(at + late(designs::DEFINITION)) as usize;
        let token = b.get(kind + kinds::TOKEN) as u32;
        b.half(at + designs::EQUIPMENT_TOKEN, token);
        let origin = b.r.below(6) as i32 - 1;
        b.half(at + designs::ORIGIN_LINK, origin as u32);
        let creator = 1 + b.r.below(4) as u32;
        b.half(at + designs::CREATOR_LINK, creator);
        for offset in [designs::DISPLAY_NAME, designs::VARIANT_NAME, late(designs::EXPLICIT_ENTITY), late(designs::ICON_OVERRIDE_TOKEN)] { b.text(at + offset); }
        let parent = if b.r.below(3) == 0 { 0 } else { variants[b.r.below(5) as usize] };
        b.word(at + late(designs::PARENT), parent as u64);
        let names = if b.r.below(3) == 0 { 0 } else { group };
        b.word(at + late(designs::DIVISION_NAMES_GROUP), names as u64);
        let other = variants[b.r.below(5) as usize];
        let known = b.get(other + 8);
        let team = [0, known, known ^ 1 << 32][b.r.below(3) as usize];
        b.word(at + late(designs::DESIGN_TEAM), team);
        for word in 0..4 { b.word(at + designs::UPGRADES + word * 8, 0); b.word(at + designs::MODULES + word * 8, 0) }
        for (offset, stride) in [(designs::TERRAIN_ATTRITION, 8), (designs::NICHES, 4), (0x3d8, 16), (0x498, 16)] { b.amounts(at + late(offset), stride) }
        if b.r.below(3) != 0 { b.list(at + late(0x498), 0, 0) }

        let handles: Vec<u32> = (0..b.r.below(5)).map(|_| match b.r.below(8) { 6 | 7 => u32::MAX, handle => handle as u32 }).collect();
        let data = b.room(handles.len() * 4);
        for (place, &handle) in handles.iter().enumerate() { b.half(data + place * 4, handle) }
        b.list(at + designs::NAMED_BONUSES, data, handles.len());
        let own = b.some(&bonuses[..4]);
        b.pointers(at + designs::BONUS_SOURCES, &own);
        let without = b.some(&modules);
        let data = b.room(without.len() * 16);
        for (place, &module) in without.iter().enumerate() {
            b.word(data + place * 16, module as u64);
            let mask = b.r.any();
            b.word(data + place * 16 + 8, mask);
        }
        b.list(at + late(0x388), data, without.len());
        let missions = b.r.below(COUNTS) as usize;
        let data = b.room(missions * 40);
        for place in 0..missions {
            let mask = b.r.any();
            b.word(data + place * 40, mask);
            b.amounts(data + place * 40 + 16, 16);
        }
        b.list(at + late(0x370), data, missions);
    }
    (state, database, units[0], bonuses)
}

fn string(out: &mut String, tag: &str, memory: &impl Memory, read: Result<StoredString, game_base::raids::operands::NameReadError>) {
    out.push_str(tag);
    match read {
        Err(error) => { error.code().put(out) }
        Ok(string) => {
            (string.len, string.source()).put(out);
            string.inline_bytes().map(|bytes| Text(bytes)).put(out);
            let mut bytes = vec![0; string.len.min(100_000)];
            match string.copy(memory, &mut bytes) { Ok(()) => Text(&bytes).put(out), Err(error) => (error.code(), 77_u8).put(out) }
        }
    }
    out.push('\n');
}

pub fn objects<M: Memory>(memory: &M, places: &Places, out: &mut String) {
    let base = PROGRAM;
    let at = |place: usize| places.all[place] as usize;
    let (types, variants, texts, state, bonuses) = (&places.all[10..14], &places.all[14..19], &places.all[19..22], at(22), &places.all[23..]);

    for m in mutations::MUTATIONS { line!(out, "hook", m.name, m.rva.0, m.receiver as u32, m.witness.map(engine_sites::after_strength)) }
    for m in source_mutations::MUTATIONS.iter().chain(source_mutations::ORGANISATIONS) { line!(out, "source hook", m.name, m.rva.0) }
    for m in design_templates::MUTATIONS { line!(out, "budget hook", m.name, m.rva.0, m.receiver as u32) }
    line!(out, "hooks", mutations::WRITER_AUDIT_REFUSAL);
    line!(out, "operation kind", coperation::definition(memory, base, at(1)));
    let operation = operations::instance(memory, base, at(0));
    line!(out, "operation", operation.as_ref().map(|found| found.row).map_err(|why| *why));
    if let Ok(found) = &operation {
        line!(out, "operation lists", found.owner_pointer, found.assigned, found.phases, found.requirements, found.equipment, found.equipment_totals, found.row.part_count());
        let mut parts = String::new();
        let mut rows = 0;
        let whole = found.parts(memory, base, |part| {
            rows += 1;
            match part {
                operations::Part::Empty => line!(&mut parts, "part none"),
                operations::Part::Phase(token) => line!(&mut parts, "part phase", token),
                operations::Part::Requirement(row) => line!(&mut parts, "part need", row),
                operations::Part::Equipment(row) => line!(&mut parts, "part equipment", row),
                operations::Part::EquipmentTotal(row) => line!(&mut parts, "part total", row),
            }
        });
        line!(out, "parts", done(whole), rows);
        out.push_str(&parts);
    }
    let pool = at(0) + operations::EQUIPMENT_POOL;
    line!(out, "pool", designs::pool::entries(memory, base, pool), designs::pool::allocation_entries(memory, base, pool), designs::pool::model_selection(memory, base, pool));
    for list in [designs::pool::entries(memory, base, pool), designs::pool::allocation_entries(memory, base, pool)].into_iter().flatten() {
        let mut rows = vec![equipment_entry::Row::default(); list.count.min(50) as usize];
        let short = Array { data: list.data, count: list.count.min(50) };
        let outcome = equipment_entry::walk(memory, base, short, &mut rows);
        line!(out, "entries", outcome);
        for r in &rows[..count_of(outcome)] { line!(out, "entry", r) }
        for ordinal in 0..short.count { line!(out, "allocation", allocation_equipment_row::read(memory, base, short.element(ordinal, allocation_equipment_row::STRIDE).unwrap_or(1), ordinal)) }
    }
    line!(out, "party", party::identity(memory, base, at(2)));
    let mut folders = Vec::new();
    let read = cdoctrine_sharing_status::read_into(memory, base, at(3), &mut folders);
    if read.is_err() { folders.clear() }
    line!(out, "doctrines", done(read), Every(&folders));
    let mut shared = sharing::Snapshot::default();
    let read = sharing::read_into(memory, base, at(4), at(5), &mut shared);
    if read.is_err() { shared = Default::default() }
    line!(out, "research", done(read), &shared);
    line!(out, "goal", cwar_goal_type::token(memory, base, at(6)));
    line!(out, "human", chuman_layout::name_is_account(memory, at(7)));
    for mission in [0, 1, 2, 3, 0x40, 1 << 31] {
        let index = wing_stats::mission_stat_index(memory, at(8), mission).map_err(|error| error.reason());
        line!(out, "wing", mission, index.map(i32::from), index.and_then(|index| wing_stats::mission_stat_record(memory, at(8), index).map_err(|error| error.reason())));
    }
    for token in 0..7 { line!(out, "project", projects::active_definition(memory, base, at(9), token), projects::active_pointer(memory, base, at(9), token)) }
    line!(out, "projects", projects::from_status(memory, base, at(9)));
    let mut classes = kinds::CategoryCache::default();
    for round in [None, Some((1, 2, 3)), Some((1, 2, 3))] {
        classes.prepare(round);
        for &kind in types { for mask in [1, 0xf0, u64::MAX] { line!(out, "category", classes.classify(memory, base, kind as usize, mask)) } }
    }
    let (mut held, mut scoped) = (registry::HeaderResolver::default(), registry::ScopedResolver::new(base));
    for &variant in variants {
        let identity = equipment_variant_identity::identity(memory, base, variant as usize);
        line!(out, "identity", identity);
        let handle = identity.unwrap_or(variant << 32 | u64::from(designs::REFERENCE_TYPE));
        for handle in [handle, handle ^ 1 << 32] {
            line!(out, "reference", handle, registry::resolve(memory, base, handle), registry::entry_count(memory, base, handle as u32), scoped.resolve(memory, handle));
            line!(out, "reference held", held.holds(base, handle), held.resolve(memory, base, handle), held.holds(base, handle));
        }
    }
    let mut rows = Vec::new();
    for &variant in variants {
        let row = designs::RegistryRow::read(memory, base, variant as usize);
        line!(out, "design", row.map(|row| (row.id, row.pointer())));
        let Ok(row) = row else { continue };
        let (mut found, mut bytes) = (Vec::new(), Vec::new());
        let walk = designs::walk_definitions_with(memory, base, &[row], &mut found, &mut bytes, |design| Ok(Some(design)));
        super::definition_rows(out, "definition", walk, &found, &bytes);
        rows.push(row);
    }
    super::figure_lines(memory, base, &rows, out);
    for &at in bonuses {
        let at = at as usize;
        line!(out, "bonus source", at, designs::bonus_source_size(memory, base, at), designs::read_bonus_source(memory, base, at), designs::read_named_bonus_source(memory, base, at, 7, u32::MAX));
    }
    let mut kept = super::Kept::default();
    super::produce(memory, base, state, &mut kept, out);
    super::template(memory, base, state, out);
    for &text in texts {
        string(out, "name", memory, StoredString::read(memory, text as usize));
        string(out, "whole name", memory, StoredString::read_whole(memory, text as usize));
        if let Some(header) = engine_native_memory::read::<[u8; 32]>(memory, text as usize) { string(out, "copied name", memory, StoredString::from_whole_header(memory, text as usize, header)) }
        for (len, used, capacity) in [(20, 5, 0), (9_000, 100, 3_000), (5, 9_000, 0), (usize::MAX, 1, 1)] { line!(out, "room", cpdx_lexer::probe_growth_prefix(memory, text as usize, len, used, capacity)) }
    }
}
