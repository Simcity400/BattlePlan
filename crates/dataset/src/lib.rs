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
pub mod faction_names;
pub mod factions;
pub mod factories;
pub mod fold;
pub mod handover;
pub mod history;
pub mod holders;
pub mod keyed;
mod identity;
pub mod later;
pub mod level;
pub mod live;
pub mod log;
pub mod log_read;
mod names;
pub mod parts;
pub mod resources;
pub mod rows;
mod state;
mod store;
pub mod source;
pub mod stream;
pub mod stream_out;
pub mod stream_replay;
pub mod tenures;
pub mod variant_icons;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use widget_core::Scale;
pub use commands::Commands;
pub use descriptor::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, PAINT, ParamError, ParamSpec, Params, Shape, TAG, Words};
pub use fold::{Dataset, Facts, Fold, Hour, Seed, Stored};
pub use handover::StateKey;
pub use stream::{Kind, Registration, Stream, StreamDataset};
pub use identity::{Identities, Identity};
pub use names::{Arg, NameSource, Names};
pub use state::{Changed, MISPLACED, Shown, State, StateCodec, changed};
pub use store::{BAKE_EPOCH, CHUNK_HOURS, Discovered, Failure, Level, Manifest, Recording, Reported, UnitKeys, cache_key, chain_manifests, chain_variants, chunk_of, chunks, committed_identity, committed_revision, discard_unit, discovery_path, frontier, hours, manifest_path, published, read_manifests, read_report, report_path, recording_identity, revision_identity, stream_frontier, stream_key, stream_keys, take_back_manifest, unit_keys, write_discovery, write_manifest, write_report};
#[cfg(any(test, feature = "test-support"))]
pub use store::{discard_unit_between, manifest_path_at, unit_keys_at};

#[cfg(test)]
mod fold_tests;
#[cfg(test)]
mod chart_read_tests;
#[cfg(test)]
mod handover_tests;
#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: test_allocator::Counting = test_allocator::Counting;
#[cfg(test)]
mod test_allocator;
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
