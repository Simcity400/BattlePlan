use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::map_capture::ShipCensus::walk
            as unsafe fn(&mut _, &CountryMemory<'static, M, false>, _, _, _),
    );
    black_box(crate::map_capture::CombatRequest::capture as unsafe fn(&mut _, &M) -> _);
    black_box(crate::map_capture::copy_players_refresh as unsafe fn(&M, _, _) -> _);
}


pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
}
