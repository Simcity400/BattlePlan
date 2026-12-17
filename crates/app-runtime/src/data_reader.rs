use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dashboard_engine::given::{self, cell_reason, not_given};
use dashboard_engine::{Content, Found, Live, OnReader, Request};
use dataset::chart_read;
use dataset::level::Held;
use dataset::stream::Kind;
use dataset::{CellKind, Descriptor, Identities, Instance, State};
use recorder_forms::back::{self, Route};
use recording::{Candidate, Choices, Evidence, Line, Run, RunId};
use recording_facts::session::NO_IDENTITIES;
use replay::campaign::recorded::{OpenControl, Recorded};
use views::{Base, Gain, Scope};
use widget_core::model::Cell;
use widget_core::TextValue;

use app_agent::{Failure, Warning};

use super::Reads;

pub const NO_SUCH_BRANCH: &str = "the recording holds no such branch";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    NoSuchBranch,
    NoJoin,
    Recording(super::Unopened),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    pub cause: Cause,
    pub why: String,
}

impl Unread {
    fn opening(error: std::io::Error) -> Self {
        Unread { cause: Cause::Recording(super::Unopened::of(&error)), why: error.to_string() }
    }
}

impl From<String> for Unread {
    fn from(why: String) -> Self {
        Unread { cause: Cause::Recording(super::Unopened::Unreadable), why }
    }
}

impl From<&str> for Unread {
    fn from(why: &str) -> Self {
        why.to_owned().into()
    }
}

const WRITTEN_ONLY: [&str; 3] = [NO_IDENTITIES, recording_facts::session::NO_TENURES, recording_facts::session::NO_COMMANDS];

fn not_read_yet(text: &str) -> Option<&'static str> {
    given::not_read_yet(text).or_else(|| WRITTEN_ONLY.into_iter().find(|why| text.contains(why)))
}

fn kind_of(descriptor: &Descriptor, key: &str) -> Option<CellKind> {
    descriptor.columns.iter().find(|column| column.key == key || (column.family && key.starts_with(column.key))).map(|column| column.kind)
}

pub struct Reading {
    live: Live,
    identities_asked: Option<Arc<AtomicBool>>,
    pub(crate) cancel: Option<Arc<AtomicBool>>,
}

impl Reading {
    fn blank(&self, kind: Option<CellKind>, cell: &Cell) -> bool {
        matches!((kind, cell), (Some(CellKind::Art | CellKind::Paint), Cell::Empty)) && self.identities_asked.as_ref().is_some_and(|asked| asked.load(Ordering::Acquire))
    }

    fn cells<'c>(&self, cells: impl IntoIterator<Item = (Option<CellKind>, &'c Cell)>) -> Option<&'static str> {
        cells.into_iter().find_map(|(kind, cell)| if self.blank(kind, cell) { Some(NO_IDENTITIES) } else { cell_reason(cell).and_then(not_read_yet) })
    }

    fn in_state(&self, descriptor: &Descriptor, state: &State) -> Option<&'static str> {
        let population = &state.population;
        let mut notes = state.missing.as_deref().into_iter().chain(population.refused.iter().chain(&population.breakdown).map(|reason| reason.as_str()));
        let kinds: Vec<Option<CellKind>> = state.table.columns().iter().map(|column| kind_of(descriptor, &column.key)).collect();
        notes.find_map(not_read_yet).or_else(|| state.table.rows().iter().find_map(|row| self.cells(kinds.iter().copied().zip(&row.cells))))
    }

    fn in_found(&self, descriptor: &Descriptor, found: &Found) -> Option<&'static str> {
        let kinds = || descriptor.columns.iter().map(|column| Some(column.kind));
        match found {
            Found::Reading { content: Content::Table(state), .. } => self.in_state(descriptor, state),
            Found::Reading { content: Content::Window(slice), .. } => match &slice.window.base {
                Base::Log(page) => page.rows.iter().find_map(|row| {
                    let occurrence = &row.occurrence;
                    self.cells(kinds().zip(&occurrence.cells)).or_else(|| occurrence.children.iter().find_map(|child| self.cells(kinds().zip(&child.cells))))
                }),
                Base::Series(_) | Base::History { .. } => None,
            },
            Found::Nothing | Found::Outside | Found::Gap(_) | Found::Failed(_) | Found::NotOverTime(_) | Found::NotShown(_) | Found::NotUpToDate(_) => None,
        }
    }
}

