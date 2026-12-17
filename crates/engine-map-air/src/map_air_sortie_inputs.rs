
use engine_native_air::cair_wing;
use engine_sites::Rva;

#[path = "map_air_sortie_inputs/patrol.rs"]
pub mod patrol;

use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{PosternLayout, RecordField, RecordLayout, RecordSources, postern_fields},
    read,
    read_slice,
    walk::Buffer,
};
use engine_native_air::{air_mission, cair_base, ccountry_air_container};
use engine_native::{
    ccountry,
    cgame_state,
    cweather_manager::{self, region_weather as sweather_per_region},
};
use engine_native_parts::{
    csub_unit_definition,
    modifier_accumulator,
    modifier_definition,
};

pub const SORTIE_MODIFIER_KEY: u32 = 0x11;
const REGION_COVERAGE: usize = 0x50;
const REASSIGNMENT_PENALTY: usize = 0xc0;
const CAS_RATIO: usize = 0xd0;
const INTERCEPTION_TRACE_COUNT: usize = 0x64;
const REACHED_ENTRY: usize = 0x10;
const EFFICIENCY_OVERRIDES_RVA: Rva = Rva(0x033d_da48);
pub const DETECTION_OVERRIDE_WRITER_RVA: Rva = Rva(0x0027_ffc0);
pub const DETECTION_OVERRIDE_WRITER_PREFIX_HASH: u64 = 0x18aa_1a4c_14d9_dba7;
const DETECTION_OVERRIDES_RVA: Rva = Rva(0x033d_da60);
const OVERRIDE_ENTRY: usize = 0x10;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Mission {
    pub coverage_raw: i64,
    pub reassignment_penalty_raw: i64,
    pub last_target_province: i32,
    pub reached: Array,
    pub region_pointer: usize,
    pub cas_ratio_raw: Option<i64>,
    pub interception_alert_gate: Option<bool>,
    pub current_type: Option<u32>,
    pub effective_aircraft: Option<i32>,
    pub normalization: Option<Normalization>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Normalization {
    pub night_stat: Option<i64>,
    pub modifiers: [Option<modifier_accumulator::RequestedOperand>; 2],
    pub detection: [Option<i64>; 2],
    pub patrol: patrol::Inputs,
}

const SURFACE_DETECTION_STAT: usize = 0x13;
const SUBMARINE_DETECTION_STAT: usize = 0x14;

fn detection_stats(memory: &impl Memory, record: usize) -> [Option<i64>; 2] {
    let Some(first) = record.checked_add(SURFACE_DETECTION_STAT * 8) else {
        return [None; 2];
    };
    let mut bytes = [0; 16];
    if memory.copy(first, &mut bytes) {
        return [
            Some(i64::from_le_bytes(bytes[..8].try_into().unwrap())),
            Some(i64::from_le_bytes(bytes[8..].try_into().unwrap())),
        ];
    }
    [SURFACE_DETECTION_STAT, SUBMARINE_DETECTION_STAT]
        .map(|stat| record.checked_add(stat * 8).and_then(|at| read(memory, at)))
}

fn normalization(
    memory: &impl Memory,
    base: usize,
    mission: usize,
    mask: u32,
    count: i32,
    spotting: bool,
) -> Normalization {
    let Some(wing) = mission.checked_sub(cair_wing::MISSION) else {
        return Normalization::default();
    };
    let record = cair_wing::mission_stat_index(memory, wing, mask)
        .ok()
        .and_then(|index| cair_wing::mission_stat_record(memory, wing, index).ok());
    let night_stat = record
        .and_then(|record| record.checked_add(engine_sites::native_stat_index(cair_wing::NIGHT_OPERATIONS_STAT) * 8))
        .and_then(|at| read(memory, at));
    let detection = if spotting {
        record
            .map(|record| detection_stats(memory, record))
            .unwrap_or([None; 2])
    } else {
        [None; 2]
    };
    let modifiers = [0x105_u32, 0x106].map(|key| {
        wing.checked_add(cair_wing::MODIFIERS)
            .and_then(|at| modifier_accumulator::requested_operand_at(memory, base, at, key).ok())
    });
    Normalization {
        night_stat,
        modifiers,
        detection,
        patrol: if spotting {
            patrol::read(memory, wing, mission, record, mask, count)
        } else {
            Default::default()
        },
    }
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    object: usize,
    offset: usize,
) -> Result<T, &'static str> {
    object
        .checked_add(offset)
        .and_then(|at| read(memory, at))
        .ok_or("map sortie operand unreadable")
}

