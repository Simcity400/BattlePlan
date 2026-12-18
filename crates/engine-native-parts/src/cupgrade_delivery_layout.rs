use engine_rva::Rva;
pub const VTABLE_RVA: Rva = Rva(0x2a4b900);
pub const STATUS: usize = 0x08;
pub const PROGRESS_AVAILABLE_STATUS: u32 = 1;
pub const PROGRESS: usize = 0x10;
pub const TOTAL_PROGRESS: usize = 0x18;
pub const PRODUCED_EQUIPMENT_POOL: usize = 0x20;
pub const FIXED_POINT_SCALE: i64 = 100_000;
