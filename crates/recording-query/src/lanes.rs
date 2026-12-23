use std::collections::HashMap;
use std::sync::Arc;

use crate::interest::Interests;
use crate::plane::{Changes, Plane, Undo, Width, width};
use crate::source::{Chunks, Epoch, EpochEntry, Start};
use crate::{ColumnId, Hour, Kind, Refusal, RunId};

pub type LaneKey = (RunId, ColumnId, Chunks);

#[derive(Debug)]
struct Run {
    epoch: Hour,
    first: Hour,
    last: Hour,
    changes: Changes,
}

impl Run {
    fn new(epoch: Hour, first: Hour, last: Hour, changes: Changes) -> Arc<Self> {
        Arc::new(Self { epoch, first, last, changes })
    }

    fn covers(&self, epoch: Hour, low: Hour, high: Hour) -> bool {
        self.epoch == epoch && self.first <= low && high <= self.last
    }

    fn bytes(&self) -> u64 {
        self.changes.held() as u64
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Stay {
    first: Hour,
    last: Hour,
    keys: u32,
    changes: u32,
    beside: u32,
    long: bool,
}

const DAY: Hour = 24;
const LOOKS_TO_KEEP: i64 = 16;

impl Stay {
    pub fn of(entry: &EpochEntry, kind: Kind) -> Self {
        Self { first: entry.first, last: entry.last, keys: entry.keys, changes: entry.changes, beside: entry.changes, long: matches!(width(kind), Width::Var) }
    }

    pub fn beside(self, busiest: u32) -> Self {
        Self { beside: busiest.max(self.changes), ..self }
    }

    fn rows(&self) -> u32 {
        self.keys.max(crate::CHUNK)
    }

    fn reach(&self) -> i64 {
        const SHARE_OF_JUMP: i64 = 64;
        let span = i64::from(self.last) - i64::from(self.first);
        let looks = i64::from(self.rows()) + i64::from(self.beside);
        let kept = looks / (LOOKS_TO_KEEP * SHARE_OF_JUMP);
        if kept >= i64::from(self.beside) { span } else { span * kept / i64::from(self.beside) }
    }

    fn walks(&self, from: Hour, to: Hour) -> bool {
        let span = i64::from(self.last.abs_diff(self.first)).max(1);
        from < to && i64::from(self.beside) * i64::from(to.abs_diff(from)) / span * LOOKS_TO_KEEP <= i64::from(self.keys)
    }

    fn side(&self) -> i64 {
        if self.whole() {
            self.reach()
        } else if self.long {
            0
        } else {
            (self.reach() + 1) / 2
        }
    }

    fn whole(&self) -> bool {
        self.reach() >= i64::from(self.last) - i64::from(self.first)
    }

    pub(crate) fn is_glimpse(&self, after: Hour, through: Hour) -> bool {
        i64::from(through.abs_diff(after)) * 2 < i64::from(self.last.abs_diff(self.first))
    }

    pub fn around(&self, after: Hour, through: Hour, kept: Option<&Epoch>) -> (Hour, Hour) {
        let beside = kept.and_then(|kept| {
            let held = i64::from(kept.last.abs_diff(kept.first));
            let near = i64::from(kept.first) - held <= i64::from(through) && i64::from(after) <= i64::from(kept.last) + held;
            near.then_some(if self.outgrown(kept.changes.held(), kept.snapshot.held()) { held / 2 } else { held })
        });
        let side = beside.unwrap_or(0).max(self.reach());
        (self.clip(i64::from(after) - side), self.clip(i64::from(through) + side))
    }

    fn outgrown(&self, run: usize, plane: usize) -> bool {
        self.long && run > plane
    }

    fn clip(&self, hour: i64) -> Hour {
        hour.clamp(i64::from(self.first), i64::from(self.last)) as Hour
    }
}

#[derive(Debug)]
struct Buffer {
    plane: Arc<Plane>,
    epoch: Option<Hour>,
    hour: Hour,
    used: u64,
    followed: Option<Follow>,
    undo: Undo,
    undo_from: Hour,
    ahead: i64,
}

impl Buffer {
    fn fresh(kind: Kind) -> Self {
        Self { plane: Arc::new(Plane::new(kind)), epoch: None, hour: Hour::MIN, used: 0, followed: None, undo: Undo::new(kind), undo_from: Hour::MIN, ahead: 0 }
    }

    fn free(&self) -> bool {
        Arc::strong_count(&self.plane) == 1 && Arc::weak_count(&self.plane) == 0
    }

    fn cost(&self, stay: &Stay, hour: Hour) -> u64 {
        match self.epoch {
            Some(epoch) if epoch == stay.first => if self.hour == hour || stay.changes == 0 { 0 } else { 1 + u64::from(self.hour.abs_diff(hour)) },
            Some(epoch) if epoch < stay.first && self.hour <= stay.first => 2 + u64::from(self.hour.abs_diff(hour)),
            _ => u64::MAX,
        }
    }

    fn plane(&mut self) -> &mut Plane {
        Arc::get_mut(&mut self.plane).expect("a buffer is moved only while no answer holds it")
    }

    fn forget(&mut self) {
        self.epoch = None;
        self.undo.clear();
    }

    fn track(&mut self, from: Hour, to: Hour, events: bool) {
        let plane = self.plane();
        plane.track(Some((from, to)));
        plane.track_events(events.then_some((from, to)));
    }

    fn forward(&mut self, run: &Run, hour: Hour, rows: usize) {
        let range = run.changes.through(self.hour)..run.changes.through(hour);
        let plane = Arc::get_mut(&mut self.plane).expect("a buffer is moved only while no answer holds it");
        plane.apply_with_undo(&run.changes, range, &mut self.undo);
        if let Some(from) = self.undo.forget_beyond(rows) {
            self.undo_from = from;
        }
        self.hour = hour;
    }
}

#[derive(Debug)]
enum Way {
    Here,
    Step,
    Ahead,
    Over { closing: Hour },
    Back,
    Jump,
    After,
}

#[derive(Debug)]
struct Plan {
    buffer: usize,
    stay: Stay,
    hour: Hour,
    events: bool,
    way: Way,
    read: Option<Result<Epoch, Refusal>>,
    closing: Option<Result<Epoch, Refusal>>,
}

#[derive(Debug)]
pub struct Want {
    pub plan: usize,
    pub closing: bool,
    pub low: Hour,
    pub high: Hour,
    pub after: Hour,
    pub through: Hour,
    pub start: Start,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Follow {
    Capped,
    Own,
}

impl Follow {
    fn at(self) -> usize {
        match self {
            Follow::Capped => 0,
            Follow::Own => 1,
        }
    }
}

#[derive(Debug, Default)]
pub struct Lane {
    pub served: Vec<Result<Arc<Plane>, Refusal>>,
    plans: Vec<Plan>,
    buffers: Vec<Buffer>,
    runs: Vec<Arc<Run>>,
    moves: u64,
    kept_when_taken: bool,
    taken_follow: Option<Follow>,
    followed: [u64; 2],
    bytes: u64,
    own: u64,
}

impl Lane {
    pub fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }

    pub fn plan(&mut self, kind: Kind, stay: Stay, hour: Hour, events: bool, follow: Option<Follow>, wants: &mut Vec<Want>, closing: impl FnOnce() -> Option<Stay>) {
        let moves = self.moves;
        if let Some(follow) = follow
            && self.followed[follow.at()] != moves
        {
            self.followed[follow.at()] = moves;
            for buffer in self.buffers.iter_mut().filter(|buffer| buffer.followed == Some(follow)) {
                buffer.followed = None;
            }
        }
        let best = (0..self.buffers.len())
            .filter(|&at| {
                let buffer = &self.buffers[at];
                buffer.used != moves && buffer.free() && (buffer.followed.is_none() || buffer.followed == follow)
            })
            .min_by_key(|&at| (self.buffers[at].cost(&stay, hour), self.buffers[at].used));
        let at = best.unwrap_or_else(|| {
            self.buffers.push(Buffer::fresh(kind));
            self.buffers.len() - 1
        });
        let buffer = &mut self.buffers[at];
        buffer.used = moves;
        buffer.followed = follow.or(buffer.followed);
        let plan = self.plans.len();
        let mut want = |closing: bool, low: Hour, high: Hour, after: Hour, through: Hour| wants.push(Want { plan, closing, low, high, after, through, start: Start::Skipped });
        let here = buffer.hour;
        let further = buffer.ahead.max(stay.reach()).max(i64::from(DAY));
        let near = |far: Hour| i64::from(far.abs_diff(hour)) <= further;
        let way = if buffer.epoch == Some(stay.first) && (here == hour || stay.changes == 0) {
            Way::Here
        } else if buffer.epoch == Some(stay.first) && (if here < hour { self.runs.iter().any(|run| run.covers(stay.first, here, hour)) } else { buffer.undo_from <= hour }) {
            Way::Step
        } else if let Some(before) = self.plans.last().filter(|before| before.stay.first == stay.first && !matches!(before.way, Way::Here | Way::Step) && near(before.hour)) {
            debug_assert!(before.hour <= hour, "a batch asks a lane's hours in rising order");
            if let Some(held) = wants.iter_mut().rev().find(|want| !want.closing) {
                (held.high, held.through) = (held.high.max(hour), held.through.max(hour));
            }
            Way::After
        } else if buffer.epoch == Some(stay.first) && near(here) {
            buffer.ahead = further;
            if here < hour {
                want(false, here, hour, here, stay.clip(i64::from(hour) + further));
                Way::Ahead
            } else {
                want(false, hour, here, stay.clip(i64::from(hour) - further), here);
                Way::Back
            }
        } else if buffer.epoch == Some(stay.first) && stay.walks(here, hour) {
            buffer.ahead = 0;
            want(false, here, hour, here, stay.clip(i64::from(hour) + stay.side()));
            Way::Ahead
        } else if let Some(end) = (buffer.epoch.is_some_and(|epoch| epoch < stay.first) && here <= stay.first && near(here))
            .then(|| if here == stay.first { buffer.epoch.map(|first| Stay { first, last: here, keys: 0, changes: 0, beside: 0, long: false }) } else { follow.and_then(|_| closing()) })
            .flatten()
            .filter(|end| buffer.epoch == Some(end.first) && end.last == stay.first)
        {
            if here < stay.first && !self.runs.iter().any(|run| run.covers(end.first, here, stay.first)) {
                want(true, here, stay.first, here, stay.first);
            }
            buffer.ahead = further;
            want(false, stay.first, hour, stay.first, stay.clip(i64::from(hour) + further));
            Way::Over { closing: end.first }
        } else {
            buffer.ahead = 0;
            let side = stay.side();
            want(false, hour, hour, stay.clip(i64::from(hour) - side), stay.clip(i64::from(hour) + side));
            Way::Jump
        };
        if matches!(way, Way::Jump | Way::Back)
            && let Some(want) = wants.last_mut()
        {
            want.start = Arc::into_inner(std::mem::replace(&mut buffer.plane, Arc::new(Plane::new(kind)))).map_or(Start::Fresh, Start::Into);
        }
        self.plans.push(Plan { buffer: at, stay, hour, events, way, read: None, closing: None });
    }

    pub fn give(&mut self, want: &Want, read: Result<Epoch, Refusal>) {
        let plan = &mut self.plans[want.plan];
        *if want.closing { &mut plan.closing } else { &mut plan.read } = Some(read);
    }

    pub fn land(&mut self) {
        let mut before: Result<usize, Refusal> = Err(Refusal::Late);
        for plan in std::mem::take(&mut self.plans) {
            let at = plan.buffer;
            let done = self.arrive(plan, &before);
            let buffer = &mut self.buffers[at];
            if done.is_err() {
                buffer.forget();
            }
            before = done.clone().map(|()| at);
            self.served.push(done.map(|()| Arc::clone(&buffer.plane)));
        }
    }

    fn prune(&mut self) {
        let buffers = &self.buffers;
        let mut covered = vec![false; buffers.len()];
        self.runs.sort_by_key(|run| std::cmp::Reverse(run.last));
        self.runs.retain(|run| {
            let mut wanted = false;
            for (buffer, covered) in buffers.iter().zip(&mut covered) {
                if !*covered && buffer.epoch == Some(run.epoch) && run.first <= buffer.hour && buffer.hour < run.last {
                    (wanted, *covered) = (true, true);
                }
            }
            wanted
        });
    }

    fn arrive(&mut self, plan: Plan, before: &Result<usize, Refusal>) -> Result<(), Refusal> {
        let Plan { buffer: at, stay, hour, events, way, read, closing } = plan;
        let rows = (stay.rows() as usize).saturating_mul(2);
        let late = || Err(Refusal::Late);
        let here = self.buffers[at].hour;
        let walked = matches!(way, Way::Ahead | Way::Back | Way::Over { .. });
        match way {
            Way::Here => {
                let buffer = &mut self.buffers[at];
                let (from, to) = if stay.changes == 0 { (stay.first, stay.last) } else { (here, hour) };
                buffer.track(from, to, events);
                buffer.hour = hour;
                if stay.changes == 0 {
                    buffer.undo.clear();
                    buffer.undo_from = stay.first;
                }
            }
            Way::Step if hour < here => {
                let buffer = &mut self.buffers[at];
                buffer.track(here, hour, false);
                let plane = Arc::get_mut(&mut buffer.plane).expect("a buffer is moved only while no answer holds it");
                plane.revert_to_hour(&mut buffer.undo, hour);
                buffer.hour = hour;
            }
            Way::Step | Way::Ahead => {
                if let Some(read) = read {
                    let Epoch { first, last, changes, .. } = read?;
                    self.runs.push(Run::new(stay.first, first, last, changes));
                }
                let Some(run) = self.runs.iter().find(|run| run.covers(stay.first, here, hour)).cloned() else { return late() };
                let buffer = &mut self.buffers[at];
                buffer.track(here, hour, events);
                buffer.forward(&run, hour, rows);
            }
            Way::Over { closing: end } => {
                if let Some(closing) = closing {
                    let Epoch { first, last, changes, .. } = closing?;
                    self.runs.push(Run::new(end, first, last, changes));
                }
                if here < stay.first {
                    let Some(run) = self.runs.iter().find(|run| run.covers(end, here, stay.first)).cloned() else { return late() };
                    let buffer = &mut self.buffers[at];
                    buffer.track(here, stay.first, events);
                    buffer.forward(&run, stay.first, rows);
                }
                let Some(read) = read else { return late() };
                let Epoch { first, last, changes, .. } = read?;
                let run = Run::new(stay.first, first, last, changes);
                self.runs.push(Arc::clone(&run));
                let buffer = &mut self.buffers[at];
                buffer.undo.clear();
                buffer.undo_from = stay.first;
                let plane = buffer.plane();
                plane.track_on(stay.first, hour);
                if events {
                    plane.track_events_on(stay.first, hour);
                } else {
                    plane.track_events(None);
                }
                buffer.forward(&run, hour, rows);
            }
            Way::Jump | Way::Back => {
                let Some(read) = read else { return late() };
                let Epoch { first, last, snapshot, changes } = read?;
                let run = Run::new(stay.first, first, last, changes);
                self.runs.push(Arc::clone(&run));
                let buffer = &mut self.buffers[at];
                *buffer.plane() = snapshot;
                buffer.undo.clear();
                (buffer.undo_from, buffer.hour) = (first, first);
                let (from, to) = if stay.changes == 0 { (stay.first, stay.last) } else { (first, hour) };
                buffer.track(from, to, events);
                buffer.forward(&run, hour, usize::MAX);
                if matches!(way, Way::Back) {
                    buffer.track(here, hour, false);
                    let undone = run.changes.through(hour)..run.changes.through(here);
                    buffer.plane().touch(&run.changes.ordinals[undone]);
                }
            }
            Way::After => {
                let before = before.clone()?;
                let source = Arc::clone(&self.buffers[before].plane);
                let from = self.buffers[before].hour;
                let Some(run) = self.runs.iter().find(|run| run.covers(stay.first, from, hour)).cloned() else { return late() };
                let buffer = &mut self.buffers[at];
                buffer.plane().assign(&source);
                buffer.undo.clear();
                (buffer.undo_from, buffer.hour) = (from, from);
                buffer.track(from, hour, events);
                buffer.forward(&run, hour, rows);
            }
        }
        let buffer = &mut self.buffers[at];
        if walked {
            let run = self.runs.last().map_or(0, |run| run.changes.held());
            buffer.ahead = if stay.outgrown(run, buffer.plane.held()) { (buffer.ahead / 2).max(1) } else { (buffer.ahead * 2).min(i64::from(Hour::MAX)) };
        }
        buffer.epoch = Some(stay.first);
        buffer.plane().compact_if_bloated();
        Ok(())
    }

    fn keep(&mut self, keep: fn(Option<Follow>) -> bool) {
        self.buffers.retain(|buffer| keep(buffer.followed));
        self.recount_sizes();
    }

    fn settle(&mut self) {
        let moves = self.moves;
        if let Some(follow) = self.taken_follow {
            self.buffers.retain(|buffer| buffer.followed == Some(follow));
        } else {
            self.buffers.retain(|buffer| buffer.used + 1 >= moves || buffer.followed.is_some());
        }
        self.prune();
        self.recount_sizes();
    }

    fn recount_sizes(&mut self) {
        if self.buffers.is_empty() {
            self.runs.clear();
        }
        let held = |own: bool| -> u64 {
            self.buffers.iter().filter(|buffer| (buffer.followed == Some(Follow::Own)) == own).map(|buffer| buffer.plane.held() as u64 + buffer.undo.held() as u64).sum()
        };
        let runs: u64 = self.runs.iter().map(|run| run.bytes()).sum();
        let (shared, own) = (held(false), held(true));
        (self.bytes, self.own) = if shared == 0 { (0, own + runs) } else { (shared + runs, own) };
    }

    fn sizes(&self) -> [u64; 2] {
        [self.bytes, self.own]
    }

    fn drop_runs(&mut self) {
        self.runs.clear();
        for buffer in &mut self.buffers {
            buffer.undo = Undo::new(buffer.plane.kind);
            buffer.undo_from = buffer.hour;
        }
        self.recount_sizes();
    }
}

#[derive(Default)]
pub struct Lanes {
    tick: u64,
    held: HashMap<LaneKey, (Lane, u64)>,
    interest: Interests,
    bytes: u64,
    kept: u64,
    own: u64,
    kept_own: u64,
}

impl Lanes {
    pub fn begin(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    pub fn keep(&mut self, asker: u64) {
        self.interest.keep(asker);
        self.recount();
    }

    pub fn declare(&mut self, asker: u64, columns: impl IntoIterator<Item = ColumnId>) {
        let released = self.interest.declare(asker, columns);
        self.release(&released);
    }

    pub fn withdraw(&mut self, asker: u64) {
        let released = self.interest.withdraw(asker);
        self.release(&released);
    }

    fn release(&mut self, released: &[ColumnId]) {
        if !released.is_empty() {
            self.held.retain(|(_, column, _), _| released.binary_search(column).is_err());
        }
        self.recount();
    }

    fn recount(&mut self) {
        let (mut bytes, mut kept, mut own, mut kept_own) = (0, 0, 0, 0);
        for (key, (lane, _)) in &self.held {
            if self.interest.kept(&key.1) {
                kept += lane.bytes;
                kept_own += lane.own;
            } else {
                bytes += lane.bytes;
                own += lane.own;
            }
        }
        (self.bytes, self.kept, self.own, self.kept_own) = (bytes, kept, own, kept_own);
    }

    fn count(&mut self, key: &LaneKey, [bytes, own]: [u64; 2], more: bool) {
        let (held, held_own) = if self.interest.kept(&key.1) { (&mut self.kept, &mut self.kept_own) } else { (&mut self.bytes, &mut self.own) };
        for (account, size) in [(held, bytes), (held_own, own)] {
            *account = if more { *account + size } else { account.saturating_sub(size) };
        }
    }

    pub fn interest(&self) -> Vec<ColumnId> {
        self.interest.union()
    }

    pub(crate) fn take_for(&mut self, key: LaneKey, follow: Option<Follow>) -> Lane {
        let kept_when_taken = self.interest.kept(&key.1);
        let Some((slot, _)) = self.held.get_mut(&key) else {
            return Lane { moves: 1, kept_when_taken, taken_follow: follow, ..Lane::default() };
        };
        let before = slot.sizes();
        let extracted = if slot.buffers.iter().all(|buffer| buffer.followed == follow) {
            std::mem::take(&mut slot.buffers)
        } else if slot.buffers.iter().all(|buffer| buffer.followed != follow) {
            Vec::new()
        } else {
            let mut extracted = Vec::new();
            let mut i = 0;
            while i < slot.buffers.len() {
                if slot.buffers[i].followed == follow {
                    extracted.push(slot.buffers.swap_remove(i));
                } else {
                    i += 1;
                }
            }
            extracted
        };
        let moves = match follow {
            None => {
                slot.moves += 1;
                slot.moves
            }
            Some(_) => extracted.iter().map(|buffer| buffer.used).max().unwrap_or(0) + 1,
        };
        let runs = slot.runs.clone();
        let mut served = std::mem::take(&mut slot.served);
        served.clear();
        slot.recount_sizes();
        let after = slot.sizes();
        self.count(&key, before, false);
        self.count(&key, after, true);
        Lane {
            served,
            plans: Vec::new(),
            buffers: extracted,
            runs,
            moves,
            kept_when_taken,
            taken_follow: follow,
            followed: [0; 2],
            bytes: 0,
            own: 0,
        }
    }

    pub fn put_back(&mut self, key: LaneKey, mut lane: Lane) {
        if lane.kept_when_taken && !self.interest.kept(&key.1) {
            return;
        }
        let tick = self.tick;
        let taken_follow = lane.taken_follow;
        lane.settle();
        lane.taken_follow = None;
        let (before, now) = match self.held.get_mut(&key) {
            Some((slot, used)) => {
                let before = slot.sizes();
                if slot.is_empty() && slot.moves == 0 {
                    *slot = lane;
                } else {
                    if let Some(follow) = taken_follow {
                        slot.buffers.retain(|buffer| buffer.followed != Some(follow));
                    } else if lane.moves != slot.moves {
                        for buffer in &mut lane.buffers {
                            if buffer.followed.is_none() {
                                buffer.used = slot.moves;
                            }
                        }
                    }
                    if slot.served.capacity() < lane.served.capacity() {
                        slot.served = std::mem::take(&mut lane.served);
                    }
                    slot.served.clear();
                    if slot.buffers.is_empty() {
                        slot.buffers = std::mem::take(&mut lane.buffers);
                    } else {
                        slot.buffers.append(&mut lane.buffers);
                    }
                    for run in lane.runs.drain(..) {
                        if !slot.runs.iter().any(|held| Arc::ptr_eq(held, &run)) {
                            slot.runs.push(run);
                        }
                    }
                    slot.settle();
                }
                *used = tick;
                (before, slot.sizes())
            }
            None => {
                let now = lane.sizes();
                self.held.insert(key, (lane, tick));
                ([0; 2], now)
            }
        };
        self.count(&key, before, false);
        self.count(&key, now, true);
    }

    pub fn held(&self) -> u64 {
        self.bytes
    }

    pub fn kept(&self) -> u64 {
        self.kept
    }

    pub fn own(&self) -> u64 {
        self.own + self.kept_own
    }

    fn order(&self, wanted: impl Fn(&Lane) -> bool) -> Vec<(bool, u64, LaneKey)> {
        let mut order: Vec<(bool, u64, LaneKey)> =
            self.held.iter().filter(|(_, (lane, _))| wanted(lane)).map(|(&key, (_, used))| (self.interest.contains(&key.1), *used, key)).collect();
        order.sort_unstable_by_key(|&(interest, used, _)| (interest, used));
        order
    }

    fn shed(&mut self, cap: u64, keep: fn(Option<Follow>) -> bool) {
        if self.bytes <= cap {
            return;
        }
        let tick = self.tick;
        for (.., key) in self.order(|lane| lane.buffers.iter().any(|buffer| !keep(buffer.followed))) {
            if self.bytes <= cap {
                return;
            }
            if self.interest.kept(&key.1) {
                continue;
            }
            let Some((lane, used)) = self.held.get_mut(&key) else { continue };
            if *used == tick {
                continue;
            }
            let before = lane.sizes();
            lane.keep(keep);
            let (now, empty) = (lane.sizes(), lane.is_empty());
            if empty {
                self.held.remove(&key);
            }
            self.count(&key, before, false);
            self.count(&key, now, true);
        }
    }

    pub(crate) fn clear_unkept(&mut self) {
        let keys: Vec<LaneKey> = self.held.keys().copied().filter(|key| !self.interest.kept(&key.1)).collect();
        for key in keys {
            if let Some((lane, _)) = self.held.remove(&key) {
                self.count(&key, lane.sizes(), false);
            }
        }
    }

    pub fn trim(&mut self, cap: u64) {
        self.shed(cap, |followed| followed.is_some());
        if self.bytes > cap {
            for (.., key) in self.order(|lane| !lane.runs.is_empty() || lane.buffers.iter().any(|buffer| buffer.undo.held() > 0)) {
                if self.bytes <= cap {
                    break;
                }
                if self.interest.kept(&key.1) {
                    continue;
                }
                let Some((lane, used)) = self.held.get_mut(&key) else { continue };
                if *used == self.tick {
                    continue;
                }
                let before = lane.sizes();
                lane.drop_runs();
                let now = lane.sizes();
                self.count(&key, before, false);
                self.count(&key, now, true);
            }
        }
        self.shed(cap, |followed| followed == Some(Follow::Own));
        let own_cap = cap.min(4 << 20);
        if self.own > own_cap {
            let tick = self.tick;
            for (.., key) in self.order(|lane| lane.own > 0) {
                if self.own <= own_cap {
                    break;
                }
                if self.interest.kept(&key.1) {
                    continue;
                }
                let Some((lane, used)) = self.held.get_mut(&key) else { continue };
                if *used == tick {
                    continue;
                }
                let before = lane.sizes();
                lane.keep(|followed| followed != Some(Follow::Own));
                let (now, empty) = (lane.sizes(), lane.is_empty());
                if empty {
                    self.held.remove(&key);
                }
                self.count(&key, before, false);
                self.count(&key, now, true);
            }
        }
    }
}
