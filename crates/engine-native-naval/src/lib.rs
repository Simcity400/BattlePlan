#[cfg(test)]
#[global_allocator]
static ALLOCATOR: engine_allocation::test_support::DeniedAllocator =
    engine_allocation::test_support::DeniedAllocator;

pub use engine_native::clast_target_info;
pub use engine_native::cnaval_unit_transfer;
pub mod cnaval_base;
pub use engine_native::cstrategic_navy;
pub use engine_native::cstrategic_navy_manager;
pub use engine_native::naval_air_details;
pub use engine_native::naval_air_efficiency_inputs;
pub use engine_native::naval_combat_air_hit;
pub use engine_native::naval_combat_details;
pub use engine_native::naval_combat_hit;
pub use engine_native::naval_combat_summary_inputs;
pub use engine_native::naval_commander_inputs;
pub mod naval_management;
pub use engine_native::naval_member_details;
pub mod naval_mine_inputs;
pub mod naval_mission_inputs;
pub mod naval_patrol_inputs;
pub use engine_native::naval_ship_modifier_inputs;
pub use engine_native::naval_side_details;
pub mod csunk_ship_info;
pub mod country_naval_movement_inputs;
pub mod naval_modifier_trees;
