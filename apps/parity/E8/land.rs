mod grafts;
mod pages;
mod stores;
mod trace;

use engine_land_inputs::{
    active_ability_record as ability, cfront, cfront_section, clogistics_status as logistics, combat_log_events as events, combat_log_history as history, country_tactic_unlocks as unlocks, cstats_observer as observer,
    division_land_inputs as terrain_sources, doctrine_state as doctrine, land_edges as edges, land_events, land_wipe, movement_defines, ncombat_log_cmanager as log,
};
use engine_native::{carmy, ccombat_tactic, ccountry, cland_combat, cname_group_member, corder_instance as order, corders_group, cunit_leader, equipment_entry, modifier_definition::DefinitionMemo, naval_commander_inputs};
use engine_native_land::{
    battle_sounds, combat_sources::Sources, division_combat_inputs as division, division_panel_operands as panel, invasion_preparations as invasion, land_combat_details::{self as details}, land_reinforcement_inputs::speed,
    land_tactic_inputs as tactics, order_execution as execution, supply_node, supply_route, template_hq_context as quarters, unit_history,
};
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::{Buffer, Outcome}};
use engine_native_parts::{cloop_history_layout as cloop_history, loop_history_record_fields, loop_history_window};
use engine_trace::format::Kind;
use std::{collections::BTreeSet, error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

pub trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { out.push_str(&format!(" {self}")) } })* } }
whole!(u8, i8, u16, i16, u32, i32, u64, i64, usize);
impl Put for () { fn put(&self, _: &mut String) {} }
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl Put for &'static str { fn put(&self, out: &mut String) { out.push_str(" !"); out.push_str(self) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => why.put(out) } } }
impl<T: Put> Put for Vec<T> { fn put(&self, out: &mut String) { self.len().put(out); self.iter().for_each(|value| value.put(out)) } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
struct Text<'a>(&'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { out.push_str(" x"); self.0.iter().for_each(|byte| out.push_str(&format!("{byte:02x}"))) } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
impl Put for details::Span { fn put(&self, out: &mut String) { self.start.put(out); self.len.put(out) } }
impl Put for Outcome {
    fn put(&self, out: &mut String) {
        match self {
            Outcome::Rows { len } => len.put(out),
            Outcome::Truncated { len, unread_rows } => { len.put(out); out.push_str(" without"); unread_rows.put(out) }
            Outcome::Unavailable { reason } => reason.put(out),
        }
    }
}
macro_rules! rows { ($($of:ty: $($field:ident)*;)*) => { $(impl Put for $of { fn put(&self, out: &mut String) { $(self.$field.put(out);)* } })* } }
rows! {
    battle_sounds::Row: ordinal center_x center_z radius provinces_start provinces_len sounding object;
    division::WidthTerm: subunit count width;
    division::ContextModifier: raw present;
    division::ContextRow: template leader_modifier_kind country_modifiers leader_modifiers modifier_metadata feature_flags eligibility_callback base_speed width_term_count owner country_accumulator leader_accumulator;
    division::Modifier: id value_a value_b;
    division::Row: division naming strength_combat_factor fuel_inputs stat_values armour piercing air_attack reconnaissance initiative commander scales direction_group categories;
    division::ExileRow: origin_type country country_fallback cores occupiers;
    cname_group_member::Inputs: kind order ordered programmatic custom group template;
    invasion::Row: owner_group instance progress target country_term relation_term relation_bonus leader_term leader_applies days_term unit_owner;
    naval_commander_inputs::SkillDefinition: present valid level required_experience category;
    cunit_leader::CommanderTrait: token_id definition_ordinal kind relevant token_start token_len;
    cunit_leader::CommanderLearningTrait: token_id definition_ordinal required_experience experience token_start token_len;
    details::SideDetails: committed_start committed_len reserve_start reserve_len tactic_id tactic_kind tactic_counter_id tactic_token air_counts anti_air_attack air_kills damage organisation_loss organisation_loss_count commander commander_skill commander_category commander_country commander_experience next_skill learning_threshold skill_modifiers side_input_refusals commander_name_token commander_description_token commander_formation presentation traits_start traits_len timed_traits_start timed_traits_len learning_traits;
    details::DetailsRow: id province phase width_factor attacker_bonus defender_bonus stored_terrain_valid stored_terrain_name sides border_war;
    ccombat_tactic::WeightRow: country tactic_id modifier_key metadata_flags metadata_gate country_factor_raw accumulator_raw accumulator_entry_present;
    order::ParadropPreparationTerms: target country_term relation_term leader_term days_term;
    order::ParadropPreparationInputs: progress terms;
    order::OrderExecutionInputs: route_is_ok paradrop;
    order::ParadropTransportModifiers: country_term commander_term;
    order::DivisionOrderTransportInputs: naval_weight paradrop_eligible paradrop_modifiers;
    execution::UnitRow: division inputs;
    supply_node::Row: country index province kind flag available consumed parent route;
    supply_route::Row: from to break_after start len;
    supply_node::ProvinceObservation: country index province role check;
    quarters::Deployment: country priority allow_zero assembled_manpower requested_manpower order requisitioned;
    quarters::Header: holder target state deployment;
    quarters::Equipment: variant amount;
    quarters::Requirement: token amount;
    ability::Row: country ordinal scope_country token_start token_len caster strategic_region division_count activation_hour phase allocate_cost allocated_command_power duration_hours cooldown_hours target_kind;
    cfront::Row: front section_start section_len;
    cfront_section::Row: id pair_start pair_len;
    logistics::Row: country archetype token balance_raw stock_raw balance_history balance_values available_raw;
    logistics::BalanceOwner: country history fields;
    logistics::BalanceWrite: history values archetype balance_raw available_raw;
    stores::availability::Row: country archetype token state;
    events::Fact: kind root item values;
    history::Equipment: variant amount_raw;
    history::Pool: serialized allow_zero equipment;
    history::ModifierHours: modifier hours;
    history::SideData: manpower air_factor_raw equipment captured_by_enemy recovered modifiers countries leader;
    history::Battle: ref_count date province flags attacker defender;
    log::Row: country group kind month variant date amount_raw;
    unlocks::Row: country unlock_start unlock_count;
    observer::LossEntry: variant amount_raw;
    observer::LossPlan: manpower equipment;
    terrain_sources::Contributor: country amount;
    terrain_sources::Row: division start len naval_transfer;
    doctrine::Status: folders;
    doctrine::Folder: token grand tracks completed;
    doctrine::Track: sub rewards mastery bank daily effective_daily;
    doctrine::Filter: track folder grand sub track_index;
    equipment_entry::Row: source_ordinal variant_handle amount_raw variant_pointer;
    edges::Hit: combat attacker target army strength withheld;
}
impl Put for details::BorderWarInputs {
    fn put(&self, out: &mut String) {
        self.transfer_state.put(out);
        for side in &self.sides { side.country.put(out); side.state.put(out); side.win_event.put(out); side.lose_event.put(out) }
        self.combat_width.put(out);
    }
}
impl Put for supply_node::ProvinceRole { fn put(&self, out: &mut String) { self.name().put(out) } }
impl Put for supply_node::ProvinceCheck { fn put(&self, out: &mut String) { self.name().put(out) } }
impl Put for naval_commander_inputs::Presentation {
    fn put(&self, out: &mut String) {
        self.character.put(out); self.character_state.put(out); self.character_country.put(out); self.character_gender.put(out);
        self.character_role_leader.put(out); self.character_fallback_leader.put(out); self.character_role_source.put(out);
        for (text, len) in self.fallback_text.iter().zip(self.fallback_text_len) { Text(&text[..len]).put(out) }
        self.portraits_len.put(out); Text(&self.portrait_text[..self.portrait_text_len]).put(out);
        self.role_traits[..self.role_traits_len].to_vec().put(out); Text(&self.role_trait_text[..self.role_trait_text_len]).put(out);
    }
}
impl Put for tactics::ContextRow {
    fn put(&self, out: &mut String) {
        self.preferred_tactic_ids.put(out);
        for (weight, present) in self.country_weights.iter().zip(self.country_weight_present) { (present != 0).then_some(*weight).put(out) }
    }
}
impl Put for unit_history::Entry {
    fn put(&self, out: &mut String) {
        Text(&self.name).put(out); Text(&self.custom_name).put(out); self.kind.put(out); self.target_country.put(out); self.hour.put(out); self.medal.put(out); self.medal_enabled.put(out);
        self.medal_count.put(out); self.inherit.put(out); self.multiplier.put(out); self.orders.put(out); self.provinces.put(out); self.sunk_ship.put(out);
    }
}

macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($value.put($out);)* $out.push('\n'); }} }

