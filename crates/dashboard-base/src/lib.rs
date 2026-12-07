
#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

pub mod stamps;
pub mod catalogue;
pub mod content;
pub mod facts;
pub mod entity_stats;
pub mod flags;
pub mod products;
pub mod map_tables;
pub mod world;
#[cfg(any(test, feature = "test-support"))]
pub mod test_fixtures;

pub use dashboard_core::invalid;
pub use dashboard_text::{metadata, triggers};
