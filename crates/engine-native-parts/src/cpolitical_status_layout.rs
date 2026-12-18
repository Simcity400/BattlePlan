use engine_rva::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029c_cb08);

pub const COUNTRY: usize = 0xc8;

pub const POLITICAL_POWER: usize = 0xe0;

pub const RULING_PARTY: usize = 0xd0;

pub const PARTIES: usize = 0x20;
pub const PARTY_COUNT: usize = 0x2c;
pub const IDEAS: usize = 0x50;
pub const IDEA_COUNT: usize = 0x5c;
pub const TIMED_IDEAS: usize = 0x68;
pub const TIMED_IDEA_STRIDE: usize = 0x18;
pub const TIMED_IDEA_VTABLE_RVA: Rva = Rva(0x029c_cab8);
pub const LAST_ELECTION: usize = 0xa0;
pub const NEXT_ELECTION_CACHE: usize = 0xb8;
pub const ELECTION_FREQUENCY: usize = 0xe8;
pub const ELECTIONS_ALLOWED: usize = 0xec;
