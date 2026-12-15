pub mod army;
pub mod art;
pub mod banked;
pub mod catalogue;
pub mod campaign;
pub mod categories;
pub mod chart_read;
pub mod closed;
pub mod commands;
mod compact;
pub mod counted;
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
pub mod log_sift;
pub mod modifier_values;
mod names;
pub mod parts;
pub mod resources;
pub mod rows;
pub mod sided;
pub mod stat_panels;
mod state;
mod store;
pub mod source;
pub mod stream;
pub mod stream_out;
pub mod stream_replay;
pub mod tenures;
pub mod uncounted;
pub mod variant_icons;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use widget_data::Scale;

pub fn digest16(bytes: &[u8]) -> [u8; 16] {
    let hash = blake3::hash(bytes);
    hash.as_bytes()[..16].try_into().expect("sixteen bytes")
}
pub use commands::Commands;
pub use descriptor::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, NAME_NOTE, PAINT, ParamError, ParamSpec, Params, Shape, TAG, Words};
pub use fold::{Dataset, Facts, Fold, Hour, Seed, Stored};
pub use handover::StateKey;
pub use stream::{Kind, Registration, Stream, StreamDataset};
pub use identity::{Identities, Identity};
pub use names::{Arg, Grouping, Holds, Looked, NameSource, Names, Occurrence, OccurrenceScope, Scope, Scripted, ScriptedSource, TextScope};
pub use compact::ShownView;
pub use state::{Changed, MISPLACED, Shown, State, StateCodec, chain_row_id, changed, put_missing, take_missing};
pub use store::{CHUNK_HOURS, chunk_of, chunks, revision_identity};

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
