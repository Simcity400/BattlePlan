use engine_native_parts::coperative_leader_layout::VTABLE_RVA;

use engine_sites::{FixedToken, Rva};
use engine_native_memory::{Memory, cpdx_array::Array, memory::Raw, read, walk::Outcome};
use engine_native_memory::msvc_string::Literal;
use engine_native::{ccountry, crelation::subject::{Name, NameWalk}};
use crate::{
    cintelligence_agency,
    coperation_instance,
    coperative_recruitment,
    operative_action,
    operative_action_implementation,
};
use engine_native_parts::{
    creference_registry,
    cunit_leader_skill,
    null_unit_leader_skill,
};

pub const IDENTITY: usize = 0x08;
pub const TYPE: usize = 0x08;
pub const ID: usize = 0x0c;
pub const HANDLE_TYPE: u32 = 4713;
pub const NAME: usize = 0x20;
pub(crate) const NAME_MAX_LENGTH: u64 = 0x7fff_ffff_ffff_ffff;
pub const PORTRAIT_GFX: usize = 0x100;
pub const OWNER_COUNTRY: usize = 0x120;
pub const TRAITS: usize = 0xdc8;
pub const TRAIT_CAPACITY: usize = 0xdd0;
pub const TRAIT_COUNT: usize = 0xdd4;
pub const SKILL_OBJECT: usize = 0xe60;
pub const EXPERIENCE: usize = 0xe68;
pub const COOLDOWN_KIND: usize = 0xe84;
pub const COOLDOWN_START_HOUR: usize = 0xe90;
pub const COOLDOWN_END_HOUR: usize = 0xea8;
pub const COOLDOWN_ASSIGNMENT: u32 = 1;
pub const NATIONALITIES: usize = 0xf68;
pub const MODIFIER_ACCUMULATOR: usize = 0x418;
pub const OPERATION_REFERENCE: usize = 0xf80;
pub const PENDING_MISSION: usize = 0xf88;
pub const PENDING_MISSION_PRESENT: usize = 0xfa8;
pub const CAPTURER_COUNTRY: usize = 0xfb0;
pub const CAPTURE_HOUR: usize = 0xfc0;
pub const ASSIGNMENT: usize = 0x1080;
pub const ACTION: usize = 0x1088;
pub const MISSION_ASSIGNMENT: u32 = 3;
pub const OPERATION_ASSIGNMENT: u32 = 4;
pub const SET_OWNER_RVA: Rva = Rva(0x00c7_bc30);
pub const ASSIGNMENT_LITERALS: [FixedToken; 6] = [
    FixedToken::OperativeIdleAssignment,
    FixedToken::OperativeTrainingAssignment,
    FixedToken::OperativeHidingAssignment,
    FixedToken::OperativeMissionAssignment,
    FixedToken::OperativeOperationAssignment,
    FixedToken::OperativeCapturedAssignment,
];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u64,
    pub owner_country: u32,
    pub roster_country: u32,
    pub roster_kind: u8,
    pub ordinal: u32,
    pub assignment: u32,
    pub experience_raw: i64,
    pub skill: Option<i32>,
    pub capturer_country: u32,
    pub captured_hour: i32,
    pub action_variant: Option<u32>,
    pub target_country: Option<u32>,
    pub operation: Option<u64>,
    pub name: Name,
    pub cooldown_kind: Option<u32>,
    pub cooldown_start_hour: Option<i32>,
    pub cooldown_end_hour: Option<i32>,
}

pub struct Walk {
    pub outcome: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
    pub failed_membership: Option<(u64, u32, u8)>,
    pub refused_rows: u32,
    pub first_refused: Option<Refusal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub id: u64,
    pub roster_country: u32,
    pub roster_kind: u8,
    pub reason: &'static str,
}

