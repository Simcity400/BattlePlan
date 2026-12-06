use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use app_state::app::AppEvent;
use app_state::map::{AircraftState, AircraftStatus, Camera, MapEvent, MapSurface};
use app_state::session::{Joins, RecordingId, Role};
use egui::{Id, Pos2, Rect, Sense, Vec2, WidgetInfo, WidgetType};
use taffy::prelude::*;
use native_air::aircraft_catalogue::{
    AircraftEntry, AircraftKind, CatalogueCache, CatalogueIndex, CataloguePage, CatalogueQuery, OriginFilter, PresentationInput, PresentedCatalogue,
    DesignRows, RecordedDesigns, RecordingIndex, UNKNOWN_ORIGIN_TEXT, model_label,
};
use recording::{At, Cell, Choices, ColumnId, Field, Hour, Key, Keys, Moves, Scalar, Standing, Standings, Stood};
use replay::campaign::recorded::Recorded;
use scene_style::{SpaceRole, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, MenuItem, Size};
use crate::menu::{Look, Menu, build};
use crate::icons::Icon;

pub const AIRCRAFT: &str = "Aircraft";
pub const FREE_CAMERA_LABEL: &str = "Free Camera";
pub const FREE_CAMERA: &str = "Flying as a free camera. Choose an aircraft to pilot it.";
pub const CHOOSE_AIRCRAFT: &str = "Choose the Aircraft to Fly";
pub const SEARCH_PLACEHOLDER: &str = "Search aircraft, equipment or country";
pub const SEARCH_LABEL: &str = "Search aircraft";
pub const ORIGINS_LABEL: &str = "Where the aircraft come from";
pub const ALL_ORIGINS: &str = "All";
pub const READING_AIRCRAFT: &str = crate::missing::BUSY;
pub const NO_MATCH: &str = "No aircraft match the search.";
pub const NO_ORIGIN_MATCH: &str = "No aircraft come from here.";
pub const NO_AIRCRAFT: &str = "There are no aircraft to list.";
pub const NO_ANIMATION: &str = "No animation";
pub const CANT_BE_FLOWN: &str = "Can’t be flown";
pub const EJECT_LABEL: &str = "Go back to the free camera";
pub const EJECT_TOOLTIP: &str = "Back to the Free Camera";
pub const CLOSE_LABEL: &str = "Close the aircraft list";
pub const CLOSE_TOOLTIP: &str = "Close";
pub const CLICK_TO_EJECT: &str = "Click again to go back to the free camera";
pub const NO_GAME_FOLDERS: &str = "Choose the game and user folders in Settings to list aircraft from your current game installation.";
pub const AIRCRAFT_LIST: &str = "Aircraft List";

pub fn trigger_id() -> Id {
    Id::new("aircraft_picker_trigger")
}

pub fn popover_id() -> Id {
    Id::new("aircraft_picker_popover")
}

pub fn search_id() -> Id {
    Id::new("aircraft_picker_search")
}

pub fn eject_id() -> Id {
    Id::new("aircraft_picker_eject")
}

pub fn close_id() -> Id {
    Id::new("aircraft_picker_close")
}

pub fn retry_id() -> Id {
    Id::new("aircraft_picker_retry")
}

pub fn origin_tab_id(filter: Option<&OriginFilter>) -> Id {
    match filter {
        None => Id::new(("aircraft_origin", "all")),
        Some(OriginFilter::Game) => Id::new(("aircraft_origin", "game")),
        Some(OriginFilter::Mod(id)) => Id::new(("aircraft_origin", "mod", id.as_str())),
    }
}

pub fn row_id(model_name: &str) -> Id {
    Id::new(("aircraft_row", model_name))
}

pub fn refused_group_id() -> Id {
    Id::new("aircraft_refused_group")
}

fn trigger_rect_id() -> Id {
    Id::new("aircraft_picker_trigger_rect")
}

fn was_open_id() -> Id {
    Id::new("aircraft_picker_was_open")
}

