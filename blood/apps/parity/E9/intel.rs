use crate::{Put, Text, all, line, rows};
use engine_intelligence::{
    agency_operation_buffers as buffers, ccountry_collaboration_data as collaboration, ccountry_collaboration_status, ccountry_intel_network as network, ccountry_operation_manager as operations,
    ccountry_operation_token_manager as tokens, intel_sources as sources, network_auxiliary as auxiliary, propaganda_history as propaganda, strategic_operatives as strategic, surrender,
};
use engine_native::{ccountry, coperation_instance, operation_assigned_operative};
use engine_native_intelligence::{agency_upgrade_levels as upgrades, ccryptology, cintelligence_agency as agency, coperative_leader as operatives, country_memory, operative_missions as missions};
use engine_native_memory::{Memory, walk::Outcome};

rows! {
    upgrades::Row: country ordinal definition_pointer branch_pointer upgrade_token branch_token level identity_status;
    upgrades::Refusal: country ordinal definition_pointer branch_pointer upgrade_token branch_token identity_status;
    upgrades::Current: upgrade_token branch_token level identity_status time_modifier_raw factory_use_raw factories_available shared_slots;
    agency::Row: country upgrade_progress_raw defense_raw active_count admission_ceiling unknown_f0 created name upgrade;
    agency::CapturedOperativeRow: country ordinal operative owner;
    operatives::Row: id owner_country roster_country roster_kind ordinal assignment experience_raw skill capturer_country captured_hour action_variant target_country operation name cooldown_kind cooldown_start_hour cooldown_end_hour;
    operatives::Refusal: id roster_country roster_kind reason;
    missions::Row: native_pointer map_selected map_warning roster_country id ordinal owner_country assignment cooldown_kind cooldown_start_hour cooldown_end_hour variant target_country target_state ideology pending_variant pending_country pending_state pending_ideology portrait root_out_country_factor root_out_operative_factor root_out_nationality;
    missions::EffectRoots: keys key_count roots owned_states network_gain_scale;
    ccryptology::Row: owner_country target_country amount_raw bonus_days bonus_active decrypting ordinal;
    strategic::Row: mission_counts native_pointer country slot mission_activity operation_activity entries_start trade_len pressure_len;
    strategic::Entry: operative owner value tension;
    network::Row: native_ordinal owner_country target_country state_id strength_raw subnetwork_selector local_strength_raw gain_raw gain_from_operatives_raw gain_from_adjacency_raw local_quiet gain_factor_raw strength_target_raw target_from_operatives_raw target_from_counterintelligence_raw subnetwork_quiet;
    network::Summary: native_pointer owner_country target_country ordinal covered_core_states covered_controlled_states covered_worth controlled_strength_sum core_strength_sum max_state_strength;
    auxiliary::Entry: kind subnetwork ordinal country count_a count_b count_c first second third;
    buffers::Row: entries_start counts;
    buffers::Entry: definition country duration operation state;
    collaboration::Row: source target progress;
    tokens::Row: owner target tokens_start tokens_len;
    operation_assigned_operative::Row: operation ordinal operative selection;
    coperation_instance::Row: id owner target target_province definition_token preparation_current preparation_required flag_40 auto_repeat terminal bonus detected effect_description start_hour duration_days phase_count assigned_slots parts_start requirement_count equipment_count equipment_total_count equipment_allow_zero;
    surrender::Inputs: held_core total_core held_territory total_territory modifiers collaboration;
    sources::SourceReference: country pool id lifetime;
    sources::Lanes: target values;
    sources::DenseEntry: ordinal values;
    propaganda::Effort: stability war_support;
    propaganda::Ring: data capacity begin end;
}

#[derive(Default)]
pub struct Kept { summaries: network::SummaryCache, passes: u32 }

pub fn hour<M: Memory>(memory: &M, base: usize, state: usize, roots: &[usize], kept: &mut Kept, out: &mut String) {
    kept.passes += 1;
    for which in 0..GROUPS { group(which, memory, base, state, roots, kept, out) }
}
pub const GROUPS: usize = 7;
pub fn group<M: Memory>(which: usize, memory: &M, base: usize, state: usize, roots: &[usize], kept: &mut Kept, out: &mut String) {
    match which {
        0 => agencies(memory, base, state, out),
        1 => missions(memory, base, state, out),
        2 => networks(memory, base, state, kept, out),
        3 => influences(memory, base, state, out),
        4 => operation_tables(memory, base, state, out),
        5 => knowledge(memory, base, roots, out),
        _ => countries(memory, base, state, out),
    }
}

