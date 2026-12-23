use app_state::details::Fit;
use content_reader_military::special_projects::{Catalog, PrototypeOption, PrototypeReward};
use dashboard_base::products::game_text::{EntityKind, GameRun};
use dashboard_text::triggers::world::CORE;
use dataset::State;
use std::collections::BTreeMap;
use std::sync::Arc;

use replay_data::rows::{
    CharacterRoleTraitRow, CountryAppearanceRow, CountryCounterInputRow, CountryRow, ProjectHistoryRow, ProjectProgramRow, ProjectRow, ProvinceRow, Recorded, ScientistDailyRow, ScriptVariablesRow, TableId, TechnologyDefinitionRow, mask, tables,
};
use replay_frame::frame::DecodedFrame;
use widget_data::date::format_day;
use widget_data::format::{MAX_DISPLAY_DECIMALS, RationalOptions, format_rational, format_rational_nearest};
use widget_data::model::{Cell, RowKey};
use widget_data::tooltip::{TipRow, TipValue, Tooltip};
use widget_data::TextValue;

use super::Spec;
use super::game_text::{Described, Iteration, Kept, ProjectAt, Text};
use super::reading::{Handle, Missing};

pub const PROJECT: &str = native_research::special_projects_live_view::DETAIL;
pub const TECHNOLOGY: &str = "research:technology";
pub const ENTITY: &str = "research:entity";
pub(crate) const ENDPOINTS: [&str; 3] = [PROJECT, TECHNOLOGY, ENTITY];

const fn spec(endpoint: &'static str, size: (f32, f32)) -> Spec {
    Spec { endpoint, size, fit: Fit::Anchored, pauses: false }
}
const OUTPUTS_HEADER: &str = "SPECIAL_PROJECT_REWARDS_HEADER_TEXT";
pub(crate) const SPECS: [Spec; 3] = [spec(PROJECT, (440.0, 600.0)), spec(TECHNOLOGY, (400.0, 440.0)), spec(ENTITY, (380.0, 440.0))];

pub(crate) const CHOSEN_ABSENT: &str = "Chosen option is absent from recorded content";
pub(crate) const CHOSEN_SHARED: &str = "Several options of this reward share the chosen token";
pub(crate) const BAD_SUBJECT: &str = "the window's subject names no special project or technology";
pub const NO_ROW: &str = "the project is not in the recording's projects at this hour";
pub const NO_DEFINITION: &str = "the project's definition is not in the recording's content";
pub(crate) const UNKNOWN_TOKEN: &str = "the token is not in the recording's lexical tokens";
pub const NO_NAMES: &str = "the recording's localisation is not read";

pub const STATE: &str = "State";
pub const SPECIALIZATION: &str = "Specialization";
pub const SCIENTIST: &str = "Scientist";
pub const PROGRESS: &str = "Progress";
pub const COMPLETED: &str = "Completed";
pub const READ: &str = "Read";
pub const PENDING: &str = "Pending Reward";
pub const OPTION: &str = "Option";
pub const ITERATIONS: &str = "Iterations";
pub const EARLIER: &str = "Earlier Attempts";
pub(crate) const NO_CHANGES: &str = "No changes";
pub const OUTPUT: &str = "Project Output";
pub const VARIABLES: &str = "Project Variables";
pub const SEED: &str = "Variable Random Seed";
pub const SCIENTISTS: &str = "Scientists";
pub const ASSIGNED: &str = "Assigned";
pub const UNASSIGNED: &str = "Unassigned";
pub const INJURY: &str = "Injury Recovery Days";
pub const LEVEL: &str = "Level";
pub const EXPERIENCE: &str = "experience";
pub const TRAITS: &str = "Traits";
pub const VISIBLE: &str = "Roster Visibility";
pub const SHOWN: &str = "Visible";
pub const HIDDEN: &str = "Hidden";
pub(crate) const BREAKTHROUGHS: &str = "Specialization Progress";
pub(crate) const FACILITIES: &str = "Facility Assignments";
pub const FACILITY_IN: &str = "Facility in Province";
pub const LEAD: &str = "Lead";
pub(crate) const SUPPORTING: &str = "Supporting";
pub const DELAYED: &str = "Delayed unassignment, days left";
pub const SPEED: &str = "Research Speed";
pub const RESEARCH_BONUS: &str = "research bonus";
pub const EFFECTS: &str = "Effects";
pub(crate) const TECHNOLOGY_LINK: &str = "Technology";

const PROGRAM_REFERENCE: u32 = 83;
const CHARACTER_REFERENCE: u32 = 73;
const NOWHERE: scene_marks::Rect = scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub endpoint: &'static str,
    pub subject: String,
    pub title: String,
    pub hour: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub rows: Vec<TipRow>,
    pub links: Vec<(usize, Link)>,
}

impl Shown {
    fn push(&mut self, row: TipRow) {
        self.rows.push(row);
    }

    fn link(&mut self, row: TipRow, link: Link) {
        self.links.push((self.rows.len(), link));
        self.rows.push(row);
    }
}

pub fn kind(endpoint: &str) -> Option<&'static str> {
    ENDPOINTS.into_iter().find(|known| *known == endpoint)
}

pub fn title(endpoint: &str) -> Option<&'static str> {
    Some(match kind(endpoint)? {
        PROJECT => "Special Project",
        TECHNOLOGY => "Technology",
        _ => "Stats",
    })
}

fn dash(reason: &str) -> TipValue {
    widget_data::missing::met(reason, None, None);
    TipValue::NotRecorded
}

fn text(value: impl Into<String>) -> TipValue {
    TipValue::Text(value.into())
}

fn heading(label: &str) -> TipRow {
    TipRow::new(label, TipValue::Text(String::new())).strong()
}

fn indented(row: TipRow) -> TipRow {
    TipRow { indent: true, ..row }
}

fn missing_text(missing: &Missing) -> String {
    match missing {
        Missing::Gap { .. } => widget_data::body::STATE_NOT_RECORDED.to_owned(),
        Missing::Refused(_) => crate::missing::BLANK_VALUE.to_owned(),
    }
}

