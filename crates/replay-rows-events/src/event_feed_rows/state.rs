use super::decisions::{ALL, CLEAR_ALL_CANDIDATES, Operation};
use super::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::{BuildHasherDefault, Hash, Hasher},
    sync::Arc,
};
mod delayed;
pub use delayed::DelayedEvent;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct ScriptIdentity {
    pub native_event: EventFeedEventIdentity,
    pub token: Vec<u8>,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingEvent {
    pub instance: u32,
    pub definition: ScriptIdentity,
    pub originator: EventFeedCountry,
    pub due_hour: i32,
    pub scopes: Vec<EventFeedScope>,
}

#[derive(Debug, Default)]
pub struct Touched {
    pub all: bool,
    pub pending: bool,
    pub fired: bool,
    pub delayed: std::collections::BTreeSet<(u32, u32)>,
    pub decisions: std::collections::BTreeSet<(u32, u32)>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Version(u64);
impl Version {
    pub fn change(&mut self) {
        self.0 = 0;
    }
    fn stamp(&mut self, clock: &mut u64) {
        if self.0 == 0 {
            *clock += 1;
            self.0 = *clock;
        }
    }
    pub fn get(self) -> Option<u64> {
        (self.0 != 0).then_some(self.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct PackHeader {
    pub generation: u64,
    pub read_hour: i32,
    pub coverage: EventFeedCoverage,
    pub outstanding: u64,
    pub failure: Option<Vec<u8>>,
    pub script_refusals: u8,
    pub sequences: Option<(u64, u64)>,
}
impl PackHeader {
    pub fn of(row: &EventFeedHistoryRow) -> io::Result<Self> {
        Ok(Self {
            generation: row.generation,
            read_hour: row.read_hour,
            coverage: row.coverage,
            outstanding: row.outstanding,
            failure: row
                .failure
                .as_deref()
                .map(allocation::copy_vec)
                .transpose()?,
            script_refusals: row.script_refusals,
            sequences: sequences(row),
        })
    }
    pub fn refused_script_families(&self) -> impl Iterator<Item = &'static str> {
        super::refused_script_families(self.script_refusals)
    }
    fn reading(&self) -> Reading {
        Reading {
            generation: self.generation,
            read_hour: self.read_hour,
            coverage: self.coverage,
            failed: self.failure.is_some(),
            script_refusals: self.script_refusals,
            sequences: self.sequences,
        }
    }
}
fn sequences(row: &EventFeedHistoryRow) -> Option<(u64, u64)> {
    row.events
        .first()
        .zip(row.events.last())
        .map(|(first, last)| (first.sequence, last.sequence))
}

#[derive(Clone, Copy)]
struct Reading {
    generation: u64,
    read_hour: i32,
    coverage: EventFeedCoverage,
    failed: bool,
    script_refusals: u8,
    sequences: Option<(u64, u64)>,
}
impl Reading {
    fn of(row: &EventFeedHistoryRow) -> Self {
        Self {
            generation: row.generation,
            read_hour: row.read_hour,
            coverage: row.coverage,
            failed: row.failure.is_some(),
            script_refusals: row.script_refusals,
            sequences: sequences(row),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Change<'a> {
    pub sequence: u64,
    pub event: &'a EventFeedEvent,
    tokens: &'a [u8],
    scopes: &'a [EventFeedScope],
}
impl<'a> Change<'a> {
    pub fn of(row: &'a EventFeedHistoryRow, event: &'a EventFeedEvent) -> Self {
        Self {
            sequence: event.sequence,
            event,
            tokens: &row.script_tokens,
            scopes: &row.script_scopes,
        }
    }
    pub fn token(&self, script: EventFeedScript) -> &'a [u8] {
        let start = script.token_start as usize;
        &self.tokens[start..start + script.token_len as usize]
    }
    pub fn scopes(&self, script: EventFeedScript) -> &'a [EventFeedScope] {
        let start = script.scope_start as usize;
        &self.scopes[start..start + script.scope_len as usize]
    }
    pub fn identity(&self, script: EventFeedScript) -> io::Result<ScriptIdentity> {
        Ok(ScriptIdentity {
            native_event: script
                .native_event
                .ok_or_else(|| invalid("script registry event identity absent"))?,
            token: allocation::copy_vec(self.token(script))?,
        })
    }
}

#[derive(Debug)]
pub struct Payload {
    event: EventFeedEvent,
    token: Token,
    scopes: Box<[EventFeedScope]>,
    id: u32,
}
impl PartialEq for Payload {
    fn eq(&self, other: &Self) -> bool {
        (&self.event, &self.token, &self.scopes) == (&other.event, &other.token, &other.scopes)
    }
}
impl Eq for Payload {}
impl Payload {
    fn change(&self, sequence: u64) -> Change<'_> {
        Change {
            sequence,
            event: &self.event,
            tokens: self.token.bytes(),
            scopes: &self.scopes,
        }
    }
    fn holds(&self, occurrence: Change<'_>) -> bool {
        let (held, event) = (&self.event, occurrence.event);
        held.source == event.source
            && held.actor == event.actor
            && held.target == event.target
            && held.cause == event.cause
            && match (held.script, event.script) {
                (Some(own), Some(script)) => {
                    own == EventFeedScript {
                        token_start: 0,
                        scope_start: 0,
                        ..script
                    } && self.token.bytes() == occurrence.token(script)
                        && *self.scopes == *occurrence.scopes(script)
                }
                (None, None) => true,
                _ => false,
            }
    }
}

const SHORT: usize = 63;

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Short(u8, [u8; SHORT]),
    Long(Box<[u8]>),
}
impl Token {
    fn of(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() <= SHORT {
            let mut held = [0; SHORT];
            held[..bytes.len()].copy_from_slice(bytes);
            return Ok(Self::Short(bytes.len() as u8, held));
        }
        Ok(Self::Long(allocation::boxed_slice(allocation::copy_vec(
            bytes,
        )?)?))
    }
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Short(len, held) => &held[..*len as usize],
            Self::Long(bytes) => bytes,
        }
    }
}
impl Hash for Payload {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let event = &self.event;
        state.write_u64(u64::from(event.actor.id) << 32 | u64::from(event.target.reference));
        state.write_u64(u64::from(event.target.id) << 32 | event.source as u64);
        if let Some(script) = event.script {
            state.write_u64(
                u64::from(script.country_target.unwrap_or(u32::MAX)) << 32
                    | u64::from(script.instance.unwrap_or(u32::MAX)),
            );
            state.write_u64(script.days.map_or(u64::MAX, |days| days as u32 as u64));
            if let Some(EventFeedScriptChange::Decision(change)) = script.change {
                state.write_u64(
                    u64::from(change.ordinal) << 32
                        | u64::from(change.flags) << 16
                        | u64::from(change.container) << 8
                        | change.operation as u64,
                );
                state.write_u64(
                    change
                        .political_power
                        .map_or(u64::MAX, |power| power as u64),
                );
            }
        }
        state.write(self.token.bytes());
    }
}

