//! What the Rust readers of ships, fleets, task forces, transports and sea battles make of a recorded run of the game.
//! usage: ships GAME_FILE TRACE CAPTURES SEEDS RATE OUT
//!        ships made GAMES SEEDS RATE OUT            made-up sea battles, which go into `games` beside OUT
//! OUT gets one line for each row, hour by hour, for the first CAPTURES hours that were read whole. Then all of it is read
//! again SEEDS times from the last hour's memory with one word in RATE changed or taken away.
//! Standard error names every read that the trace cannot answer: the hour, counted from 0, the address and the length.
//! `mod pages` and `mod trace` are those of the crate trace-replay, `naval_details_fixtures` that of collector-naval-details.
mod made;
#[allow(dead_code)]
mod naval_details_fixtures;
mod pages;
mod trace;

use engine_native::{
    ccountry, cfleet, cname_group_member, cnaval_combat, cnaval_combatant, cnaval_unit_transfer as transports, cprovince, cship,
    cstrategic_navy, cstrategic_navy_manager, ctask_force, cunit, naval_air_details, naval_air_efficiency_inputs, naval_combat_details,
    naval_combat_summary_inputs, naval_commander_inputs, naval_member_details, naval_ship_modifier_inputs, naval_side_details,
};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, walk::{Buffer, Outcome}};
use engine_trace::format::Kind;
use std::{collections::HashMap, error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

/// One value of a line. Nothing is `-`, a refusal `!why`, bytes are `x` and hexadecimal digits.
pub trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { out.push_str(&format!(" {self}")) } })* } }
whole!(u8, u16, i16, u32, i32, u64, i64, usize);
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => { out.push_str(" !"); out.push_str(why) } } } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
struct Text<'a>(&'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { out.push_str(" x"); self.0.iter().for_each(|byte| out.push_str(&format!("{byte:02x}"))) } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
impl Put for Country { fn put(&self, out: &mut String) { self.pointer.put(out); self.canonical_slot.put(out); self.id.put(out) } }
impl Put for Outcome {
    fn put(&self, out: &mut String) {
        match self {
            Outcome::Rows { len } => len.put(out),
            Outcome::Truncated { len, unread_rows } => { len.put(out); out.push_str(" without"); unread_rows.put(out) }
            Outcome::Unavailable { reason } => { out.push_str(" !"); out.push_str(reason) }
        }
    }
}
impl Put for naval_combat_summary_inputs::Modifier { fn put(&self, out: &mut String) { self.raw.put(out); self.present.put(out) } }
impl Put for naval_air_efficiency_inputs::Modifier { fn put(&self, out: &mut String) { self.raw.put(out); self.present.put(out) } }
impl Put for engine_native_memory::modifier_cache::Value { fn put(&self, out: &mut String) { self.raw.put(out); self.present.put(out) } }
impl Put for naval_commander_inputs::SkillDefinition {
    fn put(&self, out: &mut String) { self.present.put(out); self.valid.put(out); self.level.put(out); self.required_experience.put(out); self.category.put(out) }
}
impl Put for naval_air_efficiency_inputs::Row {
    fn put(&self, out: &mut String) {
        self.source.put(out); self.pool_type_flags.put(out); self.mission.put(out); self.container_present.put(out); self.base_crowding.put(out); self.night.put(out);
        self.modifiers.put(out); self.modifier_metadata.put(out); self.feature_flags.put(out); self.eligibility_callback.put(out)
    }
}
impl Put for cship::TaskForceFields {
    fn put(&self, out: &mut String) {
        self.pointer.put(out); self.vtable.put(out); self.handle.put(out); self.roster_owner.put(out); self.location.put(out); self.fleet.put(out);
        self.mine_exposure.put(out); self.modifiers.put(out); self.influences_count.put(out)
    }
}
impl Put for cship::HullVariantInputs {
    fn put(&self, out: &mut String) {
        self.definition_index.put(out); self.module_count.put(out); self.upgrade_level_sum.put(out); self.module_priority_sum.put(out); self.version.put(out); self.organisation_marker.put(out)
    }
}
impl Put for engine_native::cunit_supply_inputs::Demand { fn put(&self, out: &mut String) { self.count.put(out); self.value.put(out) } }
impl Put for engine_native::cunit_supply_inputs::Failure {
    fn put(&self, out: &mut String) {
        use engine_native::cunit_supply_inputs::Failure::*;
        out.push_str(match self { Unreadable => " unreadable", InvalidOrigins => " invalid", OriginsChanged => " changed", OriginsCapacity { .. } | Allocation => " room" })
    }
}
impl Put for engine_native::cunit_supply_inputs::Inputs {
    fn put(&self, out: &mut String) {
        self.asked.put(out); self.received.put(out); self.from_state.put(out); self.air_drops.put(out); self.disruption.put(out);
        self.division_demand.put(out); self.airplane_demand.put(out); self.ship_demand.put(out);
        match &self.origins_len { Ok(len) => len.put(out), Err(failure) => failure.put(out) }
    }
}
impl Put for ctask_force::FreshEtaInputs {
    fn put(&self, out: &mut String) {
        self.sample_hour.put(out); self.base_speed.put(out); self.speed_modifier.put(out); self.terrain_class.put(out); self.modified_range.put(out); self.exiled.put(out); self.strategic_redeployment.put(out)
    }
}

macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($value.put($out);)* $out.push('\n'); }} }

fn span(names: &[u8], span: Option<cname_group_member::Span>) -> Option<Text<'_>> { span.map(|span| Text(&names[span.0..span.0 + span.1])) }

// ---- memory with damage ----

/// The memory of `inner` in which some words have changed, always the same ones for a seed. With an odd seed some are gone.
struct Damaged<'a, M> { inner: &'a M, seed: u64, rate: u64 }

fn mixed(word: u64, seed: u64) -> u64 {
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
        if self.seed == 0 { return self.inner.copy(address, to) }
        let mut changes = Vec::new();
        for word in from / 8..=(end - 1) / 8 {
            let h = mixed(word, self.seed);
            if h % self.rate != 0 { continue }
            let (keep, set) = match (h >> 32) % 8 {
                0 | 1 if self.seed % 2 == 1 => return false,
                0..=2 => (0, 0),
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

// ---- what is kept between hours ----

#[derive(Default)]
struct Motion {
    held: Vec<ctask_force::HeldCensus>,
    regions: ctask_force::WorldIds,
    locations: ctask_force::WorldHold<(u32, usize)>,
    terrains: ctask_force::WorldTerrainCache,
    leaders: ctask_force::FleetLeaders,
}

/// `kept` is a run in which everything is said to stand, so that whatever was read in the last hour serves again.
struct Kept { kept: Motion, bare: Motion, ships: HashMap<u64, cship::HeldShip>, power: [cship::NavalPowerCache; 2] }

fn nothing(_: usize) -> Option<(u64, u64)> { None }
fn stands(at: usize) -> Option<(u64, u64)> { (at % 32 != 0).then_some((at as u64, 7)) }

fn hour<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, kept: &mut Kept, out: &mut String) {
    census(memory, base, state, kept, out);
    counters(memory, base, state, hour, kept, out);
    visits(memory, base, state, out);
    battles(memory, base, state, out);
    navies(memory, base, state, out);
    speeds(memory, base, state, out);
}

// ---- fleets, task forces and ships ----

fn census<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let (mut fleets, mut tasks, mut ships, mut names) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut ship_names, mut overrides, mut lens) = (Vec::new(), Vec::new(), [0; 4]);
    let [name_len, name_required, override_len, override_required] = &mut lens;
    let (mut pointers, mut seen) = (Vec::new(), String::new());
    let walk = cfleet::walk_timed_with_management_and_names(
        memory, base, state, &mut fleets, &mut tasks, &mut ships, |_| 0,
        |pointer, row| pointers.push((pointer, *row)),
        &mut names,
        |visit| match visit {
            cfleet::CensusVisit::Country(country) => line!(&mut seen, "census country", country),
            cfleet::CensusVisit::Fleet { pointer, handle } => line!(&mut seen, "census fleet", pointer, handle),
            cfleet::CensusVisit::TaskForce { pointer, handle } => line!(&mut seen, "census task", pointer, handle),
            cfleet::CensusVisit::TaskForceFields(fields) => line!(&mut seen, "census fields", fields),
        },
        cfleet::ShipNaming { ship_names: &mut ship_names, name_len, name_required, ship_overrides: &mut overrides, override_len, override_required, quiet: || None },
    ).capture;
    out.push_str(&seen);
    line!(out, "fleets", walk.fleets, walk.task_forces, walk.ships);
    let rows = |outcome| match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 };
    for r in &fleets[..rows(walk.fleets)] { line!(out, "fleet", r.id, r.owner, r.home_base, r.leader, Text(&names[r.name_start..r.name_start + r.name_len]), r.name_known) }
    for r in &tasks[..rows(walk.task_forces)] { task(out, "task", r) }
    let mut order = String::new();
    for r in &ships[..rows(walk.ships)] { ship(&mut order, "ship", r, &ship_names, &overrides) }
    out.push_str(&order);
    // `visit` gets a row before its reader's failure can take it away, so what it saw is a list of its own.
    line!(out, "visited", pointers.len());

    let (mut fleets, mut tasks, mut ships, mut names, mut count) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0usize);
    let walk = cfleet::walk_timed_with_names(memory, base, state, &mut fleets, &mut tasks, &mut ships, |_| 0, |_, _| count += 1, &mut names).capture;
    line!(out, "plain fleets", walk.fleets, walk.task_forces, walk.ships, count);
    for r in &fleets[..rows(walk.fleets)] { line!(out, "plain fleet", r.id, r.owner, r.home_base, r.leader, Text(&names[r.name_start..r.name_start + r.name_len]), r.name_known) }
    for r in &tasks[..rows(walk.task_forces)] { task(out, "plain task", r) }
    for r in &ships[..rows(walk.ships)] { ship(out, "plain ship", r, &[], &[]) }

    let mut fields = cship::ShipFields::new(base);
    fields.enable_naval_power();
    let mut plain = cship::ShipFields::new(base);
    let mut model = cship::ModelMemo::default();
    let mut organisation = cship::OrganisationMemo::default();
    let mut other = cship::OrganisationMemo::default();
    let mut last: Option<cship::TaskTerms> = None;
    line!(out, "power", kept.power[0].prepare(Some((1, 2, 3))), kept.power[1].prepare(None));
    for (pointer, row) in &pointers {
        let pointer = *pointer;
        line!(out, "at", pointer, row.id);
        let (mut cached, mut lens) = (Vec::new(), [0; 2]);
        let [len, required] = &mut lens;
        let found = cship::cached_name_growing(memory, base, pointer, row.id, &mut cached, len, required);
        line!(out, "cached", found.map(|name| span(&cached, name)));
        line!(out, "subunit", cship::read_model_subunit_index(memory, base, pointer, row));
        match cship::read_model_with_selection(memory, base, pointer, row, &mut model) {
            Err(why) => line!(out, "model", Err::<u8, _>(why)),
            Ok((r, selected)) => {
                line!(out, "model", r.ship, r.variant, Text(r.hull_sprite.as_bytes()), Text(r.fallback_sprite.as_bytes()), r.model_number, r.formation_flags, r.roster_ordinal, r.definition_valid,
                    r.carrier_air_base, r.maximum_strength, r.anti_air_base, r.maximum_organisation, r.has_criticals, r.air_capacity_kind, r.positive_equipment_flags, r.subunit_index, r.hull_variant, r.naval_power);
                line!(out, "capacity", cship::air_capacity_kind(memory, base, pointer, r.formation_flags));
                if let Some(selected) = selected {
                    line!(out, "hull", cship::read_hull_variant(memory, base, &selected, &mut model));
                    line!(out, "power", cship::read_naval_power(memory, base, &selected, &mut kept.power[0]), cship::read_naval_power(memory, base, &selected, &mut kept.power[1]));
                }
            }
        }
        let maximum = cship::read_maximum_organisation_memo(memory, base, pointer, &mut organisation);
        line!(out, "organisation", maximum);
        let own = organisation.organisation_operands(pointer);
        // After a refusal the memo may already hold the task force that was being read. Whoever uses it checks whose it is.
        if maximum.is_ok() { line!(out, "operands", own.as_ref().map(|own| own.has_criticals()), own.as_ref().map(|own| own.modifier_guard()), organisation.country(), organisation.weather().map(|w| w.task())) }
        let task = plain.task_force_at(memory, row_task(memory, pointer));
        line!(out, "task", task, plain.game_state());
        if let Some(task) = task {
            let terms = cship::read_task_terms(memory, base, &task, &mut other);
            match terms {
                Err(why) => line!(out, "terms", Err::<u8, _>(why)),
                Ok(None) => line!(out, "terms", None::<u8>),
                Ok(Some(terms)) => {
                    line!(out, "terms", terms.owner(), terms.pride(), terms.support(), terms.leader(), last.as_ref().map(|last| terms.differences(last)));
                    if let Some(own) = &own {
                        line!(out, "again", cship::read_maximum_organisation_from_terms(memory, base, pointer, own, &terms, &mut other));
                        line!(out, "guard", cship::organisation_modifier_guard_matches(memory, base, own.modifier_guard(), &mut other), cship::organisation_modifier_guard_matches(memory, base, 5, &mut other));
                    }
                    last = Some(terms);
                }
            }
            line!(out, "memo", other.task_terms(&task).is_some(), other.doctrine(task.pointer), other.country_terms(), other.location_source(task.location), other.fleet_source(task.fleet),
                other.weather().map(|w| (w.region(), w.night_factor(), w.province_weather_unchanged(memory, base, &other))), other.read_pride(memory, other.country().unwrap_or(0)));
        }
        fields.visit(memory, pointer);
        plain.visit(memory, pointer);
        let now = fields.held();
        let accumulators = if now.revalidation_complete() { Some(now.accumulators()) } else { None };
        line!(out, "held", now.variants_complete(), now.revalidation_complete(), now.task_force(), now.carrier_air_base(), now.medal_store(), accumulators, fields.task_force());
        for variant in now.variants() { if variant.pointer() != 0 { line!(out, "design", variant.pointer(), variant.complete(), fields.held_variant_unchanged(memory, &variant)) } }
        if let Some(before) = kept.ships.get(&row.id) {
            line!(out, "since", now.same(before), before.same(&now), now.same_model(before, row.class_id), now.same_model(before, row.class_id + 1), fields.same_variants(before), fields.held_variants_unchanged(memory, before),
                plain.same_variants(before), plain.held_variants_unchanged(memory, before));
            fields.visit_held(memory, before);
            line!(out, "visited held", fields.held().same(&now), fields.same_variants(before), fields.task_force());
            // The designs may have changed all the same, so what is said to stand must not serve the ships after this one.
            let mut certified = cship::ShipFields::new(base);
            certified.enable_naval_power();
            certified.visit_held_certified(memory, before);
            line!(out, "visited certified", certified.held().same(&now), certified.same_variants(before), certified.task_force());
        }
        kept.ships.insert(row.id, now);
    }
    let mut wanted: Vec<usize> = pointers.iter().map(|(pointer, _)| row_task(memory, *pointer)).collect();
    wanted.dedup();
    let mut answers = vec![None; wanted.len()];
    plain.gather_task_forces(memory, &wanted, &mut answers);
    for answer in answers { line!(out, "gathered", answer) }
    leaders(memory, base, &fleets[..rows(walk.fleets)], out);
}

