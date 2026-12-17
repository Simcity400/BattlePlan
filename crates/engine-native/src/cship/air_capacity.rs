use super::*;

pub const MODULE_PREDICATE: usize = 0x801;

pub fn air_capacity_kind(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    formation_flags: u64,
) -> Result<u32, &'static str> {
    if formation_flags & 0x80 != 0 {
        return Ok(3);
    }
    let at = pointer
        .checked_add(engine_sites::after_strength(MODULE_PREDICATE))
        .ok_or("carrier capacity address overflow")?;
    let engagement = at
        .checked_add(1)
        .ok_or("carrier capacity address overflow")?;
    let valid =
        read::<u8>(memory, engagement).ok_or("carrier capacity cache engagement unreadable")?;
    let special = if valid != 0 {
        read::<u8>(memory, at).ok_or("carrier capacity cache unreadable")?
    } else {
        u8::from(has_air_capacity_module(memory, base, pointer)?)
    };
    if special > 1 {
        return Err("carrier capacity cache value unsupported");
    }
    Ok(u32::from(special) + 1)
}

fn has_air_capacity_module(
    memory: &impl Memory,
    base: usize,
    host: usize,
) -> Result<bool, &'static str> {
    let pool = host
        .checked_add(EQUIPMENT_POOL)
        .ok_or("carrier capacity pool address overflow")?;
    let variants = cequipment_variant_pool::entries(memory, base, pool)?;
    let mut found = false;
    for index in 0..variants.count {
        let entry = variants
            .element(index, 16)
            .ok_or("carrier capacity variant address overflow")?;
        let variant = read::<u64>(memory, entry)
            .and_then(|p| usize::try_from(p).ok())
            .filter(|p| *p != 0)
            .ok_or("carrier capacity variant unreadable or null")?;
        engine_native_parts::equipment_variant_identity::identity(memory, base, variant)?;
        let modules_at = variant
            .checked_add(cequipment_variant::MODULES + 8)
            .ok_or("carrier capacity modules address overflow")?;
        let modules = engine_native_memory::cpdx_array::Array::read(memory, modules_at, 16)
            .ok_or("carrier capacity modules unreadable or invalid")?;
        for index in 0..modules.count {
            let entry = modules
                .element(index, 16)
                .ok_or("carrier capacity module address overflow")?;
            let module = read::<u64>(memory, entry + 8)
                .and_then(|p| usize::try_from(p).ok())
                .filter(|p| *p != 0)
                .ok_or("carrier capacity module unreadable or null")?;
            if read::<u64>(memory, module)
                != engine_sites::at(base, engine_native_parts::cequipment_module::VTABLE_RVA).map(|p| p as u64)
            {
                return Err("carrier capacity module identity mismatch");
            }
            let flag = module
                .checked_add(engine_native_parts::cequipment_module::CARRIER_CACHE_FLAG_CANDIDATE)
                .and_then(|at| read::<u8>(memory, at))
                .ok_or("carrier capacity module flag unreadable")?;
            if flag != 0 {
                found = true;
                break;
            }
        }
    }
    Ok(found)
}
