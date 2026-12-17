
use engine_sites::Rva;
pub const SIZE: usize = 0xd8;
pub const PIXEL_SPANS: usize = 0x58;
pub const NEIGHBOURS: usize = 0x70;
pub const NEIGHBOUR_COUNT: usize = 0x7c;
pub const ID: usize = 0xc4;
pub const TERRAIN_FLAGS: usize = 0xd2;
pub const LAND_FLAG: u8 = 1;
pub const LAKE_FLAG: u8 = 2;
pub const PORT_SEA: usize = 0xc8;
pub const TERRAIN: usize = 0xa8;
pub const CONSTRUCTOR_RVA: Rva = Rva(0x014a_4460);

pub const MAX_CENSUS_RECORDS: u32 = 1 << 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementDefinition {
    pub terrain_flags: u8,
    pub terrain_index: i32,
    pub neighbours: Vec<engine_native_parts::province_neighbour::Record>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementCensus {
    pub records: u32,
    pub provinces: Vec<Result<MovementDefinition, &'static str>>,
}

pub fn read_movement_census(
    memory: &impl engine_native_memory::Memory,
    base: usize,
) -> Result<MovementCensus, &'static str> {
    use crate::{cgame_state, cprovince};
    use engine_native_parts::{cterrain_type, province_neighbour as neighbour};
    use engine_native_memory::read;
    let module = |key: Rva| engine_sites::at(base, key).ok_or("province definition site withheld");
    let game_state = read::<u64>(memory, module(cgame_state::SINGLETON_RVA)?)
        .filter(|&pointer| pointer != 0)
        .ok_or("game state unreadable or null")? as usize;
    let census = game_state
        .checked_add(cgame_state::PROVINCES)
        .and_then(|address| engine_native_memory::cpdx_array::Array::read(memory, address, 8))
        .ok_or("province census header unreadable or invalid")?;
    if census.count < 2 {
        return Err("no province census: load a save first");
    }
    if census.count > MAX_CENSUS_RECORDS {
        return Err("province census exceeds the native u16 province IDs");
    }
    let province_vtable = module(cprovince::VTABLE_RVA)? as u64;
    let terrain_vtables = [
        module(cterrain_type::VTABLE_RVA)? as u64,
        module(cterrain_type::NULL_VTABLE_RVA)? as u64,
    ];
    let field =
        |pointer: usize, offset: usize| pointer.checked_add(offset).ok_or("address overflow");
    let province = |id: u32| -> Result<MovementDefinition, &'static str> {
        let pointer = census
            .element(id, 8)
            .and_then(|address| read::<u64>(memory, address))
            .ok_or("census slot unreadable")? as usize;
        if pointer == 0 {
            return Err("census slot null");
        }
        if read::<u64>(memory, pointer) != Some(province_vtable)
            || read::<u32>(memory, field(pointer, cprovince::ID)?) != Some(id)
        {
            return Err("province identity mismatch");
        }
        let definition = read::<u64>(memory, field(pointer, cprovince::DEFINITION)?)
            .filter(|&definition| definition != 0)
            .ok_or("definition pointer unreadable or null")? as usize;
        if read::<u32>(memory, field(definition, ID)?) != Some(id) {
            return Err("definition identity mismatch");
        }
        let terrain_flags = read::<u8>(memory, field(definition, TERRAIN_FLAGS)?)
            .ok_or("terrain flags unreadable")?;
        let terrain = read::<u64>(memory, field(definition, TERRAIN)?)
            .filter(|&terrain| terrain != 0)
            .ok_or("terrain pointer unreadable or null")? as usize;
        if !read::<u64>(memory, terrain).is_some_and(|vtable| terrain_vtables.contains(&vtable)) {
            return Err("terrain vtable mismatch");
        }
        let terrain_index = read::<i32>(memory, field(terrain, cterrain_type::DATABASE_INDEX)?)
            .ok_or("terrain index unreadable")?;
        let entries = engine_native_memory::cpdx_array::Array::read(
            memory,
            field(definition, NEIGHBOURS)?,
            neighbour::STRIDE,
        )
        .ok_or("neighbour header unreadable or invalid")?;
        if entries.count > census.count {
            return Err("neighbour count exceeds the province census");
        }
        let mut bytes = vec![0; entries.count as usize * neighbour::STRIDE];
        if !engine_native_memory::read_slice(memory, entries.data, &mut bytes) {
            return Err("neighbour entries unreadable");
        }
        let neighbours = bytes
            .chunks_exact(neighbour::STRIDE)
            .map(|entry| neighbour::Record::decode(entry.try_into().unwrap()))
            .collect();
        Ok(MovementDefinition {
            terrain_flags,
            terrain_index,
            neighbours,
        })
    };
    Ok(MovementCensus {
        records: census.count,
        provinces: (1..census.count).map(province).collect(),
    })
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GeometryFields {
    pub id: Option<Result<u32, &'static str>>,
    pub flags: Option<Result<u8, &'static str>>,
    pub terrain: Option<Result<usize, &'static str>>,
    pub neighbours: Option<Result<[u8; 16], &'static str>>,
    pub prefix_start: Option<usize>,
    pub prefix_len: usize,
}
