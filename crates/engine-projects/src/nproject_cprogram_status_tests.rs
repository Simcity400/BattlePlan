use engine_native::{ccountry, cgame_state};
use engine_native_memory::{memory::SliceMemory, walk::Outcome};
use crate::{
    nproject_cbreakthrough_progress,
    nproject_cprogram,
    nproject_cproject,
    nproject_sproject_history,
};

#[test]
fn missing_country_or_status_root_never_becomes_four_empty_tables() {
    const GAME: usize = 0x1000;
    const ARRAY: usize = 0x2000;
    const LINKS: usize = 0x2100;
    const COUNTRY: usize = 0x3000;
    let mut bytes = vec![0; 0x5000];
    let put = |bytes: &mut [u8], address, value: u64| {
        bytes[address..address + 8].copy_from_slice(&value.to_le_bytes());
    };
    put(&mut bytes, GAME + cgame_state::COUNTRIES, ARRAY as u64);
    put(&mut bytes, GAME + cgame_state::COUNTRIES + 8, (2 << 32) | 2);
    put(&mut bytes, GAME + cgame_state::COUNTRY_LINKS, LINKS as u64);
    put(
        &mut bytes,
        GAME + cgame_state::COUNTRY_LINKS + 8,
        (2 << 32) | 2,
    );
    put(&mut bytes, LINKS, 1 << 32);
    put(&mut bytes, COUNTRY, ccountry::VTABLE_RVA.0 as u64);
    put(&mut bytes, COUNTRY + ccountry::ID, 1);
    for country_pointer in [0, COUNTRY as u64] {
        put(&mut bytes, ARRAY + 8, country_pointer);
        let memory = SliceMemory {
            base: 0,
            bytes: &bytes,
        };
        let outcomes = [
            nproject_cprogram::walk(&memory, 0, GAME, &mut Vec::new(), &mut Vec::new(), &mut Vec::new()).outcome,
            nproject_cproject::walk(&memory, 0, GAME, &mut Vec::new()),
            nproject_sproject_history::walk(&memory, 0, GAME, &mut Vec::new()),
            nproject_cbreakthrough_progress::walk(&memory, 0, GAME, &mut Vec::new()),
        ];
        assert!(
            outcomes
                .iter()
                .all(|outcome| matches!(outcome, Outcome::Unavailable { .. }))
        );
        if country_pointer != 0 {
            assert!(outcomes.iter().all(|outcome| *outcome
                == Outcome::Unavailable {
                    reason: "project status pointer is null",
                }));
        }
    }
}
