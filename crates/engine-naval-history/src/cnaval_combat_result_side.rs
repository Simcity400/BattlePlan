
use engine_sites::Rva;
use engine_native_memory::{Memory, read};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DetailsRow {
    pub leader: u64,
    pub hq_leader: u64,
    pub hq_influences: Vec<u64>,
}

pub fn capture_details(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
) -> Result<DetailsRow, &'static str> {
    authenticate(memory, base, pointer)?;
    let address = pointer
        .checked_add(0x50)
        .ok_or("naval result side fields overflow")?;
    let header = read::<[u8; 32]>(memory, address).ok_or("naval result side fields unreadable")?;
    let word =
        |index: usize| u64::from_le_bytes(header[index * 8..index * 8 + 8].try_into().unwrap());
    let [leader, hq_leader, begin, end] = [word(0), word(1), word(2), word(3)];
    let (hq_leader, begin, end) = hq_range(memory, base, hq_leader, begin, end)?;
    let bytes = end
        .checked_sub(begin)
        .ok_or("naval result HQ range reversed")?;
    if bytes % 8 != 0 || (bytes != 0 && begin == 0) {
        return Err("naval result HQ range invalid");
    }
    let mut row = DetailsRow {
        leader,
        hq_leader,
        hq_influences: Vec::new(),
    };
    crate::allocation::reserve_push_batch(&mut row.hq_influences, (bytes / 8) as usize)
        .map_err(|_| "collector allocation failed")?;
    for index in 0..(bytes / 8) as usize {
        let wrapper = read::<u64>(
            memory,
            (begin as usize)
                .checked_add(index * 8)
                .ok_or("naval result HQ element overflow")?,
        )
        .ok_or("naval result HQ element unreadable")? as usize;
        if wrapper == 0 {
            return Err("naval result HQ wrapper is null");
        }
        let at = wrapper
            .checked_add(0x40)
            .ok_or("naval result HQ reference wrapper overflow")?;
        let reference =
            read::<u64>(memory, at).ok_or("naval result HQ reference wrapper unreadable")? as usize;
        let value = if reference == 0 {
            0
        } else {
            read(
                memory,
                reference
                    .checked_add(8)
                    .ok_or("naval result HQ reference overflow")?,
            )
            .ok_or("naval result HQ reference unreadable")?
        };
        row.hq_influences.push(value);
    }
    Ok(row)
}

pub fn capture_influences(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    buffers: &mut engine_native_naval::naval_ship_modifier_inputs::InfluenceBuffers<'_>,
) -> Result<[usize; 2], &'static str> {
    authenticate(memory, base, pointer)?;
    let at = pointer
        .checked_add(0x58)
        .ok_or("naval result HQ range overflow")?;
    let header = read::<[u8; 24]>(memory, at).ok_or("naval result HQ range unreadable")?;
    let (_, begin, end) = hq_range(
        memory,
        base,
        u64::from_le_bytes(header[..8].try_into().unwrap()),
        u64::from_le_bytes(header[8..16].try_into().unwrap()),
        u64::from_le_bytes(header[16..].try_into().unwrap()),
    )?;
    let begin = begin as usize;
    let end = end as usize;
    let bytes = end
        .checked_sub(begin)
        .ok_or("naval result HQ range reversed")?;
    if bytes % 8 != 0 || (bytes != 0 && begin == 0) {
        return Err("naval result HQ range invalid");
    }
    let start = buffers.lengths[0];
    for index in 0..bytes / 8 {
        let wrapper = read::<u64>(
            memory,
            begin
                .checked_add(index * 8)
                .ok_or("naval result HQ wrapper overflow")?,
        )
        .ok_or("naval result HQ wrapper unreadable")? as usize;
        let destination = engine_native_naval::naval_ship_modifier_inputs::InfluenceBuffers {
            sources: &mut *buffers.sources,
            terms: &mut *buffers.terms,
            lengths: &mut *buffers.lengths,
            required: &mut *buffers.required,
        };
        engine_native_naval::naval_ship_modifier_inputs::capture_influence(
            memory,
            base,
            wrapper,
            u32::try_from(index).map_err(|_| "naval result HQ source index overflow")?,
            destination,
        )?;
    }
    Ok([start, buffers.lengths[0] - start])
}

fn hq_range(
    memory: &impl Memory,
    base: usize,
    leader: u64,
    begin: u64,
    end: u64,
) -> Result<(u64, u64, u64), &'static str> {
    if engine_native_parts::creference_registry::resolve(memory, base, leader)
        .map_err(|_| "naval result HQ commander lookup unreadable")?
        .is_none()
    {
        return Ok((0, 0, 0));
    }
    Ok((leader, begin, end))
}

pub fn visit_entries(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    air: bool,
    mut visit: impl FnMut(u32, usize) -> Result<(), &'static str>,
) -> Result<usize, &'static str> {
    use engine_native_memory::cpdx_array::Array;
    authenticate(memory, base, pointer)?;
    let address = pointer
        .checked_add(if air { 8 } else { MEMBERS })
        .ok_or("naval result entry list overflow")?;
    let array = Array::read(memory, address, 8).ok_or("naval result entry list invalid")?;
    for index in 0..array.count {
        let entry = read::<u64>(
            memory,
            array
                .element(index, 8)
                .ok_or("naval result entry address overflow")?,
        )
        .ok_or("naval result entry pointer unreadable")? as usize;
        if entry == 0 {
            return Err("naval result entry pointer is null");
        }
        visit(index, entry)?;
    }
    Ok(array.count as usize)
}

pub const VTABLE_RVA: Rva = Rva(0x029d_a670);

pub const SIZE: usize = 0x70;
pub const MEMBERS: usize = 0x20;
pub const COUNTRIES: usize = 0x38;
pub const COUNTRIES_COUNT: usize = 0x44;
pub const CONSTRUCTOR_RVA: Rva = Rva(0x00d4_1340);

pub(crate) fn authenticate(
    memory: &impl Memory,
    base: usize,
    side: usize,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(base, VTABLE_RVA)
        .ok_or("module address overflow")?;
    if read::<u64>(memory, side) != Some(expected as u64) {
        return Err("naval result side vtable mismatch");
    }
    Ok(())
}
