use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use app_state::map::AircraftStatus;
use app_state::session::{Joins, RecordingId, Role};
use native_air::aircraft_catalogue::{
    AircraftEntry, CatalogueCache, CatalogueIndex, CatalogueQuery, DesignRows, OriginFilter, PresentationInput, PresentedCatalogue, RecordedDesigns, RecordingIndex,
};
use recording::{At, Cell, Choices, ColumnId, Field, Hour, Key, Keys, Moves, Scalar, Standing, Standings, Stood};
use replay::campaign::recorded::Recorded;

use crate::ui_types::{AircraftAction as Action, AircraftView as View};

pub const FIRST_FLAGS: u32 = 24;

pub const NO_GAME_FOLDERS: &str = "Choose the game and user folders in Settings to list aircraft from your current game installation.";
const CANCELLED: &str = "Aircraft catalogue cancelled";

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

pub fn load_catalogue(
    recorded: &Recorded,
    revision: &str,
    game: &Path,
    user: &Path,
    cache_dir: &Path,
    cached_recording: Option<Arc<RecordingIndex>>,
    cancel: &AtomicBool,
) -> Result<LoadedCatalogue, String> {
    load_picker_catalogue(recorded, revision, game, user, cache_dir, cached_recording, false, cancel)
}

#[expect(clippy::too_many_arguments, reason = "the worker verifies one recording and one installed game scope")]
pub fn load_picker_catalogue(
    recorded: &Recorded,
    revision: &str,
    game: &Path,
    user: &Path,
    cache_dir: &Path,
    cached_recording: Option<Arc<RecordingIndex>>,
    include_installed: bool,
    cancel: &AtomicBool,
) -> Result<LoadedCatalogue, String> {
    crate::pool::off_frame();
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.to_owned());
    }
    let content = crate::art::options(game, user, cache_dir);
    let (pack, played) = crate::art::play(recorded, &content);
    dashboard_base::facts::in_scope(pack.as_deref(), || {
        let catalogue = played
            .and_then(|played| {
                dashboard_base::catalogue::installed(played, &recorded.identity, recorded.sessions.iter().map(|session| &session.identity), &content).map_err(|error| error.to_string())
            })
            .map_err(|error| format!("Couldn’t read aircraft from the current game installation: {error}"))?;
        let loaded = presented(&catalogue, revision, cached_recording, || recorded_designs(recorded, revision, cancel), cancel)?;
        if !include_installed {
            return Ok(loaded);
        }
        let BuiltCatalogue::Presented(base) = &loaded.catalogue else { return Ok(loaded) };
        let Some(recording) = loaded.recording.as_ref() else { return Ok(loaded) };
        let expanded = installed_preview(base, recording, &catalogue, &content.options, cancel)?;
        Ok(LoadedCatalogue { recording: loaded.recording, catalogue: BuiltCatalogue::Expanded(Arc::new(expanded)) })
    })
}

fn installed_preview(
    base: &PresentedCatalogue,
    recording: &RecordingIndex,
    catalogue: &dashboard_base::catalogue::Catalogue,
    options: &content_reader_layers::ResolveOptions,
    cancel: &AtomicBool,
) -> Result<CatalogueIndex, String> {
    use content_reader_layers::content::visual::{self, Choice};
    use native_air::aircraft_catalogue::{Origin, Refusal, RefusalKind};
    let mods = visual::installed(options, cancel).map_err(|error| format!("Couldn't list installed mods: {error}"))?;
    let mut entries: Vec<_> = base.entries().cloned().collect();
    let mut origins = base.origins().to_vec();
    let mut warnings = base.warnings().to_vec();
    let replay_ids: BTreeSet<_> = base.origins().iter().filter_map(|origin| match origin {
        Origin::Mod { id, .. } => Some(id.as_str()),
        _ => None,
    }).collect();
    for item in mods {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.to_owned());
        }
        if item.problem.is_some() || replay_ids.contains(item.recorded_id.as_str()) || replay_ids.contains(item.id.as_str()) {
            continue;
        }
        let choice = Choice { id: item.id, name: item.name };
        let id = format!("visual:{}", choice.id);
        let (scoped, plan) = match visual::mount_aircraft_catalogue(&catalogue.content.layers, options, &choice, &[], cancel) {
            Ok(scoped) => scoped,
            Err(error) if cancel.load(Ordering::Acquire) => return Err(error.to_string()),
            Err(error) => {
                warnings.push(format!("Couldn't read {}: {error}", choice.name));
                continue;
            }
        };
        if plan.order.is_empty() {
            warnings.extend(plan.warnings);
            continue;
        }
        let input = PresentationInput {
            layers: &scoped,
            localisation: Some(&catalogue.localisation),
            language: &catalogue.recorded_language,
            visual_mods: &[],
            visual_revision: &plan.revision,
            visual_warnings: &plan.warnings,
        };
        let rows = match native_air::aircraft_catalogue::installed_entries(recording, &input, &id, cancel) {
            Ok(rows) => rows,
            Err(error) if cancel.load(Ordering::Acquire) => return Err(error.to_string()),
            Err(error) => {
                warnings.push(format!("Couldn't read aircraft from {}: {error}", choice.name));
                continue;
            }
        };
        for mut entry in rows {
            if let Some(origin) = entry.origin.clone() {
                origins.push(origin);
            }
            if entry.refusal.is_none() {
                entry.refusal = Some(Refusal { kind: RefusalKind::OutsideReplay, reason: "This installed model’s mod is outside the recording’s stack.".into() });
            }
            entries.push(entry);
        }
    }
    Ok(CatalogueIndex::new(base.version().clone(), entries, origins, warnings))
}

