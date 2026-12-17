use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writer {
    Equipment,
    Technology,
}
pub type Original = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
pub struct Forwarder {
    pub call: unsafe fn(Writer, [usize; 4], Original) -> usize,
    pub enabled: fn(bool),
}
static RECEIVER: AtomicPtr<Forwarder> = AtomicPtr::new(std::ptr::null_mut());
static ENABLED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
pub fn forwarder(receiver: Option<&'static Forwarder>) {
    RECEIVER.store(
        receiver.map_or(std::ptr::null_mut(), |receiver| {
            std::ptr::from_ref(receiver).cast_mut()
        }),
        Ordering::Release,
    );
    if let Some(receiver) = receiver {
        (receiver.enabled)(ENABLED.iter().all(|flag| flag.load(Ordering::Acquire)));
    }
}
pub fn enabled(writer: Writer, enabled: bool) {
    ENABLED[writer as usize].store(enabled, Ordering::Release);
    if let Some(receiver) = unsafe { RECEIVER.load(Ordering::Acquire).as_ref() } {
        (receiver.enabled)(ENABLED.iter().all(|flag| flag.load(Ordering::Acquire)));
    }
}
/// Preserve every argument and the original result. An absent receiver costs
/// only its null atomic check; no native reads or allocation occur here.
///
/// # Safety
/// `original` must be the native reload function for `writer`, and `args` must
/// satisfy its call contract and that of the registered forwarder.
pub unsafe fn invoke(writer: Writer, args: [usize; 4], original: Original) -> usize {
    if let Some(receiver) = unsafe { RECEIVER.load(Ordering::Acquire).as_ref() } {
        unsafe { (receiver.call)(writer, args, original) }
    } else {
        unsafe { original(args[0], args[1], args[2], args[3]) }
    }
}
