pub mod bits;
pub(crate) mod bundle;
pub mod cell;
pub mod census;
pub mod close;
pub mod codec;
pub mod compact;
pub mod directory;
pub mod envelope;
pub mod epoch;
pub mod file;
pub mod forms;
pub mod header;
pub use recording_index::ids;
pub mod keys;
pub mod lexicon;
pub mod log;
pub mod marks;
pub mod read_at;
pub mod refused;
pub mod rows;
pub mod scan;
pub mod spatial;
pub mod standing;
pub mod tables;
pub mod writer;

#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod tests;

pub use cell::{Birth, Cell, ColumnKind, OwnedCell, State, Value};
pub use close::{Class, CloseRule, CloseRules};
pub use codec::{Codec, Compression};
pub use compact::{CompactMap, CompactVals, RawCompactEpoch};
pub use directory::{
    AmendEntry, Candidate, Capture, ColumnDir, ColumnSpec, Continued, DirectoryPage, EpochEntry, EpochPart, EpochParts, Evidence, FactRef, Join, KeyBlockEntry, LogBlockEntry, Order, Refresh, Revision, Root,
    RunDir, RunRef, RunStart, Shape, StartReason, TableDir, TableSpec, YearPage,
};
pub use envelope::{Extent, ReadExtent, SectionKind};
pub use epoch::{ALL_CHUNKS, ChunkRange, Column, Epoch, EpochCursor, EpochSink, chunks_of, decode_parts_into, number_cell};
pub use file::RecordingFile;
pub use forms::{Carry, FormDecl, FormKind, Seed};
pub use ids::{ColumnId, Field, FormId, HOURS_A_YEAR, Hour, Key, Ordinal, ReasonId, RunId, StringId, TableId};
pub use keys::KeyMap;
pub use lexicon::{Lexicon, LexiconWriter};
pub use log::{Amendments, LogRows};
pub use read_at::{FileSink, ReadAt, Sink, SinkRead};
pub use refused::Refused;
pub use standing::{Standing, Standings};
pub use header::FORMAT;
pub use writer::{FileWriter, FormRegistry, FormShard, LogTable, RunWriter, ShardWriter, SharedShardSink, StateTable, TableLane};

static CALLING_THREAD_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn read_on_the_calling_thread() {
    CALLING_THREAD_ONLY.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[inline]
pub(crate) fn allow_inner_par(work: usize, nested_min: usize) -> bool {
    !CALLING_THREAD_ONLY.load(std::sync::atomic::Ordering::Relaxed)
        && (rayon::current_thread_index().is_none() || work >= nested_min)
}