fn pointer(memory: &impl Memory, object: usize, offset: usize) -> Result<usize, &'static str> {
    usize::try_from(field::<u64>(memory, object, offset)?)
        .map_err(|_| "map sortie pointer overflow")
}

fn vtable(base: usize, rva: Rva) -> Result<u64, &'static str> {
    engine_sites::at(base, rva)
        .map(|value| value as u64)
        .ok_or("map sortie module address overflow")
}

fn global<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    base: usize,
    key: Rva,
) -> Result<T, &'static str> {
    engine_sites::at(base, key)
        .and_then(|at| read(memory, at))
        .ok_or("map sortie operand unreadable")
}

pub const MISSION_BATCH: usize = 64;
const MISSION_ROW: usize = 72;
const OPERAND_FIELDS: [RecordField; 6] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: air_mission::REGION,
        destination_offset: 8,
        len: 8,
    },
    RecordField {
        source_offset: air_mission::REACHED_PROVINCES_DATA,
        destination_offset: 16,
        len: 16,
    },
    RecordField {
        source_offset: REGION_COVERAGE,
        destination_offset: 32,
        len: 8,
    },
    RecordField {
        source_offset: REASSIGNMENT_PENALTY,
        destination_offset: 40,
        len: 8,
    },
    RecordField {
        source_offset: air_mission::LAST_TARGET_PROVINCE,
        destination_offset: 48,
        len: 4,
    },
];
const MISSION_FIELDS: [RecordField; 9] = {
    let mut fields = [RecordField {
        source_offset: CAS_RATIO,
        destination_offset: 56,
        len: 8,
    }; 9];
    fields[7] = RecordField {
        source_offset: INTERCEPTION_TRACE_COUNT,
        destination_offset: 52,
        len: 4,
    };
    fields[8] = RecordField {
        source_offset: air_mission::CURRENT_TYPE,
        destination_offset: 64,
        len: 4,
    };
    let mut index = 0;
    while index < OPERAND_FIELDS.len() {
        fields[index] = OPERAND_FIELDS[index];
        index += 1;
    }
    fields
};
const MISSION_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&OPERAND_FIELDS, MISSION_ROW).expect("valid mission layout");

fn word<const N: usize>(row: &[u8], at: usize) -> [u8; N] {
    row[at..at + N].try_into().expect("fixed mission field")
}

pub fn read_missions(
    memory: &impl Memory,
    base: usize,
    missions: &[usize],
    output: &mut [Mission],
) -> Result<bool, &'static str> {
    read_missions_with_spotting(
        memory,
        base,
        missions,
        None,
        &mut Default::default(),
        output,
    )
}

pub fn read_missions_with_spotting(
    memory: &impl Memory,
    base: usize,
    missions: &[usize],
    execution: Option<&[cair_wing::fuel_inputs::Inputs]>,
    spotting: &mut patrol::SpottingFactors,
    output: &mut [Mission],
) -> Result<bool, &'static str> {
    if execution.is_some_and(|execution| execution.len() != missions.len()) {
        return Err("air mission execution batch size invalid");
    }
    read_missions_inner(memory, base, missions, execution, spotting, output)
}

