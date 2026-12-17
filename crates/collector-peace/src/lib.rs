
use collector_extended_support::outcomes::elapsed;
use collector_hooks::hook;
use collector_memory::read_accounting;
use collector_primitives::clock::qpc;
use collector_status::status;
use collector_timing::hook_timing;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod peace_bids;
#[cfg(test)]
#[path = "../../engine-peace/tests/native/support/peace_world.rs"]
pub mod peace_fixture;
#[cfg(test)]
mod peace_settlement_tests;
pub mod peace_settlements;
pub mod tables;

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;

#[cfg(test)]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static TEST_THREAD_STACK: unsafe extern "C" fn() = collector_test_support::reserve_test_stack;
