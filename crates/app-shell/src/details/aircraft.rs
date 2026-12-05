use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use app_state::app::AppEvent;
use app_state::map::{AircraftState, AircraftStatus, Camera, MapEvent, MapSurface};
use app_state::session::{Joins, RecordingId, Role};
use egui::{Align, Color32, Id, Order, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use native_air::aircraft_catalogue::{
    AircraftEntry, AircraftKind, CatalogueCache, CatalogueIndex, CataloguePage, CatalogueQuery, OriginFilter, PresentationInput, PresentedCatalogue,
    DesignRows, RecordedDesigns, RecordingIndex, UNKNOWN_ORIGIN_TEXT, model_label,
};
use recording::{At, Cell, Choices, ColumnId, Field, Hour, Key, Keys, Moves, Scalar, Standing, Standings, Stood};
use replay::campaign::recorded::Recorded;
use scene_style::{ColourRole, SpaceRole, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::Icon;

pub const AIRCRAFT: &str = "Aircraft";
pub const FREE_CAMERA_LABEL: &str = "Free camera";
pub const FREE_CAMERA: &str = "Flying as a free camera. Choose an aircraft to pilot it.";
pub const CHOOSE_AIRCRAFT: &str = "Choose the aircraft to fly";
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
pub const EJECT_TOOLTIP: &str = "Back to the free camera";
pub const CLOSE_LABEL: &str = "Close the aircraft list";
pub const CLOSE_TOOLTIP: &str = "Close";
pub const CLICK_TO_EJECT: &str = "Click again to go back to the free camera";
pub const NO_GAME_FOLDERS: &str = "Choose the game and user folders in Settings to list aircraft from your current game installation.";
pub const AIRCRAFT_LIST: &str = "Aircraft list";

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

pub fn trigger(ui: &mut Ui, kit: &Kit, camera: &Camera, view: &View<'_>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let chosen_name = camera.aircraft.as_deref();
    let title = chosen_title(camera, view.catalogue);
    let label = title.as_deref().unwrap_or(FREE_CAMERA_LABEL);
    let state = trigger_state(chosen_name, view.status);
    let line = status_line(chosen_name, title.as_deref(), view.status);
    let ink_role = if state == TriggerState::Free && !view.open { c.quiet_ink } else { c.button_ink };
    let text_ink = kit.ink(c.button_ink);
    let icon_ink = kit.ink(ink_role);
    let galley = egui::WidgetText::from(kit.text(label, c.button_font, c.button_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), c.aircraft_trigger_max_width, egui::FontSelection::Default);
    let icon_size = kit.tokens.type_scale.get(c.button_font).size;
    let gap = kit.space(SpaceRole::Xs);
    let dot_space = if matches!(state, TriggerState::Loading | TriggerState::Refused) { c.aircraft_status_dot_radius + c.aircraft_status_dot_radius + gap } else { 0.0 };
    let width = (c.button_small_pad_x + c.button_small_pad_x + icon_size + gap + galley.size().x + dot_space).max(c.tab_height);
    let (_, rect) = ui.allocate_space(Vec2::new(width, c.tab_height));
    let response = ui.interact(rect, trigger_id(), Sense::click());
    let accessible = match &title {
        Some(title) => format!("{AIRCRAFT}: {title}"),
        None => format!("{AIRCRAFT}: none, free camera"),
    };
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, view.open, accessible.as_str()));
    let radius = kit.radius(c.chip_radius);
    let fill = if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if view.open || response.hovered() || response.has_focus() {
        kit.ink(c.button_hover_band)
    } else {
        kit.ink(c.button_band)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, radius, fill);
    if response.has_focus() {
        painter.rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + c.button_small_pad_x, rect.center().y - f32::midpoint(icon_size, 0.0)), Vec2::splat(icon_size));
    crate::icons::paint(painter, icon_rect, Icon::Plane, icon_ink);
    let text_pos = Pos2::new(icon_rect.right() + gap, rect.center().y - f32::midpoint(galley.size().y, 0.0));
    painter.galley(text_pos, galley, text_ink);
    match state {
        TriggerState::Loading => {
            let dot = Pos2::new(rect.right() - c.button_small_pad_x - c.aircraft_status_dot_radius, rect.center().y);
            painter.circle_filled(dot, c.aircraft_status_dot_radius, kit.ink(c.quiet_ink));
        }
        TriggerState::Refused => {
            let dot = Pos2::new(rect.right() - c.button_small_pad_x - c.aircraft_status_dot_radius, rect.center().y);
            painter.circle_filled(dot, c.aircraft_status_dot_radius, crate::components::colour(&kit.tokens, ColourRole::Negative));
        }
        TriggerState::Free | TriggerState::Ready => {}
    }
    ui.ctx().data_mut(|data| data.insert_temp(trigger_rect_id(), rect));
    let was_open = ui.ctx().data(|data| data.get_temp::<bool>(was_open_id())).unwrap_or(false);
    if was_open && !view.open {
        ui.ctx().memory_mut(|memory| memory.request_focus(trigger_id()));
        ui.ctx().data_mut(|data| data.insert_temp(was_open_id(), false));
    }
    let tooltip = line.map_or_else(|| CHOOSE_AIRCRAFT.to_owned(), |line| line.text);
    if response.on_hover_text(tooltip).clicked() {
        acts.push(Act::Aircraft(Action::Toggle));
    }
}

