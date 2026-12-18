use engine_native_memory::{Memory, msvc_string::Descriptor};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x0279_edb8);
pub const STRIDE: usize = 0xa0;
pub const COUNTRY_TAG: usize = 0x70;
pub const PLATFORM_USER: usize = 0x20;
pub const NAME: usize = 0x40;
pub const PLAYER_KEY: usize = 0x98;

pub fn name_is_account(memory: &impl Memory, pointer: usize) -> Result<bool, &'static str> {
    let at = |offset| pointer.checked_add(offset).ok_or("player address overflow");
    let name = Descriptor::read(memory, at(NAME)?).map_err(|_| "player name unreadable")?;
    let account = Descriptor::read(memory, at(PLATFORM_USER)?).map_err(|_| "player account name unreadable")?;
    name.same_text(&account, memory).map_err(|_| "player account name unreadable")
}
