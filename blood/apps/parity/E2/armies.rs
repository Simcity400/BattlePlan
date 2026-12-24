//! What the Rust readers of divisions, their orders, leaders, supply, names and battles on land make of a recorded run of the game.
//! usage: armies GAME_EXE TRACE CAPTURES SEEDS RATE OUT
//! OUT gets one line for each row, hour by hour, for the first CAPTURES hours that were read whole. Then all of it is read
//! again SEEDS times from the last hour's memory with one word in RATE changed or taken away. The recorded armies have no
//! commanders, so every second time they are given some, with modifiers made up, and every fourth time nothing is damaged but
//! what was not recorded is 0. Beside OUT, `made.rust` gets the words made up: the seed, the word's number and its value.
//! Standard error names every read that the trace cannot answer.
//! `mod pages` and `mod trace` are those of the crate trace-replay.
mod pages;
mod trace;

use engine_native::{
    carmy::{self, DivisionSeed}, carmy_leader, ccharacter, ccombat_tactic, ccountry, cequipment_variant::pool::DivisionSource, cland_combat, cname_group_member,
    corder_instance, corders_group, corders_group_member, cprovince, creference_registry::HeaderResolver, csub_unit_definition, cunit, cunit_leader, cunit_supply_inputs,
    save_allocation_counters,
};
use engine_executable::modifier_keys;
use engine_native_parts::{acclimatization_data, acclimatization_entry, cgame_date_layout};
use engine_native_memory::{Memory, cpdx_array::Array, walk::{Buffer, Outcome}};
use engine_trace::format::Kind;
use std::{cell::Cell, collections::HashMap, error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

/// One value of a line. Nothing is `-`, a refusal `!why`, bytes are `x` and hexadecimal digits.
trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { out.push_str(&format!(" {self}")) } })* } }
whole!(u8, u32, i32, u64, i64, usize);
impl Put for () { fn put(&self, _: &mut String) {} }
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => { out.push_str(" !"); out.push_str(why) } } } }
impl<T: Put> Put for Vec<T> { fn put(&self, out: &mut String) { self.len().put(out); self.iter().for_each(|value| value.put(out)) } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
struct Text<'a>(&'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { out.push_str(" x"); self.0.iter().for_each(|byte| out.push_str(&format!("{byte:02x}"))) } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
impl Put for Outcome {
    fn put(&self, out: &mut String) {
        match self {
            Outcome::Rows { len } => len.put(out),
            Outcome::Truncated { len, unread_rows } => { len.put(out); out.push_str(" without"); unread_rows.put(out) }
            Outcome::Unavailable { reason } => { out.push_str(" !"); out.push_str(reason) }
        }
    }
}
impl Put for cunit_supply_inputs::Failure {
    fn put(&self, out: &mut String) {
        use cunit_supply_inputs::Failure::*;
        out.push_str(match self { Unreadable => " unreadable", InvalidOrigins => " invalid", OriginsChanged => " changed", OriginsCapacity { .. } | Allocation => " room" })
    }
}
impl<T: Put> Put for Result<T, cunit_supply_inputs::Failure> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(failure) => failure.put(out) } } }
impl Put for carmy::StrategicAction {
    fn put(&self, out: &mut String) {
        match self {
            carmy::StrategicAction::Unreached => out.push_str(" unreached"),
            carmy::StrategicAction::Available(inputs) => { inputs.country_modifier.put(out); inputs.state_modifier.put(out); inputs.friendly_state_modifier.put(out) }
            carmy::StrategicAction::Withheld(failure) => { out.push_str(" !"); out.push_str(failure.reason()) }
        }
    }
}
impl Put for carmy_leader::Selected { fn put(&self, out: &mut String) { self.group_identity.put(out); self.leader.put(out); self.handle.put(out); self.block.put(out); self.training.put(out) } }
macro_rules! fields { ($($of:ty { $($name:ident)* })*) => { $(impl Put for $of { fn put(&self, out: &mut String) { $(self.$name.put(out);)* } })* } }
fields! {
    carmy::Row { id roster_owner logical_owner expeditionary_owner province template hit_points organisation orders_group reveal_skip theatre }
    carmy::IconInputsRow { division separate_counter alternate_template }
    carmy::DivisionSeed { pointer division country_ordinal primary_vtable secondary_vtable handle roster_owner logical_owner expeditionary_owner location standard_template strength organisation orders_group class stat_block ordinary_route alternate_route combat movement_numerator movement_target movement_source naval_transfer_membership retreat strategic_redeployment counter_attrition entrenchment entrenchment_cap counter_supply_status invalid_orders strength_factor model_number acclimatization map_entity exiled name_member supply_grace_maximum supply_grace_remaining manpower_values movement_priority withdrawal alternate_template separate_counter noncore_supply_bypass out_of_supply_days fuel air_supply theatre queued_actions experience route_head location_id }
    carmy::Camouflage { category }
    carmy::StatusRow { division maximum_hit_points maximum_organisation movement_organisation entrenchment entrenchment_cap supply_ratio supply_grace_maximum supply_grace_remaining attrition_value attrition_threshold attrition exercising has_order invalid_orders invalid_orders_reason strength_factor model_number camouflage weather_factor move_flags out_of_supply_days border_combat_stats supply supply_failure }
    carmy::RetreatBanRow { division owner bans }
    carmy::ModelInputsRow { division model_number camouflage exercising }
    carmy_leader::RetreatBans { leader ordinary alternate movement }
    carmy_leader::AttackStats { leader terrain fort river snow night movement_terrain }
    cunit_leader::Row { reference_type id character_type character_id category experience kind skill_status skill_valid skill_level skill_required_experience skill_category components owner captured visibility_choice template_visibility exile_country }
    cunit_leader::TraitRow { leader_id ordinal token_id definition_ordinal token_start token_len }
    cunit_leader::TimedTrait { token_id definition_ordinal remaining_days }
    corders_group::Root { pointer handle country }
    corders_group::PlanRow { group red green blue alpha primary_start primary_len fallback_start fallback_len name_start name_len }
    corders_group::CounterInputsRow { group withdrawing hq_distance leader_enroute_days border_war_presence invasion_source_distance hq_nearest_front }
    corders_group::MemberRow { group ordinal unit }
    corders_group::ChildRow { group ordinal child }
    cunit::MapCombatReference { combat kind }
    csub_unit_definition::DivisionMaxima { pointer organisation strength can_exfiltrate_from_coast }
    csub_unit_definition::Requirement { archetype amount }
    csub_unit_definition::AttackStats { panel suppression terrain river fort snow night movement_terrain movement fuel_rate air_defense }
    cland_combat::MovementCombatSide { land complete }
    cland_combat::Row { id province duration day attacker_start attacker_len defender_start defender_len }
    cland_combat::Source { pointer id sides attackers defenders provinces }
    cland_combat::ModifierContext { border_values }
    cland_combat::CountrySetsRow { combat indicator flags lens }
    ccombat_tactic::Row { country tactic_id token_len }
    ccombat_tactic::WeightRow { country tactic_id modifier_key metadata_flags metadata_gate country_factor_raw accumulator_raw accumulator_entry_present }
    cname_group_member::Inputs { kind order ordered programmatic custom group template }
    save_allocation_counters::AllocationCounters { debug_current_ref_id unit order_index front_index theatre_index theater_group_index military_deployment_line_index military_deployment_conveyor_index equipment_variant_index country_leader_index navy_id land_combat_id multiplayer_random_count }
    cunit_supply_inputs::Demand { count value }
    cunit_supply_inputs::Origin { province requested received }
    cunit_supply_inputs::Inputs { asked received from_state air_drops disruption division_demand airplane_demand ship_demand origins_len }
}

macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($value.put($out);)* $out.push('\n'); }} }

/// How long a name is that its caller keeps.
fn added(span: Result<Option<cname_group_member::Span>, &'static str>) -> usize { span.ok().flatten().map_or(0, |span| span.1) }
fn some<'a>(names: &'a [u8], span: Option<cname_group_member::Span>) -> Option<Text<'a>> { span.map(|span| Text(&names[span.0..span.0 + span.1])) }

// ---- memory with damage ----

/// The memory of `inner` in which some words have changed or are gone, always the same ones for a seed.
struct Damaged<'a> { inner: &'a Replayed, seed: u64, rate: u64, made: &'a HashMap<u64, u64>, reads: &'a Cell<u64> }
impl Damaged<'_> {
    fn read(&self, address: usize, to: &mut [u8]) -> bool {
        if !self.inner.copy(address, to) {
            if self.seed == 0 || address < 0x1_0000 || address >= 0x7fff_ffff_0000 { return false }
            if self.seed % 4 != 0 && !(address as u64 / 8..=(address + to.len() - 1) as u64 / 8).all(|word| self.made.contains_key(&word)) { return false }
            for (at, byte) in to.iter_mut().enumerate() { let mut one = [0]; *byte = if self.inner.copy(address + at, &mut one) { one[0] } else { 0 }; }
        }
        for word in address as u64 / 8..=(address + to.len() - 1) as u64 / 8 {
            let Some(value) = self.made.get(&word) else { continue };
            for (at, byte) in value.to_le_bytes().into_iter().enumerate() { if let Some(to) = (word as usize * 8 + at).checked_sub(address).and_then(|at| to.get_mut(at)) { *to = byte } }
        }
        true
    }
}