fn presented(
    catalogue: &dashboard_base::catalogue::Catalogue,
    revision: &str,
    cached_recording: Option<Arc<RecordingIndex>>,
    designs: impl FnOnce() -> std::io::Result<RecordedDesigns>,
    cancel: &AtomicBool,
) -> Result<LoadedCatalogue, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.to_owned());
    }
    let base_layers = catalogue.content.layers.without_overlays().unwrap_or_else(|| catalogue.content.layers.clone());
    let recorded_stack_key = base_layers.art_stack_key();
    let recording = match cached_recording {
        Some(held) if held.recording_revision() == revision && held.recorded_stack_key() == recorded_stack_key => held,
        _ => {
            let designs = designs().map_err(|error| format!("Couldn’t read aircraft from the recording: {error}"))?;
            Arc::new(RecordingIndex::build(designs, &catalogue.content.layers, Some(&catalogue.localisation)))
        }
    };
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.to_owned());
    }
    let input = PresentationInput {
        layers: &catalogue.content.layers,
        localisation: Some(&catalogue.localisation),
        language: &catalogue.recorded_language,
        visual_mods: &[],
        visual_revision: "",
        visual_warnings: &catalogue.warnings,
    };
    let presented = Arc::new(PresentedCatalogue::build(&recording, &input));
    Ok(LoadedCatalogue::from_presented(recording, presented))
}

fn design_column(table: replay_data::rows::TableId, name: &str) -> Result<ColumnId, String> {
    let at = u16::try_from(dataset::fold::column(table, name)).map_err(|_| format!("{table:?} has no {name} column this build reads"))?;
    Ok(ColumnId { table: recording::TableId::from(table), field: Field::Value(at) })
}

fn cell_bytes<'a>(cell: &'a Cell<'_>) -> Option<&'a [u8]> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => Some(bytes),
        _ => None,
    }
}

fn whole(standings: &Standings) -> Vec<(Hour, Hour)> {
    standings.runs.iter().filter(|run| matches!(run.stood, Stood::Held { standing: Standing::Complete, .. })).map(|run| (run.first, run.last)).collect()
}

fn both(left: &[(Hour, Hour)], right: &[(Hour, Hour)]) -> Vec<(Hour, Hour)> {
    let mut out = Vec::new();
    for &(first, last) in left {
        for &(other_first, other_last) in right {
            let (from, to) = (first.max(other_first), last.min(other_last));
            if from <= to {
                out.push((from, to));
            }
        }
    }
    out
}

