use super::Rva;

pub const PENDING_STORED: Rva = Rva(0x20f5deb);
pub const PENDING_BY_INSTANCE: Rva = Rva(0x20f6ed0);
pub const PENDING_BY_DEFINITION: Rva = Rva(0x20e34b2);
pub const PENDING_BY_RESET: Rva = Rva(0x20e3322);

pub const FIRED_INSERT: Rva = Rva(0x20e360c);
pub const FIRED_RESOLVE: Rva = Rva(0x20f6bf0);
pub const FIRED_ERASE: Rva = Rva(0x20e3450);
pub const FIRED_RESET: Rva = Rva(0x20e32e0);

pub const DELAYED_STORED: Rva = Rva(0xd7fb4f);
pub const DELAYED_DESTROY: Rva = Rva(0x1ff3360);
pub const DELAYED_BEGIN: Rva = Rva(0xd5d9de);
pub const DELAYED_FIRE: Rva = Rva(0xd5da7c);
pub const DELAYED_RETIRE: Rva = Rva(0xd5db64);
pub const DELAYED_CHECK: Rva = Rva(0xd5d9f4);

pub const SITES: &[Rva] = &[
    PENDING_STORED,
    PENDING_BY_INSTANCE,
    PENDING_BY_DEFINITION,
    PENDING_BY_RESET,
    FIRED_INSERT,
    FIRED_RESOLVE,
    FIRED_ERASE,
    FIRED_RESET,
    DELAYED_STORED,
    DELAYED_DESTROY,
    DELAYED_BEGIN,
    DELAYED_FIRE,
    DELAYED_RETIRE,
    DELAYED_CHECK,
];
