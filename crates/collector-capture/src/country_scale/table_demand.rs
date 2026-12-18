use crate::extended;
pub(crate) use collector_extended_support::demand::rows;
use collector_map_capture::map_capture::MapCapacities;
use engine_native_memory::Memory;

/// # Safety
/// Run only in the active session's serial sizing pass or before callback publication at attach.
/// Use that session's image, keep its observer storage live throughout, and exclude detach and
/// competing presizers.
pub unsafe fn presize(
    memory: &impl Memory,
    base: usize,
    map: &mut MapCapacities,
    extended: &mut extended::Capacities,
) -> Result<(), &'static str> {
    // SAFETY: The serialized sizing pass owns the observer storage and excludes teardown.
    unsafe { presize_periodic(memory, base, map, extended, true) }
}

/// # Safety
/// Run only in the active session's serial sizing pass or before callback publication at attach.
/// Use that session's image, keep its observer storage live throughout, and exclude detach and
/// competing presizers.
pub unsafe fn presize_periodic(
    memory: &impl Memory,
    base: usize,
    map: &mut MapCapacities,
    extended: &mut extended::Capacities,
    capacity_census: bool,
) -> Result<(), &'static str> {
    let dictionary = if capacity_census {
        extended.lexical.presize(memory, base, 0)
    } else {
        Ok(())
    };
    let state = super::demand_game_state(memory, base);
    let Some(state) = state? else {
        return dictionary;
    };
    let mut failure = dictionary.err();
    let mut accept = |result: Result<(), &'static str>| {
        if let Err(reason) = result {
            failure.get_or_insert(reason);
        }
    };
    if capacity_census {
        accept(
            rows(engine_native_air::cair_wing::count(memory, base, state))
                .map(|count| map.raise_air_wings(count)),
        );
        let naval = engine_native::cfleet::count(memory, base, state);
        for (index, outcome) in [naval.fleets, naval.task_forces, naval.ships]
            .into_iter()
            .enumerate()
        {
            accept(rows(outcome).map(|count| map.raise_naval(index, count)));
        }
    }
    macro_rules! size {
        (prompt, $result:expr $(,)?) => {
            accept($result)
        };
        (census, $result:expr $(,)?) => {
            if capacity_census {
                accept($result);
            }
        };
    }
    size!(
        census,
        rows(engine_railways::sprovince_supply_data::count(
            memory, base, state
        ))
        .map(|count| super::raise(&mut extended.economy.rows[2], super::rows(count, 1))),
    );
    size!(
        census,
        extended.province_unit_order.presize(memory, base, state)
    );
    size!(census, extended.governance.presize(memory, base, state));
    size!(census, extended.characters.presize(memory, base, state));
    size!(census, extended.projects.presize(memory, base, state));
    size!(
        prompt,
        // SAFETY: Runs in attach or the session's sole serial sizing pass against its live image.
        unsafe { extended.division_templates.presize(memory, base, state) },
    );
    size!(
        prompt,
        // SAFETY: Runs in attach or the session's sole serial sizing pass against its live image.
        unsafe {
            extended.industrial_organisations.presize(
                memory,
                base,
                state,
                &crate::acquisition_jobs::IntelEmbedded,
            )
        },
    );
    size!(census, extended.production.presize(memory, base, state));
    size!(census, extended.model_inputs.presize(memory, base, state));
    size!(
        prompt,
        // SAFETY: Runs in attach or the session's sole serial sizing pass against its live image.
        unsafe { extended.naval_counters.presize(memory, base, state) },
    );
    size!(census, extended.intel.presize(memory, base, state));
    size!(
        census,
        extended.country_stability.presize(memory, base, state)
    );
    size!(
        prompt,
        extended
            .division_presentation
            .presize_names(memory, base, state),
    );
    size!(
        census,
        extended.plans.presize_execution(memory, base, state)
    );
    size!(census, extended.weather.presize(memory, base, state));
    size!(census, extended.combat_progress.presize(memory, base));
    let equipment = extended.production.rows[2];
    extended
        .new_divisions
        .raise_for_equipment((equipment / 8).clamp(512, 4096).min(equipment));
    size!(census, extended.map_names.presize(memory, base, state));
    size!(
        census,
        extended.modifier_definitions.presize(memory, base, state),
    );
    size!(census, extended.naval_bases.presize(memory, base, state));
    size!(census, extended.map_facilities.presize(memory, base, state));
    size!(
        census,
        extended.raid_launch_inputs.presize(memory, base, state)
    );
    size!(census, extended.supply_trains.presize(memory, base, state));
    size!(
        census,
        extended.active_abilities.presize(memory, base, state)
    );
    size!(
        census,
        extended.faction_theatres.presize(memory, base, state)
    );
    size!(census, extended.logistics.presize(memory, base, state));
    size!(census, extended.hired_advisors.presize(memory, base, state));
    size!(
        census,
        extended.raid_target_statuses.presize(memory, base, state),
    );
    size!(census, extended.raid_state_inputs.presize(memory, base, state));
    size!(
        prompt,
        // SAFETY: Runs in attach or the session's sole serial sizing pass against its live image.
        unsafe { extended.combat_log.presize(memory, base, state) },
    );
    size!(
        prompt,
        // SAFETY: Runs in attach or the session's sole serial sizing pass against its live image.
        unsafe { extended.group_counters.presize(memory, base, state) },
    );
    size!(census, extended.air.presize(memory, base, state));
    size!(census, extended.naval_history.presize(memory, base, state));
    size!(census, extended.visibility.presize(memory, base, state));
    size!(census, extended.fog.presize(memory, base, state));
    size!(
        census,
        extended.country_tactic_unlocks.presize(memory, base, state),
    );
    size!(census, extended.construction.presize(memory, base, state));
    size!(
        prompt,
        // SAFETY: Runs in attach or the session's sole serial sizing pass against its live image.
        unsafe { extended.economy.presize(memory, base, state) },
    );
    size!(census, extended.session.presize(memory, base, state));
    size!(
        census,
        extended.naval_mission_inputs.presize(memory, base, state),
    );
    size!(
        census,
        extended.character_portraits.presize(memory, base, state),
    );
    size!(
        census,
        extended.army_icon_inputs.presize(memory, base, state)
    );
    size!(census, extended.leader_portraits.presize(memory, base));
    size!(census, extended.leader_paths.presize(memory, base));
    size!(
        census,
        extended.naval_result_details.presize(memory, base, state),
    );
    size!(
        census,
        extended.naval_combat_sources.presize(memory, base, state),
    );
    size!(census, map.presize_combats(memory, base));
    failure.map_or(Ok(()), Err)
}