fn read_missions_inner(
    memory: &impl Memory,
    base: usize,
    missions: &[usize],
    execution: Option<&[cair_wing::fuel_inputs::Inputs]>,
    spotting: &mut patrol::SpottingFactors,
    output: &mut [Mission],
) -> Result<bool, &'static str> {
    if missions.len() > MISSION_BATCH || output.len() != missions.len() {
        return Err("air mission batch size invalid");
    }
    let mut rows = [0_u8; MISSION_BATCH * MISSION_ROW];
    let rows = &mut rows[..missions.len() * MISSION_ROW];
    let fields = if execution.is_some() {
        &MISSION_FIELDS[..MISSION_FIELDS.len() - 1]
    } else {
        &MISSION_FIELDS[..]
    };
    let layout = RecordLayout::new(fields, MISSION_ROW).expect("valid mission execution layout");
    let gathered = memory.copy_records(RecordSources::Pointers(missions), &layout, rows)
        == missions.len() * fields.len();
    if !gathered {
        engine_native_memory::batch_fallback::record(engine_native_memory::batch_fallback::Batch::MissionInputs);
        if memory.copy_records(RecordSources::Pointers(missions), &MISSION_LAYOUT, rows)
            != missions.len() * MISSION_LAYOUT.field_count()
        {
            return Err("air mission operands unreadable");
        }
    }
    let identity = vtable(base, air_mission::VTABLE_RVA)?;
    for (index, ((mission, row), &pointer)) in output
        .iter_mut()
        .zip(rows.chunks_exact(MISSION_ROW))
        .zip(missions)
        .enumerate()
    {
        if u64::from_le_bytes(word(row, 0)) != identity {
            return Err("air mission identity mismatch");
        }
        *mission = Mission {
            current_type: if let Some(execution) = execution {
                execution[index].current_type.map(|value| value as u32)
            } else if gathered {
                Some(u32::from_le_bytes(word(row, 64)))
            } else {
                pointer
                    .checked_add(air_mission::CURRENT_TYPE)
                    .and_then(|at| read(memory, at))
            },
            effective_aircraft: execution.and_then(|rows| rows[index].effective_aircraft),
            normalization: None,
            interception_alert_gate: if gathered {
                Some(i32::from_le_bytes(word(row, 52)) > 1)
            } else {
                pointer
                    .checked_add(INTERCEPTION_TRACE_COUNT)
                    .and_then(|at| read::<i32>(memory, at))
                    .map(|count| count > 1)
            },
            cas_ratio_raw: if gathered {
                Some(i64::from_le_bytes(word(row, 56)))
            } else {
                pointer
                    .checked_add(CAS_RATIO)
                    .and_then(|at| read(memory, at))
            },
            coverage_raw: i64::from_le_bytes(word(row, 32)),
            reassignment_penalty_raw: i64::from_le_bytes(word(row, 40)),
            last_target_province: i32::from_le_bytes(word(row, 48)),
            reached: Array::from_header(word(row, 16), REACHED_ENTRY)
                .ok_or("air mission reached vector invalid")?,
            region_pointer: usize::try_from(u64::from_le_bytes(word(row, 8)))
                .map_err(|_| "air mission region pointer overflow")?,
        };
    }
    if execution.is_none() {
        read_effective_aircraft(memory, missions, output);
    }
    for (&pointer, mission) in missions.iter().zip(output.iter_mut()) {
        if let (Some(mask), Some(count)) = (mission.current_type, mission.effective_aircraft)
            && mask != 0
            && count != 0
        {
            mission.normalization = Some(normalization(
                memory,
                base,
                pointer,
                mask,
                count,
                spotting.admits(memory, base, mask).unwrap_or(false),
            ));
        }
    }
    Ok(gathered)
}

fn read_effective_aircraft(memory: &impl Memory, missions: &[usize], output: &mut [Mission]) {
    const FIELDS: [RecordField; 1] = [RecordField {
        source_offset: air_mission::EFFECTIVE_AIRCRAFTS,
        destination_offset: 0,
        len: 4,
    }];
    const LAYOUT: RecordLayout<'static> =
        RecordLayout::new(&FIELDS, 4).expect("valid executing aircraft layout");
    let mut pointers = [0; MISSION_BATCH];
    let mut indices = [0; MISSION_BATCH];
    let mut count = 0;
    for (index, (&pointer, row)) in missions.iter().zip(output.iter()).enumerate() {
        if row.current_type.is_some_and(|mask| mask != 0) {
            pointers[count] = pointer;
            indices[count] = index;
            count += 1;
        }
    }
    if count == 0 {
        return;
    }
    let mut words = [0_u8; MISSION_BATCH * 4];
    let copied = memory.copy_records(
        RecordSources::Pointers(&pointers[..count]),
        &LAYOUT,
        &mut words[..count * 4],
    );
    for at in 0..count {
        output[indices[at]].effective_aircraft = if at < copied {
            Some(i32::from_le_bytes(word(&words, at * 4)))
        } else if at == copied {
            None
        } else {
            pointers[at]
                .checked_add(air_mission::EFFECTIVE_AIRCRAFTS)
                .and_then(|address| read(memory, address))
        };
    }
}

