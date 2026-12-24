use crate::{Found, Put, Text, all, len, line, listed, pointers, rows, word};
use engine_native::{
    ccountry, cfleet, creference_registry::ScopedResolver, cship, cstrategic_navy, ctask_force, cweather_manager, naval_air_details, naval_combat_details, naval_combat_hit, naval_member_details, naval_ship_modifier_inputs,
};
use engine_native_memory::{Memory, modifier_cache::Value, read, walk::{Buffer, Outcome}};
use engine_native_naval::{
    cnaval_base, country_naval_movement_inputs as movement, csunk_ship_info, naval_management as management, naval_mine_inputs as mines,
    naval_mission_inputs as missions, naval_modifier_trees as trees, naval_patrol_inputs as patrol,
};
use engine_naval_history::{
    cnaval_accident_report, cnaval_combat_air_entry, cnaval_combat_result_side as side, cnaval_combat_results as results, cnaval_combat_ship_entry as ships, cnaval_region_dominance, csunk_convoy_info,
    naval_combat_air_base_wings as base_wings, naval_combat_transfers as transfers, naval_result_sources as sources,
};

rows! {
    cnaval_base::Row: province country level healthy_level countries_start countries_len countries_unreadable;
    ccountry::launch_sources::LaunchNavalBase: base_province country;
    management::TaskSettings: repair_mode repair_split repair_target auto_reinforcement refit_variant refit_after_repair composition_token merge_after_repair;
    management::CompositionEntry: sub_unit role definition amount;
    management::BaseSettings: priority dockyards;
    missions::Operands: stat_block location id kind mission_owner region raiding_factor range_base fuel underway replenishment expeditionary_owner local leader headquarters range_fleet range convoys;
    missions::Presence: positive total;
    patrol::Operands: target target_live progress chance surface_detection carrier_detection submarine_detection carrier_submarine_detection surface_visibility submarine_visibility formation_class radar_cache air_cache;
    patrol::Context: leader headquarters local_detection region;
    trees::Request: accumulator receiver kind owner sub combat side battle_slot ordinal scope;
    cnaval_accident_report::Record: kind ordinal mine_owner region equipment damage sunk ship owner expire_hour;
    results::Row: id province result_hour retire_hour category flag_a flag_b subtype readiness winning_side losing_side province_ordinal;
    results::MemberRow: result member presence_value ordinal side;
    results::CountryRow: result country ordinal list;
    cnaval_region_dominance::Row: region region_slot country current base_target target individual_ratio previous decline_from;
    csunk_convoy_info::Row: month killer_country owner_country convoys ordinal;
    base_wings::Row: base wings_start wings_len;
    transfers::CombatTransfers: combat transfers;
    transfers::TransferUnits: transfer units;
    sources::Inputs: game_hour result combat registered port_strike naval_strike;
    engine_native::naval_combat_air_hit::Row: variant count country;
    naval_ship_modifier_inputs::SourceRow: scope index selector reference weights movement dynamic_keys terms accumulator;
    naval_ship_modifier_inputs::ModifierTerm: key raw metadata_flags feature_selector;
}
macro_rules! design { ($out:expr, $design:expr) => {{ let own = $design; own.variant.put($out); own.surface_detection.put($out); own.sub_detection.put($out); own.visibility.put($out); own.maximum_speed.put($out) }} }
impl Put for missions::RaidingGrid {
    fn put(&self, out: &mut String) {
        self.active.put(out); self.region.put(out); self.spotting.put(out); self.targets.put(out); self.target.country.put(out); self.target.convoys.put(out); self.target.invasion.put(out);
        design!(out, self.design);
        self.source_speed.base.put(out); self.source_speed.terrain_class.put(out)
    }
}
impl Put for csunk_ship_info::TextRange { fn put(&self, out: &mut String) { self.start.put(out); self.len.put(out) } }
rows! {
    csunk_ship_info::Record: ship_name attribution_name class_name attribution_class_name victim_country attacker_country sink_hour class_token attribution_class_token attribution_class_present model_level victim_equipment_variant damage_source_reference province province_present battle cause_record assisted_kill;
}
impl Put for naval_combat_hit::Row {
    fn put(&self, out: &mut String) { self.target_slot.put(out); Text(self.target_name.as_bytes()).put(out); self.convoy.put(out); self.damage.put(out); self.denominator.put(out); self.last_hit.put(out) }
}

