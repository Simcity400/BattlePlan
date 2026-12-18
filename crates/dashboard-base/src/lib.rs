
pub mod catalogue;
pub mod content;
pub mod facts;
pub mod entity_stats;
pub mod flags;
pub mod products;
pub mod world;
#[cfg(feature = "test-support")]
pub mod test_fixtures;

pub use dashboard_core::invalid;
pub use dashboard_text::{map_tables, metadata, triggers};
pub use platform::stamps;