pub const DEFINITION_BATCH: usize = 64;
const POOL_DEFINITION: [RecordField; 1] = [RecordField {
    source_offset: engine_native_parts::cair_wing_pool::DEFINITION,
    destination_offset: 0,
    len: 8,
}];
const POOL_DEFINITION_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&POOL_DEFINITION, 8).expect("valid pool definition layout");
const DEFINITION_FIELDS: [RecordField; 2] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: csub_unit_definition::AIR_FLAGS,
        destination_offset: 8,
        len: 8,
    },
];
const DEFINITION_LAYOUT: PosternLayout = PosternLayout::new(
    &DEFINITION_FIELDS,
    &postern_fields(DEFINITION_FIELDS, csub_unit_definition::MAXIMUM_SPEED),
    16,
);

pub fn definition_air_flags_gathered(
    memory: &impl Memory,
    base: usize,
    pools: &[usize],
    output: &mut [u64],
) -> usize {
    let count = pools.len().min(output.len()).min(DEFINITION_BATCH);
    let read = gather_definitions(memory, base, &pools[..count], output);
    if read < count {
        engine_native_memory::batch_fallback::record(engine_native_memory::batch_fallback::Batch::PoolDefinitions);
    }
    read
}

fn gather_definitions(
    memory: &impl Memory,
    base: usize,
    pools: &[usize],
    output: &mut [u64],
) -> usize {
    let count = pools.len();
    let mut pointers = [0_u8; DEFINITION_BATCH * 8];
    let read = memory.copy_records(
        RecordSources::Pointers(&pools[..count]),
        &POOL_DEFINITION_LAYOUT,
        &mut pointers[..count * 8],
    );
    let mut definitions = [0_usize; DEFINITION_BATCH];
    for (definition, pointer) in definitions[..read].iter_mut().zip(pointers.chunks_exact(8)) {
        *definition = u64::from_le_bytes(pointer.try_into().unwrap()) as usize;
    }
    let mut records = [0_u8; DEFINITION_BATCH * 16];
    let read = memory.copy_records(
        RecordSources::Pointers(&definitions[..read]),
        DEFINITION_LAYOUT.current(),
        &mut records[..read * 16],
    ) / DEFINITION_FIELDS.len();
    let (Ok(real), Ok(null)) = (
        vtable(base, csub_unit_definition::VTABLE_RVA),
        vtable(base, csub_unit_definition::NULL_VTABLE_RVA),
    ) else {
        return 0;
    };
    for (index, record) in records[..read * 16].chunks_exact(16).enumerate() {
        output[index] = match u64::from_le_bytes(record[..8].try_into().unwrap()) {
            identity if identity == real => u64::from_le_bytes(record[8..].try_into().unwrap()),
            identity if identity == null => 0,
            _ => return index,
        };
    }
    read
}

pub fn definition_air_flags(
    memory: &impl Memory,
    base: usize,
    pool: usize,
) -> Result<u64, &'static str> {
    let definition = pointer(memory, pool, engine_native_parts::cair_wing_pool::DEFINITION)?;
    match field::<u64>(memory, definition, 0)? {
        real if real == vtable(base, csub_unit_definition::VTABLE_RVA)? => {
            field(memory, definition, engine_sites::after_strength(csub_unit_definition::AIR_FLAGS))
        }
        null if null == vtable(base, csub_unit_definition::NULL_VTABLE_RVA)? => Ok(0),
        _ => Err("air wing pool definition identity mismatch"),
    }
}

