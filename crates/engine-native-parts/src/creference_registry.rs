
use engine_sites::Rva;
pub const LOW_ROOTS_RVA: Rva = Rva(0x034f_fc00);
pub const MID_ROOT_RVA: Rva = Rva(0x034f_fbf8);
pub const HIGH_ROOT_RVA: Rva = Rva(0x034f_fbf0);
pub const LOW_ROOT_COUNT: u32 = 100;
pub const MID_TYPE_LIMIT: u32 = 0x1269;
pub const STATIC_EMPTY_RVA: Rva = Rva(0x0313_5f98);
pub const ENTRIES: usize = 0x08;
pub const COUNT: usize = 0x10;
pub const MASK: usize = 0x14;
#[cfg(feature = "layout-fixtures")]
pub const OVERFLOW_DISTANCE: usize = 0x18;
pub const SIZE: usize = 0x20;
pub const HASH_MULTIPLIER: u64 = 0x4963_1a45;
pub const MINIMUM_EXPONENT: u32 = 3;
pub const MAXIMUM_EXPONENT: u32 = 30;

pub fn resolve(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    handle: u64,
) -> Result<Option<usize>, &'static str> {
    if handle == 0 {
        return Ok(None);
    }
    let root = root_address(base, handle)?;
    let Some(header) = read_header(memory, base, root)? else {
        return Ok(None);
    };
    probe(memory, header, handle)
}

pub fn entry_count(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    kind: u32,
) -> Result<usize, &'static str> {
    let root = root_address(base, u64::from(kind))?;
    Ok(read_header(memory, base, root)?.map_or(0, |header| header.count as usize))
}

#[derive(Clone, Copy, Debug)]
pub struct Header {
    entries: usize,
    count: u32,
    mask: u32,
    overflow: u32,
    terminal: u32,
}

pub struct ScopedResolver {
    base: usize,
    headers: [Option<Result<Option<Header>, &'static str>>; LOW_ROOT_COUNT as usize + 2],
}

impl ScopedResolver {
    pub fn new(base: usize) -> Self {
        Self {
            base,
            headers: [None; LOW_ROOT_COUNT as usize + 2],
        }
    }

    pub fn resolve(
        &mut self,
        memory: &impl engine_native_memory::Memory,
        handle: u64,
    ) -> Result<Option<usize>, &'static str> {
        if handle == 0 {
            return Ok(None);
        }
        let kind = handle as u32;
        let slot = if kind < LOW_ROOT_COUNT {
            kind as usize
        } else if kind < MID_TYPE_LIMIT {
            LOW_ROOT_COUNT as usize
        } else {
            LOW_ROOT_COUNT as usize + 1
        };
        let observed = *self.headers[slot].get_or_insert_with(|| {
            root_address(self.base, handle).and_then(|root| read_header(memory, self.base, root))
        });
        match observed? {
            Some(header) => probe(memory, header, handle),
            None => Ok(None),
        }
    }

    pub fn first_cell(
        &mut self,
        memory: &impl engine_native_memory::Memory,
        handle: u64,
    ) -> Result<Option<(Header, usize)>, &'static str> {
        if handle == 0 {
            return Ok(None);
        }
        let kind = handle as u32;
        let slot = if kind < LOW_ROOT_COUNT {
            kind as usize
        } else if kind < MID_TYPE_LIMIT {
            LOW_ROOT_COUNT as usize
        } else {
            LOW_ROOT_COUNT as usize + 1
        };
        let observed = *self.headers[slot].get_or_insert_with(|| {
            root_address(self.base, handle).and_then(|root| read_header(memory, self.base, root))
        });
        let Some(header) = observed? else {
            return Ok(None);
        };
        Ok(first_cell(header, handle)?.map(|cell| (header, cell)))
    }

    pub fn resolve_gathered(
        &self,
        memory: &impl engine_native_memory::Memory,
        header: Header,
        handle: u64,
        first: [u8; 24],
    ) -> Result<Option<usize>, &'static str> {
        probe_with(memory, header, handle, Some(first))
    }
}

#[inline(always)]
fn root_slot(handle: u64) -> u32 {
    let kind = handle as u32;
    if kind < LOW_ROOT_COUNT {
        kind
    } else if kind < MID_TYPE_LIMIT {
        LOW_ROOT_COUNT
    } else {
        LOW_ROOT_COUNT + 1
    }
}

#[inline(always)]
fn located_tag() -> usize {
    engine_sites::located().map_or(0, |located| std::ptr::from_ref(located) as usize)
}

