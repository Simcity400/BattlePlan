
use engine_native_memory::{Memory, cpdx_array::Array, memory::RecordField, walk::Outcome};
use crate::cweather_manager::walk_dense_records;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029f_40e8);
pub const STRIDE: usize = 0x160;
pub const ID: usize = 0x08;
pub const CUSTOM_SEA: usize = 0x30;
pub const MODIFIERS: usize = 0x58;
pub const FLAGS: usize = 0x108;
pub const SNOW: usize = 0x118;
pub const BLIZZARD: usize = 0x120;
pub const UPDATE_RVA: Rva = Rva(0x00fa_3de0);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u32,
    pub max_snow: i64,
    pub light_rain: u8,
    pub heavy_rain: u8,
    pub snow: u8,
    pub blizzard: u8,
    pub sandstorm: u8,
    pub arctic_water: u8,
}

pub const FIELDS: [RecordField; 8] = {
    let mut fields = [RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 12,
    }; 8];
    let mut flag = 0;
    while flag < 6 {
        fields[flag + 1] = RecordField {
            source_offset: FLAGS + flag * 8,
            destination_offset: 12 + flag,
            len: 1,
        };
        flag += 1;
    }
    fields[7] = RecordField {
        source_offset: CUSTOM_SEA,
        destination_offset: CUSTOM_SEA_HEADER,
        len: 16,
    };
    fields
};
const CUSTOM_SEA_HEADER: usize = 18;
pub const RECORD_BYTES: usize = 34;

pub fn custom_sea(record: &[u8]) -> Option<Array> {
    Array::from_header(
        record
            .get(CUSTOM_SEA_HEADER..CUSTOM_SEA_HEADER + 16)?
            .try_into()
            .ok()?,
        2,
    )
}

pub(crate) fn walk(memory: &impl Memory, base: usize, array: Array, output: &mut [Row]) -> Outcome {
    let Some(vtable) = engine_sites::at(base, VTABLE_RVA) else {
        return Outcome::Unavailable {
            reason: "module address overflow",
        };
    };
    walk_dense_records(
        memory,
        array,
        STRIDE,
        &FIELDS,
        RECORD_BYTES,
        output,
        |index, record, copied| decode_record(index, record, copied, vtable),
    )
}

pub fn decode_record(
    index: u32,
    record: &[u8],
    copied: usize,
    vtable: usize,
) -> Result<Row, &'static str> {
    if record.len() < RECORD_BYTES {
        return Err("weather region fields unreadable");
    }
    if copied == 0 {
        return Err("weather region identity unreadable");
    }
    if u64::from_le_bytes(record[..8].try_into().unwrap()) != vtable as u64 {
        return Err("weather region vtable mismatch");
    }
    let id = u32::from_le_bytes(record[8..12].try_into().unwrap());
    if id != index {
        return Err("weather region id differs from slot");
    }
    if copied < FIELDS.len() {
        return Err("weather region fields unreadable");
    }
    Ok(Row {
        id,
        max_snow: 0,
        light_rain: record[12],
        heavy_rain: record[13],
        snow: record[14],
        blizzard: record[15],
        sandstorm: record[16],
        arctic_water: record[17],
    })
}
