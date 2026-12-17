use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(crate::acquisition_states::Request::run as fn(&mut _, &M) -> _);
    black_box(crate::acquisition_wars::Request::run as fn(&mut _, &M) -> _);
    black_box(
        crate::extended::state_flags::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M>, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
