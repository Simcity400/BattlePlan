use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(crate::division_land::Captured::capture as fn(&mut _, &M, _, _, _) -> _);
    black_box(
        crate::extended::division_presentation::Captured::capture_status_holding
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _) -> _,
    );
    black_box(
        crate::extended::division_presentation::SpeedTermsPass::capture_with_parallel
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _, _) -> _,
    );
    black_box(
        crate::extended::division_presentation::StatusWork::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _),
    );
    black_box(
        crate::extended::division_presentation::speed_terms::SpeedTermsAuxWork::capture
            as fn(&mut _, &CountryMemory<'static, CountryMemory<'static, M, false>, false>, _),
    );
    black_box(
        crate::division_census::Census::capture_inputs_part
            as fn(&mut _, &CountryMemory<'static, M>, _, _, _),
    );
    black_box(crate::division_census::Census::capture_inputs as fn(&mut _, &M, _, _));
    black_box(crate::orders::Orders::walk_first_part as fn(&mut _, &M, _));
    black_box(
        crate::extended::division_presentation::Captured::capture_attack
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _),
    );
    black_box(
        crate::extended::division_presentation::speed_terms::SpeedTermsAuxWork::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
    black_box(
        crate::extended::division_presentation::MovementPass::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(crate::extended::division_model_inputs::Captured::capture as fn(&mut _, &M, _, _, _));
    black_box(
        crate::extended::province_unit_order::Captured::capture_owned
            as fn(&mut _, &M, _, _, _) -> _,
    );
    black_box(
        crate::division_census::Census::capture_core as fn(&mut _, &CountryMemory<'static, M>),
    );
    black_box(crate::orders::Orders::walk_roots as fn(&mut _, &M, _));
    black_box(
        crate::extended::division_presentation::speed_terms::SpeedTermsEntriesWork::capture
            as fn(&mut _, &CountryMemory<'static, CountryMemory<'static, M, false>, false>, _),
    );
    black_box(
        crate::extended::division_presentation::speed_terms::SpeedTermsEntriesWork::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
    black_box(
        crate::extended::division_presentation::Captured::prepare_status_holding
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _),
    );
    black_box(
        crate::division_census::Census::capture_inputs
            as fn(&mut _, &CountryMemory<'static, M>, _, _),
    );
    black_box(crate::orders_parts::Part::run as fn(&mut _, &M, _));
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(
        crate::extended::division_presentation::Captured::capture_owned
            as fn(&mut _, &M, _, _) -> _,
    );
    black_box(
        crate::extended::province_unit_order::Capacities::presize as fn(&mut _, &M, _, _) -> _,
    );
    black_box(
        crate::extended::division_presentation::Capacities::presize_names
            as fn(&mut _, &M, _, _) -> _,
    );
    black_box(crate::extended::province_unit_order::Captured::capture as fn(&mut _, &M, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