pub fn places(base: usize, out: &mut String) {
    for caller in sources::CONSTRUCTOR_CALLERS {
        let at = engine_sites::at(base, caller).unwrap_or(0);
        line!(out, "birth", sources::constructor_caller(base, at) as u8, sources::constructor_caller(base, at + 5) as u8, sources::constructor_caller(base, at + 6) as u8);
    }
    for site in sources::SITES { line!(out, "site", site.rva.0, site.span) }
    for (name, rva) in mines::WRITERS { out.push_str(&format!("writer {} {name}\n", rva.0)) }
    for kind in missions::MISSION_KINDS { line!(out, "mission kind", kind) }
    for token in patrol::SAVE_TOKENS.into_iter().chain(patrol::CACHE_SAVE_TOKENS) { line!(out, "patrol token", token.id()) }
    for (count, part) in [(0, 0), (1, 0), (1, 5), (24, 23), (25, 1), (330, 7), (330, 23), (331, 23), (331, 24)] { line!(out, "slice", mines::slice(count, part).map(|slice| (slice.start, slice.end))) }
    for (count, region) in [(0, 0), (1, 0), (24, 23), (25, 24), (330, 7), (330, 329), (330, 330)] { line!(out, "region slice", mines::region_slice(count, region)) }
}

pub fn naval<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, found: &Found, out: &mut String) {
    let mut observed = Vec::new();
    let (mut rows, mut countries) = (Vec::new(), Vec::new());
    let walk = cnaval_base::walk_observed(memory, base, state, &mut rows, &mut countries, |pointer, _| observed.push(pointer));
    all(out, "naval base", walk.outcome, &rows);
    if let Outcome::Rows { .. } = walk.outcome {
        line!(out, "naval base countries", walk.countries);
        for country in &countries[..walk.countries] { line!(out, "allowed", country) }
        for (nth, pointer) in observed.iter().enumerate() {
            line!(out, "observed", pointer);
            if nth % 5 != 0 { continue }
            let mut queue = Vec::new();
            line!(out, "base settings", management::base_settings(memory, base, *pointer, &mut queue));
            for handle in &queue { line!(out, "queued", handle) }
        }
    }
    for id in found.countries.iter().map(|country| country.id).chain([0, 9999]).take(12) { match cnaval_base::country_text(memory, base, state, id) { Ok(text) => line!(out, "country text", Text(&text)), Err(why) => line!(out, "country text", why) } }

    let reader = movement::Reader::new(memory, base, state);
    let slots = reader.bounds().navy_slots;
    line!(out, "navy slots", slots);
    let count = slots.unwrap_or(0);
    for slot in [0, 1, count / 2, count.saturating_sub(1), count] { line!(out, "navy at", reader.observe_navy(slot as u32).map(|navy| (navy.slot, navy.present, navy.ledger_navy()))) }
    let (mut whole, mut told, mut is_there) = (String::new(), None, false);
    let navies = word(memory, state + engine_native::cgame_state::STRATEGIC_NAVY_MANAGER).and_then(|manager| word(memory, manager + 8)).unwrap_or(0);
    reader.observe_navies_range(count, |slot, navy| {
        if told.is_some() { return }
        is_there |= read::<u64>(memory, navies + slot as usize * 8).is_some();
        match navy { Err(why) => line!(&mut whole, "navy", slot, why), Ok(mut navy) => navy_inputs(memory, base, slot, &mut navy, &mut whole) }
        if (slot + 1) % 64 == 0 { if !is_there && slot as usize + 1 < count { told = Some(slot as usize + 1) } is_there = false }
    });
    out.push_str(&whole);
    line!(out, "navies told", told.unwrap_or(count));

    let (mut rows, mut text) = (Vec::new(), Vec::new());
    let walk = csunk_ship_info::walk(memory, base, state, hour, &mut rows, &mut text);
    all(out, "sunk ship", walk.outcome, &rows);
    if let Outcome::Rows { .. } = walk.outcome { line!(out, "sunk ship text", Text(&text[..walk.bytes_len])) }

    line!(out, "decay slice", mines::event_decay_slice(memory, base));
    for &navy in &found.navies { navy_lists(memory, base, navy, out) }
    let mut resolver = ScopedResolver::new(base);
    for (nth, &task) in found.tasks.iter().enumerate() { task_force(memory, base, state, nth, task, &mut resolver, out) }
    if let Ok(countries) = ccountry::Reader::new(memory, base, state) {
        let mut designs = missions::ConvoyDesigns::default();
        for id in found.countries.iter().map(|country| country.id).chain([0, 9999]).chain(found.countries.iter().take(3).map(|country| country.id)) { out.push_str("convoy design"); id.put(out); design!(out, designs.read(memory, base, &countries, id)); out.push('\n') }
    }
    match cweather_manager::Reader::new(memory, base, state) {
        Ok(weather) => for region in [0, 1, 2, 7, 40, 90, 4000] {
            let mut values = [Value::default(); 9];
            let done = missions::region_weather(memory, &weather, region, &mut values);
            line!(out, "region weather", region, done, values);
        },
        Err(why) => line!(out, "region weather", why),
    }
    for country in &found.countries { line!(out, "repair factories", word(memory, country.pointer + ccountry::PRODUCTION_STATUS).map(|at| management::max_factories_for_repair(memory, at))) }

    match trees::Definitions::<4>::requested(memory, base, [1, 0x11, 0x24, 0x100]) {
        Ok(definitions) => for (nth, country) in found.countries.iter().enumerate() {
            if nth % 9 == 0 { tree(memory, country.pointer + trees::COUNTRY_TREE, &definitions, true, out) }
        },
        Err(why) => line!(out, "tree definitions", why),
    }
    line!(out, "tree definitions", trees::Definitions::<2>::requested(memory, base, [5, 5]).map(|_| ()));
    match <trees::Definitions>::read(memory, base) {
        Ok(definitions) => for (nth, country) in found.countries.iter().enumerate() {
            if nth % 13 == 0 { tree(memory, country.pointer + trees::COUNTRY_TREE, &definitions, false, out) }
        },
        Err(why) => line!(out, "tree definitions", why),
    }
}

