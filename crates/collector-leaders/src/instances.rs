use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(crate::leader_paths::Captured::capture as fn(&mut _, &M, _, _, _) -> _);
    black_box(crate::leader_portraits::Captured::capture as fn(&mut _, &M, _, _, _) -> _);
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
