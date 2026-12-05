use engine_native_memory::Memory;
use std::hint::black_box;

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::demand::demand_game_state as fn(&M, _) -> _);
}

pub fn shared() {
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