fn opener_id() -> Id {
    Id::new("aircraft_picker_opener")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerState {
    Free,
    Loading,
    Ready,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusLine {
    pub text: String,
    pub alert: bool,
}

pub fn trigger_state(chosen: Option<&str>, status: Option<&AircraftStatus>) -> TriggerState {
    let Some(name) = chosen else { return TriggerState::Free };
    match status.filter(|status| status.aircraft.as_deref() == Some(name)) {
        Some(status) => match status.state {
            AircraftState::Loading => TriggerState::Loading,
            AircraftState::Ready => TriggerState::Ready,
            AircraftState::Refused(_) => TriggerState::Refused,
        },
        None => TriggerState::Loading,
    }
}

pub fn status_line(chosen_name: Option<&str>, chosen_title: Option<&str>, status: Option<&AircraftStatus>) -> Option<StatusLine> {
    let Some(name) = chosen_name else {
        return Some(StatusLine { text: FREE_CAMERA.to_owned(), alert: false });
    };
    let title = chosen_title.map(str::to_owned).unwrap_or_else(|| model_label(name));
    match status.filter(|status| status.aircraft.as_deref() == Some(name)) {
        None | Some(AircraftStatus { state: AircraftState::Loading, .. }) => Some(StatusLine {
            text: format!("{title} {}", crate::missing::BUSY),
            alert: false,
        }),
        Some(AircraftStatus { state: AircraftState::Ready, .. }) => Some(StatusLine {
            text: format!("Flying {title}"),
            alert: false,
        }),
        Some(AircraftStatus { state: AircraftState::Refused(reason), .. }) => {
            crate::missing::met(&title, reason, None);
            Some(StatusLine {
                text: format!("{title} can’t be flown. Flying as a free camera."),
                alert: true,
            })
        }
    }
}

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
}

pub enum BuiltCatalogue {
    Presented(Arc<PresentedCatalogue>),
    Index(Arc<CatalogueIndex>),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Toggle,
    Close,
    Query(String),
    Origin(Option<OriginFilter>),
    Retry,
    VisibleTags(Vec<String>),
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
            Action::Retry => {
                self.failed = None;
                self.cancel_in_flight();
                self.cache.invalidate_presented();
                self.presented = None;
                self.synthetic = None;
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
        }
        self.presented = None;
        self.synthetic = None;
        self.visible_tags.clear();
        if scope.is_none() {
            self.open = false;
        }
        self.scope = scope;
    }

    pub fn next_job(&mut self) -> Option<JobSpec> {
        if !self.open || self.catalogue().is_some() || self.in_flight.is_some() || self.failed.is_some() {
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
        Some(JobSpec { job_id, scope, cancel, cached_recording: self.recording.clone() })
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
            count: scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome.aircraft_initial_flag_rows_count,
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
            catalogue: self.catalogue(),
            loading: self.in_flight.is_some(),
            failed: self.failed.as_deref(),
            status,
            flags,
            visible_tags: &self.visible_tags,
        }
    }
}

pub struct View<'a> {
    pub open: bool,
    pub query: &'a str,
    pub origin: Option<&'a OriginFilter>,
    pub catalogue: Option<&'a CatalogueIndex>,
    pub loading: bool,
    pub failed: Option<&'a str>,
    pub status: Option<&'a AircraftStatus>,
    pub flags: &'a BTreeMap<String, Result<egui::TextureId, String>>,
    pub visible_tags: &'a [String],
}

const CANCELLED: &str = "Aircraft catalogue cancelled";

#[expect(clippy::too_many_arguments, reason = "off-frame aircraft catalogue loader takes recording path, revision, join choices, shared replay, folders, cache, reusable index and cancel flag")]
pub fn load_catalogue(
    path: &Path,
    revision: &str,
    choices: &BTreeMap<u64, u64>,
    replay: Option<Arc<replay::campaign::Replay>>,
    game: &Path,
    user: &Path,
    cache_dir: &Path,
    cached_recording: Option<Arc<RecordingIndex>>,
    cancel: &AtomicBool,
) -> Result<LoadedCatalogue, String> {
    crate::pool::off_frame();
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.to_owned());
    }
    let key = dashboard_base::SourceKey { source_id: "battleplan-aircraft".into(), revision: revision.to_owned() };
    let source = match replay {
        Some(replay) => dashboard_base::Source::from_replay(key, path.to_owned(), replay, cancel),
        None => dashboard_base::Source::open_choosing(key, path.to_owned(), choices, cancel),
    }
    .map_err(|error| format!("Couldn’t open the recording for aircraft: {error}"))?;
    let options = content_reader_layers::ResolveOptions { game_dir: game.to_owned(), user_dir: user.to_owned(), cache_dir: cache_dir.to_owned() };
    let content = dashboard_base::products::ContentOptions { options, allow_unverified: true, presentation: Default::default() };
    source.in_scope(|| {
        let catalogue = dashboard_base::catalogue::catalogue(&source, &content).map_err(|error| format!("Couldn’t read aircraft from the current game installation: {error}"))?;
        presented(&catalogue, revision, cached_recording, || native_air::aircraft_catalogue::scan_recording(source.replay_ref().recording(), revision, cancel), cancel)
    })
}

