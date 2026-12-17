use crate::spooling::unavailable;
use collector_map_capture::map_capture::MapCaptured;
use collector_primitives::table_capture::CaptureRows;
use collector_projection::projection::Projection;
use collector_projection::projection::project_table;
use collector_projection::projection::scalar_table;
use engine_native_air::cair_wing;
use engine_native::{
    cfleet,
    cland_combat,
    cnaval_combat,
    cnaval_combatant,
    corder_instance,
    cship,
    ctask_force,
};
use engine_native_memory::walk::Outcome;
use engine_native_politics::chuman;
use replay_data::{
    rows::AirWingRow, rows::ArmyOrderRow, rows::FleetRow, rows::HumanControllerRow,
    rows::LandCombatRow, rows::NavalCombatParticipantRow, rows::NavalCombatRow, rows::PlayerRow,
    rows::ShipRow, rows::TaskForceRow, rows::tables,
};
use replay_frame::frame::TableInput;

pub(crate) fn table_inputs(
    captured: &MapCaptured,
    mut projection: Option<&mut Projection<'_>>,
) -> [TableInput; 10] {
    let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Map);
    [
        players(
            &captured.players,
            &captured.player_names,
            captured.player_names_len,
            projection.as_deref_mut(),
        ),
        controllers(&captured.human_controllers, projection.as_deref_mut()),
        land_combats(
            &captured.land_combats,
            &captured.land_participants,
            &captured.land_classes,
            captured.land_participants_len,
            projection.as_deref_mut(),
        ),
        fleets(
            &captured.naval.fleets,
            &captured.naval.fleet_names,
            projection.as_deref_mut(),
        ),
        task_forces(&captured.naval.task_forces, projection.as_deref_mut()),
        ships(
            &captured.naval.ships,
            &captured.naval.ship_names,
            &captured.naval.ship_overrides,
            projection.as_deref_mut(),
        ),
        naval_combats(&captured.naval_combats, projection.as_deref_mut()),
        naval_participants(
            &captured.naval_combat_participants,
            projection.as_deref_mut(),
        ),
        air_wings(
            &captured.air_wings,
            &captured.air_wing_names,
            captured.air_wing_names_len,
            captured.orders.roots(),
            projection.as_deref_mut(),
        ),
        army_orders(
            &captured.orders.rows,
            &captured.orders.geometry,
            captured.orders.geometry_len,
            projection,
        ),
    ]
}

fn source<T>(captured: &CaptureRows<T>, outcome: Outcome) -> Result<&[T], TableInput> {
    match outcome {
        Outcome::Unavailable { reason } => Err(unavailable(reason).into()),
        Outcome::Rows { len } | Outcome::Truncated { len, .. } => captured
            .rows
            .get(..len)
            .ok_or_else(|| unavailable("walker row count exceeds allocated buffer").into()),
    }
}

fn range<T>(arena: &[T], start: usize, len: usize) -> Option<&[T]> {
    arena.get(start..start.checked_add(len)?)
}

fn players(
    captured: &CaptureRows<chuman::Row>,
    names: &[u8],
    names_len: usize,
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    let outcome = captured.outcome;
    let rows = match source(captured, outcome) {
        Ok(rows) => rows,
        Err(failure) => return failure,
    };
    let Some(names) = names.get(..names_len) else {
        return unavailable("player bytes lie outside the captured byte arena").into();
    };
    if rows.iter().any(|row| range(names, row.name_start, row.name_len).is_none()) {
        return unavailable("player bytes lie outside the captured byte arena").into();
    }
    project_table::<tables::Players, _>(
        projection,
        outcome,
        rows,
        |row| u128::from(row.id as u32),
        |row, previous| {
            row.id == previous.id
                && replay_data::rows::Recorded::Value(row.ordinal) == previous.ordinal
                && row.country == previous.country
                && row.flags == previous.flags
                && names[row.name_start..row.name_start + row.name_len] == previous.name
        },
        |row| PlayerRow {
            ordinal: row.ordinal.into(),
            id: row.id,
            country: row.country,
            flags: row.flags,
            user: Default::default(),
            name: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &names[row.name_start..row.name_start + row.name_len],
            )),
        },
    )
}

