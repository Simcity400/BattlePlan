
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    read_slice,
    walk::{Buffer, Outcome},
};
use engine_native::{cgame_state, ccountry_supply_system::world as csupply_system};

pub const STRIDE: usize = 0x20;
pub const CONTROLLER_INDEX: usize = 0x10;
pub const CAPITAL_COUNTRY_INDEX: usize = 0x12;
pub const SUPPLY_NODE_LEVEL: usize = 0x14;
pub const NAVAL_BASE_LEVEL: usize = 0x15;
pub const FLAGS: usize = 0x18;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub province: u32,
    pub controller_index: u16,
    pub capital_country_index: u16,
    pub supply_node_level: u8,
    pub naval_base_level: u8,
    pub flags: u8,
}

fn decode(province: u32, bytes: &[u8]) -> Row {
    Row {
        province,
        controller_index: u16::from_le_bytes(
            bytes[CONTROLLER_INDEX..CONTROLLER_INDEX + 2]
                .try_into()
                .unwrap(),
        ),
        capital_country_index: u16::from_le_bytes(
            bytes[CAPITAL_COUNTRY_INDEX..CAPITAL_COUNTRY_INDEX + 2]
                .try_into()
                .unwrap(),
        ),
        supply_node_level: bytes[SUPPLY_NODE_LEVEL],
        naval_base_level: bytes[NAVAL_BASE_LEVEL],
        flags: bytes[FLAGS],
    }
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_buffer(memory, base, game_state, Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(memory, base, game_state, Buffer::Growing(output))
}

fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: Buffer<'_, Row>,
) -> Outcome {
    let result = (|| {
        let root = csupply_system::read_root(memory, base, game_state)?;
        let provinces = game_state
            .checked_add(cgame_state::PROVINCES)
            .and_then(|p| Array::read(memory, p, 8))
            .ok_or("province array unreadable or invalid")?;
        let supply = root
            .checked_add(csupply_system::PROVINCE_DATA)
            .and_then(|p| Array::read(memory, p, STRIDE))
            .ok_or("province supply array unreadable or invalid")?;
        if supply.count < 2 || supply.count != provinces.count {
            return Err("province supply slot count differs from province array");
        }
        let available = (supply.count - 1) as usize;
        output.ensure(available)?;
        let len = available.min(output.len());
        const BATCH: usize = 64;
        let mut bytes = [0_u8; STRIDE * BATCH];
        for start in (0..len).step_by(BATCH) {
            let count = BATCH.min(len - start);
            let address = supply
                .element((start + 1) as u32, STRIDE)
                .ok_or("province supply address overflow")?;
            let used = (count - 1) * STRIDE + FLAGS + 1;
            if !read_slice(memory, address, &mut bytes[..used]) {
                return Err("province supply rows unreadable");
            }
            for index in 0..count {
                output[start + index] =
                    decode((start + index + 1) as u32, &bytes[index * STRIDE..]);
            }
        }
        Ok(if len == available {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: (available - len) as u32,
            }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}
