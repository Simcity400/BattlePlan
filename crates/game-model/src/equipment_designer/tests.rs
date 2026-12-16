use super::*;

fn stats(pairs: &[(usize, i64)]) -> Vec<i64> {
    let mut block = vec![0; 79];
    for &(index, value) in pairs {
        block[index] = value;
    }
    block
}

#[test]
fn hp_and_supply_use_add_the_designs_share_scaled_by_one_plus_the_subunits_own_stat() {
    let light_armor = stats(&[(MAX_STRENGTH, 200_000), (SUPPLY_CONSUMPTION, 22_000)]);
    assert_eq!(shown_stat(&light_armor, MAX_STRENGTH, 50_000), 350_000, "2 + (1 + 2) x 0.5");
    assert_eq!(shown_stat(&light_armor, SUPPLY_CONSUMPTION, 0), 22_000, "0.22 + (1 + 0.22) x 0");
    let modern = stats(&[(MAX_STRENGTH, 25_000)]);
    assert_eq!(shown_stat(&modern, MAX_STRENGTH, 0), 25_000);
    assert_eq!(shown_stat(&modern, SUPPLY_CONSUMPTION, 1_000), 1_000);
    assert_eq!(shown_stat(&stats(&[(SUPPLY_CONSUMPTION, 10_000)]), SUPPLY_CONSUMPTION, 3), 10_003, "fixed5 truncation of 1.1 x 0.00003");
    assert_eq!(shown_stat(&stats(&[(SUPPLY_CONSUMPTION, -50_000)]), SUPPLY_CONSUMPTION, 10_000), 0, "Supply Use never shows below zero");
    assert_eq!(shown_stat(&[], MAX_STRENGTH, 70_000), 70_000, "no matching sub-unit: the design's own figure");
    let factored = stats(&[(MAX_STRENGTH, 200_000), (MAX_STRENGTH_FACTOR, 10_000)]);
    assert_eq!(shown_stat(&factored, MAX_STRENGTH, 50_000), 385_000, "the HP bonus scales both parts, as in the division calculation");
}

#[test]
fn the_designer_takes_the_first_unlocked_listed_subunit_that_needs_only_this_design() {
    let fitted = |token: u32| match token {
        0x500 => 1,
        0x600 => 2,
        _ => 0,
    };
    let design = Design { archetype: 7, categories: 0b0100, fitted: &fitted };
    let candidate = |ordinal: u32, unlocked: bool, needs: &'static [(u32, i64)], types: u64, module_needs: &'static [ModuleNeed]| Candidate { ordinal, unlocked, needs, types, module_needs };
    const NONE: &[ModuleNeed] = &[];
    const UNMET: &[ModuleNeed] = &[ModuleNeed { group: 0, token: 0x700, amount: 1 }];
    const ANY: &[ModuleNeed] = &[ModuleNeed { group: 0, token: 0x700, amount: 1 }, ModuleNeed { group: 0, token: 0x600, amount: 2 }, ModuleNeed { group: 1, token: 0x500, amount: 1 }];
    let picked = |listed: Vec<Candidate<'static>>| designer_subunit(&listed, &design).map(|at| listed[at].ordinal);
    static SINGLE: [(u32, i64); 1] = [(7, 60_000)];
    static TWO: [(u32, i64); 2] = [(7, 60_000), (8, 10_000)];
    static OTHER: [(u32, i64); 1] = [(8, 60_000)];
    assert_eq!(picked(vec![candidate(3, true, &SINGLE, 0b0100, NONE), candidate(1, true, &SINGLE, 0b0110, NONE)]), Some(1), "list order, not row order");
    assert_eq!(picked(vec![candidate(0, false, &SINGLE, 0b0100, NONE), candidate(1, true, &SINGLE, 0b0100, NONE)]), Some(1), "a fielded but locked copy is passed over");
    assert_eq!(picked(vec![candidate(0, true, &TWO, 0b0100, NONE)]), None, "a sub-unit needing a second archetype");
    assert_eq!(picked(vec![candidate(0, true, &OTHER, 0b0100, NONE)]), None, "another archetype");
    assert_eq!(picked(vec![candidate(0, true, &SINGLE, 0b1000, NONE)]), None, "no shared category");
    assert_eq!(picked(vec![candidate(0, true, &SINGLE, 0b0100, UNMET), candidate(1, true, &SINGLE, 0b0100, ANY)]), Some(1), "every module need group met by any one of its needs");
}