fn len(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }
fn all<T: Put>(out: &mut String, tag: &str, outcome: Outcome, rows: &[T]) {
    line!(out, tag, outcome);
    for row in &rows[..len(outcome)] { line!(out, tag, row) }
}
fn listed<T: Put>(out: &mut String, tag: &str, done: Result<(), &'static str>, rows: &[T]) {
    line!(out, tag, done.map(|()| rows.len()));
    if done.is_ok() { for row in rows { line!(out, tag, row) } }
}

pub struct Damaged<'a, M> { pub inner: &'a M, pub seed: u64, pub rate: u64, pub within: std::ops::Range<usize> }

pub fn mixed(word: u64, seed: u64) -> u64 {
    let mut h = word ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

impl<M: Memory> Memory for Damaged<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let (from, end) = (address as u64, (address as u64).wrapping_add(to.len() as u64));
        if end < from { return false }
        if self.seed == 0 || !self.within.contains(&address) { return self.inner.copy(address, to) }
        let mut changes = Vec::new();
        for word in from / 8..=(end - 1) / 8 {
            let h = mixed(word, self.seed);
            if h % self.rate != 0 { continue }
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
        if !self.inner.copy(address, to) { return false }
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

pub struct Kept { sealed: Vec<(u32, log::SealedMonths)>, routes: supply_node::ProvinceMemo, passes: u32 }
impl Kept { fn new() -> Self { Self { sealed: Vec::new(), routes: supply_node::ProvinceMemo::with_scratch().unwrap(), passes: 0 } } }

fn hour<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let seeds = divisions(memory, base, state);
    line!(out, "divisions", seeds.len());
    rules(memory, base, state, out);
    stores(memory, base, state, out);
    schools(memory, base, state, out);
    roads(memory, base, state, kept, out);
    careers(memory, base, &seeds, out);
    panels(memory, base, state, &seeds, out);
    plans(memory, base, state, &seeds, out);
    logs(memory, base, state, kept, out);
    battles(memory, base, state, &seeds, out);
}

fn divisions<M: Memory>(memory: &M, base: usize, state: usize) -> Vec<carmy::DivisionSeed> {
    let mut seeds: Vec<carmy::DivisionSeed> = Vec::new();
    let _ = carmy::walk_with(memory, base, state, &mut vec![carmy::Row::default(); 30_000], |pointer, row| seeds.push(carmy::DivisionSeed { pointer, division: row.id, ..Default::default() }));
    carmy::capture_division_seeds(memory, &mut seeds);
    seeds
}

fn rules<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    for (define, value) in movement_defines::DEFINES.iter().zip(movement_defines::capture(memory, base)) { line!(out, "rule", define.name, value) }
    line!(out, "viewer", log::viewing_country(memory, state));
    let (mut rows, mut provinces) = (Vec::new(), Vec::new());
    let walk = battle_sounds::walk(memory, base, &mut rows, &mut provinces);
    all(out, "sound", walk.outcome, &rows);
    if matches!(walk.outcome, Outcome::Rows { .. }) { line!(out, "sound provinces", provinces[..walk.provinces].to_vec()) }
}

