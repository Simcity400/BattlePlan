#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

pub mod content;
pub mod disk_cache;
pub(crate) mod flat_serde;
pub mod kept;
pub mod parallel;
pub mod script_files;
pub mod stop;
pub mod textures;
#[cfg(any(test, feature = "layer-fixtures"))]
pub mod test_support;

pub use content_reader_parser::fields::{invalid as content_error, is_content_error};
pub use content::{
    ChangedLayer, GameExecutable, GatherOptions, GatheredContent, HashStats, LayerRole, NATIVE_EXECUTABLE,
    NATIVE_EXECUTABLE_UNPROVEN, ResolveOptions, WINDOWS_EXECUTABLE,
    ResolvedContent, ResolvedLayer, ResolvedLayers, gather, gather_cancellable, playback,
    playback_shared, release_playback_caches, resolve,
    resolve_cancellable,
};
