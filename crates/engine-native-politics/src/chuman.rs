use engine_native_parts::chuman_layout::{VTABLE_RVA, STRIDE, COUNTRY_TAG};

use engine_sites::Rva;
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    msvc_string::{self, Descriptor},
    read,
    read_slice,
    walk::Outcome,
};
use engine_native::{ccountry, cgame_state};

pub const CONSTRUCTOR_RVA: Rva = Rva(0x00c1_0190);
pub const PLATFORM_USER: usize = 0x20;
pub const NAME: usize = 0x40;
pub const DATE: usize = 0x78;
pub const FLAGS: usize = 0x94;
pub const PLAYER_KEY: usize = 0x98;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub ordinal: u32,
    pub id: i32,
    pub country: u32,
    pub flags: u8,
    pub name_start: usize,
    pub name_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameWalk {
    pub outcome: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ControllerRow {
    pub country: u32,
    pub count: i8,
}

pub fn name_is_account(memory: &impl Memory, pointer: usize) -> Result<bool, &'static str> {
    let at = |offset| pointer.checked_add(offset).ok_or("player address overflow");
    let name = Descriptor::read(memory, at(NAME)?).map_err(|_| "player name unreadable")?;
    let account = Descriptor::read(memory, at(PLATFORM_USER)?).map_err(|_| "player account name unreadable")?;
    name.same_text(&account, memory).map_err(|_| "player account name unreadable")
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    names: &mut Vec<u8>,
) -> NameWalk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(names),
        &mut |_, pointer| name_is_account(memory, pointer),
    )
}

pub fn walk_decided(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    names: &mut Vec<u8>,
    unset: &[bool],
) -> NameWalk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(names),
        &mut |index, _| unset.get(index as usize).copied().ok_or("player account name unreadable"),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut names: engine_native_memory::walk::Buffer<'_, u8>,
    unset: &mut dyn FnMut(u32, usize) -> Result<bool, &'static str>,
) -> NameWalk {
    let result = (|| {
        let roster = game_state
            .checked_add(cgame_state::PLAYER_RECORDS)
            .and_then(|p| Array::read(memory, p, STRIDE))
            .ok_or("live player roster unreadable or invalid")?;
        let vtable = engine_sites::at(base, VTABLE_RVA)
            .ok_or("module address overflow")?;
        output.ensure(roster.count as usize)?;
        let mut len = 0_usize;
        let mut bytes_len = 0_usize;
        let mut required_bytes = 0_usize;
        let mut truncated = false;
        for index in 0..roster.count {
            let address = roster
                .element(index, STRIDE)
                .ok_or("player address overflow")?;
            let fields = Fields::read(memory, address, vtable)?;
            if output[..len].iter().any(|row| row.id == fields.id) {
                return Err("duplicate native player key");
            }
            for previous in len as u32..index {
                let previous_key = roster
                    .element(previous, STRIDE)
                    .and_then(|p| p.checked_add(PLAYER_KEY))
                    .and_then(|p| read::<i32>(memory, p))
                    .ok_or("player key unreadable")?;
                if previous_key == fields.id {
                    return Err("duplicate native player key");
                }
            }
            let name = Literal::read(memory, &fields.name)?;
            let unset = unset(index, address)?;
            let row_bytes = if unset { 0 } else { name.len };
            required_bytes = required_bytes
                .checked_add(row_bytes)
                .ok_or("player string byte count overflow")?;
            if !names.is_growing() {
                truncated |= row_bytes > names.len() - bytes_len;
            }
            truncated |= len == output.len();
            if truncated {
                continue;
            }
            let name_start = bytes_len;
            if !unset {
                name.copy_buffer(memory, &fields.name, &mut names, name_start)?;
            }
            output[len] = Row {
                ordinal: index,
                id: fields.id,
                country: fields.country,
                flags: fields.flags,
                name_start,
                name_len: row_bytes,
            };
            bytes_len += row_bytes;
            len += 1;
        }
        Ok(NameWalk {
            outcome: if truncated {
                Outcome::Truncated {
                    len,
                    unread_rows: roster.count - len as u32,
                }
            } else {
                Outcome::Rows { len }
            },
            bytes_len,
            required_bytes,
        })
    })();
    result.unwrap_or_else(|reason| NameWalk {
        outcome: Outcome::Unavailable { reason },
        bytes_len: 0,
        required_bytes: 0,
    })
}

pub fn count_controllers(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_controllers_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count)
}

