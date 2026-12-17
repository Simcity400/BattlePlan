use engine_sites::Rva;
use engine_native_memory::Memory;
use engine_native::cnaval_combatant::field;
pub const VTABLE_RVA: Rva = Rva(0x02a9_a168);
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub present: u8,
    pub is_convoy: u8,
    pub target_group_member_count: i32,
}
pub(crate) fn read(memory: &impl Memory, base: usize, pointer: usize) -> Result<Row, &'static str> {
    let present = field::<u8>(memory, pointer, 0x10)?;
    if present == 0 {
        return Ok(Row::default());
    }
    if field::<u64>(memory, pointer, 0)?
        != engine_sites::at(base, VTABLE_RVA)
            .ok_or("last-target module overflow")? as u64
    {
        return Err("last-target identity mismatch");
    }
    let row = Row {
        present,
        is_convoy: field(memory, pointer, 8)?,
        target_group_member_count: field(memory, pointer, 0xc)?,
    };
    Ok(row)
}
