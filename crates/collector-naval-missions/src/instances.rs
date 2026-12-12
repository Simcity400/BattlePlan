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

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(
        crate::extended::naval_mission_inputs::Captured::acquire_with_navies
            as fn(&mut _, &M, _, _, _, _, _, _, _) -> _,
    );
    black_box(
        crate::extended::naval_mission_inputs::Capacities::presize as fn(&mut _, &M, _, _) -> _,
    );
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