pub fn walk_controllers(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<ControllerRow>,
) -> Outcome {
    walk_controllers_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_controllers_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, ControllerRow>,
) -> Outcome {
    let result = (|| {
        let counts = game_state
            .checked_add(cgame_state::HUMAN_STATUS)
            .and_then(|p| Array::read(memory, p, 1))
            .ok_or("human controller array unreadable or invalid")?;
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        output.ensure(countries.count() as usize)?;
        let mut len = 0_usize;
        let mut unread_rows = 0;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let count = counts
                .element(country.canonical_slot, 1)
                .and_then(|p| read::<i8>(memory, p))
                .ok_or("human controller count unreadable or outside array")?;
            if len == output.len() {
                unread_rows += 1;
                continue;
            }
            output[len] = ControllerRow {
                country: country.id,
                count,
            };
            len += 1;
        }
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

struct Fields {
    id: i32,
    country: u32,
    flags: u8,
    name: [u8; 32],
}

impl Fields {
    fn read(
        memory: &impl Memory,
        pointer: usize,
        expected_vtable: usize,
    ) -> Result<Self, &'static str> {
        let at = |offset| pointer.checked_add(offset).ok_or("player address overflow");
        let mut vtable = [0; 8];
        let mut key = [0; 4];
        let mut country = [0; 4];
        let mut flags = [0; 1];
        let mut name = [0; 32];
        let copied = memory.copy_scattered(
            [
                pointer,
                at(PLAYER_KEY)?,
                at(COUNTRY_TAG)?,
                at(FLAGS)?,
                at(NAME)?,
            ],
            &mut [
                &mut vtable,
                &mut key,
                &mut country,
                &mut flags,
                &mut name,
            ],
        );
        if copied == 0 || u64::from_le_bytes(vtable) != expected_vtable as u64 {
            return Err("player vtable unreadable or mismatch");
        }
        if copied < 2 {
            return Err("player key unreadable");
        }
        let id = i32::from_le_bytes(key);
        if id == -1 {
            return Err("live player has invalid native key -1");
        }
        if copied < 3 {
            return Err("player country unreadable");
        }
        if copied < 4 {
            return Err("player flags unreadable");
        }
        if copied < 5 {
            return Err("player name unreadable");
        }
        Ok(Self {
            id,
            country: u32::from_le_bytes(country),
            flags: flags[0],
            name,
        })
    }
}

struct Literal {
    source: Option<usize>,
    len: usize,
}

impl Literal {
    fn read(memory: &impl Memory, header: &[u8]) -> Result<Self, &'static str> {
        let len = u64::from_le_bytes(header[16..24].try_into().unwrap());
        let capacity = u64::from_le_bytes(header[24..32].try_into().unwrap());
        if len > capacity || capacity < msvc_string::INLINE_CAPACITY {
            return Err("player string header invalid");
        }
        let len = usize::try_from(len).map_err(|_| "player string length overflow")?;
        if capacity == msvc_string::INLINE_CAPACITY {
            if header[len] != 0 {
                return Err("player string terminator invalid");
            }
            return Ok(Self { source: None, len });
        }
        let source = usize::try_from(u64::from_le_bytes(header[..8].try_into().unwrap()))
            .ok()
            .filter(|&p| p != 0)
            .ok_or("player string pointer invalid")?;
        let terminator = source
            .checked_add(len)
            .ok_or("player string address overflow")?;
        if read::<u8>(memory, terminator) != Some(0) {
            return Err("player string terminator unreadable or invalid");
        }
        Ok(Self {
            source: Some(source),
            len,
        })
    }

    fn copy_buffer(
        &self,
        memory: &impl Memory,
        header: &[u8],
        output: &mut engine_native_memory::walk::Buffer<'_, u8>,
        start: usize,
    ) -> Result<(), &'static str> {
        if output.is_growing() {
            if let Some(source) = self.source {
                return match output {
                    engine_native_memory::walk::Buffer::Growing(bytes) => msvc_string::copy_growing(
                        memory,
                        source,
                        self.len,
                        bytes,
                        start,
                        "player string bytes unreadable",
                        "player string allocation failed",
                    ),
                    engine_native_memory::walk::Buffer::GrowingFrom(bytes, offset) => msvc_string::copy_growing(
                        memory,
                        source,
                        self.len,
                        bytes,
                        offset
                            .checked_add(start)
                            .ok_or("player string offset overflow")?,
                        "player string bytes unreadable",
                        "player string allocation failed",
                    ),
                    engine_native_memory::walk::Buffer::Count | engine_native_memory::walk::Buffer::Exact(_) => unreachable!(),
                };
            }
            output.ensure(
                start
                    .checked_add(self.len)
                    .ok_or("player string byte count overflow")?,
            )?;
        }
        self.copy(memory, header, &mut output[start..start + self.len])
    }

    fn copy(
        &self,
        memory: &impl Memory,
        header: &[u8],
        output: &mut [u8],
    ) -> Result<(), &'static str> {
        if let Some(source) = self.source {
            if !read_slice(memory, source, output) {
                return Err("player string bytes unreadable");
            }
        } else {
            output.copy_from_slice(&header[..self.len]);
        }
        Ok(())
    }
}
