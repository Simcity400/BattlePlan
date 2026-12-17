use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use engine_reference_values::fixed_tokens::FixedToken;
use dataset::definitions::{Definitions, LEXICON, Lexicon, NOT_OPENED};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Holding, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::rows::{Population, label, reason};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, Names, PAINT, Shape, Shown, State};
use replay_data::rows::{CharacterPortrait, PORTRAIT_LARGE, TableId, portrait_entry};
use widget_data::model::{Cell, CodecError, Column, Paint, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

pub const COL_OWNER: &str = "owner";
pub const COL_LOCAL: &str = "local";
pub const COL_DEFINITION: &str = "definition";
pub const COL_STATE: &str = "state";
pub const COL_NAME: &str = "name";
pub const COL_ART: &str = "art";
pub const COL_PROGRESS: &str = "progress";
pub const COL_SCIENTIST: &str = "scientist";
pub const COL_SCIENTIST_ART: &str = "scientist-art";
pub const COL_COMPLETED_AT: &str = "completed-at";
pub const COL_SPECIALIZATION: &str = "specialization";

pub const STATE_RUNNING: &str = "Running";
pub const STATE_PAUSED: &str = "Paused";
pub const STATE_COMPLETED: &str = "Completed";
pub const STATE_CANCELLED: &str = "Cancelled";
pub const STATE_UNKNOWN: &str = "Unknown";

pub const NOT_RECORDED_AT_DATE: &str = "Special projects were not recorded at this date.";
pub const COMPLETION_DATE_MISSING: &str = "The completion date was not recorded";
pub const ALREADY_COMPLETE: &str = "Already complete when the project was first recorded";
pub const NO_SCIENTIST: &str = "No scientist";
pub const UNKNOWN_PROGRAM_REF: &str = "The project program reference has an unknown native type";
pub const UNKNOWN_SCIENTIST_REF: &str = "The scientist reference has an unknown native type";

const PHASE_ACTIVE: u32 = 0x18;
const PHASE_COMPLETED: u32 = 0xe8;
const PHASE_PAUSED: u32 = 0x168;
const PHASE_CANCELLED: u32 = 0x1e8;
const PROGRAM_REFERENCE: u32 = 83;
const CHARACTER_REFERENCE: u32 = 73;
const SCIENTIST_PORTRAIT_ROLE: u32 = 4;
const PLACEHOLDER_ICON: &str = "GFX_PLACEHOLDER_sp_project_icon";

const PROJECTS_TABLE: u32 = TableId::Projects.index() as u32;
const HISTORY_TABLE: u32 = TableId::ProjectHistory.index() as u32;

pub static PROJECTS: Descriptor = Descriptor {
    name: "research.projects",
    version: 4,
    title: "Special projects",
    shape: Shape::Table,
    key: "The country's TAG#slot, raw owner id and local project id (TAG#slot/p/{owner}/{local}), or TAG#slot when the country's special projects were not read at this hour",
    columns: &[
        ColumnSpec::new(COL_OWNER, CellKind::Value, "The project's raw owner country id; empty on a country-level refusal row").label("Owner"),
        ColumnSpec::new(COL_LOCAL, CellKind::Value, "The project's local id within its owner; empty on a country-level refusal row").label("Project ID"),
        ColumnSpec::new(COL_DEFINITION, CellKind::Value, "The project's lexical definition token id").label("Definition"),
        ColumnSpec::new(COL_STATE, CellKind::Text, "Running, Paused, Completed, Cancelled, Unknown, or not recorded when projects were not read at this date").label("State"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "The project's name from the recording's names fact, trying TAG_token then token, or partial/not recorded naming why").label("Project"),
        ColumnSpec::new(COL_ART, CellKind::Art, "The project's sprite handle from the recorded sprite catalogue; empty when undeclared"),
        ColumnSpec::new(COL_PROGRESS, CellKind::Value, "Prototype progress in percent, held at 0 to 100 as the game's progress writer holds it, or 100 when completed").label("Progress"),
        ColumnSpec::new(COL_SCIENTIST, CellKind::Text, "The assigned scientist's name, not applicable when unassigned, or not recorded naming why").label("Scientist"),
        ColumnSpec::new(COL_SCIENTIST_ART, CellKind::Art, "The assigned scientist's large portrait handle; empty when unassigned or unavailable"),
        ColumnSpec::new(COL_COMPLETED_AT, CellKind::Value, "The completion game hour from ProjectHistory for completed projects; not recorded when undated; empty otherwise").label("Completed"),
        ColumnSpec::new(COL_SPECIALIZATION, CellKind::Text, "The special project's specialization name from the recording's content definitions; empty when unauthored").label("Specialization"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, CountryLinks, SliceReads or Projects is not complete; a country with no Projects slice read by this hour carries a country-level refusal row; missing ProjectPrograms, Characters, CharacterPortraits, ProjectHistory or LexicalTokens withholds only the fields they supply",
};

pub static PROJECT_HISTORY: Descriptor = Descriptor {
    name: "research.project-history",
    version: 2,
    title: "Special project history",
    shape: Shape::History,
    key: "Active or paused special project keyed by (owner << 32 | local_id), lane (holder_slot << 32 | local_id), run id definition_id; beside it, keyed by (1 << 63 | owner << 32 | local_id) on the same lane, its reading: run id (paused << 8 | progress percent + 128), a new run where the progress or the pause changes, known to start when it changed while recorded",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with Projects, CountryLinks, SliceReads or who holds each tag not complete, ends every run unseen and is a gap in the history",
};

pub static PROJECT_NAMES: Descriptor = Descriptor {
    name: "research.project-names",
    version: 3,
    title: "Special project names",
    shape: Shape::Table,
    key: "#{definition_id} for every special project definition seen in Projects from the stretch's first hour through the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        ColumnSpec::new(COL_SPECIALIZATION, CellKind::Text, "The special project's specialization name from the recording's content definitions").label("Specialization"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while Projects is not complete; definitions whose token is absent from LexicalTokens or unlocalised in the recording's names carry their reason",
};

const LINK_FIELDS: [&str; 1] = ["canonical_slot"];
const SLICE_FIELDS: [&str; 1] = ["sample_hour"];
const PROJECT_FIELDS: [&str; 6] = [
    "definition_id",
    "program_reference",
    "started",
    "state.current_offset",
    "state.not_completed",
    "state.prototype_progress",
];
const HISTORY_ENTRY_FIELDS: [&str; 3] = ["prototype_reward_handle", "option_handle", "date"];
const PROGRAM_FIELDS: [&str; 1] = ["scientist"];
const CHARACTER_FIELDS: [&str; 2] = ["token", "name_token_id"];
const PORTRAIT_FIELDS: [&str; 1] = ["portraits"];

pub static DATASET: Dataset = Dataset {
    descriptor: &PROJECTS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: false },
        Input { table: TableId::SliceReads, columns: &SLICE_FIELDS, keyed: true },
        Input { table: TableId::Projects, columns: &PROJECT_FIELDS, keyed: false },
        Input { table: TableId::ProjectHistory, columns: &HISTORY_ENTRY_FIELDS, keyed: false },
        Input { table: TableId::ProjectPrograms, columns: &PROGRAM_FIELDS, keyed: true },
        Input { table: TableId::Characters, columns: &CHARACTER_FIELDS, keyed: true },
        Input { table: TableId::CharacterPortraits, columns: &PORTRAIT_FIELDS, keyed: true },
        LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(Projects::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const HISTORY_STREAM_INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: false },
    Input { table: TableId::SliceReads, columns: &SLICE_FIELDS, keyed: true },
    Input { table: TableId::Projects, columns: &PROJECT_FIELDS, keyed: false },
];

pub static HISTORY_DATASET: StreamDataset = StreamDataset {
    descriptor: &PROJECT_HISTORY,
    inputs: &HISTORY_STREAM_INPUTS,
    kind: Kind::History,
    seed: Seed::HourBefore,
    open: open_history,
};

const NAMES_INPUTS: [Input; 2] = [
    Input { table: TableId::Projects, columns: &["definition_id"], keyed: false },
    LEXICON,
];

pub static NAMES_DATASET: Dataset = Dataset {
    descriptor: &PROJECT_NAMES,
    inputs: &NAMES_INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| Box::new(ProjectNames::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

fn open_history(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(ProjectHistoryStream::default())
}

pub fn table_columns() -> Vec<Column> {
    PROJECTS
        .columns
        .iter()
        .map(|c| match c.key {
            COL_OWNER | COL_LOCAL | COL_DEFINITION | COL_COMPLETED_AT => Column::new(c.key, c.label).format(Format::Integer),
            COL_PROGRESS => Column::new(c.key, c.label).format(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS)),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

pub fn names_columns() -> Vec<Column> {
    PROJECT_NAMES.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

pub const fn project_stream_key(owner: u32, local: u32) -> u64 {
    ((owner as u64) << 32) | (local as u64)
}

pub const fn project_stream_lane(holder_slot: u32, local: u32) -> u64 {
    ((holder_slot as u64) << 32) | (local as u64)
}

pub const fn project_lane_slot(lane: u64) -> u32 {
    (lane >> 32) as u32
}

pub const fn project_lane_local(lane: u64) -> u32 {
    lane as u32
}

pub const fn project_key_owner(key: u64) -> u32 {
    (key >> 32) as u32
}

const READING: u64 = 1 << 63;
const PROGRESS_OFFSET: i32 = 128;

pub const fn is_reading(key: u64) -> bool {
    key & READING != 0
}

pub fn reading_key(owner: u32, local: u32) -> Option<u64> {
    let key = project_stream_key(owner, local);
    (!is_reading(key)).then_some(READING | key)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub progress: i32,
    pub paused: bool,
}

impl Reading {
    pub fn pack(&self) -> i64 {
        let progress = u8::try_from(self.progress + PROGRESS_OFFSET).unwrap_or(0);
        (i64::from(self.paused) << 8) | i64::from(progress)
    }

    pub fn unpack(id: i64) -> Option<Self> {
        let progress = i32::from(id as u8) - PROGRESS_OFFSET;
        (-100..=100).contains(&progress).then_some(Self { progress, paused: id & (1 << 8) != 0 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectPhase {
    Running,
    Paused,
    Completed,
    Cancelled,
    Unknown,
}

impl ProjectPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            ProjectPhase::Running => STATE_RUNNING,
            ProjectPhase::Paused => STATE_PAUSED,
            ProjectPhase::Completed => STATE_COMPLETED,
            ProjectPhase::Cancelled => STATE_CANCELLED,
            ProjectPhase::Unknown => STATE_UNKNOWN,
        }
    }
}

pub const fn is_completed(phase: u32, not_completed: u8) -> bool {
    not_completed == 0 && phase == PHASE_COMPLETED
}

pub const fn classify_phase(phase: u32, started: u8, program_ref: u64, not_completed: u8) -> ProjectPhase {
    match phase {
        PHASE_ACTIVE if started != 0 && program_ref != 0 => ProjectPhase::Running,
        PHASE_ACTIVE => ProjectPhase::Cancelled,
        PHASE_PAUSED => ProjectPhase::Paused,
        PHASE_CANCELLED => ProjectPhase::Cancelled,
        PHASE_COMPLETED if is_completed(phase, not_completed) => ProjectPhase::Completed,
        _ => ProjectPhase::Unknown,
    }
}

pub const fn is_visible(phase: u32, started: u8, program_ref: u64, not_completed: u8) -> bool {
    started != 0 || is_completed(phase, not_completed) || (matches!(classify_phase(phase, started, program_ref, not_completed), ProjectPhase::Cancelled) && phase != PHASE_ACTIVE)
}

pub const fn progress_value(phase: u32, not_completed: u8, prototype_progress: i32) -> i32 {
    if is_completed(phase, not_completed) {
        100
    } else if prototype_progress < 0 {
        0
    } else if prototype_progress > 100 {
        100
    } else {
        prototype_progress
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawProject {
    owner: u32,
    local: u32,
    definition_id: u32,
    program_ref: u64,
    started: u8,
    phase: u32,
    not_completed: u8,
    prototype_progress: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CompletionEntry {
    date: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RowId {
    Country(u32),
    Project(u32, u32, u32),
}

impl StateKey for RowId {
    fn put(self, w: &mut Writer) {
        match self {
            RowId::Country(slot) => {
                w.u8(0);
                slot.put(w);
            }
            RowId::Project(slot, owner, local) => {
                w.u8(1);
                (slot, owner, local).put(w);
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => RowId::Country(u32::take(r)?),
            1 => {
                let (slot, owner, local) = <(u32, u32, u32)>::take(r)?;
                RowId::Project(slot, owner, local)
            }
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

const SCALARS: u8 = handover::OWN;
const FIRST_STATE: u8 = handover::OWN + 1;
const SEEN: u8 = handover::OWN + 1;

fn put_phase(phase: &ProjectPhase, w: &mut Writer) {
    w.u8(match phase {
        ProjectPhase::Running => 0,
        ProjectPhase::Paused => 1,
        ProjectPhase::Completed => 2,
        ProjectPhase::Cancelled => 3,
        ProjectPhase::Unknown => 4,
    });
}

fn phase_of(r: &mut Reader<'_>) -> Result<ProjectPhase, CodecError> {
    Ok(match r.u8()? {
        0 => ProjectPhase::Running,
        1 => ProjectPhase::Paused,
        2 => ProjectPhase::Completed,
        3 => ProjectPhase::Cancelled,
        4 => ProjectPhase::Unknown,
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn partial_text(words: &str, why: &str) -> TextValue {
    let r = reason(why);
    match Text::new(words) {
        Ok(text) => TextValue::Partial { text, reason: r, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(r),
    }
}

fn fallback_project_name(names: &Names, tag: Option<&str>, token: &str) -> TextValue {
    if let Some(tag) = tag {
        let prefixed = format!("{tag}_{token}");
        if !names.holds(&prefixed) {
            return names.text(token);
        }
        if names.is_withheld(&prefixed) {
            return names.text(&prefixed);
        }
        if let Ok(Some(localised)) = names.get(&prefixed)
            && !localised.trim().is_empty()
        {
            return known_text(&localised);
        }
    }
    names.text(token)
}

fn fallback_project_art(definitions: &Definitions, tag: Option<&str>, token: &str, name: &TextValue) -> Cell {
    let prefix = if token.starts_with("GFX_") { "" } else { "GFX_" };
    let short: String = name.text().map_or(token, |t| t.as_str()).to_owned();
    if let Some(tag) = tag {
        let country_sprite = format!("{prefix}{tag}_{token}");
        if let Ok(Some(_)) = definitions.sprite(&country_sprite) {
            return Cell::Art(dataset::art::sprite(&country_sprite, short));
        }
    }
    let generic = format!("{prefix}{token}");
    if let Ok(Some(_)) = definitions.sprite(&generic) {
        return Cell::Art(dataset::art::sprite(&generic, short));
    }
    if let Ok(Some(_)) = definitions.sprite(PLACEHOLDER_ICON) {
        return Cell::Art(dataset::art::sprite(PLACEHOLDER_ICON, short));
    }
    Cell::Empty
}

fn resolve_project(names: &Names, definitions: &Definitions, tag: Option<&str>, token: &str) -> (TextValue, Cell, Cell) {
    match definitions.special_project(token, tag) {
        Ok(Some(info)) => {
            let name = names.text(&info.name_key);
            let short: String = name.text().map_or(token, |t| t.as_str()).to_owned();
            let art = match info.icon {
                Ok(Some(sprite)) => Cell::Art(dataset::art::sprite(&sprite, short)),
                Ok(None) | Err(_) => Cell::Empty,
            };
            let spec = match info.specialization_key {
                Ok(Some(key)) => Cell::Text(names.text(&key)),
                Ok(None) => Cell::Empty,
                Err(why) => Cell::Text(TextValue::NotRecorded(reason(&why))),
            };
            (name, art, spec)
        }
        Ok(None) => {
            let fallback = fallback_project_name(names, tag, token);
            let why = "This special project is not in the recording's game content".to_owned();
            let name = match fallback {
                TextValue::Known(t) => TextValue::Partial { text: t, reason: reason(&why), bound: Bound::Partial },
                other => other,
            };
            let art = fallback_project_art(definitions, tag, token, &name);
            (name, art, Cell::Empty)
        }
        Err(why) if why == NOT_OPENED => {
            let name = fallback_project_name(names, tag, token);
            let art = fallback_project_art(definitions, tag, token, &name);
            (name, art, Cell::Empty)
        }
        Err(why) => (TextValue::NotRecorded(reason(&why)), Cell::Empty, Cell::Empty),
    }
}

fn project_cells(names: &Names, definitions: &Definitions, tag: Option<&str>, spelled: Spelled<'_>) -> (TextValue, Cell, Cell) {
    match spelled {
        Spelled::Spelling(token) => resolve_project(names, definitions, tag, token),
        Spelled::Unspelled(_) => (TextValue::NotRecorded(reason("This project's name was not recorded")), Cell::Empty, Cell::Empty),
        Spelled::Unread(why) => (TextValue::NotRecorded(reason(why)), Cell::Empty, Cell::Empty),
    }
}

const PROJECT_ROW: u8 = 0;
const COUNTRY_ROW: u8 = 1;
const NO_TAG: u8 = 0;
const NO_PORTRAIT: u8 = 0;
const NO_SCIENTIST_KEY: u8 = 0;
const SCIENTIST_UNREAD: u8 = 1;
const SCIENTIST_SAVED: u8 = 2;
const SCIENTIST_SCRIPT: u8 = 3;

fn scientist_name(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<TextValue> {
    Some(match key.list() {
        [NameKey::Code(NO_SCIENTIST_KEY)] => TextValue::NotApplicable(label(NO_SCIENTIST)),
        [NameKey::Code(SCIENTIST_UNREAD), NameKey::Recorded(why)] => TextValue::NotRecorded(reason(why)),
        [NameKey::Code(SCIENTIST_SAVED), NameKey::Recorded(saved)] => match names.get(saved) {
            Ok(Some(localised)) => known_text(&localised),
            Ok(None) => known_text(saved),
            Err(why) => partial_text(saved, &why),
        },
        [NameKey::Code(SCIENTIST_SCRIPT), NameKey::Spelling(script_token)] => match definitions.character_info(script_token) {
            Ok(Some(info)) => match info.name_key {
                Ok(Some(key)) => names.text(&key),
                Ok(None) => names.text(script_token),
                Err(why) => TextValue::NotRecorded(reason(&why)),
            },
            Ok(None) => names.text(script_token),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        },
        _ => return None,
    })
}

fn scientist_art(key: &NameKey) -> Option<Cell> {
    match key.list() {
        [NameKey::Code(NO_PORTRAIT)] => Some(Cell::Empty),
        [NameKey::Id(kind), NameKey::Spelling(identity)] => Some(Cell::Art(dataset::art::portrait(u32::try_from(*kind).ok()?, identity, "SC"))),
        _ => None,
    }
}

pub fn projects_named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let cells = match key?.list() {
        [NameKey::Code(COUNTRY_ROW)] => vec![Cell::Empty; 5],
        [NameKey::Code(PROJECT_ROW), spelled, tag, portrait, scientist] => {
            let (name, art, spec) = project_cells(&facts.names, &facts.definitions, tag.text(), spelled.spelled()?);
            vec![Cell::Text(name), art, Cell::Text(scientist_name(&facts.names, &facts.definitions, scientist)?), scientist_art(portrait)?, spec]
        }
        _ => return None,
    };
    Some(Named::Cells(cells))
}

pub fn project_names_named(facts: &Facts, row: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let def_id: u32 = row.strip_prefix('#')?.parse().ok()?;
    let (name, art, spec) = project_cells(&facts.names, &facts.definitions, None, key?.spelled()?);
    Some(Named::Cells(vec![Cell::Text(name), Cell::Paint(Paint::Series((def_id % 10) as u8)), art, spec]))
}

fn holder_tag<'a>(holders: &'a Holders, slot: u32) -> Option<&'a str> {
    match holders.holding().holder(slot) {
        Some(dataset::fold::Holder::One { tag, .. }) => Some(tag),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct ProjectTables<'a> {
    slices: In<'a>,
    programs: In<'a>,
    characters: In<'a>,
    portraits: In<'a>,
    tokens: In<'a>,
}

pub struct Projects {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<RowId>,
    lexicon: Lexicon,
    link_col: usize,
    slice_col: usize,
    project_cols: [usize; 6],
    history_cols: [usize; 3],
    program_col: usize,
    character_cols: [usize; 2],
    portrait_col: usize,
    links_by_slot: BTreeMap<u32, BTreeSet<u32>>,
    link_slot_of: HashMap<u32, u32>,
    projects: BTreeMap<(u32, u32), RawProject>,
    projects_by_owner: HashMap<u32, BTreeSet<u32>>,
    completions: BTreeMap<(u32, u32, u32), CompletionEntry>,
    first_state: Kept<(u32, u32), ProjectPhase>,
    history_complete: bool,
    marker: Result<u32, String>,
    emitted: HashMap<u32, Vec<RowId>>,
    watched_programs: HashMap<u32, BTreeSet<u32>>,
    slot_programs: HashMap<u32, Vec<u32>>,
    watched_chars: HashMap<u32, BTreeSet<u32>>,
    slot_chars: HashMap<u32, Vec<u32>>,
    watched_tokens: HashMap<u32, BTreeSet<u32>>,
    slot_tokens: HashMap<u32, Vec<u32>>,
    due: BTreeMap<i32, BTreeSet<u32>>,
    owner_projects_read: HashMap<u32, bool>,
    owner_history_read: HashMap<u32, Option<i32>>,
    refused: bool,
    seen_holders: u64,
    told: Scalars,
    keyed: Keyed,
}

impl Projects {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            names,
            definitions,
            shown: Shown::new(table_columns()),
            lexicon: Lexicon::default(),
            link_col: fold::column(TableId::CountryLinks, LINK_FIELDS[0]),
            slice_col: fold::column(TableId::SliceReads, SLICE_FIELDS[0]),
            project_cols: PROJECT_FIELDS.map(|f| fold::column(TableId::Projects, f)),
            history_cols: HISTORY_ENTRY_FIELDS.map(|f| fold::column(TableId::ProjectHistory, f)),
            program_col: fold::column(TableId::ProjectPrograms, PROGRAM_FIELDS[0]),
            character_cols: CHARACTER_FIELDS.map(|f| fold::column(TableId::Characters, f)),
            portrait_col: fold::column(TableId::CharacterPortraits, PORTRAIT_FIELDS[0]),
            links_by_slot: BTreeMap::new(),
            link_slot_of: HashMap::new(),
            projects: BTreeMap::new(),
            projects_by_owner: HashMap::new(),
            completions: BTreeMap::new(),
            first_state: Kept::new(),
            history_complete: false,
            marker: Err(NOT_OPENED.to_owned()),
            emitted: HashMap::new(),
            watched_programs: HashMap::new(),
            slot_programs: HashMap::new(),
            watched_chars: HashMap::new(),
            slot_chars: HashMap::new(),
            watched_tokens: HashMap::new(),
            slot_tokens: HashMap::new(),
            due: BTreeMap::new(),
            owner_projects_read: HashMap::new(),
            owner_history_read: HashMap::new(),
            refused: false,
            seen_holders: u64::MAX,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn clear_cache(&mut self) {
        self.lexicon.forget();
        self.links_by_slot.clear();
        self.link_slot_of.clear();
        self.projects.clear();
        self.projects_by_owner.clear();
        self.completions.clear();
        self.history_complete = false;
        self.emitted.clear();
        self.watched_programs.clear();
        self.slot_programs.clear();
        self.watched_chars.clear();
        self.slot_chars.clear();
        self.owner_projects_read.clear();
        self.owner_history_read.clear();
        self.watched_tokens.clear();
        self.slot_tokens.clear();
        self.due.clear();
        self.seen_holders = u64::MAX;
    }

    fn read_project(&self, table: &In<'_>, slot: u32, key: u128) -> RawProject {
        let c = self.project_cols;
        let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
        RawProject {
            owner: (key >> 32) as u32,
            local: key as u32,
            definition_id: num(0) as u32,
            program_ref: num(1) as u64,
            started: num(2) as u8,
            phase: num(3) as u32,
            not_completed: num(4) as u8,
            prototype_progress: num(5) as i32,
        }
    }

    fn read_completion(&self, table: &In<'_>, slot: u32) -> Option<CompletionEntry> {
        let reward = table.number(self.history_cols[0], slot).and_then(|v| u32::try_from(v).ok())?;
        let option = table.number(self.history_cols[1], slot).and_then(|v| u32::try_from(v).ok())?;
        let marker = self.marker.clone().ok()?;
        if reward != marker || option != marker {
            return None;
        }
        let date = table.number(self.history_cols[2], slot).and_then(|v| i32::try_from(v).ok())?;
        Some(CompletionEntry { date })
    }

    fn slice_hour(&self, slices: &In<'_>, table: u32, owner: u32) -> Option<i32> {
        let key = (u128::from(table) << 32) | u128::from(owner);
        let slot = slices.find(key)?;
        slices.number(self.slice_col, slot).and_then(|v| i32::try_from(v).ok())
    }

    fn remove_country(&mut self, slot: u32) {
        if let Some(keys) = self.emitted.remove(&slot) {
            for k in keys {
                self.shown.remove(k);
            }
        }
        Self::unwatch_slot(slot, &mut self.slot_programs, &mut self.watched_programs);
        Self::unwatch_slot(slot, &mut self.slot_chars, &mut self.watched_chars);
        Self::unwatch_slot(slot, &mut self.slot_tokens, &mut self.watched_tokens);
    }

    fn unwatch_slot(slot: u32, by_slot: &mut HashMap<u32, Vec<u32>>, index: &mut HashMap<u32, BTreeSet<u32>>) {
        if let Some(ids) = by_slot.remove(&slot) {
            for id in ids {
                if let Some(slots) = index.get_mut(&id) {
                    slots.remove(&slot);
                    if slots.is_empty() {
                        index.remove(&id);
                    }
                }
            }
        }
    }

    fn watch_slot(slot: u32, mut ids: Vec<u32>, by_slot: &mut HashMap<u32, Vec<u32>>, index: &mut HashMap<u32, BTreeSet<u32>>) {
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return;
        }
        for &id in &ids {
            index.entry(id).or_default().insert(slot);
        }
        by_slot.insert(slot, ids);
    }

    fn scientist_cells(
        &self,
        program_ref: u64,
        programs: &In<'_>,
        characters: &In<'_>,
        portraits: &In<'_>,
        tokens: &In<'_>,
        used_programs: &mut Vec<u32>,
        used_chars: &mut Vec<u32>,
        used_tokens: &mut Vec<u32>,
    ) -> (NameKey, Cell, NameKey) {
        let none = || NameKey::Code(NO_PORTRAIT);
        let unread = |why: &str| NameKey::List(vec![NameKey::Code(SCIENTIST_UNREAD), NameKey::Recorded(Arc::from(why))]);
        if program_ref == 0 {
            return (NameKey::Code(NO_SCIENTIST_KEY), Cell::Empty, none());
        }
        if program_ref as u32 != PROGRAM_REFERENCE {
            return (unread(UNKNOWN_PROGRAM_REF), Cell::Empty, none());
        }
        if !programs.complete() {
            return (unread(&programs.refusal()), Cell::Empty, none());
        }
        let prog_id = (program_ref >> 32) as u32;
        used_programs.push(prog_id);
        let Some(p_slot) = programs.find(u128::from(prog_id)) else {
            return (unread("This programme was not recorded at this hour"), Cell::Empty, none());
        };
        let scientist = programs.number(self.program_col, p_slot).map(|v| v as u64).unwrap_or(0);
        if scientist == 0 {
            return (NameKey::Code(NO_SCIENTIST_KEY), Cell::Empty, none());
        }
        if scientist as u32 != CHARACTER_REFERENCE {
            return (unread(UNKNOWN_SCIENTIST_REF), Cell::Empty, none());
        }
        let char_id = (scientist >> 32) as u32;
        used_chars.push(char_id);
        let name_key = if !characters.complete() {
            unread(&characters.refusal())
        } else if let Some(c_slot) = characters.find(u128::from(char_id)) {
            match characters.text(self.character_cols[0], c_slot) {
                Some(bytes) if !bytes.is_empty() => match std::str::from_utf8(bytes) {
                    Ok(saved) => NameKey::List(vec![NameKey::Code(SCIENTIST_SAVED), NameKey::Recorded(Arc::from(saved))]),
                    Err(_) => unread("This scientist's name could not be read from the recording"),
                },
                _ => match characters.number(self.character_cols[1], c_slot).and_then(|v| u32::try_from(v).ok()).filter(|&tid| tid != 0) {
                    Some(tid) => {
                        used_tokens.push(tid);
                        match self.lexicon.spelling(tokens, tid) {
                            Ok(Some(script_token)) => NameKey::List(vec![NameKey::Code(SCIENTIST_SCRIPT), NameKey::Spelling(Arc::from(script_token))]),
                            Ok(None) => unread("This scientist's name was not recorded"),
                            Err(why) => unread(&why),
                        }
                    }
                    None => unread("This scientist's name was not recorded"),
                },
            }
        } else {
            unread("This character was not recorded")
        };
        let art_key = if portraits.complete()
            && let Some(pr_slot) = portraits.find(u128::from(char_id))
            && let Some(Ok(list)) = portraits.opaque::<Vec<CharacterPortrait>>(self.portrait_col, pr_slot)
            && let Some(entry) = portrait_entry(&list, SCIENTIST_PORTRAIT_ROLE, PORTRAIT_LARGE)
            && entry.is_set != 0
            && let Ok(identity) = std::str::from_utf8(&entry.identity)
            && !identity.is_empty()
        {
            NameKey::List(vec![NameKey::Id(u64::from(entry.kind)), NameKey::Spelling(Arc::from(identity))])
        } else {
            none()
        };
        let art_cell = scientist_art(&art_key).unwrap_or(Cell::Empty);
        (name_key, art_cell, art_key)
    }

    fn completion_cell(&self, owner: u32, local: u32, slices: &In<'_>, hour: i32) -> Cell {
        let missing_why = if self.first_state.get(&(owner, local)) == Some(&ProjectPhase::Completed) {
            ALREADY_COMPLETE
        } else {
            COMPLETION_DATE_MISSING
        };
        if let Err(why) = &self.marker {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        if !self.history_complete {
            return Cell::Value(Value::NotRecorded(reason(missing_why)));
        }
        let Some(hist_read) = self.slice_hour(slices, HISTORY_TABLE, owner).filter(|&h| h <= hour) else {
            return Cell::Value(Value::NotRecorded(reason(missing_why)));
        };
        let latest = self
            .completions
            .range((owner, local, 0)..=(owner, local, u32::MAX))
            .map(|(_, e)| e.date)
            .filter(|&d| d <= hist_read)
            .max();
        match latest {
            Some(date) => Cell::Value(Value::known(Fixed::integer(i128::from(date)))),
            None => Cell::Value(Value::NotRecorded(reason(missing_why))),
        }
    }

    fn rebuild_country(&mut self, slot: u32, holders: &Holders, tables: &ProjectTables<'_>, hour: i32) {
        self.remove_country(slot);
        let Some(country) = holders.country(slot) else {
            return;
        };
        let owners: Vec<u32> = self.links_by_slot.get(&slot).into_iter().flat_map(|s| s.iter().copied()).collect();
        for &owner in &owners {
            let p_read = self.slice_hour(&tables.slices, PROJECTS_TABLE, owner);
            if let Some(read) = p_read.filter(|&read| read > hour) {
                self.due.entry(read).or_default().insert(slot);
            }
            self.owner_projects_read.insert(owner, p_read.is_some_and(|h| h <= hour));
            let h_read = self.slice_hour(&tables.slices, HISTORY_TABLE, owner);
            if let Some(read) = h_read.filter(|&read| read > hour) {
                self.due.entry(read).or_default().insert(slot);
            }
            self.owner_history_read.insert(owner, h_read.filter(|&h| h <= hour));
        }
        let readable_owners: Vec<u32> = owners
            .into_iter()
            .filter(|&raw| self.owner_projects_read.get(&raw).copied().unwrap_or(false))
            .collect();
        if readable_owners.is_empty() {
            let mut cells = vec![Cell::Empty; PROJECTS.columns.len()];
            cells[3] = Cell::Text(TextValue::NotRecorded(reason(NOT_RECORDED_AT_DATE)));
            self.keyed.set(&country.key, NameKey::List(vec![NameKey::Code(COUNTRY_ROW)]));
            self.shown.set(RowId::Country(slot), country.key.clone(), cells);
            self.emitted.insert(slot, vec![RowId::Country(slot)]);
            return;
        }
        let tag = holder_tag(holders, slot);
        let mut keys = Vec::new();
        let mut used_programs = Vec::new();
        let mut used_chars = Vec::new();
        let mut used_tokens = Vec::new();
        for owner in readable_owners {
            let locals: Vec<u32> = self.projects_by_owner.get(&owner).into_iter().flat_map(|s| s.iter().copied()).collect();
            for local in locals {
                let Some(&row) = self.projects.get(&(owner, local)) else { continue };
                if !is_visible(row.phase, row.started, row.program_ref, row.not_completed) {
                    continue;
                }
                let phase = classify_phase(row.phase, row.started, row.program_ref, row.not_completed);
                if !self.first_state.contains_key(&(owner, local)) {
                    self.first_state.insert((owner, local), phase);
                }
                let progress = progress_value(row.phase, row.not_completed, row.prototype_progress);
                used_tokens.push(row.definition_id);
                let found = self.lexicon.spelling(&tables.tokens, row.definition_id);
                let spelled = Spelled::of(&found, row.definition_id);
                let (name, art, spec) = project_cells(&self.names, &self.definitions, tag, spelled);
                let (scientist_key, scientist_art, portrait_key) = self.scientist_cells(
                    row.program_ref,
                    &tables.programs,
                    &tables.characters,
                    &tables.portraits,
                    &tables.tokens,
                    &mut used_programs,
                    &mut used_chars,
                    &mut used_tokens,
                );
                let scientist_cell = Cell::Text(scientist_name(&self.names, &self.definitions, &scientist_key).unwrap_or_else(|| TextValue::NotRecorded(reason(UNKNOWN_SCIENTIST_REF))));
                let tag_key = tag.map_or(NameKey::Code(NO_TAG), |tag| NameKey::Recorded(Arc::from(tag)));
                let name_key = NameKey::List(vec![NameKey::Code(PROJECT_ROW), spelled.key(), tag_key, portrait_key, scientist_key]);
                let completed_cell = if phase == ProjectPhase::Completed {
                    self.completion_cell(owner, local, &tables.slices, hour)
                } else {
                    Cell::Empty
                };
                let id = RowId::Project(slot, owner, local);
                let row_key = RowKey::new(format!("{}/p/{owner}/{local}", country.key.as_str()));
                self.keyed.set(&row_key, name_key);
                self.shown.set(
                    id,
                    row_key,
                    vec![
                        Cell::Value(Value::known(Fixed::integer(i128::from(owner)))),
                        Cell::Value(Value::known(Fixed::integer(i128::from(local)))),
                        Cell::Value(Value::known(Fixed::integer(i128::from(row.definition_id)))),
                        Cell::Text(known_text(phase.as_str())),
                        Cell::Text(name),
                        art,
                        Cell::Value(Value::known(Fixed::integer(i128::from(progress)))),
                        scientist_cell,
                        scientist_art,
                        completed_cell,
                        spec,
                    ],
                );
                keys.push(id);
            }
        }
        self.emitted.insert(slot, keys);
        Self::watch_slot(slot, used_programs, &mut self.slot_programs, &mut self.watched_programs);
        Self::watch_slot(slot, used_chars, &mut self.slot_chars, &mut self.watched_chars);
        Self::watch_slot(slot, used_tokens, &mut self.slot_tokens, &mut self.watched_tokens);
    }
}

impl Fold for Projects {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.first_state.clear();
        }
        let holders = at.holders();
        let links = at.input(2);
        let slices = at.input(3);
        let projects = at.input(4);
        let history = at.input(5);
        let programs = at.input(6);
        let characters = at.input(7);
        let portraits = at.input(8);
        let tokens = at.input(9);
        self.lexicon.hour(&tokens);

        let refusal = holders
            .holding()
            .refused()
            .cloned()
            .or_else(|| (!links.complete()).then(|| links.refused("Countries are")))
            .or_else(|| (!slices.complete()).then(|| slices.refused("Special projects are")))
            .or_else(|| (!projects.complete()).then(|| projects.refused("Special projects are")));
        if let Some(why) = refusal {
            self.clear_cache();
            self.shown.clear();
            self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
            self.refused = true;
            return;
        }

        let listing = self.refused || at.fresh;
        if listing {
            self.clear_cache();
            self.shown.clear();
            self.shown.refuse(None);
            self.refused = false;
        }

        let mut dirty: BTreeSet<u32> = BTreeSet::new();
        let mut rebuild_all = listing
            || holders.whole()
            || holders.renamed()
            || links.whole
            || slices.whole
            || projects.whole
            || programs.whole
            || programs.moved
            || characters.whole
            || characters.moved
            || portraits.whole
            || portraits.moved
            || tokens.whole
            || tokens.moved;

        if listing || links.whole {
            self.links_by_slot.clear();
            self.link_slot_of.clear();
            for (slot, key) in links.rows() {
                if let Some(canon) = links.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    let id = key as u32;
                    self.link_slot_of.insert(id, canon);
                    self.links_by_slot.entry(canon).or_default().insert(id);
                }
            }
        } else if !links.quiet() {
            for &(_, key) in links.deleted() {
                let id = key as u32;
                if let Some(old) = self.link_slot_of.remove(&id) {
                    if let Some(set) = self.links_by_slot.get_mut(&old) {
                        set.remove(&id);
                        if set.is_empty() {
                            self.links_by_slot.remove(&old);
                        }
                    }
                    dirty.insert(old);
                }
            }
            for (slot, key) in links.touched() {
                let id = key as u32;
                let next = links.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok());
                if let Some(old) = self.link_slot_of.remove(&id) {
                    if let Some(set) = self.links_by_slot.get_mut(&old) {
                        set.remove(&id);
                        if set.is_empty() {
                            self.links_by_slot.remove(&old);
                        }
                    }
                    dirty.insert(old);
                }
                if let Some(canon) = next {
                    self.link_slot_of.insert(id, canon);
                    self.links_by_slot.entry(canon).or_default().insert(id);
                    dirty.insert(canon);
                }
            }
        }

        if listing || projects.whole {
            self.projects.clear();
            self.projects_by_owner.clear();
            for (slot, key) in projects.rows() {
                let row = self.read_project(&projects, slot, key);
                self.projects_by_owner.entry(row.owner).or_default().insert(row.local);
                self.projects.insert((row.owner, row.local), row);
            }
        } else if !projects.quiet() {
            for &(_, key) in projects.deleted() {
                let owner = (key >> 32) as u32;
                let local = key as u32;
                if self.projects.remove(&(owner, local)).is_some() {
                    if let Some(set) = self.projects_by_owner.get_mut(&owner) {
                        set.remove(&local);
                        if set.is_empty() {
                            self.projects_by_owner.remove(&owner);
                        }
                    }
                    if let Some(&canon) = self.link_slot_of.get(&owner) {
                        dirty.insert(canon);
                    }
                }
            }
            for (slot, key) in projects.touched() {
                let row = self.read_project(&projects, slot, key);
                self.projects_by_owner.entry(row.owner).or_default().insert(row.local);
                self.projects.insert((row.owner, row.local), row);
                if let Some(&canon) = self.link_slot_of.get(&row.owner) {
                    dirty.insert(canon);
                }
            }
        }

        let marker = self.lexicon.fixed(&tokens, FixedToken::Unselected);
        if marker != self.marker {
            self.marker = marker;
            self.history_complete = false;
            rebuild_all = true;
        }
        if !history.complete() || self.marker.is_err() {
            if self.history_complete || !self.completions.is_empty() {
                self.completions.clear();
                self.history_complete = false;
                rebuild_all = true;
            }
        } else {
            let whole = listing || !self.history_complete || history.whole;
            self.history_complete = true;
            if whole {
                self.completions.clear();
                for (slot, key) in history.rows() {
                    if let Some(entry) = self.read_completion(&history, slot) {
                        self.completions.insert(((key >> 64) as u32, (key >> 32) as u32, key as u32), entry);
                    }
                }
                if !listing {
                    rebuild_all = true;
                }
            } else if !history.quiet() {
                for &(_, key) in history.deleted() {
                    let owner = (key >> 64) as u32;
                    let proj = (key >> 32) as u32;
                    let ord = key as u32;
                    if self.completions.remove(&(owner, proj, ord)).is_some()
                        && let Some(&canon) = self.link_slot_of.get(&owner)
                    {
                        dirty.insert(canon);
                    }
                }
                for (slot, key) in history.touched() {
                    let owner = (key >> 64) as u32;
                    let proj = (key >> 32) as u32;
                    let ord = key as u32;
                    match self.read_completion(&history, slot) {
                        Some(entry) => {
                            self.completions.insert((owner, proj, ord), entry);
                        }
                        None => {
                            self.completions.remove(&(owner, proj, ord));
                        }
                    }
                    if let Some(&canon) = self.link_slot_of.get(&owner) {
                        dirty.insert(canon);
                    }
                }
            }
        }

        if !rebuild_all {
            if !programs.quiet() {
                for (_, key) in programs.deleted().iter().copied().chain(programs.touched()) {
                    if let Some(slots) = self.watched_programs.get(&(key as u32)) {
                        dirty.extend(slots.iter().copied());
                    }
                }
            }
            if !characters.quiet() {
                for (_, key) in characters.deleted().iter().copied().chain(characters.touched()) {
                    if let Some(slots) = self.watched_chars.get(&(key as u32)) {
                        dirty.extend(slots.iter().copied());
                    }
                }
            }
            if !portraits.quiet() {
                for (_, key) in portraits.deleted().iter().copied().chain(portraits.touched()) {
                    if let Some(slots) = self.watched_chars.get(&(key as u32)) {
                        dirty.extend(slots.iter().copied());
                    }
                }
            }
            if !tokens.quiet() {
                for (_, key) in tokens.deleted().iter().copied().chain(tokens.touched()) {
                    if let Some(slots) = self.watched_tokens.get(&(key as u32)) {
                        dirty.extend(slots.iter().copied());
                    }
                }
            }
        }

        if !rebuild_all && !slices.quiet() {
            for &(_, key) in slices.deleted() {
                let table_id = (key >> 32) as u32;
                let owner = key as u32;
                if table_id == PROJECTS_TABLE {
                    self.owner_projects_read.remove(&owner);
                    if let Some(&canon) = self.link_slot_of.get(&owner) {
                        dirty.insert(canon);
                    }
                } else if table_id == HISTORY_TABLE {
                    self.owner_history_read.remove(&owner);
                    if let Some(&canon) = self.link_slot_of.get(&owner) {
                        dirty.insert(canon);
                    }
                }
            }
            for (row_slot, key) in slices.touched() {
                let table_id = (key >> 32) as u32;
                let owner = key as u32;
                if table_id == PROJECTS_TABLE {
                    let Some(&canon) = self.link_slot_of.get(&owner) else { continue };
                    let read = slices.number(self.slice_col, row_slot).and_then(|v| i32::try_from(v).ok());
                    if let Some(r) = read.filter(|&r| r > at.hour) {
                        self.due.entry(r).or_default().insert(canon);
                    }
                    let readable = read.is_some_and(|h| h <= at.hour);
                    if self.owner_projects_read.get(&owner) != Some(&readable) {
                        dirty.insert(canon);
                    }
                } else if table_id == HISTORY_TABLE {
                    let Some(&canon) = self.link_slot_of.get(&owner) else { continue };
                    let read = slices.number(self.slice_col, row_slot).and_then(|v| i32::try_from(v).ok());
                    if let Some(r) = read.filter(|&r| r > at.hour) {
                        self.due.entry(r).or_default().insert(canon);
                    }
                    let now_h = read.filter(|&h| h <= at.hour);
                    match self.owner_history_read.get(&owner).copied() {
                        Some(prev_h) if prev_h == now_h => {}
                        Some(Some(old)) if now_h.is_some_and(|new| new > old) => {
                            let new = now_h.unwrap();
                            let affects = self.completions.range((owner, 0, 0)..=(owner, u32::MAX, u32::MAX)).any(|(_, e)| e.date > old && e.date <= new);
                            if affects {
                                dirty.insert(canon);
                            } else {
                                self.owner_history_read.insert(owner, now_h);
                            }
                        }
                        _ => {
                            dirty.insert(canon);
                        }
                    }
                }
            }
        }

        let holders_changed = holders.holding().version() != self.seen_holders;
        self.seen_holders = holders.holding().version();
        if holders_changed {
            dirty.extend(holders.changed().iter().copied());
        }

        let later = self.due.split_off(&at.hour.saturating_add(1));
        dirty.extend(std::mem::replace(&mut self.due, later).into_values().flatten());
        if rebuild_all {
            self.due.clear();
        }
        let tables = ProjectTables { slices, programs, characters, portraits, tokens };
        if rebuild_all {
            let old: Vec<u32> = self.emitted.keys().copied().collect();
            for s in old {
                self.remove_country(s);
            }
            for s in holders.slots() {
                self.rebuild_country(s, holders, &tables, at.hour);
            }
        } else {
            for s in dirty {
                self.rebuild_country(s, holders, &tables, at.hour);
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, reason: &str) {
        self.clear_cache();
        self.first_state.clear();
        self.shown.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(reason)));
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.first_state.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.first_state.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.first_state.settle();
        self.keyed.settle();
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.first_state.export(FIRST_STATE, out, put_phase) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, FIRST_STATE, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the special projects' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("special projects' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        for id in self.shown.ids() {
            let (RowId::Country(slot) | RowId::Project(slot, _, _)) = id;
            self.emitted.entry(slot).or_default().push(id);
        }
        self.first_state.import(FIRST_STATE, records, phase_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let first_state = self.first_state.changed(FIRST_STATE, out, put_phase);
        let keyed = self.keyed.changed(out);
        scalars && shown && first_state && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn next_wake(&self) -> Option<i32> {
        if self.refused {
            Some(i32::MIN)
        } else {
            self.due.first_key_value().map(|(&h, _)| h)
        }
    }
}

pub struct ProjectHistoryStream {
    out: HistoryOut,
    link_col: usize,
    slice_col: usize,
    project_cols: [usize; 6],
    holding: Holding,
    seen_holding: u64,
    links: HashMap<u32, u32>,
    rows: BTreeMap<(u32, u32), RawProject>,
    placed: BTreeMap<u64, (u64, i64)>,
}

impl Default for ProjectHistoryStream {
    fn default() -> Self {
        Self {
            out: HistoryOut::new(),
            link_col: fold::column(TableId::CountryLinks, LINK_FIELDS[0]),
            slice_col: fold::column(TableId::SliceReads, SLICE_FIELDS[0]),
            project_cols: PROJECT_FIELDS.map(|f| fold::column(TableId::Projects, f)),
            holding: Holding::default(),
            seen_holding: u64::MAX,
            links: HashMap::new(),
            rows: BTreeMap::new(),
            placed: BTreeMap::new(),
        }
    }
}

impl ProjectHistoryStream {
    fn read_project(&self, table: &In<'_>, slot: u32, key: u128) -> RawProject {
        let c = self.project_cols;
        let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
        RawProject {
            owner: (key >> 32) as u32,
            local: key as u32,
            definition_id: num(0) as u32,
            program_ref: num(1) as u64,
            started: num(2) as u8,
            phase: num(3) as u32,
            not_completed: num(4) as u8,
            prototype_progress: num(5) as i32,
        }
    }

    fn slice_hour(&self, slices: &In<'_>, owner: u32) -> Option<i32> {
        let key = (u128::from(PROJECTS_TABLE) << 32) | u128::from(owner);
        let slot = slices.find(key)?;
        slices.number(self.slice_col, slot).and_then(|v| i32::try_from(v).ok())
    }

    fn dark(&mut self, dark: Dark) {
        self.links.clear();
        self.rows.clear();
        self.placed.clear();
        self.out.dark(dark);
    }

    fn place(&mut self, slices: &In<'_>, hour: i32, was_dark: bool) {
        let mut next: BTreeMap<u64, (u64, i64)> = BTreeMap::new();
        for row in self.rows.values() {
            if !self.slice_hour(slices, row.owner).is_some_and(|h| h <= hour) {
                continue;
            }
            let phase = classify_phase(row.phase, row.started, row.program_ref, row.not_completed);
            if !matches!(phase, ProjectPhase::Running | ProjectPhase::Paused) {
                continue;
            }
            let Some(&slot) = self.links.get(&row.owner) else { continue };
            if !self.holding.held(slot) {
                continue;
            }
            let Some(key) = reading_key(row.owner, row.local) else { continue };
            let lane = project_stream_lane(slot, row.local);
            next.insert(project_stream_key(row.owner, row.local), (lane, i64::from(row.definition_id)));
            let reading = Reading { progress: progress_value(row.phase, row.not_completed, row.prototype_progress), paused: phase == ProjectPhase::Paused };
            next.insert(key, (lane, reading.pack()));
        }
        for &gone in self.placed.keys().filter(|k| !next.contains_key(k)) {
            self.out.absent(gone);
        }
        for (&key, &(lane, id)) in &next {
            let began = !was_dark && self.placed.get(&key) != Some(&(lane, id));
            self.out.present(key, lane, id, began);
        }
        self.placed = next;
    }
}

impl Stream for ProjectHistoryStream {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let links = at.input(2);
        let slices = at.input(3);
        let projects = at.input(4);
        if let Some(why) = self.holding.refused() {
            let why: Arc<str> = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        if !links.complete() {
            self.dark(Dark::Blind(Arc::from(links.refusal())));
            return;
        }
        if !slices.complete() {
            self.dark(Dark::Blind(Arc::from(slices.refusal())));
            return;
        }
        if !projects.complete() {
            self.dark(Dark::Blind(Arc::from(projects.refusal())));
            return;
        }
        let was_dark = self.out.lit();
        let listing = was_dark || projects.whole || links.whole;
        let holders_changed = self.holding.version() != self.seen_holding;
        self.seen_holding = self.holding.version();

        let slices_changed = slices.whole
            || slices.moved
            || (!slices.quiet()
                && (slices.deleted().iter().any(|&(_, key)| (key >> 32) as u32 == PROJECTS_TABLE)
                    || slices.touched().into_iter().any(|(_, key)| (key >> 32) as u32 == PROJECTS_TABLE)));
        let mut changed = was_dark || holders_changed || slices_changed;
        if listing || links.whole {
            let mut next = HashMap::new();
            for (slot, key) in links.rows() {
                if let Some(canon) = links.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    next.insert(key as u32, canon);
                }
            }
            if next != self.links {
                self.links = next;
                changed = true;
            }
        } else if !links.quiet() {
            for &(_, key) in links.deleted() {
                changed |= self.links.remove(&(key as u32)).is_some();
            }
            for (slot, key) in links.touched() {
                let k = key as u32;
                match links.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    Some(canon) => changed |= self.links.insert(k, canon) != Some(canon),
                    None => changed |= self.links.remove(&k).is_some(),
                }
            }
        }

        if listing || projects.whole {
            let mut next = BTreeMap::new();
            for (slot, key) in projects.rows() {
                let row = self.read_project(&projects, slot, key);
                next.insert((row.owner, row.local), row);
            }
            if next != self.rows {
                self.rows = next;
                changed = true;
            }
        } else if !projects.quiet() {
            for &(_, key) in projects.deleted() {
                changed |= self.rows.remove(&((key >> 32) as u32, key as u32)).is_some();
            }
            for (slot, key) in projects.touched() {
                let row = self.read_project(&projects, slot, key);
                changed |= self.rows.insert((row.owner, row.local), row) != Some(row);
            }
        }

        if changed {
            self.place(&slices, at.hour, was_dark);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.seen_holding = u64::MAX;
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::HISTORY])?;
        self.out.import(handover::HISTORY, records)?;
        self.placed = self.out.open().map(|(key, presence)| (key, (presence.lane, presence.id))).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }

    fn next_wake(&self) -> Option<i32> {
        None
    }
}

pub struct ProjectNames {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    lexicon: Lexicon,
    def_col: usize,
    seen: Kept<u32, Result<Option<String>, String>>,
    refused: bool,
    told: Scalars,
    keyed: Keyed,
}

fn put_spelling(spelling: &Result<Option<String>, String>, w: &mut Writer) {
    match spelling {
        Ok(token) => {
            w.u8(0);
            w.opt(token, |w, token| w.str(token));
        }
        Err(why) => {
            w.u8(1);
            w.str(why);
        }
    }
}

fn spelling_of(r: &mut Reader<'_>) -> Result<Result<Option<String>, String>, CodecError> {
    Ok(match r.u8()? {
        0 => Ok(r.opt(|r| Ok(r.str()?.to_string()))?),
        1 => Err(r.str()?.to_string()),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

impl ProjectNames {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            names,
            definitions,
            shown: Shown::new(names_columns()),
            lexicon: Lexicon::default(),
            def_col: fold::column(TableId::Projects, "definition_id"),
            seen: Kept::new(),
            refused: false,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn record(&mut self, def_id: u32, tokens: &In<'_>) {
        let spelling = match self.lexicon.spelling(tokens, def_id) {
            Ok(Some(s)) => Ok(Some(s.to_owned())),
            Ok(None) => Ok(None),
            Err(why) => Err(why),
        };
        if self.seen.get(&def_id) == Some(&spelling) {
            return;
        }
        let spelled = match &spelling {
            Ok(Some(token)) => Spelled::Spelling(token),
            Ok(None) => Spelled::Unspelled(u64::from(def_id)),
            Err(why) => Spelled::Unread(why),
        };
        let (name, art, spec) = project_cells(&self.names, &self.definitions, None, spelled);
        let row = RowKey::new(format!("#{def_id}"));
        self.keyed.set(&row, spelled.key());
        self.seen.insert(def_id, spelling);
        self.shown.set(def_id, row, vec![Cell::Text(name), Cell::Paint(Paint::Series((def_id % 10) as u8)), art, spec]);
    }
}

impl Fold for ProjectNames {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.seen.clear();
            self.keyed.retain(|_| false);
            self.lexicon.forget();
            self.shown.clear();
            self.shown.refuse(None);
            self.refused = false;
        }
        let projects = at.input(0);
        let tokens = at.input(1);
        self.lexicon.hour(&tokens);
        if !projects.complete() {
            let why = projects.refused("Special projects are");
            self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
            self.refused = true;
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if tokens.moved || (tokens.whole && !tokens.resumed) || !tokens.touched().is_empty() || !tokens.deleted().is_empty() {
            let existing: Vec<u32> = self.seen.keys().copied().collect();
            for id in existing {
                self.record(id, &tokens);
            }
        }
        let source = if at.fresh || (projects.whole && !projects.resumed) { projects.rows() } else { projects.touched() };
        for (slot, _) in source {
            if let Some(def_id) = projects.number(self.def_col, slot).and_then(|v| u32::try_from(v).ok()) {
                self.record(def_id, &tokens);
            }
        }
    }

    fn gap(&mut self, reason: &str) {
        self.seen.clear();
        self.keyed.retain(|_| false);
        self.lexicon.forget();
        self.shown.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(reason)));
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.seen.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.seen.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.seen.settle();
        self.keyed.settle();
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.seen.export(SEEN, out, put_spelling) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, SEEN, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the project names' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("project names' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.seen.import(SEEN, records, spelling_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let seen = self.seen.changed(SEEN, out, put_spelling);
        let keyed = self.keyed.changed(out);
        scalars && shown && seen && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn next_wake(&self) -> Option<i32> {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::definitions::{
        CharacterInfo, Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, SpecialProjectInfo, Sprite, TokenOf,
    };
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Facts, Names};
    use replay_data::rows::{
        CharacterPortrait, CharacterPortraitRow, CharacterRow, CountryLinkRow, LexicalTokenRow, PORTRAIT_LARGE, ProjectHistoryRow, ProjectProgramRow,
        ProjectRow, ProjectState, SliceReadRow, TableId, TagNameRow,
    };
    use timeline::Span;

    use super::*;

    struct ProjDefs;

    impl DefinitionSource for ProjDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
            Ok((name == "GFX_zz_sp_prism" || name == "GFX_KQA_zz_sp_turbine")
                .then(|| Sprite { texture: Some("gfx/syn_sp.png".to_owned()), frames: 1 }))
        }
        fn character_info(&self, script_token: &str) -> Result<Option<CharacterInfo>, String> {
            Ok((script_token == "zz_sci_authored").then(|| CharacterInfo {
                name_key: Ok(Some("ZZ_SCI_AUTHORED_NAME".to_owned())),
                small_portrait: Ok(None),
            }))
        }
        fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
            match token {
                "zz_sp_prism" => Ok(Some(SpecialProjectInfo {
                    name_key: "ZZ_SP_PRISM_CUSTOM".to_owned(),
                    specialization: Some("zz_spec_optics".to_owned()),
                    specialization_key: Ok(Some("zz_spec_optics".to_owned())),
                    icon: Ok(Some("GFX_zz_sp_prism".to_owned())),
                })),
                "zz_sp_turbine" => Ok(Some(SpecialProjectInfo {
                    name_key: if tag == Some("KQA") { "KQA_zz_sp_turbine" } else { "zz_sp_turbine" }.to_owned(),
                    specialization: Some("zz_spec_propulsion".to_owned()),
                    specialization_key: Ok(Some("zz_spec_propulsion".to_owned())),
                    icon: Ok(Some(if tag == Some("KQA") { "GFX_KQA_zz_sp_turbine" } else { "GFX_zz_sp_turbine" }.to_owned())),
                })),
                _ => Ok(None),
            }
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"syn-projects-defs");
        }
    }

    pub(crate) fn projects_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("ZZ_SP_PRISM_CUSTOM", "Prism Beam");
        names.insert("KQA_zz_sp_turbine", "Qarn Flux Turbine");
        names.insert("zz_sp_turbine", "Flux Turbine");
        names.insert("zz_spec_optics", "Optics Lab");
        names.insert("zz_spec_propulsion", "Propulsion Works");
        names.insert("zz_sci_maren", "Dr. Maren Kolv");
        names.insert("ZZ_SCI_AUTHORED_NAME", "Prof. Taro Veln");
        let rec = recording(36, |s, h| {
            let hour = h as i32;
            snapshot(
                s,
                TableId::TagNames,
                &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }],
            );
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 0, 100), holder("KQB", 2, 1, 101)]);
            snapshot(
                s,
                TableId::CountryLinks,
                &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }],
            );
            snapshot(
                s,
                TableId::LexicalTokens,
                &[
                    LexicalTokenRow { token: 50, literal: b"zz_sp_prism".to_vec() },
                    LexicalTokenRow { token: 51, literal: b"zz_sp_turbine".to_vec() },
                    LexicalTokenRow { token: 52, literal: b"zz_sci_authored".to_vec() },
                    LexicalTokenRow { token: FixedToken::Unselected.id(), literal: b"undefined".to_vec() },
                ],
            );
            snapshot(
                s,
                TableId::SliceReads,
                &[
                    SliceReadRow { table: PROJECTS_TABLE, owner: 100, sample_hour: hour },
                    SliceReadRow { table: HISTORY_TABLE, owner: 100, sample_hour: hour },
                ],
            );
            if h == 35 {
                return;
            }
            let prog_ref = (u64::from(900u32) << 32) | u64::from(PROGRAM_REFERENCE);
            let prog_auth_ref = (u64::from(901u32) << 32) | u64::from(PROGRAM_REFERENCE);
            let sci_ref = (u64::from(77u32) << 32) | u64::from(CHARACTER_REFERENCE);
            let sci_auth_ref = (u64::from(78u32) << 32) | u64::from(CHARACTER_REFERENCE);
            snapshot(
                s,
                TableId::ProjectPrograms,
                &[
                    ProjectProgramRow { id: 900, owner: 100, scientist: sci_ref, ..Default::default() },
                    ProjectProgramRow { id: 901, owner: 100, scientist: sci_auth_ref, ..Default::default() },
                ],
            );
            snapshot(
                s,
                TableId::Characters,
                &[
                    CharacterRow { id: 77, token: b"zz_sci_maren".to_vec(), ..Default::default() },
                    CharacterRow { id: 78, token: Vec::new(), name_token_id: 52, ..Default::default() },
                ],
            );
            snapshot(
                s,
                TableId::CharacterPortraits,
                &[CharacterPortraitRow {
                    character: 77,
                    portraits: vec![CharacterPortrait {
                        category: SCIENTIST_PORTRAIT_ROLE,
                        size: PORTRAIT_LARGE,
                        is_set: 1,
                        kind: 0,
                        identity: b"GFX_zz_sci_maren".to_vec(),
                    }],
                }],
            );
            let mut projs = Vec::new();
            let prism_done = h >= 20;
            projs.push(ProjectRow {
                owner: 100,
                local_id: 1,
                definition_id: 50,
                program_reference: if prism_done { 0 } else { prog_ref },
                started: 1,
                state: ProjectState {
                    current_offset: if prism_done { PHASE_COMPLETED } else { PHASE_ACTIVE },
                    not_completed: u8::from(!prism_done),
                    prototype_progress: if prism_done { 100 } else { (h as i32 * 4).min(95) },
                    ..Default::default()
                },
                ..Default::default()
            });
            projs.push(ProjectRow {
                owner: 100,
                local_id: 2,
                definition_id: 51,
                program_reference: prog_auth_ref,
                started: 1,
                state: ProjectState {
                    current_offset: PHASE_PAUSED,
                    not_completed: 1,
                    prototype_progress: 35,
                    ..Default::default()
                },
                ..Default::default()
            });
            projs.push(ProjectRow {
                owner: 100,
                local_id: 3,
                definition_id: 50,
                program_reference: 0,
                started: 0,
                state: ProjectState { current_offset: PHASE_ACTIVE, not_completed: 1, ..Default::default() },
                ..Default::default()
            });
            projs.push(ProjectRow {
                owner: 100,
                local_id: 4,
                definition_id: 50,
                program_reference: 0,
                started: 1,
                state: ProjectState { current_offset: PHASE_COMPLETED, not_completed: 0, prototype_progress: 100, ..Default::default() },
                ..Default::default()
            });
            snapshot(s, TableId::Projects, &projs);
            let hist = if prism_done {
                vec![ProjectHistoryRow {
                    owner: 100,
                    project: 1,
                    ordinal: 0,
                    prototype_reward_handle: FixedToken::Unselected.id(),
                    option_handle: FixedToken::Unselected.id(),
                    date: 20,
                    ..Default::default()
                }]
            } else {
                Vec::new()
            };
            snapshot(s, TableId::ProjectHistory, &hist);
        });
        Campaign {
            facts: Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(ProjDefs))), ..Facts::default() },
            recording: rec,
            stretches: vec![(0, 0, 35)],
            span: Span::new(0, 35).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn prototype_progress_keeps_the_games_0_to_100_range_and_a_completed_project_reads_100() {
        let read = |progress| progress_value(PHASE_ACTIVE, 1, progress);
        assert_eq!([read(-40), read(0), read(57), read(140)], [0, 0, 57, 100], "the game's progress writer holds prototype progress at 0 to 100");
        assert_eq!(progress_value(PHASE_COMPLETED, 0, -40), 100);
    }

    #[test]
    fn project_history_carries_each_projects_progress_and_pause_as_a_run_from_where_they_changed() {
        let campaign = projects_campaign();
        let baked = dataset_fixtures::history(&campaign, dataset::Registration::Stream(&HISTORY_DATASET), &PROJECT_HISTORY.instance(PROJECT_HISTORY.defaults()));
        let readings = |local: u32| baked.runs().iter().filter(|run| Some(run.key) == reading_key(100, local)).copied().collect::<Vec<_>>();
        let turbine = readings(2);
        assert_eq!(turbine.len(), 1, "an unchanged reading is one run however often it is read again: {turbine:?}");
        assert_eq!((turbine[0].start, turbine[0].lane, turbine[0].held_before), (0, project_stream_lane(0, 2), true));
        assert_eq!(Reading::unpack(turbine[0].id), Some(Reading { progress: 35, paused: true }));
        let prism = readings(1);
        let at_ten = prism.iter().find(|run| run.start == 10).expect("a reading from hour 10");
        assert_eq!((at_ten.end, at_ten.held_before, Reading::unpack(at_ten.id)), (Some(10), false, Some(Reading { progress: 40, paused: false })), "a change of progress starts a new reading, known to start there");
        assert!(prism.iter().all(|run| run.end.is_some_and(|end| end < 20)), "a completed project has no reading");
        let main = baked.runs().iter().filter(|run| run.key == project_stream_key(100, 1)).count();
        assert_eq!(main, 1, "the project's own run is not split by its readings");
    }

    #[test]
    fn projects_fold_resolves_running_paused_completed_scientist_art_and_refusals() {
        let campaign = projects_campaign();
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &PROJECTS.instance(PROJECTS.defaults()));
        let col = |s: &State, name: &str| s.table.column(name).unwrap();

        let s10 = &states[&10];
        let p1 = s10.table.position(&RowKey::from("KQA#0/p/100/1")).expect("running project");
        assert_eq!(s10.table.cell(p1, col(s10, COL_STATE)).text().and_then(TextValue::text).map(|t| t.as_str()), Some(STATE_RUNNING));
        assert_eq!(s10.table.cell(p1, col(s10, COL_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Prism Beam"));
        assert_eq!(s10.table.cell(p1, col(s10, COL_PROGRESS)).value().and_then(Value::measured), Some(Fixed::integer(40)));
        assert_eq!(s10.table.cell(p1, col(s10, COL_SCIENTIST)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Dr. Maren Kolv"));
        assert!(matches!(s10.table.cell(p1, col(s10, COL_SCIENTIST_ART)), Cell::Art(a) if a.handle.contains("GFX_zz_sci_maren")));
        assert!(matches!(s10.table.cell(p1, col(s10, COL_ART)), Cell::Art(a) if a.handle.contains("GFX_zz_sp_prism")));

        let p2 = s10.table.position(&RowKey::from("KQA#0/p/100/2")).expect("paused project");
        assert_eq!(s10.table.cell(p2, col(s10, COL_STATE)).text().and_then(TextValue::text).map(|t| t.as_str()), Some(STATE_PAUSED));
        assert_eq!(s10.table.cell(p2, col(s10, COL_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Qarn Flux Turbine"));
        assert_eq!(s10.table.cell(p2, col(s10, COL_SCIENTIST)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Prof. Taro Veln"));
        assert_eq!(s10.table.cell(p2, col(s10, COL_SPECIALIZATION)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Propulsion Works"));
        assert!(matches!(s10.table.cell(p2, col(s10, COL_ART)), Cell::Art(a) if a.handle.contains("GFX_KQA_zz_sp_turbine")));

        let p4 = s10.table.position(&RowKey::from("KQA#0/p/100/4")).expect("already completed project");
        assert!(matches!(s10.table.cell(p4, col(s10, COL_COMPLETED_AT)), Cell::Value(Value::NotRecorded(r)) if r.as_str() == ALREADY_COMPLETE));

        assert!(s10.table.position(&RowKey::from("KQA#0/p/100/3")).is_none(), "unstarted template is not visible");

        let kqb = s10.table.position(&RowKey::from("KQB#1")).expect("unread KQB status row");
        assert!(matches!(s10.table.cell(kqb, col(s10, COL_STATE)), Cell::Text(TextValue::NotRecorded(r)) if r.as_str() == NOT_RECORDED_AT_DATE));

        let s24 = &states[&24];
        let p1_done = s24.table.position(&RowKey::from("KQA#0/p/100/1")).expect("completed project");
        assert_eq!(s24.table.cell(p1_done, col(s24, COL_STATE)).text().and_then(TextValue::text).map(|t| t.as_str()), Some(STATE_COMPLETED));
        assert_eq!(s24.table.cell(p1_done, col(s24, COL_COMPLETED_AT)).value().and_then(Value::measured), Some(Fixed::integer(20)));

        assert_eq!(states[&35].missing.as_deref(), Some("Special projects are not recorded at this hour"));
    }

    use replay_journal::synthetic::stores;

    fn project_names_taken_up_after(hours: u32, write: fn(&mut replay_journal::synthetic::Synthetic, u32), stop: Option<usize>) -> Vec<(i32, Vec<u8>)> {
        taken_up_after(&NAMES_DATASET, hours, write, stop)
    }

    fn taken_up_after(dataset: &'static Dataset, hours: u32, write: fn(&mut replay_journal::synthetic::Synthetic, u32), stop: Option<usize>) -> Vec<(i32, Vec<u8>)> {
        use dataset::source::{Listings, StoreInputs};
        let facts = Facts::default();
        let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
        let tables: Vec<(TableId, Vec<usize>, bool)> = dataset
            .inputs
            .iter()
            .map(|input| {
                let mut columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
                columns.sort_unstable();
                (input.table, columns, input.keyed)
            })
            .collect();
        let map: Vec<usize> = (0..tables.len()).collect();
        let fields: Vec<Vec<usize>> = tables.iter().map(|(_, columns, _)| columns.clone()).collect();
        let mut names = (dataset.open)(&instance, &facts);
        let mut inputs: Option<StoreInputs> = None;
        let mut before = Vec::new();
        let mut held: Option<(Listings, Vec<_>)> = None;
        let mut recorded = 0usize;
        let mut took = Vec::new();
        stores(hours, write, |store, hour| {
            let first = recorded == 0;
            let rebuilt = first || inputs.is_none();
            let mut resumed = false;
            if rebuilt {
                let mut fresh = StoreInputs::new(store, &tables);
                before = vec![None; tables.len()];
                if let Some((listings, statuses)) = held.take() {
                    fresh.restore(store, &listings).unwrap();
                    before = statuses;
                    resumed = true;
                }
                inputs = Some(fresh);
            }
            let held_inputs = inputs.as_mut().expect("inputs for the hour");
            if resumed {
                held_inputs.resumed_hour(store).unwrap();
            } else {
                held_inputs.hour(store, rebuilt).unwrap();
            }
            let at = Hour::stored(hour, first, held_inputs.inputs(), store, &map, &before).projecting(&fields);
            names.hour(&if resumed { at.resuming() } else { at });
            held_inputs.statuses(store, &mut before);
            let mut bytes = Vec::new();
            names.take(&mut bytes);
            if first || hour.rem_euclid(24) == 23 {
                names.take_day(&mut Vec::new());
            }
            took.push((hour, bytes));
            recorded += 1;
            if stop == Some(recorded) {
                let mut records = Vec::new();
                assert!(names.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "{} hands over its state", dataset.descriptor.name);
                names = (dataset.open)(&instance, &facts);
                names.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
                held = Some((held_inputs.listings(), before.clone()));
                inputs = None;
            }
        });
        took
    }

    fn spelled_while_projects_are_refused(s: &mut replay_journal::synthetic::Synthetic, ord: u32) {
        let mut tokens = vec![LexicalTokenRow { token: 8, literal: b"zz_sp_turbine".to_vec() }];
        if ord >= 3 {
            tokens.push(LexicalTokenRow { token: 7, literal: b"zz_sp_prism".to_vec() });
        }
        snapshot(s, TableId::LexicalTokens, &tokens);
        if ord != 3 {
            let mut projects = vec![ProjectRow { owner: 100, local_id: 2, definition_id: 8, ..Default::default() }];
            if ord < 2 {
                projects.push(ProjectRow { owner: 100, local_id: 1, definition_id: 7, ..Default::default() });
            }
            snapshot(s, TableId::Projects, &projects);
        }
    }

    #[test]
    fn project_names_taken_up_after_projects_were_refused_keep_a_departed_definitions_spelling_as_the_unbroken_fold_does() {
        let unbroken = project_names_taken_up_after(8, spelled_while_projects_are_refused, None);
        for stop in 1..unbroken.len() {
            let resumed = project_names_taken_up_after(8, spelled_while_projects_are_refused, Some(stop));
            for (kept, continued) in unbroken.iter().zip(&resumed) {
                assert!(kept == continued, "taken up after {stop} recorded hours: the project names differ at hour {}", kept.0);
            }
        }
    }

    fn a_slice_stamped_an_hour_ahead(s: &mut replay_journal::synthetic::Synthetic, ord: u32) {
        let hour = ord as i32;
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 0, 100)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 50, literal: b"zz_sp_prism".to_vec() }]);
        let read = if ord >= 2 { 3.max(hour) } else { hour };
        snapshot(s, TableId::SliceReads, &[SliceReadRow { table: PROJECTS_TABLE, owner: 100, sample_hour: read }, SliceReadRow { table: HISTORY_TABLE, owner: 100, sample_hour: read }]);
        snapshot(s, TableId::ProjectPrograms, &Vec::<ProjectProgramRow>::new());
        snapshot(s, TableId::Characters, &Vec::<CharacterRow>::new());
        snapshot(s, TableId::CharacterPortraits, &Vec::<CharacterPortraitRow>::new());
        let mut projects = Vec::new();
        if ord >= 2 {
            projects.push(ProjectRow { owner: 100, local_id: 1, definition_id: 50, started: 1, state: ProjectState { current_offset: PHASE_ACTIVE, not_completed: 1, prototype_progress: 40, ..Default::default() }, ..Default::default() });
        }
        snapshot(s, TableId::Projects, &projects);
        snapshot(s, TableId::ProjectHistory, &Vec::<ProjectHistoryRow>::new());
    }

    #[test]
    fn projects_taken_up_at_any_hour_show_a_project_whose_slice_names_a_later_hour_from_that_hour_as_the_unbroken_fold_does() {
        let unbroken = taken_up_after(&DATASET, 6, a_slice_stamped_an_hour_ahead, None);
        let campaign_hours: Vec<i32> = unbroken.iter().map(|(hour, _)| *hour).collect();
        assert_eq!(campaign_hours, (0..6).collect::<Vec<_>>());
        for stop in 1..unbroken.len() {
            let resumed = taken_up_after(&DATASET, 6, a_slice_stamped_an_hour_ahead, Some(stop));
            for (kept, continued) in unbroken.iter().zip(&resumed) {
                assert!(kept == continued, "taken up after {stop} recorded hours: the projects differ at hour {}", kept.0);
            }
        }
    }
}
