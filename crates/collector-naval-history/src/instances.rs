use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::extended::naval_history::Captured::capture as fn(&mut _, &M, _, _, _, _, _) -> _,
    );
    black_box(
        crate::extended::naval_history::copy_naval_refresh
            as fn(&CountryMemory<'static, M, false>, _, _) -> _,
    );
    black_box(
        crate::extended::naval_history::Captured::set_order_sources as fn(&mut _, &M, _, _, _),
    );
    black_box(crate::extended::naval_history::copy_sunk_refresh as fn(&M, _, _) -> _);
    black_box(crate::extended::naval_history::copy_supremacy_refresh as fn(&M, _, _) -> _);
    black_box(crate::extended::naval_history::RailPart::capture as fn(&mut _, &M, _, _, _, _) -> _);
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::extended::naval_history::Capacities::presize as fn(&mut _, &M, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