fn stores<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut rows = Vec::new();
    let outcome = logistics::walk(memory, base, state, &mut rows);
    rows.truncate(len(outcome));
    all(out, "store", outcome, &rows);
    let mut owners = vec![logistics::BalanceOwner::default(); 2_000];
    let outcome = logistics::walk_balance_owners(memory, base, state, &mut owners);
    owners.truncate(len(outcome));
    all(out, "balance", outcome, &owners);
    for (nth, owner) in owners.iter().enumerate().take(40) {
        for (archetype, stack) in [(nth as u32 % 30, owner.history), (0, state), (owner.fields, owner.history), (u32::MAX, 0)] {
            line!(out, "write", logistics::balance_write_stores(memory, owner.history, archetype), logistics::balance_identity(memory, owner.history, archetype));
            let (available, write) = logistics::balance_write_with_signal(memory, base, owner.history, nth as i64 * 7 - 40, archetype, (stack, nth % 3 * 8), None);
            line!(out, "write", available, write);
        }
    }
    for row in &rows {
        if row.archetype % 9 != 0 { continue }
        let record = today(memory, row.balance_history);
        for (balance, archetype) in [(row.balance_raw, row.archetype), (row.balance_raw + 1, row.archetype), (0, 1_000)] {
            line!(out, "write", logistics::balance_write_stores(memory, record, archetype), logistics::balance_identity(memory, record, archetype));
            let (available, write) = logistics::balance_write_with_signal(memory, base, record, balance, archetype, (row.balance_values, (row.archetype % 40) as usize * 8), None);
            line!(out, "write", available, write);
        }
    }
    let (mut kinds, mut rows) = (Vec::new(), Vec::new());
    let outcome = stores::availability::walk(memory, base, state, &mut kinds, &mut rows);
    all(out, "short", outcome, &rows);
}

fn today<M: Memory>(memory: &M, history: usize) -> usize {
    let word = |at: usize| read::<u64>(memory, at).unwrap_or(0) as usize;
    let window = word(history + 0x10);
    let slot = read::<u32>(memory, window + 0x24).unwrap_or(0) as usize;
    word(word(window + 8) + slot * 8)
}

fn schools<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut found, mut registry, mut list) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let capture = unlocks::capture(memory, base, state, &mut rows, &mut found, &mut registry, &mut list);
    all(out, "unlock", capture.outcome, &rows);
    let Outcome::Rows { len } = capture.outcome else { return };
    line!(out, "unlocked", found[..rows[..len].iter().map(|row| row.unlock_count).sum::<usize>()].to_vec(), capture.status_data, capture.status_count);
    for slot in 0..capture.status_count as usize {
        let pointer = capture.status_data + slot * unlocks::DOCTRINE_STRIDE;
        line!(out, "doctrine", doctrine::authenticate(memory, base, pointer, doctrine::STATUS_VTABLE), doctrine::field::<u32>(memory, pointer, doctrine::COUNTRY));
        let country = doctrine::field::<u32>(memory, pointer, doctrine::COUNTRY).unwrap_or(0);
        let status = doctrine::status(memory, base, pointer, country);
        line!(out, "doctrine", status, doctrine::status(memory, base, pointer, country ^ 1));
        if let Ok(status) = status { for at in elements(status.folders, doctrine::FOLDER_STRIDE) { folder(memory, base, at, pointer, out) } }
        for (tag, field, stride) in [("reduction", doctrine::COSTS, doctrine::COST_STRIDE), ("grant", doctrine::GRANTS, doctrine::GRANT_STRIDE), ("bonus", doctrine::EQUIPMENT, doctrine::EQUIPMENT_STRIDE)] {
            let array = doctrine::array(memory, pointer, field, stride);
            if slot % 8 == 0 || !matches!(array, Ok(array) if array.count == 0) { line!(out, tag, array) }
            let Ok(array) = array else { continue };
            for at in elements(array, stride) {
                let (mut bytes, mut used) = (Vec::new(), 0);
                match tag {
                    "reduction" => { let name = doctrine::name(memory, at, doctrine::COST_NAME, &mut bytes, &mut used); line!(out, tag, doctrine::cost(memory, base, at), name.map(|name| Text(&bytes[name.0..name.0 + name.1]))) }
                    "grant" => { let name = doctrine::name(memory, at, doctrine::GRANT_NAME, &mut bytes, &mut used); line!(out, tag, doctrine::grant(memory, base, at).map(|grant| (grant.0, grant.1, (grant.2, grant.3))), name.map(|name| Text(&bytes[name.0..name.0 + name.1]))) }
                    _ => line!(out, tag, doctrine::equipment(memory, base, at)),
                }
            }
        }
    }
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    let (mut rows, mut bytes) = (Vec::new(), Vec::new());
    for slot in 1..countries.count() {
        let Ok(Some(country)) = countries.at(slot) else { continue };
        let address = country.pointer + ccountry::ACTIVE_ABILITIES;
        let walk = ability::walk_buffer(memory, base, country.id, address, Buffer::Growing(&mut rows), Buffer::Growing(&mut bytes));
        if slot % 32 == 0 || !matches!(walk.outcome, Outcome::Rows { len: 0 }) { line!(out, "ability", slot, ability::demand(memory, base, address)); all(out, "ability", walk.outcome, &rows); line!(out, "ability names", Text(&bytes[..walk.bytes_len])) }
    }
}
fn elements(array: Array, stride: usize) -> Vec<usize> { (0..array.count.min(400)).filter_map(|index| array.element(index, stride)).collect() }
fn folder<M: Memory>(memory: &M, base: usize, at: usize, owner: usize, out: &mut String) {
    let folder = doctrine::folder(memory, base, at, owner);
    line!(out, "folder", folder);
    let Ok(folder) = folder else { return };
    for entry in elements(folder.completed, 8) { line!(out, "completed", doctrine::completed(memory, base, entry)) }
    for track in elements(folder.tracks, doctrine::TRACK_STRIDE) {
        line!(out, "track", doctrine::track(memory, base, track, owner, at));
        let leaders = doctrine::array(memory, track, doctrine::LEADERS, doctrine::LEADER_STRIDE);
        if let Ok(leaders) = leaders { for leader in elements(leaders, doctrine::LEADER_STRIDE) { line!(out, "pupil", doctrine::leader(memory, base, leader)) } }
    }
}

