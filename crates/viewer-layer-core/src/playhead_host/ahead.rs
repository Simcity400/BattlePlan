use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use playhead::Step;
use recording::{Generation, LineId, Revision};
use replay_data::{Hour, rows::TableId};
use viewer_unit_reads::counter_move::MovedHours;

use super::at_hour::{HourTables, Moved, Reading};
use super::lock;
use super::mirror::Mirror;
use crate::layers::{Moving, Read};

pub const STRIDES: [Hour; 12] = [1, 2, 3, 4, 6, 8, 12, 24, 48, 72, 96, 120];
const DEPTH: usize = 6;

pub fn stride(speed: f64, frame_rate: f64) -> Hour {
    if !(speed > 0.0) || !(frame_rate > 0.0) {
        return 1;
    }
    let per_frame = speed / frame_rate;
    STRIDES
        .iter()
        .copied()
        .find(|&step| f64::from(step) >= per_frame - 1e-9)
        .unwrap_or(*STRIDES.last().expect("strides"))
}

pub fn boosted_stride(base: Hour, boost: u8) -> Hour {
    if boost == 0 {
        return base.max(1);
    }
    let start = STRIDES
        .iter()
        .position(|&step| step >= base)
        .unwrap_or(STRIDES.len() - 1);
    STRIDES[(start + usize::from(boost)).min(STRIDES.len() - 1)]
}

pub fn on_grid(hour: Hour, step: Hour) -> Hour {
    let (hour, step) = (i64::from(hour), i64::from(step.max(1)));
    Hour::try_from(hour - (hour - (step - 1)).rem_euclid(step)).unwrap_or(Hour::MIN)
}

pub fn next_grid(hour: Hour, step: Hour, last: Hour) -> Option<Hour> {
    if hour >= last {
        return None;
    }
    let step = step.max(1);
    let base = on_grid(hour, step);
    let next = if base > hour { base } else { base.saturating_add(step) };
    Some(next.min(last))
}

pub(super) struct Prepared {
    pub from: Hour,
    pub to: Hour,
    pub step: Arc<Step>,
    pub resets: Vec<Box<Mirror>>,
    pub reset_indices: Vec<usize>,
    pub moved: Option<MovedHours>,
    pub tables: BTreeSet<usize>,
    pub snapshot: bool,
}

struct Config {
    revision: Revision,
    line: LineId,
    declared: BTreeMap<usize, Read>,
    moving: Vec<Moving>,
    stride: Hour,
}

impl Config {
    fn same(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.line == other.line
            && self.stride == other.stride
            && self.declared == other.declared
            && same_moving(&self.moving, &other.moving)
    }
}

fn same_moving(a: &[Moving], b: &[Moving]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.table, x.province) == (y.table, y.province))
}

struct State {
    active: bool,
    stop: bool,
    ticket: u64,
    anchor: Hour,
    last: Hour,
    config: Option<Config>,
    building: Option<Hour>,
    ready: VecDeque<Prepared>,
    tail: Option<Hour>,
    generation: Generation,
    blocked: bool,
    snapshot_first: bool,
    produced: u64,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    done: Condvar,
}

struct Worker {
    tables: HourTables,
    declared: BTreeMap<usize, Read>,
    seeded_ticket: u64,
    at: Option<Hour>,
}

impl Worker {
    fn new(reading: Reading) -> Self {
        Self { tables: reading.secondary_tables(), declared: BTreeMap::new(), seeded_ticket: 0, at: None }
    }

    fn release_while_paused(&mut self) {
        if !self.declared.is_empty() || self.at.is_some() {
            self.tables.clear_for_pause();
            self.declared.clear();
            self.seeded_ticket = 0;
            self.at = None;
        }
    }

    fn step_once(&mut self, shared: &Shared) -> bool {
        let job = {
            let mut state = lock(&shared.state);
            if state.stop || !state.active || state.blocked || state.ready.len() >= DEPTH {
                return false;
            }
            let (stride, declared, moving) = match state.config.as_ref() {
                Some(config) => (config.stride, config.declared.clone(), config.moving.clone()),
                None => return false,
            };
            let ticket = state.ticket;
            let from = state.tail.unwrap_or(state.anchor);
            let snapshot = state.snapshot_first && from == state.anchor;
            let Some(next) = next_grid(from, stride, state.last) else {
                state.blocked = true;
                return false;
            };
            state.building = Some(next);
            (ticket, state.anchor, from, next, snapshot, declared, moving, state.generation.clone())
        };
        let (ticket, anchor, from, next, snapshot, declared, moving, generation) = job;
        let result = self.build(ticket, anchor, from, next, snapshot, &declared, &moving, &generation);
        let mut state = lock(&shared.state);
        state.building = None;
        if state.ticket == ticket {
            match result {
                Some(prepared) => {
                    if prepared.snapshot {
                        state.snapshot_first = false;
                    }
                    state.tail = Some(prepared.to);
                    state.ready.push_back(prepared);
                    state.produced += 1;
                }
                None => {
                    state.blocked = true;
                }
            }
        }
        shared.done.notify_all();
        true
    }

