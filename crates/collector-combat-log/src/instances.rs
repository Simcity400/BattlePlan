use engine_native_memory::Memory;
use std::hint::black_box;

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::combat_log::Capacities::presize as unsafe fn(&mut _, &M, _, _) -> _);
}

pub fn shared() {
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