#[derive(Default)]
pub struct HeaderResolver {
    headers: [Option<(usize, usize, u32, Header)>; 4],
    next: usize,
}

impl HeaderResolver {
    pub fn clear(&mut self) {
        self.headers = [None; 4];
        self.next = 0;
    }

    pub fn holds(&self, base: usize, handle: u64) -> bool {
        if handle == 0 {
            return false;
        }
        let located = located_tag();
        if located != 0 {
            let slot = root_slot(handle);
            return self
                .headers
                .iter()
                .flatten()
                .any(|&(tag, cached_base, cached_slot, _)| {
                    tag == located && cached_base == base && cached_slot == slot
                });
        }
        root_address(base, handle).is_ok_and(|root| {
            self.headers
                .iter()
                .flatten()
                .any(|&(tag, key, _, _)| tag == 0 && key == root)
        })
    }

    pub fn first_cell(
        &mut self,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        handle: u64,
    ) -> Result<Option<(Header, usize, bool)>, &'static str> {
        if handle == 0 {
            return Ok(None);
        }
        let located = located_tag();
        let (header, taken) = if located != 0 {
            let slot = root_slot(handle);
            if let Some(&(_, _, _, header)) = self
                .headers
                .iter()
                .flatten()
                .find(|&&(tag, cached_base, cached_slot, _)| {
                    tag == located && cached_base == base && cached_slot == slot
                })
            {
                (header, true)
            } else {
                let root = root_address(base, handle)?;
                let Some(header) = read_header(memory, base, root)? else {
                    return Ok(None);
                };
                self.headers[self.next] = Some((located, base, slot, header));
                self.next = (self.next + 1) % self.headers.len();
                (header, false)
            }
        } else {
            let root = root_address(base, handle)?;
            if let Some(&(_, _, _, header)) = self
                .headers
                .iter()
                .flatten()
                .find(|&&(tag, key, _, _)| tag == 0 && key == root)
            {
                (header, true)
            } else {
                let Some(header) = read_header(memory, base, root)? else {
                    return Ok(None);
                };
                self.headers[self.next] = Some((0, root, 0, header));
                self.next = (self.next + 1) % self.headers.len();
                (header, false)
            }
        };
        Ok(first_cell(header, handle)?.map(|cell| (header, cell, taken)))
    }

    pub fn resolve_gathered(
        &self,
        memory: &impl engine_native_memory::Memory,
        header: Header,
        handle: u64,
        first: [u8; 24],
    ) -> Result<Option<usize>, &'static str> {
        probe_with(memory, header, handle, Some(first))
    }

    pub fn resolve(
        &mut self,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        handle: u64,
    ) -> Result<Option<usize>, &'static str> {
        if handle == 0 {
            return Ok(None);
        }
        let located = located_tag();
        let header = if located != 0 {
            let slot = root_slot(handle);
            if let Some(&(_, _, _, header)) = self
                .headers
                .iter()
                .flatten()
                .find(|&&(tag, cached_base, cached_slot, _)| {
                    tag == located && cached_base == base && cached_slot == slot
                })
            {
                header
            } else {
                let root = root_address(base, handle)?;
                let Some(header) = read_header(memory, base, root)? else {
                    return Ok(None);
                };
                self.headers[self.next] = Some((located, base, slot, header));
                self.next = (self.next + 1) % self.headers.len();
                header
            }
        } else {
            let root = root_address(base, handle)?;
            if let Some(&(_, _, _, header)) = self
                .headers
                .iter()
                .flatten()
                .find(|&&(tag, key, _, _)| tag == 0 && key == root)
            {
                header
            } else {
                let Some(header) = read_header(memory, base, root)? else {
                    return Ok(None);
                };
                self.headers[self.next] = Some((0, root, 0, header));
                self.next = (self.next + 1) % self.headers.len();
                header
            }
        };
        probe(memory, header, handle)
    }
}

fn root_address(base: usize, handle: u64) -> Result<usize, &'static str> {
    let kind = handle as u32;
    let root = if kind < LOW_ROOT_COUNT {
        engine_sites::at(base, LOW_ROOTS_RVA).and_then(|roots| roots.checked_add(kind as usize * 8))
    } else if kind < MID_TYPE_LIMIT {
        engine_sites::at(base, MID_ROOT_RVA)
    } else {
        engine_sites::at(base, HIGH_ROOT_RVA)
    };
    root.ok_or("reference root overflow")
}