pub fn read_reached(
    memory: &impl Memory,
    reached: Array,
    output: &mut [u32],
) -> Result<(), &'static str> {
    if output.len() != reached.count as usize {
        return Err("air mission reached buffer size differs from its count");
    }
    let mut entries = [0_u8; 64 * REACHED_ENTRY];
    for (batch, ids) in output.chunks_mut(64).enumerate() {
        let at = reached
            .element((batch * 64) as u32, REACHED_ENTRY)
            .ok_or("air mission reached address overflow")?;
        let bytes = &mut entries[..ids.len() * REACHED_ENTRY];
        if !read_slice(memory, at, bytes) {
            return Err("air mission reached provinces unreadable");
        }
        for (id, entry) in ids.iter_mut().zip(bytes.chunks_exact(REACHED_ENTRY)) {
            *id = u32::from_le_bytes(entry[..4].try_into().unwrap());
        }
    }
    Ok(())
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Container {
    pub capacity_raw: i64,
    pub supply_raw: i64,
    pub fuel_demand_raw: i64,
    pub fuel_allocated_raw: i64,
}

pub fn country_containers(memory: &impl Memory, air_base: usize) -> Result<Array, &'static str> {
    air_base
        .checked_add(cair_base::COUNTRY_CONTAINERS)
        .and_then(|at| Array::read(memory, at, 8))
        .ok_or("air base country containers invalid")
}

pub fn read_container<M: Memory>(
    memory: &M,
    base: usize,
    containers: Array,
    slot: u32,
    countries: &ccountry::Reader<'_, M>,
) -> Result<Option<Container>, &'static str> {
    let entry = containers
        .element(slot, 8)
        .ok_or("air base country container outside its array")?;
    let container = pointer(memory, entry, 0)?;
    if container == 0 {
        return Ok(None);
    }
    let at = |offset: usize| container.checked_add(offset).unwrap_or(0);
    let [
        mut identity,
        mut supply,
        mut capacity,
        mut demand,
        mut allocated,
    ] = [[0_u8; 8]; 5];
    let mut owner = [0_u8; 4];
    if memory.copy_scattered(
        [
            container,
            at(ccountry_air_container::SUPPLY_RATIO_RAW),
            at(ccountry_air_container::COUNTRY),
            at(ccountry_air_container::SORTIE_CAPACITY_FACTOR_RAW),
            at(ccountry_air_container::FUEL_DEMAND_RAW),
            at(ccountry_air_container::FUEL_ALLOCATED_RAW),
        ],
        &mut [
            &mut identity,
            &mut supply,
            &mut owner,
            &mut capacity,
            &mut demand,
            &mut allocated,
        ],
    ) != 6
    {
        return Err("air base country container unreadable");
    }
    let owner = u32::from_le_bytes(owner);
    if u64::from_le_bytes(identity) != vtable(base, ccountry_air_container::VTABLE_RVA)?
        || owner == 0
        || countries.link(owner)? != Some(slot)
    {
        return Err("air base country container identity mismatch");
    }
    Ok(Some(Container {
        capacity_raw: i64::from_le_bytes(capacity),
        supply_raw: i64::from_le_bytes(supply),
        fuel_demand_raw: i64::from_le_bytes(demand),
        fuel_allocated_raw: i64::from_le_bytes(allocated),
    }))
}

pub fn weather_regions(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<Array, &'static str> {
    weather_regions_from_manager(memory, weather_manager(memory, base, game_state)?)
}

pub fn weather_manager(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<usize, &'static str> {
    let manager = pointer(memory, game_state, cgame_state::WEATHER_MANAGER)?;
    if manager == 0
        || field::<u64>(memory, manager, 0)? != vtable(base, cweather_manager::VTABLE_RVA)?
    {
        return Err("weather manager identity mismatch");
    }
    Ok(manager)
}

pub fn weather_regions_from_manager(
    memory: &impl Memory,
    manager: usize,
) -> Result<Array, &'static str> {
    manager
        .checked_add(cweather_manager::REGIONS)
        .and_then(|at| Array::read(memory, at, sweather_per_region::STRIDE))
        .ok_or("weather regions invalid")
}

