use engine_sites::Rva;

pub const CONSTRUCTOR_RVA: Rva = Rva(0x00f0_51e0);
pub const DESTRUCTOR_RVA: Rva = Rva(0x00f0_54c0);
pub const LOAD_TOKEN_RVA: Rva = Rva(0x00f0_8180);
pub const PROVINCE_INFO_STRIDE: usize = 8;
pub const PROVINCE_INFO_TABLE: usize = 0x08;
pub const SET_PROVINCE_ON_COOLDOWN_RVA: Rva = Rva(0x00f0_7810);
pub const UPDATE_COOLDOWNS_RVA: Rva = Rva(0x00f0_6fc0);
