
use engine_native_memory::{Memory, cpdx_array::Array, read as read_memory, walk::Outcome};

pub const STRIDE: usize = 0x10;
pub const VARIANT: usize = 0x00;
pub const AMOUNT: usize = 0x08;
pub const FIXED_POINT_SCALE: i64 = 100_000;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub source_ordinal: u32,
    pub variant_handle: u64,
    pub amount_raw: i64,
    pub variant_pointer: usize,
}

pub fn read(
    memory: &impl Memory,
    module_base: usize,
    address: usize,
    source_ordinal: u32,
) -> Result<Row, &'static str> {
    let bytes = read_memory::<[u8; STRIDE]>(memory, address).ok_or("equipment entry unreadable")?;
    let variant_pointer = usize::try_from(u64::from_le_bytes(
        bytes[VARIANT..AMOUNT].try_into().unwrap(),
    ))
    .map_err(|_| "equipment variant pointer overflow")?;
    let amount_raw = i64::from_le_bytes(bytes[AMOUNT..STRIDE].try_into().unwrap());
    let variant_handle = crate::equipment_variant_identity::identity(memory, module_base, variant_pointer)?;
    Ok(Row {
        source_ordinal,
        variant_handle,
        amount_raw,
        variant_pointer,
    })
}

pub fn walk(memory: &impl Memory, module_base: usize, array: Array, output: &mut [Row]) -> Outcome {
    let len = output.len().min(array.count as usize);
    for (ordinal, destination) in output[..len].iter_mut().enumerate() {
        let Some(address) = array.element(ordinal as u32, STRIDE) else {
            return Outcome::Unavailable {
                reason: "equipment array address overflow",
            };
        };
        match read(memory, module_base, address, ordinal as u32) {
            Ok(row) => *destination = row,
            Err(reason) => return Outcome::Unavailable { reason },
        }
    }
    let unread_rows = array.count - len as u32;
    if unread_rows == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated { len, unread_rows }
    }
}