pub fn load_reader_catalogue(
    recorded: &Recorded,
    revision: &str,
    game: &Path,
    user: &Path,
    cache_dir: &Path,
    cached_recording: Option<Arc<RecordingIndex>>,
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
        presented(&catalogue, revision, cached_recording, || recorded_designs(recorded, revision, cancel), cancel)
    })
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

fn distinct_tags(entries: &[AircraftEntry]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for tag in entries.iter().filter_map(|entry| entry.country.as_ref()) {
        if seen.insert(tag.as_str()) {
            out.push(tag.clone());
        }
    }
    out
}

fn chosen_title(camera: &Camera, catalogue: Option<&CatalogueIndex>) -> Option<String> {
    let name = camera.aircraft.as_deref()?;
    Some(catalogue.and_then(|index| index.entry_by_name(name)).map_or_else(|| model_label(name), |entry| entry.label.clone()))
}

pub fn chip(camera: &Camera, view: &View<'_>) -> crate::frame::AircraftChip {
    let chosen_name = camera.aircraft.as_deref();
    let title = chosen_title(camera, view.catalogue);
    let spoken = match &title {
        Some(title) => format!("{AIRCRAFT}: {title}"),
        None => format!("{AIRCRAFT}: none, free camera"),
    };
    let tip = status_line(chosen_name, title.as_deref(), view.status).map_or_else(|| CHOOSE_AIRCRAFT.to_owned(), |line| line.text);
    let dot = match trigger_state(chosen_name, view.status) {
        TriggerState::Loading => Some(crate::frame::Dot::Busy),
        TriggerState::Refused => Some(crate::frame::Dot::Refused),
        TriggerState::Free | TriggerState::Ready => None,
    };
    crate::frame::AircraftChip { title: title.unwrap_or_else(|| FREE_CAMERA_LABEL.to_owned()), spoken, tip, open: view.open, dot }
}

pub fn anchor_at(ctx: &egui::Context, rect: Rect, open: bool, opener: Id) {
    ctx.data_mut(|data| {
        data.insert_temp(trigger_rect_id(), rect);
        data.insert_temp(opener_id(), opener);
    });
    let was_open = ctx.data(|data| data.get_temp::<bool>(was_open_id())).unwrap_or(false);
    if was_open && !open {
        ctx.memory_mut(|memory| memory.request_focus(opener));
        ctx.data_mut(|data| data.insert_temp(was_open_id(), false));
    }
}

