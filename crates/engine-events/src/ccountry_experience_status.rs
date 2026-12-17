
use engine_native_memory::{Memory, read, walk::Outcome};
use engine_native::ccountry;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02a2_34f0);
pub const COUNTRY: usize = 0x08;
pub const ARMY: usize = 0x10;
pub const ARMY_DAILY: usize = 0x18;
pub const ARMY_DAILY_TRAINING: usize = 0x20;
pub const NAVY: usize = 0x28;
pub const NAVY_DAILY: usize = 0x30;
pub const NAVY_DAILY_TRAINING: usize = 0x38;
pub const AIR: usize = 0x40;
pub const AIR_DAILY: usize = 0x48;
pub const ARMIES_FOR_TRAINING: usize = 0x50;
pub const SCALE: i64 = 32_768;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub army_raw: i64,
    pub army_daily_raw: i64,
    pub army_daily_training_raw: i64,
    pub navy_raw: i64,
    pub navy_daily_raw: i64,
    pub navy_daily_training_raw: i64,
    pub air_raw: i64,
    pub air_daily_raw: i64,
    pub armies_for_training_raw: i64,
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let vtable =
            engine_sites::at(base, VTABLE_RVA).ok_or("experience module address overflow")?;
        output.ensure(countries.count().saturating_sub(1) as usize)?;
        let mut len = 0_usize;
        let mut unread_rows = 0;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            if len == output.len() {
                unread_rows += 1;
                continue;
            }
            output[len] = read_country(memory, vtable, country)?;
            len += 1;
        }
        Ok(if unread_rows != 0 {
            Outcome::Truncated { len, unread_rows }
        } else {
            Outcome::Rows { len }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn read_country(
    memory: &impl Memory,
    vtable: usize,
    country: engine_native_memory::country_identity::Country,
) -> Result<Row, &'static str> {
    let status = country
        .pointer
        .checked_add(ccountry::EXPERIENCE_STATUS)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("experience status pointer unreadable or null")?;
    let mut bytes = [0; ARMIES_FOR_TRAINING + 8];
    if !memory.copy(status, &mut bytes) {
        return Err("experience status scalar block unreadable");
    }
    if u64::from_le_bytes(bytes[..8].try_into().unwrap()) != vtable as u64 {
        return Err("experience status vtable mismatch");
    }
    if u64::from_le_bytes(bytes[COUNTRY..COUNTRY + 8].try_into().unwrap()) != country.pointer as u64
    {
        return Err("experience status country mismatch");
    }
    let value = |offset| i64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
    Ok(Row {
        country: country.id,
        army_raw: value(ARMY),
        army_daily_raw: value(ARMY_DAILY),
        army_daily_training_raw: value(ARMY_DAILY_TRAINING),
        navy_raw: value(NAVY),
        navy_daily_raw: value(NAVY_DAILY),
        navy_daily_training_raw: value(NAVY_DAILY_TRAINING),
        air_raw: value(AIR),
        air_daily_raw: value(AIR_DAILY),
        armies_for_training_raw: value(ARMIES_FOR_TRAINING),
    })
}
