//! What the Rust readers of the air war make of a recorded run of the game.
//! usage: air trace GAME_EXE TRACE CAPTURES SEEDS RATE OUT
//!        air made GAME_EXE TRACE CAPTURES GRAFTS SEEDS RATE FILE OUT
//! OUT gets one line for each row, hour by hour, for the first CAPTURES hours that were read whole. Then all of it is read
//! again SEEDS times from the last hour's memory with one word in RATE changed or taken away, or one in 12 around one object. `made` puts GRAFTS times what
//! `grafts.rs` makes up into that memory, writes it to FILE for the other side, and damages only what is made up.
//! Standard error names every read that the trace cannot answer.
//! `mod pages` and `mod trace` are those of the crate trace-replay.
mod pages;
mod trace;
mod grafts;

use engine_air_history::{air_kamikaze, air_loss_sites, air_participant_vectors as participants, cair_region_combat_data as combat, cloop_history, menu_history};
use engine_native::{
    ccountry, ccountry_raid_status, cequipment_variant, cname_group_member, craid_target, creference_registry::ScopedResolver, cstrategic_air, modifier_definition::DefinitionMemo,
};
use engine_native_air::{
    cace, cair_base, cair_regional_mission as missions, cair_wing, command_inputs, craid_instance, craid_source, craid_system, game_score_inputs as score, raid_equipment, raid_launch_inputs as launch,
    raid_speed_inputs as speed, raid_tooltip_operands as tooltip,
};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, msvc_string::Descriptor, walk::{Buffer, Outcome}};
use engine_trace::format::Kind;
use std::{cell::RefCell, collections::HashMap, error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

/// One value of a line. Nothing is `-`, a refusal `!why`, bytes are `x` and hexadecimal digits.
trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { out.push_str(&format!(" {self}")) } })* } }
whole!(u8, i8, u32, i32, u64, i64, usize);
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl Put for &'static str { fn put(&self, out: &mut String) { out.push_str(" !"); out.push_str(self) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => why.put(out) } } }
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
            Outcome::Unavailable { reason } => reason.put(out),
        }
    }
}
macro_rules! rows { ($($of:ty: $($field:ident)*;)*) => { $(impl Put for $of { fn put(&self, out: &mut String) { $(self.$field.put(out);)* } })* } }
rows! {
    cair_base::Row: id state province host capacity kind;
    cair_base::RegistrationRow: base slot capacity_raw wings_start wings_len;
    cair_base::ContainerFuel: demand allocated;
    cair_base::CountryOccurrence: country slot;
    cair_base::CarrierPoolFuel: current maximum current_failure maximum_failure;
    cair_base::CarrierPool: type_index subunit_index wings_start wings_len fuel;
    cair_wing::transport_operands::RaidReference: raw resolves;
    cair_wing::fuel_inputs::Inputs: base_fuel current_type effective_aircraft context_mode capacity_class override_resolved;
    cair_wing::Row: id owner owner_pointer owner_slot pool_ordinal country_override air_base base_override planes acquired_manpower exile_country mission_mask mission_region region_pointer base_range_raw ace mission_active eligibility_veto eligibility_counter eligibility_limit attached_orders_group attached_group_pointer name pool_subunit raid_reference strategic_bombing_raw replacement_setting map_flags fuel_inputs;
    cair_wing::Source: pointer pool row;
    cair_wing::CumulativeRow: id accidents experience;
    cair_wing::WingMembership: wing group;
    missions::Row: wing ordinal;
    missions::FailureContext: country_slot region;
    cloop_history::Row: country region year_slot year_window_wrapped channels;
    menu_history::Window: capacity current wrapped;
    menu_history::Record: level slot;
    air_kamikaze::TaskForceCombat: province region;
    air_kamikaze::WindowState: history capacity current wrapped;
    air_loss_sites::Snapshot: country region enemy cause family_base fields;
    air_loss_sites::Change: country region daily_slot enemy cause fields;
    air_loss_sites::Gathered: region game hour family snapshot opponent;
    air_loss_sites::RosterRow: country eligible;
    participants::Row: country kind ordinal other;
    participants::Staged: slot country diplomacy counts sources;
    combat::Root: country region address;
    combat::Damage: cause amount;
    combat::Equipment: variant amount_raw;
    ccountry_raid_status::Row: canonical_slot country eligible_start eligible_len used_start used_len;
    craid_target::Row: province leader_province state building_type building_location building_flags building_country leader_reference leader_country leader_refused;
    craid_source::Row: kind kind_present province ship_reference_type ship_reference_id country building_type building_location building_country;
    craid_instance::Row: reference_type id parent_slot ordinal phase outcome source unit air_wing target raid_type detected show_for_start show_for_len travelled preparation_hours;
    craid_system::CooldownRow: owner_slot ordinal raid_type scope days;
    speed::Row: reference_type id phase outcome end_hour wing_max_speed army_max_speed transport_start transport_len transport_from_country transport_fallback ace_present ace_alive ace_speed ace_type_speed ace_wing_planes ace_owner wing_country;
    raid_equipment::Row: reference_type id phase end_hour items_start items_len archetypes_start archetypes_len nukes;
    launch::CountryRow: canonical_slot volunteer_stockpile_planes modifiers autonomous reservations_start reservations_len;
    launch::CommandPowerRow: canonical_slot allocated_raw maximum maximum_factor ace_effectiveness ace_bonuses;
    launch::ArchetypeRow: canonical_slot archetype units;
    launch::SiteRow: canonical_slot ordinal list base container_capacity_raw;
    launch::AceRow: ace canonical_slot wing alive range type_range normalization fuel_modifier combat_modifiers type_speed_modifier_raw type_combat_flags;
    tooltip::Row: raid ordinal kind key raw;
    score::CountryRow: country canonical_slot army_count navy_count land_count fleet_start fleet_len;
    score::FleetCount: fleet task_forces;
    score::AirSite: base access;
    score::WingRow: id planes stat_raw mission_index;
    score::Multipliers: total_raw army_raw navy_raw air_raw industry_raw land_raw;
    cace::Death: killer_ace killer_country;
    cace::Portrait: cached culture fallback;
    cace::Presentation: gender pool_index definition portrait;
    cace::Row: id country ordinal aircraft_type_mask assigned_wing alive handled kill_type death name surname callsign presentation;
    cace::TextRange: start len;
    command_inputs::Header: vtable player sequence;
}
impl Put for Descriptor { fn put(&self, out: &mut String) { self.len.put(out) } }

macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($value.put($out);)* $out.push('\n'); }} }

fn len(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }
fn all<T: Put>(out: &mut String, tag: &str, outcome: Outcome, rows: &[T]) {
    line!(out, tag, outcome);
    for row in &rows[..len(outcome)] { line!(out, tag, row) }
}
/// The rows of a reader that says only whether it failed.
fn listed<T: Put>(out: &mut String, tag: &str, done: Result<(), &'static str>, rows: &[T]) {
    line!(out, tag, done.map(|()| rows.len()));
    if done.is_ok() { for row in rows { line!(out, tag, row) } }
}

// ---- memory with damage ----

/// The memory of `inner` in which some words in the range `within` have changed or are gone, always the same ones for a seed.
struct Damaged<'a, M> { inner: &'a M, seed: u64, rate: u64, within: std::ops::Range<usize> }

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

// ---- what is kept between hours ----

#[derive(Default)]
struct HeldRegistration { slots: u32, sought: bool, plan: Option<Vec<cair_base::DenseEntry>>, rows: Vec<cair_base::RegistrationRow>, start: usize, wings: Vec<u64>, pools: usize, required: usize, countries: Vec<u32> }

/// Every third base gets what was read before, and every ninth is believed without a look.
#[derive(Default)]
struct Reuse { held: HashMap<(u64, usize), HeldRegistration>, open: Option<(u64, usize)>, countries: Vec<u32>, said: String }
impl cair_base::RegistrationReuse for Reuse {
    fn previous(&self, handle: u64, pointer: usize) -> Option<cair_base::HeldBase<'_>> {
        let held = self.held.get(&(handle, pointer)).filter(|_| handle >> 32 & 1 == 0 || handle % 3 == 0)?;
        Some(cair_base::HeldBase {
            output: cair_base::WalkedBase { slots: held.slots, sought_plan: held.sought, plan: held.plan.as_deref(), rows: &held.rows, wings_start: held.start, wings: &held.wings, pools: held.pools, required_wings: held.required },
            countries: &held.countries,
        })
    }
    fn trusted_carried(&self, handle: u64, _pointer: usize) -> bool { handle >> 32 & 7 == 0 }
    fn reused(&mut self, handle: u64, pointer: usize) { line!(&mut self.said, "reused", handle, pointer) }
    fn begin(&mut self, handle: u64, pointer: usize) { self.open = Some((handle, pointer)); self.countries.clear(); line!(&mut self.said, "begin", handle, pointer) }
    fn container(&mut self, country: u32) { self.countries.push(country) }
    fn walked(&mut self, output: cair_base::WalkedBase<'_>) {
        line!(&mut self.said, "walked", output.slots, output.sought_plan, output.plan.map(<[_]>::len), output.rows.len(), output.wings_start, output.wings.len(), self.countries.len());
        for entry in output.plan.unwrap_or_default() { line!(&mut self.said, "entry", entry.slot, entry.container) }
        let Some(key) = self.open.take() else { return };
        self.held.insert(key, HeldRegistration {
            slots: output.slots, sought: output.sought_plan, plan: output.plan.map(<[_]>::to_vec), rows: output.rows.to_vec(), start: output.wings_start, wings: output.wings.to_vec(), pools: output.pools,
            required: output.required_wings, countries: std::mem::take(&mut self.countries),
        });
    }
}

/// Countries whose lists stand as they did get their missions from before.
#[derive(Default)]
struct Missions { held: Vec<(usize, u32, Vec<u8>, Vec<missions::Registration>)>, said: String }
impl missions::Carry for Missions {
    fn plan(&mut self, root: &missions::Root) -> (usize, bool) {
        let token = match self.held.iter().position(|held| held.0 == root.address) { Some(token) => token, None => { self.held.push((root.address, 0, Vec::new(), Vec::new())); self.held.len() - 1 } };
        let held = &mut self.held[token];
        let same = held.2 == root.headers && root.canonical_slot % 3 != 0;
        if !same { held.3.clear(); }
        held.2 = root.headers.to_vec();
        line!(&mut self.said, "plan", root.address, root.canonical_slot, Text(&root.headers), same);
        (token, same)
    }
    fn held(&self, token: usize) -> &[missions::Registration] { &self.held[token].3 }
    fn carried(&mut self, token: usize) { line!(&mut self.said, "carried", token) }
    fn record(&mut self, token: usize, registration: missions::Registration) { self.held[token].3.push(registration) }
    fn read(&mut self, token: usize) { line!(&mut self.said, "read", token, self.held[token].3.len()) }
}

struct Quiet;
impl cequipment_variant::StatWitness for Quiet { fn quiet(&self) -> Result<cequipment_variant::QuietToken, &'static str> { Ok(cequipment_variant::QuietToken::new(3, 4)) } }

#[derive(Default)]
struct Kept {
    reuse: Reuse, missions: Missions, transport: cair_wing::transport_operands::Scratch, menus: Vec<(usize, menu_history::History)>, combat: Option<combat::Reader>, volunteers: launch::VolunteerAir,
    registrations: Vec<cair_base::RegistrationRow>, wings: Vec<u64>, resolved: Vec<cair_base::ResolvedLink>,
    /// Orders of players that a graft has made up.
    orders: Vec<[u64; 4]>,
    /// The bases and wings of the last walk that nothing stopped. A damaged walk mostly has none, and what is asked of each is
    /// then asked of these.
    bases: Vec<cair_base::Row>, sources: Vec<cair_wing::Source>,
}
impl Kept {
    fn new() -> Self { Self { registrations: vec![Default::default(); 40_000], wings: vec![0; 100_000], resolved: vec![None; 1 << 17], ..Self::default() } }
}

/// Without `whole` only what a graft changes is read.
fn hour<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, whole: bool, kept: &mut Kept, out: &mut String) {
    if !whole {
        let rows = bases(memory, base, state, kept, out);
        carriers(memory, base, state, &rows, false, kept, out);
        let sources = wings(memory, base, state, false, kept, out);
        regional(memory, base, state, &sources, kept, out);
        let found = histories(memory, base, state, kept, out);
        losses(memory, base, state, &sources, &found, out);
        damages(memory, base, state, hour, kept, out);
        raids(memory, base, state, out);
        launches(memory, base, state, 1, kept, out);
        aces(memory, base, state, out);
        return orders(memory, base, state, &kept.orders, out);
    }
    let bases = bases(memory, base, state, kept, out);
    registrations(memory, base, state, kept, out);
    carriers(memory, base, state, &bases, true, kept, out);
    state_orders(memory, base, state, &bases, kept, out);
    let sources = wings(memory, base, state, true, kept, out);
    regional(memory, base, state, &sources, kept, out);
    let found = histories(memory, base, state, kept, out);
    losses(memory, base, state, &sources, &found, out);
    donors(memory, base, state, out);
    damages(memory, base, state, hour, kept, out);
    raids(memory, base, state, out);
    launches(memory, base, state, 4, kept, out);
    scores(memory, base, state, out);
    aces(memory, base, state, out);
    commands(memory, base, state, out);
    orders(memory, base, state, &kept.orders, out);
}

