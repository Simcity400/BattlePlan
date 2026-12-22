use std::sync::Arc;

use crate::source::FileSource;
use crate::{Clock, Limits, OverlaySource, ReadAt, RecordingFile, RecordingSource, Refused, Threads, Wall};

#[derive(Clone)]
pub struct Reader {
    query: recording_query::Reader,
    primary: Option<Arc<RecordingSource>>,
    source: Arc<dyn FileSource>,
}

impl std::ops::Deref for Reader {
    type Target = recording_query::Reader;

    fn deref(&self) -> &Self::Target {
        &self.query
    }
}

fn derived_forms(file: &RecordingSource) -> impl Iterator<Item = &str> {
    file.recording_file().root().forms.iter().filter(|decl| decl.derived).map(|decl| decl.name.as_str())
}

fn layered(primary: &Arc<RecordingSource>, overlays: Vec<Arc<RecordingSource>>) -> Arc<dyn FileSource> {
    if overlays.is_empty() {
        primary.clone()
    } else {
        Arc::new(OverlaySource::new(Arc::clone(primary), overlays))
    }
}

impl Reader {
    pub fn open(file: Arc<dyn ReadAt + Send + Sync>, limits: Limits) -> Result<Reader, Refused> {
        Self::open_with(file, limits, Threads::Global)
    }

    pub fn open_with(file: Arc<dyn ReadAt + Send + Sync>, limits: Limits, threads: Threads) -> Result<Reader, Refused> {
        Ok(Self::open_with_overlays(Self::open_source(file)?, Vec::new(), limits, threads))
    }

    pub fn open_source(file: Arc<dyn ReadAt + Send + Sync>) -> Result<Arc<RecordingSource>, Refused> {
        Ok(Arc::new(RecordingSource::open(file)?))
    }

    pub fn open_overlay_source(file: Arc<dyn ReadAt + Send + Sync>) -> Result<Arc<RecordingSource>, Refused> {
        Ok(Arc::new(RecordingSource::open_overlay(file)?))
    }

    pub fn source_from_file(file: RecordingFile) -> Result<Arc<RecordingSource>, Refused> {
        Ok(Arc::new(RecordingSource::from_file(file)?))
    }

    pub fn open_with_overlays(primary: Arc<RecordingSource>, overlays: Vec<Arc<RecordingSource>>, limits: Limits, threads: Threads) -> Reader {
        let source = layered(&primary, overlays);
        let query = recording_query::Reader::new(source.clone(), limits, Arc::new(Wall), threads);
        Self { query, primary: Some(primary), source }
    }

    pub fn with_overlays(&self, overlays: Vec<Arc<RecordingSource>>) -> Option<Reader> {
        let primary = self.primary_file()?;
        let source = layered(&primary, overlays);
        let query = self.query.replace_source(source.clone(), None);
        Some(Self { query, primary: Some(primary), source })
    }

    pub fn attach_overlays(&self, added: Vec<Arc<RecordingSource>>) -> Option<Reader> {
        let primary = self.primary_file()?;
        let mut combined = self.source.overlays().to_vec();
        let held: std::collections::HashSet<&str> = combined.iter().flat_map(|file| derived_forms(file)).collect();
        if added.iter().flat_map(|file| derived_forms(file)).any(|name| held.contains(name)) {
            return self.with_overlays(added.iter().chain(&combined).cloned().collect());
        }
        let stable_ids = primary.recording_file().root().forms.iter().all(|decl| !decl.derived);
        let added_lex_runs = self.source.runs().iter().map(|run| added.iter().any(|ov| ov.lexicon_len(run.id) > 0)).collect();
        combined.extend(added);
        let source = layered(&primary, combined);
        let query = self.query.extend_source(source.clone(), stable_ids, added_lex_runs);
        Some(Self { query, primary: Some(primary), source })
    }

    pub fn primary_file(&self) -> Option<Arc<RecordingSource>> {
        self.primary.clone()
    }

    pub fn overlay_files(&self) -> &[Arc<RecordingSource>] {
        self.source.overlays()
    }

    pub fn reopen_with(&self, file: Arc<dyn ReadAt + Send + Sync>, threads: Threads) -> Result<Reader, Refused> {
        let (source, primary) = if let Some(previous) = &self.primary {
            let primary = Arc::new(RecordingSource::open_from_previous(previous, file)?);
            let overlays = if primary.recording_file().identity() == previous.recording_file().identity() { self.source.overlays().to_vec() } else { Vec::new() };
            (layered(&primary, overlays), Some(primary))
        } else {
            (self.source.reopen(file)?, None)
        };
        let query = self.query.replace_source(source.clone(), Some(threads));
        Ok(Self { query, primary, source })
    }

    pub fn open_clocked(file: Arc<dyn ReadAt + Send + Sync>, limits: Limits, clock: Arc<dyn Clock>) -> Result<Reader, Refused> {
        let primary = Self::open_source(file)?;
        let query = recording_query::Reader::new(primary.clone(), limits, clock, Threads::Global);
        Ok(Self { query, primary: Some(Arc::clone(&primary)), source: primary })
    }

    #[doc(hidden)]
    pub fn from_source(source: Arc<dyn FileSource>, limits: Limits) -> Reader {
        let query = recording_query::Reader::new(source.clone(), limits, Arc::new(Wall), Threads::Global);
        Self { query, primary: None, source }
    }

    pub fn file(&self) -> Option<&RecordingFile> {
        self.source.file()
    }

    pub fn named(&self, name: &str) -> Result<Option<Vec<u8>>, Refused> {
        let file = self.file().ok_or_else(|| Refused::new("no file", "this reader reads no recording file, so it holds no named section"))?;
        file.named(name).map_err(|error| Refused::new(error.name(), error.to_string()))
    }

    pub fn census(&self) -> Result<crate::census::Census, Refused> {
        let file = self.file().ok_or_else(|| Refused::new("no file", "this reader reads no recording file, so it has no bytes to count"))?;
        file.census().map_err(|error| Refused::new(error.name(), error.to_string()))
    }
}