fn row_task(memory: &impl Memory, ship: usize) -> usize {
    engine_native_memory::read::<u64>(memory, ship.wrapping_add(engine_sites::after_strength(cship::TASK_FORCE))).unwrap_or(0) as usize
}

fn task(out: &mut String, tag: &str, r: &ctask_force::Row) {
    line!(out, tag, r.id, r.fleet, r.roster_owner, r.logical_owner, r.expeditionary_owner, r.province, r.mission, r.route_count, r.combat_references)
}

fn ship(out: &mut String, tag: &str, r: &cship::Row, names: &[u8], overrides: &[u8]) {
    line!(out, tag, r.id, r.task_force, r.strength, r.organisation, r.experience, r.category, r.sunk_convoys, r.class_id, r.acquired_manpower, r.required_manpower, r.roster_ordinal, span(names, r.name));
    if let Some(n) = &r.naming { line!(out, "naming", n.kind, n.order, n.ordered, span(overrides, Some(n.override_name)), n.programmatic, n.equipment) }
}

fn leaders<M: Memory>(memory: &M, base: usize, fleets: &[cfleet::Row], out: &mut String) {
    let mut timed = Vec::new();
    let mut len = 0;
    for r in fleets {
        let Some(leader) = r.leader.filter(|&leader| leader != 0) else { continue };
        let before = len;
        match naval_commander_inputs::capture(memory, base, leader, &mut timed, &mut len) {
            Err(why) => { line!(out, "leader", leader, Err::<u8, _>(why)); }
            Ok(row) => { commander(out, &row, before); }
        }
    }
    line!(out, "timed", len);
    for r in &timed[..len] { line!(out, "timed trait", r.token_id, r.definition_ordinal, r.remaining_days) }
}