fn tree<M: Memory, const N: usize>(memory: &M, root: usize, definitions: &trees::Definitions<N>, both: bool, out: &mut String) {
    for nonzero in [false, true] {
        if nonzero && !both { continue }
        let (mut nodes, mut text, mut stack) = (Vec::new(), Vec::new(), Vec::new());
        let done = if nonzero { trees::capture_nonzero_tree(memory, root, definitions, &mut nodes, &mut text, &mut stack) } else { trees::capture_tree(memory, root, definitions, &mut nodes, &mut text, &mut stack) };
        line!(out, "tree", nonzero, done.map(|()| nodes.len()));
        if done.is_err() { continue }
        for node in &nodes { line!(out, "node", node.children, Text(&text[node.name[0]..node.name[0] + node.name[1]]), node.values) }
    }
}

fn navy_inputs<M: Memory>(memory: &M, base: usize, slot: u32, navy: &mut movement::NavyInputs, out: &mut String) {
    line!(out, "navy", slot, navy.slot, navy.present, navy.ledger_navy());
    if let Ok(own) = navy.ledger_navy() {
        line!(out, "navy missions", navy.registered_missions().or_else(|| read::<u32>(memory, own + cstrategic_navy::REGISTERED_MISSIONS + 12)));
        let map = match navy.presence_bytes() { Some(bytes) => missions::PresenceMap::from_bytes(bytes), None => missions::PresenceMap::read(memory, own) };
        presences(memory, map, out);
        let mut hubs = Vec::new();
        let done = match navy.hubs_array() { Some(list) => missions::navy_hubs_array_buffer(memory, list, Buffer::Growing(&mut hubs)), None => missions::navy_hubs_buffer(memory, own, Buffer::Growing(&mut hubs)) };
        listed(out, "navy hub", done.map(|_| ()), &hubs[..done.unwrap_or(0)]);
    }
    let regions = navy.take_ledger_regions();
    line!(out, "ledger", regions);
    if let Ok(regions) = regions { ledger(memory, regions, out) }
    line!(out, "ledger again", navy.take_ledger_regions());
    let (mut scratch, mut rows) = (Vec::new(), Vec::new());
    let capture = navy.capture_launch(memory, base, &mut scratch, &mut rows);
    match capture.provider {
        Ok(ccountry::launch_sources::NavalProvider::NativeNull) => line!(out, "launch null", capture.required),
        Ok(ccountry::launch_sources::NavalProvider::Bases(count)) => { line!(out, "launch", capture.required, count); for row in &rows[..count] { line!(out, "launch base", row) } }
        Err(why) => line!(out, "launch", why),
    }
    line!(out, "launch again", navy.capture_launch(memory, base, &mut scratch, &mut rows).provider.map(|_| ()));
    navy.clear();
    line!(out, "cleared", navy.present, navy.ledger_navy());
}
fn presences<M: Memory>(memory: &M, map: Result<missions::PresenceMap, &'static str>, out: &mut String) {
    let map = match map { Ok(map) => map, Err(why) => return line!(out, "presence", why) };
    let slots: Vec<u32> = (0..330).step_by(7).chain([5000]).collect();
    for &slot in &slots { let found = map.presence(memory, slot); if found != Ok(None) { line!(out, "presence", slot, found) } }
    let mut batch = vec![None; slots.len()];
    let done = map.presences_batch(memory, &slots, &mut batch);
    line!(out, "presences", done);
    if done.is_ok() { for found in batch.iter().flatten() { line!(out, "presences", found) } }
}
fn ledger<M: Memory>(memory: &M, regions: engine_native_memory::cpdx_array::Array, out: &mut String) {
    let mut text = String::new();
    let done = missions::ledger_regions_in(memory, regions, |region, list| {
        if list.count == 0 { return Ok(()) }
        let mut own = vec![0; list.count as usize];
        line!(&mut text, "region missions", region, list.count);
        match missions::ledger(memory, list, &mut own) { Ok(count) => for mission in &own[..count.min(own.len())] { line!(&mut text, "region mission", mission) }, Err(why) => line!(&mut text, "region mission", why) }
        Ok(())
    });
    if done.is_ok() { out.push_str(&text) }
    line!(out, "ledger regions", done);
}

