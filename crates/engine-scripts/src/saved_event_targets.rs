use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    read,
    read_slice,
    walk::{Buffer, Outcome},
};
use engine_native_parts::creference_registry;
use engine_sites::Rva;

pub const REGISTRY: usize = 0x6c0;
pub const NAMES_RVA: Rva = Rva(0x033e_b2b0);
pub const STRIDE: usize = 0x70;
pub const VTABLE_RVA: Rva = Rva(0x0279_f280);
pub const IN_GAME: usize = 0xa39;
pub const REFERENCES: [usize; 9] = [0x10, 0x18, 0x30, 0x38, 0x40, 0x48, 0x50, 0x58, 0x60];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub ordinal: u32,
    pub name_start: usize,
    pub name_len: usize,
    pub state: i32,
    pub country: i32,
    pub character: u32,
    pub live: u16,
    pub character_leader: Option<u64>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Demand {
    pub rows: usize,
    pub bytes: usize,
}
impl Demand {
    pub fn raise(&mut self, demand: Self) {
        *self = self.max(demand);
    }
    pub fn max(self, other: Self) -> Self {
        Self {
            rows: self.rows.max(other.rows),
            bytes: self.bytes.max(other.bytes),
        }
    }
}
pub struct Walk {
    pub outcome: Outcome,
    pub bytes: usize,
    pub required: Demand,
}

