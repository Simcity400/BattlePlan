use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::extended::naval_mission_inputs::Captured::acquire_with_navies
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _, _, _) -> _,
    );
    black_box(
        crate::extended::naval_mission_inputs::Captured::finish_with_navies::<
            CountryMemory<'static, M, false>,
        > as fn(_, _, _, _, _, _, _, _, _) -> _,
    );
    black_box(
        crate::extended::naval_mission_inputs::Captured::begin_walk::<
            CountryMemory<'static, M, false>,
        > as fn(_, _, _, _, _, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