#[derive(Default)]
struct Mixed(u64);
impl Hasher for Mixed {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u32(&mut self, word: u32) {
        self.write_u64(word.into());
    }
    fn write_u64(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

#[derive(Default)]
pub struct Payloads {
    held: HashSet<Arc<Payload>, BuildHasherDefault<Mixed>>,
    all: Vec<(Arc<Payload>, u32)>,
    last: Option<u32>,
}
impl Payloads {
    fn intern(
        &mut self,
        occurrence: Change<'_>,
    ) -> io::Result<(u32, Option<(Arc<Payload>, usize)>)> {
        if let Some(last) = self.last {
            let next = self.all[last as usize].1;
            if let Some((payload, _)) = self.all.get(next as usize)
                && payload.holds(occurrence)
            {
                self.last = Some(next);
                return Ok((next, None));
            }
        }
        let (id, added) = self.find(occurrence)?;
        if let Some(last) = self.last {
            self.all[last as usize].1 = id;
        }
        self.last = Some(id);
        Ok((id, added))
    }
    fn truncate(&mut self, count: usize) {
        for (payload, _) in self.all.drain(count.min(self.all.len())..) {
            self.held.remove(&payload);
        }
        self.last = None;
    }
    fn find(&mut self, occurrence: Change<'_>) -> io::Result<(u32, Option<(Arc<Payload>, usize)>)> {
        let mut event = EventFeedEvent {
            sequence: 0,
            generation: 0,
            hour: 0,
            ..*occurrence.event
        };
        let (token, scopes) = match &mut event.script {
            Some(script) => {
                let spans = (occurrence.token(*script), occurrence.scopes(*script));
                script.token_start = 0;
                script.scope_start = 0;
                spans
            }
            None => (&[][..], &[][..]),
        };
        let payload = Payload {
            event,
            token: Token::of(token)?,
            scopes: allocation::boxed_slice(allocation::copy_vec(scopes)?)?,
            id: u32::try_from(self.all.len())
                .map_err(|_| invalid("A walk holds more payloads than it counts"))?,
        };
        if let Some(held) = self.held.get(&payload) {
            return Ok((held.id, None));
        }
        allocation::allocation_attempt()?;
        allocation::reserve_set(&mut self.held, 1)?;
        allocation::reserve(&mut self.all, 1)?;
        let added = 2 * size_of::<usize>()
            + size_of::<Payload>()
            + match &payload.token {
                Token::Short(..) => 0,
                Token::Long(bytes) => bytes.len(),
            }
            + payload.scopes.len() * size_of::<EventFeedScope>();
        let (id, payload) = (payload.id, Arc::new(payload));
        self.held.insert(Arc::clone(&payload));
        self.all.push((Arc::clone(&payload), u32::MAX));
        Ok((id, Some((payload, added))))
    }
}

#[derive(Default)]
pub struct HeldPayloads(Vec<Arc<Payload>>);
impl HeldPayloads {
    pub fn admit(&mut self, prepared: &PreparedHistory) -> io::Result<()> {
        if prepared.first == 0 {
            self.0.clear();
        } else if prepared.first as usize != self.0.len() {
            return Err(invalid(
                "A prepared event pack does not follow its walk's last",
            ));
        }
        allocation::reserve(&mut self.0, prepared.introduced.len())?;
        self.0.extend(prepared.introduced.iter().cloned());
        Ok(())
    }
}

pub struct PreparedHistory {
    header: PackHeader,
    steps: Vec<(Step, u64, u32)>,
    first: u32,
    introduced: Vec<Arc<Payload>>,
    added: usize,
}
impl PreparedHistory {
    pub fn new(row: &EventFeedHistoryRow) -> io::Result<Self> {
        row.validate()?;
        Self::planned(row, Plan::of(row, None), &mut Payloads::default())
    }
    pub fn following(
        row: &EventFeedHistoryRow,
        walk: &mut Written,
        payloads: &mut Payloads,
    ) -> io::Result<Self> {
        row.validate()?;
        Self::decoded(row, walk, payloads)
    }
    pub fn decoded(
        row: &EventFeedHistoryRow,
        walk: &mut Written,
        payloads: &mut Payloads,
    ) -> io::Result<Self> {
        Self::planned(row, Plan::of(row, Some(walk)), payloads)
    }
    fn planned(row: &EventFeedHistoryRow, plan: Plan, payloads: &mut Payloads) -> io::Result<Self> {
        let first = payloads.all.len();
        let planned = (|| -> io::Result<Self> {
            let mut steps = allocation::vec(plan.steps.len())?;
            let (mut introduced, mut added) = (Vec::new(), 0);
            for step in plan.steps {
                let occurrence = Change::of(row, &row.events[step.event as usize]);
                let (id, new) = payloads.intern(occurrence)?;
                if let Some((payload, bytes)) = new {
                    allocation::reserve(&mut introduced, 1)?;
                    introduced.push(payload);
                    added += bytes;
                }
                steps.push((step, occurrence.sequence, id));
            }
            Ok(Self {
                header: PackHeader::of(row)?,
                steps,
                first: u32::try_from(first)
                    .map_err(|_| invalid("A walk holds more payloads than it counts"))?,
                introduced,
                added,
            })
        })();
        if planned.is_err() {
            payloads.truncate(first);
        }
        planned
    }
    pub fn header(&self) -> &PackHeader {
        &self.header
    }
    pub fn heap_bytes(&self) -> usize {
        self.steps.capacity() * size_of::<(Step, u64, u32)>()
            + self.header.failure.as_ref().map_or(0, Vec::capacity)
            + self.introduced.capacity() * size_of::<Arc<Payload>>()
            + self.added
    }
}

struct Admitted<'a> {
    prepared: &'a PreparedHistory,
    payloads: &'a [Arc<Payload>],
}
impl<'a> Admitted<'a> {
    fn of(prepared: &'a PreparedHistory, held: &'a HeldPayloads) -> io::Result<Self> {
        if prepared.first as usize + prepared.introduced.len() != held.0.len() {
            return Err(invalid(
                "A prepared event pack is reduced apart from its walk's payloads",
            ));
        }
        Ok(Self {
            prepared,
            payloads: &held.0,
        })
    }
}

trait Planned {
    fn len(&self) -> usize;
    fn step(&self, at: usize) -> (Step, Change<'_>);
}
struct RowPlan<'a> {
    row: &'a EventFeedHistoryRow,
    plan: &'a Plan,
}
impl Planned for RowPlan<'_> {
    fn len(&self) -> usize {
        self.plan.steps.len()
    }
    fn step(&self, at: usize) -> (Step, Change<'_>) {
        let step = self.plan.steps[at];
        (
            step,
            Change::of(self.row, &self.row.events[step.event as usize]),
        )
    }
}
impl Planned for Admitted<'_> {
    fn len(&self) -> usize {
        self.prepared.steps.len()
    }
    fn step(&self, at: usize) -> (Step, Change<'_>) {
        let (step, sequence, id) = self.prepared.steps[at];
        (step, self.payloads[id as usize].change(sequence))
    }
}

