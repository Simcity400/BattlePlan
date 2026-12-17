
use engine_sites::Rva;
pub const COUNTRY: usize = 8;
pub const MOBILIZATION: usize = 0x10;
pub const DAILY_UPDATE_RVA: Rva = Rva(0x00d5_d890);

use engine_native_memory::{Memory, read};

pub const EXILE_POOL: usize = 0x18;
pub const HOST: usize = 0x1f0;
pub const LEGITIMACY: usize = 0x1f8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub ratio: Option<i64>,
    pub host: Option<i32>,
    pub legitimacy: Option<i64>,
    pub leaders: Option<i32>,
    pub exile_pool: Option<i32>,
    pub exile_cap: Option<i32>,
}

pub fn read_authenticated(memory: &impl Memory, country: usize, diplomacy: usize) -> Row {
    let mut row = Row {
        ratio: country
            .checked_add(engine_native_memory::country_identity::MANPOWER + MOBILIZATION)
            .and_then(|at| read(memory, at)),
        host: diplomacy.checked_add(HOST).and_then(|at| read(memory, at)),
        ..Row::default()
    };
    if row.host.is_some_and(|host| host > 0) {
        if let Some(words) = country
            .checked_add(engine_native_memory::country_identity::MANPOWER + EXILE_POOL)
            .and_then(|at| read::<[u8; 8]>(memory, at))
        {
            row.exile_pool = Some(i32::from_le_bytes(words[..4].try_into().unwrap()));
            row.exile_cap = Some(i32::from_le_bytes(words[4..].try_into().unwrap()));
        }
        if let Some(words) = diplomacy
            .checked_add(LEGITIMACY)
            .and_then(|at| read::<[u8; 12]>(memory, at))
        {
            row.legitimacy = Some(i64::from_le_bytes(words[..8].try_into().unwrap()));
            row.leaders = Some(i32::from_le_bytes(words[8..].try_into().unwrap()));
        }
    }
    row
}