fn written_as_window(instance: &Instance) -> bool {
    catalogue::dataset(instance.name()).is_some_and(|registration| !registration.chain() && registration.streams() == Some(Kind::Series) && matches!(back::route(registration), Route::Form(_)))
}

fn held_at(slice: &views::Slice, hour: i32) -> Result<BTreeMap<u64, Held>, &'static str> {
    let Base::Series(read) = &slice.window.base else { return Err("did not read as a series") };
    if read.shift != 0 || !read.closed.is_empty() {
        return Err("did not read as one hour");
    }
    let mut held = read.entered.clone();
    slice.window.gains(None, hour, |gains| {
        for (_, gain) in gains {
            let Gain::Series(chart_read::Gain::Hour { changes, .. }) = gain else { continue };
            for (key, now) in changes {
                match now {
                    Held::Absent => held.remove(key),
                    now => held.insert(*key, now.clone()),
                };
            }
        }
    });
    Ok(held)
}

impl Reading {
    fn found(&self, instance: &Instance, request: &Request) -> Option<Found> {
        if request.window.is_some() || !written_as_window(instance) {
            return self.live.found(instance, request);
        }
        let hour = Request { window: Some(Scope { trailing: Some(1), px: 0, zoom: None, log: None }), ..request.clone() };
        Some(match self.live.found(instance, &hour)? {
            Found::Reading { shows, quality, content: Content::Window(slice) } => match held_at(&slice, request.hour) {
                Ok(held) => Found::Reading { shows, quality, content: Content::Table(views::series::state(instance.descriptor, &held)) },
                Err(why) => Found::Failed(format!("{instance} {why} at hour {}", request.hour)),
            },
            other => other,
        })
    }
}

impl Reads for Reading {
    fn ask(&mut self, instance: &Instance, request: &Request) -> Found {
        if self.cancel.as_ref().is_some_and(|cancel| cancel.load(Ordering::Acquire)) {
            return Found::Failed("The request was cancelled.".to_owned());
        }
        let found = self.found(instance, request).unwrap_or_else(|| Found::Failed(format!("{instance} was not answered at hour {}", request.hour)));
        match self.in_found(instance.descriptor, &found) {
            Some(why) => Found::Failed(not_given(instance, why)),
            None => found,
        }
    }

    fn shown(&self, instance: &Instance, state: &State) -> Result<(), Failure> {
        self.in_state(instance.descriptor, state).map_or(Ok(()), |why| Err(Failure::failed("facts.notGiven", not_given(instance, why))))
    }
}

fn watched(identities: &Identities) -> Option<(Identities, Arc<AtomicBool>)> {
    let unread = matches!(identities.at("", 0).name, TextValue::NotRecorded(reason) if reason.as_str() == NO_IDENTITIES);
    if !unread {
        return None;
    }
    let asked = Arc::new(AtomicBool::new(false));
    let marked = Arc::clone(&asked);
    Some((
        Identities::later(move || {
            marked.store(true, Ordering::Release);
            Identities::unavailable(NO_IDENTITIES)
        }),
        asked,
    ))
}

pub struct Opened {
    pub reading: Reading,
    pub revision: recording_format::Revision,
    pub damage: Option<Warning>,
    pub branch: u64,
    pub span: timeline::Span,
    pub stale_groups: std::collections::BTreeSet<String>,
}

pub fn damage_warning(recorded: &Recorded) -> Option<Warning> {
    (!recorded.warnings.is_empty()).then(|| Warning::new("recording.damaged", recorded.warnings.join(" ")))
}

impl Opened {
    pub fn needs_refresh(&self, instance: &Instance) -> bool {
        if self.stale_groups.is_empty() {
            return false;
        }
        needs_group(&self.stale_groups, instance)
    }
}

