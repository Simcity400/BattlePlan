use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::governance::Captured::acquire_owned_partitioned
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _, _) -> _,
    );
    black_box(
        crate::governance::ResearchPart::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _) -> _,
    );
    black_box(crate::governance::TechnologyPart::capture as fn(&mut _, &M, _));
    black_box(
        crate::governance::TechnologyPart::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
