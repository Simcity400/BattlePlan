use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dashboard_base::products::{ContentOptions, LoadContext};
use dashboard_base::{Source, SourceKey};
use dataset::{Identities, Recording};
use playhead::Piece;
use playhead::pages::WorldPages;
use timeline::Span;

#[derive(Clone, Debug)]
pub struct Content {
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
}

pub struct Opened {
    pub source: Arc<Source>,
    pub load: LoadContext,
    pub branch: u64,
    pub span: Span,
    pub pieces: Vec<Piece>,
    pub pages: Arc<WorldPages>,
    pub recording: Recording,
    pub identities: Arc<Identities>,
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

fn content_key(source: &Source, load: &LoadContext) -> Option<([u8; 32], String)> {
    let options = load.content.as_ref()?;
    let resolved = source.content(&options.options).ok()?;
    let language = resolved.layers.recorded_language().unwrap_or("unknown").to_owned();
    Some((resolved.layers.context_digest(), language))
}

pub fn open(path: &Path, content: Option<&Content>, branch: Option<u64>) -> io::Result<Opened> {
    let key = SourceKey { source_id: "battleplan-bake".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open(key, path.into(), &AtomicBool::new(false))?);
    engine_executable::executable_tables::enter(source.tables());
    let load = load(content);
    let metadata = source.metadata().map_err(|e| io::Error::other(e.to_string()))?;
    let chosen = match branch {
        Some(id) => metadata.branches.iter().find(|b| b.id.parse::<u64>().ok() == Some(id)),
        None => metadata.branches.iter().max_by_key(|b| b.last_hour - b.first_hour),
    }
    .ok_or_else(|| io::Error::other("the recording holds no such branch"))?;
    let branch: u64 = chosen.id.parse().map_err(io::Error::other)?;
    let query = dashboard_base::queries::query(&source, branch)?;
    let pages = WorldPages::shared(source.replay_ref().recording())?;
    let pieces: Vec<Piece> = query
        .timeline
        .stretches
        .iter()
        .filter_map(|s| pages.run_of(s.run).map(|run| Piece { run, first: s.first, last: s.last }))
        .collect();
    let first = pieces.first().map_or(chosen.first_hour, |p| p.first);
    let last = pieces.last().map_or(chosen.last_hour, |p| p.last);
    let span = Span::new(first, last).ok_or_else(|| io::Error::other("the branch holds no recorded hour"))?;
    drop(query);
    let identity = dataset::recording_identity(path)?;
    let recording = Recording { identity, branch: u32::try_from(branch).unwrap_or(u32::MAX), content: content_key(&source, &load) };
    let identities = Arc::new(dashboard_world::datasets::identities(&source, &load, branch));
    Ok(Opened { source, load, branch, span, pieces, pages, recording, identities })
}

impl Opened {
    pub fn load(&self) -> LoadContext {
        LoadContext { content: self.load.content.clone() }
    }
}