fn required_groups(instance: &Instance) -> std::collections::BTreeSet<String> {
    let mut groups = std::collections::BTreeSet::new();
    let needs_own = match instance.descriptor.shape {
        dataset::Shape::History | dataset::Shape::Log => recorder_forms::decl::written_of(instance.name()).is_some(),
        dataset::Shape::Table | dataset::Shape::Series => crate::details::reading::registered(instance.name())
            .is_some_and(|registration| matches!(back::route(registration), Route::Form(_))),
    };
    if needs_own && let Some(group) = recorder_forms::cache::group_for_instance(instance) {
        groups.insert(group);
    }
    let uses_names = instance.descriptor.shape == dataset::Shape::Series
        || instance.descriptor.columns.iter().any(|column| column.key == views::series::SLOT);
    if uses_names {
        groups.extend(recorder_forms::cache::groups_for_dataset(super::names_for(instance.descriptor).name));
    }
    groups
}

fn needs_group(stale: &std::collections::BTreeSet<String>, instance: &Instance) -> bool {
    required_groups(instance).iter().any(|group| stale.contains(group))
}

pub const NO_JOIN: &str = "the recording offers no such history choice";

pub fn chosen(runs: &[Run], joins: &BTreeMap<u64, u64>) -> Result<Choices, String> {
    let mut choices = Choices::default();
    for (&child, &parent) in joins {
        let cannot = || format!("{NO_JOIN}: {child}:{parent}");
        let (Ok(child), Ok(parent)) = (u32::try_from(child), u32::try_from(parent)) else { return Err(cannot()) };
        let run = runs.iter().find(|run| run.id == RunId(child)).ok_or_else(cannot)?;
        let candidate = run.candidates.iter().chain(run.parent.iter()).find(|candidate| candidate.run == RunId(parent)).ok_or_else(cannot)?;
        choices.parents.insert(run.id, Some(Candidate { evidence: Evidence::Chosen, ..*candidate }));
    }
    Ok(choices)
}

pub fn main_of(runs: &[Run], lines: &[(u64, Line)]) -> Option<u64> {
    let latest = runs.iter().filter(|run| run.last >= run.first).map(|run| run.id).max();
    lines.iter().find(|(_, line)| line.stretches.iter().any(|stretch| Some(stretch.run) == latest)).or(lines.first()).map(|(id, _)| *id)
}

pub fn lines(reader: &recording::Reader, choices: &Choices) -> Result<Vec<(u64, Line)>, String> {
    let mut out = Vec::new();
    for branch in reader.branches().tips(choices) {
        let line = reader.line(branch.id, choices).map_err(|refused| refused.to_string())?;
        if !line.stretches.is_empty() {
            out.push((branch.id, line));
        }
    }
    Ok(out)
}

pub fn open(path: &Path, branch: Option<u64>, joins: &BTreeMap<u64, u64>, show_hidden: bool) -> Result<Opened, Unread> {
    open_for(path, branch, joins, show_hidden, None, &OpenControl::default(), &|| {})
}

fn history(reader: &recording::Reader, branch: Option<u64>, joins: &BTreeMap<u64, u64>) -> Result<(u64, Line, timeline::Span), Unread> {
    let runs = &reader.branches().runs;
    let choices = chosen(runs, joins).map_err(|why| Unread { cause: Cause::NoJoin, why })?;
    let lines = lines(reader, &choices)?;
    let number = match branch {
        Some(number) => number,
        None => main_of(runs, &lines).ok_or("the recording holds no recorded hour")?,
    };
    let line = lines.into_iter().find(|(id, _)| *id == number).map(|(_, line)| line).ok_or_else(|| Unread { cause: Cause::NoSuchBranch, why: NO_SUCH_BRANCH.to_owned() })?;
    let span = match (line.stretches.first(), line.stretches.last()) {
        (Some(first), Some(last)) => timeline::Span::new(first.first, last.last),
        _ => None,
    };
    Ok((number, line, span.ok_or("the branch holds no recorded hour")?))
}

