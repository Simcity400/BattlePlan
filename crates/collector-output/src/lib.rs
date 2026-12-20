use collector_primitives::table_capture;
#[cfg(test)]
use collector_test_support as _;
#[cfg(windows)]
use {
    collector_hooks::hook,
    collector_memory::terminal as allocation,
    collector_observers::{opinion_changes, output_log},
    collector_primitives::world_lifetime,
    collector_projection::table_conversion::unavailable,
    collector_status::status,
    collector_timing::hook_timing,
};

mod entries;
#[cfg(not(windows))]
pub use entries::{construction_ic, line_output};
#[cfg(windows)]
pub mod construction_ic;
pub mod construction_tables;
pub mod country_factories;
#[cfg(windows)]
pub mod line_output;
pub mod line_tables;
pub mod output_continuity;
#[cfg(windows)]
pub mod output_hooks;
pub mod rocket_output;

#[cfg(not(windows))]
fn unavailable(reason: &str) -> replay_frame::frame::TableView {
    replay_frame::frame::TableView::Unavailable {
        reason: reason.into(),
    }
}

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;

#[cfg(all(test, windows))]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static TEST_THREAD_STACK: unsafe extern "C" fn() = collector_test_support::reserve_test_stack;
