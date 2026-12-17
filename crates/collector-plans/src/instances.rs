use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::extended::plans::Captured::visit_parts
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _, _, _, _, _, _, _) -> _,
    );
    black_box(
        crate::extended::plans::Captured::capture_unit_transports
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(crate::extended::plans::Fronts::capture as fn(&mut _, &M, _) -> _);
    black_box(
        crate::extended::plans::Captured::visit_child_fronts
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _) -> _,
    );
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
