
use collector_memory::read_accounting;
use collector_memory::terminal as allocation;
use collector_naval_movement::country_naval_movement_inputs;
use collector_observers::country_input_changes;
use collector_primitives::clock;
use collector_primitives::country_slots as country_scale;
use collector_primitives::table_capture;
use collector_projection::table_conversion;
use collector_status::status;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod country_appearance;
pub mod country_counters;
pub mod reserved_visibility;