fn controllers(
    captured: &CaptureRows<chuman::ControllerRow>,
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    scalar_table::<tables::HumanControllers, _>(
        projection,
        captured.outcome,
        &captured.rows,
        |row| u128::from(row.country),
        |row| HumanControllerRow {
            country: row.country,
            count: row.count,
        },
    )
}

fn land_combats(
    captured: &CaptureRows<cland_combat::Row>,
    participants: &[u64],
    classes: &[u32],
    participants_len: usize,
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    let outcome = captured.outcome;
    let rows = match source(captured, outcome) {
        Ok(rows) => rows,
        Err(failure) => return failure,
    };
    let (Some(participants), Some(classes)) = (
        participants.get(..participants_len),
        classes.get(..participants_len),
    ) else {
        return unavailable("land combat members lie outside the captured reference arena").into();
    };
    let mut scratch = Vec::new();
    let maximum = rows
        .iter()
        .map(|row| row.attacker_len.max(row.defender_len))
        .max()
        .unwrap_or(0);
    if engine_allocation::reserve_exact(&mut scratch, maximum).is_err() {
        return unavailable("collector allocation failed").into();
    }
    for row in rows {
        for (start, len) in [
            (row.attacker_start, row.attacker_len),
            (row.defender_start, row.defender_len),
        ] {
            let Some(members) = range(participants, start, len) else {
                return unavailable("land combat members lie outside the captured reference arena")
                    .into();
            };
            scratch.clear();
            scratch.extend_from_slice(members);
            scratch.sort_unstable();
            if scratch.windows(2).any(|pair| pair[0] == pair[1]) {
                return unavailable("land combat side contains duplicate army references").into();
            }
        }
    }
    project_table::<tables::LandCombats, _>(
        projection,
        outcome,
        rows,
        |row| u128::from(row.id),
        |row, previous| {
            row.id == previous.id
                && row.province == previous.province
                && row.duration == previous.duration
                && row.day == previous.day
                && participants[row.attacker_start..row.attacker_start + row.attacker_len]
                    == previous.attackers
                && participants[row.defender_start..row.defender_start + row.defender_len]
                    == previous.defenders
                && classes[row.attacker_start..row.attacker_start + row.attacker_len]
                    == previous.attacker_classes
                && classes[row.defender_start..row.defender_start + row.defender_len]
                    == previous.defender_classes
        },
        |row| LandCombatRow {
            id: row.id,
            province: row.province,
            duration: row.duration,
            day: row.day,
            attackers: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &participants[row.attacker_start..row.attacker_start + row.attacker_len],
            )),
            defenders: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &participants[row.defender_start..row.defender_start + row.defender_len],
            )),
            attacker_classes: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &classes[row.attacker_start..row.attacker_start + row.attacker_len],
            )),
            defender_classes: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &classes[row.defender_start..row.defender_start + row.defender_len],
            )),
        },
    )
}

fn fleets(
    captured: &CaptureRows<cfleet::Row>,
    names: &[u8],
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    scalar_table::<tables::Fleets, _>(
        projection,
        captured.outcome,
        &captured.rows,
        |row| u128::from(row.id),
        |row| FleetRow {
            id: row.id,
            owner: row.owner,
            home_base: row.home_base,
            name: if row.name_known {
                range(names, row.name_start, row.name_len)
                    .map(|bytes| engine_allocation::owned_vec(engine_allocation::copy_vec(bytes)))
            } else {
                None
            }
            .into(),
            leader: row.leader.into(),
        },
    )
}

fn task_forces(
    captured: &CaptureRows<ctask_force::Row>,
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    scalar_table::<tables::TaskForces, _>(
        projection,
        captured.outcome,
        &captured.rows,
        |row| u128::from(row.id),
        |row| TaskForceRow {
            id: row.id,
            fleet: row.fleet,
            roster_owner: row.roster_owner,
            logical_owner: row.logical_owner,
            expeditionary_owner: row.expeditionary_owner,
            province: row.province,
            mission: row.mission,
            route_count: row.route_count,
            combat_references: row.combat_references,
        },
    )
}