pub fn open_for(path: &Path, branch: Option<u64>, joins: &BTreeMap<u64, u64>, show_hidden: bool, request: Option<(&Instance, [i32; 2])>, control: &OpenControl, on_waiting: &dyn Fn()) -> Result<Opened, Unread> {
    use replay::campaign::recorded::{Refreshed, Threads, Views};
    let immediate = Recorded::open_path_immediate_in(path, Threads::Global, control.cache_root.as_deref()).map_err(Unread::opening)?;
    let (mut number, mut line, mut span) = history(immediate.reader(), branch, joins)?;
    let stale_before = recorder_forms::local_cache::missing_groups(immediate.reader());
    let should_refresh = matches!(immediate.views, Views::Stale { .. } | Views::Updating)
        && request.is_none_or(|(inst, [from, to])| from >= span.first() && to <= span.last() && needs_group(&stale_before, inst));
    let recorded = if should_refresh {
        let mut narrow_control = control.clone();
        if narrow_control.wanted_groups.is_none()
            && let Some((inst, _)) = request
        {
            let wanted = required_groups(inst);
            if !wanted.is_empty() {
                narrow_control.wanted_groups = Some(wanted);
            }
        }
        drop(immediate);
        let current = match Recorded::refresh_in_background(path, Threads::Global, &narrow_control, on_waiting).map_err(Unread::opening)? {
            Refreshed::Updated { recorded, .. } => *recorded,
            Refreshed::Kept(_) => Recorded::open_path_immediate_in(path, Threads::Global, control.cache_root.as_deref()).map_err(Unread::opening)?,
        };
        (number, line, span) = history(current.reader(), branch, joins)?;
        current
    } else {
        immediate
    };
    let stale_groups = recorder_forms::local_cache::missing_groups(recorded.reader());
    let reader = recorded.reader();
    let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
    let mut facts = dashboard_base::products::equipment_icon::recorded_pictures(dashboard_engine::facts::of(reader, &line, Some(&recorded.identity), withheld.as_deref(), Arc::new(recording_facts::commands::Records { sessions: recorded.sessions.clone(), branches: recorded.branches.clone(), controls: recorded.controls.clone() })));
    facts.show_hidden = show_hidden;
    let identities_asked = watched(&facts.identities).map(|(identities, asked)| {
        facts.identities = Arc::new(identities);
        asked
    });
    let on = Arc::new(OnReader::new(reader.clone(), line, facts));
    let live = Live::on_reader(on, crate::details::reading::registered, catalogue::recorded_series);
    Ok(Opened { reading: Reading { live, identities_asked, cancel: None }, revision: recorded.revision(), damage: damage_warning(&recorded), branch: number, span, stale_groups })
}

#[cfg(test)]
mod required_group_tests {
    use super::required_groups;

    fn inst(name: &str) -> dataset::Instance {
        let reg = crate::details::reading::registered(name).unwrap_or_else(|| panic!("unknown dataset {name}"));
        let d = reg.descriptor();
        d.instance(d.defaults())
    }

    #[test]
    fn required_groups_covers_stream_histories_logs_and_named_series() {
        let pacts = required_groups(&inst("diplomacy.pacts"));
        assert!(pacts.contains("diplomacy.pacts"), "stream history must require its span form: {pacts:?}");

        let peace = required_groups(&inst("diplomacy.peace-log"));
        assert!(peace.contains("diplomacy.peace-log"), "stream log must require its log form: {peace:?}");

        let div_log = required_groups(&inst("land.division-log"));
        assert!(div_log.contains("land.division-log"), "counts log must require its counts form: {div_log:?}");

        let factions = required_groups(&inst(dataset::factions::STRENGTH));
        assert!(factions.contains(dataset::factions::FACTION_NAMES.name), "faction strength requires faction names: {factions:?}");

        let produced = required_groups(&inst("production.produced"));
        assert!(produced.iter().any(|g| g.starts_with("production.produced")), "form dataset requires its form: {produced:?}");

        let raw = required_groups(&inst(dataset::holders::HOLDERS.name));
        assert!(raw.is_empty(), "raw table dataset needs no derived form: {raw:?}");
    }
}

#[cfg(test)]
#[path = "data_reader_tests.rs"]
mod tests;
