
#[cfg(windows)]
use {
    collector_memory::read_accounting,
    collector_primitives::{clock, country_slots as country_scale, raw_memory, table_capture},
    collector_projection::{projection, table_conversion},
    collector_raw::raw,
};
#[cfg(test)]
use collector_test_support as _;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
#[cfg(windows)]
pub mod economy;
#[cfg(windows)]
pub mod fuel_demand;
pub mod supply;

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;

#[cfg(all(test, windows))]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static TEST_THREAD_STACK: unsafe extern "C" fn() = collector_test_support::reserve_test_stack;
