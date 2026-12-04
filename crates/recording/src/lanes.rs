use std::collections::HashMap;
use std::sync::Arc;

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
    epoch_last: Hour,
    epoch_changed: bool,
    held: Option<Arc<Epoch>>,
    cursor: usize,
    decoder: Option<Box<dyn Cursor>>,
    decoding: bool,
    finished: bool,
    hour: Hour,
    used: u64,
}

fn refusal(error: std::io::Error) -> Refusal {
    unreadable(&error).into()
}

impl Buffer {
    fn fresh(kind: Kind) -> Self {
        Self { plane: Arc::new(Plane::new(kind)), epoch: None, epoch_last: Hour::MIN, epoch_changed: false, held: None, cursor: 0, decoder: None, decoding: false, finished: false, hour: Hour::MIN, used: 0 }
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

    fn cost(&self, epoch: Hour, hour: Hour) -> u64 {
        if self.epoch == Some(epoch) && (self.hour == hour || self.constant(epoch, hour)) {
            0
        } else if self.epoch == Some(epoch) && self.hour < hour {
            1 + u64::try_from(i64::from(hour) - i64::from(self.hour)).unwrap_or(u64::MAX - 1)
        } else {
            u64::MAX
        }
    }

    #[expect(clippy::too_many_arguments, reason = "epoch bounds, optional decoded epoch, target hour, event flag, work counter and cursor opener are one buffer move")]
    fn move_to(&mut self, first: Hour, last: Hour, epoch: Option<&Arc<Epoch>>, hour: Hour, events: bool, work: &mut PlaneWork, open: impl FnOnce(&mut Plane, Option<Box<dyn Cursor>>) -> Result<Box<dyn Cursor>, Refusal>) -> Result<(), Refusal> {
        let constant = self.constant(first, hour);
        let plane = Arc::get_mut(&mut self.plane).expect("a buffer is moved only while no answer holds it");
        let forward = self.epoch == Some(first) && self.hour <= hour;
        let from = Some((self.hour, hour));
        let moved = if constant {
            let span = Some((first, self.epoch_last));
            plane.track(span);
            plane.track_events(events.then_some((first, self.epoch_last)));
            Ok(())
        } else if forward && self.decoding && self.finished {
            plane.track(from);
            plane.track_events(events.then_some((self.hour, hour)));
            Ok(())
        } else if let (true, Some(decoder)) = (forward && self.decoding, self.decoder.as_mut()) {
            plane.track(from);
            plane.track_events(events.then_some((self.hour, hour)));
            decoder.advance(plane, hour).map_err(refusal)
        } else if let Some(epoch) = epoch {
            let target = epoch.changes.through(hour);
            if forward && !self.decoding && self.cursor <= target {
                plane.track(from);
                plane.track_events(events.then_some((self.hour, hour)));
                if self.cursor < target {
                    work.applied += (target - self.cursor) as u64;
                    plane.apply(&epoch.changes, self.cursor..target);
                }
            } else {
                work.rebuilt += 1;
                work.applied += target as u64;
                plane.assign(&epoch.snapshot);
                plane.track(Some((first, hour)));
                plane.track_events(events.then_some((first, hour)));
                plane.apply(&epoch.changes, 0..target);
            }
            self.held = Some(Arc::clone(epoch));
            self.decoding = false;
            self.epoch_last = last;
            self.epoch_changed = !epoch.changes.is_empty();
            self.finished = epoch.changes.is_empty();
            self.cursor = target;
            Ok(())
        } else {
            plane.track(None);
            plane.track_events(None);
            self.finished = false;
            self.epoch_changed = false;
            self.epoch_last = last;
            self.held = None;
            work.rebuilt += 1;
            let opened = match self.decoder.take() {
                Some(mut held) if held.first() == first => held.restart(plane).map(|()| held).map_err(refusal),
                reuse => open(plane, reuse),
            };
            opened.and_then(|held| {
                self.decoding = true;
                plane.track(Some((first, hour)));
                plane.track_events(events.then_some((first, hour)));
                self.decoder.insert(held).advance(plane, hour).map_err(refusal)
            })
        };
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
                self.decoding = false;
                self.finished = false;
                Err(refusal)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaneWork {
    pub rebuilt: u64,
    pub applied: u64,
}

#[derive(Debug, Default)]
pub struct Lane {
    pub served: Vec<Result<Arc<Plane>, Refusal>>,
    buffers: Vec<Buffer>,
    moves: u64,
    bytes: u64,
    decoders: u64,
    pub direction: i8,
    last: Option<Hour>,
    work: PlaneWork,
}

impl Lane {
    pub fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }

    #[expect(clippy::too_many_arguments, reason = "column kind, epoch bounds, optional decoded epoch, target hour, event flag and cursor opener are one serve")]
    pub fn serve(&mut self, kind: Kind, first: Hour, last: Hour, epoch: Option<&Arc<Epoch>>, hour: Hour, events: bool, open: impl FnOnce(&mut Plane, Option<Box<dyn Cursor>>) -> Result<Box<dyn Cursor>, Refusal>) -> Result<Arc<Plane>, Refusal> {
        let moves = self.moves;
        let best = self
            .buffers
            .iter()
            .enumerate()
            .filter(|(_, buffer)| buffer.used != moves && buffer.free())
            .min_by_key(|(_, buffer)| (buffer.cost(first, hour), buffer.used))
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
        let moved = buffer.move_to(first, last, epoch, hour, events, &mut self.work, open);
        self.direction = match self.last.map(|last| hour.cmp(&last)) {
            Some(std::cmp::Ordering::Greater) => 1,
            Some(std::cmp::Ordering::Less) => -1,
            _ => self.direction,
        };
        self.last = Some(hour);
        moved.map(|()| Arc::clone(&buffer.plane))
    }

    fn settle(&mut self) {
        let moves = self.moves;
        self.buffers.retain(|buffer| buffer.used + 1 >= moves);
        self.bytes = self.buffers.iter().map(|buffer| buffer.plane.held() as u64).sum();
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
    kept: u64,
    decoders: u64,
    kept_decoders: u64,
    work: PlaneWork,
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
        self.interest.declare(asker, columns);
        self.recount();
    }

    pub fn withdraw(&mut self, asker: u64) {
        self.interest.withdraw(asker);
        self.recount();
    }

    fn recount(&mut self) {
        let (mut bytes, mut kept, mut decoders, mut kept_decoders) = (0, 0, 0, 0);
        for (key, (lane, _)) in &self.held {
            if self.interest.kept(&key.1) {
                kept += lane.bytes;
                kept_decoders += lane.decoders;
            } else {
                bytes += lane.bytes;
                decoders += lane.decoders;
            }
        }
        (self.bytes, self.kept, self.decoders, self.kept_decoders) = (bytes, kept, decoders, kept_decoders);
    }

    fn count(&mut self, key: &LaneKey, bytes: u64, decoders: u64, more: bool) {
        let (held, held_decoders) = if self.interest.kept(&key.1) { (&mut self.kept, &mut self.kept_decoders) } else { (&mut self.bytes, &mut self.decoders) };
        *held = if more { *held + bytes } else { held.saturating_sub(bytes) };
        *held_decoders = if more { *held_decoders + decoders } else { held_decoders.saturating_sub(decoders) };
    }

    pub fn interest(&self) -> Vec<ColumnId> {
        self.interest.union()
    }

    pub fn take(&mut self, key: LaneKey) -> Lane {
        let mut lane = match self.held.get_mut(&key) {
            Some((lane, _)) => {
                let lane = std::mem::take(lane);
                self.count(&key, lane.bytes, lane.decoders, false);
                lane
            }
            None => Lane::default(),
        };
        lane.moves += 1;
        lane
    }

    pub fn put_back(&mut self, key: LaneKey, mut lane: Lane) {
        let tick = self.tick;
        let work = std::mem::take(&mut lane.work);
        (self.work.rebuilt, self.work.applied) = (self.work.rebuilt + work.rebuilt, self.work.applied + work.applied);
        lane.settle();
        let kept = self.interest.kept(&key.1);
        let (now, before) = match self.held.get_mut(&key) {
            Some((slot, used)) => {
                let before = if slot.is_empty() {
                    *slot = lane;
                    (0, 0)
                } else {
                    let before = (slot.bytes, slot.decoders);
                    slot.buffers.append(&mut lane.buffers);
                    slot.settle();
                    before
                };
                *used = tick;
                ((slot.bytes, slot.decoders), before)
            }
            None => {
                let now = (lane.bytes, lane.decoders);
                self.held.insert(key, (lane, tick));
                (now, (0, 0))
            }
        };
        let (held, held_decoders) = if kept { (&mut self.kept, &mut self.kept_decoders) } else { (&mut self.bytes, &mut self.decoders) };
        *held = held.saturating_sub(before.0) + now.0;
        *held_decoders = held_decoders.saturating_sub(before.1) + now.1;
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

    pub fn work(&self) -> PlaneWork {
        self.work
    }

    pub fn epoch(&self, key: LaneKey, first: Hour) -> Option<Arc<Epoch>> {
        let (lane, _) = self.held.get(&key)?;
        lane.buffers.iter().filter(|buffer| buffer.epoch == Some(first)).find_map(|buffer| buffer.held.clone())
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

    pub fn trim(&mut self, cap: u64, decoders: u64) {
        if self.bytes > cap {
            let tick = self.tick;
            for (.., key) in self.order(|lane| !lane.is_empty()) {
                if self.bytes <= cap {
                    break;
                }
                if self.interest.kept(&key.1) || self.held.get(&key).is_some_and(|(_, used)| *used == tick) {
                    continue;
                }
                if let Some((lane, _)) = self.held.remove(&key) {
                    self.bytes = self.bytes.saturating_sub(lane.bytes);
                    self.decoders = self.decoders.saturating_sub(lane.decoders);
                }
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
