use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dashboard_engine::{Content, Found, Live, OnReader, Request};
use dataset::chart_read;
use dataset::level::Held;
use dataset::stream::Kind;
use dataset::{CellKind, Descriptor, Identities, Instance, State};
use recorder_forms::back::{self, Route};
use recording::{Candidate, Choices, Evidence, Run, RunId};
use recording_facts::session::NO_IDENTITIES;
use replay::campaign::recorded::Recorded;
use views::{Base, Gain, Scope};
use widget_core::model::Cell;
use widget_core::{TextValue, Value};

use super::{Reads, Refused};

pub const NO_NUMBER: &str = "names no history number, so this command cannot name it";
pub const NOT_GIVEN: &str = "is not given by this recording format yet";
pub const NO_SUCH_BRANCH: &str = "the recording holds no such branch";

const NOT_READ_YET: [&str; 6] = [
    NO_IDENTITIES,
    recording_facts::session::NO_TENURES,
    recording_facts::session::NO_COMMANDS,
    recording_facts::definitions::NO_DEFINITIONS,
    recording_facts::definitions::NO_TECHNOLOGY_NAMES,
    recording_facts::definitions::NO_IDEA_NAMES,
];

fn not_read_yet(text: &str) -> Option<&'static str> {
    NOT_READ_YET.into_iter().find(|why| text.contains(why))
}

fn cell_reason(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Value(Value::Partial { reason, .. } | Value::NotRecorded(reason) | Value::NotApplicable(reason) | Value::Pending(reason))
        | Cell::Text(TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason)) => Some(reason.as_str()),
        _ => None,
    }
}

fn kind_of(descriptor: &Descriptor, key: &str) -> Option<CellKind> {
    descriptor.columns.iter().find(|column| column.key == key || (column.family && key.starts_with(column.key))).map(|column| column.kind)
}

pub fn is_new(path: &Path) -> bool {
    let mut header = [0; recording_format::header::HEADER_BYTES];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut header)).is_ok() && recording_format::header::check(&header).is_ok()
}

pub struct Reading {
    live: Live,
    identities_asked: Option<Arc<AtomicBool>>,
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
            Found::Nothing | Found::Outside | Found::Gap(_) | Found::Failed(_) | Found::NotOverTime(_) | Found::NotShown(_) | Found::Damaged { .. } => None,
        }
    }
}

fn not_given(instance: &Instance, why: &str) -> String {
    format!("{instance} {NOT_GIVEN}: {why}")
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
        let found = self.found(instance, request).unwrap_or_else(|| Found::Failed(format!("{instance} was not answered at hour {}", request.hour)));
        match self.in_found(instance.descriptor, &found) {
            Some(why) => Found::Failed(not_given(instance, why)),
            None => found,
        }
    }

    fn shown(&self, instance: &Instance, state: &State) -> Result<(), Refused> {
        self.in_state(instance.descriptor, state).map_or(Ok(()), |why| Err(Refused::failed(not_given(instance, why))))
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
    pub branch: u64,
    pub span: timeline::Span,
}

pub fn open(path: &Path, branch: Option<u64>, joins: &BTreeMap<u64, u64>) -> Result<Opened, String> {
    let recorded = Recorded::open_path(path).map_err(|error| error.to_string())?;
    let reader = recorded.reader();
    let runs = &reader.branches().runs;
    let choices = chosen(runs, joins);
    let histories = Histories::of(runs, &choices);
    let (number, tip) = match branch {
        Some(number) => (number, histories.tip_of(number)?),
        None => histories.main()?,
    };
    let line = reader.line(u64::from(tip.0), &choices).map_err(|refused| refused.to_string())?;
    let span = match (line.stretches.first(), line.stretches.last()) {
        (Some(first), Some(last)) => timeline::Span::new(first.first, last.last),
        _ => None,
    };
    let span = span.ok_or("the branch holds no recorded hour")?;
    let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
    let mut facts = dashboard_base::products::equipment_icon::recorded_pictures(dashboard_engine::facts::of(reader, &line, Some(&recorded.identity), withheld.as_deref(), Arc::new(recording_facts::commands::Records { sessions: recorded.sessions.clone(), branches: recorded.branches.clone(), controls: recorded.controls.clone() })));
    let identities_asked = watched(&facts.identities).map(|(identities, asked)| {
        facts.identities = Arc::new(identities);
        asked
    });
    let on = Arc::new(OnReader::new(reader.clone(), line, facts));
    let live = Live::on_reader(on, catalogue::dataset, catalogue::recorded_series);
    Ok(Opened { reading: Reading { live, identities_asked }, branch: number, span })
}

fn first_of(runs: &[Run], spool: u64) -> Option<&Run> {
    runs.iter().filter(|run| run.spool_branch == Some(spool)).min_by_key(|run| run.id)
}

fn chosen(runs: &[Run], joins: &BTreeMap<u64, u64>) -> Choices {
    let mut choices = Choices::default();
    for (&segment, &parent) in joins {
        let Some(child) = first_of(runs, segment) else { continue };
        let named = |candidate: &&Candidate| runs.iter().any(|run| run.id == candidate.run && run.spool_branch == Some(parent));
        if let Some(candidate) = child.candidates.iter().chain(child.parent.iter()).find(named) {
            choices.parents.insert(child.id, Some(Candidate { evidence: Evidence::Chosen, ..*candidate }));
        }
    }
    choices
}

struct Histories<'a> {
    recorded: Vec<&'a Run>,
    choices: &'a Choices,
}

impl<'a> Histories<'a> {
    fn of(runs: &'a [Run], choices: &'a Choices) -> Self {
        let mut recorded: Vec<&Run> = runs.iter().filter(|run| run.first <= run.last).collect();
        recorded.sort_by_key(|run| (run.spool_branch, run.id));
        Self { recorded, choices }
    }

    fn parent(&self, run: &Run) -> Option<RunId> {
        match self.choices.parents.get(&run.id) {
            Some(chosen) => chosen.map(|candidate| candidate.run),
            None => run.parent.map(|candidate| candidate.run),
        }
    }

    fn run(&self, id: RunId) -> Option<&'a Run> {
        self.recorded.iter().copied().find(|run| run.id == id)
    }

    fn continued_by(&self, run: &Run) -> Option<&'a Run> {
        self.recorded.iter().copied().find(|child| self.parent(child) == Some(run.id) && run.last < child.first)
    }

    fn continues(&self, run: &Run) -> Option<&'a Run> {
        let parent = self.run(self.parent(run)?)?;
        self.continued_by(parent).filter(|child| child.id == run.id).map(|_| parent)
    }

    fn start(&self, mut run: &'a Run) -> &'a Run {
        while let Some(parent) = self.continues(run) {
            run = parent;
        }
        run
    }

    fn tip(&self, mut run: &'a Run) -> RunId {
        while let Some(child) = self.continued_by(run) {
            run = child;
        }
        run.id
    }

    fn tip_of(&self, number: u64) -> Result<RunId, &'static str> {
        self.recorded.iter().copied().find(|run| run.spool_branch == Some(number) && self.continues(run).is_none()).map(|run| self.tip(run)).ok_or(NO_SUCH_BRANCH)
    }


    fn main(&self) -> Result<(u64, RunId), String> {
        let last = self.recorded.last().copied().ok_or("the recording holds no recorded hour")?;
        let start = self.start(last);
        let number = start.spool_branch.ok_or_else(|| format!("Its main history (session {}) {NO_NUMBER}", start.id.0))?;
        Ok((number, self.tip(start)))
    }
}

#[cfg(test)]
#[path = "data_reader_tests.rs"]
mod tests;
