
use engine_native_memory::{Memory, read, walk::Outcome};
use engine_native::ccountry;
use crate::{nproject_cprogram as program, nproject_cprogram_status as status};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub ordinal: u32,
    pub id: u32,
    pub owner: u32,
    pub province: u32,
    pub active_project: Option<u32>,
    pub project_definition: Option<u32>,
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
) -> Result<T, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|at| read(memory, at))
        .ok_or("raid facility field unreadable")
}

fn row(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    country: u32,
    ordinal: u32,
) -> Result<Row, &'static str> {
    if pointer == 0 {
        return Err("raid facility pointer is null");
    }
    let header: [u8; 0x20] = field(memory, pointer, 0)?;
    let expected = engine_sites::at(base, program::VTABLE_RVA).ok_or("module address overflow")?;
    if u64::from_le_bytes(header[..8].try_into().unwrap()) != expected as u64 {
        return Err("raid facility vtable mismatch");
    }
    let word = |at| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    if word(program::TYPE) != program::REFERENCE_TYPE || word(program::ID) == 0 {
        return Err("raid facility identity invalid");
    }
    let active: [u8; 5] = field(memory, pointer, program::ACTIVE_PROJECT_HANDLE)?;
    if active[4] > 1 {
        return Err("raid facility project presence invalid");
    }
    Ok(Row {
        country,
        ordinal,
        id: word(program::ID),
        owner: word(program::OWNER_PRIMARY),
        province: word(program::PROVINCE_PRIMARY),
        active_project: (active[4] != 0)
            .then(|| u32::from_le_bytes(active[..4].try_into().unwrap())),
        project_definition: None,
    })
}

pub fn count(memory: &impl Memory, base: usize, game: usize) -> Outcome {
    walk_buffer(memory, base, game, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(memory, base, game, engine_native_memory::walk::Buffer::Growing(output))
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game)?;
        let mut len = 0usize;
        let mut found = false;
        let mut batch_countries = [engine_native_memory::country_identity::Country {
            pointer: 0,
            canonical_slot: 0,
            id: 0,
        }; status::BATCH];
        let mut statuses = [status::BatchedStatus::EMPTY; status::BATCH];
        let mut slot = 1_u32;
        while slot < countries.count() {
            let mut n = 0_usize;
            let mut batch_err = None;
            while slot < countries.count() && n < status::BATCH {
                let cur = slot;
                slot += 1;
                let country = match countries.at(cur) {
                    Ok(Some(country)) => country,
                    Ok(None) => continue,
                    Err(err) => {
                        batch_err = Some(err);
                        break;
                    }
                };
                found = true;
                batch_countries[n] = country;
                n += 1;
            }
            if n > 0 {
                let (ok_len, status_err) = status::read_batch(
                    memory,
                    base,
                    &countries,
                    &batch_countries[..n],
                    &mut statuses,
                );
                for entry in &statuses[..ok_len] {
                    let country = entry.country;
                    let programs = match &entry.block {
                        Some(block) => status::programs_from_block(block)?,
                        None => status::programs(memory, entry.status)?,
                    };
                    output.ensure(
                        len.checked_add(programs.count as usize)
                            .ok_or("raid facility row count overflow")?,
                    )?;
                    for ordinal in 0..programs.count {
                        if let Some(out) = output.get_mut(len) {
                            let pointer = programs
                                .element(ordinal, 8)
                                .and_then(|at| read::<u64>(memory, at))
                                .and_then(|pointer| usize::try_from(pointer).ok())
                                .ok_or("raid facility pointer unreadable")?;
                            *out = row(memory, base, pointer, country.id, ordinal)?;
                            let owner = countries.resolve(out.owner)?;
                            if let Some(token) = out.active_project {
                                let owner_status =
                                    status::from_country(memory, base, owner, &countries)?;
                                if let Some((definition, project_owner)) =
                                    crate::nproject_cproject_pool::active_definition(
                                        memory,
                                        base,
                                        owner_status,
                                        token,
                                    )?
                                {
                                    if countries.resolve(project_owner)?.pointer != owner.pointer {
                                        return Err("active project owner differs from pool owner");
                                    }
                                    out.project_definition = Some(definition);
                                }
                            }
                        }
                        len = len.checked_add(1).ok_or("raid facility count overflow")?;
                    }
                }
                if let Some(err) = status_err {
                    return Err(err);
                }
            }
            if let Some(err) = batch_err {
                return Err(err);
            }
        }
        if !found {
            return Err("raid facility country roster contains no countries");
        }
        Ok(if len > output.len() {
            Outcome::Truncated {
                len: output.len(),
                unread_rows: u32::try_from(len - output.len())
                    .map_err(|_| "raid facility count exceeds u32")?,
            }
        } else {
            Outcome::Rows { len }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}
