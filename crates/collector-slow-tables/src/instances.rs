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

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::state_building_inputs::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(crate::country_tactic_unlocks::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(crate::logistics::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(crate::faction_theatres::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(crate::modifier_definitions::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(crate::country_factories::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(crate::modifier_definitions::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(crate::logistics::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(crate::country_tactic_unlocks::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(crate::faction_theatres::Capacities::presize as fn(&mut _, &M, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
