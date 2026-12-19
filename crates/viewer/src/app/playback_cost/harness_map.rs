use viewer_playback::on_reader::OnReader;
use dashboard_core::{
    map_settings::{Store, campaign_key},
    protocol::ResolvedMapSettings,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SourceKey {
    pub source_id: String,
    pub revision: String,
}

pub(crate) struct Source {
    pub(crate) key: SourceKey,
    pub(crate) path: PathBuf,
    pub(crate) reader: Arc<OnReader>,
}

pub(crate) struct HarnessMap {
    open: crate::OpenCampaign,
    settings: Mutex<Store>,
    sources: Mutex<Vec<Arc<Source>>>,
}

impl HarnessMap {
    pub(crate) fn new(options: &crate::Options) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            open: options.opener()?,
            settings: Mutex::new(Store::open()),
            sources: Mutex::default(),
        }))
    }

    pub(crate) fn settings(&self) -> MutexGuard<'_, Store> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn campaign_settings(&self, reader: &OnReader) -> ResolvedMapSettings {
        self.settings().get(&campaign_key(reader.recorded().campaign_id()))
    }

    pub(crate) fn open_map(&self, path: &Path, revision: &str) -> io::Result<Arc<Source>> {
        let path = path.canonicalize()?;
        let mut sources = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(source) = sources
            .iter()
            .find(|source| source.path == path && source.key.revision == revision)
        {
            return Ok(Arc::clone(source));
        }
        let key = SourceKey {
            source_id: format!("source-{}", sources.len() + 1),
            revision: revision.to_owned(),
        };
        let reader = OnReader::from_campaign((self.open)(&path)?, None)?;
        let source = Arc::new(Source { key, path, reader });
        sources.push(Arc::clone(&source));
        Ok(source)
    }
}
