
use crate::table_capture::{CaptureRows, grow_capacity};
use engine_allocation::{SharedBox, filled, oom};
use engine_native_intelligence::country_intel_row::Row;
use std::sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

pub struct Buffer {
    pub rows: CaptureRows<Row>,
    pub scratch: Vec<u8>,
    pub reserved_required: usize,
}

impl Buffer {
    fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes() + self.scratch.capacity()
    }
}

struct Slot {
    buffer: Option<Box<Buffer>>,
    missed: bool,
    rows_cap: usize,
    scratch_cap: usize,
    released: bool,
}

struct Inner {
    slot: Mutex<Slot>,
    bytes: AtomicUsize,
}

#[derive(Clone)]
pub struct Home(SharedBox<Inner>);

impl Home {
    pub fn try_new(rows: usize, scratch: usize) -> std::io::Result<Self> {
        let rows_buf = CaptureRows::new(rows);
        if crate::allocation::failed() {
            return Err(oom());
        }
        let buffer = engine_allocation::boxed(Buffer {
            rows: rows_buf,
            scratch: filled(scratch, 0)?,
            reserved_required: 0,
        })?;
        Ok(Self(engine_allocation::shared(Inner {
            bytes: AtomicUsize::new(buffer.allocated_bytes()),
            slot: Mutex::new(Slot {
                rows_cap: rows,
                scratch_cap: scratch,
                released: false,
                buffer: Some(buffer),
                missed: false,
            }),
        })?))
    }

    pub fn grow(&self, capacity: &mut usize) {
        let mut buffer = {
            let mut guard = self.slot();
            let slot = &mut *guard;
            if slot.released {
                slot.rows_cap = slot.rows_cap.max(*capacity);
                if let Some(buffer) = slot.buffer.as_mut() {
                    grow_capacity(capacity, buffer.reserved_required);
                    slot.rows_cap = slot.rows_cap.max(*capacity);
                    buffer.reserved_required = 0;
                }
                return;
            }
            match slot.buffer.take() {
                Some(buffer)
                    if buffer.rows.rows.len() < *capacity
                        || buffer.reserved_required > *capacity =>
                {
                    buffer
                }
                idle => {
                    slot.buffer = idle;
                    return;
                }
            }
        };
        grow_capacity(capacity, buffer.reserved_required);
        buffer.rows.grow(capacity);
        buffer.rows.reset();
        buffer.reserved_required = 0;
        let bytes = buffer.allocated_bytes();
        self.0.bytes.store(bytes, Ordering::Relaxed);
        let mut slot = self.slot();
        slot.rows_cap = slot.rows_cap.max(buffer.rows.rows.capacity());
        slot.scratch_cap = slot.scratch_cap.max(buffer.scratch.capacity());
        slot.released = false;
        slot.buffer = Some(buffer);
    }


    pub fn allocated_bytes(&self) -> usize {
        self.0.bytes.load(Ordering::Relaxed)
    }

    pub fn release_idle(&self) {
        let mut guard = self.slot();
        let Slot {
            buffer,
            rows_cap,
            scratch_cap,
            released,
            ..
        } = &mut *guard;
        let Some(buffer) = buffer.as_mut() else {
            return;
        };
        if *released && buffer.allocated_bytes() == 0 {
            return;
        }
        *rows_cap = (*rows_cap).max(buffer.rows.rows.capacity());
        *scratch_cap = (*scratch_cap).max(buffer.scratch.capacity());
        buffer.rows.release();
        buffer.scratch = Vec::new();
        *released = true;
        self.0
            .bytes
            .store(buffer.allocated_bytes(), Ordering::Relaxed);
    }


    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.0.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub enum Walk<'a> {
    Skip,
    Busy,
    Ready(&'a mut Buffer),
}

#[derive(Default)]
pub struct Loan {
    home: Option<Home>,
    buffer: Option<Box<Buffer>>,
}

impl Loan {
    pub fn new(home: Home) -> Self {
        Self {
            home: Some(home),
            buffer: None,
        }
    }

    pub fn home(&self) -> Option<&Home> {
        self.home.as_ref()
    }

    pub fn borrow(&mut self, due: bool) -> Walk<'_> {
        if self.buffer.is_none() {
            let Some(home) = &self.home else {
                return if due { Walk::Busy } else { Walk::Skip };
            };
            let mut slot = home.slot();
            if !due && !slot.missed {
                return Walk::Skip;
            }
            let Some(mut buffer) = slot.buffer.take() else {
                slot.missed = true;
                return Walk::Busy;
            };
            slot.missed = false;
            let rehydrate = if slot.released {
                slot.released = false;
                Some((slot.rows_cap, slot.scratch_cap))
            } else {
                None
            };
            drop(slot);
            if let Some((mut rows_cap, scratch_cap)) = rehydrate {
                buffer.rows.grow(&mut rows_cap);
                if buffer.scratch.len() < scratch_cap {
                    let _ = engine_allocation::advisory(|| {
                        engine_allocation::resize(&mut buffer.scratch, scratch_cap, 0)
                    });
                }
                home.0
                    .bytes
                    .store(buffer.allocated_bytes(), Ordering::Relaxed);
            }
            self.buffer = Some(buffer);
        }
        Walk::Ready(self.buffer.as_deref_mut().expect("borrowed above"))
    }

    pub fn rows(&self) -> Option<&[Row]> {
        self.buffer
            .as_deref()
            .map(|buffer| buffer.rows.rows.as_slice())
    }

    pub fn grow(&mut self, capacity: &mut usize) {
        let Some(home) = &self.home else {
            return;
        };
        let Some(mut buffer) = self.buffer.take() else {
            home.grow(capacity);
            return;
        };
        grow_capacity(capacity, buffer.reserved_required);
        buffer.rows.grow(capacity);
        buffer.rows.reset();
        buffer.reserved_required = 0;
        let bytes = buffer.allocated_bytes();
        home.0.bytes.store(bytes, Ordering::Relaxed);
        let mut slot = home.slot();
        slot.rows_cap = slot.rows_cap.max(buffer.rows.rows.capacity());
        slot.scratch_cap = slot.scratch_cap.max(buffer.scratch.capacity());
        slot.released = false;
        slot.buffer = Some(buffer);
    }

    pub fn release(&mut self) {
        if let (Some(home), Some(buffer)) = (&self.home, self.buffer.take()) {
            home.slot().buffer = Some(buffer);
        }
    }
}

impl Drop for Loan {
    fn drop(&mut self) {
        self.release();
    }
}
