
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use crate::{cace, cair_wing, ccountry_raid_status, craid_instance, craid_system};
use engine_native::{
    ccountry,
    cequipment_variant::{self, pool as cequipment_variant_pool},
    cgame_state,
    cproduction_status,
    cunit,
};
use engine_native_parts::{
    creference_registry,
    modifier_accumulator,
    modifier_definition::{DefinitionMemo, effective_memo},
};
use engine_executable::modifier_keys;
use engine_sites::after_strength;

pub const WING_MAX_SPEED: usize = cair_wing::MAXIMUM_SPEED;
pub const ARMY_MAX_SPEED: usize = engine_native_parts::csub_unit_definition::MAXIMUM_SPEED;
pub const END_HOUR: usize = 0x1a0;
pub const END_PRESENT: usize = 0x1b0;
pub const ARMY_REFERENCE: usize = craid_instance::UNIT;
pub const WING_REFERENCE: usize = craid_instance::UNIT + 8;
pub const AIR_TRANSPORT: u64 = 0x10_0000;
pub const TRANSPORT_SPEED_STAT: usize = cequipment_variant::MAXIMUM_SPEED_STAT;
pub const ACE_TYPE_ACCUMULATOR: usize = 0x38 + 0x10;
pub const WING_POOL_OWNER: usize = 0x40;
pub const POOL_OWNER_COUNTRY: usize = 0x90;
const REFERENCE_OFFSET: usize = 0x10;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub reference_type: u32,
    pub id: u32,
    pub phase: i32,
    pub outcome: i32,
    pub end_hour: Option<i32>,
    pub wing_max_speed: Option<i64>,
    pub army_max_speed: Option<i64>,
    pub transport_start: usize,
    pub transport_len: usize,
    pub transport_from_country: u8,
    pub transport_fallback: u8,
    pub ace_present: u8,
    pub ace_alive: u8,
    pub ace_speed: i64,
    pub ace_type_speed: i64,
    pub ace_wing_planes: Option<i32>,
    pub ace_owner: Option<u32>,
    pub wing_country: Option<u32>,
}

impl Row {
    pub fn key(self) -> u64 {
        (u64::from(self.id) << 32) | u64::from(self.reference_type)
    }
}

pub struct Walk {
    pub outcome: Outcome,
    pub transport_len: usize,
    pub required_transport: usize,
}

pub fn live(phase: i32, outcome: i32, end_hour: Option<i32>, hour: i32) -> bool {
    phase == craid_instance::PHASE_IN_PROGRESS
        || (phase == craid_instance::PHASE_ENDED
            && outcome != craid_instance::OUTCOME_CANCELED
            && end_hour.is_some_and(|end| end >= hour.saturating_sub(1)))
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
) -> Result<T, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|at| read::<T>(memory, at))
        .ok_or("raid speed input unreadable")
}

fn effective(
    memory: &impl Memory,
    base: usize,
    accumulator: usize,
    key: u32,
    memo: &DefinitionMemo,
) -> Result<i64, &'static str> {
    let value = modifier_accumulator::lookup_at(memory, accumulator, key)?;
    if !value.present {
        return Ok(0);
    }
    effective_memo(memory, base, key, value.raw, memo)
}

fn transports(
    memory: &impl Memory,
    base: usize,
    pool: usize,
    arena: &mut engine_native_memory::walk::Buffer<'_, i64>,
    len: &mut usize,
    required: &mut usize,
    witness: &impl cequipment_variant::StatWitness,
) -> Result<usize, &'static str> {
    let items = pool
        .checked_add(cequipment_variant_pool::ITEMS)
        .and_then(|at| read::<[u8; 16]>(memory, at))
        .and_then(|header| Array::from_header(header, 16))
        .ok_or("raid pool header unreadable or invalid")?;
    let mut found = 0;
    for index in 0..items.count {
        let entry = items
            .element(index, 16)
            .and_then(|at| read::<[u8; 16]>(memory, at))
            .ok_or("raid pool entry unreadable")?;
        let variant = u64::from_le_bytes(entry[..8].try_into().unwrap()) as usize;
        let amount = i64::from_le_bytes(entry[8..].try_into().unwrap());
        if amount == 0 || variant == 0 {
            continue;
        }
        let flags: u64 = field(memory, variant, after_strength(cequipment_variant::CLASSIFIER_FLAGS))?;
        if flags & AIR_TRANSPORT == 0 {
            continue;
        }
        let stat = cequipment_variant::verified_cached_stat(memory, base, variant, 4, witness)?;
        if stat.classifier_flags & AIR_TRANSPORT == 0 {
            return Err("raid transport classifier changed during read");
        }
        if stat.value < 0 {
            return Err("raid transport speed stat negative");
        }
        *required = required
            .checked_add(1)
            .ok_or("raid transport count overflow")?;
        arena.ensure(*required)?;
        if let Some(slot) = arena.get_mut(*len) {
            *slot = stat.value;
            *len += 1;
        }
        found += 1;
    }
    Ok(found)
}

