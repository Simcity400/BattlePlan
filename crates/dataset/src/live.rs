use std::sync::Arc;
use replay_columnar::summary::{Shape as Summarized, Source};
use replay_data::rows::TableId;
use crate::country_series::{CountrySeries, Key};
use crate::stream::{Kind, StreamDataset};
use crate::{Dataset, Registration, Seed, Shape};

pub type Reason = Arc<str>;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Revision {
    pub number: u64,
    pub length: u64,
    pub root: [u8; 16],
}

impl From<replay_columnar::container::Revision> for Revision {
    fn from(revision: replay_columnar::container::Revision) -> Self {
        Self { number: revision.number, length: revision.length, root: revision.root }
    }
}

impl Revision {
    pub fn identity(self) -> Vec<u8> {
        crate::revision_identity(self)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LineId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct At {
    pub revision: Revision,
    pub line: LineId,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub first: i32,
    pub last: i32,
    pub reason: Reason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frontier {
    pub through: i32,
    pub live: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Recorded { run: u32, ordinal: u32 },
    Gap(Gap),
    Outside { first: i32, last: i32 },
    Beyond { through: i32 },
}

#[derive(Clone, Debug, Default)]
pub struct Generation(Arc<std::sync::atomic::AtomicU64>);

impl Generation {
    pub fn new(value: u64) -> Self {
        Self(Arc::new(std::sync::atomic::AtomicU64::new(value)))
    }

    pub fn load(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn move_to(&self, value: u64) {
        self.0.store(value, std::sync::atomic::Ordering::Release);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Complete,
    Truncated { missing: u32 },
    Unavailable(Reason),
    NotRecorded(Reason),
    Withheld(Reason),
}

pub fn line_of(branch: u64, tip: u32, stretches: &[(u32, i32, i32)]) -> LineId {
    let grown = stretches.iter().rev().take_while(|&&(run, ..)| run == tip).count();
    let (cut, open) = stretches.split_at(stretches.len() - grown);
    let mut hash = blake3::Hasher::new();
    hash.update(&branch.to_le_bytes());
    hash.update(&u64::try_from(cut.len()).unwrap_or(u64::MAX).to_le_bytes());
    for &(run, first, last) in cut {
        hash.update(&run.to_le_bytes());
        hash.update(&first.to_le_bytes());
        hash.update(&last.to_le_bytes());
    }
    if let Some(&(run, first, _)) = open.first() {
        hash.update(&run.to_le_bytes());
        hash.update(&first.to_le_bytes());
    }
    let digest = hash.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest.as_bytes()[..8]);
    LineId(u64::from_le_bytes(bytes))
}

pub const GAP: &str = "No session of this branch was recorded at this hour";

pub fn serves(registration: Registration) -> Option<&'static Dataset> {
    match registration {
        Registration::Chain(dataset) if dataset.seed == Seed::HourBefore && dataset.descriptor.shape == Shape::Table => Some(dataset),
        Registration::Chain(_) | Registration::Stream(_) => None,
    }
}

pub fn whole(registration: Registration) -> bool {
    serves(registration).is_some_and(|dataset| !dataset.series)
}

static SUMMARIES: std::sync::LazyLock<Option<Vec<(usize, Summarized)>>> = std::sync::LazyLock::new(|| replay_recording::summaries::registry().ok());

pub fn summarized(table: TableId, column: usize) -> bool {
    SUMMARIES.as_ref().is_some_and(|registry| {
        registry.iter().any(|(held, shape)| *held == table.index() && matches!(shape, Summarized::Values(columns) if columns.iter().any(|summary| matches!(summary.source, Source::Cell(at) if at == column))))
    })
}

pub fn charted(registration: Registration, series: Option<CountrySeries>) -> Option<(&'static StreamDataset, CountrySeries)> {
    let (Registration::Stream(dataset), Some(series)) = (registration, series) else { return None };
    let (table, value) = series.source();
    let declared = std::ptr::eq(series.descriptor, dataset.descriptor) && dataset.kind == Kind::Series && dataset.seed == Seed::HourBefore;
    let linear = matches!(series.parts, [part] if part.reasons.is_none() && part.scale().is_some());
    (declared && series.key == Key::Slot && linear && summarized(table, value)).then_some((dataset, series))
}

#[cfg(test)]
mod tests {
    use super::line_of;

    #[test]
    fn a_line_keeps_its_id_while_the_recording_grows_and_another_join_is_another_line() {
        let before = line_of(4, 1, &[(0, 0, 19), (1, 20, 30)]);
        assert_eq!(before, line_of(4, 1, &[(0, 0, 19), (1, 20, 47)]), "an append to the last stretch keeps the line");
        assert_eq!(before, line_of(4, 1, &[(0, 0, 19), (1, 20, 30), (1, 35, 47)]), "the same run recorded again after a gap keeps the line");
        assert_ne!(before, line_of(4, 2, &[(0, 0, 9), (2, 10, 47)]), "joined to another run, it is another line");
        assert_ne!(before, line_of(4, 1, &[(0, 0, 19), (1, 25, 47)]), "the same run joined at another hour is another line");
        assert_ne!(before, line_of(5, 1, &[(0, 0, 19), (1, 20, 30)]), "another branch is another line");
        assert_ne!(before, line_of(4, 1, &[(0, 0, 16), (1, 20, 30)]), "the same runs with the parent cut at another hour are another line");
        assert_ne!(line_of(4, 1, &[(0, 0, 19)]), line_of(4, 1, &[(0, 0, 16)]), "a tip with no hour yet still names where its parent is cut");
    }
}
