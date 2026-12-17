
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native::ccountry;
use crate::{cgraphical_map, cin_game_idler, nproject_cprogram, nproject_cprogram_status};

pub const FACILITY_FLAG: usize = 0x175b;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub province: u32,
    pub flag: u8,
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
        let graphics = province_graphics(memory, base)?;
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let program_vtable = engine_sites::at(base, nproject_cprogram::VTABLE_RVA)
            .ok_or("module address overflow")? as u64;
        let (mut len, mut unread) = (0_usize, 0_u32);
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let status = nproject_cprogram_status::from_country(memory, base, country, &countries)?;
            let programs = nproject_cprogram_status::programs(memory, status)?;
            for index in 0..programs.count {
                let program = programs
                    .element(index, 8)
                    .and_then(|p| read::<u64>(memory, p))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
                    .ok_or("program pointer unreadable or null")?;
                let header = read::<[u8; 8]>(memory, program).ok_or("program unreadable")?;
                if u64::from_le_bytes(header) != program_vtable {
                    return Err("program vtable mismatch");
                }
                let province = program
                    .checked_add(nproject_cprogram::PROVINCE_PRIMARY)
                    .and_then(|p| read::<u32>(memory, p))
                    .ok_or("program province unreadable")?;
                if province == 0 {
                    continue;
                }
                if province >= graphics.count {
                    return Err("program province outside the province graphics");
                }
                let node = graphics
                    .element(province, 8)
                    .and_then(|p| read::<u64>(memory, p))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
                    .ok_or("province graphics node unreadable or null")?;
                let flag = node
                    .checked_add(FACILITY_FLAG)
                    .and_then(|p| read::<u8>(memory, p))
                    .ok_or("province facility flag unreadable")?;
                if flag == 0 {
                    continue;
                }
                output.ensure(len.checked_add(1).ok_or("facility flag count overflow")?)?;
                if len == output.len() {
                    unread = unread
                        .checked_add(1)
                        .ok_or("facility flag count overflow")?;
                    continue;
                }
                output[len] = Row { province, flag };
                len += 1;
            }
        }
        Ok(if unread == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: unread,
            }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn province_graphics(memory: &impl Memory, base: usize) -> Result<Array, &'static str> {
    let pointer = |address: usize| {
        read::<u64>(memory, address)
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
    };
    let idler = engine_sites::at(base, cin_game_idler::SINGLETON_A_RVA)
        .and_then(pointer)
        .ok_or("in-game idler unreadable or null")?;
    let vtable =
        engine_sites::at(base, cin_game_idler::VTABLE_RVA).ok_or("module address overflow")? as u64;
    if read::<u64>(memory, idler) != Some(vtable) {
        return Err("in-game idler vtable mismatch");
    }
    let map = idler
        .checked_add(cin_game_idler::MAP_DELEGATE)
        .and_then(pointer)
        .and_then(|delegate| delegate.checked_add(cin_game_idler::GRAPHICAL_MAP))
        .and_then(pointer)
        .ok_or("graphical map unreadable or null")?;
    map.checked_add(cgraphical_map::PROVINCE_GRAPHICS)
        .and_then(|address| Array::read(memory, address, 8))
        .ok_or("province graphics array unreadable or invalid")
}
