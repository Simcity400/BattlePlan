
use collector_combat::combat_details;
use collector_memory::read_accounting;
use collector_memory::terminal as allocation;
use collector_observers::naval_tree_changes;
use collector_primitives::clock;
use collector_primitives::table_capture;
use collector_projection::table_conversion;
use collector_status::status;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod naval_combat_sources;
pub mod naval_details;
pub mod naval_result_details;
pub mod naval_trees;