pub fn missing(title: &str, hour: i32, reason: &str) -> Tooltip {
    let _ = reason;
    Tooltip::new(title, Some(hour), vec![TipRow::new(crate::missing::BLANK_VALUE, text(String::new()))], NOWHERE)
}

fn gap_or_missing(title: &str, hour: i32, missing_read: &Missing) -> Tooltip {
    match missing_read {
        Missing::Gap { .. } => Tooltip::new(title, Some(hour), vec![TipRow::new(widget_data::body::STATE_NOT_RECORDED, text(String::new()))], NOWHERE),
        Missing::Refused(reason) => missing(title, hour, reason),
    }
}

pub fn named(names: &dataset::Names, key: &str) -> TipValue {
    if names.is_withheld(key) {
        return text(dataset::WITHHELD_LABEL.to_owned());
    }
    match names.get(key) {
        Ok(Some(name)) if !name.trim().is_empty() => text(name),
        Ok(_) => text(key),
        Err(reason) => dash(&reason),
    }
}

fn option_label(names: &dataset::Names, option: &PrototypeOption) -> String {
    let localised = |key: &str| if names.is_withheld(key) { Ok(Some(dataset::WITHHELD_LABEL.to_owned())) } else { names.get(key).map(|name| name.filter(|name| !name.trim().is_empty())) };
    let key = option.name.as_deref().unwrap_or(&option.token);
    let described = || option.description.as_deref().map_or(Ok(None), localised);
    match localised(key).and_then(|name| name.map_or_else(described, |name| Ok(Some(name)))) {
        Ok(Some(label)) => label,
        Ok(None) => option.token.clone(),
        Err(why) => plain(&dash(&why)),
    }
}

fn plain(value: &TipValue) -> String {
    match value {
        TipValue::Text(text) | TipValue::Figure(text) => text.clone(),
        _ => widget_data::missing::BLANK_VALUE.to_owned(),
    }
}

fn spelled(frame: &DecodedFrame, token: u32) -> Result<String, String> {
    let rows = frame.complete::<tables::LexicalTokens>().map_err(|why| why.to_string())?;
    let at = rows.binary_search_by_key(&token, |row| row.token).map_err(|_| UNKNOWN_TOKEN.to_owned())?;
    std::str::from_utf8(content_reader_parser::parser::c_string(&rows[at].literal)).map(str::to_owned).map_err(|_| UNKNOWN_TOKEN.to_owned())
}

fn token_name(frame: &DecodedFrame, names: &dataset::Names, token: u32) -> TipValue {
    match spelled(frame, token) {
        Ok(key) => named(names, &key),
        Err(reason) => dash(&reason),
    }
}

pub fn research_number(raw: i64) -> String {
    let options = RationalOptions { max_decimals: 1, ..RationalOptions::default() };
    format_rational_nearest(i128::from(raw), 100_000, options).expect("an i64 research amount fits at tenths")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectSubject {
    pub key: String,
    pub slot: u32,
    pub owner: u32,
    pub local: u32,
}

pub(crate) fn project_subject(subject: &str) -> Option<ProjectSubject> {
    let key = subject.split_once(':').map_or(subject, |(_, key)| key);
    let (country, rest) = key.split_once("/p/")?;
    let slot = country.split_once('#')?.1.parse().ok()?;
    let (owner, local) = rest.split_once('/')?;
    Some(ProjectSubject { key: key.to_owned(), slot, owner: owner.parse().ok()?, local: local.parse().ok()? })
}

pub fn technology_subject(slot: u32, token: &str, database_index: Option<i32>) -> String {
    match database_index {
        Some(index) => format!("{slot}/{token}@{index}"),
        None => format!("{slot}/{token}"),
    }
}

fn parse_technology(subject: &str) -> Option<(u32, String, Option<i32>)> {
    let (slot, rest) = subject.split_once('/')?;
    let (token, index) = match rest.rsplit_once('@') {
        Some((token, index)) => (token, Some(index.parse().ok()?)),
        None => (rest, None),
    };
    (!token.is_empty()).then(|| (slot.parse().ok(), token.to_owned(), index)).and_then(|(slot, token, index)| Some((slot?, token, index)))
}

pub(crate) fn entity_label(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Equipment => "Equipment",
        EntityKind::Module => "Module",
        EntityKind::SubUnit => "Sub-unit",
        EntityKind::Building => "Building",
        EntityKind::Tactic => "Tactic",
        EntityKind::Technology => TECHNOLOGY_LINK,
    }
}

const KINDS: [(EntityKind, &str); 5] = [(EntityKind::Equipment, "equipment"), (EntityKind::Module, "module"), (EntityKind::SubUnit, "sub-unit"), (EntityKind::Building, "building"), (EntityKind::Tactic, "tactic")];

pub fn entity_subject(kind: EntityKind, token: &str) -> String {
    let word = KINDS.iter().find(|(known, _)| *known == kind).map_or("equipment", |(_, word)| word);
    format!("{word}:{token}")
}

fn parse_entity(subject: &str) -> Option<(EntityKind, &str)> {
    let (word, token) = subject.split_once(':')?;
    let kind = KINDS.iter().find(|(_, known)| *known == word)?.0;
    (!token.is_empty()).then_some((kind, token))
}

const WINDOW: [TableId; 14] = [
    TableId::Projects,
    TableId::ProjectHistory,
    TableId::ProjectPrograms,
    TableId::ProjectBreakthroughs,
    TableId::Scientists,
    TableId::ScientistSkills,
    TableId::ScientistDaily,
    TableId::CharacterRoleTraits,
    TableId::Characters,
    TableId::LexicalTokens,
    TableId::SliceReads,
    TableId::CountryLinks,
    TableId::ModifierDefinitions,
    TableId::RaidFacilities,
];
const CHOICE: [TableId; 8] =
    [TableId::Projects, TableId::ProjectHistory, TableId::LexicalTokens, TableId::SliceReads, TableId::CountryLinks, TableId::Characters, TableId::Scientists, TableId::ScientistSkills];