pub fn popover(ctx: &egui::Context, kit: &Kit, camera: &Camera, view: &View<'_>, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let anchor = ctx
        .data(|data| data.get_temp::<Rect>(trigger_rect_id()))
        .unwrap_or_else(|| Rect::from_min_size(Pos2::new(kit.space(SpaceRole::Sm), kit.c.header_height), Vec2::new(kit.c.aircraft_trigger_fallback_width, kit.c.tab_height)));
    let was_open = ctx.data(|data| data.get_temp::<bool>(was_open_id())).unwrap_or(false);
    let mut query = view.query.to_owned();
    let meta = view.catalogue.and_then(|index| index.page(&CatalogueQuery { query: view.query.to_owned(), first: 0, count: 1, origin: view.origin.cloned() }).ok());
    if let (Some(chosen_origin), Some(page)) = (view.origin, &meta)
        && !page.origins.iter().any(|entry| entry.origin.matches(chosen_origin))
    {
        acts.push(Act::Aircraft(Action::Origin(None)));
    }
    let c = kit.compact().c;
    let config = kit_ui::PopoverConfig::new(popover_id(), kit_ui::AnchorRect::of(anchor), AIRCRAFT_LIST).align(kit_ui::PopoverAlign::End).width(c.aircraft_popover_width).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(ctx.data(|data| data.get_temp::<Id>(opener_id())).unwrap_or_else(trigger_id)));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let c = m.kit.c;
        header_bar(m, camera, acts);
        if let Some(page) = &meta
            && !page.origins.is_empty()
        {
            origin_tabs(m, page, view.origin, acts);
        }
        m.boxed(Style { padding: build::pad(c.picker_search_inset, c.picker_search_inset), ..build::row(0.0) }, |m| {
            let field = m.field(search_id(), &mut query, SEARCH_LABEL, SEARCH_PLACEHOLDER, Some(Icon::Search));
            if !was_open {
                field.request_focus();
            }
        });
        if query != view.query {
            acts.push(Act::Aircraft(Action::Query(query)));
        }
        status_strip(m, camera, view);
        if let Some(why) = view.failed {
            failure_banner(m, COULD_NOT_LOAD, Some(why), true, acts);
        } else if let (Some(index), Some(page)) = (view.catalogue, &meta) {
            free_camera_row(m, camera, acts);
            catalogue_list(m, camera, view, index, page, countries, acts);
        } else {
            m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(0.0) }, |m| m.note(READING_AIRCRAFT));
        }
    });
    ctx.data_mut(|data| data.insert_temp(was_open_id(), true));
    if out.closed {
        kit_ui::popover_close(ctx, popover_id(), false);
        acts.push(Act::Aircraft(Action::Close));
    }
}

pub const COULD_NOT_LOAD: &str = "Couldn’t load aircraft.";

fn header_bar(m: &mut Menu<'_>, camera: &Camera, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    m.boxed(Style { size: taffy::Size { width: auto(), height: length(c.popover_heading_height) }, padding: build::pad(c.menu_row_pad_x, 0.0), ..build::row(c.menu_item_gap) }, |m| {
        m.label(AIRCRAFT, c.heading_font, c.overlay_ink, false);
        if camera.aircraft.is_some() && m.ghost(eject_id(), Icon::Eject, EJECT_LABEL, false, c.popover_action_size, c.menu_icon_size).clicked() {
            acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(None)))));
        }
        if m.ghost(close_id(), Icon::Close, CLOSE_LABEL, false, c.popover_action_size, c.menu_icon_size).clicked() {
            acts.push(Act::Aircraft(Action::Close));
        }
    });
}

fn origin_tabs(m: &mut Menu<'_>, page: &CataloguePage, selected: Option<&OriginFilter>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let mut filters: Vec<Option<OriginFilter>> = vec![None];
    let mut labels: Vec<String> = vec![format!("{ALL_ORIGINS} ({})", page.found)];
    for entry in &page.origins {
        filters.push(Some(entry.origin.filter()));
        labels.push(format!("{} ({})", entry.origin.tab_label(), entry.count));
    }
    let at = filters.iter().position(|filter| filter.as_ref() == selected);
    m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), flex_wrap: FlexWrap::Wrap, ..build::row(c.tab_gap) }, |m| {
        m.named(Id::new("aircraft origins"), egui::accesskit::Role::Group, ORIGINS_LABEL, |m| {
            let track = Style { padding: build::pad(c.tab_track_pad, c.tab_track_pad), flex_wrap: FlexWrap::Wrap, ..build::row(c.tab_gap) };
            let at_track = m.add(track, crate::menu::Kind::Fill { role: c.tab_track_band, radius: m.kit.tokens.radius.get(c.chip_radius), opacity: 1.0 });
            m.inside(at_track, |m| {
                for (index, (filter, label)) in filters.iter().zip(&labels).enumerate() {
                    let on = at == Some(index);
                    let style = Style { size: taffy::Size { width: auto(), height: length(c.tab_height) }, padding: build::pad(c.tab_pad_x, 0.0), justify_content: JustifyContent::CENTER, ..build::row(0.0) };
                    let (response, ()) = m.hit(origin_tab_id(filter.as_ref()), Look::Segment { selected: on }, Sense::click(), style, |m, _| {
                        m.text(label, c.tab_font, if on { c.tab_selected_ink } else { c.tab_ink });
                    });
                    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, label.as_str()));
                    if response.clicked() && !on {
                        acts.push(Act::Aircraft(Action::Origin(filter.clone())));
                    }
                }
            });
        });
    });
}