fn navy_lists<M: Memory>(memory: &M, base: usize, navy: usize, out: &mut String) {
    let list = mines::header(memory, navy);
    line!(out, "mines", navy, list, mines::event_count(memory, navy));
    if let Ok(list) = list {
        for part in [0, 1, 7, 13, 23, 24] {
            let mut own = Vec::new();
            let done = mines::capture_slice(memory, list, part, &mut own);
            listed(out, "mine", done.map(|_| ()), &own[..done.unwrap_or(0)]);
        }
    }
    line!(out, "repair dockyards", management::repair_dockyards(memory, navy));
    let mut reports = Vec::new();
    let done = cnaval_accident_report::capture(memory, base, navy, &mut reports);
    listed(out, "accident", done.map(|_| ()), &reports[..done.unwrap_or(0)]);
    let mut seen = 0;
    line!(out, "ledger count", missions::ledger_regions(memory, navy, |_, list| { seen += list.count; Ok(()) }).map(|()| seen));
}

fn task_force<M: Memory>(memory: &M, base: usize, state: usize, nth: usize, v: cfleet::TaskForceVisit, resolver: &mut ScopedResolver, out: &mut String) {
    line!(out, "task", v.task, v.id, v.kind, management::task_settings(memory, base, state, v.task), management::automated_homebase(memory, v.fleet));
    for at in [management::REQUIREMENTS, management::FULFILLMENT] {
        let mut entries = Vec::new();
        let done = management::composition(memory, base, v.task + at, &mut entries);
        listed(out, "wanted", done, &entries);
    }
    let mut children = Vec::new();
    let done = management::repair_children(memory, v.task + management::REPAIR_CHILDREN, &mut children);
    listed(out, "repair child", done, &children);
    for ship in pointers(memory, v.task + ctask_force::SHIPS) { line!(out, "refit line", management::ship_refit_line(memory, base, ship)) }

    let (mut hq, mut header, mut owner, mut selectors) = (Vec::new(), None, None, missions::OriginalSelectors::default());
    let operands = missions::read_task_force_transport_observed_buffer_with_stats(memory, base, v, Buffer::Growing(&mut hq), &mut header, &mut owner, &mut selectors);
    line!(out, "operands", operands);
    line!(out, "selectors", header.map(|header| header.map(|header| Text(&header).0.to_vec()).map(Owned)), owner, selectors.stats, selectors.location);
    let officers = operands.map_or(0, |operands| operands.headquarters);
    for officer in &hq[..officers] { line!(out, "officer", officer) }
    line!(out, "raiding", missions::read_raiding_grid(memory, base, v, resolver));
    let speed = missions::read_source_speed(memory, operands.ok().map(|operands| operands.stat_block));
    line!(out, "source speed", speed.base, speed.terrain_class);

    let resolve = |handle: u64| crate::found(memory, base, handle);
    line!(out, "leader", missions::fleet_leader(memory, base, v.leader, &resolve));
    let mut values = [Value::default(); 9];
    let done = missions::leader_modifiers(memory, base, v.leader, &resolve, &mut values);
    line!(out, "leader modifiers", done);
    if done.is_ok() { line!(out, "leader modifiers", values) }
    for officer in &hq[..officers] {
        line!(out, "officer sources", missions::headquarters_sources(memory, base, *officer, &resolve));
        let mut values = [[Value::default(); 9]; 4];
        let done = missions::headquarters_modifiers(memory, base, *officer, &resolve, &mut values);
        line!(out, "officer modifiers", done);
        if done.is_ok() { line!(out, "officer modifiers", values) }
    }

    let header = patrol::read_header(memory, base, v);
    line!(out, "patrol header", header.map(|header| Owned(header.to_vec())), patrol::read_owner(memory, base, v, header), patrol::read_owner(memory, base, v, Err("no header")));
    line!(out, "patrol", patrol::read_member_observed_stats(memory, base, v, None, None, nth % 2 == 0, resolver));
    line!(out, "patrol", patrol::read_member_observed_stats(memory, base, v, Some(header), selectors.stats, nth % 3 == 0, resolver));
    line!(out, "patrol", patrol::read_member_observed_stats(memory, base, v, Some(Err("gone")), Some(Err("gone")), true, resolver));
    for location in [None, selectors.location, Some(Err("gone"))] {
        let mut hq = Vec::new();
        let context = patrol::read_context_with_location(memory, base, v, location, Buffer::Growing(&mut hq));
        line!(out, "patrol context", context);
        for officer in &hq[..context.headquarters.unwrap_or(0)] { line!(out, "officer", officer) }
    }
}
struct Owned(Vec<u8>);
impl Put for Owned { fn put(&self, out: &mut String) { Text(&self.0).put(out) } }

