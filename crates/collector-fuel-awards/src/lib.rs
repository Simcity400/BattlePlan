
#[cfg(all(windows, feature = "callback_profile"))]
use collector_status::status;
#[cfg(windows)]
use {
    collector_hooks::hook,
    collector_observers::output_log,
    collector_primitives::{country_slots as country_scale, raw_memory, table_capture, world_lifetime},
    collector_timing::hook_timing,
};

mod entries;
#[cfg(not(windows))]
pub mod fuel_awards {
    pub use crate::entries::Entry;
}
#[cfg(windows)]
pub mod fuel_awards;
pub mod tables;

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;

#[cfg(all(test, windows))]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static TEST_THREAD_STACK: unsafe extern "C" fn() = collector_test_support::reserve_test_stack;