fn popover_plate(ctx: &egui::Context, kit: &Kit, anchor: Rect, width: f32, add: impl FnOnce(&mut Ui, &Kit)) -> Rect {
    let screen = ctx.content_rect();
    let pad = kit.space(SpaceRole::Sm);
    let clamped_width = width.min((screen.width() - pad - pad).max(kit.c.menu_width));
    let x = anchor.left().min(screen.right() - clamped_width - pad).max(screen.left() + pad);
    let y = (anchor.bottom() + kit.space(SpaceRole::Xs)).max(screen.top() + pad);
    let max_height = (screen.bottom() - y - pad).max(kit.c.picker_height.min((screen.height() - pad - pad).max(kit.c.popover_min_size)));
    let inner = egui::Area::new(popover_id())
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(x, y))
        .constrain(true)
        .show(ctx, |ui| {
            kit_ui::floating(ui, kit, kit.overlay(), |ui, kit| {
                ui.set_width(clamped_width);
                ui.set_max_height(max_height);
                add(ui, kit);
            });
        });
    inner.response.rect
}

pub fn popover(ctx: &egui::Context, kit: &Kit, camera: &Camera, view: &View<'_>, acts: &mut Vec<Act>) {
    let anchor = ctx
        .data(|data| data.get_temp::<Rect>(trigger_rect_id()))
        .unwrap_or_else(|| Rect::from_min_size(Pos2::new(kit.space(SpaceRole::Sm), kit.c.header_height), Vec2::new(kit.c.aircraft_trigger_fallback_width, kit.c.tab_height)));
    let was_open = ctx.data(|data| data.get_temp::<bool>(was_open_id())).unwrap_or(false);
    let mut query = view.query.to_owned();
    let meta = view.catalogue.and_then(|index| {
        index
            .page(&CatalogueQuery {
                query: view.query.to_owned(),
                first: 0,
                count: 1,
                origin: view.origin.cloned(),
            })
            .ok()
    });
    if let (Some(chosen_origin), Some(page)) = (view.origin, &meta)
        && !page.origins.iter().any(|entry| entry.origin.matches(chosen_origin))
    {
        acts.push(Act::Aircraft(Action::Origin(None)));
    }
    let rect = popover_plate(ctx, kit, anchor, kit.c.aircraft_popover_width, |ui, kit| {
        header_bar(ui, kit, camera, acts);
        if let Some(page) = &meta
            && !page.origins.is_empty()
        {
            ui.add_space(kit.space(SpaceRole::Xs));
            origin_tabs(ui, kit, page, view.origin, acts);
        }
        ui.add_space(kit.space(SpaceRole::Xs));
        let field = kit_ui::field(ui, kit, &mut query, SEARCH_PLACEHOLDER, search_id());
        field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, SEARCH_LABEL));
        if !was_open {
            ctx.memory_mut(|memory| memory.request_focus(search_id()));
        }
        if query != view.query {
            acts.push(Act::Aircraft(Action::Query(query)));
        }
        ui.add_space(kit.space(SpaceRole::Xs));
        status_strip(ui, kit, camera, view);
        ui.add_space(kit.space(SpaceRole::Xs));
        if let Some(why) = view.failed {
            failure_banner(ui, kit, "Couldn’t load aircraft.", Some(why), true, acts);
        } else if let (Some(index), Some(page)) = (view.catalogue, &meta) {
            catalogue_list(ui, kit, camera, view, index, page, acts);
        } else if view.loading {
            let response = ui.label(kit.text(READING_AIRCRAFT, TypeRole::Body, kit.c.overlay_quiet_ink));
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_role(egui::accesskit::Role::Status);
                node.set_label(READING_AIRCRAFT);
            });
        } else {
            ui.label(kit.text(READING_AIRCRAFT, TypeRole::Body, kit.c.overlay_quiet_ink));
        }
    });
    ctx.data_mut(|data| data.insert_temp(was_open_id(), true));
    let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let clicked_outside = was_open
        && ctx.input(|input| {
            input.pointer.primary_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !rect.contains(pos) && !anchor.contains(pos))
        });
    if escaped || clicked_outside {
        acts.push(Act::Aircraft(Action::Close));
    }
}

