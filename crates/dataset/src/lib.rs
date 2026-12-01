pub mod army;
pub mod catalogue;
pub mod chart_read;
mod descriptor;
pub mod factories;
pub mod fold;
mod identity;
pub mod level;
pub mod rows;
mod state;
mod store;
pub mod stream;
pub mod stream_out;
pub mod stream_replay;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use descriptor::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, PAINT, ParamError, ParamSpec, Params, Shape, TAG};
pub use fold::{Dataset, Facts, Fold, Hour, Seed, Stored};
pub use stream::{Kind, Registration, Stream, StreamDataset};
pub use identity::{Identities, Identity};
pub use state::{MISPLACED, Shown, State, StateCodec};
pub use store::{CHUNK_HOURS, Failure, Level, Manifest, Recording, cache_key, chain_manifests, chunk_of, chunks, committed_identity, frontier, hours, manifest_for, manifest_path, read_manifests, recording_identity, recording_identity_with, stream_frontier, stream_key, stream_keys, take_back_manifest, write_manifest};

pub static DATASETS: &[&Dataset] = &[&army::DATASET, &factories::DATASET];

pub fn datasets() -> impl Iterator<Item = &'static Dataset> {
    DATASETS.iter().copied()
}

pub fn dataset(name: &str) -> Option<&'static Dataset> {
    datasets().find(|d| d.descriptor.name == name)
}

pub fn all() -> impl Iterator<Item = &'static Descriptor> {
    datasets().map(|d| d.descriptor)
}

pub fn find(name: &str) -> Option<&'static Descriptor> {
    dataset(name).map(|d| d.descriptor)
}

#[cfg(test)]
mod fold_tests;
#[cfg(test)]
mod chart_read_tests;
#[cfg(test)]
mod level_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod tests;
