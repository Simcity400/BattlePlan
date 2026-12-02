use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::projects::Captured::acquire_selected_partitioned
            as fn(&mut _, &M, &CountryMemory<'static, M, false>, _, _, _, _, _, _, _) -> _,
    );
    black_box(crate::projects::Rest::capture as fn(&mut _, &CountryMemory<'static, M, false>, _));
    black_box(
        crate::projects::Captured::acquire_selected_partitioned
            as fn(&mut _, &M, &M, _, _, _, _, _, _, _) -> _,
    );
    black_box(crate::projects::copy_projects_refresh as fn(&M, _, _) -> _);
    black_box(
        crate::projects::ProjectPart::capture
            as fn(&mut _, &CountryMemory<'static, CountryMemory<'static, M, false>, false>, _, _),
    );
    black_box(
        crate::raid_target_statuses::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(crate::projects::ProjectPart::capture as fn(&mut _, &M, _, _));
    black_box(
        crate::projects::ProjectPart::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _),
    );
    black_box(crate::projects::RestPrimary::capture as fn(&mut _, &M, _));
    black_box(
        crate::projects::RestPrimary::capture as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
    black_box(crate::projects::RestPaths::capture as fn(&mut _, &M, _));
    black_box(
        crate::projects::RestPaths::capture as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
    black_box(crate::projects::RestAux::capture as fn(&mut _, &M, _));
    black_box(
        crate::projects::RestAux::capture as fn(&mut _, &CountryMemory<'static, M, false>, _),
    );
    black_box(crate::projects::Rest::capture as fn(&mut _, &M, _));
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::raid_target_statuses::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(crate::raid_target_statuses::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(crate::projects::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(crate::projects::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
