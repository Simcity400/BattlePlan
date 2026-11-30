use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::{Failure, Instance, Recording, StateCodec};
use timeline::{Cache, Cursor, Quality, Span};

use crate::core::{Damage, Delivery, Found, Progress, Request};

const CURSORS: usize = 2;

pub trait Read {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery;

    fn progress(&mut self, instance: &Instance) -> Progress;
}

pub struct Store {
    cache: Cache,
    recording: Recording,
    chunks: Vec<Span>,
    cursors: HashMap<(Instance, usize), Vec<Cursor<StateCodec>>>,
    complete: HashMap<(Instance, usize), (u64, u64)>,
    damaged: HashSet<(Instance, usize)>,
    refreshes: u64,
}

impl Store {
    pub fn new(cache: Cache, recording: Recording, branch: Span) -> Self {
        Self { cache, recording, chunks: dataset::chunks(branch), cursors: HashMap::new(), complete: HashMap::new(), damaged: HashSet::new(), refreshes: 0 }
    }

    pub fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    pub fn refreshes(&self) -> u64 {
        self.refreshes
    }

    pub fn repaired(&mut self, damage: &Damage) {
        if let Some(at) = self.chunks.iter().position(|c| *c == damage.chunk) {
            self.damaged.remove(&(damage.instance.clone(), at));
        }
    }

    fn cursor(&mut self, instance: &Instance, chunk: usize, hour: i32) -> Result<Option<&mut Cursor<StateCodec>>, timeline::Error> {
        let key = (instance.clone(), chunk);
        let pool = self.cursors.get(&key).map_or(&[][..], Vec::as_slice);
        let behind = pool.iter().enumerate().filter_map(|(i, c)| c.position().filter(|p| p.hour <= hour).map(|p| (p.hour, i))).max().map(|(_, i)| i);
        let nearest = pool.iter().enumerate().min_by_key(|(_, c)| c.position().map_or(i32::MAX, |p| p.hour)).map(|(i, _)| i);
        let at = match (behind, nearest) {
            (Some(i), _) => i,
            (None, Some(i)) if pool.len() >= CURSORS => i,
            _ => {
                let cache_key = dataset::cache_key(&self.recording, instance, self.chunks[chunk]);
                let Some(cursor) = self.cache.open(&cache_key, self.chunks[chunk], StateCodec)? else { return Ok(None) };
                let pool = self.cursors.entry(key.clone()).or_default();
                pool.push(cursor);
                pool.len() - 1
            }
        };
        Ok(self.cursors.get_mut(&key).and_then(|pool| pool.get_mut(at)))
    }

    fn at(&mut self, instance: &Instance, chunk: usize, hour: i32) -> Result<Option<Found>, timeline::Error> {
        self.refreshes += 1;
        let Some(cursor) = self.cursor(instance, chunk, hour)? else { return Ok(None) };
        let position = match cursor.position() {
            Some(held) if held.hour <= hour => cursor.step_to(hour)?,
            _ => cursor.seek(hour)?,
        };
        let state = cursor.state().map(Arc::clone).ok_or(timeline::Error::Corrupt("no state at a resolved position"))?;
        Ok(Some(Found::Reading { shows: position.shows, quality: position.quality, state }))
    }
}

impl Read for Store {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery {
        let Some(chunk) = dataset::chunk_of(&self.chunks, request.hour) else {
            return Delivery { request: *request, found: Found::Outside };
        };
        let mut found = Found::Nothing;
        for at in (0..=chunk).rev() {
            if self.damaged.contains(&(instance.clone(), at)) {
                found = Found::Damaged(self.chunks[at]);
                break;
            }
            let hour = if at == chunk { request.hour } else { self.chunks[at].last() };
            match self.at(instance, at, hour) {
                Ok(Some(Found::Reading { shows, quality, state })) => {
                    let quality = if at == chunk { quality } else { Quality::Beyond };
                    found = Found::Reading { shows, quality, state };
                    break;
                }
                Ok(_) => {}
                Err(error) => {
                    found = match Failure::of(&error, instance, self.chunks[at]) {
                        Failure::Damaged { chunk, .. } => {
                            self.cursors.remove(&(instance.clone(), at));
                            self.complete.remove(&(instance.clone(), at));
                            self.damaged.insert((instance.clone(), at));
                            Found::Damaged(chunk)
                        }
                        Failure::Other(why) => Found::Failed(why),
                    };
                    break;
                }
            }
        }
        Delivery { request: *request, found }
    }

    fn progress(&mut self, instance: &Instance) -> Progress {
        let (mut hourly, mut daily, mut hours, mut days) = (0u64, 0u64, 0u64, 0u64);
        for chunk in 0..self.chunks.len() {
            let span = self.chunks[chunk];
            hours += u64::try_from(span.last() - span.first() + 1).unwrap_or(0);
            days += u64::from(span.day_count());
            if self.damaged.contains(&(instance.clone(), chunk)) {
                continue;
            }
            if let Some(&(h, d)) = self.complete.get(&(instance.clone(), chunk)) {
                hourly += h;
                daily += d;
                continue;
            }
            self.refreshes += 1;
            let Ok(Some(cursor)) = self.cursor(instance, chunk, i32::MAX) else { continue };
            let Ok(frontier) = cursor.refresh() else { continue };
            let h = u64::try_from(frontier.fine_through - span.first() + 1).unwrap_or(0);
            let d = frontier.coarse_through.map_or(0, |coarse| u64::from(span.day_of(coarse) + 1));
            if frontier.fine_through == span.last() && frontier.coarse_through == Some(span.last()) {
                self.complete.insert((instance.clone(), chunk), (h, d));
            }
            hourly += h;
            daily += d;
        }
        Progress { hours_baked: hourly, hours, days_baked: daily, days }
    }
}
