use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    modifier_cache::Value,
    read as native_read,
};
use crate::{ccountry, cprovince, crelation::status as crelation_status};
use engine_native_parts::modifier_accumulator;
use engine_executable::modifier_keys;
use engine_sites::Rva;

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
) -> Result<T, &'static str> {
    pointer
        .checked_add(offset)
        .filter(|_| pointer != 0)
        .and_then(|at| native_read(memory, at))
        .ok_or("targeted spotting source unreadable or null")
}
fn auth(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    vtable: Rva,
) -> Result<(), &'static str> {
    if field::<u64>(memory, pointer, 0)?
        != engine_sites::at(base, vtable).ok_or("targeted spotting vtable withheld")? as u64
    {
        return Err("targeted spotting source identity mismatch");
    }
    Ok(())
}
fn slot<M: Memory>(countries: &ccountry::Reader<'_, M>, raw: u32) -> Result<u32, &'static str> {
    if raw == 0 {
        Ok(0)
    } else {
        countries.link(raw).map(|slot| slot.unwrap_or(0))
    }
}

pub fn read<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    roster: engine_native_memory::country_identity::Country,
    location: Option<usize>,
) -> Result<Value, &'static str> {
    let location = location.ok_or("targeted spotting original location unavailable")?;
    auth(memory, base, location, cprovince::VTABLE_RVA)?;
    raw(
        memory,
        base,
        countries,
        roster,
        field(memory, location, cprovince::CONTROLLER)?,
    )
}

pub fn raw<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    roster: engine_native_memory::country_identity::Country,
    controller: u32,
) -> Result<Value, &'static str> {
    let selected = slot(countries, controller)?;
    let diplomacy = field::<u64>(memory, roster.pointer, ccountry::DIPLOMACY_STATUS)? as usize;
    auth(memory, base, diplomacy, engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA)?;
    if field::<u64>(memory, diplomacy, engine_native_parts::cdiplomacy_status_layout::COUNTRY)? != roster.pointer as u64 {
        return Err("targeted spotting diplomacy owner mismatch");
    }
    let relations = diplomacy
        .checked_add(engine_native_parts::cdiplomacy_status_layout::RELATIONS)
        .and_then(|at| Array::read(memory, at, 8))
        .ok_or("targeted spotting relation matrix invalid")?;
    let status = relations
        .element(selected, 8)
        .and_then(|at| native_read::<u64>(memory, at))
        .filter(|pointer| *pointer != 0)
        .ok_or("targeted spotting relation slot unreadable or absent")? as usize;
    auth(memory, base, status, crelation_status::VTABLE_RVA)?;
    if field::<u64>(memory, status, crelation_status::DIPLOMACY_STATUS)? != diplomacy as u64 {
        return Err("targeted spotting relation owner mismatch");
    }
    if slot(
        countries,
        field(memory, status, crelation_status::TARGET_COUNTRY)?,
    )? != selected
    {
        return Err("targeted spotting relation target mismatch");
    }
    let accumulator = status
        .checked_add(crelation_status::MODIFIER_ACCUMULATOR)
        .ok_or("targeted spotting accumulator address overflow")?;
    let mut value = [Value::default()];
    modifier_accumulator::lookup_many_at(
        memory,
        accumulator,
        &[modifier_keys::SPOTTING_CHANCE_AGAINST],
        &mut value,
    )?;
    Ok(value[0])
}
