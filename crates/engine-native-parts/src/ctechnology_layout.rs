use engine_sites::Rva;

pub const LISTENER: usize = 0x10;
pub const LISTENERS: usize = 0x18;
pub const LISTENER_VTABLE_RVA: Rva = Rva(0x029f_17f0);
pub const PENDING_LISTENERS: usize = 0x30;
pub const STATUS: usize = 0x158;
pub const TEMPLATE: usize = 0x160;
