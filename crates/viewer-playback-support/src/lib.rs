#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

pub mod cursors;
pub mod derived_cache;
pub mod engaged_index;
pub mod map_icons;
pub mod map_source;
pub mod map_views;
pub mod perf_log;
pub mod reader_frames;
pub mod visual_fallback;
