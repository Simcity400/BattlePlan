use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use app_state::map::AircraftStatus;
use app_state::session::{Joins, RecordingId, Role};
use aircraft_catalogue::{AircraftEntry, CatalogueCache, CatalogueIndex, CatalogueQuery, OriginFilter, PresentedCatalogue, RecordingIndex};

use crate::ui_types::{AircraftAction as Action, AircraftView as View};

pub(crate) const FIRST_FLAGS: u32 = 24;

pub const NO_GAME_FOLDERS: &str = "Choose the game and user folders in Settings to list aircraft from your current game installation.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub role: Role,
    pub recording: RecordingId,
    pub revision: String,
    pub joins: Joins,
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

pub struct JobSpec {
    pub job_id: u64,
    pub scope: Scope,
    pub cancel: Arc<AtomicBool>,
    pub cached_recording: Option<Arc<RecordingIndex>>,
    pub include_installed: bool,
}

pub enum BuiltCatalogue {
    Presented(Arc<PresentedCatalogue>),
    Index(Arc<CatalogueIndex>),
    Expanded(Arc<CatalogueIndex>),
}

pub struct LoadedCatalogue {
    pub recording: Option<Arc<RecordingIndex>>,
    pub catalogue: BuiltCatalogue,
}

impl LoadedCatalogue {
    pub fn from_presented(recording: Arc<RecordingIndex>, presented: Arc<PresentedCatalogue>) -> Self {
        Self { recording: Some(recording), catalogue: BuiltCatalogue::Presented(presented) }
    }

    pub fn from_index(index: Arc<CatalogueIndex>) -> Self {
        Self { recording: None, catalogue: BuiltCatalogue::Index(index) }
    }
}

pub struct JobResult {
    pub job_id: u64,
    pub scope: Scope,
    pub outcome: Result<LoadedCatalogue, String>,
}

struct InFlight {
    job_id: u64,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct AircraftPicker {
    open: bool,
    scope: Option<Scope>,
    query: String,
    origin: Option<OriginFilter>,
    include_installed: bool,
    expanded: Option<Arc<CatalogueIndex>>,
    cache: CatalogueCache,
    recording: Option<Arc<RecordingIndex>>,
    presented: Option<Arc<PresentedCatalogue>>,
    synthetic: Option<Arc<CatalogueIndex>>,
    in_flight: Option<InFlight>,
    failed: Option<String>,
    visible_tags: Vec<String>,
    next_job_id: u64,
    pub stale_dropped: u64,
}

impl AircraftPicker {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn origin(&self) -> Option<&OriginFilter> {
        self.origin.as_ref()
    }