fn presentation(out: &mut String, p: &naval_commander_inputs::Presentation) {
    line!(out, "presentation", p.character, p.character_state, p.character_country, p.character_gender, p.character_role_leader, p.character_fallback_leader, p.character_role_source,
        Text(&p.fallback_text[0][..p.fallback_text_len[0]]), Text(&p.fallback_text[1][..p.fallback_text_len[1]]), Text(&p.fallback_text[2][..p.fallback_text_len[2]]));
    for r in &p.portraits[..p.portraits_len] { line!(out, "portrait", r.role, r.size, r.is_set, r.kind, r.text_start, r.text_len) }
    for r in &p.role_traits[..p.role_traits_len] { line!(out, "role trait", r.token_id, r.definition_ordinal, r.kind, r.relevant, r.token_start, r.token_len) }
    line!(out, "texts", Text(&p.portrait_text[..p.portrait_text_len]), Text(&p.role_trait_text[..p.role_trait_text_len]));
}

/// `timed` is where the caller's list of timed traits began.
fn commander(out: &mut String, r: &naval_commander_inputs::Row, timed: usize) {
    line!(out, "commander", r.commander, r.country, r.category, r.experience, r.skills, r.skill_definitions, r.next_skill, Text(&r.name[..r.name_len]), Text(&r.description[..r.description_len]),
        r.timed_traits[0] - timed, r.timed_traits[1], r.learning_threshold, r.modifier_feature_flags, r.modifier_callback_kind);
    presentation(out, &r.presentation);
    for r in &r.traits[..r.traits_len] { line!(out, "trait", r.token_id, r.definition_ordinal, r.kind, r.relevant, r.token_start, r.token_len) }
    for r in &r.learning_traits[..r.learning_traits_len] { line!(out, "learning", r.token_id, r.definition_ordinal, r.required_experience, r.experience, r.token_start, r.token_len) }
    for r in &r.modifiers[..r.modifiers_len] { line!(out, "modifier", r.source, r.id, r.value, r.metadata_flags, r.category_mask, r.feature_selector) }
    for r in &r.tooltips[..r.tooltips_len] { line!(out, "tooltip", r.source, r.bucket, r.key, r.text_start, r.text_len) }
    line!(out, "texts", Text(&r.trait_text[..r.trait_text_len]), Text(&r.learning_text[..r.learning_text_len]), Text(&r.tooltip_text[..r.tooltip_text_len]));
}

// ---- counters, motion, missions and stays in port ----