fn status_strip(m: &mut Menu<'_>, camera: &Camera, view: &View<'_>) {
    let title = chosen_title(camera, view.catalogue);
    let Some(line) = status_line(camera.aircraft.as_deref(), title.as_deref(), view.status) else { return };
    if line.alert {
        failure_banner(m, &line.text, None, false, &mut Vec::new());
    } else {
        let c = m.kit.c;
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::column(0.0) }, |m| m.said(&line.text, TypeRole::Label, c.overlay_quiet_ink, egui::accesskit::Role::Status));
    }
}

fn failure_banner(m: &mut Menu<'_>, message: &str, detail: Option<&str>, retry: bool, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let band = m.add(Style { padding: build::pad(c.notice_pad_x, c.notice_pad_y), margin: taffy::Rect { left: length(0.0), right: length(0.0), top: length(c.popover_compact_pad), bottom: length(c.popover_compact_pad) }, ..build::row(c.notice_gap) }, crate::menu::Kind::Fill { role: c.error_band, radius: m.kit.tokens.radius.get(c.control_radius), opacity: c.notice_opacity });
    m.inside(band, |m| {
        m.icon(Icon::Alert, c.menu_icon_size, c.negative_ink, false);
        m.boxed(build::grow(build::column(c.menu_item_gap)), |m| {
            m.said(message, TypeRole::Body, c.overlay_ink, egui::accesskit::Role::Alert);
            if let Some(detail) = detail.filter(|text| !text.is_empty()) {
                m.wrapped(detail, TypeRole::Label, c.overlay_quiet_ink);
            }
            if retry && m.boxed(build::row(0.0), |m| m.button_as(retry_id(), Kind::Secondary, Size::Small, None, crate::chrome::TRY_AGAIN, true)).clicked() {
                acts.push(Act::Aircraft(Action::Retry));
            }
        });
    });
}

fn free_camera_row(m: &mut Menu<'_>, camera: &Camera, acts: &mut Vec<Act>) {
    let free = camera.aircraft.is_none();
    if m.item_as(Id::new("aircraft free camera row"), &MenuItem::new(FREE_CAMERA_LABEL).icon(Icon::Eye).checked(free)).clicked() && !free {
        acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(None)))));
    }
}

fn catalogue_list(m: &mut Menu<'_>, camera: &Camera, view: &View<'_>, index: &CatalogueIndex, meta: &CataloguePage, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let matching = meta.matching as usize;
    let flyable = meta.flyable as usize;
    if matching == 0 {
        let empty = if !view.query.trim().is_empty() {
            NO_MATCH
        } else if view.origin.is_some() {
            NO_ORIGIN_MATCH
        } else {
            NO_AIRCRAFT
        };
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(0.0) }, |m| m.note(empty));
        return;
    }
    let has_refused = flyable < matching;
    let total_rows = matching + usize::from(has_refused);
    let entry_index = |virtual_row: usize| -> Option<usize> {
        if !has_refused {
            return Some(virtual_row);
        }
        match virtual_row.cmp(&flyable) {
            std::cmp::Ordering::Less => Some(virtual_row),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(virtual_row - 1),
        }
    };
    let ctx = m.ctx();
    let list = Id::new("aircraft_picker_scroll");
    let row_height = c.aircraft_row_height;
    let height = c.picker_height.min(total_rows as f32 * row_height);
    let offset = crate::menu::build::offset_of(&ctx, list);
    let first = (offset / row_height).floor() as usize;
    let last = (((offset + height) / row_height).ceil() as usize + 1).min(total_rows);
    let shown: Vec<usize> = (first.min(total_rows)..last).filter_map(entry_index).collect();
    let slice = match (shown.first(), shown.last()) {
        (Some(&a), Some(&z)) => index.page(&CatalogueQuery { query: view.query.to_owned(), first: a as u32, count: (z - a + 1) as u32, origin: view.origin.cloned() }).ok(),
        _ => None,
    };
    let visible_tags = slice.as_ref().map(|page| distinct_tags(&page.entries)).unwrap_or_default();
    m.list(list, total_rows, row_height, c.picker_height, |m, virtual_row| match entry_index(virtual_row) {
        None => {
            let label = format!("{CANT_BE_FLOWN} · {}", meta.refused_count());
            m.boxed(Style { size: taffy::Size { width: auto(), height: length(row_height) }, padding: build::pad(c.row_pad_x, 0.0), align_items: AlignItems::FLEX_END, ..build::row(0.0) }, |m| m.group(&label));
        }
        Some(at) => {
            if let Some(page) = &slice
                && let Some(entry) = at.checked_sub(page.first as usize).and_then(|offset| page.entries.get(offset))
            {
                aircraft_row(m, camera, view, entry, countries, acts);
            } else {
                m.space(row_height);
            }
        }
    });
    if visible_tags != view.visible_tags {
        acts.push(Act::Aircraft(Action::VisibleTags(visible_tags)));
    }
}

