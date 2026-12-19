
use engine_native_memory::walk::Outcome;
use std::mem::size_of;

const UNAVAILABLE: Outcome = Outcome::Unavailable {
    reason: "clock unavailable",
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drained {
    pub epoch: u64,
    pub first: u64,
    pub cursor: u64,
    pub copied: usize,
    pub pending: usize,
}

impl Drained {
    pub fn complete(&self) -> bool {
        self.cursor.saturating_sub(self.first) <= self.copied as u64
    }
}

pub fn bounded(outcome: Outcome, capacity: usize) -> Outcome {
    if outcome.len() > capacity {
        Outcome::Unavailable {
            reason: "walker row count exceeds allocated buffer",
        }
    } else if matches!(outcome, Outcome::Truncated { unread_rows: 0, .. }) {
        Outcome::Unavailable {
            reason: "walker marked truncation without missing rows",
        }
    } else {
        outcome
    }
}

pub struct Sources<'a, T> {
    pub rows: &'a [T],
    pub outcome: Outcome,
}

pub struct CaptureRows<R> {
    pub rows: Vec<R>,
    pub outcome: Outcome,
    failed_len: usize,
    failed_required: usize,
}

impl<R: Default> CaptureRows<R> {
    pub fn new(capacity: usize) -> Self {
        Self {
            rows: engine_allocation::owned_vec(engine_allocation::default_vec(capacity)),
            outcome: UNAVAILABLE,
            failed_len: 0,
            failed_required: 0,
        }
    }

    pub fn reset(&mut self) {
        self.outcome = UNAVAILABLE;
        self.failed_len = 0;
        self.failed_required = 0;
    }

    pub fn fail(&mut self, outcome: Outcome) {
        debug_assert!(matches!(outcome, Outcome::Unavailable { .. }));
        match self.outcome {
            Outcome::Rows { len } => self.failed_len = self.failed_len.max(len),
            Outcome::Truncated { len, unread_rows } => {
                self.failed_required = self
                    .failed_required
                    .max(len.saturating_add(unread_rows as usize));
            }
            Outcome::Unavailable { .. } => {}
        }
        self.outcome = outcome;
    }

    pub fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * size_of::<R>()
    }

    pub fn record_demand(&self, capacity: &mut usize) {
        grow_capacity(capacity, self.failed_len);
        grow_capacity(capacity, self.outcome.len());
        let margin = |cap: usize| if cap > 256 { cap / 8 } else { cap / 4 };
        if self.failed_len > 0 && self.failed_len >= capacity.saturating_sub(margin(*capacity)) {
            let required = capacity.saturating_add(1);
            grow_capacity(capacity, required);
        }
        grow_capacity(capacity, self.failed_required);
        match self.outcome {
            Outcome::Rows { len }
                if len > 0 && len >= capacity.saturating_sub(margin(*capacity)) =>
            {
                let required = capacity.saturating_add(1);
                grow_capacity(capacity, required);
            }
            Outcome::Truncated { len, unread_rows } => {
                grow_capacity(capacity, len.saturating_add(unread_rows as usize));
            }
            _ => {}
        }
    }

    pub fn grow(&mut self, capacity: &mut usize) {
        self.record_demand(capacity);
        grow_vec(&mut self.rows, *capacity);
    }

    pub fn release(&mut self) {
        self.rows = Vec::new();
    }
}

pub fn grow_capacity(capacity: &mut usize, required: usize) {
    if required > *capacity {
        if *capacity <= 256 && required <= 256 {
            *capacity = capacity
                .saturating_mul(2)
                .max(required.checked_next_power_of_two().unwrap_or(required));
        } else {
            let target = required
                .saturating_add(required / 4)
                .max(capacity.saturating_add(*capacity / 4));
            *capacity = target.checked_next_multiple_of(64).unwrap_or(target);
        }
    }
}

pub fn grow_vec<T: Default>(rows: &mut Vec<T>, capacity: usize) -> bool {
    if rows.len() < capacity {
        return engine_allocation::resize_default(rows, capacity).is_ok();
    }
    true
}

#[macro_export]
macro_rules! grow_hint {
    ($($rows:expr => $capacity:expr),+ $(,)?) => {{
        (|| {
            $(if $rows.len() < $capacity {
                $rows.try_reserve_exact($capacity - $rows.len())
                    .map_err(|_| "combat sizing hint allocation failed")?;
            })+
            $(if $rows.len() < $capacity {
                $rows.resize_with($capacity, Default::default);
            })+
            Ok::<(), &'static str>(())
        })()
    }};
}
pub use grow_hint;

pub struct Arena<T> {
    pub first: Vec<T>,
    pub len: usize,
    pub required: usize,
}

impl<T: Default> Arena<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            first: engine_allocation::owned_vec(engine_allocation::default_vec(capacity)),
            len: 0,
            required: 0,
        }
    }

    pub fn reset(&mut self) {
        self.len = 0;
        self.required = 0;
    }

    pub fn record_demand(&self, capacity: &mut usize) {
        grow_capacity(capacity, self.required.max(self.len));
        let margin = if *capacity > 256 {
            *capacity / 8
        } else {
            *capacity / 4
        };
        if self.len > 0 && self.len >= capacity.saturating_sub(margin) {
            grow_capacity(capacity, capacity.saturating_add(1));
        }
    }

    pub fn grow(&mut self, capacity: &mut usize) {
        self.record_demand(capacity);
        grow_vec(&mut self.first, *capacity);
    }

    pub fn release(&mut self) {
        self.first = Vec::new();
    }

    pub fn allocated_bytes(&self) -> usize {
        self.first.capacity() * size_of::<T>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_preserves_outcomes_and_refuses_invalid_counts_in_order() {
        for outcome in [
            Outcome::Rows { len: 0 },
            Outcome::Rows { len: 1 },
            Outcome::Truncated {
                len: 1,
                unread_rows: 3,
            },
            Outcome::Unavailable {
                reason: "guarded copy failed",
            },
        ] {
            assert_eq!(bounded(outcome, 1), outcome);
        }
        assert_eq!(
            bounded(Outcome::Rows { len: 0 }, 0),
            Outcome::Rows { len: 0 }
        );
        for outcome in [
            Outcome::Rows { len: 2 },
            Outcome::Truncated {
                len: 2,
                unread_rows: 3,
            },
            Outcome::Truncated {
                len: 2,
                unread_rows: 0,
            },
        ] {
            assert_eq!(
                bounded(outcome, 1),
                Outcome::Unavailable {
                    reason: "walker row count exceeds allocated buffer",
                }
            );
        }
        assert_eq!(
            bounded(
                Outcome::Truncated {
                    len: 1,
                    unread_rows: 0
                },
                1
            ),
            Outcome::Unavailable {
                reason: "walker marked truncation without missing rows",
            }
        );
    }
}