fn counters<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, kept: &mut Kept, out: &mut String) {
    for run in 0..4 {
        let wide = run < 2;
        line!(out, "run", run);
        let motion_kept = if run == 1 { &mut kept.kept } else { &mut kept.bare };
        let (world, certify): (Option<u64>, ctask_force::Certify) = if run == 1 { (Some(9), stands) } else { (None, nothing) };
        motion_kept.regions.begin(world);
        motion_kept.locations.begin(world);
        motion_kept.terrains.begin(world);
        motion_kept.leaders.begin();
        let serve = std::mem::take(&mut motion_kept.held);
        let mut log = Vec::new();
        let (mut motions, mut paths, mut missions, mut regions) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut combats = cunit::FirstCombatMemo::try_new(4).unwrap();
        let guard = if run == 2 { Err("said by the caller") } else { Ok(()) };
        let mut motion = ctask_force::MapMotionCollector::new(memory, base, state, &mut motions, &mut paths, &mut combats)
            .with_fresh_modifier_guard(guard)
            .with_censuses(ctask_force::Censuses { held: &serve, certify: &certify, log: &mut log })
            .with_world_locations(&mut motion_kept.locations)
            .with_world_terrains(&mut motion_kept.terrains)
            .with_fleet_leaders(&mut motion_kept.leaders, certify, certify);
        if run != 3 { motion = motion.with_fresh_hour(hour) }
        let mut mission = ctask_force::MissionCollector::new(memory, base, state, &mut missions, &mut regions).with_region_ids(&mut motion_kept.regions);
        let (mut fleets, mut rosters, mut tasks, mut name_bytes, mut origins) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut searchers, mut avoided, mut bytes, mut answers) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut names = cname_group_member::Names { bytes: Buffer::Growing(&mut name_bytes), len: 0, required: 0 };
        let mut supply = ctask_force::SupplyOrigins { origins: Buffer::Growing(&mut origins), len: 0, required: 0 };
        let mut port = (run != 3).then(|| ctask_force::port_mission::Collector::new(memory, base, hour, &mut searchers, &mut avoided, &mut bytes, &mut answers));
        let mut areas = String::new();
        let walk = cfleet::walk_counter_inputs_with_port_fleet_and_page_observed(
            memory, base, state, &mut fleets, &mut rosters, (&mut tasks, Some(&mut names), Some(&mut supply), port.as_mut()),
            (|_| false, |_| (), |pointer, id| mission.visit(pointer, id)),
            |pointer, id, _| motion.visit(pointer, id),
            |pointer| pointer as u64 ^ 1,
            |pointer, id, list, before| {
                line!(&mut areas, "area", pointer, id, list, before);
                match cfleet::read_mission_regions(memory, base, list) {
                    Err(why) => line!(&mut areas, "areas", Err::<u8, _>(why)),
                    Ok(ids) => { areas.push_str("areas"); ids.iter().for_each(|id| id.put(&mut areas)); areas.push('\n') }
                }
            },
        );
        let _ = port.map(ctask_force::port_mission::Collector::finish);
        let failed = match walk.task_forces { Outcome::Unavailable { reason } => Some(reason), _ => None };
        let motion = motion.finish(failed);
        let mission = mission.finish(failed);
        let rows = |outcome| match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 };
        // Rust reads 64 fleets at once, so which ones it had visited before a refusal is chance. The caller drops them.
        if !matches!(walk.fleets, Outcome::Unavailable { .. }) { out.push_str(&areas) }
        line!(out, "counters", walk.fleets, walk.task_forces, motion.outcome, mission.outcome);
        if wide {
            for r in &fleets[..rows(walk.fleets)] {
                line!(out, "counter fleet", r.id, r.rgba, r.mission_region_count);
                out.push_str("roster");
                rosters[r.start..r.start + r.len].iter().for_each(|id| id.put(out));
                out.push('\n');
            }
            for r in &tasks[..rows(walk.task_forces)] {
                line!(out, "counter", r.id, r.is_in_regions, r.running_away, r.engagement_rule, r.mission_region_count, r.bombardment_region, r.repair_parent, r.detached_activity, r.repair_last_mission,
                    r.received_supply_ratio, r.attached_headquarters, span(&name_bytes, r.name), r.supply, r.supply_failure);
                if let Some(supply) = &r.supply && let Ok(len) = supply.origins_len {
                    for r in &origins[r.supply_origins_start..r.supply_origins_start + len] { line!(out, "origin", r.province, r.requested, r.received) }
                }
                if let Some(p) = &r.port_mission {
                    line!(out, "port", p.sample_hour, p.engagement_target.map(|t| (t.reference, t.resolves)), p.searching.map(|s| s.1), p.avoided_ship_types.map(|s| s.1));
                    if let Some(s) = p.searching { for r in &searchers[s.0..s.0 + s.1] { line!(out, "searcher", r.reference, r.resolves, r.roster_owner) } }
                    if let Some(s) = p.avoided_ship_types { for &r in &avoided[s.0..s.0 + s.1] { line!(out, "avoided", span(&bytes, r)) } }
                }
            }
            for r in &missions[..rows(mission.outcome)] {
                line!(out, "mission", r.id, r.owner, r.current_region);
                out.push_str("regions");
                regions[r.regions_start..r.regions_start + r.regions_len].iter().for_each(|id| id.put(out));
                out.push('\n');
            }
        } else {
            for r in &tasks[..rows(walk.task_forces)] { line!(out, "counter", r.id, r.port_mission.is_some()) }
        }
        for r in &motions[..rows(motion.outcome)] {
            line!(out, "motion", r.id, r.target, r.combat_role, r.movement_numerator, r.retreat, r.withdrawal, r.naval_transfer, r.combat_links, r.logical_owner, r.fresh, r.fresh_owner);
            out.push_str("path");
            r.ordinary_len.put(out);
            paths[r.ordinary_start..r.ordinary_start + r.ordinary_len + r.alternate_len].iter().for_each(|id| id.put(out));
            out.push('\n');
        }
        // What the collector's store does between two hours.
        log.sort_unstable_by_key(ctask_force::HeldCensus::identity);
        log.dedup_by_key(|census| census.identity());
        if matches!(motion.outcome, Outcome::Rows { .. }) { motion_kept.held = log.into_iter().filter(|census| certify(census.receiver) == Some(census.certificate)).collect() }
    }
}