#[test]
fn a_planes_supply_use_is_its_wing_size_times_the_air_supply_need_factor() {
    assert_eq!(plane_supply_use(100, 28_000), 28_000, "a land fighter wing of 100 at NAir.SUPPLY_NEED_FACTOR 0.28");
    assert_eq!(plane_supply_use(10, 28_000), 2_800, "a carrier wing of 10");
    assert_eq!(plane_supply_use(3, 1), 0, "fixed5 truncation");
    assert_eq!(plane_supply_use(0, 28_000), 0);
}

#[test]
fn the_designer_adds_a_subunits_own_figure_only_to_the_stats_the_game_adds_it_to() {
    const SOFT_ATTACK: usize = 4;
    const SUPPRESSION: usize = 12;
    let light = stats(&[(SOFT_ATTACK, 15_000), (SUPPRESSION, 250_000), (HARDNESS, 10_000), (FUEL_CONSUMPTION, 0)]);
    let tank = Subunit { stats: &light, support: false, fuel_factor: SCALE };
    assert_eq!(designer_stat(tank, SOFT_ATTACK, 1_800_000), 2_070_000, "18.0 x 1.15 with nothing added: the game's .v4 shows 20.7");
    assert_eq!(designer_stat(tank, SUPPRESSION, 0), 250_000, "suppression adds the sub-unit's own 2.5");
    assert_eq!(designer_stat(Subunit { support: true, ..tank }, HARDNESS, 80_000), 0, "a support company carries no hardness");
    assert_eq!(designer_stat(Subunit { fuel_factor: 50_000, ..tank }, FUEL_CONSUMPTION, 200_000), 100_000, "fuel use scales by the sub-unit's fuel factor");
}

#[test]
fn a_sub_unit_bonus_adds_scaled_except_fuel_whole_and_keeps_the_games_limits() {
    let limits = Limits { max_casualty_trickleback: 75_000 };
    let mut block = stats(&[(0x16, 10_000), (0x22, STAT_LIMIT - 1), (CASUALTY_TRICKLEBACK, 70_000)]);
    let added = std::collections::BTreeMap::from([
        (0x16, 5_000),
        (0x10, 1_000),
        (FUEL_CONSUMPTION, 2_000),
        (0x22, 10),
        (CASUALTY_TRICKLEBACK, 10_000),
        (0x41, -20_000),
    ]);
    add_scaled(&mut block, &added, 300_000, limits);
    assert_eq!(block[0x16], 25_000, "a stat takes the bonus times the level");
    assert_eq!((block[0x10], block[FUEL_CONSUMPTION]), (1_000, 2_000), "fuel capacity and fuel consumption take it once, whatever the level");
    assert_eq!(block[0x22], STAT_LIMIT, "stat 0x22 takes it once, held within the game's limit");
    assert_eq!(block[CASUALTY_TRICKLEBACK], 75_000, "casualty trickleback is held at NMilitary MAX_CASUALTY_TRICKLEBACK");
    assert_eq!(block[0x41], 0, "reliability never falls below zero");
    assert_eq!(block[0x4d], 10_000, "build cost is held at 0.1 even when the bonus does not touch it");
    let mut untouched = stats(&[(0x4d, 50_000)]);
    add_scaled(&mut untouched, &std::collections::BTreeMap::new(), 100_000, limits);
    assert_eq!(untouched[0x4d], 50_000);
}

#[test]
fn a_fixed5_value_rounds_to_the_nearest_whole_with_halves_away_from_zero() {
    assert_eq!([rounded_whole(149_999), rounded_whole(150_000), rounded_whole(49_999), rounded_whole(-50_000), rounded_whole(-49_999)], [1, 2, 0, -1, 0]);
}
