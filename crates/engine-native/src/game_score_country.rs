use engine_native_memory::{Memory, cpdx_array::Array, read};
use crate::ccountry;
use engine_sites::Rva;

pub fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
    error: &'static str,
) -> Result<T, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|at| read(memory, at))
        .ok_or(error)
}

pub fn vtable(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    rva: Rva,
    error: &'static str,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(base, rva).ok_or(error)?;
    if pointer == 0 || read::<u64>(memory, pointer) != Some(expected as u64) {
        return Err(error);
    }
    Ok(())
}

pub fn read_slot_zero(
    memory: &impl Memory,
    base: usize,
    countries: Array,
) -> Result<Option<engine_native_memory::country_identity::Country>, &'static str> {
    let pointer = countries
        .element(0, 8)
        .and_then(|at| read::<u64>(memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .ok_or("game score country slot zero pointer unreadable")?;
    if pointer == 0 {
        return Ok(None);
    }
    vtable(
        memory,
        base,
        pointer,
        ccountry::VTABLE_RVA,
        "game score country slot zero vtable mismatch",
    )?;
    let id = field(
        memory,
        pointer,
        ccountry::ID,
        "game score country slot zero identity unreadable",
    )?;
    Ok(Some(engine_native_memory::country_identity::Country {
        pointer,
        canonical_slot: 0,
        id,
    }))
}
