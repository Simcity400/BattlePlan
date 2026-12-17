
use engine_native_memory::{Memory, cpdx_array::Array, read};
use crate::{nproject_cprogram_status, nproject_cproject};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02a4_0e38);
pub const PROJECTS: usize = 0x10;
pub const CAPACITY: usize = 0x18;
pub const COUNT: usize = 0x1c;
const INDEX: usize = 0x30;

pub fn active_definition(
    memory: &impl Memory,
    base: usize,
    status: usize,
    token: u32,
) -> Result<Option<(u32, u32)>, &'static str> {
    let Some(pointer) = active_pointer(memory, base, status, token)? else {
        return Ok(None);
    };
    let pair = pointer
        .checked_add(nproject_cproject::DEFINITION_HANDLE)
        .and_then(|at| read::<[u8; 8]>(memory, at))
        .ok_or("active project definition unreadable")?;
    Ok(Some((
        u32::from_le_bytes(pair[..4].try_into().unwrap()),
        u32::from_le_bytes(pair[4..].try_into().unwrap()),
    )))
}

pub fn active_pointer(
    memory: &impl Memory,
    base: usize,
    status: usize,
    token: u32,
) -> Result<Option<usize>, &'static str> {
    let projects = from_status(memory, base, status)?;
    let pool = status
        .checked_add(nproject_cprogram_status::PROJECT_POOL)
        .and_then(|at| read::<u64>(memory, at))
        .and_then(|at| usize::try_from(at).ok())
        .ok_or("project pool pointer unreadable")?;
    let header = pool
        .checked_add(INDEX)
        .and_then(|at| read::<[u8; 17]>(memory, at))
        .ok_or("project index header unreadable")?;
    let data = usize::try_from(u64::from_le_bytes(header[..8].try_into().unwrap()))
        .map_err(|_| "project index address overflow")?;
    let mask = i32::from_le_bytes(header[12..16].try_into().unwrap());
    if mask < 0 || data == 0 {
        return Err("project index header invalid");
    }
    let sentinel = (mask as usize)
        .checked_add(usize::from(header[16]) + 1)
        .ok_or("project index span overflow")?;
    let mix = |n: u32| (n ^ (n >> 16)).wrapping_mul(0x45d9f3b);
    let hash = mix(mix(token));
    let mut slot = ((hash ^ (hash >> 16)) & mask as u32) as usize;
    let mut distance = 1u8;
    loop {
        if slot > sentinel {
            return Err("project index probe outside allocation");
        }
        let bytes = slot
            .checked_mul(12)
            .and_then(|n| data.checked_add(n))
            .and_then(|at| read::<[u8; 10]>(memory, at))
            .ok_or("project index bucket unreadable")?;
        if bytes[0] < distance {
            return Ok(None);
        }
        if u32::from_le_bytes(bytes[4..8].try_into().unwrap()) == token {
            let index = i16::from_le_bytes(bytes[8..10].try_into().unwrap());
            if slot == sentinel || index < 0 {
                return Ok(None);
            }
            let pointer = projects
                .element(index as u32, nproject_cproject::POOL_STRIDE)
                .ok_or("project index outside pool")?;
            let expected = engine_sites::at(base, nproject_cproject::VTABLE_RVA)
                .ok_or("active project vtable mismatch")?;
            if read::<u64>(memory, pointer) != Some(expected as u64) {
                return Err("active project vtable mismatch");
            }
            return Ok(Some(pointer));
        }
        slot += 1;
        distance = distance
            .checked_add(1)
            .ok_or("project index probe distance overflow")?;
    }
}

pub(crate) fn from_status(
    memory: &impl Memory,
    base: usize,
    status: usize,
) -> Result<Array, &'static str> {
    let pool = status
        .checked_add(nproject_cprogram_status::PROJECT_POOL)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("project pool pointer unreadable or null")?;
    let vtable = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
    if read::<u64>(memory, pool) != Some(vtable as u64) {
        return Err("project pool vtable mismatch");
    }
    pool.checked_add(PROJECTS)
        .and_then(|p| Array::read(memory, p, nproject_cproject::POOL_STRIDE))
        .ok_or("project pool array unreadable or invalid")
}
