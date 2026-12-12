use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::extended::characters::Captured::capture_growing
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(crate::extended::characters::copy_characters as fn(&M, _, _, _) -> _);
    black_box(
        crate::extended::character_inputs::Captured::capture_census
            as fn(&mut _, &M, _, _, _, _, _, _) -> _,
    );
    black_box(crate::extended::character_portraits::Part::capture as fn(&mut _, &M, _, _, _) -> _);
    black_box(
        crate::extended::active_abilities::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _) -> _,
    );
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::extended::characters::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(
        crate::extended::character_portraits::Capacities::presize as fn(&mut _, &M, _, _) -> _,
    );
    black_box(crate::extended::active_abilities::Captured::capture as fn(&mut _, &M, _, _) -> _);
    black_box(
        crate::extended::characters::Captured::capture_growing as fn(&mut _, &M, _, _, _, _) -> _,
    );
    black_box(crate::extended::active_abilities::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(
        crate::extended::character_portraits::Captured::capture_owned as fn(&mut _, &M, _) -> _,
    );
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