fn ships(
    captured: &CaptureRows<cship::Row>,
    names: &[u8],
    overrides: &[u8],
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    let rows = match source(captured, captured.outcome) {
        Ok(rows) => rows,
        Err(failure) => return failure,
    };
    let name = |row: &cship::Row| row.name.and_then(|(start, len)| range(names, start, len));
    let naming = |row: &cship::Row| {
        let raw = row.naming?;
        Some((
            raw,
            range(overrides, raw.override_name.0, raw.override_name.1)?,
        ))
    };
    let owned = |bytes: &[u8]| engine_allocation::owned_vec(engine_allocation::copy_vec(bytes));
    project_table::<tables::Ships, _>(
        projection,
        captured.outcome,
        rows,
        |row| u128::from(row.id),
        |row, previous| {
            row.id == previous.id
                && row.task_force == previous.task_force
                && row.strength == previous.strength
                && row.organisation == previous.organisation
                && ShipRow::EXPERIENCE_STEP.round(row.experience) == previous.experience
                && row.category == previous.category
                && row.sunk_convoys == previous.sunk_convoys
                && row.class_id == previous.class_id
                && replay_data::rows::Recorded::Value(row.acquired_manpower)
                    == previous.acquired_manpower
                && replay_data::rows::Recorded::Value(row.required_manpower)
                    == previous.required_manpower
                && matches!(&previous.name, replay_data::rows::Recorded::Value(value) if value.as_deref() == name(row))
                && match (&previous.naming, naming(row)) {
                    (replay_data::rows::Recorded::Value(None), None) => true,
                    (replay_data::rows::Recorded::Value(Some(old)), Some((raw, bytes))) => {
                        old.kind == raw.kind
                            && old.order == raw.order
                            && old.ordered == raw.ordered
                            && old.programmatic == raw.programmatic
                            && old.equipment == raw.equipment
                            && old.override_name == bytes
                    }
                    _ => false,
                }
        },
        |row| ShipRow {
            name: name(row).map(owned).into(),
            naming: naming(row)
                .map(|(raw, bytes)| replay_data::rows::ShipNamingOperands {
                    kind: raw.kind,
                    order: raw.order,
                    ordered: raw.ordered,
                    override_name: owned(bytes),
                    programmatic: raw.programmatic,
                    equipment: raw.equipment,
                })
                .into(),
            required_manpower: row.required_manpower.into(),
            id: row.id,
            task_force: row.task_force,
            strength: row.strength,
            organisation: row.organisation,
            experience: row.experience,
            category: row.category,
            sunk_convoys: row.sunk_convoys,
            class_id: row.class_id,
            acquired_manpower: row.acquired_manpower.into(),
        },
    )
}

fn naval_combats(
    captured: &CaptureRows<cnaval_combat::Row>,
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    scalar_table::<tables::NavalCombats, _>(
        projection,
        captured.outcome,
        &captured.rows,
        |row| u128::from(row.id),
        |row| NavalCombatRow {
            id: row.id,
            province: row.province,
            attacker_positioning: row.attacker_positioning,
            defender_positioning: row.defender_positioning,
            attacker_anti_air: row.attacker_anti_air,
            defender_anti_air: row.defender_anti_air,
            registry_ordinal: row.registry_ordinal,
        },
    )
}

fn naval_participants(
    captured: &CaptureRows<cnaval_combatant::Row>,
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    let outcome = captured.outcome;
    let rows = match source(captured, outcome) {
        Ok(rows) => rows,
        Err(failure) => return failure,
    };
    if rows.iter().any(|row| row.side > 1) {
        return unavailable("naval combat participant has an invalid side").into();
    }
    scalar_table::<tables::NavalCombatParticipants, _>(
        projection,
        outcome,
        rows,
        |row| {
            (u128::from(row.combat) << 33)
                | (u128::from(row.side) << 32)
                | u128::from(row.battle_slot)
        },
        |row| NavalCombatParticipantRow {
            combat: row.combat,
            side: row.side,
            battle_slot: row.battle_slot,
            ship: row.ship,
            owner: row.owner,
            state: row.state,
        },
    )
}

