use collector_primitives::country_slots::MIN_COUNTRY_CELLS;

use crate::extended;
use crate::sampling;
use collector_map_capture::map_capture::MapCapacities;
use collector_primitives::country_slots::{raise, rows};
use engine_native_memory::Memory;
use engine_native::cgame_state;
use engine_native_intelligence::country_memory::Cache;
mod navies;
pub mod source_demand;
pub mod table_demand;

pub(crate) use collector_extended_support::demand::{demand_air_game_state, demand_game_state};

pub(crate) const ENGINE_SLOT_CEILING: usize = 1 << 16;

pub fn observe(memory: &impl Memory, base: usize) -> Option<usize> {
    let slots = cgame_state::read_country_registry_size(memory, base)?.slots();
    (slots <= ENGINE_SLOT_CEILING).then_some(slots)
}

pub fn observe_saved_targets(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<engine_scripts::saved_event_targets::Demand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    engine_scripts::saved_event_targets::demand(memory, base, state)
        .map(Some)
        .ok_or("saved target sizing demand unreadable or invalid")
}
pub fn observe_country_intel(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<usize>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    let rows = engine_native_intelligence::ccountry_intel::native_rows(memory, base, state)
        .ok_or("country intel sizing census unreadable or invalid")?;
    Ok(Some(rows))
}

pub fn observe_railway_gun_names(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<engine_railways::railway_gun_counter_inputs::NameDemand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    engine_railways::railway_gun_counter_inputs::name_demand(memory, base, state).map(Some)
}

pub struct MapDemand {
    pub states: Result<usize, &'static str>,
    pub provinces: Result<usize, &'static str>,
    pub(crate) rail_levels: Result<usize, &'static str>,
    pub carrier: Result<engine_native_air::cair_base::CarrierDemand, &'static str>,
    pub navies: navies::Demand,
}

impl MapDemand {
    pub fn map_refusals(&self) -> impl Iterator<Item = &'static str> {
        [
            self.states.err(),
            self.provinces.err(),
            self.rail_levels.err(),
            self.carrier.err(),
            self.carrier.as_ref().ok().and_then(|hint| hint.failure),
        ]
        .into_iter()
        .flatten()
    }
}

fn province_slots(memory: &impl Memory, state: usize) -> Result<usize, &'static str> {
    let root = state
        .checked_add(cgame_state::PROVINCES)
        .and_then(|address| engine_native_memory::cpdx_array::Array::read(memory, address, 8))
        .ok_or("map sizing province census unreadable or invalid")?;
    if root.count < 2 {
        return Err("map sizing province census empty");
    }
    Ok(root.count as usize)
}

pub fn observe_map(memory: &impl Memory, base: usize) -> Result<Option<MapDemand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    let states = state
        .checked_add(cgame_state::STATES)
        .and_then(|address| engine_native_memory::cpdx_array::Array::read(memory, address, 8))
        .map(|array| array.count as usize)
        .ok_or("map sizing state census unreadable or invalid");
    Ok(Some(MapDemand {
        states,
        provinces: province_slots(memory, state),
        rail_levels: engine_railways::crailway_manager::selected_inputs::demand(
            memory, base, state,
        ),
        carrier: engine_native_air::cair_base::carrier_demand(memory, base, state),
        navies: navies::observe(memory, base, state),
    }))
}

pub fn observe_presentation_census(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<engine_native::carmy::PresentationDemand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    engine_native::carmy::presentation_demand(memory, base, state).map(Some)
}

