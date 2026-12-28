
pub mod parity {
    use super::*;
    use engine_native::{carmy_leader, creference_registry as registry};
    use engine_native_parts::reference_bucket as bucket;
    pub const GAME: usize = super::GAME;
    pub fn made(sizes: [usize; 10], leaders_change: bool, borders: bool, seed: u64) -> Vec<(usize, Vec<u8>)> {
        let [countries, combats, divisions, owners, templates, states, provinces, relations, transports, leaders] = sizes;
        let mut built = world(&Shape { countries: countries as u32, combats, divisions, owners, templates, states, provinces, relations, transports, tactics: 2, leaders });
        let w = &mut built.world;
        let roots = w.alloc(600 * 8);
        w.array(GAME + cgame_state::STATES, roots, 600);
        let registered = w.get_u64(GAME + cgame_state::PROVINCES) as usize;
        for id in 1000..1000 + provinces {
            let province = w.get_u64(registered + id * 8) as usize;
            let state = w.get_u64(province + cprovince::STATE) as usize;
            let mut number = [0; 4];
            assert!(w.fill(state + cstate::ID, &mut number));
            w.u64(roots + u32::from_le_bytes(number) as usize * 8, state as u64);
        }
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
                    for (at, field) in [0x4f8, 0x560, 0x568].into_iter().enumerate() { w.u64(side + field, (combat * 10 + at) as u64); }
                }
            }
        }
        enrich(w, seed, combats, borders);
        let mut pages: Vec<_> = w.pages.iter().map(|(page, bytes)| (page * PAGE, bytes.to_vec())).collect();
        pages.sort();
        pages
    }

    struct Dice(u64);
    impl Dice {
        fn below(&mut self, n: u64) -> u64 { self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (self.0 >> 13) % n }
        fn amount(&mut self) -> u64 { (self.below(9_000_000) as i64 - 3_000_000) as u64 }
    }
    fn traits(w: &mut World, dice: &mut Dice) -> Vec<usize> {
        (0..5).map(|index| {
            let object = w.object(0xb00, engine_native_parts::cunit_leader_trait::VTABLE_RVA.0);
            w.u32(object + 8, 700 + index);
            w.text(object + 0x10, format!("trait_{index}").as_bytes());
            w.u32(object + 0x8a0, dice.below(900) as u32);
            w.u32(object + 0x8a4, 30 + index);
            w.u32(object + 0x920, dice.below(4) as u32);
            w.put(object + 0xa74, &[dice.below(2) as u8]);
            object
        }).collect()
    }
    fn pairs(w: &mut World, dice: &mut Dice, at: usize, traits: &[usize], most: u64, stride: usize) {
        let count = dice.below(most) as usize;
        let list = w.alloc(count.max(1) * stride);
        for index in 0..count {
            w.u64(list + index * stride, traits[dice.below(traits.len() as u64) as usize] as u64);
            if stride == 16 { let value = dice.below(400_000); w.u64(list + index * stride + 8, value); }
        }
        w.array(at, list, count as u32);
    }
    fn countries(w: &mut World, dice: &mut Dice, at: usize, there: &[u32]) {
        let count = dice.below(4) as usize;
        let nodes: Vec<usize> = (0..count).map(|_| w.alloc(24)).collect();
        for (index, &node) in nodes.iter().enumerate() {
            let tag = there[dice.below(there.len() as u64) as usize];
            w.u32(node, tag);
            w.u64(node + 8, if index == 0 { 0 } else { nodes[index - 1] as u64 });
            w.u64(node + 16, nodes.get(index + 1).map_or(0, |&next| next as u64));
        }
        w.u64(at, nodes.first().map_or(0, |&node| node as u64));
        w.u64(at + 8, nodes.last().map_or(0, |&node| node as u64));
        w.u32(at + 16, count as u32);
    }
    fn enrich(w: &mut World, seed: u64, combats: usize, borders: bool) {
        let mut dice = Dice(seed.wrapping_mul(977) + 3);
        let traits = traits(w, &mut dice);
        let slots = w.get_u64(GAME + cgame_state::COUNTRIES) as usize;
        let mut count = [0; 4];
        assert!(w.fill(GAME + cgame_state::COUNTRIES + 12, &mut count));
        let there: Vec<u32> = (1..u32::from_le_bytes(count)).filter(|&slot| w.get_u64(slots + slot as usize * 8) != 0).collect();
        let table = w.get_u64(registry::HIGH_ROOT_RVA.0) as usize;
        if table != 0 {
            let entries = w.get_u64(table + registry::ENTRIES) as usize;
            w.u64(engine_native_naval::naval_commander_inputs::LEARNING_THRESHOLD_RVA.0, 20_000);
            let skills = w.get_u64(engine_native_naval::naval_commander_inputs::SKILL_DATABASE_RVA.0) as usize;
            for category in 0..2_u32 {
                let list = w.alloc(5 * 8);
                for level in 0..5_u32 {
                    let skill = w.object(0x200, engine_native_parts::cunit_leader_skill::VTABLE_RVA.0);
                    w.put(skill + 8, &[u8::from(dice.below(5) != 0)]);
                    w.u32(skill + 0x1b8, level);
                    let needed = dice.below(3000) as u32;
                    w.u32(skill + 0x1bc, needed);
                    w.u32(skill + 0x1c0, category);
                    w.u64(list + level as usize * 8, skill as u64);
                }
                w.array(skills + 0xe8 + category as usize * 0x18, list, 5);
            }
            for slot in 0..64 {
                let leader = w.get_u64(entries + slot * bucket::STRIDE + 16) as usize;
                if leader == 0 { continue }
                if dice.below(3) != 0 {
                    let category = dice.below(2) as usize;
                    let list = w.get_u64(skills + 0xe8 + category * 0x18) as usize;
                    let skill = w.get_u64(list + dice.below(5) as usize * 8);
                    w.u64(leader + 0xe60, skill);
                    w.u32(leader + 0xe7c, category as u32);
                    let formation = dice.below(90) << 32 | 53;
                    w.u64(leader + 0x1048, formation);
                }
                let experience = dice.below(200_000_000);
                w.u64(leader + 0xe68, experience);
                w.text(leader + engine_native::cunit_leader::DESCRIPTION_TOKEN, format!("said {}", dice.below(9)).as_bytes());
                pairs(w, &mut dice, leader + 0xdc8, &traits, 4, 8);
                pairs(w, &mut dice, leader + 0xde0, &traits, 3, 16);
                pairs(w, &mut dice, leader + 0xdf8, &traits, 5, 16);
                if dice.below(2) == 0 { let amount = dice.below(90) as i64 - 40; w.accumulator(leader + carmy_leader::MOVEMENT_MODIFIER + 0x10, &[(0x2b, amount), (0x5f, amount * 3), (0x60, -amount), (0xfb, amount * 1_000), (0x17f, 5), (0x1e9, amount)]); }
            }
        }
        let database = w.get_u64(ccombat_tactic::DATABASE_RVA.0) as usize;
        let tactics = w.get_u64(database + 0x10) as usize;
        let battles = w.get_u64(GAME + cgame_state::COMBATS + 8) as usize;
        for combat in 1..=combats {
            let object = w.get_u64(battles + combat * 8) as usize;
            let phase = dice.below(5) as u32;
            w.u32(object + 0xd0, phase);
            for at in [0xa0, 0xa8, 0xb0] { let amount = dice.amount(); w.u64(object + at, amount); }
            let is_border = borders && combat % 2 == 0;
            if is_border {
                let width = dice.amount();
                w.u64(object + 0xd8, width);
                w.put(object + 0xf0, &[dice.below(4) as u8]);
            }
            for side in [cland_combat::ATTACKER, cland_combat::DEFENDER] {
                let side = w.get_u64(object + side) as usize;
                if seed % 2 == 0 { countries(w, &mut dice, side + 0x38, &there); }
                countries(w, &mut dice, side + 0x50, &there);
                let tactic = w.get_u64(tactics + 8 * (1 + dice.below(2) as usize));
                w.u32(tactic as usize + 0x90, 50 + dice.below(9) as u32);
                w.u64(side + 0x130, tactic);
                let planes = dice.below(3) as usize;
                let list = w.alloc(planes.max(1) * 8);
                for index in 0..planes { let entry = w.alloc(0x40); w.u32(entry + 0x14, dice.below(99) as u32); w.u64(list + index * 8, entry as u64); }
                w.array(side + 0x140, list, planes as u32);
                let guns = dice.amount();
                w.u64(side + 0x158, guns);
                w.u32(side + 0x160, dice.below(70) as u32);
                for index in 0..6 { let amount = dice.amount(); w.u64(side + 0x168 + index * 8, amount); }
                let window = w.alloc(24 * 8);
                for index in 0..24 { let amount = dice.amount(); w.u64(window + index * 8, amount); }
                w.u64(side + 0x198, window as u64);
                w.u32(side + 0x1cc, 20 + dice.below(9) as u32);
                if is_border {
                    w.u32(side + 0x4c0, 1 + dice.below(9) as u32);
                    let province = w.get_u64(object + cland_combat::PROVINCE) as usize;
                    let state = w.get_u64(province + cprovince::STATE);
                    w.u64(side + 0x4c8, state);
                    w.text(side + 0x500, format!("won.{}", dice.below(9)).as_bytes());
                    w.text(side + 0x520, format!("lost.{}", dice.below(9)).as_bytes());
                }
                let units = w.get_u64(side + 0x20) as usize;
                let mut count = [0; 4];
                assert!(w.fill(side + 0x20 + 12, &mut count));
                for index in 0..u32::from_le_bytes(count) as usize {
                    let army = w.get_u64(units + index * 8) as usize;
                    let stats = w.get_u64(army + cunit::STAT_BLOCK) as usize;
                    for at in [0x188, 0x190, 0x198, 0x1a0, 0x468, 0x620] { let amount = dice.amount(); w.u64(army + at, amount); }
                    w.u32(army + 0x4a8, dice.below(7) as u32);
                    for at in [0xa8, 0xb0, 0xb8, 0xc0, 0xc8, 0xd0, 0xe0, 0x120, 0x220, 0x298, 0x2a0, 0x5a8] { let amount = dice.below(9_000_000); w.u64(stats + at, amount); }
                }
            }
        }
    }
}
