use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

use dashboard_engine::{Live, OnReader};
use recording::{Candidate, Choices, Evidence, Run, RunId};
use replay::campaign::recorded::Recorded;

pub const NO_NUMBER: &str = "names no history number, so this command cannot name it";

pub fn is_new(path: &Path) -> bool {
    let mut header = [0; recording_format::header::HEADER_BYTES];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut header)).is_ok() && recording_format::header::check(&header).is_ok()
}

pub struct Opened {
    pub live: Live,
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
        Some(number) => (number, histories.tip_of(number).ok_or_else(|| histories.unheld(number))?),
        None => histories.main()?,
    };
    let line = reader.line(u64::from(tip.0), &choices).map_err(|refused| refused.to_string())?;
    let span = match (line.stretches.first(), line.stretches.last()) {
        (Some(first), Some(last)) => timeline::Span::new(first.first, last.last),
        _ => None,
    };
    let span = span.ok_or("the branch holds no recorded hour")?;
    let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
    let facts = dashboard_engine::facts::of(reader, &line, Some(&recorded.identity), withheld.as_deref());
    let on = Arc::new(OnReader::new(reader.clone(), line, facts));
    Ok(Opened { live: Live::on_reader(on, catalogue::dataset, catalogue::recorded_series), branch: number, span })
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

    fn tip_of(&self, number: u64) -> Option<RunId> {
        self.recorded.iter().copied().find(|run| run.spool_branch == Some(number) && self.continues(run).is_none()).map(|run| self.tip(run))
    }

    fn unheld(&self, number: u64) -> String {
        if self.recorded.iter().any(|run| run.spool_branch == Some(number)) { format!("The recording holds no history {number}") } else { "the recording holds no such branch".to_owned() }
    }

    fn main(&self) -> Result<(u64, RunId), String> {
        let last = self.recorded.last().copied().ok_or("the recording holds no recorded hour")?;
        let start = self.start(last);
        let number = start.spool_branch.ok_or_else(|| format!("Its main history (session {}) {NO_NUMBER}", start.id.0))?;
        Ok((number, self.tip(start)))
    }
}
