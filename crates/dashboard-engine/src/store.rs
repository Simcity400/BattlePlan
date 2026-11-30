use std::collections::HashMap;
use std::sync::Arc;

use dataset::{Instance, Recording, StateCodec};
use timeline::{Cache, Cursor, Quality, Span};

use crate::core::{Delivery, Found, Progress, Request, Which};

pub trait Read {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery;

    fn progress(&mut self, instance: &Instance) -> Progress;
}

pub struct Store {
    cache: Cache,
    recording: Recording,
    chunks: Vec<Span>,
    cursors: HashMap<(Instance, Which, usize), Cursor<StateCodec>>,
}

impl Store {
    pub fn new(cache: Cache, recording: Recording, branch: Span) -> Self {
        Self { cache, recording, chunks: dataset::chunks(branch), cursors: HashMap::new() }
    }

    pub fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn cursor(&mut self, instance: &Instance, which: Which, chunk: usize) -> Result<Option<&mut Cursor<StateCodec>>, timeline::Error> {
        let key = (instance.clone(), which, chunk);
        if !self.cursors.contains_key(&key) {
            let cache_key = dataset::cache_key(&self.recording, instance, self.chunks[chunk]);
            match self.cache.open(&cache_key, StateCodec)? {
                Some(cursor) => {
                    self.cursors.insert(key.clone(), cursor);
                }
                None => return Ok(None),
            }
        }
        Ok(self.cursors.get_mut(&key))
    }

    fn at(&mut self, instance: &Instance, which: Which, chunk: usize, hour: i32) -> Result<Option<Found>, timeline::Error> {
        let Some(cursor) = self.cursor(instance, which, chunk)? else { return Ok(None) };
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
            return Delivery { request: *request, found: Found::Nothing };
        };
        let mut found = Found::Nothing;
        for at in (0..=chunk).rev() {
            let hour = if at == chunk { request.hour } else { self.chunks[at].last() };
            match self.at(instance, request.which, at, hour) {
                Ok(Some(Found::Reading { shows, quality, state })) => {
                    let quality = if at == chunk { quality } else { Quality::Beyond };
                    found = Found::Reading { shows, quality, state };
                    break;
                }
                Ok(_) => {}
                Err(error) => {
                    found = Found::Failed(error.to_string());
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
            let Ok(Some(cursor)) = self.cursor(instance, Which::Now, chunk) else { continue };
            let Ok(frontier) = cursor.refresh() else { continue };
            hourly += u64::try_from(frontier.fine_through - span.first() + 1).unwrap_or(0);
            if let Some(coarse) = frontier.coarse_through {
                daily += u64::from(span.day_of(coarse) + 1);
            }
        }
        let share = |a: u64, b: u64| if b == 0 { 0.0 } else { (a as f64 / b as f64) as f32 };
        Progress { hourly: share(hourly, hours), daily: share(daily, days) }
    }
}