fn icon_button(ui: &mut Ui, kit: &Kit, id: Id, icon: Icon, name: &str, tooltip: &str) -> Response {
    let c = &kit.c;
    let size = c.icon_button_size;
    let glyph = kit.tokens.type_scale.get(c.button_font).size;
    let (_, rect) = ui.allocate_space(Vec2::splat(size));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let fill = if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.button_hover_band)
    } else {
        Color32::TRANSPARENT
    };
    let radius = kit.radius(c.chip_radius);
    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, fill);
    }
    if response.has_focus() {
        painter.rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let ink = if response.hovered() || response.has_focus() { kit.ink(c.button_ink) } else { kit.ink(c.quiet_ink) };
    let glyph_rect = Rect::from_center_size(rect.center(), Vec2::splat(glyph));
    crate::icons::paint(painter, glyph_rect, icon, ink);
    response.on_hover_text(tooltip)
}

fn header_bar(ui: &mut Ui, kit: &Kit, camera: &Camera, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            kit_ui::heading(ui, kit, AIRCRAFT);
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, kit, close_id(), Icon::Close, CLOSE_LABEL, CLOSE_TOOLTIP).clicked() {
                acts.push(Act::Aircraft(Action::Close));
            }
            if camera.aircraft.is_some() && icon_button(ui, kit, eject_id(), Icon::Eject, EJECT_LABEL, EJECT_TOOLTIP).clicked() {
                acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(None)))));
            }
        });
    });
}

fn origin_tab(ui: &mut Ui, kit: &Kit, id: Id, label: &str, count: u32, selected: bool) -> Response {
    let c = &kit.c;
    let text = format!("{label} ({count})");
    let ink_role = if selected { c.tab_selected_ink } else { c.tab_ink };
    let ink = kit.ink(ink_role);
    let galley = egui::WidgetText::from(kit.text(text.as_str(), c.tab_font, ink_role)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::Default);
    let width = (c.tab_pad_x + c.tab_pad_x + galley.size().x).max(c.tab_height);
    let (_, rect) = ui.allocate_space(Vec2::new(width, c.tab_height));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, text.as_str()));
    let radius = kit.radius(c.chip_radius);
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, radius, kit.ink(c.tab_selected_band));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let pos = Pos2::new(rect.left() + c.tab_pad_x, rect.center().y - f32::midpoint(galley.size().y, 0.0));
    painter.galley(pos, galley, ink);
    response
}

fn origin_tabs(ui: &mut Ui, kit: &Kit, page: &CataloguePage, selected: Option<&OriginFilter>, acts: &mut Vec<Act>) {
    egui::ScrollArea::horizontal().id_salt("aircraft_origin_tabs").show(ui, |ui| {
        kit.track().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = kit.c.tab_gap;
            ui.horizontal(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::Group);
                    node.set_label(ORIGINS_LABEL);
                });
                if origin_tab(ui, kit, origin_tab_id(None), ALL_ORIGINS, page.found, selected.is_none()).clicked() && selected.is_some() {
                    acts.push(Act::Aircraft(Action::Origin(None)));
                }
                for entry in &page.origins {
                    let filter = entry.origin.filter();
                    let active = selected == Some(&filter);
                    if origin_tab(ui, kit, origin_tab_id(Some(&filter)), entry.origin.tab_label(), entry.count, active).clicked() && !active {
                        acts.push(Act::Aircraft(Action::Origin(Some(filter))));
                    }
                }
            });
        });
    });
}

