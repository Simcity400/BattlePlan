
use engine_native_memory::{Memory, cpdx_array::Array, walk::{self, Outcome}};
use engine_native::{cgame_state, cstate};
use engine_sites::Rva;

pub mod changes;
pub mod hover;
pub mod map_icons;

pub const VTABLE_RVA: Rva = Rva(0x029f_aa20);
pub const STATE: usize = 0x08;
pub const LEVEL: usize = 0x10;
pub const SPEED: usize = 0x18;
pub const COMPLIANCE: usize = 0x40;
pub const COMPLIANCE_SPEED: usize = 0x48;
pub const COUNTRY: usize = 0x50;
pub const COMPLIANCE_MODIFIER: usize = 0x58;
pub const RESISTANCE_MODIFIER: usize = 0x118;
pub const ACTIVE: usize = 0x208;
pub const FIXED_POINT_SCALE: i64 = 100_000;
pub const MAX_LEVEL: i64 = 10_000_000;
pub const CONSTRUCTOR_RVA: Rva = Rva(0x0101_5520);
pub const UPDATE_RVA: Rva = Rva(0x0101_c5e0);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub state: u32,
    pub country: u32,
    pub level: i64,
    pub speed: i64,
    pub compliance: i64,
    pub compliance_speed: i64,
    pub active: u8,
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    let Some(array) = game_state
        .checked_add(cgame_state::STATES)
        .and_then(|address| Array::read(memory, address, 8))
    else {
        return Outcome::Unavailable {
            reason: "resistance state array unreadable or invalid",
        };
    };
    if array.count < 2 {
        return Outcome::Unavailable {
            reason: "resistance state table has no state slots",
        };
    }
    let outcome = walk::pointers(memory, array, output, |id, state| {
        read_state(memory, base, state, id)
    });
    if outcome == (Outcome::Rows { len: 0 }) {
        Outcome::Unavailable {
            reason: "resistance state table has no readable states",
        }
    } else {
        outcome
    }
}

pub fn read_state(
    memory: &impl Memory,
    base: usize,
    state: usize,
    id: u32,
) -> Result<Row, &'static str> {
    let state_vtable =
        engine_sites::at(base, cstate::VTABLE_RVA).ok_or("module address overflow")?;
    let resistance_vtable = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
    let id_address = state
        .checked_add(cstate::ID)
        .ok_or("resistance state address overflow")?;
    let mut vtable_bytes = [0; 8];
    let mut id_bytes = [0; 4];
    let completed =
        memory.copy_scattered([state, id_address], &mut [&mut vtable_bytes, &mut id_bytes]);
    if completed < 1 || u64::from_le_bytes(vtable_bytes) != state_vtable as u64 {
        return Err("resistance state vtable mismatch or unreadable");
    }
    if completed < 2 {
        return Err("resistance state id unreadable");
    }
    if u32::from_le_bytes(id_bytes) != id {
        return Err("resistance state id differs from slot");
    }
    let resistance = state
        .checked_add(cstate::RESISTANCE)
        .ok_or("resistance address overflow")?;
    let compliance_address = resistance
        .checked_add(COMPLIANCE)
        .ok_or("resistance address overflow")?;
    let active_address = resistance
        .checked_add(ACTIVE)
        .ok_or("resistance address overflow")?;
    let mut header = [0; 32];
    let mut compliance = [0; 20];
    let mut active = [0; 1];
    let completed = memory.copy_scattered(
        [resistance, compliance_address, active_address],
        &mut [&mut header, &mut compliance, &mut active],
    );
    if completed < 1 {
        return Err("resistance header unreadable");
    }
    if u64::from_le_bytes(header[0..8].try_into().unwrap()) != resistance_vtable as u64 {
        return Err("resistance vtable mismatch");
    }
    if u64::from_le_bytes(header[STATE..STATE + 8].try_into().unwrap()) != state as u64 {
        return Err("resistance state backlink mismatch");
    }
    if completed < 2 {
        return Err("resistance compliance or country unreadable");
    }
    if completed < 3 {
        return Err("resistance active byte unreadable");
    }
    Ok(Row {
        state: id,
        country: u32::from_le_bytes(compliance[16..20].try_into().unwrap()),
        level: i64::from_le_bytes(header[LEVEL..LEVEL + 8].try_into().unwrap()),
        speed: i64::from_le_bytes(header[SPEED..SPEED + 8].try_into().unwrap()),
        compliance: i64::from_le_bytes(compliance[0..8].try_into().unwrap()),
        compliance_speed: i64::from_le_bytes(compliance[8..16].try_into().unwrap()),
        active: active[0],
    })
}