const PROJECT_TEXT: [(TableId, u64); 4] = [
    (TableId::Countries, mask::<CountryRow>(&["tag"])),
    (TableId::ScriptVariables, mask::<ScriptVariablesRow>(&["entries", "seed"])),
    (TableId::CountryCounterInputs, mask::<CountryCounterInputRow>(&["owned_state_count"])),
    (TableId::CountryAppearance, mask::<CountryAppearanceRow>(&["original_tag_reference"])),
];
const TECHNOLOGY_TEXT: [(TableId, u64); 5] = [
    (TableId::TechnologyDefinitions, mask::<TechnologyDefinitionRow>(&["id"])),
    (TableId::ResearchTechnologies, 0),
    (TableId::Countries, mask::<CountryRow>(&["tag"])),
    (TableId::ScriptVariables, mask::<ScriptVariablesRow>(&["entries", "seed"])),
    (TableId::ReservedCountryNaming, u64::MAX),
];
const PROVINCE_STATE: u64 = mask::<ProvinceRow>(&["state"]);

fn project_start(whole: &[TableId]) -> impl Iterator<Item = (TableId, u64)> + '_ {
    whole.iter().map(|&table| (table, u64::MAX)).chain(CORE).chain(PROJECT_TEXT)
}

fn text_of(handle: &Handle, owner: Option<&Kept>) -> Result<Arc<Text>, String> {
    owner.map_or_else(|| super::game_text::of(handle.facts()), |owner| owner.text(handle.facts()))
}

pub fn read(handle: &Handle, owner: Option<&Kept>, endpoint: &str, subject: &str, hour: i32) -> (Tooltip, Vec<(usize, Link)>) {
    let title = title(endpoint).unwrap_or(endpoint);
    match kind(endpoint) {
        Some(PROJECT) => project(handle, owner, subject, hour),
        Some(TECHNOLOGY) => technology(handle, owner, subject, hour),
        Some(ENTITY) => (entity(handle, owner, subject, hour), Vec::new()),
        _ => (missing(title, hour, BAD_SUBJECT), Vec::new()),
    }
}

pub(crate) fn effects_rows(shown: &mut Shown, described: &Described, slot: u32, hour: i32) {
    let mut line = String::new();
    let flush = |shown: &mut Shown, line: &mut String| {
        for piece in line.split('\n').map(str::trim).filter(|piece| piece.contains(char::is_alphanumeric)) {
            shown.push(indented(TipRow::new(piece, text(""))));
        }
        line.clear();
    };
    for run in &described.runs {
        match run {
            GameRun::Text { text, .. } => line.push_str(text),
            GameRun::Icon { .. } => {}
            GameRun::Flag { tag } => line.push_str(tag),
            GameRun::Link { entity, token, database_index, text: shown_text, .. } => {
                line.push_str(shown_text);
                flush(shown, &mut line);
                let title = shown_text.trim().to_owned();
                let (endpoint, subject) = match entity {
                    EntityKind::Technology => (TECHNOLOGY, technology_subject(slot, token, *database_index)),
                    other => (ENTITY, entity_subject(*other, token)),
                };
                shown.link(indented(TipRow::new(entity_label(*entity), text(title.clone()))), Link { endpoint, subject, title, hour });
            }
        }
    }
    flush(shown, &mut line);
    for why in described.withheld.keys() {
        shown.push(indented(TipRow::new("Effect", dash(why))));
    }
}

fn row_of<'a>(state: &'a State, key: &str) -> Option<(usize, &'a [Cell])> {
    let at = state.table.position(&RowKey::from(key))?;
    Some((at, state.table.rows()[at].cells.as_slice()))
}

fn cell_value(state: &State, at: usize, column: &str) -> Option<TipValue> {
    let column = state.table.column(column)?;
    Some(match state.table.cell(at, column) {
        Cell::Text(TextValue::Known(text)) => self::text(text.as_str()),
        Cell::Text(TextValue::Partial { text, .. }) => self::text(text.as_str()),
        Cell::Value(value) => match value.measured() {
            Some(fixed) => TipValue::Figure(fixed.trunc().to_string()),
            None => dash(NO_ROW),
        },
        Cell::Int(n) => TipValue::Figure(n.to_string()),
        Cell::Empty => return None,
        _ => dash(NO_ROW),
    })
}

fn project(handle: &Handle, owner: Option<&Kept>, subject: &str, hour: i32) -> (Tooltip, Vec<(usize, Link)>) {
    const TITLE: &str = "Special Project";
    let Some(subject) = project_subject(subject) else { return (missing(TITLE, hour, BAD_SUBJECT), Vec::new()) };
    let projects = native_research::projects::PROJECTS.instance(native_research::projects::PROJECTS.defaults());
    let state = match handle.read(&[projects], hour).pop() {
        Some(Ok(state)) => state,
        Some(Err(missing_read)) => return (gap_or_missing(TITLE, hour, &missing_read), Vec::new()),
        None => return (missing(TITLE, hour, NO_ROW), Vec::new()),
    };
    let Some((at, _)) = row_of(&state, &subject.key) else { return (missing(TITLE, hour, NO_ROW), Vec::new()) };
    let name = cell_value(&state, at, native_research::projects::COL_NAME).map_or_else(|| TITLE.to_owned(), |value| plain(&value));
    let mut shown = Shown::default();
    for (label, column) in [(STATE, native_research::projects::COL_STATE), (SPECIALIZATION, native_research::projects::COL_SPECIALIZATION), (SCIENTIST, native_research::projects::COL_SCIENTIST)] {
        if let Some(value) = cell_value(&state, at, column) {
            shown.push(TipRow::new(label, value));
        }
    }
    let completed = state.table.column(native_research::projects::COL_COMPLETED_AT).map(|column| state.table.cell(at, column).clone());
    match completed {
        Some(Cell::Value(when)) if when.measured().is_some() => {
            let hour = when.measured().and_then(|when| i32::try_from(when.trunc()).ok());
            shown.push(TipRow::new(COMPLETED, hour.map_or_else(|| dash(NO_ROW), |hour| text(format_day(hour)))));
        }
        _ => {
            if let Some(value) = cell_value(&state, at, native_research::projects::COL_PROGRESS) {
                shown.push(TipRow::new(PROGRESS, TipValue::Figure(widget_data::format::percent_text(plain(&value)))));
            }
        }
    }
    let shown = page(handle, owner, shown.clone(), &subject, hour).unwrap_or_else(|missing_read| {
        shown.push(TipRow::new(missing_text(&missing_read), text(String::new())));
        shown
    });
    (Tooltip::new(name, Some(hour), shown.rows, NOWHERE), shown.links)
}