fn read_header(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    root: usize,
) -> Result<Option<Header>, &'static str> {
    use engine_native_memory::read;
    use crate::reference_bucket as bucket;
    let table = read::<u64>(memory, root).ok_or("reference root unreadable")? as usize;
    if table == 0 {
        return Ok(None);
    }
    let at = table
        .checked_add(ENTRIES)
        .ok_or("reference header overflow")?;
    let header = read::<[u8; 17]>(memory, at).ok_or("reference header unreadable")?;
    let entries = u64::from_le_bytes(header[..8].try_into().unwrap()) as usize;
    let count = u32::from_le_bytes(header[8..12].try_into().unwrap());
    let mask = u32::from_le_bytes(header[12..16].try_into().unwrap());
    let overflow = u32::from(header[16]);
    let capacity = mask.checked_add(1).ok_or("reference mask overflow")?;
    if entries == 0
        || !capacity.is_power_of_two()
        || capacity > 1 << MAXIMUM_EXPONENT
        || overflow == 255
    {
        return Err("reference header invalid");
    }
    let static_empty =
        engine_sites::at(base, STATIC_EMPTY_RVA).ok_or("reference static empty overflow")?;
    let exponent = capacity.trailing_zeros();
    if count > capacity
        || if capacity == 1 {
            entries != static_empty || count != 0 || overflow != 0
        } else {
            entries == static_empty
                || !(MINIMUM_EXPONENT..=MAXIMUM_EXPONENT).contains(&exponent)
                || overflow != exponent + 2
        }
    {
        return Err("reference header invalid");
    }
    let terminal = capacity
        .checked_add(overflow)
        .ok_or("reference terminal overflow")?;
    let cell = |index: u32| {
        entries
            .checked_add(index as usize * bucket::STRIDE)
            .ok_or("reference bucket overflow")
    };
    if read::<u8>(
        memory,
        cell(terminal)?
            .checked_add(bucket::DISTANCE)
            .ok_or("reference sentinel overflow")?,
    ) != Some(255)
        || count > terminal
    {
        return Err("reference sentinel or count invalid");
    }
    Ok(Some(Header {
        entries,
        count,
        mask,
        overflow,
        terminal,
    }))
}

fn probe(
    memory: &impl engine_native_memory::Memory,
    header: Header,
    handle: u64,
) -> Result<Option<usize>, &'static str> {
    probe_with(memory, header, handle, None)
}

fn first_index(header: Header, handle: u64) -> u32 {
    let hash = handle.rotate_left(32).wrapping_mul(HASH_MULTIPLIER);
    ((hash >> 32) as u32 ^ hash as u32) & header.mask
}

fn first_cell(header: Header, handle: u64) -> Result<Option<usize>, &'static str> {
    let index = first_index(header, handle);
    if index == header.terminal {
        return Ok(None);
    }
    if index > header.terminal {
        return Err("reference probe past sentinel");
    }
    header
        .entries
        .checked_add(index as usize * crate::reference_bucket::STRIDE)
        .map(Some)
        .ok_or("reference bucket overflow")
}

fn probe_with(
    memory: &impl engine_native_memory::Memory,
    header: Header,
    handle: u64,
    gathered: Option<[u8; 24]>,
) -> Result<Option<usize>, &'static str> {
    use engine_native_memory::read;
    use crate::reference_bucket as bucket;
    let Header {
        entries,
        overflow,
        terminal,
        ..
    } = header;
    let cell = |index: u32| {
        entries
            .checked_add(index as usize * bucket::STRIDE)
            .ok_or("reference bucket overflow")
    };
    let first = first_index(header, handle);
    let mut found = None;
    for distance in 1..=255_u32 {
        let index = first + distance - 1;
        if index == terminal {
            break;
        }
        if index > terminal {
            return Err("reference probe past sentinel");
        }
        let bytes = match gathered {
            Some(bytes) if distance == 1 => bytes,
            _ => read::<[u8; 24]>(memory, cell(index)?).ok_or("reference bucket unreadable")?,
        };
        let stored_distance = u32::from(bytes[bucket::DISTANCE]);
        if stored_distance == 255 {
            return Err("reference early sentinel");
        }
        if stored_distance > overflow + 1 {
            return Err("reference bucket distance invalid");
        }
        if stored_distance < distance {
            break;
        }
        if u64::from_le_bytes(bytes[8..16].try_into().unwrap()) == handle {
            let pointer = u64::from_le_bytes(bytes[16..].try_into().unwrap()) as usize;
            found = (pointer != 0).then_some(pointer);
            break;
        }
    }
    Ok(found)
}
pub const INVALID_REFERENCE_RVA: Rva = Rva(0x033e_b2a0);

