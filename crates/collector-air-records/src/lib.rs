
#[cfg(windows)]
use {
    collector_hooks::hook,
    collector_memory::read_accounting,
    collector_primitives::{clock, table_hash, world_lifetime},
    collector_projection::table_conversion,
    collector_timing::hook_timing,
};
#[cfg(test)]
use collector_test_support as _;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
#[cfg(windows)]
pub mod air_record_changes;
#[cfg(windows)]
pub mod air_records;
pub mod game_score;
pub mod projection;

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;

#[cfg(all(test, windows))]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static TEST_THREAD_STACK: unsafe extern "C" fn() = collector_test_support::reserve_test_stack;
