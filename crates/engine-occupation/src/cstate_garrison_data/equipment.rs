use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_native_parts::cequipment_type as ty;
use engine_sites::after_strength;
use engine_native::cequipment_variant::pool as pool;
use crate::{garrison_equipment_pool, required_equipment_row};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub equipment_token: u32,
    pub archetype_token: u32,
    pub archetype_active: u8,
    pub required_raw: i64,
    pub required_lookup_raw: i64,
    pub allocated_raw: i64,
    pub weight_raw: i64,
}

pub struct Arena<'a> {
    pub rows: engine_native_memory::walk::Buffer<'a, Row>,
    pub len: usize,
    pub required: usize,
}

impl<'a> Arena<'a> {
    pub fn new_buffer(rows: engine_native_memory::walk::Buffer<'a, Row>) -> Self {
        Self {
            rows,
            len: 0,
            required: 0,
        }
    }

    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        garrison: usize,
    ) -> Result<Option<(usize, usize)>, &'static str> {
        let required_pool = garrison
            .checked_add(super::REQUIRED_EQUIPMENT)
            .ok_or("garrison required equipment address overflow")?;
        let requirements = required_entries(memory, base, required_pool)?;
        let count = requirements.count as usize;
        self.required = self
            .required
            .checked_add(count)
            .ok_or("garrison equipment demand overflow")?;
        self.rows.ensure(self.required)?;
        if count > self.rows.len() - self.len {
            return Ok(None);
        }
        if count == 0 {
            return Ok(Some((self.len, 0)));
        }
        let allocated_pool = garrison
            .checked_add(super::LOCAL_EQUIPMENT)
            .ok_or("garrison allocated equipment address overflow")?;
        let allocations = pool::allocation_entries(memory, base, allocated_pool)?;
        let start = self.len;
        for ordinal in 0..requirements.count {
            let entry = pair(memory, requirements, ordinal)?;
            let equipment = entry.0;
            authenticate(memory, base, equipment)?;
            let archetype = field::<u64>(memory, equipment, after_strength(ty::ARCHETYPE))? as usize;
            authenticate(memory, base, archetype)?;
            let active = field::<u8>(memory, archetype, ty::ACTIVE)?;
            let target = field::<i32>(memory, archetype, after_strength(ty::ARCHETYPE_ID))?;
            let mut allocated = 0;
            for index in 0..allocations.count {
                let address = allocations
                    .element(index, engine_native_parts::allocation_equipment_row::STRIDE)
                    .ok_or("garrison allocation entry address overflow")?;
                let row = engine_native_parts::allocation_equipment_row::read(memory, base, address, index)?;
                if target <= row.archetype_id {
                    if target == row.archetype_id {
                        allocated = row.amount_raw;
                    }
                    break;
                }
            }
            let mut required = 0;
            if active != 0 {
                for index in 0..requirements.count {
                    let candidate = pair(memory, requirements, index)?;
                    if candidate.0 == archetype {
                        required = candidate.1;
                        break;
                    }
                }
            }
            self.rows[start + ordinal as usize] = Row {
                equipment_token: field(memory, equipment, ty::TOKEN)?,
                archetype_token: field(memory, archetype, ty::TOKEN)?,
                archetype_active: active,
                required_raw: entry.1,
                required_lookup_raw: required,
                allocated_raw: allocated,
                weight_raw: field(memory, equipment, after_strength(ty::BUILD_COST_IC))?,
            };
        }
        self.len += count;
        Ok(Some((start, count)))
    }
}

pub fn required_entries(
    memory: &impl Memory,
    base: usize,
    pool: usize,
) -> Result<Array, &'static str> {
    let expected = engine_sites::at(base, garrison_equipment_pool::VTABLE_RVA)
        .ok_or("garrison required equipment pool vtable mismatch")?;
    if read::<u64>(memory, pool) != Some(expected as u64) {
        return Err("garrison required equipment pool vtable mismatch");
    }
    let header = pool
        .checked_add(garrison_equipment_pool::DATA)
        .ok_or("garrison required equipment header address overflow")?;
    Array::read(memory, header, required_equipment_row::STRIDE)
        .ok_or("garrison required equipment array invalid or unreadable")
}

fn pair(memory: &impl Memory, array: Array, ordinal: u32) -> Result<(usize, i64), &'static str> {
    let address = array
        .element(ordinal, required_equipment_row::STRIDE)
        .ok_or("garrison requirement entry address overflow")?;
    let bytes = read::<[u8; 16]>(memory, address).ok_or("garrison requirement entry unreadable")?;
    Ok((
        u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize,
        i64::from_le_bytes(bytes[8..].try_into().unwrap()),
    ))
}

fn authenticate(memory: &impl Memory, base: usize, pointer: usize) -> Result<(), &'static str> {
    let expected =
        engine_sites::at(base, ty::VTABLE_RVA).ok_or("garrison equipment type vtable mismatch")?;
    if read::<u64>(memory, pointer) != Some(expected as u64) {
        return Err("garrison equipment type vtable mismatch");
    }
    Ok(())
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
) -> Result<T, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|address| read(memory, address))
        .ok_or("garrison equipment operand unreadable")
}
