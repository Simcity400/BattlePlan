use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;

use crate::interest::Interests;
use crate::plane::Plane;
use crate::reader::unreadable;
use crate::source::{Chunks, Cursor, Epoch};
use crate::{ColumnId, Hour, Kind, Refusal, RunId};

pub type LaneKey = (RunId, ColumnId, Chunks);

#[derive(Debug)]
pub struct Buffer {
    pub plane: Arc<Plane>,
    epoch: Option<Hour>,
    cursor: usize,
    decoder: Option<Box<dyn Cursor>>,
    decoding: bool,
    finished: bool,
    hour: Hour,
    used: u64,
    followed: Option<Follow>,
}

fn refusal(error: std::io::Error) -> Refusal {
    unreadable(&error).into()
}

impl Buffer {
    fn fresh(kind: Kind) -> Self {
        Self { plane: Arc::new(Plane::new(kind)), epoch: None, cursor: 0, decoder: None, decoding: false, finished: false, hour: Hour::MIN, used: 0, followed: None }
    }

    fn decoder_bytes(&self) -> u64 {
        self.decoder.as_ref().map_or(0, |decoder| decoder.held() as u64)
    }

    fn free(&self) -> bool {
        Arc::strong_count(&self.plane) == 1 && Arc::weak_count(&self.plane) == 0
    }

    fn meets(&self, epoch: Hour) -> bool {
        self.epoch.is_some_and(|held| held < epoch) && self.hour == epoch
    }

    fn cost(&self, epoch: Hour, hour: Hour) -> u64 {
        if self.epoch == Some(epoch) && self.hour == hour {
            0
        } else if (self.epoch == Some(epoch) || self.meets(epoch)) && self.hour < hour {
            1 + u64::try_from(i64::from(hour) - i64::from(self.hour)).unwrap_or(u64::MAX - 1)
        } else {
            u64::MAX
        }
    }

