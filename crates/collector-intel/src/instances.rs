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


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
