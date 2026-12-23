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

pub(crate) fn boosted_stride(base: Hour, boost: u8) -> Hour {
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

pub(crate) fn next_grid(hour: Hour, step: Hour, last: Hour) -> Option<Hour> {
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
    fn matches(&self, revision: Revision, line: LineId, stride: Hour, declared: &BTreeMap<usize, Read>, moving: &[Moving]) -> bool {
        self.revision == revision
            && self.line == line
            && self.stride == stride
            && self.declared == *declared
            && same_moving(&self.moving, moving)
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
    warm_dir: Option<Vec<(recording::TableId, recording::Field)>>,
    warmed_declared: Option<BTreeMap<usize, Read>>,
    dir_cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl State {
    fn restart(&mut self) {
        self.ticket += 1;
        self.generation.move_to(self.ticket);
        self.ready.clear();
    }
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
                self.tables.advance_with(anchor, generation, None, &mut (), None, &[], false, &mut || Ok(())).ok()?;
                self.at = Some(anchor);
            }
            self.seeded_ticket = ticket;
            if from != anchor {
                return None;
            }
        }
        let table_set: BTreeSet<usize> = declared.keys().copied().collect();
        let whole = |tables: &HourTables, table_set: BTreeSet<usize>, moved: Option<MovedHours>, snapshot: bool| {
            let (mut resets, mut reset_indices) = (Vec::new(), Vec::new());
            if snapshot {
                let mirrors = tables.mirrors();
                (resets, reset_indices) = (Vec::with_capacity(declared.len()), Vec::with_capacity(declared.len()));
                for &index in declared.keys() {
                    if let Some(&table) = TableId::ALL.get(index)
                        && let Some(mirror) = mirrors.get(table)
                    {
                        resets.push(Box::new(mirror.clone()));
                        reset_indices.push(index);
                    }
                }
            }
            Prepared { from, to: next, step: Arc::new(Step::made(tables.seek(), from + 1, next, Vec::new(), Vec::new())), resets, reset_indices, moved, tables: table_set, snapshot }
        };
        match self.tables.advance_with(next, generation, None, &mut (), Some(&table_set), moving, false, &mut || Ok(())).ok()? {
            Moved::Same => {
                self.at = Some(next);
                Some(whole(&self.tables, table_set, Some(MovedHours::default()), snapshot))
            }
            Moved::Step { step, reset, behind, moved, .. } if behind.is_empty() => {
                self.at = Some(next);
                if snapshot {
                    return Some(whole(&self.tables, table_set, moved, true));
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
                Some(whole(&self.tables, table_set, None, true))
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
                            let pending_dir = state.warm_dir.take();
                            let dir_cancel = Arc::clone(&state.dir_cancel);
                            drop(state);
                            worker.release_while_paused();
                            if let Some(cols) = pending_dir {
                                worker.tables.reader().warm_directory(worker.tables.line(), &cols, &dir_cancel);
                                if dir_cancel.load(std::sync::atomic::Ordering::Acquire) {
                                    let mut st = lock(&worker_shared.state);
                                    st.warmed_declared = None;
                                }
                            }
                            state = lock(&worker_shared.state);
                            if state.stop || state.active || state.warm_dir.is_some() {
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
        }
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
                warm_dir: None,
                warmed_declared: None,
                dir_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            }),
            wake: Condvar::new(),
            done: Condvar::new(),
        })
    }

    pub(super) fn warm_directory(&self, declared: &BTreeMap<usize, Read>) {
        let mut state = lock(&self.shared.state);
        if state.active || state.warmed_declared.as_ref() == Some(declared) {
            return;
        }
        let mut cols = Vec::new();
        for (&index, read) in declared {
            let Some(&table) = TableId::ALL.get(index) else { continue };
            let rec_table = recording::TableId::from(table);
            cols.push((rec_table, recording::Field::Alive));
            for &col in &read.columns {
                if let Ok(col_u16) = u16::try_from(col) {
                    cols.push((rec_table, recording::Field::Value(col_u16)));
                }
            }
        }
        state.warmed_declared = Some(declared.clone());
        state.dir_cancel.store(false, std::sync::atomic::Ordering::Release);
        state.warm_dir = Some(cols);
        self.shared.wake.notify_one();
    }

    pub(super) fn cancel_directory_warm(&self) {
        let state = lock(&self.shared.state);
        state.dir_cancel.store(true, std::sync::atomic::Ordering::Release);
    }

    pub(super) fn pause(&self) {
        let mut state = lock(&self.shared.state);
        if !state.active && state.ready.is_empty() && state.building.is_none() {
            return;
        }
        state.active = false;
        state.restart();
        state.tail = None;
        state.blocked = false;
        state.snapshot_first = false;
        self.shared.wake.notify_one();
    }

    #[expect(clippy::too_many_arguments, reason = "revision, line, anchor, cadence stride, declaration, moving list and snapshot policy define one look-ahead stream")]
    pub(super) fn follow(&self, revision: Revision, line: LineId, anchor: Hour, stride: Hour, declared: &BTreeMap<usize, Read>, moving: &[Moving], snapshot_first: bool) {
        let mut state = lock(&self.shared.state);
        state.dir_cancel.store(true, std::sync::atomic::Ordering::Release);
        if state.active && state.config.as_ref().is_some_and(|held| held.matches(revision, line, stride.max(1), declared, moving)) {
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
        state.restart();
        state.active = true;
        state.anchor = anchor;
        state.config = Some(Config { revision, line, declared: declared.clone(), moving: moving.to_vec(), stride: stride.max(1) });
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
            if !(state.active && state.config.as_ref().is_some_and(|config| config.matches(revision, line, stride.max(1), declared, moving))) {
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
            state.dir_cancel.store(true, std::sync::atomic::Ordering::Release);
            state.restart();
        }
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
