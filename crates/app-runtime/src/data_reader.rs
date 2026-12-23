use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use content_reader_layers::content::facts::Pack;
use content_reader_layers::{install_dirs, with_install_dirs, without_install_dirs};
use dashboard_base::products::equipment_icon::{NOT_MOUNTED, recorded_pictures};
use dashboard_engine::given::{self, cell_reason, not_given};
use dashboard_engine::{Content, Found, Live, OnReader, Request};
use dataset::chart_read;
use dataset::level::Held;
use dataset::stream::Kind;
use dataset::definitions::{Definitions, VariantIconQuery};
use dataset::{Facts, Instance, State};
use recorder_forms::back::{self, Route};
use recording::{Candidate, Choices, Evidence, Line, Run, RunId};
use recording_facts::session::NO_IDENTITIES;
use recorder_forms::recorded::{OpenControl, Viewed};
use replay::campaign::recorded::Recorded;
use views::{Base, Gain, Scope};
use widget_core::model::Cell;

use app_agent::{Failure, Warning};

use super::Reads;

pub(crate) const NO_SUCH_BRANCH: &str = "the recording holds no such branch";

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

pub struct Reading {
    live: Live,
    carried: Option<Arc<Pack>>,
    read_from: Vec<Arc<Definitions>>,
    pub(crate) cancel: Option<Arc<AtomicBool>>,
}

fn alone<T>(carried: bool, work: impl FnOnce() -> T) -> T {
    if carried { without_install_dirs(work) } else { work() }
}

fn asking_the_installation(facts: Facts, installed: Facts) -> Facts {
    let (game, user) = install_dirs();
    let (own, art) = (Arc::clone(&facts.definitions), installed.definitions);
    let (chosen, held, warmed, mounted) = (Arc::clone(&own), Arc::clone(&own), Arc::clone(&own), Arc::clone(&art));
    let choose = move |query: &VariantIconQuery| match chosen.variant_icon(query) {
        Err(why) if why.contains(NOT_MOUNTED) => with_install_dirs(game.clone(), user.clone(), || mounted.variant_icon(query)),
        found => found,
    };
    let release = move || {
        own.release_caches();
        art.release_caches();
    };
    let definitions = facts.definitions.choosing_pictures_with_release_and_warm(Arc::new(choose), Arc::new(move || held.has_caches()), Arc::new(release), Arc::new(move || warmed.warm_pictures()));
    Facts { definitions: Arc::new(definitions), ..facts }
}

fn in_cells<'c>(cells: impl IntoIterator<Item = &'c Cell>) -> Option<&'static str> {
    cells.into_iter().find_map(|cell| cell_reason(cell).and_then(not_read_yet))
}

fn in_state(state: &State) -> Option<&'static str> {
    let population = &state.population;
    let mut notes = state.missing.as_deref().into_iter().chain(population.refused.iter().chain(&population.breakdown).map(|reason| reason.as_str()));
    notes.find_map(not_read_yet).or_else(|| state.table.rows().iter().find_map(|row| in_cells(&row.cells)))
}

fn in_found(found: &Found) -> Option<&'static str> {
    match found {
        Found::Reading { content: Content::Table(state), .. } => in_state(state),
        Found::Reading { content: Content::Window(slice), .. } => match &slice.window.base {
            Base::Log(page) => page.rows.iter().find_map(|row| {
                let occurrence = &row.occurrence;
                in_cells(&occurrence.cells).or_else(|| occurrence.children.iter().find_map(|child| in_cells(&child.cells)))
            }),
            Base::Series(_) | Base::History { .. } => None,
        },
        Found::Nothing | Found::Outside | Found::Gap(_) | Found::Failed(_) | Found::NotOverTime(_) | Found::NotShown(_) | Found::NotUpToDate(_) => None,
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
    pub(crate) fn watch(&self) {
        self.read_from.iter().for_each(|definitions| definitions.watch());
    }

    pub(crate) fn is_as_read(&self) -> bool {
        self.read_from.iter().all(|definitions| definitions.is_as_read())
    }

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
        let found = alone(self.carried.is_some(), || self.found(instance, request)).unwrap_or_else(|| Found::Failed(format!("{instance} was not answered at hour {}", request.hour)));
        match in_found(&found) {
            Some(why) => Found::Failed(not_given(instance, why)),
            None => found,
        }
    }

    fn shown(&self, instance: &Instance, state: &State) -> Result<(), Failure> {
        in_state(state).map_or(Ok(()), |why| Err(Failure::failed("facts.notGiven", not_given(instance, why))))
    }
}

