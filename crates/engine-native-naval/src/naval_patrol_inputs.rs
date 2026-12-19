use engine_native_memory::{Memory, read};
use engine_native::{cfleet, ctask_force, cunit};
use engine_native_parts::cnaval_mission;

pub const CHANCE: usize = 0x78;
pub const PROGRESS: usize = 0x80;
pub const TARGET: usize = 0x88;
pub const SURFACE_DETECTION: usize = 0x138;
pub const CARRIER_DETECTION: usize = 0x160;
pub const SUBMARINE_DETECTION: usize = 0x140;
pub const CARRIER_SUBMARINE_DETECTION: usize = 0x158;
pub const SURFACE_VISIBILITY: usize = 0x148;
pub const SUBMARINE_VISIBILITY: usize = 0x150;
pub const FORMATION_CLASS: usize = 0x4b8;
pub const RADAR_CACHE: usize = 0x20;
pub const AIR_CACHE: usize = 0x28;
pub const SAVE_TOKENS: [engine_sites::FixedToken; 3] = [
    engine_sites::FixedToken::PatrolTarget,
    engine_sites::FixedToken::NavalMissionSpotting,
    engine_sites::FixedToken::PatrolSpottingChance,
];
pub const CACHE_SAVE_TOKENS: [engine_sites::FixedToken; 2] = [
    engine_sites::FixedToken::PatrolRadarCache,
    engine_sites::FixedToken::PatrolAirCache,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Operands {
    pub target: Option<u64>,
    pub target_live: Option<u32>,
    pub progress: Option<i64>,
    pub chance: Option<i64>,
    pub surface_detection: Option<i64>,
    pub carrier_detection: Option<i64>,
    pub submarine_detection: Option<i64>,
    pub carrier_submarine_detection: Option<i64>,
    pub surface_visibility: Option<i64>,
    pub submarine_visibility: Option<i64>,
    pub formation_class: Option<i32>,
    pub radar_cache: Option<i64>,
    pub air_cache: Option<i64>,
}

pub fn read_header(
    memory: &impl Memory,
    base: usize,
    visit: cfleet::TaskForceVisit,
) -> Result<[u8; 16], &'static str> {
    let mission = visit
        .task
        .checked_add(ctask_force::NAVAL_MISSION)
        .ok_or("patrol mission address overflow")?;
    let header = read::<[u8; 16]>(memory, mission).ok_or("patrol mission header unreadable")?;
    authenticate_header(base, visit, &header)?;
    Ok(header)
}
fn authenticate_header(
    base: usize,
    visit: cfleet::TaskForceVisit,
    header: &[u8; 16],
) -> Result<(), &'static str> {
    let identity = u64::from_le_bytes(header[..8].try_into().expect("mission identity"));
    let task = u64::from_le_bytes(header[8..].try_into().expect("mission backlink"));
    if Some(identity) != engine_sites::at(base, cnaval_mission::VTABLE_RVA).map(|at| at as u64)
        || task != visit.task as u64
    {
        return Err("patrol mission identity or backlink invalid");
    }
    Ok(())
}
pub fn read_owner(
    memory: &impl Memory,
    base: usize,
    visit: cfleet::TaskForceVisit,
    header: Result<[u8; 16], &'static str>,
) -> Result<u32, &'static str> {
    authenticate_header(base, visit, &header?)?;
    visit
        .task
        .checked_add(ctask_force::NAVAL_MISSION)
        .and_then(|at| at.checked_add(crate::naval_mission_inputs::MISSION_OWNER))
        .and_then(|at| read(memory, at))
        .ok_or("patrol mission owner unreadable")
}

pub fn read_member_observed_stats(
    memory: &impl Memory,
    base: usize,
    visit: cfleet::TaskForceVisit,
    original_header: Option<Result<[u8; 16], &'static str>>,
    original_stats: Option<Result<usize, &'static str>>,
    convoy_demand: bool,
    resolver: &mut engine_native::creference_registry::ScopedResolver,
) -> Operands {
    read_with(
        memory,
        base,
        visit,
        original_header,
        original_stats,
        convoy_demand,
        |reference| resolver.resolve(memory, reference),
    )
}