// ---- bases, their registrations and what the page of a base asks ----

fn bases<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) -> Vec<cair_base::Row> {
    let mut rows = Vec::new();
    let outcome = cair_base::walk(memory, base, state, &mut rows);
    rows.truncate(len(outcome));
    all(out, "base", outcome, &rows);
    if !rows.is_empty() { kept.bases = rows }
    kept.bases.clone()
}

fn registered(out: &mut String, walk: &cair_base::RegistrationWalk, registrations: &[cair_base::RegistrationRow], wings: &[u64]) {
    line!(out, "registrations", walk.outcome, walk.dense_bases, walk.reused_bases);
    if matches!(walk.outcome, Outcome::Unavailable { .. }) { return }
    for row in &registrations[..len(walk.outcome)] { line!(out, "registration", row) }
    for wing in &wings[..walk.wings_len] { line!(out, "registered wing", wing) }
}

fn registrations<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let Kept { registrations, wings, resolved, reuse, .. } = kept;
    let walk = cair_base::walk_registrations(memory, base, state, cair_base::RegistrationBuffers { registrations, wings, resolved });
    registered(out, &walk, registrations, wings);
    let walk = cair_base::walk_registrations_planned(memory, base, state, cair_base::RegistrationBuffers { registrations, wings, resolved }, cair_base::SlotMode { dense: true }, None);
    registered(out, &walk, registrations, wings);
    let walk = cair_base::walk_registrations_planned(memory, base, state, cair_base::RegistrationBuffers { registrations, wings, resolved }, cair_base::SlotMode { dense: false }, Some(&mut *reuse));
    out.push_str(&std::mem::take(&mut reuse.said));
    registered(out, &walk, registrations, wings);
}

fn carriers<M: Memory>(memory: &M, base: usize, state: usize, bases: &[cair_base::Row], every: bool, kept: &mut Kept, out: &mut String) {
    let Kept { registrations, wings, resolved, reuse, .. } = kept;
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    for dense in [false, true] {
        if dense && !every { continue }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h, mut i, mut j) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut carrier = cair_base::CarrierCapture::new(memory, base, state, &countries, cair_base::CarrierBuffers {
            bases: &mut a, registrations: &mut b, pools: &mut c, countries: &mut d, names: &mut e, indexed: &mut f, resolved: &mut g, country_terms: &mut h, aces: &mut i, forecasts: &mut j,
        });
        let carry: Option<&mut (dyn cair_base::RegistrationReuse + '_)> = if dense { Some(&mut *reuse) } else { None };
        let walk = cair_base::walk_registrations_with_carrier_planned(memory, base, state, cair_base::RegistrationBuffers { registrations, wings, resolved }, bases, &mut carrier, cair_base::SlotMode { dense }, carry);
        let lengths = carrier.lengths();
        out.push_str(&std::mem::take(&mut reuse.said));
        if every { registered(out, &walk, registrations, wings) }
        line!(out, "carrier", lengths.bases, lengths.registrations, lengths.pools, lengths.countries, lengths.names);
        for row in &a[..lengths.bases] {
            line!(out, "carrier base", row.base, row.countries, row.host_name.map(|name| name.map(|name| Text(&e[name.0..name.0 + name.1]))));
        }
        for row in &b[..lengths.registrations] { line!(out, "carrier registration", row.base, row.country, row.slot, row.fuel, row.pools) }
        for row in &c[..lengths.pools] { line!(out, "carrier pool", row) }
        for row in &d[..lengths.countries] { line!(out, "carrier country", row) }
    }
}

fn state_orders<M: Memory>(memory: &M, base: usize, state: usize, bases: &[cair_base::Row], kept: &mut Kept, out: &mut String) {
    let Kept { resolved, .. } = kept;
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    let Some(manager) = pointer(memory, state + STRATEGIC_AIR_MANAGER) else { return };
    let mut database = cair_base::PoolDatabase::default();
    for (row, list) in bases.iter().filter_map(|row| Some((row, row.state?))).flat_map(|row| [0x90, 0xa8, 0xc0].map(|list| (row, list))) {
        let Some(at) = Array::read(memory, manager + list, 8).and_then(|list| list.element(row.1, 8)).and_then(|at| pointer(memory, at)) else { continue };
        if list != 0x90 && at % 64 != 0 { continue }
        let (mut order, mut scratch) = (vec![Default::default(); 4096], vec![0; 4096 * 8]);
        let found = cair_base::state_country_order(memory, base, at, row.0, &countries, resolved, &mut order, &mut scratch);
        line!(out, "state order", at, found);
        let Ok(found) = found else { continue };
        line!(out, "state stands", cair_base::verify_country_occurrences(&countries, resolved, &order[..found]));
        for item in &order[..found] {
            line!(out, "state country", item);
            let Some(container) = Array::read(memory, at + cair_base::COUNTRY_CONTAINERS, 8).and_then(|list| list.element(item.slot, 8)).and_then(|at| pointer(memory, at)) else { continue };
            let Some(pools) = Array::read(memory, container + engine_native_parts::ccountry_air_container::POOLS, 8) else { continue };
            for nth in 0..pools.count.min(50) {
                let Some(pool) = pools.element(nth, 8).and_then(|at| pointer(memory, at)) else { continue };
                let Some(members) = Array::read(memory, pool + engine_native_parts::cair_wing_pool::WINGS, 8) else { continue };
                let registration = cair_base::CarrierIndexedCertificate { base: row.0.id, pointer: container, country: item.country, slot: item.slot };
                line!(out, "state pool", cair_base::state_pool_inputs_with_database(memory, base, registration, pool, members, 7, &countries, resolved, &mut database));
            }
        }
    }
    let wrong = [cair_base::CountryOccurrence { country: 1, slot: 2 }];
    line!(out, "state stands", cair_base::verify_country_occurrences(&countries, resolved, &wrong));
}

