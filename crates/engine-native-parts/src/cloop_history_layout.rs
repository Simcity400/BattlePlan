use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02a4_c388);
pub const QUEUE: usize = 0x08;
pub const DAILY_WINDOW: usize = 0x10;
pub use engine_reference_values::native_values::air_history::DAILY_WINDOW_CAPACITY;
pub const WINDOW: usize = 0x20;
pub const SELF_REFERENCE: usize = 0x28;
pub const ROLL_UP: usize = 0x30;
pub const FIELD_COUNT: usize = 0x34;