pub fn weather_modifier(
    memory: &impl Memory,
    base: usize,
    regions: Array,
    region: u32,
) -> Result<engine_native_memory::modifier_cache::Value, &'static str> {
    let record = regions
        .element(region, sweather_per_region::STRIDE)
        .ok_or("weather region outside its array")?;
    let mut identity = [0_u8; 12];
    if !read_slice(memory, record, &mut identity)
        || u64::from_le_bytes(identity[..8].try_into().unwrap())
            != vtable(base, sweather_per_region::VTABLE_RVA)?
        || u32::from_le_bytes(identity[8..].try_into().unwrap()) != region
    {
        return Err("weather region identity mismatch");
    }
    modifier_accumulator::lookup_at(
        memory,
        record + sweather_per_region::MODIFIERS,
        SORTIE_MODIFIER_KEY,
    )
}

pub fn country_modifier(
    memory: &impl Memory,
    country: usize,
) -> Result<engine_native_memory::modifier_cache::Value, &'static str> {
    modifier_accumulator::lookup_at(
        memory,
        country
            .checked_add(engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)
            .ok_or("country modifier address overflow")?,
        SORTIE_MODIFIER_KEY,
    )
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ModifierMetadata {
    pub flags: u32,
    pub feature_selector: u32,
    pub callback_kind: u8,
}

pub fn read_modifier_metadata(
    memory: &impl Memory,
    base: usize,
) -> Result<ModifierMetadata, &'static str> {
    let definitions = usize::try_from(global::<u64>(memory, base, modifier_definition::TABLE_RVA)?)
        .map_err(|_| "map sortie pointer overflow")?;
    if definitions == 0 {
        return Err("modifier definitions absent");
    }
    let metadata = definitions + SORTIE_MODIFIER_KEY as usize * modifier_definition::STRIDE;
    let feature_selector = field(memory, metadata, modifier_definition::FEATURE_SELECTOR)?;
    let callback_kind = if feature_selector == 0 {
        0
    } else {
        match global::<u64>(memory, base, modifier_definition::ELIGIBILITY_CALLBACK_RVA)? {
            0 => 0,
            getter
                if getter == vtable(base, modifier_definition::ELIGIBILITY_FLAGS_GETTER_RVA)? =>
            {
                1
            }
            _ => return Err("modifier eligibility callback unsupported"),
        }
    };
    Ok(ModifierMetadata {
        flags: field(memory, metadata, modifier_definition::FLAGS)?,
        feature_selector,
        callback_kind,
    })
}

pub fn efficiency_overrides_fallible(
    memory: &impl Memory,
    base: usize,
    mut visit: impl FnMut(u32, i64) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let overrides = engine_sites::at(base, EFFICIENCY_OVERRIDES_RVA)
        .and_then(|at| Array::read(memory, at, OVERRIDE_ENTRY))
        .ok_or("sortie efficiency overrides invalid")?;
    let mut entries = [0_u8; 64 * OVERRIDE_ENTRY];
    for first in (0..overrides.count).step_by(64) {
        let count = (overrides.count - first).min(64);
        let bytes = &mut entries[..count as usize * OVERRIDE_ENTRY];
        let at = overrides
            .element(first, OVERRIDE_ENTRY)
            .ok_or("sortie efficiency override address overflow")?;
        if !read_slice(memory, at, bytes) {
            return Err("sortie efficiency overrides unreadable");
        }
        for entry in bytes.chunks_exact(OVERRIDE_ENTRY) {
            visit(
                u32::from_le_bytes(entry[..4].try_into().unwrap()),
                i64::from_le_bytes(entry[8..].try_into().unwrap()),
            )?;
        }
    }
    Ok(())
}