/// The game's state, the manager of bases and all that hangs on the bases of ships. A walk comes to these last, so that damage
/// everywhere never lets it get there.
fn centres(memory: &impl Memory, state: usize) -> Vec<usize> {
    let list = |at: usize| -> Vec<usize> {
        let Some(list) = Array::read(memory, at, 8) else { return Vec::new() };
        (0..list.count.min(400)).filter_map(|index| pointer(memory, list.element(index, 8)?)).collect()
    };
    let mut found = vec![state];
    let Some(manager) = pointer(memory, state + STRATEGIC_AIR_MANAGER) else { return found };
    found.push(manager);
    for base in list(manager + engine_native_parts::cstrategic_air_manager::STATELESS_AIR_BASES) {
        found.push(base);
        for container in list(base + cair_base::COUNTRY_CONTAINERS) {
            found.push(container);
            for pool in list(container + engine_native_parts::ccountry_air_container::POOLS) {
                found.push(pool);
                found.extend(pointer(memory, pool + engine_native_parts::cair_wing_pool::DEFINITION));
                found.extend(pointer(memory, pool + engine_native_parts::cair_wing_pool::OWNER));
                found.extend(list(pool + engine_native_parts::cair_wing_pool::WINGS));
            }
        }
    }
    found
}

const STRATEGIC_AIR_MANAGER: usize = engine_native::cgame_state::STRATEGIC_AIR_MANAGER;
fn pointer(memory: &impl Memory, address: usize) -> Option<usize> { engine_native_memory::read::<u64>(memory, address).map(|value| value as usize).filter(|&value| value != 0) }

fn number(memory: &impl Memory, address: usize) -> Option<i32> { engine_native_memory::read(memory, address) }

// ---- wings and their missions ----

fn wings<M: Memory>(memory: &M, base: usize, state: usize, every: bool, kept: &mut Kept, out: &mut String) -> Vec<cair_wing::Source> {
    let mut all = Vec::new();
    for (scored, slots) in [(true, 0..u32::MAX), (false, 0..u32::MAX), (false, 2..9), (true, 9..40)] {
        let whole = scored && slots.start == 0;
        if !whole && !every { continue }
        let mut transport = cair_wing::transport_operands::Pass::new(base, 1 << 15, &mut kept.transport);
        let _ = transport.ensure_capacity(1 << 15);
        let mut references = ScopedResolver::new(base);
        let (mut map, mut sources, mut names) = (Vec::new(), Vec::new(), Vec::new());
        let said = RefCell::new(String::new());
        let walk = cair_wing::walk_shared_game_score_buffers_with_owners(
            memory, base, state, slots, Buffer::Growing(&mut map), Buffer::Growing(&mut sources), None, scored,
            |wing, pool, row, admitted| {
                let said = &mut *said.borrow_mut();
                if whole {
                    // As the collector does: what was not read ahead is read by itself.
                    let crew = admitted.crew.or_else(|| Some([number(memory, wing + 0x80)?, number(memory, wing + engine_sites::after_strength(0x9c8))?]));
                    row.acquired_manpower = crew.map(|crew| crew[0]);
                    row.exile_country = crew.map(|crew| crew[1]);
                    let (mut used, mut required) = (names.len(), names.len());
                    let name = cair_wing::capture_name_growing(memory, wing, admitted.name_header, &mut names, &mut used, &mut required);
                    names.truncate(used);
                    row.name = name.ok();
                    line!(said, "wing name", name.map(|(start, len)| Text(&names[start..start + len])).map_err(|why| cair_wing::NameFailure::REASONS[why.index()]));
                    line!(said, "wing raid", transport.capture_prefetched(memory, wing, pool, admitted.pool_definition, admitted.raid_reference_raw, row));
                    row.replacement_setting = admitted.replacement_setting.or_else(|| engine_native_memory::read(memory, wing + engine_sites::after_strength(cair_wing::replacement::SETTING)));
                    row.fuel_inputs = Some(match &admitted.fuel {
                        Some(gathered) => cair_wing::fuel_inputs::from_gathered(memory, base, wing, row, gathered, &mut references),
                        None => cair_wing::fuel_inputs::capture(memory, base, wing, row, &mut references),
                    });
                }
                line!(said, "wing seen", wing, pool, row.id);
            },
            |wing, leaf| {
                let said = &mut *said.borrow_mut();
                // What `leaf` has read ahead is not compared: Rust reads the wings behind a damaged one without it. The figures are.
                line!(said, "wing score", wing, leaf.id, leaf.planes);
                line!(said, "wing figures", score::read_wing(memory, wing, leaf));
            },
            |slot, entry| line!(&mut *said.borrow_mut(), "wing owner", slot, entry),
        );
        drop(transport);
        out.push_str(&said.into_inner());
        line!(out, "wings", walk.shared.sources, if scored { walk.score } else { Outcome::Rows { len: 0 } }, walk.ended, kept.transport.failures);
        sources.truncate(len(walk.shared.sources));
        if whole { for row in &sources { line!(out, "wing", row) } all = sources; } else { for row in &sources { line!(out, "wing again", row.pointer, row.row.id, row.row.name) } }
    }
    if !all.is_empty() { kept.sources = all }
    let all = kept.sources.clone();
    for source in &all {
        let pool = cair_wing::equipment_pool(memory, base, source.pointer);
        line!(out, "wing more", cair_wing::read_cumulative(memory, source.pointer, &source.row), pool, cair_wing::read_wing_membership(memory, source.pointer, &source.row));
        for enemy in 0..3 { line!(out, "wing family", air_loss_sites::selected_family(memory, base, source.pointer, enemy)) }
    }
    all
}

