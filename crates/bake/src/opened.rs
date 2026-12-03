use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use dataset::{Facts, Recording};
use engine_executable::executable_tables::Tables;
use replay::campaign::Replay;
use timeline::Span;

pub struct Opened {
    pub path: PathBuf,
    pub replay: Arc<Replay>,
    pub tables: Option<Tables>,
    pub branch: u64,
    pub span: Span,
    pub recording: Recording,
    pub facts: Facts,
}

impl Opened {
    pub fn replay_ref(&self) -> &Replay {
        &self.replay
    }

    pub fn in_scope<T>(&self, work: impl FnOnce() -> T) -> T {
        engine_executable::executable_tables::scope(self.tables, work)
    }
}

pub fn facts_key(facts: &Facts, language: &str) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"battleplan-dataset-content/v1");
    hash.update(&(language.len() as u64).to_le_bytes());
    hash.update(language.as_bytes());
    facts.identities.digest(&mut hash);
    facts.groups.digest(&mut hash);
    facts.names.digest(&mut hash);
    facts.definitions.digest(&mut hash);
    *hash.finalize().as_bytes()
}

pub fn extent(first_hour: i32, last_hour: i32, stretches: &[(u32, i32, i32)]) -> Option<(Span, Vec<Span>)> {
    let first = stretches.first().map_or(first_hour, |s| s.1.min(first_hour));
    let last = stretches.last().map_or(last_hour, |s| s.2.max(last_hour));
    let coverage = stretches.iter().filter_map(|s| Span::new(s.1, s.2)).collect();
    Some((Span::new(first, last)?, coverage))
}

pub fn recording(identity: Vec<u8>, branch: u64, stretches: &[(u32, i32, i32)], content: Option<([u8; 32], String)>) -> Recording {
    Recording { identity, branch, segments: stretches.to_vec(), content }
}

struct Held<'a> {
    extents: &'a dyn replay_columnar::unit::reader::Extents,
    length: u64,
}

impl replay_columnar::container::ReadAt for Held<'_> {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        let mut buffer = Vec::new();
        self.extents.read_at(at, out.len(), &mut buffer)?;
        out.copy_from_slice(&buffer);
        Ok(())
    }
}

pub fn snapshot_identity(replay: &Replay) -> io::Result<Vec<u8>> {
    let recording = replay.recording();
    let revision = recording.revision();
    let held = Held { extents: recording.extents(), length: revision.length };
    replay_columnar::container::root_at(&held, revision).map_err(|_| io::Error::other("the opened recording does not hold the snapshot it names"))?;
    Ok(dataset::revision_identity(revision.into()))
}

pub fn snapshot_identity_of(extents: &dyn replay_columnar::unit::reader::Extents, length: u64) -> io::Result<Vec<u8>> {
    dataset::committed_identity(&Held { extents, length })
}
