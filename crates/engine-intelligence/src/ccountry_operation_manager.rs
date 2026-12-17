
use engine_native_memory::{
    Memory,
    msvc_string::Literal,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    read,
    walk::Outcome,
};
use engine_native::{ccountry, crelation::subject::Name};
use engine_native_intelligence::{coperation_instance, operation_assigned_operative};

const COUNTRY_BATCH: usize = 64;
const OP_MGR_PTR_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: ccountry::OPERATION_MANAGER,
    destination_offset: 0,
    len: 8,
}];
const OP_MGR_PTR_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&OP_MGR_PTR_FIELDS, 8).expect("valid operation manager ptr layout");
const OP_MGR_HEAD_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: OWNER_COUNTRY,
    destination_offset: 0,
    len: 24,
}];
const OP_MGR_HEAD_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&OP_MGR_HEAD_FIELDS, 24).expect("valid operation manager head layout");

pub const OWNER_COUNTRY: usize = 0x08;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub assignments: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
    pub parts_len: usize,
    pub required_parts: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Demand {
    pub rows: usize,
    pub assignments: usize,
    pub description_bytes: usize,
    pub parts: usize,
}

pub fn demand(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<Demand, &'static str> {
    let result = count(memory, base, game_state);
    let count = |outcome| match outcome {
        Outcome::Rows { len } => Ok(len),
        Outcome::Truncated { len, unread_rows } => len
            .checked_add(unread_rows as usize)
            .ok_or("operation demand count overflow"),
        Outcome::Unavailable { reason } => Err(reason),
    };
    Ok(Demand {
        rows: count(result.outcome)?,
        assignments: count(result.assignments)?,
        description_bytes: result.required_bytes,
        parts: result.required_parts,
    })
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<coperation_instance::Row>,
    assigned: &mut Vec<operation_assigned_operative::Row>,
    descriptions: &mut Vec<u8>,
    parts: &mut Vec<coperation_instance::Part>,
) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(assigned),
        engine_native_memory::walk::Buffer::Growing(descriptions),
        engine_native_memory::walk::Buffer::Growing(parts),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, coperation_instance::Row>,
    mut assigned: engine_native_memory::walk::Buffer<'_, operation_assigned_operative::Row>,
    mut descriptions: engine_native_memory::walk::Buffer<'_, u8>,
    mut parts: engine_native_memory::walk::Buffer<'_, coperation_instance::Part>,
) -> Walk {
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut found_country = false;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        let mut assigned_len = 0_usize;
        let mut assigned_unread = 0_u32;
        let mut assigned_error = None;
        let (mut bytes_len, mut required_bytes) = (0_usize, 0_usize);
        let (mut parts_len, mut required_parts) = (0_usize, 0_usize);
        let mut batch_countries = [engine_native_memory::country_identity::Country {
            pointer: 0,
            canonical_slot: 0,
            id: 0,
        }; COUNTRY_BATCH];
        let mut country_ptrs = [0_usize; COUNTRY_BATCH];
        let mut mgr_ptr_bytes = [0_u8; COUNTRY_BATCH * 8];
        let mut mgr_ptrs = [0_usize; COUNTRY_BATCH];
        let mut mgr_head_bytes = [0_u8; COUNTRY_BATCH * 24];
        let mut slot = 1_u32;
        while slot < countries.count() {
            let mut n = 0_usize;
            let mut all_safe = true;
            while slot < countries.count() && n < COUNTRY_BATCH {
                let cur = slot;
                slot += 1;
                let Some(country) = countries.at(cur)? else {
                    continue;
                };
                found_country = true;
                batch_countries[n] = country;
                country_ptrs[n] = country.pointer;
                all_safe &= country
                    .pointer
                    .checked_add(ccountry::OPERATION_MANAGER + 8)
                    .is_some();
                n += 1;
            }
            if n == 0 {
                break;
            }
            let ptrs_copied = if all_safe {
                memory.copy_records(
                    RecordSources::Pointers(&country_ptrs[..n]),
                    &OP_MGR_PTR_LAYOUT,
                    &mut mgr_ptr_bytes[..n * 8],
                )
            } else {
                0
            };
            let mut head_safe = ptrs_copied == n;
            if head_safe {
                for i in 0..n {
                    let mgr = usize::try_from(u64::from_le_bytes(
                        mgr_ptr_bytes[i * 8..(i + 1) * 8].try_into().unwrap(),
                    ))
                    .ok()
                    .filter(|&p| p != 0);
                    match mgr {
                        Some(p) if p.checked_add(OWNER_COUNTRY + 24).is_some() => {
                            mgr_ptrs[i] = p;
                        }
                        _ => {
                            head_safe = false;
                            break;
                        }
                    }
                }
            }
            let heads_copied = if head_safe {
                memory.copy_records(
                    RecordSources::Pointers(&mgr_ptrs[..n]),
                    &OP_MGR_HEAD_LAYOUT,
                    &mut mgr_head_bytes[..n * 24],
                )
            } else {
                0
            };
            for i in 0..n {
                let country = batch_countries[i];
                let head: [u8; 24] = if i < heads_copied {
                    mgr_head_bytes[i * 24..(i + 1) * 24].try_into().unwrap()
                } else {
                    let manager = country
                        .pointer
                        .checked_add(ccountry::OPERATION_MANAGER)
                        .and_then(|p| read::<u64>(memory, p))
                        .and_then(|p| usize::try_from(p).ok())
                        .filter(|&p| p != 0)
                        .ok_or("country operation manager unreadable or null")?;
                    manager
                        .checked_add(OWNER_COUNTRY)
                        .and_then(|p| read::<[u8; 24]>(memory, p))
                        .ok_or("operation manager header unreadable")?
                };
                if u64::from_le_bytes(head[..8].try_into().unwrap()) != country.pointer as u64 {
                    return Err("operation manager owner mismatch");
                }
                let roster = Array::from_header(head[8..].try_into().unwrap(), 8)
                    .ok_or("operation roster unreadable or invalid")?;
                output.ensure(
                    len.checked_add(roster.count as usize)
                        .ok_or("operation row demand overflow")?,
                )?;
                for index in 0..roster.count {
                    let pointer = roster
                        .element(index, 8)
                        .and_then(|p| read::<u64>(memory, p))
                        .and_then(|p| usize::try_from(p).ok())
                        .filter(|&p| p != 0)
                        .ok_or("operation roster pointer unreadable or null")?;
                    let mut operation = coperation_instance::instance(memory, base, pointer)?;
                    if operation.owner_pointer != country.pointer {
                        return Err("operation instance owner mismatch");
                    }
                    if operation.row.target != 0 {
                        countries.resolve(operation.row.target)?;
                    }
                    operation.row.owner = country.id;
                    required_bytes = required_bytes
                        .checked_add(operation.effect_description.len)
                        .ok_or("operation description byte demand overflow")?;
                    descriptions.ensure(required_bytes)?;
                    let part_count = operation.row.part_count();
                    required_parts = required_parts
                        .checked_add(part_count)
                        .ok_or("operation part demand overflow")?;
                    parts.ensure(required_parts)?;
                    let fits = output.len() != len
                        && operation.effect_description.len <= descriptions.len() - bytes_len
                        && part_count <= parts.len() - parts_len;
                    let mut written = 0;
                    operation.parts(memory, base, |part| {
                        if fits {
                            parts[parts_len + written] = part;
                            written += 1;
                        }
                    })?;
                    if !fits {
                        unread_rows = unread_rows
                            .checked_add(1)
                            .ok_or("operation omitted count overflow")?;
                    } else {
                        Literal::copy_all(
                            memory,
                            [&operation.effect_description],
                            &mut descriptions
                                [bytes_len..bytes_len + operation.effect_description.len],
                        )
                        .map_err(|_| "operation effect description bytes unreadable")?;
                        operation.row.effect_description = Name {
                            start: bytes_len,
                            len: operation.effect_description.len,
                        };
                        bytes_len += operation.effect_description.len;
                        operation.row.parts_start = parts_len;
                        parts_len += part_count;
                        output[len] = operation.row;
                        len += 1;
                    }
                    if assigned_error.is_none() {
                        if let Err(reason) = assigned.ensure(
                            assigned_len
                                .checked_add(operation.assigned.count as usize)
                                .ok_or("operation assigned demand overflow")?,
                        ) {
                            assigned_error = Some(reason);
                            continue;
                        }
                        for ordinal in 0..operation.assigned.count {
                            if assigned_len == assigned.len() {
                                assigned_unread = assigned_unread
                                    .checked_add(operation.assigned.count - ordinal)
                                    .ok_or("operation assigned omitted count overflow")?;
                                break;
                            }
                            let Some(bytes) = operation
                                .assigned
                                .element(ordinal, operation_assigned_operative::STRIDE)
                                .and_then(|p| read::<[u8; 12]>(memory, p))
                            else {
                                assigned_error = Some("operation assigned slot unreadable");
                                break;
                            };
                            assigned[assigned_len] = operation_assigned_operative::Row {
                                operation: operation.row.id,
                                ordinal,
                                operative: u64::from_le_bytes(bytes[..8].try_into().unwrap()),
                                selection: u32::from_le_bytes(bytes[8..].try_into().unwrap()),
                            };
                            assigned_len += 1;
                        }
                    }
                }
            }
        }
        if !found_country {
            return Err("country table has no readable countries");
        }
        output[..len].sort_unstable_by_key(|row| row.id);
        if output[..len]
            .windows(2)
            .any(|pair| pair[0].id == pair[1].id)
        {
            return Err("duplicate operation identity");
        }
        let outcome = if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        };
        let assignments = if let Some(reason) = assigned_error {
            Outcome::Unavailable { reason }
        } else {
            assigned[..assigned_len].sort_unstable_by_key(|row| (row.operation, row.ordinal));
            if assigned[..assigned_len].windows(2).any(|pair| {
                (pair[0].operation, pair[0].ordinal) == (pair[1].operation, pair[1].ordinal)
            }) {
                Outcome::Unavailable {
                    reason: "duplicate operation assigned-slot identity",
                }
            } else if assigned_unread == 0 {
                Outcome::Rows { len: assigned_len }
            } else {
                Outcome::Truncated {
                    len: assigned_len,
                    unread_rows: assigned_unread,
                }
            }
        };
        Ok(Walk {
            outcome,
            assignments,
            bytes_len,
            required_bytes,
            parts_len,
            required_parts,
        })
    })();
    result.unwrap_or_else(|reason| Walk {
        outcome: Outcome::Unavailable { reason },
        assignments: Outcome::Unavailable { reason },
        bytes_len: 0,
        required_bytes: 0,
        parts_len: 0,
        required_parts: 0,
    })
}