fn aircraft_row(m: &mut Menu<'_>, camera: &Camera, view: &View<'_>, entry: &AircraftEntry, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let refused = entry.refusal.as_ref();
    let flyable = refused.is_none();
    let picked = camera.aircraft.as_deref() == Some(entry.name.as_str());
    let (origin_text, origin_tip) = match &entry.origin {
        Some(origin) => origin.source_text(),
        None => (UNKNOWN_ORIGIN_TEXT, None),
    };
    let accessible = match refused {
        Some(refusal) => format!("{}, {}, {}", entry.label, origin_text, refusal.kind.picker_text()),
        None => format!("{}, {}", entry.label, origin_text),
    };
    let title = if entry.kind == AircraftKind::Mesh { format!("{} · {NO_ANIMATION}", entry.label) } else { entry.label.clone() };
    let also = entry.also_titles();
    let detail = if also.is_empty() { origin_text.to_owned() } else { format!("{origin_text} · Also {}", also.join(", ")) };
    let style = Style { size: taffy::Size { width: auto(), height: length(c.aircraft_row_height) }, padding: build::pad(c.row_pad_x, 0.0), ..build::row(m.kit.space(SpaceRole::Sm)) };
    let sense = if flyable { Sense::click() } else { Sense::hover() };
    let (response, ()) = m.hit(row_id(&entry.name), Look::Row { checked: picked, danger: false }, sense, style, |m, _| {
        m.boxed(Style { size: build::sq(c.aircraft_tile_width, c.aircraft_tile_height), align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, flex_shrink: 0.0, ..Default::default() }, |m| match entry.country.as_deref() {
            Some(tag) => {
                let art = countries.iter().find(|country| country.tag == tag).map(|country| country.art.as_ref());
                let art = match art {
                    Some(handle) => crate::components::picker::flag_art(handle, tag),
                    None => widget_core::art::Art::missing(tag, view.flags.get(tag).and_then(|held| held.as_ref().err()).map_or(crate::header::NO_FLAG, String::as_str)),
                };
                m.art(art, c.aircraft_flag_width, c.aircraft_flag_height, c.flag_radius);
            }
            None => m.icon(Icon::Plane, c.menu_icon_size, c.overlay_quiet_ink, !flyable),
        });
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(&title, c.button_font, if flyable { c.row_ink } else { c.overlay_quiet_ink }, false);
            m.label(&detail, TypeRole::Label, c.overlay_quiet_ink, false);
            if let Some(refusal) = refused {
                m.label(refusal.kind.picker_text(), TypeRole::Label, c.overlay_quiet_ink, false);
            }
        });
        if picked {
            match trigger_state(Some(&entry.name), view.status) {
                TriggerState::Ready => m.icon(Icon::Check, c.popover_icon_slot, c.row_ink, false),
                TriggerState::Refused => m.icon(Icon::Alert, c.popover_icon_slot, c.negative_ink, false),
                TriggerState::Loading | TriggerState::Free => m.text(LOADING_MARK, c.button_font, c.overlay_quiet_ink),
            }
        }
    });
    response.widget_info(|| if flyable { WidgetInfo::selected(WidgetType::Button, true, picked, accessible.as_str()) } else { WidgetInfo::labeled(WidgetType::Button, false, accessible.as_str()) });
    let mut tips = Vec::new();
    if picked && flyable {
        tips.push(CLICK_TO_EJECT.to_owned());
    }
    if let Some(origin_tip) = origin_tip {
        tips.push(origin_tip);
    }
    if !also.is_empty() {
        tips.push(format!("Also {}", also.join(", ")));
    }
    let response = if tips.is_empty() { response } else { kit_ui::on_hover_tooltip(response, &m.kit, &tips.join("\n"), false) };
    if flyable && response.clicked() {
        let next = if picked { None } else { Some(entry.name.clone()) };
        acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(next)))));
    }
}

