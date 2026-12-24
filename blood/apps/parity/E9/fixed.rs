use crate::{Put, Text, line};
use engine_intelligence::{
    ccountry_intel_network as network, ccountry_operation_token_manager as tokens, intel_source_sites, intel_sources as sources,
    network_auxiliary::{self as auxiliary, kind}, propaganda_history as propaganda,
};
use engine_native_intelligence::{agency_upgrade_levels as upgrades, coperative_leader as operatives, operative_missions as missions};
use engine_native_politics::{cfaction_program_status as programs, cfaction_rule_status as rules, character_portrait_entry as portrait, chuman};
use engine_stability::cfaction_upgrade_status as seats;

pub fn tables(out: &mut String) {
    for status in 0..=20 { line!(out, "fixed upgrade status", Text(upgrades::status_name(status).as_bytes())) }
    line!(out, "fixed upgrade numbers", upgrades::STATUS_COUNT, upgrades::AUTHENTICATED, upgrades::NULL_DEFINITION, upgrades::DATABASE_UNAVAILABLE, upgrades::DEFINITION_NOT_REGISTERED);
    for site in intel_source_sites::SITES { line!(out, "fixed source site", Text(site.name.as_bytes()), site.rva.0) }
    for site in auxiliary::SITES { line!(out, "fixed network site", Text(site.name.as_bytes()), site.rva.0) }
    for literal in operatives::ASSIGNMENT_LITERALS { line!(out, "fixed assignment", literal.id()) }
    line!(out, "fixed source numbers", intel_source_sites::CHEAT_POOL, sources::ALLIED, sources::STATIC_CONTRIBUTIONS, sources::DYNAMIC_CONTRIBUTIONS, sources::PRIOR_CONTRIBUTIONS, sources::CRYPTOLOGY);
    line!(out, "fixed source numbers", sources::STATIC_POOLS, sources::DYNAMIC_POOLS, sources::LIFETIME, sources::CHEAT_REFERENCE, sources::RADAR_REFERENCE, sources::TOKEN_REFERENCE);
    line!(out, "fixed source numbers", sources::DYNAMIC_ACCUMULATORS, sources::STATIC_POOL_STRIDE, sources::DYNAMIC_POOL_STRIDE);
    line!(out, "fixed network numbers", auxiliary::NATIONAL, network::LOCAL_NETWORK, network::STATIC_SOURCE_REFERENCE, tokens::COUNTRY, tokens::VTABLE_RVA.0);
    line!(out, "fixed kinds", kind::NETWORK, kind::VERTEX, kind::EDGE, kind::PREVIOUS_SOURCE, kind::QUIET, kind::OPERATIVE, kind::RECORD, kind::SUBNETWORK, kind::COVERAGE);
    line!(out, "fixed kinds", kind::COVERABLE, kind::AGGREGATES, kind::MODIFIERS, kind::STATE, kind::CORE_STATE, kind::UNSELECTED_STRENGTH, kind::UNSELECTED_TARGET, kind::UNSELECTED_QUIET);
    let entry = auxiliary::Entry { kind: 7, subnetwork: 11, ordinal: 13, country: 17, ..Default::default() };
    line!(out, "fixed network key", entry.key());
    line!(out, "fixed propaganda", propaganda::DAILY_UPDATE_RVA.0, propaganda::RESET_RVA.0);
    line!(out, "fixed factions", programs::STATUS, rules::STATUS, seats::STATUS, seats::RESEARCH_SHARING, seats::DOCTRINE_SHARING, seats::SLOTS, seats::SLOT_STRIDE, seats::UNSET_CHANGE_HOUR_RVA.0);
    line!(out, "fixed people", portrait::IDENTITY, portrait::STRIDE, chuman::FLAGS);
}
