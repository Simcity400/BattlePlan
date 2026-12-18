pub(crate) static HISTORY_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(crate) static MEMBERSHIP_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(crate) fn serial(lock: &'static std::sync::Mutex<()>) -> std::sync::MutexGuard<'static, ()> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
