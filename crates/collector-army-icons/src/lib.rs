
use collector_extended_support::outcomes::truncated_source;
use collector_memory::read_accounting;
use collector_primitives::clock;
use collector_primitives::table_capture;
use collector_production::production;
use collector_projection::table_conversion;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod army_icon_inputs;
