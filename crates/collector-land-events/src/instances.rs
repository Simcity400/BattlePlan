use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::extended::combat_progress::Captured::visit
            as fn(&mut _, &CountryMemory<'static, M>, _, _),
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
