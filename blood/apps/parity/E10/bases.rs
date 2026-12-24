use crate::{Found, Put, Text, all, len, line, listed, rows, word};
use engine_fuel::{ccountry_fuel_status as status, fuel_awards as awards, fuel_demand as demand};
use engine_map_air::{
    foreign_homebase_node, map_air_base_reference as reference, map_air_carrier_operands as carrier, map_air_country_region_modifier as country_region, map_air_rocket_slots,
    map_air_sortie_inputs::{self as sortie, patrol}, map_air_supply, radar_group,
};
use engine_native::{ccountry, corders_group, cstrategic_region, craid_target};
use engine_native_memory::{Memory, country_identity::Country, read, walk::{Buffer, Outcome}};
use engine_raid_inputs::{raid_air_scores as scores, raid_facilities, raid_intel_inputs as intel, raid_path_memo as memo, raid_state_inputs as inputs, raid_target_statuses};

rows! {
    foreign_homebase_node::Row: country ordinal province supply start penalty added_penalty duration hours decay base source_start source_len;
    reference::BaseReference: object state province host kind;
    carrier::Row: carrier_stance leader_modifier task_force_combats task_force_region;
    sortie::Mission: coverage_raw reassignment_penalty_raw last_target_province reached region_pointer cas_ratio_raw interception_alert_gate current_type effective_aircraft normalization;
    sortie::Normalization: night_stat modifiers detection patrol;
    patrol::Inputs: disruption attack defence speed attack_modifier defence_modifier night_applied;
    sortie::Container: capacity_raw supply_raw fuel_demand_raw fuel_allocated_raw;
    sortie::ModifierMetadata: flags feature_selector callback_kind;
    map_air_supply::Summary: country_pointer region_pointer country region severity needed supplied deficit;
    radar_group::Symbol: radius;
    radar_group::Row: country ordinal state symbol provinces_start provinces_len;
    raid_facilities::Row: country ordinal id owner province active_project project_definition;
    intel::Row: country strategic_present country_defense crypto_strength operatives_start operatives_len;
    intel::Operative: handle defense context;
    memo::Row: source target distance ok;
    inputs::InputRow: state gate global_factor origin infrastructure_level infrastructure_modifier supply_route recruitment;
    inputs::ResourceRow: state resource pool additive factor cost;
    inputs::ModifierRow: state ordinal scope_country scope_state token_start token_len;
    inputs::OverrideRow: country ordinal entry building count resource amount;
    inputs::CoreRow: state start len claims_start claims_len locations_start locations_len province_locations_start province_locations_len;
    craid_target::Row: province leader_province state building_type building_location building_flags building_country leader_reference leader_country leader_refused;
    raid_target_statuses::Row: ordinal valid scope detected_start detected_len;
    status::Row: country country_instance current_raw maximum_raw lend_lease_gain_raw ring_gain_raw ring_consumed_raw ring_other_raw ring_received_raw;
    status::ConsumerRow: country index priority requested_raw received_raw;
    awards::Started: status country country_instance pending_gain pending_consumed pending_other base states cost lend_lease_in history_index remaining_hours;
    awards::Settled: gains own_gain transfers consumed received current;
    awards::Recipient: kind reference owner host;
    demand::Span: start len;
    demand::AirInputs: reached mission_first mission_selected mask veto counter limit override_reference override_resolved planes capacity_threshold capacity_divisor active_count base_fuel country_modifier ace ace_alive ace_assigned_wing ace_assigned_planes ace_count ace_cap ace_modifier ace_country_modifier air_weight mission_cost period region context_counts context_thresholds;
    demand::Site: list ordinal base container_owner capacity demilitarized wings reason;
    corders_group::MemberRow: group ordinal unit;
    corders_group::ChildRow: group ordinal child;
}
impl Put for reference::Host {
    fn put(&self, out: &mut String) { match self { Self::Unresolved => out.push_str(" unresolved"), Self::NoTaskForce => out.push_str(" nothing"), Self::Owner(owner) => owner.put(out) } }
}
impl Put for scores::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out); self.region.put(out); self.slot.put(out); self.friendly.put(out); self.enemy.put(out); self.impact.put(out); self.friendly_missions.put(out); self.enemy_missions.put(out); self.air_spotting_scale.put(out);
        let Some(menu) = &self.menu else { return out.push_str(" -") };
        menu.coverage.put(out); menu.reductions.put(out);
        for side in &menu.contributions { side.len().put(out); for one in side.iter() { one.country.put(out); one.amount.put(out) } }
    }
}
fn told<T: Copy + Put>(value: Option<T>, reason: Option<&'static str>) -> Result<T, &'static str> { value.ok_or(reason.unwrap_or("nothing said")) }
impl Put for demand::Name { fn put(&self, out: &mut String) { told(self.bytes, self.reason).put(out) } }

pub fn map<M: Memory>(memory: &M, base: usize, state: usize, found: &Found, out: &mut String) {
    let (mut rows, mut text) = (Vec::new(), Vec::new());
    let walk = foreign_homebase_node::walk(memory, base, state, &mut rows, &mut text);
    all(out, "homebase", walk.outcome, &rows);
    if let Outcome::Rows { .. } = walk.outcome { line!(out, "homebase text", Text(&text[..walk.bytes_len])) }

    let mut pass = reference::Pass::new(base);
    let handles: Vec<u64> = found.bases.iter().copied().step_by(3).chain([0, 77 << 32 | 65]).collect();
    let mut objects = Vec::new();
    for &handle in &handles {
        let own = pass.read_base(memory, state, handle);
        line!(out, "base", handle, own);
        line!(out, "host", pass.read_host_owner(memory, handle));
        if let Ok(Some(own)) = own { objects.push((handle, own)); line!(out, "host", pass.read_host_owner(memory, own.host)) }
    }
    let mut pass = reference::Pass::new(base);
    let mut batch = vec![None; handles.len()];
    let done = pass.read_bases(memory, state, &handles, &mut batch);
    line!(out, "bases", (0..done).all(|nth| pass.read_base(memory, state, handles[nth]).ok() == Some(batch[nth])));
    let countries = ccountry::Reader::new(memory, base, state);
    for (nth, (handle, own)) in objects.iter().enumerate() {
        line!(out, "carrier", carrier::read(memory, base, own.object, *handle));
        line!(out, "carrier", carrier::read(memory, base, own.object, 65));
        line!(out, "rockets", map_air_rocket_slots::state_rocket_slots(memory, base, own.object));
        let containers = sortie::country_containers(memory, own.object);
        line!(out, "containers", containers);
        let (Ok(containers), Ok(countries)) = (containers, &countries) else { continue };
        for slot in 0..containers.count.min(400) {
            let own = sortie::read_container(memory, base, containers, slot, countries);
            if own != Ok(None) { line!(out, "container", slot, own) }
        }
        if nth == 0 { line!(out, "container", sortie::read_container(memory, base, containers, containers.count, countries)) }
    }

    let regions = crate::pointers(memory, state + engine_native::cgame_state::STRATEGIC_REGIONS);
    for (nth, country) in found.countries.iter().enumerate() {
        line!(out, "sortie country", sortie::country_modifier(memory, country.pointer));
        let mut hosts = Vec::new();
        let done = sortie::volunteer_hosts(memory, country.pointer, &mut hosts).map(|_| ());
        listed(out, "volunteer host", done, &hosts);
        match country_region::country_map(memory, base, country.pointer) {
            Ok(map) => {
                let mut text = String::new();
                let done = map.visit(memory, base, |key, id, own| { line!(&mut text, "over region", key, id, own.object(), own.ground_crews(memory), own.efficiency(memory)); Ok(()) });
                if done.is_ok() { out.push_str(&text) }
                line!(out, "over regions", done);
                for &region in regions.iter().skip(nth % 11).step_by(37).chain([&0]) { line!(out, "over this", map.region(memory, base, region).map(|own| own.map(|own| own.object()))) }
            }
            Err(why) => line!(out, "over regions", why),
        }
    }
    missions(memory, base, state, found, &regions, out);
    line!(out, "sortie metadata", sortie::read_modifier_metadata(memory, base));
    let mut text = String::new();
    let done = sortie::efficiency_overrides_fallible(memory, base, |country, value| { line!(&mut text, "efficiency override", country, value); Ok(()) });
    if done.is_ok() { out.push_str(&text) }
    line!(out, "efficiency overrides", done);
    let mut rows = Vec::new();
    let done = sortie::detection_overrides(memory, base, &mut rows);
    listed(out, "detection override", done, &rows);

    let mut supply = map_air_supply::Capture::default();
    let done = supply.read(memory, base, state);
    listed(out, "air supply", done, &supply.rows);

    for symbols in [false, true] {
        let (mut rows, mut provinces) = (Vec::new(), Vec::new());
        let mut groups = Vec::new();
        let walk = radar_group::walk_with_symbols(memory, base, state, &mut rows, &mut provinces, |group, host| { groups.push(group); if symbols { radar_group::symbol(memory, group, host) } else { None } });
        all(out, "radar", walk.outcome, &rows);
        if let Outcome::Rows { .. } = walk.outcome {
            for province in &provinces[..walk.provinces_len] { line!(out, "covered", province) }
            for group in groups { line!(out, "radius", radar_group::radius(memory, group)) }
        }
    }
}

fn missions<M: Memory>(memory: &M, base: usize, state: usize, found: &Found, regions: &[usize], out: &mut String) {
    let flights: Vec<usize> = found.flying.iter().map(|wing| wing.pointer + engine_native_parts::cair_wing_layout::MISSION).collect();
    let fuel: Vec<_> = found.flying.iter().map(|wing| wing.row.fuel_inputs.unwrap_or_default()).collect();
    let night = sortie::weather_manager(memory, base, state).and_then(|manager| {
        line!(out, "weather manager", manager);
        line!(out, "weather regions", sortie::weather_regions_from_manager(memory, manager));
        if let Ok(list) = sortie::weather_regions_from_manager(memory, manager) { for region in [0, 1, 5, 60, 5000] { line!(out, "weather sortie", sortie::weather_modifier(memory, base, list, region)) } }
        patrol::HeldNight::read(memory, state, Ok(manager))
    });
    line!(out, "held night", night.as_ref().map(|night| night.is_some()).map_err(|why| *why));
    if let Ok(Some(night)) = &night {
        for &region in regions.iter().step_by(23).chain([&0]) {
            let id = read::<u32>(memory, region + cstrategic_region::ID);
            line!(out, "night", night.applied(memory, base, region, id), night.applied(memory, base, region, Some(7)));
        }
    }
    let mut spotting = patrol::SpottingFactors::default();
    for (chunk, fuel) in flights.chunks(16).zip(fuel.chunks(16)) {
        for execution in [None, Some(fuel)] {
            let mut rows = vec![sortie::Mission::default(); chunk.len()];
            let done = sortie::read_missions_with_spotting(memory, base, chunk, execution, &mut spotting, &mut rows).map(|_| ());
            listed(out, "mission", done, &rows);
            if done.is_err() { continue }
            for row in &rows {
                line!(out, "night wanted", patrol::demanded(row));
                if row.reached.count == 0 { continue }
                let mut provinces = vec![0; row.reached.count as usize];
                let done = sortie::read_reached(memory, row.reached, &mut provinces);
                listed(out, "reached", done, &provinces);
            }
        }
    }
    for wing in found.wings.iter().step_by(5) { line!(out, "definition flags", sortie::definition_air_flags(memory, base, wing.pool)) }
}

#[derive(Default)]
pub struct Kept { scores: scores::Held, certified: scores::Held, carried: Carry }

#[derive(Default)]
struct Carry { held: std::collections::HashMap<u32, ([u8; 16], [intel::RawAnswer; 2])>, said: String }
impl intel::Carry for Carry {
    fn held(&mut self, country: &Country, header: &[u8; 16]) -> Option<[intel::RawAnswer; 2]> {
        let own = self.held.get(&country.id).filter(|held| held.0 == *header && country.id % 2 == 0).map(|held| held.1);
        line!(&mut self.said, "intel held", country.id, own);
        own
    }
    fn read(&mut self, country: &Country, header: &[u8; 16], answers: [intel::RawAnswer; 2]) { line!(&mut self.said, "intel read", country.id, answers); self.held.insert(country.id, (*header, answers)); }
}

pub fn raids<M: Memory>(memory: &M, base: usize, state: usize, hour: i32, found: &Found, kept: &mut Kept, out: &mut String) {
    let Kept { scores: own, certified, carried } = kept;
    for (nth, held) in [own, certified].into_iter().enumerate() {
        if nth == 1 { held.certify(Some(7)) }
        for step in 0..if nth == 0 { 3 } else { 1 } {
            let mut rows = Vec::new();
            let walk = scores::walk(memory, base, state, hour + step, held, &mut rows);
            line!(out, "scores", nth, step, walk.outcome);
            if let Outcome::Rows { len } = walk.outcome { line!(out, "scores full", walk.full); for row in &rows[..len] { line!(out, "score", row) } }
        }
        if nth == 0 { held.invalidate() }
    }

    let mut rows = Vec::new();
    let outcome = raid_facilities::walk(memory, base, state, &mut rows);
    all(out, "facility", outcome, &rows);

    for with_carry in [false, true] {
        let (mut rows, mut agents) = (Vec::new(), Vec::new());
        let walk = if with_carry { intel::walk(memory, base, state, &mut rows, &mut agents, carried) } else { intel::walk(memory, base, state, &mut rows, &mut agents, &mut intel::NoCarry) };
        let said = std::mem::take(&mut carried.said);
        all(out, "intel", walk.outcome, &rows);
        if let Outcome::Rows { .. } = walk.outcome { out.push_str(&said); for row in &agents[..walk.operatives] { line!(out, "agent", row) } }
    }

    for dispatcher in [memo::Dispatcher::Land, memo::Dispatcher::Naval] {
        let (mut rows, mut torn) = (Vec::new(), 0);
        let outcome = memo::walk(memory, base, state, dispatcher, &mut rows, &mut torn);
        all(out, "path", outcome, &rows);
        line!(out, "torn", torn);
    }

    let (mut rows, mut detected) = (Vec::new(), Vec::new());
    let walk = raid_target_statuses::walk(memory, base, state, &mut rows, &mut detected);
    all(out, "raid target", walk.outcome, &rows);
    if !matches!(walk.outcome, Outcome::Unavailable { .. }) { line!(out, "detected", Text(&detected[..walk.detected_len])) }

    let mut census = Vec::new();
    let done = inputs::state_census(memory, state, &mut census);
    line!(out, "state census", done.is_ok(), if done.is_ok() { census.len() } else { 0 });
    if done.is_ok() {
        for state in &census { line!(out, "census", state) }
        let (mut rows, mut links, mut required) = (Vec::new(), Vec::new(), 0);
        let outcome = inputs::state_cores(memory, base, state, &census, &|state| state % 3 != 0, &mut rows, &mut links, &mut required);
        all(out, "cores", outcome, &rows);
        if let Outcome::Rows { .. } = outcome { for link in &links[..required] { line!(out, "core", link) } }
    }

    let (every, some, none, few) = (|_: u32| true, |id: u32| id % 5 == 0, |_: u32| false, |id: u32| id % 4 == 1);
    let selections: [(bool, inputs::Selection<'_>); 4] = [
        (true, inputs::Selection { states: Some(&every), extra_inputs: &none, countries: &every, any_country: true }),
        (true, inputs::Selection { states: Some(&some), extra_inputs: &few, countries: &few, any_country: true }),
        (false, inputs::Selection { states: None, extra_inputs: &few, countries: &none, any_country: false }),
        (false, inputs::Selection { states: Some(&none), extra_inputs: &none, countries: &few, any_country: true }),
    ];
    for (recruitment, select) in selections {
        let mut buffers = inputs::Buffers::empty();
        buffers.recruitment_enabled = recruitment;
        let walk = inputs::walk(memory, base, state, &mut buffers, select);
        let [states, resources, modifiers, overrides] = walk.outcomes;
        all(out, "state inputs", states, &buffers.inputs);
        if let Outcome::Unavailable { .. } = states { continue }
        all(out, "state resource", resources, &buffers.resources);
        all(out, "state modifier", modifiers, &buffers.modifiers);
        line!(out, "state modifier text", Text(&buffers.tokens[..walk.token_bytes]));
        all(out, "building resource", overrides, &buffers.overrides);
        for country in &buffers.read_countries { line!(out, "read country", country) }
    }
    let _ = found;
}

pub fn fuel<M: Memory>(memory: &M, base: usize, state: usize, found: &Found, whole: bool, out: &mut String) {
    let (mut rows, mut consumers) = (Vec::new(), Vec::new());
    let outcomes = status::walk(memory, base, state, &mut rows, &mut consumers);
    all(out, "fuel", outcomes.fuel, &rows);
    all(out, "fuel consumer", outcomes.consumers, &consumers);

    for raw in [0, 1, -1, 99_999, 100_000, 123_456_789, -123_456_789] { line!(out, "quantity", awards::quantity(raw)) }
    for country in &found.countries {
        let Some(own) = word(memory, country.pointer + ccountry::FUEL_STATUS) else { continue };
        let begun = awards::start(memory, base, own);
        line!(out, "award", begun);
        let Ok(begun) = begun else { continue };
        line!(out, "settled", awards::settle(memory, base, begun, own));
        let mut before = begun;
        before.pending_gain = before.pending_gain.wrapping_sub(7_654_321); before.pending_consumed = before.pending_consumed.wrapping_add(11); before.pending_other = before.pending_other.wrapping_sub(5);
        line!(out, "settled", awards::settle(memory, base, before, own));
        before.base = before.base.wrapping_add(1);
        line!(out, "settled", awards::settle(memory, base, before, own), awards::settle(memory, base, begun, own + 8));
    }
    let mut registry = awards::Registry::default();
    let mut unit = |pointer: usize, kind: u32, out: &mut String| {
        match awards::unit_with_name_hinted(memory, base, pointer, kind, Some(&mut registry), None) {
            Ok((recipient, name, _)) => {
                line!(out, "recipient", recipient);
                match name { Ok(name) => { let mut bytes = vec![0; name.byte_len()]; let done = name.copy(memory, &mut bytes); line!(out, "recipient name", done); if done.is_ok() { line!(out, "recipient name", Text(&bytes)) } } Err(why) => line!(out, "recipient name", why) }
            }
            Err(why) => line!(out, "recipient", why),
        }
    };
    for task in &found.tasks { unit(task.task, 2, out); unit(task.task, 0, out) }
    for country in &found.countries { for (nth, division) in crate::pointers(memory, country.pointer + ccountry::DIVISIONS).into_iter().enumerate() { if nth % 6 == 0 { unit(division, 0, out); unit(division, 1, out) } } }
    let mut pass = reference::Pass::new(base);
    let mut registry = awards::Registry::default();
    for &handle in found.bases.iter().step_by(4) {
        let Ok(Some(own)) = pass.read_base(memory, state, handle) else { continue };
        for (slot, at) in crate::pointers(memory, own.object + engine_native_parts::cair_base_layout::COUNTRY_CONTAINERS).into_iter().enumerate().take(40) {
            let consuming = found.countries[(slot * 7 + 3) % found.countries.len()];
            let owner = read::<u32>(memory, at + engine_native_parts::ccountry_air_container::COUNTRY).unwrap_or(0);
            line!(out, "air recipient", awards::air_held_with_hinted(memory, base, own.object, at, owner, None, Some(&mut registry), None).map(|found| found.0));
            line!(out, "air recipient", awards::air_held_with_hinted(memory, base, own.object, at, consuming.id, Some(&consuming), Some(&mut registry), None).map(|found| found.0));
        }
    }
    demands(memory, base, state, found, whole, out);
}

fn torn_sites(countries: &[demand::Country], sites: &[demand::Site]) -> (Vec<bool>, Vec<bool>) {
    let (mut is_gone, mut is_torn) = (vec![false; sites.len()], vec![false; countries.len()]);
    for (nth, country) in countries.iter().enumerate() {
        for list in 0..2 {
            let own: Vec<usize> = (country.sites.start..country.sites.start + country.sites.len).filter(|&at| sites[at].list == list).collect();
            for (page, rows) in own.chunks(64).enumerate() {
                let is_there = rows.iter().any(|&at| sites[at].base != 0 || sites[at].reason != Some("fuel demand graph pointer unreadable"));
                if is_there || (page + 1) * 64 >= own.len() { continue }
                for &at in &own[(page + 1) * 64..] { is_gone[at] = true }
                is_torn[nth] = true;
                break;
            }
        }
    }
    (is_gone, is_torn)
}
fn growing<T>(rows: &mut Vec<T>) -> demand::BufferRows<'_, T> { demand::BufferRows { rows: Buffer::Growing(rows), len: 0, required: 0 } }

fn demands<M: Memory>(memory: &M, base: usize, state: usize, found: &Found, whole: bool, out: &mut String) {
    let slots: Vec<u32> = (1..=found.countries.len() as u32).collect();
    for part in 0..if whole { 3 } else { 2 } {
        let (mut countries, mut divisions, mut fleets, mut tasks, mut sites, mut wings, mut weather, mut contexts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut context_slots, mut names, mut roots, mut groups, mut members, mut children, mut scratch, mut group_names, mut group_countries) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut own = demand::Buffers {
            countries: growing(&mut countries), divisions: growing(&mut divisions), fleets: growing(&mut fleets), tasks: growing(&mut tasks), sites: growing(&mut sites), wings: growing(&mut wings), weather: growing(&mut weather),
            contexts: growing(&mut contexts), context_slots: Buffer::Growing(&mut context_slots), names: Buffer::Growing(&mut names), name_len: 0, name_required: 0, roots: Buffer::Growing(&mut roots), groups: Buffer::Growing(&mut groups),
            members: Buffer::Growing(&mut members), children: Buffer::Growing(&mut children), roster_scratch: Buffer::Growing(&mut scratch), group_names: Buffer::Growing(&mut group_names), group_countries: Buffer::Growing(&mut group_countries),
            group_owner_reason: None, group_outcomes: None, roots_outcome: None, navy_reason: None,
        };
        let mut indices = Vec::new();
        let done = match part { 0 => demand::capture_countries(memory, base, state, &slots, &mut indices, &mut own), 1 => demand::capture_navy(memory, base, state, &mut own), _ => demand::capture_topology(memory, base, state, &mut own) };
        let lengths = [own.countries.len, own.divisions.len, own.sites.len, own.wings.len, own.contexts.len, own.fleets.len, own.tasks.len, own.name_len];
        let (owner_reason, group_outcomes, roots_outcome, navy_reason) = (own.group_owner_reason, own.group_outcomes, own.roots_outcome, own.navy_reason);
        drop(own);
        let failed = [roots_outcome, group_outcomes.and_then(|outcomes| outcomes.into_iter().find(|outcome| matches!(outcome, Outcome::Unavailable { .. })))].into_iter().flatten().find_map(|outcome| match outcome { Outcome::Unavailable { reason } => Some(reason), _ => None });
        let done = done.and_then(|()| failed.filter(|_| part == 2).map_or(Ok(()), Err));
        line!(out, "demand", part, done);
        if done.is_err() { continue }
        if part < 2 { line!(out, "demand names", Text(&names[..lengths[7]])) }
        let (is_gone, is_torn) = torn_sites(&countries[..lengths[0]], &sites[..lengths[2]]);
        let left = |end: usize| is_gone[..end].iter().filter(|gone| !**gone).count();
        for (nth, r) in countries[..lengths[0]].iter().enumerate() {
            let (start, end) = (left(r.sites.start), left(r.sites.start + r.sites.len));
            line!(out, "demand country", r.country, r.instance, r.divisions, r.army_reason, (start, end - start), r.air_reason.or(is_torn[nth].then_some("fuel demand air bases end before their count")))
        }
        for r in &divisions[..lengths[1]] { line!(out, "demand division", r.country, r.reference, r.ordinal, r.owners, told(r.rate, r.reason), r.name, told(r.group, r.group_reason)) }
        for (r, _) in sites[..lengths[2]].iter().zip(&is_gone).filter(|(_, gone)| !**gone) { line!(out, "demand site", r) }
        for r in &wings[..lengths[3]] { line!(out, "demand wing", r.reference, told(r.owner.zip(r.country_override), r.owner_reason), r.pool_ordinal, r.wing_ordinal, r.name, told(r.inputs, r.reason), r.context) }
        for r in &contexts[..lengths[4]] { line!(out, "demand context", r.region, r.pointer, r.sums, r.counts, r.thresholds, r.reason) }
        if part == 1 { line!(out, "demand navy", navy_reason) }
        for r in &fleets[..lengths[5]] { line!(out, "demand fleet", r.country, r.reference, r.name) }
        for r in &tasks[..lengths[6]] { line!(out, "demand task", r.country, r.reference, r.parent, r.ordinal, r.owners, told(r.rate, r.reason), r.name) }
        if part < 2 { continue }
        if let Some(Outcome::Unavailable { reason }) = roots_outcome { line!(out, "demand groups", reason); continue }
        let Some(outcomes) = group_outcomes else { line!(out, "demand groups", "no outcomes"); continue };
        if let Some(Outcome::Unavailable { reason }) = outcomes.iter().find(|outcome| matches!(outcome, Outcome::Unavailable { .. })) { line!(out, "demand groups", *reason); continue }
        line!(out, "demand groups", outcomes, owner_reason);
        for (nth, r) in groups[..len(outcomes[0])].iter().enumerate() {
            line!(out, "demand group", r.handle, r.country, r.is_army_group, r.motorization_level, r.theatre, r.theatre_ordinal, r.theater_group, r.parent, r.leader, r.hq_provider, r.pointer, group_countries[nth]);
            match told(group_names[nth].bytes, group_names[nth].reason) { Ok(span) => line!(out, "demand group name", Text(&names[span.start..span.start + span.len])), Err(why) => line!(out, "demand group name", why) }
        }
        for r in &members[..len(outcomes[1])] { line!(out, "demand member", r) }
        for r in &children[..len(outcomes[2])] { line!(out, "demand child", r) }
    }
}