fn mixed(word: u64, seed: u64) -> u64 {
    let mut h = word ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

impl Memory for Damaged<'_> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        self.reads.set(self.reads.get() + 1);
        if to.is_empty() { return true }
        let (from, end) = (address as u64, (address as u64).wrapping_add(to.len() as u64));
        if end < from { return false }
        if self.seed == 0 { return self.inner.copy(address, to) }
        let mut changes = Vec::new();
        for word in from / 8..=(end - 1) / 8 {
            let h = mixed(word, self.seed);
            if self.seed % 4 == 0 || h % self.rate != 0 { continue }
            let (keep, set) = match (h >> 32) % 8 {
                0 | 1 => return false,
                2 => (0, 0),
                3 => (u64::MAX, 1 << ((h >> 40) % 64)),
                4 => (0, (h >> 40) & 0xff),
                5 => (0xffff_ffff, 0),
                6 => (u64::MAX, 1 << ((h >> 40) % 4 * 8)),
                _ => (!0xffff_ffff, 0xffff_ffff),
            };
            changes.push((word, keep, set));
        }
        if !self.read(address, to) { return false }
        for (word, keep, set) in changes {
            for (at, byte) in to.iter_mut().enumerate() {
                let place = from + at as u64;
                if place / 8 == word { let shift = place % 8 * 8; *byte = *byte & (keep >> shift) as u8 ^ (set >> shift) as u8; }
            }
        }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

// ---- commanders for armies that have none ----

/// Where the game state keeps the date.
const CURRENT_DATE: usize = 0x460;

/// Words of the memory, by their numbers.
fn commanders(memory: &Replayed, base: usize, state: usize, seed: u64) -> HashMap<u64, u64> {
    let mut made = HashMap::new();
    if seed % 2 != 0 { return made }
    let mut drawn = 0;
    let mut draw = |below: u64| { drawn += 1; mixed(drawn, seed) % below };
    fn put(made: &mut HashMap<u64, u64>, memory: &Replayed, at: usize, bytes: &[u8]) {
        for (nth, byte) in bytes.iter().enumerate() {
            let (word, place) = ((at + nth) as u64 / 8, (at + nth) % 8);
            let known = made.entry(word).or_insert_with(|| engine_native_memory::read::<u64>(memory, word as usize * 8).unwrap_or(0));
            *known = *known & !(0xff << (place * 8)) | u64::from(*byte) << (place * 8);
        }
    }
    fn put_list(made: &mut HashMap<u64, u64>, memory: &Replayed, room: &mut usize, at: usize, stride: usize, entries: &[Vec<u8>]) {
        put(made, memory, at, &(*room as u64).to_le_bytes());
        for half in [8, 12] { put(made, memory, at + half, &(entries.len() as u32).to_le_bytes()) }
        for entry in entries { put(made, memory, *room, entry); *room += stride }
        *room += 64;
    }
    let mut leaders = Vec::new();
    if let Ok(roster) = ccharacter::manager::Roster::read(memory, base, state) {
        for index in 0..roster.count() {
            let Ok((character, ..)) = roster.pointer(memory, index) else { continue };
            let leader = engine_native_memory::read::<u64>(memory, character + ccharacter::UNIT_LEADER).unwrap_or(0) as usize;
            if engine_native_memory::read::<u64>(memory, leader) == engine_sites::at(base, carmy_leader::VTABLE_RVA).map(|table| table as u64) { leaders.push(leader) }
        }
    }
    let mut roots = Vec::new();
    let Outcome::Rows { len } = corders_group::walk_roots(memory, base, &mut roots) else { return made };
    roots.truncate(len);
    if leaders.is_empty() { return made }
    // Lists lie where the game never has anything.
    let mut room = 0x7000_0000_0000_usize;
    let mut keys: Vec<u32> = vec![carmy_leader::CANNOT_RETREAT_WHILE_DEFENDING, carmy_leader::CANNOT_RETREAT_WHILE_ATTACKING, modifier_keys::ARMY_SPEED_FACTOR, modifier_keys::ARMY_ARMOR_SPEED_FACTOR,
        modifier_keys::OUT_OF_SUPPLY_FACTOR, modifier_keys::COMBAT_WIDTH_FACTOR, modifier_keys::RIVER_CROSSING_FACTOR, modifier_keys::SPECIAL_FORCES_OUT_OF_SUPPLY_FACTOR, modifier_keys::COMBAT_ENTRENCHMENT, 3, 900];
    keys.sort_unstable();
    for leader in leaders.iter().take(roots.len()) {
        for block in [carmy_leader::MOVEMENT_MODIFIER, carmy_leader::SEPARATE_HQ_MOVEMENT_MODIFIER] {
            let mut entries = Vec::new();
            for key in &keys { if draw(3) != 0 { entries.push([u64::from(*key).to_le_bytes(), (draw(200_001) as i64 - 100_000).to_le_bytes()].concat()) } }
            put_list(&mut made, memory, &mut room, leader + block + carmy_leader::MODIFIER_ACCUMULATOR, 16, &entries);
        }
        let terrain: Vec<Vec<u8>> = (0..draw(40)).map(|_| (0..5).flat_map(|_| (draw(1 << 40) as i64 - (1 << 39)).to_le_bytes()).collect()).collect();
        put_list(&mut made, memory, &mut room, leader + 0x248, 0x28, &terrain);
        for text in [0xc0, 0xe0, 0x100] {
            let len = draw(16) as usize;
            put(&mut made, memory, leader + text, &b"GFX_portrait_12"[..len]);
            put(&mut made, memory, leader + text + len, &[0]);
            put(&mut made, memory, leader + text + 16, &[len as u64, 15].map(u64::to_le_bytes).concat());
        }
        for at in (0xfb8..0x1038).step_by(8).chain([0x268, 0x270, 0x278]) { put(&mut made, memory, leader + at, &draw(1 << 40).to_le_bytes()) }
    }
    let mut seeds: Vec<DivisionSeed> = Vec::new();
    let _ = carmy::walk_with(memory, base, state, &mut vec![carmy::Row::default(); 30_000], |pointer, row| seeds.push(DivisionSeed { pointer, division: row.id, ..Default::default() }));
    carmy::capture_division_seeds(memory, &mut seeds);
    for (nth, root) in roots.iter().enumerate() {
        let leader = if draw(8) == 0 { 0 } else { leaders[nth * 5 % leaders.len().min(roots.len())] };
        put(&mut made, memory, root.pointer + corders_group::LEADER, &(leader as u64).to_le_bytes());
        put(&mut made, memory, root.pointer + corders_group::TRAINING, &[(draw(3) == 0) as u8]);
        let mine: Vec<usize> = seeds.iter().filter(|seed| seed.orders_group == Some(root.pointer)).map(|seed| seed.pointer).collect();
        if !mine.is_empty() && draw(4) != 0 {
            let carrier = mine[draw(mine.len() as u64) as usize];
            put(&mut made, memory, root.pointer + corders_group::HQ_PROVIDER, &((carrier + corders_group_member::HOST_OFFSET) as u64).to_le_bytes());
        }
        if seed % 8 == 0 && mine.len() > 1 {
            let member = |pointer: &usize| (pointer + corders_group_member::HOST_OFFSET).to_le_bytes().to_vec();
            let half = 1 + draw(mine.len() as u64 - 1) as usize;
            let mut found = Vec::new();
            for members in [&mine[..half], &mine[half..]] {
                let order = room;
                room += 0x1000;
                put(&mut made, memory, order, &(engine_sites::at(base, corder_instance::VTABLE_RVA).unwrap_or(0) as u64).to_le_bytes());
                put(&mut made, memory, order + corder_instance::OWNER, &(root.pointer as u64).to_le_bytes());
                put_list(&mut made, memory, &mut room, order + corder_instance::ASSIGNED_MEMBER_DATA, 8, &members.iter().map(member).collect::<Vec<_>>());
                found.push((order as u64).to_le_bytes().to_vec());
            }
            put_list(&mut made, memory, &mut room, root.pointer + corders_group::PRIMARY_ORDER_DATA, 8, &found);
        }
        for pointer in mine { if seed % 16 != 4 || draw(200) != 0 { put(&mut made, memory, pointer + corders_group_member::HOST_OFFSET + corders_group_member::ORDER_CACHE_DIRTY, &[1]) } }
    }
    // Leaders on their way, and headquarters that still have to form.
    let table = |rva| (engine_sites::at(base, rva).unwrap_or(0) as u64).to_le_bytes();
    let now = engine_native_memory::read::<i32>(memory, state + CURRENT_DATE + 8).unwrap_or(0);
    put(&mut made, memory, state + CURRENT_DATE, &table(cgame_date_layout::VTABLE_RVA));
    put(&mut made, memory, state + CURRENT_DATE + 8, &now.to_le_bytes());
    for leader in leaders.iter().take(roots.len()) {
        put(&mut made, memory, leader + 0xe84, &(draw(3) as i32).to_le_bytes());
        put(&mut made, memory, leader + 0xea0, &table(cgame_date_layout::VTABLE_RVA));
        put(&mut made, memory, leader + 0xea8, &(now + draw(400) as i32 - 50).to_le_bytes());
        let formation = if draw(4) == 0 { 0 } else { roots[draw(roots.len() as u64) as usize].handle };
        put(&mut made, memory, leader + carmy_leader::FORMATION_REFERENCE, &formation.to_le_bytes());
    }
    let templates: Vec<usize> = seeds.iter().filter_map(|seed| seed.standard_template).filter(|template| *template != 0).collect();
    for root in &roots {
        let template = templates[draw(templates.len() as u64) as usize];
        let handle = engine_native_memory::read::<u64>(memory, template + 8).unwrap_or(0);
        put(&mut made, memory, template + 0x190, &(draw(20_000) as i32).to_le_bytes());
        put(&mut made, memory, root.pointer + 0x190, &handle.to_le_bytes());
        put(&mut made, memory, root.pointer + 0x19a, &[draw(2) as u8]);
    }
    for (rva, value) in [(0x033e_1fb8, 14_i32), (0x033e_2024, 3)] { put(&mut made, memory, engine_sites::at(base, engine_sites::Rva(rva)).unwrap_or(0), &value.to_le_bytes()) }
    for (rva, value) in [(0x033e_22a8, 1_000_000_000_i64), (0x033e_2338, 50_000 + 25_000 * (seed % 5) as i64)] { put(&mut made, memory, engine_sites::at(base, engine_sites::Rva(rva)).unwrap_or(0), &value.to_le_bytes()) }
    // Some divisions move, withdraw, are in exile, short of supply or badly organised.
    for division in &seeds {
        let pointer = division.pointer;
        if draw(3) != 0 { continue }
        for (at, below) in [(0x2e, 2), (0x24c, 2), (0x24d, 3), (0x24e, 2), (0x2ae, 2), (0x2af, 4), (0x630, 3)] { let byte = draw(below); put(&mut made, memory, pointer + at, &[(byte == 1) as u8]) }
        for (at, below) in [(0x248, 9), (0x2a8, 12), (0x2cc, 5), (0x498, 40), (0x4b0, 700), (0x80, 50), (0x90, 60), (0xa0, 70)] { let value = draw(below) as i32 - 1; put(&mut made, memory, pointer + at, &value.to_le_bytes()) }
        for (at, below) in [(0x38, 80_000), (0x40, 200_000), (0x50, 70_000), (0x58, 90_000), (0x78, 60_000), (0x88, 50_000), (0x98, 40_000), (0xa8, 30_000), (0xb0, 20_000), (0x240, 400_000), (0x428, 9_000_000), (0x430, 90_000_000), (0x438, 2_000), (0x458, 900_000), (0x600, 9_000), (0x620, 7_000)] { let value = draw(below) as i64 - below as i64 / 8; put(&mut made, memory, pointer + at, &value.to_le_bytes()) }
        for at in [0x200, 0x220] {
            let near = draw(9_000) as u32 + 1;
            let way: Vec<Vec<u8>> = (0..draw(6)).map(|_| (near + draw(40) as u32).to_le_bytes().to_vec()).collect();
            if way.is_empty() { put(&mut made, memory, pointer + at, &[0; 16]) } else { put_list(&mut made, memory, &mut room, pointer + at, 4, &way) }
        }
    }
    let mut battles = Vec::new();
    cland_combat::walk_with(memory, base, state, &mut Vec::new(), &mut Vec::new(), &mut Vec::new(), |source| battles.push(source));
    for battle in &battles {
        for at in [0x40, 0x44] { put(&mut made, memory, battle.pointer + at, &(draw(3_000) as i32 - 5).to_le_bytes()) }
        put(&mut made, memory, battle.pointer + 0x98, &draw(1 << 40).to_le_bytes());
        for at in [0xb0, 0xb8, 0xc0] { put(&mut made, memory, battle.pointer + at, &(draw(400_000) as i64 - 90_000).to_le_bytes()) }
        for side in battle.sides { put(&mut made, memory, side + 8, &(draw(1 << 32) as u32).to_le_bytes()) }
    }
    let rule = |rva| engine_sites::at(base, rva).unwrap_or(0);
    let steps: Vec<Vec<u8>> = [10_000_i64, 30_000, 75_000, 90_000].map(|step| step.to_le_bytes().to_vec()).to_vec();
    put_list(&mut made, memory, &mut room, rule(carmy::EXPERIENCE_THRESHOLDS_RVA), 8, &steps);
    put(&mut made, memory, rule(carmy::EXERCISE_MAXIMUM_LEVEL_RVA), &(draw(4) as i32).to_le_bytes());
    put(&mut made, memory, rule(carmy::EXERCISE_MINIMUM_STRENGTH_RVA), &50_000_i64.to_le_bytes());
    for battle in battles.iter().filter(|_| draw(2) == 0) {
        let sets = battle.sides.map(|side| engine_native_memory::read::<u64>(memory, side + engine_native::cland_combatant::COUNTRIES).unwrap_or(0));
        for (side, set) in battle.sides.into_iter().zip([sets[1], sets[0]]) { put(&mut made, memory, side + engine_native::cland_combatant::COUNTRIES, &set.to_le_bytes()) }
    }
    let climate = |pointer: usize| engine_native::carmy::ACCLIMATIZATION + pointer;
    let mut climates: Vec<u64> = Vec::new();
    for division in &seeds {
        climates.extend(engine_native_memory::read::<u64>(memory, climate(division.pointer) + acclimatization_data::ACTIVE));
        let Some(entries) = Array::read(memory, climate(division.pointer) + acclimatization_data::DATA, acclimatization_entry::STRIDE) else { continue };
        climates.extend((0..entries.count).filter_map(|nth| engine_native_memory::read::<u64>(memory, entries.element(nth, acclimatization_entry::STRIDE)?)));
    }
    climates.retain(|climate| *climate != 0);
    climates.sort_unstable();
    climates.dedup();
    for division in &seeds {
        if !battles.is_empty() && draw(4) == 0 {
            let those: Vec<Vec<u8>> = (0..1 + draw(4)).map(|_| (battles[draw(battles.len() as u64) as usize].pointer as u64).to_le_bytes().to_vec()).collect();
            put_list(&mut made, memory, &mut room, division.pointer + cunit::COMBAT_REFERENCE_DATA, 8, &those);
        }
        if !climates.is_empty() && draw(4) == 0 {
            let mut one = || climates[draw(climates.len() as u64) as usize].to_le_bytes();
            let (active, used) = (one(), [one(), one()]);
            let entries: Vec<Vec<u8>> = used.map(|category| [category, (draw(16_000_000) as i64).to_le_bytes()].concat()).to_vec();
            put_list(&mut made, memory, &mut room, climate(division.pointer) + acclimatization_data::DATA, acclimatization_entry::STRIDE, &entries);
            put(&mut made, memory, climate(division.pointer) + acclimatization_data::ACTIVE, &active);
        }
    }
    let flags = engine_sites::at(base, engine_native::modifier_definition::TRADE_FEATURE_FLAGS_RVA).unwrap_or(0);
    let known = engine_native_memory::read::<u32>(memory, flags).unwrap_or(0);
    put(&mut made, memory, flags, &(if seed % 8 == 6 { known & !(1 << 17) } else { known | 1 << 17 }).to_le_bytes());
    made
}

// ---- one hour ----

fn hour<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, out: &mut String) -> Vec<DivisionSeed> {
    let seeds = divisions(memory, base, state, out);
    names(memory, base, &seeds, out);
    status(memory, base, state, &seeds, out);
    movement(memory, base, state, &seeds, out);
    let mut leaders = orders(memory, base, state, &seeds, out);
    leaders.extend(seeds.iter().filter_map(|seed| seed.selected?.leader?.ok()).filter(|leader| *leader != 0));
    if let Ok(roster) = ccharacter::manager::Roster::read(memory, base, state) {
        for index in (0..roster.count()).filter(|index| index % 7 == (hour % 7) as u32) {
            let Ok((character, ..)) = roster.pointer(memory, index) else { continue };
            leaders.extend(engine_native_memory::read::<u64>(memory, character.wrapping_add(ccharacter::UNIT_LEADER)).map(|leader| leader as usize).filter(|leader| *leader != 0));
        }
    }
    leaders.sort_unstable();
    leaders.dedup();
    for leader in leaders { commander(memory, base, leader, out) }
    battles(memory, base, state, out);
    units(memory, base, &seeds, out);
    nations(memory, base, state, out);
    seeds
}

