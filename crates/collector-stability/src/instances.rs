use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::country_stability::Captured::capture_partitioned
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _, _) -> _,
    );
    black_box(
        crate::country_stability::StabilityPart::capture
            as fn(&mut _, &CountryMemory<'static, CountryMemory<'static, M, false>, false>, _, _),
    );
    black_box(
        crate::country_stability::StabilityPart::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _),
    );
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::country_stability::Captured::capture as fn(&mut _, &M, _, _, _, _, _) -> _);
    black_box(crate::country_stability::Capacities::presize as fn(&mut _, &M, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