fn roads<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    line!(out, "roads", supply_node::storage_demand(memory, base, state));
    kept.routes.begin(memory, base, state);
    for (part, parts, some) in [(0, 1, false), (1, 3, false), (0, 2, true)] {
        let (mut rows, mut paths) = (Vec::new(), Vec::new());
        let report = if some { supply_node::walk_part_selected(memory, base, state, part, parts, &mut rows, &mut paths, &mut kept.routes, &|country| country % 3 == 1) } else { supply_node::walk_part(memory, base, state, part, parts, &mut rows, &mut paths, &mut kept.routes) };
        line!(out, "node", report.null_provinces, report.last_null_province, report.refusal);
        let len = match report.outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, _ => 0 };
        for same in rows[..len].chunk_by_mut(|a, b| (a.country, a.province, a.index & supply_node::VERTEX) == (b.country, b.province, b.index & supply_node::VERTEX)) { same.sort_by_key(|row| row.index) }
        all(out, "node", report.outcome, &rows);
        if matches!(report.outcome, Outcome::Rows { .. }) { line!(out, "node paths", paths[..report.paths].to_vec()) }
    }
}

fn careers<M: Memory>(memory: &M, base: usize, seeds: &[carmy::DivisionSeed], out: &mut String) {
    let tables = unit_history::SeedVtables::resolve(base);
    let pointers: Vec<usize> = seeds.iter().map(|seed| seed.pointer).collect();
    let mut both = vec![(Err("not read"), Err("not read")); seeds.len()];
    unit_history::batch_officer_and_career(memory, base, &pointers, &mut both);
    for (nth, seed) in seeds.iter().enumerate() {
        let roots = unit_history::roots(memory, base, seed);
        line!(out, "career", unit_history::validate_seed_with(tables, seed), roots.map(|roots| ((roots.history, roots.store, roots.amount), roots.count(false), roots.count(true))), both[nth]);
        if nth % 16 == 0 { line!(out, "career alone", unit_history::officer_experience(memory, base, seed.pointer), unit_history::career_counter(memory, seed.pointer)) }
        let Ok(roots) = roots else { continue };
        for awards in [false, true] {
            let mut addresses = Vec::new();
            let mut said = String::new();
            let done = roots.visit_range(memory, base, awards, 0, |place, address, entry| { addresses.push(address); line!(&mut said, "deed", place, address, entry); if addresses.len() == 90 { Err("ninety") } else { Ok(()) } });
            if done.is_err() || !addresses.is_empty() { line!(out, "deeds", awards, done); out.push_str(&said) }
            if addresses.len() > 2 { let done = roots.visit_range(memory, base, awards, 2, |place, address, _| { line!(out, "deed later", place, address); Ok(()) }); line!(out, "deeds later", done) }
            let mut counts = vec![Err("not read"); addresses.len()];
            unit_history::province_counts(memory, &addresses, &mut counts);
            for (address, count) in addresses.iter().zip(counts) { line!(out, "deed provinces", count, unit_history::province_count(memory, *address)) }
        }
    }
    let mut roots = Vec::new();
    let found = corders_group::walk_roots(memory, base, &mut roots);
    for root in &roots[..len(found)] {
        let header = quarters::header(memory, base, *root);
        line!(out, "quarters", header);
        let Ok(header) = header else { continue };
        let mut pools = quarters::Pools::default();
        let done = quarters::pools(memory, base, &header, &mut pools);
        if done.is_err() || !pools.equipment.is_empty() || !pools.required.is_empty() { line!(out, "quarters pools", done); if done.is_ok() { line!(out, "quarters pools", pools.equipment, pools.required) } }
    }
}

fn panels<M: Memory>(memory: &M, base: usize, state: usize, seeds: &[carmy::DivisionSeed], out: &mut String) {
    let (mut rows, mut contributors) = (Vec::new(), Vec::new());
    let count = seeds.len();
    let (mut pointers, mut ordinals, mut first) = (vec![0; count], vec![0; count], vec![[0; 2 * engine_native::manpower_value_entry::STRIDE]; count]);
    let walk = terrain_sources::capture(memory, base, seeds, Outcome::Rows { len: count }, &mut rows, &mut contributors, terrain_sources::Scratch { pointers: &mut pointers, ordinals: &mut ordinals, first: &mut first });
    all(out, "origin", walk.outcome, &rows);
    if matches!(walk.outcome, Outcome::Rows { .. }) { for one in &contributors[..walk.contributors] { line!(out, "origin people", one) } }
    let mut roster = None;
    for (nth, seed) in seeds.iter().enumerate() {
        if nth % 4 != 0 { continue }
        let mut held = Vec::new();
        let done = panel::held_variants(memory, base, seed, |row| { held.push(row); if held.len() == 30 { Err("thirty") } else { Ok(()) } });
        line!(out, "held", done, held);
        for row in &held {
            let mut terms = Vec::new();
            let done = panel::terrain(memory, base, row.variant_pointer, row.variant_handle, |key, value| { terms.push((key, value)); if terms.len() == 30 { Err("thirty") } else { Ok(()) } });
            line!(out, "terrain", done, terms);
        }
        let province = panel::selected_province(memory, state, seed);
        line!(out, "selected", province, panel::selected_province_in(memory, &mut roster, state, seed), province.and_then(|province| panel::province_state(memory, base, province)));
    }
}

