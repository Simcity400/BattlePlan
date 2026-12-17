use replay_recording::{control::ControlRecord, recording_identity::decode_identity};
use replay_data::{BranchId, Hour, SessionId, codec::{invalid, invalid_static}, identity::{Identity, IdentityCodec, SessionStart}};
use replay_frame::{branches::{BranchReason, BranchStart, BranchTracker, Gap}, frame::DecodedFrame};
use std::{collections::{BTreeMap, HashMap, HashSet}, io::{self, Read, Seek, SeekFrom}};

#[cfg(test)]
mod commands;
#[cfg(any(test, feature = "recording"))]
pub mod encode_report;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(any(test, feature = "recording"))]
pub mod live;
#[cfg(any(test, feature = "recorded"))]
pub mod file;
#[cfg(any(test, feature = "recorded"))]
pub mod recorded;
pub const SESSION_FACTS_MAGIC: &[u8; 4] = b"H4SF";
pub const SESSION_FACTS_FILE: &str = "facts.bin";

pub fn encode_session_facts(identity: &Identity, pack: &[u8]) -> io::Result<Vec<u8>> {
    if pack.is_empty() {
        return Err(invalid_static("A session's game facts pack is empty"));
    }
    let mut out = session_facts_head(identity)?;
    out.extend_from_slice(pack);
    Ok(out)
}

pub fn session_facts_head(identity: &Identity) -> io::Result<Vec<u8>> {
    let mut encoded = Vec::new();
    identity.encode(&mut encoded)?;
    let mut out = Vec::with_capacity(8 + encoded.len());
    out.extend_from_slice(SESSION_FACTS_MAGIC);
    replay_data::codec::put_bytes(&mut out, &encoded)?;
    Ok(out)
}

fn session_facts_identity(head: &[u8], total: u64) -> Option<u64> {
    let length = head.strip_prefix(SESSION_FACTS_MAGIC)?.get(..4)?;
    let length = u64::from(u32::from_le_bytes(length.try_into().ok()?));
    (8 + length < total).then_some(length)
}

pub fn session_facts_for<'a>(bytes: &'a [u8], identity: &Identity) -> Option<&'a [u8]> {
    let length = usize::try_from(session_facts_identity(bytes.get(..8)?, bytes.len() as u64)?).ok()?;
    let (encoded, pack) = bytes[8..].split_at(length);
    let recorded = decode_identity(encoded).ok()?;
    recorded.same_content(identity).then_some(pack)
}

pub fn session_facts_place(file: &mut std::fs::File, identity: &Identity) -> io::Result<Option<(u64, u64)>> {
    let total = file.metadata()?.len();
    let mut head = [0; 8];
    file.seek(SeekFrom::Start(0))?;
    if total < 8 || file.read_exact(&mut head).is_err() {
        return Ok(None);
    }
    let Some(length) = session_facts_identity(&head, total) else { return Ok(None) };
    let bytes = usize::try_from(length).map_err(|_| engine_allocation::oom())?;
    let mut encoded = engine_allocation::vec(bytes)?;
    encoded.resize(bytes, 0);
    file.read_exact(&mut encoded)?;
    let recorded = match decode_identity(&encoded) {
        Ok(recorded) => recorded,
        Err(_) => return Ok(None),
    };
    let offset = 8 + length;
    Ok(recorded.same_content(identity).then_some((offset, total - offset)))
}

#[derive(Debug)]
pub enum SeekResult {
    Frame(Box<DecodedFrame>),
    Gap {
        branch: BranchId,
        hour: Hour,
        reason: String,
    },
}

#[cfg(any(test, feature = "recorded"))]
pub use recording_format::Revision;