// ---- what earlier hours leave behind ----

struct Marks<'a> { pass: u64, reads: &'a Cell<u64>, begun: Cell<u64> }
impl Marks<'_> {
    fn changed(&self, object: usize, behind: bool, rarity: u64) -> u64 {
        let now = self.pass * 2 + u64::from(behind);
        (1..=now).rev().find(|time| mixed(object as u64, time + 1000) % rarity == 0).unwrap_or(0)
    }
    fn has_read(&self) -> bool { self.reads.get() != self.begun.get() }
}
impl corders_group_member::MembershipSignals for Marks<'_> {
    fn available(&self) -> bool { true }
    fn quiet(&self) -> Option<(u64, u64)> {
        let mark = self.changed(0, self.has_read(), 4);
        self.begun.set(self.reads.get());
        (self.pass % 5 != 3).then_some((9, mark))
    }
    fn group(&self, receiver: usize, slot: usize) -> Option<((u64, u64), usize)> {
        (mixed(receiver as u64, 3) % 16 != 0).then(|| ((1, self.changed(receiver, self.has_read(), 12)), slot))
    }
}

struct Kept { parts: [carmy::StatusPart; 2], groups: HashMap<usize, (u64, carmy_leader::GroupFields)>, leaders: HashMap<usize, (u64, u64)> }
struct Carry<'a> { marks: &'a Marks<'a>, kept: &'a mut Kept }
impl carmy_leader::SelectionCarry for Carry<'_> {
    fn leader(&mut self, leader: usize) -> Option<u64> { self.kept.leaders.get(&leader).filter(|held| held.0 == self.marks.changed(leader, false, 6)).map(|held| held.1) }
    fn group(&mut self, group: usize) -> Option<carmy_leader::GroupFields> { self.kept.groups.get(&group).filter(|held| held.0 == self.marks.changed(group, false, 7)).map(|held| held.1) }
    fn group_read(&mut self, group: usize, fields: carmy_leader::GroupFields) { self.kept.groups.insert(group, (self.marks.changed(group, false, 7), fields)); }
}

