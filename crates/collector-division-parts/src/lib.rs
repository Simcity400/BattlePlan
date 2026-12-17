
use collector_certificates::watch_registry;
use collector_hooks::hook;
use collector_memory::read_accounting;
use collector_memory::terminal as allocation;
use collector_primitives::clock;
use collector_primitives::table_capture;
use collector_projection::table_conversion;
use collector_status::status;
use collector_timing::hook_timing;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod army_stat_changes;
pub mod attack_stats;
pub mod dig_in;
mod division_experience;
pub mod division_land;
pub mod observations;
pub mod supply_inputs;
pub mod unit_combat_references;

pub mod division_history;

pub mod panel_sources;

mod panel_operand_hooks;