fn regional<M: Memory>(memory: &M, base: usize, state: usize, sources: &[cair_wing::Source], kept: &mut Kept, out: &mut String) {
    let mut wings: Vec<_> = sources.iter().filter_map(|source| missions::WingIdentity::new(source.pointer, source.pool, &source.row).ok()).collect();
    wings.sort_by_key(|wing| wing.mission_pointer);
    for wing in wings.iter().step_by(7) { line!(out, "effective", wing.effective_country(), wing.mission_pointer, wing.region) }
    for carries in [false, true] {
        let (mut rows, mut failure) = (Vec::new(), missions::FailureContext::default());
        let outcome = if carries { missions::walk_carried(memory, base, state, &wings, Buffer::Growing(&mut rows), &mut failure, &mut kept.missions) }
            else { missions::walk_with_diagnostic(memory, base, state, &wings, &mut rows, &mut failure) };
        out.push_str(&std::mem::take(&mut kept.missions.said));
        if matches!(outcome, Outcome::Unavailable { .. }) { line!(out, "missions failed", failure) }
        all(out, "mission", outcome, &rows);
    }
}

// ---- what the game remembers of past fights ----

fn histories<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) -> Vec<(usize, u32, usize)> {
    let mut rows = Vec::new();
    let outcome = cloop_history::walk(memory, base, state, &mut rows);
    all(out, "history", outcome, &rows);
    for row in &rows[..len(outcome)] { line!(out, "history key", row.key()) }
    let mut roots = Vec::new();
    for (first, step) in [(1, 1), (0, 3), (2, 5)] {
        let mut some = Vec::new();
        let count = air_kamikaze::country_air_roots(memory, base, state, first, step, &mut some);
        line!(out, "air roots", count);
        if count.is_ok() { some.iter().for_each(|root| line!(out, "air root", root)); if step == 1 { roots = some } }
    }
    let slots: Vec<usize> = (0..roots.len()).filter(|&at| roots[at] != 0).collect();
    let roots: Vec<usize> = roots.into_iter().filter(|&root| root != 0).collect();
    if let Ok(countries) = ccountry::Reader::new(memory, base, state) {
        line!(out, "air owners", air_kamikaze::authenticate_roots(memory, base, &countries, &roots, |at| slots[at] as u32 + 1).map(|()| 0u8));
        line!(out, "air owners", air_kamikaze::authenticate_roots(memory, base, &countries, &roots, |at| at as u32).map(|()| 0u8));
        for slot in 1..countries.count() {
            let Ok(Some(country)) = countries.at(slot) else { continue };
            let done = air_kamikaze::task_force_combats(memory, base, country, |combat| { line!(out, "task force", combat); Ok(()) });
            line!(out, "task forces", slot, done.map(|()| 0u8));
        }
    }
    let mut found = Vec::new();
    let done = air_kamikaze::region_slots(memory, &roots, |root, region, history| { if history != 0 { found.push((roots[root], region, history)) } Ok(()) });
    line!(out, "history slots", done.map(|()| found.len()));
    let histories: Vec<usize> = found.iter().map(|found| found.2).collect();
    for (root, region, history) in &found { line!(out, "history slot", root, region, history) }
    let mut scratch = air_kamikaze::WindowScratch::new();
    let done = air_kamikaze::history_windows(memory, base, &histories, &mut scratch, |at, window, days, missing| {
        line!(out, "window", at, window);
        for (slot, day) in window.order() { line!(out, "window order", slot, day) }
        for day in days { line!(out, "window day", day) }
        for why in missing { line!(out, "window missing", why) }
        Ok(())
    });
    line!(out, "windows", done.map(|()| 0u8));
    let mut scratch = menu_history::Scratch::new();
    let mut fresh = Vec::new();
    let done = menu_history::capture(memory, base, &histories, &mut scratch, |at, menu| {
        match menu {
            Err(why) => line!(out, "menu", at, Err::<u8, _>(why)),
            Ok(menu) => {
                line!(out, "menu", at, menu.roll_up, menu.windows, menu.records.len());
                if at % 5 == 0 { for record in &menu.records { line!(out, "menu record", record, record.values) } }
                fresh.push((histories[at], menu));
            }
        }
        Ok(())
    });
    line!(out, "menus", done.map(|()| 0u8));
    let done = menu_history::capture_current(memory, base, &histories, &mut scratch, |at, current| {
        match current {
            Err(why) => line!(out, "menu now", at, Err::<u8, _>(why)),
            Ok(current) => {
                line!(out, "menu now", at, current.roll_up, current.windows, current.values);
                if let Some((_, menu)) = kept.menus.iter_mut().find(|menu| menu.0 == histories[at]) {
                    line!(out, "menu goes on", menu.apply_current(&current));
                    let last = menu.records.last().map(|record| (record.level, record.slot));
                    line!(out, "menu after", menu.windows, menu.records.len(), last, fresh.iter().any(|fresh| fresh.0 == histories[at] && fresh.1.records == menu.records));
                }
            }
        }
        Ok(())
    });
    line!(out, "menus now", done.map(|()| 0u8));
    for (nth, (_, menu)) in fresh.iter().enumerate().take(12) {
        let mut menu = menu.clone();
        for days in [1, 2, 40, 400] {
            line!(out, "menu moved", nth, menu.advance(days).map(|()| 0u8), menu.windows, menu.records.len());
            for record in menu.records.iter().step_by(17) { line!(out, "menu moved record", record, record.values.iter().fold(0i64, |sum, value| sum.wrapping_mul(31).wrapping_add(*value))) }
        }
    }
    kept.menus = fresh;
    found
}