fn read_with(
    memory: &impl Memory,
    base: usize,
    visit: cfleet::TaskForceVisit,
    original_header: Option<Result<[u8; 16], &'static str>>,
    original_stats: Option<Result<usize, &'static str>>,
    convoy_demand: bool,
    resolve: impl FnMut(u64) -> Result<Option<usize>, &'static str>,
) -> Operands {
    read_member_with(
        memory,
        MemberLayout {
            mission_vtable: engine_sites::at(base, cnaval_mission::VTABLE_RVA),
            surface_detection: SURFACE_DETECTION,
        },
        visit.task,
        original_header,
        original_stats,
        convoy_demand,
        resolve,
    )
}

pub struct MemberLayout {
    pub mission_vtable: Option<usize>,
    pub surface_detection: usize,
}

pub fn read_member_with(
    memory: &impl Memory,
    layout: MemberLayout,
    task: usize,
    original_header: Option<Result<[u8; 16], &'static str>>,
    original_stats: Option<Result<usize, &'static str>>,
    convoy_demand: bool,
    mut resolve: impl FnMut(u64) -> Result<Option<usize>, &'static str>,
) -> Operands {
    let mut row = Operands::default();
    let word = |pointer: usize, offset: usize| {
        pointer
            .checked_add(offset)
            .filter(|_| pointer != 0)
            .and_then(|at| read::<i64>(memory, at))
    };
    if let Some(first) = original_stats
        .unwrap_or_else(|| {
            word(task, cunit::STAT_BLOCK)
                .map(|value| value as usize)
                .ok_or("patrol stat selector unreadable")
        })
        .ok()
        .filter(|&value| value != 0)
        .and_then(|stats| stats.checked_add(layout.surface_detection))
    {
        if let Some(block) = read::<[u8; 48]>(memory, first) {
            let i64_at = |i: usize| i64::from_le_bytes(block[i * 8..i * 8 + 8].try_into().unwrap());
            row.surface_detection = Some(i64_at(0));
            row.submarine_detection = Some(i64_at(1));
            row.carrier_submarine_detection = Some(i64_at(4));
            row.carrier_detection = Some(i64_at(5));
            if convoy_demand {
                row.surface_visibility = Some(i64_at(2));
                row.submarine_visibility = Some(i64_at(3));
            }
        } else {
            let stat = |offset| word(first, offset - SURFACE_DETECTION);
            row.surface_detection = stat(SURFACE_DETECTION);
            row.carrier_detection = stat(CARRIER_DETECTION);
            row.submarine_detection = stat(SUBMARINE_DETECTION);
            row.carrier_submarine_detection = stat(CARRIER_SUBMARINE_DETECTION);
            if convoy_demand {
                row.surface_visibility = stat(SURFACE_VISIBILITY);
                row.submarine_visibility = stat(SUBMARINE_VISIBILITY);
            }
        }
    }
    if convoy_demand {
        row.formation_class = task
            .checked_add(FORMATION_CLASS)
            .and_then(|at| read(memory, at));
    }
    let Some(mission) = task.checked_add(ctask_force::NAVAL_MISSION) else {
        return row;
    };
    let header = original_header.unwrap_or_else(|| {
        read::<[u8; 16]>(memory, mission).ok_or("patrol mission header unreadable")
    });
    let Ok(header) = header else {
        return row;
    };
    let identity = u64::from_le_bytes(header[..8].try_into().expect("mission identity"));
    let owner = u64::from_le_bytes(header[8..].try_into().expect("mission backlink"));
    if Some(identity) != layout.mission_vtable.map(|at| at as u64) || owner != task as u64 {
        return row;
    }
    if convoy_demand {
        if let Some(caches) = mission
            .checked_add(RADAR_CACHE)
            .and_then(|at| read::<[u8; 16]>(memory, at))
        {
            row.radar_cache = Some(i64::from_le_bytes(caches[0..8].try_into().unwrap()));
            row.air_cache = Some(i64::from_le_bytes(caches[8..16].try_into().unwrap()));
        } else {
            row.radar_cache = word(mission, RADAR_CACHE);
            row.air_cache = word(mission, AIR_CACHE);
        }
    }
    if let Some(tail) = mission
        .checked_add(CHANCE)
        .and_then(|at| read::<[u8; 24]>(memory, at))
    {
        let chance = i64::from_le_bytes(tail[0..8].try_into().unwrap());
        let progress = i64::from_le_bytes(tail[8..16].try_into().unwrap());
        let target = i64::from_le_bytes(tail[16..24].try_into().unwrap()) as u64;
        row.target = Some(target);
        if target == 0 {
            row.target_live = Some(0);
        } else {
            row.target_live = resolve(target)
                .ok()
                .map(|pointer| u32::from(pointer.is_some()));
        }
        if convoy_demand || target != 0 {
            row.chance = Some(chance);
            row.progress = Some(progress);
        }
    } else {
        row.target = word(mission, TARGET).map(|value| value as u64);
        if let Some(target) = row.target {
            if target == 0 {
                row.target_live = Some(0);
            } else {
                row.target_live = resolve(target)
                    .ok()
                    .map(|pointer| u32::from(pointer.is_some()));
            }
        }
        if convoy_demand || row.target.is_some_and(|target| target != 0) {
            row.progress = word(mission, PROGRESS);
            row.chance = word(mission, CHANCE);
        }
    }
    row
}