#[derive(Clone, Debug)]
pub struct CampaignHistory {
    pub campaign_id: Vec<u8>,
    pub identity: Identity,
    pub sessions: Vec<SessionStart>,
    pub branches: Vec<RecordedBranchHistory>,
    tails: Vec<(SessionId, SessionTail)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedBranchHistory {
    pub start: BranchStart,
    pub hours: Vec<Hour>,
    pub last_missing_hour: Option<Hour>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionTail {
    pub branch: BranchId,
    pub hour: Hour,
    pub load_signal: Option<i64>,
    pub recorded: bool,
}

impl SessionTail {
    pub fn resume(
        self,
        tracker: &mut BranchTracker,
        session: SessionId,
        last_missing_hour: Option<Hour>,
    ) -> io::Result<()> {
        if let Some(hour) = last_missing_hour.filter(|hour| *hour >= self.hour) {
            tracker.resume_observation(session, self.branch, hour, self.load_signal)
        } else if self.recorded {
            tracker.resume_session(session, self.branch, self.hour, self.load_signal)
        } else {
            tracker.resume_commands(session, self.branch, self.hour, self.load_signal)
        }
    }
}

impl CampaignHistory {
    pub fn session_tail(&self, session: SessionId) -> Option<SessionTail> {
        self.tails
            .iter()
            .find(|(id, _)| *id == session)
            .map(|(_, tail)| *tail)
    }

    pub fn tracker_for(&self, session: &SessionStart) -> io::Result<BranchTracker> {
        if !self.identity.same_content(&session.identity) {
            return Err(invalid_static(
                "existing campaign replay has different content",
            ));
        }
        if self
            .sessions
            .iter()
            .any(|old| old.capture_mode != session.capture_mode)
        {
            return Err(invalid_static(
                "existing campaign replay has another capture mode; record into a new file",
            ));
        }
        let previous = self.sessions.iter().find(|old| old.id == session.id);
        if previous.is_some_and(|old| old != session) {
            return Err(invalid_static(
                "same process session has conflicting collector or content metadata",
            ));
        }
        let mut tracker = BranchTracker::new();
        for branch in &self.branches {
            tracker.seed_recorded_branch(branch.start.clone(), branch.hours.iter().copied())?;
        }
        if previous.is_some() {
            let tail = self.session_tail(session.id).ok_or_else(|| {
                invalid_static(
                    "existing process session has no witnessed frame or command phase to resume",
                )
            })?;
            let last_missing_hour = self
                .branches
                .iter()
                .find(|branch| branch.start.id == tail.branch)
                .and_then(|branch| branch.last_missing_hour);
            tail.resume(&mut tracker, session.id, last_missing_hour)?;
        } else {
            tracker.begin_session(session.id)?;
        }
        Ok(tracker)
    }
}

fn clock_signal(frame: &DecodedFrame) -> Option<i64> {
    match &*frame.tables[replay_data::rows::TableId::Clock.index()] {
        replay_frame::frame::TableView::Complete(replay_data::rows::TableRows::Clock(rows)) => {
            rows.first().map(|clock| clock.play_session_started_at)
        }
        _ => None,
    }
}

impl CampaignHistory {
    pub fn from_spool(
        campaign_id: &[u8],
        segments: &[(u32, replay_capture_spool::spool::Recovery<replay_capture_spool::spool::Recovered>)],
    ) -> io::Result<Self> {
        use replay_capture_spool::spool::Recovered;
        let clock_decoder = || replay_frame::frame::FrameDecoder::for_tables(&[replay_data::rows::TableId::Clock]);
        let mut sorted: Vec<_> = segments.iter().collect();
        sorted.sort_unstable_by_key(|(number, _)| *number);
        let mut sessions: Vec<SessionStart> = Vec::new();
        let mut branches: Vec<BranchStart> = Vec::new();
        let mut gaps = Vec::new();
        let mut controls = Vec::new();
        let mut spans = Vec::new();
        for (_, recovery) in sorted {
            let mut clock = clock_decoder();
            for record in &recovery.records {
                match record {
                    Recovered::SessionStart(session) => {
                        if !sessions.contains(session) {
                            sessions.push(session.clone());
                        }
                        clock = clock_decoder();
                    }
                    Recovered::BranchStart(branch) => {
                        if !branches.contains(branch) {
                            branches.push(branch.clone());
                        }
                        clock = clock_decoder();
                    }
                    Recovered::Gap(gap) => gaps.push(gap.try_clone()?),
                    Recovered::Control(control) => controls.push(control.clone()),
                    Recovered::Frame(metadata) => {
                        let signal = clock_signal(clock.advance(&metadata.frame()?)?);
                        spans.push((metadata.branch, metadata.hour, metadata.hour, signal));
                    }
                }
            }
        }
        let identity = sessions
            .first()
            .map(|session| session.identity.clone())
            .ok_or_else(|| invalid_static("the spool names no session"))?;
        build_history(
            campaign_id.to_vec(),
            identity,
            sessions,
            &branches,
            &gaps,
            &controls,
            &spans,
        )
    }
}

fn build_history(
    campaign_id: Vec<u8>,
    identity: Identity,
    sessions: Vec<SessionStart>,
    starts: &[BranchStart],
    gaps: &[Gap],
    controls: &[ControlRecord],
    spans: &[(BranchId, Hour, Hour, Option<i64>)],
) -> io::Result<CampaignHistory> {
    let positions: BTreeMap<_, _> = starts
        .iter()
        .enumerate()
        .map(|(index, branch)| (branch.id, index))
        .collect();
    let mut branches: Vec<_> = starts
        .iter()
        .map(|start| RecordedBranchHistory {
            start: start.clone(),
            hours: Vec::new(),
            last_missing_hour: None,
        })
        .collect();
    for gap in gaps {
        let index = *positions
            .get(&gap.branch)
            .ok_or_else(|| invalid_static("gap refers to an unknown branch"))?;
        let last = &mut branches[index].last_missing_hour;
        *last = Some(last.map_or(gap.last_hour, |hour| hour.max(gap.last_hour)));
    }
    let mut tails: Vec<(SessionId, SessionTail)> = Vec::new();
    for &(branch, first, last, load_signal) in spans {
        let index = *positions
            .get(&branch)
            .ok_or_else(|| invalid_static("block refers to an unknown branch"))?;
        let history = &mut branches[index];
        if history.hours.last().is_some_and(|hour| *hour >= first) {
            return Err(invalid_static(
                "recorded history hours do not increase within branch",
            ));
        }
        let count = usize::try_from(i64::from(last) - i64::from(first) + 1)
            .map_err(|_| invalid_static("a block's hours do not rise"))?;
        engine_allocation::reserve(&mut history.hours, count)?;
        history.hours.extend(first..=last);
        let tail = SessionTail {
            branch,
            hour: last,
            load_signal,
            recorded: true,
        };
        if let Some((_, old)) = tails
            .iter_mut()
            .find(|(id, _)| *id == history.start.session)
        {
            *old = tail;
        } else {
            engine_allocation::reserve(&mut tails, 1)?;
            tails.push((history.start.session, tail));
        }
    }
    for control in controls.iter().rev() {
        if let ControlRecord::ClockWitness {
            session,
            hour,
            load_signal: Some(signal),
            ..
        } = control
            && let Some((_, tail)) = tails.iter_mut().find(|(id, _)| id == session)
            && tail.hour == *hour
            && tail.load_signal.is_none()
        {
            tail.load_signal = Some(*signal);
        }
    }
    let mut observed: BTreeMap<SessionId, u64> = BTreeMap::new();
    for control in controls {
        if let ControlRecord::ClockWitness {
            session,
            qpc,
            hour,
            load_signal,
        } = control
            && tails.iter().any(|(id, tail)| {
                id == session && tail.hour == *hour && tail.load_signal == *load_signal
            })
        {
            observed
                .entry(*session)
                .and_modify(|time| *time = (*time).max(*qpc))
                .or_insert(*qpc);
        }
    }
    for control in controls {
        let ControlRecord::PlayerCommands { session, packet } = control else {
            continue;
        };
        let Some(phase) = &packet.phase else {
            continue;
        };
        let previous = tails.iter().position(|(id, _)| id == session);
        if previous.is_some() && !observed.contains_key(session) {
            return Err(invalid_static(
                "frame and command phase order has no clock witness",
            ));
        }
        if observed.get(session).is_some_and(|time| *time >= phase.qpc) {
            continue;
        }
        let tail = SessionTail {
            branch: packet.branch,
            hour: phase.hour,
            load_signal: phase.load_marker(),
            recorded: false,
        };
        if let Some(index) = previous {
            tails[index].1 = tail;
        } else {
            engine_allocation::reserve(&mut tails, 1)?;
            tails.push((*session, tail));
        }
        observed.insert(*session, phase.qpc);
    }
    Ok(CampaignHistory {
        campaign_id,
        identity,
        sessions,
        branches,
        tails,
    })
}

fn validate_records(
    identity: &Identity,
    campaign_id: &[u8],
    sessions: &[SessionStart],
    branches: &[BranchStart],
    gaps: &mut Vec<Gap>,
    controls: &mut Vec<ControlRecord>,
    warnings: &mut Vec<String>,
    damaged_parts: &mut usize,
) -> io::Result<()> {
    if sessions.is_empty() {
        return Err(invalid_static("replay has no sessions"));
    }
    let mut session_ids = HashSet::new();
    engine_allocation::reserve_set(&mut session_ids, sessions.len())?;
    for session in sessions {
        if !session_ids.insert(session.id) || !session.identity.same_content(identity) {
            return Err(invalid_static("duplicate session or conflicting content"));
        }
    }
    let mut branch_ids = HashMap::new();
    engine_allocation::reserve_map(&mut branch_ids, branches.len())?;
    let mut sessions_with_start_branch = HashSet::new();
    engine_allocation::reserve_set(&mut sessions_with_start_branch, sessions.len())?;
    for branch in branches {
        branch.validate()?;
        if !session_ids.contains(&branch.session) || branch_ids.contains_key(&branch.id) {
            return Err(invalid_static("unknown session or duplicate branch"));
        }
        if branch.reason == BranchReason::SessionStart
            && !sessions_with_start_branch.insert(branch.session)
        {
            return Err(invalid_static("session has multiple process-start branches"));
        }
        branch_ids.insert(branch.id, branch.session);
    }
    if gaps.iter().any(|gap| !branch_ids.contains_key(&gap.branch)) {
        engine_allocation::reserve(warnings, 1)?;
        warnings.push("Unreadable gap metadata: gap refers to an unknown branch".into());
        *damaged_parts += 1;
        gaps.retain(|gap| branch_ids.contains_key(&gap.branch));
    }
    let checked = (|| -> io::Result<()> {
        for control in controls.iter() {
            if !session_ids.contains(&control.session()) {
                return Err(invalid_static("replay control refers to an unknown session"));
            }
            if let ControlRecord::PlayerCommands { session, packet } = control {
                if branch_ids.get(&packet.branch) != Some(session) {
                    return Err(invalid_static("player commands refer to another session's branch"));
                }
                if let Some(phase) = &packet.phase {
                    phase.validate()?;
                    if !phase.campaign.eq_ignore_ascii_case(campaign_id)
                        || phase.start.id != packet.branch
                        || phase.start.session != *session
                        || branches.iter().find(|branch| branch.id == packet.branch)
                            != Some(&phase.start)
                    {
                        return Err(invalid_static(
                            "player command phase conflicts with recording metadata",
                        ));
                    }
                }
            }
            if let ControlRecord::EventLoss {
                session, branch, ..
            } = control
            {
                if branch_ids.get(branch) != Some(session) {
                    return Err(invalid_static("event loss refers to another session's branch"));
                }
                if controls.iter().filter(|other| *other == control).count() > 1 {
                    return Err(invalid_static("event loss is recorded twice"));
                }
            }
        }
        validate_partial_controls(controls)
    })();
    if let Err(error) = checked {
        engine_allocation::reserve(warnings, 1)?;
        warnings.push(replay_data::codec::try_format(format_args!(
            "Unreadable controls: {error}"
        ))?);
        controls.clear();
        *damaged_parts += 1;
    }
    Ok(())
}

pub(crate) fn validate_partial_controls(controls: &[ControlRecord]) -> io::Result<()> {
    for (position, control) in controls.iter().enumerate() {
        if let ControlRecord::Partial { session, reason, .. } = control
            && (reason.trim().is_empty()
                || controls[..position].iter().any(|previous| {
                    matches!(previous, ControlRecord::Partial { session: id, .. } if id == session)
                }))
        {
            return Err(invalid("duplicate or invalid partial capture"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod spool_tests;
