
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x029f_f360);
pub const PROVINCE: usize = 0x08;
pub const PROGRESS: usize = 0x0c;
pub const CHARACTER_REFERENCE: usize = 0x10;
pub const COUNTRY_REFERENCE: usize = 0x18;
pub const COUNTRY_PRESENT: usize = 0x1c;
pub const SCIENTIST_REFERENCE: usize = 0x20;
pub const SCIENTIST_PRESENT: usize = 0x24;
pub const STATE_REFERENCE: usize = 0x28;
pub const STATE_PRESENT: usize = 0x2c;
pub const CONSTRUCT_RVA: Rva = Rva(0x01ac_ae90);

use engine_native_memory::{Memory, read};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub province: i32,
    pub progress: i32,
    pub character_reference: u64,
    pub country_present: u8,
    pub country_reference: Option<u32>,
    pub scientist_present: u8,
    pub scientist_reference: Option<u32>,
    pub state_present: u8,
    pub state_reference: Option<u32>,
}

pub fn read_row(memory: &impl Memory, base: usize, address: usize) -> Result<Row, &'static str> {
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("project context vtable overflow")?;
    if read::<u64>(memory, address) != Some(expected as u64) {
        return Err("project context vtable unreadable or mismatched");
    }
    let field = |offset| {
        address
            .checked_add(offset)
            .ok_or("project context address overflow")
    };
    let mut fixed = [0; 16];
    let mut country = [0];
    let mut scientist = [0];
    let mut state = [0];
    if memory.copy_scattered(
        [
            field(PROVINCE)?,
            field(COUNTRY_PRESENT)?,
            field(SCIENTIST_PRESENT)?,
            field(STATE_PRESENT)?,
        ],
        &mut [&mut fixed, &mut country, &mut scientist, &mut state],
    ) != 4
    {
        return Err("project context fields unreadable");
    }
    let optional = |presence, offset| {
        if presence == 0 {
            Ok(None)
        } else {
            read::<u32>(memory, field(offset)?)
                .map(Some)
                .ok_or("project context present payload unreadable")
        }
    };
    Ok(Row {
        province: i32::from_le_bytes(fixed[..4].try_into().unwrap()),
        progress: i32::from_le_bytes(fixed[4..8].try_into().unwrap()),
        character_reference: u64::from_le_bytes(fixed[8..16].try_into().unwrap()),
        country_present: country[0],
        country_reference: optional(country[0], COUNTRY_REFERENCE)?,
        scientist_present: scientist[0],
        scientist_reference: optional(scientist[0], SCIENTIST_REFERENCE)?,
        state_present: state[0],
        state_reference: optional(state[0], STATE_REFERENCE)?,
    })
}