fn recorded_designs(recorded: &Recorded, revision: &str, cancel: &AtomicBool) -> std::io::Result<RecordedDesigns> {
    use replay_data::rows::TableId as Table;
    let cancelled = || std::io::Error::new(std::io::ErrorKind::Interrupted, CANCELLED);
    let refused = |refusal: recording::Refusal| std::io::Error::other(recording_facts::refused(refusal));
    let mods: BTreeMap<String, String> = recorded.identity.mods.iter().map(|recorded| (recorded.id.clone(), recorded.display_name.clone())).collect();
    let mut found = DesignRows::default();
    let columns = (|| Ok::<_, String>((design_column(Table::VariantDefinitions, "equipment_token")?, design_column(Table::VariantDefinitions, "explicit_entity")?, design_column(Table::LexicalTokens, "literal")?)))();
    let (equipment, entity, literal) = match columns {
        Ok(columns) => columns,
        Err(why) => return Ok(found.designs(revision.to_owned(), mods, &recorded.identity.language, vec![format!("Recorded designs were not read: {why}")])),
    };
    let read: Vec<ColumnId> = [Some(equipment), Some(entity), design_column(Table::VariantDefinitions, "display_name").ok(), design_column(Table::VariantDefinitions, "variant_name").ok()].into_iter().flatten().collect();
    let reader = recorded.reader();
    let generation = recording::Generation::new(0);
    for run in &reader.branches().runs {
        if cancel.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        if run.last < run.first {
            continue;
        }
        let alone = Choices { parents: BTreeMap::from([(run.id, None)]) };
        let line = reader.line(u64::from(run.id.0), &alone).map_err(|refused| std::io::Error::other(refused.to_string()))?;
        let mut batch = reader.batch(&generation);
        let (variants, tokens) = (batch.standings(&line, equipment.table, run.first..=run.last), batch.standings(&line, literal.table, run.first..=run.last));
        let mut answers = batch.run(None);
        let variants = answers.take(variants).map_err(refused)?;
        let tokens = answers.take(tokens).map_err(refused)?;
        drop(answers);
        for (first, last) in both(&whole(&variants), &whole(&tokens)) {
            if cancel.load(Ordering::Acquire) {
                return Err(cancelled());
            }
            let at = |hour: Hour| At { revision: reader.revision(), line: line.id, hour };
            let mut batch = reader.batch(&generation);
            let starts: Vec<_> = read.iter().map(|&column| batch.column(&at(first), column, Keys::All)).collect();
            let moved: Vec<_> = read.iter().filter(|_| last > first).map(|&column| batch.moves(&at(first), &at(last), column)).collect();
            let named = batch.column(&at(last), literal, Keys::All);
            let mut answers = batch.run(None);
            let mut rows: HashMap<Key, Vec<Cell<'static>>> = HashMap::new();
            for (at, asked) in starts.into_iter().enumerate() {
                let start = answers.take(asked).map_err(refused)?;
                for (key, cell) in start.values.iter() {
                    rows.entry(key).or_insert_with(|| vec![Cell::Absent; read.len()])[at] = cell.into_owned();
                }
            }
            let mut changes: Vec<(Hour, usize, Key, Cell<'static>)> = Vec::new();
            for (at, asked) in moved.into_iter().enumerate() {
                match answers.take(asked).map_err(refused)? {
                    Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, at, key, cell))),
                    Moves::Whole(why) => return Err(std::io::Error::other(format!("Recorded designs were not read whole: the design table changed as a whole ({why:?}) inside hours {first} to {last}"))),
                }
            }
            let names: HashMap<Key, String> = answers
                .take(named)
                .map_err(refused)?
                .values
                .iter()
                .filter_map(|(key, cell)| Some((key, std::str::from_utf8(cell_bytes(&cell)?).ok()?.to_owned())))
                .collect();
            drop(answers);
            let mut note = |row: &[Cell<'static>]| {
                let [equipment, entity, labels @ ..] = row else { return };
                let Some(model) = cell_bytes(entity).filter(|bytes| !bytes.is_empty()) else { return };
                let kind = match equipment {
                    Cell::Value(scalar) => scalar.number().and_then(|number| u32::try_from(number).ok()).and_then(|token| names.get(&Key::from(token))).map_or("", String::as_str),
                    _ => "",
                };
                found.note(kind, model, labels.iter().filter_map(cell_bytes));
            };
            rows.values().for_each(|row| note(row));
            changes.sort_by_key(|change| change.0);
            for hour in changes.chunk_by(|left, right| left.0 == right.0) {
                let mut touched = Vec::with_capacity(hour.len());
                for (_, at, key, cell) in hour {
                    rows.entry(*key).or_insert_with(|| vec![Cell::Absent; read.len()])[*at] = cell.clone();
                    touched.push(*key);
                }
                touched.sort_unstable();
                touched.dedup();
                touched.iter().filter_map(|key| rows.get(key)).for_each(|row| note(row));
            }
        }
    }
    Ok(found.designs(revision.to_owned(), mods, &recorded.identity.language, Vec::new()))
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
