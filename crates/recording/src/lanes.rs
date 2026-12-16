use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;

use crate::interest::Interests;
use crate::plane::{Plane, Undo};
use crate::reader::unreadable;
use crate::source::{Chunks, Cursor, Epoch};
use crate::{ColumnId, Hour, Kind, Refusal, RunId};

pub type LaneKey = (RunId, ColumnId, Chunks);

#[derive(Debug)]
pub struct Buffer {
    pub plane: Arc<Plane>,
    epoch: Option<Hour>,
    epoch_last: Hour,
    epoch_changed: bool,
    held: Option<Arc<Epoch>>,
    cursor: usize,
    decoder: Option<Box<dyn Cursor>>,
    decoder_valid: bool,
    decoding: bool,
    finished: bool,
    hour: Hour,
    used: u64,
    followed: Option<Follow>,
    undo: Undo,
}

fn refusal(error: std::io::Error) -> Refusal {
    unreadable(&error).into()
}

impl Buffer {
    fn fresh(kind: Kind) -> Self {
        Self { plane: Arc::new(Plane::new(kind)), epoch: None, epoch_last: Hour::MIN, epoch_changed: false, held: None, cursor: 0, decoder: None, decoder_valid: false, decoding: false, finished: false, hour: Hour::MIN, used: 0, followed: None, undo: Undo::new(kind) }
    }

    fn constant(&self, first: Hour, hour: Hour) -> bool {
        self.epoch == Some(first) && self.finished && !self.epoch_changed && hour >= first && hour <= self.epoch_last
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
        if self.epoch == Some(epoch) && (self.hour == hour || self.constant(epoch, hour)) {
            0
        } else if (self.epoch == Some(epoch) || self.meets(epoch)) && self.hour < hour {
            1 + u64::try_from(i64::from(hour) - i64::from(self.hour)).unwrap_or(u64::MAX - 1)
        } else if self.epoch == Some(epoch) && self.undo.valid && hour < self.hour {
            1 + u64::try_from(i64::from(self.hour) - i64::from(hour)).unwrap_or(u64::MAX - 1)
        } else {
            u64::MAX
        }
    }