fn page(handle: &Handle, owner: Option<&Kept>, head: Shown, subject: &ProjectSubject, hour: i32) -> Result<Shown, Missing> {
    let names = &*handle.facts().names;
    let content = text_of(handle, owner);
    let content = content.as_deref().map_err(String::as_str);
    let mut now = handle.at(&[hour], project_start(&WINDOW));
    let first = now.look_once(|frame| first(frame, names, content, subject))?;
    let other = first.as_ref().map(|first| Other { outputs: outputs(handle, content, first, subject.slot), visible: visible(handle, content, &first.templated, subject.slot, hour) });
    now.look_once(|frame| {
        let mut shown = head.clone();
        dossier(&mut shown, frame, names, content, first.as_ref().zip(other.as_ref()), subject);
        shown
    })
}

struct First<'c> {
    project: ProjectRow,
    token: Result<String, String>,
    at: ProjectAt,
    output: Result<Described, String>,
    listing: Vec<ProjectHistoryRow>,
    attempts: Result<Vec<Attempt<'c>>, String>,
    templated: Vec<Templated>,
}

struct Attempt<'c> {
    earlier: bool,
    row: ProjectHistoryRow,
    label: String,
    chosen: Result<&'c PrototypeOption, String>,
}

struct Templated {
    country: u32,
    character: u32,
    path: String,
    line: u32,
}

struct Other {
    outputs: Vec<Result<Iteration, String>>,
    visible: BTreeMap<(u32, u32), Result<bool, String>>,
}

fn catalog_of<'c>(content: Result<&'c Text, &str>) -> Result<&'c Catalog, String> {
    content.map_err(str::to_owned).and_then(|content| content.projects.as_deref().map_err(Clone::clone))
}

fn first<'c>(frame: &DecodedFrame, names: &dataset::Names, content: Result<&'c Text, &str>, subject: &ProjectSubject) -> Option<First<'c>> {
    let project: ProjectRow = frame.complete::<tables::Projects>().ok()?.iter().find(|row| row.owner == subject.owner && row.local_id == subject.local)?.clone();
    let token = spelled(frame, project.definition_id);
    let catalog = catalog_of(content);
    let at = ProjectAt { owner: subject.owner, local: subject.local, scientist: scientist_of(frame, &project), facility: facility_of(frame, &project) };
    let output = content.map_err(str::to_owned).and_then(|content| {
        let token = token.as_ref().map_err(Clone::clone)?;
        let definition = catalog.as_ref().map_err(Clone::clone)?.projects.iter().find(|(name, _)| name.eq_ignore_ascii_case(token)).map(|(_, definition)| definition).ok_or(NO_DEFINITION)?;
        Ok(content.project_output(frame, subject.slot, at.clone(), &definition.output))
    });
    let owners = owners_of(frame, subject.slot);
    let templated = frame
        .complete::<tables::ScientistDaily>()
        .map(|rows| {
            rows.iter()
                .filter(|row| owners.contains(&row.country) && matches!(native_research::detail::project::visibility_without_world(row), Ok(None)))
                .filter_map(|row| native_research::detail::project::visibility_origin(row).ok().map(|(path, line)| Templated { country: row.country, character: row.character, path: path.to_owned(), line }))
                .collect()
        })
        .unwrap_or_default();
    let listing = frame.complete::<tables::ProjectHistory>().map(|rows| native_research::detail::project::history_of(rows, project.owner, project.local_id)).map_err(|why| why.to_string());
    let attempts = listing.as_ref().map_err(Clone::clone).and_then(|listing| Ok(attempts(frame, names, listing, completion_marker(frame)?, token.as_deref().ok().zip(catalog.ok()))));
    let listing = listing.unwrap_or_default().into_iter().cloned().collect();
    Some(First { project, token, at, output, listing, attempts, templated })
}

fn attempts<'c>(frame: &DecodedFrame, names: &dataset::Names, listing: &[&ProjectHistoryRow], marker: u32, defined: Option<(&str, &'c Catalog)>) -> Vec<Attempt<'c>> {
    native_research::detail::project::attempts(listing, marker)
        .into_iter()
        .map(|(earlier, row)| {
            let reward = spelled(frame, row.prototype_reward_handle);
            let option = spelled(frame, row.option_handle);
            let authored = reward.as_ref().ok().zip(defined).and_then(|(reward, (token, catalog))| catalog.reward_named(token, reward).ok());
            let (reward_name, option_name) = match authored {
                Some(found) => {
                    let reward_name = plain(&named(names, found.name.as_deref().unwrap_or(&found.token)));
                    let option_name = option.as_ref().map_or_else(
                        |why| plain(&dash(why)),
                        |option| found.options.iter().find(|candidate| candidate.token.eq_ignore_ascii_case(option)).map_or_else(|| plain(&named(names, option)), |candidate| option_label(names, candidate)),
                    );
                    (reward_name, option_name)
                }
                None => (
                    reward.as_ref().map_or_else(|why| plain(&dash(why)), |reward| plain(&named(names, reward))),
                    option.as_ref().map_or_else(|why| plain(&dash(why)), |option| plain(&named(names, option))),
                ),
            };
            let unnamed = option.as_ref().is_ok_and(|token| option_name.eq_ignore_ascii_case(token));
            let label = if unnamed || reward_name == option_name { reward_name } else { format!("{reward_name} · {option_name}") };
            let chosen = match (authored, &option) {
                (Some(found), Ok(option)) => chosen(found, option),
                (None, _) => Err(reward.as_ref().err().cloned().unwrap_or_else(|| NO_DEFINITION.to_owned())),
                (_, Err(why)) => Err(why.clone()),
            };
            Attempt { earlier, row: row.clone(), label, chosen }
        })
        .collect()
}