fn agencies<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut names, mut levels, mut catalog) = (Vec::new(), Vec::new(), Vec::new(), upgrades::Catalog::new(0));
    let walk = agency::walk_with_upgrades(memory, base, state, &mut rows, &mut names, &mut levels, &mut catalog);
    all(out, "agency", walk.agencies.outcome, &rows);
    line!(out, "agency names", Text(&names[..walk.agencies.bytes_len]));
    all(out, "agency upgrade", walk.upgrades.outcome, &levels);
    line!(out, "agency upgrades", walk.upgrades.refused_rows, walk.upgrades.first_refused, walk.upgrades.refusal_counts);
    let mut rows = Vec::new();
    let walk = agency::walk_captured_operatives(memory, base, state, &mut rows);
    all(out, "captured operative", walk, &rows);
    let mut rows = Vec::new();
    let walk = ccryptology::walk(memory, base, state, &mut rows);
    all(out, "cryptology", walk, &rows);
    let (mut rows, mut names) = (Vec::new(), Vec::new());
    let walk = operatives::walk(memory, base, state, &mut rows, &mut names);
    all(out, "operative", walk.outcome, &rows);
    line!(out, "operatives", walk.failed_membership, walk.refused_rows, walk.first_refused, Text(&names[..walk.bytes_len]));
}

fn missions<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut text, mut key) = (Vec::new(), Vec::new(), missions::root_out_key());
    let walk = missions::walk(memory, base, state, &mut rows, &mut text, &mut key);
    all(out, "mission", walk.outcome, &rows);
    line!(out, "missions", walk.failed_operative, Text(&text[..walk.bytes_len]));
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    for row in &rows[..crate::len(walk.outcome)] { for pending in [false, true] { line!(out, "effect", missions::effect_roots(memory, base, state, &countries, row, pending, &mut key)) } }
}

fn networks<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let mut rows = Vec::new();
    let walk = network::walk(memory, base, state, &mut rows);
    all(out, "network state", walk, &rows);
    let (mut states, mut summaries) = (Vec::new(), Vec::new());
    let walk = network::walk_with_cached_summaries(memory, base, state, &mut states, &mut summaries, &mut kept.summaries, kept.passes % 3 == 0);
    line!(out, "network", walk.states, walk.summaries);
    let count = crate::len(walk.summaries);
    for row in &summaries[..count] { line!(out, "network summary", row) }
    for seed in &summaries[..count] {
        let mut own: Vec<auxiliary::State> = states[..crate::len(walk.states)].iter().filter(|row| row.owner_country == seed.owner_country && row.target_country == seed.target_country)
            .map(|row| auxiliary::State { ordinal: row.native_ordinal, state: row.state_id, selector: row.subnetwork_selector }).collect();
        own.sort_by_key(|state| state.selector);
        let mut entries = Vec::new();
        let done = auxiliary::acquire(memory, base, seed, &own, &mut entries);
        line!(out, "network inside", done.map(|()| entries.len()));
        if done.is_ok() { for entry in &entries { line!(out, "network entry", entry) } }
    }
}

fn influences<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut entries) = (Vec::new(), Vec::new());
    let walk = strategic::walk(memory, base, state, &mut rows, &mut entries);
    all(out, "influence", walk.outcome, &rows);
    line!(out, "influences", walk.objects);
    for entry in &entries[..walk.entries_len] { line!(out, "influence entry", entry) }
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    for row in &rows[..crate::len(walk.outcome)] {
        let ring = propaganda::Ring::read(memory, row.native_pointer);
        line!(out, "propaganda", ring, propaganda::weekly_drift(memory, row.native_pointer));
        if let Ok(ring) = ring {
            line!(out, "propaganda days", ring.len(), ring.is_empty(), ring.newest(memory));
            for ordinal in 0..=ring.len().min(50) { line!(out, "propaganda day", ring.effort(memory, ordinal)) }
        }
        let known = entries[row.entries_start..row.entries_start + row.trade_len.min(6)].iter().map(|entry| entry.owner);
        for owner in [1, row.country, row.country % 60 + 2, 0, 5000].into_iter().chain(known) { line!(out, "trade", strategic::trade_influence(memory, base, state, &countries, row.country, owner)) }
    }
}

fn operation_tables<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut assigned, mut text, mut parts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = operations::walk(memory, base, state, &mut rows, &mut assigned, &mut text, &mut parts);
    all(out, "operation", walk.outcome, &rows);
    all(out, "assigned", walk.assignments, &assigned);
    line!(out, "operation text", Text(&text[..walk.bytes_len]));
    for part in &parts[..walk.parts_len] {
        use coperation_instance::Part;
        match part {
            Part::Empty => line!(out, "part empty"),
            Part::Phase(token) => line!(out, "part phase", token),
            Part::Requirement(row) => line!(out, "part requirement", row.amount, row.days, row.archetype, row.equipment, row.uses_time),
            Part::Equipment(row) => line!(out, "part equipment", row.variant, row.archetype, row.amount),
            Part::EquipmentTotal(row) => line!(out, "part total", row.archetype, row.amount),
        }
    }
    let (mut rows, mut won) = (Vec::new(), Vec::new());
    let walk = tokens::walk(memory, base, state, &mut rows, &mut won);
    all(out, "tokens", walk.outcome, &rows);
    for token in &won[..walk.tokens_len] { line!(out, "token", token) }
    let (mut rows, mut entries, mut speed) = (Vec::new(), Vec::new(), buffers::speed_key());
    let walk = buffers::walk(memory, base, state, &mut rows, &mut entries, &mut speed);
    all(out, "agency window", walk.outcome, &rows);
    for entry in &entries[..walk.entries_len] { line!(out, "agency window entry", entry) }
}