fn country(
    countries: &ccountry::Reader<'_, impl Memory>,
    raw: u32,
) -> Result<Option<engine_native_memory::country_identity::Country>, &'static str> {
    if raw == 0 {
        return Ok(None);
    }
    let Some(slot) = countries.link(raw)? else {
        return Ok(None);
    };
    countries.at(slot)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the raid identity, country reader, memo, arena, walk and stat witness are separate inputs of one row"
)]
fn read_row(
    memory: &impl Memory,
    base: usize,
    raid: usize,
    identity: (u32, u32, i32, i32, Option<i32>),
    countries: &ccountry::Reader<'_, impl Memory>,
    memo: &DefinitionMemo,
    arena: &mut engine_native_memory::walk::Buffer<'_, i64>,
    walk: &mut Walk,
    witness: &impl cequipment_variant::StatWitness,
) -> Result<Row, &'static str> {
    let (reference_type, id, phase, outcome, end_hour) = identity;
    let mut row = Row {
        reference_type,
        id,
        phase,
        outcome,
        end_hour,
        ..Row::default()
    };
    let wing = creference_registry::resolve(memory, base, field(memory, raid, WING_REFERENCE)?)?
        .and_then(|pointer| pointer.checked_sub(REFERENCE_OFFSET))
        .filter(|&wing| wing != 0);
    let army = creference_registry::resolve(memory, base, field(memory, raid, ARMY_REFERENCE)?)?
        .and_then(|pointer| pointer.checked_sub(REFERENCE_OFFSET))
        .filter(|&army| army != 0);
    if let Some(army) = army {
        let stats: u64 = field(memory, army, cunit::STAT_BLOCK)?;
        row.army_max_speed = Some(field(memory, stats as usize, after_strength(ARMY_MAX_SPEED))?);
    }
    row.transport_start = walk.transport_len;
    let pool = raid
        .checked_add(craid_instance::EQUIPMENT)
        .ok_or("raid pool address overflow")?;
    let mut found = transports(
        memory,
        base,
        pool,
        arena,
        &mut walk.transport_len,
        &mut walk.required_transport,
        witness,
    )?;
    if found == 0 {
        let owner: u64 = field(memory, raid, craid_instance::OWNER_OBJECT)?;
        let raw: u32 = field(memory, owner as usize, 8)?;
        if let Some(country) = country(countries, raw)? {
            let status: u64 = field(memory, country.pointer, ccountry::PRODUCTION_STATUS)?;
            let stockpile = (status as usize)
                .checked_add(cproduction_status::STOCKPILE_POOL)
                .ok_or("stockpile address overflow")?;
            found = transports(
                memory,
                base,
                stockpile,
                arena,
                &mut walk.transport_len,
                &mut walk.required_transport,
                witness,
            )?;
            row.transport_from_country = 1;
        }
        row.transport_fallback = u8::from(found == 0);
    }
    row.transport_len = walk.transport_len - row.transport_start;
    let Some(wing) = wing else {
        return Ok(row);
    };
    row.wing_max_speed = Some(field(memory, wing, after_strength(WING_MAX_SPEED))?);
    let Some(ace) =
        creference_registry::resolve(memory, base, field(memory, wing, cair_wing::ACE_REFERENCE)?)?
    else {
        return Ok(row);
    };
    row.ace_present = 1;
    row.ace_alive = field(memory, ace, cace::ALIVE)?;
    if row.ace_alive == 0 {
        return Ok(row);
    }
    row.ace_speed = effective(
        memory,
        base,
        ace + cace::MODIFIERS,
        modifier_keys::AIR_MAXIMUM_SPEED_FACTOR,
        memo,
    )?;
    let kind: u64 = field(memory, ace, crate::raid_launch_inputs::ACE_TYPE_DEFINITION)?;
    row.ace_type_speed = effective(
        memory,
        base,
        (kind as usize)
            .checked_add(ACE_TYPE_ACCUMULATOR)
            .ok_or("ace type address overflow")?,
        modifier_keys::AIR_MAXIMUM_SPEED_FACTOR,
        memo,
    )?;
    row.ace_wing_planes = creference_registry::resolve(
        memory,
        base,
        field(memory, ace, cace::ASSIGNED_WING_REFERENCE)?,
    )?
    .filter(|&pointer| pointer != REFERENCE_OFFSET)
    .map(|pointer| field::<i32>(memory, pointer, 0x6c))
    .transpose()?;
    let owner: u64 = field(memory, ace, cace::OWNER_COUNTRY)?;
    let owner = usize::try_from(owner).map_err(|_| "ace owner address overflow")?;
    row.ace_owner = Some(countries.of_pointer(owner)?.canonical_slot);
    let override_country: i32 = field(memory, wing, after_strength(cair_wing::COUNTRY_OVERRIDE))?;
    let raw = if override_country > 0 {
        override_country as u32
    } else {
        let pool: u64 = field(memory, wing, engine_native_parts::cair_wing_layout::POOL)?;
        let holder: u64 = field(memory, pool as usize, WING_POOL_OWNER)?;
        field(memory, holder as usize, POOL_OWNER_COUNTRY)?
    };
    let country = country(countries, raw)?.ok_or("raid wing country unresolved")?;
    row.wing_country = Some(country.canonical_slot);
    Ok(row)
}