enum ReadRow {
    Row(Row),
    Refused(&'static str),
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    names: &mut Vec<u8>,
) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(names),
    )
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Count,
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut names: engine_native_memory::walk::Buffer<'_, u8>,
) -> Walk {
    let mut failed_membership = None;
    let mut refused_rows = 0_u32;
    let mut first_refused = None;
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut mission_vtables = operative_action_implementation::Vtables::new(base);
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        let (mut bytes_len, mut required_bytes) = (0_usize, 0_usize);
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let Some(agency) = cintelligence_agency::root(memory, base, country)? else {
                continue;
            };
            let recruitment = at(agency, cintelligence_agency::RECRUITMENT)?;
            if read::<u64>(memory, recruitment)
                != Some(
                    engine_sites::at(base, coperative_recruitment::VTABLE_RVA)
                        .ok_or("operative recruitment vtable overflow")? as u64,
                )
            {
                return Err("operative recruitment vtable mismatch");
            }
            let rosters = [
                at(agency, cintelligence_agency::OPERATIVES)?,
                at(recruitment, coperative_recruitment::POOL_A)?,
                at(recruitment, coperative_recruitment::RECRUITABLE_OPERATIVES)?,
                at(recruitment, coperative_recruitment::NOT_TO_SPY_MASTER)?,
            ];
            for (kind, header) in rosters.into_iter().enumerate() {
                let array = Array::read(memory, header, 8)
                    .ok_or("operative roster unreadable or invalid")?;
                output.ensure(
                    len.checked_add(array.count as usize)
                        .ok_or("operative row demand overflow")?,
                )?;
                let roster_start = len;
                for index in 0..array.count {
                    let pointer = array
                        .element(index, 8)
                        .and_then(|p| read::<u64>(memory, p))
                        .and_then(|p| usize::try_from(p).ok())
                        .filter(|&p| p != 0)
                        .ok_or("operative roster pointer unreadable or null")?;
                    let expected = engine_sites::at(base, VTABLE_RVA)
                        .ok_or("operative vtable address overflow")?;
                    if read::<u64>(memory, pointer) != Some(expected as u64) {
                        return Err("operative vtable mismatch");
                    }
                    let id = field::<u64>(memory, pointer, IDENTITY)?;
                    if id == 0 {
                        return Err("operative has a null handle");
                    }
                    failed_membership = Some((id, country.id, kind as u8));
                    let name_pointer = at(pointer, NAME)?;
                    let name_header = read::<[u8; 32]>(memory, name_pointer)
                        .ok_or("operative saved name header unreadable")?;
                    if u64::from_le_bytes(name_header[16..24].try_into().unwrap()) > NAME_MAX_LENGTH
                        || u64::from_le_bytes(name_header[24..32].try_into().unwrap())
                            > NAME_MAX_LENGTH
                    {
                        return Err("operative saved name exceeds native string maximum");
                    }
                    let name = Literal::from_header(name_pointer, name_header)
                        .map_err(|_| "operative saved name unreadable or invalid")?;
                    Literal::validate(memory, [&name])
                        .map_err(|_| "operative saved name terminator unreadable or invalid")?;
                    let mut row = match read_row(
                        memory,
                        base,
                        pointer,
                        id,
                        country.id,
                        kind as u8,
                        &countries,
                        &mut mission_vtables,
                    )? {
                        ReadRow::Row(row) => row,
                        ReadRow::Refused(reason) => {
                            refused_rows = refused_rows
                                .checked_add(1)
                                .ok_or("operative refused row count overflow")?;
                            unread_rows = unread_rows
                                .checked_add(1)
                                .ok_or("operative row count overflow")?;
                            first_refused.get_or_insert(Refusal {
                                id,
                                roster_country: country.id,
                                roster_kind: kind as u8,
                                reason,
                            });
                            failed_membership = None;
                            continue;
                        }
                    };
                    required_bytes = required_bytes
                        .checked_add(name.len)
                        .ok_or("operative name size overflow")?;
                    names.ensure(required_bytes)?;
                    if len == output.len() || name.len > names.len() - bytes_len {
                        unread_rows = unread_rows
                            .checked_add(1)
                            .ok_or("operative row count overflow")?;
                        failed_membership = None;
                        continue;
                    }
                    row.ordinal = index;
                    if output[roster_start..len].iter().any(|old| old.id == row.id) {
                        return Err("duplicate operative handle within holding vector");
                    }
                    Literal::copy_all(memory, [&name], &mut names[bytes_len..bytes_len + name.len])
                        .map_err(|_| "operative saved name bytes unreadable")?;
                    row.name = Name {
                        start: bytes_len,
                        len: name.len,
                    };
                    bytes_len += name.len;
                    output[len] = row;
                    len += 1;
                    failed_membership = None;
                }
            }
        }
        Ok(NameWalk {
            outcome: if unread_rows == 0 {
                Outcome::Rows { len }
            } else {
                Outcome::Truncated { len, unread_rows }
            },
            bytes_len,
            required_bytes,
        })
    })();
    let names = result.unwrap_or_else(engine_native::crelation::subject::unavailable);
    Walk {
        outcome: names.outcome,
        bytes_len: names.bytes_len,
        required_bytes: names.required_bytes,
        failed_membership,
        refused_rows,
        first_refused,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Native membership identity and caller-owned lookup state remain explicit"
)]
fn read_row<M: Memory>(
    memory: &M,
    base: usize,
    pointer: usize,
    id: u64,
    roster_country: u32,
    roster_kind: u8,
    countries: &ccountry::Reader<'_, M>,
    mission_vtables: &mut operative_action_implementation::Vtables,
) -> Result<ReadRow, &'static str> {
    let owner_country = field::<u32>(memory, pointer, OWNER_COUNTRY)?;
    let capturer_country = field::<u32>(memory, pointer, CAPTURER_COUNTRY)?;
    for raw in [owner_country, capturer_country] {
        if raw != 0 {
            countries.resolve(raw)?;
        }
    }
    let assignment = field::<u32>(memory, pointer, ASSIGNMENT)?;
    let (cooldown_kind, cooldown_start_hour, cooldown_end_hour) =
        if assignment == COOLDOWN_ASSIGNMENT {
            (
                Some(field(memory, pointer, COOLDOWN_KIND)?),
                Some(field(memory, pointer, COOLDOWN_START_HOUR)?),
                Some(field(memory, pointer, COOLDOWN_END_HOUR)?),
            )
        } else {
            (None, None, None)
        };
    let mission = at(pointer, ACTION)?;
    let variant = field::<u32>(memory, mission, operative_action::VARIANT)?;
    let action_variant = (variant != 0).then_some(variant);
    let mission_country = action_variant
        .map(|variant| mission_vtables.country(memory, mission, variant))
        .transpose()?;
    let operation = field::<u64>(memory, pointer, OPERATION_REFERENCE)?;
    let operation = (operation != 0).then_some(operation);
    let target_country = match assignment {
        MISSION_ASSIGNMENT => mission_country,
        OPERATION_ASSIGNMENT => {
            let Some(handle) = operation else {
                return Ok(ReadRow::Refused(
                    "active operative operation reference is null",
                ));
            };
            let Some(instance) = creference_registry::resolve(memory, base, handle)? else {
                return Ok(ReadRow::Refused(
                    "active operative operation reference is stale",
                ));
            };
            if field::<u64>(memory, instance, 0)?
                != engine_sites::at(base, coperation_instance::VTABLE_RVA)
                    .ok_or("operative operation vtable overflow")? as u64
            {
                return Err("operative operation instance vtable mismatch");
            }
            if field::<u64>(memory, instance, coperation_instance::HANDLE)? != handle {
                return Err("operative operation instance identity mismatch");
            }
            Some(field::<u32>(
                memory,
                instance,
                coperation_instance::TARGET_COUNTRY_ID,
            )?)
        }
        _ => None,
    }
    .filter(|&raw| raw != 0);
    if let Some(raw) = target_country {
        countries.resolve(raw)?;
    }
    let skill_pointer = usize::try_from(field::<u64>(memory, pointer, SKILL_OBJECT)?)
        .map_err(|_| "operative skill pointer overflow")?;
    let skill = if skill_pointer == 0 {
        None
    } else {
        let vtable = field::<u64>(memory, skill_pointer, 0)?;
        let regular = engine_sites::at(base, cunit_leader_skill::VTABLE_RVA)
            .ok_or("operative skill vtable overflow")? as u64;
        let null = engine_sites::at(base, null_unit_leader_skill::VTABLE_RVA)
            .ok_or("operative null skill vtable overflow")? as u64;
        if vtable != regular && vtable != null {
            return Err("operative skill vtable mismatch");
        }
        if field::<u8>(memory, skill_pointer, cunit_leader_skill::VALID)? == 0 {
            None
        } else {
            Some(field::<i32>(
                memory,
                skill_pointer,
                cunit_leader_skill::LEVEL,
            )?)
        }
    };
    Ok(ReadRow::Row(Row {
        id,
        owner_country,
        roster_country,
        roster_kind,
        ordinal: 0,
        assignment,
        experience_raw: field(memory, pointer, EXPERIENCE)?,
        skill,
        capturer_country,
        captured_hour: field(memory, pointer, CAPTURE_HOUR)?,
        action_variant,
        target_country,
        operation,
        name: Name::default(),
        cooldown_kind,
        cooldown_start_hour,
        cooldown_end_hour,
    }))
}

fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer
        .checked_add(offset)
        .ok_or("operative address overflow")
}

fn field<T: Raw>(memory: &impl Memory, pointer: usize, offset: usize) -> Result<T, &'static str> {
    read(memory, at(pointer, offset)?).ok_or("operative field unreadable")
}
