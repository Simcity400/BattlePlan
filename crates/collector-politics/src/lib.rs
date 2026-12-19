
#[cfg(windows)]
use {
    collector_hooks::hook,
    collector_observers::{
        country_input_changes, event_feed_observer, naval_tree_changes, political_status_changes,
        script_event_observer, war_provenance,
    },
    collector_primitives::{clock, shared_lane, table_capture},
    collector_projection::table_conversion,
    collector_status::status,
    collector_timing::hook_timing,
};
#[cfg(all(test, windows))]
use collector_test_support as test_support;

pub mod events;
pub mod politics;
#[cfg(windows)]
pub mod politics_changes;

#[cfg(all(test, windows))]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;

#[cfg(all(test, windows))]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static TEST_THREAD_STACK: unsafe extern "C" fn() = collector_test_support::reserve_test_stack;
