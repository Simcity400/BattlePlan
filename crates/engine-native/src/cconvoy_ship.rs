use engine_native_memory::Memory;
use crate::cnaval_combatant::field;
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x02ab_2d48);
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub speed: i64,
    pub strength: i64,
    pub organisation: i64,
    pub maximum_strength: i64,
    pub maximum_organisation: i64,
}
pub fn read(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    handle: u64,
    wants_speed: bool,
) -> Result<Row, &'static str> {
    if field::<u64>(memory, pointer, 0)?
        != engine_sites::at(base, VTABLE_RVA).ok_or("convoy ship module overflow")? as u64
        || field::<u64>(memory, pointer, 8)? != handle
    {
        return Err("convoy ship identity mismatch");
    }
    let variant = field::<u64>(memory, pointer, 0x18)? as usize;
    if field::<u64>(memory, variant, 0)?
        != engine_sites::at(base, engine_native_parts::equipment_variant_identity::VTABLE_RVA)
            .ok_or("convoy variant module overflow")? as u64
    {
        return Err("convoy ship variant identity mismatch");
    }
    let row = Row {
        speed: if wants_speed {
            field(memory, variant, 0x208)?
        } else {
            0
        },
        strength: field(memory, pointer, 0x20)?,
        organisation: field(memory, pointer, 0x28)?,
        maximum_strength: field(memory, variant, 0x2e8)?,
        maximum_organisation: field(memory, variant, 0x2e0)?,
    };
    Ok(row)
}
