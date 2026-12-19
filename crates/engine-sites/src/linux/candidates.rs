use super::Rva;

pub const ADMISSION_OVERRIDE: Rva = Rva(0x45a1792);
pub const FINALIZE: Rva = Rva(0xee7320);
pub const FINALIZED: Rva = Rva(0xee7511);
pub const RANDOM_INCREMENTED: Rva = Rva(0xedd376);
pub const STATUS_RANDOM_INCREMENTED: Rva = Rva(0xedec03);
pub const IGNORE_TOKEN: Rva = Rva(0x1d52bc0);
pub const UNIGNORE_TOKEN: Rva = Rva(0x1d52c70);
pub const TOKEN_STORED: Rva = Rva(0x1d07ffe);
pub const IGNORE_ALL_TOKEN_STORED: Rva = Rva(0x1d085c0);
pub const REQUEST_REMOVAL: Rva = Rva(0xb8e3f2);
pub const REMOVAL_REQUESTED: Rva = Rva(0xb8e3fd);
pub const IGNORE_ALL_TARGET: Rva = Rva(0x1d08631);
pub const IGNORE_ALL_TARGET_STORED: Rva = Rva(0x1d08610);
pub const IGNORE_TARGET: Rva = Rva(0x1d08da6);
pub const TARGET_STORED: Rva = Rva(0x1d08cc0);

pub const SITES: &[Rva] = &[
    FINALIZE,
    FINALIZED,
    RANDOM_INCREMENTED,
    STATUS_RANDOM_INCREMENTED,
    IGNORE_TOKEN,
    UNIGNORE_TOKEN,
    TOKEN_STORED,
    IGNORE_ALL_TOKEN_STORED,
    REQUEST_REMOVAL,
    REMOVAL_REQUESTED,
    IGNORE_ALL_TARGET,
    IGNORE_ALL_TARGET_STORED,
    IGNORE_TARGET,
    TARGET_STORED,
];