fn visits<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let countries = match ccountry::Reader::new(memory, base, state) { Ok(countries) => countries, Err(why) => return line!(out, "countries", Err::<u8, _>(why)) };
    let (mut tasks, mut whole) = (Vec::new(), true);
    for detail in 0..3 {
        let mut text = String::new();
        let mut seen = |visit: cfleet::Visit| {
            match visit {
                cfleet::Visit::Fleet { country, fleet, handle, tasks, colour_and_regions } => line!(&mut text, "visit fleet", country, fleet, handle, tasks, colour_and_regions),
                cfleet::Visit::TaskForce(v, ordinal) => {
                    line!(&mut text, "visit task", v.country, v.task, v.id, v.fleet, v.fleet_handle, v.leader, v.kind, ordinal);
                    if detail == 0 { tasks.push((v.country, v.task)) }
                }
            }
            Ok(())
        };
        let end = match detail {
            0 => cfleet::visit_task_forces(memory, base, &countries, &mut seen),
            1 => cfleet::visit_mission_task_forces(memory, base, &countries, &mut seen),
            _ => cfleet::visit_fuel_task_forces(memory, base, &countries, &mut seen),
        };
        if end.is_ok() { out.push_str(&text) }
        if detail == 0 { whole = end.is_ok() }
        line!(out, "visits", detail, end.map(|()| 0u8));
    }
    let mut fields = cship::ShipFields::new(base);
    for (country, task) in if whole { tasks } else { Vec::new() } {
        let location = fields.task_force_at(memory, task).map(|task| task.location);
        line!(out, "spotting", task, ctask_force::targeted_spotting::read(memory, base, &countries, country, location), ctask_force::targeted_spotting::read(memory, base, &countries, country, None));
    }
}

// ---- sea battles ----

fn battles<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut combats, mut members, mut groups) = (Vec::new(), Vec::new(), Vec::new());
    let walk = cnaval_combat::walk_timed(memory, base, state, &mut combats, &mut members, &mut groups, |_| 0).capture;
    let rows = |outcome| match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 };
    line!(out, "combats", walk.combats, walk.participants);
    for r in &combats[..rows(walk.combats)] { line!(out, "combat", r.id, r.province, r.attacker_positioning, r.defender_positioning, r.attacker_anti_air, r.defender_anti_air, r.registry_ordinal) }
    for r in &members[..rows(walk.participants)] { member(out, "participant", r) }

    let (mut damage, mut air_hits, mut naval_hits, mut planes, mut plane_air_hits, mut plane_naval_hits, mut kills) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut sources, mut terms, mut commanders, mut timed, mut units, mut countries) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut sea, mut damage_sources, mut wing_types, mut wings) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut details, mut ships) = (Vec::new(), Vec::new());
    let mut buffers = naval_member_details::DetailBuffers {
        damage: &mut damage, air_hits: &mut air_hits, naval_hits: &mut naval_hits, lengths: [0; 3], required: [0; 3],
        planes: Buffer::Growing(&mut planes), planes_len: 0, planes_required: 0,
        plane_air_hits: Buffer::Growing(&mut plane_air_hits), plane_naval_hits: Buffer::Growing(&mut plane_naval_hits), plane_hit_lengths: [0; 2], plane_hit_required: [0; 2],
        plane_kills: Buffer::Growing(&mut kills), plane_kills_len: 0, plane_kills_required: 0,
        weapon_sources: &mut sources, weapon_terms: &mut terms, weapon_lengths: [0; 2], weapon_required: [0; 2],
        doctrine_keys: Default::default(), term_metadata: Default::default(), source_memo: Some(Default::default()),
        commander_inputs: Buffer::Growing(&mut commanders), commander_inputs_len: 0, commander_inputs_required: 0,
        commander_timed_traits: &mut timed, commander_timed_traits_len: 0,
        side_units: Buffer::Growing(&mut units), side_units_len: 0, side_units_required: 0,
        summary_countries: &mut countries, summary_countries_len: 0,
        custom_sea: Buffer::Growing(&mut sea), custom_sea_len: 0, custom_sea_required: 0,
        damage_sources: Buffer::Growing(&mut damage_sources), damage_sources_len: 0, damage_sources_required: 0,
        wing_types: Buffer::Growing(&mut wing_types), wing_types_len: 0, wing_types_required: 0,
        plane_wings: Buffer::Growing(&mut wings), plane_wings_len: 0, plane_wings_required: 0,
    };
    let walk = naval_combat_details::walk_details_timed(memory, base, state, Buffer::Growing(&mut details), &mut ships, &mut groups, &mut buffers, |_| 0).capture;
    let (lengths, hits, weapons) = (buffers.lengths, buffers.plane_hit_lengths, buffers.weapon_lengths);
    let (planes_len, kills_len, commanders_len, timed_len, units_len) = (buffers.planes_len, buffers.plane_kills_len, buffers.commander_inputs_len, buffers.commander_timed_traits_len, buffers.side_units_len);
    let (countries_len, sea_len, damage_len, types_len, wings_len) = (buffers.summary_countries_len, buffers.custom_sea_len, buffers.damage_sources_len, buffers.wing_types_len, buffers.plane_wings_len);
    line!(out, "details", walk.combats, walk.participants);
    // After a refusal the lists hold whatever was read before it.
    if let Outcome::Unavailable { .. } = walk.combats { return }
    for r in &details[..rows(walk.combats)] {
        line!(out, "battle", r.combat, r.native_combat, r.province, r.day, r.duration, r.progress, r.custom_sea, r.custom_sea_error.map(Err::<u8, _>));
        r.sides.iter().for_each(|side| battle_side(out, side));
    }
    if let Outcome::Unavailable { .. } = walk.participants { return }
    for r in &ships[..rows(walk.participants)] { details_member(out, r) }
    for r in &damage[..lengths[0]] { line!(out, "damage", r.source, r.country, r.damage) }
    for r in &air_hits[..lengths[1]] { line!(out, "air hit", r.variant, r.count, r.country) }
    for r in &naval_hits[..lengths[2]] { line!(out, "naval hit", r.target_slot, Text(r.target_name.as_bytes()), r.convoy, r.damage, r.denominator, r.last_hit) }
    for r in &planes[..planes_len] { plane(out, r) }
    for r in &plane_air_hits[..hits[0]] { line!(out, "plane air hit", r.variant, r.count, r.country) }
    for r in &plane_naval_hits[..hits[1]] { line!(out, "plane naval hit", r.target_slot, Text(r.target_name.as_bytes()), r.convoy, r.damage, r.denominator, r.last_hit) }
    for r in &kills[..kills_len] { line!(out, "kill", r.wing, r.index, r.category, r.count) }
    for r in &sources[..weapons[0]] { line!(out, "source", r.scope, r.index, r.selector, r.reference, r.weights, r.movement, r.dynamic_keys, r.terms, r.accumulator) }
    for r in &terms[..weapons[1]] { line!(out, "term", r.key, r.raw, r.metadata_flags, r.feature_selector) }
    for r in &commanders[..commanders_len] { commander(out, r, 0) }
    for r in &timed[..timed_len] { line!(out, "timed trait", r.token_id, r.definition_ordinal, r.remaining_days) }
    for r in &units[..units_len] { line!(out, "unit", r) }
    for r in &countries[..countries_len] { line!(out, "country", r) }
    for r in &sea[..sea_len] { line!(out, "sea", r) }
    for r in &damage_sources[..damage_len] { line!(out, "damage source", r) }
    for r in &wing_types[..types_len] { line!(out, "wing type", r) }
    for r in &wings[..wings_len] { line!(out, "wing", r) }
}

