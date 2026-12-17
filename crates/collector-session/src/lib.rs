
use collector_extended_support::outcomes::failed_capture;
use collector_memory::read_accounting;
use collector_observers::world_input_changes;
use collector_primitives::clock;
use collector_primitives::country_slots as country_scale;
use collector_primitives::table_capture;
use collector_projection::table_conversion;
use collector_raw::raw;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod map_names;
pub mod session;