fn outputs(handle: &Handle, content: Result<&Text, &str>, first: &First<'_>, slot: u32) -> Vec<Result<Iteration, String>> {
    let attempts = first.attempts.as_deref().unwrap_or_default();
    let mut out: Vec<Result<Iteration, String>> = attempts.iter().map(|attempt| Err(attempt.chosen.as_ref().err().cloned().unwrap_or_else(|| content.err().unwrap_or(NO_ROW).to_owned()))).collect();
    let Ok(content) = content else { return out };
    let asked: Vec<(usize, &ProjectHistoryRow, &PrototypeOption)> = attempts.iter().enumerate().filter_map(|(at, attempt)| Some((at, &attempt.row, *attempt.chosen.as_ref().ok()?))).collect();
    let mut hours: Vec<i32> = asked.iter().map(|(_, row, _)| row.date).collect();
    hours.sort_unstable();
    hours.dedup();
    let listing: Vec<&ProjectHistoryRow> = first.listing.iter().collect();
    let project = &first.project;
    let read = handle.at(&hours, project_start(&CHOICE)).look(|then| {
        asked
            .iter()
            .filter(|(_, row, _)| row.date == then.hour)
            .map(|&(at, row, option)| {
                let proven = choice_proven(then, &listing, row, project, slot);
                (at, proven.map(|()| content.iteration(then, slot, project.owner, project.local_id, scopes(then, row), &option.output)))
            })
            .collect::<Vec<_>>()
    });
    for (hour, read) in hours.into_iter().zip(read) {
        match read {
            Ok(read) => read.into_iter().for_each(|(at, output)| out[at] = output),
            Err(missing_read) => asked.iter().filter(|(_, row, _)| row.date == hour).for_each(|&(at, ..)| out[at] = Err(missing_text(&missing_read))),
        }
    }
    out
}

fn visible(handle: &Handle, content: Result<&Text, &str>, templated: &[Templated], slot: u32, hour: i32) -> BTreeMap<(u32, u32), Result<bool, String>> {
    let (Ok(content), false) = (content, templated.is_empty()) else { return BTreeMap::new() };
    let hour = native_research::detail::project::daily_read(TableId::ScientistDaily, hour);
    let read = handle.at(&[hour], project_start(&[TableId::Characters])).look_once(|world| templated.iter().map(|of| content.visible(world, slot, of.character, &of.path, of.line)).collect::<Vec<_>>());
    let read = read.unwrap_or_else(|missing_read| templated.iter().map(|_| Err(missing_text(&missing_read))).collect());
    templated.iter().map(|of| (of.country, of.character)).zip(read).collect()
}

fn owners_of(frame: &DecodedFrame, slot: u32) -> Vec<u32> {
    frame.complete::<tables::CountryLinks>().map(|links| links.iter().filter(|link| link.canonical_slot == slot).map(|link| link.id).collect()).unwrap_or_default()
}

fn person(frame: &DecodedFrame, names: &dataset::Names, reference: u64) -> TipValue {
    if reference == 0 {
        return text(UNASSIGNED);
    }
    if reference as u32 != CHARACTER_REFERENCE {
        return dash(UNKNOWN_TOKEN);
    }
    let id = (reference >> 32) as u32;
    match frame.complete::<tables::Characters>() {
        Ok(rows) => match rows.iter().find(|row| row.id == id).map(|row| row.name_token_id) {
            Some(token) => u32::try_from(token).map_or_else(|_| dash(UNKNOWN_TOKEN), |token| token_name(frame, names, token)),
            None => dash(NO_ROW),
        },
        Err(why) => dash(&why.to_string()),
    }
}

