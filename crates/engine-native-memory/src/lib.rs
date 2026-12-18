#[cfg(test)]
#[global_allocator]
static ALLOCATOR: engine_allocation::test_support::DeniedAllocator =
    engine_allocation::test_support::DeniedAllocator;

#[cfg(feature = "acquisition_profile")]
pub mod acquisition_profile;
pub mod batch_fallback;
pub mod capture_text;
pub mod cdate;
pub mod certified_read;
pub mod cgame_date;
pub mod clock;
pub mod cpdx_array;
pub mod fixed5;
pub mod governance_batch;
pub mod memory;
pub mod msvc_string;
pub mod msvc_tree_node;
pub mod pdx_robin_hood_bucket;
pub mod pdx_robin_hood_table;
pub mod prefetch;
pub mod raw_country_observations;
#[cfg(any(test, feature = "test-support"))]
pub mod read_census;
pub mod read_counts;
pub mod read_plan;
pub mod recent;
#[doc(hidden)]
pub mod slot_set;
pub mod test_memory;
pub mod walk;
pub mod country_identity;
pub mod modifier_cache;

pub use memory::{Memory, read, read_slice};
