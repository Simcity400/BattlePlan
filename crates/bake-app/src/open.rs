use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bake::Opened;
use dashboard_base::products::{ContentOptions, LoadContext};
use dashboard_base::{Source, SourceKey};
use dataset::Facts;

#[derive(Clone, Debug)]
pub struct Content {
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
}

pub struct Sourced {
    pub opened: Opened,
    pub source: Arc<Source>,
    pub load: LoadContext,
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

fn resolved_key(source: &Source, options: &content_reader_layers::ResolveOptions, facts: &Facts) -> io::Result<([u8; 32], String)> {
    source.content(options)?;
    let language = dashboard_base::content::recorded_language(source.replay_ref());
    Ok((bake::facts_key(facts, &language), language))
}

pub fn sourced_with(path: &Path, inputs: &Inputs) -> io::Result<Sourced> {
    let key = SourceKey { source_id: "battleplan-bake".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open_choosing(key, path.into(), &inputs.joins, &AtomicBool::new(false))?);
    sourced_from(path, source, recorded(&inputs.content_cache), inputs.branch)
}

pub fn sourced(path: &Path, content: Option<&Content>, branch: Option<u64>) -> io::Result<Sourced> {
    if let Some(content) = content {
        return sourced_with(path, &Inputs { branch, joins: Default::default(), content_cache: content.cache.clone() });
    }
    let key = SourceKey { source_id: "battleplan-bake".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open(key, path.into(), &AtomicBool::new(false))?);
    sourced_from(path, source, LoadContext { content: None }, branch)
}

pub fn open_with(path: &Path, inputs: &Inputs) -> io::Result<Opened> {
    sourced_with(path, inputs).map(|sourced| sourced.opened)
}

pub fn open(path: &Path, content: Option<&Content>, branch: Option<u64>) -> io::Result<Opened> {
    sourced(path, content, branch).map(|sourced| sourced.opened)
}

fn sourced_from(path: &Path, source: Arc<Source>, load: LoadContext, branch: Option<u64>) -> io::Result<Sourced> {
    let held = Arc::clone(&source);
    held.in_scope(|| read(path, source, load, branch, true))
}

pub fn live(path: &Path, inputs: &Inputs) -> io::Result<Opened> {
    let key = SourceKey { source_id: "battleplan-live".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open_choosing(key, path.into(), &inputs.joins, &AtomicBool::new(false))?);
    let held = Arc::clone(&source);
    held.in_scope(|| read(path, source, recorded(&inputs.content_cache), inputs.branch, false)).map(|sourced| sourced.opened)
}

fn read(path: &Path, source: Arc<Source>, load: LoadContext, branch: Option<u64>, keyed: bool) -> io::Result<Sourced> {
    let metadata = source.metadata().map_err(|e| io::Error::other(e.to_string()))?;
    let chosen = chosen(&metadata.branches, branch).ok_or_else(|| io::Error::other("the recording holds no such branch"))?;
    let branch: u64 = chosen.id.parse().map_err(io::Error::other)?;
    let query = dashboard_base::queries::query(&source, branch)?;
    let stretches: Vec<(u32, i32, i32)> = query.timeline.stretches.iter().map(|s| (s.run, s.first, s.last)).collect();
    let (span, _coverage) = bake::extent(chosen.first_hour, chosen.last_hour, &stretches).ok_or_else(|| io::Error::other("the branch holds no recorded hour"))?;
    drop(query);
    let replay = source.replay();
    let tables = source.tables();
    let identity = if keyed { bake::snapshot_identity(&replay)? } else { Vec::new() };
    let (commands_replay, commands_stretches) = (Arc::clone(&replay), stretches.clone());
    let facts = Facts {
        identities: Arc::new(dashboard_world::datasets::identities(&source, &load, branch)),
        groups: Arc::new(dashboard_land::products::army::groups(&source, &load)),
        names: Arc::new(dashboard_base::content::names(&source, load.content.as_ref())),
        definitions: Arc::new(dashboard_base::content::definitions(&source, load.content.as_ref())),
        commands: Arc::new(dataset::Commands::lazy(move || {
            engine_executable::executable_tables::scope(tables, || bake::commands::load(&commands_replay, branch, &commands_stretches))
        })),
        tenures: Arc::new(dataset::tenures::Tenures::read(replay.recording(), &stretches)),
    };
    let content = if keyed { content_key(&load, |options| resolved_key(&source, options, &facts))? } else { None };
    let recording = bake::recording(identity, branch, &stretches, content);
    let opened = Opened { path: path.to_path_buf(), replay, tables, branch, span, recording, facts };
    Ok(Sourced { opened, source, load })
}

impl Sourced {
    pub fn load(&self) -> LoadContext {
        LoadContext { content: self.load.content.clone() }
    }
}

pub(crate) fn chosen(branches: &[dashboard_core::dto::BranchMetadata], branch: Option<u64>) -> Option<&dashboard_core::dto::BranchMetadata> {
    let id = |b: &dashboard_core::dto::BranchMetadata| b.id.parse::<u64>().ok();
    match branch {
        Some(wanted) => branches.iter().find(|b| id(b) == Some(wanted)),
        None => branches.iter().min_by_key(|b| (!b.main, id(b).is_none(), id(b))),
    }
}