    #[expect(clippy::too_many_arguments, reason = "ticket, anchor, span bounds, snapshot flag, essential declaration, moving list and generation are one look-ahead step")]
    fn build(&mut self, ticket: u64, anchor: Hour, from: Hour, next: Hour, snapshot: bool, declared: &BTreeMap<usize, Read>, moving: &[Moving], generation: &Generation) -> Option<Prepared> {
        if self.declared != *declared {
            self.tables.declare(declared);
            self.tables.declare_interest();
            self.declared = declared.clone();
            self.seeded_ticket = 0;
            self.at = None;
        }
        if self.seeded_ticket != ticket || self.at != Some(from) {
            if self.at != Some(anchor) {
                self.tables.advance_with(anchor, generation, None, &mut (), None, &[], false).ok()?;
                self.at = Some(anchor);
            }
            self.seeded_ticket = ticket;
            if from != anchor {
                return None;
            }
        }
        let table_set: BTreeSet<usize> = declared.keys().copied().collect();
        let all_mirrors = |tables: &HourTables| {
            let mirrors = tables.mirrors();
            let mut resets = Vec::with_capacity(declared.len());
            let mut reset_indices = Vec::with_capacity(declared.len());
            for &index in declared.keys() {
                if let Some(&table) = TableId::ALL.get(index)
                    && let Some(mirror) = mirrors.get(table)
                {
                    resets.push(Box::new(mirror.clone()));
                    reset_indices.push(index);
                }
            }
            (resets, reset_indices)
        };
        match self.tables.advance_with(next, generation, None, &mut (), Some(&table_set), moving, false).ok()? {
            Moved::Same => {
                self.at = Some(next);
                let (resets, reset_indices) = if snapshot { all_mirrors(&self.tables) } else { (Vec::new(), Vec::new()) };
                Some(Prepared {
                    from,
                    to: next,
                    step: Arc::new(Step::made(self.tables.seek(), from + 1, next, Vec::new(), Vec::new())),
                    resets,
                    reset_indices,
                    moved: Some(MovedHours::default()),
                    tables: table_set,
                    snapshot,
                })
            }
            Moved::Step { step, reset, behind, moved, .. } if behind.is_empty() => {
                self.at = Some(next);
                if snapshot {
                    let (resets, reset_indices) = all_mirrors(&self.tables);
                    return Some(Prepared {
                        from,
                        to: next,
                        step: Arc::new(Step::made(self.tables.seek(), from + 1, next, Vec::new(), Vec::new())),
                        resets,
                        reset_indices,
                        moved,
                        tables: table_set,
                        snapshot: true,
                    });
                }
                let mirrors = self.tables.mirrors();
                let mut resets = Vec::with_capacity(reset.len());
                let mut reset_indices = Vec::with_capacity(reset.len());
                for index in reset {
                    if let Some(&table) = TableId::ALL.get(index)
                        && let Some(mirror) = mirrors.get(table)
                    {
                        resets.push(Box::new(mirror.clone()));
                        reset_indices.push(index);
                    }
                }
                Some(Prepared { from, to: next, step, resets, reset_indices, moved, tables: table_set, snapshot: false })
            }
            Moved::Whole { behind } if snapshot && behind.is_empty() => {
                self.at = Some(next);
                let (resets, reset_indices) = all_mirrors(&self.tables);
                Some(Prepared {
                    from,
                    to: next,
                    step: Arc::new(Step::made(self.tables.seek(), from + 1, next, Vec::new(), Vec::new())),
                    resets,
                    reset_indices,
                    moved: None,
                    tables: table_set,
                    snapshot: true,
                })
            }
            Moved::Whole { .. } | Moved::Step { .. } => {
                self.at = None;
                None
            }
        }
    }
}

pub(super) struct LookAhead {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    #[cfg(test)]
    manual: Option<Worker>,
}