fn losses<M: Memory>(memory: &M, base: usize, state: usize, sources: &[cair_wing::Source], found: &[(usize, u32, usize)], out: &mut String) {
    line!(out, "loss wings", air_loss_sites::wing_count(memory, base, state));
    let mut rows = Vec::new();
    let done = air_loss_sites::roster(memory, base, state, &mut rows);
    listed(out, "loss roster", done, &rows);
    let singleton = engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA).unwrap_or(0);
    let tags = |at: usize| [at, at + 4];
    for (nth, source) in sources.iter().enumerate().step_by(23) {
        let wing = source.pointer;
        // Where the game remembers fights, or somewhere else.
        let (receiver, region) = found.get(nth / 23 * 7 % found.len().max(1)).map_or((source.row.owner_pointer, nth as u32 % 200), |found| (found.0, found.1));
        for (enemy, cause) in [(0, 0), (1, 1), (0, 2), (1, 3), (2, 0), (0, 9)] {
            let family = air_loss_sites::selected_family(memory, base, wing, enemy).unwrap_or(3);
            let before = air_loss_sites::before(memory, base, state, receiver, region, enemy, cause, family);
            line!(out, "loss before", receiver, region, enemy, cause, before);
            if let Ok(before) = before { line!(out, "loss after", air_loss_sites::after_checked(memory, base, singleton, state, &before)) }
            line!(out, "loss", air_loss_sites::gather(memory, base, singleton, receiver, wing, source.row.region_pointer, enemy, cause, tags(wing + 0x7c)));
            line!(out, "loss opponent", air_loss_sites::opponent(memory, tags(wing + 0x7c), enemy));
        }
    }
    for family in [0, 3, 10, 17, 24, 30, 40, 44, 51, 58, 65, 71, 81, 88, 5] { for cause in -1..8 { line!(out, "loss columns", family, cause, air_loss_sites::selected_indices(family, cause)) } }
}

fn donors<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    let known: Vec<_> = (1..countries.count()).filter_map(|slot| countries.at(slot).ok().flatten()).collect();
    for chunk in known.chunks(participants::BATCH) {
        let pointers: Vec<usize> = chunk.iter().map(|country| country.pointer).collect();
        let mut diplomacy = vec![0; pointers.len()];
        let done = participants::diplomacy_pointers(memory, &pointers, &mut diplomacy);
        line!(out, "diplomacies", done.map(|()| 0u8));
        if done.is_err() { continue }
        let batch: Vec<_> = chunk.iter().zip(&diplomacy).map(|(country, &diplomacy)| (country.canonical_slot, country.pointer, diplomacy)).collect();
        let mut staged = Vec::new();
        let done = participants::headers(memory, base, countries.arrays()[1].count, &batch, |mut one| { one.offset = staged.iter().map(participants::Staged::bytes).sum(); staged.push(one) });
        listed(out, "participants", done, &staged);
        if done.is_err() { continue }
        let mut bytes = vec![0; staged.iter().map(participants::Staged::bytes).sum()];
        let done = participants::copy_entries(memory, &staged, &mut bytes);
        line!(out, "participant entries", done.map(|()| bytes.len() / 4));
        if done.is_err() { continue }
        let entries: Vec<u32> = bytes.chunks_exact(4).map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect();
        for one in &staged { participants::rows(one, &entries[one.offset / 4..], |row| line!(out, "participant", row)) }
    }
}

fn damages<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, kept: &mut Kept, out: &mut String) {
    let mut roots = Vec::new();
    let done = combat::visit_holders(memory, base, state, |root| { roots.push(root); Ok(()) });
    line!(out, "holders", done.map(|()| roots.len()));
    let reader = kept.combat.get_or_insert_with(combat::Reader::new);
    let mut holder = combat::Holder::default();
    for (nth, root) in roots.iter().enumerate() {
        line!(out, "holder", root);
        if nth % 50 == 0 {
            line!(out, "located", combat::locate(memory, base, state, root.country, root.address), combat::locate(memory, base, state, root.country, root.address + 8), combat::locate(memory, base, state, 60_000, root.address));
            reader.forget_variants();
        }
        for since in [None, Some(hour - 24), Some(hour + 1)] {
            let done = combat::read_holder_into(memory, base, root.address, since, reader, &mut holder);
            if done == Ok(()) && since.is_some() && holder.sides.iter().all(|side| side.records.is_empty()) { continue }
            line!(out, "fights", since, done.map(|()| holder.owner));
            if done.is_err() { continue }
            for side in &holder.sides {
                line!(out, "side", side.count, side.first, side.records.len());
                for r in &side.records {
                    line!(out, "fight", r.wing_id, r.date, r.planes, r.mission_mask, r.selection, r.classification, r.copied, r.attributed_country);
                    for channel in 0..2 { for damage in holder.damage(r, channel) { line!(out, "damage", channel, damage) } }
                    match holder.equipment(r) { Err(why) => line!(out, "equipment", Err::<u8, _>(why)), Ok(list) => for one in list { line!(out, "equipment", one) } }
                }
            }
        }
    }
}

// ---- raids ----

fn raids<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut parents, mut type_tokens, mut instances, mut show_for, mut cooldowns) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut type_memo = ccountry_raid_status::TypeTokens::empty();
    let walk = craid_system::walk(memory, base, state, craid_system::Buffers { parents: &mut parents, type_tokens: &mut type_tokens, instances: &mut instances, show_for: &mut show_for, cooldowns: &mut cooldowns, type_memo: &mut type_memo });
    all(out, "raid country", walk.parents, &parents);
    line!(out, "raids", walk.instances);
    for r in &instances[..len(walk.instances)] {
        line!(out, "raid", r, r.key());
        line!(out, "raid end", r.end_hour, r.end_hour_refusal, r.completion_country, r.completion_country_refusal);
        for one in &show_for[r.show_for_start..r.show_for_start + r.show_for_len] { line!(out, "raid shown for", one) }
    }
    all(out, "raid rest", walk.cooldowns, &cooldowns);
    if !matches!(walk.parents, Outcome::Unavailable { .. }) { out.push_str("raid kinds"); type_tokens[..walk.type_tokens_len].iter().for_each(|token| token.put(out)); out.push('\n') }

    for quiet in [false, true] {
        let memo = DefinitionMemo::try_with_capacity(64).unwrap();
        let (mut rows, mut speeds) = (Vec::new(), Vec::new());
        let walk = if quiet { speed::walk(memory, base, state, &memo, &mut rows, &mut speeds, &Quiet) } else { speed::walk(memory, base, state, &memo, &mut rows, &mut speeds, &()) };
        all(out, "raid speed", walk.outcome, &rows);
        for row in &rows[..len(walk.outcome)] { line!(out, "raid speed key", row.key()); for one in &speeds[row.transport_start..row.transport_start + row.transport_len] { line!(out, "raid transport", one) } }
    }
    for hour in [0, 100] { for end in [None, Some(0), Some(-1), Some(100), Some(40)] { for phase in -1..6 { for outcome in -1..6 { line!(out, "raid lives", speed::live(phase, outcome, end, hour)) } } } }

    let (mut rows, mut variants, mut amounts, mut tokens, mut archetypes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = raid_equipment::walk(memory, base, state, &mut rows, raid_equipment::Arenas { variants: &mut variants, amounts: &mut amounts, archetype_tokens: &mut tokens, archetype_amounts: &mut archetypes });
    all(out, "raid equipment", walk.outcome, &rows);
    for row in &rows[..len(walk.outcome)] {
        line!(out, "raid equipment key", row.key());
        for at in row.items_start..row.items_start + row.items_len { line!(out, "raid variant", variants[at], amounts[at]) }
        for at in row.archetypes_start..row.archetypes_start + row.archetypes_len { line!(out, "raid archetype", tokens[at], archetypes[at]) }
    }

    let mut rows = Vec::new();
    let outcome = tooltip::walk(memory, base, state, &mut rows);
    all(out, "raid operand", outcome, &rows);

}

