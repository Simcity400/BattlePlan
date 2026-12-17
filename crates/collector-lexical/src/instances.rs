use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(crate::lexical::copy_lexical_refresh as fn(&M, _, _) -> _);
    black_box(
        crate::lexical::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M>, _, _, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