fn kept<M: Memory>(memory: &M, base: usize, state: usize, seeds: &[DivisionSeed], marks: &Marks, kept: &mut Kept, out: &mut String) {
    let mut seeds: Vec<DivisionSeed> = seeds.iter().map(|seed| DivisionSeed { selected: None, ..*seed }).collect();
    let _ = carmy_leader::capture_selections(memory, base, &mut seeds, &mut Carry { marks, kept: &mut *kept }).map(|counts| line!(out, "kept selections", [counts.groups, counts.carried_groups, counts.leaders, counts.carried]));
    for seed in &seeds { line!(out, "kept selected", seed.selected) }
    for selected in seeds.iter().filter_map(|seed| seed.selected) {
        if let (Some(Ok(leader)), Some(handle)) = (selected.leader, selected.handle) { kept.leaders.insert(leader, (marks.changed(leader, false, 6), handle)); }
    }
    let source = Outcome::Rows { len: seeds.len() };
    let mut packet = carmy::StatusPacket::vacant();
    packet.prepare_holding(memory, base, state, &seeds, source, &[], &[]);
    let units = packet.prepared_units();
    let half = units.min(seeds.len() / 2);
    for (part, range) in kept.parts.iter_mut().zip([0..half, half..units]) {
        part.range = range;
        part.capture_signaled(memory, base, state, &seeds, &packet, marks);
    }
    let end = packet.stitch_status_parts(&kept.parts);
    line!(out, "kept status", end);
    let mut rows = vec![carmy::StatusRow::default(); seeds.len()];
    if let Outcome::Rows { len } = packet.project(&mut rows) { for row in &rows[..len] { line!(out, "kept order", row.division, row.has_order) } }
}

// ---- divisions ----

fn divisions<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) -> Vec<DivisionSeed> {
    let (mut rows, mut met) = (vec![carmy::Row::default(); 30_000], Vec::new());
    let end = carmy::walk_with(memory, base, state, &mut rows, |pointer, row| met.push((pointer, *row)));
    line!(out, "divisions", end);
    for (pointer, row) in &met { line!(out, "division", *pointer, *row) }
    let mut seeds: Vec<DivisionSeed> = met.iter().map(|(pointer, row)| DivisionSeed { pointer: *pointer, division: row.id, ..Default::default() }).collect();
    carmy::capture_division_seeds(memory, &mut seeds);
    for seed in &seeds { line!(out, "seed", *seed) }
    let _ = carmy_leader::capture_selections(memory, base, &mut seeds, &mut carmy_leader::Fresh).map(|counts| line!(out, "selections", [counts.groups, counts.carried_groups, counts.leaders, counts.carried]));
    for seed in &seeds { line!(out, "selected", seed.pointer, seed.selected) }
    let mut movers: Vec<DivisionSeed> = seeds.iter().map(|seed| DivisionSeed { movement_numerator: None, location: None, ..*seed }).collect();
    carmy::capture_division_movers(memory, &mut movers);
    for seed in &movers { line!(out, "mover", *seed) }

    let (mut registry, mut memo, mut digging) = (HeaderResolver::default(), carmy_leader::LeaderMemo::vacant(), carmy::DigInMemo::vacant());
    let (mut keys, mut templates) = (Vec::new(), Vec::new());
    for ((pointer, row), seed) in met.iter().zip(&seeds) {
        let pointer = *pointer;
        let source = DivisionSource { pointer, division: row.id, template: row.template, country: row.roster_owner };
        line!(out, "icon", carmy::read_icon_inputs(memory, base, source, None), carmy::read_icon_inputs(memory, base, source, Some(seed)));
        line!(out, "pending", carmy::pending_template(memory, base, pointer));
        line!(out, "commander", carmy_leader::movement_accumulator(memory, base, pointer), carmy_leader::movement_accumulator_seeded(memory, base, seed));
        let mut bare = *seed;
        bare.selected = None;
        line!(out, "block", carmy_leader::movement_block_prepared(memory, base, seed, &mut memo, None), carmy_leader::movement_block_prepared(memory, base, &bare, &mut memo, None));
        line!(out, "hq", carmy_leader::separate_hq_order(memory, base, pointer));
        line!(out, "dig in", carmy::counter_dig_in_factor(memory, base, seed), carmy::counter_dig_in_selection_with(memory, base, seed, &mut digging, |root| carmy::commander_entrenchment(memory, base, root)));
        line!(out, "identity", cunit::counter_identity(memory, base, pointer, &mut registry), cunit::read_withdrawal(memory, pointer), carmy::movement_attacking(memory, base, state, pointer));
        line!(out, "place", carmy::movement_definition(memory, base, seed.location.unwrap_or(0)), carmy::movement_destination_controller(memory, seed.location.unwrap_or(0)));
        if let Some(route) = seed.ordinary_route.and_then(|header| Array::from_header(header, 4)) { line!(out, "route", carmy::movement_route_province(memory, base, state, route, 0)) }
        if let Some(template) = seed.standard_template && !templates.contains(&template) {
            templates.push(template);
            keys.truncate(1);
            line!(out, "template", template, carmy::movement_priority_unit(memory, base, template), carmy::movement_speed_keys(memory, base, template, &mut keys));
            line!(out, "keys", keys.clone());
        }
    }
    let provinces = carmy::movement_province_array(memory, state);
    line!(out, "provinces", provinces);
    if let Ok(provinces) = provinces { for id in [0, 1, 2, 500, 13_000, 1_000_000] { line!(out, "destination", carmy::movement_route_destination(memory, base, provinces, id)) } }
    line!(out, "counters", save_allocation_counters::read_counters(memory, base, state));
    seeds
}

fn names<M: Memory>(memory: &M, base: usize, seeds: &[DivisionSeed], out: &mut String) {
    let (mut groups, mut used, mut required, mut bytes) = (cname_group_member::GroupKeys::try_with_capacity(65_536, 65_536).unwrap(), 0, 0, Vec::new());
    for seed in seeds {
        let Some(pointer) = seed.name_member.filter(|pointer| *pointer != 0) else { continue };
        let member = cname_group_member::member(memory, pointer);
        line!(out, "name", cname_group_member::order(memory, base, pointer), cname_group_member::custom(memory, base, pointer).map(|custom| ((custom.0, custom.1), custom.2, custom.3)));
        let cached = cname_group_member::cached_name_growing(memory, base, pointer, &mut bytes, &mut used, &mut required);
        line!(out, "cached", cached.map(|span| some(&bytes, span)));
        used += added(cached);
        let Ok(member) = member else { line!(out, "member", member.map(|_| 0u8)); continue };
        line!(out, "group", cname_group_member::operative_group_is_null(memory, base, pointer, &member));
        let cached = cname_group_member::cached_name_from_member(memory, base, &member, &mut bytes, &mut used, &mut required);
        line!(out, "again", cached.map(|span| some(&bytes, span)));
        used += added(cached);
        match cname_group_member::inputs_growing(memory, base, pointer, &member, &mut groups, &mut bytes, &mut used, &mut required) {
            Ok(cname_group_member::Naming::Row(row)) => {
                line!(out, "inputs", row, cname_group_member::custom_copied(&row), some(&bytes, Some(row.custom)), some(&bytes, Some(row.group)));
                used += row.custom.1;
                let found = cname_group_member::template_group_growing(memory, base, row.template, &mut groups, &mut bytes, &mut used, &mut required);
                line!(out, "of template", found.map(|found| found.flatten()));
            }
            Ok(_) => line!(out, "inputs do not fit"),
            Err(why) => line!(out, "inputs", Err::<u8, _>(why)),
        }
    }
    line!(out, "names", used);
}

// ---- their state ----

