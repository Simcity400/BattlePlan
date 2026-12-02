use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::air_relations::stage
            as fn(
                &CountryMemory<'static, M, false>,
                _,
                _,
                _,
                &crate::relation_changes::Observer,
                _,
                _,
            ),
    );
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
}
