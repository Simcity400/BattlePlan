use app_agent::reach::Reach::{Click, Command, In, Inside, Setting};
use app_agent::reach::Table;

#[allow(dead_code)]
pub enum Kind { One, Two(u32), Three { field: u32 } }
#[allow(dead_code)]
pub struct Fields { pub first: u32, pub second: u32 }

app_agent::reach! { KINDS: enum Kind {
    One => Command("app open", "recording"),
    Two => Setting("appearance.scheme"),
    Three => Click("Play"),
} }
app_agent::reach! { FIELDS: struct Fields {
    first => Inside("a"),
    second => In("b"),
} }

pub const TABLES: [Table; 2] = [KINDS, FIELDS];
