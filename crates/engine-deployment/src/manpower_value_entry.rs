
pub const STRIDE: usize = 0x08;
pub const SOURCE_COUNTRY_LINK: usize = 0x00;
pub const COUNT: usize = 0x04;

use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_native_parts::carmy_manpower_values;

pub fn visit(
    memory: &impl Memory,
    base: usize,
    container: usize,
    capacity: usize,
    mut entry: impl FnMut(u32, u32, i32) -> Result<(), &'static str>,
) -> Result<u32, &'static str> {
    let expected = engine_sites::at(base, carmy_manpower_values::VTABLE_RVA)
        .ok_or("assigned manpower container vtable mismatch")?;
    if read::<u64>(memory, container) != Some(expected as u64) {
        return Err("assigned manpower container vtable mismatch");
    }
    let array = container
        .checked_add(carmy_manpower_values::DATA)
        .and_then(|p| Array::read(memory, p, STRIDE))
        .ok_or("assigned manpower array invalid")?;
    let copied = (array.count as usize).min(capacity) as u32;
    for ordinal in 0..copied {
        let value = array
            .element(ordinal, STRIDE)
            .and_then(|p| read::<[u8; 8]>(memory, p))
            .ok_or("assigned manpower entry unreadable")?;
        let source = u32::from_le_bytes(value[..4].try_into().unwrap());
        let amount = i32::from_le_bytes(value[COUNT..].try_into().unwrap());
        entry(ordinal, source, amount)?;
    }
    Ok(array.count - copied)
}
