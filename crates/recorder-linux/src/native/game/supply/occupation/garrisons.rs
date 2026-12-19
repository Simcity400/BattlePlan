use super::super::super::{
    equipment::{EQUIPMENT_POOL, EQUIPMENT_TYPE},
    land::MANPOWER,
};
use super::{Block, GARRISON, Game, Group, Recorded, Result, Rva, STATE, STATE_ID, TableRows, table};
use engine_native::{
    allocation_equipment_row as allocation, cequipment_type as equipment, cequipment_variant::pool,
    manpower_value_entry as manpower,
};
use engine_native_parts::carmy_manpower_values;
use engine_occupation::{
    cstate_garrison_data as garrison, garrison_equipment_pool as required_pool,
    required_equipment_row as required,
};
use replay_data::rows::{
    CountryOccupationReserveManpowerRow, GarrisonEquipment, GarrisonEquipmentInputs,
    StateAssignedManpowerRow, StateGarrisonRow,
};
use std::collections::HashSet;

const REQUIREMENTS: Rva = Rva(0x43a4bd8);
const GARRISON_TABLE: usize = 0xc8;
const RESERVE_MANPOWER: usize = 0x88;
const REQUIRED_TYPE: usize = 0;
const ARCHETYPE_ACTIVE: usize = 0xc;

fn contributors(game: &Game, pointer: usize, mut add: impl FnMut(u32, u32, i32)) -> Result<()> {
    game.check(
        pointer,
        MANPOWER,
        "native occupation manpower type mismatch",
    )?;
    let array = game.array(pointer, carmy_manpower_values::DATA, manpower::STRIDE)?;
    manpower::visit_array(
        game,
        array,
        array.count as usize,
        |ordinal, source, count| {
            add(ordinal, source, count);
            Ok(())
        },
    )?;
    Ok(())
}

pub(super) fn reserve(game: &Game, owners: &[(u32, usize)]) -> Result<TableRows> {
    let mut rows = Vec::new();
    for &(country, status) in owners {
        contributors(
            game,
            status + RESERVE_MANPOWER,
            |ordinal, source_country, amount| {
                rows.push(CountryOccupationReserveManpowerRow {
                    country,
                    ordinal,
                    source_country,
                    amount,
                });
            },
        )?;
    }
    Ok(TableRows::CountryOccupationReserveManpower(rows))
}

fn equipment_inputs(game: &Game, pointer: usize) -> Result<Vec<GarrisonEquipment>> {
    let required = pointer + garrison::REQUIRED_EQUIPMENT;
    game.check(
        required,
        REQUIREMENTS,
        "native garrison equipment requirements type mismatch",
    )?;
    let entries = game.array(required, required_pool::DATA, required::STRIDE)?;
    if entries.count == 0 {
        return Ok(Vec::new());
    }
    let mut requirements = Vec::new();
    for ordinal in 0..entries.count {
        let address = entries
            .element(ordinal, required::STRIDE)
            .ok_or("invalid native garrison requirement")?;
        let pair = Block::<{ required::STRIDE }>::read(game, address)?;
        let item = pair.pointer(REQUIRED_TYPE)?;
        game.check(
            item,
            EQUIPMENT_TYPE,
            "native garrison equipment type mismatch",
        )?;
        requirements.push((item, pair.field::<i64>(required::AMOUNT)?));
    }
    let local = pointer + garrison::LOCAL_EQUIPMENT;
    game.check(
        local,
        EQUIPMENT_POOL,
        "native garrison equipment pool type mismatch",
    )?;
    let entries = game.array(local, pool::ALLOCATIONS, allocation::STRIDE)?;
    let mut allocations = Vec::new();
    for ordinal in 0..entries.count {
        let address = entries
            .element(ordinal, allocation::STRIDE)
            .ok_or("invalid native garrison allocation")?;
        let record = Block::<{ allocation::STRIDE }>::read(game, address)?;
        let item = record.pointer(allocation::ARCHETYPE)?;
        game.check(
            item,
            EQUIPMENT_TYPE,
            "native garrison allocation archetype mismatch",
        )?;
        let id = game.field::<i32>(item, equipment::ARCHETYPE_ID)?;
        allocations.push((id, record.field::<i64>(allocation::AMOUNT)?));
    }
    let mut rows = Vec::new();
    for &(item, required_raw) in &requirements {
        let archetype = game.pointer(item, equipment::ARCHETYPE)?;
        game.check(
            archetype,
            EQUIPMENT_TYPE,
            "native garrison equipment archetype mismatch",
        )?;
        let id = game.field::<i32>(archetype, equipment::ARCHETYPE_ID)?;
        let archetype_active = game.field::<u8>(archetype, ARCHETYPE_ACTIVE)?;
        let required_lookup_raw = requirements
            .iter()
            .find(|&&(ty, _)| archetype_active != 0 && ty == archetype)
            .map_or(0, |&(_, value)| value);
        let allocated_raw = allocations
            .iter()
            .find(|&&(ty, _)| ty >= id)
            .filter(|&&(ty, _)| ty == id)
            .map_or(0, |&(_, value)| value);
        rows.push(GarrisonEquipment {
            equipment_token: game.field(item, equipment::TOKEN)?,
            archetype_token: game.field(archetype, equipment::TOKEN)?,
            archetype_active,
            required_raw,
            required_lookup_raw,
            allocated_raw,
            weight_raw: game.field(item, equipment::BUILD_COST_IC)?,
        });
    }
    Ok(rows)
}

