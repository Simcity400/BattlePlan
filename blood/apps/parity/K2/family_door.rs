
pub mod parity {
    use super::*;
    use engine_native::{carmy_leader, creference_registry as registry};
    use engine_native_parts::reference_bucket as bucket;
    pub const GAME: usize = super::GAME;
    pub fn made(sizes: [usize; 10], leaders_change: bool, borders: bool) -> Vec<(usize, Vec<u8>)> {
        let [countries, combats, divisions, owners, templates, states, provinces, relations, transports, leaders] = sizes;
        let mut built = world(&Shape { countries: countries as u32, combats, divisions, owners, templates, states, provinces, relations, transports, tactics: 2, leaders });
        let w = &mut built.world;
        if leaders > 0 && leaders_change {
            let table = w.get_u64(registry::HIGH_ROOT_RVA.0) as usize;
            let entries = w.get_u64(table + registry::ENTRIES) as usize;
            for slot in 0..64 {
                let leader = w.get_u64(entries + slot * bucket::STRIDE + 16) as usize;
                if leader != 0 { w.accumulator(leader + carmy_leader::MOVEMENT_MODIFIER + 0x10, &[(0x2b, 3), (0xfb, 1_000 * slot as i64 - 7_000)]); }
            }
        }
        if borders {
            let registry = w.get_u64(GAME + cgame_state::COMBATS + 8) as usize;
            for combat in (1..=combats).filter(|combat| combat % 2 == 0) {
                let object = w.get_u64(registry + combat * 8) as usize;
                w.u64(object, engine_native_parts::cland_border_war_combat::VTABLE_RVA.0 as u64);
                w.u64(object + cland_combat::BODY, engine_native_parts::cland_border_war_combat::BODY_VTABLE_RVA.0 as u64);
                for side in [cland_combat::ATTACKER, cland_combat::DEFENDER] {
                    let side = w.get_u64(object + side) as usize;
                    w.u64(side, engine_native_parts::cland_border_war_combatant::VTABLE_RVA.0 as u64);
                    for (at, field) in [cland_combatant::BORDER_MODIFIER, cland_combatant::BORDER_DIG_IN_FACTOR, cland_combatant::BORDER_TERRAIN_FACTOR].into_iter().enumerate() { w.u64(side + field, (combat * 10 + at) as u64); }
                }
            }
        }
        let mut pages: Vec<_> = w.pages.iter().map(|(page, bytes)| (page * PAGE, bytes.to_vec())).collect();
        pages.sort();
        pages
    }
}
