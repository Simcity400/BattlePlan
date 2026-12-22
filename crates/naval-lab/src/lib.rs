pub mod catalogue;
pub mod navy;
pub mod search;
pub mod simulate;
mod conditions;
mod enemies;
mod formats;
mod planes;
mod research;
mod wings;
mod wording;

use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::{GatherOptions, executable, gather};
use engine_executable::executable_tables::{self, Tables};
use naval_loadout::content::Content;
use std::io;
use std::path::Path;

pub struct Lab {
    pub(crate) layers: ResolvedLayers,
    pub(crate) starts: Option<ResolvedLayers>,
    pub(crate) content: Content,
    tables: Tables,
    workers: rayon::ThreadPool,
}

const LEFT_FREE: usize = 2;

impl Lab {
    pub fn open(game: &Path, user: &Path, cache: &Path) -> io::Result<Self> {
        let options = GatherOptions {
            game_dir: game.to_owned(),
            user_dir: user.to_owned(),
            cache_dir: cache.to_owned(),
            dlc_order: None,
        };
        let layers = gather(&options)?.layers;
        Self::of(layers.clone(), Some(layers), executable::installed(game, cache)?)
    }

    pub fn of(layers: ResolvedLayers, starts: Option<ResolvedLayers>, tables: Tables) -> io::Result<Self> {
        let content = executable_tables::scope(Some(tables), || Content::read(&layers))?;
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get().saturating_sub(LEFT_FREE).max(1));
        let workers = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|at| format!("naval battles {at}"))
            .build()
            .map_err(io::Error::other)?;
        Ok(Self { layers, starts, content, tables, workers })
    }

    pub fn layers(&self) -> &ResolvedLayers {
        &self.layers
    }

    pub const fn language(&self) -> &'static str {
        wording::LANGUAGE
    }

    pub fn scoped<T>(&self, work: impl FnOnce() -> T) -> T {
        executable_tables::scope(Some(self.tables), work)
    }

    pub(crate) fn reading<T>(&self, work: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        self.scoped(work)
    }

    pub(crate) fn working<T: Send>(&self, work: impl FnOnce() -> T + Send) -> T {
        self.workers.install(work)
    }
}
