use std::collections::BTreeMap;
use std::sync::Arc;

use crate::source::{Parent, RunInfo};
use crate::{BranchId, Frontier, Gap, Hour, Join, Line, Place, Refused, RunId, Stretch};

pub(crate) const JOIN_GAP: &str = recording_line::GAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Evidence {
    Process,
    Only,
    Counters,
    Unrecorded,
    Unconfirmed,
    Chosen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub run: RunId,
    pub hour: Hour,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: RunId,
    pub first: Hour,
    pub last: Hour,
    pub live: bool,
    pub loaded: Option<Hour>,
    pub parent: Option<Candidate>,
    pub carried: bool,
    pub candidates: Vec<Candidate>,
    pub spool_branch: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Branch {
    pub id: BranchId,
    pub tip: RunId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branches {
    pub runs: Vec<Run>,
    pub branches: Vec<Branch>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    pub parents: BTreeMap<RunId, Option<Candidate>>,
}

fn candidate(parent: &Parent) -> Candidate {
    Candidate { run: parent.run, hour: parent.hour, evidence: parent.evidence }
}

impl Branches {
    pub(crate) fn of(runs: &[RunInfo]) -> Self {
        let summaries: Vec<Run> = runs
            .iter()
            .map(|run| Run {
                id: run.id,
                first: run.first,
                last: run.last,
                live: run.live,
                loaded: run.loaded,
                parent: run.parent.as_ref().map(candidate),
                carried: run.parent.as_ref().is_some_and(|parent| parent.carried),
                candidates: run.candidates.iter().map(candidate).collect(),
                spool_branch: run.spool_branch,
            })
            .collect();
        let branches = tips(&summaries, &Choices::default());
        Self { runs: summaries, branches }
    }

    pub fn tips(&self, choices: &Choices) -> Vec<Branch> {
        if choices.parents.is_empty() {
            return self.branches.clone();
        }
        tips(&self.runs, choices)
    }
}

fn tips(runs: &[Run], choices: &Choices) -> Vec<Branch> {
    let continued: std::collections::HashSet<RunId> = runs
        .iter()
        .filter_map(|run| choices.parents.get(&run.id).copied().unwrap_or(run.parent))
        .filter(|parent| runs.binary_search_by_key(&parent.run, |run| run.id).is_ok_and(|at| parent.hour > runs[at].last))
        .map(|parent| parent.run)
        .collect();
    runs.iter().filter(|run| !continued.contains(&run.id)).map(|run| Branch { id: BranchId::from(run.id.0), tip: run.id }).collect()
}

#[derive(Clone, Debug)]
pub struct Resolved {
    pub line: Line,
    pub branch: BranchId,
    pub gaps: Vec<Gap>,
    pub live: bool,
}

fn find(runs: &[RunInfo], id: RunId) -> Option<&RunInfo> {
    runs.binary_search_by_key(&id, |run| run.id).ok().map(|at| &runs[at])
}

pub(crate) fn resolve(runs: &[RunInfo], branch: BranchId, choices: &Choices) -> Result<Resolved, Refused> {
    let tip = u32::try_from(branch).map(RunId).map_err(|_| Refused::new("no such branch", format!("branch {branch} names no session of this recording")))?;
    let tip_run = find(runs, tip).ok_or_else(|| Refused::new("no such branch", format!("branch {branch} names no session of this recording")))?;
    let mut chain: Vec<(&RunInfo, Hour, Option<Join>)> = Vec::new();
    let mut run = tip_run;
    let mut cut = tip_run.last;
    loop {
        if chain.iter().any(|(held, ..)| held.id == run.id) {
            return Err(Refused::new("a session's parent loops", format!("session {} is its own ancestor on branch {branch}", run.id.0)));
        }
        let inferred = run.parent.as_ref().map(candidate);
        let chosen = choices.parents.get(&run.id).copied();
        let parent = chosen.unwrap_or(inferred);
        let join = match parent {
            Some(parent) => {
                let carried = run.parent.as_ref().is_some_and(|held| held.carried && held.run == parent.run && held.hour == parent.hour);
                let rereads = run.parent.iter().chain(&run.candidates).any(|held| held.rereads && held.run == parent.run && held.hour == parent.hour);
                Some(Join { hour: parent.hour, parent: parent.run, child: run.id, carried, rereads })
            }
            None => None,
        };
        chain.push((run, cut, join));
        let Some(join) = join else { break };
        run = find(runs, join.parent).ok_or_else(|| Refused::new("no such session", format!("session {} names parent {}, which this recording does not hold", run.id.0, join.parent.0)))?;
        cut = run.last.min(join.last_of_parent());
    }
    chain.reverse();
    let mut stretches: Vec<Stretch> = Vec::new();
    let mut gaps: Vec<Gap> = Vec::new();
    let mut joins: Vec<Join> = Vec::new();
    let mut pending: Option<Arc<str>> = None;
    for (run, cut, join) in &chain {
        if let Some(join) = join {
            joins.push(*join);
            pending = Some(Arc::from(JOIN_GAP));
        }
        let from = join.filter(|join| join.rereads).map_or(run.first, |join| run.first.max(join.first_of_child()));
        let held = stretches.len();
        for segment in &run.segments {
            let first = segment.first.max(from);
            let last = segment.last.min(*cut);
            if first > last {
                continue;
            }
            if let Some(previous) = stretches.last() {
                if first > previous.last + 1 {
                    let reason = pending.take().unwrap_or_else(|| Arc::from(JOIN_GAP));
                    gaps.push(Gap { first: previous.last + 1, last: first - 1, reason });
                } else if first <= previous.last {
                    continue;
                }
            }
            pending = segment.gap_after.clone();
            stretches.push(Stretch { run: run.id, first, last });
        }
        if let Some(join) = join.filter(|join| join.rereads && stretches.len() == held && run.first == join.hour)
            && stretches.last().is_some_and(|parent| parent.run == join.parent && parent.last == join.hour)
        {
            stretches.push(Stretch { run: run.id, first: join.first_of_child(), last: join.hour });
        }
    }
    let gaps = fill_gaps(&stretches, gaps);
    let tuples: Vec<(u32, i32, i32)> = stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect();
    let id = recording_line::line_of(branch, tip.0, &tuples);
    Ok(Resolved { line: Line { id, stretches: stretches.into(), joins: joins.into() }, branch, gaps, live: tip_run.live })
}

fn fill_gaps(stretches: &[Stretch], held: Vec<Gap>) -> Vec<Gap> {
    stretches
        .windows(2)
        .map(|pair| {
            let (first, last) = (pair[0].last + 1, pair[1].first - 1);
            held.iter().find(|gap| gap.first == first && gap.last == last).cloned().unwrap_or_else(|| Gap { first, last, reason: Arc::from(JOIN_GAP) })
        })
        .collect()
}

impl Resolved {
    pub fn place(&self, runs: &[RunInfo], hour: Hour) -> Place {
        let stretches = &self.line.stretches;
        let (Some(head), Some(tail)) = (stretches.first(), stretches.last()) else {
            return Place::Outside { first: hour, last: hour - 1 };
        };
        if hour < head.first {
            return Place::Outside { first: head.first, last: tail.last };
        }
        if hour > tail.last {
            return if self.live { Place::Beyond { through: tail.last } } else { Place::Outside { first: head.first, last: tail.last } };
        }
        let at = stretches.partition_point(|stretch| stretch.last < hour);
        let stretch = stretches[at];
        if stretch.first <= hour {
            let opened = find(runs, stretch.run).map_or(stretch.first, |run| run.first);
            return Place::Recorded { run: stretch.run.0, ordinal: u32::try_from(i64::from(hour) - i64::from(opened)).unwrap_or(u32::MAX) };
        }
        Place::Gap(self.gaps.get(at.wrapping_sub(1)).cloned().unwrap_or_else(|| Gap { first: stretches[at - 1].last + 1, last: stretch.first - 1, reason: Arc::from(JOIN_GAP) }))
    }

    pub fn stretch_at(&self, hour: Hour) -> Option<(usize, Stretch)> {
        let stretches = &self.line.stretches;
        let at = stretches.partition_point(|stretch| stretch.last < hour);
        stretches.get(at).filter(|stretch| stretch.first <= hour).map(|stretch| (at, *stretch))
    }

    pub fn frontier(&self) -> Frontier {
        Frontier { through: self.line.stretches.last().map_or(Hour::MIN, |stretch| stretch.last), live: self.live }
    }
}
