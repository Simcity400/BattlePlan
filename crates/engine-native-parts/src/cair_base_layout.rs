use engine_rva::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029d_50a0);

pub const TYPE: u32 = 65;

pub const HANDLE: usize = 0x08;

pub const HOST_REFERENCE: usize = 0x60;

pub const COUNTRY_CONTAINERS: usize = 0x30;

pub const CAPACITY: usize = 0x78;
pub const SIZE: usize = 0x90;
pub const INCOMING_WINGS: usize = 0x18;
pub const COUNTRY_CONTAINERS_COUNT: usize = 0x3c;
pub const REGISTERED_CONTAINERS: usize = 0x48;
pub const STATE: usize = 0x68;
pub const PROVINCE: usize = 0x70;
pub const KIND: usize = 0x7c;
pub const CREATE_COUNTRY_CONTAINER_RVA: Rva = Rva(0x00ca_8ca0);
pub const REGISTER_POOL_RVA: Rva = Rva(0x00ca_9250);
pub const ERASE_POOL_RVA: Rva = Rva(0x00cc_0700);
