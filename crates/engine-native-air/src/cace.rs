
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    msvc_string,
    read,
    read_slice,
    walk::Outcome,
};
use engine_native::ccountry;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x0285_be00);
pub const REFERENCE: usize = 0x08;
pub const ID: usize = 0x0c;
pub const AIRCRAFT_TYPE_MASK: usize = 0x18;
pub const MODIFIERS: usize = 0x30;
pub const OWNER_COUNTRY: usize = 0xe0;
pub const ASSIGNED_WING_REFERENCE: usize = 0xe8;
pub const NAME: usize = 0xf0;
pub const SURNAME: usize = 0x110;
pub const CALLSIGN: usize = 0x130;
pub const PORTRAIT_GENDER: usize = 0x150;
pub const GUI_MALE_PORTRAIT_POOLS: usize = 0xd78;
pub const GUI_FEMALE_PORTRAIT_POOLS: usize = 0xd90;
pub const ALIVE: usize = 0x158;
pub const KILL_TYPE: usize = 0x15c;
pub const KILLER_ACE_REFERENCE: usize = 0x160;
pub const KILLER_COUNTRY: usize = 0x168;
pub const HANDLED: usize = 0x16c;
pub const TYPE_DEFINITION: usize = 0x170;
pub const TYPE_NAME: usize = 0x08;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    pub start: usize,
    pub len: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Death {
    pub killer_ace: u64,
    pub killer_country: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Presentation {
    pub gender: u8,
    pub pool_index: i32,
    pub definition: Option<TextRange>,
    pub portrait: Option<Portrait>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Portrait {
    pub cached: Option<TextRange>,
    pub culture: Option<TextRange>,
    pub fallback: Option<TextRange>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u64,
    pub country: u32,
    pub ordinal: u32,
    pub aircraft_type_mask: u32,
    pub assigned_wing: u64,
    pub alive: u8,
    pub handled: u8,
    pub kill_type: u32,
    pub death: Option<Death>,
    pub name: TextRange,
    pub surname: TextRange,
    pub callsign: TextRange,
    pub presentation: Option<Presentation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameWalk {
    pub outcome: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> NameWalk {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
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
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut names: engine_native_memory::walk::Buffer<'_, u8>,
) -> NameWalk {
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut found_country = false;
        let mut len = 0_usize;
        let mut bytes_len = 0_usize;
        let mut required_bytes = 0_usize;
        let mut unread_rows = 0_u32;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            found_country = true;
            let roster = country
                .pointer
                .checked_add(ccountry::ACES)
                .and_then(|p| Array::read(memory, p, 8))
                .ok_or("ace roster unreadable or invalid")?;
            output.ensure(
                len.checked_add(roster.count as usize)
                    .ok_or("ace row count overflow")?,
            )?;
            for ordinal in 0..roster.count {
                let pointer = roster
                    .element(ordinal, 8)
                    .and_then(|p| read::<u64>(memory, p))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
                    .ok_or("ace roster pointer unreadable or null")?;
                let mut headers = [0_u8; 96];
                let mut row = read_row(memory, base, country, pointer, ordinal, &mut headers)?;
                let strings = [
                    literal(&headers[..32], pointer.checked_add(NAME))?,
                    literal(&headers[32..64], pointer.checked_add(SURNAME))?,
                    literal(&headers[64..], pointer.checked_add(CALLSIGN))?,
                ];
                let mut presentation = presentation(memory, base, country, pointer).ok();
                let row_bytes = strings.iter().try_fold(0_usize, |sum, string| {
                    sum.checked_add(string.len)
                        .ok_or("ace name byte count overflow")
                })?;
                let extra_bytes = if let Some((_, names)) = &presentation {
                    names
                        .iter()
                        .flatten()
                        .try_fold(0_usize, |sum, name| sum.checked_add(name.len))
                        .ok_or("ace name byte count overflow")?
                } else {
                    0
                };
                let total_bytes = row_bytes
                    .checked_add(extra_bytes)
                    .ok_or("ace name byte count overflow")?;
                required_bytes = required_bytes
                    .checked_add(total_bytes)
                    .ok_or("ace name byte count overflow")?;
                names.ensure(required_bytes)?;
                if len == output.len() || row_bytes > names.len() - bytes_len {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("ace unread row count overflow")?;
                    continue;
                }
                for (index, (string, range)) in strings
                    .iter()
                    .zip([&mut row.name, &mut row.surname, &mut row.callsign])
                    .enumerate()
                {
                    let end = bytes_len + string.len;
                    if string.inline {
                        names[bytes_len..end]
                            .copy_from_slice(&headers[index * 32..index * 32 + string.len]);
                    } else if read::<u8>(memory, string.source + string.len) != Some(0)
                        || !read_slice(memory, string.source, &mut names[bytes_len..end])
                    {
                        return Err("ace name bytes or terminator unreadable or invalid");
                    }
                    *range = TextRange {
                        start: bytes_len,
                        len: string.len,
                    };
                    bytes_len = end;
                }
                if extra_bytes <= names.len() - bytes_len
                    && let Some((mut fields, extra_names)) = presentation.take()
                {
                    let mut ranges = [None; 4];
                    let mut complete = true;
                    for (index, source) in extra_names.into_iter().enumerate() {
                        let Some(source) = source else {
                            continue;
                        };
                        let end = bytes_len + source.len;
                        if source.copy(memory, &mut names[bytes_len..end]).is_err() {
                            if index == 3 {
                                continue;
                            }
                            complete = false;
                            break;
                        }
                        ranges[index] = Some(TextRange {
                            start: bytes_len,
                            len: source.len,
                        });
                        bytes_len = end;
                    }
                    if complete {
                        fields.definition = ranges[0];
                        if let Some(portrait) = &mut fields.portrait {
                            portrait.cached = ranges[1];
                            portrait.culture = ranges[2];
                            portrait.fallback = ranges[3];
                        }
                        row.presentation = Some(fields);
                    }
                }
                output[len] = row;
                len += 1;
            }
        }
        if !found_country {
            return Err("country table has no readable countries");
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
    result.unwrap_or_else(|reason| NameWalk {
        outcome: Outcome::Unavailable { reason },
        bytes_len: 0,
        required_bytes: 0,
    })
}

fn presentation(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
    pointer: usize,
) -> Result<(Presentation, [Option<msvc_string::Descriptor>; 4]), &'static str> {
    let at = |offset| {
        pointer
            .checked_add(offset)
            .ok_or("ace presentation address overflow")
    };
    let mut portrait = [0; 8];
    let mut selected = [0; 8];
    if memory.copy_scattered(
        [at(PORTRAIT_GENDER)?, at(TYPE_DEFINITION)?],
        &mut [&mut portrait, &mut selected],
    ) != 2
    {
        return Err("ace presentation operands unreadable");
    }
    let pointer = usize::try_from(u64::from_le_bytes(selected))
        .map_err(|_| "ace definition pointer overflow")?;
    let definition = if pointer == 0 {
        None
    } else {
        Some(msvc_string::Descriptor::read(
            memory,
            pointer
                .checked_add(TYPE_NAME)
                .ok_or("ace definition name address overflow")?,
        )?)
    };
    let gender = portrait[0];
    let pool_index = i32::from_le_bytes(portrait[4..].try_into().unwrap());
    let sources = portrait_sources(memory, base, country, gender, pool_index).ok();
    let (portrait, extra) = match sources {
        Some(names) => (Some(Portrait::default()), names),
        None => (None, [None, None, None]),
    };
    let [cached, culture, fallback] = extra;
    Ok((
        Presentation {
            gender,
            pool_index,
            definition: None,
            portrait,
        },
        [definition, cached, culture, fallback],
    ))
}

pub fn portrait_sources(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
    gender: u8,
    index: i32,
) -> Result<[Option<msvc_string::Descriptor>; 3], &'static str> {
    let gui = read::<u64>(
        memory,
        engine_sites::at(base, engine_native_politics::cgui::SINGLETON_RVA)
            .ok_or("ace GUI singleton address overflow")?,
    )
    .and_then(|p| usize::try_from(p).ok())
    .filter(|p| *p != 0)
    .ok_or("ace GUI not available")?;
    if read::<u64>(memory, gui)
        != engine_sites::at(base, engine_native_politics::cgame_gui::VTABLE_RVA).map(|p| p as u64)
    {
        return Err("ace GUI identity mismatch");
    }
    let offset = if gender == 0 {
        GUI_MALE_PORTRAIT_POOLS
    } else {
        GUI_FEMALE_PORTRAIT_POOLS
    };
    let countries = Array::read(
        memory,
        gui.checked_add(offset).ok_or("ace pool address overflow")?,
        engine_native_memory::cpdx_array::STRIDE,
    )
    .ok_or("ace country pools unreadable or invalid")?;
    let pool_at = countries
        .element(country.canonical_slot, engine_native_memory::cpdx_array::STRIDE)
        .ok_or("ace country outside portrait pools")?;
    let pool = Array::read(memory, pool_at, msvc_string::STRIDE)
        .ok_or("ace country portrait pool unreadable or invalid")?;
    let selected = |pool: Array| -> Result<Option<msvc_string::Descriptor>, &'static str> {
        if pool.count == 0 {
            return Ok(None);
        }
        let count = i32::try_from(pool.count).map_err(|_| "ace portrait pool count overflow")?;
        let ordinal = index % count;
        let ordinal = u32::try_from(ordinal)
            .map_err(|_| "ace portrait index has negative native remainder")?;
        Ok(Some(msvc_string::Descriptor::read(
            memory,
            pool.element(ordinal, msvc_string::STRIDE)
                .ok_or("ace selected portrait address overflow")?,
        )?))
    };
    if pool.count != 0 {
        return Ok([selected(pool)?, None, None]);
    }
    let culture = msvc_string::Descriptor::read(
        memory,
        country
            .pointer
            .checked_add(ccountry::GRAPHICAL_CULTURE_2D)
            .ok_or("ace culture address overflow")?,
    )?;
    let fallback = countries
        .element(0, engine_native_memory::cpdx_array::STRIDE)
        .and_then(|p| Array::read(memory, p, msvc_string::STRIDE))
        .and_then(|pool| selected(pool).ok().flatten());
    Ok([None, Some(culture), fallback])
}

fn read_row(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
    pointer: usize,
    ordinal: u32,
    headers: &mut [u8; 96],
) -> Result<Row, &'static str> {
    let at = |offset| pointer.checked_add(offset).ok_or("ace address overflow");
    let mut identity = [0_u8; 16];
    let mut mask = [0_u8; 4];
    let mut owner_wing = [0_u8; 16];
    let mut alive = [0_u8; 1];
    let mut kill_type = [0_u8; 4];
    let mut handled = [0_u8; 1];
    let copied = memory.copy_scattered(
        [
            pointer,
            at(AIRCRAFT_TYPE_MASK)?,
            at(OWNER_COUNTRY)?,
            at(NAME)?,
            at(ALIVE)?,
            at(KILL_TYPE)?,
            at(HANDLED)?,
        ],
        &mut [
            &mut identity,
            &mut mask,
            &mut owner_wing,
            headers,
            &mut alive,
            &mut kill_type,
            &mut handled,
        ],
    );
    if copied == 0
        || le64(&identity, 0)
            != engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")? as u64
    {
        return Err("ace vtable unreadable or mismatch");
    }
    let id = le64(&identity, REFERENCE);
    if id == 0 {
        return Err("non-null ace has null reference");
    }
    if copied < 7 {
        return Err("ace fields unreadable");
    }
    if le64(&owner_wing, 0) != country.pointer as u64 {
        return Err("ace owner differs from roster country");
    }
    if alive[0] > 1 || handled[0] > 1 {
        return Err("ace alive or handled flag invalid");
    }
    let death = if alive[0] == 0 {
        let fields = read::<[u8; 12]>(memory, at(KILLER_ACE_REFERENCE)?)
            .ok_or("dead ace killer fields unreadable")?;
        Some(Death {
            killer_ace: le64(&fields, 0),
            killer_country: le32(&fields, 8),
        })
    } else {
        None
    };
    Ok(Row {
        id,
        country: country.id,
        ordinal,
        aircraft_type_mask: u32::from_le_bytes(mask),
        assigned_wing: le64(&owner_wing, 8),
        alive: alive[0],
        handled: handled[0],
        kill_type: u32::from_le_bytes(kill_type),
        death,
        ..Row::default()
    })
}

