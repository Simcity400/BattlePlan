use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::extended::air::Captured::join_missions
            as fn(&mut _, &CountryMemory<'static, M, true, false>, _, _, _),
    );
    black_box(
        crate::extended::air::bases::copy_air_bases_refresh
            as fn(&CountryMemory<'static, M>, _, _) -> _,
    );
    black_box(crate::extended::air::Captured::capture as fn(&mut _, &M, _, _, _, _, _) -> _);
    black_box(
        crate::extended::fog::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _, _, _) -> _,
    );
    black_box(crate::extended::fog::Captured::capture as fn(&mut _, &M, _, _, _, _) -> _);
    black_box(
        crate::extended::air::copy_air_refresh as fn(&CountryMemory<'static, M, false>, _, _) -> _,
    );
    black_box(
        crate::extended::air::Captured::capture_missions
            as unsafe fn(
                &mut _,
                &CountryMemory<'static, M, false>,
                _,
                _,
                crate::extended::air::MissionSources<
                    '_,
                    collector_air_histories::history_changes::Observer,
                >,
            ),
    );
    black_box(
        crate::extended::air::Captured::capture_missions
            as unsafe fn(
                &mut _,
                &M,
                _,
                _,
                crate::extended::air::MissionSources<
                    '_,
                    collector_air_histories::history_changes::Unobserved,
                >,
            ),
    );
    black_box(
        crate::extended::air::ScorePart::capture
            as fn(&mut _, &CountryMemory<'static, M, true, false>, _, _, _, _, _, _) -> _,
    );
    black_box(crate::extended::air::copy_air_stats_refresh as fn(&M, _, _) -> _);
    black_box(
        crate::extended::game_score::Captured::capture
            as fn(&mut _, &CountryMemory<'static, M, false>, _, _) -> _,
    );
    black_box(
        crate::extended::air::Captured::merge_ground_supply
            as fn(&mut _, &CountryMemory<'static, M, true, false>, _),
    );
    black_box(
        crate::extended::fog::copy_radar_refresh as fn(&CountryMemory<'static, M>, _, _) -> _,
    );
    black_box(
        crate::extended::fog::copy_intel_refresh_with_divisions
            as fn(&CountryMemory<'static, M, false>, _, _, _) -> _,
    );
}

#[cfg(feature = "test-support")]
fn tested<M: Memory + 'static>() {
    black_box(crate::extended::air::Capacities::presize as fn(&mut _, &M, _, _) -> _);
    black_box(
        crate::extended::fog::copy_intel_refresh_with_divisions
            as fn(
                &engine_native_intelligence::country_memory::CountryMemory<'static, M>,
                _,
                _,
                _,
            ) -> _,
    );
    black_box(crate::extended::game_score::Captured::capture as fn(&mut _, &M, _, _) -> _);
    black_box(crate::extended::fog::Capacities::presize as fn(&mut _, &M, _, _) -> _);
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
    #[cfg(feature = "test-support")]
    tested::<engine_native_memory::test_memory::TestMemory<'static>>();
}