fn status<M: Memory>(memory: &M, base: usize, state: usize, seeds: &[DivisionSeed], out: &mut String) {
    let source = Outcome::Rows { len: seeds.len() };
    let experience: Vec<Option<i64>> = seeds.iter().enumerate().map(|(nth, seed)| seed.experience.filter(|_| nth % 2 == 0)).collect();
    let mut packet = carmy::StatusPacket::vacant();
    packet.prepare_holding(memory, base, state, seeds, source, &[], &experience);
    let (units, half) = (packet.prepared_units(), packet.prepared_units() / 2);
    let mut parts = [carmy::StatusPart::vacant(), carmy::StatusPart::vacant()];
    for (part, range) in parts.iter_mut().zip([0..half, half..units]) {
        part.range = range;
        part.capture(memory, base, state, seeds, &packet);
    }
    let end = packet.stitch_status_parts(&parts);
    match end { Outcome::Rows { .. } => line!(out, "status", end, parts.iter().map(|part| part.organisation_refused).sum::<u64>()), _ => line!(out, "status", end) }
    let demanded: Vec<u64> = seeds.iter().map(|seed| seed.division).step_by(41).collect();
    if let Outcome::Rows { .. } = end { line!(out, "border", packet.capture_border_stats(memory, base, demanded.iter().copied())) }
    let mut rows = vec![carmy::StatusRow::default(); seeds.len()];
    if let Outcome::Rows { len } = packet.project(&mut rows) {
        for row in &rows[..len] { line!(out, "state", *row); if let Some(origins) = packet.supply_origins(row) { line!(out, "origins", origins.to_vec()) } }
        for index in 0..len { line!(out, "maxima", packet.unit_maxima(index)) }
    }
    let mut whole = carmy::StatusPacket::vacant();
    line!(out, "whole", whole.capture_holding(memory, base, state, seeds, source, &[], &[]));

    for asked in 0..3 {
        let mut bans = vec![carmy::RetreatBanRow::default(); seeds.len()];
        let end = packet.retreat_bans(memory, base, seeds, source, &|owner| if asked == 0 && owner == 4 { Err("nobody knows") } else { Ok((asked == 1 || owner % 5 != 0).then_some(owner)) }, &mut bans, &mut |_| None);
        match end { Outcome::Truncated { unread_rows, .. } => line!(out, "bans unknown", unread_rows), _ => line!(out, "bans", end) }
        if let Outcome::Rows { len } = end { for row in &bans[..len] { line!(out, "ban", *row) } }
        if !matches!(end, Outcome::Rows { .. }) { continue }
        for held in packet.commander_bans() { line!(out, "held", held) }
        for (nth, seed) in seeds.iter().enumerate() { line!(out, "terms", [0, 1, 2].map(|block| packet.commander_movement_at(nth, seed.division, block))) }
    }

    let mut models = vec![carmy::ModelInputsRow::default(); seeds.len()];
    let report = carmy::StatusPacket::vacant().capture_model_inputs(memory, base, state, seeds, source, &mut models);
    line!(out, "models", report.outcome, report.training);
    if let Outcome::Rows { len } = report.outcome { for row in &models[..len] { line!(out, "model", *row) } }

    let mut captured = vec![Default::default(); seeds.len()];
    let mut origins = Vec::new();
    cunit_supply_inputs::capture_units(memory, |nth| seeds[nth].pointer, &mut captured, &mut origins);
    for unit in &captured {
        let len = unit.inputs.ok().and_then(|inputs| inputs.origins_len.ok()).unwrap_or(0);
        line!(out, "supply", unit.inputs, origins[unit.origins_start..unit.origins_start + len].to_vec());
    }
    for seed in seeds.iter().step_by(7) {
        origins.clear();
        line!(out, "supplied", cunit_supply_inputs::capture_buffer(memory, seed.pointer, Buffer::Growing(&mut origins)), cunit_supply_inputs::origin_demand(memory, seed.pointer));
    }
}

fn movement<M: Memory>(memory: &M, base: usize, state: usize, seeds: &[DivisionSeed], out: &mut String) {
    let mut geometry = cprovince::GeometryPacket::vacant();
    line!(out, "geometry", geometry.begin(memory, base, state));
    let mut packet = carmy::MovementPacket::vacant();
    packet.reserve(seeds.len(), 300_000).unwrap();
    packet.reserve_combat_references(100_000).unwrap();
    let source = Outcome::Rows { len: seeds.len() };
    let end = carmy::capture_movement_inputs_with_combat_references(memory, base, state, seeds, source, &mut geometry, &mut packet, Some(1));
    line!(out, "movements", end.outcome);
    let (mut rows, mut paths) = (vec![carmy::MovementRow::default(); seeds.len()], vec![0; 300_000]);
    if let Outcome::Rows { len } = carmy::project_movement(&packet, &mut rows, &mut paths).outcome {
        for r in &rows[..len] {
            line!(out, "movement", r.division, r.source, r.target, r.numerator, r.retreat, r.strategic_redeployment, r.strategic_action, r.naval_transfer, r.combat_count, r.combat_role, r.combat_province, r.map_entity,
                paths[r.path_start..r.path_start + r.path_len].to_vec(), paths[r.alternate_start..r.alternate_start + r.alternate_len].to_vec(), r.withdrawal, r.movement_priority, r.base_speed, r.fuel, r.queued_actions);
            match r.combat_references_failure { Some(why) => line!(out, "in battles", Err::<u8, _>(why)), None => line!(out, "in battles", packet.combat_references(r).map(|found| found.to_vec())) }
        }
    }

    let (mut combats, mut registry) = (cunit::FirstCombatMemo::try_new(4096).unwrap(), HeaderResolver::default());
    combats.clear();
    let provinces = carmy::movement_province_array(memory, state);
    let Ok(provinces) = provinces else { return };
    for seed in seeds {
        line!(out, "registered", cunit::registered_province(memory, base, provinces, seed.location.unwrap_or(0)));
        let mut references = Vec::new();
        let mut capture = cunit::CombatReferencesCapture::new_buffer(Buffer::Growing(&mut references));
        let motion = cunit::read_map_motion_observed(memory, base, state, provinces, seed.pointer, seed.roster_owner.unwrap_or(0), &mut combats, &mut registry, &mut capture);
        let Ok(motion) = motion else { line!(out, "motion", motion.map(|_| 0u8)); continue };
        let count = capture.result();
        references.truncate(count.unwrap_or(0));
        let mut paths = vec![0; motion.required_paths()];
        let copied = motion.copy_paths(memory, &mut paths);
        line!(out, "motion", motion.target, motion.combat_role, motion.combat_province, motion.combat_count, motion.attacking, motion.ordinary, motion.alternate);
        line!(out, "motion in", count.map(|_| references), copied.map(|_| paths));
    }
}

// ---- orders ----

