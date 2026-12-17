use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02a3_b258);
pub const LENDED_CIC: usize = 0x08;
pub const REQUIRED_CIC: usize = 0x0c;
pub const OWNER: usize = 0x10;
pub const GIVER: usize = 0x14;
pub const START_DATE: usize = 0x20;
pub const UNSERIALIZED_OPERAND: usize = 0x30;
pub const EQUIPMENT: usize = 0x38;
pub const EQUIPMENT_STRIDE: usize = 0x08;
pub const PARENT: usize = 0x50;
pub const SIZE: usize = 0x58;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub owner: u32,
    pub ordinal: u32,
    pub giver: u32,
    pub lended_cic: i32,
    pub required_cic: i32,
    pub start_date: i32,
    pub parent: u64,
    pub operand_raw: i64,
    pub equipment_start: usize,
    pub equipment_len: usize,
}

pub(crate) fn read_row_buffer(
    memory: &impl Memory,
    base: usize,
    owner: u32,
    ordinal: u32,
    pointer: usize,
    handles: &mut engine_native_memory::walk::Buffer<'_, u64>,
    used: usize,
) -> Result<(Option<Row>, usize, usize), &'static str> {
    let head =
        read::<[u8; 0x58]>(memory, pointer).ok_or("production licence record fields unreadable")?;
    let expected =
        engine_sites::at(base, VTABLE_RVA).ok_or("production licence module address overflow")?;
    if u64::from_le_bytes(head[..8].try_into().unwrap()) != expected as u64 {
        return Err("production licence vtable mismatch");
    }
    if u32::from_le_bytes(head[OWNER..OWNER + 4].try_into().unwrap()) != owner {
        return Err("production licence owner differs from its roster country");
    }
    let word = |offset: usize| u32::from_le_bytes(head[offset..offset + 4].try_into().unwrap());
    let quad = |offset: usize| u64::from_le_bytes(head[offset..offset + 8].try_into().unwrap());
    let parent = usize::try_from(quad(PARENT))
        .ok()
        .filter(|pointer| *pointer != 0)
        .ok_or("production licence parent pointer unreadable or null")?;
    let parent = engine_native_parts::equipment_variant_identity::identity(memory, base, parent)?;
    let array = Array::from_header(
        head[EQUIPMENT..EQUIPMENT + 16].try_into().unwrap(),
        EQUIPMENT_STRIDE,
    )
    .ok_or("production licence equipment array invalid")?;
    let wanted = array.count as usize;
    handles.ensure(
        used.checked_add(wanted)
            .ok_or("production licence handles count overflow")?,
    )?;
    if wanted > handles.len().saturating_sub(used) {
        return Ok((None, used, wanted));
    }
    for index in 0..array.count {
        let variant = array
            .element(index, EQUIPMENT_STRIDE)
            .and_then(|address| read::<u64>(memory, address))
            .and_then(|pointer| usize::try_from(pointer).ok())
            .filter(|pointer| *pointer != 0)
            .ok_or("production licence equipment pointer unreadable or null")?;
        handles[used + index as usize] = engine_native_parts::equipment_variant_identity::identity(memory, base, variant)?;
    }
    Ok((
        Some(Row {
            owner,
            ordinal,
            giver: word(GIVER),
            lended_cic: word(LENDED_CIC) as i32,
            required_cic: word(REQUIRED_CIC) as i32,
            start_date: word(START_DATE) as i32,
            parent,
            operand_raw: i64::from_le_bytes(
                head[UNSERIALIZED_OPERAND..UNSERIALIZED_OPERAND + 8]
                    .try_into()
                    .unwrap(),
            ),
            equipment_start: used,
            equipment_len: wanted,
        }),
        used + wanted,
        wanted,
    ))
}
