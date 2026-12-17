mod executable;
mod installation;
mod map;

pub use executable::{Executable, Part, enter, enter_fixed_modifiers, tables};

pub const DEFAULT_EXECUTABLE: &[u8] = b"synthetic executable";
pub use installation::{Built, Dlc, Installation, Mod};
pub use map::{Kind, Map, Province, SETTINGS};