fn air_wings(
    captured: &CaptureRows<cair_wing::Row>,
    names: &[u8],
    names_len: usize,
    groups: &[engine_native::corders_group::Root],
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    let rows = match source(captured, captured.outcome) {
        Ok(rows) => rows,
        Err(failure) => return failure,
    };
    let names = names.get(..names_len);
    let name = |row: &cair_wing::Row| {
        names.and_then(|bytes| row.name.and_then(|(start, len)| range(bytes, start, len)))
    };
    let demanded = rows
        .iter()
        .any(|row| row.attached_orders_group.is_none() && row.attached_group_pointer != 0);
    let mut group_index: Vec<_> = groups
        .iter()
        .filter(|_| demanded)
        .map(|group| (group.pointer() as u64, group.handle))
        .collect();
    group_index.sort_unstable();
    let attachment = |row: &cair_wing::Row| {
        row.attached_orders_group
            .or_else(|| attached_group(&group_index, row.attached_group_pointer))
    };
    let scalar = |row: &cair_wing::Row| AirWingRow {
        exile_country: row.exile_country.into(),
        id: row.id,
        owner: row.owner,
        country_override: row.country_override,
        air_base: row.air_base,
        base_override: row.base_override,
        planes: row.planes,
        acquired_manpower: row.acquired_manpower.into(),
        mission_mask: row.mission_mask,
        mission_region: row.mission_region,
        base_range_raw: row.base_range_raw,
        ace: row.ace,
        mission_active: row.mission_active,
        eligibility_veto: row.eligibility_veto,
        eligibility_counter: row.eligibility_counter,
        eligibility_limit: row.eligibility_limit,
        attached_orders_group: attachment(row),
        pool_ordinal: row.pool_ordinal,
        name: replay_data::rows::Recorded::Value(None),
        strategic_bombing_raw: row.strategic_bombing_raw.into(),
        replacement_setting: row.replacement_setting.into(),
        map_flags: row.map_flags.into(),
        fuel_base_raw: row.fuel_inputs.and_then(|v| v.base_fuel).into(),
        fuel_current_type: row.fuel_inputs.and_then(|v| v.current_type).into(),
        fuel_effective_aircraft: row.fuel_inputs.and_then(|v| v.effective_aircraft).into(),
        fuel_context_mode: row
            .fuel_inputs
            .and_then(|v| v.context_mode)
            .map(u32::from)
            .into(),
        fuel_capacity_class: row.fuel_inputs.and_then(|v| v.capacity_class).into(),
        fuel_override_resolved: row
            .fuel_inputs
            .and_then(|v| v.override_resolved)
            .map(u32::from)
            .into(),
        pool_subunit: row.pool_subunit.into(),
        raid_reference: replay_data::rows::Recorded::Value(row.raid_reference.map(|value| {
            replay_data::rows::AirWingRaidReference {
                raw: value.raw,
                resolves: value.resolves,
            }
        })),
    };
    project_table::<tables::AirWings, _>(
        projection,
        captured.outcome,
        rows,
        |row| u128::from(row.id),
        |row, previous| {
            row.id == previous.id
                && row.owner == previous.owner
                && row.country_override == previous.country_override
                && row.air_base == previous.air_base
                && row.base_override == previous.base_override
                && row.planes == previous.planes
                && replay_data::rows::Recorded::Value(row.acquired_manpower)
                    == previous.acquired_manpower
                && replay_data::rows::Recorded::Value(row.exile_country) == previous.exile_country
                && row.mission_mask == previous.mission_mask
                && row.mission_region == previous.mission_region
                && row.base_range_raw == previous.base_range_raw
                && row.ace == previous.ace
                && row.mission_active == previous.mission_active
                && row.eligibility_veto == previous.eligibility_veto
                && row.eligibility_counter == previous.eligibility_counter
                && row.eligibility_limit == previous.eligibility_limit
                && replay_data::rows::Recorded::Value(row.map_flags) == previous.map_flags
                && replay_data::rows::Recorded::Value(row.fuel_inputs.and_then(|v| v.base_fuel))
                    == previous.fuel_base_raw
                && replay_data::rows::Recorded::Value(row.fuel_inputs.and_then(|v| v.current_type))
                    == previous.fuel_current_type
                && replay_data::rows::Recorded::Value(
                    row.fuel_inputs.and_then(|v| v.effective_aircraft),
                ) == previous.fuel_effective_aircraft
                && replay_data::rows::Recorded::Value(
                    row.fuel_inputs.and_then(|v| v.context_mode).map(u32::from),
                ) == previous.fuel_context_mode
                && replay_data::rows::Recorded::Value(
                    row.fuel_inputs.and_then(|v| v.capacity_class),
                ) == previous.fuel_capacity_class
                && replay_data::rows::Recorded::Value(
                    row.fuel_inputs
                        .and_then(|v| v.override_resolved)
                        .map(u32::from),
                ) == previous.fuel_override_resolved
                && attachment(row) == previous.attached_orders_group
                && row.pool_ordinal == previous.pool_ordinal
                && previous.replacement_setting
                    == replay_data::rows::Recorded::Value(row.replacement_setting)
                && previous.strategic_bombing_raw
                    == replay_data::rows::Recorded::Value(row.strategic_bombing_raw)
                && previous.pool_subunit == replay_data::rows::Recorded::Value(row.pool_subunit)
                && previous.raid_reference
                    == replay_data::rows::Recorded::Value(row.raid_reference.map(|value| {
                        replay_data::rows::AirWingRaidReference {
                            raw: value.raw,
                            resolves: value.resolves,
                        }
                    }))
                && matches!(&previous.name, replay_data::rows::Recorded::Value(value) if value.as_deref() == name(row))
        },
        |row| AirWingRow {
            name: replay_data::rows::Recorded::Value(
                name(row)
                    .map(|bytes| engine_allocation::owned_vec(engine_allocation::copy_vec(bytes))),
            ),
            ..scalar(row)
        },
    )
}

