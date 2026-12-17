use collector_extended_support::outcomes::failed_capture;
use collector_logistics::logistics_balance;
use collector_memory::read_accounting;
use collector_primitives::clock;
use collector_primitives::country_slots as country_scale;
use collector_primitives::table_capture;
use collector_projection::table_conversion;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod country_factories;
pub mod country_tactic_unlocks;
pub mod doctrines;
pub mod faction_theatres;
pub mod logistics;
pub mod modifier_definitions;
pub mod state_building_inputs;