fn status_strip(ui: &mut Ui, kit: &Kit, camera: &Camera, view: &View<'_>) {
    let title = chosen_title(camera, view.catalogue);
    let Some(line) = status_line(camera.aircraft.as_deref(), title.as_deref(), view.status) else {
        return;
    };
    if line.alert {
        failure_banner(ui, kit, &line.text, None, false, &mut Vec::new());
    } else {
        let response = ui.add(egui::Label::new(kit.text(&line.text, TypeRole::Label, kit.c.overlay_quiet_ink)).wrap());
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(egui::accesskit::Role::Status);
            node.set_label(line.text);
        });
    }
}

fn failure_banner(ui: &mut Ui, kit: &Kit, message: &str, detail: Option<&str>, retry: bool, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let frame = egui::Frame::new()
        .fill(kit.faded(c.error_band, c.notice_opacity))
        .corner_radius(kit.radius(c.control_radius))
        .inner_margin(egui::Margin::symmetric(c.notice_pad_x as i8, c.notice_pad_y as i8));
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            let icon_size = kit.tokens.type_scale.get(TypeRole::Body).size;
            crate::icons::draw(ui, icon_size, Icon::Alert, kit.ink(c.negative_ink));
            ui.vertical(|ui| {
                let heading = ui.add(egui::Label::new(kit.text(message, TypeRole::Body, c.overlay_ink)).wrap());
                ui.ctx().accesskit_node_builder(heading.id, |node| {
                    node.set_role(egui::accesskit::Role::Alert);
                    node.set_label(message);
                });
                if let Some(detail) = detail.filter(|text| !text.is_empty()) {
                    ui.add(egui::Label::new(kit.text(detail, TypeRole::Label, c.overlay_quiet_ink)).wrap());
                }
                if retry && ui.push_id(retry_id(), |ui| kit_ui::button(ui, kit, Kind::Secondary, Size::Small, crate::chrome::TRY_AGAIN)).inner.clicked() {
                    acts.push(Act::Aircraft(Action::Retry));
                }
            });
        });
    });
}

fn catalogue_list(ui: &mut Ui, kit: &Kit, camera: &Camera, view: &View<'_>, index: &CatalogueIndex, meta: &CataloguePage, acts: &mut Vec<Act>) {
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
        ui.label(kit.text(empty, TypeRole::Body, kit.c.overlay_quiet_ink));
        return;
    }
    let has_refused = flyable < matching;
    let total_rows = matching + usize::from(has_refused);
    let row_height = kit.c.aircraft_row_height;
    let list_height = kit.c.picker_height.min(ui.available_height().max(row_height + row_height));
    let mut visible_tags = Vec::new();
    egui::ScrollArea::vertical()
        .id_salt("aircraft_picker_scroll")
        .max_height(list_height)
        .show_rows(ui, row_height, total_rows, |ui, range| {
            let entry_index = |virtual_row: usize| -> Option<usize> {
                if has_refused {
                    match virtual_row.cmp(&flyable) {
                        std::cmp::Ordering::Less => Some(virtual_row),
                        std::cmp::Ordering::Equal => None,
                        std::cmp::Ordering::Greater => Some(virtual_row - 1),
                    }
                } else {
                    Some(virtual_row)
                }
            };
            let entry_indices: Vec<usize> = range.clone().filter_map(entry_index).collect();
            let slice = if let (Some(&first), Some(&last)) = (entry_indices.first(), entry_indices.last()) {
                index
                    .page(&CatalogueQuery {
                        query: view.query.to_owned(),
                        first: first as u32,
                        count: (last - first + 1) as u32,
                        origin: view.origin.cloned(),
                    })
                    .ok()
            } else {
                None
            };
            if let Some(page) = &slice {
                visible_tags = distinct_tags(&page.entries);
            }
            for virtual_row in range {
                match entry_index(virtual_row) {
                    None => {
                        let label = format!("{CANT_BE_FLOWN} · {}", meta.refused_count());
                        let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), row_height));
                        let response = ui.interact(rect, refused_group_id(), Sense::hover());
                        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, label.as_str()));
                        let galley = egui::WidgetText::from(kit.text(label.as_str(), kit.c.group_font, kit.c.group_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), rect.width(), egui::FontSelection::Default);
                        let pos = Pos2::new(rect.left() + kit.c.row_pad_x, rect.bottom() - galley.size().y - kit.space(SpaceRole::Xs));
                        ui.painter().galley(pos, galley, kit.ink(kit.c.group_ink));
                    }
                    Some(at) => {
                        if let Some(page) = &slice
                            && let Some(offset) = at.checked_sub(page.first as usize)
                            && let Some(entry) = page.entries.get(offset)
                        {
                            aircraft_row(ui, kit, camera, view, entry, acts);
                        }
                    }
                }
            }
        });
    if visible_tags != view.visible_tags {
        acts.push(Act::Aircraft(Action::VisibleTags(visible_tags)));
    }
}