impl LookAhead {
    pub(super) fn spawn(reading: Reading, last: Hour) -> Self {
        let shared = Self::shared(last);
        let worker_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("map-look-ahead".to_owned())
            .spawn(move || {
                viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Worker);
                let mut worker = Worker::new(reading);
                loop {
                    if worker.step_once(&worker_shared) {
                        continue;
                    }
                    let mut state = lock(&worker_shared.state);
                    while !state.stop && (!state.active || state.blocked || state.ready.len() >= DEPTH) {
                        if !state.active {
                            drop(state);
                            worker.release_while_paused();
                            state = lock(&worker_shared.state);
                            if state.stop || state.active {
                                break;
                            }
                        }
                        state = worker_shared.wake.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
                    }
                    if state.stop {
                        return;
                    }
                }
            })
            .ok();
        Self {
            shared,
            thread,
            #[cfg(test)]
            manual: None,
        }
    }

    #[cfg(test)]
    pub(super) fn manual(reading: Reading, last: Hour) -> Self {
        Self { shared: Self::shared(last), thread: None, manual: Some(Worker::new(reading)) }
    }

    fn shared(last: Hour) -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::new(State {
                active: false,
                stop: false,
                ticket: 1,
                anchor: last,
                last,
                config: None,
                building: None,
                ready: VecDeque::new(),
                tail: None,
                generation: Generation::new(1),
                blocked: false,
                snapshot_first: false,
                produced: 0,
            }),
            wake: Condvar::new(),
            done: Condvar::new(),
        })
    }

    #[cfg(test)]
    pub(super) fn pump(&mut self) -> bool {
        self.manual.as_mut().is_some_and(|worker| worker.step_once(&self.shared))
    }

    #[cfg(test)]
    pub(super) fn produced(&self) -> u64 {
        lock(&self.shared.state).produced
    }

    pub(super) fn pause(&self) {
        let mut state = lock(&self.shared.state);
        if !state.active && state.ready.is_empty() && state.building.is_none() {
            return;
        }
        state.active = false;
        state.ticket += 1;
        let ticket = state.ticket;
        state.generation.move_to(ticket);
        state.ready.clear();
        state.tail = None;
        state.blocked = false;
        state.snapshot_first = false;
        self.shared.wake.notify_one();
    }

    #[expect(clippy::too_many_arguments, reason = "revision, line, anchor, cadence stride, declaration, moving list and snapshot policy define one look-ahead stream")]
    pub(super) fn follow(&self, revision: Revision, line: LineId, anchor: Hour, stride: Hour, declared: &BTreeMap<usize, Read>, moving: &[Moving], snapshot_first: bool) {
        let mut state = lock(&self.shared.state);
        let next_config = Config { revision, line, declared: declared.clone(), moving: moving.to_vec(), stride: stride.max(1) };
        let same = state.active && state.config.as_ref().is_some_and(|held| held.same(&next_config));
        if same {
            if let Some(pos) = state.ready.iter().position(|item| item.to == anchor) {
                state.ready.drain(..=pos);
            }
            let snapshot_ok = !snapshot_first
                || state.ready.front().is_some_and(|front| front.from == anchor && front.snapshot)
                || (state.ready.is_empty() && state.snapshot_first && state.tail.unwrap_or(state.anchor) == anchor);
            let continuous = snapshot_ok
                && (state.ready.front().is_some_and(|front| front.from == anchor)
                    || (state.ready.is_empty() && state.tail.unwrap_or(state.anchor) == anchor)
                    || (state.ready.is_empty()
                        && state.building.is_some()
                        && state.building == next_grid(anchor, stride.max(1), state.last)));
            if continuous {
                state.anchor = anchor;
                if state.ready.len() < DEPTH && !state.blocked {
                    self.shared.wake.notify_one();
                }
                return;
            }
        }
        state.ticket += 1;
        let ticket = state.ticket;
        state.generation.move_to(ticket);
        state.active = true;
        state.anchor = anchor;
        state.config = Some(next_config);
        state.ready.clear();
        state.tail = None;
        state.blocked = false;
        state.snapshot_first = snapshot_first;
        self.shared.wake.notify_one();
    }

    #[expect(clippy::too_many_arguments, reason = "revision, line, span, cadence stride, declaration, moving list, snapshot requirement and optional deadline define one cache lookup")]
    pub(super) fn take(
        &self,
        revision: Revision,
        line: LineId,
        from: Hour,
        to: Hour,
        stride: Hour,
        declared: &BTreeMap<usize, Read>,
        moving: &[Moving],
        require_snapshot: bool,
        deadline: Option<Instant>,
    ) -> Option<Vec<Prepared>> {
        let mut state = lock(&self.shared.state);
        loop {
            let matches = state.active
                && state.config.as_ref().is_some_and(|config| {
                    config.revision == revision
                        && config.line == line
                        && config.stride == stride.max(1)
                        && config.declared == *declared
                        && same_moving(&config.moving, moving)
                });
            if !matches {
                return None;
            }
            if let Some(count) = prefix_reaching(&state.ready, from, to, require_snapshot) {
                let drained: Vec<Prepared> = state.ready.drain(..count).collect();
                state.anchor = to;
                if state.ready.is_empty() {
                    state.tail = Some(to);
                }
                self.shared.wake.notify_one();
                return Some(drained);
            }
            let can_satisfy = !require_snapshot
                || state.ready.front().is_some_and(|first| first.snapshot)
                || (state.ready.is_empty() && state.snapshot_first);
            let wait_for = can_satisfy.then(|| state.building.filter(|&hour| hour <= to && self.thread.is_some())).flatten();
            if wait_for.is_none() {
                return None;
            }
            let remaining = match deadline {
                Some(until) => until.checked_duration_since(Instant::now())?,
                None => Duration::from_millis(4),
            };
            let slice = remaining.min(Duration::from_millis(4));
            if slice.is_zero() {
                return None;
            }
            let (next_state, timed) = self.shared.done.wait_timeout(state, slice).unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next_state;
            if timed.timed_out() && prefix_reaching(&state.ready, from, to, require_snapshot).is_none() {
                return None;
            }
        }
    }
}

