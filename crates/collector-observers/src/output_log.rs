use crate::opinion_changes::Padded;
use collector_primitives::{
    asymmetric::{FlightGate, FlightGuard},
    spill_stack::SpillStack,
};
use std::sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};


pub const STORAGE_FAILED: &str = "output log entry storage allocation failed";

pub struct Log {
    pub capacity: AtomicUsize,
    pub cursor: Padded<AtomicU64>,
    pub epoch: AtomicU64,
    pub enabled: AtomicBool,
    pub active: Padded<AtomicUsize>,
    gate: FlightGate,
    pub consumed: AtomicU64,
    pub required: AtomicUsize,
    lost: AtomicU64,
}

pub struct Spill<T> {
    pushed: SpillStack<(u64, T)>,
    held: Mutex<Vec<(u64, T)>>,
}

impl<T> Default for Spill<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Spill<T> {
    pub const fn new() -> Self {
        Self {
            pushed: SpillStack::new(),
            held: Mutex::new(Vec::new()),
        }
    }
    fn held(&self, from: u64) -> (MutexGuard<'_, Vec<(u64, T)>>, Option<u64>) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let refused = self.pushed.take_into(&mut held).err().and_then(|taken| {
            taken
                .map(|(index, _)| index)
                .filter(|&index| index >= from)
                .min()
        });
        (held, refused)
    }
    fn push(&self, index: u64, entry: T) -> bool {
        self.pushed.push((index, entry)).is_ok()
    }
    fn discard_before(&self, index: u64) -> Option<u64> {
        let (mut held, refused) = self.held(index);
        held.retain(|&(at, _)| at >= index);
        refused
    }
    #[doc = " After every writer and drain has left: frees the storage."]
    pub fn release(&self) {
        drop(self.pushed.take());
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Vec::new();
    }
}

#[inline(always)]
pub fn raise(value: &AtomicUsize, minimum: usize, order: Ordering) {
    if value.load(Ordering::Relaxed) < minimum {
        value.fetch_max(minimum, order);
    }
}

pub struct Call<'a> {
    _guard: FlightGuard<'a>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drained {
    pub epoch: u64,
    pub first: u64,
    pub cursor: u64,
    pub copied: usize,
    pub pending: usize,
}

pub struct DrainCounters<'a> {
    pub drains: &'a AtomicU64,
    pub copied: &'a AtomicU64,
    pub overflow: &'a AtomicU64,
    pub unobserved: &'a AtomicU64,
}

pub enum Reserved {
    Slot(usize),
    Spill,
}

