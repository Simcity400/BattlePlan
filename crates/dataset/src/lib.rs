pub mod army;
pub mod art;
pub mod catalogue;
pub mod chart_read;
pub mod commands;
pub mod countries;
pub mod definitions;
pub mod country_series;
mod descriptor;
pub mod designs;
pub mod factories;
pub mod fold;
pub mod history;
mod identity;
pub mod level;
pub mod log;
pub mod log_read;
mod names;
pub mod parts;
pub mod rows;
mod state;
mod store;
pub mod stream;
pub mod stream_out;
pub mod stream_replay;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use commands::Commands;
pub use descriptor::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, PAINT, ParamError, ParamSpec, Params, Shape, TAG};
pub use fold::{Dataset, Facts, Fold, Hour, Seed, Stored};
pub use stream::{Kind, Registration, Stream, StreamDataset};
pub use identity::{Identities, Identity};
pub use names::{Arg, NameSource, Names};
pub use state::{MISPLACED, Shown, State, StateCodec};
pub use store::{BAKE_EPOCH, CHUNK_HOURS, Discovered, Failure, Level, Manifest, Recording, Reported, UnitKeys, cache_key, chain_manifests, chain_variants, chunk_of, chunks, committed_identity, discard_unit, discovery_path, frontier, hours, manifest_path, published, read_manifests, read_report, report_path, recording_identity, recording_identity_with, stream_frontier, stream_key, stream_keys, take_back_manifest, unit_keys, write_discovery, write_manifest, write_report};
#[cfg(any(test, feature = "test-support"))]
pub use store::{discard_unit_between, manifest_path_at, unit_keys_at};

pub static DATASETS: &[&Dataset] = &[&army::DATASET, &factories::DATASET, &countries::DATASET];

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
mod history_tests;
#[cfg(test)]
mod level_tests;
#[cfg(test)]
mod log_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod tests;