fn plans<M: Memory>(memory: &M, base: usize, state: usize, seeds: &[carmy::DivisionSeed], out: &mut String) {
    let (mut roots, mut rows, mut geometry, mut visits, mut lists) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), order::SuccessorLists::default());
    let root_source = corders_group::walk_roots(memory, base, &mut roots);
    roots.truncate(len(root_source));
    let walk = order::walk_listing_successors_of(memory, base, &mut rows, &mut geometry, &roots, root_source, &mut visits, &mut lists);
    rows.truncate(len(walk.outcome));
    line!(out, "orders", walk.outcome, roots.len());
    let memo = DefinitionMemo::try_with_capacity(64).unwrap();
    let mut references = ccountry::NativeReferenceMemo::try_with_capacity(4_096, 4_096).unwrap();
    references.reset(base, state);
    let countries = references.view(memory, base, state);
    let mut found = Vec::new();
    let walked = invasion::walk(memory, base, state, &visits, lists.census(), walk.outcome, &memo, &countries, &mut found);
    all(out, "invasion", walked.outcome, &found);
    let (mut planned, mut assigned, mut links, mut names, mut placed, mut hosts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), order::PlanOrder::default(), order::AssignedSources::default());
    let report = order::walk_plans_ordered_with_sources(memory, base, &roots, &visits, &lists, walk.outcome, &mut planned, &mut assigned, &mut links, &mut names, &mut placed, Some(&mut hosts));
    planned.truncate(len(report.outcome));
    let mut handles = Vec::new();
    let bound = cfront::bound(&planned, report.outcome, &mut handles);
    line!(out, "fronts", bound.result.map(|count| handles[..count].to_vec()));
    let (mut fronts, mut sections, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
    let walked = cfront::walk_bound(memory, base, bound, &handles, &mut fronts, &mut sections, &mut pairs);
    all(out, "front", walked.outcome, &fronts);
    if matches!(walked.outcome, Outcome::Rows { .. }) { line!(out, "front sections", sections[..walked.sections].to_vec(), pairs[..walked.pairs].to_vec()) }

    let mut colours = vec![corders_group::PlanRow::default(); roots.len()];
    let (mut primary, mut group_names) = (Vec::new(), Vec::new());
    let coloured = corders_group::walk_plans(memory, base, &roots, root_source, &visits, walk.outcome, &mut colours, &mut primary, &mut group_names);
    colours.truncate(len(coloured.outcome));
    let mut prepared = execution::Prepared::try_new(execution::Capacity { units: seeds.len(), groups: roots.len(), orders: rows.len(), memberships: assigned.len(), scalar_observations: 64, modifiers: Default::default() }).unwrap();
    let orders = execution::Orders { roots: &roots, root_source, visits: &visits, rows: &rows, source: walk.outcome, geometry: &geometry, plan_rows: placed.rows(), census: lists.census() };
    prepared.capture_orders(memory, base, state, orders, &mut planned, report.outcome, &countries);
    for plan in &planned { if let Some(done) = plan.execution { line!(out, "execution", plan.owner_group, plan.instance, done) } }
    let assigned_source = match report.outcome { Outcome::Rows { .. } => Outcome::Rows { len: assigned.len() }, other => other };
    let sources = execution::SourceView { plans: &planned, source: report.outcome, groups: &colours, group_source: coloured.outcome, primary: &primary, assigned: &assigned, assigned_source, hosts: &hosts };
    prepared.capture_units(memory, base, state, seeds, Outcome::Rows { len: seeds.len() }, orders, sources, &countries);
    let mut packet = execution::UnitPacket::vacant();
    prepared.swap_units(&mut packet);
    all(out, "transport", packet.outcome(), packet.rows());
    prepared.capture_units(memory, base, state + 8, seeds, Outcome::Rows { len: seeds.len() }, orders, sources, &countries);
    prepared.swap_units(&mut packet);
    line!(out, "transport", packet.outcome());
}

fn facts(read: impl FnOnce(&mut dyn FnMut(events::Fact)) -> Result<(), &'static str>, out: &mut String) {
    let mut found = Vec::new();
    let done = read(&mut |fact| found.push(fact));
    line!(out, "facts", done, found.len());
    if done.is_ok() { for fact in found { line!(out, "fact", fact) } }
}

fn logs<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    line!(out, "log demand", events::noncombat_writer_demand(memory, base, state));
    let mut memo = log::VariantMemo::default();
    let mut rows = Vec::new();
    let outcome = log::walk(memory, base, state, |country| (country % 5 != 4).then_some(log::Months::All), &mut rows, &mut memo);
    all(out, "log", outcome, &rows);
    kept.passes += 1;
    let whole = kept.passes % 3 == 0;
    let mut rows = Vec::new();
    let outcome = log::walk_prepared(memory, base, state, &mut kept.sealed, |sealed: &mut Vec<(u32, log::SealedMonths)>, country| {
        if country % 7 == 6 { return Ok(None) }
        let place = match sealed.iter().position(|entry| entry.0 == country) { Some(place) => place, None => { sealed.push((country, log::SealedMonths::default())); sealed.len() - 1 } };
        Ok(Some(log::Months::Retaining { whole, sealed: &mut sealed[place].1 }))
    }, &mut rows, &mut memo);
    all(out, "log again", outcome, &rows);
    if !matches!(outcome, Outcome::Rows { .. }) { kept.sealed.clear() }

    let (mut said, mut managers) = (String::new(), Vec::new());
    let done = log::visit_retained_groups(memory, base, state, |country, pointer, ordinal, bytes| {
        managers.push((country, pointer));
        line!(&mut said, "log group", country, pointer, ordinal, bytes.len());
        facts(|mut put| events::seed_group(memory, base, pointer, country, ordinal, bytes, &mut put), &mut said);
        Ok(())
    });
    line!(out, "log groups", done);
    out.push_str(&said);
    let mut gone = Vec::new();
    let done = log::countries_with_deleted_groups(memory, base, state, |country| gone.push(country));
    line!(out, "log gone", done, gone);
    for &(_, group) in managers.iter().take(60) {
        line!(out, "log counts", events::counts(memory, base, group));
        for kind in [0, 3, 4, 5, 6] { facts(|mut put| events::last_month(memory, base, group, kind, &mut put), out) }
        facts(|mut put| events::last_manpower(memory, base, group, &mut put), out);
        facts(|mut put| events::last_reference(memory, group, &mut put), out);
    }
    if let Some(list) = Array::read(memory, state + engine_native::cgame_state::COMBAT_LOGS, 8) {
        for at in elements(list, 8) {
            let Some(manager) = read::<u64>(memory, at).map(|at| at as usize).filter(|&at| at != 0) else { continue };
            let mut rows = vec![log::Row::default(); 20_000];
            let deleted = log::deleted_logs(memory, base, manager, &mut rows);
            if !matches!(deleted, Ok((_, Outcome::Rows { len: 0 }))) || manager % 5 == 0 {
                line!(out, "log deleted", deleted);
                if let Ok((_, outcome)) = deleted { for row in &rows[..len(outcome)] { line!(out, "log deleted", row) } }
            }
            let groups = Array::read(memory, manager + log::GROUPS, 8);
            for at in groups.into_iter().flat_map(|groups| elements(groups, 8)).take(3) {
                let group = read::<u64>(memory, at).unwrap_or(0) as usize;
                let (mut inline, mut overflow) = (vec![log::Row::default(); 20_000], Vec::new());
                let deleted = log::deleted_group_with_overflow(memory, base, manager, group, &mut inline, &mut overflow);
                line!(out, "log deleted group", deleted.map(|(country, outcome, _)| (country, outcome)));
                if let Ok((_, outcome, _)) = deleted { for row in &inline[..len(outcome)] { line!(out, "log deleted", row) } }
            }
        }
    }
    let pool = history::BattlePool::read(memory, base);
    line!(out, "battle pool", pool.as_ref().map(|_| ()).map_err(|why| *why));
    let Ok(pool) = pool else { return };
    let records = Array::read(memory, engine_sites::at(base, engine_sites::Rva(0x033e_a870)).unwrap_or(0), 0x448).unwrap_or_default();
    line!(out, "battle records", records);
    let mut ids = Vec::new();
    for id in 0..records.count.min(600) as i32 {
        let battle = pool.read_record(memory, base, id);
        if let Ok(None) = battle { continue }
        ids.push(id as u32);
        line!(out, "battle record", id, battle, events::count(memory, base, id as u32));
        let at = records.element(id as u32, 0x448).unwrap_or(0);
        facts(|mut put| events::battle(memory, base, at, 77 + id as u64, &mut put), out);
    }
    line!(out, "battle record", pool.read_record(memory, base, -1), pool.read_record(memory, base, i32::MAX));
    for some in [&ids[..], &[u32::MAX][..], &[][..]] {
        let mut found = Vec::new();
        let done = events::settled_counts(memory, base, some, &mut |id, count| found.push((id, count)));
        line!(out, "battle settled", done, found);
    }
}