pub const LOADING_MARK: &str = "…";

#[cfg(test)]
mod tests {
    use super::*;
    use native_air::aircraft_catalogue::{Origin, PresentationVersion, Refusal, RefusalKind};

    fn sample_scope(role: u16, recording: &str, revision: &str, game: Option<&str>) -> Scope {
        Scope {
            role: Role(role),
            recording: RecordingId(recording.to_owned()),
            revision: revision.to_owned(),
            joins: Joins::default(),
            game: game.map(PathBuf::from),
            user: game.map(|g| PathBuf::from(format!("{g}-user"))),
        }
    }

    fn sample_index(revision: &str) -> Arc<CatalogueIndex> {
        let version = PresentationVersion {
            recording_revision: revision.to_owned(),
            content_stack_key: [3; 32],
            visual_mods: Vec::new(),
            visual_revision: String::new(),
            language: "english".to_owned(),
        };
        let vanilla = Origin::Game { dlc: None };
        let entries = vec![
            AircraftEntry {
                name: "zz_kestrel_entity".into(),
                kind: AircraftKind::Entity,
                label: "Sky Kestrel".into(),
                titles: vec!["Sky Kestrel".into()],
                variants: Vec::new(),
                country: Some("ZZA".into()),
                references: Vec::new(),
                refusal: None,
                origin: Some(vanilla.clone()),
            },
            AircraftEntry {
                name: "zz_broken_entity".into(),
                kind: AircraftKind::Unregistered,
                label: "Broken Gull".into(),
                titles: vec!["Broken Gull".into()],
                variants: Vec::new(),
                country: Some("ZZB".into()),
                references: Vec::new(),
                refusal: Some(Refusal { kind: RefusalKind::NoGeometry, reason: "it names no pdxmesh".into() }),
                origin: Some(vanilla.clone()),
            },
        ];
        Arc::new(CatalogueIndex::new(version, entries, vec![vanilla], Vec::new()))
    }

    #[test]
    fn stale_jobs_are_cancelled_and_dropped_on_role_revision_and_folder_switches() {
        let mut picker = AircraftPicker::default();
        let scope_a = sample_scope(0, "camp-a", "rev-1", Some("/game"));
        picker.sync_scope(Some(scope_a.clone()));
        picker.open();

        let job1 = picker.next_job().expect("first job starts when opened");
        assert!(!job1.cancel.load(Ordering::Acquire));
        assert!(picker.next_job().is_none(), "no duplicate job while one is in flight");

        let scope_b = sample_scope(1, "camp-b", "rev-2", Some("/game"));
        picker.sync_scope(Some(scope_b.clone()));
        assert!(job1.cancel.load(Ordering::Acquire), "switching role cancels the previous scan");

        let job2 = picker.next_job().expect("new job starts for the switched role");
        assert_ne!(job1.job_id, job2.job_id);

        assert!(
            !picker.finish(JobResult {
                job_id: job1.job_id,
                scope: scope_a,
                outcome: Ok(LoadedCatalogue::from_index(sample_index("rev-1"))),
            }),
            "late result from the old role is rejected as stale"
        );
        assert_eq!(picker.stale_dropped, 1);
        assert!(picker.catalogue().is_none(), "stale job never populates the new campaign's catalogue");

        assert!(picker.finish(JobResult {
            job_id: job2.job_id,
            scope: scope_b.clone(),
            outcome: Ok(LoadedCatalogue::from_index(sample_index("rev-2"))),
        }));
        assert_eq!(picker.catalogue().unwrap().version().recording_revision, "rev-2");

        let scope_rev3 = sample_scope(1, "camp-b", "rev-3", Some("/game"));
        picker.sync_scope(Some(scope_rev3.clone()));
        assert!(picker.catalogue().is_none(), "revision switch invalidates the previous catalogue");
        let job3 = picker.next_job().expect("revision switch starts a new catalogue build");
        assert!(
            !picker.finish(JobResult {
                job_id: job2.job_id,
                scope: scope_b,
                outcome: Err("late failure".into()),
            }),
            "late error from an older revision cannot overwrite the active revision"
        );
        assert!(picker.failed().is_none());
        assert!(picker.finish(JobResult {
            job_id: job3.job_id,
            scope: scope_rev3,
            outcome: Ok(LoadedCatalogue::from_index(sample_index("rev-3"))),
        }));
        assert_eq!(picker.catalogue().unwrap().version().recording_revision, "rev-3");
    }