#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub leader: u64,
    pub headquarters: Result<usize, &'static str>,
    pub local_detection: Option<engine_native_memory::modifier_cache::Value>,
    pub region: Option<u32>,
}

#[cfg(test)]
pub fn read_context(
    memory: &impl Memory,
    base: usize,
    visit: cfleet::TaskForceVisit,
    headquarters: engine_native_memory::walk::Buffer<'_, u64>,
) -> Context {
    read_context_with_location(memory, base, visit, None, headquarters)
}

pub fn read_context_with_location(
    memory: &impl Memory,
    base: usize,
    visit: cfleet::TaskForceVisit,
    original_location: Option<Result<usize, &'static str>>,
    mut headquarters: engine_native_memory::walk::Buffer<'_, u64>,
) -> Context {
    let mut result = Context {
        leader: visit.leader,
        headquarters: Err("patrol headquarters unreadable"),
        local_detection: None,
        region: None,
    };
    let at = |offset| visit.task.checked_add(offset);
    let location = original_location
        .unwrap_or_else(|| {
            at(cunit::LOCATION)
                .and_then(|at| read::<u64>(memory, at))
                .map(|value| value as usize)
                .ok_or("patrol location selector unreadable")
        })
        .ok();
    if let Some(location) = location {
        if location == 0 {
            result.region = Some(0);
            result.local_detection = Some(Default::default());
        } else {
            result.region = (|| {
                if read::<u64>(memory, location)
                    != engine_sites::at(base, engine_native::cprovince::VTABLE_RVA).map(|at| at as u64)
                {
                    return None;
                }
                let region = location
                    .checked_add(engine_native::cprovince::STRATEGIC_REGION)
                    .and_then(|at| read::<u64>(memory, at))?;
                engine_native::cstrategic_region::id(memory, base, region as usize)
                    .ok()
                    .flatten()
            })();
            let mut value = [engine_native_memory::modifier_cache::Value::default(); 1];
            result.local_detection = at(engine_native::ctask_force::mission_layout::LOCAL_MODIFIERS)
                .and_then(|at| {
                    engine_native::modifier_accumulator::lookup_many_at(
                        memory,
                        at,
                        &[engine_executable::modifier_keys::NAVAL_DETECTION],
                        &mut value,
                    )
                    .ok()
                })
                .map(|()| value[0]);
        }
    }
    result.headquarters = (|| {
        let roots = at(ctask_force::ATTACHED_HEADQUARTERS)
            .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, 8))
            .ok_or("patrol headquarters vector invalid")?;
        let count = roots.count as usize;
        headquarters.ensure(count)?;
        let Some(output) = headquarters.get_mut(..count) else {
            return Err("patrol headquarters arena too small");
        };
        engine_native_memory::cpdx_array::pointers(
            memory,
            roots,
            "patrol headquarters reference unreadable",
            |index, pointer| {
                if pointer == 0 {
                    return Err("patrol headquarters entry is null");
                }
                let commander = pointer
                    .checked_add(engine_native::ctask_force::mission_layout::HEADQUARTERS_COMMANDER)
                    .and_then(|at| read::<u64>(memory, at))
                    .ok_or("patrol headquarters commander unreadable")?;
                output[index as usize] = if commander == 0 {
                    0
                } else {
                    (commander as usize)
                        .checked_add(engine_native::ctask_force::mission_layout::COMMANDER_CHARACTER)
                        .and_then(|at| read::<u64>(memory, at))
                        .ok_or("patrol headquarters character unreadable")?
                };
                Ok(())
            },
        )?;
        Ok(count)
    })();
    result
}

#[cfg(test)]
#[path = "naval_patrol_inputs/tests.rs"]
mod tests;