fn words(read: impl FnOnce(&mut dyn FnMut(u64)) -> Result<(), &'static str>, out: &mut String) {
    let mut found = Vec::new();
    let done = read(&mut |word| found.push(word));
    line!(out, "words", done);
    if done.is_ok() { line!(out, "words", found) }
}

fn battles<M: Memory>(memory: &M, base: usize, state: usize, seeds: &[carmy::DivisionSeed], out: &mut String) {
    line!(out, "event demand", land_events::word_demand(memory, base, state));
    let (mut rows, mut participants, mut pointers, mut met) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = cland_combat::walk_members(memory, base, state, &mut rows, &mut participants, &mut pointers, |source, members| met.push((source, members.pointers.to_vec(), members.handles.to_vec(), members.attackers)));
    line!(out, "battles", walk.outcome.map_len(), met.len());
    let mut leaders = details::Leaders::default();
    let mut sources = Sources::new();
    let mut groups = Naming { keys: cname_group_member::GroupKeys::try_with_capacity(1 << 14, 1 << 14).unwrap(), bytes: Vec::new(), len: 0 };
    let countries = ccountry::Reader::new(memory, base, state);
    let mut scratch = speed::Scratch::default();
    for (nth, (source, pointers, handles, attackers)) in met.iter().enumerate() {
        let members = cland_combat::Members { pointers, handles, attackers: *attackers };
        let mut commanders = details::Commanders::default();
        for members in [&members, &cland_combat::Members::none()] {
            let (mut a, mut b, mut c, mut d, mut e, mut f) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let mut arenas = details::DetailArenas::new(&mut a, &mut b, &mut c, &mut d, &mut e, &mut f);
            let row = details::read_details_sharing(memory, base, *source, members, &mut commanders, &mut leaders, &mut arenas);
            let used = arenas.used;
            line!(out, "battle", source.pointer, row.as_ref().map(|_| ()).map_err(|why| *why));
            if let Ok(row) = &row {
                line!(out, "battle", row);
                line!(out, "battle lists", a[..used.participants].to_vec(), b[..used.air].to_vec(), Text(&c[..used.text]));
                line!(out, "battle traits", d[..used.traits].to_vec(), f[..used.learning].to_vec());
                for one in &e[..used.timed] { line!(out, "battle timed", one.token_id, one.definition_ordinal, one.remaining_days) }
            }
            let tactic = tactics::capture_context_sharing(memory, base, state, *source, members, &mut commanders, &mut leaders);
            line!(out, "tactics", match tactic.outcome { Outcome::Unavailable { reason } => Err(reason), _ => Ok(tactic.row) });
        }
        for (place, (&pointer, &handle)) in pointers.iter().zip(handles).enumerate() { fighter(memory, base, state, &countries, &mut sources, &mut groups, &mut scratch, pointer, handle, nth % 5 == 0 && place == 0, out) }
        combat_events(memory, base, source.pointer, source.sides, pointers, out);
        for nth_seed in 0..seeds.len().min(8) { for side in source.sides { wipe(memory, base, side, seeds[nth_seed * 11 % seeds.len()].pointer, out) } }
    }
    line!(out, "reserve", "of all");
    for (nth, seed) in seeds.iter().enumerate() {
        if nth % 6 != 0 { continue }
        fighter(memory, base, state, &countries, &mut sources, &mut groups, &mut scratch, seed.pointer, seed.division, nth % 30 == 0, out);
    }
    let pointers: Vec<usize> = seeds.iter().step_by(37).map(|seed| seed.pointer).collect();
    for (nth, &army) in pointers.iter().enumerate() {
        line!(out, "killer", land_events::killer_handle(memory, base, army));
        let first = read::<u64>(memory, pointers[(nth + 2) % pointers.len()] + engine_native::cunit::LOCATION).unwrap_or(0) as usize;
        let second = read::<u64>(memory, army + engine_native::cunit::LOCATION).unwrap_or(0) as usize;
        for killer in [0, pointers[(nth + 1) % pointers.len()]] {
            let plan = land_events::DestructionPlan::read(memory, base, first, second, army, killer);
            line!(out, "destroyed", plan.as_ref().map(|plan| (plan.words, plan.division())).map_err(|why| *why));
            if let Ok(plan) = plan { words(|put| plan.copy(memory, base, put), out) }
        }
    }
}

