use engine_rva::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029f_7748);

pub const SECONDARY_VTABLE_RVA: Rva = Rva(0x029f_7780);

pub const SECONDARY: usize = 0x10;

pub const REFERENCE_TYPE: usize = 0x18;

pub const POOL: usize = 0x38;
pub const TYPE: u32 = 69;
pub const GROUP_HANDLE: usize = 0x40;
pub const ID: usize = 0x1c;
pub const PLANE_COUNT: usize = 0x7c;
pub const ACQUIRED_MANPOWER: usize = 0x80;
pub const AIR_ACCIDENTS: usize = 0x84;
pub const MISSION: usize = 0x90;
pub const EQUIPMENT_BANK: usize = 0x1f8;
pub const EQUIPMENT_POOL: usize = 0x1d8;
pub const EQUIPMENT_BANK_COUNT: usize = 0x204;
pub const EXPERIENCE: usize = 0x218;
pub const MODIFIERS: usize = 0x238;
pub const NIGHT_OPERATIONS_STAT: usize = 0x4c;
pub const BASE_OVERRIDE: usize = 0x48;
pub const RELOCATION_PROGRESS: usize = 0x50;
pub const RELOCATION_DISTANCE: usize = 0x58;
pub const ELIGIBILITY_COUNTER: usize = 0x60;
pub const ELIGIBILITY_LIMIT: usize = 0x64;
pub const ELIGIBILITY_VETO: usize = 0x79;
pub const ACE_REFERENCE: usize = 0x2e8;
pub const BASE_RANGE: usize = 0x500;
pub const MAXIMUM_SPEED: usize = 0x580;
pub const BASE_FUEL: usize = 0x5b8;
pub const COUNTRY_OVERRIDE: usize = 0x9c4;
pub const EXILE_COUNTRY: usize = 0x9c8;
pub const ATTACHED_ORDERS_GROUP: usize = 0x9b8;
pub const NAME: usize = 0x998;
pub const TACTICAL_MISSION: u32 = 1 << 1;
pub const DEFAULT_STATS: usize = 0x390;
pub const MISSION_STATS: usize = 0x968;
pub const MISSION_STAT_INDEXES: usize = 0x18;
pub const MISSION_STAT_STRIDE: usize = 0x270;
pub const RAID_REFERENCE: usize = 0xa2c;