fn member(out: &mut String, tag: &str, r: &cnaval_combatant::Row) { line!(out, tag, r.combat, r.side, r.battle_slot, r.ship, r.owner, r.state) }

fn battle_side(out: &mut String, r: &naval_side_details::DetailsRow) {
    line!(out, "side", r.damage_history, r.original_health, r.total_damage, r.damage_by_type, r.commander, r.engaged, r.retreating, r.capital_screening, r.carrier_screening, r.positioning, r.anti_air, r.planes, r.commander_inputs, r.units);
    let r = &r.summary;
    line!(out, "summary", r.recent_join_penalty, r.escort_bonus, r.countries, r.secondary_countries, r.modifiers, r.modifier_metadata, r.feature_flags, r.eligibility_callback);
}

fn details_member(out: &mut String, r: &naval_member_details::DetailsRow) {
    member(out, "member", &r.member);
    line!(out, "ship details", r.native_group, r.member_source, r.group_index, r.member_index, r.convoy, r.subunit_index, r.formation_type, r.build_cost_ic, r.cached_strength_ratio, r.pride, r.is_convoy,
        Text(r.name.as_bytes()), Text(r.type_name.as_bytes()), Text(r.sprite.as_bytes()), Text(r.sunk_by.as_bytes()), r.variant, r.arrival_hours, r.received_criticals, r.evacuation_state, r.detection_state,
        r.escape_progress, r.escape_speed_base, r.last_target.present, r.last_target.is_convoy, r.last_target.target_group_member_count, r.received_damage, r.live_ship, r.live_convoy, r.strength, r.organisation,
        r.base_organisation, r.maximum_hit_points, r.formation_flags, r.damage_entries, r.air_hits, r.naval_hits);
    context(out, &r.weapon_context);
}

fn context(out: &mut String, r: &naval_ship_modifier_inputs::ContextRow) {
    line!(out, "context", r.task_force, r.country, r.commander, r.ship_class, r.subunit, r.weapon_bases, r.weather_factor, r.fuel, r.night, r.formation_flags, r.detection_base, r.air_base, r.air_base_maximum,
        r.air_detection_base, Text(r.terrain_name.as_bytes()), r.sources);
}

fn plane(out: &mut String, r: &naval_air_details::Row) {
    line!(out, "plane", r.wing_types, r.source, r.group_index, r.index, r.carrier_slot, r.carrier_member_present, r.carrier_state, r.air_base, r.wings, r.initial_planes, r.current_planes, r.casualties, r.time_duration,
        r.country, r.date, r.flags, r.variant, r.naval_hits, r.air_hits, r.kills, r.efficiency);
}

// ---- navies and transports ----