fn launches<M: Memory>(memory: &M, base: usize, state: usize, times: usize, kept: &mut Kept, out: &mut String) {
    for (nth, certificate) in [None, Some((1, 2, 3)), Some((1, 2, 3)), Some((1, 2, 4))].into_iter().enumerate().take(times) {
        let memo = DefinitionMemo::try_with_capacity(4096).unwrap();
        let (mut essentials, mut countries, mut power, mut reservations, mut archetypes, mut sites, mut aces) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let buffers = launch::Buffers {
            memo: &memo, keys: &launch::Keys::FIXED, essentials: &mut essentials, countries: Buffer::Growing(&mut countries), command_power: Buffer::Growing(&mut power),
            reservations: Buffer::Growing(&mut reservations), archetypes: Buffer::Growing(&mut archetypes), sites: Buffer::Growing(&mut sites), aces: Buffer::Growing(&mut aces),
        };
        let selected = |slot: u32| nth % 2 == 0 || slot % 3 == 1;
        let walk = if nth == 0 { launch::walk(memory, base, state, buffers, &selected) } else {
            kept.volunteers.prepare(certificate);
            launch::walk_with_volunteer_air(memory, base, state, buffers, &selected, Some(&mut kept.volunteers))
        };
        all(out, "launch", walk.countries, &countries);
        if !matches!(walk.countries, Outcome::Unavailable { .. }) { for one in &reservations[..walk.reservations_len] { line!(out, "launch reserved", one) } }
        all(out, "launch power", walk.command_power, &power);
        all(out, "launch stock", walk.archetypes, &archetypes);
        all(out, "launch site", walk.sites, &sites);
        all(out, "launch ace", walk.aces, &aces);
    }
}

// ---- the score of the game, aces and orders ----

fn scores<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut fleets) = (Vec::new(), Vec::new());
    let walk = score::walk_country_inputs(memory, base, state, &mut rows, &mut fleets);
    line!(out, "score", walk.outcome, walk.slot_zero_null, walk.slot_zero_refusal);
    if !matches!(walk.outcome, Outcome::Unavailable { .. }) {
        for row in &rows[..walk.country_len] { line!(out, "score country", row) }
        for row in &fleets[..walk.fleet_len] { line!(out, "score fleet", row) }
    }
    line!(out, "score factors", score::read_multipliers(memory, base));
    let mut roots = Vec::new();
    if air_kamikaze::country_air_roots(memory, base, state, 0, 1, &mut roots).is_err() { return }
    for (slot, root) in roots.into_iter().enumerate() {
        for slot in [slot as u32, 0] {
            let mut sites = Vec::new();
            let read = score::read_first_sites_buffer(memory, base, slot, Some(root).filter(|&root| root != 0), Buffer::Growing(&mut sites));
            line!(out, "score sites", slot, match read.state { score::AirState::Unknown => read.error, score::AirState::Absent => "absent", score::AirState::Present => "present" });
            if matches!(read.state, score::AirState::Present) { for site in &sites[..read.len] { line!(out, "score site", site) } }
        }
    }
}

fn aces<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut names) = (Vec::new(), Vec::new());
    let walk = cace::walk(memory, base, state, &mut rows, &mut names);
    all(out, "ace", walk.outcome, &rows);
    if !matches!(walk.outcome, Outcome::Unavailable { .. }) { line!(out, "ace names", Text(&names[..walk.bytes_len])) }
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    for slot in (1..countries.count()).step_by(9) {
        let Ok(Some(country)) = countries.at(slot) else { continue };
        for (gender, index) in [(0, 0), (1, 3), (2, 1), (3, 0), (1, -1), (0, 9999)] {
            line!(out, "ace portrait", slot, gender, index, cace::portrait_sources(memory, base, country, gender, index));
        }
    }
}

fn commands<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    line!(out, "idler", command_inputs::idler_sites(base).map(|()| 0u8), command_inputs::in_game_idler(memory, base), command_inputs::paused(memory, base));
    if let Ok(Some(idler)) = command_inputs::in_game_idler(memory, base) { line!(out, "idler paused", command_inputs::idler_paused(memory, idler)) }
    for country in (0..260).chain([500, 60_000, u32::MAX]) {
        line!(out, "country", country, command_inputs::country_tag(memory, base, state, country), command_inputs::autonomous(memory, base, state, country));
        for actor in [0, country, country ^ 1, u32::MAX] { line!(out, "manual", command_inputs::manual_country(memory, base, state, country, actor), command_inputs::manual_country(memory, base, state, actor, country)) }
    }
    line!(out, "header", command_inputs::header(memory, state), command_inputs::header(memory, 0));
    line!(out, "player", command_inputs::player_at(memory, base, state).map(|player| (player.key, player.country, player.name)));
}