#[derive(Clone, Default)]
pub struct Written {
    generation: Option<u64>,
    packs: u64,
    targets: Keyed<Keyed<(EventFeedCountry, u64)>>,
}
type Keyed<T> = HashMap<u32, T, BuildHasherDefault<Mixed>>;

#[derive(Default)]
struct Plan {
    steps: Vec<Step>,
}
#[derive(Clone, Copy)]
struct Step {
    event: u32,
    flags: u8,
    cancelled: u32,
}
const TARGETED: u8 = 1;
const REWRITE: u8 = 2;
const WRITTEN: u8 = 4;
const CANCELLED: u8 = 8;
const QUIET: u8 = 16;

impl Plan {
    fn of(row: &EventFeedHistoryRow, walk: Option<&mut Written>) -> Self {
        let mut alone = Written::default();
        let walk = walk.unwrap_or(&mut alone);
        if walk.generation != Some(row.generation) {
            walk.generation = Some(row.generation);
            walk.targets.clear();
        }
        walk.packs += 1;
        let pack = walk.packs;
        let mut steps = Vec::with_capacity(row.events.len());
        let mut owners: Keyed<(EventFeedCountry, bool)> = Keyed::default();
        for (index, event) in row.events.iter().enumerate() {
            let Some(script) = event.script else {
                continue;
            };
            let Some(change) = script.change else {
                continue;
            };
            let mut flags = 0;
            if let EventFeedScriptChange::Decision(decision) = change {
                let id = event.actor.id;
                let owner = owners.entry(id);
                let touches = decision.operation != Operation::Rebuild;
                if decision.operation == Operation::Candidate
                    && !script.token_unrecorded
                    && matches!(&owner, std::collections::hash_map::Entry::Occupied(held)
                        if *held.get() == (event.actor, true))
                {
                    flags |= QUIET;
                }
                let owner = owner.or_insert((event.actor, false));
                *owner = (event.actor, owner.1 | touches);
                if !script.token_unrecorded && event.target.reference as i32 > 0 {
                    flags |= TARGETED;
                    let targets = walk.targets.entry(id).or_default();
                    match targets.entry(event.target.reference) {
                        std::collections::hash_map::Entry::Occupied(mut entry) => {
                            let (held, by) = entry.get_mut();
                            if *held == event.target {
                                flags |= if *by == pack { REWRITE } else { WRITTEN };
                            }
                            *held = event.target;
                            *by = pack;
                        }
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            entry.insert((event.target, pack));
                        }
                    }
                }
                if decision.operation == Operation::Baseline
                    && !script.token_unrecorded
                    && let Some(targets) = walk.targets.get_mut(&id)
                {
                    targets.clear();
                }
            }
            steps.push(Step {
                event: index as u32,
                flags,
                cancelled: 0,
            });
        }
        let mut clears: Keyed<(Option<u32>, [Option<u32>; 4])> = Keyed::default();
        for step in steps.iter_mut().rev() {
            let event = &row.events[step.event as usize];
            let Some(script) = event.script.filter(|script| !script.token_unrecorded) else {
                continue;
            };
            let Some(EventFeedScriptChange::Decision(decision)) = script.change else {
                continue;
            };
            if !matches!(
                decision.operation,
                Operation::Baseline | Operation::Candidate
            ) {
                continue;
            }
            let (every, kinds) = clears.entry(event.actor.id).or_default();
            if decision.operation == Operation::Baseline
                || (decision.flags & ALL != 0 && decision.flags & CLEAR_ALL_CANDIDATES != 0)
            {
                *every = Some(step.event);
                continue;
            }
            let kind = decision.container as usize;
            if decision.flags & ALL != 0 {
                kinds[kind] = Some(step.event);
            } else if let Some(cancelled) = [*every, kinds[kind]].into_iter().flatten().min() {
                step.flags |= CANCELLED;
                step.cancelled = cancelled;
            }
        }
        Self { steps }
    }
}