pub fn battles<M: Memory>(memory: &M, base: usize, state: usize, found: &Found, out: &mut String) {
    let mut rows = Vec::new();
    let outcome = cnaval_region_dominance::walk(memory, base, state, &mut rows);
    all(out, "dominance", outcome, &rows);
    let mut rows = Vec::new();
    let outcome = csunk_convoy_info::walk(memory, base, state, &mut rows);
    all(out, "sunk convoy", outcome, &rows);

    let mut handles = base_wings::UniqueHandles::default();
    for (nth, &handle) in found.bases.iter().enumerate() { if nth % 7 == 0 { handles.try_insert(handle).unwrap() } if nth % 21 == 0 { handles.try_insert(handle).unwrap() } }
    line!(out, "handles", handles.len());
    let (mut rows, mut wings) = (Vec::new(), Vec::new());
    let walk = base_wings::walk(memory, base, &handles, &mut rows, &mut wings);
    all(out, "base wings", walk.outcome, &rows);
    if let Outcome::Rows { .. } = walk.outcome { for wing in &wings[..walk.wings_len] { line!(out, "base wing", wing) } }

    let (mut combats, mut transfer_handles, mut units, mut unit_handles) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = transfers::walk(memory, base, state, transfers::Buffers { combats: &mut combats, transfer_handles: &mut transfer_handles, transfers: &mut units, unit_handles: &mut unit_handles });
    all(out, "combat transfers", walk.combats, &combats);
    all(out, "transfer units", walk.transfers, &units);
    if let (Outcome::Rows { .. }, Outcome::Rows { .. }) = (walk.combats, walk.transfers) {
        let ends = |spans: Vec<[usize; 2]>| spans.iter().map(|span| span[0] + span[1]).max().unwrap_or(0);
        for handle in &transfer_handles[..ends(combats[..len(walk.combats)].iter().map(|row| row.transfers).collect())] { line!(out, "transfer", handle) }
        for handle in &unit_handles[..ends(units[..len(walk.transfers)].iter().map(|row| row.units).collect())] { line!(out, "unit", handle) }
    }

    let (mut records, mut slots, mut members, mut countries) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = results::walk(memory, base, state, &mut records, &mut slots, &mut members, &mut countries);
    all(out, "result", walk.records, &records);
    all(out, "result member", walk.members, &members);
    all(out, "result country", walk.countries, &countries);
    line!(out, "creation hour", sources::creation_hour(memory, base), sources::population(memory, base));
    let mut own = Vec::new();
    let done = results::visit_sources(memory, base, state, |source| { own.push(source); Ok(()) });
    line!(out, "result sources", done);
    for source in if done.is_ok() { own } else { Vec::new() } {
        line!(out, "result source", source.pointer, source.id);
        for combat in combats_of(memory, base, state).into_iter().chain([word(memory, source.pointer + 0x160).unwrap_or(0), 0]) { line!(out, "result inputs", sources::read_inputs(memory, base, source.pointer, combat)) }
        let mut kept = Influences::default();
        for at in [results::FIRST_SIDE, results::SECOND_SIDE] { result_side(memory, base, source.pointer + at, &mut kept, out) }
    }
    enumerate(memory, base, state, out);
}
fn combats_of<M: Memory>(memory: &M, base: usize, state: usize) -> Vec<usize> {
    let (mut combats, mut members, mut groups) = (Vec::new(), Vec::new(), Vec::new());
    let walk = engine_native::cnaval_combat::walk_timed(memory, base, state, &mut combats, &mut members, &mut groups, |_| 0).capture;
    combats[..len(walk.combats)].iter().take(2).filter_map(|row| crate::found(memory, base, row.id).ok().flatten()).collect()
}

