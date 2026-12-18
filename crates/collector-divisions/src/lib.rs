#![recursion_limit = "512"]

use collector_memory::read_accounting;
use collector_memory::terminal as allocation;
use collector_primitives::clock;
use collector_primitives::table_capture;
use collector_projection::table_conversion;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub use collector_observers::army_stat_changes;
pub mod attack_stats;
pub mod dig_in;
pub mod division_census;
mod division_experience;
pub mod division_history;
pub mod division_land;
pub mod extended;
pub mod observations;
pub mod panel_sources;
#[cfg(test)]
mod test_locks;
pub use collector_unit_inputs::{supply_inputs, unit_combat_references};
pub use collector_orders::{orders, orders_parts};
pub mod province_unit_changes;

#[cfg(any(test, feature = "test-support"))]
#[path = "../../engine-visibility/tests/native/support/unit_world.rs"]
pub mod unit_fixture;

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;

#[cfg(test)]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static TEST_THREAD_STACK: unsafe extern "C" fn() = collector_test_support::reserve_test_stack;

#[cfg(any(test, feature = "test-support"))]
pub mod census_test_fixture;