fn header(
    memory: &impl Memory,
    at: usize,
    stride: usize,
) -> Result<([u8; 16], Array), &'static str> {
    let bytes = read::<[u8; 16]>(memory, at).ok_or("saved event target header unreadable")?;
    let array = Array::from_header(bytes, stride).ok_or("saved event target header invalid")?;
    Ok((bytes, array))
}
fn name_header(memory: &impl Memory, names: Array, id: u16) -> Result<[u8; 32], &'static str> {
    let at = names
        .element(u32::from(id), 32)
        .ok_or("saved event target name index outside registry")?;
    let text = read::<[u8; 32]>(memory, at).ok_or("saved event target name header unreadable")?;
    let len = u64::from_le_bytes(text[16..24].try_into().unwrap());
    let cap = u64::from_le_bytes(text[24..32].try_into().unwrap());
    if cap < 15 || len > cap {
        return Err("saved event target name header invalid");
    }
    Ok(text)
}
pub fn demand(memory: &impl Memory, base: usize, state: usize) -> Option<Demand> {
    let result = count(memory, base, state);
    (!matches!(result.outcome, Outcome::Unavailable { .. })).then_some(result.required)
}
pub fn count(memory: &impl Memory, base: usize, state: usize) -> Walk {
    walk_buffer(memory, base, state, Buffer::Count, Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    state: usize,
    output: &mut Vec<Row>,
    text: &mut Vec<u8>,
) -> Walk {
    walk_buffer(
        memory,
        base,
        state,
        Buffer::Growing(output),
        Buffer::Growing(text),
    )
}

fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    state: usize,
    mut output: Buffer<'_, Row>,
    mut text: Buffer<'_, u8>,
) -> Walk {
    let mut len = 0usize;
    let mut used = 0usize;
    let mut required = Demand::default();
    let run = (|| -> Result<Outcome, &'static str> {
        let initialized = read::<u8>(
            memory,
            state
                .checked_add(IN_GAME)
                .ok_or("saved event target state overflow")?,
        )
        .ok_or("saved event target initialization flag unreadable")?;
        if initialized == 0 {
            return Err(
                "saved event targets outside initialized game: native THIS fallback not recorded",
            );
        }
        let registry_at = state
            .checked_add(REGISTRY)
            .ok_or("saved event target state overflow")?;
        let names_at =
            engine_sites::at(base, NAMES_RVA).ok_or("saved event target names overflow")?;
        let (rh, registry) = header(memory, registry_at, STRIDE)?;
        let (nh, names) = header(memory, names_at, 32)?;
        required.rows = registry.count as usize;
        if registry.count != 0 && names.count as usize > usize::from(u16::MAX) + 1 {
            return Err(
                "saved event target intern IDs have wrapped: name aliases are not recorded",
            );
        }
        output.ensure(required.rows)?;
        let expected_vtable =
            engine_sites::at(base, VTABLE_RVA).ok_or("saved event target vtable overflow")? as u64;
        let mut resolver = creference_registry::ScopedResolver::new(base);
        const CHUNK: usize = 64;
        let mut chunk_buf = [0_u8; CHUNK * STRIDE];
        let mut chunk_start = u32::MAX;
        let mut chunk_len = 0_u32;
        for i in 0..registry.count {
            if chunk_start == u32::MAX || i >= chunk_start + chunk_len {
                let take = ((registry.count - i) as usize).min(CHUNK);
                let addr = registry
                    .element(i, STRIDE)
                    .ok_or("saved event target record overflow")?;
                if read_slice(memory, addr, &mut chunk_buf[..take * STRIDE]) {
                    chunk_start = i;
                    chunk_len = take as u32;
                } else {
                    chunk_start = u32::MAX;
                    chunk_len = 0;
                }
            }
            let raw: [u8; 0x6a] = if chunk_start != u32::MAX && i < chunk_start + chunk_len {
                let off = (i - chunk_start) as usize * STRIDE;
                chunk_buf[off..off + 0x6a].try_into().unwrap()
            } else {
                let at = registry
                    .element(i, STRIDE)
                    .ok_or("saved event target record overflow")?;
                read::<[u8; 0x6a]>(memory, at).ok_or("saved event target record unreadable")?
            };
            let qword = |offset| u64::from_le_bytes(raw[offset..offset + 8].try_into().unwrap());
            if qword(0) != expected_vtable {
                return Err("saved event target vtable mismatch");
            }
            let id = u16::from_le_bytes(raw[0x68..0x6a].try_into().unwrap());
            let name = name_header(memory, names, id)?;
            let name_len = usize::try_from(u64::from_le_bytes(name[16..24].try_into().unwrap()))
                .map_err(|_| "saved event target name length overflow")?;
            required.bytes = required
                .bytes
                .checked_add(name_len)
                .ok_or("saved event target name arena overflow")?;
            text.ensure(
                used.checked_add(name_len)
                    .ok_or("saved event target name arena overflow")?,
            )?;
            if len == output.len()
                || used
                    .checked_add(name_len)
                    .is_none_or(|end| end > text.len())
            {
                continue;
            }
            let cap = u64::from_le_bytes(name[24..32].try_into().unwrap());
            if cap == 15 {
                if name.get(name_len) != Some(&0) {
                    return Err("saved event target name terminator invalid");
                }
                text[used..used + name_len].copy_from_slice(&name[..name_len]);
            } else {
                let ptr = usize::try_from(u64::from_le_bytes(name[..8].try_into().unwrap()))
                    .ok()
                    .filter(|p| *p != 0)
                    .ok_or("saved event target name pointer invalid")?;
                if read::<u8>(
                    memory,
                    ptr.checked_add(name_len)
                        .ok_or("saved event target name overflow")?,
                ) != Some(0)
                {
                    return Err("saved event target name terminator unreadable or invalid");
                }
                if !read_slice(memory, ptr, &mut text[used..used + name_len]) {
                    return Err("saved event target name bytes unreadable");
                }
            }
            let target_state = i32::from_le_bytes(raw[8..12].try_into().unwrap());
            let country = i32::from_le_bytes(raw[12..16].try_into().unwrap());
            let mut live = u16::from(qword(0x20) != 0) << 9 | u16::from(qword(0x28) != 0) << 10;
            live |= u16::from(id == 0) << 11;
            let mut character_leader = None;
            if target_state == 0 && country <= 0 {
                for (bit, handle) in REFERENCES.map(qword).into_iter().enumerate() {
                    if let Some(object) = resolver.resolve(memory, handle)? {
                        if bit == 3 && object == 0x10 {
                            continue;
                        }
                        live |= 1 << bit;
                        if bit == 0 {
                            let direct = read::<u64>(
                                memory,
                                object.checked_add(0xa8).ok_or("saved character overflow")?,
                            )
                            .ok_or("saved character leader unreadable")?
                                as usize;
                            let leader = if direct != 0 {
                                Some(direct)
                            } else {
                                let operative = read::<u64>(
                                    memory,
                                    object.checked_add(0xc8).ok_or("saved character overflow")?,
                                )
                                .ok_or("saved character operative unreadable")?;
                                resolver.resolve(memory, operative)?
                            };
                            if let Some(leader) = leader {
                                character_leader = Some(
                                    read::<u64>(
                                        memory,
                                        leader.checked_add(8).ok_or("saved leader overflow")?,
                                    )
                                    .ok_or("saved leader reference unreadable")?,
                                );
                            }
                        }
                    }
                }
            }
            output[len] = Row {
                ordinal: i,
                name_start: used,
                name_len,
                state: target_state,
                country,
                character: (qword(0x10) >> 32) as u32,
                live,
                character_leader,
            };
            len += 1;
            used += name_len;
        }
        if read::<[u8; 16]>(memory, registry_at) != Some(rh)
            || read::<[u8; 16]>(memory, names_at) != Some(nh)
        {
            return Err("saved event target registry changed during read");
        }
        Ok(if len == required.rows {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: (required.rows - len) as u32,
            }
        })
    })();
    Walk {
        outcome: run.unwrap_or_else(|reason| Outcome::Unavailable { reason }),
        bytes: used,
        required,
    }
}
