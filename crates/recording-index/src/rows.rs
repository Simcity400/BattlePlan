use std::ops::Deref;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowSet(Arc<[u32]>);

impl RowSet {
    pub fn new(mut rows: Vec<u32>) -> Self {
        rows.sort_unstable();
        rows.dedup();
        Self(rows.into())
    }
}

impl Deref for RowSet {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        &self.0
    }
}