/// The orders and the people that a graft has made up. A person has no class.
fn orders<M: Memory>(memory: &M, base: usize, state: usize, orders: &[[u64; 4]], out: &mut String) {
    if orders.is_empty() { return }
    let inputs = command_inputs::Inputs::new(memory, base);
    if let Err(why) = &inputs { out.push_str(&format!("order buildings !{why}\n")) }
    for [at, class, player, actor] in orders {
        let at = *at as usize;
        line!(out, "header", command_inputs::header(memory, at));
        if *class == 0 { line!(out, "player", command_inputs::player_at(memory, base, at).map(|player| (player.key, player.country, player.name))); continue }
        let Ok(inputs) = &inputs else { continue };
        let Some(kind) = engine_executable::executable_tables::commands().ok().and_then(|tables| tables.kinds.iter().find(|kind| u64::from(kind.vtable) == *class)) else { continue };
        let owner = command_inputs::target(memory, base, state, inputs, at, kind.target, *player as u32 as i32, *actor as u32);
        line!(out, "order", class, player, actor, owner.map(|owner| match owner { command_inputs::Resolution::Country(country) => (0u32, country), command_inputs::Resolution::Automatic => (1, 0), command_inputs::Resolution::Unknown => (2, 0) }));
    }
}

/// Places in the game that no reader looks at, because only hooks use them.
fn places() -> String {
    let mut places: Vec<(&str, usize)> = Vec::new();
    for site in &command_inputs::SITES {
        places.push(("order", site.rva.0));
        places.extend(site.spans.iter().map(|&length| ("order length", length)));
    }
    places.extend(air_loss_sites::SITES.iter().map(|site| (site.name, site.rva.0)));
    places.extend(engine_air_history::air_history_mutations::MUTATIONS.iter().map(|site| (site.name, site.rva.0)));
    places.extend(engine_air_history::air_record_mutations::MUTATIONS.iter().map(|site| (site.name, site.rva.0)));
    places.extend(cair_wing::replacement::MUTATIONS.iter().map(|site| (site.name, site.rva.0)));
    places.extend([
        ("setting", cair_wing::replacement::SETTING), ("command wings", cair_wing::replacement::COMMAND_WINGS), ("fight", combat::VTABLE_RVA.0), ("prune", combat::PRUNE_RVA.0),
        ("fight wing", engine_air_history::sair_wing_combat_data::VTABLE_RVA.0), ("damage", engine_air_history::sdamage_entry::VTABLE_RVA.0), ("add damage", engine_air_history::sdamage_entry::UPDATE_RVA.0),
        ("country score", score::COUNTRY_SCORE_MULTIPLIER_RVA.0), ("army score", score::ARMY_SCORE_MULTIPLIER_RVA.0), ("navy score", score::NAVY_SCORE_MULTIPLIER_RVA.0),
        ("air score", score::AIR_SCORE_MULTIPLIER_RVA.0), ("industry score", score::INDUSTRY_SCORE_MULTIPLIER_RVA.0), ("province score", score::PROVINCE_SCORE_MULTIPLIER_RVA.0),
    ]);
    places.iter().map(|(name, at)| format!("place {name} {at}\n")).collect()
}

// ---- the runs ----

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["trace", exe, trace, captures, seeds, rate, out] => {
            let (seeds, rate): (u64, u64) = (seeds.parse()?, rate.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut kept = Kept::new();
            to.write_all(places().as_bytes())?;
            replay(exe, trace, captures.parse()?, |memory, base, state, at, is_last| {
                let mut text = format!("hour {at}\n");
                hour(&Damaged { inner: memory, seed: 0, rate, within: 0..usize::MAX }, base, state, at, true, &mut kept, &mut text);
                to.write_all(text.as_bytes())?;
                let holes = std::mem::take(&mut memory.told.borrow_mut().holes);
                let centres = centres(memory, state);
                for seed in 1..=if is_last { seeds } else { 0 } {
                    let mut text = format!("seed {seed}\n");
                    // Every second time the damage lies around one object, and heavily.
                    let centre = centres[(mixed(seed, 77) % centres.len() as u64) as usize] & !7;
                    let (rate, within) = if seed % 2 == 0 { (12, centre - 64..centre + 0x600) } else { (rate, 0..usize::MAX) };
                    hour(&Damaged { inner: memory, seed, rate, within }, base, state, at, true, &mut kept, &mut text);
                    to.write_all(text.as_bytes())?;
                }
                memory.told.borrow_mut().holes = holes;
                Ok(())
            })
        }
        ["made", exe, trace, captures, count, seeds, rate, file, out] => {
            let (count, seeds, rate): (u64, u64, u64) = (count.parse()?, seeds.parse()?, rate.parse()?);
            let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut kept = Kept::new();
            let classes = grafts::Classes::read(std::path::Path::new(exe))?;
            replay(exe, trace, captures.parse()?, |memory, base, state, at, is_last| {
                let mut made = Vec::new();
                for nth in 1..=if is_last { count } else { 0 } {
                    let graft = grafts::graft(memory, base, state, at, nth, &classes);
                    grafts::write(&graft, &mut made);
                    kept.orders = graft.orders.clone();
                    for seed in 0..=seeds {
                        let mut text = format!("graft {nth} seed {seed}\n");
                        hour(&Damaged { inner: &graft.memory, seed: if seed == 0 { 0 } else { nth * 1000 + seed }, rate, within: grafts::AREA }, base, state, at, seed == 0, &mut kept, &mut text);
                        to.write_all(text.as_bytes())?;
                    }
                }
                if is_last { std::fs::write(file, &made)? }
                memory.told.borrow_mut().holes.clear();
                Ok(())
            })
        }
        _ => Err("usage: air trace GAME_EXE TRACE CAPTURES SEEDS RATE OUT | made GAME_EXE TRACE CAPTURES GRAFTS SEEDS RATE FILE OUT".into()),
    }
}

/// Calls `each` at every hour that was read whole, with whether it is the last one.
fn replay(exe: &str, trace: &str, captures: u32, mut each: impl FnMut(&Replayed, usize, usize, i32, bool) -> Result<(), Box<dyn Error>>) -> Result<(), Box<dyn Error>> {
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let mut memory = Replayed::default();
    let (mut done, mut holes) = (0, std::collections::BTreeSet::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        done += 1;
        each(&memory, base, step.long(0) as usize, step.hour, done == captures)?;
        for hole in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert(hole); }
        if done == captures { break }
    }
    if done != captures { return Err(format!("the trace has {done} captures").into()) }
    for (address, len) in &holes { eprintln!("{address} {len}") }
    Ok(())
}
