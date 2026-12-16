use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dataset::level::{Held, Population};
use dataset::stream::Decoder;
use dataset::{Dataset, Facts, Fold, Hour, Instance, State};

pub const EVERY: i32 = 1024;
pub const KEPT_BYTES: usize = 4 << 20;
pub const GAP: &str = dataset::live::GAP;

type Records = Vec<(u128, Vec<u8>)>;

struct Walk {
    name: String,
    stretch: (i32, i32),
    fold: Box<dyn Fold>,
    at: i32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Walking {
    pub hours: u64,
    pub checkpoints: usize,
    pub kept: usize,
}

pub struct Walks {
    walks: Mutex<Vec<Walk>>,
    checkpoints: Mutex<BTreeMap<(String, i32, i32), Records>>,
    kept: Mutex<usize>,
    hours: AtomicU64,
    #[cfg(test)]
    kept_bytes: usize,
}

impl Default for Walks {
    fn default() -> Self {
        Self {
            walks: Mutex::default(),
            checkpoints: Mutex::default(),
            kept: Mutex::default(),
            hours: AtomicU64::new(0),
            #[cfg(test)]
            kept_bytes: KEPT_BYTES,
        }
    }
}

#[cfg(test)]
impl Walks {
    pub(crate) fn with_limits(kept_bytes: usize) -> Self {
        Self { kept_bytes, ..Self::default() }
    }
}

fn size(records: &Records) -> usize {
    records.iter().map(|(_, bytes)| 16 + bytes.len()).sum()
}

fn series_of(fold: &mut dyn Fold, seed: bool, out: &mut Vec<u8>) {
    out.clear();
    if let Some(series) = fold.series() {
        if seed {
            series.seed(out);
        } else {
            series.take(out);
        }
    }
}

impl Walks {
    pub fn walking(&self) -> Walking {
        Walking { hours: self.hours.load(Ordering::Relaxed), checkpoints: self.checkpoints.lock().unwrap_or_else(PoisonError::into_inner).len(), kept: *self.kept.lock().unwrap_or_else(PoisonError::into_inner) }
    }

