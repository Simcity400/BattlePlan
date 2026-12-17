
use replay_data::rows::{TABLE_COUNT, TableId};
use std::cell::{Cell, RefCell};

const DISARMED: u8 = 0;
const ARMED: u8 = 1;
const TIMING: u8 = 2;
const BIT_WORDS: usize = TABLE_COUNT.div_ceil(64);

thread_local! {
    static STATE: Cell<u8> = const { Cell::new(DISARMED) };
    static TABLE_NS: RefCell<[u64; TABLE_COUNT]> = const { RefCell::new([0; TABLE_COUNT]) };
    static DIRTY: RefCell<[u16; TABLE_COUNT]> = const { RefCell::new([0; TABLE_COUNT]) };
    static DIRTY_BITS: RefCell<[u64; BIT_WORDS]> = const { RefCell::new([0; BIT_WORDS]) };
    static DIRTY_LEN: Cell<usize> = const { Cell::new(0) };
}

#[inline]
pub fn timed<R>(table: TableId, convert: impl FnOnce() -> R) -> R {
    if STATE.get() != ARMED {
        return convert();
    }
    STATE.set(TIMING);
    let started = std::time::Instant::now();
    let output = convert();
    let ns = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
    STATE.set(ARMED);
    let idx = table.index();
    TABLE_NS.with_borrow_mut(|tables| {
        let slot = &mut tables[idx];
        *slot = slot.saturating_add(ns);
    });
    DIRTY_BITS.with_borrow_mut(|bits| {
        let word = &mut bits[idx / 64];
        let mask = 1u64 << (idx % 64);
        if *word & mask == 0 {
            *word |= mask;
            let len = DIRTY_LEN.get();
            if len < TABLE_COUNT {
                DIRTY.with_borrow_mut(|dirty| dirty[len] = idx as u16);
                DIRTY_LEN.set(len + 1);
            }
        }
    });
    output
}

#[must_use = "the clock is disarmed when dropped"]
pub struct Armed(bool);

fn clear_dirty() {
    let len = DIRTY_LEN.replace(0);
    if len == 0 {
        return;
    }
    DIRTY.with_borrow(|dirty| {
        TABLE_NS.with_borrow_mut(|tables| {
            DIRTY_BITS.with_borrow_mut(|bits| {
                for &idx in &dirty[..len] {
                    let idx = usize::from(idx);
                    tables[idx] = 0;
                    bits[idx / 64] = 0;
                }
            });
        });
    });
}

pub fn arm() -> Armed {
    arm_if(true)
}

pub fn arm_if(enabled: bool) -> Armed {
    if !enabled {
        return Armed(false);
    }
    clear_dirty();
    STATE.set(ARMED);
    Armed(true)
}

pub fn drain(into: &mut [u64; TABLE_COUNT]) -> u64 {
    let len = DIRTY_LEN.replace(0);
    if len == 0 {
        return 0;
    }
    DIRTY.with_borrow(|dirty| {
        TABLE_NS.with_borrow_mut(|tables| {
            DIRTY_BITS.with_borrow_mut(|bits| {
                let mut sum = 0u64;
                for &idx in &dirty[..len] {
                    let idx = usize::from(idx);
                    let ns = std::mem::take(&mut tables[idx]);
                    bits[idx / 64] = 0;
                    into[idx] = into[idx].saturating_add(ns);
                    sum = sum.saturating_add(ns);
                }
                sum
            })
        })
    })
}

impl Drop for Armed {
    fn drop(&mut self) {
        if self.0 {
            STATE.set(DISARMED);
        }
    }
}

