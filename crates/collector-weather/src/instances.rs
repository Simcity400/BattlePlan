use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(crate::weather::copy_weather_refresh as fn(&M, _, _) -> _);
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