fn dossier(shown: &mut Shown, frame: &DecodedFrame, names: &dataset::Names, content: Result<&Text, &str>, read: Option<(&First<'_>, &Other)>, subject: &ProjectSubject) {
    let hour = frame.hour;
    let sliced = frame.complete::<tables::SliceReads>().ok().and_then(|reads| replay_data::sliced::read_hour(reads, TableId::Projects, subject.owner));
    match sliced {
        Some(read) if widget_data::date::same_day(read, hour) => {}
        read => shown.push(TipRow::new(READ, read.map_or_else(|| dash(NO_ROW), |read| text(format_day(read))))),
    }
    let Some((first, other)) = read else {
        shown.push(TipRow::new(crate::missing::BLANK_VALUE, text(String::new())));
        return;
    };
    pending(shown, frame, names, content, first, subject.slot);
    iterations(shown, names, first, &other.outputs, subject.slot);
    shown.push(heading(OUTPUT));
    match &first.output {
        Ok(output) => effects_rows(shown, output, subject.slot, hour),
        Err(why) => shown.push(indented(TipRow::new(EFFECTS, dash(why)))),
    }
    variables(shown, &first.project);
    let owners = owners_of(frame, subject.slot);
    scientists(shown, frame, names, &owners, content, &other.visible);
    breakthroughs(shown, frame, names, &owners);
    facilities(shown, frame, names, &owners);
}

fn scientist_of(frame: &DecodedFrame, project: &ProjectRow) -> Result<Option<u32>, String> {
    if project.program_reference == 0 {
        return Ok(None);
    }
    if project.program_reference as u32 != PROGRAM_REFERENCE {
        return Err(native_research::projects::UNKNOWN_PROGRAM_REF.to_owned());
    }
    let id = (project.program_reference >> 32) as u32;
    let programs = frame.complete::<tables::ProjectPrograms>().map_err(|why| why.to_string())?;
    let program = programs.iter().find(|row| row.id == id).ok_or(NO_ROW)?;
    match program.scientist {
        0 => Ok(None),
        reference if reference as u32 == CHARACTER_REFERENCE => Ok(Some((reference >> 32) as u32)),
        _ => Err(native_research::projects::UNKNOWN_SCIENTIST_REF.to_owned()),
    }
}

fn facility_of(frame: &DecodedFrame, project: &ProjectRow) -> Result<Option<(u32, u32)>, String> {
    if project.program_reference == 0 {
        return Ok(None);
    }
    if project.program_reference as u32 != PROGRAM_REFERENCE {
        return Err(native_research::projects::UNKNOWN_PROGRAM_REF.to_owned());
    }
    let id = (project.program_reference >> 32) as u32;
    let facility = frame.complete::<tables::RaidFacilities>().map_err(|why| why.to_string())?.iter().find(|row| row.id == id).map(|row| row.province).ok_or(NO_ROW)?;
    let state = frame.complete_fields::<tables::Provinces>(PROVINCE_STATE).map_err(|why| why.to_string())?.iter().find(|row| row.id == facility).map(|row| row.state).ok_or(NO_ROW)?;
    Ok(Some((facility, state)))
}

fn pending(shown: &mut Shown, frame: &DecodedFrame, names: &dataset::Names, content: Result<&Text, &str>, first: &First<'_>, slot: u32) {
    let (project, hour) = (&first.project, frame.hour);
    if project.completed != 0 {
        return;
    }
    let runtime = match &project.runtime {
        Recorded::Value(runtime) if runtime.pending_known => runtime,
        _ => return widget_data::missing::met_as(PENDING, NO_ROW, None, Some(hour)),
    };
    let Some(reward_id) = runtime.pending_reward else { return };
    let reward_token = spelled(frame, reward_id);
    let found = (|| -> Result<_, String> {
        let reward_token = reward_token.clone()?;
        let ordinal = runtime.pending_ordinal.ok_or(NO_ROW)?;
        catalog_of(content)?.reward_at(first.token.as_ref().map_err(Clone::clone)?, ordinal, &reward_token)
    })();
    match found {
        Ok(reward) => {
            let key = reward.name.clone().unwrap_or_else(|| reward.token.clone());
            shown.push(TipRow::new(PENDING, named(names, &key)).strong());
            if let Some(description) = &reward.description {
                shown.push(indented(TipRow::new(plain(&named(names, description)), text(""))));
            }
            for option in &reward.options {
                shown.push(TipRow::new(OPTION, text(option_label(names, option))).strong());
                match content {
                    Ok(content) => effects_rows(shown, &content.project_output(frame, slot, first.at.clone(), &option.output), slot, hour),
                    Err(why) => shown.push(indented(TipRow::new(EFFECTS, dash(why)))),
                }
            }
        }
        Err(reason) => {
            let label = reward_token.map_or_else(|why| dash(&why), |token| named(names, &token));
            shown.push(TipRow::new(PENDING, label).strong());
            shown.push(indented(TipRow::new(OPTION, dash(&reason))));
        }
    }
}

fn iterations(shown: &mut Shown, names: &dataset::Names, first: &First<'_>, outputs: &[Result<Iteration, String>], slot: u32) {
    shown.push(TipRow::new(ITERATIONS, TipValue::Figure(first.project.state.iterations.max(0).to_string())).strong());
    let attempts = match &first.attempts {
        Ok(attempts) => attempts,
        Err(why) => return shown.push(indented(TipRow::new(ITERATIONS, dash(why)))),
    };
    let header = names.get(OUTPUTS_HEADER).ok().flatten().map(|header| header.trim().to_owned());
    let list = |shown: &mut Shown, earlier: bool| {
        for (attempt, output) in attempts.iter().zip(outputs).filter(|(attempt, _)| attempt.earlier == earlier) {
            shown.push(indented(TipRow::new(format_day(attempt.row.date), text(attempt.label.as_str()))));
            match output {
                Ok(iteration) if iteration.no_changes => shown.push(indented(TipRow::new(OUTPUT, text(NO_CHANGES)))),
                Ok(iteration) => {
                    let from = shown.rows.len();
                    effects_rows(shown, &iteration.described, slot, attempt.row.date);
                    if shown.rows.get(from).is_some_and(|row| Some(&row.label) == header.as_ref()) {
                        shown.rows.remove(from);
                        shown.links.iter_mut().filter(|(at, _)| *at > from).for_each(|(at, _)| *at -= 1);
                    }
                }
                Err(why) => shown.push(indented(TipRow::new(OUTPUT, dash(why)))),
            }
        }
    };
    list(shown, false);
    let earlier = attempts.iter().filter(|attempt| attempt.earlier).count();
    if earlier > 0 {
        shown.push(TipRow::new(EARLIER, TipValue::Figure(earlier.to_string())).strong());
        list(shown, true);
    }
}

fn chosen<'c>(reward: &'c PrototypeReward, option: &str) -> Result<&'c PrototypeOption, String> {
    let mut options = reward.options.iter().filter(|candidate| candidate.token.eq_ignore_ascii_case(option));
    let found = options.next().ok_or(CHOSEN_ABSENT)?;
    if options.any(|other| other.output != found.output) {
        return Err(CHOSEN_SHARED.to_owned());
    }
    Ok(found)
}

fn choice_proven(then: &DecodedFrame, listing: &[&ProjectHistoryRow], row: &ProjectHistoryRow, project: &ProjectRow, slot: u32) -> Result<(), String> {
    use native_research::detail::project::{ChoiceHour, same_project};
    let slices = then.complete::<tables::SliceReads>().ok();
    let read = |table: TableId| slices.and_then(|reads| replay_data::sliced::read_hour(reads, table, project.owner));
    let history = then.complete::<tables::ProjectHistory>().map_err(|why| why.to_string())?;
    let definition = then.complete::<tables::Projects>().map_err(|why| why.to_string())?.iter().find(|held| held.owner == project.owner && held.local_id == project.local_id).map(|held| held.definition_id);
    let hour = ChoiceHour {
        definition,
        projects_read: read(TableId::Projects),
        history_read: read(TableId::ProjectHistory),
        history: native_research::detail::project::history_of(history, project.owner, project.local_id),
        owned: owners_of(then, slot).contains(&project.owner),
    };
    same_project(listing, row, project.definition_id, &hour, completion_marker(then)?).map_err(str::to_owned)
}

fn completion_marker(frame: &DecodedFrame) -> Result<u32, String> {
    let marker = engine_executable::fixed_tokens::FixedToken::Unselected;
    let rows = frame.complete::<tables::LexicalTokens>().map_err(|why| why.to_string())?;
    let at = rows
        .binary_search_by_key(&marker.id(), |row| row.token)
        .map_err(|_| marker.unproven().to_owned())?;
    marker.verify(&rows[at].literal)?;
    Ok(marker.id())
}

