use crate::calls::Put;
use engine_decisions::cdecision;
use engine_events::{
    building_damage_sites as damage, diplomacy_mutations, equipment_destruction as destruction, event_feed_sites::{self as feed, provenance}, event_window_sites as window, experience_gain_sites as gains, map_event_sites as map, nuclear_strike_sites as strikes,
    operation_outcome_sites as operations, politics_sites as politics, script_event_sites::{self as script, decisions},
};
use engine_mutations::*;
use engine_sites::Rva;

macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $out.push_str(" :"); $($value.put($out);)* $out.push('\n'); }} }
struct Word<T: std::fmt::Debug>(T);
impl<T: std::fmt::Debug> Put for Word<T> { fn put(&self, out: &mut String) { out.push(' '); out.push_str(&format!("{:?}", self.0).replace(' ', "")) } }
macro_rules! sites { ($out:expr, $($tag:literal $list:expr;)*) => { $(for (i, site) in $list.iter().enumerate() { line!($out, $tag, i, site.name, site.rva.0) })* } }
macro_rules! pairs { ($out:expr, $($tag:literal $list:expr;)*) => { $(for (i, (site, receiver)) in $list.iter().enumerate() { line!($out, $tag, i, site.name, site.rva.0, Word(receiver)) })* } }
macro_rules! triples { ($out:expr, $($tag:literal $list:expr;)*) => { $(for (i, (site, receiver, more)) in $list.iter().enumerate() { line!($out, $tag, i, site.name, site.rva.0, Word(receiver), Word(more)) })* } }
macro_rules! numbers { ($out:expr, $($tag:literal [$($value:expr),* $(,)?];)*) => { $(line!($out, $tag $(, $value as usize)*);)* } }
fn script_line(out: &mut String, tag: &str, list: &[script::Site]) { for (i, site) in list.iter().enumerate() { line!(out, tag, i, site.name, site.rva.0, site.label(), site.failure()) } }

