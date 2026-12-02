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

#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub branch: Option<u64>,
    pub joins: std::collections::BTreeMap<u64, u64>,
    pub content_cache: PathBuf,
}

pub fn cli_inputs(args: &[String], recording: &Path, cache: &Path) -> io::Result<Inputs> {
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    if value("--game").is_some() || value("--user").is_some() {
        eprintln!("battleplan-bake: --game and --user are not needed: the bake reads the game's facts from the recording, and flags are drawn later from the installation");
    }
    let content_cache = value("--content-cache").map_or_else(|| cache.join("content"), PathBuf::from);
    platform::refuse_overwriting(recording, &content_cache)?;
    let branch = value("--branch").map(|id| id.parse::<u64>().map_err(|_| io::Error::other("--branch takes a number"))).transpose()?;
    let mut joins = std::collections::BTreeMap::new();
    for (i, _) in args.iter().enumerate().filter(|(_, a)| *a == "--join") {
        let pair = args.get(i + 1).and_then(|pair| pair.split_once(':')).ok_or_else(|| io::Error::other("--join takes SEGMENT:PARENT"))?;
        let (Ok(segment), Ok(parent)) = (pair.0.parse::<u64>(), pair.1.parse::<u64>()) else { return Err(io::Error::other("--join takes two history ids, SEGMENT:PARENT")) };
        joins.insert(segment, parent);
    }
    Ok(Inputs { branch, joins, content_cache })
}

fn recorded(cache: &Path) -> LoadContext {
    LoadContext {
        content: Some(ContentOptions {
            options: content_reader_layers::ResolveOptions { game_dir: PathBuf::new(), user_dir: PathBuf::new(), cache_dir: cache.to_path_buf() },
            allow_unverified: false,
            presentation: Default::default(),
        }),
    }
}

pub(crate) fn content_key(load: &LoadContext, resolve: impl FnOnce(&content_reader_layers::ResolveOptions) -> io::Result<([u8; 32], String)>) -> io::Result<Option<([u8; 32], String)>> {
    let Some(options) = load.content.as_ref() else { return Ok(None) };
    resolve(&options.options).map(Some).map_err(|why| io::Error::other(format!("the recording's game facts cannot be read, so the bake cannot be keyed for them: {why}")))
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

fn resolved_key(source: &Source, options: &content_reader_layers::ResolveOptions, facts: &Facts) -> io::Result<([u8; 32], String)> {
    source.content(options)?;
    let language = dashboard_base::content::recorded_language(source.replay_ref());
    Ok((facts_key(facts, &language), language))
}

pub fn open_with(path: &Path, inputs: &Inputs) -> io::Result<Opened> {
    let key = SourceKey { source_id: "battleplan-bake".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open_choosing(key, path.into(), &inputs.joins, &AtomicBool::new(false))?);
    opened(path, source, recorded(&inputs.content_cache), inputs.branch)
}

pub fn open(path: &Path, content: Option<&Content>, branch: Option<u64>) -> io::Result<Opened> {
    if let Some(content) = content {
        return open_with(path, &Inputs { branch, joins: Default::default(), content_cache: content.cache.clone() });
    }
    let key = SourceKey { source_id: "battleplan-bake".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open(key, path.into(), &AtomicBool::new(false))?);
    opened(path, source, LoadContext { content: None }, branch)
}

fn opened(path: &Path, source: Arc<Source>, load: LoadContext, branch: Option<u64>) -> io::Result<Opened> {
    let held = Arc::clone(&source);
    held.in_scope(|| read(path, source, load, branch))
}

fn read(path: &Path, source: Arc<Source>, load: LoadContext, branch: Option<u64>) -> io::Result<Opened> {
    let metadata = source.metadata().map_err(|e| io::Error::other(e.to_string()))?;
    let chosen = chosen(&metadata.branches, branch).ok_or_else(|| io::Error::other("the recording holds no such branch"))?;
    let branch: u64 = chosen.id.parse().map_err(io::Error::other)?;
    let query = dashboard_base::queries::query(&source, branch)?;
    let stretches: Vec<(u32, i32, i32)> = query.timeline.stretches.iter().map(|s| (s.run, s.first, s.last)).collect();
    let (span, _coverage) = extent(chosen.first_hour, chosen.last_hour, &stretches).ok_or_else(|| io::Error::other("the branch holds no recorded hour"))?;
    drop(query);
    let identity = snapshot_identity(&source)?;
    let commands_source = Arc::clone(&source);
    let commands_stretches = stretches.clone();
    let facts = Facts {
        identities: Arc::new(dashboard_world::datasets::identities(&source, &load, branch)),
        groups: Arc::new(dashboard_land::products::army::groups(&source, &load)),
        names: Arc::new(dashboard_base::content::names(&source, load.content.as_ref())),
        definitions: Arc::new(dashboard_base::content::definitions(&source, load.content.as_ref())),
        commands: Arc::new(dataset::Commands::lazy(move || {
            commands_source.in_scope(|| crate::commands::load(&commands_source, branch, &commands_stretches))
        })),
        tenures: Arc::new(dataset::tenures::Tenures::read(source.replay_ref().recording(), &stretches)),
    };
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