fn attached_group(index: &[(u64, u64)], pointer: u64) -> Option<u64> {
    if pointer == 0 {
        return Some(0);
    }
    let first = index.partition_point(|&(held, _)| held < pointer);
    let &(held, handle) = index.get(first)?;
    if held != pointer || handle == 0 {
        return None;
    }
    index[first..]
        .iter()
        .take_while(|&&(held, _)| held == pointer)
        .all(|&(_, other)| other == handle)
        .then_some(handle)
}

fn army_orders(
    captured: &CaptureRows<corder_instance::Row>,
    geometry: &[u32],
    geometry_len: usize,
    projection: Option<&mut Projection<'_>>,
) -> TableInput {
    let outcome = captured.outcome;
    let rows = match source(captured, outcome) {
        Ok(rows) => rows,
        Err(failure) => return failure,
    };
    let Some(geometry) = geometry.get(..geometry_len) else {
        return unavailable("army order geometry lies outside the captured arena").into();
    };
    if rows.iter().any(|row| {
        range(geometry, row.path_start, row.path_len).is_none()
            || range(geometry, row.target_start, row.target_len).is_none()
    }) {
        return unavailable("army order geometry lies outside the captured arena").into();
    }
    project_table::<tables::ArmyOrders, _>(
        projection,
        outcome,
        rows,
        |row| (u128::from(row.owner_group) << 32) | u128::from(row.instance),
        |row, previous| {
            row.owner_group == previous.owner_group
                && row.instance == previous.instance
                && row.country == previous.country
                && row.order_type == previous.order_type
                && row.active == previous.active
                && row.paradrop_target == previous.paradrop_target
                && geometry[row.path_start..row.path_start + row.path_len] == previous.path
                && geometry[row.target_start..row.target_start + row.target_len]
                    == previous.target_states
        },
        |row| ArmyOrderRow {
            owner_group: row.owner_group,
            instance: row.instance,
            country: row.country,
            order_type: row.order_type,
            active: row.active,
            path: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &geometry[row.path_start..row.path_start + row.path_len],
            )),
            target_states: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &geometry[row.target_start..row.target_start + row.target_len],
            )),
            paradrop_target: row.paradrop_target,
        },
    )
}