fn scopes(frame: &DecodedFrame, row: &ProjectHistoryRow) -> dashboard_effects::effect_description::IterationScopes {
    let context = &row.context;
    let scientist = match context.character_reference {
        0 => Ok(None),
        reference if reference as u32 == CHARACTER_REFERENCE => Ok(Some((reference >> 32) as u32)),
        _ => Err(native_research::projects::UNKNOWN_SCIENTIST_REF.to_owned()),
    };
    let facility = match u32::try_from(context.province) {
        Ok(0) | Err(_) => Ok(None),
        Ok(province) => frame
            .complete_fields::<tables::Provinces>(PROVINCE_STATE)
            .map_err(|why| why.to_string())
            .and_then(|rows| rows.iter().find(|row| row.id == province).map(|row| Some((province, row.state))).ok_or_else(|| NO_ROW.to_owned())),
    };
    dashboard_effects::effect_description::IterationScopes {
        country_seed: context.country_reference,
        scientist,
        scientist_seed: context.scientist_reference,
        facility,
        state_seed: context.state_reference,
    }
}

fn variables(shown: &mut Shown, project: &ProjectRow) {
    shown.push(heading(VARIABLES));
    match &project.runtime {
        Recorded::Value(runtime) => match &runtime.variables {
            Some(store) => {
                for variable in &store.entries {
                    let name = String::from_utf8_lossy(content_reader_parser::parser::c_string(&variable.name)).into_owned();
                    shown.push(indented(TipRow::new(name, TipValue::Figure(research_number(variable.value_raw)))));
                }
                shown.push(indented(TipRow::new(SEED, TipValue::Figure(store.seed.to_string()))));
            }
            None => shown.push(indented(TipRow::new(VARIABLES, dash(NO_ROW)))),
        },
        Recorded::NotRecorded => shown.push(indented(TipRow::new(VARIABLES, dash(NO_ROW)))),
    }
}

fn visibility(row: &ScientistDailyRow, content: Result<&Text, &str>, visible: &BTreeMap<(u32, u32), Result<bool, String>>) -> TipValue {
    use native_research::detail::project::{visibility_origin, visibility_without_world};
    let verdict = visibility_without_world(row).map_err(str::to_owned).and_then(|verdict| match verdict {
        Some(visible) => Ok(visible),
        None => {
            visibility_origin(row)?;
            content.map_err(str::to_owned)?;
            visible.get(&(row.country, row.character)).cloned().unwrap_or_else(|| Err(NO_ROW.to_owned()))
        }
    });
    match verdict {
        Ok(true) => text(SHOWN),
        Ok(false) => text(HIDDEN),
        Err(why) => dash(&why),
    }
}

fn scientists(shown: &mut Shown, frame: &DecodedFrame, names: &dataset::Names, owners: &[u32], content: Result<&Text, &str>, visible: &BTreeMap<(u32, u32), Result<bool, String>>) {
    let rows = match frame.complete::<tables::Scientists>() {
        Ok(rows) => rows,
        Err(why) => {
            shown.push(heading(SCIENTISTS));
            return shown.push(indented(TipRow::new(SCIENTISTS, dash(&why.to_string()))));
        }
    };
    let roster: Vec<_> = rows.iter().filter(|row| owners.contains(&row.country)).collect();
    shown.push(TipRow::new(SCIENTISTS, TipValue::Figure(roster.len().to_string())).strong());
    let skills = frame.complete::<tables::ScientistSkills>();
    let traits = frame.complete::<tables::CharacterRoleTraits>();
    let daily = frame.complete::<tables::ScientistDaily>();
    for scientist in roster {
        let character = scientist.character;
        let name = person(frame, names, u64::from(character) << 32 | u64::from(CHARACTER_REFERENCE));
        let state = match scientist.active {
            Recorded::Value(Some(0)) => text(UNASSIGNED),
            Recorded::Value(Some(_)) => text(ASSIGNED),
            _ => dash(NO_ROW),
        };
        shown.push(TipRow::new(plain(&name), state).strong());
        let observed = daily.as_ref().map(|rows| rows.iter().find(|row| row.character == character && row.country == scientist.country));
        let injury = match &observed {
            Ok(Some(row)) => match &row.injury_days {
                Recorded::Value(Some(days)) => TipValue::Figure(days.to_string()),
                _ => dash(NO_ROW),
            },
            Ok(None) => dash(NO_ROW),
            Err(why) => dash(&why.to_string()),
        };
        shown.push(indented(TipRow::new(INJURY, injury)));
        match &skills {
            Ok(rows) => {
                for skill in rows.iter().filter(|row| row.character == character) {
                    let value = format!("{LEVEL} {} · {} {EXPERIENCE}", skill.level, research_number(skill.experience_raw));
                    shown.push(indented(TipRow::new(plain(&token_name(frame, names, skill.token)), text(value))));
                }
            }
            Err(why) => shown.push(indented(TipRow::new(LEVEL, dash(&why.to_string())))),
        }
        let held = match &traits {
            Ok(rows) => {
                let named: Vec<String> = rows.iter().filter(|row| row.character == character && row.kind == CharacterRoleTraitRow::SCIENTIST).flat_map(|row| row.tokens.iter().map(|&token| plain(&token_name(frame, names, token)))).collect();
                if named.is_empty() { text(widget_data::missing::BLANK_VALUE) } else { text(named.join(", ")) }
            }
            Err(why) => dash(&why.to_string()),
        };
        shown.push(indented(TipRow::new(TRAITS, held)));
        let visible = match &observed {
            Ok(Some(row)) => visibility(row, content, visible),
            Ok(None) => dash(NO_ROW),
            Err(why) => dash(&why.to_string()),
        };
        shown.push(indented(TipRow::new(VISIBLE, visible)));
    }
}

fn breakthroughs(shown: &mut Shown, frame: &DecodedFrame, names: &dataset::Names, owners: &[u32]) {
    shown.push(heading(BREAKTHROUGHS));
    match frame.complete::<tables::ProjectBreakthroughs>() {
        Ok(rows) => {
            for row in rows.iter().filter(|row| owners.contains(&row.owner)) {
                shown.push(indented(TipRow::new(plain(&token_name(frame, names, row.specialization)), TipValue::Figure(breakthrough(row.points)))));
            }
        }
        Err(why) => shown.push(indented(TipRow::new(BREAKTHROUGHS, dash(&why.to_string())))),
    }
}

pub fn breakthrough(points: i32) -> String {
    let options = RationalOptions { max_decimals: MAX_DISPLAY_DECIMALS, ..RationalOptions::default() };
    format_rational(i128::from(points), 10_000, options).expect("the breakthrough scale is positive")
}

