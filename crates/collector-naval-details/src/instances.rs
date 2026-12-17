use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::naval_details::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _) -> _,
    );
    black_box(
        crate::naval_result_details::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _) -> _,
    );
    black_box(
        crate::naval_combat_sources::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
