use engine_native_memory::{Memory, read};
use engine_native::{ccountry, cequipment_variant::{self as variant, pool as pool}};
use engine_native_parts::{cequipment_type as definition, equipment_entry};
use engine_sites::after_strength;

const GROUP_STRIDE: usize = 24;
const GROUP_FIRST: usize = 8;
const GROUP_COUNT: usize = 12;

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    at: usize,
    offset: usize,
) -> Result<T, &'static str> {
    at.checked_add(offset)
        .and_then(|p| read(memory, p))
        .ok_or("market selected pool operand unreadable")
}
fn key<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    at: usize,
) -> Result<(u8, i32, u32, u32), &'static str> {
    engine_native_parts::equipment_variant_identity::identity(memory, base, at)?;
    let model: u64 = field(memory, at, after_strength(variant::DEFINITION))?;
    let canonical = |offset| -> Result<u32, &'static str> {
        let raw: u32 = field(memory, at, offset)?;
        if raw == 0 {
            Ok(0)
        } else {
            countries
                .link(raw)?
                .ok_or("market selected variant country unlinked")
        }
    };
    Ok((
        field(memory, at, after_strength(variant::VERSION))?,
        field(memory, model as usize, after_strength(definition::ARCHETYPE_ID))?,
        canonical(variant::CREATOR_LINK)?,
        canonical(variant::ORIGIN_LINK)?,
    ))
}

pub fn item(
    memory: &impl Memory,
    base: usize,
    destination: usize,
    source: usize,
) -> Result<equipment_entry::Row, &'static str> {
    let game: u64 = engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA)
        .and_then(|p| read(memory, p))
        .ok_or("market selected pool operand unreadable")?;
    let countries = ccountry::Reader::new(memory, base, game as usize)?;
    let wanted = key(memory, base, &countries, source)?;
    let model: u64 = field(memory, source, after_strength(variant::DEFINITION))?;
    let archetype: u64 = field(memory, model as usize, after_strength(definition::ARCHETYPE))?;
    let id_offset = after_strength(definition::ARCHETYPE_ID);
    let group_id: i32 = field(memory, archetype as usize, id_offset)?;
    let groups = pool::allocation_entries(memory, base, destination)?;
    let entries = pool::entries(memory, base, destination)?;
    let mut low = 0;
    let mut high = groups.count;
    while low < high {
        let mid = low + (high - low) / 2;
        let at = groups
            .element(mid, GROUP_STRIDE)
            .ok_or("market selected group address overflow")?;
        let pointer: u64 = field(memory, at, 0)?;
        let id: i32 = field(memory, pointer as usize, id_offset)?;
        if id < group_id {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    let at = groups
        .element(low, GROUP_STRIDE)
        .ok_or("market selected group absent")?;
    let pointer: u64 = field(memory, at, 0)?;
    if field::<i32>(memory, pointer as usize, id_offset)? != group_id {
        return Err("market selected group differs");
    }
    let first: u32 = field(memory, at, GROUP_FIRST)?;
    let count: u32 = field(memory, at, GROUP_COUNT)?;
    let end = first
        .checked_add(count)
        .filter(|end| *end <= entries.count)
        .ok_or("market selected variant range invalid")?;
    low = first;
    high = end;
    while low < high {
        let mid = low + (high - low) / 2;
        let at = entries
            .element(mid, equipment_entry::STRIDE)
            .ok_or("market selected entry address overflow")?;
        let pointer: u64 = field(memory, at, equipment_entry::VARIANT)?;
        if key(memory, base, &countries, pointer as usize)? < wanted {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    if low == end {
        return Err("market selected destination variant absent");
    }
    let item = equipment_entry::read(
        memory,
        base,
        entries
            .element(low, equipment_entry::STRIDE)
            .ok_or("market selected entry absent")?,
        low,
    )?;
    if key(memory, base, &countries, item.variant_pointer)? != wanted {
        return Err("market selected destination variant differs");
    }
    Ok(item)
}