    fn move_to(&mut self, first: Hour, epoch: Option<&Epoch>, hour: Hour, work: &Work, open: impl FnOnce(&mut Plane, Option<Box<dyn Cursor>>) -> Result<Box<dyn Cursor>, Refusal>) -> Result<(), Refusal> {
        let meets = epoch.is_some() && self.meets(first) && self.hour <= hour;
        let forward = self.epoch == Some(first) && self.hour <= hour;
        let rebuilt = !(meets || (forward && (self.decoding || epoch.is_some_and(|epoch| self.cursor <= epoch.changes.through(hour)))));
        let plane = Arc::get_mut(&mut self.plane).expect("a buffer is moved only while no answer holds it");
        let from = Some((self.hour, hour));
        let moved = if forward && self.decoding && self.finished {
            plane.track(from);
            Ok(())
        } else if let (true, Some(decoder)) = (forward && self.decoding, self.decoder.as_mut()) {
            plane.track(from);
            decoder.advance(plane, hour).map_err(refusal)
        } else if let Some(epoch) = epoch {
            let target = epoch.changes.through(hour);
            if meets {
                plane.track_on(self.hour, hour);
                plane.apply(&epoch.changes, 0..target);
            } else if forward && !self.decoding && self.cursor <= target {
                plane.track(from);
                if self.cursor < target {
                    plane.apply(&epoch.changes, self.cursor..target);
                }
            } else {
                plane.assign(&epoch.snapshot);
                plane.track(Some((first, hour)));
                plane.apply(&epoch.changes, 0..target);
            }
            self.decoding = false;
            self.finished = false;
            self.cursor = target;
            Ok(())
        } else {
            plane.track(None);
            self.finished = false;
            let opened = match self.decoder.take() {
                Some(mut held) if held.first() == first => held.restart(plane).map(|()| held).map_err(refusal),
                reuse => open(plane, reuse),
            };
            opened.and_then(|held| {
                self.decoding = true;
                plane.track(Some((first, hour)));
                self.decoder.insert(held).advance(plane, hour).map_err(refusal)
            })
        };
        work.count(rebuilt, plane);
        match moved {
            Ok(()) => {
                if self.decoding && self.decoder.as_ref().is_some_and(|decoder| decoder.done()) {
                    self.decoder = None;
                    self.finished = true;
                }
                self.epoch = Some(first);
                self.hour = hour;
                Ok(())
            }
            Err(refusal) => {
                self.epoch = None;
                self.decoder = None;
                self.decoding = false;
                self.finished = false;
                Err(refusal)
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct Work {
    moves: AtomicU64,
    rebuilt: AtomicU64,
    copied: AtomicU64,
    applied: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaneWork {
    pub moves: u64,
    pub rebuilt: u64,
    pub copied: u64,
    pub applied: u64,
}

impl Work {
    fn count(&self, rebuilt: bool, plane: &Plane) {
        self.moves.fetch_add(1, Relaxed);
        self.applied.fetch_add(plane.touched() as u64, Relaxed);
        if rebuilt {
            self.rebuilt.fetch_add(1, Relaxed);
            self.copied.fetch_add(plane.len() as u64, Relaxed);
        }
    }

    pub fn load(&self) -> LaneWork {
        LaneWork { moves: self.moves.load(Relaxed), rebuilt: self.rebuilt.load(Relaxed), copied: self.copied.load(Relaxed), applied: self.applied.load(Relaxed) }
    }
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
    buffers: Vec<Buffer>,
    moves: u64,
    followed: [u64; 2],
    bytes: u64,
    own: u64,
    decoders: u64,
    pub direction: i8,
    last: Option<Hour>,
}

impl Lane {
    pub fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }

    pub fn crossing(&self, first: Hour, follow: Option<Follow>) -> bool {
        follow.is_some() && self.buffers.iter().any(|buffer| buffer.free() && buffer.followed == follow && buffer.epoch.is_some_and(|held| held < first) && buffer.hour < first)
    }

    #[expect(clippy::too_many_arguments, reason = "the plane's kind, the epoch and hour it is moved to, the epoch that closes where it opens, which follower asks it, the reader's work counters and the decoder it may open")]
    pub fn serve(&mut self, kind: Kind, first: Hour, epoch: Option<&Epoch>, via: Option<&Epoch>, hour: Hour, follow: Option<Follow>, work: &Work, open: impl FnOnce(&mut Plane, Option<Box<dyn Cursor>>) -> Result<Box<dyn Cursor>, Refusal>) -> Result<Arc<Plane>, Refusal> {
        let moves = self.moves;
        if let Some(follow) = follow
            && self.followed[follow.at()] != moves
        {
            self.followed[follow.at()] = moves;
            for buffer in self.buffers.iter_mut().filter(|buffer| buffer.followed == Some(follow)) {
                buffer.followed = None;
            }
        }
        let best = self
            .buffers
            .iter()
            .enumerate()
            .filter(|(_, buffer)| buffer.used != moves && buffer.free() && (buffer.followed.is_none() || buffer.followed == follow))
            .min_by_key(|(_, buffer)| (via.filter(|via| buffer.epoch == Some(via.first) && buffer.hour <= first).map_or_else(|| buffer.cost(first, hour), |_| 1 + u64::try_from(i64::from(hour) - i64::from(buffer.hour)).unwrap_or(u64::MAX - 1)), buffer.used))
            .map(|(at, _)| at);
        let at = match best {
            Some(at) => at,
            None => {
                self.buffers.push(Buffer::fresh(kind));
                self.buffers.len() - 1
            }
        };
        let buffer = &mut self.buffers[at];
        buffer.used = moves;
        buffer.followed = follow.or(buffer.followed);
        let crossed = match via.filter(|via| buffer.epoch == Some(via.first) && buffer.hour < first && via.last == first) {
            Some(via) => buffer.move_to(via.first, Some(via), first, work, |_, _| Err(Refusal::Late)),
            None => Ok(()),
        };
        let moved = crossed.and_then(|()| buffer.move_to(first, epoch, hour, work, open));
        self.direction = match self.last.map(|last| hour.cmp(&last)) {
            Some(std::cmp::Ordering::Greater) => 1,
            Some(std::cmp::Ordering::Less) => -1,
            _ => self.direction,
        };
        self.last = Some(hour);
        moved.map(|()| Arc::clone(&buffer.plane))
    }

    fn keep(&mut self, keep: fn(Option<Follow>) -> bool) {
        self.buffers.retain(|buffer| keep(buffer.followed));
        self.settle();
    }

    fn settle(&mut self) {
        let moves = self.moves;
        self.buffers.retain(|buffer| buffer.used + 1 >= moves || buffer.followed.is_some());
        let held = |own: bool| self.buffers.iter().filter(|buffer| (buffer.followed == Some(Follow::Own)) == own).map(|buffer| buffer.plane.held() as u64).sum();
        (self.bytes, self.own) = (held(false), held(true));
        self.decoders = self.buffers.iter().map(Buffer::decoder_bytes).sum();
    }

    fn drop_decoders(&mut self) {
        for buffer in &mut self.buffers {
            buffer.decoder = None;
        }
        self.decoders = 0;
    }
}

#[derive(Default)]
pub struct Lanes {
    tick: u64,
    held: HashMap<LaneKey, (Lane, u64)>,
    interest: Interests,
    bytes: u64,
    own: u64,
    decoders: u64,
}

impl Lanes {
    pub fn begin(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    pub fn declare(&mut self, asker: u64, columns: impl IntoIterator<Item = ColumnId>) {
        self.interest.declare(asker, columns);
    }

    pub fn withdraw(&mut self, asker: u64) {
        self.interest.withdraw(asker);
    }

    pub fn interest(&self) -> Vec<ColumnId> {
        self.interest.union()
    }

    pub fn take(&mut self, key: LaneKey) -> Lane {
        let mut lane = match self.held.get_mut(&key) {
            Some((lane, _)) => {
                self.bytes = self.bytes.saturating_sub(lane.bytes);
                self.own = self.own.saturating_sub(lane.own);
                self.decoders = self.decoders.saturating_sub(lane.decoders);
                std::mem::take(lane)
            }
            None => Lane::default(),
        };
        lane.moves += 1;
        lane
    }

    pub fn put_back(&mut self, key: LaneKey, mut lane: Lane) {
        let tick = self.tick;
        lane.settle();
        match self.held.get_mut(&key) {
            Some((slot, used)) => {
                if slot.is_empty() {
                    *slot = lane;
                } else {
                    self.bytes = self.bytes.saturating_sub(slot.bytes);
                    self.own = self.own.saturating_sub(slot.own);
                    self.decoders = self.decoders.saturating_sub(slot.decoders);
                    slot.buffers.append(&mut lane.buffers);
                    slot.settle();
                }
                *used = tick;
                self.bytes += slot.bytes;
                self.own += slot.own;
                self.decoders += slot.decoders;
            }
            None => {
                self.bytes += lane.bytes;
                self.own += lane.own;
                self.decoders += lane.decoders;
                self.held.insert(key, (lane, tick));
            }
        }
    }

    pub fn held(&self) -> u64 {
        self.bytes
    }

    pub fn own(&self) -> u64 {
        self.own
    }

    pub fn decoders(&self) -> u64 {
        self.decoders
    }

    #[cfg(test)]
    pub fn columns(&self) -> Vec<ColumnId> {
        self.held.iter().filter(|(_, (lane, _))| !lane.is_empty()).map(|(key, _)| key.1).collect()
    }

    fn order(&self, wanted: impl Fn(&Lane) -> bool) -> Vec<(bool, u64, LaneKey)> {
        let mut order: Vec<(bool, u64, LaneKey)> =
            self.held.iter().filter(|(_, (lane, _))| wanted(lane)).map(|(&key, (_, used))| (self.interest.contains(&key.1), *used, key)).collect();
        order.sort_unstable_by_key(|&(interest, used, _)| (interest, used));
        order
    }

    fn shed(&mut self, cap: u64, keep: fn(Option<Follow>) -> bool) {
        let tick = self.tick;
        for (.., key) in self.order(|lane| lane.buffers.iter().any(|buffer| !keep(buffer.followed))) {
            if self.bytes <= cap {
                return;
            }
            let Some((lane, used)) = self.held.get_mut(&key) else { continue };
            if *used == tick {
                continue;
            }
            self.bytes = self.bytes.saturating_sub(lane.bytes);
            self.own = self.own.saturating_sub(lane.own);
            self.decoders = self.decoders.saturating_sub(lane.decoders);
            lane.keep(keep);
            self.bytes += lane.bytes;
            self.own += lane.own;
            self.decoders += lane.decoders;
            if lane.is_empty() {
                self.held.remove(&key);
            }
        }
    }

    pub fn trim(&mut self, cap: u64, decoders: u64) {
        self.shed(cap, |followed| followed.is_some());
        self.shed(cap, |followed| followed == Some(Follow::Own));
        if self.decoders > decoders {
            for (.., key) in self.order(|lane| lane.decoders > 0) {
                if self.decoders <= decoders {
                    break;
                }
                if let Some((lane, _)) = self.held.get_mut(&key) {
                    self.decoders = self.decoders.saturating_sub(lane.decoders);
                    lane.drop_decoders();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Follow, LaneKey, Lanes, Work};
    use crate::plane::{Changes, Plane};
    use crate::source::{Chunks, Epoch};
    use crate::{ColumnId, Field, Kind, RunId, TableId};

    const KEYS: u64 = 4_096;

    fn epoch() -> Epoch {
        let mut snapshot = Plane::new(Kind::I64);
        for value in 0..KEYS {
            snapshot.push_value(value);
        }
        let mut changes = Changes::new(Kind::I64);
        for hour in 1..48 {
            changes.push_value(hour, (hour * 7) as u32 % KEYS as u32, hour as u64);
        }
        Epoch { first: 0, last: 47, snapshot, changes }
    }

    fn key(table: u16) -> LaneKey {
        (RunId(0), ColumnId { table: TableId::Recorded(table), field: Field::Value(0) }, Chunks::ALL)
    }

    fn read(lanes: &mut Lanes, work: &Work, epoch: &Epoch, table: u16, hours: &[i32], follow: Option<Follow>) {
        lanes.begin();
        let mut lane = lanes.take(key(table));
        let served: Vec<Arc<Plane>> = hours.iter().map(|&hour| lane.serve(Kind::I64, 0, Some(epoch), None, hour, follow, work, |_, _| unreachable!("an epoch is held")).expect("served")).collect();
        drop(served);
        lanes.put_back(key(table), lane);
    }

    #[test]
    fn window_reads_never_trim_or_take_the_planes_a_follower_steps_and_an_own_account_is_kept_outside_the_cap() {
        let (epoch, work) = (epoch(), Work::default());
        let plane = epoch.snapshot.held() as u64;
        let mut lanes = Lanes::default();
        read(&mut lanes, &work, &epoch, 1, &[10, 11], Some(Follow::Capped));
        read(&mut lanes, &work, &epoch, 2, &[10, 11], Some(Follow::Own));
        for window in 0..4 {
            read(&mut lanes, &work, &epoch, 1, &[3, 20, 30, 40], None);
            read(&mut lanes, &work, &epoch, 100 + window, &[5, 25, 45], None);
            lanes.trim(6 * plane, u64::MAX);
            assert!(lanes.held() <= 6 * plane, "window {window}: the capped account stays under its cap: {} of {}", lanes.held(), 6 * plane);
        }
        assert!((2 * plane..3 * plane).contains(&lanes.own()), "the own account's two planes are kept and not counted against the cap: {} against planes of {plane}", lanes.own());
        let before = work.load();
        read(&mut lanes, &work, &epoch, 1, &[11, 12], Some(Follow::Capped));
        read(&mut lanes, &work, &epoch, 2, &[11, 12], Some(Follow::Own));
        let spent = work.load();
        assert_eq!((spent.moves - before.moves, spent.rebuilt - before.rebuilt, spent.copied - before.copied), (4, 0, 0), "both followers step from the planes they left, rebuilding none");
    }
}