fn equipment(game: &Game, pointer: usize) -> GarrisonEquipmentInputs {
    match equipment_inputs(game, pointer) {
        Ok(rows) => GarrisonEquipmentInputs {
            rows,
            failure: None,
        },
        Err(reason) => GarrisonEquipmentInputs {
            rows: Vec::new(),
            failure: Some(reason.as_bytes().to_vec()),
        },
    }
}

pub(super) fn capture(game: &Game, groups: &[Group], states: &[usize]) -> Result<[TableRows; 2]> {
    let mut assigned = Vec::new();
    let mut garrisons = Vec::new();
    let mut seen = HashSet::new();
    for &Group {
        controller,
        occupied,
        pointer,
    } in groups
    {
        table::visit(game, pointer + GARRISON_TABLE, |entry| {
            let state = entry.key;
            let body = Block::<{ garrison::SIZE }>::read(game, entry.value)?;
            let state_pointer = body.pointer(garrison::STATE)?;
            if state == 0
                || !seen.insert(state)
                || states.get(state as usize) != Some(&state_pointer)
                || body.pointer(0)? != game.site(GARRISON)?
                || body.pointer(garrison::OCCUPATION_DATA)? != pointer
            {
                return Err("native garrison state or occupation identity mismatch");
            }
            game.check(state_pointer, STATE, "native garrison state type mismatch")?;
            if game.field::<u32>(state_pointer, STATE_ID)? != state {
                return Err("native garrison state slot mismatch");
            }
            garrisons.push(StateGarrisonRow {
                controller,
                occupied,
                state,
                required_manpower: body.field(garrison::REQUIRED_MANPOWER)?,
                strength_ratio: body.field(garrison::STRENGTH_RATIO)?,
                garrison_required: body.field(garrison::GARRISON_REQUIRED)?,
                serialized_flag: body.field(garrison::SERIALIZED_FLAG_CANDIDATE)?,
                equipment: Recorded::Value(equipment(game, entry.value)),
            });
            contributors(
                game,
                entry.value + garrison::ASSIGNED_MANPOWER,
                |ordinal, source_country, amount| {
                    assigned.push(StateAssignedManpowerRow {
                        controller,
                        occupied,
                        state,
                        ordinal,
                        source_country,
                        amount,
                    });
                },
            )
        })?;
    }
    garrisons.sort_unstable_by_key(|row| (row.controller, row.state));
    assigned.sort_unstable_by_key(|row| (row.controller, row.state, row.ordinal));
    Ok([
        TableRows::StateGarrisons(garrisons),
        TableRows::StateAssignedManpower(assigned),
    ])
}