struct Naming {
    keys: cname_group_member::GroupKeys,
    bytes: Vec<u8>,
    len: usize,
}

#[expect(clippy::too_many_arguments)]
fn fighter<M: Memory>(memory: &M, base: usize, state: usize, countries: &Result<ccountry::Reader<'_, M>, &'static str>, sources: &mut Sources, groups: &mut Naming, scratch: &mut speed::Scratch, pointer: usize, handle: u64, twice: bool, out: &mut String) {
    for handle in [handle, handle ^ 1].into_iter().take(1 + usize::from(twice)) {
        let mut store = cname_group_member::Names { bytes: Buffer::Growing(&mut groups.bytes), len: groups.len, required: 0 };
        let row = division::capture_stats(memory, base, sources, pointer, handle, &mut groups.keys, &mut store);
        groups.len = store.len;
        line!(out, "fighter", row.as_ref().map(|_| ()).map_err(|why| *why));
        if let Ok(mut row) = row {
            let naming = row.naming.as_mut().unwrap();
            groups.len += naming.custom.1;
            let [custom, group] = [naming.custom, naming.group].map(|(start, len)| groups.bytes[start..start + len].to_vec());
            (naming.custom.0, naming.group.0) = (0, 0);
            line!(out, "fighter", row);
            line!(out, "fighter names", Text(&custom), Text(&group));
        }
        let mut modifiers = Vec::new();
        let done = division::capture_modifiers_buffer(memory, base, pointer, handle, Buffer::Growing(&mut modifiers));
        line!(out, "fighter modifiers", done.map(|count| modifiers[..count].to_vec()));
        let Ok(countries) = countries else { continue };
        let mut tags = Vec::new();
        match division::capture_exile_buffer(memory, countries, pointer, Buffer::Growing(&mut tags)) {
            Ok(division::Exile::Absent) => line!(out, "exile", None::<u8>),
            Ok(division::Exile::Row(row)) => line!(out, "exile", row, tags[..row.cores.1 + row.occupiers.1].to_vec()),
            Ok(division::Exile::DoesNotFit { .. }) => line!(out, "exile", "does not fit"),
            Err(why) => line!(out, "exile", why),
        }
        let mut terms = Vec::new();
        let context = division::capture_context_buffer(memory, base, countries, sources, pointer, handle, Buffer::Growing(&mut terms));
        line!(out, "context", context.as_ref().map(|_| ()).map_err(|why| *why));
        if let Ok(row) = context { line!(out, "context", row, terms[..row.width_term_count].to_vec()) }
        let speed = context.map_or(400_000, |row| row.base_speed);
        line!(out, "share", speed::capture_share(memory, base, state, sources, pointer, handle, speed, scratch).ok());
    }
}

fn combat_events<M: Memory>(memory: &M, base: usize, combat: usize, sides: [usize; 2], armies: &[usize], out: &mut String) {
    for (nth, side) in sides.into_iter().enumerate() {
        facts(|mut put| events::observer(memory, base, side, &mut put), out);
        let plan = observer::LossPlan::read(memory, base, side);
        line!(out, "losses", plan);
        if let Ok(plan) = plan { line!(out, "losses", plan.words()); words(|mut put| plan.stream(memory, base, &mut put), out) }
        let result = land_events::dispatch_inputs(memory, base, combat, side, sides[1 - nth]);
        line!(out, "dispatch", result.map(|(header, winner)| (header.handle(), header.sides(), (header.border_war(), winner))));
        if let Ok((header, _)) = result {
            let plan = land_events::ResultPlan::read_header(memory, base, header, None);
            line!(out, "result", plan.as_ref().map(|plan| plan.words).map_err(|why| *why));
        }
        let group = armies.get(nth).and_then(|army| read::<u64>(memory, army + carmy::ORDERS_GROUP)).unwrap_or(0) as usize;
        let leader = read::<u64>(memory, group + corders_group::LEADER).unwrap_or(0) as usize;
        line!(out, "leader", land_events::leader_reference(memory, base, leader), land_events::leader_reference(memory, base, 0));
    }
    let plans = observer::LossPlan::read_sides(memory, base, sides);
    line!(out, "both losses", plans);
    if let Ok(plans) = plans {
        let count = plans.iter().map(|plan| plan.equipment.count as usize).sum::<usize>();
        let (mut entries, mut at, mut own) = (vec![observer::LossEntry::default(); count], vec![0; count], vec![[0; 16]; count]);
        let done = observer::LossPlan::copy_sides(plans, memory, base, &mut entries, &mut at, &mut own);
        line!(out, "both losses", done);
        if done.is_ok() { line!(out, "both losses", entries) }
    }
    let plan = land_events::LossesPlan::read(memory, base, combat);
    line!(out, "loss plan", plan.as_ref().map(|plan| (plan.words, plan.observer_sources())).map_err(|why| *why));
    if let Ok(plan) = plan { words(|put| plan.copy(memory, base, put), out) }
    line!(out, "final", land_events::final_inputs(memory, base, combat));
    let plan = land_events::HistoryPlan::read(memory, base, combat);
    line!(out, "history", plan.as_ref().map(|plan| plan.words).map_err(|why| *why));
    if let Ok(plan) = plan { words(|put| plan.copy(memory, put), out) }
    for verdict in [None, Some(([1, 0, 0], [255; 2])), Some(([0, 1, 0], [1, 0])), Some(([1, 1, 1], [7, 7]))] {
        for form in 0..3 {
            let plan = land_events::ResultPlan::read(memory, base, combat, verdict).map(|plan| match form { 0 => plan, 1 => plan.participants(), _ => plan.without_candidates() });
            line!(out, "result", plan.as_ref().map(|plan| (plan.words, plan.combat())).map_err(|why| *why));
            if let Ok(plan) = plan { words(|put| plan.copy(memory, base, put), out) }
        }
    }
    let opening = edges::Opening::read(memory, base, combat);
    line!(out, "opening", opening.as_ref().map(|opening| opening.words));
    if let Some(opening) = opening { words(|put| { opening.copy(memory, base, put); Ok(()) }, out) }
    for (nth, &army) in armies.iter().enumerate().take(12) {
        for battle in [combat, sides[0]] {
            let exit = edges::Exit::before(memory, base, army, battle);
            line!(out, "exit", exit.is_some());
            if let Some(exit) = exit { words(|put| { exit.copy(memory, base, army, put); Ok(()) }, out) }
        }
        let side = sides[usize::from(nth % 2 == 1)];
        let hit = edges::Hit::read(memory, base, side + engine_native::cland_combatant::STATS_OBSERVER, if nth % 4 == 3 { sides[0] } else { armies[(nth + 1) % armies.len()] }, army, nth as i64 * 9 - 30);
        let mut found = Vec::new();
        hit.copy(&mut |word| found.push(word));
        line!(out, "hit", hit, edges::Hit::decode(&found[1..]), edges::Hit::decode(&found[..3]), found);
        for side in sides { wipe(memory, base, side, army, out) }
    }
}
fn wipe<M: Memory>(memory: &M, base: usize, side: usize, army: usize, out: &mut String) {
    let plan = land_wipe::WipePlan::read(memory, base, side, army);
    line!(out, "wipe", plan.as_ref().map(|plan| plan.as_ref().map(|plan| plan.words)).map_err(|why| *why));
    if let Ok(Some(plan)) = plan { words(|put| plan.copy(memory, base, put), out) }
}

