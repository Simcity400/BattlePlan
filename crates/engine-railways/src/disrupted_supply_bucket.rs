
use engine_native_memory::{Memory, read, walk::Outcome};
use engine_native::ccountry_supply_system::{
    self as country_supply,
    world as csupply_system,
};

pub const STRIDE: usize = 0x18;
pub const DISTANCE_PLUS_ONE: usize = 0x04;
pub const EMPTY: u8 = 0;
pub const END: u8 = 0xff;
pub const PROVINCE: usize = 0x08;
pub const VALUE: usize = 0x10;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub bucket_index: u32,
    pub province: u32,
    pub node_type: u32,
    pub value: i64,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    let result = (|| {
        let systems = csupply_system::Reader::new(memory, base, game_state)?;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        for slot in 1..systems.count() {
            let Some(system) = systems.at(slot)? else {
                continue;
            };
            match read_country_buffer(
                memory,
                system.pointer,
                system.country.id,
                output.suffix(len),
            ) {
                Outcome::Rows { len: added } => len += added,
                Outcome::Truncated {
                    len: added,
                    unread_rows: omitted,
                } => {
                    len += added;
                    unread_rows = unread_rows
                        .checked_add(omitted)
                        .ok_or("disrupted supply row count overflow")?;
                }
                Outcome::Unavailable { reason } => return Err(reason),
            }
        }
        Ok(outcome(len, unread_rows))
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

pub(crate) fn read_country_buffer(
    memory: &impl Memory,
    pointer: usize,
    country: u32,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    let result = (|| {
        let header = pointer
            .checked_add(country_supply::DISRUPTED_BUCKETS)
            .and_then(|p| read::<[u8; 17]>(memory, p))
            .ok_or("disrupted supply header unreadable")?;
        let buckets = usize::try_from(u64::from_le_bytes(header[..8].try_into().unwrap()))
            .map_err(|_| "disrupted supply pointer overflow")?;
        let occupied = u32::from_le_bytes(header[8..12].try_into().unwrap());
        let mask = u32::from_le_bytes(header[12..16].try_into().unwrap());
        let max_distance = header[16];
        let bucket_count = mask
            .checked_add(1)
            .filter(|count| count.is_power_of_two())
            .ok_or("disrupted supply bucket mask invalid")?;
        if country == 0 || buckets == 0 || buckets % 8 != 0 || occupied > bucket_count {
            return Err("disrupted supply header invalid");
        }
        if occupied == 0 {
            return Ok(Outcome::Rows { len: 0 });
        }
        if max_distance == 0 {
            return Err("disrupted supply probe distance invalid");
        }
        let scan_count = bucket_count
            .checked_add(u32::from(max_distance))
            .filter(|&count| count <= i32::MAX as u32)
            .ok_or("disrupted supply bucket extent invalid")?;
        let end = buckets
            .checked_add(
                (scan_count as usize)
                    .checked_mul(STRIDE)
                    .ok_or("disrupted supply address overflow")?,
            )
            .and_then(|p| p.checked_add(DISTANCE_PLUS_ONE))
            .ok_or("disrupted supply address overflow")?;
        if read::<u8>(memory, end) != Some(END) {
            return Err("disrupted supply end sentinel invalid");
        }
        output.ensure(occupied as usize)?;
        let mut seen = 0_u32;
        let mut len = 0_usize;
        for bucket_index in 0..scan_count {
            let address = buckets + bucket_index as usize * STRIDE;
            let marker = read::<u8>(memory, address + DISTANCE_PLUS_ONE)
                .ok_or("disrupted supply bucket marker unreadable")?;
            if marker == EMPTY {
                continue;
            }
            if marker == END || marker > max_distance {
                return Err("disrupted supply bucket marker invalid");
            }
            let key = read::<[u8; 8]>(memory, address + PROVINCE)
                .ok_or("disrupted supply key unreadable")?;
            let province = u32::from_le_bytes(key[..4].try_into().unwrap());
            let node_type = u32::from_le_bytes(key[4..].try_into().unwrap());
            if province == 0 {
                return Err("disrupted supply province is zero");
            }
            let home = province.wrapping_mul(13).wrapping_add(node_type) & mask;
            if bucket_index
                .checked_sub(home)
                .and_then(|v| v.checked_add(1))
                != Some(u32::from(marker))
            {
                return Err("disrupted supply key probe distance differs");
            }
            for prior in home..bucket_index {
                let probe = read::<[u8; 12]>(
                    memory,
                    buckets + prior as usize * STRIDE + DISTANCE_PLUS_ONE,
                )
                .ok_or("disrupted supply key probe unreadable")?;
                if u32::from(probe[0]) < prior - home + 1 {
                    return Err("disrupted supply key is unreachable");
                }
                if probe[4..12] == key {
                    return Err("duplicate disrupted supply key");
                }
            }
            seen = seen
                .checked_add(1)
                .ok_or("disrupted supply row count overflow")?;
            if seen > occupied {
                return Err("disrupted supply occupied count differs");
            }
            if len == output.len() {
                continue;
            }
            let value =
                read::<i64>(memory, address + VALUE).ok_or("disrupted supply value unreadable")?;
            output[len] = Row {
                country,
                bucket_index,
                province,
                node_type,
                value,
            };
            len += 1;
        }
        if seen != occupied {
            return Err("disrupted supply occupied count differs");
        }
        Ok(outcome(len, occupied - len as u32))
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn outcome(len: usize, unread_rows: u32) -> Outcome {
    if unread_rows == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated { len, unread_rows }
    }
}
