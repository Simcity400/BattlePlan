use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::plane::Plane;
use crate::source::{Chunks, Epoch};
use crate::{ColumnId, Hour, Kind, RunId};

#[derive(Clone, Debug)]
pub struct Lane {
    pub run: RunId,
    pub column: ColumnId,
    pub chunks: Chunks,
    pub hour: Hour,
    pub epoch: Option<Hour>,
    pub cursor: usize,
    pub plane: Arc<Plane>,
    pub used: u64,
    pub direction: i8,
}

impl Lane {
    fn fresh(run: RunId, column: ColumnId, chunks: Chunks, kind: Kind) -> Self {
        Self { run, column, chunks, hour: Hour::MIN, epoch: None, cursor: 0, plane: Arc::new(Plane::new(kind)), used: 0, direction: 0 }
    }

    pub fn move_to(&mut self, epoch: &Epoch, hour: Hour) {
        let target = epoch.changes.through(hour);
        let forward = self.epoch == Some(epoch.first) && self.hour <= hour && self.cursor <= target;
        self.direction = match hour.cmp(&self.hour) {
            std::cmp::Ordering::Greater => 1,
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => self.direction,
        };
        if forward {
            if self.cursor < target {
                Arc::make_mut(&mut self.plane).apply(&epoch.changes, self.cursor..target);
            }
        } else {
            if Arc::get_mut(&mut self.plane).is_none() {
                self.plane = Arc::new(Plane::new(epoch.snapshot.kind));
            }
            let plane = Arc::get_mut(&mut self.plane).expect("a lane's plane is held by the lane alone after a reset");
            plane.assign(&epoch.snapshot);
            plane.apply(&epoch.changes, 0..target);
        }
        self.epoch = Some(epoch.first);
        self.cursor = target;
        self.hour = hour;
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
}

#[derive(Default)]
pub struct Lanes {
    tick: u64,
    held: HashMap<(RunId, ColumnId, Chunks), Vec<Lane>>,
    interest: HashSet<ColumnId>,
}

impl Lanes {
    pub fn begin(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    pub fn declare(&mut self, columns: impl IntoIterator<Item = ColumnId>) {
        self.interest = columns.into_iter().collect();
    }

    pub fn take(&mut self, run: RunId, column: ColumnId, chunks: Chunks, kind: Kind, epoch: Hour, hour: Hour) -> Lane {
        let tick = self.tick;
        let Some(lanes) = self.held.get_mut(&(run, column, chunks)) else {
            let mut lane = Lane::fresh(run, column, chunks, kind);
            lane.used = tick;
            return lane;
        };
        let best = lanes
            .iter()
            .enumerate()
            .min_by_key(|(_, lane)| (lane.cost(epoch, hour), lane.used))
            .map(|(at, _)| at);
        let mut lane = match best {
            Some(at) => lanes.swap_remove(at),
            None => Lane::fresh(run, column, chunks, kind),
        };
        if lanes.is_empty() {
            self.held.remove(&(run, column, chunks));
        }
        lane.used = tick;
        lane
    }

    pub fn put_back(&mut self, lanes: impl IntoIterator<Item = Lane>) {
        for lane in lanes {
            self.held.entry((lane.run, lane.column, lane.chunks)).or_default().push(lane);
        }
    }

    #[cfg(test)]
    pub fn columns(&self) -> Vec<ColumnId> {
        self.held.values().flatten().map(|lane| lane.column).collect()
    }

    pub fn held(&self) -> u64 {
        self.held.values().flatten().map(|lane| lane.plane.held() as u64).sum()
    }

    pub fn trim(&mut self, cap: u64) {
        let mut total = self.held();
        if total <= cap {
            return;
        }
        let tick = self.tick;
        let mut order: Vec<(bool, u64, (RunId, ColumnId, Chunks), usize)> = self
            .held
            .iter()
            .flat_map(|(&key, lanes)| lanes.iter().map(move |lane| (key, lane)))
            .filter(|(_, lane)| lane.used != tick)
            .map(|(key, lane)| (self.interest.contains(&key.1), lane.used, key, lane.plane.held()))
            .collect();
        order.sort_unstable_by_key(|&(interest, used, ..)| (interest, used));
        for (_, used, key, bytes) in order {
            if total <= cap {
                break;
            }
            if let Some(lanes) = self.held.get_mut(&key)
                && let Some(at) = lanes.iter().position(|lane| lane.used == used)
            {
                lanes.swap_remove(at);
                total = total.saturating_sub(bytes as u64);
                if lanes.is_empty() {
                    self.held.remove(&key);
                }
            }
        }
    }
}