pub fn observe_production_output(memory: &impl Memory, base: usize) -> Option<usize> {
    let observe = || {
        let Some(state) = demand_game_state(memory, base)? else {
            return Ok(None);
        };
        engine_production::line_output_sites::output_events_per_pass(memory, base, state).map(Some)
    };
    match observe() {
        Ok(events) => events,
        Err(reason) => {
            collector_output::line_output::refuse_sizing(reason);
            None
        }
    }
}
pub fn observe_land_details(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<engine_native_land::land_combat_details::DetailDemand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    engine_native_land::land_combat_details::detail_demand(memory, base, state).map(Some)
}
pub fn observe_naval_details(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<engine_naval_history::naval_combat_demand::Demand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    engine_naval_history::naval_combat_demand::demand(memory, base, state).map(Some)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RaidArenas {
    pub type_tokens: usize,
    pub reservation_words: usize,
    pub path_rows: usize,
    pub facility_rows: usize,
    pub air_regions: usize,
    pub counteroperatives: usize,
    pub failures: [Option<&'static str>; 5],
}

pub fn observe_raid_arenas(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<RaidArenas>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    let parents = engine_native_air::craid_system::required_type_tokens(memory, base, state)?;
    let player = engine_visibility::cplayer_status_cache::required_tokens(memory, base, state);
    let reservation_words =
        engine_native_air::raid_launch_inputs::required_reservations(memory, base, state)?;
    let facility_rows = match engine_raid_inputs::raid_facilities::count(memory, base, state) {
        engine_native_memory::walk::Outcome::Rows { len } => Ok(len),
        engine_native_memory::walk::Outcome::Truncated { len, unread_rows } => len
            .checked_add(unread_rows as usize)
            .ok_or("raid facility sizing count overflow"),
        engine_native_memory::walk::Outcome::Unavailable { reason } => Err(reason),
    };
    let air_regions = state
        .checked_add(cgame_state::STRATEGIC_REGIONS)
        .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, 8))
        .map(|array| array.count as usize)
        .ok_or("raid region sizing header unreadable or invalid");
    let path_rows = {
        use engine_raid_inputs::raid_path_memo::{Dispatcher, required_rows};
        required_rows(memory, base, state, Dispatcher::Land)
            .zip(required_rows(memory, base, state, Dispatcher::Naval))
            .map(|(land, naval)| land.max(naval))
            .ok_or("raid path sizing header unreadable or invalid")
    };
    let counteroperatives =
        engine_raid_inputs::raid_intel_inputs::required_operatives(memory, base, state);
    Ok(Some(RaidArenas {
        type_tokens: parents
            .checked_add(player.unwrap_or(0))
            .ok_or("raid token sizing count overflow")?,
        reservation_words,
        path_rows: path_rows.unwrap_or(0),
        facility_rows: facility_rows.unwrap_or(0),
        air_regions: air_regions.unwrap_or(0),
        counteroperatives: counteroperatives.unwrap_or(0),
        failures: [
            player.err(),
            path_rows.err(),
            facility_rows.err(),
            air_regions.err(),
            counteroperatives.err(),
        ],
    }))
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharacterDemand {
    pub characters: engine_native::ccharacter::Demand,
    pub unit_leader_bytes: usize,
    pub flags: usize,
    pub variables: collector_intel::intel::VariableDemand,
}

pub fn observe_characters(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<CharacterDemand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    Ok(Some(CharacterDemand {
        characters: engine_native::ccharacter::demand(memory, base, state)?,
        unit_leader_bytes: engine_native::cunit_leader::text_demand(memory, base, state)?,
        flags: collector_intel::intel::script_flag_demand(memory, base, state)
            .ok_or("script flag demand unreadable")?,
        variables: collector_intel::intel::script_variable_demand(memory, base, state)
            .ok_or("script variable demand unreadable")?,
    }))
}

pub fn observe_reserved_visibility(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<usize>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    engine_native::crelation::status::reserved_visibility_demand(memory, base, state).map(Some)
}

pub fn observe_politics_demand(
    memory: &impl Memory,
    base: usize,
    slots: usize,
    frames: usize,
) -> Option<usize> {
    (|| {
        let mut records = slots
            .checked_mul(engine_events::politics_sites::DAILY_RECORDS)
            .ok_or("politics staging record demand overflow")?;
        if let Some(state) = demand_game_state(memory, base)? {
            records = records.max(engine_events::politics_sites::daily_record_demand(
                memory, base, state,
            )?);
        }
        records
            .checked_mul(frames.max(sampling::BUFFERS))
            .ok_or("politics staging backlog demand overflow")
    })()
    .ok()
}

pub(crate) fn observe_advisor_modifiers(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<engine_native::cadvisor::ModifierDemand>, &'static str> {
    demand_game_state(memory, base).and_then(|state| {
        state
            .map(|state| engine_native::cadvisor::modifier_demand(memory, base, state))
            .transpose()
    })
}

pub(crate) fn observe_production_modifiers(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<engine_production::production_modifiers::Demand>, &'static str> {
    demand_game_state(memory, base).and_then(|state| {
        state
            .map(|state| engine_production::production_modifiers::demand(memory, base, state))
            .transpose()
    })
}

pub(crate) fn observe_land_event_words(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<usize>, &'static str> {
    demand_game_state(memory, base).and_then(|state| {
        state
            .map(|state| engine_land_inputs::land_events::word_demand(memory, base, state))
            .transpose()
    })
}

pub fn observe_fuel_unit_demand(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<[usize; 12]>, &'static str> {
    demand_air_game_state(memory, base).and_then(|state| {
        state
            .map(|state| engine_fuel::fuel_demand::demand(memory, base, state))
            .transpose()
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoliticsDemand {
    pub war_overview: engine_native::cwar_relation::overview::Demand,
    pub(crate) active_characters: usize,
    pub(crate) retired_characters: usize,
    pub(crate) party_leaders: usize,
    pub(crate) civil_wars: usize,
    pub(crate) advisor_tokens: usize,
    pub(crate) advisor_token_bytes: usize,
    pub(crate) faction_advisors: usize,
    pub(crate) faction_advisor_bytes: usize,
    pub(crate) agency_name_bytes: usize,
    pub(crate) agency_upgrade_rows: usize,
    pub(crate) agency_upgrade_definitions: usize,
    pub(crate) operation_rows: usize,
    pub(crate) operation_assignments: usize,
    pub(crate) operation_description_bytes: usize,
    pub(crate) operation_parts: usize,
    pub(crate) operative_memberships: usize,
    pub(crate) operative_name_bytes: usize,
    pub(crate) operative_missions: usize,
    pub(crate) operative_mission_bytes: usize,
    pub(crate) strategic_operatives: usize,
    pub(crate) strategic_operative_entries: usize,
    pub(crate) available_advisors: usize,
    pub(crate) available_advisor_bytes: usize,
    pub(crate) advisor_modifiers: engine_native::cadvisor::ModifierDemand,
    pub(crate) country_rosters: engine_native::ccountry::RosterDemand,
    pub pride_name_bytes: usize,
    pub(crate) pride_name_failure: Option<&'static str>,
    optional_failures: [Option<&'static str>; 4],
    pub(crate) timed_ideas: engine_native_politics::cpolitical_status::IdeaDemand,
    pub(crate) decision_random_items: engine_decisions::cdecision_status::RandomItemDemand,
    pub(crate) effect_rosters: engine_native::ccountry::EffectRosterDemand,
    pub(crate) captured_operatives: usize,
    pub(crate) occupied_countries: usize,
    pub(crate) reserved_naming_bytes: usize,
    pub(crate) original_tag_lists: engine_stability::original_tag_lists::Demand,
    pub(crate) country_array: usize,
    pub(crate) co_belligerents: usize,
    pub character_inputs: collector_characters::extended::character_inputs::Demand,
}

impl PoliticsDemand {
    pub fn failures(&self) -> impl Iterator<Item = &'static str> {
        [self.pride_name_failure]
            .into_iter()
            .chain(self.optional_failures)
            .flatten()
    }

    pub fn exceeds(&self, seen: &Self) -> bool {
        self.agency_name_bytes > seen.agency_name_bytes
            || self.agency_upgrade_rows > seen.agency_upgrade_rows
            || self.agency_upgrade_definitions > seen.agency_upgrade_definitions
            || self.operation_rows > seen.operation_rows
            || self.operation_assignments > seen.operation_assignments
            || self.operation_description_bytes > seen.operation_description_bytes
            || self.operation_parts > seen.operation_parts
            || self.operative_memberships > seen.operative_memberships
            || self.operative_name_bytes > seen.operative_name_bytes
            || self.operative_missions > seen.operative_missions
            || self.operative_mission_bytes > seen.operative_mission_bytes
            || self.strategic_operatives > seen.strategic_operatives
            || self.strategic_operative_entries > seen.strategic_operative_entries
            || self.war_overview.relations > seen.war_overview.relations
            || self.war_overview.owned > seen.war_overview.owned
            || self.war_overview.goals > seen.war_overview.goals
            || self.available_advisors > seen.available_advisors
            || self.available_advisor_bytes > seen.available_advisor_bytes
            || self.advisor_modifiers.rows > seen.advisor_modifiers.rows
            || self.advisor_modifiers.bytes > seen.advisor_modifiers.bytes
            || self.advisor_modifiers.tooltip_bytes > seen.advisor_modifiers.tooltip_bytes
            || self.timed_ideas.rows > seen.timed_ideas.rows
            || self.timed_ideas.bytes > seen.timed_ideas.bytes
            || self.decision_random_items.rows > seen.decision_random_items.rows
            || self.decision_random_items.bytes > seen.decision_random_items.bytes
            || self.effect_rosters.neighbors > seen.effect_rosters.neighbors
            || self.effect_rosters.policies > seen.effect_rosters.policies
            || self.captured_operatives > seen.captured_operatives
            || self.occupied_countries > seen.occupied_countries
            || self.reserved_naming_bytes > seen.reserved_naming_bytes
            || self.original_tag_lists.buckets > seen.original_tag_lists.buckets
            || self.original_tag_lists.members > seen.original_tag_lists.members
            || self.country_array > seen.country_array
            || self.co_belligerents > seen.co_belligerents
            || self.country_rosters.states > seen.country_rosters.states
            || self.country_rosters.leaders > seen.country_rosters.leaders
            || self.pride_name_bytes > seen.pride_name_bytes
            || self.active_characters > seen.active_characters
            || self.retired_characters > seen.retired_characters
            || self.party_leaders > seen.party_leaders
            || self.civil_wars > seen.civil_wars
            || self.advisor_tokens > seen.advisor_tokens
            || self.advisor_token_bytes > seen.advisor_token_bytes
            || self.faction_advisors > seen.faction_advisors
            || self.faction_advisor_bytes > seen.faction_advisor_bytes
            || self.character_inputs.exceeds(&seen.character_inputs)
    }

    pub fn max(self, other: Self) -> Self {
        Self {
            war_overview: engine_native::cwar_relation::overview::Demand {
                relations: self
                    .war_overview
                    .relations
                    .max(other.war_overview.relations),
                owned: self.war_overview.owned.max(other.war_overview.owned),
                goals: self.war_overview.goals.max(other.war_overview.goals),
            },
            agency_name_bytes: self.agency_name_bytes.max(other.agency_name_bytes),
            agency_upgrade_rows: self.agency_upgrade_rows.max(other.agency_upgrade_rows),
            agency_upgrade_definitions: self
                .agency_upgrade_definitions
                .max(other.agency_upgrade_definitions),
            operation_rows: self.operation_rows.max(other.operation_rows),
            operation_assignments: self.operation_assignments.max(other.operation_assignments),
            operation_description_bytes: self
                .operation_description_bytes
                .max(other.operation_description_bytes),
            operation_parts: self.operation_parts.max(other.operation_parts),
            operative_memberships: self.operative_memberships.max(other.operative_memberships),
            operative_name_bytes: self.operative_name_bytes.max(other.operative_name_bytes),
            operative_missions: self.operative_missions.max(other.operative_missions),
            operative_mission_bytes: self
                .operative_mission_bytes
                .max(other.operative_mission_bytes),
            strategic_operatives: self.strategic_operatives.max(other.strategic_operatives),
            strategic_operative_entries: self
                .strategic_operative_entries
                .max(other.strategic_operative_entries),
            available_advisors: self.available_advisors.max(other.available_advisors),
            available_advisor_bytes: self
                .available_advisor_bytes
                .max(other.available_advisor_bytes),
            advisor_modifiers: engine_native::cadvisor::ModifierDemand {
                rows: self
                    .advisor_modifiers
                    .rows
                    .max(other.advisor_modifiers.rows),
                bytes: self
                    .advisor_modifiers
                    .bytes
                    .max(other.advisor_modifiers.bytes),
                tooltip_bytes: self
                    .advisor_modifiers
                    .tooltip_bytes
                    .max(other.advisor_modifiers.tooltip_bytes),
            },
            timed_ideas: engine_native_politics::cpolitical_status::IdeaDemand {
                rows: self.timed_ideas.rows.max(other.timed_ideas.rows),
                bytes: self.timed_ideas.bytes.max(other.timed_ideas.bytes),
            },
            decision_random_items: engine_decisions::cdecision_status::RandomItemDemand {
                rows: self
                    .decision_random_items
                    .rows
                    .max(other.decision_random_items.rows),
                bytes: self
                    .decision_random_items
                    .bytes
                    .max(other.decision_random_items.bytes),
            },
            effect_rosters: engine_native::ccountry::EffectRosterDemand {
                neighbors: self
                    .effect_rosters
                    .neighbors
                    .max(other.effect_rosters.neighbors),
                policies: self
                    .effect_rosters
                    .policies
                    .max(other.effect_rosters.policies),
            },
            captured_operatives: self.captured_operatives.max(other.captured_operatives),
            occupied_countries: self.occupied_countries.max(other.occupied_countries),
            reserved_naming_bytes: self.reserved_naming_bytes.max(other.reserved_naming_bytes),
            original_tag_lists: self.original_tag_lists.max(other.original_tag_lists),
            country_array: self.country_array.max(other.country_array),
            co_belligerents: self.co_belligerents.max(other.co_belligerents),
            country_rosters: engine_native::ccountry::RosterDemand {
                states: self
                    .country_rosters
                    .states
                    .max(other.country_rosters.states),
                leaders: self
                    .country_rosters
                    .leaders
                    .max(other.country_rosters.leaders),
            },
            pride_name_bytes: self.pride_name_bytes.max(other.pride_name_bytes),
            pride_name_failure: other.pride_name_failure,
            optional_failures: other.optional_failures,
            active_characters: self.active_characters.max(other.active_characters),
            retired_characters: self.retired_characters.max(other.retired_characters),
            party_leaders: self.party_leaders.max(other.party_leaders),
            civil_wars: self.civil_wars.max(other.civil_wars),
            advisor_tokens: self.advisor_tokens.max(other.advisor_tokens),
            advisor_token_bytes: self.advisor_token_bytes.max(other.advisor_token_bytes),
            faction_advisors: self.faction_advisors.max(other.faction_advisors),
            faction_advisor_bytes: self.faction_advisor_bytes.max(other.faction_advisor_bytes),
            character_inputs: self.character_inputs.max(other.character_inputs),
        }
    }
}

pub fn observe_politics(
    memory: &impl Memory,
    base: usize,
) -> Result<Option<PoliticsDemand>, &'static str> {
    let Some(state) = demand_game_state(memory, base)? else {
        return Ok(None);
    };
    let demand = |outcome: engine_native_memory::walk::Outcome| match outcome {
        engine_native_memory::walk::Outcome::Rows { len } => Ok(len),
        engine_native_memory::walk::Outcome::Truncated { len, unread_rows } => len
            .checked_add(unread_rows as usize)
            .ok_or("politics demand row count overflow"),
        engine_native_memory::walk::Outcome::Unavailable { reason } => Err(reason),
    };
    let tokens = engine_characters::advisor_tokens::count(memory, base, state);
    let advisor_tokens = demand(tokens.outcome)?;
    let factions = engine_native::cfaction::count_advisors(memory, base, state);
    let faction_advisors = demand(factions.outcome)?;
    let [active, retired] = engine_native_politics::ccountry_characters::count_records(memory, base, state);
    let active_characters = demand(active)?;
    let retired_characters = demand(retired)?;
    let agencies = engine_native_intelligence::cintelligence_agency::count(memory, base, state);
    demand(agencies.outcome)?;
    let operatives = engine_native_intelligence::coperative_leader::count(memory, base, state);
    let operative_memberships = demand(operatives.outcome)?
        .checked_sub(operatives.refused_rows as usize)
        .ok_or("operative refusal count exceeds demand")?;
    let missions = collector_intel::intel::operative_mission_demand(memory, base, state);
    let operative_missions = demand(missions.outcome)?;
    let strategic = engine_intelligence::strategic_operatives::count(memory, base, state);
    let strategic_operatives = demand(strategic.outcome)?;
    let (available_advisors, available_advisor_bytes) =
        engine_native_politics::ccountry_characters::demand_available(memory, base, state)?;
    let advisor_modifiers =
        collector_characters::extended::characters::advisors::live_modifier_demand();
    let mut pride_name_bytes = 0_usize;
    let mut pride_name_failure = None;
    let mut references = engine_native_parts::creference_registry::ScopedResolver::new(base);
    let country_rosters = engine_native::ccountry::counter_roster_demand_with_pride_observer(
        memory,
        base,
        state,
        &mut |reference| {
            let observed = reference
                .and_then(|handle| pride_name_demand(memory, base, handle, &mut references))
                .and_then(|bytes| {
                    pride_name_bytes
                        .checked_add(bytes)
                        .ok_or("pride ship name sizing byte overflow")
                });
            match observed {
                Ok(bytes) => pride_name_bytes = bytes,
                Err(reason) => {
                    pride_name_failure.get_or_insert(reason);
                }
            }
        },
    )?;
    let upgrades = engine_native_intelligence::agency_upgrade_levels::native_demand(memory, base, state)?;
    let operations = engine_intelligence::ccountry_operation_manager::demand(memory, base, state)?;
    let reserved_naming_bytes =
        engine_native::ccountry::read_country_naming_demand(memory, base, state);
    let original_tag_lists = engine_stability::original_tag_lists::demand(memory, state);
    let country_array = engine_stability::country_roster::demand(memory, base, state);
    let (co_belligerents, co_belligerent_failure) =
        collector_country_counters::country_counters::co_belligerent_demand(memory, base, state);
    Ok(Some(PoliticsDemand {
        war_overview: engine_native::cwar_relation::overview::demand(memory, base, state)?,
        agency_name_bytes: agencies.required_bytes,
        agency_upgrade_rows: upgrades.rows,
        agency_upgrade_definitions: upgrades.catalog,
        operation_rows: operations.rows,
        operation_assignments: operations.assignments,
        operation_description_bytes: operations.description_bytes,
        operation_parts: operations.parts,
        operative_memberships,
        operative_name_bytes: operatives.required_bytes,
        operative_missions,
        operative_mission_bytes: missions.required_bytes,
        strategic_operatives,
        strategic_operative_entries: strategic.required_entries,
        available_advisors,
        available_advisor_bytes,
        advisor_modifiers,
        country_rosters,
        pride_name_bytes,
        pride_name_failure,
        timed_ideas: engine_native_politics::cpolitical_status::timed_idea_demand(memory, base, state)?,
        decision_random_items: engine_decisions::cdecision_status::random_item_demand(
            memory, base, state,
        )?,
        effect_rosters: engine_native::ccountry::counter_effect_roster_demand(memory, base, state)?,
        captured_operatives: engine_native_intelligence::cintelligence_agency::captured_operative_demand(
            memory, base, state,
        )?,
        occupied_countries: engine_occupation::ccountry_occupation_status::occupied_demand(
            memory, base, state,
        )?,
        reserved_naming_bytes: reserved_naming_bytes.unwrap_or_default(),
        original_tag_lists: original_tag_lists.unwrap_or_default(),
        country_array: country_array.unwrap_or_default(),
        optional_failures: [
            reserved_naming_bytes.err(),
            original_tag_lists.err(),
            country_array.err(),
            co_belligerent_failure,
        ],
        co_belligerents,
        active_characters,
        retired_characters,
        party_leaders: engine_native_politics::cpolitical_status::party_leader_demand(memory, base, state)?,
        civil_wars: demand(engine_native::ccountry::count_civil_wars(
            memory, base, state,
        ))?,
        advisor_tokens,
        advisor_token_bytes: tokens.required_bytes,
        faction_advisors,
        faction_advisor_bytes: factions.required_bytes,
        character_inputs: collector_characters::extended::character_inputs::Demand::observe(
            memory, base, state,
        )?,
    }))
}

fn pride_name_demand(
    memory: &impl Memory,
    base: usize,
    handle: u64,
    references: &mut engine_native_parts::creference_registry::ScopedResolver,
) -> Result<usize, &'static str> {
    if handle == 0 {
        return Ok(0);
    }
    let Some(ship) = references.resolve(memory, handle)? else {
        return Ok(0);
    };
    engine_native::cship::cached_name_demand(memory, base, ship, handle)
}

#[derive(Clone, Copy, PartialEq)]
pub struct Sizing {
    pub core: [usize; 12],
    pub map: MapCapacities,
    pub extended: extended::Capacities,
    pub country_cells: usize,
    pub content: engine_dlc::cdlc_manager::Counts,
}

impl Sizing {
    pub fn for_slots(slots: usize) -> Self {
        let mut sizing = Self {
            core: sampling::INITIAL_CAPACITIES,
            map: MapCapacities::default(),
            extended: extended::Capacities::default(),
            country_cells: MIN_COUNTRY_CELLS,
            content: engine_dlc::cdlc_manager::Counts::default(),
        };
        sizing.raise_for_slots(slots);
        sizing.extended.raise_for_states(sizing.core[3]);
        sizing
    }

    pub fn raise_for_slots(&mut self, slots: usize) {
        sampling::raise_for_countries(&mut self.core, slots);
        self.map.raise_for_countries(slots);
        self.extended.raise_for_countries(slots);
        raise(
            &mut self.country_cells,
            Cache::cells_for_countries(slots, MIN_COUNTRY_CELLS),
        );
    }

    pub fn raise_for_map(&mut self, demand: &MapDemand) {
        if let Ok(levels) = demand.rail_levels {
            raise(&mut self.extended.naval_history.rail_levels, levels);
        }
        if let Ok(states) = demand.states {
            raise(&mut self.core[3], states);
        }
        self.extended.raise_for_states(self.core[3]);
        if let Ok(provinces) = demand.provinces {
            raise(&mut self.core[1], provinces.saturating_sub(1));
        }
        self.extended
            .raise_for_provinces(demand.provinces.unwrap_or(0));
    }
}