fn orders<M: Memory>(memory: &M, base: usize, state: usize, seeds: &[DivisionSeed], out: &mut String) -> Vec<usize> {
    let mut roots = Vec::new();
    let end = corders_group::walk_roots(memory, base, &mut roots);
    line!(out, "roots", end);
    let Outcome::Rows { len } = end else { return Vec::new() };
    let roots = &roots[..len];
    for root in roots { line!(out, "root", *root, corders_group::plan_pointer_handle(memory, base, root.pointer)) }

    let (mut groups, mut members, mut children, mut scratch) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = corders_group::walk_order_of_battle_buffers(memory, base, roots, &mut corders_group::OrderOfBattleStorage {
        groups: Buffer::Growing(&mut groups), members: Buffer::Growing(&mut members), children: Buffer::Growing(&mut children), roster_scratch: Buffer::Growing(&mut scratch),
    });
    match walk.groups { Outcome::Unavailable { .. } if walk.groups == walk.members && walk.groups == walk.children => line!(out, "order of battle", walk.groups), _ => line!(out, "order of battle", walk.groups, walk.members, walk.children) }
    if let (Outcome::Rows { len }, Outcome::Rows { len: units }, Outcome::Rows { len: below }) = (walk.groups, walk.members, walk.children) {
        let mut names = Vec::new();
        for r in &groups[..len] {
            line!(out, "group", r.handle, r.country, r.is_army_group, r.motorization_level, r.theatre, r.theatre_ordinal, r.theater_group, r.parent, r.leader, r.hq_provider, r.pointer);
            let (mut used, mut required) = (0, 0);
            line!(out, "group name", corders_group::copy_name_buffer(memory, r.pointer, Buffer::Growing(&mut names), &mut used, &mut required).map(|(start, len)| Text(&names[start..start + len])));
        }
        for row in &members[..units] { line!(out, "in group", *row) }
        for row in &children[..below] { line!(out, "below", *row) }
        let mut theatres: Vec<(usize, u64)> = seeds.iter().filter_map(|seed| seed.theatre).filter(|theatre| *theatre != 0).map(|theatre| (theatre, engine_native_memory::read::<u64>(memory, theatre + 8).unwrap_or(0))).collect();
        theatres.sort_unstable();
        theatres.dedup();
        for (theatre, handle) in theatres { for handle in [handle, 1] { line!(out, "theatre", theatre, corders_group::captured_theatre_rosters(&groups[..len], &scratch, theatre, handle)) } }
    }

    let mut counters = vec![corders_group::CounterInputsRow::default(); len];
    let end = corders_group::walk_counter_inputs_in_state(memory, base, state, roots, end, &mut counters);
    line!(out, "group counters", end);
    if let Outcome::Rows { len } = end { for row in &counters[..len] { line!(out, "counter", *row) } }

    let (mut listed, mut geometry, mut again, mut visits, mut lists) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), corder_instance::SuccessorLists::default());
    let census = corder_instance::walk_listing_successors(memory, base, &mut listed, &mut geometry, &mut again, &mut visits, &mut lists);
    line!(out, "orders", census.outcome);
    let (mut plans, mut numbers, mut names) = (vec![corders_group::PlanRow::default(); len], Vec::new(), Vec::new());
    let walk = corders_group::walk_plans(memory, base, roots, Outcome::Rows { len }, &visits, census.outcome, &mut plans, &mut numbers, &mut names);
    line!(out, "plans", walk.outcome);
    if let Outcome::Rows { len } = walk.outcome {
        line!(out, "plan lists", numbers[..walk.orders].to_vec(), Text(&names[..walk.names]));
        for row in &plans[..len] { line!(out, "plan", *row) }
    }

    let (mut sources, mut portraits) = (Vec::new(), Vec::new());
    let walk = cunit_leader::walk_hq_portraits(memory, base, roots, &mut sources, &mut portraits);
    line!(out, "portraits", walk.outcome, walk.sources);
    if let Outcome::Rows { len } = walk.outcome { for r in &portraits[..len] { line!(out, "portrait", r.leader, r.character, Text(r.strings[0].as_bytes()), Text(r.strings[1].as_bytes()), Text(r.strings[2].as_bytes())) } }
    let Outcome::Rows { len } = walk.sources else { return Vec::new() };
    let sources = &sources[..len];
    for source in sources { line!(out, "portrait of", *source) }
    let (mut paths, mut memo) = (Vec::new(), cunit_leader::PortraitTagMemo::default());
    let mut end = cunit_leader::walk_portrait_paths_memo(memory, base, state, sources, &mut paths, &mut memo);
    if memo.grow().is_ok() { end = cunit_leader::walk_portrait_paths_memo(memory, base, state, sources, &mut paths, &mut memo) }
    line!(out, "portrait paths", end);
    if let Outcome::Rows { len } = end { for r in &paths[..len] { line!(out, "portrait path", r.leader, r.country, r.tag_reference, Text(r.tag.as_bytes())) } }
    sources.iter().map(|source| source.1).filter(|pointer| *pointer != 0).collect()
}

// ---- commanders ----

fn commander<M: Memory>(memory: &M, base: usize, pointer: usize, out: &mut String) {
    let character = engine_native_memory::read::<u32>(memory, pointer.wrapping_add(cunit_leader::CHARACTER_ID)).unwrap_or(0);
    let identity = cunit_leader::identity(memory, base, pointer);
    line!(out, "leader", pointer, identity, cunit_leader::handle(memory, base, pointer), cunit_leader::read(memory, base, pointer, character), cunit_leader::read(memory, base, pointer, character ^ 1));
    let mut bytes = Vec::new();
    let text = cunit_leader::read_text_into(memory, pointer, &mut bytes, 0);
    line!(out, "text", text.map(|text| (Text(&bytes[..text.name_len]), Text(&bytes[text.name_len..text.name_len + text.token_len]))));
    let (mut used, mut required) = (0, 0);
    let mut name = Vec::new();
    let found = cunit_leader::read_name_buffer(memory, pointer, Buffer::Growing(&mut name), &mut used, &mut required);
    line!(out, "called", found.map(|span| some(&name, span)));
    let (mut used, mut required) = (0, 0);
    let mut name = Vec::new();
    let found = cunit_leader::read_codename_into(memory, base, pointer, &mut name, 0, &mut used, &mut required);
    line!(out, "codename", found.map(|row| (row, some(&name, Some(row.custom)), some(&name, Some(row.group)))));
    let (kind, id) = identity.map_or((0, 7), |(kind, _, id)| (kind, id));
    let (mut rows, mut bytes) = (Vec::new(), Vec::new());
    let walk = cunit_leader::walk_traits(memory, base, pointer, id, Buffer::Growing(&mut rows), Buffer::Growing(&mut bytes));
    line!(out, "traits", walk.outcome);
    if let Outcome::Rows { len } = walk.outcome { for r in &rows[..len] { line!(out, "trait", *r, Text(&bytes[r.token_start..r.token_start + r.token_len])) } }
    for (tag, factors) in [("progress", false), ("factors", true)] {
        let mut met = Vec::new();
        let visit = |token, definition, value| met.push((token, definition, value));
        let count = if factors { cunit_leader::visit_trait_factors(memory, base, pointer, visit) } else { cunit_leader::visit_trait_progress(memory, base, pointer, visit) };
        line!(out, tag, count, met);
    }
    if let Some(list) = Array::read(memory, pointer.wrapping_add(cunit_leader::TIMED_TRAIT_DATA), cunit_leader::TIMED_TRAIT_STRIDE) {
        let mut met = Vec::new();
        let read = cunit_leader::read_timed_traits(memory, base, list, |timed| met.push(timed));
        line!(out, "timed", read, met);
    }
    for category in 0..3 { line!(out, "formation", cunit_leader::read_formation_reference(memory, pointer, kind, category), cunit_leader::read_deployment_command_power(memory, pointer, kind, category)) }
    line!(out, "attack", carmy_leader::attack_stats(memory, base, pointer));
}

// ---- battles ----

