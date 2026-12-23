use super::*;

pub(super) struct HeldStore<T> {
    store: UnsafeCell<Option<Box<T>>>,
    charged: AtomicU64,
}

impl<T> HeldStore<T> {
    pub(super) fn new(store: Box<T>, charged: usize) -> Self {
        Self {
            store: UnsafeCell::new(Some(store)),
            charged: AtomicU64::new(charged as u64),
        }
    }

    /// # Safety
    /// Only the running capture may lend a store.
    pub(super) unsafe fn lend(&self) -> Option<Box<T>> {
        unsafe { &mut *self.store.get() }.take()
    }

    /// # Safety
    /// Only the capture that lent the store may return it, after the job that borrowed it joined.
    pub(super) unsafe fn put(&self, store: Box<T>) {
        unsafe { *self.store.get() = Some(store) };
    }

    pub(super) fn charge(&self, pool: &AtomicU64, bytes: u64) {
        charge(pool, &self.charged, bytes);
    }

    /// # Safety
    /// As [`Self::put`].
    pub(super) unsafe fn give_back(&self, pool: &AtomicU64, bytes: usize, store: Box<T>) {
        self.charge(pool, bytes as u64);
        unsafe { self.put(store) };
    }
}

pub(super) fn charge(pool: &AtomicU64, charged: &AtomicU64, bytes: u64) {
    let previous = charged.swap(bytes, Ordering::Relaxed);
    pool.fetch_add(bytes.wrapping_sub(previous), Ordering::Relaxed);
}