fn prefix_reaching(ready: &VecDeque<Prepared>, from: Hour, to: Hour, require_snapshot: bool) -> Option<usize> {
    if require_snapshot && !ready.front().is_some_and(|first| first.snapshot) {
        return None;
    }
    let mut cursor = from;
    for (index, item) in ready.iter().enumerate() {
        if item.from != cursor || item.to > to {
            return None;
        }
        cursor = item.to;
        if cursor == to {
            return Some(index + 1);
        }
    }
    None
}

impl Drop for LookAhead {
    fn drop(&mut self) {
        {
            let mut state = lock(&self.shared.state);
            state.stop = true;
            state.active = false;
            state.ticket += 1;
            let ticket = state.ticket;
            state.generation.move_to(ticket);
            state.ready.clear();
        }
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn discarded_look_ahead_names_reach_the_foreground_after_reseeding() {
    use crate::layers::Text;
    use crate::owned::{Shape, Table};
    use crate::test_support::dual::campaign;
    use replay_columnar::state::Kind;

    let table = TableId::Countries;
    let campaign = campaign(77, &[table], 12);
    let kinds = &campaign.kinds[table.index()];
    let column = kinds.iter().position(|kind| *kind == Kind::Bytes).unwrap();
    let text = Text { table, column };
    let read = Read { columns: vec![column], keyed: true, hourly: true, ..Default::default() };
    let declared = BTreeMap::from([(table.index(), read)]);
    let revision = campaign.reader.revision();
    let line = campaign.line.id;
    let mut foreground = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    foreground.declare(&declared);
    let anchor = foreground.read(0, &Generation::new(0), None).unwrap().get(table).unwrap();
    let mut hourly = Table::from_mirror(anchor, &Shape::new(table, &[], &[]).with_texts(&[column]));
    let mut ahead = LookAhead::manual(foreground.reading(), 11);
    ahead.follow(revision, line, 0, 12, &declared, &[], false);
    assert!(ahead.pump());
    ahead.pause();
    ahead.manual.as_mut().unwrap().release_while_paused();
    ahead.follow(revision, line, 0, 12, &declared, &[], false);
    assert!(ahead.pump());
    let prepared = ahead.take(revision, line, 0, 11, 12, &declared, &[], false, None).unwrap().pop().unwrap();
    assert!(prepared.resets.is_empty());
    let hours = prepared.step.hours_of(table.index());
    assert!(!hours.is_empty());
    for changes in hours {
        hourly.step(changes);
    }
    foreground.apply_prepared(11, &prepared.step, prepared.resets, &mut (), &prepared.tables);
    let shown = foreground.mirrors().get(table).unwrap();
    let expected = campaign.old_mirror(table, &[column], true, 11);
    assert_eq!(shown.differs_by_key(&expected, kinds), None);
    for slot in shown.rows() {
        assert_eq!(hourly.named_text(text, slot).unwrap().value(), shown.text(text, slot).value().and_then(|id| shown.string(id)));
    }
}

#[test]
fn boosted_stride_scales_smoothly_for_slow_machines_at_1440_hours_per_second() {
    assert_eq!(stride(1440.0, 60.0), 24);
    assert_eq!(stride(1440.0, 30.0), 48);
    assert_eq!(stride(1440.0, 20.0), 72);
    assert_eq!(boosted_stride(24, 0), 24);
    assert_eq!(boosted_stride(24, 1), 48);
    assert_eq!(boosted_stride(24, 2), 72);
    assert_eq!(boosted_stride(24, 3), 96);
    assert_eq!(boosted_stride(24, 4), 120);
    assert_eq!(boosted_stride(24, 9), 120);
}
