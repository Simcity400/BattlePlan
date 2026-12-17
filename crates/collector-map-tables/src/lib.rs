
use collector_memory::read_accounting;
use collector_primitives::clock;
use collector_primitives::country_slots as country_scale;
use collector_primitives::table_capture;
use collector_projection::table_conversion;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod battle_sounds;
pub mod map_facilities;
pub mod naval_bases;
pub mod saved_event_targets;
