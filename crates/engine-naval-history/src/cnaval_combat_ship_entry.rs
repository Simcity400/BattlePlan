
use engine_sites::Rva;
use engine_native_memory::capture_text::Value;
use engine_native_memory::{Memory, read};

pub struct HitBuffers<'a> {
    pub air_hits: &'a mut Vec<engine_native_naval::naval_combat_air_hit::Row>,
    pub naval_hits: &'a mut Vec<engine_native_naval::naval_combat_hit::Row>,
    pub lengths: [usize; 2],
    pub required: [usize; 2],
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DetailsRow {
    pub member: u64,
    pub owner: u32,
    pub subunit_index: i32,
    pub formation_type: i32,
    pub build_cost_ic: i64,
    pub strength_ratio: i64,
    pub pride: u8,
    pub is_convoy: u8,
    pub name: engine_native_memory::capture_text::Owned,
    pub type_name: engine_native_memory::capture_text::Owned,
    pub sprite: engine_native_memory::capture_text::Owned,
    pub sunk_by: engine_native_memory::capture_text::Owned,
    pub variant: u64,
    pub convoy_client: u64,
    pub convoy_index: i32,
    pub naval_hits: [usize; 2],
    pub air_hits: [[usize; 2]; 2],
}
impl DetailsRow {
    pub fn allocated_bytes(&self) -> usize {
        self.name.allocated_bytes()
            + self.type_name.allocated_bytes()
            + self.sprite.allocated_bytes()
            + self.sunk_by.allocated_bytes()
    }
}

pub fn capture_details(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    expected_handle: u64,
    buffers: &mut HitBuffers<'_>,
) -> Result<DetailsRow, &'static str> {
    use engine_native::cnaval_combatant::field;
    if values(memory, base, pointer)?.0 != expected_handle {
        return Err("naval result copied ship handle mismatch");
    }
    let text = |offset| {
        engine_native_memory::capture_text::Owned::read(
            memory,
            pointer
                .checked_add(offset)
                .ok_or("naval result copied text overflow")?,
            false,
        )
        .map_err(|reason| {
            if reason == "string allocation failed" {
                reason
            } else {
                "naval result copied text invalid or unreadable"
            }
        })
    };
    let (naval_hits, air_hits) = capture_hits(memory, base, pointer, [0xd8, 0xf0, 0x108], buffers)?;
    Ok(DetailsRow {
        member: expected_handle,
        owner: field(memory, pointer, 0x18)?,
        subunit_index: field(memory, pointer, 0x1c)?,
        formation_type: field(memory, pointer, 0x20)?,
        build_cost_ic: field(memory, pointer, 0x28)?,
        strength_ratio: field(memory, pointer, 0x30)?,
        pride: field(memory, pointer, 0x38)?,
        is_convoy: field(memory, pointer, 0x39)?,
        name: text(0x40)?,
        type_name: text(0x60)?,
        sprite: text(0x80)?,
        sunk_by: text(0xa0)?,
        variant: field(memory, pointer, 0xc0)?,
        convoy_client: field(memory, pointer, 0xc8)?,
        convoy_index: field(memory, pointer, 0xd0)?,
        naval_hits,
        air_hits,
    })
}

type HitSpans = ([usize; 2], [[usize; 2]; 2]);

pub(crate) fn capture_hits(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    offsets: [usize; 3],
    buffers: &mut HitBuffers<'_>,
) -> Result<HitSpans, &'static str> {
    use engine_native::cfex_member::{EntryOutput, append_entries};
    use engine_native_memory::cpdx_array::Array;
    let mut counts = [0usize; 2];
    let mut arrays = [Array::default(); 3];
    for (index, (header, offset)) in arrays.iter_mut().zip(offsets).enumerate() {
        let address = pointer
            .checked_add(offset)
            .ok_or("naval result hit header overflow")?;
        let array = Array::read(memory, address, 8).ok_or("naval result hit array invalid")?;
        counts[usize::from(index == 0)] += array.count as usize;
        *header = array;
    }
    for (lane, count) in counts.into_iter().enumerate() {
        buffers.required[lane] = buffers.required[lane]
            .checked_add(count)
            .ok_or("naval result hit required count overflow")?;
    }
    let naval = append_entries(
        memory,
        arrays[0],
        8,
        EntryOutput::Owned(buffers.naval_hits),
        &mut buffers.lengths[1],
        |memory, p| engine_native_naval::naval_combat_hit::read(memory, base, p),
        Some(&engine_native_naval::naval_combat_hit::RECORD),
    )?;
    let mut air = [[0; 2]; 2];
    for (index, array) in arrays[1..].iter().copied().enumerate() {
        air[index] = append_entries(
            memory,
            array,
            8,
            EntryOutput::Owned(buffers.air_hits),
            &mut buffers.lengths[0],
            |memory, p| engine_native_naval::naval_combat_air_hit::read(memory, base, p),
            Some(&engine_native_naval::naval_combat_air_hit::RECORD),
        )?;
    }
    Ok((naval, air))
}

pub const VTABLE_RVA: Rva = Rva(0x029d_a620);
pub const SIZE: usize = 0x120;
pub const HANDLE: usize = 8;

pub const PRESENCE: usize = 0xb0;

pub(crate) fn values(
    memory: &impl Memory,
    base: usize,
    entry: usize,
) -> Result<(u64, u64), &'static str> {
    let header =
        read::<[u8; 16]>(memory, entry).ok_or("naval result member identity unreadable")?;
    let vtable = u64::from_le_bytes(header[..8].try_into().unwrap());
    if Some(vtable) != engine_sites::at(base, VTABLE_RVA).map(|p| p as u64) {
        return Err("naval result member vtable mismatch");
    }
    let handle = u64::from_le_bytes(header[8..].try_into().unwrap());
    if handle == 0 {
        return Err("naval result member handle is null");
    }
    let value = entry
        .checked_add(PRESENCE)
        .and_then(|p| read::<u64>(memory, p))
        .ok_or("naval result member value unreadable")?;
    Ok((handle, value))
}