struct Run<'a> {
    key: (u32, u32),
    made: bool,
    touched: bool,
    owner: &'a mut super::decisions::DecisionState,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScriptEventState {
    #[serde(with = "owner_pairs")]
    decisions: BTreeMap<(u32, u32), super::decisions::DecisionState>,
    #[serde(with = "owner_pairs")]
    delayed: BTreeMap<(u32, u32), delayed::Owner>,
    generation: Option<u64>,
    hour: Option<i32>,
    sequence: Option<u64>,
    pending: Vec<PendingEvent>,
    fired: Vec<ScriptIdentity>,
    pending_ready: bool,
    fired_ready: bool,
    pending_fault: bool,
    fired_fault: bool,
    pending_building: bool,
    fired_building: bool,
    #[serde(skip)]
    touched: Touched,
    #[serde(skip)]
    pending_version: Version,
    #[serde(skip)]
    fired_version: Version,
    #[serde(skip)]
    clock: u64,
}
impl ScriptEventState {
    pub fn touched(&self) -> &Touched {
        &self.touched
    }
    pub fn pending_version(&self) -> Option<u64> {
        self.pending_version.get()
    }
    pub fn fired_version(&self) -> Option<u64> {
        self.fired_version.get()
    }
    pub fn decision_keys(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.decisions.keys().copied()
    }
    pub fn decision_owner(&self, key: (u32, u32)) -> Option<&super::decisions::DecisionState> {
        self.decisions.get(&key)
    }
    pub fn delayed_keys(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.delayed.keys().copied()
    }
    pub fn delayed_owner(
        &self,
        key: (u32, u32),
    ) -> Option<(
        EventFeedCountry,
        Option<u64>,
        Result<&[DelayedEvent], &'static str>,
    )> {
        self.delayed
            .get(&key)
            .map(|owner| (owner.country, owner.version.get(), owner.rows()))
    }
    pub fn decisions(
        &self,
        country: EventFeedCountry,
    ) -> Result<&super::decisions::DecisionState, &'static str> {
        self.decisions
            .range((country.id, 0)..=(country.id, u32::MAX))
            .next()
            .map(|(_, owner)| owner)
            .filter(|state| state.complete())
            .ok_or("decision owner baseline/writer certificate unavailable")
    }
    pub fn decision_owners(&self) -> impl Iterator<Item = &super::decisions::DecisionState> {
        self.decisions.values()
    }

    pub fn delayed(&self, country: EventFeedCountry) -> Result<&[DelayedEvent], &'static str> {
        self.delayed
            .range((country.id, 0)..=(country.id, u32::MAX))
            .next()
            .map(|(_, owner)| owner)
            .ok_or("country delayed-event baseline was not observed")?
            .rows()
    }
    pub fn delayed_owners(
        &self,
    ) -> impl Iterator<Item = (EventFeedCountry, Result<&[DelayedEvent], &'static str>)> {
        self.delayed
            .values()
            .map(|owner| (owner.country, owner.rows()))
    }
    pub fn pending(&self) -> Result<&[PendingEvent], &'static str> {
        self.pending_ready
            .then_some(self.pending.as_slice())
            .ok_or("pending event registry has no complete baseline and writer coverage")
    }
    pub fn fired(&self) -> Result<&[ScriptIdentity], &'static str> {
        self.fired_ready
            .then_some(self.fired.as_slice())
            .ok_or("fired_event_names has no complete baseline and writer coverage")
    }
    pub fn hour(&self) -> Option<i32> {
        self.hour
    }
    pub fn observe(&mut self, row: &EventFeedHistoryRow) -> io::Result<()> {
        self.observe_decisions(row, |_, _| Ok(()))
    }
    pub fn observe_decisions(
        &mut self,
        row: &EventFeedHistoryRow,
        mut visit: impl FnMut(&super::decisions::DecisionState, Change<'_>) -> io::Result<()>,
    ) -> io::Result<()> {
        row.validate()?;
        let plan = Plan::of(row, None);
        self.reduce(
            Reading::of(row),
            &RowPlan { row, plan: &plan },
            true,
            &mut visit,
        )
    }
    pub fn observe_prepared(
        &mut self,
        prepared: &PreparedHistory,
        held: &HeldPayloads,
        sure: bool,
        mut visit: impl FnMut(&super::decisions::DecisionState, Change<'_>) -> io::Result<()>,
    ) -> io::Result<()> {
        let admitted = Admitted::of(prepared, held)?;
        self.reduce(prepared.header.reading(), &admitted, sure, &mut visit)
    }
    fn reduce(
        &mut self,
        row: Reading,
        plan: &impl Planned,
        sure: bool,
        visit: &mut impl FnMut(&super::decisions::DecisionState, Change<'_>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.touched = Touched::default();
        if self.generation != Some(row.generation) {
            *self = Self {
                generation: Some(row.generation),
                clock: self.clock,
                ..Self::default()
            };
            self.touched.all = true;
        }
        if self
            .hour
            .is_some_and(|hour| hour.checked_add(1) != Some(row.read_hour))
        {
            self.touched.all = true;
            for owner in self.decisions.values_mut() {
                owner.gap();
            }
            self.pending_ready = false;
            self.fired_ready = false;
            for owner in self.delayed.values_mut() {
                owner.gap();
            }
        }
        if row.coverage != EventFeedCoverage::Complete || row.failed {
            self.touched.all = true;
            for owner in self.delayed.values_mut() {
                owner.gap();
            }
        }
        if let Some((first, _)) = row.sequences
            && self.sequence.is_some_and(|last| first <= last)
        {
            return Err(invalid("script state occurrence order differs"));
        }
        let mut baselines = (false, false);
        if let Err((at, sequence, error)) =
            self.steps(row.read_hour, plan, sure, visit, &mut baselines)
        {
            self.sequence = Some(sequence);
            self.restore_cancelled(plan, at);
            return Err(error);
        }
        if let Some((_, last)) = row.sequences {
            self.sequence = Some(last);
        }
        let (pending_baseline, fired_baseline) = baselines;
        if row.coverage == EventFeedCoverage::Unavailable
            || row.failed
            || row.script_refusals != 0
            || row.coverage == EventFeedCoverage::Partial
        {
            self.touched.all = true;
        }
        if row.coverage == EventFeedCoverage::Unavailable || row.failed {
            for owner in self.decisions.values_mut() {
                owner.gap();
            }
            self.pending_ready = false;
            self.fired_ready = false;
            for owner in self.delayed.values_mut() {
                owner.gap();
            }
        }
        if row.script_refusals != 0 {
            for owner in self.decisions.values_mut() {
                owner.gap();
            }
        }
        if row.coverage == EventFeedCoverage::Partial {
            for owner in self.decisions.values_mut() {
                owner.partial(row.read_hour);
            }
            self.pending_ready &= pending_baseline;
            self.fired_ready &= fired_baseline;
            for owner in self.delayed.values_mut() {
                owner.partial(row.read_hour);
            }
        }
        self.hour = Some(row.read_hour);
        self.stamp();
        Ok(())
    }
    fn steps(
        &mut self,
        read_hour: i32,
        plan: &impl Planned,
        sure: bool,
        visit: &mut impl FnMut(&super::decisions::DecisionState, Change<'_>) -> io::Result<()>,
        (pending_baseline, fired_baseline): &mut (bool, bool),
    ) -> Result<(), (usize, u64, io::Error)> {
        let mut decided: Option<Run<'_>> = None;
        let mut timed: Option<((u32, u32), &mut delayed::Owner)> = None;
        for index in 0..plan.len() {
            let (step, occurrence) = plan.step(index);
            let at = step.event as usize;
            let fail = |error| (at, occurrence.sequence, error);
            let event = occurrence.event;
            let Some(script) = event.script else {
                continue;
            };
            let Some(change) = script.change else {
                continue;
            };
            use EventFeedScriptChange::*;
            match change {
                PendingBaseline | PendingStored { .. } | PendingReady | PendingRemoved => {
                    self.touched.pending = true;
                }
                FiredBaseline | FiredMember | FiredRemoved | FiredReady => {
                    self.touched.fired = true;
                }
                _ => {}
            }
            match change {
                Decision(change) => {
                    let write = step.flags & TARGETED != 0
                        && step.flags & REWRITE == 0
                        && !(sure && step.flags & WRITTEN != 0);
                    if step.flags & (QUIET | CANCELLED) == QUIET | CANCELLED && !write {
                        continue;
                    }
                    if decided
                        .as_ref()
                        .is_none_or(|run| run.key.0 != event.actor.id)
                    {
                        let key = owner_key(&self.decisions, event.actor);
                        let made = !self.decisions.contains_key(&key);
                        decided = Some(Run {
                            key,
                            made,
                            touched: false,
                            owner: self.decisions.entry(key).or_default(),
                        });
                    }
                    let run = decided.as_mut().expect("a reduced decision owner");
                    let before = (!run.made).then(|| (run.owner.country, run.owner.complete()));
                    run.made = false;
                    let cancelled = step.flags & CANCELLED != 0;
                    run.owner
                        .apply(read_hour, occurrence, script, change, write, cancelled)
                        .map_err(fail)?;
                    if !run.touched
                        && (change.operation != Operation::Rebuild
                            || before != Some((run.owner.country, run.owner.complete())))
                    {
                        self.touched.decisions.insert(run.key);
                        run.touched = true;
                    }
                    visit(&*run.owner, occurrence).map_err(fail)?;
                }
                PendingBaseline => {
                    self.pending.clear();
                    self.pending_version.change();
                    self.pending_ready = false;
                    self.pending_fault = false;
                    self.pending_building = true;
                }
                PendingStored { due_hour } => {
                    if script.token_unrecorded || script.scope_unrecorded || script.scope_len == 0 {
                        self.pending_fault = true;
                        self.pending_ready = false;
                        continue;
                    }
                    let scopes = occurrence.scopes(script);
                    allocation::reserve_exact(&mut self.pending, 1).map_err(fail)?;
                    self.pending.push(PendingEvent {
                        instance: script
                            .instance
                            .ok_or_else(|| fail(invalid("pending event has no instance")))?,
                        definition: occurrence.identity(script).map_err(fail)?,
                        originator: event.actor,
                        due_hour,
                        scopes: allocation::copy_vec(scopes).map_err(fail)?,
                    });
                    self.pending_version.change();
                }
                PendingReady => {
                    if !self.pending_building {
                        return Err(fail(invalid("pending registry completion has no baseline")));
                    }
                    self.pending_building = false;
                    self.pending_ready = !self.pending_fault;
                    *pending_baseline = true;
                }
                PendingRemoved => {
                    let instance = script
                        .instance
                        .ok_or_else(|| fail(invalid("pending removal has no instance")))?;
                    if let Some(index) =
                        self.pending.iter().position(|row| row.instance == instance)
                    {
                        self.pending.swap_remove(index);
                        self.pending_version.change();
                    } else if self.pending_ready {
                        self.pending_fault = true;
                        self.pending_ready = false;
                    }
                }
                FiredBaseline => {
                    self.fired.clear();
                    self.fired_version.change();
                    self.fired_ready = false;
                    self.fired_fault = false;
                    self.fired_building = true;
                }
                FiredMember => {
                    if script.token_unrecorded {
                        self.fired_fault = true;
                        self.fired_ready = false;
                        continue;
                    }
                    allocation::reserve_exact(&mut self.fired, 1).map_err(fail)?;
                    self.fired.push(occurrence.identity(script).map_err(fail)?);
                    self.fired_version.change();
                }
                FiredRemoved => {
                    if script.token_unrecorded {
                        self.fired_fault = true;
                        self.fired_ready = false;
                        continue;
                    }
                    let removed = occurrence.identity(script).map_err(fail)?;
                    if let Some(index) = self.fired.iter().position(|member| *member == removed) {
                        self.fired.remove(index);
                        self.fired_version.change();
                    } else if self.fired_ready {
                        self.fired_fault = true;
                        self.fired_ready = false;
                    }
                }
                FiredReady => {
                    if !self.fired_building {
                        return Err(fail(invalid("fired registry completion has no baseline")));
                    }
                    self.fired_building = false;
                    self.fired_ready = !self.fired_fault;
                    *fired_baseline = true;
                }
                DelayedBaseline
                | DelayedReady
                | DelayedEmpty
                | DelayedStored { .. }
                | DelayedAdvance { .. }
                | DelayedRemoved { .. }
                | DelayedRefused => {
                    if timed
                        .as_ref()
                        .is_none_or(|(key, _)| key.0 != event.target.id)
                    {
                        let key = owner_key(&self.delayed, event.target);
                        self.touched.delayed.insert(key);
                        timed = Some((key, self.delayed.entry(key).or_default()));
                    }
                    let (_, owner) = timed.as_mut().expect("a reduced delayed-event owner");
                    owner
                        .apply(read_hour, occurrence, script, change)
                        .map_err(fail)?;
                }
            }
        }
        Ok(())
    }
    fn restore_cancelled(&mut self, plan: &impl Planned, at: usize) {
        for index in 0..plan.len() {
            let (step, occurrence) = plan.step(index);
            if step.event as usize >= at {
                break;
            }
            if step.flags & CANCELLED == 0 || step.cancelled as usize <= at {
                continue;
            }
            let event = occurrence.event;
            let Some(script) = event.script else {
                continue;
            };
            let Some(EventFeedScriptChange::Decision(change)) = script.change else {
                continue;
            };
            let token = occurrence.token(script);
            let key = owner_key(&self.decisions, event.actor);
            if let Some(owner) = self.decisions.get_mut(&key) {
                owner.candidate(token, event, script, change);
            }
        }
    }
    fn stamp(&mut self) {
        let clock = &mut self.clock;
        self.pending_version.stamp(clock);
        self.fired_version.stamp(clock);
        if self.touched.all {
            for owner in self.decisions.values_mut() {
                owner.version.stamp(clock);
            }
            for owner in self.delayed.values_mut() {
                owner.version.stamp(clock);
            }
            return;
        }
        for key in &self.touched.decisions {
            if let Some(owner) = self.decisions.get_mut(key) {
                owner.version.stamp(clock);
            }
        }
        for key in &self.touched.delayed {
            if let Some(owner) = self.delayed.get_mut(key) {
                owner.version.stamp(clock);
            }
        }
    }
}
fn owner_key<T>(owners: &BTreeMap<(u32, u32), T>, country: EventFeedCountry) -> (u32, u32) {
    owners
        .range((country.id, 0)..=(country.id, u32::MAX))
        .next()
        .map_or((country.id, country.instance), |(key, _)| *key)
}

mod owner_pairs {
    use super::*;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer, T: Serialize>(
        map: &BTreeMap<(u32, u32), T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(map.iter())
    }
    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<(u32, u32), T>, D::Error> {
        Ok(Vec::<((u32, u32), T)>::deserialize(deserializer)?
            .into_iter()
            .collect())
    }
}