    pub fn clear_walks(&self) {
        self.walks.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    #[cfg(test)]
    pub(crate) fn retained_walks(&self) -> usize {
        self.walks.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    fn store_walk(&self, walk: Walk) {
        let mut walks = self.walks.lock().unwrap_or_else(PoisonError::into_inner);
        walks.retain(|held| !(held.name == walk.name && held.stretch == walk.stretch));
        walks.push(walk);
    }

    fn step(&self, walk: &mut Walk) {
        let (first, _) = walk.stretch;
        walk.at += 1;
        walk.fold.step_into(&Hour::without_tables(walk.at, walk.at == first));
        self.hours.fetch_add(1, Ordering::Relaxed);
    }

    fn flush(&self, walk: &mut Walk) {
        walk.fold.finish_steps();
        walk.fold.settle();
    }

    fn checkpoint(&self, walk: &mut Walk) {
        let (first, _) = walk.stretch;
        if (walk.at - first) % EVERY != EVERY - 1 {
            return;
        }
        let key = (walk.name.clone(), first, walk.at);
        {
            let checkpoints = self.checkpoints.lock().unwrap_or_else(PoisonError::into_inner);
            if checkpoints.contains_key(&key) {
                return;
            }
        }
        self.flush(walk);
        let mut records: Records = Vec::new();
        if !walk.fold.export(&mut |key, bytes| records.push((key, bytes.to_vec()))) {
            return;
        }
        let mut checkpoints = self.checkpoints.lock().unwrap_or_else(PoisonError::into_inner);
        if checkpoints.contains_key(&key) {
            return;
        }
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = size(&records);
        #[cfg(test)]
        let limit = self.kept_bytes;
        #[cfg(not(test))]
        let limit = KEPT_BYTES;
        if *kept + bytes > limit {
            return;
        }
        *kept += bytes;
        checkpoints.insert(key, records);
    }

    fn walk_to_until(&self, walk: &mut Walk, hour: i32, cancelled: impl Fn() -> bool) -> bool {
        let mut scratch = Vec::new();
        let mut steps = 0u32;
        while walk.at < hour {
            if steps & 0xff == 0 && cancelled() {
                return false;
            }
            self.step(walk);
            series_of(walk.fold.as_mut(), false, &mut scratch);
            self.checkpoint(walk);
            steps = steps.wrapping_add(1);
        }
        true
    }

    fn opened(&self, dataset: &'static Dataset, instance: &Instance, facts: &Facts, stretch: (i32, i32), hour: i32) -> Result<Walk, String> {
        let name = instance.to_string();
        let mut fold = (dataset.open)(instance, facts);
        let nearest = (hour >= stretch.0)
            .then(|| {
                let checkpoints = self.checkpoints.lock().unwrap_or_else(PoisonError::into_inner);
                checkpoints.range((name.clone(), stretch.0, stretch.0)..=(name.clone(), stretch.0, hour)).next_back().map(|((_, _, at), records)| (*at, records.clone()))
            })
            .flatten();
        match nearest {
            Some((at, records)) => {
                fold.import(&records).map_err(|why| format!("{instance} could not take up its kept state at hour {at}: {why}"))?;
                Ok(Walk { name, stretch, fold, at })
            }
            None => Ok(Walk { name, stretch, fold, at: stretch.0 - 1 }),
        }
    }

    pub fn state(&self, dataset: &'static Dataset, instance: &Instance, facts: &Facts, stretch: (i32, i32), hour: i32) -> Result<Arc<State>, String> {
        self.state_until(dataset, instance, facts, stretch, hour, || false).map(|state| state.expect("uncancellable walk completes"))
    }

    pub fn state_until(&self, dataset: &'static Dataset, instance: &Instance, facts: &Facts, stretch: (i32, i32), hour: i32, cancelled: impl Fn() -> bool) -> Result<Option<Arc<State>>, String> {
        let name = instance.to_string();
        let held = {
            let mut walks = self.walks.lock().unwrap_or_else(PoisonError::into_inner);
            walks.iter().position(|walk| walk.name == name && walk.stretch == stretch).map(|at| walks.remove(at))
        };
        let mut walk = match held {
            Some(walk) if walk.at <= hour => walk,
            _ => self.opened(dataset, instance, facts, stretch, hour)?,
        };
        if let Some(window) = walk.fold.window() {
            let start = stretch.0.max(hour.saturating_sub(window - 1));
            if walk.at < start - 1 {
                let mut fresh = (dataset.open)(instance, facts);
                fresh.step_into(&Hour::without_tables(start, true));
                self.hours.fetch_add(1, Ordering::Relaxed);
                walk = Walk { name, stretch, fold: fresh, at: start };
            }
        }
        let completed = self.walk_to_until(&mut walk, hour, cancelled);
        let answer = if !completed {
            Ok(None)
        } else {
            self.flush(&mut walk);
            match walk.fold.fault() {
                Some(why) => Err(format!("{instance} could not be read at hour {hour}: {why}")),
                None => Ok(Some(walk.fold.state())),
            }
        };
        self.store_walk(walk);
        answer
    }

    pub fn timeline(&self, dataset: &'static Dataset, instance: &Instance, facts: &Facts, stretches: &[(u32, i32, i32)], from: i32, through: i32) -> Result<Vec<(i32, Vec<(u64, Held)>)>, String> {
        self.timeline_until(dataset, instance, facts, stretches, from, through, || false)
            .map(|rows| rows.expect("uncancellable timeline completes"))
    }

    pub fn timeline_until(
        &self,
        dataset: &'static Dataset,
        instance: &Instance,
        facts: &Facts,
        stretches: &[(u32, i32, i32)],
        from: i32,
        through: i32,
        cancelled: impl Fn() -> bool,
    ) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
        let mut out = Vec::new();
        let mut decoder = Decoder::default();
        let mut population = Population::default();
        let mut bytes = Vec::new();
        let mut seeded = false;
        let mut held: Option<Box<dyn Fold>> = None;
        let mut settle = |fold: &mut dyn Fold, hour: i32, bytes: &mut Vec<u8>| -> Result<(), String> {
            series_of(fold, !seeded, bytes);
            seeded = true;
            let records = decoder.hour(hour, bytes).map_err(|error| format!("{instance}'s walked series does not decode at hour {hour}: {error}"))?;
            out.push((hour, population.hour(hour, &records)));
            Ok(())
        };
        let mut hour = from;
        let mut steps = 0u32;
        while hour <= through {
            if steps & 0xff == 0 && cancelled() {
                return Ok(None);
            }
            let at = stretches.partition_point(|&(_, _, last)| last < hour);
            match stretches.get(at).copied().filter(|&(_, first, _)| first <= hour) {
                None => {
                    let end = stretches.get(at).map_or(through, |&(_, first, _)| first.saturating_sub(1)).min(through);
                    let fold = held.get_or_insert_with(|| (dataset.open)(instance, facts));
                    for gap in hour..=end {
                        if steps & 0xff == 0 && cancelled() {
                            return Ok(None);
                        }
                        fold.gap_at(gap, GAP);
                        fold.settle();
                        settle(fold.as_mut(), gap, &mut bytes)?;
                        steps = steps.wrapping_add(1);
                    }
                    hour = end.saturating_add(1);
                }
                Some((_, first, last)) => {
                    let end = last.min(through);
                    let name = instance.to_string();
                    let mut walk = match held.take() {
                        Some(fold) => Walk { name, stretch: (first, last), fold, at: first - 1 },
                        None => {
                            let kept = {
                                let mut walks = self.walks.lock().unwrap_or_else(PoisonError::into_inner);
                                walks.iter().position(|walk| walk.name == name && walk.stretch == (first, last) && walk.at <= hour).map(|at| walks.remove(at))
                            };
                            match kept {
                                Some(walk) => walk,
                                None => self.opened(dataset, instance, facts, (first, last), hour - 1)?,
                            }
                        }
                    };
                    if walk.at < hour - 1 && !self.walk_to_until(&mut walk, hour - 1, &cancelled) {
                        self.store_walk(walk);
                        return Ok(None);
                    }
                    if walk.at == hour {
                        settle(walk.fold.as_mut(), walk.at, &mut bytes)?;
                    }
                    while walk.at < end {
                        if steps & 0xff == 0 && cancelled() {
                            self.store_walk(walk);
                            return Ok(None);
                        }
                        self.step(&mut walk);
                        settle(walk.fold.as_mut(), walk.at, &mut bytes)?;
                        self.checkpoint(&mut walk);
                        steps = steps.wrapping_add(1);
                    }
                    self.flush(&mut walk);
                    if let Some(why) = walk.fold.fault() {
                        return Err(format!("{instance} could not be read at hour {}: {why}", walk.at));
                    }
                    if end == through {
                        self.store_walk(walk);
                    } else {
                        held = Some(walk.fold);
                    }
                    hour = end.saturating_add(1);
                }
            }
        }
        Ok(Some(out))
    }
}

#[cfg(test)]
#[path = "walked_tests.rs"]
mod tests;
