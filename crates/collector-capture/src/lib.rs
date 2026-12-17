#![recursion_limit = "512"]

mod acquisition_countries;
mod acquisition_factions;
pub mod acquisition_jobs;
pub mod capture_point;
pub mod command_batch;
pub mod country_scale;
pub mod decode;
mod division_detail;
pub mod extended;
pub mod frame_capacities;
pub mod frame_pool;
pub mod hourly_admission;
#[cfg(test)]
mod land_census_scale;
pub mod pack_conversion;
pub mod sampling;
#[cfg(test)]
mod template_worker_tests;
#[cfg(test)]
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
