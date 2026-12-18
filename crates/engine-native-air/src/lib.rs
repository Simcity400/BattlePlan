#[cfg(test)]
#[global_allocator]
static ALLOCATOR: engine_allocation::test_support::DeniedAllocator =
    engine_allocation::test_support::DeniedAllocator;

pub mod air_fuel_inputs;
pub use engine_native_parts::air_mission;
pub mod air_power_menu;
pub mod cace;
pub mod cair_base;
pub mod cair_regional_mission;
pub mod cair_wing;
pub use engine_native_parts::ccountry_air_container;
pub use engine_native::ccountry_raid_status;
pub mod command_inputs;
pub mod craid_instance;
pub mod craid_source;
pub mod craid_system;
pub use engine_native::craid_target;
pub use engine_native::cstrategic_air;
pub use engine_native_parts::cstrategic_air_manager;
pub mod game_score_inputs;
pub use engine_native::raid_database;
pub mod raid_equipment;
pub mod raid_launch_inputs;
pub use engine_native_parts::raid_location_scope_layout;
pub mod raid_speed_inputs;
pub mod raid_tooltip_operands;
pub mod transport_spotting_graph;