    pub fn scope(&self) -> Option<&Scope> {
        self.scope.as_ref()
    }

    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub fn loading(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn catalogue(&self) -> Option<&CatalogueIndex> {
        self.include_installed.then_some(self.expanded.as_deref()).flatten().or_else(|| self.recorded_catalogue())
    }

    fn recorded_catalogue(&self) -> Option<&CatalogueIndex> {
        self.synthetic.as_deref().or_else(|| self.presented.as_deref().map(PresentedCatalogue::index))
    }

    pub fn apply(&mut self, action: Action) -> bool {
        match action {
            Action::Toggle => {
                self.open = !self.open;
                true
            }
            Action::Close => {
                let changed = self.open;
                self.open = false;
                changed
            }
            Action::Query(query) => {
                if self.query == query {
                    return false;
                }
                self.query = query;
                self.visible_tags.clear();
                true
            }
            Action::Origin(origin) => {
                if self.origin == origin {
                    return false;
                }
                self.origin = origin;
                self.visible_tags.clear();
                true
            }
            Action::IncludeInstalled(include) => {
                if self.include_installed == include {
                    return false;
                }
                self.include_installed = include;
                self.cancel_in_flight();
                self.failed = None;
                self.visible_tags.clear();
                true
            }
            Action::Retry => {
                self.failed = None;
                self.cancel_in_flight();
                self.cache.invalidate_presented();
                self.presented = None;
                self.synthetic = None;
                self.expanded = None;
                self.visible_tags.clear();
                true
            }
            Action::VisibleTags(tags) => {
                if self.visible_tags == tags {
                    return false;
                }
                self.visible_tags = tags;
                true
            }
        }
    }

    fn cancel_in_flight(&mut self) {
        if let Some(job) = self.in_flight.take() {
            job.cancel.store(true, Ordering::Release);
        }
        self.next_job_id += 1;
    }

    pub fn sync_scope(&mut self, scope: Option<Scope>) {
        if self.scope == scope {
            return;
        }
        let same_recording = match (&self.scope, &scope) {
            (Some(old), Some(new)) => old.role == new.role && old.recording == new.recording && old.revision == new.revision && old.joins == new.joins,
            _ => false,
        };
        self.cancel_in_flight();
        self.failed = None;
        if same_recording {
            self.cache.invalidate_presented();
        } else {
            self.cache.invalidate_all();
            self.recording = None;
            self.query.clear();
            self.origin = None;
            self.include_installed = false;
        }
        self.expanded = None;
        self.presented = None;
        self.synthetic = None;
        self.visible_tags.clear();
        if scope.is_none() {
            self.open = false;
        }
        self.scope = scope;
    }

    pub fn next_job(&mut self) -> Option<JobSpec> {
        let loaded = if self.include_installed { self.expanded.is_some() } else { self.recorded_catalogue().is_some() };
        if !self.open || loaded || self.in_flight.is_some() || self.failed.is_some() {
            return None;
        }
        let scope = self.scope.clone()?;
        if scope.game.is_none() || scope.user.is_none() {
            self.failed = Some(NO_GAME_FOLDERS.to_owned());
            return None;
        }
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.in_flight = Some(InFlight { job_id, cancel: Arc::clone(&cancel) });
        Some(JobSpec { job_id, scope, cancel, cached_recording: self.recording.clone(), include_installed: self.include_installed })
    }

    pub fn finish(&mut self, result: JobResult) -> bool {
        let matches = self.in_flight.as_ref().is_some_and(|job| job.job_id == result.job_id) && self.scope.as_ref() == Some(&result.scope);
        if !matches {
            self.stale_dropped += 1;
            return false;
        }
        self.in_flight = None;
        match result.outcome {
            Ok(loaded) => {
                self.failed = None;
                self.visible_tags.clear();
                if let Some(recording) = loaded.recording {
                    self.cache.install_recording(Arc::clone(&recording));
                    self.recording = Some(recording);
                }
                match loaded.catalogue {
                    BuiltCatalogue::Presented(presented) => {
                        self.synthetic = None;
                        self.cache.install_presented(Arc::clone(&presented));
                        self.presented = Some(presented);
                    }
                    BuiltCatalogue::Expanded(index) => {
                        self.expanded = Some(index);
                    }
                    BuiltCatalogue::Index(index) => {
                        self.presented = None;
                        self.synthetic = Some(index);
                    }
                }
            }
            Err(why) => {
                self.failed = Some(why);
            }
        }
        true
    }

    pub fn visible_country_tags(&self) -> Vec<String> {
        if !self.open {
            return Vec::new();
        }
        if !self.visible_tags.is_empty() {
            return self.visible_tags.clone();
        }
        let Some(index) = self.catalogue() else { return Vec::new() };
        let Ok(page) = index.page(&CatalogueQuery {
            query: self.query.clone(),
            first: 0,
            count: FIRST_FLAGS,
            origin: self.origin.clone(),
        }) else {
            return Vec::new();
        };
        distinct_tags(&page.entries)
    }

    pub fn view<'a>(&'a self, status: Option<&'a AircraftStatus>, flags: &'a BTreeMap<String, Result<egui::TextureId, String>>) -> View<'a> {
        View {
            open: self.open,
            query: &self.query,
            origin: self.origin.as_ref(),
            include_installed: self.include_installed,
            catalogue: self.catalogue(),
            loading: self.in_flight.is_some(),
            failed: self.failed.as_deref(),
            status,
            flags,
            visible_tags: &self.visible_tags,
        }
    }
}

pub fn distinct_tags(entries: &[AircraftEntry]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for tag in entries.iter().filter_map(|entry| entry.country.as_ref()) {
        if seen.insert(tag.as_str()) {
            out.push(tag.clone());
        }
    }
    out
}

pub fn fallback_flag_handle(tag: &str) -> std::sync::Arc<str> {
    dataset::art::flag([tag], tag).handle
}
