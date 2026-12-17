use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::country_counters::Captured::capture_carried
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(
        crate::country_appearance::Captured::capture_preacquired
            as fn(&mut _, &CountryMemory<'static, M>, _, _, _, _),
    );
    black_box(
        crate::country_appearance::Captured::capture_at
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _) -> _,
    );
    black_box(
        crate::country_counters::Navies::begin::<
            CountryMemory<'static, CountryMemory<'static, M, false>, false>,
        > as fn(_, _, _, _, _, _) -> _,
    );
    black_box(
        crate::country_counters::Navies::begin::<CountryMemory<'static, M, false>>
            as fn(_, _, _, _, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
