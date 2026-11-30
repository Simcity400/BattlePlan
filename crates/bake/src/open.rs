use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dashboard_base::products::{ContentOptions, LoadContext};
use dashboard_base::{Source, SourceKey};
use dataset::{Facts, Recording};
use timeline::Span;

#[derive(Clone, Debug)]
pub struct Content {
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
}

pub struct Opened {
    pub path: PathBuf,
    pub source: Arc<Source>,
    pub load: LoadContext,
    pub branch: u64,
    pub span: Span,
    pub recording: Recording,
    pub facts: Facts,
}

fn load(content: Option<&Content>) -> LoadContext {
    LoadContext {
        content: content.map(|c| ContentOptions {
            options: content_reader_layers::ResolveOptions { game_dir: c.game.clone(), user_dir: c.user.clone(), cache_dir: c.cache.clone() },
            allow_unverified: false,
            presentation: Default::default(),
        }),
    }
}

pub(crate) fn content_key(load: &LoadContext, resolve: impl FnOnce(&content_reader_layers::ResolveOptions) -> io::Result<([u8; 32], String)>) -> io::Result<Option<([u8; 32], String)>> {
    let Some(options) = load.content.as_ref() else { return Ok(None) };
    resolve(&options.options).map(Some).map_err(|why| io::Error::other(format!("the configured game content ({}) cannot be resolved, so the bake cannot be keyed for it: {why}", options.options.game_dir.display())))
}

pub fn facts_key(facts: &Facts, language: &str) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"battleplan-dataset-content/v1");
    hash.update(&(language.len() as u64).to_le_bytes());
    hash.update(language.as_bytes());
    facts.identities.digest(&mut hash);
    facts.groups.digest(&mut hash);
    *hash.finalize().as_bytes()
}

fn resolved_key(source: &Source, options: &content_reader_layers::ResolveOptions, facts: &Facts) -> io::Result<([u8; 32], String)> {
    source.content(options)?;
    let language = dashboard_base::content::recorded_language(source.replay_ref());
    Ok((facts_key(facts, &language), language))
}

pub fn open(path: &Path, content: Option<&Content>, branch: Option<u64>) -> io::Result<Opened> {
    let key = SourceKey { source_id: "battleplan-bake".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open(key, path.into(), &AtomicBool::new(false))?);
    engine_executable::executable_tables::enter(source.tables());
    let load = load(content);
    let metadata = source.metadata().map_err(|e| io::Error::other(e.to_string()))?;
    let chosen = chosen(&metadata.branches, branch).ok_or_else(|| io::Error::other("the recording holds no such branch"))?;
    let branch: u64 = chosen.id.parse().map_err(io::Error::other)?;
    let query = dashboard_base::queries::query(&source, branch)?;
    let stretches: Vec<(u32, i32, i32)> = query.timeline.stretches.iter().map(|s| (s.run, s.first, s.last)).collect();
    let (span, _coverage) = extent(chosen.first_hour, chosen.last_hour, &stretches).ok_or_else(|| io::Error::other("the branch holds no recorded hour"))?;
    drop(query);
    let identity = snapshot_identity(&source)?;
    let facts = Facts { identities: Arc::new(dashboard_world::datasets::identities(&source, &load, branch)), groups: Arc::new(dashboard_land::products::army::groups(&source, &load)) };
    let content = content_key(&load, |options| resolved_key(&source, options, &facts))?;
    let recording = recording(identity, branch, &stretches, content);
    Ok(Opened { path: path.to_path_buf(), source, load, branch, span, recording, facts })
}

pub(crate) fn chosen(branches: &[dashboard_core::dto::BranchMetadata], branch: Option<u64>) -> Option<&dashboard_core::dto::BranchMetadata> {
    let id = |b: &dashboard_core::dto::BranchMetadata| b.id.parse::<u64>().ok();
    match branch {
        Some(wanted) => branches.iter().find(|b| id(b) == Some(wanted)),
        None => branches.iter().min_by_key(|b| (!b.main, id(b).is_none(), id(b))),
    }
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

fn snapshot_identity(source: &Source) -> io::Result<Vec<u8>> {
    let recording = source.replay_ref().recording();
    let revision = recording.revision();
    let held = Held { extents: recording.extents(), length: revision.length };
    replay_columnar::container::root_at(&held, revision).map_err(|_| io::Error::other("the opened recording does not hold the snapshot it names"))?;
    snapshot_identity_of(held.extents, held.length)
}

pub fn snapshot_identity_of(extents: &dyn replay_columnar::unit::reader::Extents, length: u64) -> io::Result<Vec<u8>> {
    dataset::committed_identity(&Held { extents, length })
}

impl Opened {
    pub fn load(&self) -> LoadContext {
        LoadContext { content: self.load.content.clone() }
    }
}
