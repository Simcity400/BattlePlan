#[cfg(test)]
#[global_allocator]
static ALLOCATOR: engine_allocation::test_support::DeniedAllocator =
    engine_allocation::test_support::DeniedAllocator;

pub mod camera_root;
pub mod ccountry_characters;
pub mod ccountry_leader;
pub mod ccurrent_autonomy_status;
pub mod cdynamic_modifier_container;
pub use engine_native::cdiplomacy_status;
pub mod cdoctrine_folder_template;
pub mod cdoctrine_sharing_status;
#[cfg(test)]
mod cfaction_companions_tests;
pub mod cfaction_program_status;
pub mod cfaction_rule_status;
pub use engine_native_parts::{cgame_gui, cgui};
pub mod character_leader_node;
pub mod character_portrait_entry;
pub mod character_portraits;
pub mod chuman;
pub mod cpolitical_party;
pub mod cpolitical_status;
pub mod cthreat_source;
pub mod ctechnology_sharing_faction;
pub mod cworld_threat;
pub use engine_native_parts::{equipment_module_entry, equipment_upgrade_entry};
pub mod modifier_breakdown;
pub use engine_native::portrait_cache;
