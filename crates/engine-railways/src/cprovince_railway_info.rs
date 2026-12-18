
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x029e_f400);

pub const SIZE: usize = 0x70;
pub use engine_native_parts::cprovince_railway_info_layout::{CONSTRUCTOR_RVA, DESTRUCTOR_RVA, LOAD_TOKEN_RVA, PROVINCE_RECORD, SET_RAILWAY_RVA};
pub const BUILDING_STATUS: usize = 0x10;
pub const BUILDING: usize = 0x18;
pub const LEVELS_BY_NEIGHBOR_INDEX: usize = 0x20;
pub const LEVEL_COUNT: usize = 0x2c;
pub const NEIGHBOR_PAIRS: usize = 0x38;
pub const NEIGHBOR_PAIR_COUNT: usize = 0x44;
pub const PENDING_CONSTRUCTION: usize = 0x50;
pub const COOLDOWN_TICKS: usize = 0x68;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub province: u32,
    pub cooldown_ticks: i32,
    pub building_bound: bool,
}

pub fn building_bound(info: &[u8]) -> bool {
    info[BUILDING..BUILDING + 8] != [0; 8]
}
