use engine_native_intelligence::country_memory::CountryMemory;
use engine_native_memory::Memory;
use std::hint::black_box;

fn instances<M: Memory + 'static>() {
    black_box(
        crate::faction_companions::Store::visit
            as fn(
                &mut _,
                &CountryMemory<'static, M>,
                _,
                _,
                _,
                &crate::faction_companion_changes::Observer,
            ),
    );
    black_box(
        crate::faction_companions::Store::acquire_accounts
            as unsafe fn(
                &mut _,
                &CountryMemory<'static, M>,
                _,
                _,
                &crate::faction_companion_changes::Observer,
                _,
            ),
    );
    black_box(
        crate::faction_goals::Store::visit
            as fn(
                &mut _,
                &CountryMemory<'static, M>,
                _,
                _,
                _,
                &crate::faction_goal_changes::Observer,
            ),
    );
}

pub fn shared() {
    instances::<engine_native_memory::memory::LiveMemory>();
    #[cfg(feature = "test-support")]
    instances::<engine_native_memory::test_memory::TestMemory<'static>>();
}
