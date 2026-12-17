
use engine_native_memory::{Memory, read as read_native};
use engine_native_parts::modifier_accumulator;
use engine_sites::Rva;

pub const CARRIER_STANCE: usize = 0x4ec;
const FLEET_LEADER_REFERENCE: usize = 0xb0;
const LEADER_MODIFIER_COOLDOWN: usize = 0xe84;
const LEADER_MODIFIERS: usize = 0x418;
const SORTIE_EFFICIENCY_KEY: u32 = 0x11;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub carrier_stance: Option<i32>,
    pub leader_modifier: engine_native_memory::modifier_cache::Value,
    pub task_force_combats: Option<i32>,
    pub task_force_region: Option<u32>,
}

fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer
        .checked_add(offset)
        .ok_or("map air carrier address overflow")
}

fn site(base: usize, key: Rva) -> Result<usize, &'static str> {
    engine_sites::at(base, key).ok_or("map air carrier address overflow")
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
) -> Result<T, &'static str> {
    read_native(memory, at(pointer, offset)?).ok_or("map air carrier field unreadable")
}

fn pointer(memory: &impl Memory, source: usize, offset: usize) -> Result<usize, &'static str> {
    usize::try_from(field::<u64>(memory, source, offset)?)
        .map_err(|_| "map air carrier pointer overflow")
}

fn authenticate(
    memory: &impl Memory,
    base: usize,
    object: usize,
    vtable_rva: Rva,
) -> Result<(), &'static str> {
    if object == 0 || field::<u64>(memory, object, 0)? != site(base, vtable_rva)? as u64 {
        return Err("map air carrier object identity mismatch");
    }
    Ok(())
}

pub fn read(
    memory: &impl Memory,
    base: usize,
    air_base: usize,
    air_base_handle: u64,
) -> Result<Option<Row>, &'static str> {
    authenticate(memory, base, air_base, engine_native_parts::cair_base_layout::VTABLE_RVA)?;
    if air_base_handle == 0
        || air_base_handle as u32 != engine_native_parts::cair_base_layout::TYPE
        || field::<u64>(memory, air_base, engine_native_parts::cair_base_layout::HANDLE)? != air_base_handle
    {
        return Err("map air base handle mismatch");
    }
    if pointer(memory, air_base, engine_native_air::cair_base::STATE)? != 0 {
        return Ok(Some(Row::default()));
    }
    let carrier = field::<i32>(memory, air_base, engine_native_air::cair_base::KIND)? != 1;

    let ship_handle = field::<u64>(memory, air_base, engine_native_parts::cair_base_layout::HOST_REFERENCE)?;
    if ship_handle == 0 {
        return Ok(None);
    }
    if ship_handle as u32 != engine_native::cship::HANDLE_TYPE {
        return Err("map air carrier host handle invalid");
    }
    let Some(ship) = engine_native_parts::creference_registry::resolve(memory, base, ship_handle)? else {
        return Ok(None);
    };
    authenticate(memory, base, ship, engine_native::cship::VTABLE_RVA)?;
    if field::<u64>(memory, ship, engine_native::cship::HANDLE)? != ship_handle
        || (carrier && pointer(memory, ship, engine_sites::after_strength(engine_native::cship::CARRIER_AIR_BASE))? != air_base)
    {
        return Err("map air carrier ship backlink mismatch");
    }

    let task = pointer(memory, ship, engine_sites::after_strength(engine_native::cship::TASK_FORCE))?;
    if task == 0 {
        return Ok(Some(Row::default()));
    }
    authenticate(memory, base, task, engine_native::ctask_force::VTABLE_RVA)?;
    if field::<u64>(memory, task, engine_native::ctask_force::SECONDARY_BASE)?
        != site(base, engine_native::ctask_force::SECONDARY_VTABLE_RVA)? as u64
    {
        return Err("map air carrier task secondary identity mismatch");
    }
    if field::<u64>(memory, task, engine_native::cunit::HANDLE)? == 0 {
        return Err("map air carrier task handle absent");
    }
    let carrier_stance = carrier
        .then(|| field::<i32>(memory, task, CARRIER_STANCE))
        .transpose()?;
    let combats = field::<i32>(memory, task, engine_native::cunit::COMBAT_REFERENCE_COUNT)?;
    let row = Row {
        carrier_stance,
        task_force_combats: Some(combats),
        task_force_region: if combats > 0 {
            location_region(memory, base, task)?
        } else {
            None
        },
        ..Row::default()
    };
    let fleet = pointer(memory, task, engine_native::ctask_force::FLEET)?;
    if fleet == 0 {
        return Ok(Some(row));
    }
    authenticate(memory, base, fleet, engine_native::cfleet::VTABLE_RVA)?;
    let fleet_handle = field::<u64>(memory, fleet, engine_native::cfleet::HANDLE)?;
    if fleet_handle == 0 || fleet_handle as u32 != engine_native::cfleet::HANDLE_TYPE {
        return Err("map air carrier fleet handle invalid");
    }
    let leader_handle = field::<u64>(memory, fleet, FLEET_LEADER_REFERENCE)?;
    let leader_modifier = if leader_handle == 0 {
        engine_native_memory::modifier_cache::Value::default()
    } else if let Some(leader) = engine_native_parts::creference_registry::resolve(memory, base, leader_handle)? {
        authenticate(memory, base, leader, engine_native_parts::cnavy_leader::VTABLE_RVA)?;
        if engine_native::cunit_leader::handle(memory, base, leader)? != leader_handle {
            return Err("map air carrier leader handle mismatch");
        }
        if field::<i32>(memory, leader, LEADER_MODIFIER_COOLDOWN)? != 0 {
            engine_native_memory::modifier_cache::Value::default()
        } else {
            modifier_accumulator::lookup_at(
                memory,
                at(leader, LEADER_MODIFIERS)?,
                SORTIE_EFFICIENCY_KEY,
            )?
        }
    } else {
        engine_native_memory::modifier_cache::Value::default()
    };
    Ok(Some(Row {
        leader_modifier,
        ..row
    }))
}

fn location_region(
    memory: &impl Memory,
    base: usize,
    task: usize,
) -> Result<Option<u32>, &'static str> {
    let province = pointer(memory, task, engine_native::cunit::LOCATION)?;
    authenticate(memory, base, province, engine_native::cprovince::VTABLE_RVA)?;
    let region = pointer(memory, province, engine_native::cprovince::STRATEGIC_REGION)?;
    if region == 0 {
        return Ok(None);
    }
    authenticate(memory, base, region, engine_native_parts::cstrategic_region::VTABLE_RVA)?;
    field(memory, region, engine_native_parts::cstrategic_region::ID).map(Some)
}
