use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::production::VariantPart::capture as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
    black_box(
        crate::production::Captured::acquire
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _) -> _,
    );
    black_box(crate::production::copy_production_rest_refresh as fn(&M, _, _) -> _);
    black_box(
        crate::production::DesignContextPart::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
    black_box(crate::production::VariantPart::capture as fn(&mut _, &M, _));
    black_box(crate::production::registry::Registry::acquire as fn(&mut _, &M, _, _));
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::production::Captured::acquire as fn(&mut _, &M, _, _, _, _, _) -> _);
    black_box(crate::production::DesignContextPart::capture as fn(&mut _, &M, _));
    black_box(crate::production::Capacities::presize as fn(&mut _, &M, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