fn lanes(out: &mut String, tag: &str, rows: &[sources::Lanes]) { line!(out, tag, rows.len()); for row in rows { line!(out, "lanes", row) } }

fn knowledge<M: Memory>(memory: &M, base: usize, roots: &[usize], out: &mut String) {
    for (nth, &root) in roots.iter().enumerate() {
        for offset in [sources::ALLIED, sources::CRYPTOLOGY] {
            let mut dense = sources::Dense::default();
            let done = sources::dense(memory, root, offset, &mut dense);
            line!(out, "known", done.map(|()| dense.count));
            if done.is_ok() { for entry in &dense.entries { line!(out, "known entry", entry) } }
        }
        for offset in [sources::STATIC_CONTRIBUTIONS, sources::DYNAMIC_CONTRIBUTIONS, sources::PRIOR_CONTRIBUTIONS] {
            let mut pools = Vec::new();
            let done = sources::contributions(memory, root, offset, &mut pools);
            line!(out, "contributions", done.map(|()| pools.len()));
            if done.is_ok() { for pool in &pools { lanes(out, "contribution", pool) } }
        }
        line!(out, "references", sources::reference(memory, base, root + sources::CHEAT_REFERENCE), sources::lane_values(memory, root + 0x10), sources::array(memory, root, sources::ALLIED, 0x20));
        let mut pools = Vec::new();
        let done = sources::static_pools(memory, base, root, &mut pools);
        line!(out, "static pools", done.map(|()| pools.len()));
        if done.is_ok() {
            for pool in &mut pools {
                line!(out, "static pool", pool.next_id, pool.sources.len());
                for source in &pool.sources { line!(out, "static source", source.id, source.removed); lanes(out, "static lanes", &source.entries) }
                for (at, source) in pool.sources.iter_mut().enumerate() {
                    for (target, values) in [(at as i32, [1, 0, -4, 2]), (7, [0; 4]), (300, [5; 4]), (at as i32, [1, 0, -4, 2])] { line!(out, "set source", sources::set_source(source, target, values)) }
                    lanes(out, "static lanes", &source.entries);
                }
                line!(out, "pruned", sources::prune_sources(pool), pool.sources.len());
                for source in &pool.sources { line!(out, "static source", source.id, source.removed) }
            }
        }
        let mut pools = Vec::new();
        let done = sources::dynamic_pools(memory, base, root, &mut pools);
        line!(out, "dynamic pools", done.map(|()| pools.len()));
        if done.is_ok() {
            for pool in &mut pools {
                lanes(out, "dynamic values", &pool.values);
                lanes(out, "dynamic sums", &pool.accumulators);
                for (target, values) in [(nth as i32 % 9, [i64::MAX, 3, -8, 0]), (4, [-1; 4]), (nth as i32 % 9, [i64::MAX, 3, -8, 0]), (-5, [0, 0, 0, 9])] { line!(out, "add pending", sources::add_pending(pool, target, values)) }
                line!(out, "decayed", sources::decay_accumulators(pool, 1000, 90_000), sources::decay_accumulators(pool, i64::MIN, 100_001));
                lanes(out, "dynamic values", &pool.values);
                lanes(out, "dynamic sums", &pool.accumulators);
            }
        }
    }
}

fn countries<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut rows = Vec::new();
    let walk = ccountry_collaboration_status::walk(memory, base, state, &mut rows);
    all(out, "collaboration", walk, &rows);
    let mut keys = surrender::ModifierKeys::default();
    let first = keys.resolve(memory, base);
    line!(out, "surrender keys", first, keys.resolve(memory, base));
    if let Ok(countries) = ccountry::Reader::new(memory, base, state) {
        let hour = surrender::Hour::new(memory, base, &mut keys);
        for slot in 1..countries.count() {
            let Ok(Some(country)) = countries.at(slot) else { continue };
            line!(out, "surrender", hour.country(memory, base, Some(&countries), country), hour.country(memory, base, None, country).collaboration);
        }
    }
    let mut cache = country_memory::Cache::try_with_capacity(1 << 15).unwrap();
    let known = cache.prepare(memory, base, state);
    line!(out, "census", known.authenticated_reserved_country(base, state));
    match known.authenticated_countries(base, state) {
        None => line!(out, "census countries", "missing"),
        Some(roster) => { line!(out, "census countries", roster.arrays()); for slot in roster.slots() { line!(out, "census slot", slot) } }
    }
    let _ = Outcome::Rows { len: 0 };
}
