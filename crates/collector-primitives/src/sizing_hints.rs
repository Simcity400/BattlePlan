use std::sync::atomic::{AtomicUsize, Ordering};

static AIR_WING_NAME_BYTES: AtomicUsize = AtomicUsize::new(0);

pub fn air_wing_name_bytes() -> usize {
    AIR_WING_NAME_BYTES.load(Ordering::Relaxed)
}

pub fn note_air_wing_name_bytes(bytes: usize) {
    AIR_WING_NAME_BYTES.fetch_max(bytes, Ordering::Relaxed);
}

#[cfg(any(test, feature = "test-support"))]
pub fn reset_air_wing_name_bytes() {
    AIR_WING_NAME_BYTES.store(0, Ordering::Relaxed);
}
