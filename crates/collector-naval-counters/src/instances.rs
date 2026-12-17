use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::naval_counters::Captured::acquire_with_hour
            as unsafe fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