impl Log {
    pub const fn new(capacity: usize) -> Self {
        Self {
            capacity: AtomicUsize::new(capacity),
            cursor: Padded(AtomicU64::new(0)),
            epoch: AtomicU64::new(1),
            enabled: AtomicBool::new(false),
            active: Padded(AtomicUsize::new(0)),
            gate: FlightGate::new(0),
            consumed: AtomicU64::new(0),
            required: AtomicUsize::new(0),
            lost: AtomicU64::new(u64::MAX),
        }
    }
    pub fn invalidate(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
    #[inline(always)]
    pub fn enter(&self) -> Call<'_> {
        Call {
            _guard: self.gate.enter(false),
        }
    }
    pub fn active(&self) -> usize {
        self.active
            .load(Ordering::SeqCst)
            .saturating_add(self.gate.active())
    }
    pub fn reserve(&self) -> (u64, Reserved) {
        let consumed = self.consumed.load(Ordering::Acquire);
        let index = self.cursor.fetch_add(1, Ordering::SeqCst);
        let waiting = index.wrapping_add(1).wrapping_sub(consumed);
        raise(&self.required, waiting as usize, Ordering::Relaxed);
        let capacity = self.capacity.load(Ordering::Acquire) as u64;
        if waiting <= capacity {
            (index, Reserved::Slot((index % capacity) as usize))
        } else {
            (index, Reserved::Spill)
        }
    }
    pub fn finish(&self, index: u64) {
        if self.consumed.load(Ordering::Acquire) > index
            && self.cursor.load(Ordering::SeqCst).wrapping_sub(index)
                > self.capacity.load(Ordering::Acquire) as u64
        {
            self.invalidate();
        }
    }
    pub fn spill<T>(&self, spill: &Spill<T>, index: u64, entry: T) {
        if !spill.push(index, entry) {
            self.lost.fetch_min(index, Ordering::AcqRel);
            self.invalidate();
        }
    }
    fn skip<T>(&self, spill: &Spill<T>, cursor: u64) {
        self.consumed.store(cursor, Ordering::Release);
        if let Some(index) = spill.discard_before(cursor) {
            self.lost.fetch_min(index, Ordering::AcqRel);
        }
    }
    pub fn drain<T: Copy + Default>(
        &self,
        output: &mut Vec<T>,
        spill: &Spill<T>,
        entry: impl Fn(usize) -> Option<T>,
        unavailable: impl FnOnce() -> Option<&'static str>,
        restarted: &'static str,
        counters: DrainCounters<'_>,
    ) -> Result<Drained, &'static str> {
        self.drain_buffer(
            engine_native_memory::walk::Buffer::Growing(output),
            spill,
            entry,
            unavailable,
            restarted,
            counters,
        )
    }
    pub fn drain_buffer<T: Copy + Default>(
        &self,
        mut output: engine_native_memory::walk::Buffer<'_, T>,
        spill: &Spill<T>,
        entry: impl Fn(usize) -> Option<T>,
        unavailable: impl FnOnce() -> Option<&'static str>,
        restarted: &'static str,
        counters: DrainCounters<'_>,
    ) -> Result<Drained, &'static str> {
        counters.drains.fetch_add(1, Ordering::Relaxed);
        let first = self.consumed.load(Ordering::Relaxed);
        let cursor = self.cursor.load(Ordering::SeqCst);
        let epoch = self.epoch.load(Ordering::SeqCst);
        if let Some(reason) = unavailable() {
            counters.unobserved.fetch_add(1, Ordering::Relaxed);
            self.skip(spill, cursor);
            return Err(reason);
        }
        let pending = cursor.wrapping_sub(first) as usize;
        self.required.fetch_max(pending, Ordering::Relaxed);
        let lost = || {
            let _ = self
                .lost
                .try_update(Ordering::AcqRel, Ordering::Acquire, |lost| {
                    (lost < cursor).then_some(u64::MAX)
                });
            counters.overflow.fetch_add(1, Ordering::Relaxed);
            self.skip(spill, cursor);
            Err(STORAGE_FAILED)
        };
        if self.lost.load(Ordering::Acquire) < cursor {
            return lost();
        }
        if self.active.load(Ordering::SeqCst) != 0 || self.gate.any_active() {
            return Ok(Drained {
                epoch,
                first,
                cursor,
                copied: 0,
                pending,
            });
        }
        output
            .ensure(pending)
            .map_err(|_| "output log drain allocation failed")?;
        let copied = pending.min(output.len());
        let capacity = self.capacity.load(Ordering::Acquire) as u64;
        let mut missing = false;
        {
            let (mut held, refused) = spill.held(first);
            if let Some(index) = refused {
                self.lost.fetch_min(index, Ordering::AcqRel);
                if index < cursor {
                    drop(held);
                    return lost();
                }
            }
            held.sort_unstable_by_key(|&(index, _)| index);
            let stale = held.partition_point(|&(index, _)| index < first);
            held.drain(..stale);
            let mut taken = 0;
            for (offset, out) in output[..copied].iter_mut().enumerate() {
                let index = first + offset as u64;
                *out = match held.get(taken) {
                    Some(&(at, value)) if at == index => {
                        taken += 1;
                        value
                    }
                    _ => index
                        .checked_rem(capacity)
                        .and_then(|slot| entry(slot as usize))
                        .unwrap_or_else(|| {
                            missing = true;
                            T::default()
                        }),
                };
            }
            held.drain(..taken);
        }
        if missing {
            return lost();
        }
        if self.epoch.load(Ordering::SeqCst) != epoch {
            counters.unobserved.fetch_add(1, Ordering::Relaxed);
            self.skip(spill, cursor);
            return Err(restarted);
        }
        self.consumed
            .store(first + copied as u64, Ordering::Release);
        counters.copied.fetch_add(copied as u64, Ordering::Relaxed);
        Ok(Drained {
            epoch,
            first,
            cursor,
            copied,
            pending,
        })
    }
}
