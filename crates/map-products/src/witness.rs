pub use map_content::witness::ContentReads;
use std::sync::Arc;

pub(crate) struct Operand<T>(std::sync::Weak<T>);
impl<T> Operand<T> {
    pub fn new(value: &Arc<T>) -> Self {
        Self(Arc::downgrade(value))
    }
}
impl<T> Clone for Operand<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> PartialEq for Operand<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}
impl<T> Eq for Operand<T> {}
impl<T> PartialOrd for Operand<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl<T> Ord for Operand<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.as_ptr().cmp(&other.0.as_ptr())
    }
}
