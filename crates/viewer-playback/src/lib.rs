#![recursion_limit = "256"]

pub use viewer_playback_support::{
    cursors, derived_cache, map_source, perf_log, reader_frames, visual_fallback,
};

mod counter_kinds;
pub mod document;
pub mod engaged_index;
pub mod highlight;
pub mod layer_sources;
pub mod map_icons;
pub mod map_views;
pub mod limitations;
pub mod map_open;
pub use playback_frames::on_reader;
pub mod overlay;
pub mod playback;
pub mod presentation;
pub mod render;
pub mod side;
pub mod worker_pool;