pub fn write(out: &mut String) {
    sites!(out,
        "adviser" advisor_mutations::MUTATIONS; "army_stat" army_stat_mutations::MUTATIONS; "census" census_mutations::MUTATIONS; "role" character_role_mutations::MUTATIONS; "engagement" combat_engagement_mutations::MUTATIONS;
        "division_panel" division_panel_mutations::MUTATIONS; "naval_tree" naval_tree_mutations::MUTATIONS; "navy_ledger" navy_ledger_mutations::MUTATIONS; "opinion" opinion_mutations::MUTATIONS; "relation" opinion_mutations::RELATIONS;
        "party" political_party_mutations::MUTATIONS; "province_combat" province_combat_mutations::MUTATIONS; "province_unit" province_unit_mutations::MUTATIONS; "regional_mission" regional_mission_mutations::MUTATIONS; "ship_model" ship_model_mutations::MUTATIONS;
        "leader" unit_leader_mutations::MUTATIONS; "wing_map" air_wing_equipment_mutations::MAP_MUTATIONS; "diplomacy" diplomacy_mutations::MUTATIONS; "strike" strikes::SITES; "capacity" [raid_mutations::DAILY_CAPACITIES];
    );
    pairs!(out,
        "adviser_pool" advisor_pool_mutations::MUTATIONS; "air_base" air_base_mutations::MUTATIONS; "wing" air_wing_equipment_mutations::MUTATIONS; "building" building_mutations::MUTATIONS; "roster" character_roster_mutations::MUTATIONS;
        "subunit" local_subunit_mutations::MUTATIONS; "group" orders_group_mutations::MUTATIONS; "party_leader" party_leader_mutations::MUTATIONS; "raid" raid_mutations::MUTATIONS; "railway" railway_mutations::MUTATIONS;
        "flag" script_flag_mutations::MUTATIONS; "template" template_mutations::MUTATIONS; "world" world_input_mutations::MUTATIONS;
    );
    for (i, (site, receiver)) in order_membership_mutations::MUTATIONS.iter().enumerate() {
        use order_membership_mutations::Receiver::*;
        line!(out, "membership", i, site.name, site.rva.0, match receiver { Group => "Group", Order => "Order", AssignedMembersCall => "AssignedMembersCall", Every => "Every" });
    }
    for (i, (site, receiver)) in territory_mutations::MUTATIONS.iter().enumerate() {
        use territory_mutations::Receiver::*;
        line!(out, "territory", i, site.name, site.rva.0);
        match receiver { State(rows) => line!(out, "territory rows", rows.state, rows.provinces), other => line!(out, "territory rows", Word(other)) }
    }
    triples!(out, "goal" faction_goal_mutations::MUTATIONS; "companion" faction_companion_mutations::MUTATIONS; "politics" political_status_mutations::MUTATIONS; "variable" script_variable_mutations::MUTATIONS;);
    for (i, (site, receiver, t)) in country_input_mutations::MUTATIONS.iter().enumerate() {
        line!(out, "input", i, site.name, site.rva.0, Word(receiver), Word(receiver.own()), receiver.renames(), t.stability, t.stability_lines, t.research, t.technologies, t.focus, t.intel_networks, t.projects, t.appearance, t.counters, t.visibility, t.weather);
    }
    for domain in [political_status_mutations::Domain::Structure, political_status_mutations::Domain::Popularity, political_status_mutations::Domain::Both] { line!(out, "politics domain", domain.structure(), domain.popularity()) }
    for receiver in [air_base_mutations::Receiver::Base, air_base_mutations::Receiver::Pool, air_base_mutations::Receiver::Manager] { line!(out, "air base handle", receiver.handle()) }
    for (i, site) in doctrine_mutations::SITES.iter().enumerate() { line!(out, "doctrine", i, site.name, site.rva.0, Word(site.domain)) }
    for (i, site) in war_participation_sites::SITES.iter().enumerate() { line!(out, "war_ledger", i, site.name, site.rva.0, usize::from(site.columns)) }
    for (i, site) in gains::SITES.iter().enumerate() { line!(out, "gain", i, site.rva.0, site.branch, site.air_argument) }
    for (i, site) in destruction::SITES.iter().enumerate() {
        line!(out, "destruction", i, site.id as usize, site.id.is_supplemental(), site.name, site.rva.0, match site.kind { destruction::SiteKind::Entry => None, destruction::SiteKind::Call { target } => Some(target.0) });
    }
    for (i, (place, cause)) in damage::CALLERS.iter().enumerate() { line!(out, "damage", i, place.0, damage::CALLER_KEYS[i].0, *cause) }
    for (list, some) in [("registry_entries", &script::REGISTRY_ENTRIES[..]), ("delayed_entries", &script::DELAYED_ENTRIES), ("delayed_taps", &script::DELAYED_TAPS), ("taps", &script::TAPS), ("lifecycle_entries", &script::LIFECYCLE_ENTRIES), ("lifecycle_taps", &script::LIFECYCLE_TAPS),
        ("decision_entries", &decisions::ENTRIES), ("decision_calls", &decisions::CALLS), ("decision_taps", &decisions::TAPS), ("verdict", &window::VERDICT_TAPS), ("presentation", &window::PRESENTATION_TAPS),
        ("script_single", &[script::REGISTER, script::REMOVE_PENDING, script::RETIRE_PENDING, script::INSERT_FIRED, script::DELAYED_PASS, script::MISSION_REACTIVATED, script::ACTIVATE_TARGETED]),
        ("decision_single", &[decisions::CLEAN_TARGETED, decisions::CLEAN_TARGETED_TIMED, decisions::REACTIVATE_TARGETED_DAYS, decisions::REACTIVATE_TARGETED_STATE, decisions::REQUEST_TARGETED, decisions::REQUEST_TARGETED_TIMED, decisions::TIMED_SELECTION_RESULT, decisions::TARGETED_SELECTION_RESULT, decisions::CANDIDATE_FINALIZATION, decisions::HOURLY_UPDATE, decisions::CLEAR_CANDIDATES])] { script_line(out, list, some) }
    script_line(out, "decision_effect", &cdecision::EVENT_FEED_ENTRIES.map(|(name, rva)| script::Site { name, rva }));
    for (i, entry) in provenance::ENTRIES.iter().enumerate() { line!(out, "entry", i, entry.name, entry.rva.0); for caller in entry.callers { line!(out, "entry caller", i, caller.return_rva.0, caller.route) } }
    for (list, some) in [("diplomacy caller", &provenance::DIPLOMACY_CALLERS[..]), ("civil war caller", &provenance::CIVIL_WAR_CALLERS), ("state owner caller", &provenance::STATE_OWNER_CALLERS)] { for caller in some { line!(out, list, caller.return_rva.0, caller.route) } }
    for site in [politics::ADD_POLITICAL_POWER, politics::ADD_POLITICAL_POWER_NO_DEFICIT, politics::SET_POLITICAL_POWER, politics::SET_POLITICAL_POWER_EFFECT, politics::CLEAR_POLITICS, politics::RESET_COUNTRY, politics::ADD_COMMAND_POWER, politics::SPEND_COMMAND_POWER, politics::ALLOCATE_COMMAND_POWER,
        politics::RELEASE_COMMAND_POWER, politics::ACTIVATE_ABILITY, politics::ABILITY_UPKEEP, politics::GROUND_CREW, politics::SET_RULING_PARTY, politics::FORCE_RULING_PARTY, politics::SETUP_POLITICS, politics::FALLBACK_RULING_PARTY, politics::DAILY_POLITICAL_RATE, politics::DAILY_PP_MODIFIER, politics::PP_SIGNAL, politics::PP_SIGNAL_NO_DEFICIT].iter().chain(politics::SCOPES) { line!(out, "power", site.name, site.rva.0, site.commit) }
    for (place, name) in politics::CHARGING_CALLERS { line!(out, "charging", *name, place.0) }
    let places = |list: &[Rva]| list.iter().map(|place| place.0).collect::<Vec<_>>();
    line!(out, "places", places(&[
        feed::WAR.rva, feed::WAR.target_rva, feed::ANNEX.rva, feed::ANNEX.target_rva, politics::DAILY_PP_CALLER, politics::TIMED_PP_CALLER, politics::DAILY_CP_CALLER, politics::BLOCKADE_COST_DEFINE_RVA, damage::APPLY_DAMAGE_RVA, operations::COMPLETION_RVA, engine_peace::peace_finalizer_site::RVA, engine_peace::peace_finalizer_site::RETURN_RVA,
        map::SCRIPTED_REFRESH_CALL_RVA, map::FAKE_REVEAL_VISIBILITY_CALL_RVA, map::RAILWAY_OVERRUN_RVA, map::CRITICAL_BOMBARDMENT_TAP_RVA, map::GENERAL_CAPTURE_CALL_RVA, map::PARADROP_LANDING_CALL_RVA, map::RESISTANCE_ACTIVITY_RVA, map::BUILDING_NOTIFICATION_RVA, map::FOG_OF_WAR_RVA,
        world_lifetime_sites::CONSTRUCT.rva, world_lifetime_sites::RESET.rva, world_lifetime_sites::DELETE.rva, world_lifetime_sites::STATE_RELOAD.rva, world_lifetime_sites::STRAITS_RELOAD.rva, window::WINDOW_VTABLE_RVA, script::OPTION_COMMAND_VTABLE_RVA, cdecision::MISSION_COMPLETION_RETURN_RVA, engine_decisions::decision_runtime::ADMISSION_OVERRIDE_RVA,
        air_wing_equipment_mutations::SUBTRACT_VARIANT_RVA, combat_engagement_mutations::COMBAT_MANAGER_VTABLE_RVA, political_status_mutations::SET_POPULARITY_RVA, script_variable_mutations::CLEAR_RVA, script_variable_mutations::END_CONTEXT_RVA, script_variable_mutations::TLS_INDEX_RVA, country_input_mutations::PROVINCE_WEATHER_REBUILD_RVA,
        doctrine_mutations::EFFECTIVE_GAIN_STORES[0], doctrine_mutations::EFFECTIVE_GAIN_STORES[1], engine_decisions::cevent::VTABLE_RVA, engine_events::cnuke::VTABLE_RVA, engine_events::cevent_scope::VTABLE_RVA, engine_events::ccountry_experience_status::VTABLE_RVA,
        cdecision::VTABLE_RVA, engine_decisions::cdecision_cooldown::VTABLE_RVA, engine_decisions::cdecision_status::VTABLE_RVA, engine_decisions::ctimed_decision::VTABLE_RVA, engine_decisions::ctargeted_decision::VTABLE_RVA, engine_decisions::ctargeted_decision::TARGET_VTABLE_RVA,
    ]));
    use country_input_mutations as inputs;
    numbers!(out,
        "input numbers" [inputs::SYNC_RESEARCH_SLOTS, inputs::GROW_INTEL_NETWORK, inputs::PROJECT_REWARD_OPTION, inputs::PROJECT_DATABASE_RESYNC, inputs::REBUILD_LOCALIZED_NAME, inputs::REMOVE_UNIT_LEADER, inputs::FACTION_SHARING_BASE, inputs::WEATHER_EXPIRY_REBUILD, inputs::RESEARCH_PROGRESS,
            inputs::SET_RECRUITMENT_TARGET, inputs::SET_RECRUITMENT_RATIO, inputs::ADD_EXILE_MANPOWER, inputs::RESTORE_EXILE_MANPOWER, inputs::USE_EXILE_MANPOWER, inputs::SET_EXILE_MANPOWER_CAP, inputs::ADD_EXILE_LEGITIMACY, inputs::SET_EXILE_LEGITIMACY, inputs::EXILE_EQUIPMENT_LEGITIMACY,
            inputs::REFRESH_WING_CREWS, inputs::REFRESH_SHIP_CREWS, inputs::REMOVE_SHIP_CREWS, inputs::ADD_SENT_EXPEDITIONARY, inputs::REMOVE_SENT_EXPEDITIONARY, inputs::EFFECT_PROGRESS_SOURCE, inputs::WEATHER_WRITERS.start, inputs::WEATHER_WRITERS.end, inputs::CREW_WRITERS.start, inputs::CREW_WRITERS.end];
        "other numbers" [army_stat_mutations::EXPERIENCE_FIRST, army_stat_mutations::HISTORY_FIRST, army_stat_mutations::EXPERIENCE_TEMPLATE_SITE, building_mutations::DAMAGE_STEP, naval_tree_mutations::COUNTRY_SITES, orders_group_mutations::DAILY_UPDATE, faction_companion_mutations::ACCOUNT_STORE_FIRST, raid_mutations::FIRST_ROUTE_SITE, raid_mutations::ORIGIN_ROUTE_SITE,
            unit_leader_mutations::EXILE_GENERATION, unit_leader_mutations::EXILE_REMOVAL, unit_leader_mutations::DEPLOYMENT_PAYMENTS[0], unit_leader_mutations::DEPLOYMENT_PAYMENTS[1], doctrine_mutations::DOMAINS, world_input_mutations::DOMAINS, air_wing_equipment_mutations::RAID_LIFETIME_KEY, politics::DAILY_RECORDS, strikes::RAILWAY_GUN_CLASS];
        "role numbers" [character_role_mutations::COUNTRY_LEADER_MODIFIERS, character_role_mutations::COUNTRY_LEADER_DESTROY, character_role_mutations::COUNTRY_LEADER_MAP_INSERT, character_role_mutations::COUNTRY_LEADER_CREATE, character_role_mutations::ADVISOR_MODIFIERS, character_role_mutations::COUNTRY_LEADER_IDEOLOGY, character_role_mutations::CHARACTER_NAME, character_role_mutations::CHARACTER_REPAIR,
            character_roster_mutations::PUSH, character_roster_mutations::CLEAR, character_roster_mutations::SCIENTIST_BUILD, character_roster_mutations::SCIENTIST_ATTACH, character_roster_mutations::SCIENTIST_CLEAR, character_roster_mutations::SCIENTIST_TRAIT_ADD, character_roster_mutations::SCIENTIST_TRAIT_REMOVE, character_roster_mutations::SCIENTIST_TRAIT_RESET];
    );
    use engine_decisions::{cdecision_cooldown as cooldown, cdecision_status as status, cevent, ctargeted_decision as targeted, ctimed_decision as timed, decision_runtime as runtime};
    numbers!(out,
        "offsets of changes" [air_wing_equipment_mutations::MISSION, air_wing_equipment_mutations::TRAINING_STOP, air_wing_equipment_mutations::POOL, air_wing_equipment_mutations::ATTACHMENT_COVERAGE, air_wing_equipment_mutations::RAID_REFERENCE, combat_engagement_mutations::CHANGE_CONTROLLER_TARGET, combat_engagement_mutations::COMBAT_MANAGER_CACHED_VIEWER,
            local_subunit_mutations::BONUS_LIST, local_subunit_mutations::CLONE_COUNT, party_leader_mutations::VECTOR, script_variable_mutations::TEMPORARY_STORE, template_mutations::DATA, template_mutations::OCCUPATION_PARENT, template_mutations::OCCUPATION_MEMBERSHIP, template_mutations::EFFECT_SCOPE_COUNTRY, template_mutations::COMMAND_COUNTRY, world_input_mutations::CONTAINER_COUNTRY];
        "offsets of events" [script::DISPATCH_ACTOR_HOME, script::DISPATCH_SCOPE_HOME, script::OPTION_COMMAND_INSTANCE, script::OPTION_COMMAND_ACTOR, script::OPTION_COMMAND_SCOPE, window::WINDOW_PENDING_INSTANCE, window::WINDOW_EVENT, window::WINDOW_ACTOR_TAG, window::TITLE_STRING_FROM_FRAME.unsigned_abs(), window::DESCRIPTION_STRING_FROM_FRAME.unsigned_abs(), window::PICTURE_RESOLVED_FROM_FRAME.unsigned_abs(), window::PICTURE_KEY_FROM_STACK,
            engine_events::script_event_registry::PENDING_STRIDE, engine_events::script_event_registry::PENDING_INSTANCE, cevent::REFERENCE, cevent::TOKEN, cevent::OPTIONS, cevent::OPTION_COUNT, cevent::OPERATIVE_CHROME, cevent::LEADER_CHROME, cevent::MAJOR, cevent::HIDDEN, cevent::NEWS_CHROME, cevent::FIRE_FOR_SENDER, cevent::OPTION_TRIGGER_COUNT];
        "offsets of decisions" [cdecision::TOKEN, cdecision::TARGETED_TIMED, cooldown::DEFINITION, cooldown::DAYS, timed::DEFINITION, timed::DAYS, timed::STATE, timed::STATE_ACTIVE, targeted::DEFINITION, targeted::SELECTOR_VIEW, targeted::SELECTOR_COUNTRY, targeted::SELECTOR_NUMERIC, targeted::STATE, targeted::IGNORE, targeted::DAYS,
            status::COUNTRY, status::DECISIONS_TAKEN, status::RE_ENABLE, status::REMOVE, status::ACTIVE_TIMED, status::TARGETED, status::TARGETED_TIMED, status::RANDOM_ITEMS, status::RANDOM_ITEM_STRIDE, status::RANDOM_ITEM_DEFINITION, status::RANDOM_ITEM_SEED, status::RANDOM_ITEM_TARGET,
            runtime::CANDIDATE_HEADERS[0], runtime::CANDIDATE_HEADERS[1], runtime::CANDIDATE_HEADERS[2], runtime::CANDIDATE_HEADERS[3], runtime::CANDIDATE_STRIDE, runtime::CANDIDATE_DEFINITION, runtime::CANDIDATE_ROOT, runtime::IGNORED_TOKENS, runtime::REMOVAL_PASS_ACTIVE, runtime::EXPLICIT_TARGETS, runtime::REMOVE_REQUESTED];
    );
    line!(out, "decision lists", runtime::HEADERS);
    line!(out, "receiver arguments", ship_model_mutations::RECEIVER_ARGUMENT);
    line!(out, "window failures", window::VERDICT_FAILURE, window::PRESENTATION_FAILURE);
}