struct Literal {
    source: usize,
    len: usize,
    inline: bool,
}

fn literal(header: &[u8], address: Option<usize>) -> Result<Literal, &'static str> {
    let address = address.ok_or("ace name address overflow")?;
    let len = le64(header, msvc_string::LENGTH);
    let capacity = le64(header, msvc_string::CAPACITY);
    if len > capacity || capacity < msvc_string::INLINE_CAPACITY {
        return Err("ace name header invalid");
    }
    let len = usize::try_from(len).map_err(|_| "ace name length overflow")?;
    let inline = capacity == msvc_string::INLINE_CAPACITY;
    let source = if inline {
        if header[len] != 0 {
            return Err("ace inline name terminator invalid");
        }
        address
    } else {
        usize::try_from(le64(header, msvc_string::DATA))
            .ok()
            .filter(|&p| p != 0)
            .ok_or("ace name pointer null or overflow")?
    };
    source.checked_add(len).ok_or("ace name address overflow")?;
    Ok(Literal {
        source,
        len,
        inline,
    })
}

fn le64(bytes: &[u8], start: usize) -> u64 {
    u64::from_le_bytes(std::array::from_fn(|i| bytes[start + i]))
}

fn le32(bytes: &[u8], start: usize) -> u32 {
    u32::from_le_bytes(std::array::from_fn(|i| bytes[start + i]))
}