pub struct Opened {
    pub(crate) incomplete: bool,
    pub reading: Reading,
    pub revision: recording_format::Revision,
    pub damage: Option<Warning>,
    pub branch: u64,
    pub span: timeline::Span,
    pub stale_groups: std::collections::BTreeSet<String>,
}

pub(crate) fn damage_warning(recorded: &Recorded) -> Option<Warning> {
    (!recorded.warnings.is_empty()).then(|| Warning::new("recording.damaged", recorded.warnings.join(" ")))
}

impl Opened {
    pub(crate) fn needs_refresh(&self, instance: &Instance) -> bool {
        if self.stale_groups.is_empty() {
            return false;
        }
        needs_group(&self.stale_groups, instance)
    }
}

fn required_groups(instance: &Instance) -> std::collections::BTreeSet<String> {
    let mut groups = std::collections::BTreeSet::new();
    let needs_own = match instance.descriptor.shape {
        dataset::Shape::History | dataset::Shape::Log => true,
        dataset::Shape::Table | dataset::Shape::Countries(_) | dataset::Shape::Series => crate::details::reading::registered(instance.name())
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

pub struct Asked<'a> {
    pub instance: &'a Instance,
    pub hours: [i32; 2],
    pub show_hidden: bool,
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

pub fn open(path: &Path, branch: Option<u64>, joins: &BTreeMap<u64, u64>, asked: &Asked<'_>, control: &OpenControl, on_waiting: &dyn Fn()) -> Result<Opened, Unread> {
    use recorder_forms::recorded::{Refreshed, Views, open_immediate};
    use replay::campaign::recorded::Threads;
    let Viewed { recorded: immediate, views, .. } = open_immediate(path, Threads::Global, control.cache_root.as_deref()).map_err(Unread::opening)?;
    let (mut number, mut line, mut span) = history(immediate.reader(), branch, joins)?;
    let stale_before = recorder_forms::local_cache::missing_groups(immediate.reader());
    let should_refresh = matches!(views, Views::Stale { .. } | Views::Updating)
        && asked.hours[0] >= span.first()
        && asked.hours[1] <= span.last()
        && needs_group(&stale_before, asked.instance);
    let (recorded, lacking, stale_groups) = if should_refresh {
        let mut narrow_control = control.clone();
        if narrow_control.wanted_groups.is_none() {
            let wanted = required_groups(asked.instance);
            if !wanted.is_empty() {
                narrow_control.wanted_groups = Some(wanted);
            }
        }
        drop(immediate);
        let Viewed { recorded: current, lacking, .. } = match recorder_forms::recorded::refresh(path, Threads::Global, &narrow_control, on_waiting, None).map_err(Unread::opening)? {
            Refreshed::Updated { viewed, .. } => *viewed,
            Refreshed::Kept(_) => open_immediate(path, Threads::Global, control.cache_root.as_deref()).map_err(Unread::opening)?,
        };
        (number, line, span) = history(current.reader(), branch, joins)?;
        let stale = recorder_forms::local_cache::missing_groups(current.reader());
        (current, lacking, stale)
    } else {
        (immediate, None, stale_before)
    };
    let reader = recorded.reader();
    let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
    let carried = recording_facts::session_pack(reader).ok().filter(|pack| !pack.is_install_backed());
    let records = Arc::new(recording_facts::commands::Records { sessions: recorded.sessions.clone(), branches: recorded.branches.clone(), controls: recorded.controls.clone() });
    let read = || recorded_pictures(dashboard_engine::facts::of(reader, &line, Some(&recorded.identity), withheld.as_deref(), Arc::clone(&records)));
    let mut facts = alone(carried.is_some(), read);
    let mut read_from = vec![Arc::clone(&facts.definitions)];
    if carried.is_some() {
        let installed = read();
        read_from.push(Arc::clone(&installed.definitions));
        facts = asking_the_installation(facts, installed);
    }
    facts.show_hidden = asked.show_hidden;
    let forms_dir = recorded.reader().primary_file().map(|p| match control.cache_root.as_deref() {
        Some(root) => recorder_forms::local_cache::recording_dir_in(root, p.recording_file(), lacking.as_ref()),
        None => recorder_forms::local_cache::recording_dir(p.recording_file(), lacking.as_ref()),
    });
    let on = Arc::new(OnReader::new(reader.clone(), line, facts).keeping_rows_in(forms_dir));
    let live = Live::on_reader(on, crate::details::reading::registered, catalogue::recorded_series);
    Ok(Opened { incomplete: lacking.is_some(), reading: Reading { live, carried, read_from, cancel: None }, revision: recorded.revision(), damage: damage_warning(&recorded), branch: number, span, stale_groups })
}
