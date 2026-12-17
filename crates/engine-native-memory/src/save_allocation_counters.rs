
use crate::{Memory, read};
use engine_sites::Rva;

pub const NEXT_ID_RVA: Rva = Rva(0x030f_f228);
pub const ID_COUNTER_RVA: Rva = Rva(0x034f_ff20);
pub const NAVY_ID: usize = 0x74c;
pub const LAND_COMBAT_ID: usize = 0x748;
pub const THEATER_GROUP_INDEX_RVA: Rva = Rva(0x030f_f22c);
pub const MILITARY_DEPLOYMENT_LINE_INDEX_RVA: Rva = Rva(0x0312_93b8);
pub const MILITARY_DEPLOYMENT_CONVEYOR_INDEX_RVA: Rva = Rva(0x0312_93bc);
pub const ORDER_INDEX_RVA: Rva = Rva(0x030f_f230);
pub const FRONT_INDEX_RVA: Rva = Rva(0x030f_f234);
pub const THEATRE_INDEX_RVA: Rva = Rva(0x030f_f238);
pub const COUNTRY_LEADER_INDEX_RVA: Rva = Rva(0x0312_9330);
pub const EQUIPMENT_VARIANT_INDEX_RVA: Rva = Rva(0x0312_9388);
pub const MULTIPLAYER_RANDOM_COUNT_RVA: Rva = Rva(0x0350_0360);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AllocationCounters {
    pub debug_current_ref_id: Option<u32>,
    pub unit: Option<i32>,
    pub order_index: Option<i32>,
    pub front_index: Option<i32>,
    pub theatre_index: Option<i32>,
    pub theater_group_index: Option<i32>,
    pub military_deployment_line_index: Option<i32>,
    pub military_deployment_conveyor_index: Option<i32>,
    pub equipment_variant_index: Option<i32>,
    pub country_leader_index: Option<i32>,
    pub navy_id: Option<i32>,
    pub land_combat_id: Option<i32>,
    pub multiplayer_random_count: Option<i32>,
}

pub fn read_counters(memory: &impl Memory, base: usize, game_state: usize) -> AllocationCounters {
    let global = |key: Rva| engine_sites::at(base, key).and_then(|at| read::<i32>(memory, at));
    let field = |offset: usize| {
        game_state
            .checked_add(offset)
            .and_then(|at| read::<i32>(memory, at))
    };
    AllocationCounters {
        debug_current_ref_id: engine_sites::at(base, ID_COUNTER_RVA)
            .and_then(|at| read::<u32>(memory, at)),
        unit: global(NEXT_ID_RVA),
        order_index: global(ORDER_INDEX_RVA),
        front_index: global(FRONT_INDEX_RVA),
        theatre_index: global(THEATRE_INDEX_RVA),
        theater_group_index: global(THEATER_GROUP_INDEX_RVA),
        military_deployment_line_index: global(MILITARY_DEPLOYMENT_LINE_INDEX_RVA),
        military_deployment_conveyor_index: global(MILITARY_DEPLOYMENT_CONVEYOR_INDEX_RVA),
        equipment_variant_index: global(EQUIPMENT_VARIANT_INDEX_RVA),
        country_leader_index: global(COUNTRY_LEADER_INDEX_RVA),
        navy_id: field(NAVY_ID),
        land_combat_id: field(LAND_COMBAT_ID),
        multiplayer_random_count: global(MULTIPLAYER_RANDOM_COUNT_RVA),
    }
}

impl AllocationCounters {
    pub fn present(&self) -> [bool; 13] {
        [
            self.debug_current_ref_id.is_some(),
            self.unit.is_some(),
            self.order_index.is_some(),
            self.front_index.is_some(),
            self.theatre_index.is_some(),
            self.theater_group_index.is_some(),
            self.military_deployment_conveyor_index.is_some(),
            self.military_deployment_line_index.is_some(),
            self.equipment_variant_index.is_some(),
            self.country_leader_index.is_some(),
            self.navy_id.is_some(),
            self.land_combat_id.is_some(),
            self.multiplayer_random_count.is_some(),
        ]
    }
}
