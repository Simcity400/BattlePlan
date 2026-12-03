use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::plane::Plane;
use crate::source::{Chunks, Epoch};
use crate::{ColumnId, Hour, Kind, RunId};

pub type LaneKey = (RunId, ColumnId, Chunks);

#[derive(Debug)]
pub struct Buffer {
    pub plane: Arc<Plane>,
    epoch: Option<Hour>,
    cursor: usize,
    hour: Hour,
    used: u64,
}

impl Buffer {
    fn fresh(kind: Kind) -> Self {
        Self { plane: Arc::new(Plane::new(kind)), epoch: None, cursor: 0, hour: Hour::MIN, used: 0 }
    }

    fn free(&self) -> bool {
        Arc::strong_count(&self.plane) == 1 && Arc::weak_count(&self.plane) == 0
    }

    fn cost(&self, epoch: Hour, hour: Hour) -> u64 {
        if self.epoch == Some(epoch) && self.hour == hour {
            0
        } else if self.epoch == Some(epoch) && self.hour < hour {
            1 + u64::try_from(i64::from(hour) - i64::from(self.hour)).unwrap_or(u64::MAX - 1)
        } else {
            u64::MAX
        }
    }

    fn move_to(&mut self, epoch: &Epoch, hour: Hour) {
        let target = epoch.changes.through(hour);
        let forward = self.epoch == Some(epoch.first) && self.hour <= hour && self.cursor <= target;
        let plane = Arc::get_mut(&mut self.plane).expect("a buffer is moved only while no answer holds it");
        if forward {
            if self.cursor < target {
                plane.apply(&epoch.changes, self.cursor..target);
            }
        } else {
            plane.assign(&epoch.snapshot);
            plane.apply(&epoch.changes, 0..target);
        }
        self.epoch = Some(epoch.first);
        self.cursor = target;
        self.hour = hour;
    }
}

#[derive(Debug, Default)]
pub struct Lane {
    pub served: Vec<Arc<Plane>>,
    buffers: Vec<Buffer>,
    moves: u64,
    bytes: u64,
    pub direction: i8,
    last: Option<Hour>,
}

impl Lane {
    pub fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }

    pub fn serve(&mut self, kind: Kind, epoch: &Epoch, hour: Hour) -> Arc<Plane> {
        let moves = self.moves;
        let best = self
            .buffers
            .iter()
            .enumerate()
            .filter(|(_, buffer)| buffer.used != moves && buffer.free())
            .min_by_key(|(_, buffer)| (buffer.cost(epoch.first, hour), buffer.used))
            .map(|(at, _)| at);
        let at = match best {
            Some(at) => at,
            None => {
                self.buffers.push(Buffer::fresh(kind));
                self.buffers.len() - 1
            }
        };
        let buffer = &mut self.buffers[at];
        buffer.move_to(epoch, hour);
        buffer.used = moves;
        self.direction = match self.last.map(|last| hour.cmp(&last)) {
            Some(std::cmp::Ordering::Greater) => 1,
            Some(std::cmp::Ordering::Less) => -1,
            _ => self.direction,
        };
        self.last = Some(hour);
        Arc::clone(&buffer.plane)
    }

    fn settle(&mut self) -> u64 {
        let moves = self.moves;
        self.buffers.retain(|buffer| buffer.used + 1 >= moves);
        self.bytes = self.buffers.iter().map(|buffer| buffer.plane.held() as u64).sum();
        self.bytes
    }
}

#[derive(Default)]
pub struct Lanes {
    tick: u64,
    held: HashMap<LaneKey, (Lane, u64)>,
    interest: HashMap<u64, HashSet<ColumnId>>,
    bytes: u64,
}

impl Lanes {
    pub fn begin(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    pub fn declare(&mut self, asker: u64, columns: impl IntoIterator<Item = ColumnId>) {
        let held = self.interest.entry(asker).or_default();
        held.clear();
        held.extend(columns);
    }

    pub fn withdraw(&mut self, asker: u64) {
        self.interest.remove(&asker);
    }

    pub fn wanted(&self, column: ColumnId) -> bool {
        self.interest.values().any(|held| held.contains(&column))
    }

    #[cfg(test)]
    pub fn interest(&self) -> HashSet<ColumnId> {
        self.interest.values().flatten().copied().collect()
    }

    pub fn take(&mut self, key: LaneKey) -> Lane {
        let mut lane = match self.held.get_mut(&key) {
            Some((lane, _)) => {
                self.bytes = self.bytes.saturating_sub(lane.bytes);
                std::mem::take(lane)
            }
            None => Lane::default(),
        };
        lane.moves += 1;
        lane
    }

    pub fn put_back(&mut self, key: LaneKey, mut lane: Lane) {
        let tick = self.tick;
        let bytes = lane.settle();
        match self.held.get_mut(&key) {
            Some((slot, used)) => {
                if slot.is_empty() {
                    *slot = lane;
                } else {
                    self.bytes = self.bytes.saturating_sub(slot.bytes);
                    slot.buffers.append(&mut lane.buffers);
                    slot.settle();
                }
                *used = tick;
                self.bytes += slot.bytes;
            }
            None => {
                self.held.insert(key, (lane, tick));
                self.bytes += bytes;
            }
        }
    }

    pub fn held(&self) -> u64 {
        self.bytes
    }

    #[cfg(test)]
    pub fn columns(&self) -> Vec<ColumnId> {
        self.held.iter().filter(|(_, (lane, _))| !lane.is_empty()).map(|(key, _)| key.1).collect()
    }

    pub fn trim(&mut self, cap: u64) {
        if self.bytes <= cap {
            return;
        }
        let tick = self.tick;
        let mut order: Vec<(bool, u64, LaneKey)> = self
            .held
            .iter()
            .filter(|(_, (lane, used))| *used != tick && !lane.is_empty())
            .map(|(&key, (_, used))| (self.wanted(key.1), *used, key))
            .collect();
        order.sort_unstable_by_key(|&(interest, used, _)| (interest, used));
        for (.., key) in order {
            if self.bytes <= cap {
                break;
            }
            if let Some((lane, _)) = self.held.remove(&key) {
                self.bytes = self.bytes.saturating_sub(lane.bytes);
            }
        }
    }
}
