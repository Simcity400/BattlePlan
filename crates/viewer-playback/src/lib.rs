#![recursion_limit = "256"]

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

pub use viewer_playback_support::{
    cursors, derived_cache, engaged_index, map_icons, map_source, map_views, perf_log, reader_frames, visual_fallback,
};

pub mod document;
pub mod highlight;
pub mod layer_sources;
pub mod limitations;
pub mod map_open;
pub mod on_reader;
pub mod overlay;
pub mod playback;
pub mod presentation;
pub mod render;
pub mod side;
pub mod worker_pool;

#[cfg(test)]
mod p6_tests;