    #[expect(clippy::too_many_arguments, reason = "epoch bounds, optional decoded epoch, target hour, event and crossing flags, the reader's work counters and cursor opener are one buffer move")]
    fn move_to(&mut self, first: Hour, last: Hour, epoch: Option<&Arc<Epoch>>, hour: Hour, events: bool, continued: bool, work: &Work, open: impl FnOnce(&mut Plane, Option<Box<dyn Cursor>>, bool) -> Result<Box<dyn Cursor>, Refusal>) -> Result<(), Refusal> {
        let constant = self.constant(first, hour);
        let meets = !constant && self.meets(first) && self.hour <= hour;
        let forward = self.epoch == Some(first) && self.hour <= hour;
        let (mut rebuilt, mut applied) = (false, None);
        let plane = Arc::get_mut(&mut self.plane).expect("a buffer is moved only while no answer holds it");
        let from = Some((self.hour, hour));
        let keep_undo = self.followed.is_none();
        if !keep_undo {
            self.undo.invalidate();
        }
        let moved = if constant {
            let span = Some((first, self.epoch_last));
            plane.track(span);
            plane.track_events(events.then_some((first, self.epoch_last)));
            Ok(())
        } else if self.epoch == Some(first) && self.hour == hour {
            plane.track(from);
            plane.track_events(events.then_some((self.hour, hour)));
            Ok(())
        } else if forward && self.decoding && self.finished {
            plane.track(from);
            plane.track_events(events.then_some((self.hour, hour)));
            Ok(())
        } else if let (true, Some(decoder)) = (forward && self.decoding && self.decoder_valid, self.decoder.as_mut()) {
            plane.track(from);
            plane.track_events(events.then_some((self.hour, hour)));
            let undo = keep_undo.then_some(&mut self.undo);
            decoder.advance(plane, undo, hour).map_err(refusal)
        } else if let Some(epoch) = epoch {
            let target = epoch.changes.through(hour);
            if meets {
                plane.track_on(self.hour, hour);
                if events && continued {
                    plane.track_events_on(self.hour, hour);
                } else {
                    plane.track_events(events.then_some((first, hour)));
                }
                if keep_undo {
                    self.undo.clear();
                    plane.apply_with_undo(&epoch.changes, 0..target, &mut self.undo);
                } else {
                    plane.apply(&epoch.changes, 0..target);
                }
                applied = Some(target);
            } else if forward && !self.decoding && self.cursor <= target {
                plane.track(from);
                plane.track_events(events.then_some((self.hour, hour)));
                if self.cursor < target {
                    if keep_undo {
                        if self.undo.valid && self.undo.len() != self.cursor {
                            self.undo.invalidate();
                        }
                        plane.apply_with_undo(&epoch.changes, self.cursor..target, &mut self.undo);
                    } else {
                        plane.apply(&epoch.changes, self.cursor..target);
                    }
                }
                applied = Some(target - self.cursor);
            } else if self.epoch == Some(first) && !self.decoding && target <= self.cursor && self.undo.valid && self.undo.len() == self.cursor {
                plane.track(from);
                plane.track_events(None);
                plane.revert(&mut self.undo, target);
                applied = Some(self.cursor - target);
            } else {
                rebuilt = true;
                plane.assign(&epoch.snapshot);
                plane.track(Some((first, hour)));
                plane.track_events(events.then_some((first, hour)));
                if keep_undo {
                    self.undo.clear();
                    plane.apply_with_undo(&epoch.changes, 0..target, &mut self.undo);
                } else {
                    plane.apply(&epoch.changes, 0..target);
                }
                applied = Some(target);
            }
            self.held = Some(Arc::clone(epoch));
            self.decoder_valid = false;
            self.decoding = false;
            self.epoch_last = last;
            self.epoch_changed = !epoch.changes.is_empty();
            self.finished = epoch.changes.is_empty();
            self.cursor = target;
            Ok(())
        } else if self.epoch == Some(first) && self.decoding && hour < self.hour && self.undo.valid {
            plane.track(from);
            plane.track_events(None);
            let undone = plane.revert_to_hour(&mut self.undo, hour);
            if undone > 0 {
                self.decoder_valid = false;
                self.finished = false;
            }
            applied = Some(undone);
            Ok(())
        } else if meets && self.decoding && (self.decoder_valid || self.finished) {
            if keep_undo {
                self.undo.clear();
            }
            self.finished = false;
            self.epoch_changed = false;
            self.epoch_last = last;
            self.held = None;
            let reuse = self.decoder.take();
            open(plane, reuse, true).and_then(|held| {
                self.decoding = true;
                self.decoder_valid = true;
                plane.track_on(self.hour, hour);
                if events && continued {
                    plane.track_events_on(self.hour, hour);
                } else {
                    plane.track_events(events.then_some((first, hour)));
                }
                let undo = keep_undo.then_some(&mut self.undo);
                self.decoder.insert(held).advance(plane, undo, hour).map_err(refusal)
            })
        } else {
            if keep_undo {
                self.undo.clear();
            }
            plane.track(None);
            plane.track_events(None);
            self.finished = false;
            self.decoder_valid = false;
            self.epoch_changed = false;
            self.epoch_last = last;
            self.held = None;
            rebuilt = true;
            let opened = match self.decoder.take() {
                Some(mut held) if held.first() == first => held.restart(plane).map(|()| held).map_err(refusal),
                reuse => open(plane, reuse, false),
            };
            opened.and_then(|held| {
                self.decoding = true;
                self.decoder_valid = true;
                plane.track(Some((first, hour)));
                plane.track_events(events.then_some((first, hour)));
                let undo = keep_undo.then_some(&mut self.undo);
                self.decoder.insert(held).advance(plane, undo, hour).map_err(refusal)
            })
        };
        work.count(rebuilt, applied.unwrap_or_else(|| plane.touched()), plane);
        plane.compact_if_bloated();
        match moved {
            Ok(()) => {
                if self.decoding {
                    if !plane.touched_empty() {
                        self.epoch_changed = true;
                    }
                    if self.decoder.as_ref().is_some_and(|decoder| decoder.done()) {
                        self.decoder = None;
                        self.finished = true;
                    }
                }
                self.epoch = Some(first);
                self.hour = hour;
                Ok(())
            }
            Err(refusal) => {
                self.epoch = None;
                self.epoch_last = Hour::MIN;
                self.epoch_changed = false;
                self.held = None;
                self.decoder = None;
                self.decoder_valid = false;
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
    fn count(&self, rebuilt: bool, applied: usize, plane: &Plane) {
        self.moves.fetch_add(1, Relaxed);
        self.applied.fetch_add(applied as u64, Relaxed);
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
    kept_when_taken: bool,
    taken_follow: Option<Follow>,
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

    #[expect(clippy::too_many_arguments, reason = "the plane's kind, the epoch, its last hour and the hour it is moved to, whether its events are kept, the epoch that closes where it opens, which follower asks it, the reader's work counters and the decoder it may open")]
    pub fn serve(&mut self, kind: Kind, first: Hour, last: Hour, epoch: Option<&Arc<Epoch>>, via: Option<&Arc<Epoch>>, via_cursor: Option<Hour>, hour: Hour, events: bool, follow: Option<Follow>, work: &Work, open: impl FnOnce(&mut Plane, Option<Box<dyn Cursor>>, bool) -> Result<Box<dyn Cursor>, Refusal>) -> Result<Arc<Plane>, Refusal> {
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
            .min_by_key(|(_, buffer)| {
                let crossing = via.is_some_and(|via| buffer.epoch == Some(via.first) && buffer.hour <= first)
                    || via_cursor.is_some_and(|via_first| buffer.epoch == Some(via_first) && buffer.hour <= first && buffer.decoding && (buffer.decoder_valid || buffer.finished));
                let cost = if crossing { 1 + u64::try_from(i64::from(hour) - i64::from(buffer.hour)).unwrap_or(u64::MAX - 1) } else { buffer.cost(first, hour) };
                (cost, buffer.used)
            })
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
        let (crossed, continued) = if let Some(via) = via.filter(|via| buffer.epoch == Some(via.first) && buffer.hour < first && via.last == first) {
            (buffer.move_to(via.first, via.last, Some(via), first, events, false, work, |_, _, _| Err(Refusal::Late)), true)
        } else if let Some(via_first) = via_cursor.filter(|&via_first| buffer.epoch == Some(via_first) && buffer.hour < first && buffer.decoding && (buffer.decoder_valid || buffer.finished)) {
            (buffer.move_to(via_first, first, None, first, events, false, work, |_, _, _| Err(Refusal::Late)), true)
        } else {
            (Ok(()), false)
        };
        let moved = crossed.and_then(|()| buffer.move_to(first, last, epoch, hour, events, continued, work, open));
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
        self.recount_sizes();
    }

    fn settle(&mut self) {
        let moves = self.moves;
        if let Some(follow) = self.taken_follow {
            self.buffers.retain(|buffer| buffer.followed == Some(follow));
        } else {
            self.buffers.retain(|buffer| buffer.used + 1 >= moves || buffer.followed.is_some());
        }
        self.recount_sizes();
    }

    fn recount_sizes(&mut self) {
        let held = |own: bool| {
            self.buffers
                .iter()
                .filter(|buffer| (buffer.followed == Some(Follow::Own)) == own)
                .map(|buffer| buffer.plane.held() as u64 + buffer.undo.held() as u64)
                .sum()
        };
        (self.bytes, self.own) = (held(false), held(true));
        self.decoders = self.buffers.iter().map(Buffer::decoder_bytes).sum();
    }

    fn sizes(&self) -> [u64; 3] {
        [self.bytes, self.own, self.decoders]
    }

    fn drop_undo(&mut self) {
        for buffer in &mut self.buffers {
            buffer.undo.invalidate();
        }
        self.settle();
    }

    fn drop_decoders(&mut self) {
        for buffer in &mut self.buffers {
            buffer.decoder = None;
            buffer.decoder_valid = false;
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
    kept: u64,
    own: u64,
    kept_own: u64,
    decoders: u64,
    kept_decoders: u64,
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
        let (mut bytes, mut kept, mut own, mut kept_own, mut decoders, mut kept_decoders) = (0, 0, 0, 0, 0, 0);
        for (key, (lane, _)) in &self.held {
            if self.interest.kept(&key.1) {
                kept += lane.bytes;
                kept_own += lane.own;
                kept_decoders += lane.decoders;
            } else {
                bytes += lane.bytes;
                own += lane.own;
                decoders += lane.decoders;
            }
        }
        (self.bytes, self.kept, self.own, self.kept_own, self.decoders, self.kept_decoders) = (bytes, kept, own, kept_own, decoders, kept_decoders);
    }

    fn count(&mut self, key: &LaneKey, [bytes, own, decoders]: [u64; 3], more: bool) {
        let (held, held_own, held_decoders) = if self.interest.kept(&key.1) {
            (&mut self.kept, &mut self.kept_own, &mut self.kept_decoders)
        } else {
            (&mut self.bytes, &mut self.own, &mut self.decoders)
        };
        for (account, size) in [(held, bytes), (held_own, own), (held_decoders, decoders)] {
            *account = if more { *account + size } else { account.saturating_sub(size) };
        }
    }

    pub fn interest(&self) -> Vec<ColumnId> {
        self.interest.union()
    }

    pub fn take_for(&mut self, key: LaneKey, follow: Option<Follow>) -> Lane {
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
        let (direction, last) = (slot.direction, slot.last);
        let mut served = std::mem::take(&mut slot.served);
        served.clear();
        slot.recount_sizes();
        let after = slot.sizes();
        self.count(&key, before, false);
        self.count(&key, after, true);
        Lane {
            served,
            buffers: extracted,
            moves,
            kept_when_taken,
            taken_follow: follow,
            followed: [0; 2],
            bytes: 0,
            own: 0,
            decoders: 0,
            direction,
            last,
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
                    slot.direction = lane.direction;
                    if lane.last.is_some() {
                        slot.last = lane.last;
                    }
                    slot.settle();
                }
                *used = tick;
                (before, slot.sizes())
            }
            None => {
                let now = lane.sizes();
                self.held.insert(key, (lane, tick));
                ([0; 3], now)
            }
        };
        self.count(&key, before, false);
        self.count(&key, now, true);
    }

    pub fn held(&self) -> u64 {
        self.bytes
    }

    pub fn kept(&self) -> (u64, u64) {
        let mut epochs: Vec<*const Epoch> = Vec::new();
        let mut epoch_bytes = 0;
        for (key, (lane, _)) in &self.held {
            if !self.interest.kept(&key.1) {
                continue;
            }
            for epoch in lane.buffers.iter().filter_map(|buffer| buffer.held.as_ref()) {
                if !epochs.contains(&Arc::as_ptr(epoch)) {
                    epochs.push(Arc::as_ptr(epoch));
                    epoch_bytes += epoch.held() as u64;
                }
            }
        }
        (self.kept, epoch_bytes + self.kept_decoders)
    }

    pub fn epoch(&self, key: LaneKey, first: Hour) -> Option<Arc<Epoch>> {
        let (lane, _) = self.held.get(&key)?;
        lane.buffers.iter().filter(|buffer| buffer.epoch == Some(first)).find_map(|buffer| buffer.held.clone())
    }

    pub fn own(&self) -> u64 {
        self.own + self.kept_own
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

    pub fn clear_unkept(&mut self) {
        let keys: Vec<LaneKey> = self.held.keys().copied().filter(|key| !self.interest.kept(&key.1)).collect();
        for key in keys {
            if let Some((lane, _)) = self.held.remove(&key) {
                self.count(&key, lane.sizes(), false);
            }
        }
    }

    pub fn trim(&mut self, cap: u64, decoders: u64) {
        self.shed(cap, |followed| followed.is_some());
        if self.bytes > cap {
            for (.., key) in self.order(|lane| lane.buffers.iter().any(|buffer| buffer.undo.held() > 0)) {
                if self.bytes <= cap {
                    break;
                }
                let Some((lane, _)) = self.held.get_mut(&key) else { continue };
                let before = lane.sizes();
                lane.drop_undo();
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
        if self.decoders > decoders {
            for (.., key) in self.order(|lane| lane.decoders > 0) {
                if self.decoders <= decoders {
                    break;
                }
                if self.interest.kept(&key.1) {
                    continue;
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

    fn read(lanes: &mut Lanes, work: &Work, epoch: &Arc<Epoch>, table: u16, hours: &[i32], follow: Option<Follow>) {
        lanes.begin();
        let mut lane = lanes.take_for(key(table), follow);
        let served: Vec<Arc<Plane>> = hours.iter().map(|&hour| lane.serve(Kind::I64, 0, epoch.last, Some(epoch), None, None, hour, false, follow, work, |_, _, _| unreachable!("an epoch is held")).expect("served")).collect();
        drop(served);
        lanes.put_back(key(table), lane);
    }

    #[test]
    fn window_reads_never_trim_or_take_the_planes_a_follower_steps_and_an_own_account_is_kept_outside_the_cap() {
        let (epoch, work) = (Arc::new(epoch()), Work::default());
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

        for asker in [1, 2] {
            lanes.keep(asker);
            lanes.declare(asker, [key(2).1]);
        }
        lanes.withdraw(1);
        assert!(lanes.own() > 0, "the second map still reads this column");
        let ahead = lanes.take_for(key(2), Some(Follow::Own));
        lanes.withdraw(2);
        lanes.put_back(key(2), ahead);
        assert_eq!(lanes.own(), 0, "a read in flight as both maps pause must not revive the advancing cursor");
    }

    #[test]
    fn kept_own_and_concurrent_followers_do_not_evict_or_steal_each_others_planes() {
        let (epoch, work) = (Arc::new(epoch()), Work::default());
        let plane = epoch.snapshot.held() as u64;
        let mut lanes = Lanes::default();
        lanes.keep(1);
        lanes.declare(1, [key(1).1, key(2).1]);
        read(&mut lanes, &work, &epoch, 1, &[10], Some(Follow::Own));
        read(&mut lanes, &work, &epoch, 2, &[10], Some(Follow::Own));
        read(&mut lanes, &work, &epoch, 1, &[11], Some(Follow::Capped));
        lanes.begin();
        lanes.trim(plane / 2, u64::MAX);
        assert!(lanes.own() >= 2 * plane, "kept Follow::Own planes survive trim past own_cap");

        let before = work.load();
        lanes.begin();
        let mut capped = lanes.take_for(key(1), Some(Follow::Capped));
        let mut own = lanes.take_for(key(1), Some(Follow::Own));
        let _ = capped.serve(Kind::I64, 0, epoch.last, Some(&epoch), None, None, 12, false, Some(Follow::Capped), &work, |_, _, _| unreachable!("cached")).expect("capped");
        let _ = own.serve(Kind::I64, 0, epoch.last, Some(&epoch), None, None, 11, false, Some(Follow::Own), &work, |_, _, _| unreachable!("cached")).expect("own");
        lanes.put_back(key(1), capped);
        lanes.put_back(key(1), own);
        let after = work.load();
        assert_eq!(after.rebuilt - before.rebuilt, 0, "concurrent followers never steal each other's planes or rebuild");

        let mut prev_answers: Vec<Arc<Plane>> = Vec::new();
        for step in 0..8 {
            lanes.begin();
            let mut own = lanes.take_for(key(1), Some(Follow::Own));
            let hours: &[super::Hour] = if step % 2 == 0 { &[12, 13, 14] } else { &[15] };
            let mut next_answers = Vec::new();
            for &hour in hours {
                let plane = own
                    .serve(Kind::I64, 0, epoch.last, Some(&epoch), None, None, hour, false, Some(Follow::Own), &work, |_, _, _| unreachable!("cached"))
                    .expect("own");
                next_answers.push(plane);
            }
            lanes.put_back(key(1), own);
            prev_answers = next_answers;
        }
        drop(prev_answers);
        let lane_buffers = lanes.held.get(&key(1)).expect("key 1 held").0.buffers.len();
        assert_eq!(lane_buffers, 2, "only one Own and one Capped buffer remain; demoted buffers never accumulate");
        assert!(lanes.own() <= 3 * plane, "retained Follow::Own bytes plateau under overlapping and alternating-width reads");
    }

    #[test]
    fn crossing_an_epoch_with_events_preserves_events_from_both_epochs() {
        let mut snap0 = Plane::new(Kind::I64);
        snap0.push_value(0);
        let mut ch0 = Changes::new(Kind::I64);
        ch0.push_value(8, 0, 10);
        ch0.push_value(10, 0, 20);
        let epoch0 = Arc::new(Epoch { first: 0, last: 10, snapshot: snap0, changes: ch0 });

        let mut snap1 = Plane::new(Kind::I64);
        snap1.push_value(20);
        let mut ch1 = Changes::new(Kind::I64);
        ch1.push_value(12, 0, 30);
        let epoch1 = Arc::new(Epoch { first: 10, last: 20, snapshot: snap1, changes: ch1 });

        let work = Work::default();
        let mut lanes = Lanes::default();
        lanes.begin();
        let mut lane = lanes.take_for(key(1), Some(Follow::Own));
        let p0 = lane.serve(Kind::I64, 0, 10, Some(&epoch0), None, None, 5, true, Some(Follow::Own), &work, |_, _, _| unreachable!()).unwrap();
        drop(p0);
        lanes.put_back(key(1), lane);

        lanes.begin();
        let mut lane = lanes.take_for(key(1), Some(Follow::Own));
        let p1 = lane.serve(Kind::I64, 10, 20, Some(&epoch1), Some(&epoch0), None, 15, true, Some(Follow::Own), &work, |_, _, _| unreachable!()).unwrap();
        let (changes, start) = p1.events_since(5).expect("events span both epochs across the boundary");
        assert_eq!(&changes.hours[start..], &[8, 10, 12]);
        drop(p1);
        lanes.put_back(key(1), lane);
    }
}
