use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(crate::army_icon_inputs::Captured::capture as fn(&mut _, &M, _, _, _) -> _);
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
