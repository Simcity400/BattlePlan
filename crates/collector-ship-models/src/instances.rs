use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::ship_models::Captured::capture_owned
            as fn(&mut _, &CountryMemory<'static, M>, _) -> _,
    );
    black_box(
        crate::ship_models::Captured::capture_deferred
            as fn(&mut _, &CountryMemory<'static, M, false>, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