    #[test]
    fn missing_game_folders_report_named_failure_and_retry_recovers_when_configured() {
        let mut picker = AircraftPicker::default();
        picker.sync_scope(Some(sample_scope(0, "camp-a", "rev-1", None)));
        picker.open();
        assert!(picker.next_job().is_none(), "missing folders refuse immediately without spawning a worker");
        assert_eq!(picker.failed(), Some(NO_GAME_FOLDERS));

        picker.sync_scope(Some(sample_scope(0, "camp-a", "rev-1", Some("/game"))));
        assert!(picker.failed().is_none(), "configuring folders clears the refusal");
        let job = picker.next_job().expect("configuring folders starts a real load");
        assert!(picker.finish(JobResult {
            job_id: job.job_id,
            scope: job.scope,
            outcome: Err("temporary read failure".into()),
        }));
        assert_eq!(picker.failed(), Some("temporary read failure"));
        assert!(picker.apply(Action::Retry));
        assert!(picker.failed().is_none());
        assert!(picker.next_job().is_some(), "Retry starts a fresh job");
    }

    #[test]
    fn status_line_and_trigger_state_cover_free_loading_ready_and_refused() {
        assert_eq!(trigger_state(None, None), TriggerState::Free);
        assert_eq!(status_line(None, None, None).unwrap().text, FREE_CAMERA);

        assert_eq!(trigger_state(Some("zz_kestrel_entity"), None), TriggerState::Loading);
        let loading = status_line(Some("zz_kestrel_entity"), Some("Sky Kestrel"), None).unwrap();
        assert!(!loading.alert && loading.text == format!("Sky Kestrel {}", crate::missing::BUSY));

        let ready_status = AircraftStatus { aircraft: Some("zz_kestrel_entity".into()), state: AircraftState::Ready };
        assert_eq!(trigger_state(Some("zz_kestrel_entity"), Some(&ready_status)), TriggerState::Ready);
        let ready = status_line(Some("zz_kestrel_entity"), Some("Sky Kestrel"), Some(&ready_status)).unwrap();
        assert!(!ready.alert && ready.text == "Flying Sky Kestrel");

        let refused_status = AircraftStatus {
            aircraft: Some("zz_kestrel_entity".into()),
            state: AircraftState::Refused("missing mesh file".into()),
        };
        assert_eq!(trigger_state(Some("zz_kestrel_entity"), Some(&refused_status)), TriggerState::Refused);
        let recording = std::sync::Arc::new(unheld::Unheld::default());
        let refused = {
            let _entered = recording.enter();
            status_line(Some("zz_kestrel_entity"), Some("Sky Kestrel"), Some(&refused_status)).unwrap()
        };
        assert!(refused.alert && refused.text.contains("can’t be flown") && !refused.text.contains("missing mesh file"), "the button says it cannot be flown and never why: {refused:?}");
        let met: Vec<(String, Vec<String>)> = recording.groups().into_iter().map(|g| (g.reason, g.data.into_iter().map(|(data, _)| data).collect())).collect();
        assert_eq!(met, [("missing mesh file".to_owned(), vec!["Sky Kestrel".to_owned()])], "the reason goes to the recording details collector under the aircraft");

        let wrong_aircraft = AircraftStatus { aircraft: Some("other_entity".into()), state: AircraftState::Ready };
        assert_eq!(trigger_state(Some("zz_kestrel_entity"), Some(&wrong_aircraft)), TriggerState::Loading, "status for a different aircraft is treated as loading");
    }
}
