pub mod bases;
pub mod changes;
pub mod forces;

#[cfg(test)]
mod admission_tests;

use replay_data::rows::{TableId, TableRows};
use replay_frame::frame::{TableInput, TableView};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct FastHasher(u64);

impl std::hash::Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.0 = (self.0 ^ u64::from(i)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0 ^ u64::from(i)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0 ^ i).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    #[inline]
    fn write_u128(&mut self, i: u128) {
        self.0 = (self.0 ^ (i as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = (self.0 ^ ((i >> 64) as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0 ^ (i as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

pub(crate) type FastMap<K, V> =
    std::collections::HashMap<K, V, std::hash::BuildHasherDefault<FastHasher>>;

#[derive(Clone)]
pub struct Snapshot<const N: usize> {
    pub tables: [Result<Arc<TableRows>, &'static str>; N],
}
impl<const N: usize> Default for Snapshot<N> {
    fn default() -> Self {
        Self {
            tables: std::array::from_fn(|_| Err("naval management census not acquired")),
        }
    }
}
impl<const N: usize> Snapshot<N> {
    pub fn inputs(&self) -> [TableInput; N] {
        self.tables.each_ref().map(|table| match table {
            Ok(rows) => TableInput::SharedComplete(Arc::clone(rows)),
            Err(reason) => TableView::Unavailable {
                reason: (*reason).into(),
            }
            .into(),
        })
    }
    pub fn outcomes(&self) -> [engine_native_memory::walk::Outcome; N] {
        self.tables.each_ref().map(|table| match table {
            Ok(rows) => engine_native_memory::walk::Outcome::Rows { len: rows.len() },
            Err(reason) => engine_native_memory::walk::Outcome::Unavailable { reason },
        })
    }
    pub fn insert(&self, ids: [TableId; N], tables: &mut [TableInput]) {
        for (id, input) in ids.into_iter().zip(self.inputs()) {
            tables[id.index()] = input;
        }
    }
}

#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: collector_test_support::FailingAllocator =
    collector_test_support::FailingAllocator;
