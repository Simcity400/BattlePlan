use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

#[derive(Default)]
pub struct FirstReason {
    code: AtomicPtr<u8>,
    length: AtomicUsize,
}
impl FirstReason {
    pub const fn new() -> Self {
        Self {
            code: AtomicPtr::new(std::ptr::null_mut()),
            length: AtomicUsize::new(0),
        }
    }
    pub fn record(&self, reason: &'static str) {
        if self
            .code
            .compare_exchange(
                std::ptr::null_mut(),
                reason.as_ptr().cast_mut(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            self.length.store(reason.len() + 1, Ordering::Release);
        }
    }
    pub fn get(&self) -> Option<&'static str> {
        let length = self.length.load(Ordering::Acquire).checked_sub(1)?;
        let code = self.code.load(Ordering::Relaxed);
        Some(unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(code, length)) })
    }
}