pub fn detection_overrides(
    memory: &impl Memory,
    base: usize,
    output: &mut Vec<(u32, i64)>,
) -> Result<(), &'static str> {
    output.clear();
    let array = engine_sites::at(base, DETECTION_OVERRIDES_RVA)
        .and_then(|at| Array::read(memory, at, OVERRIDE_ENTRY))
        .ok_or("Air detection override vector header unreadable")?;
    engine_allocation::reserve_exact(output, array.count as usize)
        .map_err(|_| "Air detection override allocation failed")?;
    let mut bytes = [0_u8; 64 * OVERRIDE_ENTRY];
    for first in (0..array.count).step_by(64) {
        let count = (array.count - first).min(64);
        let source = array
            .element(first, OVERRIDE_ENTRY)
            .ok_or("Air detection override vector extent invalid")?;
        let bytes = &mut bytes[..count as usize * OVERRIDE_ENTRY];
        if !memory.copy(source, bytes) {
            return Err("Air detection override vector entry unreadable");
        }
        for row in bytes.chunks_exact(OVERRIDE_ENTRY) {
            output.push((
                u32::from_le_bytes(row[..4].try_into().unwrap()),
                i64::from_le_bytes(row[8..16].try_into().unwrap()),
            ));
        }
    }
    output.sort_unstable_by_key(|row| row.0);
    if output.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err("Air detection override vector repeats a country");
    }
    Ok(())
}

pub fn count_volunteer_hosts(memory: &impl Memory, country: usize) -> Result<usize, &'static str> {
    volunteer_hosts_buffer(memory, country, Buffer::Count)
}

pub fn volunteer_hosts(
    memory: &impl Memory,
    country: usize,
    output: &mut Vec<u32>,
) -> Result<usize, &'static str> {
    volunteer_hosts_buffer(memory, country, Buffer::Growing(output))
}

fn volunteer_hosts_buffer(
    memory: &impl Memory,
    country: usize,
    mut output: Buffer<'_, u32>,
) -> Result<usize, &'static str> {
    let hosts = country
        .checked_add(ccountry::VOLUNTEER_HOSTS)
        .and_then(|at| Array::read(memory, at, 4))
        .ok_or("country volunteer hosts invalid")?;
    output.ensure(hosts.count as usize)?;
    if let Some(output) = output.get_mut(..hosts.count as usize) {
        engine_native_memory::cpdx_array::copy_u32s(memory, hosts, output, "country volunteer hosts unreadable")?;
    }
    Ok(hosts.count as usize)
}

pub fn storage_demand(
    memory: &impl Memory,
    base: usize,
    state: usize,
) -> Result<[usize; 4], &'static str> {
    let countries = ccountry::Reader::new(memory, base, state)?;
    let mut hosts = 0;
    for slot in 1..countries.arrays()[0].count {
        if let Some(country) = countries.at(slot)? {
            hosts = hosts.max(count_volunteer_hosts(memory, country.pointer)?);
        }
    }
    let mut missions = 0usize;
    let mut reached = 0usize;
    engine_native_air::cstrategic_air::visit(memory, base, state, |root| {
        let active = root
            .address
            .checked_add(engine_native_air::cstrategic_air::ALL_ACTIVE_MISSIONS)
            .and_then(|at| Array::read(memory, at, 8))
            .ok_or("sortie sizing active missions invalid")?;
        missions = missions
            .checked_add(active.count as usize)
            .ok_or("sortie sizing mission count overflow")?;
        engine_native_memory::cpdx_array::pointers(
            memory,
            active,
            "sortie sizing mission pointer unreadable",
            |_, mission| {
                if mission == 0
                    || read::<u64>(memory, mission) != Some(vtable(base, air_mission::VTABLE_RVA)?)
                {
                    return Err("sortie sizing mission identity mismatch");
                }
                let header = mission
                    .checked_add(air_mission::REACHED_PROVINCES_DATA)
                    .and_then(|at| Array::read(memory, at, REACHED_ENTRY))
                    .ok_or("sortie sizing reached vector invalid")?;
                reached = reached
                    .checked_add(header.count as usize)
                    .ok_or("sortie sizing reached count overflow")?;
                Ok(())
            },
        )
    })?;
    let overrides = engine_sites::at(base, EFFICIENCY_OVERRIDES_RVA)
        .and_then(|at| Array::read(memory, at, OVERRIDE_ENTRY))
        .ok_or("sortie sizing efficiency overrides invalid")?;
    Ok([missions, reached, hosts, overrides.count as usize])
}