#[derive(Debug, Clone, Copy)]
pub struct Raid {
    pub pointer: usize,
    pub reference_type: u32,
    pub id: u32,
    pub phase: i32,
    pub outcome: i32,
    pub end_hour: Option<i32>,
}

pub fn each_raid(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut visit: impl FnMut(i32, Raid) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let hour: i32 = field(memory, game_state, cgame_state::CURRENT_HOUR)?;
    let root: u64 = field(memory, game_state, cgame_state::RAID_SYSTEM)?;
    let root = root as usize;
    if root == 0 {
        return Err("raid system unreadable or null");
    }
    let expected =
        engine_sites::at(base, craid_system::VTABLE_RVA).ok_or("raid system vtable withheld")?;
    if read::<u64>(memory, root) != Some(expected as u64) {
        return Err("raid system vtable mismatch");
    }
    let roster = root
        .checked_add(craid_system::COUNTRY_STATUSES)
        .and_then(|at| Array::read(memory, at, ccountry_raid_status::STRIDE))
        .ok_or("raid parent array unreadable or invalid")?;
    let instance_vtable = engine_sites::at(base, craid_instance::VTABLE_RVA)
        .ok_or("raid instance vtable withheld")?;
    const BATCH: usize = 64;
    let mut records = [0_u8; BATCH * ccountry_raid_status::PARENT_BYTES];
    for first in (0..roster.count).step_by(BATCH) {
        let count = (roster.count - first).min(BATCH as u32) as usize;
        ccountry_raid_status::copy_parents(memory, roster, first, count, &mut records)?;
        for record in records[..count * ccountry_raid_status::PARENT_BYTES]
            .chunks_exact(ccountry_raid_status::PARENT_BYTES)
        {
            let instances = Array::from_header(record[12..28].try_into().unwrap(), 8)
                .ok_or("raid instance array invalid")?;
            for index in 0..instances.count {
                let raid: u64 = field(
                    memory,
                    instances
                        .element(index, 8)
                        .ok_or("raid instance pointer overflow")?,
                    0,
                )?;
                let raid = raid as usize;
                if raid == 0 || read::<u64>(memory, raid) != Some(instance_vtable as u64) {
                    return Err("raid instance pointer null or not a raid");
                }
                let present: u8 = field(memory, raid, END_PRESENT)?;
                visit(
                    hour,
                    Raid {
                        pointer: raid,
                        reference_type: field(memory, raid, craid_instance::REFERENCE_TYPE)?,
                        id: field(memory, raid, craid_instance::ID)?,
                        phase: field(memory, raid, craid_instance::PHASE)?,
                        outcome: field(memory, raid, craid_instance::OUTCOME)?,
                        end_hour: (present != 0)
                            .then(|| field::<i32>(memory, raid, END_HOUR))
                            .transpose()?,
                    },
                )?;
            }
        }
    }
    Ok(())
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    memo: &DefinitionMemo,
    rows: &mut Vec<Row>,
    arena: &mut Vec<i64>,
    witness: &impl cequipment_variant::StatWitness,
) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        memo,
        engine_native_memory::walk::Buffer::Growing(rows),
        engine_native_memory::walk::Buffer::Growing(arena),
        witness,
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    memo: &DefinitionMemo,
    mut rows: engine_native_memory::walk::Buffer<'_, Row>,
    mut arena: engine_native_memory::walk::Buffer<'_, i64>,
    witness: &impl cequipment_variant::StatWitness,
) -> Walk {
    let mut walk = Walk {
        outcome: Outcome::Rows { len: 0 },
        transport_len: 0,
        required_transport: 0,
    };
    memo.clear();
    let (mut len, mut unread) = (0_usize, 0_u32);
    let result = ccountry::Reader::new(memory, base, game_state).and_then(|countries| {
        each_raid(memory, base, game_state, |hour, raid| {
            if !live(raid.phase, raid.outcome, raid.end_hour, hour) {
                return Ok(());
            }
            let identity = (
                raid.reference_type,
                raid.id,
                raid.phase,
                raid.outcome,
                raid.end_hour,
            );
            let before = (walk.transport_len, walk.required_transport);
            let row = read_row(
                memory,
                base,
                raid.pointer,
                identity,
                &countries,
                memo,
                &mut arena,
                &mut walk,
                witness,
            )?;
            let fitted = walk.required_transport - before.1 == walk.transport_len - before.0;
            rows.ensure(len.checked_add(1).ok_or("raid speed row count overflow")?)?;
            match rows.get_mut(len) {
                Some(slot) if fitted => {
                    *slot = row;
                    len += 1;
                }
                _ => {
                    walk.transport_len = before.0;
                    unread += 1;
                }
            }
            Ok(())
        })
    });
    walk.outcome = match result {
        Err(reason) => Outcome::Unavailable { reason },
        Ok(()) if unread == 0 => Outcome::Rows { len },
        Ok(()) => Outcome::Truncated {
            len,
            unread_rows: unread,
        },
    };
    walk
}