fn battles<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut participants, mut pointers, mut met) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = cland_combat::walk_members(memory, base, state, &mut rows, &mut participants, &mut pointers, |source, members| {
        met.push((source, members.pointers.to_vec(), members.handles.to_vec(), members.attackers))
    });
    line!(out, "battles", walk.outcome);
    if let Outcome::Rows { len } = walk.outcome { for row in &rows[..len] { line!(out, "battle", *row) } line!(out, "fighting", participants[..walk.participants_len].to_vec()) }
    let (mut rows, mut participants, mut classes, mut count) = (Vec::new(), Vec::new(), Vec::new(), 0usize);
    let walk = cland_combat::walk_with(memory, base, state, &mut rows, &mut participants, &mut classes, |_| count += 1);
    line!(out, "battles again", walk.outcome, count);
    if let Outcome::Rows { len } = walk.outcome { for row in &rows[..len] { line!(out, "battle", *row) } line!(out, "classes", participants[..walk.participants_len].to_vec(), classes[..walk.participants_len].to_vec()) }
    let demand = cland_combat::core_demand(memory, base, state);
    line!(out, "demand", demand.map(|demand| (demand.rows, demand.participants)));
    let mut sides = Vec::new();
    let end = cland_combat::visit_sides(memory, base, state, |pair| { sides.push(pair); if sides.len() == 40 { return Err("forty") } Ok(()) });
    line!(out, "sides", end, sides);
    for (source, pointers, handles, attackers) in &met {
        let members = cland_combat::Members { pointers, handles, attackers: *attackers };
        line!(out, "source", *source, pointers.clone(), handles.clone(), *attackers);
        for members in [&members, &cland_combat::Members::none()] {
            let mut scratch = vec![0; 4096];
            let mut seen = Vec::new();
            let end = cland_combat::visit_units(memory, base, *source, members, &mut scratch, |side, ordinal, pointer, handle, province, role| seen.push(((side, ordinal), pointer, (handle, province, role))));
            line!(out, "taking part", end.map(|_| ()), seen);
        }
        line!(out, "context", cland_combat::read_modifiers_context(memory, base, *source));
        for limit in [500, 1] {
            let mut tags = Vec::new();
            let sets = cland_combat::read_country_sets_buffer(memory, base, *source, limit, Buffer::Growing(&mut tags));
            match sets {
                Ok((row, count)) => line!(out, "countries", row, tags[..count].to_vec()),
                Err(cland_combat::CountrySetError::Unavailable(why)) => line!(out, "countries", Err::<u8, _>(why)),
                Err(_) => line!(out, "countries do not fit"),
            }
        }
        let mut attacking = Vec::new();
        let side = cland_combat::movement_combat_side(memory, base, source.pointer, &mut attacking);
        line!(out, "attacking", side, attacking);
        for land in [false, true] { line!(out, "speed", cland_combat::movement_combat_word(memory, source.pointer, land)) }
    }
}

// ---- kinds of units ----

fn units<M: Memory>(memory: &M, base: usize, seeds: &[DivisionSeed], out: &mut String) {
    let mut sums: Vec<usize> = seeds.iter().filter_map(|seed| seed.stat_block).collect();
    sums.sort_unstable();
    sums.dedup();
    sums.push(0);
    let mut maxima = vec![Ok(Default::default()); sums.len()];
    csub_unit_definition::stage_division_maxima(memory, base, &sums, &mut maxima);
    for (nth, pointer) in sums.iter().enumerate() {
        line!(out, "sums", *pointer, maxima[nth], csub_unit_definition::division_maxima(memory, base, *pointer).map(|found| (found.0.max(100), found.1.max(100))), maxima[nth].map(|maxima| maxima.effective()));
        let (mut terrain, mut movement) = (Vec::new(), Vec::new());
        for held in [None, maxima[nth].ok()] { line!(out, "strength", csub_unit_definition::capture_attack_stats_holding(memory, base, *pointer, &mut terrain, &mut movement, held)) }
    }
    let database = csub_unit_definition::Database::read(memory, base);
    line!(out, "kinds", database.map(|database| database.vector()));
    let Ok(database) = database else { return };
    for index in -1..database.vector().count as i32 + 1 {
        let entry = database.entry(memory, index);
        line!(out, "kind", index, entry);
        let Ok(entry) = entry else { continue };
        let list = csub_unit_definition::requirements(memory, entry);
        line!(out, "needs", list);
        let Ok(list) = list else { continue };
        for index in 0..list.count.min(200) { line!(out, "need", csub_unit_definition::requirement(memory, list, index)) }
    }
}

// ---- countries ----

fn nations<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut land = Vec::new();
    let end = cunit::viewer_land_units(memory, base, state, Buffer::Growing(&mut land));
    line!(out, "viewer", end);
    if let Outcome::Rows { len } = end { line!(out, "viewer units", land[..len].to_vec()) }
    let context = ccombat_tactic::WeightContext::read(memory, base);
    line!(out, "context", context.map(|context| context.country_factor_raw));
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    for slot in 1..countries.count() {
        let Ok(Some(country)) = countries.at(slot) else { continue };
        let mut token = Vec::new();
        let bare = ccombat_tactic::preferred_identity(memory, base, country.pointer, country.id);
        let found = ccombat_tactic::preferred_buffer(memory, base, country.pointer, country.id, Buffer::Growing(&mut token));
        line!(out, "tactic", bare.outcome, bare.row, bare.pointer, found.outcome, found.row, found.pointer, Text(&token[..found.row.token_len]));
        if let Ok(context) = context { line!(out, "weight", ccombat_tactic::weight(memory, country.pointer, &found, context), ccombat_tactic::weight(memory, country.pointer, &bare, context)) }
    }
}

// ---- the run ----

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [exe, trace, captures, seeds, rate, out] = &args[..] else { return Err("usage: armies GAME_EXE TRACE CAPTURES SEEDS RATE OUT".into()) };
    let (captures, seeds, rate): (u32, u64, u64) = (captures.parse()?, seeds.parse()?, rate.parse()?);
    let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let mut memory = Replayed::default();
    let (mut done, mut holes) = (0, std::collections::BTreeSet::new());
    let reads = Cell::new(0);
    let mut left = Kept { parts: [carmy::StatusPart::vacant(), carmy::StatusPart::vacant()], groups: HashMap::new(), leaders: HashMap::new() };
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        let state = step.long(0) as usize;
        let mut text = format!("hour {} {}\n", step.hour, engine_sites::after_strength(0));
        let nothing = HashMap::new();
        let whole = Damaged { inner: &memory, seed: 0, rate, made: &nothing, reads: &reads };
        let divisions = hour(&whole, base, state, step.hour, &mut text);
        kept(&whole, base, state, &divisions, &Marks { pass: u64::from(done), reads: &reads, begun: Cell::new(0) }, &mut left, &mut text);
        to.write_all(text.as_bytes())?;
        for (address, len) in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((done, address, len)); }
        done += 1;
        if done == captures {
            let mut lines = String::new();
            for seed in 1..=seeds {
                let made = commanders(&memory, base, state, seed);
                for (word, value) in &made { lines.push_str(&format!("{seed} {word} {value}\n")) }
                let mut text = format!("seed {seed}\n");
                let damaged = Damaged { inner: &memory, seed, rate, made: &made, reads: &reads };
                let divisions = hour(&damaged, base, state, step.hour, &mut text);
                kept(&damaged, base, state, &divisions, &Marks { pass: u64::from(captures) - 1 + seed, reads: &reads, begun: Cell::new(0) }, &mut left, &mut text);
                to.write_all(text.as_bytes())?;
                memory.told.borrow_mut().holes.clear();
            }
            std::fs::write(std::path::Path::new(out).with_file_name("made.rust"), lines)?;
            break;
        }
    }
    to.flush()?;
    if done != captures { return Err(format!("the trace has {done} captures").into()) }
    for (capture, address, len) in &holes { eprintln!("{capture} {address} {len}") }
    Ok(())
}
