use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::country_tactic_unlocks::Captured::capture_carried
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _) -> _,
    );
    black_box(
        crate::state_building_inputs::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(
        crate::logistics::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(
        crate::faction_theatres::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(
        crate::modifier_definitions::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(
        crate::country_factories::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