fn facilities(shown: &mut Shown, frame: &DecodedFrame, names: &dataset::Names, owners: &[u32]) {
    let rows = match frame.complete::<tables::ProjectPrograms>() {
        Ok(rows) => rows,
        Err(why) => {
            shown.push(heading(FACILITIES));
            return shown.push(indented(TipRow::new(FACILITIES, dash(&why.to_string()))));
        }
    };
    let held: Vec<_> = rows.iter().filter(|row| owners.contains(&row.owner)).collect();
    shown.push(TipRow::new(FACILITIES, TipValue::Figure(held.len().to_string())).strong());
    for program in held {
        shown.push(TipRow::new(FACILITY_IN, TipValue::Figure(program.province.to_string())));
        match &program.assignments {
            Recorded::Value(Some(assignments)) => {
                for (ordinal, assignment) in assignments.iter().enumerate() {
                    let role = if ordinal == 0 { LEAD } else { SUPPORTING };
                    shown.push(indented(TipRow::new(role, person(frame, names, assignment.scientist))));
                    if assignment.timed != 0 {
                        shown.push(indented(TipRow::new(DELAYED, TipValue::Figure((assignment.target - assignment.current).to_string()))));
                    }
                }
            }
            _ => shown.push(indented(TipRow::new(LEAD, dash(NO_ROW)))),
        }
        facility(shown, frame, names, program);
    }
}

fn facility(shown: &mut Shown, frame: &DecodedFrame, names: &dataset::Names, program: &ProjectProgramRow) {
    use native_research::detail::project::{Unit, facility_kind, facility_speed, facility_value};
    let Recorded::Value(Some(operands)) = &program.facility else { return shown.push(indented(TipRow::new(SPEED, dash(NO_ROW)))) };
    let speed = match facility_speed(program, operands) {
        Ok(speed) => TipValue::Figure(format!("{}×", research_number(speed))),
        Err(why) => dash(why),
    };
    shown.push(indented(TipRow::new(SPEED, speed)));
    let modifiers = frame.complete::<tables::ModifierDefinitions>().ok();
    let assignments = match &program.assignments {
        Recorded::Value(Some(assignments)) => assignments.as_slice(),
        _ => &[],
    };
    for operand in operands {
        let (kind, unit) = facility_kind(operand.kind);
        let mut parts = vec![kind.to_owned()];
        if operand.token != 0 {
            parts.push(plain(&token_name(frame, names, operand.token)));
        }
        if operand.key != 0 {
            let definition = modifiers.and_then(|rows| rows.binary_search_by_key(&operand.key, |row| row.index).ok().map(|at| &rows[at]));
            let key = definition.map_or_else(|| operand.key.to_string(), |row| String::from_utf8_lossy(&row.name_key).into_owned());
            parts.push(plain(&named(names, &key)));
        }
        if operand.scientist != 0 {
            let role = if operand.assignment == 0 { LEAD } else { SUPPORTING };
            let who = assignments.get(operand.assignment as usize).map_or_else(|| dash(NO_ROW), |assignment| person(frame, names, assignment.scientist));
            parts.push(format!("{role}: {}", plain(&who)));
        }
        let label = parts.join(" · ");
        let value = research_number(facility_value(operand));
        let value = match unit {
            Unit::Factor => format!("{value}×"),
            Unit::Bonus => format!("{value} {RESEARCH_BONUS}"),
            Unit::Progress | Unit::Experience | Unit::Unknown => value,
        };
        shown.push(indented(TipRow::new(label, TipValue::Figure(value))));
    }
}

fn technology(handle: &Handle, owner: Option<&Kept>, subject: &str, hour: i32) -> (Tooltip, Vec<(usize, Link)>) {
    const TITLE: &str = "Technology";
    let Some((slot, token, database_index)) = parse_technology(subject) else { return (missing(TITLE, hour, BAD_SUBJECT), Vec::new()) };
    let facts = handle.facts();
    let name = named(&facts.names, &token);
    let mut shown = Shown::default();
    shown.push(heading(EFFECTS));
    let content = text_of(handle, owner);
    match handle.at(&[hour], CORE.into_iter().chain(TECHNOLOGY_TEXT)).look_once(|frame| content.as_ref().map(|content| content.technology(frame, slot, &token, database_index))) {
        Ok(Ok(described)) => effects_rows(&mut shown, &described, slot, hour),
        Ok(Err(why)) => shown.push(indented(TipRow::new(EFFECTS, dash(why)))),
        Err(missing_read) => return (gap_or_missing(&plain(&name), hour, &missing_read), Vec::new()),
    }
    (Tooltip::new(plain(&name), Some(hour), shown.rows, NOWHERE), shown.links)
}

fn entity(handle: &Handle, owner: Option<&Kept>, subject: &str, hour: i32) -> Tooltip {
    let Some((kind, token)) = parse_entity(subject) else { return missing("Stats", hour, BAD_SUBJECT) };
    let title = entity_label(kind);
    let content = match text_of(handle, owner) {
        Ok(content) => content,
        Err(why) => return missing(title, hour, &why),
    };
    let sheet = super::game_text::scoped(&content, || dashboard_base::entity_stats::entity_stats(&content.catalogue, kind, token));
    let mut rows = vec![TipRow::new(title, named(&handle.facts().names, token))];
    for stat in &sheet.stats {
        let label = runs_text(&stat.label);
        let value = runs_text(&stat.value);
        rows.push(TipRow::new(label, text(value)));
        if let Some(source) = &stat.source {
            rows.push(indented(TipRow::new(source.clone(), text(""))));
        }
    }
    Tooltip::new(title, Some(hour), rows, NOWHERE)
}

fn runs_text(runs: &[GameRun]) -> String {
    runs.iter()
        .map(|run| match run {
            GameRun::Text { text, .. } => text.as_str(),
            GameRun::Icon { .. } => "",
            GameRun::Flag { tag } => tag.as_str(),
            GameRun::Link { text, .. } => text.as_str(),
        })
        .collect::<String>()
        .trim()
        .trim_end_matches(':')
        .trim()
        .to_owned()
}