fn navies<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut modes = Vec::new();
    let end = cstrategic_navy::access_modes_buffer(memory, base, state, Buffer::Growing(&mut modes));
    line!(out, "modes", end);
    if let Outcome::Rows { len } = end { for r in &modes[..len] { line!(out, "mode", r.country, r.region, r.mode) } }
    line!(out, "navies", cstrategic_navy_manager::navies(memory, base, state));
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    for slot in 1..countries.count() {
        let Ok(Some(country)) = countries.at(slot) else { continue };
        line!(out, "navy of", country, cstrategic_navy_manager::authenticate(memory, base, state, country).map(|()| 0u8));
        let navy = cstrategic_navy_manager::navy(memory, base, state, country);
        line!(out, "navy", navy);
        let Ok(navy) = navy else { continue };
        let convoys = cstrategic_navy::regional_convoys(memory, base, navy);
        line!(out, "convoys", convoys, cstrategic_navy::registered_missions(memory, navy), cstrategic_navy::authenticate(memory, base, navy).map(|()| 0u8));
        for region in [0, 1, 7, 60, 5000] {
            line!(out, "operand", region, cstrategic_navy_manager::regional_operand(memory, base, state, country, region), convoys.and_then(|list| cstrategic_navy::regional_convoy_efficiency(memory, list, region)));
        }
    }
}

fn speeds<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut regions = Vec::new();
    for province in (1..).step_by(97).take(60) {
        let found = transports::province_region(memory, base, state, province);
        line!(out, "province", province, found.map(|r| (r.id, r.pointer)));
        if let Ok(region) = found && !regions.contains(&region) { regions.push(region) }
    }
    if let Some(&region) = regions.first() { regions.push(transports::TransportRegion { id: region.id, pointer: region.pointer + 8 }) }
    let wanted: Vec<usize> = (0..regions.len()).collect();
    let mut cache = transports::SpeedCache::default();
    let _ = cache.begin(regions.len());
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    let mut owners = Vec::new();
    for slot in 1..countries.count() { if let Ok(Some(country)) = countries.at(slot) { owners.push(country.id) } }
    owners.push(60_000);
    for (nth, owner) in owners.into_iter().enumerate() {
        transports::movement_speeds_inputs(memory, base, state, owner, &regions, &wanted, &mut cache, |region, inputs| line!(out, "speed", owner, region.id, inputs.map(|inputs| inputs.evaluate())));
        if nth % 16 == 0 && let Some(region) = regions.last() { line!(out, "one speed", owner, transports::movement_speed(memory, base, state, owner, region.pointer - 8)) }
    }
    cache.finish();
}

// ---- the run ----

/// Every reader of the battles over made-up games, and over each again with damage.
fn made_games(games: u64, seeds: u64, rate: u64, out: &str) -> Result<(), Box<dyn Error>> {
    let accepts = |made: &made::Made| {
        let mut text = String::new();
        battles(made, naval_details_fixtures::IMAGE, naval_details_fixtures::STATE, &mut text);
        text.contains("combats 3 90\n") && text.contains("details 3 90\n")
    };
    let (mut text, mut file) = (String::new(), games.to_le_bytes().to_vec());
    for game in 0..games {
        let mut base = made::game(game + 1);
        base.learns = true;
        if !accepts(&base) {
            battles(&base, naval_details_fixtures::IMAGE, naval_details_fixtures::STATE, &mut text);
            return Err(text.lines().filter(|line| line.contains(" !")).take(5).collect::<Vec<_>>().join("\n").into());
        }
        let base = made::settled(base);
        let made = if game % 4 == 0 { base } else { made::filled(&base, game + 1, |made| battles(made, naval_details_fixtures::IMAGE, naval_details_fixtures::STATE, &mut String::new())) };
        made::write(&made, &mut file);
        for seed in 0..=seeds {
            line!(&mut text, if seed == 0 { "hour" } else { "seed" }, if seed == 0 { game } else { game * 1000 + seed });
            battles(&Damaged { inner: &made, seed, rate }, naval_details_fixtures::IMAGE, naval_details_fixtures::STATE, &mut text);
        }
    }
    std::fs::write(std::path::Path::new(out).with_file_name("games"), file)?;
    std::fs::write(out, text)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [what, games, seeds, rate, out] = &args[..] && what == "made" { return made_games(games.parse()?, seeds.parse()?, rate.parse()?, out) }
    let [exe, trace, captures, seeds, rate, out] = &args[..] else { return Err("usage: ships GAME_EXE TRACE CAPTURES SEEDS RATE OUT".into()) };
    let (captures, seeds, rate): (u32, u64, u64) = (captures.parse()?, seeds.parse()?, rate.parse()?);
    let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let mut memory = Replayed::default();
    let mut kept = Kept { kept: Motion::default(), bare: Motion::default(), ships: HashMap::new(), power: Default::default() };
    let (mut done, mut holes) = (0, std::collections::BTreeSet::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        let state = step.long(0) as usize;
        let mut text = format!("hour {}\nupdated {}\n", step.hour, u8::from(engine_sites::postern_1_20_2()));
        hour(&Damaged { inner: &memory, seed: 0, rate }, base, state, step.hour, &mut kept, &mut text);
        to.write_all(text.as_bytes())?;
        for (address, len) in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((done, address, len)); }
        done += 1;
        if done == captures {
            for seed in 1..=seeds {
                let mut text = format!("seed {seed}\n");
                hour(&Damaged { inner: &memory, seed, rate }, base, state, step.hour, &mut kept, &mut text);
                to.write_all(text.as_bytes())?;
                memory.told.borrow_mut().holes.clear();
            }
            break;
        }
    }
    to.flush()?;
    if done != captures { return Err(format!("the trace has {done} captures").into()) }
    for (capture, address, len) in &holes { eprintln!("{capture} {address} {len}") }
    Ok(())
}
