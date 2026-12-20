use super::Rva;

pub const SELECT: Rva = Rva(0xee7afb);
pub const SELECT_TIMED: Rva = Rva(0xee8147);
pub const REMOVE: Rva = Rva(0xedd390);
pub const CANCEL: Rva = Rva(0xedd5b0);
pub const TARGETED_EXECUTE: Rva = Rva(0xedd7d0);
pub const TARGETED_REMOVE: Rva = Rva(0xeddd50);
pub const TARGETED_CANCEL: Rva = Rva(0xede070);
pub const TARGETED_TIMEOUT: Rva = Rva(0xede390);

pub const SITES: &[Rva] = &[
    SELECT,
    SELECT_TIMED,
    REMOVE,
    CANCEL,
    TARGETED_EXECUTE,
    TARGETED_REMOVE,
    TARGETED_CANCEL,
    TARGETED_TIMEOUT,
];