trait MapLen { fn map_len(self) -> Result<usize, &'static str>; }
impl MapLen for Outcome { fn map_len(self) -> Result<usize, &'static str> { match self { Outcome::Unavailable { reason } => Err(reason), other => Ok(len(other)) } } }

fn sums(out: &mut String) {
    for value in [None, Some(0), Some(-1), Some(i32::MAX), Some(i32::MIN)] { line!(out, "sum optional", edges::optional(value), edges::unpack(edges::optional(value)), edges::unpack(edges::optional(value) >> 1)) }
    for flags in 0..8u8 {
        let flags = [flags & 1, flags >> 1 & 1, flags >> 2];
        for (first, second) in [(0, 0), (5, 3), (3, 5), (-1, 1), (100_000, 100_000)] { line!(out, "sum winners", land_events::winners([flags[0], flags[1]], [first, second])) }
        for ends in [[0, 0], [1, 0], [0, 1], [1, 1], [255, 255], [7, 2]] { line!(out, "sum border", land_events::border_winners(flags, ends)) }
    }
    for (rva, offset) in logistics::BALANCE_CALLS { line!(out, "sum call", rva.0, offset) }
    for (from, to) in logistics::HISTORY_CALLS { line!(out, "sum call", from.0, to.0) }
    for define in &movement_defines::DEFINES { line!(out, "sum rule", define.name, define.rva.0, define.narrow) }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["trace", exe, trace, captures, seeds, rate, out] => {
            let (seeds, rate): (u64, u64) = (seeds.parse()?, rate.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut kept = Kept::new();
            let mut text = String::new();
            sums(&mut text);
            to.write_all(text.as_bytes())?;
            replay(exe, trace, captures.parse()?, |memory, base, state, at, is_last| {
                let mut text = format!("hour {at} {}\n", engine_sites::after_strength(0));
                hour(&Damaged { inner: memory, seed: 0, rate, within: 0..usize::MAX }, base, state, &mut kept, &mut text);
                to.write_all(text.as_bytes())?;
                let holes = std::mem::take(&mut memory.told.borrow_mut().holes);
                let centres = grafts::centres(memory, base, state);
                for seed in 1..=if is_last { seeds } else { 0 } {
                    let mut text = format!("seed {seed}\n");
                    let centre = centres[(mixed(seed, 77) % centres.len() as u64) as usize] & !7;
                    let (rate, within) = if seed % 2 == 0 { (12, centre - 64..centre + 0x600) } else { (rate, 0..usize::MAX) };
                    hour(&Damaged { inner: memory, seed, rate, within }, base, state, &mut kept, &mut text);
                    to.write_all(text.as_bytes())?;
                }
                memory.told.borrow_mut().holes = holes;
                Ok(())
            })?;
            to.flush()?;
            Ok(())
        }
        ["made", exe, trace, captures, grafts, seeds, rate, file, out] => {
            let (grafts, seeds, rate): (u64, u64, u64) = (grafts.parse()?, seeds.parse()?, rate.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut made = Vec::new();
            replay(exe, trace, captures.parse()?, |memory, base, state, _, is_last| {
                if !is_last { return Ok(()) }
                for nth in 1..=grafts {
                    let graft = grafts::make(memory, base, state, nth);
                    grafts::write(&graft, &mut made);
                    for seed in 0..=seeds {
                        let mut kept = Kept::new();
                        let mut text = format!("graft {nth} seed {seed}\n");
                        let seed = if seed == 0 { 0 } else { nth * 1000 + seed };
                        hour(&Damaged { inner: &graft, seed, rate, within: grafts::AREA }, base, state, &mut kept, &mut text);
                        to.write_all(text.as_bytes())?;
                    }
                }
                memory.told.borrow_mut().holes.clear();
                Ok(())
            })?;
            to.flush()?;
            std::fs::write(file, made)?;
            Ok(())
        }
        _ => Err("usage: land trace GAME_EXE TRACE CAPTURES SEEDS RATE OUT | made GAME_EXE TRACE CAPTURES GRAFTS SEEDS RATE FILE OUT".into()),
    }
}

fn replay(exe: &str, trace: &str, captures: u32, mut each: impl FnMut(&Replayed, usize, usize, i32, bool) -> Result<(), Box<dyn Error>>) -> Result<(), Box<dyn Error>> {
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let mut memory = Replayed::default();
    let (mut done, mut holes) = (0, BTreeSet::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        done += 1;
        each(&memory, base, step.long(0) as usize, step.hour, done == captures)?;
        for (address, len) in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((done, address, len)); }
        if done == captures { break }
    }
    if done != captures { return Err(format!("the trace has {done} captures").into()) }
    for (hour, address, len) in &holes { eprintln!("{hour} {address} {len}") }
    Ok(())
}
