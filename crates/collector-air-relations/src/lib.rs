
use collector_certificates::slicing;
use collector_certificates::watch_registry;
use collector_hooks::hook;
use collector_observers::country_input_changes;
use collector_observers::war_changes;
use collector_primitives::clock;
use collector_primitives::country_slots as country_scale;
use collector_primitives::table_capture;
use collector_projection::table_conversion;
use collector_timing::hook_timing;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod air_relations;
pub mod relation_changes;