fn is_long_staff<M: Memory>(memory: &M, side: usize) -> bool {
    let (Some(begin), Some(end)) = (read::<u64>(memory, side + 0x60), read::<u64>(memory, side + 0x68)) else { return false };
    end.checked_sub(begin).is_some_and(|bytes| bytes > 1 << 20)
}

#[derive(Default)]
struct Influences { rows: Vec<naval_ship_modifier_inputs::SourceRow>, terms: Vec<naval_ship_modifier_inputs::ModifierTerm>, lengths: [usize; 2] }

fn result_side<M: Memory>(memory: &M, base: usize, pointer: usize, kept: &mut Influences, out: &mut String) {
    if is_long_staff(memory, pointer) { return line!(out, "result side", "staff too long to ask Rust for it") }
    match side::capture_details(memory, base, pointer) {
        Ok(row) => { line!(out, "result side", row.leader, row.hq_leader, row.hq_influences.len()); for influence in &row.hq_influences { line!(out, "influence", influence) } }
        Err(why) => line!(out, "result side", why),
    }
    let (before, mut lengths, mut required) = (kept.lengths, kept.lengths, [0; 2]);
    let done = side::capture_influences(memory, base, pointer, &mut naval_ship_modifier_inputs::InfluenceBuffers { sources: &mut kept.rows, terms: &mut kept.terms, lengths: &mut lengths, required: &mut required });
    line!(out, "influences", done);
    if done.is_ok() { kept.lengths = lengths; for row in &kept.rows[before[0]..lengths[0]] { line!(out, "influence source", row) } for row in &kept.terms[before[1]..lengths[1]] { line!(out, "influence term", row) } }
    for air in [false, true] {
        let mut entries = Vec::new();
        let done = side::visit_entries(memory, base, pointer, air, |ordinal, entry| { entries.push((ordinal, entry)); Ok(()) });
        line!(out, "entries", air, done);
        if done.is_err() { continue }
        let (mut air_hits, mut naval_hits, mut lengths) = (Vec::new(), Vec::new(), [0; 2]);
        for (ordinal, entry) in entries {
            let before = lengths;
            let mut buffers = ships::HitBuffers { air_hits: &mut air_hits, naval_hits: &mut naval_hits, lengths, required: [0; 2] };
            line!(out, "entry", ordinal, entry);
            if air {
                match cnaval_combat_air_entry::capture_details(memory, base, entry, &mut buffers) {
                    Ok(row) => line!(out, "air entry", row.variant, row.variant_summary_inputs, row.initial_planes, row.current_planes, row.lost_planes, row.country, Text(row.name.as_bytes()), row.naval_hits, row.air_hits),
                    Err(why) => { line!(out, "air entry", why); continue }
                }
            } else {
                let handle = read::<u64>(memory, entry + ships::HANDLE).unwrap_or(0);
                line!(out, "other entry", ships::capture_details(memory, base, entry, handle ^ 1, &mut ships::HitBuffers { air_hits: &mut Vec::new(), naval_hits: &mut Vec::new(), lengths: [0; 2], required: [0; 2] }).map(|_| ()));
                match ships::capture_details(memory, base, entry, handle, &mut buffers) {
                    Ok(row) => line!(out, "ship entry", row.member, row.owner, row.subunit_index, row.formation_type, row.build_cost_ic, row.strength_ratio, row.pride, row.is_convoy, Text(row.name.as_bytes()),
                        Text(row.type_name.as_bytes()), Text(row.sprite.as_bytes()), Text(row.sunk_by.as_bytes()), row.variant, row.convoy_client, row.convoy_index, row.naval_hits, row.air_hits),
                    Err(why) => { line!(out, "ship entry", why); continue }
                }
            }
            lengths = buffers.lengths;
            for row in &air_hits[before[0]..lengths[0]] { line!(out, "air hit", row) }
            for row in &naval_hits[before[1]..lengths[1]] { line!(out, "naval hit", row) }
        }
    }
}

fn enumerate<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut damage, mut air_hits, mut naval_hits, mut planes, mut plane_air_hits, mut plane_naval_hits, mut kills) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut sources, mut terms, mut commanders, mut timed, mut units, mut countries) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut sea, mut damage_sources, mut wing_types, mut wings) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut details, mut members, mut groups) = (Vec::new(), Vec::new(), Vec::new());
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
    let walk = naval_combat_details::walk_details_timed(memory, base, state, Buffer::Growing(&mut details), &mut members, &mut groups, &mut buffers, |_| 0).capture;
    let (planes_len, sources_len) = (buffers.planes_len, buffers.weapon_lengths[0]);
    line!(out, "tree battles", walk.combats, walk.participants);
    if !matches!((walk.combats, walk.participants), (Outcome::Rows { .. }, Outcome::Rows { .. })) { return }
    let mut requests = Vec::new();
    let done = trees::enumerate(memory, base, state, &details[..len(walk.combats)], &members[..len(walk.participants)], &planes[..planes_len], &sources[..sources_len], &mut |request| { requests.push(request); Ok(()) });
    listed(out, "tree wanted", done, &requests);
}
