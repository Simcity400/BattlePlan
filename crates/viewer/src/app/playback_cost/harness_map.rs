use dashboard_base::{Source, SourceKey};
use dashboard_core::{
    map_settings::{Store, campaign_key},
    protocol::ResolvedMapSettings,
};
use std::{
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicBool},
};

pub(crate) struct HarnessMap {
    settings: Mutex<Store>,
    sources: Mutex<Vec<Arc<Source>>>,
}

impl HarnessMap {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            settings: Mutex::new(Store::open()),
            sources: Mutex::default(),
        })
    }

    pub(crate) fn settings(&self) -> MutexGuard<'_, Store> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn campaign_settings(&self, replay: &replay::campaign::Replay) -> ResolvedMapSettings {
        self.settings().get(&campaign_key(replay))
    }

    pub(crate) fn open_map(&self, path: &Path, revision: &str) -> io::Result<Arc<Source>> {
        let path = path.canonicalize()?;
        let mut sources = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(source) = sources
            .iter()
            .find(|source| source.path() == path.as_path() && source.key().revision == revision)
        {
            return Ok(Arc::clone(source));
        }
        let key = SourceKey {
            source_id: format!("source-{}", sources.len() + 1),
            revision: revision.to_owned(),
        };
        let source = Arc::new(Source::open(key, path, &AtomicBool::new(false))?);
        sources.push(Arc::clone(&source));
        Ok(source)
    }
}
