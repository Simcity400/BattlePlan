use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::intel::Captured::capture_residual
            as fn(&mut _, &CountryMemory<'static, M>, _, _, _) -> _,
    );
    black_box(
        crate::intel::Captured::capture_delegated
            as fn(&mut _, &CountryMemory<'static, M, false>, _) -> _,
    );
    black_box(crate::intel::copy_relations_refresh as fn(&CountryMemory<'static, M>, _, _) -> _);
    black_box(crate::intel::copy_capitulation_refresh as fn(&M, _, _) -> _);
    black_box(crate::intel::ResidualAux::capture as fn(&mut _, &CountryMemory<'static, M>));
    black_box(
        crate::intel::VariablePart::capture as fn(&mut _, &CountryMemory<'static, M>, _, _, _) -> _,
    );
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::intel::Captured::capture_delegated as fn(&mut _, &M, _) -> _);
    black_box(crate::intel::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(crate::intel::Captured::capture_residual as fn(&mut _, &M, _, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
