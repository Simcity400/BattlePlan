use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::extended::division_templates::Captured::capture_preacquired
            as unsafe fn(&mut _, &CountryMemory<'static, M>, _, _, _, _, _),
    );
    black_box(crate::extended::division_templates::WalkPart::capture as fn(&mut _, &M, _, _));
    black_box(
        crate::extended::division_templates::WalkPart::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _),
    );
    black_box(
        crate::extended::group_counters::Captured::acquire
            as unsafe fn(&mut _, &CountryMemory<'static, M, false>, _, _) -> _,
    );
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(
        crate::extended::division_templates::Captured::capture
            as unsafe fn(&mut _, &M, _, _, _, _) -> _,
    );
    black_box(
        crate::extended::group_counters::Captured::acquire as unsafe fn(&mut _, &M, _, _) -> _,
    );
    black_box(
        crate::extended::division_templates::Capacities::presize
            as unsafe fn(&mut _, &M, _, _) -> _,
    );
    black_box(
        crate::extended::group_counters::Capacities::presize as unsafe fn(&mut _, &M, _, _) -> _,
    );
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