fn aircraft_row(ui: &mut Ui, kit: &Kit, camera: &Camera, view: &View<'_>, entry: &AircraftEntry, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let refused = entry.refusal.as_ref();
    let flyable = refused.is_none();
    let picked = camera.aircraft.as_deref() == Some(entry.name.as_str());
    let width = ui.available_width();
    let (_, rect) = ui.allocate_space(Vec2::new(width, c.aircraft_row_height));
    let response = ui.interact(rect, row_id(&entry.name), if flyable { Sense::click() } else { Sense::hover() });
    let (origin_text, origin_tip) = match &entry.origin {
        Some(origin) => origin.source_text(),
        None => (UNKNOWN_ORIGIN_TEXT, None),
    };
    let accessible = match refused {
        Some(refusal) => format!("{}, {}, {}", entry.label, origin_text, refusal.kind.picker_text()),
        None => format!("{}, {}", entry.label, origin_text),
    };
    response.widget_info(|| {
        if flyable {
            WidgetInfo::selected(WidgetType::Button, true, picked, accessible.as_str())
        } else {
            WidgetInfo::labeled(WidgetType::Button, false, accessible.as_str())
        }
    });
    let radius = kit.radius(c.control_radius);
    let painter = ui.painter();
    if picked {
        painter.rect_filled(rect, radius, kit.ink(c.row_selected_band));
        painter.rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.overlay_line)), StrokeKind::Inside);
    } else if flyable && response.hovered() {
        painter.rect_filled(rect, radius, kit.ink(c.row_hover_band));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }

    let pad_x = c.row_pad_x;
    let gap = kit.space(SpaceRole::Sm);
    let tile_rect = Rect::from_min_size(Pos2::new(rect.left() + pad_x, rect.center().y - f32::midpoint(c.aircraft_tile_height, 0.0)), Vec2::new(c.aircraft_tile_width, c.aircraft_tile_height));
    let quiet = if flyable { kit.ink(c.overlay_quiet_ink) } else { kit.faded(c.overlay_quiet_ink, c.disabled_opacity) };
    match entry.country.as_deref() {
        Some(tag) => match view.flags.get(tag) {
            Some(Ok(texture)) => {
                let flag_rect = Rect::from_center_size(tile_rect.center(), Vec2::new(c.aircraft_flag_width, c.aircraft_flag_height));
                let flag_radius = Kit::corner(c.flag_radius);
                painter.add(egui::epaint::RectShape::filled(flag_rect, flag_radius, Color32::WHITE).with_texture(*texture, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))));
                painter.rect_stroke(flag_rect, flag_radius, Stroke::new(c.control_stroke, kit.ink(c.overlay_line)), StrokeKind::Inside);
            }
            Some(Err(_)) => {
                painter.rect_stroke(tile_rect, radius, Stroke::new(c.control_stroke, kit.ink(c.overlay_line)), StrokeKind::Inside);
                let tag_galley = egui::WidgetText::from(kit.weighted(tag, TypeRole::Micro, quiet)).into_galley(ui, Some(egui::TextWrapMode::Extend), c.aircraft_tile_width, egui::FontSelection::Default);
                painter.galley(egui::Align2::CENTER_CENTER.anchor_size(tile_rect.center(), tag_galley.size()).min, tag_galley, quiet);
            }
            None => {
                painter.rect_stroke(tile_rect, radius, Stroke::new(c.control_stroke, kit.ink(c.overlay_line)), StrokeKind::Inside);
                let tag_galley = egui::WidgetText::from(kit.weighted(tag, TypeRole::Micro, quiet)).into_galley(ui, Some(egui::TextWrapMode::Extend), c.aircraft_tile_width, egui::FontSelection::Default);
                painter.galley(egui::Align2::CENTER_CENTER.anchor_size(tile_rect.center(), tag_galley.size()).min, tag_galley, quiet);
            }
        },
        None => {
            painter.rect_stroke(tile_rect, radius, Stroke::new(c.control_stroke, kit.ink(c.overlay_line)), StrokeKind::Inside);
            let icon_rect = Rect::from_center_size(tile_rect.center(), Vec2::splat(c.menu_icon_size));
            crate::icons::paint(painter, icon_rect, Icon::Plane, quiet);
        }
    }

    let state_width = if picked { c.aircraft_state_width } else { 0.0 };
    let text_left = tile_rect.right() + gap;
    let text_width = (rect.right() - pad_x - state_width - text_left).max(c.menu_row_text_min_width);
    let title_text = if entry.kind == AircraftKind::Mesh {
        format!("{} · {NO_ANIMATION}", entry.label)
    } else {
        entry.label.clone()
    };
    let title_ink = if flyable { kit.ink(c.row_ink) } else { kit.ink(c.overlay_quiet_ink) };
    let title_galley = egui::WidgetText::from(kit.weighted(title_text, c.button_font, title_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), text_width, egui::FontSelection::Default);
    let also = entry.also_titles();
    let detail_text = if also.is_empty() {
        origin_text.to_owned()
    } else {
        format!("{origin_text} · Also {}", also.join(", "))
    };
    let detail_galley = egui::WidgetText::from(kit.text(detail_text, TypeRole::Label, c.overlay_quiet_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), text_width, egui::FontSelection::Default);
    let refusal_galley = refused.map(|refusal| {
        egui::WidgetText::from(kit.text(refusal.kind.picker_text(), TypeRole::Label, c.overlay_quiet_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), text_width, egui::FontSelection::Default)
    });
    let title_h = title_galley.size().y;
    let detail_h = detail_galley.size().y;
    let total_text_h = title_h + detail_h + refusal_galley.as_ref().map_or(0.0, |g| g.size().y) + c.menu_item_gap;
    let mut y = rect.center().y - f32::midpoint(total_text_h, 0.0);
    painter.galley(Pos2::new(text_left, y), title_galley, title_ink);
    y += title_h + 1.0;
    painter.galley(Pos2::new(text_left, y), detail_galley, kit.ink(c.overlay_quiet_ink));
    if let Some(refusal_galley) = refusal_galley {
        y += detail_h + 1.0;
        painter.galley(Pos2::new(text_left, y), refusal_galley, kit.ink(c.overlay_quiet_ink));
    }

    if picked {
        let icon_center = Pos2::new(rect.right() - pad_x - c.aircraft_state_inset, rect.center().y);
        match trigger_state(Some(&entry.name), view.status) {
            TriggerState::Ready => {
                crate::icons::paint(painter, Rect::from_center_size(icon_center, Vec2::splat(c.popover_icon_slot)), Icon::Check, kit.ink(c.row_ink));
            }
            TriggerState::Refused => {
                crate::icons::paint(painter, Rect::from_center_size(icon_center, Vec2::splat(c.popover_icon_slot)), Icon::Alert, kit.ink(c.negative_ink));
            }
            TriggerState::Loading | TriggerState::Free => {
                let loading = egui::WidgetText::from(kit.text("…", c.button_font, c.overlay_quiet_ink)).into_galley(ui, Some(egui::TextWrapMode::Extend), c.aircraft_loading_width, egui::FontSelection::Default);
                painter.galley(egui::Align2::CENTER_CENTER.anchor_size(icon_center, loading.size()).min, loading, kit.ink(c.overlay_quiet_ink));
            }
        }
    }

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
    let response = if tips.is_empty() { response } else { response.on_hover_text(tips.join("\n")) };
    if flyable && response.clicked() {
        let next = if picked { None } else { Some(entry.name.clone()) };
        acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(next)))));
    }
}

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
