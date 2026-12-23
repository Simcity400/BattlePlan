
use std::io;

use replay_data::codec::{Decoder, invalid_static as invalid, put_string};
use replay_data::{BranchId, Hour, SessionId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parentage {
    Probable { branch: BranchId, hour: Hour },
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchReason {
    SessionStart,
    LoadSignal,
    HourDiscontinuity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchStart {
    pub id: BranchId,
    pub session: SessionId,
    pub loaded_hour: Option<Hour>,
    pub first_hour: Hour,
    pub parent: Parentage,
    pub reason: BranchReason,
}

impl BranchStart {
    pub fn encoded_bytes(&self) -> usize {
        size_of::<BranchId>()
            + size_of::<SessionId>()
            + size_of::<u8>()
            + usize::from(self.loaded_hour.is_some()) * size_of::<Hour>()
            + size_of::<Hour>()
            + size_of::<u8>()
            + match self.parent {
                Parentage::Unknown => 0,
                Parentage::Probable { .. } => size_of::<BranchId>() + size_of::<Hour>(),
            }
            + size_of::<u8>()
    }

    pub fn validate(&self) -> io::Result<()> {
        if let Parentage::Probable { branch, hour } = self.parent {
            if branch == self.id {
                return Err(invalid("a branch cannot be its own parent"));
            }
            if Some(hour) != self.loaded_hour {
                return Err(invalid("parent hour differs from loaded hour"));
            }
        }
        Ok(())
    }

    pub fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.validate()?;
        engine_allocation::reserve(out, self.encoded_bytes())?;
        out.extend_from_slice(&self.id.to_le_bytes());
        out.extend_from_slice(&self.session.to_le_bytes());
        match self.loaded_hour {
            None => out.push(0),
            Some(hour) => {
                out.push(1);
                out.extend_from_slice(&hour.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.first_hour.to_le_bytes());
        match self.parent {
            Parentage::Unknown => out.push(0),
            Parentage::Probable { branch, hour } => {
                out.push(1);
                out.extend_from_slice(&branch.to_le_bytes());
                out.extend_from_slice(&hour.to_le_bytes());
            }
        }
        out.push(match self.reason {
            BranchReason::SessionStart => 0,
            BranchReason::LoadSignal => 1,
            BranchReason::HourDiscontinuity => 2,
        });
        Ok(())
    }

    pub fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let id = input.u64()?;
        let session = input.u64()?;
        let loaded_hour = match input.u8()? {
            0 => None,
            1 => Some(input.i32()?),
            _ => return Err(invalid("invalid loaded-hour option tag")),
        };
        let first_hour = input.i32()?;
        let parent = match input.u8()? {
            0 => Parentage::Unknown,
            1 => Parentage::Probable {
                branch: input.u64()?,
                hour: input.i32()?,
            },
            _ => return Err(invalid("invalid parentage tag")),
        };
        let reason = match input.u8()? {
            0 => BranchReason::SessionStart,
            1 => BranchReason::LoadSignal,
            2 => BranchReason::HourDiscontinuity,
            _ => return Err(invalid("invalid branch reason tag")),
        };
        let start = Self {
            id,
            session,
            loaded_hour,
            first_hour,
            parent,
            reason,
        };
        start.validate()?;
        Ok(start)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub branch: BranchId,
    pub first_hour: Hour,
    pub last_hour: Hour,
    pub reason: String,
}

impl Gap {
    pub fn encoded_bytes(&self) -> io::Result<usize> {
        engine_allocation::add(
            size_of::<BranchId>() + 2 * size_of::<Hour>() + size_of::<u32>(),
            self.reason.len(),
        )
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            branch: self.branch,
            first_hour: self.first_hour,
            last_hour: self.last_hour,
            reason: engine_allocation::string(&self.reason)?,
        })
    }

    pub fn validate(&self) -> io::Result<()> {
        if self.first_hour > self.last_hour {
            return Err(invalid("gap hour range is reversed"));
        }
        if self.reason.trim().is_empty() {
            return Err(invalid("gap must have a reason"));
        }
        Ok(())
    }

    pub fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.validate()?;
        engine_allocation::reserve(out, self.encoded_bytes()?)?;
        out.extend_from_slice(&self.branch.to_le_bytes());
        out.extend_from_slice(&self.first_hour.to_le_bytes());
        out.extend_from_slice(&self.last_hour.to_le_bytes());
        put_string(out, &self.reason)
    }

    pub fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let gap = Self {
            branch: input.u64()?,
            first_hour: input.i32()?,
            last_hour: input.i32()?,
            reason: input.string()?,
        };
        gap.validate()?;
        Ok(gap)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub branch: BranchId,
    pub start: Option<BranchStart>,
}

#[derive(Debug)]
struct BranchHistory {
    start: BranchStart,
    recorded: Vec<Hour>,
    pending: Vec<(Hour, bool)>,
}

#[derive(Clone, Copy, Debug)]
struct LastObservation {
    branch: BranchId,
    hour: Hour,
    load_signal: Option<i64>,
    frame_hour: Option<Hour>,
}

#[derive(Debug)]
pub struct BranchTracker {
    world_changed: bool,
    sessions: Vec<SessionId>,
    session: Option<SessionId>,
    last: Option<LastObservation>,
    branches: Vec<BranchHistory>,
    next_branch: Option<BranchId>,
}

impl Default for BranchTracker {
    fn default() -> Self {
        Self {
            world_changed: false,
            sessions: Vec::new(),
            session: None,
            last: None,
            branches: Vec::new(),
            next_branch: Some(1),
        }
    }
}

impl BranchTracker {
    pub fn world_changed(&mut self) {
        self.world_changed = true;
    }
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed_recorded_branch(
        &mut self,
        start: BranchStart,
        hours: impl IntoIterator<Item = Hour>,
    ) -> io::Result<()> {
        start.validate()?;
        if self.session.is_some() {
            return Err(invalid("seed branch history before beginning a session"));
        }
        if self.history(start.id).is_some() {
            return Err(invalid("duplicate branch id"));
        }
        let mut recorded = Vec::new();
        for hour in hours {
            if hour < start.first_hour {
                return Err(invalid("recorded hour precedes branch start"));
            }
            engine_allocation::reserve(&mut recorded, 1)?;
            recorded.push(hour);
        }
        recorded.sort_unstable();
        if recorded.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(invalid("duplicate recorded hour in branch history"));
        }
        engine_allocation::reserve(&mut self.branches, 1)?;
        if !self.sessions.contains(&start.session) {
            engine_allocation::reserve(&mut self.sessions, 1)?;
        }
        if self.next_branch.is_some_and(|next| start.id >= next) {
            self.next_branch = start.id.checked_add(1);
        }
        if !self.sessions.contains(&start.session) {
            self.sessions.push(start.session);
        }
        let position = self
            .branches
            .partition_point(|history| history.start.id < start.id);
        self.branches.insert(
            position,
            BranchHistory {
                start,
                recorded,
                pending: Vec::new(),
            },
        );
        Ok(())
    }

    pub fn begin_session(&mut self, session: SessionId) -> io::Result<()> {
        if self.sessions.contains(&session) {
            return Err(invalid("session id has already been used"));
        }
        engine_allocation::reserve(&mut self.sessions, 1)?;
        self.sessions.push(session);
        self.session = Some(session);
        self.last = None;
        Ok(())
    }

    pub fn current_branch(&self) -> Option<BranchId> {
        self.last.map(|last| last.branch)
    }

    pub fn last_load_signal(&self) -> Option<i64> {
        self.last.and_then(|last| last.load_signal)
    }

    pub fn last_observation(&self) -> Option<(BranchId, Hour)> {
        self.last.map(|last| (last.branch, last.hour))
    }

    pub fn resume_session(
        &mut self,
        session: SessionId,
        branch: BranchId,
        hour: Hour,
        load_signal: Option<i64>,
    ) -> io::Result<()> {
        if self.session.is_some() {
            return Err(invalid("resume before beginning or observing a session"));
        }
        let history = self
            .history(branch)
            .ok_or_else(|| invalid("unknown resumed branch"))?;
        if history.start.session != session || history.recorded.last() != Some(&hour) {
            return Err(invalid(
                "resume does not identify that process's last recorded branch hour",
            ));
        }
        self.session = Some(session);
        self.last = Some(LastObservation {
            branch,
            hour,
            load_signal,
            frame_hour: Some(hour),
        });
        Ok(())
    }

    pub fn resume_observation(
        &mut self,
        session: SessionId,
        branch: BranchId,
        hour: Hour,
        load_signal: Option<i64>,
    ) -> io::Result<()> {
        if self.session.is_some() {
            return Err(invalid("resume before beginning or observing a session"));
        }
        let history = self
            .history(branch)
            .ok_or_else(|| invalid("unknown observed branch"))?;
        if history.start.session != session
            || hour < history.start.first_hour
            || history
                .recorded
                .last()
                .is_some_and(|recorded| *recorded > hour)
        {
            return Err(invalid(
                "observed tail conflicts with recorded branch history",
            ));
        }
        self.session = Some(session);
        self.last = Some(LastObservation {
            branch,
            hour,
            load_signal,
            frame_hour: Some(hour),
        });
        Ok(())
    }

    pub fn resume_commands(
        &mut self,
        session: SessionId,
        branch: BranchId,
        hour: Hour,
        load_signal: Option<i64>,
    ) -> io::Result<()> {
        self.resume_observation(session, branch, hour, load_signal)?;
        let frame_hour = self
            .history(branch)
            .and_then(|history| history.recorded.last().copied());
        self.last.as_mut().unwrap().frame_hour = frame_hour;
        Ok(())
    }

    pub fn branch_start(&self, branch: BranchId) -> Option<&BranchStart> {
        self.history(branch).map(|history| &history.start)
    }

    pub fn branches(&self) -> impl ExactSizeIterator<Item = &BranchStart> {
        self.branches.iter().map(|history| &history.start)
    }

    pub fn first_recorded_hour(&self) -> Option<Hour> {
        self.branches.iter().filter_map(|history| history.recorded.first().copied()).min()
    }

    pub fn recorded_hours(&self, branch: BranchId) -> Option<&[Hour]> {
        self.history(branch)
            .map(|history| history.recorded.as_slice())
    }

    fn history(&self, branch: BranchId) -> Option<&BranchHistory> {
        let index = self
            .branches
            .binary_search_by_key(&branch, |history| history.start.id)
            .ok()?;
        Some(&self.branches[index])
    }

    fn history_mut(&mut self, branch: BranchId) -> Option<&mut BranchHistory> {
        let index = self
            .branches
            .binary_search_by_key(&branch, |history| history.start.id)
            .ok()?;
        Some(&mut self.branches[index])
    }

    pub fn observe(
        &mut self,
        loaded_hour: Option<Hour>,
        recorded_hour: Hour,
        load_signal: Option<i64>,
        known_gaps: &[Gap],
    ) -> io::Result<Observation> {
        self.observe_clock(loaded_hour, recorded_hour, load_signal, known_gaps, true)
    }

    pub fn observe_commands(
        &mut self,
        hour: Hour,
        load_signal: Option<i64>,
    ) -> io::Result<Observation> {
        self.observe_clock(None, hour, load_signal, &[], false)
    }

    pub fn past_commands(&mut self, hour: Hour) -> io::Result<BranchId> {
        let session = self
            .session
            .ok_or_else(|| invalid("begin a session before observing"))?;
        let id = self
            .next_branch
            .ok_or_else(|| invalid("branch id space exhausted"))?;
        engine_allocation::reserve(&mut self.branches, 1)?;
        self.branches.push(BranchHistory {
            start: BranchStart {
                id,
                session,
                loaded_hour: None,
                first_hour: hour,
                parent: Parentage::Unknown,
                reason: BranchReason::LoadSignal,
            },
            recorded: Vec::new(),
            pending: Vec::new(),
        });
        self.next_branch = id.checked_add(1);
        Ok(id)
    }

    fn observe_clock(
        &mut self,
        loaded_hour: Option<Hour>,
        recorded_hour: Hour,
        load_signal: Option<i64>,
        known_gaps: &[Gap],
        frame: bool,
    ) -> io::Result<Observation> {
        let session = self
            .session
            .ok_or_else(|| invalid("begin a session before observing"))?;
        for gap in known_gaps {
            gap.validate()?;
            if self.current_branch() != Some(gap.branch) {
                return Err(invalid("gap does not belong to the current branch"));
            }
            let history = self.history(gap.branch).unwrap();
            let first = history
                .recorded
                .partition_point(|hour| *hour < gap.first_hour);
            if history
                .recorded
                .get(first)
                .is_some_and(|hour| *hour <= gap.last_hour)
            {
                return Err(invalid("gap includes an already recorded hour"));
            }
        }

        let reason = match self.last {
            None => Some(BranchReason::SessionStart),
            Some(_) if self.world_changed => Some(BranchReason::LoadSignal),
            Some(last) if matches!((last.load_signal, load_signal), (Some(a), Some(b)) if a != b) => {
                Some(BranchReason::LoadSignal)
            }
            Some(last)
                if last.hour == recorded_hour
                    && (!frame || last.frame_hour != Some(recorded_hour)) =>
            {
                None
            }
            Some(last) if !continues(last.hour, recorded_hour, known_gaps)? => {
                Some(BranchReason::HourDiscontinuity)
            }
            Some(_) => None,
        };
        if reason.is_none() && known_gaps.iter().any(|gap| gap.last_hour >= recorded_hour) {
            return Err(invalid(
                "a continuing branch's gap must precede its observed hour",
            ));
        }
        let start = reason
            .map(|reason| {
                let id = self
                    .next_branch
                    .ok_or_else(|| invalid("branch id space exhausted"))?;
                Ok::<_, io::Error>(BranchStart {
                    id,
                    session,
                    loaded_hour,
                    first_hour: recorded_hour,
                    parent: loaded_hour.map_or(Parentage::Unknown, |hour| self.parent_at(hour, id)),
                    reason,
                })
            })
            .transpose()?;

        if start.is_some() {
            engine_allocation::reserve(&mut self.branches, 1)?;
        } else if frame {
            engine_allocation::reserve(
                &mut self.history_mut(self.last.unwrap().branch).unwrap().pending,
                1,
            )?;
        }
        let mut first_pending = Vec::new();
        if start.is_some() && frame {
            engine_allocation::reserve(&mut first_pending, 1)?;
            first_pending.push((recorded_hour, false));
        }

        if let Some(last) = self.last {
            let history = self.history_mut(last.branch).unwrap();
            for gap in known_gaps {
                history
                    .pending
                    .retain(|(hour, _)| !(gap.first_hour..=gap.last_hour).contains(hour));
            }
        }
        let branch = match &start {
            Some(start) => {
                self.next_branch = start.id.checked_add(1);
                self.branches.push(BranchHistory {
                    start: start.clone(),
                    recorded: Vec::new(),
                    pending: first_pending,
                });
                start.id
            }
            None => self.last.unwrap().branch,
        };
        if start.is_none() && frame {
            self.history_mut(branch)
                .unwrap()
                .pending
                .push((recorded_hour, false));
        }
        self.last = Some(LastObservation {
            branch,
            hour: recorded_hour,
            load_signal: load_signal.or(self.last.and_then(|last| last.load_signal)),
            frame_hour: if frame {
                Some(recorded_hour)
            } else if start.is_none() {
                self.last.and_then(|last| last.frame_hour)
            } else {
                None
            },
        });
        self.world_changed = false;
        Ok(Observation { branch, start })
    }

    pub fn record_hour(&mut self, branch: BranchId, hour: Hour) -> io::Result<()> {
        let history = self
            .history_mut(branch)
            .ok_or_else(|| invalid("unknown branch"))?;
        let Some(position) = history
            .pending
            .iter()
            .position(|(pending, _)| *pending == hour)
        else {
            return Err(invalid(
                "hour was not observed, was already recorded, or was declared missing",
            ));
        };
        engine_allocation::reserve(&mut history.recorded, 1)?;
        history.pending.remove(position);
        let index = history
            .recorded
            .partition_point(|recorded| *recorded < hour);
        history.recorded.insert(index, hour);
        Ok(())
    }

    pub fn admit_hour(&mut self, branch: BranchId, hour: Hour) -> io::Result<()> {
        let history = self
            .history_mut(branch)
            .ok_or_else(|| invalid("unknown branch"))?;
        let Some((_, queued)) = history
            .pending
            .iter_mut()
            .find(|(pending, queued)| *pending == hour && !*queued)
        else {
            return Err(invalid(
                "hour was not observed, was already queued, or was declared missing",
            ));
        };
        *queued = true;
        Ok(())
    }

    pub fn lose_hour(&mut self, branch: BranchId, hour: Hour) -> io::Result<()> {
        let history = self
            .history_mut(branch)
            .ok_or_else(|| invalid("unknown branch"))?;
        let Some(position) = history
            .pending
            .iter()
            .position(|(pending, _)| *pending == hour)
        else {
            return Err(invalid(
                "hour was not observed, was already recorded, or was declared missing",
            ));
        };
        let (_, queued) = history.pending.remove(position);
        if queued {
            for index in 0..self.branches.len() {
                let start = &self.branches[index].start;
                if start.id > branch && start.loaded_hour == Some(hour) {
                    let parent = self.parent_at(hour, start.id);
                    self.branches[index].start.parent = parent;
                }
            }
        }
        Ok(())
    }

    fn parent_at(&self, hour: Hour, before: BranchId) -> Parentage {
        let mut containing = self
            .branches
            .iter()
            .filter(|history| {
                history.start.id < before
                    && (history.recorded.binary_search(&hour).is_ok()
                        || history.pending.contains(&(hour, true)))
            })
            .map(|history| history.start.id);
        match (containing.next(), containing.next()) {
            (Some(branch), None) => Parentage::Probable { branch, hour },
            _ => Parentage::Unknown,
        }
    }
}

fn continues(previous: Hour, next: Hour, gaps: &[Gap]) -> io::Result<bool> {
    let first_missing = i64::from(previous) + 1;
    let next = i64::from(next);
    if next < first_missing {
        return Ok(false);
    }
    if next == first_missing {
        return Ok(true);
    }
    let mut ranges = engine_allocation::vec(gaps.len())?;
    for gap in gaps {
        ranges.push((gap.first_hour, gap.last_hour));
    }
    ranges.sort_unstable();
    let mut uncovered = first_missing;
    for (first, last) in ranges {
        if i64::from(last) < uncovered {
            continue;
        }
        if i64::from(first) > uncovered {
            return Ok(false);
        }
        uncovered = i64::from(last) + 1;
        if uncovered >= next {
            return Ok(true);
        }
    }
    Ok(false)
}
